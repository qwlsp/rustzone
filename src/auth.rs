use crate::{api::BASE, cache};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
#[cfg(not(target_os = "android"))]
use std::process::{Command, Stdio};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::Child,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use url::Url;

const KEYRING_APP: &str = "rustzone";
const KEYRING_KIND: &str = "dmu-credentials";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginOutcome {
    /// Captured fresh verified LearningZone session cookies.
    SignedIn,
    /// Silent re-auth hit a Microsoft MFA / Authenticator / OTP prompt.
    MfaRequired,
    /// Silent re-auth needed interactive user input for a non-MFA reason.
    NeedsInteractive(String),
    /// Supplied or saved DMU credentials were rejected by `idpedir.dmu.ac.uk` or Microsoft.
    InvalidCredentials,
    /// The sign-in page could not be reached.
    Offline,
    /// Sign-in was cancelled by the user before completion.
    Cancelled,
}

/// Told the number to enter in Microsoft Authenticator, or "" when there is none.
pub type MfaPrompt = Arc<dyn Fn(&str) + Send + Sync>;

#[derive(Clone)]
pub struct LoginOptions {
    pub silent: bool,
    /// Credentials supplied directly by the UI (e.g. onboarding or Settings) for this attempt.
    pub credentials_override: Option<SavedCredentials>,
    /// Whether to load saved credentials from the OS keyring when `credentials_override` is `None`.
    pub use_saved_credentials: bool,
    /// When true and `credentials_override` is `Some`, persist those credentials to the OS keyring
    /// only after `LoginOutcome::SignedIn` succeeds.
    pub persist_override: bool,
    /// Optional cancellation flag polled during browser startup and monitoring.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Shows an Authenticator request to the user. With this set, a silent sign-in waits for
    /// approval instead of giving up, which would send a second request from a new window.
    pub on_mfa: Option<MfaPrompt>,
}

impl LoginOptions {
    pub fn interactive() -> Self {
        Self {
            silent: false,
            credentials_override: None,
            use_saved_credentials: true,
            persist_override: false,
            cancel: None,
            on_mfa: None,
        }
    }

    pub fn silent() -> Self {
        Self {
            silent: true,
            credentials_override: None,
            use_saved_credentials: true,
            persist_override: false,
            cancel: None,
            on_mfa: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoginReport {
    pub outcome: LoginOutcome,
    /// True when `persist_override` succeeded and saved credentials to the OS keyring.
    pub credentials_saved: bool,
    /// Non-fatal warning if sign-in succeeded but persisting credentials to the keyring failed.
    pub keyring_warning: Option<String>,
}

impl From<LoginOutcome> for LoginReport {
    fn from(outcome: LoginOutcome) -> Self {
        Self {
            outcome,
            credentials_saved: false,
            keyring_warning: None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SavedCredentials {
    pub username: String,
    pub password: String,
}

impl Drop for SavedCredentials {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.username.zeroize();
        self.password.zeroize();
    }
}
pub fn auth_profile_dir() -> PathBuf {
    cache::state_dir().join("auth-profile")
}

pub fn has_saved_profile() -> bool {
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::has_webview_profile()
    }
    #[cfg(not(target_os = "android"))]
    {
        auth_profile_dir().is_dir()
    }
}

pub(crate) static LOGIN_IO: std::sync::Mutex<()> = std::sync::Mutex::new(());
pub fn clear_saved_profile() -> Result<()> {
    #[cfg(target_os = "android")]
    crate::android_bridge::clear_profile()?;
    #[cfg(not(target_os = "android"))]
    {
        cleanup_stale_auth_browsers(&auth_profile_dir());
        let dir = auth_profile_dir();
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
    }
    Ok(())
}

#[cfg(all(
    not(target_os = "macos"),
    not(target_os = "android"),
    not(target_os = "windows")
))]
pub fn find_secret_tool() -> Option<PathBuf> {
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("secret-tool");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let fixed = PathBuf::from("/usr/bin/secret-tool");
    fixed.is_file().then_some(fixed)
}

pub fn keyring_available() -> bool {
    #[cfg(target_os = "android")]
    {
        true
    }
    #[cfg(target_os = "macos")]
    {
        true
    }
    #[cfg(target_os = "windows")]
    {
        true
    }
    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        find_secret_tool().is_some()
    }
}

#[cfg(target_os = "windows")]
fn win_cred_target() -> Vec<u16> {
    format!("{KEYRING_APP}:{KEYRING_KIND}")
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(test)]
fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[cfg(any(target_os = "macos", test))]
fn hex_decode(hex: &str) -> Option<Vec<u8>> {
    let hex = hex.trim();
    if hex.is_empty() || !hex.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for pair in bytes.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Marks saved credentials that DMU or Microsoft rejected. It outlives a restart, so an old
/// password is not submitted on every launch until the account locks.
fn rejected_marker() -> PathBuf {
    cache::state_dir().join("saved-login-rejected")
}

fn saved_login_rejected() -> bool {
    !cfg!(test) && rejected_marker().exists()
}

fn mark_saved_login_rejected() {
    if !cfg!(test)
        && let Err(e) = std::fs::write(rejected_marker(), "")
    {
        eprintln!("Could not remember the rejected sign-in: {e}");
    }
}

pub fn save_credentials(username: &str, password: &str) -> Result<()> {
    write_credentials(username, password)?;
    let _ = std::fs::remove_file(rejected_marker());
    Ok(())
}

pub fn clear_credentials() -> Result<()> {
    erase_credentials()?;
    let _ = std::fs::remove_file(rejected_marker());
    Ok(())
}

/// Stores credentials in the system keyring without placing secrets on the command line.
fn write_credentials(username: &str, password: &str) -> Result<()> {
    ensure!(
        crate::instance::dmu(),
        "Use interactive browser sign-in for this institution."
    );
    let username = username.trim();
    ensure!(!username.is_empty(), "DMU username cannot be empty.");
    ensure!(!password.is_empty(), "DMU password cannot be empty.");
    let payload = zeroize::Zeroizing::new(serde_json::to_string(&SavedCredentials {
        username: username.to_owned(),
        password: password.to_owned(),
    })?);

    #[cfg(target_os = "android")]
    {
        crate::android_bridge::save_credentials(&payload)
    }

    #[cfg(target_os = "macos")]
    {
        security_framework::passwords::set_generic_password(
            KEYRING_APP,
            KEYRING_KIND,
            payload.as_bytes(),
        )?;
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Security::Credentials::{
            CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW,
        };
        let mut target = win_cred_target();
        let mut user: Vec<u16> = username.encode_utf16().chain(std::iter::once(0)).collect();
        let mut blob = zeroize::Zeroizing::new(payload.as_bytes().to_vec());
        anyhow::ensure!(
            blob.len()
                <= windows_sys::Win32::Security::Credentials::CRED_MAX_CREDENTIAL_BLOB_SIZE
                    as usize,
            "Credential too long for Windows Credential Manager"
        );
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: windows_sys::Win32::Foundation::FILETIME {
                dwLowDateTime: 0,
                dwHighDateTime: 0,
            },
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user.as_mut_ptr(),
        };
        let ok = unsafe { CredWriteW(&cred, 0) };
        ensure!(
            ok != 0,
            "Failed to save credentials to Windows Credential Manager."
        );
        Ok(())
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        let tool = find_secret_tool()
            .context("`secret-tool` is not installed; cannot access the system keyring.")?;
        let mut child = Command::new("timeout")
            .arg("15s")
            .arg(tool)
            .args([
                "store",
                "--label=RustZone DMU LearningZone",
                "app",
                KEYRING_APP,
                "kind",
                KEYRING_KIND,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .context("Failed to run secret-tool")?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(payload.as_bytes())?;
        }
        let output = child.wait_with_output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "Failed to save credentials to system keyring: {}",
                stderr.trim()
            );
        }
        Ok(())
    }
}

pub fn load_credentials() -> Option<SavedCredentials> {
    if !crate::instance::dmu() {
        return None;
    }
    #[cfg(target_os = "android")]
    {
        let raw = crate::android_bridge::load_credentials()?;
        let creds: SavedCredentials = serde_json::from_str(&raw).ok()?;
        (!creds.username.trim().is_empty() && !creds.password.is_empty()).then_some(creds)
    }

    #[cfg(target_os = "macos")]
    {
        let raw =
            security_framework::passwords::get_generic_password(KEYRING_APP, KEYRING_KIND).ok()?;
        let raw = std::str::from_utf8(&raw).ok()?;
        let trimmed = raw.trim();
        let creds: SavedCredentials = serde_json::from_str(trimmed).ok().or_else(|| {
            let decoded = hex_decode(trimmed)?;
            serde_json::from_slice(&decoded).ok()
        })?;
        (!creds.username.trim().is_empty() && !creds.password.is_empty()).then_some(creds)
    }

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Security::Credentials::{
            CRED_TYPE_GENERIC, CREDENTIALW, CredFree, CredReadW,
        };
        let target = win_cred_target();
        let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred_ptr) };
        if ok == 0 || cred_ptr.is_null() {
            return None;
        }
        let creds = unsafe {
            let cred = &*cred_ptr;
            let result = if !cred.CredentialBlob.is_null() && cred.CredentialBlobSize > 0 {
                let bytes = std::slice::from_raw_parts(
                    cred.CredentialBlob,
                    cred.CredentialBlobSize as usize,
                );
                serde_json::from_slice::<SavedCredentials>(bytes).ok()
            } else {
                None
            };
            CredFree(cred_ptr as *const _);
            result
        }?;
        (!creds.username.trim().is_empty() && !creds.password.is_empty()).then_some(creds)
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        let tool = find_secret_tool()?;
        let output = Command::new("timeout")
            .arg("15s")
            .arg(tool)
            .args(["lookup", "app", KEYRING_APP, "kind", KEYRING_KIND])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let creds: SavedCredentials = serde_json::from_slice(&output.stdout).ok()?;
        (!creds.username.trim().is_empty() && !creds.password.is_empty()).then_some(creds)
    }
}

pub(crate) const KEYRING_UNAVAILABLE: &str = "saved credentials unavailable in keyring";
const NO_SAVED_LOGIN: &str = "no saved session or credentials";

// Secret Service can start after the desktop. Only retry a quick miss while
// restoring an existing session, never a password submission or a slow prompt.
pub(crate) fn probe_saved_credentials(
    restoring: bool,
    mut lookup: impl FnMut() -> bool,
    wait: impl FnOnce(Duration),
) -> bool {
    let start = Instant::now();
    if lookup() {
        return true;
    }
    if !restoring || start.elapsed() >= Duration::from_secs(1) {
        return false;
    }
    wait(Duration::from_secs(2));
    lookup()
}

pub fn has_saved_credentials() -> bool {
    #[cfg(target_os = "macos")]
    {
        use security_framework::item::{ItemClass, ItemSearchOptions};
        crate::instance::dmu()
            && ItemSearchOptions::new()
                .class(ItemClass::generic_password())
                .service(KEYRING_APP)
                .account(KEYRING_KIND)
                .load_attributes(true)
                .search()
                .is_ok_and(|items| !items.is_empty())
    }
    #[cfg(not(target_os = "macos"))]
    load_credentials().is_some()
}

/// Returns the saved DMU username when it can be read without prompting the user.
/// On macOS this returns `None` to avoid triggering a Keychain authorization dialog.
pub fn saved_username() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        None
    }
    #[cfg(not(target_os = "macos"))]
    {
        load_credentials().map(|c| c.username.clone())
    }
}

fn erase_credentials() -> Result<()> {
    if !crate::instance::dmu() {
        return Ok(());
    }
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::clear_credentials()
    }

    #[cfg(target_os = "macos")]
    {
        if let Err(e) =
            security_framework::passwords::delete_generic_password(KEYRING_APP, KEYRING_KIND)
            && e.code() != -25300
        {
            return Err(e.into());
        }
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::Security::Credentials::{CRED_TYPE_GENERIC, CredDeleteW};
        let target = win_cred_target();
        unsafe {
            if CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) == 0 {
                let e = std::io::Error::last_os_error();
                if e.raw_os_error() != Some(1168) {
                    return Err(e.into());
                }
            }
        }
        Ok(())
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        let Some(tool) = find_secret_tool() else {
            return Ok(());
        };
        let status = Command::new("timeout")
            .arg("15s")
            .arg(tool)
            .args(["clear", "app", KEYRING_APP, "kind", KEYRING_KIND])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?;
        if !status.success() {
            bail!("Could not clear keyring credentials ({status})");
        }
        Ok(())
    }
}

pub fn find_chromium() -> Option<PathBuf> {
    #[cfg(target_os = "android")]
    {
        return None;
    }

    #[cfg(target_os = "macos")]
    {
        let bundles = [
            "Google Chrome.app/Contents/MacOS/Google Chrome",
            "Brave Browser.app/Contents/MacOS/Brave Browser",
            "Chromium.app/Contents/MacOS/Chromium",
            "Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
            "Vivaldi.app/Contents/MacOS/Vivaldi",
            "Arc.app/Contents/MacOS/Arc",
        ];
        let mut bases = vec![PathBuf::from("/Applications")];
        if let Some(home) = std::env::var_os("HOME") {
            bases.push(PathBuf::from(home).join("Applications"));
        }
        for base in &bases {
            for rel in bundles {
                let candidate = base.join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    #[cfg(target_os = "windows")]
    {
        let rel_paths = [
            r"Microsoft\Edge\Application\msedge.exe",
            r"Google\Chrome\Application\chrome.exe",
            r"BraveSoftware\Brave-Browser\Application\brave.exe",
            r"Vivaldi\Application\vivaldi.exe",
            r"Chromium\Application\chrome.exe",
        ];
        let bases: Vec<PathBuf> = [
            std::env::var_os("ProgramFiles"),
            std::env::var_os("ProgramFiles(x86)"),
            std::env::var_os("LOCALAPPDATA"),
        ]
        .into_iter()
        .flatten()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .collect();
        for rel in rel_paths {
            for base in &bases {
                let candidate = base.join(rel);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        let exe_names = [
            "msedge.exe",
            "chrome.exe",
            "brave.exe",
            "vivaldi.exe",
            "chromium.exe",
        ];
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                for name in exe_names {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        return None;
    }

    #[cfg(not(any(target_os = "windows", target_os = "android")))]
    {
        let candidates = [
            "chromium",
            "brave-browser",
            "microsoft-edge",
            "microsoft-edge-stable",
            "chromium-browser",
            "google-chrome",
            "google-chrome-stable",
            "brave",
            "vivaldi",
        ];
        if let Some(path_var) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path_var) {
                for name in candidates {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        for fixed in [
            "/usr/bin/chromium",
            "/usr/bin/google-chrome",
            "/usr/bin/brave",
        ] {
            let path = PathBuf::from(fixed);
            if path.is_file() {
                return Some(path);
            }
        }
        None
    }
}

#[cfg(any(target_os = "macos", target_os = "windows", test))]
fn cmdline_contains_flag(args: &str, needle: &str, case_insensitive: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    let haystack_owned;
    let needle_owned;
    let (haystack, pat) = if case_insensitive {
        haystack_owned = args.to_ascii_lowercase();
        needle_owned = needle.to_ascii_lowercase();
        (haystack_owned.as_str(), needle_owned.as_str())
    } else {
        (args, needle)
    };
    let bytes = haystack.as_bytes();
    let mut offset = 0;
    while let Some(pos) = haystack[offset..].find(pat) {
        let start = offset + pos;
        let end = start + pat.len();
        let left_ok =
            start == 0 || bytes[start - 1].is_ascii_whitespace() || bytes[start - 1] == b'"';
        let right_ok = end == bytes.len() || bytes[end].is_ascii_whitespace() || bytes[end] == b'"';
        if left_ok && right_ok {
            return true;
        }
        offset = start + 1;
    }
    false
}

fn find_matching_browser_pids(needle: &str, my_pid: u32) -> Vec<u32> {
    #[cfg(target_os = "macos")]
    {
        let Ok(output) = std::process::Command::new("/bin/ps")
            .args(["-axo", "pid=,args="])
            .output()
        else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim_start();
                let (pid_str, args) = trimmed.split_once(char::is_whitespace)?;
                let id = pid_str.parse::<u32>().ok()?;
                (id != my_pid && cmdline_contains_flag(args, needle, false)).then_some(id)
            })
            .collect()
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let Ok(output) = std::process::Command::new(
            std::path::PathBuf::from(
                std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
            )
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        )
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            r#"Get-CimInstance Win32_Process | ForEach-Object { if ($_.CommandLine) { "$($_.ProcessId) $($_.CommandLine)" } }"#,
        ])
        .output()
        else {
            return Vec::new();
        };
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let (pid_str, args) = line.trim_start().split_once(char::is_whitespace)?;
                let id = pid_str.parse::<u32>().ok()?;
                (id != my_pid && cmdline_contains_flag(args, needle, true)).then_some(id)
            })
            .collect()
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        let mut pids = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let name = entry.file_name();
                let Some(pid_str) = name.to_str() else {
                    continue;
                };
                let Ok(pid) = pid_str.parse::<u32>() else {
                    continue;
                };
                if pid == my_pid {
                    continue;
                }
                let Ok(cmdline) = std::fs::read(entry.path().join("cmdline")) else {
                    continue;
                };
                let matches = cmdline
                    .split(|&b| b == 0)
                    .any(|arg| arg == needle.as_bytes());
                if matches {
                    pids.push(pid);
                }
            }
        }
        pids
    }
}

#[cfg(unix)]
unsafe extern "C" {
    fn kill(pid: i32, sig: i32) -> i32;
}

#[cfg(not(target_os = "windows"))]
fn pid_is_alive(pid: u32) -> bool {
    #[cfg(target_os = "macos")]
    {
        pid > 0 && pid <= i32::MAX as u32 && unsafe { kill(pid as i32, 0) == 0 }
    }

    #[cfg(not(target_os = "macos"))]
    {
        // Treat zombie ('Z') processes in /proc as already dead so cleanup doesn't sleep 1.5s.
        match std::fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => {
                let state = stat
                    .rsplit_once(')')
                    .and_then(|(_, rest)| rest.trim_start().as_bytes().first().copied());
                !matches!(state, Some(b'Z') | Some(b'X'))
            }
            Err(_) => false,
        }
    }
}

/// Terminates any orphaned Chromium processes still holding `auth-profile` (which otherwise
/// keep `SingletonLock` locked and break all subsequent silent or interactive logins), and
/// clears dangling Singleton lock files.
pub fn cleanup_stale_auth_browsers(profile: &Path) {
    let needle = format!("--user-data-dir={}", profile.display());
    let my_pid = std::process::id();
    let pids = find_matching_browser_pids(&needle, my_pid);

    #[cfg(target_os = "windows")]
    if !pids.is_empty() {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
            WaitForSingleObject,
        };
        let mut wait_handles = Vec::new();
        for &pid in &pids {
            unsafe {
                let handle = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
                if !handle.is_null() {
                    TerminateProcess(handle, 1);
                    wait_handles.push(handle);
                } else {
                    let term_only = OpenProcess(PROCESS_TERMINATE, 0, pid);
                    if !term_only.is_null() {
                        TerminateProcess(term_only, 1);
                        CloseHandle(term_only);
                    }
                }
            }
        }
        let deadline = Instant::now() + Duration::from_millis(1500);
        for handle in wait_handles {
            unsafe {
                WaitForSingleObject(
                    handle,
                    deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis() as u32,
                );
                CloseHandle(handle);
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }

    #[cfg(not(target_os = "windows"))]
    if !pids.is_empty() {
        const SIGKILL: i32 = 9;
        const SIGTERM: i32 = 15;
        let send_signal = |pid: u32, kill_flag: bool| {
            if pid > 0 && pid <= i32::MAX as u32 {
                unsafe {
                    kill(pid as i32, if kill_flag { SIGKILL } else { SIGTERM });
                }
            }
        };
        for &pid in &pids {
            send_signal(pid, false);
        }
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            if pids.iter().all(|&pid| !pid_is_alive(pid)) {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let remaining = find_matching_browser_pids(&needle, my_pid);
        for &pid in &pids {
            if remaining.contains(&pid) && pid_is_alive(pid) {
                send_signal(pid, true);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }

    for lock in [
        "SingletonLock",
        "SingletonSocket",
        "SingletonCookie",
        "lockfile",
    ] {
        let path = profile.join(lock);
        if path.symlink_metadata().is_ok() {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// A job confines cleanup to the browser launched for this login. The kernel
// closes the job even on abrupt exit, including its remaining child processes.
#[cfg(target_os = "windows")]
fn browser_job(child: &Child) -> Option<std::os::windows::io::OwnedHandle> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    unsafe {
        let raw = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if raw.is_null() {
            return None;
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&limits) as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return None;
        }
        Some(job)
    }
}

struct BrowserGuard {
    #[cfg(target_os = "windows")]
    job: Option<std::os::windows::io::OwnedHandle>,
    child: Child,
    port: u16,
    profile: PathBuf,
    remove_profile_on_drop: bool,
}

impl Drop for BrowserGuard {
    fn drop(&mut self) {
        shutdown_browser(&mut self.child, self.port);
        #[cfg(target_os = "windows")]
        let mut job_reaped = false;
        #[cfg(target_os = "windows")]
        if let Some(job) = self.job.take() {
            use std::os::windows::io::AsRawHandle;
            use windows_sys::Win32::System::JobObjects::*;
            unsafe {
                let handle = job.as_raw_handle();
                TerminateJobObject(handle, 1);
                for _ in 0..40 {
                    let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = std::mem::zeroed();
                    if QueryInformationJobObject(
                        handle,
                        JobObjectBasicAccountingInformation,
                        (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                        std::mem::size_of_val(&info) as u32,
                        std::ptr::null_mut(),
                    ) == 0
                        || info.ActiveProcesses == 0
                    {
                        job_reaped = info.ActiveProcesses == 0;
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
        }
        #[cfg(target_os = "windows")]
        if job_reaped {
            for lock in [
                "SingletonLock",
                "SingletonSocket",
                "SingletonCookie",
                "lockfile",
            ] {
                let path = self.profile.join(lock);
                if path.symlink_metadata().is_ok() {
                    let _ = std::fs::remove_file(&path);
                }
            }
        } else {
            cleanup_stale_auth_browsers(&self.profile);
        }
        #[cfg(not(target_os = "windows"))]
        cleanup_stale_auth_browsers(&self.profile);
        if self.remove_profile_on_drop {
            for _ in 0..10 {
                if std::fs::remove_dir_all(&self.profile).is_ok() || !self.profile.exists() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

/// Chromium `RESULT_CODE_PROFILE_IN_USE`: another browser process is still holding `--user-data-dir`.
const CHROMIUM_EXIT_PROFILE_IN_USE: i32 = 21;

enum MonitorResult {
    Outcome(LoginOutcome),
    RetryableStartupExit(std::process::ExitStatus),
}

fn should_retry_browser_startup(exit_code: Option<i32>, allow_handoff: bool) -> bool {
    exit_code == Some(CHROMIUM_EXIT_PROFILE_IN_USE) || (allow_handoff && exit_code == Some(0))
}

// Chromium can relaunch or delegate to another process. Allow the new process
// to start listening and tolerate short gaps between page targets.
fn browser_gone(
    missing_since: &mut Option<Instant>,
    launcher_exited: bool,
    responding: bool,
    now: Instant,
) -> bool {
    if !launcher_exited || responding {
        *missing_since = None;
        return false;
    }
    now.duration_since(*missing_since.get_or_insert(now)) >= Duration::from_secs(2)
}

#[cfg(not(target_os = "android"))]
#[allow(clippy::too_many_arguments)]
fn launch_and_monitor_browser(
    browser: &Path,
    profile: &Path,
    cookie_file: &Path,
    login_url: &str,
    silent: bool,
    creds: Option<&SavedCredentials>,
    creds_rx: Option<&std::sync::mpsc::Receiver<Option<SavedCredentials>>>,
    fail_on_invalid_creds: bool,
    cancel: Option<&AtomicBool>,
    on_mfa: Option<&MfaPrompt>,
    remove_profile_on_drop: bool,
) -> Result<MonitorResult> {
    crate::api::private_dir(profile)?;
    #[cfg(not(target_os = "windows"))]
    cleanup_stale_auth_browsers(profile);

    let port = pick_free_port()?;
    let mut cmd = Command::new(browser);
    cmd.arg(format!("--user-data-dir={}", profile.display()))
        .arg(format!("--remote-debugging-port={port}"))
        .arg("--remote-debugging-address=127.0.0.1")
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-default-apps")
        .arg("--disable-extensions")
        .arg("--disable-background-mode")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    // On Windows, prevent Microsoft Edge Startup Boost / background services from keeping
    // `msedge.exe` alive after the sign-in window closes and locking `auth-profile`.
    #[cfg(target_os = "windows")]
    cmd.arg("--disable-features=msEdgeStartupBoost")
        .arg("--no-service-autorun");

    // Let Chromium choose the platform credential store in both login modes.
    if silent {
        // Start on about:blank so we can clear stale Brightspace session cookies via the
        // page target's Network.deleteCookies before navigating to LearningZone SSO.
        cmd.arg("--headless=new").arg("about:blank");
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
    } else {
        cmd.arg(format!("--app={login_url}"))
            .arg("--window-size=540,760");
        #[cfg(target_os = "linux")]
        cmd.arg("--class=rustzone-auth");
    }

    let child = cmd
        .spawn()
        .with_context(|| format!("Failed to launch {}", browser.display()))?;
    let mut guard = BrowserGuard {
        #[cfg(target_os = "windows")]
        job: browser_job(&child),
        child,
        port,
        profile: profile.to_path_buf(),
        remove_profile_on_drop,
    };

    let result = monitor_cdp_for_cookies(
        &mut guard.child,
        port,
        cookie_file,
        login_url,
        silent,
        creds,
        creds_rx,
        fail_on_invalid_creds,
        cancel,
        on_mfa,
    );
    #[cfg(target_os = "windows")]
    if matches!(result, Ok(MonitorResult::RetryableStartupExit(_))) {
        // Legacy orphan or an existing profile lock: fall back to profile-specific cleanup.
        guard.job.take();
    }
    // Finish profile cleanup while the caller still holds LOGIN_IO.
    drop(guard);
    result
}

/// Launches Chromium against LearningZone SSO (`idpedir.dmu.ac.uk` + Microsoft Entra ID + MFA),
/// watches localhost CDP for live Brightspace session cookies, validates them, saves them atomically
/// to `cookie_file` (`0600`), and cleanly closes the Chromium window so Microsoft "Stay signed in"
/// persists in `auth-profile`.
///
/// If DMU credentials are stored in the system keyring (`secret-tool`), automatically fills
/// `idpedir.dmu.ac.uk` (at most once per attempt to avoid account lockouts) and accepts
/// Microsoft's "Stay signed in?" prompt.
///
/// When `silent` is true, runs `--headless=new` without showing a window and fails fast if
/// interactive input (e.g. MFA) is required.
pub fn browser_login(cookie_file: &Path, silent: bool) -> Result<LoginOutcome> {
    let options = if silent {
        LoginOptions::silent()
    } else {
        LoginOptions::interactive()
    };
    Ok(browser_login_with_options(cookie_file, options)?.outcome)
}

pub fn browser_login_with_options(
    cookie_file: &Path,
    mut options: LoginOptions,
) -> Result<LoginReport> {
    let _login = LOGIN_IO.lock().unwrap_or_else(|e| e.into_inner());
    if options
        .cancel
        .as_ref()
        .is_some_and(|flag| flag.load(Ordering::Relaxed))
    {
        return Ok(LoginOutcome::Cancelled.into());
    }
    let wants_saved = options.use_saved_credentials && options.credentials_override.is_none();
    let rejected = wants_saved && saved_login_rejected();
    if rejected {
        options.use_saved_credentials = false;
    }
    let silent = options.silent;
    let mut report = run_login(cookie_file, options)?;
    if wants_saved {
        if rejected && silent {
            report.outcome = explain_rejected_login(report.outcome);
        } else if report.outcome == LoginOutcome::InvalidCredentials {
            mark_saved_login_rejected();
        }
    }
    Ok(report)
}

/// The browser session could not sign in without the password, and the saved one is known to
/// be wrong. Ask for a new one rather than opening a window.
fn explain_rejected_login(outcome: LoginOutcome) -> LoginOutcome {
    match outcome {
        LoginOutcome::NeedsInteractive(reason)
            if reason == KEYRING_UNAVAILABLE || reason == NO_SAVED_LOGIN =>
        {
            LoginOutcome::InvalidCredentials
        }
        other => other,
    }
}

fn run_login(cookie_file: &Path, options: LoginOptions) -> Result<LoginReport> {
    #[cfg(target_os = "android")]
    {
        use crate::android_bridge::WebLoginOutcome;
        let login_url = crate::instance::login().to_owned();
        let use_saved = crate::instance::dmu() && options.use_saved_credentials;
        // Typed credentials stay in memory. They reach the Keystore only after they work.
        let supplied = match &options.credentials_override {
            Some(creds) if crate::instance::dmu() => {
                zeroize::Zeroizing::new(serde_json::to_string(creds)?)
            }
            _ => Default::default(),
        };
        let cancelled = || {
            options
                .cancel
                .as_ref()
                .is_some_and(|flag| flag.load(Ordering::Relaxed))
        };
        if options.silent
            && !has_saved_profile()
            && supplied.is_empty()
            && (!use_saved || load_credentials().is_none())
        {
            return Ok(LoginOutcome::NeedsInteractive(NO_SAVED_LOGIN.into()).into());
        }
        let result = if options.silent {
            crate::android_bridge::silent_webview_login(
                &login_url,
                Duration::from_secs(if options.on_mfa.is_some() { 170 } else { 45 }),
                use_saved,
                &supplied,
                options.on_mfa.clone(),
                options.cancel.as_deref(),
            )
        } else {
            crate::android_bridge::webview_login(
                &login_url,
                Duration::from_secs(300),
                use_saved,
                &supplied,
                options.cancel.as_deref(),
            )
        };
        if cancelled() {
            return Ok(LoginOutcome::Cancelled.into());
        }
        let outcome = match result? {
            WebLoginOutcome::Cookie(cookie_header) => {
                let agent = crate::api::network::shared_agent();
                if verify_cookie_live_with(agent, &cookie_header, &cancelled) {
                    if cancelled() {
                        return Ok(LoginOutcome::Cancelled.into());
                    }
                    cache::save_cookie_atomic(cookie_file, &cookie_header)?;
                    LoginOutcome::SignedIn
                } else if options.silent {
                    LoginOutcome::NeedsInteractive("captured session was not accepted".into())
                } else {
                    bail!("Captured Android WebView cookies were not accepted by LearningZone.");
                }
            }
            WebLoginOutcome::InvalidCredentials => LoginOutcome::InvalidCredentials,
            WebLoginOutcome::MfaRequired => LoginOutcome::MfaRequired,
            WebLoginOutcome::Offline => LoginOutcome::Offline,
            WebLoginOutcome::NeedsInteractive(reason) => LoginOutcome::NeedsInteractive(reason),
        };
        return Ok(report_with_saved_override(outcome, &options));
    }

    #[cfg(not(target_os = "android"))]
    {
        let browser = find_chromium().context(
            "No Chromium-based browser found (chromium, google-chrome, brave). Use Paste Cookie instead.",
        )?;
        let profile = auth_profile_dir();
        let mut async_creds_rx = None;
        let creds = if options.credentials_override.is_some() {
            options.credentials_override.clone()
        } else if options.use_saved_credentials {
            if profile.is_dir() {
                // Overlap keyring lookup (secret-tool / Keychain) with Chromium startup.
                let (tx, rx) = std::sync::mpsc::sync_channel(1);
                std::thread::spawn(move || {
                    let _ = tx.send(load_credentials());
                });
                async_creds_rx = Some(rx);
                None
            } else {
                load_credentials()
            }
        } else {
            None
        };
        if options.silent && !profile.is_dir() && creds.is_none() {
            return Ok(LoginOutcome::NeedsInteractive(NO_SAVED_LOGIN.into()).into());
        }
        let fail_on_invalid_creds = options.silent || options.credentials_override.is_some();
        let cancel = options.cancel.as_deref();
        let login_url = crate::instance::login().to_owned();

        let outcome = match launch_and_monitor_browser(
            &browser,
            &profile,
            cookie_file,
            &login_url,
            options.silent,
            creds.as_ref(),
            async_creds_rx.as_ref(),
            fail_on_invalid_creds,
            cancel,
            options.on_mfa.as_ref(),
            false,
        )? {
            MonitorResult::Outcome(outcome) => outcome,
            MonitorResult::RetryableStartupExit(status) => {
                if options.silent {
                    LoginOutcome::NeedsInteractive(format!(
                        "headless browser exited during startup ({status})"
                    ))
                } else {
                    // On Windows and macOS, Chromium can hand off the launch to an existing browser
                    // for this profile and exit successfully, leaving our debug port unopened.
                    // An isolated profile also avoids an explicit profile-in-use error.
                    let nonce = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.as_millis())
                        .unwrap_or(0);
                    let fallback_profile = cache::state_dir()
                        .join(format!("auth-profile-tmp-{}-{nonce}", std::process::id()));
                    let fallback_creds = creds.or_else(|| {
                        async_creds_rx
                            .take()
                            .and_then(|rx| rx.recv().ok().flatten())
                    });
                    match launch_and_monitor_browser(
                        &browser,
                        &fallback_profile,
                        cookie_file,
                        &login_url,
                        false,
                        fallback_creds.as_ref(),
                        None,
                        fail_on_invalid_creds,
                        cancel,
                        options.on_mfa.as_ref(),
                        true,
                    )? {
                        MonitorResult::Outcome(outcome) => outcome,
                        MonitorResult::RetryableStartupExit(status) => {
                            bail!(
                                "The sign-in browser exited before connecting, even with a temporary profile ({status})."
                            )
                        }
                    }
                }
            }
        };

        Ok(report_with_saved_override(outcome, &options))
    }
}

/// Saves typed credentials once they have signed in successfully, when asked to.
fn report_with_saved_override(outcome: LoginOutcome, options: &LoginOptions) -> LoginReport {
    let mut report = LoginReport::from(outcome);
    if report.outcome == LoginOutcome::SignedIn
        && options.persist_override
        && crate::instance::dmu()
        && let Some(creds) = &options.credentials_override
    {
        match save_credentials(&creds.username, &creds.password) {
            Ok(()) => report.credentials_saved = true,
            Err(e) => report.keyring_warning = Some(e.to_string()),
        }
    }
    report
}

fn pick_free_port() -> Result<u16> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    Ok(listener.local_addr()?.port())
}

#[derive(Deserialize)]
struct CdpVersion {
    #[serde(rename = "webSocketDebuggerUrl")]
    ws_url: String,
}

#[derive(Deserialize)]
struct CdpTarget {
    #[serde(rename = "type")]
    target_type: String,
    url: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    ws_url: Option<String>,
}

#[derive(Deserialize)]
struct CdpCookie {
    name: String,
    value: String,
    domain: String,
}

#[derive(Default)]
struct AutofillState {
    clicked_lz_sso: bool,
    visited_idp: bool,
    idp_finished: bool,
    submitted_at: Option<Instant>,
    ms_email_attempts: u8,
    ms_email_last_at: Option<Instant>,
    submitted_ms_pass: bool,
    kmsi_attempts: u8,
    kmsi_last_at: Option<Instant>,
    tile_attempts: u8,
    tile_last_at: Option<Instant>,
    idp_seen_without_creds_at: Option<Instant>,
    mfa_since: Option<Instant>,
    mfa_code: Option<String>,
}

/// How long a silent sign-in waits for an Authenticator approval.
const MFA_WAIT: Duration = Duration::from_secs(90);

/// The number in an "mfa-push:42" page result. It is shown to the user, so only digits pass.
fn mfa_push_code(result: &str) -> Option<String> {
    let code = result.strip_prefix("mfa-push:")?;
    Some(code.chars().filter(char::is_ascii_digit).take(6).collect())
}

fn dmu_short_username(raw: &str) -> String {
    let trimmed = raw.trim();
    trimmed.split('@').next().unwrap_or(trimmed).to_owned()
}

fn dmu_microsoft_upn(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.contains('@') {
        trimmed.to_owned()
    } else {
        format!("{trimmed}@my365.dmu.ac.uk")
    }
}

enum PageAction {
    Continue,
    MfaRequired,
    NeedsInteractive(String),
    InvalidCredentials,
}

fn pick_auth_page(targets: Vec<CdpTarget>) -> Option<CdpTarget> {
    let mut pages: Vec<CdpTarget> = targets
        .into_iter()
        .filter(|t| t.target_type == "page" && t.ws_url.is_some())
        .collect();
    if let Some(ix) = pages.iter().position(|t| {
        let u = t.url.to_ascii_lowercase();
        u.contains(crate::instance::host())
            || u.contains("idpedir.dmu.ac.uk")
            || u.contains("login.microsoftonline.com")
    }) {
        Some(pages.swap_remove(ix))
    } else {
        pages.into_iter().next()
    }
}

fn is_auth_bounce_url(page_url: &str) -> bool {
    if page_url.is_empty() || page_url == "about:blank" {
        return true;
    }
    let Ok(parsed) = Url::parse(page_url) else {
        return false;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();
    host == "login.microsoftonline.com"
        || host == "idpedir.dmu.ac.uk"
        || path.contains("/d2l/login")
        || path.contains("/d2l/lp/auth/saml/")
}

#[allow(clippy::too_many_arguments)]
fn monitor_cdp_for_cookies(
    child: &mut Child,
    port: u16,
    cookie_file: &Path,
    login_url: &str,
    silent: bool,
    creds: Option<&SavedCredentials>,
    creds_rx: Option<&std::sync::mpsc::Receiver<Option<SavedCredentials>>>,
    fail_on_invalid_creds: bool,
    cancel: Option<&AtomicBool>,
    on_mfa: Option<&MfaPrompt>,
) -> Result<MonitorResult> {
    // Only for the browser on this computer, so never through a proxy.
    let agent: ureq::Agent = crate::api::network::agent_config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_secs(2)))
        .http_status_as_error(false)
        .build()
        .into();
    let verify_agent = crate::api::network::shared_agent();

    let version_url = format!("http://127.0.0.1:{port}/json/version");
    let list_url = format!("http://127.0.0.1:{port}/json/list");
    let start = Instant::now();
    let mut missing_since = None;
    let ws_url = loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Ok(MonitorResult::Outcome(LoginOutcome::Cancelled));
        }
        if let Ok(mut resp) = agent.get(&version_url).call()
            && resp.status().as_u16() == 200
            && let Ok(ver) = resp.body_mut().read_json::<CdpVersion>()
        {
            break ver.ws_url;
        }
        if let Some(status) = child.try_wait()?
            && (status.code() != Some(0)
                || browser_gone(&mut missing_since, true, false, Instant::now())
                || start.elapsed() > Duration::from_secs(12))
        {
            if should_retry_browser_startup(
                status.code(),
                cfg!(any(target_os = "windows", target_os = "macos")),
            ) {
                return Ok(MonitorResult::RetryableStartupExit(status));
            }
            if silent {
                return Ok(MonitorResult::Outcome(LoginOutcome::NeedsInteractive(
                    format!("headless browser exited early ({status})"),
                )));
            }
            bail!("Sign-in window closed before login completed ({status}).");
        }
        if start.elapsed() > Duration::from_secs(12) {
            if silent {
                return Ok(MonitorResult::Outcome(LoginOutcome::NeedsInteractive(
                    "headless browser startup timed out".into(),
                )));
            }
            bail!("Timed out waiting for the sign-in browser to start.");
        }
        std::thread::sleep(Duration::from_millis(50));
    };

    missing_since = None;
    let mut ws = CdpSocket::connect(&ws_url)?;
    let timeout = if silent {
        Duration::from_secs(45)
    } else {
        Duration::from_secs(300)
    };
    let poll_start = Instant::now();
    let mut req_id = 1u64;
    let mut page_req_id = 100u64;
    let mut last_tested_cookie = String::new();
    let mut last_tested_at: Option<Instant> = None;
    let mut autofill = AutofillState::default();
    let mut cached_page_ws: Option<(String, CdpSocket)> = None;
    let mut resolved_creds: Option<SavedCredentials> = None;
    let mut creds_done = creds.is_some() || creds_rx.is_none();

    // On silent re-auth, we launched on about:blank. Connect to the page target, delete only
    // stale Brightspace session cookies via Network.deleteCookies (keeping Microsoft Entra ID
    // persistent MFA/KMSI cookies intact), and then navigate to LearningZone SSO.
    if silent {
        let mut navigated = false;
        let prep_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < prep_deadline {
            if let Ok(mut resp) = agent.get(&list_url).call()
                && resp.status().as_u16() == 200
                && let Ok(targets) = resp.body_mut().read_json::<Vec<CdpTarget>>()
                && let Some(page) = pick_auth_page(targets)
                && let Some(page_ws_url) = page.ws_url
                && let Ok(mut page_ws) = CdpSocket::connect(&page_ws_url)
            {
                let _ = page_ws.delete_learningzone_session_cookies(&mut page_req_id);
                if page_ws
                    .navigate(&mut page_req_id, login_url)
                    .is_ok_and(|ok| !ok)
                {
                    let _ = ws.close_browser(&mut req_id);
                    return Ok(MonitorResult::Outcome(LoginOutcome::Offline));
                }
                cached_page_ws = Some((page_ws_url, page_ws));
                navigated = true;
                break;
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        if !navigated {
            return Ok(MonitorResult::Outcome(LoginOutcome::NeedsInteractive(
                "could not initialize headless login page".into(),
            )));
        }
    }

    loop {
        if cancel.is_some_and(|c| c.load(Ordering::Relaxed)) {
            let _ = ws.close_browser(&mut req_id);
            return Ok(MonitorResult::Outcome(LoginOutcome::Cancelled));
        }
        let timed_out = match autofill.mfa_since {
            // Leave time for the redirects that follow an approval.
            Some(since) if silent => since.elapsed() > MFA_WAIT + Duration::from_secs(30),
            _ => poll_start.elapsed() > timeout,
        };
        if timed_out {
            if silent {
                return Ok(MonitorResult::Outcome(LoginOutcome::NeedsInteractive(
                    "silent sign-in timed out".into(),
                )));
            }
            bail!("Sign-in timed out after 5 minutes.");
        }

        if !creds_done && let Some(rx) = creds_rx {
            match rx.try_recv() {
                Ok(loaded) => {
                    resolved_creds = loaded;
                    creds_done = true;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    creds_done = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {}
            }
        }
        let active_creds = creds.or(resolved_creds.as_ref());

        // Inspect active page first so we know whether Chromium is still bouncing through
        // /d2l/login, Microsoft Entra ID, or idpedir.dmu.ac.uk (avoiding wasteful pre-auth
        // cookie verification HTTP round-trips that stall autofill/KMSI clicks).
        let active_page = agent
            .get(&list_url)
            .call()
            .ok()
            .filter(|r| r.status().as_u16() == 200)
            .and_then(|mut r| r.body_mut().read_json::<Vec<CdpTarget>>().ok())
            .and_then(pick_auth_page);

        if browser_gone(
            &mut missing_since,
            child.try_wait()?.is_some(),
            active_page.is_some(),
            Instant::now(),
        ) {
            if silent {
                return Ok(MonitorResult::Outcome(LoginOutcome::NeedsInteractive(
                    "headless browser closed unexpectedly".into(),
                )));
            }
            bail!("Sign-in window was closed before login finished.");
        }
        let on_auth_bounce = active_page
            .as_ref()
            .is_some_and(|p| is_auth_bounce_url(&p.url));

        if !on_auth_bounce || poll_start.elapsed() >= Duration::from_secs(12) {
            if let Ok(cookies) = ws.get_cookies(&mut req_id) {
                if let Some(header) = build_learningzone_cookie_header(&cookies) {
                    let should_test = header != last_tested_cookie
                        || last_tested_at.is_none_or(|at| at.elapsed() >= Duration::from_secs(10));
                    if should_test {
                        last_tested_cookie = header.clone();
                        last_tested_at = Some(Instant::now());
                        let cancelled = || cancel.is_some_and(|v| v.load(Ordering::Relaxed));
                        if verify_cookie_live_with(verify_agent, &header, &cancelled) {
                            if cancelled() {
                                return Ok(MonitorResult::Outcome(LoginOutcome::Cancelled));
                            }
                            cache::save_cookie_atomic(cookie_file, &header)?;
                            let _ = ws.close_browser(&mut req_id);
                            return Ok(MonitorResult::Outcome(LoginOutcome::SignedIn));
                        }
                    }
                }
            } else if let Ok(reconnected) = CdpSocket::connect(&ws_url) {
                ws = reconnected;
            }
        }

        // Inspect active page for DMU IdP autofill, Microsoft KMSI, or fast-fail on MFA.
        if let Some(page) = active_page
            && let Some(page_ws_url) = page.ws_url
        {
            // Only treat credentials as missing on idpedir once the background keyring lookup finishes.
            let step_silent = silent && creds_done;
            match handle_page_step(
                &page.url,
                &page_ws_url,
                &mut cached_page_ws,
                &mut page_req_id,
                step_silent,
                fail_on_invalid_creds,
                active_creds,
                on_mfa,
                &mut autofill,
            ) {
                PageAction::Continue => {}
                PageAction::MfaRequired => {
                    let _ = ws.close_browser(&mut req_id);
                    return Ok(MonitorResult::Outcome(LoginOutcome::MfaRequired));
                }
                PageAction::NeedsInteractive(reason) => {
                    let _ = ws.close_browser(&mut req_id);
                    return Ok(MonitorResult::Outcome(LoginOutcome::NeedsInteractive(
                        reason,
                    )));
                }
                PageAction::InvalidCredentials => {
                    let _ = ws.close_browser(&mut req_id);
                    return Ok(MonitorResult::Outcome(LoginOutcome::InvalidCredentials));
                }
            }
        }

        let sleep_ms = if start.elapsed() < Duration::from_secs(10) {
            120
        } else {
            300
        };
        std::thread::sleep(Duration::from_millis(sleep_ms));
    }
}

fn eval_on_page(
    page_ws_url: &str,
    cached: &mut Option<(String, CdpSocket)>,
    req_id: &mut u64,
    js: &str,
) -> Option<serde_json::Value> {
    let need_connect = cached.as_ref().is_none_or(|(url, _)| url != page_ws_url);
    if need_connect {
        let sock = CdpSocket::connect(page_ws_url).ok()?;
        *cached = Some((page_ws_url.to_owned(), sock));
    }
    if let Some((_, sock)) = cached.as_mut()
        && let Ok(val) = sock.eval_js(req_id, js)
    {
        return Some(val);
    }
    // Reconnect once if the cached socket was dropped during navigation.
    *cached = None;
    let mut sock = CdpSocket::connect(page_ws_url).ok()?;
    let val = sock.eval_js(req_id, js).ok()?;
    *cached = Some((page_ws_url.to_owned(), sock));
    Some(val)
}

#[allow(clippy::too_many_arguments)]
fn handle_page_step(
    page_url: &str,
    page_ws_url: &str,
    cached_ws: &mut Option<(String, CdpSocket)>,
    req_id: &mut u64,
    silent: bool,
    fail_on_invalid_creds: bool,
    creds: Option<&SavedCredentials>,
    on_mfa: Option<&MfaPrompt>,
    state: &mut AutofillState,
) -> PageAction {
    if !crate::instance::dmu() {
        return PageAction::Continue;
    }
    let Ok(parsed) = Url::parse(page_url) else {
        return PageAction::Continue;
    };
    let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
    let path = parsed.path().to_ascii_lowercase();

    // 0. Brightspace login landing page — click SSO link if Brightspace didn't auto-redirect.
    if host == "learningzone.dmu.ac.uk" && path.contains("/d2l/login") && !state.clicked_lz_sso {
        let js = r#"(() => {
            if (document.readyState === 'loading') return 'loading';
            const link = document.querySelector('a[href*="saml"], a[href*="shibboleth"], a[href*="microsoftonline"], a[href*="idpedir"], .d2l-login-saml a, .d2l-login-saml button');
            if (link) { link.click(); return 'clicked'; }
            return 'none';
        })()"#;
        if let Some(val) = eval_on_page(page_ws_url, cached_ws, req_id, js)
            && val.as_str() == Some("clicked")
        {
            state.clicked_lz_sso = true;
        }
        return PageAction::Continue;
    }

    if host == "idpedir.dmu.ac.uk" {
        state.visited_idp = true;
        let Some(creds) = creds else {
            if silent {
                let first = state
                    .idp_seen_without_creds_at
                    .get_or_insert_with(Instant::now);
                if first.elapsed() > Duration::from_millis(1800) {
                    return PageAction::NeedsInteractive(KEYRING_UNAVAILABLE.into());
                }
            }
            return PageAction::Continue;
        };

        // A slow federation redirect can leave the original form visible.
        // Never submit it twice during the same sign-in.
        if !state.idp_finished && state.submitted_at.is_none() {
            let short_user = dmu_short_username(&creds.username);
            let Ok(user_json) = serde_json::to_string(&short_user) else {
                return PageAction::Continue;
            };
            let Ok(pass_json) = serde_json::to_string(&creds.password) else {
                return PageAction::Continue;
            };
            let js = format!(
                r#"(() => {{
                    if (location.origin !== 'https://idpedir.dmu.ac.uk') return 'wrong-origin';
                    if (document.readyState === 'loading') return 'loading';
                    const u = document.querySelector('#Ecom_User_ID, input[name="Ecom_User_ID"]');
                    const p = document.querySelector('#Ecom_Password, input[name="Ecom_Password"]');
                    if (!u || !p) return 'no-form';
                    if (typeof window.submitForm !== 'function' && document.readyState !== 'complete') return 'loading';
                    const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
                    const setVal = (el, v) => {{
                        el.focus();
                        if (setter) setter.call(el, v); else el.value = v;
                        el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                        el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                    }};
                    setVal(u, {user_json});
                    setVal(p, {pass_json});
                    // NetIQ Access Manager uses a <span> (#loginButton2) bound via jQuery to submitForm().
                    // Calling submitForm() directly avoids missing the jQuery click handler race.
                    if (typeof window.submitForm === 'function') {{
                        window.submitForm();
                        return 'submitted';
                    }}
                    const btn = document.querySelector('#loginButton2, input[type="submit"], button[type="submit"], .btn-primary');
                    if (btn) {{ btn.click(); return 'submitted'; }}
                    const form = u.form || document.querySelector('#IDPLogin') || document.forms[0];
                    if (form) {{ form.submit(); return 'submitted'; }}
                    return 'no-submit';
                }})()"#
            );
            if let Some(val) = eval_on_page(page_ws_url, cached_ws, req_id, &js)
                && val.as_str() == Some("submitted")
            {
                state.submitted_at = Some(Instant::now());
            }
        } else if !state.idp_finished
            && let Some(at) = state.submitted_at
            && at.elapsed() > Duration::from_millis(2500)
        {
            // Still on idpedir.dmu.ac.uk after submitting: only flag invalid credentials when
            // an actual error message is rendered. Never resubmit to avoid locking out the account.
            let js = r#"(() => {
                if (document.readyState === 'loading') return 'waiting';
                const text = (document.body && document.body.innerText || '').toLowerCase();
                const hasError = text.includes('failed') || text.includes('invalid') || text.includes('incorrect') || text.includes('denied') || text.includes('locked');
                const p = document.querySelector('#Ecom_Password, input[name="Ecom_Password"]');
                if (hasError && p) return 'invalid';
                return 'waiting';
            })()"#;
            if let Some(val) = eval_on_page(page_ws_url, cached_ws, req_id, js)
                && val.as_str() == Some("invalid")
            {
                state.idp_finished = true;
                state.submitted_ms_pass = true;
                if fail_on_invalid_creds {
                    return PageAction::InvalidCredentials;
                }
                mark_saved_login_rejected();
            }
        }
        return PageAction::Continue;
    }

    if host == "login.microsoftonline.com" {
        let retry_ready = |attempts: u8, max: u8, last: Option<Instant>| {
            attempts < max && last.is_none_or(|t| t.elapsed() > Duration::from_secs(3))
        };
        let click_kmsi = retry_ready(state.kmsi_attempts, 2, state.kmsi_last_at);
        // After federation, let Microsoft process the DMU response and handle MFA.
        let creds = creds.filter(|_| !state.visited_idp);
        let click_tile =
            !state.visited_idp && retry_ready(state.tile_attempts, 2, state.tile_last_at);
        let fill_email =
            creds.is_some() && retry_ready(state.ms_email_attempts, 2, state.ms_email_last_at);
        let fill_pass = !state.submitted_ms_pass && creds.is_some();
        let user_hint = creds
            .map(|c| {
                serde_json::to_string(&dmu_short_username(&c.username))
                    .unwrap_or_else(|_| "\"\"".into())
            })
            .unwrap_or_else(|| "\"\"".into());
        let upn_json = creds
            .map(|c| {
                serde_json::to_string(&dmu_microsoft_upn(&c.username))
                    .unwrap_or_else(|_| "\"\"".into())
            })
            .unwrap_or_else(|| "\"\"".into());
        let pass_json = creds
            .map(|c| serde_json::to_string(&c.password).unwrap_or_else(|_| "\"\"".into()))
            .unwrap_or_else(|| "\"\"".into());

        let js = format!(
            r#"(() => {{
                if (location.origin !== 'https://login.microsoftonline.com') return 'wrong-origin';
                if (document.readyState === 'loading') return 'loading';
                const isVisible = el => {{
                    if (!el) return false;
                    const s = window.getComputedStyle(el);
                    if (s.display === 'none' || s.visibility === 'hidden' || s.opacity === '0') return false;
                    const r = el.getBoundingClientRect();
                    return r.width > 0 && r.height > 0;
                }};
                const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set;
                const setVal = (el, v) => {{
                    el.focus();
                    if (setter) setter.call(el, v); else el.value = v;
                    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
                    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
                    el.dispatchEvent(new Event('blur', {{ bubbles: true }}));
                }};
                const text = (document.body && document.body.innerText || '');
                const lower = text.toLowerCase();
                const yesBtn = document.querySelector('#idSIButton9');

                // Leave visible MFA challenges to the user before trying any clicks.
                const mfaSelectors = ['#idDiv_SAOTCAS_Title', '#idRichContext_DisplaySign', '#idTxtBx_SAOTCC_OTC', '#idDiv_SAOTCS_Title', '#idDiv_SAOTCC_Description'];
                const hasVisibleMfaEl = mfaSelectors.some(sel => isVisible(document.querySelector(sel)));
                const headingText = Array.from(document.querySelectorAll('#loginHeader, h1, [role="heading"]'))
                    .filter(isVisible)
                    .map(el => (el.innerText || '').toLowerCase())
                    .join(' ');
                if (['#idDiv_SAASTO_Title', '#idDiv_SAASDS_Title'].some(sel => isVisible(document.querySelector(sel)))) return 'mfa';
                // An Authenticator request can be approved without touching this page.
                const number = document.querySelector('#idRichContext_DisplaySign');
                if (isVisible(number) || isVisible(document.querySelector('#idDiv_SAOTCAS_Title'))) {{
                    return 'mfa-push:' + (isVisible(number) ? number.innerText.trim() : '');
                }}
                if (hasVisibleMfaEl || headingText.includes('approve sign in') || headingText.includes('enter code') || headingText.includes('verify your identity')) {{
                    return 'mfa';
                }}

                // 1. "Stay signed in?" (KMSI) prompt — always accept so MFA stays remembered.
                const kmsiBox = document.querySelector('#KmsiCheckboxField');
                if ({click_kmsi} && isVisible(yesBtn) && (isVisible(kmsiBox) || lower.includes('stay signed in'))) {{
                    if (kmsiBox && isVisible(kmsiBox) && !kmsiBox.checked) kmsiBox.click();
                    yesBtn.click();
                    return 'kmsi-clicked';
                }}

                if ({visited_idp}) return 'waiting';

                // 2. Account picker tile (specific tile selectors only — never bare [data-test-id]).
                if ({click_tile}) {{
                    const tiles = Array.from(document.querySelectorAll('.table[role="button"], div.tile[data-test-id], [data-test-id][role="button"], .tile-container [role="button"]'))
                        .filter(t => t.id !== 'otherTile' && !(t.innerText || '').toLowerCase().includes('use another account') && isVisible(t));
                    const hint = ({user_hint}).toLowerCase();
                    let match = hint ? tiles.find(t => (t.innerText || '').toLowerCase().includes(hint)) : null;
                    if (!match && tiles.length === 1) {{
                        match = tiles[0];
                    }}
                    if (match) {{ match.click(); return 'tile-clicked'; }}
                }}

                // 3. Microsoft email / UPN input (#i0116)
                if ({fill_email}) {{
                    const email = document.querySelector('#i0116, input[name="loginfmt"]');
                    if (isVisible(email) && isVisible(yesBtn)) {{
                        setVal(email, {upn_json});
                        setTimeout(() => {{ if (isVisible(yesBtn)) yesBtn.click(); }}, 80);
                        return 'email-submitted';
                    }}
                }}

                // 4. Microsoft password input (#i0118) if not redirected to idpedir
                if ({fill_pass}) {{
                    const pass = document.querySelector('#i0118, input[name="passwd"]');
                    if (isVisible(pass) && isVisible(yesBtn)) {{
                        setVal(pass, {pass_json});
                        setTimeout(() => {{ if (isVisible(yesBtn)) yesBtn.click(); }}, 80);
                        return 'pass-submitted';
                    }}
                }}

                // 4b. Microsoft password error after autofill
                const passErr = document.querySelector('#passwordError');
                if (isVisible(passErr)) {{
                    return 'ms-invalid';
                }}

                return 'waiting';
            }})()"#,
            visited_idp = state.visited_idp,
        );

        if let Some(val) = eval_on_page(page_ws_url, cached_ws, req_id, &js) {
            match val.as_str() {
                Some("kmsi-clicked") => {
                    state.kmsi_attempts += 1;
                    state.kmsi_last_at = Some(Instant::now());
                }
                Some("tile-clicked") => {
                    state.tile_attempts += 1;
                    state.tile_last_at = Some(Instant::now());
                }
                Some("email-submitted") => {
                    state.ms_email_attempts += 1;
                    state.ms_email_last_at = Some(Instant::now());
                }
                Some("pass-submitted") => {
                    state.submitted_ms_pass = true;
                }
                Some("ms-invalid") if state.submitted_ms_pass => {
                    let already_rejected = state.idp_finished;
                    state.idp_finished = true;
                    if fail_on_invalid_creds {
                        return PageAction::InvalidCredentials;
                    }
                    // Reported on every poll while the error is visible.
                    if !already_rejected {
                        mark_saved_login_rejected();
                    }
                }
                Some(result) if result.starts_with("mfa-push:") => {
                    let code = mfa_push_code(result);
                    if let Some(show) = on_mfa
                        && code != state.mfa_code
                    {
                        show(code.as_deref().unwrap_or_default());
                        state.mfa_code = code;
                    }
                    let since = state.mfa_since.get_or_insert_with(Instant::now);
                    if silent && (on_mfa.is_none() || since.elapsed() > MFA_WAIT) {
                        return PageAction::MfaRequired;
                    }
                }
                Some("mfa") if silent => {
                    return PageAction::MfaRequired;
                }
                _ => {}
            }
        }
    }

    PageAction::Continue
}

fn shutdown_browser(child: &mut Child, port: u16) {
    if child.try_wait().ok().flatten().is_some() {
        return;
    }
    // Not every way out of a sign-in has asked the browser to close. Asking twice is harmless.
    let agent: ureq::Agent = crate::api::network::agent_config_builder()
        .proxy(None)
        .timeout_global(Some(Duration::from_millis(500)))
        .http_status_as_error(false)
        .build()
        .into();
    if let Ok(mut resp) = agent
        .get(&format!("http://127.0.0.1:{port}/json/version"))
        .call()
        && let Ok(ver) = resp.body_mut().read_json::<CdpVersion>()
        && let Ok(mut ws) = CdpSocket::connect(&ver.ws_url)
    {
        let mut id = 9999;
        let _ = ws.close_browser(&mut id);
    }
    // Leave enough time to flush the persistent profile and its cookie database to disk.
    let wait_start = Instant::now();
    while wait_start.elapsed() < Duration::from_millis(3500) {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn domain_matches_learningzone(domain: &str) -> bool {
    let d = domain.trim_start_matches('.').to_ascii_lowercase();
    d == crate::instance::host() || (crate::instance::dmu() && d == "dmu.ac.uk")
}

fn build_learningzone_cookie_header(cookies: &[CdpCookie]) -> Option<String> {
    let mut relevant: Vec<&CdpCookie> = cookies
        .iter()
        .filter(|c| domain_matches_learningzone(&c.domain) && !c.name.is_empty())
        .collect();
    // Prefer exact host cookies (`learningzone.dmu.ac.uk`) over broader `.dmu.ac.uk` cookies.
    relevant.sort_by_key(|c| {
        c.domain
            .trim_start_matches('.')
            .eq_ignore_ascii_case("dmu.ac.uk")
    });
    let mut seen = std::collections::HashSet::new();
    let mut deduped = Vec::new();
    for c in relevant {
        if seen.insert(c.name.as_str()) {
            deduped.push(c);
        }
    }
    let has_session = deduped
        .iter()
        .any(|c| c.name == "d2lSessionVal" || c.name == "d2lSecureSessionVal");
    if !has_session {
        return None;
    }
    let header = deduped
        .iter()
        .map(|c| format!("{}={}", c.name, c.value))
        .collect::<Vec<_>>()
        .join("; ");
    (!header.is_empty()).then_some(header)
}

pub(crate) fn verify_cookie_live(cookie_header: &str) -> bool {
    verify_cookie_live_with(crate::api::network::shared_agent(), cookie_header, &|| {
        false
    })
}

/// Verifies a candidate Cookie header against Brightspace's authenticated LP API.
/// Caches tenant API versions across checks and uses a 5s per-request timeout so
/// verification completes in 1 RTT and never stalls the auth polling loop.
fn verify_cookie_live_with(
    agent: &ureq::Agent,
    cookie_header: &str,
    cancelled: &dyn Fn() -> bool,
) -> bool {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Version {
        product_code: String,
        latest_version: String,
    }
    static CACHED_VERSIONS: std::sync::OnceLock<
        std::sync::Mutex<Option<(String, String, String)>>,
    > = std::sync::OnceLock::new();
    let cached = CACHED_VERSIONS
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
        .ok()
        .and_then(|g| {
            g.as_ref()
                .filter(|(host, _, _)| host == crate::instance::host())
                .map(|(_, lp, le)| (lp.clone(), le.clone()))
        });
    let (lp_version, le_version) = if let Some((lp, le)) = cached {
        (Some(lp), Some(le))
    } else {
        let versions = agent
            .get(&format!("{BASE}/d2l/api/versions/"))
            .header("Cookie", cookie_header)
            .header(
                "User-Agent",
                concat!(
                    "RustZone/",
                    env!("CARGO_PKG_VERSION"),
                    " (student desktop client)"
                ),
            )
            .header("Referer", &format!("{BASE}/d2l/home"))
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .call()
            .ok()
            .and_then(|mut r| {
                if r.status().as_u16() == 200 {
                    r.body_mut().read_json::<Vec<Version>>().ok()
                } else {
                    crate::api::drain(r);
                    None
                }
            })
            .unwrap_or_default();
        let find = |code: &str| {
            versions
                .iter()
                .find(|v| v.product_code == code)
                .map(|v| v.latest_version.clone())
        };
        let lp = find("lp");
        let le = find("le");
        if let (Some(lp_s), Some(le_s)) = (&lp, &le)
            && let Ok(mut g) = CACHED_VERSIONS
                .get_or_init(|| std::sync::Mutex::new(None))
                .lock()
        {
            *g = Some((
                crate::instance::host().to_owned(),
                lp_s.clone(),
                le_s.clone(),
            ));
        }
        (lp, le)
    };
    let lp_ver = lp_version.as_deref().unwrap_or("1.46");
    for (idx, path) in [
        format!("{BASE}/d2l/api/lp/{lp_ver}/users/whoami"),
        format!("{BASE}/d2l/api/lp/{lp_ver}/enrollments/myenrollments/?orgUnitTypeId=3"),
    ]
    .into_iter()
    .enumerate()
    {
        if cancelled() {
            return false;
        }
        if let Ok(mut resp) = agent
            .get(&path)
            .header("Cookie", cookie_header)
            .header(
                "User-Agent",
                concat!(
                    "RustZone/",
                    env!("CARGO_PKG_VERSION"),
                    " (student desktop client)"
                ),
            )
            .header("Referer", &format!("{BASE}/d2l/home"))
            .config()
            .timeout_global(Some(Duration::from_secs(5)))
            .build()
            .call()
        {
            let status = resp.status().as_u16();
            if status == 200
                && resp
                    .headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v.to_ascii_lowercase().contains("json"))
            {
                if let Ok(body) = resp.body_mut().read_json::<serde_json::Value>()
                    && body.is_object()
                {
                    if let (Some(lp), Some(le)) = (lp_version.as_deref(), le_version.as_deref()) {
                        let uid = body["Identifier"]
                            .as_u64()
                            .or_else(|| body["Identifier"].as_str()?.parse().ok());
                        crate::api::Client::remember_verified(
                            cookie_header,
                            lp.into(),
                            le.into(),
                            uid,
                        );
                    }
                    return true;
                }
            } else {
                crate::api::drain(resp);
                // If whoami explicitly rejected the cookie (302/401/403), don't waste
                // a second RTT checking myenrollments with the same unauthenticated cookie.
                if idx == 0 && matches!(status, 302 | 303 | 401 | 403) {
                    return false;
                }
            }
        }
    }
    false
}

struct CdpSocket {
    stream: TcpStream,
}

impl CdpSocket {
    fn connect(ws_url: &str) -> Result<Self> {
        let url = Url::parse(ws_url)?;
        let host = url.host_str().context("Missing WS host")?;
        if !matches!(host, "127.0.0.1" | "localhost" | "[::1]" | "::1") {
            anyhow::bail!("Refusing non-loopback CDP WebSocket host: {host}");
        }
        let port = url.port_or_known_default().context("Missing WS port")?;
        let mut path = url.path().to_owned();
        if let Some(q) = url.query() {
            path.push('?');
            path.push_str(q);
        }
        let mut stream = TcpStream::connect((host, port))?;
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        stream.set_write_timeout(Some(Duration::from_secs(3)))?;

        let req = format!(
            "GET {path} HTTP/1.1\r\n\
             Host: {host}:{port}\r\n\
             Upgrade: websocket\r\n\
             Connection: Upgrade\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\
             Sec-WebSocket-Version: 13\r\n\r\n"
        );
        stream.write_all(req.as_bytes())?;
        stream.flush()?;

        let mut header_buf = Vec::with_capacity(512);
        let mut byte = [0u8; 1];
        while !header_buf.ends_with(b"\r\n\r\n") {
            stream.read_exact(&mut byte)?;
            header_buf.push(byte[0]);
            if header_buf.len() > 8192 {
                bail!("CDP WebSocket handshake header too large");
            }
        }
        let header_str = String::from_utf8_lossy(&header_buf);
        if !header_str.starts_with("HTTP/1.1 101") {
            bail!("CDP WebSocket handshake rejected");
        }
        Ok(Self { stream })
    }

    fn send_frame(&mut self, opcode: u8, payload: &[u8]) -> Result<()> {
        let mask_key: [u8; 4] = [0x37, 0xfa, 0x21, 0x3d];
        let mut frame = Vec::with_capacity(14 + payload.len());
        frame.push(0x80 | opcode);
        let len = payload.len();
        if len < 126 {
            frame.push(0x80 | (len as u8));
        } else if len < 65536 {
            frame.push(0x80 | 126);
            frame.extend_from_slice(&(len as u16).to_be_bytes());
        } else {
            frame.push(0x80 | 127);
            frame.extend_from_slice(&(len as u64).to_be_bytes());
        }
        frame.extend_from_slice(&mask_key);
        for (i, &b) in payload.iter().enumerate() {
            frame.push(b ^ mask_key[i % 4]);
        }
        self.stream.write_all(&frame)?;
        self.stream.flush()?;
        Ok(())
    }

    fn recv_text(&mut self) -> Result<String> {
        let mut assembled = Vec::new();
        loop {
            let mut hdr = [0u8; 2];
            self.stream.read_exact(&mut hdr)?;
            let fin = (hdr[0] & 0x80) != 0;
            let opcode = hdr[0] & 0x0f;
            let masked = (hdr[1] & 0x80) != 0;
            let mut len = (hdr[1] & 0x7f) as u64;
            if len == 126 {
                let mut ext = [0u8; 2];
                self.stream.read_exact(&mut ext)?;
                len = u16::from_be_bytes(ext) as u64;
            } else if len == 127 {
                let mut ext = [0u8; 8];
                self.stream.read_exact(&mut ext)?;
                len = u64::from_be_bytes(ext);
            }
            if len > 16 * 1024 * 1024 {
                bail!("CDP WebSocket frame too large");
            }
            let mask = if masked {
                let mut m = [0u8; 4];
                self.stream.read_exact(&mut m)?;
                Some(m)
            } else {
                None
            };
            let mut payload = vec![0u8; len as usize];
            self.stream.read_exact(&mut payload)?;
            if let Some(m) = mask {
                for (i, b) in payload.iter_mut().enumerate() {
                    *b ^= m[i % 4];
                }
            }
            match opcode {
                0x8 => bail!("CDP WebSocket closed"),
                0x9 => {
                    let _ = self.send_frame(0xA, &payload);
                }
                0xA => {}
                0x1 | 0x0 => {
                    if assembled.len() + payload.len() > 16 * 1024 * 1024 {
                        bail!("CDP message too large");
                    }
                    assembled.extend_from_slice(&payload);
                    if fin {
                        return Ok(String::from_utf8(assembled)?);
                    }
                }
                _ => {}
            }
        }
    }

    fn call_with_params(
        &mut self,
        req_id: &mut u64,
        method: &str,
        params: Option<serde_json::Value>,
    ) -> Result<serde_json::Value> {
        let id = *req_id;
        *req_id += 1;
        let payload = match params {
            Some(p) => serde_json::json!({"id": id, "method": method, "params": p}).to_string(),
            None => serde_json::json!({"id": id, "method": method}).to_string(),
        };
        self.send_frame(0x1, payload.as_bytes())?;
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            let text = self.recv_text()?;
            let val: serde_json::Value = serde_json::from_str(&text)?;
            if val.get("id").and_then(|v| v.as_u64()) == Some(id) {
                return Ok(val);
            }
        }
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        bail!("No CDP response for {method}")
    }

    fn call(&mut self, req_id: &mut u64, method: &str) -> Result<serde_json::Value> {
        self.call_with_params(req_id, method, None)
    }

    fn eval_js(&mut self, req_id: &mut u64, expression: &str) -> Result<serde_json::Value> {
        let val = self.call_with_params(
            req_id,
            "Runtime.evaluate",
            Some(serde_json::json!({
                "expression": expression,
                "returnByValue": true
            })),
        )?;
        Ok(val
            .get("result")
            .and_then(|r| r.get("result"))
            .and_then(|r| r.get("value"))
            .cloned()
            .unwrap_or(serde_json::Value::Null))
    }

    fn get_cookies(&mut self, req_id: &mut u64) -> Result<Vec<CdpCookie>> {
        let val = self.call(req_id, "Storage.getCookies")?;
        let cookies = val
            .get("result")
            .and_then(|r| r.get("cookies"))
            .cloned()
            .unwrap_or(serde_json::Value::Array(vec![]));
        Ok(serde_json::from_value(cookies)?)
    }

    fn delete_learningzone_session_cookies(&mut self, req_id: &mut u64) -> Result<()> {
        let origin = crate::instance::origin();
        for name in ["d2lSessionVal", "d2lSecureSessionVal"] {
            let _ = self.call_with_params(
                req_id,
                "Network.deleteCookies",
                Some(serde_json::json!({
                    "name": name,
                    "url": origin
                })),
            );
        }
        Ok(())
    }

    /// Returns false when the browser could not load the page at all.
    fn navigate(&mut self, req_id: &mut u64, url: &str) -> Result<bool> {
        let reply = self.call_with_params(
            req_id,
            "Page.navigate",
            Some(serde_json::json!({ "url": url })),
        )?;
        Ok(!reply["result"]["errorText"]
            .as_str()
            .is_some_and(|e| e.starts_with("net::") && e != "net::ERR_ABORTED"))
    }

    fn close_browser(&mut self, req_id: &mut u64) -> Result<()> {
        let _ = self.call(req_id, "Browser.close");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyring_probe_only_retries_a_miss_during_restore() {
        let mut attempts = 0;
        assert!(probe_saved_credentials(
            true,
            || {
                attempts += 1;
                attempts == 2
            },
            |_| {}
        ));
        assert_eq!(attempts, 2);
        assert!(!probe_saved_credentials(false, || false, |_| panic!()));
        assert!(probe_saved_credentials(true, || true, |_| panic!()));
        assert!(!probe_saved_credentials(true, || false, |_| {}));
    }

    #[test]
    fn launcher_exit_only_ends_login_after_sustained_page_loss() {
        let mut missing = None;
        let now = Instant::now();
        let later = now + Duration::from_secs(3);
        assert!(!browser_gone(&mut missing, true, false, now));
        assert!(!browser_gone(&mut missing, true, true, later));
        assert!(!browser_gone(&mut missing, true, false, later));
        assert!(browser_gone(
            &mut missing,
            true,
            false,
            later + Duration::from_secs(2)
        ));
        assert!(!browser_gone(&mut missing, false, false, later));
    }

    #[test]
    fn retries_clean_startup_exit_on_handoff_platforms() {
        assert!(should_retry_browser_startup(Some(0), true));
        assert!(!should_retry_browser_startup(Some(0), false));
        for handoff in [true, false] {
            assert!(should_retry_browser_startup(Some(21), handoff));
            assert!(!should_retry_browser_startup(Some(1), handoff));
            assert!(!should_retry_browser_startup(None, handoff));
        }
    }

    #[test]
    fn filters_and_formats_learningzone_cookies() {
        let cookies = vec![
            CdpCookie {
                name: "other".into(),
                value: "123".into(),
                domain: "login.microsoftonline.com".into(),
            },
            CdpCookie {
                name: "d2lSessionVal".into(),
                value: "abc".into(),
                domain: "learningzone.dmu.ac.uk".into(),
            },
            CdpCookie {
                name: "d2lSecureSessionVal".into(),
                value: "xyz".into(),
                domain: ".learningzone.dmu.ac.uk".into(),
            },
        ];
        let header = build_learningzone_cookie_header(&cookies).unwrap();
        assert_eq!(header, "d2lSessionVal=abc; d2lSecureSessionVal=xyz");
    }

    #[test]
    fn ignores_cookies_without_d2l_session() {
        let cookies = vec![CdpCookie {
            name: "theme".into(),
            value: "dark".into(),
            domain: "learningzone.dmu.ac.uk".into(),
        }];
        assert!(build_learningzone_cookie_header(&cookies).is_none());
    }

    #[test]
    fn a_rejected_saved_login_asks_for_a_new_password() {
        for reason in [KEYRING_UNAVAILABLE, NO_SAVED_LOGIN] {
            assert_eq!(
                explain_rejected_login(LoginOutcome::NeedsInteractive(reason.into())),
                LoginOutcome::InvalidCredentials
            );
        }
        for other in [
            LoginOutcome::SignedIn,
            LoginOutcome::Offline,
            LoginOutcome::NeedsInteractive("silent sign-in timed out".into()),
        ] {
            assert_eq!(explain_rejected_login(other.clone()), other);
        }
    }

    #[test]
    fn mfa_number_is_digits_only() {
        assert_eq!(mfa_push_code("mfa-push:42").as_deref(), Some("42"));
        assert_eq!(mfa_push_code("mfa-push:").as_deref(), Some(""));
        assert_eq!(mfa_push_code("mfa-push:<b>7").as_deref(), Some("7"));
        assert_eq!(mfa_push_code("mfa"), None);
    }

    #[test]
    fn credentials_round_trip_json() {
        let creds = SavedCredentials {
            username: "p1234567".into(),
            password: "s\"ecret\\pass".into(),
        };
        let raw = serde_json::to_string(&creds).unwrap();
        let parsed: SavedCredentials = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed.username, "p1234567");
        assert_eq!(parsed.password, "s\"ecret\\pass");
    }

    #[test]
    fn hex_round_trip_credentials() {
        let raw = r#"{"username":"p1234567","password":"s\"ecret\\p@ss 🔑"}"#;
        let encoded = hex_encode(raw.as_bytes());
        assert!(encoded.bytes().all(|b| b.is_ascii_hexdigit()));
        let decoded = hex_decode(&encoded).unwrap();
        assert_eq!(decoded, raw.as_bytes());
    }

    #[test]
    fn normalizes_dmu_short_username_and_microsoft_upn() {
        assert_eq!(dmu_short_username("p1234567"), "p1234567");
        assert_eq!(dmu_short_username(" p1234567@my365.dmu.ac.uk "), "p1234567");
        assert_eq!(dmu_short_username("staff@dmu.ac.uk"), "staff");
        assert_eq!(dmu_microsoft_upn("p1234567"), "p1234567@my365.dmu.ac.uk");
        assert_eq!(
            dmu_microsoft_upn("p1234567@my365.dmu.ac.uk"),
            "p1234567@my365.dmu.ac.uk"
        );
        assert_eq!(dmu_microsoft_upn("staff@dmu.ac.uk"), "staff@dmu.ac.uk");
    }

    #[test]
    fn login_options_defaults_match_modes() {
        let interactive = LoginOptions::interactive();
        assert!(!interactive.silent);
        assert!(interactive.use_saved_credentials);
        assert!(!interactive.persist_override);
        assert!(interactive.credentials_override.is_none());
        assert!(interactive.cancel.is_none());

        let silent = LoginOptions::silent();
        assert!(silent.silent);
        assert!(silent.use_saved_credentials);
        assert!(!silent.persist_override);
    }

    #[test]
    fn cmdline_contains_flag_matches_paths_with_spaces() {
        let mac_args = r#"/Applications/Google Chrome.app/Contents/MacOS/Google Chrome --user-data-dir=/Users/alice/Library/Application Support/rustzone/auth-profile --remote-debugging-port=9222"#;
        assert!(cmdline_contains_flag(
            mac_args,
            "--user-data-dir=/Users/alice/Library/Application Support/rustzone/auth-profile",
            false
        ));
        assert!(!cmdline_contains_flag(
            mac_args,
            "--user-data-dir=/Users/alice/Library/Application Support/rustzone/auth",
            false
        ));

        let win_args = r#""C:\Program Files\Google\Chrome\Application\chrome.exe" "--user-data-dir=C:\Users\John Smith\AppData\Local\rustzone\auth-profile" --no-first-run"#;
        assert!(cmdline_contains_flag(
            win_args,
            r"--user-data-dir=c:\users\john smith\appdata\local\rustzone\auth-profile",
            true
        ));
    }
}

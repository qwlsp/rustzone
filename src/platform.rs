#[cfg(not(target_os = "android"))]
use std::process::{Command, Stdio};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

#[cfg(target_os = "windows")]
fn to_wide_null(s: impl AsRef<OsStr>) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    s.as_ref().encode_wide().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        path.to_path_buf()
    }
}

// MSIX can redirect AppData writes into package storage. Resolve the path
// through the file handle before handing it to a process outside the package.
#[cfg(target_os = "windows")]
fn shell_target(target: &OsStr) -> std::io::Result<PathBuf> {
    let path = Path::new(target);
    if !path.is_absolute() && target.to_string_lossy().contains(':') {
        // ShellExecuteW also handles web links and custom URI schemes.
        return Ok(path.to_owned());
    }
    std::fs::canonicalize(path).map(|resolved| strip_verbatim_prefix(&resolved))
}

#[cfg(target_os = "macos")]
pub const MOD_PREFIX: &str = "⌘";
#[cfg(not(target_os = "macos"))]
pub const MOD_PREFIX: &str = "Ctrl+";

/// Runs a helper and returns what it printed, or nothing if it failed or was still running
/// after `limit`.
#[cfg(target_os = "linux")]
pub(crate) fn output_within(command: &mut Command, limit: std::time::Duration) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut out = Vec::new();
        let read = stdout.read_to_end(&mut out);
        let _ = tx.send(read.map(|_| out));
    });
    let out = rx.recv_timeout(limit);
    if out.is_err() {
        let _ = child.kill();
    }
    let status = child.wait().ok()?;
    out.ok()?.ok().filter(|_| status.success())
}

#[cfg(target_os = "linux")]
#[test]
fn helpers_that_hang_are_stopped() {
    use std::time::{Duration, Instant};
    let run = |script: &str, limit| output_within(Command::new("sh").args(["-c", script]), limit);
    assert_eq!(run("echo hi", Duration::from_secs(10)).unwrap(), b"hi\n");
    assert!(run("echo hi; exit 1", Duration::from_secs(10)).is_none());
    let start = Instant::now();
    assert!(run("exec sleep 20", Duration::from_millis(100)).is_none());
    assert!(start.elapsed() < Duration::from_secs(10));
}

pub fn open_command_name() -> &'static str {
    #[cfg(target_os = "macos")]
    {
        "open"
    }
    #[cfg(target_os = "windows")]
    {
        "explorer"
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        "xdg-open"
    }
}

/// Opens an interactive HTML page in a dedicated frameless Chromium `--app=` window when
/// a Chromium-based browser is installed, falling back to the default system browser.
pub fn open_html_app(path: Option<&Path>, fallback_url: &str) -> std::io::Result<()> {
    #[cfg(not(target_os = "android"))]
    let url = path
        .and_then(|p| std::fs::canonicalize(p).ok())
        .and_then(|p| url::Url::from_file_path(p).ok())
        .map(|u| u.to_string())
        .unwrap_or_else(|| fallback_url.to_owned());

    #[cfg(not(target_os = "android"))]
    if let Some(browser) = crate::auth::find_chromium() {
        let mut cmd = Command::new(&browser);
        cmd.arg(format!("--app={url}"))
            .arg("--window-size=1120,780")
            .arg("--no-first-run")
            .arg("--no-default-browser-check")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(target_os = "linux")]
        cmd.arg("--class=rustzone-html");
        if let Ok(child) = cmd.spawn() {
            reap(child);
            return Ok(());
        }
    }

    if let Some(p) = path
        && p.is_file()
    {
        return open_target(p);
    }
    open_target(fallback_url)
}

/// Opens a URL or local file/directory in the user's default system application.
pub fn open_target(target: impl AsRef<OsStr>) -> std::io::Result<()> {
    #[cfg(target_os = "android")]
    {
        let s = target.as_ref().to_string_lossy();
        crate::android_bridge::open_target(&s)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
    }
    #[cfg(target_os = "windows")]
    {
        let file = to_wide_null(shell_target(target.as_ref())?);
        std::thread::spawn(move || {
            use windows_sys::Win32::System::Com::{
                COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
            };
            use windows_sys::Win32::UI::Shell::ShellExecuteW;
            let op = to_wide_null("open");
            let initialized =
                unsafe { CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0;
            // SW_SHOWNORMAL = 1
            let result = unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    op.as_ptr(),
                    file.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    1,
                )
            };
            if initialized {
                unsafe {
                    CoUninitialize();
                }
            }
            if result as usize <= 32 {
                eprintln!(
                    "Windows could not open the target (ShellExecuteW code {})",
                    result as usize
                );
            }
        });
        Ok(())
    }
    #[cfg(all(not(target_os = "android"), not(target_os = "windows")))]
    {
        let mut command = Command::new(open_command_name());
        #[cfg(target_os = "linux")]
        let target = if target.as_ref().as_encoded_bytes().starts_with(b"-") {
            std::path::Path::new(".").join(target.as_ref())
        } else {
            std::path::PathBuf::from(target.as_ref())
        };
        #[cfg(target_os = "macos")]
        command.arg("--");
        reap(
            command
                .arg(target)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        Ok(())
    }
}

/// Reveals a local file in the system file manager (selecting it when supported),
/// falling back to opening its parent directory.
pub fn show_in_folder(path: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        let path = path.to_owned();
        std::thread::Builder::new().spawn(move || {
            if let Err(e) = reveal_path(&path) {
                eprintln!("Could not reveal file: {e}");
            }
        })?;
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    reveal_path(path)
}

fn reveal_path(path: &Path) -> std::io::Result<()> {
    #[cfg(not(target_os = "windows"))]
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    #[cfg(target_os = "android")]
    {
        open_target(&abs)
    }

    #[cfg(target_os = "macos")]
    {
        reap(
            Command::new("open")
                .args(["-R", "--"])
                .arg(&abs)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()?,
        );
        Ok(())
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        let clean = shell_target(path.as_os_str())?;
        if clean.is_dir() {
            return open_target(&clean);
        }
        let child = Command::new("explorer.exe")
            .raw_arg(format!(
                "/select,\"{}\"",
                clean.to_string_lossy().replace('/', "\\")
            ))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        reap(child);
        Ok(())
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        if !abs.is_dir()
            && let Ok(uri) = url::Url::from_file_path(&abs)
        {
            let status = Command::new("dbus-send")
                .args([
                    "--session",
                    "--print-reply",
                    "--reply-timeout=1500",
                    "--dest=org.freedesktop.FileManager1",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &format!("array:string:{}", uri.as_str().replace(',', "%2C")),
                    "string:",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if status.is_ok_and(|s| s.success()) {
                return Ok(());
            }
        }
        let dir = if abs.is_dir() {
            abs.as_path()
        } else {
            abs.parent().unwrap_or(abs.as_path())
        };
        open_target(dir)
    }
}

/// Copies a local file reference to the OS clipboard so it can be pasted into apps or Finder/file managers.
pub fn copy_file_to_clipboard(path: &Path) -> anyhow::Result<()> {
    #[cfg(not(target_os = "windows"))]
    let abs = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());

    #[cfg(target_os = "android")]
    {
        crate::android_bridge::copy_local_file(&abs)
    }

    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
        use objc2_foundation::NSString;
        let uri =
            url::Url::from_file_path(&abs).map_err(|_| anyhow::anyhow!("Invalid file path"))?;
        objc2::rc::autoreleasepool(|_| {
            let pasteboard = NSPasteboard::generalPasteboard();
            pasteboard.clearContents();
            anyhow::ensure!(
                pasteboard.setString_forType(&NSString::from_str(uri.as_str()), unsafe {
                    NSPasteboardTypeFileURL
                }),
                "Could not copy file URL"
            );
            Ok(())
        })
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{GlobalFree, POINT};
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{
            GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock,
        };
        use windows_sys::Win32::System::Ole::CF_HDROP;
        use windows_sys::Win32::UI::Shell::DROPFILES;

        let clean = shell_target(path.as_os_str())?;
        let wide: Vec<u16> = clean.as_os_str().encode_wide().chain([0, 0]).collect();
        let header_size = std::mem::size_of::<DROPFILES>();
        let total_bytes = header_size + wide.len() * std::mem::size_of::<u16>();

        unsafe {
            let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
            anyhow::ensure!(!hmem.is_null(), "GlobalAlloc failed for clipboard file");
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                GlobalFree(hmem);
                anyhow::bail!("GlobalLock failed for clipboard file");
            }
            let header = DROPFILES {
                pFiles: header_size as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: 0,
                fWide: 1,
            };
            std::ptr::copy_nonoverlapping(
                &header as *const DROPFILES as *const u8,
                ptr,
                header_size,
            );
            std::ptr::copy_nonoverlapping(
                wide.as_ptr() as *const u8,
                ptr.add(header_size),
                wide.len() * std::mem::size_of::<u16>(),
            );
            GlobalUnlock(hmem);

            if !open_clipboard() {
                GlobalFree(hmem);
                anyhow::bail!("Could not open Windows clipboard");
            }
            if EmptyClipboard() == 0 {
                CloseClipboard();
                GlobalFree(hmem);
                anyhow::bail!("Cannot empty clipboard");
            }
            let set = SetClipboardData(CF_HDROP as u32, hmem);
            CloseClipboard();
            if set.is_null() {
                GlobalFree(hmem);
                anyhow::bail!("SetClipboardData failed for CF_HDROP");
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
        use std::io::Write;

        let uri = url::Url::from_file_path(&abs)
            .map_err(|_| anyhow::anyhow!("Invalid file path for clipboard URI"))?;
        let payload = format!("{uri}\r\n");

        for (program, args) in [
            ("wl-copy", &["--type", "text/uri-list"][..]),
            (
                "xclip",
                &["-selection", "clipboard", "-t", "text/uri-list"][..],
            ),
        ] {
            if program == "wl-copy" && std::env::var_os("WAYLAND_DISPLAY").is_none() {
                continue;
            }
            if program == "xclip" && std::env::var_os("DISPLAY").is_none() {
                continue;
            }
            let Ok(mut child) = Command::new(program)
                .args(args)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            else {
                continue;
            };
            let wrote = child
                .stdin
                .take()
                .is_some_and(|mut input| input.write_all(payload.as_bytes()).is_ok());
            if wait_with_timeout(&mut child, std::time::Duration::from_secs(3))
                .is_some_and(|s| s.success())
                && wrote
            {
                return Ok(());
            }
        }
        anyhow::bail!("Could not copy file using wl-copy or xclip")
    }
}

#[cfg(all(
    not(target_os = "macos"),
    not(target_os = "android"),
    not(target_os = "windows")
))]
fn wait_with_timeout(
    child: &mut std::process::Child,
    timeout: std::time::Duration,
) -> Option<std::process::ExitStatus> {
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            Err(_) => return None,
        }
    }
}

#[cfg(all(
    not(target_os = "macos"),
    not(target_os = "android"),
    not(target_os = "windows")
))]
fn output_with_timeout(cmd: &str, args: &[&str], timeout: std::time::Duration) -> Option<Vec<u8>> {
    use std::io::Read as _;
    let mut child = Command::new(cmd)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let status = wait_with_timeout(&mut child, timeout)?;
    let bytes = reader.join().ok()?;
    status.success().then_some(bytes)
}

/// Reads copied file paths from the OS clipboard (`text/uri-list` / `gnome-copied-files` /
/// macOS POSIX file / raw local path) so users can Ctrl+V files directly into assignment submissions.
pub fn paste_files_from_clipboard() -> Vec<PathBuf> {
    fn push_path(out: &mut Vec<PathBuf>, p: PathBuf) {
        if p.is_file() && !out.contains(&p) {
            out.push(p);
        }
    }
    #[cfg_attr(target_os = "android", allow(unused_mut))]
    let mut out = Vec::new();

    #[cfg(target_os = "android")]
    {
        for p in crate::android_bridge::paste_local_files().unwrap_or_default() {
            push_path(&mut out, p);
        }
        return out;
    }

    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSPasteboard, NSPasteboardTypeFileURL};
        objc2::rc::autoreleasepool(|_| {
            if let Some(items) = NSPasteboard::generalPasteboard().pasteboardItems() {
                for i in 0..items.count() {
                    let item = items.objectAtIndex(i);
                    if let Some(value) = item.stringForType(unsafe { NSPasteboardTypeFileURL })
                        && let Some(url) = objc2_foundation::NSURL::URLWithString(&value)
                        && url.isFileURL()
                        && let Some(path) = url.filePathURL().and_then(|u| u.path())
                    {
                        push_path(&mut out, PathBuf::from(path.to_string()));
                    }
                }
            }
        });
        return out;
    }

    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable,
        };
        use windows_sys::Win32::System::Ole::CF_HDROP;
        use windows_sys::Win32::UI::Shell::{DragQueryFileW, HDROP};

        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP as u32) != 0 && open_clipboard() {
                let handle = GetClipboardData(CF_HDROP as u32) as HDROP;
                if !handle.is_null() {
                    let count = DragQueryFileW(handle, u32::MAX, std::ptr::null_mut(), 0);
                    for i in 0..count {
                        let len = DragQueryFileW(handle, i, std::ptr::null_mut(), 0);
                        if len > 0 {
                            let mut buf = vec![0u16; (len + 1) as usize];
                            let copied = DragQueryFileW(handle, i, buf.as_mut_ptr(), len + 1);
                            if copied > 0 {
                                let os = OsString::from_wide(&buf[..copied as usize]);
                                out.push(PathBuf::from(os));
                            }
                        }
                    }
                }
                CloseClipboard();
            }
        }
        out.retain(|p| p.is_file());
        out.dedup();
        return out;
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        let timeout = std::time::Duration::from_secs(3);
        let mut candidates: Vec<(&str, &[&str])> = Vec::new();
        if std::env::var_os("WAYLAND_DISPLAY").is_some()
            && let Some(types_bytes) = output_with_timeout("wl-paste", &["--list-types"], timeout)
        {
            let types = String::from_utf8_lossy(&types_bytes);
            let args: &[&str] = if types.lines().any(|t| t == "text/uri-list") {
                &["--no-newline", "--type", "text/uri-list"]
            } else if types.lines().any(|t| t == "x-special/gnome-copied-files") {
                &["--no-newline", "--type", "x-special/gnome-copied-files"]
            } else {
                &["--no-newline"]
            };
            candidates.push(("wl-paste", args));
        } else if std::env::var_os("DISPLAY").is_some() {
            candidates.push((
                "xclip",
                &["-o", "-selection", "clipboard", "-t", "text/uri-list"],
            ));
            candidates.push((
                "xclip",
                &[
                    "-o",
                    "-selection",
                    "clipboard",
                    "-t",
                    "x-special/gnome-copied-files",
                ],
            ));
            candidates.push(("xclip", &["-o", "-selection", "clipboard"]));
        }
        for (cmd, args) in candidates {
            let Some(stdout) = output_with_timeout(cmd, args, timeout) else {
                continue;
            };
            let text = String::from_utf8_lossy(&stdout);
            for raw_line in text.lines() {
                let line = raw_line.trim();
                if line.is_empty() || line.starts_with('#') || line == "copy" || line == "cut" {
                    continue;
                }
                if line.starts_with("file://") {
                    if let Ok(url) = url::Url::parse(line)
                        && let Ok(path) = url.to_file_path()
                    {
                        push_path(&mut out, path);
                    }
                } else {
                    let trimmed = line.trim_matches(|c| c == '"' || c == '\'');
                    let candidate = PathBuf::from(trimmed);
                    if candidate.is_absolute() && candidate.is_file() {
                        push_path(&mut out, candidate);
                    }
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        out
    }
}

/// Sends a best-effort desktop notification.
pub fn send_desktop_notification(title: &str, body: &str) {
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::send_notification(title, body);
    }

    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSBundle, NSString};
        use objc2_user_notifications::{
            UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
            UNUserNotificationCenter,
        };
        use std::sync::{
            Mutex, OnceLock,
            atomic::{AtomicU64, Ordering},
        };
        enum AuthState {
            Unrequested,
            Pending(Vec<(String, String)>),
            Granted,
            Denied,
        }
        static AUTH: OnceLock<Mutex<AuthState>> = OnceLock::new();
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);

        objc2::rc::autoreleasepool(|_| {
            // UserNotifications requires a bundle identifier. Unbundled CLI
            // builds have no notification identity.
            if NSBundle::mainBundle().bundleIdentifier().is_none() {
                return;
            }
            let post = |title: &str, body: &str| {
                objc2::rc::autoreleasepool(|_| {
                    let content = UNMutableNotificationContent::new();
                    content.setTitle(&NSString::from_str(title));
                    content.setBody(&NSString::from_str(body));
                    let seq = NEXT_ID.fetch_add(1, Ordering::Relaxed);
                    let id = NSString::from_str(&format!("rustzone-{seq}"));
                    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                        &id, &content, None,
                    );
                    UNUserNotificationCenter::currentNotificationCenter()
                        .addNotificationRequest_withCompletionHandler(&request, None);
                });
            };
            let auth = AUTH.get_or_init(|| Mutex::new(AuthState::Unrequested));
            let should_request = {
                let mut state = auth.lock().unwrap_or_else(|e| e.into_inner());
                match &mut *state {
                    AuthState::Granted => {
                        drop(state);
                        post(title, body);
                        return;
                    }
                    AuthState::Denied => return,
                    AuthState::Pending(queue) => {
                        if queue.len() < 16 {
                            queue.push((title.to_owned(), body.to_owned()));
                        }
                        return;
                    }
                    AuthState::Unrequested => {
                        *state = AuthState::Pending(vec![(title.to_owned(), body.to_owned())]);
                        true
                    }
                }
            };
            if should_request {
                let on_access = block2::RcBlock::new(
                    move |allowed: objc2::runtime::Bool, _: *mut objc2_foundation::NSError| {
                        let queued = {
                            let mut state = auth.lock().unwrap_or_else(|e| e.into_inner());
                            let items = match std::mem::replace(
                                &mut *state,
                                if allowed.as_bool() {
                                    AuthState::Granted
                                } else {
                                    AuthState::Denied
                                },
                            ) {
                                AuthState::Pending(items) => items,
                                _ => Vec::new(),
                            };
                            items
                        };
                        if allowed.as_bool() {
                            for (t, b) in queued {
                                post(&t, &b);
                            }
                        }
                    },
                );
                let center = UNUserNotificationCenter::currentNotificationCenter();
                mac_notifications::register(&center);
                center.requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert,
                    &on_access,
                );
            }
        });
    }

    #[cfg(target_os = "windows")]
    {
        // Reuse a single long-lived MTA worker thread for WinRT toasts instead of
        // spawning a thread and running RoInitialize/RoUninitialize per notification.
        static TOAST_TX: std::sync::OnceLock<std::sync::mpsc::Sender<(String, String)>> =
            std::sync::OnceLock::new();
        let tx = TOAST_TX.get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<(String, String)>();
            std::thread::spawn(move || {
                use windows::{
                    Data::Xml::Dom::XmlDocument,
                    UI::Notifications::{ToastNotification, ToastNotificationManager},
                    Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
                    core::HSTRING,
                };
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                    return;
                }
                while let Ok((title, body)) = rx.recv() {
                    let result = (|| -> windows::core::Result<()> {
                        let xml = XmlDocument::new()?;
                        xml.LoadXml(&HSTRING::from("<toast><visual><binding template='ToastGeneric'><text/><text/></binding></visual></toast>"))?;
                        let nodes = xml.GetElementsByTagName(&HSTRING::from("text"))?;
                        nodes.Item(0)?.SetInnerText(&HSTRING::from(title))?;
                        nodes.Item(1)?.SetInnerText(&HSTRING::from(body))?;
                        let toast = ToastNotification::CreateToastNotification(&xml)?;
                        let notifier = if crate::updater::updates_managed_by_package() {
                            ToastNotificationManager::CreateToastNotifier()?
                        } else {
                            ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("RustZone"))?
                        };
                        notifier.Show(&toast)
                    })();
                    if let Err(e) = result {
                        eprintln!("Windows toast failed: {e}");
                    }
                }
                unsafe {
                    RoUninitialize();
                }
            });
            tx
        });
        let _ = tx.send((title.to_owned(), body.to_owned()));
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        // The notification body is markup, but titles come from course pages.
        let markup = body
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        if let Ok(child) = Command::new("notify-send")
            .args(["-a", "RustZone", "-i", "rustzone", "--", title, &markup])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            reap(child);
        }
    }
}

/// Lets notifications leave a process that is about to exit.
pub fn flush_desktop_notifications() {
    #[cfg(target_os = "linux")]
    for task in std::mem::take(&mut *REAPING.lock().unwrap_or_else(|e| e.into_inner())) {
        let _ = task.join();
    }
    // Windows and macOS hand them over on another thread, with no way to wait for it.
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    std::thread::sleep(std::time::Duration::from_secs(2));
}

#[cfg(target_os = "linux")]
static REAPING: std::sync::Mutex<Vec<std::thread::JoinHandle<()>>> =
    std::sync::Mutex::new(Vec::new());

#[cfg(not(target_os = "android"))]
fn reap(mut child: std::process::Child) {
    let task = std::thread::spawn(move || {
        let _ = child.wait();
    });
    #[cfg(target_os = "linux")]
    {
        let mut tasks = REAPING.lock().unwrap_or_else(|e| e.into_inner());
        tasks.retain(|t| !t.is_finished());
        tasks.push(task);
    }
    #[cfg(not(target_os = "linux"))]
    drop(task);
}

pub fn cache_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::cache_dir().join("rustzone")
    }

    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(std::env::temp_dir)
            .join("Library")
            .join("Caches")
            .join("rustzone")
    }

    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(std::env::temp_dir)
                    .join("AppData")
                    .join("Local")
            })
            .join("RustZone")
            .join("cache")
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(std::env::temp_dir)
                    .join(".cache")
            })
            .join("rustzone")
    }
}

pub fn state_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        crate::android_bridge::files_dir().join("state")
    }

    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(std::env::temp_dir)
            .join("Library")
            .join("Application Support")
            .join("rustzone")
    }

    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .or_else(|| std::env::var_os("LOCALAPPDATA"))
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| {
                std::env::var_os("USERPROFILE")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(std::env::temp_dir)
                    .join("AppData")
                    .join("Roaming")
            })
            .join("RustZone")
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    {
        std::env::var_os("XDG_STATE_HOME")
            .map(PathBuf::from)
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|p| p.is_absolute())
                    .unwrap_or_else(std::env::temp_dir)
                    .join(".local")
                    .join("state")
            })
            .join("rustzone")
    }
}

pub fn downloads_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    {
        return crate::android_bridge::downloads_dir().join("LearningZone");
    }

    #[cfg(target_os = "windows")]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{FOLDERID_Downloads, SHGetKnownFolderPath};

        let mut raw_ptr: *mut u16 = std::ptr::null_mut();
        let hr = unsafe {
            SHGetKnownFolderPath(&FOLDERID_Downloads, 0, std::ptr::null_mut(), &mut raw_ptr)
        };
        if hr == 0 && !raw_ptr.is_null() {
            let mut len = 0usize;
            unsafe {
                while *raw_ptr.add(len) != 0 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(raw_ptr, len);
                let path = PathBuf::from(OsString::from_wide(slice));
                CoTaskMemFree(raw_ptr as *const _);
                return path.join("LearningZone");
            }
        }
        return std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .unwrap_or_else(std::env::temp_dir)
            .join("Downloads")
            .join("LearningZone");
    }

    #[cfg(all(
        not(target_os = "macos"),
        not(target_os = "android"),
        not(target_os = "windows")
    ))]
    if let Some(dir) = std::env::var_os("XDG_DOWNLOAD_DIR")
        && !dir.is_empty()
    {
        return PathBuf::from(dir).join("LearningZone");
    }

    #[cfg(all(not(target_os = "android"), not(target_os = "windows")))]
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(std::env::temp_dir)
        .join("Downloads")
        .join("LearningZone")
}

#[cfg(windows)]
fn open_clipboard() -> bool {
    (0..8).any(|i| {
        if i > 0 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        unsafe {
            windows_sys::Win32::System::DataExchange::OpenClipboard(std::ptr::null_mut()) != 0
        }
    })
}

#[cfg(target_os = "macos")]
mod mac_notifications {
    use objc2::{
        define_class,
        rc::Retained,
        runtime::{NSObject, NSObjectProtocol, ProtocolObject},
    };
    use objc2_user_notifications::{
        UNNotification, UNNotificationPresentationOptions, UNUserNotificationCenter,
        UNUserNotificationCenterDelegate,
    };
    define_class!(
        #[unsafe(super(NSObject))]
        struct Presenter;
        unsafe impl NSObjectProtocol for Presenter {}
        unsafe impl UNUserNotificationCenterDelegate for Presenter {
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                completion: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                completion.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List,));
            }
        }
    );
    pub(super) fn register(center: &UNUserNotificationCenter) {
        let delegate: Retained<Presenter> =
            unsafe { objc2::msg_send![<Presenter as objc2::ClassType>::class(), new] };
        center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        // The center keeps a weak reference. This singleton lives for the process.
        std::mem::forget(delegate);
    }
}

#[cfg(all(test, target_os = "windows"))]
mod shell_tests {
    use super::*;

    #[test]
    fn shell_resolves_local_files_and_preserves_links() {
        let file = std::env::current_exe().unwrap();
        let resolved = shell_target(file.as_os_str()).unwrap();
        assert!(resolved.is_absolute() && resolved.is_file());
        assert!(!resolved.to_string_lossy().starts_with(r"\\?\"));
        assert!(shell_target(file.join("missing.docx").as_os_str()).is_err());
        for uri in ["https://example.org/a%20b", "mailto:user@example.org"] {
            assert_eq!(shell_target(OsStr::new(uri)).unwrap().as_os_str(), uri);
        }
    }

    #[test]
    fn shell_preserves_network_paths() {
        assert_eq!(
            strip_verbatim_prefix(Path::new(r"\\?\UNC\server\share\Lab notes.docx")),
            Path::new(r"\\server\share\Lab notes.docx")
        );
    }
}

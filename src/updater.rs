use anyhow::{Context, Result, ensure};
use serde::Deserialize;
#[cfg(not(any(target_os = "android", target_os = "macos", target_os = "windows")))]
use std::path::Path;
use std::{
    fs,
    io::{Read, Write},
    path::PathBuf,
    time::Duration,
};

pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const PACKAGE_UPDATE_MESSAGE: &str = "Updates are managed by your package provider.";
const RELEASES_API_URL: &str = "https://api.github.com/repos/qwlsp/rustzone/releases/latest";
pub const RELEASES_PAGE_URL: &str = "https://github.com/qwlsp/rustzone/releases/latest";
const MAX_UPDATE_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub html_url: String,
    pub asset_name: String,
    pub asset_url: String,
    pub asset_size: u64,
    pub digest: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UpdateCheckResult {
    UpToDate,
    Available(UpdateInfo),
}

#[derive(Clone, Debug, PartialEq)]
pub struct UpdateProgress {
    pub stage: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub fraction: Option<f32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    /// Update was applied or installer launched; the caller should exit so the new version takes over.
    Restarting(String),
    /// User action or package manager is needed (e.g., AUR, macOS DMG, Android APK prompt).
    ManualAction(String),
}

#[derive(serde::Serialize, Deserialize)]
struct GhRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GhAsset>,
}

#[derive(Clone, Debug, serde::Serialize, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    size: u64,
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn select_android_asset<'a>(assets: &'a [GhAsset], arch: &str) -> Option<&'a GhAsset> {
    let abi = match arch {
        "aarch64" => "-arm64-v8a.apk",
        "x86_64" => "-x86_64.apk",
        _ => "-universal.apk",
    };
    assets
        .iter()
        .find(|a| a.name.ends_with(abi))
        .or_else(|| assets.iter().find(|a| a.name.ends_with("-universal.apk")))
}

fn compatible(name: &str, arch: &str) -> bool {
    let n = name.to_ascii_lowercase();
    if n.contains("universal") {
        return true;
    }
    for (cpu, aliases) in [
        ("x86_64", &["x86_64", "amd64", "x64"][..]),
        ("aarch64", &["aarch64", "arm64"][..]),
        ("arm", &["armv7", "armhf"][..]),
        ("x86", &["i386", "i686", "-x86."][..]),
    ] {
        if aliases.iter().any(|alias| n.contains(alias)) {
            return cpu == arch;
        }
    }
    true
}
fn select_asset_for<'a>(assets: &'a [GhAsset], os: &str) -> Option<&'a GhAsset> {
    select_asset_for_arch(assets, os, std::env::consts::ARCH)
}

fn select_asset_for_arch<'a>(assets: &'a [GhAsset], os: &str, arch: &str) -> Option<&'a GhAsset> {
    match os {
        "windows" => {
            let portable = cfg!(windows)
                && !cfg!(test)
                && std::env::current_exe()
                    .is_ok_and(|exe| !exe.with_file_name("unins000.exe").is_file());
            let suffix = if portable {
                "-portable.zip"
            } else {
                "-setup.exe"
            };
            assets.iter().find(|a| {
                a.name.to_ascii_lowercase().ends_with(suffix) && compatible(&a.name, arch)
            })
        }
        "macos" => assets
            .iter()
            .find(|a| compatible(&a.name, arch) && a.name.to_ascii_lowercase().ends_with(".dmg")),
        "android" => select_android_asset(assets, arch),
        _ => assets.iter().find(|a| {
            compatible(&a.name, arch) && a.name.to_ascii_lowercase().ends_with(".tar.gz")
        }),
    }
}

fn updater_agent() -> &'static ureq::Agent {
    static AGENT: std::sync::OnceLock<ureq::Agent> = std::sync::OnceLock::new();
    AGENT.get_or_init(|| {
        let config = crate::api::network::agent_config_builder()
            .https_only(true)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_connect(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(30)))
            .timeout_per_read(Some(Duration::from_secs(45)))
            .user_agent(format!("rustzone/{CURRENT_VERSION}"))
            .build();
        crate::api::network::agent_with(config)
    })
}

pub fn updates_managed_by_package() -> bool {
    #[cfg(target_os = "windows")]
    {
        use windows_sys::Win32::{
            Foundation::APPMODEL_ERROR_NO_PACKAGE,
            Storage::Packaging::Appx::GetCurrentPackageFullName,
        };

        let mut length = 0;
        // A null buffer queries the required length. Allow the installer only for
        // a process that Windows explicitly reports as having no package identity.
        let status = unsafe { GetCurrentPackageFullName(&mut length, std::ptr::null_mut()) };
        status != APPMODEL_ERROR_NO_PACKAGE
    }
    #[cfg(target_os = "linux")]
    {
        std::env::current_exe().ok().is_some_and(|exe| {
            let s = exe.to_string_lossy();
            s.starts_with("/usr/bin/")
                || s.starts_with("/usr/local/bin/")
                || s.starts_with("/app/bin/")
                || s.starts_with("/snap/")
        })
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        false
    }
}

/// Queries GitHub Releases for a newer version of RustZone and selects the matching platform asset.
pub fn check_for_update(manual: bool) -> Result<UpdateCheckResult> {
    ensure!(!updates_managed_by_package(), "{PACKAGE_UPDATE_MESSAGE}");
    let path = crate::cache::cache_dir().join("latest-release.json");
    let cached = crate::cache::read_json::<(i64, Option<String>, GhRelease)>(&path);
    let now = crate::api::now_unix_secs();
    if !manual
        && let Some((checked, _, release)) = &cached
        && (0..43200).contains(&now.saturating_sub(*checked))
    {
        return select_release(release);
    }
    let ask = || {
        let mut req = updater_agent()
            .get(RELEASES_API_URL)
            .header("Accept", "application/vnd.github+json");
        if let Some((_, Some(tag), _)) = &cached {
            req = req.header("If-None-Match", tag);
        }
        req.config()
            .timeout_global(Some(Duration::from_secs(10)))
            .build()
            .call()
    };
    let mut resp = match ask() {
        Err(e) if worth_retrying(&e) => {
            std::thread::sleep(Duration::from_secs(2));
            ask()
        }
        result => result,
    }
    .context("Could not reach GitHub Releases")?;
    let (etag, release) = if resp.status().as_u16() == 304 {
        let (_, etag, release) = cached.context("Missing cached release")?;
        (etag, release)
    } else {
        let tag = resp
            .headers()
            .get("etag")
            .and_then(|h| h.to_str().ok())
            .map(str::to_owned);
        let release = resp
            .body_mut()
            .with_config()
            .limit(256 * 1024)
            .read_json()
            .context("Invalid release metadata from GitHub")?;
        (tag, release)
    };
    let _ = crate::cache::write_json_atomic(&path, &(now, etag, &release));
    select_release(&release)
}

/// Asking again at once does not help against a rate limit, which GitHub answers with 403
/// or 429. The next automatic check comes soon enough.
fn worth_retrying(error: &ureq::Error) -> bool {
    match error {
        ureq::Error::StatusCode(status) => *status >= 500,
        ureq::Error::Io(_)
        | ureq::Error::Timeout(_)
        | ureq::Error::HostNotFound
        | ureq::Error::ConnectionFailed => true,
        _ => false,
    }
}

fn select_release(release: &GhRelease) -> Result<UpdateCheckResult> {
    if release.draft || release.prerelease {
        return Ok(UpdateCheckResult::UpToDate);
    }

    if !is_newer(&release.tag_name, CURRENT_VERSION) {
        return Ok(UpdateCheckResult::UpToDate);
    }

    let version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_owned();
    let Some(asset) = select_asset_for(&release.assets, std::env::consts::OS) else {
        // Release exists (e.g. CI is still building/uploading assets) — wait until this
        // platform's package is attached before prompting the user to update.
        return Ok(UpdateCheckResult::UpToDate);
    };

    Ok(UpdateCheckResult::Available(UpdateInfo {
        version,
        tag: release.tag_name.clone(),
        html_url: release.html_url.clone(),
        asset_name: asset.name.clone(),
        asset_url: asset.browser_download_url.clone(),
        asset_size: asset.size,
        digest: asset.digest.clone(),
    }))
}

fn download_asset(
    info: &UpdateInfo,
    mut on_progress: impl FnMut(UpdateProgress),
) -> Result<PathBuf> {
    ensure!(
        !info.asset_url.is_empty() && !info.asset_name.is_empty(),
        "No downloadable package found for this platform in release {}.",
        info.tag
    );
    let dir = crate::platform::cache_dir().join("updates");
    crate::api::private_dir(&dir)?;
    let safe_name = crate::cache::sanitize_name(&info.asset_name, "rustzone-update", 140);
    let target = dir.join(&safe_name);
    let temp = crate::cache::unique_temp_path(&target);

    let fallback_total = (info.asset_size > 0).then_some(info.asset_size);
    on_progress(UpdateProgress {
        stage: format!("Connecting to download v{}…", info.version),
        downloaded: 0,
        total: fallback_total,
        fraction: fallback_total.map(|_| 0.02),
    });

    let url = url::Url::parse(&info.asset_url)?;
    ensure!(
        url.scheme() == "https"
            && url.host_str() == Some("github.com")
            && url.port_or_known_default() == Some(443)
            && url.path().starts_with("/qwlsp/rustzone/releases/download/"),
        "Unexpected release download URL"
    );
    ensure!(
        info.asset_size > 0 && info.asset_size <= MAX_UPDATE_BYTES,
        "Invalid release asset size"
    );
    let mut resp = updater_agent()
        .get(&info.asset_url)
        .header("Accept-Encoding", "identity")
        .config()
        .timeout_global(None)
        .build()
        .call()
        .with_context(|| format!("Failed to download {}", info.asset_name))?;

    let total_bytes = resp
        .headers()
        .get("content-length")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&n| n > 0)
        .or(fallback_total);

    let result = (|| -> Result<()> {
        let mut file = std::io::BufWriter::with_capacity(64 * 1024, fs::File::create(&temp)?);
        let mut reader = resp.body_mut().as_reader().take(MAX_UPDATE_BYTES + 1);
        let mut buf = [0u8; 32 * 1024];
        use sha2::Digest;
        let mut hash = sha2::Sha256::new();
        let mut written: u64 = 0;
        let mut last_emit = std::time::Instant::now();
        on_progress(UpdateProgress {
            stage: format!("Downloading v{}…", info.version),
            downloaded: 0,
            total: total_bytes,
            fraction: total_bytes.map(|_| 0.0),
        });
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            file.write_all(&buf[..n])?;
            written += n as u64;
            ensure!(
                written <= MAX_UPDATE_BYTES,
                "Update package exceeded maximum allowed size."
            );
            if last_emit.elapsed() >= Duration::from_millis(45) {
                let frac = total_bytes.map(|t| (written as f32 / t as f32).clamp(0.0, 1.0) * 0.88);
                on_progress(UpdateProgress {
                    stage: format!("Downloading v{}…", info.version),
                    downloaded: written,
                    total: total_bytes,
                    fraction: frac,
                });
                last_emit = std::time::Instant::now();
            }
        }
        file.flush()?;
        ensure!(
            written == info.asset_size && total_bytes == Some(written),
            "Incomplete update package"
        );
        let digest = info
            .digest
            .as_deref()
            .filter(|d| !d.is_empty())
            .context("Missing release SHA-256 digest")?;
        ensure!(
            format!(
                "sha256:{}",
                hash.finalize()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )
            .eq_ignore_ascii_case(digest),
            "Update checksum mismatch"
        );
        on_progress(UpdateProgress {
            stage: format!("Downloaded v{}", info.version),
            downloaded: written,
            total: total_bytes.or(Some(written)),
            fraction: Some(0.90),
        });
        file.flush()?;
        file.get_ref().sync_all()?;
        drop(file);
        crate::cache::rename_replacing(&temp, &target)?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result?;
    for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path != target
            && path.extension().is_some_and(|ext| {
                matches!(ext.to_str(), Some("apk" | "exe" | "dmg" | "zip" | "gz"))
            })
        {
            let _ = fs::remove_file(path);
        }
    }
    Ok(target)
}

/// Downloads and applies an update according to the host platform's native conventions.
pub fn download_and_install(info: &UpdateInfo) -> Result<InstallOutcome> {
    download_and_install_with_progress(info, |_| {})
}

pub fn download_and_install_with_progress(
    info: &UpdateInfo,
    on_progress: impl FnMut(UpdateProgress),
) -> Result<InstallOutcome> {
    #[cfg(target_os = "windows")]
    {
        if updates_managed_by_package() {
            return Ok(InstallOutcome::ManualAction(PACKAGE_UPDATE_MESSAGE.into()));
        }
        install_windows(info, on_progress)
    }

    #[cfg(target_os = "macos")]
    {
        install_macos(info, on_progress)
    }

    #[cfg(target_os = "android")]
    {
        install_android(info, on_progress)
    }

    #[cfg(all(
        not(target_os = "windows"),
        not(target_os = "macos"),
        not(target_os = "android")
    ))]
    {
        install_linux(info, on_progress)
    }
}

#[cfg(target_os = "windows")]
fn install_windows(
    info: &UpdateInfo,
    mut on_progress: impl FnMut(UpdateProgress),
) -> Result<InstallOutcome> {
    let file = download_asset(info, &mut on_progress)?;
    on_progress(UpdateProgress {
        stage: format!("Launching v{} installer…", info.version),
        downloaded: info.asset_size,
        total: (info.asset_size > 0).then_some(info.asset_size),
        fraction: Some(0.96),
    });
    let lower = file.to_string_lossy().to_ascii_lowercase();
    if lower.ends_with(".exe") {
        use std::os::windows::ffi::OsStrExt;
        let wide = |s: &std::ffi::OsStr| s.encode_wide().chain(Some(0)).collect::<Vec<_>>();
        let op = wide("open".as_ref());
        let file = wide(file.as_os_str());
        let params = wide("/SILENT /CLOSEAPPLICATIONS /RELAUNCH".as_ref());
        let result = unsafe {
            let com_hr = windows_sys::Win32::System::Com::CoInitializeEx(
                std::ptr::null(),
                windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED as u32,
            );
            let res = windows_sys::Win32::UI::Shell::ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                params.as_ptr(),
                std::ptr::null(),
                1,
            );
            if com_hr == 0 || com_hr == 1 {
                windows_sys::Win32::System::Com::CoUninitialize();
            }
            res
        };
        ensure!(
            result as isize > 32,
            "Failed to launch Windows installer ({})",
            result as isize
        );
        Ok(InstallOutcome::Restarting(format!(
            "Installing RustZone v{}… the app will restart automatically.",
            info.version
        )))
    } else {
        let _ = crate::platform::show_in_folder(&file);
        Ok(InstallOutcome::ManualAction(format!(
            "Downloaded {} — extract to update.",
            info.asset_name
        )))
    }
}

#[cfg(target_os = "macos")]
fn install_macos(
    info: &UpdateInfo,
    mut on_progress: impl FnMut(UpdateProgress),
) -> Result<InstallOutcome> {
    use std::process::{Command, Stdio};

    let dmg = download_asset(info, &mut on_progress)?;
    on_progress(UpdateProgress {
        stage: format!("Installing v{}…", info.version),
        downloaded: info.asset_size,
        total: (info.asset_size > 0).then_some(info.asset_size),
        fraction: Some(0.95),
    });

    // Detect if we're running from a `.app` bundle (e.g., `/Applications/RustZone.app/Contents/MacOS/rustzone`).
    let app_bundle = std::env::current_exe().ok().and_then(|exe| {
        let macos_dir = exe.parent()?;
        let contents_dir = macos_dir.parent()?;
        let bundle = contents_dir.parent()?;
        (bundle.extension().and_then(|e| e.to_str()) == Some("app")).then(|| bundle.to_path_buf())
    });

    if let Some(bundle_path) = app_bundle
        && let Some(parent_dir) = bundle_path.parent()
    {
        let mount_dir = crate::platform::cache_dir().join("updates").join(format!(
            "dmg-mount-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        fs::create_dir(&mount_dir)?;

        let attached = Command::new("hdiutil")
            .args(["attach", "-nobrowse", "-quiet", "-mountpoint"])
            .arg(&mount_dir)
            .arg(&dmg)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());

        if attached {
            let src_app = mount_dir.join("RustZone.app");
            let staged_app = parent_dir.join(".RustZone.app.new");
            let backup_app = parent_dir.join(".RustZone.app.old");
            let _ = fs::remove_dir_all(&staged_app);
            let _ = fs::remove_dir_all(&backup_app);

            let copy_ok = src_app.is_dir()
                && Command::new("ditto")
                    .arg(&src_app)
                    .arg(&staged_app)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .is_ok_and(|s| s.success());

            let detach = |force: bool| {
                let mut cmd = Command::new("hdiutil");
                cmd.arg("detach");
                if force {
                    cmd.arg("-force");
                }
                cmd.arg(&mount_dir).status().is_ok_and(|s| s.success())
            };
            ensure!(
                detach(false) || detach(true),
                "Failed to eject {}",
                mount_dir.display()
            );
            let _ = fs::remove_dir(&mount_dir);
            if copy_ok {
                if fs::rename(&bundle_path, &backup_app).is_ok() {
                    if fs::rename(&staged_app, &bundle_path).is_ok() {
                        let _ = fs::remove_dir_all(&backup_app);
                        let _ = fs::remove_file(&dmg);
                        let _ = Command::new("open")
                            .args(["-n"])
                            .arg(&bundle_path)
                            .args(["--args", crate::cli::AFTER_UPDATE])
                            .stdin(Stdio::null())
                            .stdout(Stdio::null())
                            .stderr(Stdio::null())
                            .spawn();
                        return Ok(InstallOutcome::Restarting(format!(
                            "Updated to v{} — restarting RustZone…",
                            info.version
                        )));
                    } else {
                        let _ = fs::rename(&backup_app, &bundle_path);
                    }
                }
                let _ = fs::remove_dir_all(&staged_app);
            }
        } else {
            let _ = fs::remove_dir(&mount_dir);
        }
    }

    // Fallback: open the downloaded DMG so the user can drag RustZone.app to Applications.
    crate::platform::open_target(&dmg).context("Failed to open update DMG")?;
    Ok(InstallOutcome::ManualAction(format!(
        "Opened {} — drag RustZone to Applications.",
        info.asset_name
    )))
}

#[cfg(target_os = "android")]
fn install_android(
    info: &UpdateInfo,
    mut on_progress: impl FnMut(UpdateProgress),
) -> Result<InstallOutcome> {
    let apk = download_asset(info, &mut on_progress)?;
    on_progress(UpdateProgress {
        stage: "Opening Android installer…".into(),
        downloaded: info.asset_size,
        total: (info.asset_size > 0).then_some(info.asset_size),
        fraction: Some(1.0),
    });
    crate::platform::open_target(&apk)
        .context("Failed to launch Android package installer for downloaded APK")?;
    if crate::android_bridge::waiting_for_permission() {
        return Ok(InstallOutcome::ManualAction(
            "Allow installs in Settings, then return to RustZone to continue.".into(),
        ));
    }
    Ok(InstallOutcome::ManualAction(format!(
        "Downloaded {} — confirm installation.",
        info.asset_name
    )))
}

#[cfg(all(
    not(target_os = "windows"),
    not(target_os = "macos"),
    not(target_os = "android")
))]
fn install_linux(
    info: &UpdateInfo,
    mut on_progress: impl FnMut(UpdateProgress),
) -> Result<InstallOutcome> {
    use std::os::unix::fs::PermissionsExt;
    use std::process::{Command, Stdio};

    let exe = std::env::current_exe().context("Could not determine current executable path")?;
    let exe_str = exe.to_string_lossy();
    let is_system_managed =
        exe_str.starts_with("/usr/bin/") || exe_str.starts_with("/usr/local/bin/");
    let parent_dir = exe
        .parent()
        .ok_or_else(|| anyhow::anyhow!("Invalid executable path"))?;

    // Check if we can write to the executable's directory (non-root user cannot replace /usr/bin).
    let probe = parent_dir.join(format!(".rustzone-update-probe-{}", std::process::id()));
    let writable = !is_system_managed && fs::File::create(&probe).is_ok();
    let _ = fs::remove_file(&probe);

    if !writable {
        return Ok(InstallOutcome::ManualAction(format!(
            "v{} is available — use your package manager or download the update from GitHub Releases.",
            info.version
        )));
    }

    let tarball = download_asset(info, &mut on_progress)?;
    on_progress(UpdateProgress {
        stage: format!("Extracting v{}…", info.version),
        downloaded: info.asset_size,
        total: (info.asset_size > 0).then_some(info.asset_size),
        fraction: Some(0.93),
    });
    let extract_dir = crate::platform::cache_dir()
        .join("updates")
        .join(format!("extract-{}", info.version));
    let _ = fs::remove_dir_all(&extract_dir);
    fs::create_dir_all(&extract_dir)?;

    let archive = flate2::read::GzDecoder::new(std::io::BufReader::new(fs::File::open(&tarball)?));
    crate::tar::Archive::new(archive)
        .unpack(&extract_dir)
        .context("Could not unpack update archive")?;

    on_progress(UpdateProgress {
        stage: format!("Installing v{}…", info.version),
        downloaded: info.asset_size,
        total: (info.asset_size > 0).then_some(info.asset_size),
        fraction: Some(0.98),
    });

    let new_bin = find_extracted_binary(&extract_dir)
        .context("Update archive did not contain the rustzone binary")?;
    let staged = parent_dir.join(format!(".rustzone.new.{}", std::process::id()));
    fs::copy(&new_bin, &staged).context("Failed to stage updated binary")?;
    fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))?;
    fs::rename(&staged, &exe).context("Failed to replace rustzone binary")?;
    let _ = fs::remove_dir_all(&extract_dir);
    let _ = fs::remove_file(&tarball);

    Command::new(&exe)
        .arg(crate::cli::AFTER_UPDATE)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("Updated binary, but failed to relaunch automatically")?;

    Ok(InstallOutcome::Restarting(format!(
        "Updated to v{} — restarting RustZone…",
        info.version
    )))
}

#[cfg(all(
    not(target_os = "windows"),
    not(target_os = "macos"),
    not(target_os = "android")
))]
fn find_extracted_binary(root: &Path) -> Option<PathBuf> {
    let direct = root.join("rustzone");
    if direct.is_file() {
        return Some(direct);
    }
    let entries = fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let candidate = entry.path().join("rustzone");
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_tags_correctly() {
        assert_eq!(parse_semver("v0.7.0"), Some((0, 7, 0)));
        assert_eq!(parse_semver("0.7.1-beta.1"), Some((0, 7, 1)));
        assert!(is_newer("v0.7.1", "0.7.0"));
        assert!(is_newer("v1.0.0", "0.9.9"));
        assert!(!is_newer("v0.7.0", "0.7.0"));
        assert!(!is_newer("v0.6.2", "0.7.0"));
    }

    #[test]
    fn android_update_never_installs_a_different_abi() {
        let assets = ["x86_64", "universal", "arm64-v8a"].map(|abi| GhAsset {
            name: format!("RustZone-1-{abi}.apk"),
            browser_download_url: String::new(),
            size: 0,
            digest: None,
        });
        assert!(
            select_android_asset(&assets, "aarch64")
                .unwrap()
                .name
                .ends_with("-arm64-v8a.apk")
        );
        assert!(select_android_asset(&assets[..1], "aarch64").is_none());
        assert!(
            select_android_asset(&assets[1..], "x86_64")
                .unwrap()
                .name
                .ends_with("-universal.apk")
        );
    }

    #[test]
    fn selects_right_asset_per_platform() {
        let assets = vec![
            GhAsset {
                name: "rustzone-0.7.1-x86_64.tar.gz".into(),
                browser_download_url: "https://example.com/linux.tar.gz".into(),
                size: 10,
                digest: None,
            },
            GhAsset {
                name: "RustZone-0.7.1-universal.dmg".into(),
                browser_download_url: "https://example.com/macos.dmg".into(),
                size: 20,
                digest: None,
            },
            GhAsset {
                name: "RustZone-0.7.1-x86_64-portable.zip".into(),
                browser_download_url: "https://example.com/win.zip".into(),
                size: 30,
                digest: None,
            },
            GhAsset {
                name: "RustZone-0.7.1-x86_64-setup.exe".into(),
                browser_download_url: "https://example.com/win-setup.exe".into(),
                size: 40,
                digest: None,
            },
            GhAsset {
                name: "RustZone-0.7.1-universal.apk".into(),
                browser_download_url: "https://example.com/android.apk".into(),
                size: 50,
                digest: None,
            },
        ];

        assert_eq!(
            select_asset_for_arch(&assets, "windows", "x86_64")
                .unwrap()
                .name,
            "RustZone-0.7.1-x86_64-setup.exe"
        );
        assert_eq!(
            select_asset_for_arch(&assets, "macos", "aarch64")
                .unwrap()
                .name,
            "RustZone-0.7.1-universal.dmg"
        );
        assert_eq!(
            select_asset_for_arch(&assets, "linux", "x86_64")
                .unwrap()
                .name,
            "rustzone-0.7.1-x86_64.tar.gz"
        );
        assert_eq!(
            select_asset_for_arch(&assets, "android", "aarch64")
                .unwrap()
                .name,
            "RustZone-0.7.1-universal.apk"
        );
    }

    #[test]
    fn desktop_arch_filtering_rejects_mismatched_arch() {
        assert!(compatible("RustZone-0.8.4-arm64.dmg", "aarch64"));
        assert!(!compatible("RustZone-0.8.4-arm64.dmg", "x86_64"));
        assert!(compatible("RustZone-0.8.4-universal.dmg", "x86_64"));
        assert!(compatible("rustzone-0.8.4-x86_64.tar.gz", "x86_64"));
        assert!(!compatible("rustzone-0.8.4-x86_64.tar.gz", "aarch64"));
    }
}

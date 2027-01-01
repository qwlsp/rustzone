#![cfg(target_os = "android")]

use anyhow::{Context, Result, anyhow, bail};
use jni::{
    JNIEnv, JavaVM,
    objects::{GlobalRef, JByteBuffer, JClass, JFloatArray, JObject, JString, JValue},
    sys::jint,
};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock, atomic::AtomicBool, mpsc},
    time::Duration,
};

type TrimTarget = (async_channel::Sender<crate::AppMsg>, rune::Waker);
static TRIM: Mutex<Option<TrimTarget>> = Mutex::new(None);
pub fn register_trim(tx: async_channel::Sender<crate::AppMsg>, wake: rune::Waker) {
    *TRIM.lock().unwrap_or_else(|e| e.into_inner()) = Some((tx, wake));
    show_asked_page();
}

/// The page a widget was pressed for, until the app is there to show it.
static ASKED_PAGE: Mutex<Option<crate::View>> = Mutex::new(None);

fn show_asked_page() {
    let asked = || ASKED_PAGE.lock().unwrap_or_else(|e| e.into_inner());
    if asked().is_none() {
        return;
    }
    if let Some((tx, wake)) = TRIM.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        let _ = tx.try_send(crate::AppMsg::Ui(Box::new(move |s| {
            if let Some(view) = asked().take() {
                s.set_view(view);
            }
        })));
        wake();
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeOpenPage<'local>(
    mut env: JNIEnv<'local>,
    _: JClass<'local>,
    page: JString<'local>,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let view = match java_text(&mut env, &page).as_str() {
            "calendar" => crate::View::Calendar,
            "deadlines" => crate::View::Deadlines,
            _ => return,
        };
        *ASKED_PAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(view);
        show_asked_page();
    }));
}
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeTrimMemory(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    level: i32,
) {
    let _ = std::panic::catch_unwind(|| {
        if let Some((tx, wake)) = TRIM.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            let _ = tx.try_send(crate::AppMsg::TrimMemory(level));
            wake();
        }
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeSystemThemeChanged(
    _: JNIEnv<'_>,
    _: JClass<'_>,
) {
    let _ = std::panic::catch_unwind(|| {
        if let Some((tx, wake)) = TRIM.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            let _ = tx.try_send(crate::AppMsg::SystemThemeChanged);
            wake();
        }
    });
}

pub fn is_dark_mode() -> bool {
    with_bridge(|env, obj| Ok(env.call_method(obj, "isDarkMode", "()Z", &[])?.z()?)).unwrap_or(true)
}

pub fn set_light_system_bars(light: bool) {
    let _ = with_bridge(|env, obj| {
        env.call_method(
            obj,
            "setLightSystemBars",
            "(Z)V",
            &[JValue::Bool(light as u8)],
        )?;
        Ok(())
    });
}

/// Ask Android's Bionic Scudo allocator to return unused freed heap pages to the OS.
pub fn purge_heap() {
    // Bionic <malloc.h>: M_PURGE = -101.
    const M_PURGE: std::ffi::c_int = -101;
    unsafe extern "C" {
        fn mallopt(param: std::ffi::c_int, value: std::ffi::c_int) -> std::ffi::c_int;
    }
    unsafe {
        let _ = mallopt(M_PURGE, 0);
    }
}

pub fn set_ui_zoom(zoom: f32) {
    use std::sync::atomic::{AtomicU32, Ordering};
    static LAST_ZOOM: AtomicU32 = AtomicU32::new(0);
    let clean = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    let bits = clean.to_bits();
    if LAST_ZOOM.load(Ordering::Relaxed) == bits {
        return;
    }
    if with_bridge(|env, obj| {
        env.call_method(obj, "setUiZoom", "(F)V", &[JValue::Float(clean)])?;
        Ok(())
    })
    .is_ok()
    {
        LAST_ZOOM.store(bits, Ordering::Relaxed);
    }
}

pub fn close_pdf(path: &Path) {
    let _ = with_bridge(|env, bridge| {
        let path = env.new_string(path.to_string_lossy())?;
        env.call_method(
            bridge,
            "closePdfIfPath",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&path)],
        )?;
        Ok(())
    });
}

fn java_text(env: &mut JNIEnv<'_>, value: &JString<'_>) -> String {
    if value.is_null() {
        return String::new();
    }
    match env.get_string(value).map(String::from) {
        Ok(text) => text,
        Err(_) => {
            let _ = env.exception_clear();
            String::new()
        }
    }
}
pub fn clear_profile() -> Result<()> {
    with_bridge(|env, obj| {
        if !env
            .call_method(obj, "clearWebViewProfile", "()Z", &[])?
            .z()?
        {
            bail!("WebView profile clear timed out");
        }
        Ok(())
    })
}
pub fn waiting_for_permission() -> bool {
    with_bridge(|env, obj| {
        Ok(env
            .call_method(obj, "waitingForInstallPermission", "()Z", &[])?
            .z()?)
    })
    .unwrap_or(false)
}
struct BridgeState {
    vm: JavaVM,
    bridge_obj: GlobalRef,
    files_dir: PathBuf,
    cache_dir: PathBuf,
    downloads_dir: PathBuf,
}

static BRIDGE: OnceLock<Mutex<Option<BridgeState>>> = OnceLock::new();
static LOGIN_WAITERS: OnceLock<Mutex<Option<mpsc::Sender<Result<WebLoginOutcome, String>>>>> =
    OnceLock::new();
static SILENT_LOGIN_WAITERS: OnceLock<Mutex<Option<mpsc::Sender<WebLoginOutcome>>>> =
    OnceLock::new();

#[derive(Clone, Debug)]
pub enum WebLoginOutcome {
    Cookie(String),
    NeedsInteractive(String),
    MfaRequired,
    Offline,
    InvalidCredentials,
}

static MFA_PROMPT: Mutex<Option<crate::auth::MfaPrompt>> = Mutex::new(None);

/// Called from Kotlin when a silent sign-in is waiting for an Authenticator approval.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeOnMfaPrompt<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    code: JString<'local>,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let code: String = java_text(&mut env, &code)
            .chars()
            .filter(char::is_ascii_digit)
            .take(6)
            .collect();
        let show = MFA_PROMPT.lock().ok().and_then(|g| g.clone());
        if let Some(show) = show {
            show(&code);
        }
    }));
}

fn bridge_slot() -> &'static Mutex<Option<BridgeState>> {
    BRIDGE.get_or_init(|| Mutex::new(None))
}

fn login_waiter_slot() -> &'static Mutex<Option<mpsc::Sender<Result<WebLoginOutcome, String>>>> {
    LOGIN_WAITERS.get_or_init(|| Mutex::new(None))
}

fn silent_login_waiter_slot() -> &'static Mutex<Option<mpsc::Sender<WebLoginOutcome>>> {
    SILENT_LOGIN_WAITERS.get_or_init(|| Mutex::new(None))
}

/// Called from Kotlin `RustZoneBridge.nativeInit(...)` in `RustZoneActivity.onCreate`.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeInit<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bridge_instance: JObject<'local>,
    files_dir: JString<'local>,
    cache_dir: JString<'local>,
    downloads_dir: JString<'local>,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(vm) = env.get_java_vm() else {
            return;
        };
        let Ok(bridge_obj) = env.new_global_ref(bridge_instance) else {
            return;
        };
        let files = java_text(&mut env, &files_dir);
        let cache = java_text(&mut env, &cache_dir);
        let downloads = java_text(&mut env, &downloads_dir);
        if files.is_empty() || cache.is_empty() || downloads.is_empty() {
            return;
        }
        if let Ok(mut guard) = bridge_slot().lock() {
            *guard = Some(BridgeState {
                vm,
                bridge_obj,
                files_dir: PathBuf::from(files),
                cache_dir: PathBuf::from(cache),
                downloads_dir: PathBuf::from(downloads),
            });
        }
    }));
}

/// Called from Kotlin `RustZoneActivity.onStop()` so pending debounced state/cache writes
/// are flushed before Android's LMKD can kill the backgrounded process.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeFlushWrites<'local>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
) {
    let _ = std::panic::catch_unwind(|| {
        crate::cache::flush_writes();
    });
}

/// Called from Kotlin when `WebLoginActivity` finishes with either a cookie header or an error/cancellation.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeOnWebLoginResult<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    cookie_header: JString<'local>,
    error_message: JString<'local>,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let cookie = java_text(&mut env, &cookie_header);
        let error = java_text(&mut env, &error_message);

        let tx = login_waiter_slot().lock().ok().and_then(|mut g| g.take());
        if let Some(tx) = tx {
            if !cookie.trim().is_empty() {
                let _ = tx.send(Ok(WebLoginOutcome::Cookie(cookie)));
            } else if error == "invalid_credentials" {
                let _ = tx.send(Ok(WebLoginOutcome::InvalidCredentials));
            } else {
                let msg = if error.trim().is_empty() {
                    "Sign-in was cancelled.".to_owned()
                } else {
                    error
                };
                let _ = tx.send(Err(msg));
            }
        }
    }));
}

/// Called from Kotlin when silent offscreen WebView re-auth completes.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeOnSilentLoginResult<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    status: JString<'local>,
    cookie_header: JString<'local>,
) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let status_str = java_text(&mut env, &status);
        let cookie = java_text(&mut env, &cookie_header);

        let outcome = match status_str.as_str() {
            "ok" if !cookie.trim().is_empty() => WebLoginOutcome::Cookie(cookie),
            "invalid_credentials" => WebLoginOutcome::InvalidCredentials,
            "mfa" => WebLoginOutcome::MfaRequired,
            "offline" => WebLoginOutcome::Offline,
            "no_credentials" => {
                WebLoginOutcome::NeedsInteractive(crate::auth::KEYRING_UNAVAILABLE.into())
            }
            "timeout" => WebLoginOutcome::NeedsInteractive("silent sign-in timed out".into()),
            _ => WebLoginOutcome::NeedsInteractive("silent sign-in did not finish".into()),
        };

        let tx = silent_login_waiter_slot()
            .lock()
            .ok()
            .and_then(|mut g| g.take());
        if let Some(tx) = tx {
            let _ = tx.send(outcome);
        }
    }));
}

pub fn files_dir() -> PathBuf {
    bridge_slot()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.files_dir.clone()))
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/rustzone/files"))
}

pub fn cache_dir() -> PathBuf {
    bridge_slot()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.cache_dir.clone()))
        .unwrap_or_else(|| PathBuf::from("/data/local/tmp/rustzone/cache"))
}

pub fn downloads_dir() -> PathBuf {
    bridge_slot()
        .lock()
        .ok()
        .and_then(|g| g.as_ref().map(|b| b.downloads_dir.clone()))
        .unwrap_or_else(|| files_dir().join("LearningZone"))
}

fn with_bridge<T>(f: impl FnOnce(&mut JNIEnv<'_>, &JObject<'_>) -> Result<T>) -> Result<T> {
    let (vm_ptr, bridge_ref) = {
        let guard = bridge_slot()
            .lock()
            .map_err(|_| anyhow!("Android bridge mutex poisoned"))?;
        let state = guard
            .as_ref()
            .ok_or_else(|| anyhow!("Android bridge is not initialized"))?;
        (state.vm.get_java_vm_pointer(), state.bridge_obj.clone())
    };
    // SAFETY: `vm_ptr` comes from the live process-wide `JavaVM` stored in `BRIDGE`.
    let vm = unsafe { JavaVM::from_raw(vm_ptr) }.context("Failed to acquire JavaVM handle")?;
    let mut env = vm
        .attach_current_thread_permanently()
        .context("Failed to attach thread to Android JVM")?;
    let result = env.with_local_frame(32, |env| f(env, bridge_ref.as_obj()));
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
    result
}

pub fn open_target(target: &str) -> Result<()> {
    with_bridge(|env, bridge| {
        let jtarget = env.new_string(target)?;
        let ok = env
            .call_method(
                bridge,
                "openTarget",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&jtarget)],
            )?
            .z()?;
        if !ok {
            bail!("No Android app could open {target}");
        }
        Ok(())
    })
}

pub fn send_notification(title: &str, body: &str) {
    let _ = with_bridge(|env, bridge| {
        let jtitle = env.new_string(title)?;
        let jbody = env.new_string(body)?;
        let _ = env.call_method(
            bridge,
            "sendNotification",
            "(Ljava/lang/String;Ljava/lang/String;)V",
            &[JValue::Object(&jtitle), JValue::Object(&jbody)],
        );
        Ok(())
    });
}

/// Hands the widgets what they show. An empty payload clears it.
pub fn update_widget(payload: &str) {
    let _ = with_bridge(|env, bridge| {
        let json = env.new_string(payload)?;
        env.call_method(
            bridge,
            "updateWidget",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&json)],
        )?;
        Ok(())
    });
}

/// The checks that are running, by job. Setting a flag stops that one.
static SYNCS: Mutex<Vec<(jint, Arc<AtomicBool>)>> = Mutex::new(Vec::new());

/// Called from `SyncJobService` on its own thread, usually without an activity.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeSync(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    job: jint,
) {
    let cancel = Arc::new(AtomicBool::new(false));
    let syncs = || SYNCS.lock().unwrap_or_else(|e| e.into_inner());
    syncs().push((job, cancel.clone()));
    let _ = std::panic::catch_unwind(|| {
        match crate::sync::run(&crate::cache::default_cookie_path(), &cancel) {
            Ok(summary) => println!("Background check: {summary}"),
            Err(e) => eprintln!("Background check: {e:#}"),
        }
    });
    syncs().retain(|(_, running)| !Arc::ptr_eq(running, &cancel));
}

/// Called when Android takes a job's time away.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwlp_rustzone_RustZoneBridge_nativeStopSync(
    _: JNIEnv<'_>,
    _: JClass<'_>,
    job: jint,
) {
    let syncs = SYNCS.lock().unwrap_or_else(|e| e.into_inner());
    for (_, cancel) in syncs.iter().filter(|(id, _)| *id == job) {
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Launches `WebLoginActivity` for DMU LearningZone SSO + MFA and waits for the captured cookies.
fn wait_login<T>(
    rx: mpsc::Receiver<T>,
    timeout: Duration,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<T, mpsc::RecvTimeoutError> {
    let deadline = std::time::Instant::now() + timeout;
    while std::time::Instant::now() < deadline
        && !cancel.is_some_and(|c| c.load(std::sync::atomic::Ordering::Relaxed))
    {
        match rx.recv_timeout(Duration::from_millis(150)) {
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            other => return other,
        }
    }
    let _ = with_bridge(|env, obj| {
        env.call_method(obj, "cancelLogin", "()V", &[])?;
        Ok(())
    });
    Err(mpsc::RecvTimeoutError::Timeout)
}
pub fn webview_login(
    start_url: &str,
    timeout: Duration,
    use_saved: bool,
    supplied: &str,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<WebLoginOutcome> {
    let (tx, rx) = mpsc::channel();
    {
        let mut guard = login_waiter_slot()
            .lock()
            .map_err(|_| anyhow!("Login waiter mutex poisoned"))?;
        if guard.is_some() {
            bail!("Login already active");
        }
        *guard = Some(tx);
    }

    let launch_res = with_bridge(|env, bridge| {
        let jurl = env.new_string(start_url)?;
        let jsupplied = env.new_string(supplied)?;
        let ok = env
            .call_method(
                bridge,
                "launchWebLogin",
                "(Ljava/lang/String;ZLjava/lang/String;)Z",
                &[
                    JValue::Object(&jurl),
                    JValue::Bool(use_saved as u8),
                    JValue::Object(&jsupplied),
                ],
            )?
            .z()?;
        if !ok {
            bail!("Could not launch Android WebView sign-in activity");
        }
        Ok(())
    });

    if let Err(err) = launch_res {
        if let Ok(mut g) = login_waiter_slot().lock() {
            *g = None;
        }
        return Err(err);
    }

    match wait_login(rx, timeout, cancel) {
        Ok(Ok(outcome)) => Ok(outcome),
        Ok(Err(msg)) => bail!("{msg}"),
        Err(_) => {
            if let Ok(mut g) = login_waiter_slot().lock() {
                *g = None;
            }
            bail!("Timed out waiting for WebView sign-in")
        }
    }
}

/// Runs offscreen WebView auto-sign-in using persisted Microsoft KMSI cookies and/or Android Keystore credentials.
pub fn silent_webview_login(
    start_url: &str,
    timeout: Duration,
    use_saved: bool,
    supplied: &str,
    on_mfa: Option<crate::auth::MfaPrompt>,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Result<WebLoginOutcome> {
    let wait_for_mfa = on_mfa.is_some();
    let (tx, rx) = mpsc::channel();
    {
        let mut guard = silent_login_waiter_slot()
            .lock()
            .map_err(|_| anyhow!("Silent login waiter mutex poisoned"))?;
        if guard.is_some() {
            bail!("Login already active");
        }
        *guard = Some(tx);
    }

    if let Ok(mut g) = MFA_PROMPT.lock() {
        *g = on_mfa;
    }
    let launch_res = with_bridge(|env, bridge| {
        let jurl = env.new_string(start_url)?;
        let jsupplied = env.new_string(supplied)?;
        let ok = env
            .call_method(
                bridge,
                "launchSilentWebLogin",
                "(Ljava/lang/String;ZLjava/lang/String;Z)Z",
                &[
                    JValue::Object(&jurl),
                    JValue::Bool(use_saved as u8),
                    JValue::Object(&jsupplied),
                    JValue::Bool(wait_for_mfa as u8),
                ],
            )?
            .z()?;
        if !ok {
            bail!("Could not launch silent Android WebView sign-in");
        }
        Ok(())
    });

    if let Err(err) = launch_res {
        if let Ok(mut g) = silent_login_waiter_slot().lock() {
            *g = None;
        }
        return Err(err);
    }

    let result = wait_login(rx, timeout, cancel);
    if let Ok(mut g) = MFA_PROMPT.lock() {
        *g = None;
    }
    match result {
        Ok(outcome) => Ok(outcome),
        Err(_) => {
            if let Ok(mut g) = silent_login_waiter_slot().lock() {
                *g = None;
            }
            Ok(WebLoginOutcome::NeedsInteractive(
                "silent sign-in timed out".into(),
            ))
        }
    }
}

pub fn has_webview_profile() -> bool {
    with_bridge(|env, bridge| {
        let origin = env.new_string(crate::instance::origin())?;
        let ok = env
            .call_method(
                bridge,
                "hasWebViewProfile",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&origin)],
            )?
            .z()?;
        Ok(ok)
    })
    .unwrap_or(false)
}

pub fn save_credentials(json_payload: &str) -> Result<()> {
    with_bridge(|env, bridge| {
        let jpayload = env.new_string(json_payload)?;
        let ok = env
            .call_method(
                bridge,
                "saveCredentials",
                "(Ljava/lang/String;)Z",
                &[JValue::Object(&jpayload)],
            )?
            .z()?;
        if !ok {
            bail!("Failed to encrypt and save credentials in Android Keystore");
        }
        Ok(())
    })
}

pub fn load_credentials() -> Option<String> {
    with_bridge(|env, bridge| {
        let obj = env
            .call_method(bridge, "loadCredentials", "()Ljava/lang/String;", &[])?
            .l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let jstr = JString::from(obj);
        let s: String = env.get_string(&jstr)?.into();
        Ok(Some(s))
    })
    .ok()
    .flatten()
}

pub fn clear_credentials() -> Result<()> {
    with_bridge(|env, bridge| {
        let _ = env.call_method(bridge, "clearCredentials", "()Z", &[])?;
        Ok(())
    })
}

/// Inspects a PDF via Android's `android.graphics.pdf.PdfRenderer` and returns each page's aspect ratio (`h / w`).
pub fn pdf_inspect_aspects(pdf_path: &Path) -> Result<Vec<f32>> {
    let path_str = pdf_path
        .to_str()
        .ok_or_else(|| anyhow!("Invalid UTF-8 PDF path"))?;
    with_bridge(|env, bridge| {
        let jpath = env.new_string(path_str)?;
        let obj = env
            .call_method(
                bridge,
                "inspectPdfAspects",
                "(Ljava/lang/String;)[F",
                &[JValue::Object(&jpath)],
            )?
            .l()?;
        if obj.is_null() {
            bail!("Android PdfRenderer could not open {}", pdf_path.display());
        }
        let arr = JFloatArray::from(obj);
        let len = env.get_array_length(&arr)?.max(0) as usize;
        let mut aspects = vec![1.414f32; len];
        if len > 0 {
            env.get_float_array_region(&arr, 0, &mut aspects)?;
        }
        Ok(aspects)
    })
}

/// Renders a single PDF page via Android's `PdfRenderer` into `(width, height, rgba_bytes)`.
pub fn pdf_render_page(
    pdf_path: &Path,
    page_index: usize,
    target_width_px: u32,
) -> Result<(u32, u32, std::sync::Arc<[u8]>)> {
    // Kotlin reuses the staging buffer. Hold this lock through the Rust copy.
    static RENDER: Mutex<()> = Mutex::new(());
    let _guard = RENDER.lock().unwrap_or_else(|e| e.into_inner());
    let path_str = pdf_path
        .to_str()
        .ok_or_else(|| anyhow!("Invalid UTF-8 PDF path"))?;
    with_bridge(|env, bridge| {
        let jpath = env.new_string(path_str)?;
        let obj = env
            .call_method(
                bridge,
                "renderPdfPage",
                "(Ljava/lang/String;II)Ljava/nio/ByteBuffer;",
                &[
                    JValue::Object(&jpath),
                    JValue::Int(page_index as i32),
                    JValue::Int(target_width_px.clamp(128, 2400) as i32),
                ],
            )?
            .l()?;
        if obj.is_null() {
            bail!("Android PdfRenderer failed to render page {page_index}");
        }
        let buf = JByteBuffer::from(obj);
        let ptr = env.get_direct_buffer_address(&buf)?;
        let len = env.get_direct_buffer_capacity(&buf)?;
        if ptr.is_null() || len < 8 {
            bail!("Invalid rendered PDF buffer from Android PdfRenderer");
        }
        // SAFETY: `buf` is a live direct `ByteBuffer` allocated in Kotlin with `len` bytes.
        let bytes = unsafe { std::slice::from_raw_parts(ptr as *const u8, len) };
        let width = u32::from_le_bytes(bytes[0..4].try_into().unwrap());
        let height = u32::from_le_bytes(bytes[4..8].try_into().unwrap());
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if len - 8 < expected {
            bail!(
                "Rendered PDF buffer size mismatch: got {}, expected {}",
                len - 8,
                expected
            );
        }
        let rgba = std::sync::Arc::from(&bytes[8..8 + expected]);
        Ok((width, height, rgba))
    })
}

pub fn app_icon(ext: &str) -> Option<Vec<u8>> {
    with_bridge(|env, obj| {
        let ext = env.new_string(ext)?;
        let bytes = env
            .call_method(
                obj,
                "appIcon",
                "(Ljava/lang/String;)[B",
                &[JValue::Object(&ext)],
            )?
            .l()?;
        if bytes.is_null() {
            return Ok(None);
        }
        Ok(Some(env.convert_byte_array(
            jni::objects::JByteArray::from(bytes),
        )?))
    })
    .ok()
    .flatten()
}

pub fn pdf_page_layout(path: &Path, index: usize) -> Result<Option<crate::preview::PdfPageLayout>> {
    with_bridge(|env, bridge| {
        let path = env.new_string(path.to_string_lossy())?;
        let obj = env
            .call_method(
                bridge,
                "pdfPageLayout",
                "(Ljava/lang/String;I)Ljava/lang/String;",
                &[JValue::Object(&path), JValue::Int(index as i32)],
            )?
            .l()?;
        if obj.is_null() {
            return Ok(None);
        }
        let data = java_text(env, &JString::from(obj));
        Ok(Some(serde_json::from_str(&data)?))
    })
}
pub fn copy_local_file(path: &Path) -> Result<()> {
    with_bridge(|env, bridge| {
        let path = env.new_string(path.to_string_lossy())?;
        env.call_method(
            bridge,
            "copyLocalFile",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&path)],
        )?;
        Ok(())
    })
}
pub fn paste_local_files() -> Result<Vec<PathBuf>> {
    with_bridge(|env, bridge| {
        let root = env.new_string(
            crate::cache::cache_dir()
                .join("lecturer-attachments")
                .to_string_lossy(),
        )?;
        let obj = env
            .call_method(
                bridge,
                "pasteLocalFiles",
                "(Ljava/lang/String;)Ljava/lang/String;",
                &[JValue::Object(&root)],
            )?
            .l()?;
        let data = java_text(env, &JString::from(obj));
        let paths: Vec<PathBuf> = serde_json::from_str(&data)?;
        for path in &paths {
            crate::cache::touch_download(&crate::cache::cache_dir(), path);
        }
        Ok(paths)
    })
}

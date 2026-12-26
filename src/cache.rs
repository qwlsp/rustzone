use crate::api::{ActivityPost, Course, Deadline, GradeValue, NewsItem, Toc, Topic, private_dir};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};

static TEMP_FILE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Returns a unique sibling temporary path for atomic writes (e.g. `foo.pptx.part-1234-7`),
/// avoiding both cross-thread races on the same file and extension collisions (e.g. `foo.pptx` vs
/// `foo.pdf` both mapping to `foo.part`).
pub fn unique_temp_path(target: &Path) -> PathBuf {
    let seq = TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    #[cfg(windows)]
    if target.as_os_str().len() > 215 {
        return target.with_file_name(format!(".part-{pid}-{seq}"));
    }
    let mut name = target
        .file_name()
        .map(OsString::from)
        .unwrap_or_else(|| OsString::from("file"));
    name.push(format!(".part-{pid}-{seq}"));
    target.with_file_name(name)
}

fn is_temp_name(name: &str) -> bool {
    name.rsplit_once(".part-").is_some_and(|(_, suffix)| {
        suffix
            .split_once('-')
            .is_some_and(|(pid, seq)| pid.parse::<u32>().is_ok() && seq.parse::<u64>().is_ok())
    })
}

/// Removes orphaned `*.part-*` temporary files older than one hour from cache
/// directories (e.g. left behind after a crash or Android OOM kill).
pub fn sweep_stale_temp_files() {
    let cutoff = SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(3600))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let root = cache_dir();
    let mut dirs = vec![state_dir(), study_dir(), notes_dir(), root.clone()];
    dirs.extend(
        [
            "resources",
            "updates",
            "feedback",
            "page-images",
            "avatars",
            "actors",
            "lecturer-attachments",
            "meta",
            "previews",
            "partial",
        ]
        .map(|s| root.join(s)),
    );
    // Interrupted downloads can be continued for a week.
    let expired = SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(7 * 86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let yesterday = SystemTime::now()
        .checked_sub(std::time::Duration::from_secs(86400))
        .unwrap_or(SystemTime::UNIX_EPOCH);
    let partial = root.join("partial");
    let updates = root.join("updates");
    let state = state_dir();
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            // The type comes with the listing. Asking for the time needs a call per file.
            let before = |limit: SystemTime| {
                entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .is_ok_and(|m| m < limit)
            };
            if kind.is_dir() {
                if dir == updates && name.starts_with("extract-") {
                    if before(cutoff) {
                        let _ = fs::remove_dir_all(entry.path());
                    }
                } else if dir == state && name.starts_with("auth-profile-tmp-") {
                    // Left behind when the app was killed during a sign-in.
                    if before(yesterday) {
                        let _ = fs::remove_dir_all(entry.path());
                    }
                } else if dir != root && dir.starts_with(&root) {
                    dirs.push(entry.path());
                }
            } else if kind.is_file()
                && ((dir == partial || dir == updates) && before(expired)
                    || is_temp_name(&name) && before(cutoff))
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

/// Atomically moves `from` onto `to`, retrying briefly on Windows if Defender, Search Indexer,
/// or a concurrent reader transiently holds a handle on the target.
pub fn rename_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "windows")]
    {
        const DELAYS_MS: [u64; 8] = [15, 30, 60, 100, 150, 250, 400, 600];
        let mut last_err = None;
        for (attempt, &delay_ms) in std::iter::once(&0).chain(DELAYS_MS.iter()).enumerate() {
            if attempt > 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            match fs::rename(from, to) {
                Ok(()) => return Ok(()),
                Err(err)
                    if err.kind() == std::io::ErrorKind::PermissionDenied
                        || matches!(err.raw_os_error(), Some(5 | 32 | 33)) =>
                {
                    last_err = Some(err);
                }
                Err(err) => return Err(err),
            }
        }
        Err(last_err.unwrap_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::PermissionDenied, "rename failed")
        }))
    }

    #[cfg(not(target_os = "windows"))]
    {
        fs::rename(from, to)
    }
}

pub fn cache_dir() -> PathBuf {
    crate::instance::scoped(crate::platform::cache_dir())
}

pub fn state_dir() -> PathBuf {
    crate::instance::scoped(crate::platform::state_dir())
}

/// The same URL-isolated path used for submission and feedback downloads.
pub fn assignment_file_cache_path(root: &Path, name: &str, url: &str) -> PathBuf {
    root.join("feedback")
        .join(assignment_file_id(url).to_string())
        .join(sanitize_name(name, "attachment", 140))
}

pub fn assignment_file_id(url: &str) -> u64 {
    url.bytes().fold(0xcbf29ce484222325, |hash, b| {
        (hash ^ b as u64).wrapping_mul(0x100000001b3)
    })
}

/// Default cookie file path under `$XDG_STATE_HOME/rustzone/cookie` (persists across reboots).
pub fn default_cookie_path() -> PathBuf {
    state_dir().join("cookie")
}

/// Accepts a copied `Cookie:` header or its value.
pub(crate) fn clean_cookie(raw: &str) -> Result<&str> {
    let trimmed = raw.trim();
    let cookie = if trimmed
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("cookie:"))
    {
        trimmed[7..].trim()
    } else {
        trimmed
    };
    ensure!(
        !cookie.is_empty() && !cookie.contains(['\n', '\r']) && cookie.contains('='),
        "Cookie must be a single line containing key=value pairs."
    );
    Ok(cookie)
}

pub fn save_cookie_atomic(path: &Path, raw: &str) -> Result<()> {
    let cookie = clean_cookie(raw)?;
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
        && !parent.exists()
    {
        private_dir(parent)?;
    }
    let temp = unique_temp_path(path);
    let result = (|| -> Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut file = opts.open(&temp)?;
        file.write_all(cookie.as_bytes())?;
        file.sync_all()?;
        drop(file);
        rename_replacing(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

// Never overwrite durable data with defaults after a failed read or backup.
static BLOCKED_WRITES: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());
fn protect_unreadable(path: &Path, error: std::io::Error) {
    BLOCKED_WRITES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(path.to_owned());
    storage_notice(format!(
        "Could not preserve {}. Saving disabled for this file until restart. {error}",
        path.display()
    ));
}

pub(crate) fn write_json_atomic<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    write_atomic(path, |file| Ok(serde_json::to_writer(file, value)?))
}

/// Replaces a file all at once, so that nobody reads half of it.
pub(crate) fn write_atomic(
    path: &Path,
    write: impl FnOnce(&mut std::io::BufWriter<fs::File>) -> Result<()>,
) -> Result<()> {
    if BLOCKED_WRITES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|p| p == path)
    {
        anyhow::bail!("Saving disabled for unreadable file {}", path.display());
    }
    let temp = unique_temp_path(path);
    let result = (|| -> Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let file = match opts.open(&temp) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Some(parent) = path.parent() {
                    private_dir(parent)?;
                }
                opts.open(&temp)?
            }
            Err(e) => return Err(e.into()),
        };
        let mut file = std::io::BufWriter::with_capacity(32 * 1024, file);
        write(&mut file)?;
        file.flush()?;
        if durable(path) {
            file.get_ref().sync_all()?;
        }
        drop(file);
        rename_replacing(&temp, path)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn durable(path: &Path) -> bool {
    path.starts_with(state_dir()) || path.starts_with(study_dir())
}
#[cfg(test)]
thread_local! { static TEST_NOTICE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
#[test]
fn drafts_in_subfolders_are_saved_durably() {
    assert!(durable(&state_dir().join("state.json")));
    assert!(durable(&state_dir().join("drafts").join("7.json")));
    assert!(!durable(&cache_dir().join("news").join("7.json")));
}
#[cfg(test)]
pub fn take_storage_notice() -> Option<String> {
    TEST_NOTICE.with(|notice| notice.take())
}
#[cfg(test)]
fn storage_notice(message: String) {
    TEST_NOTICE.with(|notice| notice.replace(Some(message)));
}
#[cfg(not(test))]
static STORAGE_NOTICE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
#[cfg(not(test))]
pub fn take_storage_notice() -> Option<String> {
    STORAGE_NOTICE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take()
}
#[cfg(not(test))]
fn storage_notice(message: String) {
    eprintln!("{message}");
    *STORAGE_NOTICE.lock().unwrap_or_else(|e| e.into_inner()) = Some(message);
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    read_json_inner(path, || durable(path))
}

fn read_json_inner<T: DeserializeOwned>(path: &Path, is_durable: impl Fn() -> bool) -> Option<T> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound && is_durable() {
                protect_unreadable(path, error);
            }
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(data) => Some(data),
        Err(e) => {
            if is_durable() {
                let mut backup = path.as_os_str().to_owned();
                backup.push(format!(
                    ".corrupt-{}-{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos(),
                    TEMP_FILE_SEQ.fetch_add(1, Ordering::Relaxed)
                ));
                let backup = PathBuf::from(backup);
                match fs::rename(path, &backup) {
                    Ok(()) => storage_notice(format!(
                        "Invalid data preserved at {}: {e}",
                        backup.display()
                    )),
                    Err(err) => protect_unreadable(path, err),
                }
            }
            None
        }
    }
}

pub(crate) fn read_json_with_mtime<T: DeserializeOwned>(
    path: &Path,
) -> Option<(T, Option<SystemTime>)> {
    let mut file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok());
    let mut bytes = Vec::with_capacity(meta.map_or(0, |m| m.len().min(64 * 1024 * 1024) as usize));
    std::io::Read::read_to_end(&mut file, &mut bytes).ok()?;
    let value = serde_json::from_slice(&bytes).ok()?;
    Some((value, mtime))
}

pub(crate) const SEARCH_INDEX: &str = "fulltext_index.json";

// One pending snapshot per file. A barrier drains preceding writes on normal exit.
type WriteTask = Box<dyn FnOnce() + Send>;
type Pending = std::sync::Arc<std::sync::Mutex<HashMap<PathBuf, WriteTask>>>;
struct Writer {
    pending: Pending,
    signal: std::sync::mpsc::SyncSender<Option<std::sync::mpsc::Sender<()>>>,
}
static WRITER: std::sync::OnceLock<Writer> = std::sync::OnceLock::new();
/// The search index can take a third of a second to write. Notes and settings don't wait for it.
static INDEX_WRITER: std::sync::OnceLock<Writer> = std::sync::OnceLock::new();

pub(crate) fn save_snapshot(path: PathBuf, value: impl Serialize + Send + 'static) {
    queue_write(path.clone(), move || {
        if let Err(e) = write_json_atomic(&path, &value) {
            storage_notice(format!("Could not save {}: {e}", path.display()));
        }
    });
}
pub(crate) fn queue_write(path: PathBuf, task: impl FnOnce() + Send + 'static) {
    let writer = if path.ends_with(SEARCH_INDEX) {
        &INDEX_WRITER
    } else {
        &WRITER
    };
    writer
        .get_or_init(Writer::start)
        .queue(path, Box::new(task));
}

impl Writer {
    fn start() -> Self {
        let pending: Pending = Default::default();
        let tasks = pending.clone();
        let (signal, rx) = std::sync::mpsc::sync_channel::<Option<std::sync::mpsc::Sender<()>>>(4);
        std::thread::spawn(move || {
            const DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(500);
            while let Ok(mut barrier) = rx.recv() {
                if barrier.is_none() {
                    let deadline = std::time::Instant::now() + DEBOUNCE;
                    while let Some(rem) = deadline.checked_duration_since(std::time::Instant::now())
                    {
                        match rx.recv_timeout(rem) {
                            Ok(Some(done)) => {
                                barrier = Some(done);
                                break;
                            }
                            Ok(None) => continue,
                            Err(_) => break,
                        }
                    }
                }
                let batch = std::mem::take(&mut *tasks.lock().unwrap_or_else(|e| e.into_inner()));
                for task in batch.into_values() {
                    if std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)).is_err() {
                        eprintln!("Cache write failed");
                    }
                }
                if let Some(done) = barrier {
                    let _ = done.send(());
                }
            }
        });
        Self { pending, signal }
    }

    fn queue(&self, path: PathBuf, task: WriteTask) {
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(path, task);
        let _ = self.signal.try_send(None);
    }
}

pub fn flush_writes() {
    let (tx, rx) = std::sync::mpsc::channel();
    for writer in [&WRITER, &INDEX_WRITER].into_iter().filter_map(|w| w.get()) {
        let _ = writer.signal.send(Some(tx.clone()));
    }
    // Ends once every writer has answered and dropped its sender.
    drop(tx);
    while rx.recv().is_ok() {}
}

// Keep the existing JSON format. Bind a sidecar validator to the exact local
// file and API route, and recover with an unconditional GET on a cache miss.
#[derive(Deserialize, Serialize)]
struct Validator {
    route: String,
    tag: String,
    modified: std::time::SystemTime,
    length: u64,
}

pub(crate) fn revalidate<T: Serialize + DeserializeOwned + Clone + Send + 'static>(
    file: &Path,
    route: &str,
    get: impl Fn(Option<&str>) -> Result<Option<(T, Option<String>)>>,
) -> Result<T> {
    let sidecar = file.with_extension("etag");
    let validator = read_json::<Validator>(&sidecar).filter(|v| {
        v.route == route
            && file.metadata().is_ok_and(|m| {
                m.len() == v.length && m.modified().ok().is_some_and(|t| t >= v.modified)
            })
    });
    let had_validator = validator.is_some();
    let response = get(validator.as_ref().map(|v| v.tag.as_str()))?;
    let (value, tag) = if let Some(data) = response {
        data
    } else if validator.is_some()
        && let Some(value) = read_json(file)
    {
        if let Ok(f) = fs::OpenOptions::new().write(true).open(file) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
        return Ok(value);
    } else {
        get(None)?.ok_or_else(|| anyhow::anyhow!("Missing data for unchanged resource"))?
    };
    if write_json_atomic(file, &value).is_ok() {
        if let Some(tag) = tag
            && let Ok(meta) = file.metadata()
            && let Ok(modified) = meta.modified()
        {
            let _ = write_json_atomic(
                &sidecar,
                &Validator {
                    route: route.to_owned(),
                    tag,
                    modified,
                    length: meta.len(),
                },
            );
        } else if had_validator {
            let _ = fs::remove_file(sidecar);
        }
    }
    Ok(value)
}

pub fn load_courses() -> Option<Vec<Course>> {
    read_json(&cache_dir().join("courses.json"))
}

pub fn save_courses(courses: &[Course]) {
    let mut ids: HashSet<_> = courses.iter().map(|c| c.id).collect();
    let root = cache_dir();
    let key = root.join("meta");
    if !ids.is_empty() {
        queue_write(key.clone(), move || {
            // The university has announcements too.
            ids.extend(crate::account::load_organization().map(|o| o.id));
            for e in fs::read_dir(key).into_iter().flatten().flatten() {
                let path = e.path();
                if matches!(
                    path.extension().and_then(|e| e.to_str()),
                    Some("json" | "etag")
                ) && let Some((name, id)) = path
                    .file_stem()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.rsplit_once('-'))
                    && matches!(
                        name,
                        "activity"
                            | "toc"
                            | "grades"
                            | "news"
                            | "deadlines"
                            | "scheme"
                            | "checklists"
                    )
                    && let Ok(id) = id.parse::<u64>()
                    && !ids.contains(&id)
                {
                    let _ = fs::remove_file(path);
                }
            }
        });
    }
    save_snapshot(root.join("courses.json"), courses.to_vec());
}

pub(crate) fn load_toc_with_mtime(course_id: u64) -> Option<(Toc, Option<SystemTime>)> {
    read_json_with_mtime(
        &cache_dir()
            .join("meta")
            .join(format!("toc-{course_id}.json")),
    )
    .map(|(toc, mtime): (Toc, _)| (toc.with_course(course_id), mtime))
}

pub(crate) fn load_news_with_mtime(course_id: u64) -> Option<(Vec<NewsItem>, Option<SystemTime>)> {
    let (mut items, mtime): (Vec<NewsItem>, _) = read_json_with_mtime(
        &cache_dir()
            .join("meta")
            .join(format!("news-{course_id}.json")),
    )?;
    items.retain(|n| !n.is_hidden);
    items.sort_by(|a, b| b.start_date.cmp(&a.start_date));
    Some((items, mtime))
}

pub(crate) fn load_grades_with_mtime(
    course_id: u64,
) -> Option<(Vec<GradeValue>, Option<SystemTime>)> {
    read_json_with_mtime(
        &cache_dir()
            .join("meta")
            .join(format!("grades-{course_id}.json")),
    )
}

pub(crate) fn load_deadlines_with_mtime(
    course_id: u64,
) -> Option<(Vec<Deadline>, Option<SystemTime>)> {
    read_json_with_mtime(
        &cache_dir()
            .join("meta")
            .join(format!("deadlines-{course_id}.json")),
    )
}

pub(crate) fn cached_course_image_with_mtime(
    course_id: u64,
) -> Option<(PathBuf, Option<SystemTime>)> {
    let target = cache_dir().join(format!("course-{course_id}.image"));
    let meta = fs::metadata(&target).ok()?;
    meta.is_file().then(|| (target, meta.modified().ok()))
}

pub fn load_toc(course_id: u64) -> Option<Toc> {
    read_json(
        &cache_dir()
            .join("meta")
            .join(format!("toc-{course_id}.json")),
    )
    .map(|toc: Toc| toc.with_course(course_id))
}

pub fn load_news(course_id: u64) -> Option<Vec<NewsItem>> {
    let mut items: Vec<NewsItem> = read_json(
        &cache_dir()
            .join("meta")
            .join(format!("news-{course_id}.json")),
    )?;
    items.retain(|n| !n.is_hidden);
    items.sort_by(|a, b| b.start_date.cmp(&a.start_date));
    Some(items)
}

pub fn load_activity_feed(course_id: u64) -> Option<Vec<ActivityPost>> {
    read_json(
        &cache_dir()
            .join("meta")
            .join(format!("activity-{course_id}.json")),
    )
    .map(crate::api::unique_posts)
}

pub fn save_activity_feed(course_id: u64, items: &[ActivityPost]) {
    save_snapshot(
        cache_dir()
            .join("meta")
            .join(format!("activity-{course_id}.json")),
        items.to_vec(),
    );
}

pub fn load_grades(course_id: u64) -> Option<Vec<GradeValue>> {
    read_json(
        &cache_dir()
            .join("meta")
            .join(format!("grades-{course_id}.json")),
    )
}

pub fn load_deadlines(course_id: u64) -> Option<Vec<Deadline>> {
    read_json(
        &cache_dir()
            .join("meta")
            .join(format!("deadlines-{course_id}.json")),
    )
}

pub fn save_deadlines(course_id: u64, deadlines: &[Deadline]) {
    save_snapshot(
        cache_dir()
            .join("meta")
            .join(format!("deadlines-{course_id}.json")),
        deadlines.to_vec(),
    );
}

pub fn cached_course_image(course_id: u64) -> Option<PathBuf> {
    let target = cache_dir().join(format!("course-{course_id}.image"));
    target.is_file().then_some(target)
}

pub fn downloads_dir() -> PathBuf {
    crate::platform::downloads_dir()
}

fn is_windows_reserved_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    matches!(
        stem.to_ascii_uppercase().as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

fn truncate_preserving_ext(s: &str, max_len: usize) -> String {
    if s.chars().count() <= max_len {
        return s.to_owned();
    }
    if let Some((stem, ext)) = s.rsplit_once('.')
        && !stem.is_empty()
        && !ext.is_empty()
        && ext.len() <= 10
        && ext.chars().all(|c| c.is_ascii_alphanumeric())
    {
        let ext_budget = ext.len() + 1;
        if max_len > ext_budget {
            let kept_stem: String = stem.chars().take(max_len - ext_budget).collect();
            let kept_stem = kept_stem.trim().trim_matches('.');
            if !kept_stem.is_empty() {
                return format!("{kept_stem}.{ext}");
            }
        }
    }
    s.chars().take(max_len).collect()
}

/// Decodes `%XX` sequences and strips unsafe filesystem characters so downloaded
/// course/module folders and filenames look clean in any file manager.
pub fn sanitize_name(raw: &str, fallback: &str, max_len: usize) -> String {
    let decoded = percent_decode(raw).replace("..", " ");
    let mut cleaned = String::with_capacity(decoded.len());
    let mut last_space = false;
    for ch in decoded.chars() {
        let safe = match ch {
            '/' | '\\' | '\0' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        };
        if safe.is_whitespace() {
            if !last_space && !cleaned.is_empty() {
                cleaned.push(' ');
            }
            last_space = true;
        } else {
            cleaned.push(safe);
            last_space = false;
        }
    }
    let trimmed = cleaned.trim().trim_matches('.');
    let truncated = truncate_preserving_ext(trimmed, max_len);
    let final_str = truncated.trim().trim_matches('.');
    if final_str.is_empty() {
        fallback.to_owned()
    } else if is_windows_reserved_name(final_str) {
        format!("_{final_str}")
    } else {
        final_str.to_owned()
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

// Snapshots share large collections until the next mutation, preserving the JSON schema.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Shared<T>(std::sync::Arc<T>);
impl<T> std::ops::Deref for Shared<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}
impl<T: Clone> std::ops::DerefMut for Shared<T> {
    fn deref_mut(&mut self) -> &mut T {
        std::sync::Arc::make_mut(&mut self.0)
    }
}
fn trim_ids(set: &mut Shared<HashSet<u64>>, limit: usize) {
    if set.len() > limit {
        let mut ids: Vec<_> = set.iter().copied().collect();
        ids.sort_unstable();
        let threshold = ids[ids.len() - limit * 9 / 10];
        set.retain(|id| *id >= threshold);
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DownloadEntry {
    pub path: PathBuf,
    #[serde(default)]
    pub revision: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct DownloadManifest {
    pub entries: Shared<HashMap<u64, DownloadEntry>>,
    #[serde(skip)]
    pub loading: bool,
}

impl DownloadManifest {
    pub fn load() -> Self {
        let mut manifest: Self = read_json(&state_dir().join("downloads.json")).unwrap_or_default();
        manifest.compact();
        manifest
    }

    pub fn save(&self) {
        if !self.loading {
            save_snapshot(state_dir().join("downloads.json"), self.clone());
        }
    }

    pub fn get_existing(&self, topic_id: u64, revision: &str) -> Option<PathBuf> {
        self.get_recorded(topic_id, revision)
            .filter(|path| path.is_file())
            .map(Path::to_owned)
    }

    pub fn get_recorded(&self, topic_id: u64, revision: &str) -> Option<&Path> {
        let entry = self.entries.get(&topic_id)?;
        if !revision.is_empty() && !entry.revision.is_empty() && entry.revision != revision {
            return None;
        }
        Some(entry.path.as_path())
    }

    pub fn record(&mut self, topic_id: u64, path: PathBuf, revision: String) {
        self.record_unsaved(topic_id, path, revision);
        self.save();
    }

    fn compact(&mut self) {
        if self.entries.len() > 20000 {
            let mut ids = self.entries.keys().copied().collect::<Vec<_>>();
            ids.sort_unstable();
            let cutoff = ids[ids.len() - 18000];
            self.entries.retain(|id, _| *id >= cutoff);
        }
    }
    pub fn record_unsaved(&mut self, topic_id: u64, path: PathBuf, revision: String) {
        self.compact();
        self.entries
            .insert(topic_id, DownloadEntry { path, revision });
    }

    pub fn path_owned_by_other(&self, topic_id: u64, path: &Path) -> bool {
        self.entries
            .iter()
            .any(|(&id, entry)| id != topic_id && entry.path == path)
    }
}

pub fn topic_revision(topic: &Topic) -> String {
    topic
        .last_modified_date
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

/// Computes the clean user-facing path:
/// `~/Downloads/LearningZone/<Course>/<Module>/<filename>`.
pub fn library_target_path(
    base_dir: &Path,
    course_title: &str,
    module_title: &str,
    topic: &Topic,
    manifest: &DownloadManifest,
) -> Option<PathBuf> {
    if !topic.file() {
        return None;
    }
    let url = url::Url::parse(crate::instance::origin())
        .ok()?
        .join(&topic.url)
        .ok()?;
    let raw_name = if topic.hosted_video() {
        topic.title.as_str()
    } else {
        url.path_segments()
            .and_then(|mut s| s.next_back())
            .unwrap_or("resource")
    };
    let component = if cfg!(windows) { 28 } else { 60 };
    let course_dir = sanitize_name(course_title, "Course", component);
    let module_dir = sanitize_name(module_title, "Resources", component);
    let file_name = sanitize_name(raw_name, "resource", if cfg!(windows) { 64 } else { 100 });
    let dir = base_dir.join(course_dir).join(module_dir);
    let candidate = dir.join(&file_name);
    if manifest.path_owned_by_other(topic.topic_id, &candidate) {
        let stem = Path::new(&file_name)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("resource");
        let ext = Path::new(&file_name).extension().and_then(|s| s.to_str());
        let unique = match ext {
            Some(ext) => format!("{stem} ({}).{ext}", topic.topic_id),
            None => format!("{stem} ({})", topic.topic_id),
        };
        Some(dir.join(unique))
    } else {
        Some(candidate)
    }
}

fn resource_name(topic: &Topic) -> Option<String> {
    if !topic.file() {
        return None;
    }
    let url = url::Url::parse(crate::instance::origin())
        .ok()?
        .join(&topic.url)
        .ok()?;
    let encoded = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or("resource");
    Some(if topic.hosted_video() {
        let title = topic.title.trim();
        if title.to_ascii_lowercase().ends_with(".mp4") {
            title.to_owned()
        } else {
            format!("{title}.mp4")
        }
    } else {
        encoded.to_owned()
    })
}

// Clipboard consumers read the path later, so keep the copy in the managed cache.
pub fn clipboard_path(root: &Path, path: &Path, topic: &Topic) -> Result<PathBuf> {
    if resource_target_path(root, topic).as_deref() != Some(path) {
        return Ok(path.to_owned());
    }
    let name = sanitize_name(&resource_name(topic).unwrap_or_default(), "resource", 100);
    let dir = root
        .join("resources")
        .join("clipboard")
        .join(format!("{:x}", assignment_file_id(&path.to_string_lossy())));
    private_dir(&dir)?;
    let target = dir.join(name);
    fs::copy(path, &target)?;
    Ok(target)
}

/// Computes the internal cache path for a file topic (used by the HTML reader & checks).
pub fn resource_target_path(cache_root: &Path, topic: &Topic) -> Option<PathBuf> {
    let encoded = resource_name(topic)?;
    let mapped: String = encoded
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || ".-_".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let truncated = truncate_preserving_ext(mapped.trim_matches('.'), 96);
    let trimmed = truncated.trim_matches('.');
    let name = if trimmed.is_empty() {
        "resource"
    } else {
        trimmed
    };
    let revision: String = topic
        .last_modified_date
        .as_deref()
        .unwrap_or("")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    Some(
        cache_root
            .join("resources")
            .join(format!("{}-{revision}-{name}", topic.topic_id)),
    )
}

pub fn cached_resource_path_with_manifest(
    topic: &Topic,
    manifest: &DownloadManifest,
) -> Option<PathBuf> {
    let rev = topic_revision(topic);
    if let Some(path) = manifest.get_existing(topic.topic_id, &rev) {
        return Some(path);
    }
    let path = resource_target_path(&cache_dir(), topic)?;
    path.is_file().then_some(path)
}

#[derive(Clone, Debug, Default)]
pub struct CacheStats {
    pub previews_bytes: u64,
    pub previews_count: usize,
    pub resources_bytes: u64,
    pub downloads_bytes: u64,
    pub downloads_count: usize,
}

fn dir_size(path: &Path) -> (u64, usize) {
    let mut bytes = 0u64;
    let mut files = 0usize;
    let Ok(entries) = fs::read_dir(path) else {
        return (0, 0);
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if let Ok(meta) = entry.metadata() {
            if meta.is_dir() {
                let (b, f) = dir_size(&p);
                bytes += b;
                files += f;
            } else {
                bytes += meta.len();
                files += 1;
            }
        }
    }
    (bytes, files)
}

pub fn cache_stats() -> CacheStats {
    let previews_dir = cache_dir().join("previews");
    let mut previews_bytes = 0u64;
    let mut previews_count = 0usize;
    if let Ok(entries) = fs::read_dir(&previews_dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata() {
                if meta.is_dir() {
                    previews_count += 1;
                    let (sz, _) = dir_size(&entry.path());
                    previews_bytes += sz;
                } else {
                    previews_bytes += meta.len();
                }
            }
        }
    }
    let resources_bytes: u64 = [
        "resources",
        "feedback",
        "lecturer-attachments",
        "page-images",
        "avatars",
        "actors",
        "validators",
        "partial",
    ]
    .iter()
    .map(|name| dir_size(&cache_dir().join(name)).0)
    .sum();
    let (downloads_bytes, downloads_count) = dir_size(&downloads_dir());
    CacheStats {
        previews_bytes,
        previews_count,
        resources_bytes,
        downloads_bytes,
        downloads_count,
    }
}

pub fn clear_file_cache(root: &Path) -> Result<u64> {
    let mut bytes = 0;
    for name in [
        "previews",
        "resources",
        "feedback",
        "lecturer-attachments",
        "page-images",
        "avatars",
        "actors",
        "validators",
        "partial",
    ] {
        let dir = root.join(name);
        if dir.is_dir() {
            bytes += dir_size(&dir).0;
            fs::remove_dir_all(dir)?;
        }
    }
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if (name.starts_with("page-image-")
                || name == SEARCH_INDEX
                || name == crate::offline::FILE_NAME
                || course_media(&name))
                && let Ok(meta) = entry.metadata()
                && meta.is_file()
                && fs::remove_file(entry.path()).is_ok()
            {
                bytes += meta.len();
            }
        }
    }
    Ok(bytes)
}

/// Enforces an LRU byte limit on `$XDG_CACHE_HOME/rustzone/previews/` by evicting oldest directories first.
fn enforce_preview_cache_limit(limit_bytes: u64, skip: &Path) -> u64 {
    if limit_bytes == 0 {
        return 0;
    }
    let previews_dir = cache_dir().join("previews");
    let Ok(entries) = fs::read_dir(&previews_dir) else {
        return 0;
    };
    let mut dirs: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    let mut total = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        if let Ok(meta) = entry.metadata()
            && meta.is_dir()
        {
            let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            let (sz, _) = dir_size(&path);
            total += sz;
            dirs.push((mtime, sz, path));
        }
    }
    if total <= limit_bytes {
        return 0;
    }
    dirs.sort_by_key(|(t, _, _)| *t);
    let mut freed = 0u64;
    for (_, sz, path) in dirs {
        if total.saturating_sub(freed) <= limit_bytes {
            break;
        }
        if path != skip && fs::remove_dir_all(&path).is_ok() {
            freed += sz;
        }
    }
    freed
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

// Only study material belongs in the optional synced folder. Credentials and
// browser profiles always stay under state_dir().
pub fn study_dir() -> PathBuf {
    std::env::var_os("RUSTZONE_STUDY_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("RustZone").join(crate::instance::host()))
        .unwrap_or_else(state_dir)
}
pub fn notes_dir() -> PathBuf {
    study_dir().join("notes")
}

pub(crate) fn note_path(course_id: u64, topic_id: u64) -> PathBuf {
    notes_dir().join(format!("{course_id}-{topic_id}.md"))
}

pub fn load_topic_note(course_id: u64, topic_id: u64) -> String {
    fs::read_to_string(note_path(course_id, topic_id)).unwrap_or_default()
}

/// Publish a complete private export without overwriting a previous export.
pub(crate) fn export_file(path: &Path, bytes: &[u8]) -> std::io::Result<PathBuf> {
    let temp = unique_temp_path(path);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let mut out = opts.open(&temp)?;
    let result = (|| {
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        for n in 0..1000 {
            let target = if n == 0 {
                path.to_path_buf()
            } else {
                let stem = path.file_stem().unwrap_or_default().to_string_lossy();
                let ext = path.extension().unwrap_or_default().to_string_lossy();
                path.with_file_name(format!("{stem}-{n}.{ext}"))
            };
            match fs::hard_link(&temp, &target) {
                Ok(()) => return Ok(target),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                // Android shared storage and FAT do not support hard links.
                Err(_) => {
                    let mut dest = match opts.open(&target) {
                        Ok(f) => f,
                        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                        Err(e) => return Err(e),
                    };
                    if let Err(e) = dest.write_all(bytes).and_then(|_| dest.sync_all()) {
                        drop(dest);
                        let _ = fs::remove_file(&target);
                        return Err(e);
                    }
                    return Ok(target);
                }
            }
        }
        Err(std::io::ErrorKind::AlreadyExists.into())
    })();
    let _ = fs::remove_file(temp);
    result
}

pub fn save_topic_note(course_id: u64, topic_id: u64, content: &str) -> Result<()> {
    let path = note_path(course_id, topic_id);
    if content.trim().is_empty() {
        if path.exists() {
            fs::remove_file(&path)?;
        }
        return Ok(());
    }
    private_dir(&notes_dir())?;
    let temp = unique_temp_path(&path);
    if let Err(e) = (|| -> std::io::Result<()> {
        let mut opts = fs::OpenOptions::new();
        opts.create_new(true).write(true);
        #[cfg(unix)]
        opts.mode(0o600);
        let mut f = opts.open(&temp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        drop(f);
        rename_replacing(&temp, &path)
    })() {
        let _ = fs::remove_file(temp);
        return Err(e.into());
    }
    Ok(())
}

pub fn list_notes_for_course(course_id: u64) -> Vec<(u64, String)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(notes_dir()) else {
        return out;
    };
    let prefix = format!("{course_id}-");
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(rest) = stem.strip_prefix(&prefix) else {
            continue;
        };
        if let Ok(tid) = rest.parse::<u64>()
            && let Ok(text) = fs::read_to_string(&path)
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                out.push((tid, trimmed.to_owned()));
            }
        }
    }
    out
}

pub fn list_notes() -> Vec<(u64, u64, String)> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(notes_dir()) else {
        return out;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some((c, t)) = stem.split_once('-') else {
            continue;
        };
        if let (Ok(cid), Ok(tid)) = (c.parse::<u64>(), t.parse::<u64>())
            && let Ok(text) = fs::read_to_string(&path)
        {
            let trimmed = text.trim();
            if !trimmed.is_empty() {
                out.push((cid, tid, trimmed.to_owned()));
            }
        }
    }
    out
}

pub fn send_desktop_notification(title: &str, body: &str) {
    crate::platform::send_desktop_notification(title, body);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecentTopic {
    pub course_id: u64,
    pub course_title: String,
    pub topic_id: u64,
    pub title: String,
    pub kind: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum CourseSort {
    #[default]
    Year,
    Name,
    Resources,
}

impl CourseSort {
    pub fn next(self) -> Self {
        match self {
            Self::Year => Self::Name,
            Self::Name => Self::Resources,
            Self::Resources => Self::Year,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Year => "Newest",
            Self::Name => "Name A–Z",
            Self::Resources => "Most items",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceViewMode {
    #[default]
    List,
    Compact,
    Grid,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ContentViewMode {
    Overview,
    List,
    Cards,
    #[default]
    Tree,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResourceSort {
    #[default]
    CourseOrder,
    Name,
    Type,
    Modified,
    NameDesc,
    TypeDesc,
    Folder,
    FolderDesc,
    DateNewest,
    DateOldest,
}

impl ResourceSort {
    pub fn next(self) -> Self {
        match self {
            Self::CourseOrder => Self::Name,
            Self::Name | Self::NameDesc => Self::Type,
            Self::Type | Self::TypeDesc | Self::Folder | Self::FolderDesc => Self::Modified,
            Self::Modified | Self::DateNewest | Self::DateOldest => Self::CourseOrder,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::CourseOrder => "Course order",
            Self::Name => "Name A–Z",
            Self::Type => "File type",
            Self::TypeDesc => "Type Z–A",
            Self::NameDesc => "Name Z–A",
            Self::Folder => "Folder A–Z",
            Self::FolderDesc => "Folder Z–A",
            Self::Modified => "Recent",
            Self::DateNewest => "Newest first",
            Self::DateOldest => "Oldest first",
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_content_layout() -> crate::layout::SplitNode {
    crate::layout::SplitNode::default_content()
}

fn default_dashboard_split() -> f32 {
    0.64
}

fn default_activity_split() -> f32 {
    0.68
}

fn default_reader_outline_ratio() -> f32 {
    0.20
}

fn default_lecturer_split() -> f32 {
    0.68
}

fn default_marking_split() -> f32 {
    0.46
}

fn default_quiz_builder_split() -> f32 {
    0.28
}

fn default_media_rate() -> f32 {
    1.0
}

/// Computes a lightweight `(byte_len, sha256_hex_prefix)` fingerprint for a cached file
/// so RustZone can detect when a lecturer silently replaces a slide deck or PDF.
/// Streams the file in fixed 64 KiB chunks so large PDFs/videos never spike RAM.
pub fn file_fingerprint(path: &Path) -> Option<(u64, String)> {
    use sha2::{Digest, Sha256};
    use std::io::Read as _;
    let mut file = fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut len = 0u64;
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        len += n as u64;
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(16);
    for b in &digest[..8] {
        use std::fmt::Write as _;
        let _ = write!(hex, "{b:02x}");
    }
    Some((len, hex))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    #[serde(skip)]
    pub transient: bool,
    pub pinned_courses: Vec<u64>,
    /// The pins LearningZone had at the last sync.
    pub synced_pins: Vec<u64>,
    pub pinned_topics: Vec<(u64, u64)>,
    pub recent_topics: Vec<RecentTopic>,
    pub reader_font_size: f32,
    pub reader_prose_font: bool,
    #[serde(default)]
    pub scroll_order: Vec<u64>,
    pub page_scroll: Shared<HashMap<u64, usize>>,
    pub course_sort: CourseSort,
    pub resource_view_mode: ResourceViewMode,
    pub content_view_mode: ContentViewMode,
    #[serde(default)]
    pub content_layout_version: u8,
    pub resource_sort: ResourceSort,
    pub sidebar_open: bool,
    pub sidebar_width: f32,
    #[serde(default)]
    pub inspector_width: f32,
    pub theme_override: Option<String>,
    #[serde(default)]
    pub ui_font_override: Option<String>,
    pub ui_font_size: Option<f32>,
    pub ui_zoom: f32,
    #[serde(default)]
    pub text_size_version: u8,
    pub completed_topics: Shared<HashSet<u64>>,
    pub read_user: Option<u64>,
    pub pending_reads: Shared<HashSet<(u64, u64, u64)>>,
    pub read_notifications: Shared<HashSet<String>>,
    pub notifications_seen: i64,
    pub grade_updates: Shared<HashMap<String, i64>>,
    pub seen_announcements: Shared<HashSet<u64>>,
    pub seen_topics: Shared<HashMap<u64, HashSet<u64>>>,
    pub seen_grades: Shared<HashMap<u64, HashSet<String>>>,
    pub notifications_enabled: bool,
    pub background_checks: bool,
    /// Hours before a deadline to send a reminder.
    pub reminder_hours: Vec<u32>,
    /// Marks below this percentage count as low in the lecturer's At risk list.
    pub pass_mark: u32,
    pub preview_cache_limit_mb: u64,
    #[serde(default)]
    pub onboarded: bool,
    #[serde(default = "default_true")]
    pub auto_update_check: bool,
    #[serde(default)]
    pub reduced_motion: bool,
    /// Shades every other row of a list.
    #[serde(default = "default_true")]
    pub alternating_rows: bool,
    #[serde(default = "default_content_layout")]
    pub content_layout: crate::layout::SplitNode,
    #[serde(default = "default_dashboard_split")]
    pub dashboard_split: f32,
    #[serde(default = "default_activity_split")]
    pub activity_split: f32,
    #[serde(default = "default_reader_outline_ratio")]
    pub reader_outline_ratio: f32,
    #[serde(default = "default_lecturer_split")]
    pub lecturer_split: f32,
    #[serde(default = "default_marking_split")]
    pub marking_split: f32,
    #[serde(default = "default_quiz_builder_split")]
    pub quiz_builder_split: f32,
    #[serde(default)]
    pub media_positions: Shared<HashMap<u64, f64>>,
    #[serde(default = "default_media_rate")]
    pub media_playback_rate: f32,
    #[serde(default)]
    pub file_fingerprints: Shared<HashMap<u64, (u64, String)>>,
    #[serde(default)]
    /// The version of each file that was last opened, to notice when a lecturer replaces it.
    pub opened_files: Shared<HashMap<u64, String>>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            transient: false,
            pinned_courses: Vec::new(),
            synced_pins: Vec::new(),
            pinned_topics: Vec::new(),
            recent_topics: Vec::new(),
            reader_font_size: crate::theme::DEFAULT_TEXT_SIZE,
            reader_prose_font: true,
            scroll_order: vec![],
            page_scroll: Default::default(),
            course_sort: CourseSort::Year,
            resource_view_mode: ResourceViewMode::List,
            content_view_mode: ContentViewMode::Tree,
            content_layout_version: 1,
            resource_sort: ResourceSort::CourseOrder,
            sidebar_open: true,
            sidebar_width: 272.0,
            inspector_width: 0.0,
            theme_override: None,
            ui_font_override: None,
            ui_font_size: None,
            ui_zoom: 1.0,
            text_size_version: 2,
            completed_topics: Default::default(),
            read_user: None,
            pending_reads: Default::default(),
            read_notifications: Default::default(),
            notifications_seen: 0,
            grade_updates: Default::default(),
            seen_announcements: Default::default(),
            seen_topics: Default::default(),
            seen_grades: Default::default(),
            notifications_enabled: true,
            background_checks: true,
            reminder_hours: vec![crate::alerts::DEFAULT_LEAD_HOURS],
            pass_mark: 40,
            preview_cache_limit_mb: 500,
            onboarded: false,
            auto_update_check: true,
            reduced_motion: false,
            alternating_rows: true,
            content_layout: default_content_layout(),
            dashboard_split: default_dashboard_split(),
            activity_split: default_activity_split(),
            reader_outline_ratio: default_reader_outline_ratio(),
            lecturer_split: default_lecturer_split(),
            marking_split: default_marking_split(),
            quiz_builder_split: default_quiz_builder_split(),
            media_positions: Default::default(),
            media_playback_rate: default_media_rate(),
            file_fingerprints: Default::default(),
            opened_files: Default::default(),
        }
    }
}

impl AppState {
    /// How long before a deadline it is listed among the notifications, in seconds.
    pub fn reminder_window(&self) -> i64 {
        let hours = self.reminder_hours.iter().max();
        i64::from(*hours.unwrap_or(&crate::alerts::DEFAULT_LEAD_HOURS)) * 3600
    }

    pub fn reset_layouts(&mut self) {
        self.content_layout = default_content_layout();
        self.dashboard_split = default_dashboard_split();
        self.activity_split = default_activity_split();
        self.reader_outline_ratio = default_reader_outline_ratio();
        self.lecturer_split = default_lecturer_split();
        self.marking_split = default_marking_split();
        self.quiz_builder_split = default_quiz_builder_split();
        self.sidebar_width = 272.0;
        self.inspector_width = 0.0;
    }

    pub fn load() -> Self {
        let mut state: Self = read_json(&state_dir().join("state.json")).unwrap_or_default();
        state.content_layout.ensure_panes(
            &["modules", "topics", "inspector"],
            &default_content_layout(),
        );
        if study_dir() != state_dir()
            && let Some(done) = read_json(&study_dir().join("completion.json"))
        {
            state.completed_topics = done;
        }
        let demo_removed = state.remove_demo_history();
        state.compact();
        let layout_changed = state.upgrade_content_layout();
        let text_changed = state.upgrade_text_sizes();
        if layout_changed || text_changed || demo_removed {
            state.save();
        }
        state
    }

    pub(crate) fn remove_demo_history(&mut self) -> bool {
        let before = self.recent_topics.len();
        self.recent_topics.retain(|r| {
            !matches!(
                (
                    r.course_id,
                    r.topic_id,
                    r.course_title.as_str(),
                    r.title.as_str()
                ),
                (
                    101,
                    1001,
                    "COMP3401 Operating Systems",
                    "Lecture 1 Slides — Kernel Threads.pdf"
                        | "Week 4 — Virtual Memory & Page Tables"
                ) | (
                    102,
                    2001,
                    "COMP3402 Distributed Systems",
                    "Raft Consensus Walkthrough"
                )
            )
        });
        if self.recent_topics.len() != before && self.pinned_courses == [101] {
            self.pinned_courses.clear();
        }
        self.recent_topics.len() != before
    }

    fn upgrade_text_sizes(&mut self) -> bool {
        if self.text_size_version >= 2 {
            return false;
        }
        let target = crate::theme::DEFAULT_TEXT_SIZE;
        if self.text_size_version == 1 {
            // Version 1 forced a 20px minimum; restore the crisper default if still at 20px.
            if self.ui_font_size == Some(20.0) {
                self.ui_font_size = None;
            }
            if (self.reader_font_size - 20.0).abs() < f32::EPSILON {
                self.reader_font_size = target;
            }
        } else {
            self.reader_font_size = self.reader_font_size.max(target);
        }
        self.text_size_version = 2;
        true
    }

    fn upgrade_content_layout(&mut self) -> bool {
        if self.content_layout_version >= 1 {
            return false;
        }
        if self.content_view_mode == ContentViewMode::Overview {
            self.content_view_mode = ContentViewMode::Tree;
        }
        self.content_layout_version = 1;
        true
    }

    fn compact(&mut self) {
        trim_ids(&mut self.completed_topics, 100000);
        trim_ids(&mut self.seen_announcements, 20000);
        // Obsolete per-course snapshots are no longer consulted for unread indicators.
        if !self.seen_topics.is_empty() {
            self.seen_topics.clear();
        }
        if !self.seen_grades.is_empty() {
            self.seen_grades.clear();
        }
        if self.grade_updates.len() > 10000 {
            let mut times = self.grade_updates.values().copied().collect::<Vec<_>>();
            times.sort_unstable();
            let cutoff = times[times.len() - 9000];
            self.grade_updates.retain(|_, at| *at > cutoff);
        }
        if self.read_notifications.len() > 20000 {
            let mut keys = self.read_notifications.iter().cloned().collect::<Vec<_>>();
            keys.sort_unstable_by_key(|s| {
                s.rsplit('/')
                    .next()
                    .and_then(|n| n.parse::<i64>().ok())
                    .unwrap_or_default()
            });
            keys.truncate(keys.len() - 18000);
            for k in keys {
                self.read_notifications.remove(&k);
            }
        }
        if self.opened_files.len() > 20_000 {
            let mut ids: Vec<u64> = self.opened_files.keys().copied().collect();
            ids.sort_unstable();
            let cutoff = ids[ids.len() - 18_000];
            self.opened_files.retain(|id, _| *id >= cutoff);
        }
        if self.file_fingerprints.len() > 2000 {
            let mut ids: Vec<u64> = self.file_fingerprints.keys().copied().collect();
            ids.sort_unstable();
            let cutoff = ids[ids.len() - 1800];
            self.file_fingerprints.retain(|id, _| *id >= cutoff);
        }
        if self.media_positions.len() > 500 {
            let mut ids: Vec<u64> = self.media_positions.keys().copied().collect();
            ids.sort_unstable();
            let cutoff = ids[ids.len() - 450];
            self.media_positions.retain(|id, _| *id >= cutoff);
        }
        if self.pending_reads.len() > 5000 {
            let mut entries: Vec<_> = self.pending_reads.iter().copied().collect();
            entries.sort_unstable();
            let keep = entries.split_off(entries.len() - 4500);
            *self.pending_reads = keep.into_iter().collect();
        }
    }
    pub fn save(&mut self) {
        if self.transient || cfg!(test) {
            return;
        }
        self.compact();
        save_snapshot(state_dir().join("state.json"), self.clone());
    }

    pub fn toggle_pin_course(&mut self, course_id: u64) {
        if let Some(pos) = self.pinned_courses.iter().position(|&id| id == course_id) {
            self.pinned_courses.remove(pos);
        } else {
            self.pinned_courses.push(course_id);
        }
        self.save();
    }

    pub fn is_course_pinned(&self, course_id: u64) -> bool {
        self.pinned_courses.contains(&course_id)
    }

    pub fn toggle_pin_topic(&mut self, course_id: u64, topic_id: u64) {
        let key = (course_id, topic_id);
        if let Some(pos) = self.pinned_topics.iter().position(|&k| k == key) {
            self.pinned_topics.remove(pos);
        } else {
            self.pinned_topics.push(key);
        }
        self.save();
    }

    pub fn is_topic_pinned(&self, course_id: u64, topic_id: u64) -> bool {
        self.pinned_topics.contains(&(course_id, topic_id))
    }

    pub fn is_topic_completed(&self, topic_id: u64) -> bool {
        self.completed_topics.contains(&topic_id)
    }

    /// Whether a file has changed since it was last opened.
    pub fn file_updated(&self, topic: &Topic) -> bool {
        topic.file()
            && self
                .opened_files
                .get(&topic.topic_id)
                .is_some_and(|opened| *opened != topic_revision(topic))
    }

    /// Whether a course has files that were opened, and so could be reported as updated.
    pub fn has_opened_files(&self, toc: &Toc) -> bool {
        !self.opened_files.is_empty()
            && !crate::notifications::visit_visible_topics(&toc.modules, &mut |t| {
                !self.opened_files.contains_key(&t.topic_id)
            })
    }

    /// Remembers which version was opened. Returns whether that is news.
    pub fn record_opened(&mut self, topic: &Topic) -> bool {
        let revision = topic_revision(topic);
        if !topic.file()
            || revision.is_empty()
            || self.opened_files.get(&topic.topic_id) == Some(&revision)
        {
            return false;
        }
        self.opened_files.insert(topic.topic_id, revision);
        true
    }

    fn save_completion(&mut self) {
        trim_ids(&mut self.completed_topics, 100000);
        self.save();
        if !self.transient && !cfg!(test) && study_dir() != state_dir() {
            save_snapshot(
                study_dir().join("completion.json"),
                self.completed_topics.clone(),
            );
        }
    }
    pub fn mark_topic_completed(&mut self, topic_id: u64) {
        if self.completed_topics.insert(topic_id) {
            self.save_completion();
        }
    }

    pub fn toggle_topic_completed(&mut self, topic_id: u64) -> bool {
        let now_done = if self.completed_topics.contains(&topic_id) {
            self.completed_topics.remove(&topic_id);
            false
        } else {
            self.completed_topics.insert(topic_id);
            true
        };
        self.save_completion();
        now_done
    }

    pub fn record_recent(&mut self, item: RecentTopic) {
        self.recent_topics
            .retain(|r| !(r.course_id == item.course_id && r.topic_id == item.topic_id));
        self.recent_topics.insert(0, item);
        self.recent_topics.truncate(50);
        self.save();
    }

    pub fn remember_scroll(&mut self, topic_id: u64, index: usize) {
        self.scroll_order.retain(|&id| id != topic_id);
        if index > 0 {
            self.scroll_order.push(topic_id);
            self.page_scroll.insert(topic_id, index);
        } else {
            self.page_scroll.remove(&topic_id);
        }
        while self.page_scroll.len() > 200 {
            if !self.scroll_order.is_empty() {
                let oldest = self.scroll_order.remove(0);
                self.page_scroll.remove(&oldest);
            } else if let Some(&any_key) = self.page_scroll.keys().next() {
                self.page_scroll.remove(&any_key);
            } else {
                break;
            }
        }
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_reads_protect_original_data() {
        let dir = unique_temp_path(&std::env::temp_dir().join("rustzone-protected"));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("state.json");
        fs::write(&path, b"{").unwrap();
        assert_eq!(read_json_inner::<u64>(&path, || true), None);
        let backup = fs::read_dir(&dir).unwrap().next().unwrap().unwrap().path();
        assert!(
            take_storage_notice()
                .unwrap()
                .contains("Invalid data preserved")
        );
        assert_ne!(backup, path);
        assert_eq!(fs::read(backup).unwrap(), b"{");
        fs::create_dir(&path).unwrap();
        assert_eq!(read_json_inner::<u64>(&path, || true), None);
        fs::remove_dir(&path).unwrap();
        assert!(write_json_atomic(&path, &42).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn snapshot_writer_preserves_latest_and_flushes_both_files() {
        let dir = unique_temp_path(&std::env::temp_dir().join("rustzone-writer"));
        let first = dir.join("first.json");
        let second = dir.join("second.json");
        for n in 0..100 {
            save_snapshot(first.clone(), n);
            save_snapshot(second.clone(), n + 100);
        }
        flush_writes();
        assert_eq!(read_json::<i32>(&first), Some(99));
        assert_eq!(read_json::<i32>(&second), Some(199));
        assert!(crate::api::cache_fresh(&first, 60));
        assert!(!crate::api::cache_fresh(&first, 0));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_slow_search_index_does_not_hold_up_other_files() {
        let dir = unique_temp_path(&std::env::temp_dir().join("rustzone-slow-index"));
        let (index, note) = (dir.join(SEARCH_INDEX), dir.join("note.json"));
        let (started_tx, started) = std::sync::mpsc::channel();
        let (release, released) = std::sync::mpsc::channel::<()>();
        let path = index.clone();
        queue_write(index.clone(), move || {
            let _ = started_tx.send(());
            let _ = released.recv();
            write_json_atomic(&path, &1).unwrap();
        });
        let limit = std::time::Duration::from_secs(20);
        started.recv_timeout(limit).unwrap();
        save_snapshot(note.clone(), 2);
        let began = std::time::Instant::now();
        while read_json::<i32>(&note).is_none() {
            assert!(began.elapsed() < limit, "the note waited for the index");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert!(!index.exists());
        release.send(()).unwrap();
        flush_writes();
        assert_eq!(read_json::<i32>(&index), Some(1));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn eviction_spares_files_saved_for_offline_use() {
        let root = unique_temp_path(&std::env::temp_dir().join("rustzone-evict-test"));
        let dir = root.join("resources");
        fs::create_dir_all(&dir).unwrap();
        for name in ["kept", "old", "new"] {
            fs::write(dir.join(name), b"abcd").unwrap();
        }
        let age = |name: &str, secs| {
            let file = fs::File::options()
                .write(true)
                .open(dir.join(name))
                .unwrap();
            file.set_modified(SystemTime::now() - std::time::Duration::from_secs(secs))
                .unwrap();
        };
        age("kept", 300);
        age("old", 200);
        age("new", 100);
        fs::write(
            root.join(crate::offline::FILE_NAME),
            r#"{"101":{"files":["kept"],"missing":[]}}"#,
        )
        .unwrap();
        let protected = crate::offline::protected_files(&root);
        evict_dir_lru(None, std::slice::from_ref(&dir), None, &protected, 4);
        assert!(dir.join("kept").is_file());
        assert!(!dir.join("old").exists());
        assert!(dir.join("new").is_file());
        clear_file_cache(&root).unwrap();
        assert!(!dir.exists() && !root.join(crate::offline::FILE_NAME).exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn clear_removes_cached_originals_and_previews_only() {
        let root = unique_temp_path(&std::env::temp_dir().join("rustzone-cache-test"));
        fs::create_dir(&root).unwrap();
        for dir in ["resources", "previews", "downloads", "meta"] {
            fs::create_dir(root.join(dir)).unwrap();
            fs::write(root.join(dir).join("file"), b"abc").unwrap();
        }
        let mut manifest = DownloadManifest::default();
        manifest.record_unsaved(1, root.join("resources/file"), String::new());
        manifest.record_unsaved(2, root.join("downloads/file"), String::new());
        assert_eq!(clear_file_cache(&root).unwrap(), 6);
        assert!(manifest.get_existing(1, "").is_none());
        assert!(manifest.get_existing(2, "").is_some());
        assert!(root.join("meta/file").is_file());
        assert_eq!(clear_file_cache(&root).unwrap(), 0);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn assignment_cache_paths_match_the_download_layout_and_isolate_equal_filenames() {
        let root = Path::new("/tmp/rustzone-attachment-path-test");
        let first = assignment_file_cache_path(root, "feedback.docx", "/d2l/feedback/1");
        let second = assignment_file_cache_path(root, "feedback.docx", "/d2l/feedback/2");
        assert_ne!(first, second);
        assert_eq!(first.file_name().unwrap(), "feedback.docx");
        assert_eq!(
            first
                .parent()
                .unwrap()
                .file_name()
                .unwrap()
                .to_string_lossy(),
            assignment_file_id("/d2l/feedback/1").to_string()
        );
        let unsafe_name =
            assignment_file_cache_path(root, "../../feedback.docx", "/d2l/feedback/1");
        assert_eq!(first.parent(), unsafe_name.parent());
    }

    #[test]
    fn ui_zoom_defaults_for_old_settings_and_survives_serialization() {
        let mut state: AppState = serde_json::from_str("{}").unwrap();
        assert_eq!(state.ui_zoom, 1.0);
        state.ui_zoom = 1.35;
        let saved = serde_json::to_string(&state).unwrap();
        let restored: AppState = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.ui_zoom, 1.35);
    }

    #[test]
    fn text_size_migration_keeps_auto_sizing_and_future_custom_choices() {
        let mut old: AppState =
            serde_json::from_str(r#"{"reader_font_size":14,"ui_font_size":null}"#).unwrap();
        assert!(old.upgrade_text_sizes());
        assert_eq!(old.ui_font_size, None);
        assert_eq!(old.reader_font_size, crate::theme::DEFAULT_TEXT_SIZE);
        old.ui_font_size = Some(18.);
        old.reader_font_size = 18.;
        assert!(!old.upgrade_text_sizes());
        assert_eq!(old.ui_font_size, Some(18.));
        assert_eq!(old.reader_font_size, 18.);
        let mut v1: AppState = serde_json::from_str(
            r#"{"reader_font_size":20,"ui_font_size":20,"text_size_version":1}"#,
        )
        .unwrap();
        assert!(v1.upgrade_text_sizes());
        assert_eq!(v1.ui_font_size, None);
        assert_eq!(v1.reader_font_size, crate::theme::DEFAULT_TEXT_SIZE);
    }

    #[test]
    fn yazi_default_is_applied_once_and_preserves_other_layout_choices() {
        let mut old: AppState =
            serde_json::from_str(r#"{"content_view_mode":"Overview","sidebar_width":380.0}"#)
                .unwrap();
        assert!(old.upgrade_content_layout());
        assert_eq!(old.content_view_mode, ContentViewMode::Tree);
        assert_eq!(old.sidebar_width, 380.0);
        old.content_view_mode = ContentViewMode::Overview;
        assert!(!old.upgrade_content_layout());
        assert_eq!(old.content_view_mode, ContentViewMode::Overview);
        let mut custom: AppState =
            serde_json::from_str(r#"{"content_view_mode":"Cards"}"#).unwrap();
        custom.upgrade_content_layout();
        assert_eq!(custom.content_view_mode, ContentViewMode::Cards);
        let table: AppState =
            serde_json::from_str(r#"{"resource_view_mode":"Compact","files_col_type":92.0}"#)
                .unwrap();
        assert_eq!(table.resource_view_mode, ResourceViewMode::Compact);
    }

    #[test]
    fn app_state_pins_and_recents() {
        let mut state = AppState::default();
        assert!(!state.is_course_pinned(42));
        state.pinned_courses.push(42);
        assert!(state.is_course_pinned(42));
        state.recent_topics.insert(
            0,
            RecentTopic {
                course_id: 42,
                course_title: "Algorithms".into(),
                topic_id: 7,
                title: "Lecture 1".into(),
                kind: "PDF".into(),
            },
        );
        let json = serde_json::to_string(&state).unwrap();
        let restored: AppState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.pinned_courses, vec![42]);
        assert_eq!(restored.recent_topics.len(), 1);
        assert!(restored.reader_prose_font);
        assert_eq!(restored.reader_font_size, crate::theme::DEFAULT_TEXT_SIZE);
    }

    #[test]
    fn sanitizes_names_and_builds_clean_library_paths() {
        assert_eq!(
            sanitize_name("Week%201%20/%20../Lecture%201.pptx", "file", 100),
            "Week 1 Lecture 1.pptx"
        );
        let topic = Topic {
            media_course: 0,
            topic_id: 99,
            title: "Slides".into(),
            url: "/content/enforced/1/week%201/Lecture%201.pdf".into(),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: Some("2026-10-01T12:00:00Z".into()),
            tool_item_id: None,
            activity_type: None,
            unread: None,
        };
        let mut manifest = DownloadManifest::default();
        let path = library_target_path(
            Path::new("/home/u/Downloads/LearningZone"),
            "Data Structures & Algorithms",
            "Week 1 / Pre-Reads",
            &topic,
            &manifest,
        )
        .unwrap();
        assert_eq!(
            path,
            PathBuf::from(
                "/home/u/Downloads/LearningZone/Data Structures & Algorithms/Week 1 Pre-Reads/Lecture 1.pdf"
            )
        );
        // Simulate another topic already owning the exact same path -> appends topic ID.
        manifest.entries.insert(
            77,
            DownloadEntry {
                path: path.clone(),
                revision: String::new(),
            },
        );
        let deduped = library_target_path(
            Path::new("/home/u/Downloads/LearningZone"),
            "Data Structures & Algorithms",
            "Week 1 / Pre-Reads",
            &topic,
            &manifest,
        )
        .unwrap();
        assert_eq!(
            deduped,
            PathBuf::from(
                "/home/u/Downloads/LearningZone/Data Structures & Algorithms/Week 1 Pre-Reads/Lecture 1 (99).pdf"
            )
        );
    }

    #[test]
    fn resource_target_path_matches_expected_format() {
        let topic = Topic {
            media_course: 0,
            topic_id: 99,
            title: "Slides".into(),
            url: "/content/enforced/1/week%201/slides.pdf".into(),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: Some("2026-10-01T12:00:00Z".into()),
            tool_item_id: None,
            activity_type: None,
            unread: None,
        };
        let path = resource_target_path(Path::new("/tmp/test-cache"), &topic).unwrap();
        assert_eq!(
            path,
            PathBuf::from("/tmp/test-cache/resources/99-20261001T120000Z-slides.pdf")
        );
    }

    #[test]
    fn clipboard_preserves_original_name_and_contents() {
        let root = unique_temp_path(&std::env::temp_dir().join("rz-clipboard"));
        let topic = Topic {
            url: "/content/Negative%2060-Minute%20Lesson.pptx".into(),
            media_course: 0,
            topic_id: 99,
            title: "Slides".into(),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: Some("2026-10-01T12:00:00Z".into()),
            tool_item_id: None,
            activity_type: None,
            unread: None,
        };
        let cached = resource_target_path(&root, &topic).unwrap();
        private_dir(cached.parent().unwrap()).unwrap();
        fs::write(&cached, b"slides").unwrap();
        let copy = clipboard_path(&root, &cached, &topic).unwrap();
        assert_eq!(copy.file_name().unwrap(), "Negative 60-Minute Lesson.pptx");
        assert_eq!(fs::read(&copy).unwrap(), b"slides");
        assert_eq!(clipboard_path(&root, &copy, &topic).unwrap(), copy);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn formats_bytes_and_tracks_completed_topics() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");

        let mut state = AppState::default();
        assert!(!state.is_topic_completed(101));
        state.completed_topics.insert(101);
        assert!(state.is_topic_completed(101));
    }

    #[test]
    fn unique_temp_path_avoids_collisions_and_preserves_parent() {
        let dir = Path::new("/tmp/rustzone-cache");
        let pptx = dir.join("Lecture 5.pptx");
        let pdf = dir.join("Lecture 5.pdf");
        let t1 = unique_temp_path(&pptx);
        let t2 = unique_temp_path(&pptx);
        let t3 = unique_temp_path(&pdf);
        assert_ne!(t1, t2);
        assert_ne!(t1, t3);
        assert_eq!(t1.parent(), Some(dir));
        assert!(
            t1.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Lecture 5.pptx.part-")
        );
        assert!(
            t3.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Lecture 5.pdf.part-")
        );
    }

    #[test]
    fn sanitize_name_guards_windows_reserved_names_and_preserves_extensions() {
        assert_eq!(sanitize_name("CON", "file", 100), "_CON");
        assert_eq!(sanitize_name("nul.pdf", "file", 100), "_nul.pdf");
        assert_eq!(sanitize_name("COM1.pptx", "file", 100), "_COM1.pptx");
        assert_eq!(sanitize_name("lpt9", "file", 100), "_lpt9");
        assert_eq!(sanitize_name("normal.pptx", "file", 100), "normal.pptx");

        let long = format!("{}.pptx", "a".repeat(120));
        let sanitized = sanitize_name(&long, "file", 60);
        assert!(sanitized.len() <= 60);
        assert!(sanitized.ends_with(".pptx"));
    }

    #[test]
    fn resource_target_path_truncates_long_names_preserving_ext_and_no_trailing_dot() {
        let long_name = format!("{}.pptx", "Lecture_5_Normalization_".repeat(10));
        let topic = Topic {
            media_course: 0,
            topic_id: 123456,
            title: "Lecture 5".into(),
            url: format!("/content/enforced/1/{long_name}"),
            type_identifier: "File".into(),
            is_locked: false,
            is_hidden: false,
            created_date: None,
            last_modified_date: Some("2026-10-01T12:00:00Z".into()),
            tool_item_id: None,
            activity_type: None,
            unread: None,
        };
        let path = resource_target_path(Path::new("/tmp/test-cache"), &topic).unwrap();
        let fname = path.file_name().unwrap().to_string_lossy();
        assert!(fname.ends_with(".pptx"), "got {fname}");
        assert!(!fname.ends_with('.'));
        assert!(
            fname.len() <= 130,
            "filename too long: {} ({fname})",
            fname.len()
        );
    }

    #[test]
    fn etag_hit_reuses_json_and_corruption_recovers() {
        let dir = std::env::temp_dir().join(format!("rz-etag-{}", std::process::id()));
        let path = dir.join("news.json");
        let _ = fs::remove_file(path.with_extension("etag"));
        let load = |tag: Option<&str>| {
            Ok(if tag == Some("abc") {
                None
            } else {
                Some((vec![1], Some("abc".to_owned())))
            })
        };
        assert_eq!(revalidate(&path, "news", load).unwrap(), vec![1]);
        assert_eq!(
            revalidate(&path, "news", |tag| {
                assert_eq!(tag, Some("abc"));
                load(tag)
            })
            .unwrap(),
            vec![1]
        );
        fs::write(&path, b"broken").unwrap();
        assert_eq!(
            revalidate(&path, "news", |tag| {
                assert!(tag.is_none());
                load(tag)
            })
            .unwrap(),
            vec![1]
        );
        let _ = fs::remove_file(path.with_extension("etag"));
        let _ = fs::remove_file(path);
        let _ = fs::remove_dir(dir);
    }

    #[test]
    fn exports_never_replace_an_existing_user_file() {
        let root = unique_temp_path(&std::env::temp_dir().join("rz-export"));
        fs::create_dir(&root).unwrap();
        let path = root.join("study.md");
        let first = export_file(&path, b"first").unwrap();
        let second = export_file(&path, b"second").unwrap();
        assert_ne!(first, second);
        assert_eq!(fs::read(first).unwrap(), b"first");
        assert_eq!(fs::read(second).unwrap(), b"second");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn write_json_atomic_handles_concurrent_writers() {
        let dir = std::env::temp_dir().join(format!("rustzone-atomic-test-{}", std::process::id()));
        let target = dir.join("state.json");
        let _ = fs::remove_dir_all(&dir);
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let target = target.clone();
                std::thread::spawn(move || {
                    for j in 0..10 {
                        write_json_atomic(&target, &(i, j)).unwrap();
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let parsed: Option<(i32, i32)> = read_json(&target);
        let _ = fs::remove_dir_all(&dir);
        assert!(parsed.is_some());
    }
}

pub(crate) fn maintain_previews(dir: &Path, mb: u64) {
    let touch = dir.join(".lru");
    let _ = fs::write(&touch, []);
    let _ = fs::remove_file(touch);
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if mb != 0 && last.is_none_or(|t| t.elapsed().as_secs() >= 300) {
        *last = Some(std::time::Instant::now());
        drop(last);
        let skip = dir.to_path_buf();
        let limit = mb.saturating_mul(1024 * 1024);
        let _ = std::thread::Builder::new()
            .name("rz-preview-gc".into())
            .spawn(move || {
                enforce_preview_cache_limit(limit, &skip);
            });
    }
}

fn course_media(name: &str) -> bool {
    name.starts_with("course-") && (name.ends_with(".image") || name.ends_with(".etag"))
}
fn evict_dir_lru(
    media_root: Option<&Path>,
    dirs: &[PathBuf],
    skip: Option<&Path>,
    // Neither deleted nor counted towards the limit.
    protected: &HashSet<PathBuf>,
    limit_bytes: u64,
) {
    let now = SystemTime::now();
    let mut files = Vec::new();
    let mut bytes = 0u64;
    let mut stack: Vec<PathBuf> = dirs.to_vec();
    while let Some(dir) = stack.pop() {
        let only_courses = media_root == Some(dir.as_path());
        for e in fs::read_dir(dir).into_iter().flatten().flatten() {
            if only_courses && !course_media(&e.file_name().to_string_lossy()) {
                continue;
            }
            if let Ok(meta) = e.metadata() {
                if meta.is_dir() {
                    stack.push(e.path());
                } else if meta.is_file()
                    && !e.file_name().to_string_lossy().contains(".part-")
                    && !protected.contains(&e.path())
                {
                    bytes += meta.len();
                    files.push((meta.modified().unwrap_or(now), meta.len(), e.path()));
                }
            }
        }
    }
    if bytes <= limit_bytes {
        return;
    }
    files.sort_unstable();
    for (_, size, path) in files {
        if bytes <= limit_bytes {
            break;
        }
        if skip != Some(path.as_path()) && fs::remove_file(&path).is_ok() {
            bytes -= size;
            if let Some(parent) = path.parent()
                && !dirs.iter().any(|root| root == parent)
            {
                let _ = fs::remove_dir(parent);
            }
        }
    }
}

pub(crate) fn touch_download(root: &Path, target: &Path) {
    let now = SystemTime::now();
    if let Ok(file) = fs::File::options().write(true).open(target) {
        let _ = file.set_modified(now);
    }
    static LAST: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if last.is_some_and(|t| t.elapsed().as_secs() < 300) {
        return;
    }
    *last = Some(std::time::Instant::now());
    drop(last);
    let root = root.to_path_buf();
    let target = target.to_path_buf();
    let _ = std::thread::Builder::new()
        .name("rz-cache-gc".into())
        .spawn(move || {
            #[cfg(target_os = "android")]
            const DOWNLOAD_CAP: u64 = 512 * 1024 * 1024;
            #[cfg(not(target_os = "android"))]
            const DOWNLOAD_CAP: u64 = 2 * 1024 * 1024 * 1024;
            #[cfg(target_os = "android")]
            const MEDIA_CAP: u64 = 128 * 1024 * 1024;
            #[cfg(not(target_os = "android"))]
            const MEDIA_CAP: u64 = 256 * 1024 * 1024;

            evict_dir_lru(
                None,
                &[
                    root.join("resources"),
                    root.join("feedback"),
                    root.join("lecturer-attachments"),
                    root.join("partial"),
                ],
                Some(&target),
                &crate::offline::protected_files(&root),
                DOWNLOAD_CAP,
            );
            evict_dir_lru(
                Some(&root),
                &[
                    root.join("page-images"),
                    root.join("avatars"),
                    root.join("actors"),
                    root.join("validators"),
                    root.clone(),
                ],
                Some(&target),
                &HashSet::new(),
                MEDIA_CAP,
            );
        });
}

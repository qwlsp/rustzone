use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use url::Url;

pub(crate) mod bench;
mod calendar;
pub(crate) use calendar::CalendarBatch;
pub(crate) mod network;
mod ranges;
mod transfer;
pub(crate) mod video;

pub struct InstanceOrigin;
pub const BASE: InstanceOrigin = InstanceOrigin;
impl std::fmt::Display for InstanceOrigin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(crate::instance::origin())
    }
}

/// Whether LearningZone still has to be told that this learner opened the topic.
fn needs_view(progress: &serde_json::Value, user: u64, topic: u64) -> Result<bool> {
    ensure!(
        progress["UserId"] == user
            && progress["ObjectId"] == topic
            && progress["Visited"].is_boolean(),
        "Unexpected LearningZone progress record"
    );
    Ok(progress["Visited"] == false)
}

#[derive(Serialize, Deserialize)]
struct SessionHint {
    key: [u8; 32],
    lp: String,
    le: String,
    uid: Option<u64>,
}

struct Verified {
    key: [u8; 32],
    lp: String,
    le: String,
    uid: Option<u64>,
    at: std::time::Instant,
}
static VERIFIED: Mutex<Option<Verified>> = Mutex::new(None);

#[derive(Default)]
struct DownloadProgressState {
    active: bool,
    downloaded: u64,
    total: Option<u64>,
    seq: u64,
}

struct DownloadGate {
    lock: Mutex<()>,
    progress: Mutex<DownloadProgressState>,
    cv: std::sync::Condvar,
}

impl DownloadGate {
    fn new() -> Self {
        Self {
            lock: Mutex::new(()),
            progress: Mutex::new(DownloadProgressState::default()),
            cv: std::sync::Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::LockResult<std::sync::MutexGuard<'_, ()>> {
        self.lock.lock()
    }

    fn try_lock(&self) -> std::sync::TryLockResult<std::sync::MutexGuard<'_, ()>> {
        self.lock.try_lock()
    }

    /// Waits for the target, passing on the progress of whoever holds it.
    fn acquire_with_progress(
        &self,
        cancelled: &dyn Fn() -> bool,
        on_progress: &mut impl FnMut(u64, Option<u64>),
    ) -> Result<DownloadPermit<'_>> {
        let mut last_seq = 0u64;
        loop {
            ensure!(!cancelled(), "Download cancelled");
            let guard = match self.lock.try_lock() {
                Ok(guard) => Some(guard),
                Err(std::sync::TryLockError::Poisoned(e)) => Some(e.into_inner()),
                Err(std::sync::TryLockError::WouldBlock) => None,
            };
            let mut st = self.progress.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(guard) = guard {
                st.active = true;
                st.downloaded = 0;
                st.total = None;
                st.seq = st.seq.wrapping_add(1);
                self.cv.notify_all();
                drop(st);
                return Ok(DownloadPermit {
                    gate: self,
                    _guard: guard,
                });
            }
            if !st.active {
                // Brief wait if the holder used `.lock()` without `acquire_with_progress`.
                drop(st);
                std::thread::sleep(Duration::from_millis(5));
            } else if st.seq != last_seq {
                let (dl, total) = (st.downloaded, st.total);
                last_seq = st.seq;
                drop(st);
                on_progress(dl, total);
            } else {
                drop(
                    self.cv
                        .wait_timeout(st, Duration::from_millis(30))
                        .unwrap_or_else(|e| e.into_inner()),
                );
            }
        }
    }
}

struct DownloadPermit<'a> {
    gate: &'a DownloadGate,
    _guard: std::sync::MutexGuard<'a, ()>,
}

impl DownloadPermit<'_> {
    fn report(&self, downloaded: u64, total: Option<u64>) {
        let mut st = self.gate.progress.lock().unwrap_or_else(|e| e.into_inner());
        st.downloaded = downloaded;
        st.total = total;
        st.seq = st.seq.wrapping_add(1);
        self.gate.cv.notify_all();
    }
}

impl Drop for DownloadPermit<'_> {
    fn drop(&mut self) {
        let mut st = self.gate.progress.lock().unwrap_or_else(|e| e.into_inner());
        st.active = false;
        st.seq = st.seq.wrapping_add(1);
        self.gate.cv.notify_all();
    }
}

static DOWNLOAD_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<DownloadGate>>>> = OnceLock::new();

fn lock_download_target(target: &Path) -> Arc<DownloadGate> {
    let map = DOWNLOAD_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
    guard.retain(|_, lock| Arc::strong_count(lock) > 1);
    Arc::clone(
        guard
            .entry(target.to_path_buf())
            .or_insert_with(|| Arc::new(DownloadGate::new())),
    )
}

/// Reads exactly as many bytes as the request announced. A file can change while it is being
/// uploaded: ureq fails on extra bytes, and never returns if some are missing.
pub(crate) struct ExactReader<R> {
    inner: R,
    left: u64,
}

impl<R: Read> ExactReader<R> {
    pub(crate) fn new(inner: R, length: u64) -> Self {
        Self {
            inner,
            left: length,
        }
    }
}

impl<R: Read> Read for ExactReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let want = self.left.min(buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..want])?;
        if n == 0 && want > 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "The file became shorter while it was being uploaded",
            ));
        }
        self.left -= n as u64;
        Ok(n)
    }
}

enum MultipartPart {
    Bytes(std::io::Cursor<Vec<u8>>),
    File(
        ExactReader<fs::File>,
        crate::receipts::SentFile,
        sha2::Sha256,
    ),
}
struct MultipartReader {
    parts: std::collections::VecDeque<MultipartPart>,
    /// Hashed on the way out, as a file can change right after it was sent.
    sent: Arc<Mutex<Vec<crate::receipts::SentFile>>>,
}
impl std::io::Read for MultipartReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        while let Some(front) = self.parts.front_mut() {
            let n = match front {
                MultipartPart::Bytes(c) => c.read(buf)?,
                MultipartPart::File(f, _, hasher) => {
                    let n = f.read(buf)?;
                    sha2::Digest::update(hasher, &buf[..n]);
                    n
                }
            };
            if n > 0 {
                return Ok(n);
            }
            if let Some(MultipartPart::File(_, mut file, hasher)) = self.parts.pop_front() {
                file.sha256 = crate::receipts::hex(&sha2::Digest::finalize(hasher));
                self.sent
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .push(file);
            }
        }
        Ok(0)
    }
}

/// Measures the multipart request as the HTTP client consumes it, without buffering files.
struct UploadReader<R, F> {
    inner: R,
    on_progress: F,
    sent: u64,
    total: u64,
    last_emit: std::time::Instant,
}

impl<R: Read, F: FnMut(u64, Option<u64>)> UploadReader<R, F> {
    fn new(inner: R, total: u64, mut on_progress: F) -> Self {
        on_progress(0, Some(total));
        Self {
            inner,
            on_progress,
            sent: 0,
            total,
            last_emit: std::time::Instant::now(),
        }
    }
}

impl<R: Read, F: FnMut(u64, Option<u64>)> Read for UploadReader<R, F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.sent += n as u64;
        if n > 0
            && (self.sent >= self.total || self.last_emit.elapsed() >= Duration::from_millis(45))
        {
            (self.on_progress)(self.sent, Some(self.total));
            self.last_emit = std::time::Instant::now();
        }
        Ok(n)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Course {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub image_url: String,
}

impl Course {
    pub fn title(&self) -> &str {
        self.name.split(" - ").next().unwrap_or(&self.name)
    }
    pub fn label(&self) -> &str {
        self.name.split(" - ").nth(1).unwrap_or(&self.code)
    }
    pub fn year(&self) -> Option<u32> {
        self.label()
            .split('_')
            .filter_map(|s| s.parse::<u32>().ok())
            .find(|y| (2000..2100).contains(y))
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Enrollment {
    org_unit: Course,
    access: Access,
    #[serde(default)]
    pin_date: Option<String>,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Access {
    can_access: bool,
    #[serde(default)]
    classlist_role_name: Option<String>,
    #[serde(default, rename = "LISRoles")]
    lis_roles: Option<Vec<String>>,
}

impl Access {
    fn is_lecturer(&self) -> bool {
        self.classlist_role_name
            .iter()
            .chain(self.lis_roles.iter().flatten())
            .any(|role| crate::lecturer::is_teaching_role(role))
    }
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Page {
    items: Vec<Enrollment>,
    paging_info: Paging,
}
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Paging {
    has_more_items: bool,
    bookmark: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Toc {
    #[serde(default)]
    pub modules: Vec<Module>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Module {
    pub module_id: u64,
    pub title: String,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default)]
    pub is_hidden: bool,
    #[serde(default)]
    pub description: RichTextField,
    #[serde(default)]
    pub modules: Vec<Module>,
    #[serde(default)]
    pub topics: Vec<Topic>,
}
impl Module {
    pub fn find_topic(&self, id: u64) -> Option<&Topic> {
        self.topics
            .iter()
            .find(|topic| topic.topic_id == id)
            .or_else(|| self.modules.iter().find_map(|module| module.find_topic(id)))
    }

    pub fn count(&self) -> usize {
        self.topics.len() + self.modules.iter().map(Module::count).sum::<usize>()
    }
    pub fn find(&self, id: u64) -> Option<&Module> {
        if self.module_id == id {
            Some(self)
        } else {
            self.modules.iter().find_map(|m| m.find(id))
        }
    }
    pub fn collect_topic_ids(&self, out: &mut Vec<u64>) {
        for t in &self.topics {
            out.push(t.topic_id);
        }
        for sub in &self.modules {
            sub.collect_topic_ids(out);
        }
    }
    pub fn completion(&self, local: &std::collections::HashSet<u64>) -> (usize, usize) {
        let mut done = self
            .topics
            .iter()
            .filter(|t| t.is_completed() || local.contains(&t.topic_id))
            .count();
        let mut total = self.topics.len();
        for sub in &self.modules {
            let (d, t) = sub.completion(local);
            done += d;
            total += t;
        }
        (done, total)
    }
}
impl Toc {
    pub fn all_topic_ids(&self) -> Vec<u64> {
        let mut ids = Vec::new();
        for m in &self.modules {
            m.collect_topic_ids(&mut ids);
        }
        ids
    }
    pub fn completion(&self, local: &std::collections::HashSet<u64>) -> (usize, usize) {
        let mut done = 0;
        let mut total = 0;
        for m in &self.modules {
            let (d, t) = m.completion(local);
            done += d;
            total += t;
        }
        (done, total)
    }
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct Topic {
    #[serde(skip)]
    pub(crate) media_course: u64,
    pub topic_id: u64,
    pub title: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub type_identifier: String,
    #[serde(default)]
    pub is_locked: bool,
    #[serde(default)]
    pub is_hidden: bool,
    #[serde(default)]
    pub last_modified_date: Option<String>,
    #[serde(
        default,
        alias = "DateCreated",
        alias = "CreationDate",
        skip_serializing_if = "Option::is_none"
    )]
    pub created_date: Option<String>,
    #[serde(default)]
    pub tool_item_id: Option<u64>,
    #[serde(default)]
    pub activity_type: Option<u32>,
    #[serde(default)]
    pub unread: Option<bool>,
}
impl Topic {
    pub fn is_completed(&self) -> bool {
        self.unread == Some(false)
    }
    pub(crate) fn quiz_id(&self) -> Option<u64> {
        // Quizzes added to a module arrive as quick links: "…quickLink.d2l?ou=1&type=quiz".
        if self.activity_type != Some(4)
            && !self.url.contains("type=quiz")
            && !self.url.contains("quizzing")
            && self.type_identifier != "Quiz"
        {
            return None;
        }
        self.tool_item_id.or_else(|| {
            self.url
                .split_once("qi=")?
                .1
                .split(['&', '#'])
                .next()?
                .parse()
                .ok()
        })
    }

    pub(crate) fn assessment_key(&self) -> Option<(DeadlineKind, u64)> {
        self.dropbox_folder_id()
            .map(|id| (DeadlineKind::Assignment, id))
            .or_else(|| self.quiz_id().map(|id| (DeadlineKind::Quiz, id)))
    }

    pub fn dropbox_folder_id(&self) -> Option<u64> {
        if self.activity_type == Some(3) || self.url.contains("type=dropbox") {
            self.tool_item_id
        } else {
            None
        }
    }
    pub(crate) fn learning_tool_url(&self) -> Option<String> {
        if self.is_locked || self.type_identifier != "Link" {
            return None;
        }
        let base = Url::parse(crate::instance::origin()).ok()?;
        let url = base.join(&self.url).ok()?;
        (url.origin() == base.origin()
            && url
                .path()
                .eq_ignore_ascii_case("/d2l/common/dialogs/quickLink/quickLink.d2l")
            && url.query_pairs().any(|(key, value)| {
                key.eq_ignore_ascii_case("type") && value.eq_ignore_ascii_case("lti")
            }))
        .then(|| url.into())
    }

    pub fn file(&self) -> bool {
        self.hosted_video()
            || self.type_identifier == "File"
                && (self.url.starts_with("/content/")
                    || self.url.starts_with(&format!("{BASE}/content/")))
    }
    pub fn kind(&self) -> String {
        if self.dropbox_folder_id().is_some() {
            return "ASSIGNMENT".into();
        }
        if self.quiz_id().is_some() && !self.file() {
            return "QUIZ".into();
        }
        if self.hosted_video() {
            return "MP4".into();
        }
        if !self.file() {
            return "LINK".into();
        }
        let path = self.url.split(['?', '#']).next().unwrap_or(&self.url);
        if path.to_ascii_lowercase().ends_with(".tar.gz") {
            return "TAR.GZ".into();
        }
        path.rsplit('.')
            .next()
            .filter(|s| s.len() <= 6)
            .unwrap_or("FILE")
            .to_uppercase()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct RichTextField {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub html: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct NewsItem {
    pub id: u64,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: RichTextField,
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub is_published: bool,
    #[serde(default)]
    pub is_hidden: bool,
    #[serde(default)]
    pub attachments: Vec<NewsAttachment>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct NewsAttachment {
    pub file_id: u64,
    pub file_name: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActivityAttachment {
    pub name: String,
    pub url: String,
    pub kind: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ActivityPost {
    pub id: String,
    pub author: String,
    #[serde(default)]
    pub author_image: Option<PathBuf>,
    pub published: Option<String>,
    pub html: String,
    pub text: String,
    #[serde(default)]
    pub attachments: Vec<ActivityAttachment>,
}

/// Brightspace can publish copies with distinct article IDs. Collapse only
/// matching author, full content and files within the same displayed minute.
pub(crate) fn unique_posts(mut posts: Vec<ActivityPost>) -> Vec<ActivityPost> {
    let mut ids = std::collections::HashSet::new();
    let mut copies = std::collections::HashSet::new();
    posts.retain_mut(|post| {
        if !post.id.is_empty() && !ids.insert(post.id.clone()) {
            return false;
        }
        if post.text.trim().is_empty() && !post.html.is_empty() {
            post.text = strip_html_plain(&post.html);
        }
        let Some(time) = post.published.as_deref().and_then(parse_iso_unix) else {
            return true;
        };
        let body = &post.text;
        let files = post
            .attachments
            .iter()
            .map(|a| a.url.clone())
            .collect::<Vec<_>>();
        copies.insert((
            time / 60,
            post.author.clone(),
            body.split_whitespace().collect::<Vec<_>>().join(" "),
            files,
        ))
    });
    posts
}

/// Cuts the blank bars off a photo that was padded to a square, so it can fill a round
/// avatar. `None` when there is nothing to cut: bars must sit on both opposite sides while
/// the picture reaches the other two, which leaves logos and plain backdrops alone.
fn trim_photo_bars(photo: &image::DynamicImage) -> Option<image::DynamicImage> {
    let pixels = photo.to_rgba8();
    let (w, h) = pixels.dimensions();
    let blank = |x, y| {
        let [r, g, b, a] = pixels.get_pixel(x, y).0;
        a < 16 || (r >= 238 && g >= 238 && b >= 238)
    };
    let blank_row = |y: &u32| (0..w).all(|x| blank(x, *y));
    let blank_col = |x: &u32| (0..h).all(|y| blank(*x, y));
    let top = (0..h).take_while(blank_row).count() as u32;
    if top == h {
        return None;
    }
    let bottom = (0..h).rev().take_while(blank_row).count() as u32;
    let left = (0..w).take_while(blank_col).count() as u32;
    let right = (0..w).rev().take_while(blank_col).count() as u32;
    // One more line per side drops the soft edge that compression leaves.
    if top > 1 && bottom > 1 && left.max(right) <= 1 && h > top + bottom + 2 {
        Some(photo.crop_imm(0, top + 1, w, h - top - bottom - 2))
    } else if left > 1 && right > 1 && top.max(bottom) <= 1 && w > left + right + 2 {
        Some(photo.crop_imm(left + 1, 0, w - left - right - 2, h))
    } else {
        None
    }
}

fn actor_profile(value: &serde_json::Value) -> (String, Option<String>) {
    fn related<'a>(value: &'a serde_json::Value, relation: &str) -> Option<&'a serde_json::Value> {
        value.get("entities")?.as_array()?.iter().find(|entity| {
            entity["rel"]
                .as_array()
                .is_some_and(|rels| rels.iter().any(|rel| rel.as_str() == Some(relation)))
        })
    }
    let name = related(value, "https://api.brightspace.com/rels/display-name")
        .and_then(|entity| entity["properties"]["name"].as_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or("Course Update")
        .to_owned();
    let image = related(value, "https://api.brightspace.com/rels/user-profile")
        .and_then(|profile| related(profile, "https://api.brightspace.com/rels/profile-image"))
        .and_then(|image| image["links"].as_array())
        .and_then(|links| {
            let find_rel = |target: &str| {
                links.iter().find(|link| {
                    link["rel"]
                        .as_array()
                        .is_some_and(|rels| rels.iter().any(|rel| rel.as_str() == Some(target)))
                })
            };
            find_rel("alternate")
                .or_else(|| find_rel("https://api.brightspace.com/rels/thumbnail#tile"))
                .or_else(|| find_rel("https://api.brightspace.com/rels/thumbnail#regular"))
        })
        .and_then(|link| link["href"].as_str())
        .map(ToOwned::to_owned);
    (name, image)
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SubmissionFile {
    pub file_id: u64,
    pub file_name: String,
    pub size: u64,
    #[serde(default)]
    pub download_url: Option<String>,
    #[serde(default)]
    pub turnitin: Option<Turnitin>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Turnitin {
    pub similarity: Option<u8>,
    pub report_url: Option<String>,
    pub grading_url: Option<String>,
    pub pending: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct SubmissionRecord {
    pub id: u64,
    pub submission_date: Option<String>,
    pub comment_text: String,
    pub files: Vec<SubmissionFile>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct FeedbackAttachment {
    pub name: String,
    pub url: String,
}

/// The rule of an assignment that can only be handed in once.
pub(crate) const ONE_SUBMISSION: &str = "Only one submission allowed";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct AssignmentDetail {
    pub id: u64,
    pub course_id: u64,
    pub name: String,
    pub due_date: Option<String>,
    /// When it stops taking work.
    #[serde(default)]
    pub end_date: Option<String>,
    pub instructions_html: String,
    pub instructions_text: String,
    pub submission_type: String,
    pub allowed_files: String,
    pub submissions_rule: String,
    pub submitted: bool,
    pub score: Option<String>,
    #[serde(default)]
    pub feedback_date: Option<String>,
    #[serde(default)]
    pub feedback_page: Option<String>,
    pub feedback_text: Option<String>,
    #[serde(default)]
    pub rubrics: Vec<crate::rubric::Report>,
    #[serde(default)]
    pub feedback_attachments: Vec<FeedbackAttachment>,
    /// Files and links the lecturer added to the instructions.
    #[serde(default)]
    pub brief_attachments: Vec<FeedbackAttachment>,
    pub submissions: Vec<SubmissionRecord>,
}

impl AssignmentDetail {
    fn format_score(score: f64, denominator: Option<f64>) -> String {
        fn fmt_num(n: f64) -> String {
            if (n - n.round()).abs() < 1e-6 {
                format!("{}", n.round() as i64)
            } else {
                format!("{n:.1}")
            }
        }
        match denominator.filter(|&d| d > 0.0) {
            Some(den) => format!("{} / {}", fmt_num(score), fmt_num(den)),
            None => format!("{score:.1}"),
        }
    }

    fn read_feedback(&mut self, entry: &serde_json::Value, version: &str) {
        let Some(feedback) = entry.get("Feedback").filter(|v| !v.is_null()) else {
            return;
        };
        let entity = &entry["Entity"];
        self.read_feedback_object(
            feedback,
            entity["EntityType"].as_str(),
            entity["EntityId"].as_u64(),
            version,
            None,
        );
    }

    fn read_feedback_object(
        &mut self,
        feedback: &serde_json::Value,
        entity_type: Option<&str>,
        entity_id: Option<u64>,
        version: &str,
        score_denominator: Option<f64>,
    ) {
        self.score = feedback
            .get("Score")
            .and_then(|v| v.as_f64())
            .map(|s| Self::format_score(s, score_denominator));
        let rich_text = &feedback["Feedback"];
        let text = rich_text["Text"].as_str().unwrap_or_default().trim();
        let text = if text.is_empty() {
            crate::reader::Document::parse(
                rich_text["Html"].as_str().unwrap_or_default(),
                Url::parse(crate::instance::origin()).expect("valid LearningZone URL"),
            )
            .to_markdown()
        } else {
            text.to_owned()
        };
        self.feedback_text = (!text.trim().is_empty()).then_some(text);
        if let (Some(entity_id), Some(entity_type)) = (entity_id, entity_type)
            && matches!(entity_type, "User" | "Group")
            && let Some(files) = feedback["Files"].as_array()
        {
            for file in files {
                if file["IsDeleted"].as_bool() == Some(true) {
                    continue;
                }
                let Some(file_id) = file["FileId"].as_u64() else {
                    continue;
                };
                self.feedback_attachments.push(FeedbackAttachment {
                    name: file["FileName"].as_str().unwrap_or("Feedback file").to_owned(),
                    url: format!("/d2l/api/le/{version}/{}/dropbox/folders/{}/feedback/{}/{entity_id}/attachments/{file_id}", self.course_id, self.id, entity_type.to_ascii_lowercase()),
                });
            }
        }
        if let Some(links) = feedback["Links"].as_array() {
            for link in links {
                if let Some(url) = link["Href"].as_str().filter(|url| !url.is_empty()) {
                    self.feedback_attachments.push(FeedbackAttachment {
                        name: link["LinkName"]
                            .as_str()
                            .unwrap_or("Feedback link")
                            .to_owned(),
                        url: url.to_owned(),
                    });
                }
            }
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct GradeValue {
    #[serde(default)]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub released_date: Option<String>,
    #[serde(default)]
    pub grade_object_identifier: String,
    #[serde(default)]
    pub grade_object_name: String,
    #[serde(default)]
    pub displayed_grade: Option<String>,
    #[serde(default)]
    pub points_numerator: Option<f64>,
    #[serde(default)]
    pub points_denominator: Option<f64>,
    #[serde(default)]
    pub weighted_numerator: Option<f64>,
    #[serde(default)]
    pub weighted_denominator: Option<f64>,
    #[serde(default)]
    pub comments: Option<RichTextField>,
    #[serde(default)]
    pub grade_object_type: u32,
}

impl GradeValue {
    /// A calculated final grade or a category, which repeats the marks inside it.
    pub fn is_total(&self) -> bool {
        matches!(self.grade_object_type, 7..=9)
    }

    pub fn display_score(&self) -> String {
        if let Some(displayed) = &self.displayed_grade
            && !displayed.trim().is_empty()
        {
            return displayed.trim().to_owned();
        }
        if let (Some(n), Some(d)) = (self.points_numerator, self.points_denominator)
            && d > 0.0
        {
            return format!("{n:.1} / {d:.1}");
        }
        if let (Some(n), Some(d)) = (self.weighted_numerator, self.weighted_denominator)
            && d > 0.0
        {
            return format!("{n:.1} / {d:.1}");
        }
        "—".into()
    }

    pub fn ratio(&self) -> Option<f64> {
        if let (Some(n), Some(d)) = (self.points_numerator, self.points_denominator)
            && d > 0.0
        {
            return Some((n / d).clamp(0.0, 1.0));
        }
        if let (Some(n), Some(d)) = (self.weighted_numerator, self.weighted_denominator)
            && d > 0.0
        {
            return Some((n / d).clamp(0.0, 1.0));
        }
        None
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
pub enum DeadlineKind {
    Event,
    Assignment,
    Quiz,
}

impl DeadlineKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Assignment => "ASSIGNMENT",
            Self::Quiz => "QUIZ",
            Self::Event => "EVENT",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Deadline {
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
    pub id: u64,
    pub course_id: u64,
    pub kind: DeadlineKind,
    pub title: String,
    pub due_date: Option<String>,
    pub url: String,
    #[serde(default)]
    pub submitted: Option<bool>,
    #[serde(default)]
    pub score: Option<String>,
}

impl Deadline {
    /// Checklist items are events that are due, not events that start.
    pub(crate) fn is_checklist(&self) -> bool {
        self.kind == DeadlineKind::Event && self.url.contains("/checklist/")
    }

    pub(crate) fn needs_submission_status(&self) -> bool {
        self.kind == DeadlineKind::Assignment && self.submitted.is_none() && self.score.is_none()
    }
}

#[derive(Clone)]
pub struct DeadlineUpdate {
    pub(crate) items: Vec<Deadline>,
    missing: Vec<DeadlineKind>,
    statuses_ok: bool,
}

const STATUS_LOOKUPS: usize = if cfg!(target_os = "android") { 6 } else { 12 };

impl DeadlineUpdate {
    pub(crate) fn complete(&self) -> bool {
        self.missing.is_empty() && self.statuses_ok
    }

    pub(crate) fn merge(mut self, previous: &[Deadline]) -> Vec<Deadline> {
        for old in previous {
            if self.missing.contains(&old.kind) {
                self.items.push(old.clone());
            } else if matches!(old.kind, DeadlineKind::Assignment | DeadlineKind::Quiz)
                && let Some(new) = self
                    .items
                    .iter_mut()
                    .find(|d| d.kind == old.kind && d.id == old.id)
            {
                // An omitted row or stale list must not undo a confirmed submission.
                if new.submitted.is_none() {
                    new.submitted = old.submitted;
                    if new.score.is_none() {
                        new.score.clone_from(&old.score);
                    }
                } else if old.submitted == Some(true) && new.submitted == Some(false) {
                    new.submitted = Some(true);
                }
            }
        }
        self.sort();
        self.items
    }

    fn resolve_missing_statuses(
        &mut self,
        confirmed: &HashSet<u64>,
        early: &mut impl FnMut(DeadlineUpdate),
        lookup: &(impl Fn(u64) -> Result<Option<bool>> + Sync),
    ) {
        self.statuses_ok = false;
        let mut all_answered = true;
        // Reuse only positive evidence from this course. An old negative
        // may have changed since the user last opened the assignment.
        let mut gaps = Vec::new();
        for (i, item) in self.items.iter_mut().enumerate() {
            if item.needs_submission_status() {
                if confirmed.contains(&item.id) {
                    item.submitted = Some(true);
                } else {
                    gaps.push((i, item.id));
                }
            }
        }
        if !gaps.is_empty() {
            early(self.clone());
            let count = gaps.len();
            let queue = Mutex::new(gaps.into_iter());
            std::thread::scope(|scope| {
                let (tx, rx) = std::sync::mpsc::channel();
                // Keep requests in flight without waiting for the slower ones before
                // starting the next lookup.
                for _ in 0..count.min(STATUS_LOOKUPS) {
                    let tx = tx.clone();
                    let queue = &queue;
                    spawn_io(scope, move || {
                        loop {
                            let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                            let Some((i, id)) = next else { break };
                            if tx.send((i, lookup(id))).is_err() {
                                break;
                            }
                        }
                    });
                }
                drop(tx);
                let mut answers = 0;
                for (received, (i, status)) in rx.into_iter().enumerate() {
                    answers += 1;
                    let Ok(status) = status else {
                        all_answered = false;
                        continue;
                    };
                    self.items[i].submitted = status;
                    if status.is_some() && received + 1 < count {
                        early(self.clone());
                    }
                }
                all_answered &= answers == count;
            });
        }
        self.statuses_ok = all_answered;
    }

    fn sort(&mut self) {
        self.items.sort_by(|a, b| match (&a.due_date, &b.due_date) {
            (Some(da), Some(db)) => da.cmp(db),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.title.cmp(&b.title),
        });
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DropboxAvailability {
    #[serde(default)]
    start_date: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct DropboxFolder {
    id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    due_date: Option<String>,
    #[serde(default)]
    availability: Option<DropboxAvailability>,
    /// 0 is a file, 1 text, 2 on paper and 3 observed in person.
    #[serde(default)]
    submission_type: u8,
    #[serde(default)]
    is_hidden: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizItem {
    quiz_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
    #[serde(default)]
    due_date: Option<String>,
    #[serde(default)]
    is_active: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizPage {
    #[serde(default)]
    objects: Vec<QuizItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeadlineUrgency {
    Overdue,
    DueSoon,
    ThisWeek,
    Later,
    NoDueDate,
}

impl DeadlineUrgency {
    pub fn label(self) -> &'static str {
        match self {
            Self::Overdue => "Overdue",
            Self::DueSoon => "Due within 48h",
            Self::ThisWeek => "This week",
            Self::Later => "Upcoming",
            Self::NoDueDate => "No due date",
        }
    }
}

/// Parses an ISO-8601 UTC timestamp (`YYYY-MM-DDTHH:MM:SS...` or `YYYY-MM-DD`) into Unix seconds.
pub fn parse_iso_unix(iso: &str) -> Option<i64> {
    let s = iso.trim();
    if s.len() < 10 {
        return None;
    }
    let year: i64 = s.get(0..4)?.parse().ok()?;
    let month: u32 = s.get(5..7)?.parse().ok()?;
    let day: u32 = s.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let (hour, min, sec) = if s.len() >= 16 && s.as_bytes().get(10) == Some(&b'T') {
        let h: i64 = s.get(11..13)?.parse().ok()?;
        let m: i64 = s.get(14..16)?.parse().ok()?;
        let sc: i64 = s.get(17..19).and_then(|v| v.parse().ok()).unwrap_or(0);
        (h, m, sc)
    } else {
        (23, 59, 0)
    };
    // Howard Hinnant's days_from_civil algorithm.
    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m = month as u64;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + day as u64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe as i64 - 719468;
    Some(days * 86_400 + hour * 3_600 + min * 60 + sec)
}

pub fn now_unix_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Deadline {
    /// The day this belongs on in a calendar. Quizzes often have no due date, so they go on
    /// the day they close, else the day they opened.
    pub(crate) fn calendar_date(&self) -> Option<&str> {
        let quiz = self.kind == DeadlineKind::Quiz;
        self.due_date
            .as_deref()
            .or_else(|| self.end_date.as_deref().filter(|_| quiz))
            .or_else(|| self.start_date.as_deref().filter(|_| quiz))
    }

    pub(crate) fn has_closed(&self, now: i64) -> bool {
        let end = self.end_date.as_deref().and_then(parse_iso_unix);
        end.is_some_and(|end| end <= now)
    }

    /// A quiz that has opened and not closed. Without a closing date, it closes when it's due.
    pub(crate) fn is_open_quiz(&self, now: i64) -> bool {
        let passed =
            |date: &Option<String>| date.as_deref().and_then(parse_iso_unix).map(|at| at <= now);
        self.kind == DeadlineKind::Quiz
            && passed(&self.start_date) != Some(false)
            && passed(&self.end_date).or(passed(&self.due_date)) != Some(true)
    }

    pub fn urgency(&self, now_secs: i64) -> DeadlineUrgency {
        let Some(iso) = self.due_date.as_deref() else {
            return DeadlineUrgency::NoDueDate;
        };
        let Some(due) = parse_iso_unix(iso) else {
            return DeadlineUrgency::Later;
        };
        let diff = due - now_secs;
        if diff < 0 {
            DeadlineUrgency::Overdue
        } else if diff <= 48 * 3600 {
            DeadlineUrgency::DueSoon
        } else if diff <= 7 * 86_400 {
            DeadlineUrgency::ThisWeek
        } else {
            DeadlineUrgency::Later
        }
    }
}

fn ics_escape(input: &str) -> String {
    input
        .replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace('\r', "")
        .replace('\n', "\\n")
}

fn iso_to_ics_utc(iso: &str) -> Option<String> {
    let s = iso.trim();
    if s.len() < 10 {
        return None;
    }
    let y = s.get(0..4)?;
    let mo = s.get(5..7)?;
    let d = s.get(8..10)?;
    if s.len() >= 16 && s.as_bytes().get(10) == Some(&b'T') {
        let h = s.get(11..13)?;
        let mi = s.get(14..16)?;
        let sc = s.get(17..19).unwrap_or("00");
        Some(format!("{y}{mo}{d}T{h}{mi}{sc}Z"))
    } else {
        Some(format!("{y}{mo}{d}T235900Z"))
    }
}

/// Generates an RFC 5545 `.ics` calendar containing all deadlines with due dates.
pub fn export_deadlines_ics(deadlines: &[Deadline], courses: &[Course]) -> String {
    let course_titles: std::collections::HashMap<u64, &str> =
        courses.iter().map(|c| (c.id, c.title())).collect();
    let mut out = String::from(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//RustZone//DMU LearningZone//EN\r\nCALSCALE:GREGORIAN\r\nX-WR-CALNAME:LearningZone Deadlines\r\n",
    );
    for d in deadlines {
        let Some(due) = d.due_date.as_deref().and_then(iso_to_ics_utc) else {
            continue;
        };
        let course_name = course_titles
            .get(&d.course_id)
            .copied()
            .unwrap_or("LearningZone");
        let summary = format!("[{}] {} — {}", d.kind.label(), d.title, course_name);
        out.push_str("BEGIN:VEVENT\r\n");
        let occurrence = if d.kind == DeadlineKind::Event {
            format!("-{due}")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "UID:rustzone-{}-{}-{}{occurrence}@{}\r\n",
            d.course_id,
            d.kind.label().to_lowercase(),
            d.id,
            crate::instance::host()
        ));
        if let Some(stamp) = iso_to_ics_utc(&utc_iso(now_unix_secs())) {
            out.push_str(&format!("DTSTAMP:{stamp}\r\n"))
        }
        let all_day =
            d.kind == DeadlineKind::Event && d.due_date.as_ref().is_some_and(|s| s.len() == 10);
        let date_line = |key: &str, value: &str| {
            if all_day {
                format!("{key};VALUE=DATE:{}\r\n", &value[..8])
            } else {
                format!("{key}:{value}\r\n")
            }
        };
        out.push_str(&date_line("DTSTART", &due));
        // A quiz's end date is when it closes, not how long it lasts.
        if d.kind == DeadlineKind::Event
            && let Some(end) = d.end_date.as_deref().and_then(iso_to_ics_utc)
        {
            out.push_str(&date_line("DTEND", &end))
        }
        out.push_str(&format!("SUMMARY:{}\r\n", ics_escape(&summary)));
        out.push_str(&format!("URL:{}\r\n", ics_escape(&d.url)));
        out.push_str("BEGIN:VALARM\r\nTRIGGER:-PT24H\r\nACTION:DISPLAY\r\nDESCRIPTION:Scheduled in 24 hours\r\nEND:VALARM\r\n");
        out.push_str("END:VEVENT\r\n");
    }
    out.push_str("END:VCALENDAR\r\n");
    out
}

/// Formats an ISO-8601 timestamp (e.g. `2026-11-30T23:59:00.000Z`) as `2026-11-30 23:59`.
#[cfg(unix)]
fn local_ymd_hm(unix_secs: i64) -> Option<(i32, u32, u32, u32, u32)> {
    let t = libc::time_t::try_from(unix_secs).ok()?;
    // SAFETY: localtime_r writes into a live, correctly aligned platform tm.
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let ptr = unsafe { libc::localtime_r(&t, &mut tm) };
    if ptr.is_null() {
        return None;
    }
    Some((
        tm.tm_year + 1900,
        (tm.tm_mon + 1) as u32,
        tm.tm_mday as u32,
        tm.tm_hour as u32,
        tm.tm_min as u32,
    ))
}

#[cfg(target_os = "windows")]
fn local_ymd_hm(unix_secs: i64) -> Option<(i32, u32, u32, u32, u32)> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

    // Windows FILETIME counts 100ns intervals since 1601-01-01T00:00:00Z.
    const UNIX_TO_FILETIME_SECS: i64 = 11_644_473_600;
    let ticks = u64::try_from(unix_secs.checked_add(UNIX_TO_FILETIME_SECS)?)
        .ok()?
        .checked_mul(10_000_000)?;
    let utc_ft = FILETIME {
        dwLowDateTime: (ticks & 0xFFFF_FFFF) as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    let zero_st = SYSTEMTIME {
        wYear: 0,
        wMonth: 0,
        wDayOfWeek: 0,
        wDay: 0,
        wHour: 0,
        wMinute: 0,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut utc_st = zero_st;
    let mut local_st = zero_st;
    unsafe {
        if FileTimeToSystemTime(&utc_ft, &mut utc_st) == 0 {
            return None;
        }
        if SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut local_st) == 0 {
            return None;
        }
    }
    Some((
        i32::from(local_st.wYear),
        u32::from(local_st.wMonth),
        u32::from(local_st.wDay),
        u32::from(local_st.wHour),
        u32::from(local_st.wMinute),
    ))
}

#[cfg(not(any(unix, target_os = "windows")))]
fn local_ymd_hm(_unix_secs: i64) -> Option<(i32, u32, u32, u32, u32)> {
    None
}

fn format_unix_local(unix_secs: i64) -> Option<String> {
    let minute = unix_secs.div_euclid(60);
    thread_local! {
        static CACHE: std::cell::RefCell<HashMap<i64, String>> =
            std::cell::RefCell::new(HashMap::new());
    }
    if let Some(hit) = CACHE.with(|c| c.borrow().get(&minute).cloned()) {
        return Some(hit);
    }
    let (y, m, d, hh, mm) = local_ymd_hm(unix_secs)?;
    let formatted = format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02}");
    CACHE.with(|c| {
        let mut map = c.borrow_mut();
        if map.len() >= 512 {
            map.clear();
        }
        map.insert(minute, formatted.clone());
    });
    Some(formatted)
}

/// Returns today's local `(year, month 1..=12, day 1..=31)`.
pub fn today_local_ymd() -> (i32, u32, u32) {
    let now = now_unix_secs();
    let minute = now.div_euclid(60);
    thread_local! {
        static TODAY: std::cell::Cell<(i64, (i32, u32, u32))> =
            const { std::cell::Cell::new((i64::MIN, (2026, 1, 1))) };
    }
    let (cached_min, cached_ymd) = TODAY.with(std::cell::Cell::get);
    if cached_min == minute {
        return cached_ymd;
    }
    let ymd = local_ymd_hm(now)
        .map(|(y, m, d, _, _)| (y, m, d))
        .unwrap_or((2026, 1, 1));
    TODAY.with(|c| c.set((minute, ymd)));
    ymd
}

fn format_unix_with_offset(unix_secs: i64, offset_secs: i64) -> String {
    let shifted = unix_secs + offset_secs;
    let rem = shifted.rem_euclid(86_400);
    let hour = rem / 3_600;
    let min = (rem % 3_600) / 60;
    let (year, m, d) = civil_from_days(shifted.div_euclid(86_400));
    format!("{year:04}-{m:02}-{d:02} {hour:02}:{min:02}")
}

/// Days since 1970 of the local date `ts` falls on.
pub(crate) fn local_day(ts: i64) -> i64 {
    let Some((y, m, d, _, _)) = local_ymd_hm(ts) else {
        return ts.div_euclid(86_400);
    };
    days_from_civil(i64::from(y), i64::from(m), i64::from(d))
}

/// Seconds since 1970 as the clock on the wall shows them, to the minute.
pub(crate) fn local_clock(ts: i64) -> i64 {
    let Some((y, m, d, h, min)) = local_ymd_hm(ts) else {
        return ts;
    };
    days_from_civil(i64::from(y), i64::from(m), i64::from(d)) * 86_400
        + i64::from(h) * 3600
        + i64::from(min) * 60
}

/// The moment a clock here shows `clock`, which is [`local_clock`] the other way round.
pub(crate) fn local_to_unix(clock: i64) -> i64 {
    let mut ts = clock;
    // The second look is for times near a clock change.
    for _ in 0..2 {
        ts = clock - (local_clock(ts) - ts.div_euclid(60) * 60);
    }
    ts
}

/// The inverse of `civil_from_days`, also by Howard Hinnant.
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Year, month and day of a number of days since 1970.
pub(crate) fn civil_from_days(days: i64) -> (i64, u64, u64) {
    // Howard Hinnant's civil_from_days algorithm.
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (y + i64::from(m <= 2), m, d)
}

#[test]
fn local_days_match_the_shown_dates() {
    for ts in (-86_400 * 800..86_400 * 30_000).step_by(86_400 * 13 + 3607) {
        let shown = format_iso_short(&utc_iso(ts));
        let expected = parse_iso_unix(&shown[..10]).unwrap().div_euclid(86_400);
        assert_eq!(local_day(ts), expected, "{shown}");
        let (y, m, d) = civil_from_days(expected);
        assert_eq!(format!("{y:04}-{m:02}-{d:02}"), shown[..10]);
    }
}

pub(crate) fn utc_iso(unix_secs: i64) -> String {
    format!(
        "{}:{:02}Z",
        format_unix_with_offset(unix_secs, 0).replace(' ', "T"),
        unix_secs.rem_euclid(60)
    )
}

pub fn format_iso_short(iso: &str) -> String {
    let trimmed = iso.trim();
    let bytes = trimmed.as_bytes();
    let is_iso_date = bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    if is_iso_date && trimmed.len() >= 16 && bytes.get(10) == Some(&b'T') {
        if let Some(unix) = parse_iso_unix(trimmed)
            && let Some(local) = format_unix_local(unix)
        {
            return local;
        }
        trimmed
            .get(11..16)
            .map_or_else(|| trimmed.to_owned(), |t| format!("{} {t}", &trimmed[..10]))
    } else if is_iso_date {
        trimmed[..10].to_owned()
    } else {
        trimmed.to_owned()
    }
}

pub fn strip_html_plain(html: &str) -> String {
    // Single-pass tag stripping + entity decoding that preserves paragraph/line breaks.
    let bytes = html.as_bytes();
    let mut decoded = String::with_capacity(html.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'<' => {
                if let Some(rel_end) = bytes[i + 1..].iter().position(|&b| b == b'>') {
                    let tag = html[i + 1..i + 1 + rel_end].trim();
                    if tag.eq_ignore_ascii_case("/p") {
                        decoded.push_str("\n\n");
                    } else if tag.eq_ignore_ascii_case("br")
                        || tag.eq_ignore_ascii_case("br/")
                        || tag.eq_ignore_ascii_case("br /")
                        || tag.eq_ignore_ascii_case("/div")
                        || tag.eq_ignore_ascii_case("/li")
                    {
                        decoded.push('\n');
                    }
                    i += rel_end + 2;
                } else {
                    break;
                }
            }
            b'&' => {
                let rest = &html[i + 1..];
                if let Some(semi) = rest.find(';').filter(|&s| s <= 12) {
                    let ent = &rest[..semi];
                    let replacement: Option<char> = match ent {
                        "nbsp" => Some(' '),
                        "amp" => Some('&'),
                        "lt" => Some('<'),
                        "gt" => Some('>'),
                        "quot" => Some('"'),
                        "apos" => Some('\''),
                        "ndash" => Some('–'),
                        "mdash" => Some('—'),
                        "rsquo" => Some('’'),
                        "lsquo" => Some('‘'),
                        "rdquo" => Some('”'),
                        "ldquo" => Some('“'),
                        _ if ent.starts_with('#') => {
                            let num = &ent[1..];
                            let code = if let Some(hex) =
                                num.strip_prefix('x').or_else(|| num.strip_prefix('X'))
                            {
                                u32::from_str_radix(hex, 16).ok()
                            } else {
                                num.parse::<u32>().ok()
                            };
                            code.and_then(char::from_u32)
                                .map(|c| if c == '\u{00a0}' { ' ' } else { c })
                        }
                        _ => None,
                    };
                    if let Some(ch) = replacement {
                        decoded.push(ch);
                        i += semi + 2;
                        continue;
                    }
                }
                decoded.push('&');
                i += 1;
            }
            _ => {
                let ch = html[i..].chars().next().unwrap();
                decoded.push(if ch == '\u{00a0}' { ' ' } else { ch });
                i += ch.len_utf8();
            }
        }
    }
    let mut out = String::with_capacity(decoded.len());
    for para in decoded.split("\n\n") {
        let mut wrote_word = false;
        for word in para.split_whitespace() {
            if !wrote_word {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                wrote_word = true;
            } else {
                out.push(' ');
            }
            out.push_str(word);
        }
    }
    out
}

type FolderHtml = Arc<Mutex<Option<(std::time::Instant, Arc<str>)>>>;
#[derive(Default)]
struct ClientCaches {
    startup_uid: Option<u64>,
    refreshed_versions: Option<(String, String)>,
    folders: HashMap<u64, FolderHtml>,
    calendar: Option<(std::time::Instant, Arc<CalendarBatch>)>,
    prefetch: Option<Arc<std::sync::atomic::AtomicBool>>,
    attachments: HashMap<PathBuf, (std::time::Instant, std::time::SystemTime, Option<String>)>,
    csrf: Arc<Mutex<Option<(String, std::time::Instant)>>>,
    oauth_token: Option<(String, std::time::Instant)>,
    identity_lock: Arc<Mutex<()>>,
    token_lock: Arc<Mutex<()>>,
    whoami_id: Option<u64>,
    quiz_lists: HashMap<u64, (std::time::Instant, Arc<str>)>,
    quiz_list_locks: HashMap<u64, Arc<Mutex<()>>>,
    course_paths: HashMap<u64, String>,
    lecturer_courses: std::collections::HashSet<u64>,
    /// Courses pinned on LearningZone, and when that list was requested.
    pinned: Option<(std::time::Instant, HashSet<u64>)>,
    actors: std::collections::HashMap<String, (String, Option<PathBuf>)>,
    /// Authors whose photo exists but could not be fetched. The next refresh tries again.
    photo_failed: std::collections::HashSet<String>,
}

impl ClientCaches {
    /// Whether the author still has to be fetched. A photo can also disappear, when the
    /// file cache is cleared or trimmed.
    fn author_incomplete(&self, url: &str) -> bool {
        self.photo_failed.contains(url)
            || self
                .actors
                .get(url)
                .is_none_or(|(_, image)| image.as_ref().is_some_and(|p| !p.is_file()))
    }
}

#[derive(Clone)]
pub struct Client {
    pub(crate) agent: ureq::Agent,
    pub(crate) cookie: String,
    pub lp: String,
    pub le: String,
    pub cache: PathBuf,
    caches: std::sync::Arc<std::sync::Mutex<ClientCaches>>,
}

pub fn private_dir(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)?;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    #[cfg(not(unix))]
    fs::create_dir_all(path)?;
    Ok(())
}

fn open_with_mode(opts: &mut fs::OpenOptions, _mode: u32) -> &mut fs::OpenOptions {
    #[cfg(unix)]
    opts.mode(_mode);
    opts
}

static COOLDOWNS: std::sync::LazyLock<Mutex<HashMap<String, std::time::Instant>>> =
    std::sync::LazyLock::new(Default::default);
fn cool_down(url: &Url, delay: Duration) {
    let until = std::time::Instant::now() + delay.min(Duration::from_secs(30));
    COOLDOWNS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .entry(url.origin().ascii_serialization())
        .and_modify(|t| *t = (*t).max(until))
        .or_insert(until);
}
fn wait_retry(delay: Duration, cancelled: &dyn Fn() -> bool) -> Result<()> {
    let start = std::time::Instant::now();
    while let Some(left) = delay.checked_sub(start.elapsed()) {
        ensure!(!cancelled(), "Transfer cancelled");
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
    Ok(())
}
fn wait_for_origin(url: &Url, cancelled: &dyn Fn() -> bool) -> Result<()> {
    let origin = url.origin().ascii_serialization();
    let until = COOLDOWNS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&origin)
        .copied();
    if let Some(t) = until {
        wait_retry(
            t.saturating_duration_since(std::time::Instant::now()),
            cancelled,
        )?;
    }
    Ok(())
}
/// Whether a URL may receive the bearer token. Feeds and profiles contain links of their own.
fn takes_bearer_token(url: &Url) -> bool {
    url.scheme() == "https"
        && url
            .host_str()
            .is_some_and(|host| host.ends_with(".brightspace.com"))
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}
fn backoff(attempt: u32) -> Duration {
    use std::hash::BuildHasher;
    let base = 250u64 << attempt.min(6);
    let jitter = std::collections::hash_map::RandomState::new().hash_one(attempt) % (base / 2);
    Duration::from_millis(base + jitter)
}
/// Starts a short request on a thread as small as those of `Pool::io`.
fn spawn_io<'scope, 'env>(
    scope: &'scope std::thread::Scope<'scope, 'env>,
    work: impl FnOnce() + Send + 'scope,
) {
    // Without a thread the work stays in its queue, for the threads that did start.
    let _ = std::thread::Builder::new()
        .stack_size(512 * 1024)
        .spawn_scoped(scope, work);
}

/// Decodes a picture from the web. A small file can unpack to far more than fits in memory.
pub(crate) fn decode_image(
    mut reader: image::ImageReader<impl std::io::BufRead + std::io::Seek>,
) -> Option<image::DynamicImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().ok()
}

/// Assignments known to be handed in, which need no lookup of their own.
pub(crate) fn confirmed_submissions(known: &[Deadline]) -> HashSet<u64> {
    known
        .iter()
        .filter(|d| d.kind == DeadlineKind::Assignment && d.submitted == Some(true))
        .map(|d| d.id)
        .collect()
}

pub(crate) fn drain(mut response: ureq::http::Response<ureq::Body>) {
    use std::io::Read;
    let _ = std::io::copy(
        &mut response.body_mut().as_reader().take(65536),
        &mut std::io::sink(),
    );
}
/// The server's requested wait, in seconds or as a date, or our own backoff.
fn retry_delay(headers: &ureq::http::HeaderMap, attempt: u32) -> Duration {
    headers
        .get("retry-after")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| {
            let s = s.trim();
            s.parse::<u64>().ok().map(Duration::from_secs).or_else(|| {
                let date = chrono::DateTime::parse_from_rfc2822(s).ok()?;
                Some(Duration::from_secs(
                    date.timestamp().saturating_sub(now_unix_secs()).max(0) as u64,
                ))
            })
        })
        .unwrap_or_else(|| backoff(attempt))
}

const RETRIES: u32 = 2;

/// The answer to a request for something that is turned off or not for this learner.
#[derive(Debug)]
pub(crate) struct Refused(u16);
impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0 == 403 {
            "LearningZone denied access (HTTP 403). Refresh your session cookie and try again."
        } else {
            "This course resource is not available (HTTP 404)."
        })
    }
}
impl std::error::Error for Refused {}

/// Sends a request that is safe to repeat, retrying connection failures and busy
/// servers. Every caller shares one cooldown per origin, so a rate limit seen by one
/// worker holds back the rest. The outer error means the caller gave up.
fn send_retrying(
    url: &Url,
    retries: u32,
    cancelled: &dyn Fn() -> bool,
    mut send: impl FnMut() -> Result<std::result::Result<network::Reply, network::SendError>>,
) -> Result<(std::result::Result<network::Reply, String>, u32)> {
    let mut attempt = 0;
    loop {
        ensure!(!cancelled(), "Transfer cancelled");
        // Requests with a deadline of their own take their chance instead of waiting.
        if retries > 0 {
            wait_for_origin(url, cancelled)?;
        }
        let started = std::time::Instant::now();
        match send()? {
            Ok(response) => {
                let status = response.status().as_u16();
                let delay = retry_delay(response.headers(), attempt);
                // Also when this request gives up, or the others would run into the limit too.
                if status == 429 {
                    cool_down(url, delay);
                }
                if attempt == retries || !matches!(status, 429 | 502 | 503 | 504) {
                    return Ok((Ok(response), attempt));
                }
                if delay > Duration::from_secs(30) {
                    return Ok((Ok(response), attempt));
                }
                drain(response);
                wait_retry(delay, cancelled)?;
            }
            Err(error) => {
                if error.host_failed {
                    network::record_host_failure(url, started);
                }
                if attempt == retries || !error.transient {
                    return Ok((Err(error.message), attempt));
                }
                wait_retry(backoff(attempt), cancelled)?;
            }
        }
        attempt += 1;
    }
}

/// How a GET travels: buffered or streamed over the shared HTTP/2 connection, or as a
/// binary download with its own HTTP/1.1 connection and no overall time limit.
#[derive(Clone, Copy, PartialEq)]
enum Via {
    Api,
    Html,
    File,
}

#[derive(Clone, Copy, Default)]
struct Conditions<'a> {
    range: Option<(&'a str, &'a str)>,
    validator: Option<&'a str>,
    deadline: Option<std::time::Instant>,
}

pub(crate) fn cache_fresh(path: &Path, seconds: u64) -> bool {
    path.metadata()
        .and_then(|m| m.modified())
        .ok()
        .and_then(|at| at.elapsed().ok())
        .is_some_and(|age| age < Duration::from_secs(seconds))
}

fn valid_version(s: &str) -> bool {
    s.split_once('.')
        .is_some_and(|(a, b)| a.parse::<u16>().is_ok() && b.parse::<u16>().is_ok())
}

impl Client {
    pub(crate) fn remember_verified(cookie: &str, lp: String, le: String, uid: Option<u64>) {
        use sha2::Digest;
        let key: [u8; 32] = sha2::Sha256::digest(cookie.trim().as_bytes()).into();
        *VERIFIED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Verified {
            key,
            lp,
            le,
            uid,
            at: std::time::Instant::now(),
        });
    }
    pub fn connect(cookie_file: &Path) -> Result<Self> {
        Self::connect_reusing(cookie_file, None)
    }

    pub fn connect_reusing(cookie_file: &Path, previous: Option<Self>) -> Result<Self> {
        let raw = fs::read_to_string(cookie_file).with_context(|| {
            if cfg!(target_os = "android") {
                crate::ANDROID_SESSION_MISSING.to_owned()
            } else {
                format!(
                    "Cannot read session file {}. Click the key icon to paste your LearningZone cookie, or use --cookie PATH.",
                    cookie_file.display()
                )
            }
        })?;
        let raw = raw.trim();
        let cookie = if raw
            .get(..7)
            .is_some_and(|s| s.eq_ignore_ascii_case("cookie:"))
        {
            raw[7..].trim()
        } else {
            raw
        };
        ensure!(
            !cookie.is_empty() && !cookie.contains(['\n', '\r']) && cookie.contains('='),
            "Session file must contain a single Cookie request-header value."
        );
        if let Some(client) = previous
            && client.cookie == cookie
        {
            return Ok(client);
        }
        let cache = crate::cache::cache_dir();
        private_dir(&cache)?;
        let agent = network::shared_agent().clone();
        let mut client = Self {
            agent,
            cookie: cookie.into(),
            lp: String::new(),
            le: String::new(),
            cache,
            caches: std::sync::Arc::new(std::sync::Mutex::new(ClientCaches::default())),
        };
        use sha2::Digest;
        let key: [u8; 32] = sha2::Sha256::digest(cookie.as_bytes()).into();
        if let Some(v) = VERIFIED
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .filter(|v| v.key == key && v.at.elapsed() < Duration::from_secs(60))
        {
            client.lp = v.lp;
            client.le = v.le;
            client
                .caches
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .whoami_id = v.uid;
            return Ok(client);
        }
        let hint_path = client.cache.join("api-session.json");
        if cache_fresh(&hint_path, 86400)
            && let Some(hint) = crate::cache::read_json::<SessionHint>(&hint_path)
            && hint.key == key
            && valid_version(&hint.lp)
            && valid_version(&hint.le)
        {
            client.lp = hint.lp;
            client.le = hint.le;
            client
                .caches
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .startup_uid = hint.uid;
            let mut check = client.clone();
            std::thread::spawn(move || {
                if check.load_versions().is_ok() {
                    let uid = {
                        let mut state = check.caches.lock().unwrap_or_else(|e| e.into_inner());
                        state.refreshed_versions = Some((check.lp.clone(), check.le.clone()));
                        state.whoami_id.or(hint.uid)
                    };
                    check.save_hint(uid);
                }
            });
            return Ok(client);
        }
        client.load_versions()?;
        Ok(client)
    }

    pub(crate) fn startup_uid(&self) -> Option<u64> {
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .startup_uid
    }

    pub(crate) fn save_hint(&self, uid: Option<u64>) {
        use sha2::Digest;
        let (lp, le) = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .refreshed_versions
            .clone()
            .unwrap_or_else(|| (self.lp.clone(), self.le.clone()));
        let hint = SessionHint {
            key: sha2::Sha256::digest(self.cookie.as_bytes()).into(),
            lp,
            le,
            uid,
        };
        let path = self.cache.join("api-session.json");
        crate::cache::queue_write(path.clone(), move || {
            let _ = crate::cache::write_json_atomic(&path, &hint);
        });
    }

    fn load_versions(&mut self) -> Result<()> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Version {
            product_code: String,
            latest_version: String,
        }
        let versions: Vec<Version> = self.json("/d2l/api/versions/")?;
        self.le.clear();
        self.lp.clear();
        for version in versions {
            match version.product_code.as_str() {
                "lp" => self.lp = version.latest_version,
                "le" => self.le = version.latest_version,
                _ => {}
            }
        }
        ensure!(
            !self.lp.is_empty() && !self.le.is_empty(),
            "LearningZone did not report its API versions."
        );
        Ok(())
    }

    fn response(&self, path: &str) -> Result<network::Reply> {
        self.request(path, None)
    }

    fn request(&self, path: &str, validator: Option<&str>) -> Result<network::Reply> {
        let conditions = Conditions {
            validator,
            ..Default::default()
        };
        self.get(path, Via::Api, conditions, &|| false)
            .map(|(response, _)| response)
    }

    pub(crate) fn quiz_response(
        &self,
        path: &str,
        deadline: std::time::Instant,
    ) -> Result<network::Reply> {
        let conditions = Conditions {
            deadline: Some(deadline),
            ..Default::default()
        };
        self.get(path, Via::Api, conditions, &|| false)
            .map(|(response, _)| response)
    }

    fn send_get(
        &self,
        url: &Url,
        via: Via,
        conditions: Conditions,
        remaining: Option<Duration>,
    ) -> std::result::Result<network::Reply, network::SendError> {
        const AGENT: &str = concat!(
            "RustZone/",
            env!("CARGO_PKG_VERSION"),
            " (student desktop client)"
        );
        let referer = format!("{BASE}/d2l/home");
        if via != Via::File {
            let mut request = network::shared_h2_client()
                .get(url.as_str())
                .header("Cookie", &self.cookie)
                .header("User-Agent", AGENT)
                .header("Referer", referer);
            if let Some(remaining) = remaining {
                request = request.timeout(remaining);
            }
            if let Some(etag) = conditions.validator {
                request = request.header("If-None-Match", etag);
            }
            return network::h2_send(request, (via == Via::Api).then_some(32 * 1024 * 1024));
        }
        let mut request = self
            .agent
            .get(url.as_str())
            .header("Cookie", &self.cookie)
            .header("User-Agent", AGENT)
            .header("Referer", &referer)
            .header("Accept-Encoding", "identity");
        if let Some(etag) = conditions.validator {
            request = request.header("If-None-Match", etag);
        }
        if let Some((bytes, tag)) = conditions.range {
            request = request.header("Range", bytes);
            if !tag.is_empty() {
                request = request.header("If-Range", tag);
            }
        }
        let (headers, read) = if conditions.range.is_some() {
            (Duration::from_secs(20), Duration::from_secs(15))
        } else {
            (Duration::from_secs(45), Duration::from_secs(45))
        };
        request
            .config()
            .timeout_global(remaining)
            .timeout_resolve(Some(Duration::from_secs(15)))
            .timeout_per_write(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(headers))
            .timeout_connect(Some(Duration::from_secs(4)))
            .timeout_per_read(Some(read))
            .build()
            .call()
            .map_err(Into::into)
    }

    fn get(
        &self,
        path: &str,
        via: Via,
        conditions: Conditions,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(network::Reply, Url)> {
        let _span = crate::prof_span!("net::http_get");
        let started = std::time::Instant::now();
        let endpoint = bench::classify_path(path, via == Via::File, conditions.range.is_some());
        let mut retried = 0;
        let mut redirects = 0;
        let mut url = Url::parse(crate::instance::origin())?.join(path)?;
        for _ in 0..6 {
            let allowed = (url.scheme() == "https"
                && url.host_str() == Some(crate::instance::host())
                && url.port_or_known_default() == Some(443))
                || (cfg!(test) && url.scheme() == "http" && url.host_str() == Some("127.0.0.1"));
            ensure!(
                allowed,
                "Refusing to send session cookies outside LearningZone."
            );
            // Interactive requests share one deadline across redirects and retry manually.
            let retries = if conditions.deadline.is_some() {
                0
            } else {
                RETRIES
            };
            let (result, attempts) = send_retrying(&url, retries, cancelled, || {
                let remaining = conditions
                    .deadline
                    .map(|end| {
                        end.checked_duration_since(std::time::Instant::now())
                            .context("Quiz request timed out")
                    })
                    .transpose()?;
                Ok(self.send_get(&url, via, conditions, remaining))
            })?;
            retried += attempts;
            let record = |status, h2, bytes| {
                bench::record_http_with_proto(
                    endpoint,
                    "GET",
                    status,
                    started,
                    retried,
                    redirects,
                    conditions.validator.is_some(),
                    h2,
                    bytes,
                )
            };
            let response = match result {
                Ok(response) => response,
                Err(detail) => {
                    record(0, false, 0);
                    return Err(network::Unreachable(detail).into());
                }
            };
            let status = response.status().as_u16();
            if matches!(status, 301..=303 | 305..=399)
                || (status == 304 && conditions.validator.is_none())
            {
                redirects += 1;
                let next = url.join(
                    response
                        .headers()
                        .get("location")
                        .and_then(|h| h.to_str().ok())
                        .context("LearningZone returned a redirect without a destination")?,
                )?;
                drain(response);
                ensure!(
                    url.origin() == next.origin(),
                    "Your LearningZone session expired."
                );
                url = next;
                ensure!(
                    !url.path()
                        .split('/')
                        .any(|part| part.eq_ignore_ascii_case("login")
                            || part.eq_ignore_ascii_case("login.d2l")
                            || part.eq_ignore_ascii_case("login.aspx")),
                    "Your LearningZone session expired. Sign in in your browser, paste your cookie and press Refresh."
                );
                continue;
            }
            record(
                status,
                response.version() == ureq::http::Version::HTTP_2,
                if via == Via::Api {
                    response.body().content_length().unwrap_or_default()
                } else {
                    0
                },
            );
            match status {
                200..=299 | 304 => {}
                // The range engine decides what a refused range means.
                400 | 416 if conditions.range.is_some() => {}
                _ => {
                    drain(response);
                    match status {
                        401 => bail!(
                            "Your LearningZone session expired or requires sign-in. Sign in in your browser, paste your cookie and press Refresh."
                        ),
                        403 | 404 => return Err(Refused(status).into()),
                        code => bail!("LearningZone returned HTTP {code}. Try again shortly."),
                    }
                }
            }
            if via == Via::File {
                network::note_download_activity();
            }
            return Ok((response, url));
        }
        bail!("LearningZone redirected too many times. Refresh your session and try again.")
    }

    pub(crate) fn json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        Self::read_json_response(self.response(path)?)
    }

    pub(crate) fn read_json_response<T: DeserializeOwned>(
        mut response: ureq::http::Response<ureq::Body>,
    ) -> Result<T> {
        ensure!(
            !response
                .headers()
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .is_some_and(|v| v.to_ascii_lowercase().starts_with("text/html")),
            "Your LearningZone session expired."
        );
        response
            .body_mut()
            .read_json()
            .context("Invalid LearningZone JSON response")
    }

    pub(crate) fn cached_quiz_list(&self, id: u64) -> Option<Arc<str>> {
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .quiz_lists
            .get(&id)
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(60))
            .map(|(_, text)| Arc::clone(text))
    }

    pub(crate) fn course_content_path(&self, course: u64) -> Result<String> {
        if let Some(path) = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .course_paths
            .get(&course)
            .cloned()
        {
            return Ok(path);
        }
        let info: serde_json::Value =
            self.json(&format!("/d2l/api/lp/{}/courses/{course}", self.lp))?;
        let path = info["Path"]
            .as_str()
            .context("Missing course content folder")?
            .to_owned();
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .course_paths
            .insert(course, path.clone());
        Ok(path)
    }

    pub(crate) fn quiz_list<T: DeserializeOwned>(&self, id: u64) -> Result<T> {
        if let Some(text) = self.cached_quiz_list(id) {
            return Ok(serde_json::from_str(&text)?);
        }
        let lock = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .quiz_list_locks
            .entry(id)
            .or_default()
            .clone();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(text) = self.cached_quiz_list(id) {
            return Ok(serde_json::from_str(&text)?);
        }
        let text = self.get_text(&format!("/d2l/api/le/{}/{id}/quizzes/", self.le))?;
        let result = serde_json::from_str(&text)?;
        let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        caches
            .quiz_lists
            .retain(|_, (at, _)| at.elapsed() < Duration::from_secs(60));
        caches
            .quiz_lists
            .insert(id, (std::time::Instant::now(), text.into()));
        Ok(result)
    }

    pub(crate) fn get_text(&self, path: &str) -> Result<String> {
        let text = self
            .response(path)?
            .body_mut()
            .read_to_string()
            .context("Could not read response text")?;
        bench::record_bytes_in(text.len() as u64);
        Ok(text)
    }

    pub fn courses(&self) -> Result<Vec<Course>> {
        let mut courses = Vec::new();
        let mut lecturer_courses = std::collections::HashSet::new();
        let mut pinned = HashSet::new();
        let asked = std::time::Instant::now();
        let mut bookmark: Option<String> = None;
        let mut seen_bookmarks = HashSet::new();
        const MAX_COURSE_PAGES: usize = 100;
        loop {
            let mut url = Url::parse(&format!(
                "{BASE}/d2l/api/lp/{}/enrollments/myenrollments/",
                self.lp
            ))?;
            url.query_pairs_mut().append_pair("orgUnitTypeId", "3");
            if let Some(b) = &bookmark {
                url.query_pairs_mut().append_pair("bookmark", b);
            }
            let page: Page = self.json(url.as_str())?;
            for enrollment in page.items {
                if enrollment.access.can_access {
                    if enrollment.access.is_lecturer() {
                        lecturer_courses.insert(enrollment.org_unit.id);
                    }
                    if enrollment.pin_date.is_some() {
                        pinned.insert(enrollment.org_unit.id);
                    }
                    courses.push(enrollment.org_unit);
                }
            }
            if !page.paging_info.has_more_items {
                break;
            }
            let next = page
                .paging_info
                .bookmark
                .context("Missing course-list pagination marker")?;
            ensure!(
                seen_bookmarks.len() < MAX_COURSE_PAGES && seen_bookmarks.insert(next.clone()),
                "Repeated or excessive course-list pagination markers"
            );
            bookmark = Some(next);
        }
        {
            let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
            caches.lecturer_courses = lecturer_courses;
            caches.pinned = Some((asked, pinned));
        }
        courses.sort_by(|a, b| b.year().cmp(&a.year()).then_with(|| a.name.cmp(&b.name)));
        Ok(courses)
    }

    pub(crate) fn pinned_courses(&self) -> Option<(std::time::Instant, HashSet<u64>)> {
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .pinned
            .clone()
    }

    #[cfg(test)]
    pub(crate) fn test_with_teaching_courses(ids: &[u64]) -> Self {
        Self {
            agent: ureq::Agent::new_with_defaults(),
            cookie: String::new(),
            lp: "1.49".into(),
            le: "1.100".into(),
            cache: PathBuf::from("/tmp/rustzone-lecturer-tests"),
            caches: std::sync::Arc::new(std::sync::Mutex::new(ClientCaches {
                lecturer_courses: ids.iter().copied().collect(),
                ..Default::default()
            })),
        }
    }

    pub fn is_lecturer(&self, course_id: u64) -> bool {
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .lecturer_courses
            .contains(&course_id)
    }

    fn metadata<T: Serialize + DeserializeOwned + Clone + Send + 'static>(
        &self,
        name: &str,
        id: u64,
        route: &str,
    ) -> Result<T> {
        let file = self.cache.join("meta").join(format!("{name}-{id}.json"));
        let path = format!("/d2l/api/le/{}/{id}/{route}", self.le);
        let asked = std::time::SystemTime::now();
        let lock = lock_download_target(&file);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        // Another request for the same list finished while this one waited for it.
        if file
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|at| at > asked)
            && let Some(value) = crate::cache::read_json(&file)
        {
            return Ok(value);
        }
        // Raise the number when a saved type gains a field. An unchanged reply would otherwise
        // keep the copy that was saved without it.
        crate::cache::revalidate(&file, &format!("{path}#2"), |tag| {
            let response = self.request(&path, tag)?;
            if response.status().as_u16() == 304 {
                return Ok(None);
            }
            let etag = response
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            Ok(Some((Self::read_json_response(response)?, etag)))
        })
    }

    pub fn toc(&self, id: u64) -> Result<Toc> {
        self.metadata::<Toc>("toc", id, "content/toc")
            .map(|toc| toc.with_course(id))
    }

    pub fn news(&self, course_id: u64) -> Result<Vec<NewsItem>> {
        let mut items: Vec<NewsItem> = self.metadata("news", course_id, "news/")?;
        items.retain(|n| !n.is_hidden);
        items.sort_by(|a, b| b.start_date.cmp(&a.start_date));
        Ok(items)
    }

    // The token belongs to this cookie-bound client. Concurrent operations
    // share a single lookup, without holding the general client cache lock.
    pub(crate) fn csrf_token(&self) -> Result<String> {
        let slot = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .csrf
            .clone();
        let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((token, at)) = slot.as_ref()
            && at.elapsed() < Duration::from_secs(1200)
        {
            return Ok(token.clone());
        }
        #[derive(Deserialize)]
        struct Tokens {
            #[serde(rename = "referrerToken")]
            token: String,
        }
        let Tokens { token } = self.json("/d2l/lp/auth/xsrf-tokens")?;
        ensure!(!token.is_empty(), "Missing LearningZone CSRF token");
        *slot = Some((token.clone(), std::time::Instant::now()));
        Ok(token)
    }

    // Do not replay submissions or other mutations after rejection.
    /// Waits until LearningZone accepts requests again after a rate limit. For changes, which
    /// are sent once and would only be refused. Quizzes do not wait, their time is running.
    pub(crate) fn wait_for_rate_limit(&self) -> Result<()> {
        wait_for_origin(&Url::parse(crate::instance::origin())?, &|| false)
    }

    pub(crate) fn check_session_status(&self, status: u16, token: &str) {
        if matches!(status, 401 | 403 | 302 | 303) {
            let slot = self
                .caches
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .csrf
                .clone();
            let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
            if slot.as_ref().is_some_and(|(t, _)| t == token) {
                *slot = None;
            }
        }
    }

    pub(crate) fn invalidate_quizzes(&self, course: u64) {
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .quiz_lists
            .remove(&course);
    }

    pub(crate) fn invalidate_oauth_token(&self, token: &str) {
        let mut cache = self.caches.lock().unwrap_or_else(|e| e.into_inner());
        if cache.oauth_token.as_ref().is_some_and(|(t, _)| t == token) {
            cache.oauth_token = None;
        }
    }
    pub(crate) fn oauth_token(&self) -> Result<String> {
        let lock = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .token_lock
            .clone();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((tok, fetched_at)) = &self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .oauth_token
            && *fetched_at > std::time::Instant::now()
        {
            return Ok(tok.clone());
        }
        #[derive(Deserialize)]
        struct OAuthToken {
            access_token: String,
            expires_at: Option<serde_json::Value>,
            expires_in: Option<serde_json::Value>,
        }
        let started = std::time::Instant::now();
        let url = Url::parse(&format!("{BASE}/d2l/lp/auth/oauth2/token"))?;
        let mut second_try = false;
        loop {
            let csrf = self.csrf_token()?;
            let (result, retries) = send_retrying(&url, RETRIES, &|| false, || {
                Ok(network::h2_send(
                    network::shared_h2_client()
                        .post(url.as_str())
                        .header("Cookie", &self.cookie)
                        .header(
                            "User-Agent",
                            concat!(
                                "RustZone/",
                                env!("CARGO_PKG_VERSION"),
                                " (student desktop client)"
                            ),
                        )
                        .header("Referer", format!("{BASE}/d2l/home"))
                        .header("Origin", crate::instance::origin())
                        .header("X-Csrf-Token", csrf.as_str())
                        .header("Content-Type", "application/x-www-form-urlencoded")
                        .body("scope=*:*:*"),
                    Some(1024 * 1024),
                ))
            })?;
            let status = result.as_ref().map_or(0, |r| r.status().as_u16());
            bench::record_http_with_proto(
                "oauth",
                "POST",
                status,
                started,
                retries,
                0,
                false,
                status != 0,
                0,
            );
            let mut resp = result
                .map_err(network::Unreachable)
                .context("Failed to request Brightspace OAuth token")?;
            self.check_session_status(status, &csrf);
            if status == 403 && !second_try {
                second_try = true;
                continue;
            }
            ensure!(
                status == 200,
                "Brightspace OAuth token request returned HTTP {status}"
            );
            let token: OAuthToken = resp
                .body_mut()
                .read_json()
                .context("Failed to read Brightspace OAuth token")?;
            let seconds = |v: serde_json::Value| {
                v.as_u64().or_else(|| {
                    v.as_str()?
                        .parse::<u64>()
                        .ok()
                        .or_else(|| parse_iso_unix(v.as_str()?)?.try_into().ok())
                })
            };
            let ttl = token
                .expires_in
                .and_then(seconds)
                .or_else(|| {
                    token
                        .expires_at
                        .and_then(seconds)
                        .map(|n| if n > 100_000_000_000 { n / 1000 } else { n })
                        .map(|n| n.saturating_sub(now_unix_secs() as u64))
                })
                .unwrap_or(510)
                .saturating_sub(30)
                .min(86400);
            self.caches
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .oauth_token = Some((
                token.access_token.clone(),
                std::time::Instant::now() + Duration::from_secs(ttl),
            ));
            return Ok(token.access_token);
        }
    }

    /// Records a view as LearningZone's own viewer does, which also completes topics that
    /// complete when opened. Setting the read flag alone does not count towards progress.
    /// Each call adds a visit, so a topic that was already visited is left alone.
    pub fn mark_file_read(&self, course: u64, topic: u64) -> Result<()> {
        let user = self.whoami_user_id().context("Missing learner ID")?;
        let root = format!("/d2l/api/le/unstable/{course}/content");
        let progress: serde_json::Value =
            self.json(&format!("{root}/userprogress/{topic}?userId={user}"))?;
        if !needs_view(&progress, user, topic)? {
            return Ok(());
        }
        let viewed = self.author_json(
            course,
            "POST",
            &format!("{root}/topics/{topic}/view"),
            serde_json::json!({}),
        )?;
        ensure!(
            viewed["FinishedViewUrl"].is_string(),
            "The view was not confirmed"
        );
        Ok(())
    }

    pub(crate) fn whoami_user_id(&self) -> Option<u64> {
        let lock = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .identity_lock
            .clone();
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(uid) = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .whoami_id
        {
            return Some(uid);
        }
        let who = self
            .json::<serde_json::Value>(&format!("/d2l/api/lp/{}/users/whoami", self.lp))
            .ok()?;
        let uid = who
            .get("Identifier")
            .and_then(|v| v.as_str())
            .and_then(|s| s.parse::<u64>().ok())?;
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .whoami_id = Some(uid);
        Some(uid)
    }

    // Activity endpoints use bearer auth on a different host. Do not forward
    // LearningZone cookies or follow redirects to other origins.
    fn activity_get(
        &self,
        url: &str,
        auth: &str,
        accept: &str,
    ) -> Result<ureq::http::Response<ureq::Body>> {
        let started = std::time::Instant::now();
        let endpoint = bench::classify_path(url, false, false);
        let origin = Url::parse(url)?;
        ensure!(takes_bearer_token(&origin), "Unsupported Brightspace host");
        let mut auth = auth.to_owned();
        for second_try in [false, true] {
            let (result, retries) = send_retrying(&origin, RETRIES, &|| false, || {
                Ok(network::h2_send(
                    network::shared_h2_client()
                        .get(url)
                        .header("Authorization", &auth)
                        .header("Accept", accept)
                        .header(
                            "User-Agent",
                            concat!(
                                "RustZone/",
                                env!("CARGO_PKG_VERSION"),
                                " (student desktop client)"
                            ),
                        ),
                    Some(16 * 1024 * 1024),
                ))
            })?;
            let (status, h2, bytes) = result.as_ref().map_or((0, false, 0), |r| {
                (
                    r.status().as_u16(),
                    r.version() == ureq::http::Version::HTTP_2,
                    r.body().content_length().unwrap_or_default(),
                )
            });
            bench::record_http_with_proto(
                endpoint, "GET", status, started, retries, 0, false, h2, bytes,
            );
            let response = result.map_err(network::Unreachable)?;
            if matches!(status, 401 | 403)
                && let Some(token) = auth.strip_prefix("Bearer ")
            {
                self.invalidate_oauth_token(token);
                if !second_try {
                    auth = format!("Bearer {}", self.oauth_token()?);
                    continue;
                }
            }
            return Ok(response);
        }
        unreachable!()
    }

    /// Fetches Brightspace's Course Activity Feed (`prd.activityfeed.eu-west-1.brightspace.com`),
    /// resolving author display names and extracting downloadable attachments.
    /// `early` receives the posts as soon as they arrive if author names and photos
    /// still have to be looked up.
    pub fn activity_feed(
        &self,
        course_id: u64,
        early: impl FnOnce(Vec<ActivityPost>),
    ) -> Result<Vec<ActivityPost>> {
        let token = self.oauth_token()?;
        let auth = format!("Bearer {token}");
        let url = format!(
            "https://prd.activityfeed.{}.brightspace.com/api/v1/d2l:orgUnit:{course_id}/article",
            crate::instance::region()
        );
        let mut resp =
            self.activity_get(&url, &auth, "application/activity+json, application/json")?;
        ensure!(
            resp.status().as_u16() == 200,
            "Activity feed returned HTTP {}",
            resp.status()
        );
        let val: serde_json::Value = resp.body_mut().read_json()?;
        let Some(items) = val.get("orderedItems").and_then(|v| v.as_array()) else {
            return Ok(Vec::new());
        };

        let unknown = {
            let cache = self.caches.lock().unwrap_or_else(|e| e.into_inner());
            items
                .iter()
                .filter_map(|i| i["actor"].as_str())
                .filter(|url| !url.is_empty() && cache.author_incomplete(url))
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect::<Vec<_>>()
        };
        if !unknown.is_empty() {
            early(self.activity_posts(items));
        }
        // Bound parallelism even when a feed contains many distinct authors.
        {
            let work = Mutex::new(unknown.iter().copied());
            std::thread::scope(|scope| {
                for _ in 0..unknown.len().min(6) {
                    spawn_io(scope, || {
                        loop {
                            let Some(url) = work.lock().unwrap_or_else(|e| e.into_inner()).next()
                            else {
                                break;
                            };
                            if let Some((actor, photo_failed)) = self.resolve_actor(url, &auth) {
                                let mut cache =
                                    self.caches.lock().unwrap_or_else(|e| e.into_inner());
                                cache.actors.insert(url.to_owned(), actor);
                                if photo_failed {
                                    cache.photo_failed.insert(url.to_owned());
                                } else {
                                    cache.photo_failed.remove(url);
                                }
                            }
                        }
                    });
                }
            });
        }
        Ok(self.activity_posts(items))
    }

    fn activity_posts(&self, items: &[serde_json::Value]) -> Vec<ActivityPost> {
        let actors_snapshot: HashMap<String, (String, Option<PathBuf>)> = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .actors
            .clone();
        let mut posts = Vec::new();
        for item in items {
            let id = item
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            let published = item
                .get("published")
                .and_then(|v| v.as_str())
                .map(ToOwned::to_owned);
            let actor_url = item.get("actor").and_then(|v| v.as_str()).unwrap_or("");
            let (author, author_image) = actors_snapshot
                .get(actor_url)
                .cloned()
                .unwrap_or_else(|| ("Course Update".into(), None));

            let obj = item.get("object");
            let html = obj
                .and_then(|o| o.get("content"))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_owned();
            let text = strip_html_plain(&html);

            let mut attachments = Vec::new();
            if let Some(atts) = obj
                .and_then(|o| o.get("attachment"))
                .and_then(|v| v.as_array())
            {
                for att in atts {
                    let name = att
                        .get("name")
                        .and_then(|v| v.as_str())
                        .unwrap_or("Attachment")
                        .to_owned();
                    let links = att.get("url").and_then(|v| v.as_array());
                    let chosen_url = links
                        .and_then(|arr| {
                            arr.iter()
                                .filter_map(|l| l.get("href").and_then(|h| h.as_str()))
                                .find(|h| h.starts_with(&format!("{BASE}/content/")))
                                .or_else(|| {
                                    arr.iter()
                                        .filter_map(|l| l.get("href").and_then(|h| h.as_str()))
                                        .find(|h| h.starts_with("https://"))
                                })
                        })
                        .map(ToOwned::to_owned);
                    if let Some(att_url) = chosen_url {
                        let kind = name
                            .rsplit('.')
                            .next()
                            .filter(|s| s.len() <= 6 && *s != name)
                            .unwrap_or("LINK")
                            .to_uppercase();
                        attachments.push(ActivityAttachment {
                            name,
                            url: att_url,
                            kind,
                        });
                    }
                }
            }

            if !text.is_empty() || !attachments.is_empty() {
                posts.push(ActivityPost {
                    id,
                    author,
                    author_image,
                    published,
                    html,
                    text,
                    attachments,
                });
            }
        }
        posts.sort_by(|a, b| b.published.cmp(&a.published));
        unique_posts(posts)
    }

    /// The author's name and photo, and whether fetching the photo failed.
    fn resolve_actor(
        &self,
        actor_url: &str,
        auth: &str,
    ) -> Option<((String, Option<PathBuf>), bool)> {
        if !takes_bearer_token(&Url::parse(actor_url).ok()?) {
            return None;
        }
        let hash = crate::cache::assignment_file_id(actor_url);
        let user = self.whoami_user_id();
        let file = self.cache.join("meta").join(format!(
            "actor-v3-{}-{:x}.json",
            user.unwrap_or_default(),
            hash
        ));
        let lock = lock_download_target(&file);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if user.is_some()
            && cache_fresh(&file, 86400)
            && let Some((name, image)) = crate::cache::read_json::<(String, Option<PathBuf>)>(&file)
            && image.as_ref().is_none_or(|p| p.is_file())
        {
            return Some(((name, image), false));
        }
        let mut resp = self
            .activity_get(
                actor_url,
                auth,
                "application/vnd.siren+json, application/json",
            )
            .ok()?;
        if resp.status().as_u16() != 200 {
            return None;
        }
        let val: serde_json::Value = resp.body_mut().read_json().ok()?;
        let (name, image_url) = actor_profile(&val);
        let has_photo = image_url.is_some();
        let image = image_url.and_then(|url| self.actor_image(&url, auth).ok());
        let photo_failed = has_photo && image.is_none();
        // Remembering a failure would hide the photo for a day.
        if user.is_some() && !photo_failed {
            let _ = crate::cache::write_json_atomic(&file, &(&name, &image));
        }
        Some(((name, image), photo_failed))
    }

    fn actor_image(&self, source: &str, auth: &str) -> Result<PathBuf> {
        ensure!(
            takes_bearer_token(&Url::parse(source)?),
            "Unsupported profile image host"
        );
        let hash = crate::cache::assignment_file_id(source);
        let directory = self.cache.join("avatars");
        private_dir(&directory)?;
        let target = directory.join(format!("{:x}-trimmed.image", hash));
        let lock = lock_download_target(&target);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if target.is_file() {
            return Ok(target);
        }
        let mut response = self.activity_get(source, auth, "image/*")?;
        ensure!(
            response.status().as_u16() == 200
                && response
                    .headers()
                    .get("content-type")
                    .and_then(|value| value.to_str().ok())
                    .is_some_and(|value| value.starts_with("image/")),
            "Profile image unavailable"
        );
        let temporary = crate::cache::unique_temp_path(&target);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        let write_res = (|| -> Result<()> {
            let file = open_with_mode(&mut opts, 0o600).open(&temporary)?;
            let mut writer = std::io::BufWriter::with_capacity(32 * 1024, file);
            let limit = 2 * 1024 * 1024u64;
            let written = std::io::copy(
                &mut response.body_mut().as_reader().take(limit + 1),
                &mut writer,
            )?;
            ensure!(written <= limit, "Profile image exceeded size limit");
            writer.flush()?;
            drop(writer);
            if let Some(trimmed) = image::ImageReader::open(&temporary)
                .ok()
                .and_then(|reader| decode_image(reader.with_guessed_format().ok()?))
                .and_then(|photo| trim_photo_bars(&photo))
            {
                trimmed.save_with_format(&temporary, image::ImageFormat::Png)?;
            }
            crate::cache::rename_replacing(&temporary, &target)?;
            Ok(())
        })();
        if write_res.is_err() {
            let _ = fs::remove_file(&temporary);
            write_res?;
        }
        crate::cache::touch_download(&self.cache, &target);
        Ok(target)
    }

    pub fn grades(&self, course_id: u64) -> Result<Vec<GradeValue>> {
        self.metadata("grades", course_id, "grades/values/myGradeValues/")
    }

    /// Fetches full Brightspace Dropbox/Assignment details + the student's own submission history.
    pub fn assignment_detail(&self, course_id: u64, folder_id: u64) -> Result<AssignmentDetail> {
        self.assignment_detail_with_progress(course_id, folder_id, |_, _, _| {})
    }

    pub fn assignment_detail_with_progress(
        &self,
        course_id: u64,
        folder_id: u64,
        mut progress: impl FnMut(&str, usize, usize),
    ) -> Result<AssignmentDetail> {
        progress("Loading assignment instructions…", 0, 3);
        let root = format!(
            "/d2l/api/le/{}/{course_id}/dropbox/folders/{folder_id}",
            self.le
        );
        let (folder, (submissions_json, fallback), rubric_defs, history, list) = std::thread::scope(
            |scope| {
                let subs = scope.spawn(|| {
                    let subs = self.json::<Vec<serde_json::Value>>(&format!(
                        "{root}/submissions/mysubmissions/"
                    ));
                    let embedded = subs
                        .as_ref()
                        .ok()
                        .and_then(|s| s.first())
                        .and_then(|s| s.get("Feedback"))
                        .filter(|v| !v.is_null());
                    let fallback = if embedded.is_none() {
                        self.whoami_user_id().and_then(|uid| {
                            self.json::<serde_json::Value>(&format!("{root}/feedback/user/{uid}"))
                                .ok()
                                .map(|fb| (uid, fb))
                        })
                    } else {
                        None
                    };
                    (subs, fallback)
                });
                let rubric_defs = scope.spawn(|| {
                    self.json::<Vec<serde_json::Value>>(&format!(
                        "/d2l/api/le/{}/{course_id}/rubrics/?objectType=Dropbox&objectId={folder_id}",
                        self.le
                    ))
                    .unwrap_or_default()
                });
                let history = scope.spawn(|| {
                    self.get_text(&format!(
                        "/d2l/lms/dropbox/user/folders_history.d2l?db={folder_id}&ou={course_id}"
                    ))
                });
                let list = scope.spawn(|| {
                    let list = self.folder_list(course_id);
                    match list {
                        Ok(html) => {
                            let dom = folder_dom(&html);
                            let status = folder_status(&dom).remove(&folder_id);
                            let page = feedback_link_dom(&dom, course_id, folder_id).map(|path| {
                                let body = self.get_text(&path);
                                (path, body)
                            });
                            Some((status, page))
                        }
                        Err(_) => None,
                    }
                });
                (
                    self.json::<serde_json::Value>(&root),
                    subs.join().unwrap_or_else(|_| {
                        (Err(anyhow::anyhow!("Submissions worker failed")), None)
                    }),
                    rubric_defs.join().unwrap_or_default(),
                    history
                        .join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("History worker failed"))),
                    list.join().unwrap_or(None),
                )
            },
        );
        let rubrics = submissions_json
            .as_ref()
            .ok()
            .and_then(|s| s.first())
            .and_then(|s| s.get("Feedback"))
            .filter(|v| !v.is_null())
            .or_else(|| fallback.as_ref().map(|(_, fb)| fb))
            .map(|fb| self.rubric_reports_with_defs(course_id, &rubric_defs, fb))
            .unwrap_or_default();
        let folder = folder?;
        let name = folder
            .get("Name")
            .and_then(|v| v.as_str())
            .unwrap_or("Assignment")
            .to_owned();
        let due_date = folder
            .get("DueDate")
            .and_then(|v| v.as_str())
            .map(ToOwned::to_owned);
        let instructions_html = folder
            .get("CustomInstructions")
            .and_then(|c| c.get("Html"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
        let instructions_text = folder
            .get("CustomInstructions")
            .and_then(|c| c.get("Text"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_owned();
        let submission_type = match folder.get("SubmissionType").and_then(|v| v.as_u64()) {
            Some(0) => "File submission".into(),
            Some(1) => "Text submission".into(),
            Some(2) => "On paper".into(),
            Some(3) => "Observed in person".into(),
            _ => "File submission".into(),
        };
        let allowed_files = match folder.get("AllowableFileType").and_then(|v| v.as_u64()) {
            Some(1) => "PDF only".into(),
            Some(2) => "Annotatable files".into(),
            Some(3) => "Files that can be previewed".into(),
            Some(4) => "Images and videos".into(),
            Some(5) => folder
                .get("CustomAllowableFileTypes")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Custom file types".into()),
            Some(0) | None => "No restrictions".into(),
            // Such as only what Turnitin reads. LearningZone does not say which types.
            Some(_) => "Limited file types".into(),
        };
        // Older versions of the API leave it out, and then it isn't known.
        let submissions_rule = match folder.get("SubmissionRule").and_then(|v| v.as_u64()) {
            Some(2) => "All submissions are kept",
            Some(3) => "Only the most recent submission is kept",
            Some(4) => ONE_SUBMISSION,
            _ => "",
        }
        .to_owned();
        let end_date = folder["Availability"]["EndDate"]
            .as_str()
            .map(ToOwned::to_owned);

        let score_denominator = folder
            .get("Assessment")
            .and_then(|a| a.get("ScoreDenominator"))
            .and_then(|v| v.as_f64())
            .filter(|&d| d > 0.0);

        let mut submitted = false;
        let mut feedback = AssignmentDetail {
            id: folder_id,
            course_id,
            ..Default::default()
        };
        let mut submissions = Vec::new();
        progress("Loading submission history…", 1, 3);
        feedback.rubrics = rubrics;
        if let Ok(subs_json) = submissions_json
            && let Some(entry) = subs_json.first()
        {
            if let Some(fb) = entry.get("Feedback").filter(|v| !v.is_null()) {
                let entity = &entry["Entity"];

                feedback.read_feedback_object(
                    fb,
                    entity["EntityType"].as_str(),
                    entity["EntityId"].as_u64(),
                    &self.le,
                    score_denominator,
                );
            }
            if let Some(arr) = entry.get("Submissions").and_then(|v| v.as_array()) {
                for s in arr {
                    let id = s.get("Id").and_then(|v| v.as_u64()).unwrap_or(0);
                    let submission_date = s
                        .get("SubmissionDate")
                        .and_then(|v| v.as_str())
                        .map(ToOwned::to_owned);
                    let comment_text = s
                        .get("Comment")
                        .and_then(|c| c.get("Text"))
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .trim()
                        .to_owned();
                    let mut files = Vec::new();
                    if let Some(farr) = s.get("Files").and_then(|v| v.as_array()) {
                        for f in farr {
                            if f.get("IsDeleted").and_then(|v| v.as_bool()) == Some(true) {
                                continue;
                            }
                            files.push(SubmissionFile {
                                file_id: f.get("FileId").and_then(|v| v.as_u64()).unwrap_or(0),
                                file_name: f
                                    .get("FileName")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("file")
                                    .to_owned(),
                                size: f.get("Size").and_then(|v| v.as_u64()).unwrap_or(0),
                                download_url: None,
                                turnitin: None,
                            });
                        }
                    }
                    submissions.push(SubmissionRecord {
                        id,
                        submission_date,
                        comment_text,
                        files,
                    });
                }
            }
            submitted = submission_status(&subs_json).unwrap_or(false);
        }

        // A successful API response can still omit attempts, files or Turnitin metadata.
        progress("Loading submission history from LearningZone…", 2, 3);
        if let Ok(html) = history {
            merge_submission_reports(&mut submissions, &parse_submission_history_html(&html));
        }
        progress("Loading feedback and grades…", 2, 3);
        if let Some((uid, fb)) = fallback {
            feedback.read_feedback_object(
                &fb,
                Some("User"),
                Some(uid),
                &self.le,
                score_denominator,
            );
        }

        let mut feedback_page = None;
        let mut feedback_date = None;
        // Feedback may be the only page that includes a submission table.
        if let Some((status, page)) = list {
            if let Some((sent, score)) = status {
                submitted |= sent;
                feedback.score = feedback.score.or(score);
            }
            if let Some((path, html)) = page {
                if let Ok(page) = html {
                    feedback_date = feedback_timestamp(&page);
                    merge_submission_reports(
                        &mut submissions,
                        &parse_submission_history_html(&page),
                    );
                }
                feedback_page = Some(path);
            }
        }
        submitted |= !submissions.is_empty() || feedback.score.is_some();
        Ok(AssignmentDetail {
            id: folder_id,
            course_id,
            name,
            due_date,
            instructions_html,
            instructions_text,
            submission_type,
            allowed_files,
            submissions_rule,
            end_date,
            submitted,
            score: feedback.score,
            feedback_date,
            feedback_page,
            feedback_text: feedback.feedback_text,
            rubrics: feedback.rubrics,
            feedback_attachments: feedback.feedback_attachments,
            brief_attachments: brief_attachments(&folder, &root),
            submissions,
        })
    }

    /// Submits one or more files (plus an optional comment) to a Brightspace Dropbox folder
    /// using the official `multipart/mixed` LE endpoint.
    pub fn submit_assignment(
        &self,
        course_id: u64,
        folder_id: u64,
        comment: &str,
        files: &[PathBuf],
        on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<Vec<crate::receipts::SentFile>> {
        ensure!(!files.is_empty(), "Select at least one file to submit.");
        let csrf = self.csrf_token()?;
        let boundary = format!(
            "RustZoneSubmitBoundary{:x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(1)
        );
        let mut parts = std::collections::VecDeque::new();
        let mut total_len: u64 = 0;

        // Part 1: RichTextInput JSON comment
        let comment_json = serde_json::json!({
            "Text": comment,
            "Html": serde_json::Value::Null
        })
        .to_string();
        let head =
            format!("--{boundary}\r\nContent-Type: application/json\r\n\r\n{comment_json}\r\n")
                .into_bytes();
        total_len += head.len() as u64;
        parts.push_back(MultipartPart::Bytes(std::io::Cursor::new(head)));

        // Parts 2..N: attached files streamed directly from disk
        for path in files {
            let file_name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("submission.bin")
                .replace(['"', '\\', '\r', '\n'], "_");
            let file = fs::File::open(path)
                .with_context(|| format!("Could not read file {}", path.display()))?;
            let file_len = file
                .metadata()
                .with_context(|| format!("Could not stat file {}", path.display()))?
                .len();
            let header = format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"\"; filename=\"{file_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .into_bytes();
            total_len += header.len() as u64 + file_len + 2;
            parts.push_back(MultipartPart::Bytes(std::io::Cursor::new(header)));
            parts.push_back(MultipartPart::File(
                ExactReader::new(file, file_len),
                crate::receipts::SentFile {
                    name: file_name,
                    size: file_len,
                    sha256: String::new(),
                },
                sha2::Digest::new(),
            ));
            parts.push_back(MultipartPart::Bytes(std::io::Cursor::new(b"\r\n".to_vec())));
        }
        let tail = format!("--{boundary}--\r\n").into_bytes();
        total_len += tail.len() as u64;
        parts.push_back(MultipartPart::Bytes(std::io::Cursor::new(tail)));

        self.wait_for_rate_limit()?;
        let sent = Arc::new(Mutex::new(Vec::new()));
        let body = MultipartReader {
            parts,
            sent: sent.clone(),
        };
        let mut reader = UploadReader::new(body, total_len, on_progress);
        let url = format!(
            "{BASE}/d2l/api/le/{}/{course_id}/dropbox/folders/{folder_id}/submissions/mysubmissions/",
            self.le
        );
        let resp = self
            .agent
            .post(&url)
            .header("Cookie", &self.cookie)
            .header(
                "User-Agent",
                concat!(
                    "RustZone/",
                    env!("CARGO_PKG_VERSION"),
                    " (student desktop client)"
                ),
            )
            .header("Referer", &format!("{BASE}/d2l/home/{course_id}"))
            .header("Origin", crate::instance::origin())
            .header("X-Csrf-Token", csrf.as_str())
            .header(
                "Content-Type",
                &format!("multipart/mixed; boundary={boundary}"),
            )
            .header("Content-Length", &total_len.to_string())
            .config()
            .timeout_global(None)
            .timeout_resolve(Some(std::time::Duration::from_secs(45)))
            .timeout_connect(Some(std::time::Duration::from_secs(45)))
            .timeout_per_write(Some(std::time::Duration::from_secs(45)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(90)))
            .timeout_per_read(Some(std::time::Duration::from_secs(45)))
            .build()
            .send(ureq::SendBody::from_reader(&mut reader))
            .context("Failed to upload assignment submission")?;
        self.check_session_status(resp.status().as_u16(), &csrf);
        let status = resp.status().as_u16();
        drain(resp);
        ensure!(
            (200..=299).contains(&status),
            "LearningZone rejected the submission (HTTP {status})."
        );
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .folders
            .remove(&course_id);
        let sent = std::mem::take(&mut *sent.lock().unwrap_or_else(|e| e.into_inner()));
        Ok(sent)
    }

    fn folder_list(&self, course_id: u64) -> Result<Arc<str>> {
        let slot = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .folders
            .entry(course_id)
            .or_default()
            .clone();
        let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, html)) = &*slot
            && at.elapsed() < Duration::from_secs(60)
        {
            return Ok(html.clone());
        }
        let html: Arc<str> = self
            .get_text(&format!(
                "/d2l/lms/dropbox/user/folders_list.d2l?ou={course_id}"
            ))?
            .into();
        *slot = Some((std::time::Instant::now(), html.clone()));
        Ok(html)
    }

    /// Whether an assignment the status page left out was submitted. `None` means that
    /// LearningZone does not say, which is an answer; only a failed lookup is an error.
    fn assignment_status(&self, course_id: u64, folder_id: u64) -> Result<Option<bool>> {
        // The API answers many of these at once. The history page is slower and gets
        // slower still when several are requested together, so it is only a fallback.
        let api = self.json::<Vec<serde_json::Value>>(&format!(
            "/d2l/api/le/{}/{course_id}/dropbox/folders/{folder_id}/submissions/mysubmissions/",
            self.le
        ));
        match api {
            // An empty list means that nothing was handed in.
            Ok(entries) if entries.is_empty() => return Ok(Some(false)),
            Ok(entries) => {
                if let Some(status) = submission_status(&entries) {
                    return Ok(Some(status));
                }
            }
            Err(e) if e.is::<network::Unreachable>() => return Err(e),
            Err(_) => {}
        }
        let html = self.get_text(&format!(
            "/d2l/lms/dropbox/user/folders_history.d2l?db={folder_id}&ou={course_id}"
        ))?;
        Ok((!parse_submission_history_html(&html).is_empty()).then_some(true))
    }

    pub fn deadlines(&self, course_id: u64) -> Vec<Deadline> {
        self.deadlines_batch(course_id, None).items
    }

    pub(crate) fn deadlines_batch(
        &self,
        course_id: u64,
        batch: Option<&CalendarBatch>,
    ) -> DeadlineUpdate {
        self.progressive_deadlines(course_id, batch, &HashSet::new(), |_| {})
    }

    pub(crate) fn progressive_deadlines(
        &self,
        course_id: u64,
        batch: Option<&CalendarBatch>,
        confirmed: &HashSet<u64>,
        mut early: impl FnMut(DeadlineUpdate),
    ) -> DeadlineUpdate {
        let cached = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .calendar
            .clone();
        let batch = batch.or_else(|| {
            cached
                .as_ref()
                .filter(|(at, b)| {
                    at.elapsed() < Duration::from_secs(60) && b.ids.contains(&course_id)
                })
                .map(|(_, b)| b.as_ref())
        });
        std::thread::scope(|scope| {
            // The slowest request here, so it never waits for the assignment list.
            let client = self.clone();
            let mut statuses = Some(scope.spawn(move || {
                client
                    .folder_list(course_id)
                    .map(|html| parse_folders_list_status_html(&html))
            }));
            let quizzes = scope.spawn(|| self.quiz_list::<QuizPage>(course_id));
            let calendar = scope.spawn(|| self.calendar_events(course_id, batch));
            let checklists = scope.spawn(|| self.checklist_deadlines(course_id));
            let mut items = Vec::new();
            let folders = self.json::<Vec<DropboxFolder>>(&format!(
                "/d2l/api/le/{}/{course_id}/dropbox/folders/",
                self.le
            ));
            let folders_ok = folders.is_ok();
            let on_paper: HashSet<u64> = folders
                .iter()
                .flatten()
                .filter(|f| matches!(f.submission_type, 2 | 3))
                .map(|f| f.id)
                .collect();
            if let Ok(folders) = folders {
                for folder in folders.into_iter().filter(|f| !f.is_hidden) {
                    items.push(Deadline {
                        id: folder.id,
                        course_id,
                        kind: DeadlineKind::Assignment,
                        start_date: folder.availability.and_then(|a| a.start_date),
                        end_date: None,
                        title: folder.name,
                        due_date: folder.due_date,
                        url: format!(
                            "/d2l/lms/dropbox/user/folder_submit_files.d2l?db={}&ou={course_id}",
                            folder.id
                        ),
                        submitted: None,
                        score: None,
                    });
                }
            }
            if items.is_empty() {
                statuses = None;
            }
            let quizzes = quizzes
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Quiz list worker failed")));
            let calendar = calendar.join().unwrap_or(None);
            let mut missing = Vec::new();
            if !folders_ok {
                missing.push(DeadlineKind::Assignment);
            }
            if quizzes.is_err() {
                missing.push(DeadlineKind::Quiz);
            }
            if calendar.is_none() {
                missing.push(DeadlineKind::Event);
            }
            if let Ok(page) = quizzes {
                for quiz in page.objects.into_iter().filter(|q| q.is_active) {
                    items.push(Deadline {
                        id: quiz.quiz_id,
                        course_id,
                        kind: DeadlineKind::Quiz,
                        start_date: quiz.start_date,
                        end_date: quiz.end_date,
                        title: quiz.name,
                        due_date: quiz.due_date,
                        url: format!(
                            "/d2l/lms/quizzing/user/quiz_summary.d2l?qi={}&ou={course_id}",
                            quiz.quiz_id
                        ),
                        submitted: None,
                        score: None,
                    });
                }
            }
            if let Some(calendar) = calendar {
                calendar.merge(course_id, &mut items);
            }
            items.extend(checklists.join().unwrap_or_default());
            let mut update = DeadlineUpdate {
                items,
                missing,
                statuses_ok: statuses.is_none(),
            };
            update.sort();
            if let Some(task) = statuses {
                if !task.is_finished() {
                    early(update.clone());
                }
                if let Ok(Ok(mut map)) = task.join() {
                    for item in &mut update.items {
                        if item.kind == DeadlineKind::Assignment
                            && let Some((sent, score)) = map.remove(&item.id)
                        {
                            item.submitted = Some(sent);
                            item.score = score;
                        }
                    }
                    update.resolve_missing_statuses(confirmed, &mut early, &|id| {
                        if on_paper.contains(&id) {
                            // Handed in outside LearningZone, so an empty list proves nothing.
                            return Ok(None);
                        }
                        self.assignment_status(course_id, id)
                    });
                }
            }
            update
        })
    }

    pub fn image(&self, course: &Course) -> Result<PathBuf> {
        let target = self.cache.join(format!("course-{}.image", course.id));
        let lock = lock_download_target(&target);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if cache_fresh(&target, 86400) {
            return Ok(target);
        }
        let validator_path = target.with_extension("etag");
        let validator = target
            .is_file()
            .then(|| crate::cache::read_json::<(String, String)>(&validator_path))
            .flatten()
            .filter(|(url, _)| *url == course.image_url);
        let mut response = self.request(
            &course.image_url,
            validator.as_ref().map(|(_, tag)| tag.as_str()),
        )?;
        if response.status().as_u16() == 304 {
            if let Ok(file) = fs::OpenOptions::new().write(true).open(&target) {
                let _ = file.set_modified(std::time::SystemTime::now());
                return Ok(target);
            }
            response = self.response(&course.image_url)?;
        }
        let etag = response
            .headers()
            .get("etag")
            .and_then(|h| h.to_str().ok())
            .map(str::to_owned);
        ensure!(
            response
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .is_some_and(|t| t.starts_with("image/")),
            "Course thumbnail unavailable"
        );
        let temp = crate::cache::unique_temp_path(&target);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        let write_res = (|| -> Result<()> {
            let file = open_with_mode(&mut opts, 0o600).open(&temp)?;
            let mut writer = std::io::BufWriter::with_capacity(64 * 1024, file);
            let limit = 10 * 1024 * 1024u64;
            let written = std::io::copy(
                &mut response.body_mut().as_reader().take(limit + 1),
                &mut writer,
            )?;
            ensure!(written <= limit, "Course thumbnail exceeded size limit");
            writer.flush()?;
            drop(writer);
            let _ = fs::remove_file(&validator_path);
            crate::cache::rename_replacing(&temp, &target)?;
            if let Some(tag) = etag {
                let _ = crate::cache::write_json_atomic(&validator_path, &(&course.image_url, tag));
            }
            Ok(())
        })();
        if write_res.is_err() {
            let _ = fs::remove_file(&temp);
            write_res?;
        }
        crate::cache::touch_download(&self.cache, &target);
        Ok(target)
    }

    pub fn download(&self, topic: &Topic) -> Result<PathBuf> {
        self.download_with_progress(topic, |_, _| {})
    }

    pub fn download_with_progress(
        &self,
        topic: &Topic,
        on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<PathBuf> {
        self.download_with_progress_cancel(topic, None, on_progress)
    }

    pub fn download_with_progress_cancel(
        &self,
        topic: &Topic,
        cancel: Option<&std::sync::atomic::AtomicBool>,
        mut on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<PathBuf> {
        ensure!(topic.file(), "This resource should open in your browser.");
        let dir = self.cache.join("resources");
        private_dir(&dir)?;
        let target = crate::cache::resource_target_path(&self.cache, topic)
            .context("Could not determine cache path for resource")?;
        let has_revision = !crate::cache::topic_revision(topic).is_empty();
        if has_revision && target.is_file() {
            if let Ok(meta) = fs::metadata(&target) {
                on_progress(meta.len(), Some(meta.len()));
            }
            return {
                crate::cache::touch_download(&self.cache, &target);
                Ok(target)
            };
        }
        let path_lock = lock_download_target(&target);
        let cancelled = || cancel.is_some_and(|t| t.load(std::sync::atomic::Ordering::Acquire));
        let permit = path_lock.acquire_with_progress(&cancelled, &mut on_progress)?;
        let mut report = |dl: u64, total: Option<u64>| {
            permit.report(dl, total);
            on_progress(dl, total);
        };
        if has_revision && target.is_file() {
            if let Ok(meta) = fs::metadata(&target) {
                report(meta.len(), Some(meta.len()));
            }
            return {
                crate::cache::touch_download(&self.cache, &target);
                Ok(target)
            };
        }
        if !has_revision && !topic.hosted_video() {
            let meta = fs::metadata(&target).and_then(|m| m.modified()).ok();
            let cached = self
                .caches
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .attachments
                .get(&target)
                .filter(|(_, mtime, _)| Some(*mtime) == meta)
                .cloned();
            if cached
                .as_ref()
                .is_none_or(|(at, _, _)| at.elapsed() >= Duration::from_secs(60))
            {
                let sidecar = self.cache.join("validators").join(format!(
                    "{:x}.json",
                    crate::cache::assignment_file_id(&topic.url)
                ));
                let tag = cached.and_then(|(_, _, tag)| tag).or_else(|| {
                    let (mtime, tag): (std::time::SystemTime, String) =
                        crate::cache::read_json(&sidecar)?;
                    (Some(mtime) == meta).then_some(tag)
                });
                let tag = self.transfer_file(
                    &topic.url,
                    &target,
                    0o600,
                    matches!(topic.kind().as_str(), "HTML" | "HTM"),
                    report,
                    cancel,
                    false,
                    tag.as_deref(),
                )?;
                crate::cache::touch_download(&self.cache, &target);
                if let Ok(mtime) = fs::metadata(&target).and_then(|m| m.modified()) {
                    if let Some(tag) = &tag {
                        let _ = crate::cache::write_json_atomic(&sidecar, &(mtime, tag));
                    } else {
                        let _ = fs::remove_file(sidecar);
                    }
                    let mut caches = self.caches.lock().unwrap_or_else(|e| e.into_inner());
                    caches
                        .attachments
                        .retain(|_, (at, _, _)| at.elapsed() < Duration::from_secs(300));
                    caches
                        .attachments
                        .insert(target.clone(), (std::time::Instant::now(), mtime, tag));
                }
            } else if let Ok(m) = fs::metadata(&target) {
                report(m.len(), Some(m.len()));
            }
        } else {
            let source = if topic.hosted_video() {
                self.video_url(topic)?
            } else {
                topic.url.clone()
            };
            self.transfer_file(
                &source,
                &target,
                0o600,
                matches!(topic.kind().as_str(), "HTML" | "HTM"),
                report,
                cancel,
                false,
                None,
            )?;
            crate::cache::touch_download(&self.cache, &target);
        }
        Ok(target)
    }

    /// Downloads a topic atomically to a user-facing destination path (e.g.
    /// `~/Downloads/LearningZone/<Course>/<Module>/<filename>`).
    pub fn download_to(&self, topic: &Topic, target: &Path, mode: u32) -> Result<()> {
        self.download_to_with_progress(topic, target, mode, |_, _| {})
    }

    pub fn download_to_with_progress(
        &self,
        topic: &Topic,
        target: &Path,
        mode: u32,
        on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<()> {
        ensure!(topic.file(), "This resource should open in your browser.");
        let signed;
        let source = if topic.hosted_video() {
            signed = self.video_url(topic)?;
            signed.as_str()
        } else {
            &topic.url
        };
        self.download_url_to_with_progress(
            source,
            target,
            mode,
            matches!(topic.kind().as_str(), "HTML" | "HTM"),
            on_progress,
        )
    }

    pub fn download_feedback(&self, attachment: &FeedbackAttachment) -> Result<PathBuf> {
        self.download_assignment_file(&attachment.name, &attachment.url, false)
    }

    /// Returns the Brightspace LE API download URL for a previously submitted dropbox file.
    pub fn submission_file_url(
        &self,
        course_id: u64,
        folder_id: u64,
        submission_id: u64,
        file_id: u64,
    ) -> String {
        format!(
            "/d2l/api/le/{}/{course_id}/dropbox/folders/{folder_id}/submissions/{submission_id}/files/{file_id}",
            self.le
        )
    }

    /// Downloads a feedback attachment or previous dropbox submission file to either the private
    /// cache (for in-app preview) or the user's Downloads folder (`to_downloads = true`).
    pub fn download_assignment_file(
        &self,
        name: &str,
        url: &str,
        to_downloads: bool,
    ) -> Result<PathBuf> {
        self.download_assignment_file_with_progress(name, url, to_downloads, |_, _| {})
    }

    pub fn download_assignment_file_with_progress(
        &self,
        name: &str,
        url: &str,
        to_downloads: bool,
        mut on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<PathBuf> {
        ensure!(
            is_assignment_file_url(url),
            "Unsupported assignment file URL"
        );
        let clean_name = crate::cache::sanitize_name(name, "attachment", 140);
        if to_downloads {
            let dir = crate::cache::downloads_dir();
            fs::create_dir_all(&dir)?;
            let target = dir.join(&clean_name);
            let lock = lock_download_target(&target);
            let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
            let cached = crate::cache::assignment_file_cache_path(&self.cache, name, url);
            if cached.is_file() {
                let tmp = crate::cache::unique_temp_path(&target);
                let copied = fs::copy(cached, &tmp)
                    .and_then(|n| crate::cache::rename_replacing(&tmp, &target).map(|_| n));
                if let Ok(n) = copied {
                    on_progress(n, Some(n));
                    return Ok(target);
                }
                let _ = fs::remove_file(tmp);
            }
            self.download_url_to_with_progress(url, &target, 0o644, false, on_progress)?;
            Ok(target)
        } else {
            let target = crate::cache::assignment_file_cache_path(&self.cache, name, url);
            private_dir(target.parent().expect("attachment cache has a parent"))?;
            if target.is_file() {
                if let Ok(meta) = fs::metadata(&target) {
                    on_progress(meta.len(), Some(meta.len()));
                }
            } else {
                let path_lock = lock_download_target(&target);
                let permit = path_lock.acquire_with_progress(&|| false, &mut on_progress)?;
                let mut report = |dl: u64, total: Option<u64>| {
                    permit.report(dl, total);
                    on_progress(dl, total);
                };
                if target.is_file() {
                    if let Ok(meta) = fs::metadata(&target) {
                        report(meta.len(), Some(meta.len()));
                    }
                } else {
                    self.download_url_to_with_progress(url, &target, 0o600, false, report)?;
                }
            }
            crate::cache::touch_download(&self.cache, &target);
            Ok(target)
        }
    }

    pub(crate) fn download_url_to_with_progress(
        &self,
        source: &str,
        target: &Path,
        mode: u32,
        allow_html: bool,
        on_progress: impl FnMut(u64, Option<u64>),
    ) -> Result<()> {
        self.transfer_file(
            source,
            target,
            mode,
            allow_html,
            on_progress,
            None,
            false,
            None,
        )
        .map(|_| ())
    }

    pub(crate) fn cancel_prefetch(&self) {
        if let Some(token) = self
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .prefetch
            .take()
        {
            token.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    pub(crate) fn prefetch_topics(&self, topics: Vec<Arc<Topic>>) {
        self.cancel_prefetch();
        if cfg!(target_os = "android") || topics.is_empty() {
            return;
        }
        let token = Arc::new(std::sync::atomic::AtomicBool::new(false));
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .prefetch = Some(token.clone());
        let client = self.clone();
        static POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
        POOL.get_or_init(|| crate::fetch::Pool::new(1))
            .submit(move || {
                for _ in 0..7 {
                    if token.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                if token.load(std::sync::atomic::Ordering::Acquire)
                    || private_dir(&client.cache.join("resources")).is_err()
                {
                    return;
                }
                let mut remaining = 2;
                let mut attempts = 0;
                for topic in topics {
                    if token.load(std::sync::atomic::Ordering::Acquire) || attempts >= 6 {
                        break;
                    }
                    let Some(path) = crate::cache::resource_target_path(&client.cache, &topic)
                    else {
                        continue;
                    };
                    if path.exists() || crate::cache::topic_revision(&topic).is_empty() {
                        continue;
                    }
                    // Isolated temporary file, no foreground lock during network I/O.
                    attempts += 1;
                    if client
                        .transfer_file(
                            &topic.url,
                            &path,
                            0o600,
                            false,
                            |_, _| {},
                            Some(&token),
                            true,
                            None,
                        )
                        .is_ok()
                    {
                        crate::cache::touch_download(&client.cache, &path);
                        remaining -= 1;
                        if remaining == 0 {
                            break;
                        }
                    }
                }
            });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn transfer_file(
        &self,
        source: &str,
        target: &Path,
        mode: u32,
        allow_html: bool,
        mut on_progress: impl FnMut(u64, Option<u64>),
        cancel: Option<&std::sync::atomic::AtomicBool>,
        is_prefetch: bool,
        validator: Option<&str>,
    ) -> Result<Option<String>> {
        if !is_prefetch {
            self.cancel_prefetch();
        }
        let cancelled = || cancel.is_some_and(|t| t.load(std::sync::atomic::Ordering::Acquire));
        let url = Url::parse(crate::instance::origin())?.join(source)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).with_context(|| {
                format!("Could not create download directory {}", parent.display())
            })?;
        }
        // Callers fetching into the cache hold the target lock, so one partial file is enough.
        let keep = (!is_prefetch && !allow_html && target.starts_with(&self.cache))
            .then(|| self.cache.join("partial"));
        let mut partial = ranges::Partial::open(target, mode, keep.as_deref())?;
        let result = self.receive(
            &url,
            target,
            &mut partial,
            allow_html,
            &mut on_progress,
            &cancelled,
            is_prefetch,
            validator,
        );
        match result {
            Ok(None) => {
                partial.abandon();
                Ok(validator.map(str::to_owned))
            }
            Ok(Some(etag)) => {
                // Cancellable previews already hold the target lock. Only background
                // prefetches need to acquire it before publishing their temporary file.
                let lock = is_prefetch.then(|| lock_download_target(target));
                let guard = lock.as_ref().map(|lock| lock.try_lock());
                let refused = if cancelled() {
                    Some("Download cancelled")
                } else if matches!(guard, Some(Err(_))) || (is_prefetch && target.exists()) {
                    Some("Foreground transfer in progress")
                } else {
                    None
                };
                if let Some(reason) = refused {
                    partial.abandon();
                    bail!(reason);
                }
                partial.commit(target)?;
                Ok(etag)
            }
            Err(e) => {
                partial.abandon();
                Err(e)
            }
        }
    }

    /// Fetches into `partial` and returns the new validator, or `None` if the cached
    /// file is still current.
    #[allow(clippy::too_many_arguments, clippy::option_option)]
    fn receive(
        &self,
        url: &Url,
        target: &Path,
        partial: &mut ranges::Partial,
        allow_html: bool,
        on_progress: &mut impl FnMut(u64, Option<u64>),
        cancelled: &dyn Fn() -> bool,
        is_prefetch: bool,
        validator: Option<&str>,
    ) -> Result<Option<Option<String>>> {
        let html = allow_html && !video::video_cdn(url);
        let mut splittable = !html;
        let mut last_error = None;
        // A second pass starts again without ranges, or after a broken stream.
        for attempt in 0..2 {
            let started = std::time::Instant::now();
            let range = splittable.then(|| partial.opening(is_prefetch));
            let resuming = range.as_ref().is_some_and(|(_, tag)| !tag.is_empty());
            let (client, source) = (self.clone(), url.clone());
            let tag = validator.map(str::to_owned);
            // A slow first answer is asked for twice. A new connection needs up to 1.3 s.
            let hedge = (!is_prefetch).then_some(ranges::COLD_ANSWER);
            let (mut response, resolved) = ranges::detached(cancelled, hedge, move |stopped| {
                let conditions = Conditions {
                    validator: tag.as_deref().filter(|_| !resuming),
                    range: range.as_ref().map(|(r, t)| (r.as_str(), t.as_str())),
                    deadline: None,
                };
                if html {
                    client.get(source.as_str(), Via::Html, conditions, stopped)
                } else {
                    client.file_request(
                        source.as_str(),
                        conditions.range,
                        conditions.validator,
                        stopped,
                    )
                }
            })?;
            let latency = started.elapsed();
            let status = response.status().as_u16();
            if status == 304 && target.is_file() {
                if let Ok(meta) = fs::metadata(target) {
                    on_progress(meta.len(), Some(meta.len()));
                }
                return Ok(None);
            }
            if matches!(status, 400 | 416) {
                // The server will not split this file, or the saved part no longer fits it.
                drain(response);
                splittable = false;
                continue;
            }
            ensure!(
                matches!(status, 200 | 206),
                "Expected a complete file response"
            );
            let is_html = response
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .is_some_and(|t| t.contains("text/html"));
            ensure!(
                !is_html || allow_html,
                "LearningZone returned a sign-in page instead of the file. Refresh your session cookie."
            );
            let etag = response
                .headers()
                .get("etag")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let found = splittable.then(|| ranges::source(&response)).flatten();
            // Without a strong validator only a range holding the whole file is usable.
            let complete = response
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok()?.strip_prefix("bytes 0-")?.split_once('/'))
                .and_then(|(end, size)| {
                    let size = size.parse::<u64>().ok()?;
                    (end.parse::<u64>().ok()? + 1 == size).then_some(size)
                });
            if status == 206 && found.is_none() && complete.is_none() {
                drain(response);
                splittable = false;
                continue;
            }
            let total = found.as_ref().map(|s| s.size).or(complete).or_else(|| {
                response
                    .headers()
                    .get("content-length")
                    .and_then(|h| h.to_str().ok())
                    .and_then(|s| s.trim().parse::<u64>().ok())
                    .filter(|&n| n > 0)
            });
            if is_prefetch && total.is_none_or(|size| size > ranges::PREFETCH_LIMIT) {
                bail!("Skipping unbounded prefetch");
            }
            ensure!(
                total.unwrap_or_default() <= transfer::LIMIT,
                "This file exceeds the 512 MB download limit. Open it in LearningZone instead."
            );
            if transfer::diagnostics() {
                eprintln!(
                    "Download headers in {latency:?}, redirected={}",
                    resolved != *url
                );
            }
            if !resuming || status == 200 {
                on_progress(0, total);
            }
            let saved = if let Some(found) = found {
                let client = self.clone();
                ranges::save(
                    &found,
                    response,
                    latency,
                    partial,
                    !is_prefetch,
                    cancelled,
                    &mut *on_progress,
                    Arc::new(move |bytes: &str, tag: &str, stopped: &dyn Fn() -> bool| {
                        client
                            .file_request(resolved.as_str(), Some((bytes, tag)), None, stopped)
                            .map(|(part, _)| part)
                    }),
                )
            } else {
                partial.reset()?;
                transfer::save_whole(
                    std::mem::replace(
                        &mut response,
                        ureq::http::Response::new(ureq::Body::builder().data(Vec::new())),
                    ),
                    total,
                    &mut partial.file,
                    &mut *on_progress,
                    cancelled,
                )
            };
            match saved {
                Ok(()) => return Ok(Some(etag)),
                Err(e) => {
                    let split = e.is::<ranges::Unsplittable>();
                    let lost = e.is::<std::io::Error>();
                    if cancelled() || is_prefetch || attempt > 0 || !(split || lost) {
                        return Err(e);
                    }
                    if transfer::diagnostics() {
                        eprintln!("Download restarted: {e:#}");
                    }
                    // Finished pieces stay on disk until a whole copy actually starts.
                    splittable &= !split;
                    last_error = Some(e);
                }
            }
        }
        Err(last_error.unwrap_or_else(|| anyhow::anyhow!("Could not download this file")))
    }

    pub(crate) fn page_image_path(&self, url: &str) -> PathBuf {
        let hash = crate::cache::assignment_file_id(url);
        self.cache
            .join("page-images")
            .join(format!("page-image-{hash:x}.image"))
    }

    pub fn page_image(&self, url: &str) -> Result<PathBuf> {
        let target = self.page_image_path(url);
        private_dir(&self.cache.join("page-images"))?;
        let lock = lock_download_target(&target);
        let _guard = lock.lock().unwrap_or_else(|e| e.into_inner());
        if target.is_file() {
            return Ok(target);
        }
        let mut response = self.response(url)?;
        ensure!(
            response
                .headers()
                .get("content-type")
                .and_then(|h| h.to_str().ok())
                .is_some_and(|t| t.starts_with("image/")),
            "Image unavailable"
        );
        let temp = crate::cache::unique_temp_path(&target);
        let mut opts = fs::OpenOptions::new();
        opts.write(true).create(true).truncate(true);
        let write_res = (|| -> Result<()> {
            let file = open_with_mode(&mut opts, 0o600).open(&temp)?;
            let mut writer = std::io::BufWriter::with_capacity(64 * 1024, file);
            let limit = 20 * 1024 * 1024u64;
            let written = std::io::copy(
                &mut response.body_mut().as_reader().take(limit + 1),
                &mut writer,
            )?;
            ensure!(written <= limit, "Image exceeded size limit");
            writer.flush()?;
            drop(writer);
            crate::cache::rename_replacing(&temp, &target)?;
            Ok(())
        })();
        if write_res.is_err() {
            let _ = fs::remove_file(&temp);
            write_res?;
        }
        crate::cache::touch_download(&self.cache, &target);
        Ok(target)
    }
}

pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((hi << 4) | lo) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_human_size(text: &str) -> u64 {
    // Matches Brightspace size suffixes like "(23.27 KB)", "(1.58 MB)", "(512 Bytes)", "(1.2 GB)".
    let Some(open) = text.rfind('(') else {
        return 0;
    };
    let Some(close) = text[open..].find(')') else {
        return 0;
    };
    let inner = text[open + 1..open + close].trim();
    let mut parts = inner.split_whitespace();
    let Some(num_str) = parts.next() else {
        return 0;
    };
    let Ok(num) = num_str.replace(',', "").parse::<f64>() else {
        return 0;
    };
    let unit = parts.next().unwrap_or("").to_ascii_uppercase();
    let mult = match unit.as_str() {
        "B" | "BYTE" | "BYTES" => 1.0,
        "KB" => 1024.0,
        "MB" => 1024.0 * 1024.0,
        "GB" => 1024.0 * 1024.0 * 1024.0,
        _ => return 0,
    };
    (num * mult).round().max(0.0) as u64
}

pub(crate) fn is_assignment_file_url(url: &str) -> bool {
    (url.starts_with("/d2l/api/le/")
        && ["/feedback/", "/submissions/", "/attachments/"]
            .iter()
            .any(|part| url.contains(part)))
        || url.starts_with("/d2l/common/viewFile.d2lfile/")
}

/// The files and links in an assignment folder. `root` is the folder's API path.
fn brief_attachments(folder: &serde_json::Value, root: &str) -> Vec<FeedbackAttachment> {
    let rows = |key: &str| folder[key].as_array().into_iter().flatten();
    let files = rows("Attachments").filter_map(|file| {
        Some(FeedbackAttachment {
            name: file["FileName"].as_str().unwrap_or("Attachment").to_owned(),
            url: format!("{root}/attachments/{}", file["FileId"].as_u64()?),
        })
    });
    let links = rows("LinkAttachments").filter_map(|link| {
        let url = link["Href"].as_str().filter(|url| !url.is_empty())?;
        Some(FeedbackAttachment {
            name: link["LinkName"].as_str().unwrap_or(url).to_owned(),
            url: url.to_owned(),
        })
    });
    files.chain(links).collect()
}

#[test]
fn brief_attachments_become_downloads_and_links() {
    let folder = serde_json::json!({
        "Attachments": [{"FileId": 5, "FileName": "Brief.docx", "Size": 9}],
        "LinkAttachments": [{"LinkId": 1, "LinkName": "Guide", "Href": "https://example.com/a"}]
    });
    let found = brief_attachments(&folder, "/d2l/api/le/1.101/7/dropbox/folders/8");
    assert_eq!(
        found[0].url,
        "/d2l/api/le/1.101/7/dropbox/folders/8/attachments/5"
    );
    assert!(is_assignment_file_url(&found[0].url));
    assert_eq!(found[1].name, "Guide");
    assert!(!is_assignment_file_url(&found[1].url));
    assert!(brief_attachments(&serde_json::json!({"Attachments": null}), "").is_empty());
}

fn merge_submission_reports(submissions: &mut Vec<SubmissionRecord>, history: &[SubmissionRecord]) {
    for record in history {
        let Some(sub) = submissions.iter_mut().find(|s| s.id == record.id) else {
            submissions.push(record.clone());
            continue;
        };
        if sub.submission_date.is_none() {
            sub.submission_date.clone_from(&record.submission_date);
        }
        if sub.files.is_empty() {
            sub.files.clone_from(&record.files);
            continue;
        }
        for found in &record.files {
            let mut matches = sub
                .files
                .iter_mut()
                .filter(|f| f.file_name == found.file_name);
            let Some(file) = matches.next() else {
                sub.files.push(found.clone());
                continue;
            };
            if matches.next().is_some()
                || record
                    .files
                    .iter()
                    .filter(|f| f.file_name == found.file_name)
                    .count()
                    > 1
            {
                continue;
            }
            if file.size == 0 {
                file.size = found.size;
            }
            // The student-facing history can provide a direct file link even
            // when the API also reports an ID. Keep the ID for other actions.
            if file.download_url.is_none()
                && found
                    .download_url
                    .as_deref()
                    .is_some_and(is_assignment_file_url)
            {
                file.download_url.clone_from(&found.download_url);
            }
            if let Some(info) = &found.turnitin {
                let old = file.turnitin.get_or_insert_default();
                old.similarity = info.similarity.or(old.similarity);
                old.pending = old.similarity.is_none() && (old.pending || info.pending);
                if info.grading_url.is_some() {
                    old.grading_url.clone_from(&info.grading_url);
                }
                if info.report_url.is_some() {
                    old.report_url.clone_from(&info.report_url);
                }
            }
        }
    }
}

fn submission_status(entries: &[serde_json::Value]) -> Option<bool> {
    let mut status = None;
    for entry in entries {
        if entry["Submissions"]
            .as_array()
            .is_some_and(|v| !v.is_empty())
            || entry["Status"].as_u64().is_some_and(|v| v > 0)
            || matches!(
                entry["Status"].as_str(),
                Some("Submitted" | "Published" | "1" | "2" | "3")
            )
        {
            return Some(true);
        }
        if entry["Status"].as_u64() == Some(0) || entry["Status"].as_str() == Some("0") {
            status = Some(false);
        }
    }
    status
}

fn folder_dom(html: &str) -> crate::html::Dom {
    crate::html::parse_document(html)
}

fn feedback_link(html: &str, course: u64, folder: u64) -> Option<String> {
    feedback_link_dom(&folder_dom(html), course, folder)
}

fn feedback_link_dom(dom: &crate::html::Dom, course: u64, folder: u64) -> Option<String> {
    use crate::html::NodeData;
    let base = Url::parse(crate::instance::origin()).ok()?;
    let mut nodes = vec![dom.document.clone()];
    while let Some(node) = nodes.pop() {
        nodes.extend(node.children.iter().cloned());
        if let NodeData::Element { name, attrs } = &node.data
            && name == "a"
            && let Some((_, href)) = attrs.iter().find(|(k, _)| k == "href")
            && let Ok(link) = base.join(href)
            && link.origin() == base.origin()
            && link.path().starts_with("/d2l/lms/dropbox/user/")
            && link.path().contains("feedback")
            && link
                .query_pairs()
                .any(|(k, v)| k == "db" && v == folder.to_string())
            && link
                .query_pairs()
                .any(|(k, v)| k == "ou" && v == course.to_string())
        {
            return Some(link[url::Position::BeforePath..url::Position::AfterQuery].to_string());
        }
    }
    None
}

fn feedback_timestamp(html: &str) -> Option<String> {
    let text = strip_html_plain(html);
    let (_, after) = text.split_once("Feedback Date")?;
    // Inline labels can run directly into the time, e.g. "AMAttached Files".
    let value = after.trim_start_matches(|c: char| c.is_whitespace() || c == ':');
    let (prefix, rest) = value.split_once(':')?;
    let minutes = rest.get(..2)?;
    if prefix.len() > 40
        || !prefix.ends_with(|c: char| c.is_ascii_digit())
        || !minutes.as_bytes().iter().all(u8::is_ascii_digit)
        || minutes.parse::<u8>().ok()? >= 60
    {
        return None;
    }
    let suffix = rest[2..].trim_start().get(..2).unwrap_or_default();
    let period = if suffix.eq_ignore_ascii_case("am") || suffix.eq_ignore_ascii_case("pm") {
        format!(" {suffix}")
    } else {
        String::new()
    };
    Some(format!("{prefix}:{minutes}{period}"))
}

/// Parses Brightspace's student submission history HTML page (`/d2l/lms/dropbox/user/folders_history.d2l`)
/// into `SubmissionRecord`s when `GET .../submissions/mysubmissions/` returns HTTP 403.
pub(crate) fn parse_submission_history_html(html: &str) -> Vec<SubmissionRecord> {
    use crate::html::{Handle, NodeData, parse_document};

    fn elem_name(node: &Handle) -> Option<&str> {
        match &node.data {
            NodeData::Element { name, .. } => Some(name.as_str()),
            _ => None,
        }
    }

    fn attr(node: &Handle, key: &str) -> Option<String> {
        let NodeData::Element { attrs, .. } = &node.data else {
            return None;
        };
        attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.clone())
    }

    fn collect_text(node: &Handle, out: &mut String) {
        match &node.data {
            NodeData::Text(contents) => {
                out.push_str(contents);
                out.push(' ');
            }
            NodeData::Element { .. } | NodeData::Document => {
                for child in &node.children {
                    collect_text(child, out);
                }
            }
        }
    }

    fn clean_text(node: &Handle) -> String {
        let mut raw = String::new();
        collect_text(node, &mut raw);
        raw.replace('\u{00a0}', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn find_tables(node: &Handle, out: &mut Vec<Handle>) {
        if elem_name(node) == Some("table") {
            out.push(node.clone());
        }
        for child in &node.children {
            find_tables(child, out);
        }
    }

    fn collect_rows(node: &Handle, out: &mut Vec<Handle>) {
        for child in &node.children {
            match elem_name(child) {
                Some("tr") => out.push(child.clone()),
                Some("thead" | "tbody" | "tfoot") => collect_rows(child, out),
                _ => {}
            }
        }
    }

    fn find_links(node: &Handle, out: &mut Vec<(String, String)>) {
        if elem_name(node) == Some("a")
            && let Some(href) = attr(node, "href")
        {
            out.push((href, clean_text(node)));
        }
        for child in &node.children {
            find_links(child, out);
        }
    }

    let dom = parse_document(html);
    let mut tables = Vec::new();
    find_tables(&dom.document, &mut tables);

    // An outer layout table can contain the same text as the actual history table.
    let mut rows = Vec::new();
    for table in tables {
        let mut candidates = Vec::new();
        collect_rows(&table, &mut candidates);
        let header = candidates.iter().any(|tr| {
            tr.children.iter().any(|cell| {
                matches!(elem_name(cell), Some("th" | "td"))
                    && clean_text(cell).to_ascii_lowercase().trim_end_matches(':')
                        == "submission id"
            })
        });
        if header
            || attr(&table, "summary")
                .is_some_and(|s| s.to_ascii_lowercase().contains("submission"))
        {
            rows.extend(candidates);
        }
    }

    fn safe_link(cell: &Handle) -> Option<String> {
        let mut links = Vec::new();
        find_links(cell, &mut links);
        links.into_iter().find_map(|(href, _)| {
            let base = Url::parse(crate::instance::origin()).ok()?;
            let url = base.join(&href).ok()?;
            let host = url.domain()?;
            (url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && ((url.origin() == base.origin()
                    && url.path().starts_with("/d2l/")
                    && !href.starts_with('#'))
                    || host == "turnitin.com"
                    || host.ends_with(".turnitin.com")
                    || host == "turnitinuk.com"
                    || host.ends_with(".turnitinuk.com")))
            .then(|| url.into())
        })
    }
    fn percent(value: &str) -> Option<u8> {
        let before = value.split_once('%')?.0.trim_end();
        let n = before
            .rsplit(|c: char| !c.is_ascii_digit())
            .next()?
            .parse::<u8>()
            .ok()?;
        (n <= 100).then_some(n)
    }
    let mut submissions: Vec<SubmissionRecord> = Vec::new();
    let mut headings = Vec::<String>::new();
    for tr in rows {
        let cells: Vec<Handle> = tr
            .children
            .iter()
            .filter(|c| matches!(elem_name(c), Some("td" | "th")))
            .cloned()
            .collect();
        if cells.len() < 2 {
            continue;
        }
        let labels: Vec<_> = cells
            .iter()
            .map(|c| clean_text(c).to_ascii_lowercase())
            .collect();
        if labels
            .iter()
            .any(|v| v.trim_end_matches(':') == "submission id")
            || cells.iter().all(|c| elem_name(c) == Some("th"))
        {
            headings = labels;
            continue;
        }
        let index = |needle: &str| headings.iter().position(|v| v.contains(needle));
        let offset = usize::from(
            cells.len() + 1 == headings.len()
                && index("submission id") == Some(0)
                && !submissions.is_empty()
                && labels[0].parse::<u64>().is_err(),
        );
        let cell = |i: usize| cells.get(i.checked_sub(offset)?);
        let id_str = cell(index("submission id").unwrap_or(0))
            .map(clean_text)
            .unwrap_or_default();
        let Some(file_cell) = cell(index("submission(s)").unwrap_or(1)) else {
            continue;
        };
        let date_str = index("date submitted")
            .or_else(|| index("submission date"))
            .or_else(|| index("submitted on"))
            .and_then(cell)
            .or_else(|| cells.last())
            .map(clean_text)
            .filter(|v| !v.contains('%') && v.chars().any(|c| c.is_ascii_digit()))
            .unwrap_or_default();
        let similarity = index("similarity")
            .or_else(|| index("originality"))
            .or_else(|| index("turnitin"))
            .and_then(cell)
            .or_else(|| {
                cells
                    .iter()
                    .skip(2 - offset)
                    .find(|c| percent(&clean_text(c)).is_some())
            });
        let inline = index("inline feedback")
            .or_else(|| index("online grading"))
            .and_then(cell);
        let cell_text = clean_text(file_cell);
        let size = parse_human_size(&cell_text);

        let mut links = Vec::new();
        find_links(file_cell, &mut links);
        let mut files = Vec::new();
        for (href, label) in links {
            let href = href
                .strip_prefix(crate::instance::origin())
                .unwrap_or(&href)
                .to_owned();
            if !href.starts_with("/d2l/") {
                continue;
            }
            let path_part = href.split('?').next().unwrap_or(&href);
            let decoded_name = path_part
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .map(percent_decode)
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| {
                    if label.is_empty() {
                        "Submitted file".into()
                    } else {
                        label
                    }
                });
            files.push(SubmissionFile {
                file_id: 0,
                file_name: decoded_name,
                size,
                download_url: Some(href),
                turnitin: None,
            });
        }
        if let [file] = files.as_mut_slice()
            && (similarity.is_some() || inline.is_some())
        {
            let status = similarity.map(clean_text).unwrap_or_default();
            let similarity_score = percent(&status);
            file.turnitin = Some(Turnitin {
                similarity: similarity_score,
                report_url: similarity.and_then(safe_link),
                grading_url: inline.and_then(safe_link),
                pending: similarity_score.is_none()
                    && status.to_ascii_lowercase().contains("pending"),
            });
        }
        let number = id_str
            .trim_start_matches("Submission ID")
            .trim_start_matches([' ', ':', '#']);
        if let Ok(sub_id) = number.parse::<u64>() {
            submissions.push(SubmissionRecord {
                id: sub_id,
                submission_date: (!date_str.is_empty()).then_some(date_str),
                comment_text: String::new(),
                files,
            });
        } else if !files.is_empty()
            && let Some(last) = submissions.last_mut()
        {
            last.files.extend(files);
        }
    }

    submissions
}

/// Parses Brightspace's student assignment list HTML (`/d2l/lms/dropbox/user/folders_list.d2l`)
/// to extract each folder's real submission status (`submitted`) and graded score (`45/50 (90%)`).
pub(crate) fn parse_folders_list_status_html(
    html: &str,
) -> std::collections::HashMap<u64, (bool, Option<String>)> {
    folder_status(&folder_dom(html))
}

fn folder_status(dom: &crate::html::Dom) -> HashMap<u64, (bool, Option<String>)> {
    use crate::html::{Handle, NodeData};

    fn elem_name(node: &Handle) -> Option<&str> {
        match &node.data {
            NodeData::Element { name, .. } => Some(name.as_str()),
            _ => None,
        }
    }

    fn attr(node: &Handle, key: &str) -> Option<String> {
        let NodeData::Element { attrs, .. } = &node.data else {
            return None;
        };
        attrs
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v.clone())
    }

    fn collect_text(node: &Handle, out: &mut String) {
        match &node.data {
            NodeData::Text(contents) => out.push_str(contents),
            NodeData::Element { .. } | NodeData::Document => {
                for child in &node.children {
                    collect_text(child, out);
                }
            }
        }
    }

    fn clean_text(node: &Handle) -> String {
        let mut raw = String::new();
        collect_text(node, &mut raw);
        raw.replace('\u{00a0}', " ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn find_db_id(node: &Handle) -> Option<u64> {
        if elem_name(node) == Some("a")
            && let Some(href) = attr(node, "href")
            && let Some(rest) = href.split("db=").nth(1)
        {
            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(id) = digits.parse::<u64>() {
                return Some(id);
            }
        }
        for child in &node.children {
            if let Some(id) = find_db_id(child) {
                return Some(id);
            }
        }
        None
    }

    fn collect_trs(node: &Handle, out: &mut Vec<Handle>) {
        if elem_name(node) == Some("tr") {
            out.push(node.clone());
        }
        for child in &node.children {
            collect_trs(child, out);
        }
    }

    let mut trs = Vec::new();
    collect_trs(&dom.document, &mut trs);

    let mut map = std::collections::HashMap::new();
    for tr in trs {
        let cells: Vec<Handle> = tr
            .children
            .iter()
            .filter(|c| matches!(elem_name(c), Some("td" | "th")))
            .cloned()
            .collect();
        if cells.len() < 3 {
            continue;
        }
        let Some(folder_id) = find_db_id(&tr) else {
            continue;
        };
        let sub_text = clean_text(&cells[1]);
        let sub_lower = sub_text.to_ascii_lowercase();
        let submitted =
            if sub_lower.contains("not submitted") || sub_lower.starts_with("0 submissions") {
                false
            } else if sub_lower.contains("submission") || sub_lower.contains("submitted") {
                true
            } else {
                continue;
            };

        let raw_score = clean_text(&cells[2]);
        let score = if !raw_score.is_empty()
            && !raw_score.starts_with('-')
            && raw_score.chars().any(|c| c.is_ascii_digit())
        {
            let compact = raw_score.replace(" / ", "/").replace(" %", "%");
            let formatted = if let Some((pts, pct)) = compact.split_once(" - ") {
                format!("{} ({})", pts.trim(), pct.trim())
            } else {
                compact
            };
            Some(formatted)
        } else {
            None
        };
        map.insert(folder_id, (submitted, score));
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_view_is_sent_once_and_checks_the_learner_and_topic() {
        // Older versions set IsRead without recording a visit. Those still need a view.
        let mut progress = serde_json::json!({
            "UserId": 12, "ObjectId": 34, "IsRead": true, "Visited": false,
            "Completed": false, "NumVisits": 0
        });
        assert!(needs_view(&progress, 99, 34).is_err());
        assert!(needs_view(&progress, 12, 99).is_err());
        assert!(needs_view(&progress, 12, 34).unwrap());
        progress["Visited"] = true.into();
        assert!(!needs_view(&progress, 12, 34).unwrap());
        progress["Visited"] = serde_json::Value::Null;
        assert!(needs_view(&progress, 12, 34).is_err());
    }

    #[test]
    fn progress_counts_local_and_remote_reads_once_across_modules() {
        let toc: Toc = serde_json::from_value(serde_json::json!({
            "Modules": [{"ModuleId": 1, "Title": "Week", "Topics": [
                {"TopicId": 1, "Title": "A", "Unread": false},
                {"TopicId": 2, "Title": "B", "Unread": true}
            ], "Modules": [{"ModuleId": 2, "Title": "More", "Topics": [
                {"TopicId": 3, "Title": "C"}
            ]}]}]
        }))
        .unwrap();
        assert_eq!(toc.completion(&Default::default()), (1, 3));
        assert_eq!(toc.completion(&[1, 2, 3, 4].into()), (3, 3));
    }

    #[test]
    fn lecturer_detection_reads_enrollment_access_metadata() {
        for access in [
            serde_json::json!({"CanAccess": true, "ClasslistRoleName": "Lecturer"}),
            serde_json::json!({"CanAccess": true, "ClasslistRoleName": "Staff", "LISRoles": ["urn:lti:role:ims/lis/Instructor"]}),
        ] {
            assert!(
                serde_json::from_value::<Access>(access)
                    .unwrap()
                    .is_lecturer()
            );
        }
        for access in [
            serde_json::json!({"CanAccess": true}),
            serde_json::json!({"CanAccess": true, "ClasslistRoleName": null, "LISRoles": null}),
            serde_json::json!({"CanAccess": true, "ClasslistRoleName": "Student", "LISRoles": ["Learner"]}),
        ] {
            assert!(
                !serde_json::from_value::<Access>(access)
                    .unwrap()
                    .is_lecturer()
            );
        }
    }

    #[test]
    fn author_profile_prefers_full_image_with_thumbnail_fallback() {
        let actor = serde_json::json!({"entities": [
            {"rel": ["https://api.brightspace.com/rels/display-name"], "properties": {"name": " Paul Morrison "}},
            {"rel": ["https://api.brightspace.com/rels/user-profile"], "entities": [
                {"rel": ["https://api.brightspace.com/rels/profile-image"], "links": [
                    {"rel": ["alternate"], "href": "https://test.brightspace.com/full.png"},
                    {"rel": ["preview", "https://api.brightspace.com/rels/thumbnail#regular"], "href": "https://test.brightspace.com/photo.png?size=42"}
                ]}
            ]}
        ]});
        let (name, photo) = actor_profile(&actor);
        assert_eq!(name, "Paul Morrison");
        assert_eq!(
            photo.as_deref(),
            Some("https://test.brightspace.com/full.png")
        );

        let thumb_only = serde_json::json!({"entities": [
            {"rel": ["https://api.brightspace.com/rels/display-name"], "properties": {"name": "Jane"}},
            {"rel": ["https://api.brightspace.com/rels/user-profile"], "entities": [
                {"rel": ["https://api.brightspace.com/rels/profile-image"], "links": [
                    {"rel": ["preview", "https://api.brightspace.com/rels/thumbnail#regular"], "href": "https://test.brightspace.com/photo.png?size=42"}
                ]}
            ]}
        ]});
        assert_eq!(
            actor_profile(&thumb_only).1.as_deref(),
            Some("https://test.brightspace.com/photo.png?size=42")
        );
        assert_eq!(
            actor_profile(&serde_json::json!({})),
            ("Course Update".into(), None)
        );
    }

    #[test]
    fn padded_profile_photos_lose_their_bars() {
        use image::{DynamicImage, Rgba, RgbaImage};
        let photo = |x: std::ops::Range<u32>, y: std::ops::Range<u32>| {
            DynamicImage::ImageRgba8(RgbaImage::from_fn(300, 300, |px, py| {
                if x.contains(&px) && y.contains(&py) {
                    Rgba([40, 60, 90, 255])
                } else {
                    Rgba([255, 255, 255, 255])
                }
            }))
        };
        let size = |img: Option<DynamicImage>| img.map(|i| (i.width(), i.height()));
        assert_eq!(
            size(trim_photo_bars(&photo(0..300, 32..273))),
            Some((300, 239))
        );
        assert_eq!(
            size(trim_photo_bars(&photo(40..260, 0..300))),
            Some((218, 300))
        );
        // Full photos, portraits on white, centered logos and blank images stay whole.
        for (x, y) in [
            (0..300, 0..300),
            (0..300, 40..300),
            (60..240, 60..240),
            (0..0, 0..0),
        ] {
            assert_eq!(size(trim_photo_bars(&photo(x, y))), None);
        }
    }

    #[test]
    fn authors_with_a_missing_or_failed_photo_are_fetched_again() {
        let photo = std::env::temp_dir().join(format!("rustzone-author-{}", std::process::id()));
        fs::write(&photo, "x").unwrap();
        let mut cache = ClientCaches::default();
        assert!(cache.author_incomplete("a"));
        cache
            .actors
            .insert("a".into(), ("A".into(), Some(photo.clone())));
        cache.actors.insert("none".into(), ("B".into(), None));
        assert!(!cache.author_incomplete("a") && !cache.author_incomplete("none"));
        fs::remove_file(&photo).unwrap();
        assert!(cache.author_incomplete("a"));
        cache.photo_failed.insert("none".into());
        assert!(cache.author_incomplete("none"));
    }

    #[test]
    fn activity_cache_without_profile_photos_still_loads() {
        let post: ActivityPost = serde_json::from_value(serde_json::json!({
            "id": "post-1", "author": "Paul Morrison", "published": null,
            "html": "<p>Hello</p>", "text": "Hello", "attachments": []
        }))
        .unwrap();
        assert!(post.author_image.is_none());
        assert_eq!(post.text, "Hello");
    }

    #[test]
    fn feedback_without_score_keeps_files_and_html_comments() {
        let entry = serde_json::json!({
            "Entity": {"EntityId": 42, "EntityType": "User"},
            "Feedback": {
                "Score": null,
                "Feedback": {"Text": "", "Html": "<p>Please see attached</p>"},
                "Files": [
                    {"FileId": 7, "FileName": "comments.pdf", "Size": 2048},
                    {"FileId": 8, "FileName": "removed.pdf", "IsDeleted": true}
                ],
                "Links": [{"LinkName": "Recording", "Href": "https://example.com/feedback"}]
            }
        });
        let mut detail = AssignmentDetail {
            id: 11,
            course_id: 22,
            ..Default::default()
        };
        detail.read_feedback(&entry, "1.82");
        assert_eq!(detail.score, None);
        assert_eq!(detail.feedback_text.as_deref(), Some("Please see attached"));
        assert_eq!(detail.feedback_attachments.len(), 2);
        assert_eq!(detail.feedback_attachments[0].name, "comments.pdf");
        assert_eq!(
            detail.feedback_attachments[0].url,
            "/d2l/api/le/1.82/22/dropbox/folders/11/feedback/user/42/attachments/7"
        );
        assert_eq!(
            detail.feedback_attachments[1].url,
            "https://example.com/feedback"
        );
    }

    #[test]
    fn group_feedback_and_attachment_only_feedback_are_preserved() {
        let entry = serde_json::json!({
            "Entity": {"EntityId": 88, "EntityType": "Group"},
            "Feedback": {"Files": [{"FileId": 9, "FileName": "review.docx"}]}
        });
        let mut detail = AssignmentDetail::default();
        detail.read_feedback(&entry, "1.82");
        assert!(detail.feedback_text.is_none());
        assert_eq!(detail.feedback_attachments.len(), 1);
        assert!(
            detail.feedback_attachments[0]
                .url
                .contains("/feedback/group/88/attachments/9")
        );
        detail.read_feedback(&serde_json::json!({"Feedback": null}), "1.82");
        assert_eq!(detail.feedback_attachments.len(), 1);
    }

    #[test]
    fn current_course_content_schema() {
        let toc: Toc = serde_json::from_str(r#"{"Modules":[{"ModuleId":12,"Title":"Week 1","Modules":[{"ModuleId":13,"Title":"Lab","Topics":[{"TopicId":14,"Title":"Worksheet","TypeIdentifier":"File","Url":"/content/enforced/1/lab.pdf"}]}]}]}"#).unwrap();
        let root = &toc.modules[0];
        assert_eq!(root.count(), 1);
        let topic = &root.find(13).unwrap().topics[0];
        assert!(topic.file());
        assert_eq!(topic.kind(), "PDF");
        assert_eq!(root.find_topic(14).unwrap().title, "Worksheet");
        assert!(root.find_topic(999).is_none());
    }

    #[test]
    fn academic_year_comes_from_course_identifier() {
        let course = Course {
            id: 1,
            name: "Algorithms - CTEC2711C_2026_602".into(),
            code: String::new(),
            image_url: String::new(),
        };
        assert_eq!(course.year(), Some(2026));
        assert_eq!(course.title(), "Algorithms");
    }

    #[test]
    fn csrf_is_scoped_to_client_and_rejection_invalidates_only_matching_token() {
        let client = Client::test_with_teaching_courses(&[]);
        let slot = client
            .caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .csrf
            .clone();
        *slot.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(("current".into(), std::time::Instant::now()));
        client.check_session_status(403, "expired");
        assert_eq!(client.clone().csrf_token().unwrap(), "current");
        client.check_session_status(403, "current");
        assert!(slot.lock().unwrap_or_else(|e| e.into_inner()).is_none());
    }

    #[test]
    fn deadline_history_only_checks_gaps_and_preserves_confirmed_submissions() {
        let assignment = Deadline {
            kind: DeadlineKind::Assignment,
            course_id: 9,
            id: 1,
            title: "Lab".into(),
            submitted: None,
            score: None,
            start_date: None,
            due_date: None,
            end_date: None,
            url: String::new(),
        };
        let mut update = DeadlineUpdate {
            items: vec![
                assignment.clone(),
                Deadline {
                    id: 2,
                    submitted: Some(false),
                    ..assignment.clone()
                },
                Deadline {
                    id: 3,
                    kind: DeadlineKind::Quiz,
                    ..assignment.clone()
                },
                Deadline {
                    id: 4,
                    ..assignment.clone()
                },
            ],
            missing: vec![],
            statuses_ok: false,
        };
        let mut repeat = update.clone();
        repeat.resolve_missing_statuses(&HashSet::from([1, 4]), &mut |_| {}, &|_| {
            panic!("confirmed assignments should skip individual requests")
        });
        assert!(repeat.complete());
        assert_eq!(repeat.items[0].submitted, Some(true));
        assert_eq!(repeat.items[3].submitted, Some(true));
        let mut early = Vec::new();
        update.resolve_missing_statuses(&HashSet::new(), &mut |u| early.push(u), &|id| match id {
            1 => Ok(Some(true)),
            4 => bail!("offline"),
            _ => panic!("unnecessary lookup for {id}"),
        });
        assert!(!early.is_empty());
        assert!(!early[0].complete());
        assert_eq!(early[0].items[1].submitted, Some(false));
        assert_eq!(update.items[0].submitted, Some(true));
        assert!(!update.complete());
        update.resolve_missing_statuses(&HashSet::new(), &mut |_| {}, &|id| {
            assert_eq!(id, 4);
            Ok(None)
        });
        // "LearningZone does not say" is final. Asking again would never finish.
        assert!(update.complete());
        assert_eq!(update.items[3].submitted, None);
        let confirmed = Deadline {
            id: 2,
            submitted: Some(true),
            ..assignment
        };
        let merged = update.merge(&[confirmed]);
        assert_eq!(
            merged.iter().find(|d| d.id == 2).unwrap().submitted,
            Some(true)
        );
    }

    #[test]
    fn submission_status_checks_all_attempts_and_distinguishes_unknown() {
        use serde_json::json;
        assert_eq!(submission_status(&[]), None);
        assert_eq!(submission_status(&[json!({})]), None);
        assert_eq!(submission_status(&[json!({"Status":0})]), Some(false));
        assert_eq!(
            submission_status(&[
                json!({"Status":0}),
                json!({"Submissions":[{"Id":5},{"Id":6}]}),
            ]),
            Some(true)
        );
    }

    #[test]
    fn partial_deadlines_preserve_only_failed_sources() {
        let assignment = Deadline {
            kind: DeadlineKind::Assignment,
            id: 42,
            course_id: 9,
            title: "Lab".into(),
            submitted: Some(true),
            score: Some("90%".into()),
            start_date: None,
            due_date: None,
            end_date: None,
            url: String::new(),
        };
        let previous = [
            assignment.clone(),
            Deadline {
                kind: DeadlineKind::Event,
                title: "Class".into(),
                ..assignment.clone()
            },
            Deadline {
                kind: DeadlineKind::Quiz,
                title: "Quiz".into(),
                ..assignment.clone()
            },
        ];
        let update = DeadlineUpdate {
            items: vec![Deadline {
                title: "New lab".into(),
                submitted: None,
                score: None,
                ..assignment
            }],
            missing: vec![DeadlineKind::Event],
            statuses_ok: false,
        };
        assert!(!update.complete());
        let merged = update.merge(&previous);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].kind, DeadlineKind::Event);
        assert_eq!(merged[1].title, "New lab");
        assert_eq!(merged[1].submitted, Some(true));
        assert_eq!(merged[1].score.as_deref(), Some("90%"));
        let empty = DeadlineUpdate {
            items: vec![],
            missing: vec![],
            statuses_ok: true,
        };
        assert!(empty.merge(&previous).is_empty());
    }

    #[test]
    fn parses_news_grades_and_deadlines_schemas() {
        let news: Vec<NewsItem> = serde_json::from_str(
            r#"[{"Id":1,"Title":"Welcome","Body":{"Text":"Hello","Html":"<p>Hello</p>"},"StartDate":"2026-10-01T09:00:00.000Z","IsPublished":true,"IsHidden":false}]"#,
        )
        .unwrap();
        assert_eq!(news[0].title, "Welcome");
        let formatted_news_date = format_iso_short(news[0].start_date.as_deref().unwrap());
        assert_eq!(formatted_news_date.len(), 16);
        assert_eq!(
            format_unix_with_offset(
                parse_iso_unix(news[0].start_date.as_deref().unwrap()).unwrap(),
                0,
            ),
            "2026-10-01 09:00"
        );
        assert_eq!(
            format_unix_with_offset(
                parse_iso_unix(news[0].start_date.as_deref().unwrap()).unwrap(),
                7 * 3600,
            ),
            "2026-10-01 16:00"
        );

        let grades: Vec<GradeValue> = serde_json::from_str(
            r#"[{"GradeObjectIdentifier":"10","GradeObjectName":"Coursework 1","DisplayedGrade":"85 %","PointsNumerator":85.0,"PointsDenominator":100.0}]"#,
        )
        .unwrap();
        assert_eq!(grades[0].display_score(), "85 %");
        assert!((grades[0].ratio().unwrap() - 0.85).abs() < 0.001);

        let folders: Vec<DropboxFolder> = serde_json::from_str(
            r#"[{"Id":77,"Name":"Lab Report","DueDate":"2026-12-10T23:59:00.000Z","Availability":{"StartDate":"2026-12-01T09:00:00.000Z","EndDate":null},"IsHidden":false}]"#,
        )
        .unwrap();
        assert_eq!(folders[0].name, "Lab Report");
        assert_eq!(
            folders[0]
                .availability
                .as_ref()
                .and_then(|a| a.start_date.as_deref()),
            Some("2026-12-01T09:00:00.000Z")
        );

        let quizzes: QuizPage = serde_json::from_str(
            r#"{"Objects":[{"QuizId":88,"Name":"Midterm Quiz","StartDate":"2026-12-02T08:00:00.000Z","DueDate":"2026-12-05T17:00:00.000Z","IsActive":true}]}"#,
        )
        .unwrap();
        assert_eq!(quizzes.objects[0].quiz_id, 88);
        assert_eq!(
            quizzes.objects[0].start_date.as_deref(),
            Some("2026-12-02T08:00:00.000Z")
        );
    }

    #[test]
    fn parses_iso_unix_classifies_urgency_and_exports_ics() {
        let now = parse_iso_unix("2026-11-30T12:00:00Z").unwrap();
        let make = |id: u64, title: &str, due: Option<&str>| Deadline {
            id,
            course_id: 1,
            kind: DeadlineKind::Assignment,
            start_date: None,
            end_date: None,
            title: title.into(),
            due_date: due.map(str::to_owned),
            url: "https://learningzone.dmu.ac.uk/d2l/lms/dropbox/1".into(),
            submitted: None,
            score: None,
        };
        let overdue = make(1, "Past Lab", Some("2026-11-29T23:59:00Z"));
        let soon = make(2, "Essay, Part 1", Some("2026-12-01T18:00:00Z"));
        let week = make(3, "Weekly Quiz", Some("2026-12-05T12:00:00Z"));
        let later = make(4, "Final Project", Some("2027-01-15T23:59:00Z"));
        let undated = make(5, "Open Exercise", None);

        assert_eq!(overdue.urgency(now), DeadlineUrgency::Overdue);
        assert_eq!(soon.urgency(now), DeadlineUrgency::DueSoon);
        assert_eq!(week.urgency(now), DeadlineUrgency::ThisWeek);
        assert_eq!(later.urgency(now), DeadlineUrgency::Later);
        assert_eq!(undated.urgency(now), DeadlineUrgency::NoDueDate);

        let courses = vec![Course {
            id: 1,
            name: "Algorithms - CTEC2711".into(),
            code: "CTEC2711".into(),
            image_url: String::new(),
        }];
        let ics = export_deadlines_ics(&[soon, undated], &courses);
        assert!(ics.contains("BEGIN:VCALENDAR"));
        assert!(ics.contains("DTSTART:20261201T180000Z"));
        assert!(ics.contains("SUMMARY:[ASSIGNMENT] Essay\\, Part 1 — Algorithms"));
        assert!(ics.contains("TRIGGER:-PT24H"));
        assert!(!ics.contains("Open Exercise"));
    }

    #[test]
    fn feedback_time_stops_before_inline_attachment_controls() {
        assert_eq!(feedback_timestamp("<span>Feedback Date</span><span>28 October 2026 10:48 AM</span><span>Attached Files Download All Files</span>").as_deref(), Some("28 October 2026 10:48 AM"));
        assert_eq!(
            feedback_timestamp("Feedback Date 28 October 2026 16:48Attached Files").as_deref(),
            Some("28 October 2026 16:48")
        );
    }

    #[test]
    fn feedback_page_matches_course_and_assignment_and_keeps_file_id_and_link() {
        let html =
            r#"<a href="/d2l/lms/dropbox/user/folder_feedback.d2l?db=77&amp;ou=12">Feedback</a>"#;
        assert!(feedback_link(html, 13, 77).is_none());
        assert!(feedback_link(html, 12, 7).is_none());
        assert_eq!(
            feedback_link(html, 12, 77).as_deref(),
            Some("/d2l/lms/dropbox/user/folder_feedback.d2l?db=77&ou=12")
        );
        assert_eq!(
            feedback_timestamp("<div>Feedback Date</div><div>08 December 2025 8:34 AM</div>")
                .as_deref(),
            Some("08 December 2025 8:34 AM")
        );
        let mut records = vec![SubmissionRecord {
            id: 123,
            files: vec![SubmissionFile {
                file_id: 7,
                file_name: "report.pdf".into(),
                ..Default::default()
            }],
            ..Default::default()
        }];
        let html = r#"<table><tr><th>Submission ID</th><th>Submission(s)</th><th>Turnitin Similarity</th><th>Date Submitted</th></tr><tr><td>123</td><td><a href="/d2l/common/viewFile.d2lfile/report.pdf">report.pdf</a></td><td>Pending</td><td>15 November 2025</td></tr></table>"#;
        merge_submission_reports(&mut records, &parse_submission_history_html(html));
        assert_eq!(records[0].files[0].file_id, 7);
        assert_eq!(
            records[0].files[0].download_url.as_deref(),
            Some("/d2l/common/viewFile.d2lfile/report.pdf")
        );
        assert!(records[0].files[0].turnitin.as_ref().unwrap().pending);
    }

    #[test]
    fn sent_files_are_hashed_without_the_request_around_them() {
        let dir = std::env::temp_dir().join(format!("rustzone-sent-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let sent = Arc::new(Mutex::new(Vec::new()));
        let mut parts = std::collections::VecDeque::new();
        for (name, content) in [("a.txt", "abc"), ("empty.txt", "")] {
            let path = dir.join(name);
            fs::write(&path, content).unwrap();
            parts.push_back(MultipartPart::Bytes(std::io::Cursor::new(b"<".to_vec())));
            parts.push_back(MultipartPart::File(
                ExactReader::new(fs::File::open(&path).unwrap(), content.len() as u64),
                crate::receipts::SentFile {
                    name: name.into(),
                    ..Default::default()
                },
                sha2::Digest::new(),
            ));
            parts.push_back(MultipartPart::Bytes(std::io::Cursor::new(b">".to_vec())));
        }
        let mut body = Vec::new();
        let mut reader = MultipartReader {
            parts,
            sent: sent.clone(),
        };
        // Small reads, as a file rarely fits in one.
        let mut buf = [0; 2];
        while let n @ 1.. = reader.read(&mut buf).unwrap() {
            body.extend_from_slice(&buf[..n]);
        }
        fs::remove_dir_all(dir).unwrap();
        assert_eq!(body, b"<abc><>");
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(
            sent[0].sha256,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sent[1].sha256,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn feedback_recovers_empty_and_partial_submission_history() {
        let page = r#"<table><tr><td><table><tr><th>Submission ID</th><th>Submission(s)</th><th>Turnitin Similarity</th><th>Date Submitted</th></tr>
        <tr><th>Submission ID: 123</th><td><a href="/d2l/common/viewFile.d2lfile/essay.pdf">Essay</a></td><td>21 % Similar 21 % No Report</td><td>15 November 2025</td></tr>
        <tr><td>122</td><td><a href="/d2l/common/viewFile.d2lfile/draft.pdf">Draft</a></td><td>Pending</td><td>14 November 2025</td></tr></table></td></tr></table>"#;
        let records = parse_submission_history_html(page);
        for mut subs in [
            vec![],
            vec![SubmissionRecord {
                id: 123,
                ..Default::default()
            }],
        ] {
            merge_submission_reports(&mut subs, &records);
            merge_submission_reports(&mut subs, &records);
            assert_eq!(subs.len(), 2);
            assert_eq!(subs[0].files.len(), 1);
            assert_eq!(
                subs[0].files[0].turnitin.as_ref().unwrap().similarity,
                Some(21)
            );
            assert_eq!(subs[0].submission_date.as_deref(), Some("15 November 2025"));
        }
    }

    #[test]
    fn turnitin_history_separates_file_reports_and_submission_dates() {
        let html = r#"<table><tr><th>Submission ID</th><th>Submission(s)</th><th>Turnitin® Similarity</th><th>Inline Feedback</th><th>Date Submitted</th></tr>
            <tr><td rowspan="2">609245</td><td><a href="/d2l/common/viewFile.d2lfile/Final%20DPIA.docx">Report</a></td>
            <td><a href="/d2l/Turnitin/report">21 % Similar 21 % No Report</a></td>
            <td><a href="https://ev.turnitinuk.com/grade">View Turnitin Online Grading</a></td>
            <td>15 November 2025 8:36 PM</td></tr>
            <tr><td><a href="/d2l/common/viewFile.d2lfile/Other.pdf">Other</a></td>
            <td>0 %</td><td><a href="javascript:void(0)">Grade</a></td><td></td></tr>
            <tr><td>12</td><td><a href="/d2l/common/viewFile.d2lfile/Third.pdf">Third</a></td>
            <td>No Report</td><td><a href="https://turnitin.com.invalid/report">View</a></td><td>16 November 2025</td></tr></table>"#;
        let subs = parse_submission_history_html(html);
        assert_eq!(subs.len(), 2);
        assert_eq!(
            subs[0].submission_date.as_deref(),
            Some("15 November 2025 8:36 PM")
        );
        let first = subs[0].files[0].turnitin.as_ref().unwrap();
        assert_eq!(first.similarity, Some(21));
        assert!(
            first
                .report_url
                .as_deref()
                .unwrap()
                .ends_with("/d2l/Turnitin/report")
        );
        assert_eq!(
            first.grading_url.as_deref(),
            Some("https://ev.turnitinuk.com/grade")
        );
        let second = subs[0].files[1].turnitin.as_ref().unwrap();
        assert_eq!(second.similarity, Some(0));
        assert!(second.grading_url.is_none());
        let third = subs[1].files[0].turnitin.as_ref().unwrap();
        assert!(third.similarity.is_none() && third.grading_url.is_none());
    }

    #[test]
    fn parses_submission_history_html_and_preserves_human_dates() {
        let html = r#"
            <table id="z_e" summary="List of file submissions for the selected assignments">
              <tr><th>Submission ID</th><th>Submission(s)</th><th>Date Submitted</th></tr>
              <tr>
                <td><label>861098</label></td>
                <td><span class="dfl"><a href="/d2l/common/viewFile.d2lfile/Database/MTc2/Assessment%20Checklist.docx?ou=1548002"><span>Assessment Checklist.docx</span></a><span>&nbsp;(23.27 KB)</span></span></td>
                <td><label>09 November 2026 7:19 PM</label></td>
              </tr>
              <tr>
                <td><label>860391</label></td>
                <td><span class="dfl"><a href="/d2l/common/viewFile.d2lfile/Database/MTc3/CTEC2710Assignment.zip?ou=1548002"><span>CTEC2710Assignment.zip</span></a><span>&nbsp;(88.7 KB)</span></span></td>
                <td><label>08 November 2026 2:59 PM</label></td>
              </tr>
              <tr>
                <td>&nbsp;</td>
                <td><span class="dfl"><a href="/d2l/common/viewFile.d2lfile/Database/MTc4/Long_Submission_Journal.pdf?ou=1548002"><span>Long_Submission_...</span></a><span>&nbsp;(1.73 MB)</span></span></td>
                <td><br/></td>
              </tr>
            </table>
        "#;
        let subs = parse_submission_history_html(html);
        assert_eq!(subs.len(), 2);
        assert_eq!(subs[0].id, 861098);
        assert_eq!(
            subs[0].submission_date.as_deref(),
            Some("09 November 2026 7:19 PM")
        );
        assert_eq!(subs[0].files.len(), 1);
        assert_eq!(subs[0].files[0].file_name, "Assessment Checklist.docx");
        assert_eq!(
            subs[0].files[0].download_url.as_deref(),
            Some(
                "/d2l/common/viewFile.d2lfile/Database/MTc2/Assessment%20Checklist.docx?ou=1548002"
            )
        );
        assert!(subs[0].files[0].size > 23_000);

        assert_eq!(subs[1].id, 860391);
        assert_eq!(subs[1].files.len(), 2);
        assert_eq!(subs[1].files[0].file_name, "CTEC2710Assignment.zip");
        assert_eq!(subs[1].files[1].file_name, "Long_Submission_Journal.pdf");
        assert!(subs[1].files[1].size > 1_700_000);

        assert_eq!(
            format_iso_short("09 November 2026 7:19 PM"),
            "09 November 2026 7:19 PM"
        );
        assert_eq!(
            format_unix_with_offset(
                parse_iso_unix("2026-11-11T05:00:00.000Z").unwrap(),
                7 * 3600
            ),
            "2026-11-11 12:00"
        );
        assert_eq!(
            format_unix_with_offset(
                parse_iso_unix("2026-12-08T16:59:00.000Z").unwrap(),
                7 * 3600
            ),
            "2026-12-08 23:59"
        );
    }

    #[test]
    fn parses_folders_list_submission_status_and_scores() {
        let html = r#"
            <table>
              <tr>
                <th><a href="/d2l/lms/dropbox/user/folder_submit_files.d2l?db=108587&ou=1548002">Assessment 2</a></th>
                <td><a href="/d2l/lms/dropbox/user/folders_history.d2l?db=108587&ou=1548002">2 Submissions, 4 Files</a></td>
                <td>45 / 50 - 90 %</td>
                <td>Feedback: Read</td>
              </tr>
              <tr>
                <th><a href="/d2l/lms/dropbox/user/folder_submit_files.d2l?db=99784&ou=1548002">Lab Journal</a></th>
                <td>Not Submitted</td>
                <td>- / 10 -</td>
                <td>&nbsp;</td>
              </tr>
            </table>
        "#;
        let map = parse_folders_list_status_html(html);
        assert_eq!(
            map.get(&108587),
            Some(&(true, Some("45/50 (90%)".to_owned())))
        );
        assert_eq!(map.get(&99784), Some(&(false, None)));
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    fn reply(status: u16, wait: &str) -> network::Reply {
        ureq::http::Response::builder()
            .status(status)
            .header("retry-after", wait)
            .body(ureq::Body::builder().data(Vec::new()))
            .unwrap()
    }

    #[test]
    fn a_rate_limit_holds_back_every_other_request_to_that_server() {
        let url = Url::parse("https://rate-limit.invalid/a").unwrap();
        let limited = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let mut first = true;
                let (result, retries) = send_retrying(&url, RETRIES, &|| false, || {
                    Ok(Ok(if std::mem::take(&mut first) {
                        reply(429, "1")
                    } else {
                        reply(200, "0")
                    }))
                })
                .unwrap();
                assert_eq!((result.unwrap().status().as_u16(), retries), (200, 1));
                limited.wait();
            });
            std::thread::sleep(Duration::from_millis(200));
            let began = std::time::Instant::now();
            let _ = send_retrying(&url, RETRIES, &|| false, || Ok(Ok(reply(200, "0")))).unwrap();
            assert!(began.elapsed() > Duration::from_millis(500));
            limited.wait();
        });
    }

    #[test]
    fn a_long_or_final_rate_limit_still_holds_back_the_others() {
        for (host, wait, retries) in [("long", "45", RETRIES), ("final", "20", 0)] {
            let url = Url::parse(&format!("https://{host}-limit.invalid/a")).unwrap();
            let (result, _) =
                send_retrying(&url, retries, &|| false, || Ok(Ok(reply(429, wait)))).unwrap();
            assert_eq!(result.unwrap().status().as_u16(), 429);
            let began = std::time::Instant::now();
            let stop = || began.elapsed() > Duration::from_millis(100);
            assert!(
                send_retrying(&url, RETRIES, &stop, || panic!("sent during the cooldown")).is_err()
            );
        }
    }

    #[test]
    fn changes_wait_for_a_rate_limit_to_end() {
        let client = Client::test_with_teaching_courses(&[]);
        let began = std::time::Instant::now();
        cool_down(
            &Url::parse(crate::instance::origin()).unwrap(),
            Duration::from_millis(200),
        );
        client.wait_for_rate_limit().unwrap();
        assert!(began.elapsed() >= Duration::from_millis(200));
    }

    #[test]
    fn the_bearer_token_stays_with_brightspace() {
        let allowed = |url: &str| takes_bearer_token(&Url::parse(url).unwrap());
        assert!(allowed(
            "https://prd.activityfeed.eu-west-1.brightspace.com/a"
        ));
        for url in [
            "http://prd.activityfeed.eu-west-1.brightspace.com/a",
            "https://brightspace.com.example.org/a",
            "https://notbrightspace.com/a",
            "https://a.brightspace.com:8443/a",
            "https://user@a.brightspace.com/a",
        ] {
            assert!(!allowed(url), "{url}");
        }
    }

    #[test]
    fn waiting_for_another_download_can_be_cancelled() {
        let gate = DownloadGate::new();
        let permit = gate
            .acquire_with_progress(&|| false, &mut |_, _| {})
            .unwrap();
        permit.report(5, Some(9));
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let began = std::time::Instant::now();
                let stop = || began.elapsed() > Duration::from_millis(100);
                let mut seen = None;
                assert!(
                    gate.acquire_with_progress(&stop, &mut |n, total| seen = Some((n, total)))
                        .is_err()
                );
                assert!(began.elapsed() < Duration::from_secs(1));
                assert_eq!(seen, Some((5, Some(9))));
            });
        });
        drop(permit);
        assert!(
            gate.acquire_with_progress(&|| false, &mut |_, _| {})
                .is_ok()
        );
    }

    #[test]
    fn retry_after_accepts_seconds_and_dates() {
        assert_eq!(retry_delay(reply(429, "7").headers(), 0).as_secs(), 7);
        let date = chrono::DateTime::from_timestamp(now_unix_secs() + 20, 0)
            .unwrap()
            .to_rfc2822();
        assert!((18..=20).contains(&retry_delay(reply(429, &date).headers(), 0).as_secs()));
    }
}

#[cfg(test)]
mod upload_progress_tests {
    use super::*;

    #[test]
    fn streams_request_bytes_and_reports_initial_partial_and_complete_progress() {
        let body = b"multipart headers\r\nfile contents\r\n--boundary--";
        let mut updates = Vec::new();
        let mut reader = UploadReader::new(&body[..], body.len() as u64, |sent, total| {
            updates.push((sent, total))
        });
        let mut first = [0; 8];
        reader.last_emit = std::time::Instant::now() - Duration::from_secs(1);
        reader.read_exact(&mut first).unwrap();
        assert_eq!(reader.read(&mut []).unwrap(), 0);
        let mut rest = Vec::new();
        reader.read_to_end(&mut rest).unwrap();
        assert_eq!([first.to_vec(), rest].concat(), body);
        drop(reader);
        assert_eq!(updates[0], (0, Some(body.len() as u64)));
        assert_eq!(updates[1], (8, Some(body.len() as u64)));
        assert_eq!(
            updates.last(),
            Some(&(body.len() as u64, Some(body.len() as u64)))
        );
    }

    #[test]
    fn a_file_that_changes_during_an_upload_never_sends_a_wrong_length() {
        let mut sent = Vec::new();
        ExactReader::new(&b"1234567"[..], 5)
            .read_to_end(&mut sent)
            .unwrap();
        assert_eq!(sent, b"12345");
        let error = ExactReader::new(&b"123"[..], 5)
            .read_to_end(&mut Vec::new())
            .unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::UnexpectedEof);
        assert_eq!(ExactReader::new(&b""[..], 0).read(&mut [0; 4]).unwrap(), 0);
    }

    #[test]
    fn read_failure_does_not_report_upload_completion() {
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                Err(std::io::Error::other("file read failed"))
            }
        }
        let mut updates = Vec::new();
        let mut reader = UploadReader::new(Broken, 100, |sent, _| updates.push(sent));
        assert!(reader.read(&mut [0; 8]).is_err());
        drop(reader);
        assert_eq!(updates, vec![0]);
    }
}

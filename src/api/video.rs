//! Brightspace Content Service stores a video URN in the topic, not a file URL.
use super::*;

impl Toc {
    pub(crate) fn with_course(mut self, course: u64) -> Self {
        fn visit(modules: &mut [Module], course: u64) {
            for m in modules {
                for t in &mut m.topics {
                    if t.hosted_video() {
                        t.media_course = course;
                    }
                }
                visit(&mut m.modules, course);
            }
        }
        visit(&mut self.modules, course);
        self
    }
}

impl Topic {
    pub fn hosted_video(&self) -> bool {
        self.type_identifier == "ContentService"
            && self.url.starts_with("d2l:brightspace:content:")
            && self.url.contains(":video:")
    }

    fn video_endpoint(&self) -> Result<String> {
        let urn = self
            .url
            .strip_prefix("d2l:brightspace:content:")
            .context("Invalid media reference")?;
        let mut fields = urn.split(':');
        let region = fields.next().unwrap_or_default();
        let tenant = fields.next().unwrap_or_default();
        ensure!(
            fields.next() == Some("video") && self.hosted_video() && !self.is_locked,
            "Video unavailable"
        );
        let (video, revision) = fields
            .next()
            .and_then(|v| v.split_once('/'))
            .context("Invalid video revision")?;
        let valid_id =
            |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-');
        ensure!(
            fields.next().is_none()
                && region == crate::instance::region()
                && valid_id(tenant)
                && valid_id(video)
                && (revision == "latest" || valid_id(revision))
                && self.media_course != 0,
            "Invalid video reference"
        );
        Ok(format!(
            "https://api.{region}.content-service.brightspace.com/api/{tenant}/content/{video}/revisions/{revision}/resources/transcodes/signed-url?disposition=attachment&contextType=topic&contextId={}:{}",
            self.topic_id, self.media_course
        ))
    }
}

pub(super) fn video_cdn(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str()
            == Some(
                format!(
                    "content.{}.content-service.brightspace.com",
                    crate::instance::region()
                )
                .as_str(),
            )
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

impl Client {
    pub(crate) fn video_url(&self, topic: &Topic) -> Result<String> {
        #[derive(Deserialize)]
        struct Signed {
            value: String,
        }
        let endpoint = topic.video_endpoint()?;
        let auth = format!("Bearer {}", self.oauth_token()?);
        let mut response = self.activity_get(&endpoint, &auth, "application/json")?;
        ensure!(
            response.status() == 200,
            "Video unavailable ({})",
            response.status()
        );
        let signed: Signed = response.body_mut().read_json()?;
        ensure!(
            video_cdn(&Url::parse(&signed.value)?),
            "Unexpected video host"
        );
        Ok(signed.value)
    }

    // The CDN authorizes the signed URL itself. Never forward LMS cookies or bearer headers.
    pub(super) fn file_request(
        &self,
        source: &str,
        range: Option<(&str, &str)>,
        validator: Option<&str>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<(ureq::http::Response<ureq::Body>, Url)> {
        let mut url = Url::parse(source)?;
        if !video_cdn(&url) {
            let conditions = Conditions {
                range,
                validator,
                deadline: None,
            };
            return self.get(source, Via::File, conditions, cancelled);
        }
        let started = std::time::Instant::now();
        let mut retried = 0;
        for redirects in 0..6 {
            let (result, attempts) = send_retrying(&url, RETRIES, cancelled, || {
                let mut request = self
                    .agent
                    .get(url.as_str())
                    .header("Accept-Encoding", "identity");
                if let Some((bytes, tag)) = range {
                    request = request.header("Range", bytes);
                    if !tag.is_empty() {
                        request = request.header("If-Range", tag);
                    }
                }
                Ok(request
                    .config()
                    .timeout_global(None)
                    .timeout_resolve(Some(Duration::from_secs(10)))
                    .timeout_connect(Some(Duration::from_secs(6)))
                    .timeout_per_write(Some(Duration::from_secs(15)))
                    .timeout_recv_response(Some(Duration::from_secs(20)))
                    .timeout_per_read(Some(Duration::from_secs(30)))
                    .build()
                    .call()
                    // The error could name the signed URL, so keep only its kind.
                    .map_err(|e| network::SendError {
                        message: match e {
                            ureq::Error::Timeout(_) => "video timeout",
                            ureq::Error::ConnectionFailed => "video connection failed",
                            _ => "video network error",
                        }
                        .into(),
                        ..e.into()
                    }))
            })?;
            retried += attempts;
            let status = result.as_ref().map_or(0, |r| r.status().as_u16());
            if matches!(status, 301 | 302 | 303 | 307 | 308)
                && let Ok(response) = result
            {
                let next = url.join(
                    response
                        .headers()
                        .get("location")
                        .and_then(|v| v.to_str().ok())
                        .context("Missing video redirect")?,
                )?;
                ensure!(video_cdn(&next), "Unexpected video redirect");
                drain(response);
                url = next;
                continue;
            }
            bench::record_http(
                "video", "GET", status, started, retried, redirects, false, 0,
            );
            return Ok((result.map_err(network::Unreachable)?, url));
        }
        bail!("Too many video redirects")
    }
}

#[cfg(target_os = "linux")]
const VIDEO_CHUNK: u64 = 1024 * 1024;
#[cfg(target_os = "linux")]
const VIDEO_CACHE_CHUNKS: usize = 12;

/// The part after the one being played. Dropping it stops the request.
#[cfg(target_os = "linux")]
struct Prefetch {
    start: u64,
    data: std::sync::mpsc::Receiver<Result<Vec<u8>>>,
    unwanted: Arc<std::sync::atomic::AtomicBool>,
}

#[cfg(target_os = "linux")]
impl Drop for Prefetch {
    fn drop(&mut self) {
        self.unwanted
            .store(true, std::sync::atomic::Ordering::Release);
    }
}

#[cfg(target_os = "linux")]
pub struct Stream {
    client: Client,
    url: String,
    pub length: u64,
    topic: Option<Topic>,
    cache: Vec<(u64, Vec<u8>)>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    prefetch: Option<Prefetch>,
}

#[cfg(target_os = "linux")]
impl Stream {
    pub(crate) fn set_cancel(&mut self, token: Arc<std::sync::atomic::AtomicBool>) {
        self.cancelled = token;
    }
    /// `topic` is needed to sign the URL again when it expires.
    pub(super) fn open(client: &Client, url: String, topic: Option<Topic>) -> Result<Self> {
        let (length, first_chunk) =
            Self::fetch_chunk_raw(client, &url, 0, VIDEO_CHUNK - 1, &|| false)?;
        let mut stream = Self {
            client: client.clone(),
            url,
            length,
            topic,
            cache: Vec::with_capacity(VIDEO_CACHE_CHUNKS),
            prefetch: None,
            cancelled: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        };
        stream.insert_cache(0, first_chunk);
        Ok(stream)
    }
    /// Fetches a bounded `[start, end_inclusive]` byte range so the HTTP/1.1
    /// connection always completes cleanly and returns to the keep-alive pool
    /// (avoiding TCP+TLS teardown on every seek or MP4 `moov` probe).
    fn fetch_chunk_raw(
        client: &Client,
        url: &str,
        start: u64,
        end_inclusive: u64,
        stopped: &dyn Fn() -> bool,
    ) -> Result<(u64, Vec<u8>)> {
        let range_hdr = format!("bytes={start}-{end_inclusive}");
        let (response, _) = client.file_request(url, Some((&range_hdr, "")), None, stopped)?;
        ensure!(
            response.status() == 206,
            "Video server does not support seeking"
        );
        let (range, size) = response
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.split_once('/'))
            .context("Missing video size")?;
        let length = size.parse::<u64>()?;
        let expected_end = end_inclusive.min(length.saturating_sub(1));
        ensure!(
            start < length
                && length <= i64::MAX as u64
                && range == format!("bytes {start}-{expected_end}"),
            "Invalid video range"
        );
        let expected_len = (expected_end - start + 1) as usize;
        let mut data = Vec::with_capacity(expected_len);
        let mut reader = response
            .into_body()
            .into_reader()
            .take(expected_len as u64 + 1);
        let mut buf = [0u8; 32768];
        loop {
            ensure!(!stopped(), "Video cancelled");
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            data.extend_from_slice(&buf[..n]);
        }
        ensure!(data.len() == expected_len, "Video chunk truncated");
        Ok((length, data))
    }

    fn fetch_chunk(&mut self, chunk_start: u64) -> Result<Vec<u8>> {
        let end = (chunk_start + VIDEO_CHUNK - 1).min(self.length - 1);
        let stopped = || self.cancelled.load(std::sync::atomic::Ordering::Acquire);
        let (len, data) =
            match Self::fetch_chunk_raw(&self.client, &self.url, chunk_start, end, &stopped) {
                Err(_) if self.topic.is_some() && !stopped() => {
                    self.url = self.client.video_url(self.topic.as_ref().unwrap())?;
                    Self::fetch_chunk_raw(&self.client, &self.url, chunk_start, end, &stopped)?
                }
                result => result?,
            };
        ensure!(len == self.length, "Video changed");
        Ok(data)
    }

    fn insert_cache(&mut self, chunk_start: u64, data: Vec<u8>) {
        if let Some(pos) = self.cache.iter().position(|(s, _)| *s == chunk_start) {
            self.cache.remove(pos);
        }
        if self.cache.len() >= VIDEO_CACHE_CHUNKS {
            self.cache.remove(0);
        }
        self.cache.push((chunk_start, data));
    }

    fn maybe_prefetch(&mut self, next_start: u64) {
        if next_start >= self.length
            || self.cache.iter().any(|(s, _)| *s == next_start)
            || self
                .prefetch
                .as_ref()
                .is_some_and(|p| p.start == next_start)
        {
            return;
        }
        // Playback went elsewhere. Free the worker for the part that is needed now.
        self.prefetch = None;
        let client = self.client.clone();
        let url = self.url.clone();
        let cancel = self.cancelled.clone();
        let end = (next_start + VIDEO_CHUNK - 1).min(self.length - 1);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let unwanted = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let dropped = unwanted.clone();
        type Task = Box<dyn FnOnce() + Send>;
        static WORKER: std::sync::LazyLock<std::sync::mpsc::SyncSender<Task>> =
            std::sync::LazyLock::new(|| {
                let (send, recv) = std::sync::mpsc::sync_channel::<Task>(1);
                std::thread::spawn(move || {
                    for task in recv {
                        task();
                    }
                });
                send
            });
        if WORKER
            .try_send(Box::new(move || {
                let stopped = || {
                    cancel.load(std::sync::atomic::Ordering::Acquire)
                        || dropped.load(std::sync::atomic::Ordering::Acquire)
                };
                let res = Self::fetch_chunk_raw(&client, &url, next_start, end, &stopped)
                    .map(|(_, data)| data);
                let _ = tx.send(res);
            }))
            .is_err()
        {
            return;
        }
        self.prefetch = Some(Prefetch {
            start: next_start,
            data: rx,
            unwanted,
        });
    }

    pub fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset >= self.length || buf.is_empty() {
            return Ok(0);
        }
        let chunk_start = (offset / VIDEO_CHUNK) * VIDEO_CHUNK;
        let in_chunk = (offset - chunk_start) as usize;

        if let Some(pos) = self.cache.iter().position(|(s, _)| *s == chunk_start) {
            let entry = self.cache.remove(pos);
            let n = (entry.1.len().saturating_sub(in_chunk)).min(buf.len());
            buf[..n].copy_from_slice(&entry.1[in_chunk..in_chunk + n]);
            self.cache.push(entry);
            self.maybe_prefetch(chunk_start + VIDEO_CHUNK);
            return Ok(n);
        }

        // After a seek the prefetched chunk is a different one, and dropped here.
        let prefetched = self
            .prefetch
            .take()
            .filter(|p| p.start == chunk_start)
            .and_then(|p| p.data.recv().ok()?.ok());
        let data = match prefetched {
            Some(data) => data,
            None => self.fetch_chunk(chunk_start)?,
        };

        let n = (data.len().saturating_sub(in_chunk)).min(buf.len());
        buf[..n].copy_from_slice(&data[in_chunk..in_chunk + n]);
        self.insert_cache(chunk_start, data);
        self.maybe_prefetch(chunk_start + VIDEO_CHUNK);
        Ok(n)
    }
}

#[cfg(not(target_os = "linux"))]
pub type Stream = String;

impl Client {
    pub(crate) fn video_stream(&self, topic: &Topic) -> Result<Stream> {
        let url = if topic.hosted_video() {
            self.video_url(topic)?
        } else {
            ensure!(
                cfg!(target_os = "linux") && topic.file() && !topic.is_locked,
                "No direct stream"
            );
            Url::parse(crate::instance::origin())?
                .join(&topic.url)?
                .to_string()
        };
        #[cfg(target_os = "linux")]
        {
            Stream::open(self, url, topic.hosted_video().then(|| topic.clone()))
        }
        #[cfg(not(target_os = "linux"))]
        Ok(url)
    }
}

#[test]
fn service_video_keeps_course_context_and_rejects_foreign_hosts() {
    let toc: Toc = serde_json::from_str(r#"{"Modules":[{"ModuleId":1,"Title":"Week","Modules":[
    {"ModuleId":2,"Title":"Lab","Topics":[{"TopicId":7,"Title":"Lesson.mp4","TypeIdentifier":"ContentService","Url":"d2l:brightspace:content:eu-west-1:aaaa:video:bbbb/latest"}]}]}]}"#).unwrap();
    let mut topic = toc.with_course(42).modules[0].modules[0].topics[0].clone();
    assert!(topic.file());
    assert_eq!(topic.kind(), "MP4");
    assert!(topic.video_endpoint().unwrap().ends_with("contextId=7:42"));
    assert!(
        crate::cache::resource_target_path(Path::new("cache"), &topic)
            .unwrap()
            .ends_with("7--Lesson.mp4")
    );
    topic.is_locked = true;
    assert!(topic.video_endpoint().is_err());
    topic.is_locked = false;
    topic.url = topic.url.replace("eu-west-1", "other.example");
    assert!(topic.video_endpoint().is_err());
    topic.type_identifier = "Link".into();
    assert!(!topic.file());
    assert!(!video_cdn(
        &Url::parse("https://content.eu-west-1.content-service.brightspace.com.example.org/a.mp4")
            .unwrap()
    ));
}

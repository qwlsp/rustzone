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
            return self.request_until(source, true, range, validator, None, cancelled);
        }
        let started = std::time::Instant::now();
        let mut retries = 0u32;
        let mut redirects = 0u32;
        for _ in 0..6 {
            ensure!(!cancelled(), "Video cancelled");
            wait_for_origin(&url, cancelled)?;
            let mut req = self
                .agent
                .get(url.as_str())
                .header("Accept-Encoding", "identity");
            if let Some((bytes, tag)) = range {
                req = req.header("Range", bytes);
                if !tag.is_empty() {
                    req = req.header("If-Range", tag);
                }
            }
            let result = req
                .config()
                .timeout_global(None)
                .timeout_resolve(Some(Duration::from_secs(10)))
                .timeout_connect(Some(Duration::from_secs(6)))
                .timeout_per_write(Some(Duration::from_secs(15)))
                .timeout_recv_response(Some(Duration::from_secs(20)))
                .timeout_per_read(Some(Duration::from_secs(30)))
                .build()
                .call();
            let response = match result {
                Ok(resp) => resp,
                Err(e) if transient(&e) && retries < 2 => {
                    if matches!(e, ureq::Error::ConnectionFailed | ureq::Error::Timeout(_)) {
                        network::record_host_failure(&url);
                    }
                    wait_retry(backoff(retries), cancelled)?;
                    retries += 1;
                    continue;
                }
                Err(e) => {
                    bench::record_http("video", "GET", 0, started, retries, redirects, false, 0);
                    bail!(
                        "Video transfer failed: {}",
                        match e {
                            ureq::Error::Timeout(_) => "timeout",
                            ureq::Error::ConnectionFailed => "connection failed",
                            _ => "network error",
                        }
                    );
                }
            };
            let status = response.status().as_u16();
            if matches!(status, 301 | 302 | 303 | 307 | 308) {
                redirects += 1;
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
            if retries < 2 && matches!(status, 429 | 502 | 503 | 504) {
                let delay = retry_delay(&response, retries);
                if delay <= Duration::from_secs(30) {
                    if status == 429 {
                        cool_down(&url, delay);
                    }
                    drain(response);
                    wait_retry(delay, cancelled)?;
                    retries += 1;
                    continue;
                }
            }
            bench::record_http("video", "GET", status, started, retries, redirects, false, 0);
            return Ok((response, url));
        }
        bail!("Too many video redirects")
    }
}

#[cfg(target_os = "linux")]
const VIDEO_CHUNK: u64 = 1024 * 1024;
#[cfg(target_os = "linux")]
const VIDEO_CACHE_CHUNKS: usize = 12;

#[cfg(target_os = "linux")]
pub struct Stream {
    client: Client,
    url: String,
    pub length: u64,
    topic: Option<Topic>,
    cache: Vec<(u64, Vec<u8>)>,
    cancelled: Arc<std::sync::atomic::AtomicBool>,
    prefetch: Option<(u64, std::sync::mpsc::Receiver<Result<Vec<u8>>>)>,
}

#[cfg(target_os = "linux")]
impl Stream {
    pub(crate) fn set_cancel(&mut self, token: Arc<std::sync::atomic::AtomicBool>) {
        self.cancelled = token;
    }
    /// Fetches a bounded `[start, end_inclusive]` byte range so the HTTP/1.1
    /// connection always completes cleanly and returns to the keep-alive pool
    /// (avoiding TCP+TLS teardown on every seek or MP4 `moov` probe).
    fn fetch_chunk_raw(
        client: &Client,
        url: &str,
        start: u64,
        end_inclusive: u64,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<(u64, Vec<u8>)> {
        let range_hdr = format!("bytes={start}-{end_inclusive}");
        let stopped = || cancel.load(std::sync::atomic::Ordering::Acquire);
        let (response, _) = client.file_request(url, Some((&range_hdr, "")), None, &stopped)?;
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
        let (len, data) =
            match Self::fetch_chunk_raw(&self.client, &self.url, chunk_start, end, &self.cancelled)
            {
                Err(_)
                    if self.topic.is_some()
                        && !self.cancelled.load(std::sync::atomic::Ordering::Acquire) =>
                {
                    self.url = self.client.video_url(self.topic.as_ref().unwrap())?;
                    Self::fetch_chunk_raw(
                        &self.client,
                        &self.url,
                        chunk_start,
                        end,
                        &self.cancelled,
                    )?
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
                .is_some_and(|(s, _)| *s == next_start)
        {
            return;
        }
        let client = self.client.clone();
        let url = self.url.clone();
        let cancel = self.cancelled.clone();
        let end = (next_start + VIDEO_CHUNK - 1).min(self.length - 1);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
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
                let res = Self::fetch_chunk_raw(&client, &url, next_start, end, &cancel)
                    .map(|(_, data)| data);
                let _ = tx.send(res);
            }))
            .is_err()
        {
            return;
        }
        self.prefetch = Some((next_start, rx));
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

        let data = if let Some((pref_start, rx)) = self.prefetch.take() {
            if pref_start == chunk_start {
                match rx.recv() {
                    Ok(Ok(data)) => data,
                    _ => self.fetch_chunk(chunk_start)?,
                }
            } else {
                // Seek jumped past the prefetched chunk; fetch directly.
                self.fetch_chunk(chunk_start)?
            }
        } else {
            self.fetch_chunk(chunk_start)?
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
            let cancelled = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let (length, first_chunk) =
                Stream::fetch_chunk_raw(self, &url, 0, VIDEO_CHUNK - 1, &cancelled)?;
            let mut stream = Stream {
                client: self.clone(),
                url,
                length,
                topic: topic.hosted_video().then(|| topic.clone()),
                cache: Vec::with_capacity(VIDEO_CACHE_CHUNKS),
                prefetch: None,
                cancelled,
            };
            stream.insert_cache(0, first_chunk);

            Ok(stream)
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

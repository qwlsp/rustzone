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

fn video_cdn(url: &Url) -> bool {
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
    ) -> Result<(ureq::http::Response<ureq::Body>, Url)> {
        let url = Url::parse(source)?;
        if !video_cdn(&url) {
            return self.request(source, true, range, validator);
        }
        let mut req = self.agent.get(source).header("Accept-Encoding", "identity");
        if let Some((bytes, tag)) = range {
            req = req.header("Range", bytes);
            if !tag.is_empty() {
                req = req.header("If-Range", tag);
            }
        }
        let response = req
            .config()
            .timeout_global(None)
            .timeout_resolve(Some(Duration::from_secs(10)))
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_per_write(Some(Duration::from_secs(15)))
            .timeout_recv_response(Some(Duration::from_secs(20)))
            .timeout_per_read(Some(Duration::from_secs(30)))
            .build()
            .call()
            .map_err(|_| anyhow::anyhow!("Video transfer failed"))?;
        Ok((response, url))
    }
}

#[cfg(target_os = "linux")]
pub struct Stream {
    client: Client,
    url: String,
    pub length: u64,
    topic: Option<Topic>,
    reader: ureq::BodyReader<'static>,
    position: u64,
}

#[cfg(target_os = "linux")]
impl Stream {
    fn open(client: &Client, url: &str, offset: u64) -> Result<(u64, ureq::BodyReader<'static>)> {
        let (response, _) =
            client.file_request(url, Some((&format!("bytes={offset}-"), "")), None)?;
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
        ensure!(
            offset < length
                && length <= i64::MAX as u64
                && range == format!("bytes {offset}-{}", length - 1),
            "Invalid video range"
        );
        Ok((length, response.into_body().into_reader()))
    }

    pub fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize> {
        if offset == self.length {
            return Ok(0);
        }
        // A long pause can leave the previous HTTP connection idle or the signed URL expired.
        if offset == self.position
            && let Ok(n @ 1..) = self.reader.read(buf)
        {
            self.position += n as u64;
            return Ok(n);
        }
        let (len, reader) = match Self::open(&self.client, &self.url, offset) {
            Err(_) if self.topic.is_some() => {
                self.url = self.client.video_url(self.topic.as_ref().unwrap())?;
                Self::open(&self.client, &self.url, offset)?
            }
            result => result?,
        };
        ensure!(len == self.length, "Video changed");
        self.reader = reader;
        self.position = offset;
        let n = self.reader.read(buf)?;
        ensure!(n > 0, "Video stream interrupted");
        self.position += n as u64;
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
            let (length, reader) = Stream::open(self, &url, 0)?;
            Ok(Stream {
                client: self.clone(),
                url,
                length,
                reader,
                position: 0,
                topic: topic.hosted_video().then(|| topic.clone()),
            })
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

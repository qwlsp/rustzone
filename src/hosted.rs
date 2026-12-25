//! Isolate the GTK event loop from Rune. Only Brightspace windows receive a
//! session, over an anonymous pipe. Panopto handles its own authentication.
use crate::{AppMsg, RustZone, instance, platform};
use url::Url;

fn player(link: &str) -> Option<String> {
    let mut url = Url::parse(link).ok()?;
    let domain = url.domain()?;
    if url.scheme() != "https"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || ![".panopto.com", ".panopto.eu", ".panopto.com.au"]
            .iter()
            .any(|suffix| domain.ends_with(suffix))
        || !matches!(
            url.path().to_ascii_lowercase().as_str(),
            "/panopto/pages/viewer.aspx" | "/panopto/pages/embed.aspx"
        )
        || !url.query_pairs().any(|(k, v)| {
            (k.eq_ignore_ascii_case("id") || k.eq_ignore_ascii_case("pid")) && !v.is_empty()
        })
    {
        return None;
    }
    url.set_path("/Panopto/Pages/Embed.aspx");
    Some(url.into())
}

/// Converts a YouTube `/embed/<id>` URL to a standard `watch?v=<id>` URL for external browsers.
pub(crate) fn youtube_watch_url(link: &str) -> Option<String> {
    let url = Url::parse(link).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    if host != "www.youtube.com"
        && host != "youtube.com"
        && host != "www.youtube-nocookie.com"
        && host != "youtube-nocookie.com"
    {
        return None;
    }
    let id = url.path().strip_prefix("/embed/")?.split('/').next()?;
    if id.is_empty()
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    Some(format!("https://www.youtube.com/watch?v={id}"))
}

impl RustZone {
    pub(crate) fn open_recording(&self, link: &str) -> bool {
        let Some(url) = player(link) else {
            return false;
        };
        self.hosted_window(url, "Panopto".into(), String::new());
        true
    }

    /// Opens an embedded iframe resource (Panopto, Brightspace LTI quickLink, YouTube, etc.)
    /// in an authenticated hosted WebKit window on Linux, or falls back to the system browser.
    pub(crate) fn open_embed(&mut self, link: &str, title: &str) {
        let full = if link.starts_with("http://") || link.starts_with("https://") {
            link.to_owned()
        } else {
            format!("{}{link}", instance::origin())
        };
        let label = if title.trim().is_empty() {
            "Embedded content".to_owned()
        } else {
            title.trim().to_owned()
        };
        if let Some(panopto) = player(&full) {
            self.hosted_window(panopto, label, String::new());
            return;
        }
        let Ok(parsed) = Url::parse(&full) else {
            self.open_url(&full);
            return;
        };
        if matches!(parsed.scheme(), "https" | "http") {
            self.hosted_window(full, label, String::new());
        } else {
            self.open_url(&full);
        }
    }
    pub(crate) fn activity_window(&self, course: u64, post: Option<&str>) {
        if post.is_none() && !self.has_teaching_access(course) {
            return;
        }
        self.hosted_window(
            format!("{}/d2l/home/{course}", instance::origin()),
            if post.is_some() {
                "Comment"
            } else {
                "Create a post"
            }
            .into(),
            post.unwrap_or_default().chars().take(80).collect(),
        );
    }
    pub(crate) fn brief_window(&self, folder: u64, title: &str) {
        let Some(course) = self
            .course
            .as_ref()
            .map(|c| c.id)
            .filter(|c| self.has_teaching_access(*c))
        else {
            return;
        };
        self.hosted_window(
            format!(
                "{}/d2l/lms/dropbox/admin/folders_manage.d2l?ou={course}",
                instance::origin()
            ),
            format!("Attach brief to assignment #{folder}"),
            title.to_string(),
        );
    }
    pub(crate) fn grade_window(&self, quiz: u64, user: u64, attempt: u64) {
        let Some(course) = self
            .course
            .as_ref()
            .map(|c| c.id)
            .filter(|c| self.has_teaching_access(*c))
        else {
            return;
        };
        self.hosted_window(
            format!(
                "{}/d2l/lms/quizzing/admin/quizzes_manage.d2l?ou={course}",
                instance::origin()
            ),
            format!("Grade quiz {quiz}, learner {user}, attempt {attempt}"),
            format!("qi={quiz}"),
        );
    }
    fn hosted_window(&self, url: String, title: String, target: String) {
        let session = if url.starts_with(&format!("{}/d2l/", instance::origin())) {
            self.client.as_ref().map(|c| c.cookie.clone())
        } else {
            None
        };
        self.spawn_dedicated(move |tx, waker| {
            #[cfg(target_os = "linux")]
            if webkit(&url, &title, &target, session.as_deref()) {
                return;
            }
            #[cfg(not(target_os = "linux"))]
            let _ = (session, title, target);
            if let Err(e) = platform::open_target(&url) {
                let _ = tx.send_blocking(AppMsg::Toast(format!("Could not open tool: {e}")));
                if let Some(w) = waker {
                    w()
                }
            }
        });
    }
}
#[cfg(target_os = "linux")]
fn webkit(url: &str, title: &str, target: &str, session: Option<&str>) -> bool {
    use std::process::{Command, Stdio};
    let Ok(mut child) = Command::new("python3")
        .args(["-I", "-c", include_str!("hosted.py")])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let data = serde_json::json!([url, title, target, session, instance::origin()]);
    let sent = serde_json::to_writer(child.stdin.take().unwrap(), &data).is_ok();
    child.wait().is_ok_and(|status| status.success()) && sent
}
#[test]
fn only_panopto_recordings_become_embeds() {
    assert_eq!(
        player("https://uni.panopto.eu/Panopto/Pages/Viewer.aspx?id=abc&t=50").unwrap(),
        "https://uni.panopto.eu/Panopto/Pages/Embed.aspx?id=abc&t=50"
    );
    assert_eq!(
        player("https://dmureplay.cloud.panopto.eu/Panopto/Pages/Embed.aspx?pid=5c3c").unwrap(),
        "https://dmureplay.cloud.panopto.eu/Panopto/Pages/Embed.aspx?pid=5c3c"
    );
    assert_eq!(
        youtube_watch_url("https://www.youtube.com/embed/jW8a1zujbh8?rel=0").as_deref(),
        Some("https://www.youtube.com/watch?v=jW8a1zujbh8")
    );
    for host in [
        "uni.panopto.eu.invalid",
        "notpanopto.com",
        "uni.panopto.eu@other.com",
    ] {
        assert!(player(&format!("https://{host}/Panopto/Pages/Viewer.aspx?id=123")).is_none())
    }
    assert!(player("https://uni.panopto.eu/lti?id=123").is_none());
}

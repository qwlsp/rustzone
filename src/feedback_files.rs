//! Feedback uploads use Brightspace's acquire, upload, and attach protocol.
use crate::{
    api::{BASE, Client},
    lecturer_manage::MarkingEntry,
};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub struct SavedFiles {
    pub feedback: Value,
    pub remaining: Vec<PathBuf>,
    pub error: Option<String>,
}

fn upload_target(location: &str) -> Result<(String, String)> {
    let base = url::Url::parse(crate::instance::origin())?;
    let target = base.join(location)?;
    ensure!(
        target.origin() == base.origin()
            && target.username().is_empty()
            && target.password().is_none()
            && target.fragment().is_none()
            && target.path().starts_with("/d2l/upload/"),
        "LearningZone returned an invalid upload location."
    );
    let key = target
        .path_segments()
        .and_then(|mut s| s.next_back())
        .filter(|s| !s.is_empty())
        .context("Missing upload key")?
        .to_owned();
    Ok((target.into(), key))
}

impl Client {
    pub fn upload_feedback_file(
        &self,
        course: u64,
        feedback_path: &str,
        path: &Path,
    ) -> Result<()> {
        ensure!(self.is_lecturer(course), "A teaching role is required.");
        let file = std::fs::File::open(path).context("Cannot open feedback attachment")?;
        let length = file.metadata()?.len();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("Invalid attachment filename")?;
        ensure!(
            !name.chars().any(char::is_control),
            "Invalid attachment filename"
        );
        // Headers only carry ASCII. The attach request below sends the real name.
        let header_name = name.replace(|c: char| !c.is_ascii(), "_");
        let mut body = crate::api::ExactReader::new(file, length);
        let token = self.oauth_token()?;
        let csrf = self.csrf_token()?;
        self.wait_for_rate_limit()?;
        let request = |url: &str| {
            self.agent
                .post(url)
                .header("Cookie", &self.cookie)
                .header("Authorization", &format!("Bearer {token}"))
                .header("X-Csrf-Token", csrf.as_str())
                .header("Origin", crate::instance::origin())
                .header("Referer", &format!("{BASE}/d2l/home/{course}"))
        };
        let start = request(&format!("{BASE}{feedback_path}/upload"))
            .header("X-Upload-Content-Type", "application/octet-stream")
            .header("X-Upload-Content-Length", &length.to_string())
            .header("X-Upload-File-Name", &header_name)
            .header("Content-Length", "0")
            .send(&[] as &[u8])?;
        if matches!(start.status().as_u16(), 401 | 403) {
            self.invalidate_oauth_token(&token);
        }
        self.check_session_status(start.status().as_u16(), &csrf);
        ensure!(
            start.status().as_u16() == 308,
            "LearningZone could not start the attachment upload (HTTP {}).",
            start.status()
        );
        let location = start
            .headers()
            .get("Location")
            .and_then(|v| v.to_str().ok())
            .context("Missing upload location")?;
        let (upload_url, key) = upload_target(location)?;
        crate::api::drain(start);
        let response = request(&upload_url)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", &length.to_string())
            .config()
            .timeout_global(None)
            .timeout_resolve(Some(std::time::Duration::from_secs(45)))
            .timeout_connect(Some(std::time::Duration::from_secs(45)))
            .timeout_per_write(Some(std::time::Duration::from_secs(45)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(90)))
            .timeout_per_read(Some(std::time::Duration::from_secs(45)))
            .build()
            .send(ureq::SendBody::from_reader(&mut body))?;
        if matches!(response.status().as_u16(), 401 | 403) {
            self.invalidate_oauth_token(&token);
        }
        self.check_session_status(response.status().as_u16(), &csrf);
        ensure!(
            response.status().as_u16() == 200,
            "LearningZone did not finish the attachment upload (HTTP {}).",
            response.status()
        );
        crate::api::drain(response);
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("fileKey", &key)
            .append_pair("fileName", name)
            .finish();
        self.author_request(
            course,
            "POST",
            &format!("{feedback_path}/attach"),
            "application/x-www-form-urlencoded",
            form.into_bytes(),
        )?;
        crate::lecturer_files::discard(path.to_owned());
        Ok(())
    }

    pub fn save_feedback_files(
        &self,
        course: u64,
        folder: u64,
        entry: &MarkingEntry,
        assessment: (&str, &str, bool),
        files: &[PathBuf],
    ) -> Result<SavedFiles> {
        let (score, comment, publish) = assessment;
        let path = format!(
            "/d2l/api/le/{}/{course}/dropbox/folders/{folder}/feedback/{}/{}",
            self.le, entry.entity_type, entry.id
        );
        // Establish a feedback draft before attaching files. Never downgrade published feedback.
        let feedback = self.assess_submission(course, folder, entry, score, comment, false)?;
        Ok(save_files_with(
            feedback,
            files,
            publish,
            |file| self.upload_feedback_file(course, &path, file),
            || self.json(&path),
            |feedback| {
                let mut current = entry.clone();
                current.feedback = feedback.clone();
                current.edited_rubrics = None;
                self.assess_submission(course, folder, &current, score, comment, true)
            },
        ))
    }
}

fn save_files_with(
    mut feedback: Value,
    files: &[PathBuf],
    publish: bool,
    mut upload: impl FnMut(&Path) -> Result<()>,
    mut refresh: impl FnMut() -> Result<Value>,
    mut publish_feedback: impl FnMut(&Value) -> Result<Value>,
) -> SavedFiles {
    for (index, file) in files.iter().enumerate() {
        if let Err(error) = upload(file) {
            feedback = refresh().unwrap_or(feedback);
            return SavedFiles {
                feedback,
                remaining: files[index + 1..].to_vec(),
                error: Some(format!(
                    "Feedback was saved, but attaching {} did not complete: {error}. Check the attached files in LearningZone before selecting this file again. Remaining files have not been uploaded.",
                    file.file_name().unwrap_or_default().to_string_lossy()
                )),
            };
        }
    }
    feedback = match refresh() {
        Ok(value) => value,
        Err(error) => {
            return SavedFiles {
                feedback,
                remaining: Vec::new(),
                error: Some(format!(
                    "Files were attached, but feedback could not be refreshed: {error}. Reload before publishing."
                )),
            };
        }
    };
    if publish {
        match publish_feedback(&feedback) {
            Ok(value) => feedback = value,
            Err(error) => {
                return SavedFiles {
                    feedback,
                    remaining: Vec::new(),
                    error: Some(format!(
                        "Files were attached, but publishing feedback did not complete: {error}. Reload and check its status before retrying."
                    )),
                };
            }
        }
    }
    SavedFiles {
        feedback,
        remaining: Vec::new(),
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attachment_failure_preserves_feedback_and_does_not_publish_or_retry() {
        let mut attempted = Vec::new();
        let files = ["first.pdf", "second.pdf", "third.pdf"].map(PathBuf::from);
        let saved = save_files_with(
            serde_json::json!({"IsGraded": false}),
            &files,
            true,
            |path| {
                attempted.push(path.to_owned());
                ensure!(attempted.len() == 1, "timeout");
                Ok(())
            },
            || Ok(serde_json::json!({"IsGraded": false, "Files": [{"FileName": "first.pdf"}]})),
            |_| panic!("Publishing must wait for all files"),
        );
        assert_eq!(attempted, files[..2]);
        assert_eq!(saved.remaining, files[2..]);
        assert_eq!(saved.feedback["Files"][0]["FileName"], "first.pdf");
        assert!(saved.error.is_some());
    }

    #[test]
    fn feedback_publishes_after_all_attachments_finish() {
        let steps = std::cell::RefCell::new(Vec::new());
        let saved = save_files_with(
            serde_json::json!({"IsGraded": false}),
            &["report.pdf".into()],
            true,
            |_| {
                steps.borrow_mut().push("upload");
                Ok(())
            },
            || {
                steps.borrow_mut().push("refresh");
                Ok(serde_json::json!({"IsGraded": false, "Files": [{"FileName": "report.pdf"}]}))
            },
            |current| {
                steps.borrow_mut().push("publish");
                assert!(current["Files"].is_array());
                let mut v = current.clone();
                v["IsGraded"] = Value::Bool(true);
                Ok(v)
            },
        );
        assert_eq!(*steps.borrow(), ["upload", "refresh", "publish"]);
        assert_eq!(saved.feedback["IsGraded"], true);
        assert!(saved.remaining.is_empty() && saved.error.is_none());
    }

    #[test]
    fn upload_locations_keep_credentials_on_learningzone() {
        assert_eq!(upload_target("/d2l/upload/abc123").unwrap().1, "abc123");
        for bad in [
            "https://example.com/d2l/upload/key",
            "//evil.example/d2l/upload/key",
            "http://learningzone.dmu.ac.uk/d2l/upload/key",
            "/other/key",
            "/d2l/upload/",
        ] {
            assert!(upload_target(bad).is_err(), "{bad}");
        }
    }
}

impl crate::RustZone {
    pub fn pick_feedback_files(&mut self, tx: &mut rune::Tx) {
        self.choose_lecturer_attachments(tx);
    }
}

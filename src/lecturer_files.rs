//! Native course resource uploads. Uploaded topics retain their real LearningZone IDs.
use crate::{
    RustZone,
    api::{BASE, Client},
    lecturer_api::Published,
};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    io::{Cursor, Read},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug)]
pub struct ContentFile {
    pub path: PathBuf,
    pub published: Option<Published>,
    pub error: Option<String>,
}
impl ContentFile {
    pub fn pending(&self) -> bool {
        self.published.is_none() && self.error.is_none()
    }
}

pub fn materialize_file(handle: &rune::FileHandle) -> Result<PathBuf> {
    if let Some(path) = handle.path() {
        return Ok(path.to_path_buf());
    }
    let directory = crate::cache::cache_dir().join("lecturer-attachments").join(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
            .to_string(),
    );
    crate::api::private_dir(&directory)?;
    let name = handle
        .name()
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '/' | '\\') {
                '_'
            } else {
                c
            }
        })
        .collect::<String>();
    let path = directory.join(if name.is_empty() || name == "." || name == ".." {
        "attachment"
    } else {
        &name
    });
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let copied = (|| -> Result<()> {
        let mut reader = handle.reader()?.take(128 * 1024 * 1024 + 1);
        let size = std::io::copy(&mut reader, &mut options.open(&path)?)?;
        ensure!(size <= 128 * 1024 * 1024, "Attachment exceeds 128 MiB");
        Ok(())
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(directory);
        return Err(e);
    }
    crate::cache::touch_download(&crate::cache::cache_dir(), &path);
    Ok(path)
}

impl Client {
    pub fn publish_content_file(
        &self,
        course: u64,
        module: u64,
        path: &Path,
        hidden: bool,
    ) -> Result<Published> {
        ensure!(self.is_lecturer(course), "A teaching role is required.");
        let file = std::fs::File::open(path).context("Cannot open course file")?;
        let size = file.metadata()?.len();
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .context("Invalid filename")?;
        let safe_name = name
            .chars()
            .map(|c| {
                if c.is_control() || matches!(c, '"' | '\\' | '/') {
                    '_'
                } else {
                    c
                }
            })
            .collect::<String>();
        let content_path = self.course_content_path(course)?;
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos();
        let boundary = format!("RustZoneResource{nonce}");
        let metadata = json!({"Title": name, "ShortTitle": "", "Type": 1, "TopicType": 1,
            "Url": format!("{}/rustzone-{nonce}-{safe_name}", content_path.trim_end_matches('/')),
            "StartDate": null, "EndDate": null, "DueDate": null, "IsHidden": hidden, "IsLocked": false,
            "OpenAsExternalResource": null, "Description": null, "MajorUpdate": null, "MajorUpdateText": null, "ResetCompletionTracking": null});
        let head = format!("--{boundary}\r\nContent-Type: application/json\r\n\r\n{metadata}\r\n--{boundary}\r\nContent-Disposition: form-data; name=\"\"; filename=\"{safe_name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        let tail = format!("\r\n--{boundary}--\r\n").into_bytes();
        let length = head.len() as u64 + size + tail.len() as u64;
        let mut body = Cursor::new(head)
            .chain(crate::api::ExactReader::new(file, size))
            .chain(Cursor::new(tail));
        let token = self.oauth_token()?;
        let csrf = self.csrf_token()?;
        self.wait_for_rate_limit()?;
        let mut response = self.agent.post(format!("{BASE}/d2l/api/le/{}/{course}/content/modules/{module}/structure/?renameFileIfExists=true", self.le))
            .header("Cookie", &self.cookie).header("Authorization", &format!("Bearer {token}"))
            .header("X-Csrf-Token", csrf.as_str()).header("Origin", crate::instance::origin()).header("Referer", &format!("{BASE}/d2l/home/{course}"))
            .header("Content-Type", &format!("multipart/mixed; boundary={boundary}"))
            .header("Content-Length", &length.to_string()).config()
            .timeout_global(None)
            .timeout_resolve(Some(std::time::Duration::from_secs(45)))
            .timeout_connect(Some(std::time::Duration::from_secs(45)))
            .timeout_per_write(Some(std::time::Duration::from_secs(45)))
            .timeout_recv_response(Some(std::time::Duration::from_secs(90)))
            .timeout_per_read(Some(std::time::Duration::from_secs(45)))
            .build()
            .send(ureq::SendBody::from_reader(&mut body))
            .context("Upload connection failed. Check LearningZone before selecting this file again; it may already have uploaded.")?;
        if matches!(response.status().as_u16(), 401 | 403) {
            self.invalidate_oauth_token(&token);
        }
        self.check_session_status(response.status().as_u16(), &csrf);
        ensure!(
            response.status().is_success(),
            "LearningZone rejected the file upload (HTTP {}).",
            response.status()
        );
        let result: Value = response.body_mut().read_json().context("LearningZone accepted the upload but its response could not be read. Check the module before uploading again.")?;
        let id = result["Id"]
            .as_u64()
            .context("Missing uploaded topic ID. Check the module before uploading again.")?;
        Ok(Published {
            id,
            url: metadata["Url"]
                .as_str()
                .context("Missing uploaded file URL")?
                .to_owned(),
            complete: true,
            message: "File uploaded to LearningZone".into(),
        })
    }
}

impl RustZone {
    pub fn pick_content_files(&mut self, tx: &mut rune::Tx) {
        self.choose_lecturer_attachments(tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn student_uploads_are_rejected_before_file_access_or_requests() {
        let client = Client::test_with_teaching_courses(&[]);
        assert!(
            client
                .publish_content_file(101, 1, Path::new("/nonexistent/file.pdf"), true)
                .unwrap_err()
                .to_string()
                .contains("teaching role")
        );
        assert!(
            client
                .upload_feedback_file(101, "/feedback", Path::new("/nonexistent/file.pdf"))
                .unwrap_err()
                .to_string()
                .contains("teaching role")
        );
    }
}

// Only remove copies created in our timestamp-named staging directories.
// A file handle with an existing path still belongs to the user.
pub(crate) fn discard(path: PathBuf) {
    let Some(dir) = path.parent() else {
        return;
    };
    if dir.parent()
        != Some(
            crate::cache::cache_dir()
                .join("lecturer-attachments")
                .as_path(),
        )
        || !dir
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|s| s.parse::<u128>().is_ok())
    {
        return;
    }
    crate::cache::queue_write(path.clone(), move || {
        if let Some(dir) = path.parent()
            && dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            let _ = std::fs::remove_file(&path);
            let _ = std::fs::remove_dir(dir);
        }
    });
}

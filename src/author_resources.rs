//! Publish the real item first, retaining its ID if a subsequent file upload fails.
use crate::{
    api::{BASE, Client},
    lecturer::{Draft, Kind},
    lecturer_api::Published,
};
use anyhow::{Context, Result, ensure};
use std::{
    io::{Cursor, Read},
    path::Path,
};

fn publish_with_resources(
    draft: &Draft,
    mut create: impl FnMut(&Draft) -> Result<Published>,
    mut upload: impl FnMut(&Published, &Path) -> Result<()>,
    mut finish: impl FnMut(&Published) -> Result<()>,
) -> Result<Published> {
    let mut base = draft.clone();
    base.resources.clear();
    if draft.kind == Kind::Announcement {
        base.hidden = true;
    }
    let mut receipt = create(&base)?;
    let outcome = (|| -> Result<()> {
        for path in &draft.resources {
            upload(&receipt, path)?;
        }
        finish(&receipt)
    })();
    match outcome {
        Ok(()) => {
            receipt.message = format!(
                "{} saved to LearningZone with {} {}.",
                draft.kind.label(),
                draft.resources.len(),
                if draft.resources.len() == 1 {
                    "file"
                } else {
                    "files"
                }
            )
        }
        Err(error) => {
            receipt.complete = false;
            receipt.message = format!(
                "{} was created in LearningZone, but its files did not finish: {error:#}. Open the existing item to check it before uploading again.",
                draft.kind.label()
            );
        }
    }
    Ok(receipt)
}

impl Client {
    pub fn publish_teaching_item(&self, course: u64, draft: &Draft) -> Result<Published> {
        ensure!(
            self.is_lecturer(course),
            "No teaching role was detected for this course."
        );
        crate::lecturer_api::validate(draft)?;
        if draft.resources.is_empty() {
            return self.publish_teaching_item_base(course, draft);
        }
        ensure!(
            matches!(draft.kind, Kind::Module | Kind::Lesson | Kind::Announcement),
            "This item does not support file attachments through LearningZone's API."
        );
        for path in &draft.resources {
            std::fs::File::open(path)
                .with_context(|| format!("Cannot read attachment {}", path.display()))?;
        }
        publish_with_resources(
            draft,
            |base| self.publish_teaching_item_base(course, base),
            |receipt, path| {
                if draft.kind == Kind::Announcement {
                    self.attach_news_file(course, receipt.id, path)
                } else {
                    let module = if draft.kind == Kind::Module {
                        receipt.id
                    } else {
                        draft.module_id.context("Choose a module for these files")?
                    };
                    self.publish_content_file(course, module, path, draft.hidden)
                        .map(|_| ())
                }
            },
            |receipt| {
                if draft.kind == Kind::Announcement && !draft.hidden {
                    self.author_request(
                        course,
                        "POST",
                        &format!(
                            "/d2l/api/le/{}/{course}/news/{}/publish",
                            self.le, receipt.id
                        ),
                        "application/json",
                        Vec::new(),
                    )?;
                }
                Ok(())
            },
        )
    }

    fn attach_news_file(&self, course: u64, item: u64, path: &Path) -> Result<()> {
        let file = std::fs::File::open(path)?;
        let length = file.metadata()?.len();
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .context("Invalid filename")?;
        let safe = name
            .chars()
            .map(|c| {
                if c.is_control() || matches!(c, '"' | '\\') {
                    '_'
                } else {
                    c
                }
            })
            .collect::<String>();
        let boundary = format!(
            "RustZoneNews{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        let head = format!("--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{safe}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
        let tail = format!("\r\n--{boundary}--\r\n").into_bytes();
        let total = head.len() as u64 + length + tail.len() as u64;
        let mut body = Cursor::new(head)
            .chain(crate::api::ExactReader::new(file, length))
            .chain(Cursor::new(tail));
        let token = self.oauth_token()?;
        let csrf = self.csrf_token()?;
        self.wait_for_rate_limit()?;
        let response = self
            .agent
            .post(format!(
                "{BASE}/d2l/api/le/{}/{course}/news/{item}/attachments/",
                self.le
            ))
            .header("Authorization", &format!("Bearer {token}"))
            .header("Cookie", &self.cookie)
            .header("X-Csrf-Token", csrf.as_str())
            .header("Origin", crate::instance::origin())
            .header("Referer", &format!("{BASE}/d2l/home/{course}"))
            .header(
                "Content-Type",
                &format!("multipart/form-data; boundary={boundary}"),
            )
            .header("Content-Length", &total.to_string())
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
            response.status().is_success(),
            "LearningZone rejected an announcement attachment (HTTP {})",
            response.status()
        );
        crate::api::drain(response);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn draft() -> Draft {
        let mut studio = crate::lecturer::Studio::default();
        studio.kind = Kind::Announcement;
        studio.title = rune::TextEdit::new("News");
        studio.body = rune::TextEdit::new("Read the attachments");
        studio.resources = vec!["first.pdf".into(), "second.pdf".into()];
        studio.draft()
    }
    fn receipt() -> Published {
        Published {
            id: 42,
            url: "/news/42".into(),
            complete: true,
            message: String::new(),
        }
    }
    #[test]
    fn news_is_published_only_after_all_files_are_attached() {
        let calls = std::cell::RefCell::new(Vec::new());
        let result = publish_with_resources(
            &draft(),
            |base| {
                assert!(base.hidden && base.resources.is_empty());
                calls.borrow_mut().push("create");
                Ok(receipt())
            },
            |_, _| {
                calls.borrow_mut().push("upload");
                Ok(())
            },
            |_| {
                calls.borrow_mut().push("publish");
                Ok(())
            },
        )
        .unwrap();
        assert!(result.complete);
        assert_eq!(*calls.borrow(), ["create", "upload", "upload", "publish"]);
    }
    #[test]
    fn failed_attachment_retains_the_created_item_and_stops_before_publishing() {
        let mut uploads = 0;
        let result = publish_with_resources(
            &draft(),
            |_| Ok(receipt()),
            |_, _| {
                uploads += 1;
                anyhow::bail!("connection failed")
            },
            |_| panic!("must not publish incomplete announcement"),
        )
        .unwrap();
        assert!(!result.complete);
        assert_eq!(result.id, 42);
        assert_eq!(result.url, "/news/42");
        assert_eq!(uploads, 1);
    }
}

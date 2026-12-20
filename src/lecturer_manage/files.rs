use super::*;

impl RustZone {
    pub fn download_all_submissions(&self) {
        let m = &self.lecturer.manage;
        let (Some(client), Some(folder)) = (self.client.clone(), m.folder.as_ref()) else {
            return;
        };
        let course = self.lecturer.course_id;
        let id = folder.id;
        let entries = m.entries.clone();
        self.spawn_bulk(move |tx, waker| {
            let result = client.save_submissions(course, id, &entries);
            let _ = tx.send_blocking(crate::AppMsg::Toast(
                result.unwrap_or_else(|e| format!("Download failed: {e}")),
            ));
            if let Some(w) = waker {
                w()
            }
        });
    }
}

impl Client {
    fn save_submissions(
        &self,
        course: u64,
        folder: u64,
        entries: &[MarkingEntry],
    ) -> Result<String> {
        self.require_teaching(course)?;
        let base = crate::cache::downloads_dir();
        std::fs::create_dir_all(&base)?;
        let dir = base.join(format!(
            "Submissions-{course}-{folder}-{}",
            crate::api::now_unix_secs()
        ));
        std::fs::create_dir(&dir)?;
        crate::api::private_dir(&dir)?;
        let mut saved = 0usize;
        let mut download_jobs: Vec<(String, std::path::PathBuf)> = Vec::new();
        for entry in entries {
            for sub in &entry.submissions {
                let prefix = format!(
                    "{}-{}",
                    crate::cache::sanitize_name(&entry.name, "Student", 60),
                    sub.id
                );
                if !sub.comment_text.is_empty() {
                    std::fs::write(dir.join(format!("{prefix}-comment.txt")), &sub.comment_text)?;
                    saved += 1;
                }
                for file in &sub.files {
                    let url = self.submission_file_url(course, folder, sub.id, file.file_id);
                    let target = dir.join(format!(
                        "{prefix}-{}-{}",
                        file.file_id,
                        crate::cache::sanitize_name(&file.file_name, "file", 100)
                    ));
                    download_jobs.push((url, target));
                }
            }
        }
        let saved_atomic = std::sync::atomic::AtomicUsize::new(saved);
        let failed_atomic = std::sync::atomic::AtomicUsize::new(0);
        let next = std::sync::atomic::AtomicUsize::new(0);
        let workers = download_jobs.len().min(6);
        std::thread::scope(|scope| {
            for _ in 0..workers {
                scope.spawn(|| {
                    loop {
                        let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some((url, target)) = download_jobs.get(idx) else {
                            break;
                        };
                        if self
                            .download_url_to_with_progress(url, target, 0o600, false, |_, _| {})
                            .is_ok()
                        {
                            saved_atomic.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        } else {
                            failed_atomic.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        }
                    }
                });
            }
        });
        let saved = saved_atomic.load(std::sync::atomic::Ordering::Relaxed);
        let failed = failed_atomic.load(std::sync::atomic::Ordering::Relaxed);
        Ok(format!(
            "Saved {saved} files to {}. {failed} failed.",
            dir.display()
        ))
    }
}

impl RustZone {
    pub fn move_content(&mut self, first: bool) {
        let m = &self.lecturer.manage;
        let Some(item) = m
            .selected
            .as_ref()
            .filter(|i| matches!(i.kind, Kind::Lesson | Kind::Module))
        else {
            return;
        };
        let id = item.id;
        let position = if first { "first" } else { "last" };
        self.run_lecturer_management(true, move |client, course| {
            client.require_teaching(course)?;
            let path = format!(
                "/d2l/api/le/{}/{course}/content/order/objectId/{id}?position={position}",
                client.le
            );
            client.author_request(course, "POST", &path, "application/json", vec![])?;
            Ok(ManageData::ContentAction(format!(
                "Moved to {position} position."
            )))
        });
    }

    pub fn choose_replacement(&mut self, tx: &mut rune::Tx) {
        let course = self.lecturer.course_id;
        let Some(item) = self.lecturer.manage.selected.as_ref() else {
            return;
        };
        let id = item.id;
        tx.pick_files(
            rune::FileDialogOptions::default(),
            move |s: &mut RustZone, res, _| {
                let Ok(Some(handles)) = res else { return };
                let m = &mut s.lecturer.manage;
                if s.lecturer.course_id != course
                    || m.selected
                        .as_ref()
                        .is_none_or(|i| i.id != id || i.kind != Kind::Lesson)
                {
                    return;
                }
                if handles.len() != 1 {
                    m.error = Some("Choose a single replacement file.".into());
                    return;
                }
                s.bulk_result(
                    move || crate::lecturer_files::materialize_file(&handles[0]),
                    move |s, result| {
                        let m = &mut s.lecturer.manage;
                        if s.lecturer.course_id != course
                            || m.selected
                                .as_ref()
                                .is_none_or(|i| i.id != id || i.kind != Kind::Lesson)
                        {
                            return;
                        }
                        match result {
                            Ok(path) => {
                                if let Some(old) = m.replacement.replace(path) {
                                    crate::lecturer_files::discard(old);
                                }
                            }
                            Err(e) => m.error = Some(e.to_string()),
                        }
                    },
                );
            },
        );
    }

    pub fn replace_lesson(&mut self) {
        let m = &mut self.lecturer.manage;
        let Some(item) = m.selected.as_ref().filter(|i| i.kind == Kind::Lesson) else {
            return;
        };
        let id = item.id;
        let Some(path) = m.replacement.take() else {
            return;
        };
        self.run_lecturer_management(true, move |client, course| {
            use std::io::Read as _;
            client.require_teaching(course)?;
            let name = path
                .file_name()
                .and_then(|v| v.to_str())
                .context("Invalid file name")?;
            ensure!(
                !name.contains(['"', '\\', '\r', '\n']),
                "Rename this file before uploading."
            );
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos();
            let boundary = format!("RustZone{nonce}");
            let header = format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n"
            )
            .into_bytes();
            let trailer = format!("\r\n--{boundary}--\r\n").into_bytes();
            let file = std::fs::File::open(&path)?;
            ensure!(
                file.metadata()?.len() <= 128 * 1024 * 1024,
                "The replacement file exceeds 128 MiB."
            );
            let mut stream = std::io::Cursor::new(header)
                .chain(std::io::BufReader::new(file))
                .chain(std::io::Cursor::new(trailer));
            client.author_put_stream(
                course,
                &format!("/d2l/api/le/{}/{course}/content/topics/{id}/file", client.le),
                &format!("multipart/form-data; boundary={boundary}"),
                &mut stream,
            )?;
            crate::lecturer_files::discard(path);
            Ok(ManageData::ContentAction("Lesson file replaced.".into()))
        });
    }
}

//! What to look at before handing work in: empty files, types LearningZone won't take, work
//! that was already sent, and dates that have passed. It warns, but never blocks.
use crate::{
    AppMsg, ContentPreview, RustZone,
    api::{self, AssignmentDetail, Client, SubmissionFile, SubmissionRecord},
    cache,
    receipts::{Arrival, Receipt, hash_file},
    theme::palette,
    ui::{font_ui, icon, r_md, rgb, tint},
    views::assignment::assignment_date,
};
use rune::{El, col, row, text};
use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

/// Bigger ones are not downloaded only to compare them.
const COMPARE_LIMIT: u64 = 50 * 1024 * 1024;

/// What is known about an attached file, so that drawing never touches the disk.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileFacts {
    /// `None` if it can't be read any more.
    pub size: Option<u64>,
    modified: Option<SystemTime>,
    /// Exactly a file of the last submission.
    pub sent_before: bool,
    /// Still being looked at for the first time, so there is nothing to say about it.
    unread: bool,
    /// The submission it was compared with, or is being compared with.
    against: Option<u64>,
}

impl FileFacts {
    fn read(path: &Path) -> Self {
        let meta = fs::metadata(path).ok();
        Self {
            size: meta.as_ref().map(fs::Metadata::len),
            modified: meta.and_then(|m| m.modified().ok()),
            ..Default::default()
        }
    }

    /// Whether the file has not been edited in between.
    fn same_file(&self, other: &Self) -> bool {
        !self.unread && !other.unread && (self.size, self.modified) == (other.size, other.modified)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Warning {
    glyph: &'static str,
    pub text: String,
}

fn name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned())
}

/// The extensions an assignment takes, or `None` if any will do or the list isn't known.
fn extensions(allowed: &str) -> Option<Vec<String>> {
    if allowed == "PDF only" {
        return Some(vec!["pdf".into()]);
    }
    let list: Vec<_> = allowed
        .split([',', ' '])
        .filter(|part| !part.is_empty())
        .collect();
    // Lecturers' own lists are extensions like ".zip". Other rules are only names.
    let known = !list.is_empty() && list.iter().all(|part| part.starts_with('.'));
    known.then(|| {
        list.iter()
            .map(|part| part.trim_start_matches('.').to_lowercase())
            .collect()
    })
}

/// Compares the end of the name, as a type can have two parts, such as "tar.gz".
fn has_extension(name: &str, allowed: &[String]) -> bool {
    let name = name.to_lowercase();
    allowed.iter().any(|kind| {
        name.strip_suffix(kind.as_str())
            .is_some_and(|rest| rest.len() > 1 && rest.ends_with('.'))
    })
}

fn latest(detail: &AssignmentDetail) -> Option<&SubmissionRecord> {
    let date = |s: &SubmissionRecord| s.submission_date.as_deref().and_then(api::parse_iso_unix);
    detail.submissions.iter().max_by_key(|s| (date(s), s.id))
}

/// Everything worth a look, worst first.
fn warnings(detail: &AssignmentDetail, files: &[(&Path, FileFacts)], now: i64) -> Vec<Warning> {
    if files.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut warn = |glyph, text| out.push(Warning { glyph, text });
    let passed = |date: &Option<String>| {
        let date = date.as_deref()?;
        (api::parse_iso_unix(date)? <= now).then(|| assignment_date(date))
    };
    if let Some(date) = passed(&detail.end_date) {
        warn(
            "lock",
            format!("This closed on {date}, so it may be refused"),
        );
    } else if let Some(date) = passed(&detail.due_date) {
        warn("clock", format!("This will be late. It was due {date}"));
    }
    if detail.submissions_rule == api::ONE_SUBMISSION && !detail.submissions.is_empty() {
        warn(
            "lock",
            "Only one submission is allowed, and you've made it".into(),
        );
    }
    let allowed = extensions(&detail.allowed_files);
    for (path, facts) in files {
        let name = name(path);
        match facts.size {
            _ if facts.unread => {}
            None => warn("missed", format!("{name} can't be found any more")),
            Some(0) => warn("missed", format!("{name} is empty")),
            _ => {}
        }
        if let Some(allowed) = &allowed
            && !has_extension(&name, allowed)
        {
            let types = allowed.iter().map(|a| a.to_uppercase());
            let types = types.collect::<Vec<_>>().join(", ");
            warn(
                "missed",
                format!("{name} isn't an accepted type. Use {types}"),
            );
        }
    }
    // Sending some files again next to a changed one is normal.
    if files.iter().all(|(_, facts)| facts.sent_before) {
        warn(
            "copy",
            if files.len() == 1 {
                "This is exactly the file you sent last time".into()
            } else {
                "These are exactly the files you sent last time".into()
            },
        );
    }
    out
}

/// Whether `path` is the same as a file in the last submission.
pub(crate) fn sent_before(
    client: Option<&Client>,
    ids: (u64, u64),
    record: &SubmissionRecord,
    receipt: Option<&Receipt>,
    path: &Path,
) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    let same_size = |f: &&SubmissionFile| f.size == meta.len() && f.size > 0;
    let candidates: Vec<_> = record.files.iter().filter(same_size).collect();
    if candidates.is_empty() {
        return false;
    }
    let Ok((_, ours)) = hash_file(path) else {
        return false;
    };
    if let Some(receipt) = receipt {
        let arrived = receipt.sent.iter().zip(&receipt.arrivals);
        return arrived
            .filter(|(_, arrival)| **arrival == Arrival::Same)
            .any(|(file, _)| file.sha256 == ours);
    }
    let Some(client) = client.filter(|_| meta.len() <= COMPARE_LIMIT) else {
        return false;
    };
    // Not from or into the cache, where a sign-in page could stand in for a web page later.
    let target = cache::unique_temp_path(&client.cache.join("compare"));
    let same = candidates.into_iter().any(|file| {
        client
            .download_submitted((ids.0, ids.1, record.id), file, &target, COMPARE_LIMIT)
            .is_ok_and(|saved| saved && hash_file(&target).is_ok_and(|(_, theirs)| theirs == ours))
    });
    let _ = fs::remove_file(target);
    same
}

impl RustZone {
    fn upload_facts(&self, folder: u64, path: &Path) -> Option<&FileFacts> {
        self.upload_facts.get(&(folder, path.to_owned()))
    }

    pub(crate) fn submission_warnings(
        &self,
        detail: &AssignmentDetail,
        files: &[PathBuf],
    ) -> Vec<Warning> {
        let unknown = || FileFacts {
            unread: true,
            ..Default::default()
        };
        let files: Vec<_> = files
            .iter()
            .map(|path| {
                let facts = self.upload_facts(detail.id, path).cloned();
                (path.as_path(), facts.unwrap_or_else(unknown))
            })
            .collect();
        warnings(detail, &files, api::now_unix_secs())
    }

    /// Looks at the attached files again as they are sent. This reads their sizes at once, as
    /// the answer decides whether this press sends them. `true` if that brought up something that the
    /// learner has not been shown, so that sending can wait for another press.
    pub(crate) fn recheck_uploads(&mut self, detail: &AssignmentDetail, files: &[PathBuf]) -> bool {
        if self.is_demo_scene {
            return false;
        }
        let shown = self.submission_warnings(detail, files);
        for path in files {
            let facts = FileFacts::read(path);
            // An edited file is no longer the one that was compared.
            let old = self.upload_facts(detail.id, path);
            if !old.is_some_and(|old| old.same_file(&facts)) {
                self.upload_facts.insert((detail.id, path.clone()), facts);
            }
        }
        let now = self.submission_warnings(detail, files);
        now.iter().any(|warning| !shown.contains(warning))
    }

    /// Checks files that were just attached to an assignment, on its page or in the preview.
    pub(crate) fn check_uploads(&mut self, course_id: u64, folder_id: u64) {
        let page = self.assignment.as_ref();
        let page = page.and_then(|a| Some((a.detail.as_ref()?, &a.selected_files)));
        let previews = self.content_previews.values().filter_map(|p| match p {
            ContentPreview::Assignment { detail, submit, .. } => {
                Some((detail.as_ref(), &submit.selected_files))
            }
            _ => None,
        });
        let ours = page
            .into_iter()
            .chain(previews)
            .filter(|(d, _)| (d.course_id, d.id) == (course_id, folder_id));
        let mut detail = None;
        let mut files = HashSet::new();
        for (found, selected) in ours {
            detail.get_or_insert_with(|| found.clone());
            files.extend(selected.iter().cloned());
        }
        let Some(detail) = detail else { return };
        if self.is_demo_scene {
            return;
        }
        let record = latest(&detail).cloned();
        let against = record.as_ref().map(|r| r.id);
        // What is known already, for files that were compared or are being compared.
        let files: Vec<(PathBuf, Option<FileFacts>)> = files
            .into_iter()
            .map(|path| {
                let unread = || FileFacts {
                    unread: true,
                    ..Default::default()
                };
                let key = (folder_id, path.clone());
                let facts = self.upload_facts.entry(key).or_insert_with(unread);
                let known = (facts.against == against && against.is_some()).then(|| facts.clone());
                if known.is_none() {
                    // That was about an older submission.
                    facts.sent_before = false;
                }
                facts.against = against;
                (path, known)
            })
            .collect();
        let receipt = self
            .receipts
            .iter()
            .find(|r| r.is_checked() && r.folder_id == folder_id)
            .filter(|r| r.submission_id == against)
            .cloned();
        let client = self.client.clone();
        self.spawn_dedicated(move |tx, waker| {
            let client = client.as_ref();
            let send = |path: &Path, facts: &FileFacts| {
                let _ = tx.send_blocking(AppMsg::UploadChecked {
                    folder_id,
                    path: path.to_owned(),
                    facts: facts.clone(),
                });
                if let Some(w) = &waker {
                    w();
                }
            };
            let mut compare = Vec::new();
            for (path, known) in files {
                let facts = FileFacts {
                    against,
                    ..FileFacts::read(&path)
                };
                // One that is still unread has a check of its own on its way.
                if known.is_none_or(|known| !known.unread && !known.same_file(&facts)) {
                    send(&path, &facts);
                    compare.push((path, facts));
                }
            }
            let Some(record) = record else { return };
            for (path, facts) in compare {
                let ids = (course_id, folder_id);
                if sent_before(client, ids, &record, receipt.as_ref(), &path)
                    // It may have been edited while it was compared.
                    && FileFacts::read(&path).same_file(&facts)
                {
                    let sent_before = true;
                    send(
                        &path,
                        &FileFacts {
                            sent_before,
                            ..facts
                        },
                    );
                }
            }
        });
    }

    /// Takes in what a check found, unless the file it looked at has been edited since.
    pub(crate) fn note_upload(&mut self, folder_id: u64, path: PathBuf, facts: FileFacts) {
        let known = self.upload_facts.entry((folder_id, path)).or_default();
        if known.same_file(&facts) {
            known.sent_before |= facts.sent_before;
            known.against = facts.against;
        } else if !facts.sent_before {
            *known = facts;
        }
    }
}

/// The list above the submit button.
pub(crate) fn warning_list(key: &str, warnings: &[Warning]) -> Option<El> {
    if warnings.is_empty() {
        return None;
    }
    let p = palette();
    let mut list = col()
        .key(key)
        .role("alert")
        .w_full()
        .gap(8.)
        .padding(11.)
        .radius(r_md())
        .continuous_corners()
        .fill(tint(p.yellow, 0x16));
    for warning in warnings {
        list = list.child(
            row()
                .w_full()
                .items_start()
                .gap(9.)
                .child(icon(warning.glyph, 15., rgb(p.yellow)).shrink_by(0.))
                .child(
                    text(crate::ui::breakable_name(&warning.text))
                        .font(font_ui(12.5, 500.))
                        .color(rgb(p.foreground))
                        .w(0.)
                        .grow(1.)
                        .min_w(0.)
                        .wrap(),
                ),
        );
    }
    Some(list)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_798_000_000;

    fn facts(size: u64) -> FileFacts {
        FileFacts {
            size: Some(size),
            ..Default::default()
        }
    }

    fn said(detail: &AssignmentDetail, files: &[(&str, FileFacts)]) -> Vec<String> {
        let files: Vec<_> = files
            .iter()
            .map(|(p, f)| (Path::new(*p), f.clone()))
            .collect();
        warnings(detail, &files, NOW)
            .into_iter()
            .map(|w| w.text)
            .collect()
    }

    #[test]
    fn good_work_has_no_warnings() {
        let mut detail = AssignmentDetail {
            due_date: Some(api::utc_iso(NOW + 60)),
            ..Default::default()
        };
        for allowed in [
            "",
            "No restrictions",
            "Annotatable files",
            "PDF only",
            ".pdf, .ZIP",
        ] {
            detail.allowed_files = allowed.into();
            assert!(
                said(&detail, &[("work.PDF", facts(9))]).is_empty(),
                "{allowed}"
            );
        }
        assert!(said(&detail, &[]).is_empty());
    }

    #[test]
    fn wrong_files_and_passed_dates_are_pointed_out() {
        let mut detail = AssignmentDetail {
            allowed_files: ".zip, .scala".into(),
            due_date: Some(api::utc_iso(NOW - 60)),
            ..Default::default()
        };
        let all = said(
            &detail,
            &[("a/work.docx", facts(0)), ("Main.scala", facts(4))],
        );
        assert_eq!(all.len(), 3, "{all:?}");
        assert!(all[0].starts_with("This will be late"));
        assert_eq!(all[1], "work.docx is empty");
        assert_eq!(all[2], "work.docx isn't an accepted type. Use ZIP, SCALA");
        // Closed says more than late.
        detail.end_date = Some(api::utc_iso(NOW - 30));
        let all = said(&detail, &[("a.zip", FileFacts::default())]);
        assert_eq!(all.len(), 2);
        assert!(all[0].starts_with("This closed on"));
        assert_eq!(all[1], "a.zip can't be found any more");
    }

    #[test]
    fn the_same_work_again_is_pointed_out_only_if_nothing_changed() {
        let detail = AssignmentDetail::default();
        let old = FileFacts {
            sent_before: true,
            ..facts(5)
        };
        assert_eq!(said(&detail, &[("a.pdf", old.clone())]).len(), 1);
        assert!(said(&detail, &[("a.pdf", old), ("b.pdf", facts(5))]).is_empty());
    }

    #[test]
    fn a_type_can_have_two_parts() {
        let allowed = extensions(".tar.gz, .pdf").unwrap();
        assert!(has_extension("Work.TAR.GZ", &allowed) && has_extension("a.b.pdf", &allowed));
        for name in ["work.gz", "worktar.gz", "pdf", ".pdf", "a.pdf.zip"] {
            assert!(!has_extension(name, &allowed), "{name}");
        }
    }

    #[test]
    fn a_file_edited_during_its_check_is_not_taken_for_the_old_one() {
        let mut rt = crate::assignment_submission_tests::runtime();
        let s = &mut rt.state;
        let at = |seconds| FileFacts {
            modified: Some(SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds)),
            against: Some(7),
            ..facts(5)
        };
        let sent = |facts: FileFacts| FileFacts {
            sent_before: true,
            ..facts
        };
        let path = PathBuf::from("/tmp/work.pdf");
        s.note_upload(1, path.clone(), at(1));
        s.note_upload(1, path.clone(), sent(at(1)));
        assert!(s.upload_facts[&(1, path.clone())].sent_before);
        s.note_upload(1, path.clone(), at(2));
        assert!(!s.upload_facts[&(1, path.clone())].sent_before);
        s.note_upload(1, path.clone(), sent(at(1)));
        assert!(!s.upload_facts[&(1, path)].sent_before);
    }

    #[test]
    fn content_is_compared_with_the_last_submission() {
        let path = std::env::temp_dir().join(format!("rustzone-same-{}", std::process::id()));
        fs::write(&path, "abc").unwrap();
        let record = SubmissionRecord {
            id: 7,
            files: vec![SubmissionFile {
                size: 3,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut receipt = Receipt {
            sent: vec![crate::receipts::SentFile {
                sha256: hash_file(&path).unwrap().1,
                ..Default::default()
            }],
            arrivals: vec![Arrival::Same],
            ..Default::default()
        };
        let same = |receipt: &Receipt| sent_before(None, (1, 2), &record, Some(receipt), &path);
        assert!(same(&receipt));
        receipt.sent[0].sha256 = "other".into();
        assert!(!same(&receipt));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_warning_shows_before_sending_and_a_new_one_stops_it_once() {
        let path = std::env::temp_dir().join(format!("rustzone-warn-{}.docx", std::process::id()));
        fs::write(&path, "abc").unwrap();
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 1400.), 1.);
        rt.update(|s, _| {
            s.is_demo_scene = false;
            let a = s.assignment.as_mut().unwrap();
            a.submitting = false;
            a.selected_files = vec![path.clone()];
            a.detail.as_mut().unwrap().allowed_files = "PDF only".into();
            s.check_uploads(101, 42);
        });
        // The files are read in the background.
        for _ in 0..200 {
            rt.update(|s, tx| {
                s.poll(0., tx);
            });
            if rt.state.upload_facts.values().all(|f| !f.unread) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        rt.frame(0.);
        rt.frame(1.);
        assert!(rt.find("assign/warnings").is_some());
        let detail = rt
            .state
            .assignment
            .as_ref()
            .unwrap()
            .detail
            .clone()
            .unwrap();
        let files = [path.clone()];
        // It was shown, so sending goes ahead.
        assert!(!rt.state.recheck_uploads(&detail, &files));
        fs::write(&path, "").unwrap();
        assert!(rt.state.recheck_uploads(&detail, &files));
        assert!(!rt.state.recheck_uploads(&detail, &files));
        fs::remove_file(path).unwrap();
    }
}

//! Proof that handed-in work arrived. Every file is hashed as it is sent, then downloaded back
//! from LearningZone and compared. The copy is kept with the submission's ID and time.
use crate::{
    AppMsg, RustZone, Waker,
    api::{self, AssignmentDetail, Client, SubmissionRecord},
    cache,
    motion::MotionExt as _,
    platform,
    theme::palette,
    ui::{font_ui, icon, icon_button, rgb, tint},
};
use anyhow::{Context, Result, bail};
use rune::{El, row, text};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

/// Waits before looking for a new submission, which can take a moment to be listed.
const LOOKS: [u64; 4] = [0, 4, 12, 30];

/// A file exactly as it went out.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct SentFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub enum Arrival {
    Same,
    Different,
    Missing,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Receipt {
    pub course_id: u64,
    pub folder_id: u64,
    pub course: String,
    pub assignment: String,
    pub sent_at: i64,
    pub sent: Vec<SentFile>,
    /// Submissions that were there before this one.
    pub known: Vec<u64>,
    pub submission_id: Option<u64>,
    /// LearningZone's own time for the submission.
    pub submitted: Option<String>,
    pub checked_at: Option<i64>,
    /// How each sent file arrived, once checked.
    pub arrivals: Vec<Arrival>,
    #[serde(skip)]
    pub dir: PathBuf,
}

struct Received {
    name: String,
    /// Empty for a file too big to be one that was sent, which is not downloaded.
    sha256: String,
}

/// A name that no other file in the folder has, also where capitals don't count.
fn free_name(name: &str, taken: &[String]) -> String {
    let used = |name: &str| {
        taken
            .iter()
            .any(|t| t.to_lowercase() == name.to_lowercase())
    };
    if !used(name) {
        return name.to_owned();
    }
    (2..)
        .map(|n| format!("{n} {name}"))
        .find(|name| !used(name))
        .expect("an unused number")
}

pub(crate) fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn hash_file(path: &Path) -> Result<(u64, String)> {
    let mut file = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut size = 0;
    let mut buf = vec![0; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            return Ok((size, hex(&hasher.finalize())));
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
}

/// Pairs files by content first, so a renamed one still counts and equal names can't mix.
fn compare(sent: &[SentFile], received: &[Received]) -> Vec<Arrival> {
    let mut left: Vec<&Received> = received.iter().collect();
    let mut out = vec![Arrival::Missing; sent.len()];
    for (file, arrival) in sent.iter().zip(&mut out) {
        if let Some(ix) = left.iter().position(|r| r.sha256 == file.sha256) {
            left.swap_remove(ix);
            *arrival = Arrival::Same;
        }
    }
    for (file, arrival) in sent.iter().zip(&mut out) {
        if *arrival == Arrival::Missing
            && let Some(ix) = left.iter().position(|r| r.name == file.name)
        {
            left.swap_remove(ix);
            *arrival = Arrival::Different;
        }
    }
    out
}

fn root() -> PathBuf {
    cache::state_dir().join("submissions")
}

/// The receipts kept for one assignment.
fn load(root: &Path, course_id: u64, folder_id: u64) -> Vec<Receipt> {
    let entries = fs::read_dir(root).into_iter().flatten().flatten();
    entries
        .filter_map(|entry| {
            let dir = entry.path();
            let bytes = fs::read(dir.join("receipt.json")).ok()?;
            let receipt: Receipt = serde_json::from_slice(&bytes).ok()?;
            Some(Receipt { dir, ..receipt })
        })
        .filter(|r| r.course_id == course_id && r.folder_id == folder_id)
        .collect()
}

impl Receipt {
    fn new(root: &Path, course: String, detail: &AssignmentDetail) -> Self {
        let sent_at = api::now_unix_secs();
        let name = cache::sanitize_name(&detail.name, "Assignment", 80);
        Self {
            course_id: detail.course_id,
            folder_id: detail.id,
            course,
            assignment: detail.name.clone(),
            known: detail.submissions.iter().map(|s| s.id).collect(),
            dir: root.join(format!("{name} {}-{sent_at}", detail.id)),
            sent_at,
            ..Default::default()
        }
    }

    pub fn is_checked(&self) -> bool {
        self.checked_at.is_some()
    }

    /// The submission this is for, or `None` while LearningZone does not list it.
    fn record<'a>(&self, detail: &'a AssignmentDetail) -> Option<&'a SubmissionRecord> {
        if (detail.course_id, detail.id) != (self.course_id, self.folder_id) {
            return None;
        }
        if let Some(id) = self.submission_id {
            return detail.submissions.iter().find(|s| s.id == id);
        }
        let away = |s: &SubmissionRecord| {
            let date = s.submission_date.as_deref().and_then(api::parse_iso_unix);
            date.map(|at| (at - self.sent_at).abs())
        };
        detail
            .submissions
            .iter()
            .filter(|s| s.id != 0 && !self.known.contains(&s.id))
            // The earlier ones are unknown if they could not be loaded before sending.
            .filter(|s| away(s).is_none_or(|seconds| seconds < 24 * 3600))
            .filter_map(|s| {
                let named =
                    |f: &api::SubmissionFile| self.sent.iter().any(|w| w.name == f.file_name);
                // LearningZone can rename a file. Its content decides once it is downloaded.
                let sized = |f: &api::SubmissionFile| {
                    f.size > 0 && self.sent.iter().any(|w| w.size == f.size)
                };
                let renamed = !s.files.iter().any(named);
                (!renamed || s.files.iter().any(sized)).then_some((renamed, s))
            })
            .min_by_key(|(renamed, s)| (*renamed, away(s).unwrap_or(0), std::cmp::Reverse(s.id)))
            .map(|(_, s)| s)
    }

    /// Something for a person to read, next to the files.
    fn summary(&self) -> String {
        let mut out = format!(
            "Submission receipt\n\nCourse: {}\nAssignment: {}\n",
            self.course, self.assignment
        );
        let mut line = |label: &str, value: String| out.push_str(&format!("{label}: {value}\n"));
        if let Some(id) = self.submission_id {
            line("Submission ID", id.to_string());
        }
        if let Some(at) = &self.submitted {
            line("Submitted, by LearningZone's clock", at.clone());
        }
        line("Sent, by this computer's clock", api::utc_iso(self.sent_at));
        if let Some(at) = self.checked_at {
            line("Downloaded back and compared", api::utc_iso(at));
        }
        for (ix, file) in self.sent.iter().enumerate() {
            let arrival = match self.arrivals.get(ix) {
                Some(Arrival::Same) => "LearningZone has exactly this file",
                Some(Arrival::Different) => "LearningZone has a different file under this name",
                Some(Arrival::Missing) => "LearningZone does not have this file",
                None => "Not compared yet",
            };
            out.push_str(&format!(
                "\n{}\n  {} bytes\n  SHA-256 {}\n  {arrival}\n",
                file.name, file.size, file.sha256
            ));
        }
        out.push_str("\nThe files folder holds what LearningZone sent back.\n");
        out
    }

    fn save(&self) -> Result<()> {
        api::private_dir(&self.dir)?;
        cache::write_atomic(&self.dir.join("Receipt.txt"), |file| {
            Ok(file.write_all(self.summary().as_bytes())?)
        })?;
        cache::write_json_atomic(&self.dir.join("receipt.json"), self)
    }

    /// Downloads what LearningZone has for `record`.
    fn receive(&self, client: &Client, record: &SubmissionRecord) -> Result<Vec<Received>> {
        let dir = self.dir.join("files");
        api::private_dir(&dir)?;
        let mut names: Vec<String> = Vec::new();
        let mut out = Vec::new();
        let biggest = self.sent.iter().map(|f| f.size).max().unwrap_or(u64::MAX);
        for file in &record.files {
            let saved = cache::sanitize_name(&file.file_name, "file", 140);
            let saved = free_name(&saved, &names);
            let path = dir.join(&saved);
            names.push(saved);
            let ids = (self.course_id, self.folder_id, record.id);
            let sha256 = if client.download_submitted(ids, file, &path, biggest)? {
                let (size, sha256) = hash_file(&path)?;
                // A cut download or a sign-in page says nothing about what LearningZone has.
                if file.size != 0 && size != file.size {
                    let _ = fs::remove_file(&path);
                    bail!("Incomplete download of {}", file.file_name);
                }
                sha256
            } else {
                String::new()
            };
            out.push(Received {
                name: file.file_name.clone(),
                sha256,
            });
        }
        Ok(out)
    }

    /// Compares what was sent with what arrived. `false` if it is not listed yet.
    fn check(&mut self, client: &Client, detail: &AssignmentDetail) -> Result<bool> {
        let Some(record) = self.record(detail) else {
            return Ok(false);
        };
        let same = |arrivals: &[Arrival]| arrivals.iter().all(|a| *a == Arrival::Same);
        let mut arrivals = compare(&self.sent, &self.receive(client, record)?);
        if !same(&arrivals) {
            // Worrying enough to be sure of.
            arrivals = compare(&self.sent, &self.receive(client, record)?);
        }
        self.submission_id = Some(record.id);
        self.submitted.clone_from(&record.submission_date);
        self.arrivals = arrivals;
        self.checked_at = Some(api::now_unix_secs());
        self.save()?;
        Ok(true)
    }

    /// What went wrong, if anything did.
    fn problem(&self) -> Option<String> {
        let bad = |kind| {
            let mut found = self.sent.iter().zip(&self.arrivals);
            found.find(|(_, a)| **a == kind).map(|(f, _)| &f.name)
        };
        bad(Arrival::Missing)
            .map(|name| format!("LearningZone doesn't have {name}"))
            .or_else(|| {
                bad(Arrival::Different).map(|name| {
                    format!("LearningZone's {name} isn't the file you sent. Open it to check")
                })
            })
    }
}

/// Checks a receipt off the UI thread and reports back. `patient` waits for a new submission.
/// Returns why it could not be checked, if so.
fn run_check(
    client: &Client,
    mut receipt: Receipt,
    mut detail: Option<AssignmentDetail>,
    patient: bool,
    tx: &async_channel::Sender<AppMsg>,
    waker: &Option<Waker>,
) -> Option<String> {
    let send = |message| {
        let _ = tx.send_blocking(message);
        if let Some(w) = waker {
            w();
        }
    };
    let report = |receipt: &Receipt, checking| AppMsg::Receipt {
        receipt: Box::new(receipt.clone()),
        checking,
    };
    send(report(&receipt, true));
    let (course_id, folder_id) = (receipt.course_id, receipt.folder_id);
    let mut problem = None;
    for wait in &LOOKS[..if patient { LOOKS.len() } else { 1 }] {
        std::thread::sleep(Duration::from_secs(*wait));
        let given = detail.take();
        let listed = given.is_some();
        let checked = given
            .map_or_else(|| client.assignment_detail(course_id, folder_id), Ok)
            .and_then(|now| Ok((receipt.check(client, &now)?, now)));
        problem = match checked {
            Ok((true, now)) => {
                if !listed {
                    // The page was drawn before this submission was in the list.
                    send(AppMsg::AssignmentSubmissionRefreshed {
                        course_id,
                        folder_id,
                        result: Ok(now),
                    });
                }
                None
            }
            Ok((false, _)) => Some("LearningZone doesn't list this submission yet".into()),
            Err(e) => Some(format!("Couldn't check your files: {e}")),
        };
        if problem.is_none() {
            break;
        }
    }
    send(report(&receipt, false));
    problem
}

/// Keeps a receipt for work that has just been sent, then checks it.
pub(crate) fn after_upload(
    client: &Client,
    mut receipt: Receipt,
    sent: Vec<SentFile>,
    detail: Option<AssignmentDetail>,
    tx: &async_channel::Sender<AppMsg>,
    waker: &Option<Waker>,
) {
    receipt.sent = sent;
    receipt.sent_at = api::now_unix_secs();
    // Announced before it can be read from disk, so that nothing else starts to check it.
    let _ = tx.send_blocking(AppMsg::Receipt {
        receipt: Box::new(receipt.clone()),
        checking: true,
    });
    // Saved first, so that a closed app or lost connection only delays the check.
    if let Err(e) = receipt.save() {
        eprintln!("Could not save the submission receipt: {e:#}");
    }
    run_check(client, receipt, detail, true, tx, waker);
}

impl RustZone {
    pub(crate) fn new_receipt(&self, detail: &AssignmentDetail) -> Receipt {
        let course = self.courses.iter().find(|c| c.id == detail.course_id);
        let course = course.map(|c| c.title().to_owned()).unwrap_or_default();
        Receipt::new(&root(), course, detail)
    }

    /// Shows an assignment's receipts, and checks any that could not be before.
    pub(crate) fn load_receipts(&self, detail: &AssignmentDetail) {
        if self.is_demo_scene || cfg!(test) {
            return;
        }
        let detail = detail.clone();
        self.spawn_dedicated(move |tx, waker| {
            let saved = load(&root(), detail.course_id, detail.id);
            if saved.is_empty() {
                return;
            }
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                let waiting = s.adopt_receipts(saved);
                s.check_saved(waiting, detail);
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Lists receipts read from disk. Returns those to check, now marked as being checked, so
    /// that no two checks write to one folder.
    fn adopt_receipts(&mut self, saved: Vec<Receipt>) -> Vec<Receipt> {
        let mut waiting = Vec::new();
        for receipt in saved {
            let busy = self.receipts_checking.contains(&receipt.dir);
            let known = self.receipts.iter_mut().find(|r| r.dir == receipt.dir);
            let checked = receipt.is_checked() || known.as_ref().is_some_and(|r| r.is_checked());
            match known {
                Some(known) if receipt.is_checked() && !busy => *known = receipt.clone(),
                Some(_) => {}
                None => self.receipts.push(receipt.clone()),
            }
            if !checked && self.client.is_some() && !busy {
                self.receipts_checking.insert(receipt.dir.clone());
                waiting.push(receipt);
            }
        }
        waiting
    }

    fn check_saved(&self, waiting: Vec<Receipt>, detail: AssignmentDetail) {
        let Some(client) = self.client.clone().filter(|_| !waiting.is_empty()) else {
            return;
        };
        self.spawn_dedicated(move |tx, waker| {
            for receipt in waiting {
                run_check(&client, receipt, Some(detail.clone()), false, &tx, &waker);
            }
        });
    }

    pub(crate) fn receive_receipt(&mut self, receipt: Receipt, checking: bool) {
        let old = self.receipts.iter().position(|r| r.dir == receipt.dir);
        // Read from disk before a check that has finished since.
        if old.is_some_and(|ix| self.receipts[ix].is_checked()) && !receipt.is_checked() {
            return;
        }
        if checking {
            self.receipts_checking.insert(receipt.dir.clone());
        } else if self.receipts_checking.remove(&receipt.dir)
            && let Some(problem) = receipt.problem()
        {
            self.push_toast(problem);
        }
        match old {
            Some(ix) => self.receipts[ix] = receipt,
            None => self.receipts.push(receipt),
        }
    }

    fn check_receipt(&mut self, dir: &Path) {
        let Some(receipt) = self.receipts.iter().find(|r| r.dir == dir).cloned() else {
            return;
        };
        let Some(client) = self.client.clone() else {
            self.push_toast("Connect to LearningZone to check your files");
            return;
        };
        if self.receipts_checking.insert(receipt.dir.clone()) {
            self.spawn_dedicated(move |tx, waker| {
                // Asked for, so it also says when it didn't work.
                if let Some(problem) = run_check(&client, receipt, None, false, &tx, &waker) {
                    let _ = tx.send_blocking(AppMsg::Ui(Box::new(|s| s.push_toast(problem))));
                    if let Some(w) = &waker {
                        w();
                    }
                }
            });
        }
    }

    /// The line under a submission that says whether its files arrived.
    pub(crate) fn receipt_line(&self, detail: &AssignmentDetail, submission: u64) -> Option<El> {
        let receipt = self
            .receipts
            .iter()
            .find(|r| r.record(detail).is_some_and(|s| s.id == submission))?;
        Some(self.receipt_row(receipt))
    }

    /// Work that was sent but that LearningZone does not list.
    pub(crate) fn unlisted_receipt(&self, detail: &AssignmentDetail) -> Option<El> {
        let ours = |r: &&Receipt| (r.course_id, r.folder_id) == (detail.course_id, detail.id);
        let receipt = self
            .receipts
            .iter()
            .filter(ours)
            .find(|r| !r.is_checked() && r.record(detail).is_none())?;
        Some(self.receipt_row(receipt))
    }

    fn receipt_row(&self, receipt: &Receipt) -> El {
        let p = palette();
        let checking = self.receipts_checking.contains(&receipt.dir);
        let several = receipt.sent.len() > 1;
        let problem = receipt.problem();
        let quiet = tint(p.foreground, 0xb0);
        let (glyph, words, color) = if let Some(problem) = problem {
            (icon("missed", 15., rgb(p.red)), problem, rgb(p.red))
        } else if receipt.is_checked() {
            let words = if several {
                format!("{} files arrived exactly as sent", receipt.sent.len())
            } else {
                "Arrived exactly as sent".into()
            };
            (icon("archive", 15., rgb(p.green)), words, quiet)
        } else if checking {
            let loader =
                icon("loader", 15., quiet).animate_if_enabled(rune::LoopSpec::rotation(0.85));
            (loader, "Checking what arrived".into(), quiet)
        } else {
            let words = "Sent, but not checked yet".into();
            (icon("clock", 15., quiet), words, quiet)
        };
        let key = format!("receipt/{}-{}", receipt.folder_id, receipt.sent_at);
        let mut line = row()
            .key(key.clone())
            .role("status")
            .label(words.clone())
            .w_full()
            .min_h(32.)
            .px(4.)
            .items_center()
            .gap(10.)
            .child(glyph.shrink_by(0.))
            .child(
                text(words)
                    .font(font_ui(12.5, 500.))
                    .color(color)
                    .w(0.)
                    .grow(1.)
                    .min_w(0.)
                    .wrap(),
            );
        let dir = receipt.dir.clone();
        if receipt.is_checked() {
            line = line.child(
                icon_button(format!("{key}/open"), "folder", "Open the copy and receipt").on_press(
                    move |s: &mut RustZone| {
                        if platform::show_in_folder(&dir.join("Receipt.txt")).is_err() {
                            s.push_toast("Couldn't open the folder");
                        }
                    },
                ),
            );
        } else if !checking {
            line = line.child(
                icon_button(format!("{key}/check"), "refresh", "Check now")
                    .on_press(move |s: &mut RustZone| s.check_receipt(&dir)),
            );
        }
        line
    }
}

impl Client {
    /// Saves LearningZone's copy of a handed-in file, not one from the cache. `false` if it
    /// has more than `limit` bytes, and then nothing is saved.
    pub(crate) fn download_submitted(
        &self,
        (course_id, folder_id, submission_id): (u64, u64, u64),
        file: &api::SubmissionFile,
        target: &Path,
        limit: u64,
    ) -> Result<bool> {
        if file.size > limit {
            return Ok(false);
        }
        let too_big = AtomicBool::new(false);
        let page = file.download_url.clone();
        let page = page.filter(|url| api::is_assignment_file_url(url));
        let own = (file.file_id != 0)
            .then(|| self.submission_file_url(course_id, folder_id, submission_id, file.file_id));
        // Web work is itself HTML. Anything else that is must be a sign-in page.
        let name = file.file_name.to_ascii_lowercase();
        let html = name.ends_with(".html") || name.ends_with(".htm");
        let mut result = Err(anyhow::anyhow!("No address"));
        for url in own.into_iter().chain(page) {
            let watch = |done: u64, _| {
                if done > limit {
                    too_big.store(true, Ordering::Release);
                }
            };
            let stop = Some(&too_big);
            let got = self.transfer_file(&url, target, 0o600, html, watch, stop, false, None);
            result = got.map(drop);
            if too_big.load(Ordering::Acquire) {
                let _ = fs::remove_file(target);
                return Ok(false);
            }
            if result.is_ok() {
                break;
            }
        }
        result
            .map(|()| true)
            .with_context(|| format!("Could not download {}", file.file_name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sent(name: &str, sha256: &str) -> SentFile {
        SentFile {
            name: name.into(),
            size: 1,
            sha256: sha256.into(),
        }
    }

    fn got(name: &str, sha256: &str) -> Received {
        Received {
            name: name.into(),
            sha256: sha256.into(),
        }
    }

    fn record(id: u64, date: &str, name: &str) -> SubmissionRecord {
        SubmissionRecord {
            id,
            submission_date: Some(date.into()),
            files: vec![api::SubmissionFile {
                file_name: name.into(),
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    #[test]
    fn files_are_matched_by_content_then_name() {
        use Arrival::*;
        let work = [sent("a.pdf", "1"), sent("b.pdf", "2"), sent("c.pdf", "3")];
        assert_eq!(
            compare(
                &work,
                &[got("b.pdf", "2"), got("a (1).pdf", "1"), got("c.pdf", "9")]
            ),
            [Same, Same, Different]
        );
        assert_eq!(compare(&work[..1], &[got("b.pdf", "2")]), [Missing]);
        // One copy does not stand for two files.
        let twice = [sent("a.pdf", "1"), sent("b.pdf", "1")];
        assert_eq!(compare(&twice, &[got("a.pdf", "1")]), [Same, Missing]);
    }

    #[test]
    fn a_receipt_finds_its_own_submission() {
        let mut detail = AssignmentDetail {
            id: 42,
            course_id: 101,
            submissions: vec![record(1, "2026-12-01T10:00:00Z", "work.pdf")],
            ..Default::default()
        };
        let mut receipt = Receipt {
            sent: vec![sent("work.pdf", "1")],
            ..Receipt::new(Path::new("/tmp"), "Course".into(), &detail)
        };
        receipt.sent_at = api::parse_iso_unix("2026-12-26T10:00:05Z").unwrap();
        assert!(receipt.record(&detail).is_none());
        // Without a list from before, an old one still isn't taken for it.
        receipt.known.clear();
        assert!(receipt.record(&detail).is_none());
        detail
            .submissions
            .push(record(4, "2026-12-26T10:00:00Z", "work.pdf"));
        detail
            .submissions
            .push(record(5, "2026-12-26T18:00:00Z", "work.pdf"));
        detail
            .submissions
            .push(record(6, "2026-12-26T10:00:05Z", "other.pdf"));
        assert_eq!(receipt.record(&detail).unwrap().id, 4);
        // A renamed file is recognised by its size, but a file with the name goes first.
        receipt.sent[0].size = 9;
        detail.submissions[3].files[0].size = 9;
        assert_eq!(receipt.record(&detail).unwrap().id, 4);
        detail.submissions.drain(1..3);
        assert_eq!(receipt.record(&detail).unwrap().id, 6);
        detail.id = 43;
        assert!(receipt.record(&detail).is_none());
    }

    #[test]
    fn copies_never_share_a_name() {
        let mut names = Vec::new();
        for name in ["a.pdf", "3 a.pdf", "A.pdf", "a.pdf", "2 a.pdf"] {
            let free = free_name(name, &names);
            names.push(free);
        }
        assert_eq!(
            names,
            ["a.pdf", "3 a.pdf", "2 A.pdf", "4 a.pdf", "2 2 a.pdf"]
        );
    }

    #[test]
    fn a_saved_receipt_is_checked_once_at_a_time() {
        let mut rt = crate::assignment_submission_tests::runtime();
        let s = &mut rt.state;
        s.receipts.clear();
        s.client = Some(Client::test_with_teaching_courses(&[]));
        let waiting = Receipt {
            dir: "/tmp/waiting".into(),
            ..Default::default()
        };
        assert_eq!(s.adopt_receipts(vec![waiting.clone()]).len(), 1);
        assert!(s.adopt_receipts(vec![waiting.clone()]).is_empty());
        assert_eq!(s.receipts.len(), 1);
        // Once that check has failed, the next visit tries again.
        s.receive_receipt(waiting.clone(), false);
        assert_eq!(s.adopt_receipts(vec![waiting.clone()]).len(), 1);
        let done = Receipt {
            checked_at: Some(1),
            ..waiting.clone()
        };
        s.receive_receipt(done, false);
        assert!(s.adopt_receipts(vec![waiting]).is_empty());
        assert!(s.receipts[0].is_checked());
    }

    #[test]
    fn receipts_survive_a_restart() {
        let root = std::env::temp_dir().join(format!("rustzone-receipts-{}", std::process::id()));
        let detail = AssignmentDetail {
            id: 42,
            course_id: 101,
            name: "Lab 1/2: Sorting".into(),
            ..Default::default()
        };
        let mut receipt = Receipt::new(&root, "Course".into(), &detail);
        receipt.sent = vec![sent("work.pdf", "abc")];
        receipt.save().unwrap();
        let loaded = load(&root, 101, 42);
        assert_eq!(loaded.len(), 1);
        assert_eq!(
            (&loaded[0].dir, loaded[0].is_checked()),
            (&receipt.dir, false)
        );
        assert!(load(&root, 101, 7).is_empty());
        receipt.submission_id = Some(9);
        receipt.arrivals = vec![Arrival::Same];
        receipt.checked_at = Some(1);
        receipt.save().unwrap();
        let text = fs::read_to_string(receipt.dir.join("Receipt.txt")).unwrap();
        assert!(text.contains("SHA-256 abc") && text.contains("Submission ID: 9"));
        assert!(load(&root, 101, 42)[0].is_checked());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_submission_says_whether_its_files_arrived() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 1400.), 1.);
        let detail = AssignmentDetail {
            id: 42,
            course_id: 101,
            submitted: true,
            submissions: vec![record(3, "2026-12-26T10:00:00Z", "work.pdf")],
            ..Default::default()
        };
        let receipt = Receipt {
            course_id: 101,
            folder_id: 42,
            sent: vec![sent("work.pdf", "1")],
            submission_id: Some(3),
            dir: "/tmp/receipt".into(),
            ..Default::default()
        };
        let done = |arrival| Receipt {
            arrivals: vec![arrival],
            checked_at: Some(1),
            ..receipt.clone()
        };
        rt.update(|s, _| {
            let a = s.assignment.as_mut().unwrap();
            a.submitting = false;
            a.selected_files.clear();
            a.detail = Some(detail);
            s.receive_receipt(receipt.clone(), true);
        });
        rt.frame(0.);
        rt.frame(1.);
        assert!(rt.find("receipt/42-0").is_some());
        assert!(rt.find("receipt/42-0/open").is_none());
        rt.update(|s, _| s.receive_receipt(done(Arrival::Same), false));
        rt.frame(2.);
        assert!(rt.find("receipt/42-0/open").is_some());
        assert!(rt.state.toast.is_none() && rt.state.receipts_checking.is_empty());
        // A slow read from before the check does not undo it.
        rt.update(|s, _| s.receive_receipt(receipt.clone(), false));
        assert!(rt.state.receipts[0].is_checked());
        // A problem is said out loud, wherever the learner is by then.
        rt.update(|s, _| {
            s.receipts.clear();
            s.receive_receipt(receipt.clone(), true);
            s.receive_receipt(done(Arrival::Missing), false);
        });
        assert!(rt.state.toast.as_ref().unwrap().0.contains("work.pdf"));
    }

    /// Downloads one earlier submission and changes nothing. Prints counts, not content.
    #[test]
    #[ignore]
    fn live_submission_downloads_back() {
        let cookie = cache::default_cookie_path();
        if !cookie.is_file() {
            eprintln!("Skipping live check: no cookie file found");
            return;
        }
        let tmp = std::env::temp_dir().join(format!("rustzone-live-sub-{}", std::process::id()));
        fs::create_dir_all(tmp.join("meta")).unwrap();
        let mut client = Client::connect(&cookie).expect("connect");
        client.cache = tmp.clone();
        let mut checked = 0;
        for course in client.courses().expect("courses") {
            let work = client.deadlines(course.id).into_iter();
            for d in work
                .filter(|d| d.kind == api::DeadlineKind::Assignment && d.submitted == Some(true))
            {
                let detail = client.assignment_detail(course.id, d.id).expect("detail");
                let Some(record) = detail.submissions.iter().find(|s| !s.files.is_empty()) else {
                    continue;
                };
                let mut receipt = Receipt::new(&tmp.join("receipts"), String::new(), &detail);
                receipt.submission_id = Some(record.id);
                let first = receipt.receive(&client, record).expect("download");
                receipt.sent = first
                    .iter()
                    .zip(&record.files)
                    .map(|(r, f)| SentFile {
                        size: f.size,
                        ..sent(&r.name, &r.sha256)
                    })
                    .collect();
                // The other address gives the same bytes, so neither changes the file.
                let mut other = record.clone();
                let both = other
                    .files
                    .iter()
                    .all(|f| f.file_id != 0 && f.download_url.is_some());
                other.files.iter_mut().for_each(|f| f.file_id = 0);
                if both {
                    let again = receipt.receive(&client, &other).expect("second address");
                    assert!(
                        compare(&receipt.sent, &again)
                            .iter()
                            .all(|a| *a == Arrival::Same)
                    );
                }
                assert!(receipt.check(&client, &detail).expect("check"));
                assert!(receipt.problem().is_none());
                // The check before sending recognises the same work.
                let saved = cache::sanitize_name(&record.files[0].file_name, "file", 140);
                let path = receipt.dir.join("files").join(saved);
                let ids = (course.id, d.id);
                assert!(crate::submit_check::sent_before(
                    Some(&client),
                    ids,
                    record,
                    None,
                    &path
                ));
                eprintln!(
                    "takes {:?}, rule {:?}",
                    detail.allowed_files, detail.submissions_rule
                );
                let sized = record.files.iter().filter(|f| f.size > 0).count();
                eprintln!(
                    "{} files, {sized} with a size, two addresses: {both}",
                    first.len()
                );
                checked += 1;
                if checked == 3 {
                    let _ = fs::remove_dir_all(&tmp);
                    return;
                }
            }
        }
        let _ = fs::remove_dir_all(tmp);
        assert!(checked > 0, "No submission to download");
    }
}

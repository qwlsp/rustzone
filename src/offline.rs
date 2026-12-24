//! Keeping a whole course's files on this device, and remembering which ones are saved.
use crate::{
    AppMsg, CourseSyncState, RustZone,
    api::{Module, Toc, Topic},
    cache::{self, DownloadManifest},
    motion,
    theme::palette,
    ui::{self, font_ui, icon, icon_button, icon_control, r_md, r_sm, rgb, tint},
};
use rune::{El, el, row, text};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) const FILE_NAME: &str = "offline.json";
const WORKERS: usize = 4;
/// Byte progress redraws the header at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(150);

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct OfflineCourse {
    /// Names inside `resources` that cache cleanup must leave alone.
    files: BTreeSet<String>,
    /// The part of `files` that has not been downloaded.
    missing: BTreeSet<String>,
}

#[derive(Debug, Default)]
pub struct OfflineFiles {
    courses: HashMap<u64, OfflineCourse>,
    /// The last answer from `unsaved`, which the header asks for on every frame.
    checked: RefCell<Option<(u64, Arc<Toc>, usize)>>,
}

impl OfflineFiles {
    pub fn load() -> Self {
        Self {
            courses: cache::read_json(&cache::cache_dir().join(FILE_NAME)).unwrap_or_default(),
            checked: RefCell::default(),
        }
    }

    fn save(&self) {
        cache::save_snapshot(cache::cache_dir().join(FILE_NAME), self.courses.clone());
    }

    pub fn clear(&mut self) {
        self.courses.clear();
        self.checked.take();
    }

    /// Protects `files` before the first download starts, along with the versions they replace.
    fn begin(&mut self, course_id: u64, files: BTreeSet<String>, missing: BTreeSet<String>) {
        let course = self.courses.entry(course_id).or_default();
        course.files.extend(files);
        course.missing = missing;
        self.checked.take();
    }

    fn saved(&mut self, course_id: u64, path: &Path) {
        if let Some(course) = self.courses.get_mut(&course_id)
            && let Some(name) = path.file_name().and_then(|n| n.to_str())
        {
            course.missing.remove(name);
            self.checked.take();
        }
    }

    /// Lets go of replaced versions once their replacements are in.
    fn finish(&mut self, course_id: u64, files: BTreeSet<String>) {
        if let Some(course) = self.courses.get_mut(&course_id) {
            course.files = files;
            self.checked.take();
        }
    }

    /// How many of the course's files still need downloading, or `None` if it was never saved.
    fn unsaved(&self, course_id: u64, toc: &Arc<Toc>) -> Option<usize> {
        let course = self.courses.get(&course_id)?;
        if let Some((id, seen, count)) = &*self.checked.borrow()
            && *id == course_id
            && Arc::ptr_eq(seen, toc)
        {
            return Some(*count);
        }
        let count = course_files(toc)
            .iter()
            .filter_map(|t| file_name(t))
            .filter(|name| !course.files.contains(name) || course.missing.contains(name))
            .count();
        *self.checked.borrow_mut() = Some((course_id, Arc::clone(toc), count));
        Some(count)
    }
}

/// Files under `root` that belong to a course saved for offline use.
pub(crate) fn protected_files(root: &Path) -> HashSet<PathBuf> {
    let courses: HashMap<u64, OfflineCourse> =
        cache::read_json(&root.join(FILE_NAME)).unwrap_or_default();
    let dir = root.join("resources");
    courses
        .into_values()
        .flat_map(|c| c.files)
        .map(|name| dir.join(name))
        .collect()
}

fn course_files(toc: &Toc) -> Vec<&Topic> {
    fn collect<'a>(modules: &'a [Module], out: &mut Vec<&'a Topic>) {
        for m in modules {
            out.extend(m.topics.iter().filter(|t| t.file() && !t.is_locked));
            collect(&m.modules, out);
        }
    }
    let mut out = Vec::new();
    collect(&toc.modules, &mut out);
    out
}

fn file_name(topic: &Topic) -> Option<String> {
    let path = cache::resource_target_path(Path::new(""), topic)?;
    Some(path.file_name()?.to_str()?.to_owned())
}

struct Plan {
    files: BTreeSet<String>,
    missing: BTreeSet<String>,
    download: Vec<Topic>,
}

/// Works out what to fetch without touching the network. A file without a revision
/// is always fetched, which costs one "not modified" reply when it is current.
fn plan(root: &Path, toc: &Toc, manifest: &DownloadManifest) -> Plan {
    let mut plan = Plan {
        files: BTreeSet::new(),
        missing: BTreeSet::new(),
        download: Vec::new(),
    };
    for topic in course_files(toc) {
        let (Some(target), Some(name)) =
            (cache::resource_target_path(root, topic), file_name(topic))
        else {
            continue;
        };
        // The same file can be linked from several modules.
        if !plan.files.insert(name.clone()) {
            continue;
        }
        let revision = cache::topic_revision(topic);
        let current = !revision.is_empty()
            && (target.is_file()
                || manifest
                    .entries
                    .get(&topic.topic_id)
                    .is_some_and(|e| e.revision == revision && e.path.is_file()));
        if !current {
            plan.missing.insert(name);
            plan.download.push(topic.clone());
        }
    }
    // Documents first, so a cancelled download still leaves the most to read.
    plan.download.sort_by_key(Topic::hosted_video);
    plan
}

impl RustZone {
    pub fn start_course_offline_sync(&mut self) {
        if self.course_sync.is_some() {
            self.push_toast("Another course is still downloading");
            return;
        }
        let Some(course_id) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        let Some(client) = self.client.clone() else {
            self.push_toast("You’re offline. Sign in to download this course.");
            return;
        };
        if self.downloads.loading || self.clearing_file_cache {
            self.push_toast("Still checking saved files. Try again in a moment.");
            return;
        }
        let toc = self.toc.clone();
        let manifest = self.downloads.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        self.course_sync = Some(CourseSyncState {
            course_id,
            completed: 0,
            total: 0,
            fraction: 0.0,
            cancel: Arc::clone(&cancel),
        });
        self.spawn_dedicated(move |tx, waker| {
            let send = |m: AppMsg| {
                let _ = tx.send_blocking(m);
                if let Some(w) = &waker {
                    w();
                }
            };
            let toc = match toc.map_or_else(|| client.toc(course_id).map(Arc::new), Ok) {
                Ok(toc) => toc,
                Err(e) => {
                    return send(AppMsg::SyncDone {
                        course_id,
                        files: BTreeSet::new(),
                        completed: 0,
                        cancelled: cancel.load(Ordering::Relaxed),
                        failed: 0,
                        error: Some(e.to_string()),
                    });
                }
            };
            let Plan {
                files,
                missing,
                download,
            } = plan(&client.cache, &toc, &manifest);
            drop(manifest);
            let total = download.len();
            send(AppMsg::SyncPlanned {
                course_id,
                files: files.clone(),
                missing,
                total,
            });

            let work = Mutex::new(download.into_iter());
            let attempted = AtomicUsize::new(0);
            let failures = Mutex::new((0, None));
            let parts: [AtomicU32; WORKERS] = Default::default();
            let last_sent = Mutex::new(Instant::now());
            let progress = |saved| {
                let completed = attempted.load(Ordering::Relaxed);
                let partial: f32 = parts
                    .iter()
                    .map(|p| f32::from_bits(p.load(Ordering::Relaxed)))
                    .sum();
                send(AppMsg::SyncProgress {
                    course_id,
                    completed,
                    fraction: (completed as f32 + partial) / total.max(1) as f32,
                    saved,
                });
            };
            std::thread::scope(|scope| {
                for part in parts.iter().take(total) {
                    let (work, attempted, failures) = (&work, &attempted, &failures);
                    let (last_sent, progress) = (&last_sent, &progress);
                    let (client, cancel) = (&client, &cancel);
                    scope.spawn(move || {
                        while !cancel.load(Ordering::Relaxed) {
                            let Some(t) = work.lock().unwrap_or_else(|e| e.into_inner()).next()
                            else {
                                break;
                            };
                            let on_bytes = |done: u64, size: Option<u64>| {
                                let Some(size) = size.filter(|&s| s > 0) else {
                                    return;
                                };
                                let share = (done as f32 / size as f32).min(1.0);
                                part.store(share.to_bits(), Ordering::Relaxed);
                                if let Ok(mut last) = last_sent.try_lock()
                                    && last.elapsed() >= PROGRESS_EVERY
                                {
                                    *last = Instant::now();
                                    drop(last);
                                    progress(None);
                                }
                            };
                            let result =
                                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                                    client.download_with_progress_cancel(&t, Some(cancel), on_bytes)
                                }))
                                .unwrap_or_else(|_| {
                                    Err(anyhow::anyhow!("Something went wrong inside RustZone."))
                                });
                            let saved = match result {
                                Ok(path) => Some((t.topic_id, path, cache::topic_revision(&t))),
                                Err(e) => {
                                    let mut failures =
                                        failures.lock().unwrap_or_else(|e| e.into_inner());
                                    failures.0 += 1;
                                    failures.1.get_or_insert(e.to_string());
                                    None
                                }
                            };
                            part.store(0, Ordering::Relaxed);
                            attempted.fetch_add(1, Ordering::Relaxed);
                            progress(saved);
                        }
                    });
                }
            });
            let (failed, error) = failures.into_inner().unwrap_or_else(|e| e.into_inner());
            let completed = attempted.into_inner() - failed;
            send(AppMsg::SyncDone {
                course_id,
                files,
                completed,
                cancelled: completed < total && cancel.load(Ordering::Relaxed),
                failed,
                error,
            });
        });
    }

    pub(crate) fn mark_course_offline_for_demo(&mut self) {
        if let (Some(course), Some(toc)) = (&self.course, &self.toc) {
            let files = course_files(toc).into_iter().filter_map(file_name);
            self.offline_files
                .begin(course.id, files.collect(), BTreeSet::new());
        }
    }

    pub fn cancel_course_offline_sync(&mut self) {
        if let Some(sync) = &self.course_sync {
            sync.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn sync_planned(
        &mut self,
        course_id: u64,
        files: BTreeSet<String>,
        missing: BTreeSet<String>,
        total: usize,
    ) {
        if let Some(sync) = &mut self.course_sync
            && sync.course_id == course_id
        {
            sync.total = total;
            self.offline_files.begin(course_id, files, missing);
            self.offline_files.save();
        }
    }

    pub(crate) fn sync_progress(
        &mut self,
        course_id: u64,
        completed: usize,
        fraction: f32,
        saved: Option<(u64, PathBuf, String)>,
    ) {
        let current = self
            .course_sync
            .as_mut()
            .filter(|s| s.course_id == course_id);
        if let Some(sync) = current {
            // Workers report out of order.
            sync.completed = sync.completed.max(completed);
            sync.fraction = sync.fraction.max(fraction);
            if let Some((_, path, _)) = &saved {
                self.offline_files.saved(course_id, path);
            }
        }
        if let Some((topic_id, path, revision)) = saved {
            self.downloads.record_unsaved(topic_id, path, revision);
        }
    }

    pub(crate) fn sync_done(
        &mut self,
        course_id: u64,
        files: BTreeSet<String>,
        completed: usize,
        cancelled: bool,
        failed: usize,
        error: Option<String>,
    ) -> bool {
        if self.course_sync.as_ref().map(|s| s.course_id) != Some(course_id) {
            return false;
        }
        self.course_sync = None;
        self.downloads.save();
        let count = files.len();
        if !cancelled && failed == 0 && error.is_none() {
            self.offline_files.finish(course_id, files);
        }
        self.offline_files.save();
        let plural = |n: usize| if n == 1 { "file" } else { "files" };
        self.push_toast(if cancelled {
            format!("Cancelled. {completed} {} saved.", plural(completed))
        } else if let Some(error) = error {
            if failed == 0 {
                format!("Could not load the course contents: {error}")
            } else {
                format!(
                    "Saved {completed} {}, {failed} failed: {error}",
                    plural(completed)
                )
            }
        } else if count == 0 {
            "This course has no files to download".into()
        } else if completed == 0 {
            "Everything is already saved for offline use".into()
        } else {
            format!("Saved {completed} {} for offline use", plural(completed))
        });
        true
    }

    /// The header's download button, which turns into progress with a cancel button.
    pub(crate) fn offline_button(&self, course_id: u64) -> El {
        let p = palette();
        if let Some(sync) = &self.course_sync
            && sync.course_id == course_id
        {
            let label = if sync.cancel.load(Ordering::Relaxed) {
                "Cancelling…".to_owned()
            } else if sync.total == 0 {
                "Checking…".to_owned()
            } else {
                format!("{} of {}", sync.completed, sync.total)
            };
            return row()
                .key("header/course-sync-progress")
                .h(34.0)
                .pl(11.0)
                .pr(4.0)
                .items_center()
                .gap(8.0)
                .shrink_by(0.0)
                .radius(r_md())
                .continuous_corners()
                .fill(tint(p.accent, 0x18))
                .border(1.0, tint(p.accent, 0x44))
                .child(text(label).font(font_ui(12.0, 600.0)).color(rgb(p.accent)))
                .child(
                    el().w(56.0)
                        .h(4.0)
                        .radius(2.0)
                        .fill(tint(p.foreground, 0x1a))
                        .child(
                            el().h(4.0)
                                .w_frac(sync.fraction.clamp(0.0, 1.0))
                                .radius(2.0)
                                .fill(rgb(p.accent))
                                .motion(motion::smooth()),
                        ),
                )
                .child(
                    icon_control(
                        "header/course-sync-cancel",
                        "Cancel download",
                        icon("close", 12.0, rgb(p.accent)),
                    )
                    .size(26.0, 26.0)
                    .radius(r_sm())
                    .on_press(|s: &mut RustZone| s.cancel_course_offline_sync()),
                );
        }
        let unsaved = self
            .toc
            .as_ref()
            .and_then(|toc| self.offline_files.unsaved(course_id, toc));
        let button = match unsaved {
            Some(0) => icon_control(
                "course/sync",
                "Saved for offline use. Press to check for changes.",
                icon("check", 16.0, rgb(p.green)),
            ),
            Some(n) => icon_control(
                "course/sync",
                &format!(
                    "Download {n} new or changed {}",
                    if n == 1 { "file" } else { "files" }
                ),
                el().size(20.0, 20.0)
                    .center()
                    .child(ui::icon_fg("download"))
                    .child(
                        el().absolute(13.0, 0.0)
                            .size(7.0, 7.0)
                            .radius(3.5)
                            .fill(rgb(p.accent)),
                    ),
            ),
            None => icon_button(
                "course/sync",
                "download",
                "Download all files for offline use",
            ),
        };
        button.on_press(|s: &mut RustZone| s.start_course_offline_sync())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn toc() -> Arc<Toc> {
        Arc::new(
            serde_json::from_str(
                r#"{"Modules":[{"ModuleId":1,"Title":"A","Topics":[
                {"TopicId":1,"Title":"One","TypeIdentifier":"File","Url":"/content/one.pdf","LastModifiedDate":"2026-01-01T00:00:00Z"},
                {"TopicId":2,"Title":"Two","TypeIdentifier":"File","Url":"/content/two.pdf","LastModifiedDate":"2026-01-01T00:00:00Z"},
                {"TopicId":3,"Title":"Undated","TypeIdentifier":"File","Url":"/content/three.pdf"},
                {"TopicId":4,"Title":"Site","TypeIdentifier":"Link","Url":"https://example.com"}
            ],"Modules":[]}]}"#,
            )
            .unwrap(),
        )
    }

    fn temp_root() -> PathBuf {
        let root = cache::unique_temp_path(&std::env::temp_dir().join("rustzone-offline-test"));
        fs::create_dir_all(root.join("resources")).unwrap();
        root
    }

    #[test]
    fn plan_skips_current_files_and_rechecks_undated_ones() {
        let (root, toc) = (temp_root(), toc());
        for topic in course_files(&toc) {
            if topic.topic_id != 2 {
                fs::write(cache::resource_target_path(&root, topic).unwrap(), b"x").unwrap();
            }
        }
        let ids = |plan: &Plan| plan.download.iter().map(|t| t.topic_id).collect::<Vec<_>>();
        let mut manifest = DownloadManifest::default();
        let first = plan(&root, &toc, &manifest);
        assert_eq!(first.files.len(), 3);
        assert_eq!(ids(&first), [2, 3]);

        // A copy saved elsewhere counts only while it is the same version.
        let elsewhere = root.join("two.pdf");
        fs::write(&elsewhere, b"x").unwrap();
        let revision = cache::topic_revision(course_files(&toc)[1]);
        manifest.record_unsaved(2, elsewhere.clone(), "older".into());
        assert_eq!(ids(&plan(&root, &toc, &manifest)), [2, 3]);
        manifest.record_unsaved(2, elsewhere, revision);
        assert_eq!(ids(&plan(&root, &toc, &manifest)), [3]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn unsaved_count_follows_downloads_and_course_changes() {
        let toc = toc();
        let names: BTreeSet<String> = course_files(&toc)
            .iter()
            .filter_map(|t| file_name(t))
            .collect();
        let mut offline = OfflineFiles::default();
        assert_eq!(offline.unsaved(1, &toc), None);
        offline.begin(1, names.clone(), names.clone());
        assert_eq!(offline.unsaved(1, &toc), Some(3));
        for name in &names {
            offline.saved(1, &Path::new("resources").join(name));
        }
        assert_eq!(offline.unsaved(1, &toc), Some(0));
        offline.finish(1, names);

        let mut changed = (*toc).clone();
        changed.modules[0].topics[0].last_modified_date = Some("2026-02-02T00:00:00Z".into());
        assert_eq!(offline.unsaved(1, &Arc::new(changed)), Some(1));
        assert_eq!(offline.unsaved(2, &toc), None);
    }

    #[test]
    fn signing_in_again_ends_a_running_download() {
        let mut rt = crate::assignment_submission_tests::runtime();
        let cancel = Arc::new(AtomicBool::new(false));
        rt.update(|s, _| {
            s.course_sync = Some(CourseSyncState {
                course_id: 101,
                completed: 1,
                total: 3,
                fraction: 0.5,
                cancel: Arc::clone(&cancel),
            });
            s.reset_session();
        });
        assert!(cancel.load(Ordering::Relaxed));
        assert!(rt.state.course_sync.is_none());
    }

    #[test]
    fn header_button_shows_progress_and_cancels() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 740.), 1.);
        rt.update(|s, tx| {
            s.assignment = None;
            s.open_course(s.courses[0].clone());
            tx.instant();
        });
        rt.frame(0.);
        assert!(rt.find("course/sync").is_some());
        let cancel = Arc::new(AtomicBool::new(false));
        rt.update(|s, _| {
            s.course_sync = Some(CourseSyncState {
                course_id: s.course.as_ref().unwrap().id,
                completed: 1,
                total: 3,
                fraction: 0.5,
                cancel: Arc::clone(&cancel),
            });
        });
        rt.frame(1.);
        rt.click("header/course-sync-cancel");
        assert!(cancel.load(Ordering::Relaxed));
    }
}

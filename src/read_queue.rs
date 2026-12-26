//! File-read acknowledgements are idempotent. Never replay submissions or grades.
use super::*;

impl RustZone {
    pub(super) fn record_file_read(&mut self, id: u64) {
        let Some((&course, topic)) = self.content_cache.iter().find_map(|(cid, toc)| {
            toc.modules
                .iter()
                .find_map(|m| m.find_topic(id))
                .map(|t| (cid, t.clone()))
        }) else {
            return;
        };
        if self.state.record_opened(&topic) {
            self.state.save();
            self.bump_data_rev();
        }
        if !topic.file() || topic.is_locked || topic.is_hidden || topic.is_completed() {
            return;
        }
        let mut pending_added = false;
        if let Some(user) = self.state.read_user
            && self.state.pending_reads.insert((user, course, id))
        {
            pending_added = true;
        }
        let was_completed = self.state.is_topic_completed(id);
        self.state.mark_topic_completed(id);
        self.note_completed(course, id, true);
        if pending_added && was_completed {
            self.state.save();
        }
        self.bump_data_rev();
        self.new_topics.remove(&id);
        if self.state.read_user.is_some() {
            self.flush_reads();
        }
    }

    /// Files opened elsewhere, or before versions were recorded, count as opened in the
    /// version they have now, so that only later changes are reported.
    pub(super) fn note_opened_files(&mut self, toc: &Toc) {
        let mut added = false;
        crate::notifications::visit_visible_topics(&toc.modules, &mut |t| {
            if (t.is_completed() || self.state.is_topic_completed(t.topic_id))
                && !self.state.opened_files.contains_key(&t.topic_id)
            {
                added |= self.state.record_opened(t);
            }
            true
        });
        if added {
            self.state.save();
        }
    }

    /// "Mark as complete" and its opposite. Students may not set completion themselves, but
    /// LearningZone completes files, links and pages when they are viewed. Assignments and
    /// quizzes complete when handed in, so for them the mark stays here.
    pub(super) fn toggle_topic_complete(&mut self, course: u64, topic: &Topic) {
        let id = topic.topic_id;
        let by_viewing = topic.dropbox_folder_id().is_none()
            && topic.quiz_id().is_none()
            && matches!(topic.activity_type, None | Some(1 | 2));
        let complete = self.state.toggle_topic_completed(id);
        self.note_completed(course, id, complete);
        if let Some(user) = self.state.read_user
            && course != 0
        {
            let item = (user, course, id);
            let changed = if !complete {
                self.state.pending_reads.remove(&item)
            } else {
                by_viewing
                    && !topic.is_locked
                    && !topic.is_hidden
                    && self.state.pending_reads.insert(item)
            };
            if changed {
                self.state.save();
            }
        }
        self.bump_data_rev();
        self.push_toast(match (complete, by_viewing) {
            (true, true) => "Marked as complete",
            (true, false) => "Marked as complete on this device",
            (false, _) => "Marked as incomplete",
        });
        self.flush_reads();
    }

    pub(super) fn flush_reads(&mut self) {
        let (Some(client), Some(user)) = (self.client.clone(), self.state.read_user) else {
            return;
        };
        if self.offline || self.read_sending {
            return;
        }
        let work: Vec<_> = self
            .state
            .pending_reads
            .iter()
            .copied()
            .filter(|&(u, c, _)| u == user && self.courses.iter().any(|x| x.id == c))
            .collect();
        if work.is_empty() {
            return;
        }
        self.read_sending = true;
        self.spawn_bulk(move |tx, waker| {
            let done = std::sync::Mutex::new(Vec::new());
            if client.whoami_user_id() == Some(user) {
                let next = std::sync::atomic::AtomicUsize::new(0);
                let stop = std::sync::atomic::AtomicBool::new(false);
                let workers = work.len().min(4);
                std::thread::scope(|scope| {
                    for _ in 0..workers {
                        scope.spawn(|| {
                            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                                let idx = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                let Some(&(u, c, t)) = work.get(idx) else {
                                    break;
                                };
                                let sent = client.mark_file_read(c, t);
                                if let Err(e) = &sent {
                                    let message = format!("{e:#}");
                                    if !["HTTP 400", "HTTP 403", "HTTP 404"]
                                        .iter()
                                        .any(|code| message.contains(code))
                                    {
                                        stop.store(true, std::sync::atomic::Ordering::Relaxed);
                                        break;
                                    }
                                    // Retrying cannot help, but do not hide it either.
                                    eprintln!(
                                        "LearningZone refused progress for topic {t}: {message}"
                                    );
                                }
                                done.lock()
                                    .unwrap_or_else(|e| e.into_inner())
                                    .push(((u, c, t), sent.is_ok()));
                            }
                        });
                    }
                });
            }
            let done = done.into_inner().unwrap();
            let failed = done.len() != work.len();
            let _ = tx.send_blocking(AppMsg::ReadsSynced(done, failed));
            if let Some(w) = waker {
                w()
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn marking_complete_is_sent_only_for_what_viewing_completes() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, _| {
            s.state.read_user = Some(9);
            s.state.pending_reads.clear();
            let mut topic = s.content_cache[&101].modules[0].topics[0].clone();
            topic.unread = Some(true);
            topic.is_locked = false;
            topic.is_hidden = false;
            topic.tool_item_id = None;
            let mut waiting = |id: u64, activity: Option<u64>, url: &str| {
                topic.topic_id = id;
                topic.activity_type = activity.map(|a| a as _);
                topic.url = url.into();
                s.toggle_topic_complete(101, &topic);
                assert!(s.state.is_topic_completed(id));
                s.state.pending_reads.contains(&(9, 101, id))
            };
            assert!(waiting(7001, Some(1), "/content/a.pdf"));
            assert!(waiting(7002, Some(2), "https://example.edu"));
            assert!(!waiting(7003, Some(3), "/x?type=dropbox"));
            assert!(!waiting(7004, Some(4), "/x?type=quiz"));

            // Taken back before it was sent, so it never is.
            topic.topic_id = 7001;
            s.toggle_topic_complete(101, &topic);
            assert!(!s.state.is_topic_completed(7001));
            assert!(!s.state.pending_reads.contains(&(9, 101, 7001)));
        });
    }
}

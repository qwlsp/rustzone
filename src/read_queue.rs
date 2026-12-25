//! File-read acknowledgements are idempotent. Never replay submissions or grades.
use super::*;

impl RustZone {
    pub(super) fn record_file_read(&mut self, id: u64) {
        let Some((&course, topic)) = self.content_cache.iter().find_map(|(cid, toc)| {
            toc.modules
                .iter()
                .find_map(|m| m.find_topic(id))
                .map(|t| (cid, t))
        }) else {
            return;
        };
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
        if pending_added && was_completed {
            self.state.save();
        }
        self.bump_data_rev();
        self.new_topics.remove(&id);
        if self.state.read_user.is_some() {
            self.flush_reads();
        }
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
                                if let Err(e) = client.mark_file_read(c, t) {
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
                                    .push((u, c, t));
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

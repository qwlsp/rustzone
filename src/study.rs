use super::*;

impl RustZone {
    pub fn open_note_editor(&mut self, course_id: u64, topic_id: u64, title: String) {
        self.open_note_with_link(course_id, topic_id, title, None);
    }
    pub(super) fn open_note_with_link(
        &mut self,
        course_id: u64,
        topic_id: u64,
        title: String,
        link: Option<String>,
    ) {
        self.note_request = self.note_request.wrapping_add(1);
        if let Some(Some(existing)) = self.note_previews.get(&(course_id, topic_id)) {
            self.show_note(course_id, topic_id, title, existing.clone(), link);
            return;
        }
        let request = self.note_request;
        let nav = self.navigation;
        self.spawn_bg(move |tx, wake| {
            let existing = std::fs::read_to_string(cache::note_path(course_id, topic_id));
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                if request != s.note_request || nav != s.navigation {
                    return;
                }
                let content = match existing {
                    Ok(text) => text,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                    Err(e) => {
                        s.push_toast(format!("Could not read note: {e}"));
                        return;
                    }
                };
                s.show_note(course_id, topic_id, title, content, link);
            })));
            if let Some(w) = wake {
                w();
            }
        });
    }
    pub(super) fn show_note(
        &mut self,
        course_id: u64,
        topic_id: u64,
        title: String,
        existing: String,
        link: Option<String>,
    ) {
        let editor = NoteEditor::new(course_id, topic_id, title, existing, &mut self.note_edit);
        let mut editor = editor;
        if let Some(text) = link {
            editor.docked = true;
            self.note_edit.insert(&text);
        }
        self.note_editor = Some(editor);
        self.palette_open = false;
        self.settings_modal = false;
        self.cookie_modal = false;
    }

    pub fn save_note_editor(&mut self) {
        if let Some(editor) = &mut self.note_editor {
            let key = (editor.course_id, editor.topic_id);
            let title = editor.title.clone();
            let content = self.note_edit.text.clone();
            self.note_previews.insert(key, Some(content.clone()));
            let changed = self.full_text.upsert_note(key.0, key.1, &title, &content);
            editor.mark_saved(&self.note_edit);
            if self.index_loading {
                self.pending_note_edits.insert(key);
            }
            if changed {
                self.index_revision += 1;
                if !self.index_loading {
                    self.full_text.save();
                }
                self.bump_data_rev();
            }
            let tx = self.tx_msg.clone();
            let w = self.waker.clone();
            cache::queue_write(cache::note_path(key.0, key.1), move || {
                let result =
                    cache::save_topic_note(key.0, key.1, &content).map_err(|e| e.to_string());
                let _ = tx.try_send(AppMsg::NoteSaved(result));
                if let Some(w) = w {
                    w();
                }
            });
        }
    }

    pub fn save_and_close_note_editor(&mut self) {
        self.save_note_editor();
        self.note_editor = None;
    }

    /// Inserts a clickable `[Slide N]`, `[Page N]`, or `[MM:SS]` reference from the active
    /// preview into the open study note.
    pub fn insert_preview_link_into_note(&mut self) {
        let Some(prev) = &self.doc_preview else {
            self.push_toast("Open a document or lecture video to insert a link");
            return;
        };
        let snippet = if let Some(player) = &prev.player {
            let secs = player.time().max(0.0) as u64;
            if secs >= 3600 {
                format!(
                    "[{}:{:02}:{:02}] ",
                    secs / 3600,
                    (secs % 3600) / 60,
                    secs % 60
                )
            } else {
                format!("[{}:{:02}] ", secs / 60, secs % 60)
            }
        } else if let Some(page_ix) = self.current_preview_page() {
            let unit = if prev.kind.eq_ignore_ascii_case("PPTX") {
                "Slide"
            } else {
                "Page"
            };
            format!("[{unit} {}] ", page_ix + 1)
        } else {
            self.push_toast("No active page or media timestamp to link");
            return;
        };
        self.note_edit.insert(&snippet);
    }

    /// Toggles a local bookmark on the currently visible page/slide of the active preview.
    pub fn toggle_current_preview_bookmark(&mut self) {
        let Some(prev) = &self.doc_preview else {
            return;
        };
        let Some(course_id) = prev.course_id else {
            return;
        };
        let topic_id = prev.topic.topic_id;
        let Some(page_ix) = self.current_preview_page() else {
            return;
        };
        let unit = if prev.kind.eq_ignore_ascii_case("PPTX") {
            "Slide"
        } else {
            "Page"
        };
        let label = format!("{unit} {}", page_ix + 1);
        let added = self
            .annotations
            .toggle_bookmark(course_id, topic_id, page_ix, label.clone());
        self.push_toast(if added {
            format!("Bookmarked {label}")
        } else {
            format!("Removed bookmark on {label}")
        });
    }

    /// Saves the currently selected PDF/Office text as a local highlight.
    pub fn highlight_current_preview_selection(&mut self) {
        let Some(selected) = self.preview_selected_text() else {
            self.push_toast("Select text in the document first to highlight it");
            return;
        };
        let Some(prev) = &self.doc_preview else {
            return;
        };
        let Some(course_id) = prev.course_id else {
            return;
        };
        let topic_id = prev.topic.topic_id;
        let page_ix = prev
            .selection
            .as_ref()
            .map(|sel| sel.anchor.0.min(sel.focus.0))
            .or_else(|| self.current_preview_page())
            .unwrap_or(0);
        let id = self
            .annotations
            .add_highlight(course_id, topic_id, page_ix, selected, "accent");
        if id != 0 {
            self.annotations_drawer_open = true;
            self.push_toast(format!("Saved highlight on page {}", page_ix + 1));
        }
    }

    /// Rebuilds/updates the local cross-document full-text index in the background.
    /// Runs filesystem probing and document extraction completely off the UI thread
    /// on `spawn_bulk` so interactive API requests on `spawn_bg` are never starved.
    pub fn rebuild_full_text_index(&mut self, notify: bool) {
        if self.index_loading || self.full_text_indexing || self.clearing_file_cache {
            return;
        }
        self.full_text_indexing = true;
        let epoch = self.index_epoch;
        let revision = self.index_revision;
        let existing_meta = self.full_text.existing_file_meta();
        let manifest = self.downloads.clone();
        let tocs: Vec<(u64, Arc<Toc>)> = self
            .content_cache
            .iter()
            .map(|(&cid, toc)| (cid, Arc::clone(toc)))
            .collect();

        self.spawn_bulk(move |tx, waker| {
            let mut work: Vec<(u64, u64, String, String, PathBuf)> = Vec::new();
            let mut topic_titles: HashMap<(u64, u64), String> = HashMap::new();
            fn collect_files(
                cid: u64,
                mods: &[Module],
                manifest: &cache::DownloadManifest,
                work: &mut Vec<(u64, u64, String, String, PathBuf)>,
                titles: &mut HashMap<(u64, u64), String>,
            ) {
                for m in mods {
                    for t in &m.topics {
                        titles.insert((cid, t.topic_id), t.title.clone());
                        if let Some(path) = cache::cached_resource_path_with_manifest(t, manifest) {
                            work.push((cid, t.topic_id, t.title.clone(), t.kind(), path));
                        }
                    }
                    collect_files(cid, &m.modules, manifest, work, titles);
                }
            }
            for (cid, toc) in &tocs {
                collect_files(*cid, &toc.modules, &manifest, &mut work, &mut topic_titles);
            }

            let mut new_docs = Vec::new();
            for (cid, tid, title, kind, path) in &work {
                if let Some(doc) = full_text::FullTextIndex::extract_file_doc(
                    *cid,
                    *tid,
                    title,
                    kind,
                    path,
                    existing_meta.get(&(*cid, *tid)),
                ) {
                    new_docs.push(doc);
                }
            }
            let notes: Vec<(u64, u64, String, String)> = cache::list_notes()
                .into_iter()
                .map(|(cid, tid, body)| {
                    let title = topic_titles
                        .get(&(cid, tid))
                        .cloned()
                        .unwrap_or_else(|| format!("Topic {tid}"));
                    (cid, tid, title, body)
                })
                .collect();
            let updated = new_docs.len();
            let known: HashSet<_> = tocs.iter().map(|(cid, _)| *cid).collect();
            let present: HashSet<_> = work
                .iter()
                .map(|(cid, tid, ..)| (*cid, *tid, false))
                .chain(notes.iter().map(|(cid, tid, ..)| (*cid, *tid, true)))
                .collect();
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                if s.index_epoch != epoch {
                    s.full_text_indexing = false;
                    return;
                }
                if s.index_revision != revision {
                    s.full_text_indexing = false;
                    s.rebuild_full_text_index(notify);
                    return;
                }
                let mut changed = s.full_text.prune(&known, &present) || !new_docs.is_empty();
                for doc in new_docs {
                    s.full_text.upsert_doc(doc);
                }
                for (cid, tid, title, body) in notes {
                    changed |= s.full_text.upsert_note(cid, tid, &title, &body);
                }
                if changed {
                    s.index_revision += 1;
                    s.full_text.save();
                }
                s.full_text_indexing = false;
                s.bump_data_rev();
                if notify {
                    let total = s.full_text.len();
                    s.push_toast(format!(
                        "Search index ready ({total} documents, {updated} newly indexed)"
                    ));
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Exports all bookmarks, highlights, and study notes for the active course to Markdown.
    pub fn export_course_revision_sheet(&mut self) {
        let Some(course) = self.course.clone() else {
            self.push_toast("Open a course first to export its revision sheet");
            return;
        };
        let cid = course.id;
        let title = course.title().to_owned();
        let mut topic_titles = HashMap::new();
        if let Some(toc) = self.content_cache.get(&cid) {
            fn gather(mods: &[Module], map: &mut HashMap<u64, String>) {
                for m in mods {
                    for t in &m.topics {
                        map.insert(t.topic_id, t.title.clone());
                    }
                    gather(&m.modules, map);
                }
            }
            gather(&toc.modules, &mut topic_titles);
        }
        let store = self.annotations.clone();
        self.spawn_bg(move |tx, waker| {
            let msg = match store.export_revision_sheet(cid, &title, &topic_titles) {
                Ok(Some(path)) => {
                    let _ = crate::platform::show_in_folder(&path);
                    format!("Saved revision sheet to {}", path.display())
                }
                Ok(None) => "No bookmarks, highlights, or notes found for this course".to_owned(),
                Err(e) => format!("Revision export failed: {e}"),
            };
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| s.push_toast(msg))));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Starts a Quick Drill session from flashcards extracted from the current course's study notes.
    pub fn start_course_note_flashcards(&mut self) {
        let Some(course) = self.course.clone() else {
            self.push_toast("Open a course first to drill note flashcards");
            return;
        };
        let cid = course.id;
        let title = course.title().to_owned();
        let mut topic_titles = HashMap::new();
        if let Some(toc) = self.content_cache.get(&cid) {
            fn gather(mods: &[Module], map: &mut HashMap<u64, String>) {
                for m in mods {
                    for t in &m.topics {
                        map.insert(t.topic_id, t.title.clone());
                    }
                    gather(&m.modules, map);
                }
            }
            gather(&toc.modules, &mut topic_titles);
        }
        self.spawn_bulk(move |tx, waker| {
            let mut cards = Vec::new();
            for (tid, body) in cache::list_notes_for_course(cid) {
                let ttitle = topic_titles
                    .get(&tid)
                    .cloned()
                    .unwrap_or_else(|| format!("Topic {tid}"));
                cards.extend(flashcards::from_markdown_note(&ttitle, &body));
            }
            let drill = flashcards::FlashcardDrill::new(format!("{title} Notes"), cards);
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| match drill {
                Some(d) => s.flashcard_drill = Some(d),
                None => {
                    s.push_toast("No Q:/A: or ## Heading flashcards found in this course's notes")
                }
            })));
            if let Some(w) = waker {
                w();
            }
        });
    }

    /// Exports flashcards from the current course's notes to an Anki-ready TSV file.
    pub fn export_course_note_flashcards(&mut self) {
        let Some(course) = self.course.clone() else {
            self.push_toast("Open a course first to export flashcards");
            return;
        };
        let cid = course.id;
        let title = course.title().to_owned();
        let mut topic_titles = HashMap::new();
        if let Some(toc) = self.content_cache.get(&cid) {
            fn gather(mods: &[Module], map: &mut HashMap<u64, String>) {
                for m in mods {
                    for t in &m.topics {
                        map.insert(t.topic_id, t.title.clone());
                    }
                    gather(&m.modules, map);
                }
            }
            gather(&toc.modules, &mut topic_titles);
        }
        self.spawn_bulk(move |tx, waker| {
            let mut cards = Vec::new();
            for (tid, body) in cache::list_notes_for_course(cid) {
                let ttitle = topic_titles
                    .get(&tid)
                    .cloned()
                    .unwrap_or_else(|| format!("Topic {tid}"));
                cards.extend(flashcards::from_markdown_note(&ttitle, &body));
            }
            let msg = if cards.is_empty() {
                "No Q:/A: or ## Heading flashcards found in this course's notes".to_owned()
            } else {
                match flashcards::export_anki_tsv(&title, &cards) {
                    Ok(path) => {
                        let _ = crate::platform::show_in_folder(&path);
                        format!("Exported {} flashcards to {}", cards.len(), path.display())
                    }
                    Err(e) => format!("Flashcard export failed: {e}"),
                }
            };
            let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| s.push_toast(msg))));
            if let Some(w) = waker {
                w();
            }
        });
    }
}

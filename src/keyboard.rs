use super::*;

impl RustZone {
    pub fn run_palette_action(&mut self, action: PaletteAction) {
        if let PaletteAction::PushScope(scope) = action {
            self.push_palette_scope(scope);
            return;
        }
        if let PaletteAction::ApplyTheme(target) = action {
            self.palette_theme_restore = None;
            self.state.theme_override = target.clone();
            self.state.save();
            self.reload_theme();
            self.close_palette(None);
            let label = target.as_deref().unwrap_or("System / Default");
            self.push_toast(format!("Theme: {label}"));
            return;
        }
        self.close_palette(None);
        match action {
            PaletteAction::View(v) => self.set_view(v),
            PaletteAction::Course(id) => {
                if let Some(c) = self.courses.iter().find(|c| c.id == id).cloned() {
                    self.open_course(c);
                }
            }
            PaletteAction::Topic(cid, tid) => self.jump_to_topic(cid, tid),
            PaletteAction::TopicAtPage(cid, tid, page_ix) => {
                self.jump_to_topic_at_page(cid, tid, page_ix)
            }
            PaletteAction::OpenNote(cid, tid) => {
                let title = self
                    .course_topic(cid, tid)
                    .map(|t| t.title.clone())
                    .unwrap_or_else(|| format!("Topic {tid}"));
                self.open_note_editor(cid, tid, title);
            }
            PaletteAction::RebuildFullTextIndex => self.rebuild_full_text_index(true),
            PaletteAction::ExportRevisionSheet => self.export_course_revision_sheet(),
            PaletteAction::StartNoteFlashcards => self.start_course_note_flashcards(),
            PaletteAction::Assignment(cid, fid) => self.open_assignment(cid, fid, None),
            PaletteAction::Quiz(cid, qid) => self.open_quiz(cid, qid),
            PaletteAction::Refresh => self.refresh(),
            PaletteAction::BrowserLogin => self.start_browser_login(false),
            PaletteAction::CookieModal => self.cookie_modal = true,
            PaletteAction::Settings => self.open_settings(),
            PaletteAction::Onboarding => self.open_onboarding(),
            PaletteAction::ToggleProseFont => {
                self.state.reader_prose_font = !self.state.reader_prose_font;
                self.state.save();
            }
            PaletteAction::ToggleReducedMotion => {
                self.state.reduced_motion = !self.state.reduced_motion;
                motion::set_reduced_motion(self.state.reduced_motion);
                self.state.save();
                self.push_toast(if self.state.reduced_motion {
                    "Instant transitions enabled"
                } else {
                    "Crisp transitions enabled"
                });
            }
            PaletteAction::ToggleSidebar => {
                self.state.sidebar_open = !self.state.sidebar_open;
                self.state.save();
            }
            PaletteAction::ResetLayouts => {
                self.state.reset_layouts();
                self.state.save();
                self.push_toast("Reset pane layouts to default");
            }
            PaletteAction::PushScope(_) | PaletteAction::ApplyTheme(_) => unreachable!(),
        }
    }

    /// Preview-phase global key handler (runs before focus traversal / Tab handling).
    /// Enter in a sign-in form: moves to the first empty field, or signs in.
    pub(crate) fn submit_credentials_form(&mut self, onboarding: bool, tx: &mut Tx) {
        if self.auth_in_progress {
            return;
        }
        let (username, password) = if onboarding {
            ("onboard/username", "onboard/password")
        } else {
            ("settings/username", "settings/password")
        };
        if self.cred_username_edit.text.trim().is_empty() {
            tx.focus(username, false);
        } else if self.cred_password_edit.text.is_empty() {
            tx.focus(password, false);
        } else {
            tx.blur();
            if onboarding {
                self.submit_onboarding_login();
            } else {
                self.save_dmu_credentials();
            }
        }
    }

    pub(super) fn on_key_preview(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        // Track physical modifier press/release for Hold-Alt hints and Ctrl+Tab MRU commit.
        if let Key::Modifier { modifier, pressed } = event.key {
            match modifier {
                rune::Modifier::AltLeft | rune::Modifier::AltRight => {
                    if pressed
                        && !event.mods.ctrl
                        && !event.mods.cmd
                        && !event.mods.shift
                        && !self.palette_open
                        && !self.settings_modal
                        && !self.mru_switcher_open
                    {
                        if self.alt_pressed_at.is_none() {
                            self.alt_pressed_at = Some(std::time::Instant::now());
                            tx.wake_after(std::time::Duration::from_millis(180));
                        }
                    } else {
                        self.alt_pressed_at = None;
                        self.alt_hints_visible = false;
                    }
                    return false;
                }
                rune::Modifier::ControlLeft | rune::Modifier::ControlRight => {
                    self.ctrl_held = pressed;
                    if !pressed && self.mru_switcher_open {
                        let ix = self
                            .mru_switcher_selected
                            .min(self.mru_entries.len().saturating_sub(1));
                        if let Some(entry) = self.mru_entries.get(ix).cloned() {
                            self.activate_mru(entry.target);
                        } else {
                            self.mru_switcher_open = false;
                        }
                        return true;
                    }
                    return false;
                }
                _ => return false,
            }
        }

        // The panel's search field has focus, so `?` has to close it before it is typed.
        if self.help_open
            && self.help_edit.text.is_empty()
            && matches!(&event.key, Key::Text(t) if t == "?")
        {
            self.toggle_help(tx);
            return true;
        }

        // Handle result navigation before the focused search field consumes arrows
        // or Rune moves focus on Tab.
        if self.palette_open {
            if event.key == Key::Tab && !event.mods.shift {
                let results = self.palette_results();
                if let Some(item) = results.get(self.palette_selected) {
                    if let PaletteAction::Course(cid) = item.action {
                        let title = item.title.clone();
                        self.push_palette_scope(PaletteScope::Course { id: cid, title });
                        tx.focus("palette/input", false);
                        return true;
                    }
                    if let PaletteAction::PushScope(scope) = &item.action {
                        self.push_palette_scope(scope.clone());
                        tx.focus("palette/input", false);
                        return true;
                    }
                }
            }
            let move_next = event.key == Key::Down
                || (event.key == Key::Tab && !event.mods.shift)
                || (event.mods.ctrl
                    && matches!(&event.key, Key::Text(c) if c.eq_ignore_ascii_case("n")));
            let move_prev = event.key == Key::Up
                || (event.key == Key::Tab && event.mods.shift)
                || (event.mods.ctrl
                    && matches!(&event.key, Key::Text(c) if c.eq_ignore_ascii_case("p")));
            if move_next || move_prev || matches!(event.key, Key::PageDown | Key::PageUp) {
                let len = self.palette_results().len();
                if len > 0 {
                    use crate::views::PALETTE_PAGE as PAGE;
                    let current = self.palette_selected.min(len - 1);
                    self.palette_selected = match event.key {
                        Key::PageDown => (current + PAGE).min(len - 1),
                        Key::PageUp => current.saturating_sub(PAGE),
                        _ if move_next => (current + 1) % len,
                        _ => (current + len - 1) % len,
                    };
                    self.sync_palette_theme_preview();
                    self.reveal_palette_selection(tx);
                }
                return true;
            }
        }

        // Ctrl+Tab MRU quick-flip / switcher overlay (must run before Rune's Tab focus traversal)
        if event.key == Key::Tab
            && event.mods.ctrl
            && !self.palette_open
            && !self.settings_modal
            && !self.onboarding_open
            && self.mru_entries.len() >= 2
        {
            let len = self.mru_entries.len();
            if !self.mru_switcher_open {
                self.mru_switcher_open = true;
                self.mru_switcher_selected = if event.mods.shift { len - 1 } else { 1 };
            } else if event.mods.shift {
                self.mru_switcher_selected = (self.mru_switcher_selected + len - 1) % len;
            } else {
                self.mru_switcher_selected = (self.mru_switcher_selected + 1) % len;
            }
            return true;
        }
        false
    }

    pub(super) fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        // Any non-modifier key cancels Hold-Alt dwell so Alt+Tab / Alt+Left never flash hints.
        if !event.mods.alt {
            self.alt_pressed_at = None;
            self.alt_hints_visible = false;
        }

        // Alt+1..6 quick course tab switch when inside a course
        if event.mods.alt
            && !event.mods.ctrl
            && !event.mods.cmd
            && !self.palette_open
            && !self.settings_modal
            && self.view == View::Course
            && self.doc_preview.is_none()
            && self.reader.is_none()
            && self.assignment.is_none()
            && self.quiz.is_none()
            && let Key::Text(ref t) = event.key
            && let Some(digit) = t
                .chars()
                .next()
                .filter(|c| t.len() == 1 && ('1'..='6').contains(c))
        {
            let idx = (digit as u8 - b'1') as usize;
            let teaching = self
                .course
                .as_ref()
                .is_some_and(|c| self.has_teaching_access(c.id))
                && matches!(self.course_tab, CourseTab::Teaching(_));
            let target = if teaching {
                [
                    CourseTab::Teaching(lecturer_manage::ManageTab::Create),
                    CourseTab::Teaching(lecturer_manage::ManageTab::Items),
                    CourseTab::Teaching(lecturer_manage::ManageTab::Marking),
                    CourseTab::Teaching(lecturer_manage::ManageTab::Classlist),
                    CourseTab::Teaching(lecturer_manage::ManageTab::AtRisk),
                ]
                .get(idx)
                .copied()
            } else {
                [
                    CourseTab::Activity,
                    CourseTab::Content,
                    CourseTab::Files,
                    CourseTab::Quizzes,
                    CourseTab::Grades,
                    CourseTab::Tools,
                ]
                .get(idx)
                .copied()
            };
            if let Some(tab) = target {
                self.alt_pressed_at = None;
                self.alt_hints_visible = false;
                self.set_course_tab(tab);
                return true;
            }
        }

        // Ctrl+Tab MRU quick-flip / switcher overlay
        if event.key == Key::Tab
            && event.mods.ctrl
            && !self.palette_open
            && !self.settings_modal
            && !self.onboarding_open
            && self.mru_entries.len() >= 2
        {
            let len = self.mru_entries.len();
            if !self.mru_switcher_open {
                self.mru_switcher_open = true;
                self.mru_switcher_selected = if event.mods.shift { len - 1 } else { 1 };
            } else if event.mods.shift {
                self.mru_switcher_selected = (self.mru_switcher_selected + len - 1) % len;
            } else {
                self.mru_switcher_selected = (self.mru_switcher_selected + 1) % len;
            }
            return true;
        }
        if self.mru_switcher_open {
            match event.key {
                Key::Escape => {
                    self.mru_switcher_open = false;
                    return true;
                }
                Key::Enter => {
                    let ix = self
                        .mru_switcher_selected
                        .min(self.mru_entries.len().saturating_sub(1));
                    if let Some(entry) = self.mru_entries.get(ix).cloned() {
                        self.activate_mru(entry.target);
                    } else {
                        self.mru_switcher_open = false;
                    }
                    return true;
                }
                Key::Down => {
                    let len = self.mru_entries.len().max(1);
                    self.mru_switcher_selected = (self.mru_switcher_selected + 1) % len;
                    return true;
                }
                Key::Up => {
                    let len = self.mru_entries.len().max(1);
                    self.mru_switcher_selected = (self.mru_switcher_selected + len - 1) % len;
                    return true;
                }
                _ => {}
            }
        }

        if self.flashcard_drill.is_some() {
            match event.key {
                Key::Escape => {
                    self.flashcard_drill = None;
                    return true;
                }
                Key::Enter => {
                    if let Some(d) = &mut self.flashcard_drill {
                        if d.is_finished() {
                            self.flashcard_drill = None;
                        } else {
                            d.flip();
                        }
                    }
                    return true;
                }
                Key::Text(ref t) if t == " " => {
                    let typing_blank = self
                        .flashcard_drill
                        .as_ref()
                        .is_some_and(|d| !d.flipped && !d.blank_edits.is_empty());
                    if typing_blank {
                        return false;
                    }
                    if let Some(d) = &mut self.flashcard_drill {
                        if d.is_finished() {
                            self.flashcard_drill = None;
                        } else {
                            d.flip();
                        }
                    }
                    return true;
                }
                Key::Right => {
                    if let Some(d) = &mut self.flashcard_drill
                        && d.flipped
                    {
                        d.mark_got_it();
                    }
                    return true;
                }
                Key::Left => {
                    if let Some(d) = &mut self.flashcard_drill
                        && d.flipped
                    {
                        d.mark_review_again();
                    }
                    return true;
                }
                Key::Text(ref t) if t.eq_ignore_ascii_case("g") => {
                    if let Some(d) = &mut self.flashcard_drill
                        && d.flipped
                    {
                        d.mark_got_it();
                    }
                    return true;
                }
                Key::Text(ref t) if t.eq_ignore_ascii_case("r") => {
                    if let Some(d) = &mut self.flashcard_drill
                        && d.flipped
                    {
                        d.mark_review_again();
                    }
                    return true;
                }
                _ => return false,
            }
        }

        if self.notification_limit > 0 {
            if event.key == Key::Escape {
                self.notification_limit = 0;
            }
            return true;
        }
        // Ctrl+B: toggle bookmark on current document preview page
        if (event.mods.ctrl || event.mods.cmd)
            && !event.mods.alt
            && self.doc_preview.is_some()
            && matches!(&event.key, Key::Text(t) if t.eq_ignore_ascii_case("b"))
        {
            self.toggle_current_preview_bookmark();
            return true;
        }

        // Media playback speed shortcuts: `,` slower, `.` faster
        if !event.mods.ctrl
            && !event.mods.cmd
            && !event.mods.alt
            && self.note_editor.is_none()
            && self
                .doc_preview
                .as_ref()
                .is_some_and(|p| p.player.is_some())
        {
            match &event.key {
                Key::Text(t) if t == "," => {
                    self.media_step_rate(-1);
                    return true;
                }
                Key::Text(t) if t == "." => {
                    self.media_step_rate(1);
                    return true;
                }
                _ => {}
            }
        }

        if event.key == Key::Escape && tx.focused() == Some("lecturer/snippet-filter") {
            self.snippet_filter.clear();
            tx.blur();
            return true;
        }

        // N opens the next submission to mark, from the list or from another submission.
        if !event.mods.ctrl
            && !event.mods.cmd
            && !event.mods.alt
            && self.view == View::Course
            && self.course_tab == CourseTab::Teaching(lecturer_manage::ManageTab::Marking)
            && self.lecturer.manage.folder.is_some()
            && !self.lecturer.manage.loading
            && self.doc_preview.is_none()
            && self.context_menu.is_none()
            && !self.palette_open
            && !self.settings_modal
            && !self.help_open
            && self.note_editor.is_none()
            && !tx.text_focused()
            && let Key::Text(ref t) = event.key
        {
            if t.eq_ignore_ascii_case("n") {
                self.mark_next();
                return true;
            }
            if t.eq_ignore_ascii_case("c") && self.lecturer.manage.selected_entry.is_some() {
                tx.focus("lecturer/snippet-filter", false);
                return true;
            }
        }

        // Keyboard-first lecturer marking: [ / ] switch student, 1-9 score active rubric criterion
        if !event.mods.ctrl
            && !event.mods.cmd
            && !event.mods.alt
            && self.view == View::Course
            && self.course_tab == CourseTab::Teaching(lecturer_manage::ManageTab::Marking)
            && self.lecturer.manage.selected_entry.is_some()
            && !self.snippet_form_open
            && !self.palette_open
            && !self.settings_modal
            && self.note_editor.is_none()
            && let Key::Text(ref t) = event.key
        {
            if t == "["
                && let Some(idx) = self.lecturer.manage.selected_entry
                && idx > 0
            {
                self.lecturer.manage.select_entry(idx - 1);
                self.lecturer_active_criterion = 0;
                return true;
            }
            if t == "]"
                && let Some(idx) = self.lecturer.manage.selected_entry
                && idx + 1 < self.lecturer.manage.entries.len()
            {
                self.lecturer.manage.select_entry(idx + 1);
                self.lecturer_active_criterion = 0;
                return true;
            }
            if t.len() == 1
                && let Some(ch) = t.chars().next()
                && ('1'..='9').contains(&ch)
                && !self.lecturer.manage.criteria.is_empty()
            {
                let len = self.lecturer.manage.criteria.len();
                let ix = self.lecturer_active_criterion.min(len - 1);
                self.lecturer.manage.criteria[ix].score = rune::TextEdit::new(t);
                self.lecturer_active_criterion = (ix + 1) % len;
                return true;
            }
        }

        if self.settings_modal && self.font_dropdown_open {
            return self.font_picker_key(event, tx);
        }
        if self.lecturer.content_add_open && self.content_add_key(event, tx) {
            return true;
        }
        if self.view == View::Course
            && (matches!(self.course_tab, CourseTab::Teaching(_))
                || (self.course_tab == CourseTab::Content
                    && matches!(
                        self.lecturer.content_mode,
                        lecturer::ContentMode::Create | lecturer::ContentMode::Manage
                    )))
            && self.doc_preview.is_none()
            && self.reader.is_none()
            && event.is_command('s')
        {
            match self.lecturer.manage.tab {
                lecturer_manage::ManageTab::Create => self.save_lecturer_draft(),
                lecturer_manage::ManageTab::Items => self.save_lecturer_changes(),
                lecturer_manage::ManageTab::Marking => self.save_lecturer_feedback(false),
                lecturer_manage::ManageTab::Classlist | lecturer_manage::ManageTab::AtRisk => {}
            }
            return true;
        }
        if self.context_menu.is_some() {
            return self.context_key(event, tx);
        }
        if event.is_command('v') && self.paste_lecturer_attachments() {
            return true;
        }
        // Global Cmd/Ctrl shortcuts
        if event.is_command('v')
            && self.doc_preview.is_none()
            && self.reader.is_none()
            && !self.palette_open
            && !tx.text_focused()
        {
            if self.assignment.is_some() {
                self.paste_assignment_files();
                return true;
            }
            if self.view == View::Course
                && self.course_tab == CourseTab::Content
                && let Some(tid) = self.selected_content_topic().map(|t| t.topic_id)
                && matches!(
                    self.content_previews.get(&tid),
                    Some(ContentPreview::Assignment { submit, .. }) if !submit.submitting
                )
            {
                self.paste_inspector_assignment_files(tid);
                return true;
            }
        }

        // Copy / Select-All for rendered PDF preview
        if event.is_command('c')
            && self.doc_preview.is_some()
            && !self.palette_open
            && !tx.text_focused()
            && let Some(selected) = self.preview_selected_text()
        {
            tx.copy(selected);
            self.push_toast("Copied to clipboard");
            return true;
        }
        if event.is_command('a')
            && self
                .doc_preview
                .as_ref()
                .is_some_and(|p| !p.text_mode && p.office.is_none())
            && !self.palette_open
            && !tx.text_focused()
            && self.select_all_preview_text()
        {
            return true;
        }

        if event.is_command('k') {
            if self.palette_open {
                self.close_palette(Some(tx));
            } else {
                self.open_palette(tx);
            }
            return true;
        }
        if event.is_command('r') {
            self.refresh();
            return true;
        }
        if event.is_command(',') {
            self.open_settings();
            return true;
        }
        if event.is_command('\\') {
            self.state.sidebar_open = !self.state.sidebar_open;
            self.state.save();
            return true;
        }
        if event.is_command('s') && self.note_editor.is_some() {
            self.save_and_close_note_editor();
            return true;
        }
        if event.is_command('+') || event.is_command('=') {
            if self.doc_preview.is_some() {
                self.set_preview_zoom_target(1.18, None);
            } else {
                self.adjust_ui_font_size(1.0);
            }
            return true;
        }
        if event.is_command('-') {
            if self.doc_preview.is_some() {
                self.set_preview_zoom_target(1.0 / 1.18, None);
            } else {
                self.adjust_ui_font_size(-1.0);
            }
            return true;
        }
        if event.is_command('0') {
            if self.doc_preview.is_some() {
                self.set_preview_zoom_target(0.0, None);
            } else {
                self.reset_ui_font_size();
            }
            return true;
        }

        // Escape dismisses topmost overlay / modal / viewer
        if event.key == Key::Escape {
            if self.lecturer.teach_menu_open
                || self.lecturer.show_drafts
                || self.lecturer.show_modules
                || self.lecturer.active_dropdown.is_some()
                || self.lecturer.quiz.settings_open.is_some()
            {
                self.lecturer.teach_menu_open = false;
                self.lecturer.show_drafts = false;
                self.lecturer.show_modules = false;
                self.lecturer.active_dropdown = None;
                self.lecturer.quiz.settings_open = None;
                return true;
            }
            if self.lightbox_image.is_some() {
                self.lightbox_image = None;
                return true;
            }
            if self.palette_open {
                if self.pop_palette_scope() {
                    tx.focus("palette/input", false);
                } else {
                    self.close_palette(Some(tx));
                }
                return true;
            }
            if self.help_open {
                self.help_open = false;
                return true;
            }
            if self.note_editor.is_some() {
                self.save_and_close_note_editor();
                return true;
            }
            if self.settings_modal {
                self.settings_modal = false;
                return true;
            }
            if std::mem::take(&mut self.nav_more_open) {
                return true;
            }
            if self.calendars.open.take().is_some() || self.calendars.renaming.take().is_some() {
                return true;
            }
            if self.calendars.dialog {
                self.calendars.dialog = false;
                return true;
            }
            if self.cookie_modal {
                self.cookie_modal = false;
                return true;
            }
            if self.searching {
                self.searching = false;
                self.search_edit.clear();
                self.rebuild_visible_courses();
                self.rebuild_rows();
                tx.blur();
                return true;
            }
            if self.doc_preview.is_some() {
                if self.dismiss_preview_marks() {
                    return true;
                }
                self.navigate_back();
                return true;
            }
            if self.reader.is_some() || self.quiz.is_some() || self.assignment.is_some() {
                self.navigate_back();
                return true;
            }
            if self.course_search_visible()
                && self.course_search.files_return.is_none()
                && (tx.focused() == Some("course/search")
                    || !self.course_search.edit.text.is_empty())
            {
                self.course_search.edit.clear();
                tx.blur();
                return true;
            }
            if self.onboarding_open {
                self.finish_onboarding();
                return true;
            }
            if self.view != View::Courses {
                self.navigate_back();
                return true;
            }
            return false;
        }

        // Command palette navigation
        if self.palette_open {
            if event.key == Key::Backspace
                && self.palette_edit.text.is_empty()
                && self.pop_palette_scope()
            {
                tx.focus("palette/input", false);
                return true;
            }
            if event.key == Key::Enter {
                let results = self.palette_results();
                if let Some(item) = results.get(self.palette_selected) {
                    let act = item.action.clone();
                    let stays_open = matches!(act, PaletteAction::PushScope(_));
                    self.run_palette_action(act);
                    if stays_open {
                        tx.focus("palette/input", false);
                    }
                }
                return true;
            }
            return false;
        }

        // Enter submits credential forms in Onboarding and Settings → Account
        if event.key == Key::Enter && !self.auth_in_progress && instance::dmu() {
            if self.onboarding_open && self.onboarding_step == 1 {
                let signed_in =
                    self.onboarding_signed_in || (!self.offline && self.client.is_some());
                if signed_in {
                    self.onboarding_step = 2;
                    return true;
                }
                if !self.cred_username_edit.text.trim().is_empty() {
                    self.submit_credentials_form(true, tx);
                    return true;
                }
            } else if self.settings_modal
                && self.settings_tab == 1
                && !self.cred_username_edit.text.trim().is_empty()
            {
                self.submit_credentials_form(false, tx);
                return true;
            }
        }

        // Ignore single-key shortcuts while typing in a text field
        if tx.text_focused() {
            return false;
        }

        // Page shortcuts must not act behind the shortcuts panel.
        if self.help_open {
            return false;
        }

        let modal_open = self.settings_modal
            || self.cookie_modal
            || self.calendars.dialog
            || self.calendars.open.is_some()
            || self.onboarding_open
            || self.lightbox_image.is_some()
            || self.note_editor.is_some();
        if !modal_open {
            if ((event.mods.alt && event.key == Key::Left) || event.is_command('['))
                && self.can_navigate_back()
            {
                self.navigate_back();
                return true;
            }
            if ((event.mods.alt && event.key == Key::Right) || event.is_command(']'))
                && self.can_navigate_forward()
            {
                self.navigate_forward();
                return true;
            }
        }

        // Quiz keyboard-first navigation (j/k, a-e / 1-9 to pick option, f to flag)
        if let Some(qs) = &mut self.quiz
            && let Some(data) = &qs.page_data
            && !qs.confirm_submit
            && !qs.submitted
        {
            let q_count = data.questions.len();
            if q_count > 0 {
                match &event.key {
                    Key::Down | Key::Text(_)
                        if matches!(&event.key, Key::Down)
                            || matches!(&event.key, Key::Text(t) if t == "j") =>
                    {
                        qs.focused_question = (qs.focused_question + 1).min(q_count - 1);
                        let ix = qs.focused_question;
                        tx.scroll_center_in("scroll/quiz-questions", format!("quiz/q/{ix}"));
                        tx.scroll_into_view_in("scroll/quiz-nav", format!("quiz/nav/{ix}"));
                        return true;
                    }
                    Key::Up | Key::Text(_)
                        if matches!(&event.key, Key::Up)
                            || matches!(&event.key, Key::Text(t) if t == "k") =>
                    {
                        qs.focused_question = qs.focused_question.saturating_sub(1);
                        let ix = qs.focused_question;
                        tx.scroll_center_in("scroll/quiz-questions", format!("quiz/q/{ix}"));
                        tx.scroll_into_view_in("scroll/quiz-nav", format!("quiz/nav/{ix}"));
                        return true;
                    }
                    Key::Text(t) if t == "f" => {
                        let ix = qs.focused_question;
                        self.toggle_quiz_flag(ix);
                        return true;
                    }
                    Key::Text(t) if t.len() == 1 => {
                        let ch = t.chars().next().unwrap();
                        let opt_ix = if ('1'..='9').contains(&ch) {
                            Some((ch as u8 - b'1') as usize)
                        } else {
                            None
                        };
                        if let Some(o_ix) = opt_ix {
                            let q_ix = qs.focused_question;
                            if let Some(val) = data
                                .questions
                                .get(q_ix)
                                .and_then(|q| q.options.get(o_ix))
                                .map(|o| o.value.clone())
                            {
                                self.select_quiz_option(q_ix, val);
                                return true;
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        if !modal_open
            && !event.mods.alt
            && self
                .doc_preview
                .as_ref()
                .is_some_and(|p| p.player.is_some())
        {
            match &event.key {
                Key::Text(k) if k == " " => {
                    self.media_toggle();
                    return true;
                }
                Key::Left => {
                    self.media_seek(-10.);
                    return true;
                }
                Key::Right => {
                    self.media_seek(10.);
                    return true;
                }
                _ => {}
            }
        }

        // PDF preview scroll & zoom shortcuts (j/k, arrows, Space/PgUp/PgDn, Shift+K/J, +, -, 0)
        if let Some(prev) = &self.doc_preview {
            let scroll_key = if prev.text_mode {
                "scroll/preview-text"
            } else {
                "scroll/preview"
            };
            match &event.key {
                Key::Down | Key::Text(_)
                    if matches!(&event.key, Key::Down)
                        || matches!(&event.key, Key::Text(t) if t == "j") =>
                {
                    if let Ok(mut g) = prev.scroll_pos.lock() {
                        g.0[1] += 180.0;
                        tx.scroll_to(scroll_key, g.0[0], g.0[1]);
                    }
                    return true;
                }
                Key::Up | Key::Text(_)
                    if matches!(&event.key, Key::Up)
                        || matches!(&event.key, Key::Text(t) if t == "k") =>
                {
                    if let Ok(mut g) = prev.scroll_pos.lock() {
                        g.0[1] = (g.0[1] - 180.0).max(0.0);
                        tx.scroll_to(scroll_key, g.0[0], g.0[1]);
                    }
                    return true;
                }
                Key::Right => {
                    if let Ok(mut g) = prev.scroll_pos.lock() {
                        g.0[0] += 140.0;
                        tx.scroll_to(scroll_key, g.0[0], g.0[1]);
                    }
                    return true;
                }
                Key::Left => {
                    if let Ok(mut g) = prev.scroll_pos.lock() {
                        g.0[0] = (g.0[0] - 140.0).max(0.0);
                        tx.scroll_to(scroll_key, g.0[0], g.0[1]);
                    }
                    return true;
                }
                Key::PageDown | Key::Text(_)
                    if matches!(&event.key, Key::PageDown)
                        || matches!(&event.key, Key::Text(t) if t == " ") =>
                {
                    if let Ok(mut g) = prev.scroll_pos.lock() {
                        let step = (g.1[1] * 0.85).max(360.0);
                        g.0[1] += step;
                        tx.scroll_to(scroll_key, g.0[0], g.0[1]);
                    }
                    return true;
                }
                Key::PageUp => {
                    if let Ok(mut g) = prev.scroll_pos.lock() {
                        let step = (g.1[1] * 0.85).max(360.0);
                        g.0[1] = (g.0[1] - step).max(0.0);
                        tx.scroll_to(scroll_key, g.0[0], g.0[1]);
                    }
                    return true;
                }
                Key::Text(t) if t == "K" || t == "+" || t == "=" => {
                    self.set_preview_zoom_target(1.18, None);
                    return true;
                }
                Key::Text(t) if t == "J" || t == "-" => {
                    self.set_preview_zoom_target(1.0 / 1.18, None);
                    return true;
                }
                Key::Text(t) if t == "0" => {
                    self.set_preview_zoom_target(0.0, None);
                    return true;
                }
                _ => {}
            }
        }

        if !modal_open
            && !event.mods.alt
            && !event.mods.ctrl
            && !event.mods.cmd
            && self.doc_preview.is_none()
            && self.reader.is_none()
            && self.assignment.is_none()
            && self.quiz.is_none()
            && self.view == View::Course
            && self.course_tab == CourseTab::Content
            && matches!(self.lecturer.content_mode, lecturer::ContentMode::Browse)
            && self.content_key(event, tx)
        {
            return true;
        }

        match &event.key {
            Key::Text(t) if t == "/" => {
                if self.course_search_visible() {
                    tx.focus("course/search", false);
                    return true;
                }
                self.searching = true;
                tx.focus("topbar/search", false);
                true
            }
            Key::Text(t) if t == "?" => {
                self.toggle_help(tx);
                true
            }
            Key::Text(t) if t == "1" => {
                if self.view == View::Course && self.reader.is_none() && self.doc_preview.is_none()
                {
                    self.set_course_tab(CourseTab::Activity);
                } else {
                    self.set_view(View::Courses);
                }
                true
            }
            Key::Text(t) if t == "2" => {
                if self.view == View::Course && self.reader.is_none() && self.doc_preview.is_none()
                {
                    self.set_course_tab(CourseTab::Content);
                } else {
                    self.set_view(View::Deadlines);
                }
                true
            }
            Key::Text(t) if t == "3" => {
                if self.view == View::Course && self.reader.is_none() && self.doc_preview.is_none()
                {
                    self.set_course_tab(CourseTab::Files);
                } else {
                    self.set_view(View::Announcements);
                }
                true
            }
            Key::Text(t) if t == "4" => {
                if self.view == View::Course && self.reader.is_none() && self.doc_preview.is_none()
                {
                    self.set_course_tab(CourseTab::Quizzes);
                } else {
                    self.set_view(View::Grades);
                }
                true
            }
            Key::Text(t)
                if t == "6"
                    && self.view == View::Course
                    && self.reader.is_none()
                    && self.doc_preview.is_none() =>
            {
                self.set_course_tab(CourseTab::Tools);
                true
            }
            Key::Text(t) if t == "5" => {
                if self.view == View::Course && self.reader.is_none() && self.doc_preview.is_none()
                {
                    self.set_course_tab(CourseTab::Grades);
                } else {
                    self.set_view(View::Calendar);
                }
                true
            }
            Key::Left | Key::Right
                if !modal_open
                    && self.view == View::Calendar
                    && self.reader.is_none()
                    && self.doc_preview.is_none()
                    && self.assignment.is_none()
                    && self.quiz.is_none() =>
            {
                self.step_calendar(if event.key == Key::Left { -1 } else { 1 });
                true
            }
            Key::Text(t) if t == "r" => {
                self.refresh();
                true
            }
            Key::Text(t) if t == "y" => self.yank_selected_file(),
            Key::Backspace if !modal_open && self.can_navigate_back() => {
                self.navigate_back();
                true
            }
            _ => {
                if !modal_open && !event.mods.alt && !event.mods.ctrl && !event.mods.cmd {
                    let scroll_key = if self.reader.is_some() {
                        Some("scroll/reader")
                    } else if self.assignment.is_some() {
                        Some("scroll/assignment")
                    } else if self.quiz.is_none() && self.doc_preview.is_none() {
                        self.destination().scroll_key()
                    } else {
                        None
                    };
                    if let Some(sk) = scroll_key {
                        let dest = self.destination();
                        let step_scroll = |s: &RustZone, delta: f32, tx: &mut Tx| {
                            let (x, next_y) = if let Ok(mut mem) = s.scroll_memory.lock() {
                                let cur = mem.offsets.entry(dest).or_insert([0.0, 0.0]);
                                cur[1] = (cur[1] + delta).max(0.0);
                                (cur[0], cur[1])
                            } else {
                                (0.0, delta.max(0.0))
                            };
                            tx.scroll_to_with(sk, x, next_y, motion::snappy());
                        };
                        match &event.key {
                            Key::PageDown => {
                                tx.scroll_page(sk, 1);
                                return true;
                            }
                            Key::Text(t) if t == " " => {
                                tx.scroll_page(sk, 1);
                                return true;
                            }
                            Key::PageUp => {
                                tx.scroll_page(sk, -1);
                                return true;
                            }
                            Key::Home => {
                                tx.scroll_to(sk, 0.0, 0.0);
                                return true;
                            }
                            Key::Text(t) if t == "g" => {
                                tx.scroll_to(sk, 0.0, 0.0);
                                return true;
                            }
                            Key::End => {
                                tx.scroll_to_bottom(sk);
                                return true;
                            }
                            Key::Text(t) if t == "G" => {
                                tx.scroll_to_bottom(sk);
                                return true;
                            }
                            Key::Down => {
                                step_scroll(self, 140.0, tx);
                                return true;
                            }
                            Key::Text(t) if t == "j" => {
                                step_scroll(self, 140.0, tx);
                                return true;
                            }
                            Key::Up => {
                                step_scroll(self, -140.0, tx);
                                return true;
                            }
                            Key::Text(t) if t == "k" => {
                                step_scroll(self, -140.0, tx);
                                return true;
                            }
                            _ => {}
                        }
                    }
                }
                false
            }
        }
    }
}

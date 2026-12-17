use super::*;

impl RustZone {
    pub fn run_palette_action(&mut self, action: PaletteAction) {
        self.palette_open = false;
        self.palette_edit.clear();
        self.palette_selected = 0;
        match action {
            PaletteAction::View(v) => self.set_view(v),
            PaletteAction::Course(id) => {
                if let Some(c) = self.courses.iter().find(|c| c.id == id).cloned() {
                    self.open_course(c);
                }
            }
            PaletteAction::Topic(cid, tid) => self.jump_to_topic(cid, tid),
            PaletteAction::Refresh => self.refresh(),
            PaletteAction::BrowserLogin => self.start_browser_login(false),
            PaletteAction::CookieModal => self.cookie_modal = true,
            PaletteAction::Settings => self.open_settings(),
            PaletteAction::Onboarding => self.open_onboarding(),
            PaletteAction::ToggleProseFont => {
                self.state.reader_prose_font = !self.state.reader_prose_font;
                self.state.save();
            }
        }
    }

    pub(super) fn on_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        if self.notification_limit > 0 {
            if event.key == Key::Escape {
                self.notification_limit = 0;
            }
            return true;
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
                lecturer_manage::ManageTab::Classlist => {}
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
            && self.assignment.is_some()
            && self.doc_preview.is_none()
            && self.reader.is_none()
            && !self.palette_open
        {
            if !tx.text_focused() {
                self.paste_assignment_files();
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
            self.palette_open = !self.palette_open;
            if self.palette_open {
                self.palette_edit.clear();
                self.palette_selected = 0;
                tx.focus("palette/input", false);
            } else {
                tx.blur();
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
                self.palette_open = false;
                tx.blur();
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
            if let Some(prev) = &mut self.doc_preview {
                if prev.selection.take().is_some() {
                    prev.drag_anchor = None;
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
            match &event.key {
                Key::Down => {
                    let results = self.palette_results();
                    if !results.is_empty() {
                        self.palette_selected = (self.palette_selected + 1) % results.len();
                    }
                    return true;
                }
                Key::Up => {
                    let results = self.palette_results();
                    if !results.is_empty() {
                        self.palette_selected =
                            (self.palette_selected + results.len() - 1) % results.len();
                    }
                    return true;
                }
                Key::Enter => {
                    let results = self.palette_results();
                    if let Some(item) = results.get(self.palette_selected) {
                        self.run_palette_action(item.action.clone());
                    }
                    return true;
                }
                _ => return false,
            }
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
                if !self.cred_username_edit.text.trim().is_empty()
                    && self.cred_password_edit.text.is_empty()
                {
                    tx.focus("onboard/password", false);
                    return true;
                }
                if !self.cred_username_edit.text.trim().is_empty()
                    && !self.cred_password_edit.text.is_empty()
                {
                    tx.blur();
                    self.submit_onboarding_login();
                    return true;
                }
            } else if self.settings_modal && self.settings_tab == 1 {
                if !self.cred_username_edit.text.trim().is_empty()
                    && self.cred_password_edit.text.is_empty()
                {
                    tx.focus("settings/password", false);
                    return true;
                }
                if !self.cred_username_edit.text.trim().is_empty()
                    && !self.cred_password_edit.text.is_empty()
                {
                    tx.blur();
                    self.save_dmu_credentials();
                    return true;
                }
            }
        }

        // Ignore single-key shortcuts while typing in a text field
        if tx.text_focused() {
            return false;
        }

        let modal_open = self.settings_modal
            || self.cookie_modal
            || self.help_open
            || self.onboarding_open
            || self.lightbox_image.is_some()
            || self.note_editor.is_some();
        if !modal_open {
            if (event.mods.alt && event.key == Key::Left) || event.is_command('[') {
                if self.can_navigate_back() {
                    self.navigate_back();
                    return true;
                }
            }
            if (event.mods.alt && event.key == Key::Right) || event.is_command(']') {
                if self.can_navigate_forward() {
                    self.navigate_forward();
                    return true;
                }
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
                self.help_open = !self.help_open;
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
                    return true;
                }
                false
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
            _ => false,
        }
    }
}

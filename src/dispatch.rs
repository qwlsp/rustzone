use super::*;

impl RustZone {
    pub(super) fn poll(&mut self, now_secs: f64, tx: &mut Tx) -> bool {
        let _span = crate::prof_span!("RustZone::poll");
        let mut changed = false;
        if let Some(message) = cache::take_storage_notice() {
            self.push_toast(message);
            changed = true;
        }
        if theme::tick_transition() {
            changed = true;
            if theme::is_transitioning() {
                tx.wake_after(Duration::ZERO);
            }
        }
        // Hold-Alt shortcut discovery dwell (180ms so Alt+Tab never flashes hints)
        if let Some(since) = self.alt_pressed_at
            && !self.alt_hints_visible
        {
            let dwell = Duration::from_millis(180);
            let elapsed = since.elapsed();
            if elapsed >= dwell {
                self.alt_hints_visible = true;
                changed = true;
            } else {
                tx.wake_after(dwell.saturating_sub(elapsed));
            }
        }

        // Scroll-suppressed Hover-Peek dwell (360ms, matching RAD's hover_eval)
        if let Ok(mut hp) = self.hover_peek.lock() {
            let now = Instant::now();
            if let Some((target, since)) = hp.candidate.clone() {
                let suppressed = hp.suppressed_until.is_some_and(|u| now < u);
                if suppressed {
                    hp.candidate = None;
                    if hp.visible.take().is_some() {
                        changed = true;
                    }
                } else {
                    let dwell = Duration::from_millis(360);
                    let elapsed = now.saturating_duration_since(since);
                    if elapsed >= dwell {
                        if hp.visible.as_ref() != Some(&target) {
                            hp.visible = Some(target);
                            changed = true;
                        }
                    } else {
                        tx.wake_after(dwell.saturating_sub(elapsed));
                    }
                }
            }
        }

        // Speculative topic note warm after 120ms hover dwell (never evicts the active preview).
        if let Some((cid, tid, since)) = self.prefetch_candidate {
            let dwell = Duration::from_millis(120);
            let elapsed = since.elapsed();
            if elapsed >= dwell {
                self.prefetch_candidate = None;
                self.warm_topic_note(cid, tid);
                if self
                    .selected_content_topic()
                    .is_some_and(|t| t.topic_id == tid)
                    && let Some(toc) = self.content_cache.get(&cid).cloned()
                    && let Some(topic) = toc.modules.iter().find_map(|m| m.find_topic(tid))
                {
                    self.prefetch_topic_preview(cid, Arc::new(topic.clone()));
                }
                changed = true;
            } else {
                tx.wake_after(dwell.saturating_sub(elapsed));
            }
        }

        if self.palette_open
            && (self.palette_cache.borrow().1 != self.palette_query()
                || self.palette_cache.borrow().2 != self.palette_stack)
        {
            self.palette_selected = 0;
            self.sync_palette_theme_preview();
            tx.scroll_to_instant("scroll/palette", 0.0, 0.0);
            self.reveal_palette_filter(tx);
            changed = true;
        }
        if self.course_search.previous != self.course_search.edit.text {
            self.course_search
                .previous
                .clone_from(&self.course_search.edit.text);
            self.content_selected = 0;
            if let Some(cid) = self.course.as_ref().map(|c| c.id)
                && let Ok(mut mem) = self.scroll_memory.lock()
            {
                mem.offsets
                    .remove(&Destination::Course(cid, CourseTab::Content));
                mem.offsets
                    .remove(&Destination::Course(cid, CourseTab::Files));
                mem.pending_restore = None;
            }
            tx.scroll_to("scroll/content-list", 0., 0.);
            tx.scroll_to("scroll/resources", 0., 0.);
            changed = true;
            // So files saved since the last search can be searched inside too.
            let course = self.course.as_ref().map(|c| c.id);
            if self.course_search.searching()
                && self.course_search.read_inside != course
                && !self.index_loading
                && !self.full_text_indexing
                && !self.is_demo_scene
            {
                self.course_search.read_inside = course;
                self.rebuild_full_text_index(false);
            }
            if !self.course_search.searching() {
                self.course_search.read_inside = None;
            }
        }
        let has_subview = self.doc_preview.is_some()
            || self.reader.is_some()
            || self.assignment.is_some()
            || self.quiz.is_some();
        if let Ok(mut mem) = self.scroll_memory.lock() {
            if has_subview {
                mem.active = None;
                mem.pending_restore = None;
            } else {
                let dest = self.destination();
                if mem.active != Some(dest) {
                    mem.active = Some(dest);
                    if let Some(key) = dest.scroll_key()
                        && let Some(&offset) = mem.offsets.get(&dest)
                        && (offset[0] > 0.5 || offset[1] > 0.5)
                    {
                        mem.pending_restore = Some((dest, offset, 0));
                        tx.scroll_to_instant(key, offset[0], offset[1]);
                        changed = true;
                    } else {
                        mem.pending_restore = None;
                    }
                } else if let Some((d, offset, retries)) = mem.pending_restore {
                    if d == dest && retries > 0 {
                        mem.pending_restore = Some((d, offset, retries - 1));
                        if let Some(key) = dest.scroll_key() {
                            tx.scroll_to_instant(key, offset[0], offset[1]);
                            changed = true;
                        }
                    } else {
                        mem.pending_restore = None;
                    }
                }
            }
        }
        if let Some(benchmark) = &mut self.benchmark {
            let target = if self.reader.is_some() {
                "scroll/reader"
            } else if self.view == View::Course {
                match self.course_tab {
                    CourseTab::Files => "scroll/resources",
                    CourseTab::Grades => "scroll/course-grades",
                    CourseTab::Quizzes => "scroll/course-quizzes",
                    CourseTab::Content => "scroll/content-list",
                    _ => "scroll/activity",
                }
            } else {
                "scroll/courses"
            };
            benchmark.get_mut().tick(target, tx);
            changed = true;
        }
        if let Some(prev) = &mut self.doc_preview
            && let Some(player) = &mut prev.player
        {
            #[cfg(target_os = "linux")]
            {
                changed |= player.poll();
            }
            let playing = player.is_playing();
            if playing {
                tx.wake_after(Duration::from_millis(150));
                if (player.is_audio() || !cfg!(target_os = "linux"))
                    && prev
                        .last_media_tick
                        .is_none_or(|t| t.elapsed() >= Duration::from_millis(150))
                {
                    prev.last_media_tick = Some(Instant::now());
                    changed = true;
                }
            } else {
                prev.last_media_tick = None;
            }
            changed |= prev.media_playing != playing;
            prev.media_playing = playing;
        }

        // A resize or monitor-density change can require sharper pages without
        // changing the scroll window or PDF zoom. The view wakes us with new metrics.
        if self.doc_preview.as_ref().is_some_and(|prev| {
            prev.document.is_some()
                && !prev.text_mode
                && (prev.zoom_target - prev.zoom).abs() <= 0.0008
                && prev.zoom_reraster_at.is_none()
        }) {
            self.ensure_preview_pages();
        }

        if self.ui_zoom.tick(now_secs) {
            // Ease the scale only; each frame's layout must follow it directly.
            tx.instant();
            changed = true;
            if self.ui_zoom.is_animating() {
                tx.wake_after(Duration::ZERO);
            } else {
                // Write once after the ease finishes, never on each wheel/frame.
                self.save_ui_zoom();
            }
        }

        if self.tick_preview_zoom(now_secs, tx) {
            changed = true;
        }

        self.poll_hover_interest(tx);
        self.poll_lost_loads(tx);
        self.poll_background(tx);

        changed |= self.app_icons.poll();
        // Re-render as soon as async ImageCache decodes finish (thumbnails, avatars, inline images)
        if !self.pending_image_decodes.is_empty() {
            let before = self.pending_image_decodes.len();
            self.pending_image_decodes.retain(|p| {
                let Some(entry) = self.decoded_images.get_mut(p) else {
                    return false;
                };
                if !entry.image.is_ready() {
                    return true;
                }
                if let Some([w, h]) = entry.image.size() {
                    entry.bytes = w as usize * h as usize * 16 / 3;
                }
                false
            });
            if self.pending_image_decodes.len() != before {
                changed = true;
            }
        }

        if self.palette_open
            && self.palette_query().trim().starts_with('?')
            && self.full_text.is_empty()
            && !self.full_text_indexing
            && !self.content_cache.is_empty()
        {
            self.rebuild_full_text_index(false);
        }

        // Auto-dismiss toast after 4.0 seconds
        if let Some((_, at)) = &self.toast
            && at.elapsed() >= Duration::from_secs(4)
        {
            self.toast = None;
            changed = true;
        }

        // Poll system theme changes every ~2s on desktop (Android delivers them reactively via JNI).
        #[cfg(not(target_os = "android"))]
        if now_secs - self.last_theme_poll >= 2.0 {
            self.last_theme_poll = now_secs;
            if self.state.theme_override.is_none() {
                let prev_stamp = self.theme_stamp.clone();
                let ui_font = self.state.ui_font_override.clone();
                let ui_size = self.state.ui_font_size;
                self.spawn_bulk(move |tx, waker| {
                    let stamp = theme::ThemeStamp::current(&theme::theme_source_path());
                    if stamp != prev_stamp {
                        let loaded =
                            theme::Theme::load_with_overrides(None, ui_font.as_deref(), ui_size);
                        let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                            if s.state.theme_override.is_none() {
                                s.theme_stamp = stamp;
                                if *palette() != loaded {
                                    theme::apply_animated(loaded);
                                }
                            }
                        })));
                        if let Some(w) = waker {
                            w();
                        }
                    }
                });
            }
        }

        while let Some(next) = self
            .assignment
            .as_mut()
            .and_then(|a| a.flow.next_scripted(now_secs))
        {
            match next {
                Ok(message) => {
                    let _ = self.tx_msg.try_send(message);
                }
                Err(wait) => {
                    tx.wake_after(wait);
                    break;
                }
            }
        }

        let mut rows_dirty = false;
        while let Ok(msg) = self.rx_msg.try_recv() {
            let _msg_span = crate::prof_span!("AppMsg::dispatch");
            changed = true;
            match msg {
                AppMsg::Ui(apply) => apply(self),
                AppMsg::AssignmentFiles(nav, paths, failed) => {
                    if nav == self.navigation
                        && let Some(a) = &mut self.assignment
                        && !a.submitting
                    {
                        let ids = (a.course_id, a.folder_id);
                        // The new rows are their own confirmation, so only problems get a toast.
                        if a.attach(paths) > 0 {
                            tx.animated();
                        } else if failed == 0 {
                            self.push_toast("Files already attached");
                        }
                        self.check_uploads(ids.0, ids.1);
                        if failed > 0 {
                            self.push_toast(format!("Could not open {failed} selected file(s)"));
                        }
                    }
                }
                AppMsg::InspectorAssignmentFiles(topic_id, paths, failed) => {
                    if let Some(ContentPreview::Assignment { detail, submit, .. }) =
                        self.content_previews.get_mut(&topic_id)
                        && !submit.submitting
                    {
                        let ids = (detail.course_id, detail.id);
                        let before = submit.selected_files.len();
                        for path in paths {
                            if !submit.selected_files.contains(&path) {
                                submit.selected_files.push(path);
                            }
                        }
                        let added = submit.selected_files.len() - before;
                        if added > 0 {
                            submit.show_submission_form = true;
                            self.push_toast(format!(
                                "Attached {added} file{}",
                                if added == 1 { "" } else { "s" }
                            ));
                            self.check_uploads(ids.0, ids.1);
                        } else if failed == 0 {
                            self.push_toast("Files already attached");
                        }
                        if failed > 0 {
                            self.push_toast(format!("Could not open {failed} selected file(s)"));
                        }
                    }
                }
                AppMsg::TrimMemory(level) => {
                    if level < 15 {
                        self.decoded_images.retain(|_, entry| {
                            entry.used.get().saturating_add(8) >= self.image_clock.get()
                        });
                        if let Some(prev) = &mut self.doc_preview {
                            prev.trim_pages();
                        }
                        continue;
                    }
                    if level >= 60
                        && self.doc_preview.as_ref().is_some_and(|p| {
                            p.document.is_some() || p.office.is_some() || p.archive_parent.is_some()
                        })
                    {
                        self.close_doc_preview();
                        self.push_toast("Closed preview to free memory");
                    }
                    self.clear_inline_previews();
                    self.page_cache.clear();
                    self.reader_order.0.clear();
                    self.notification_cache.set(None);
                    *self.notice_cache.borrow_mut() = Default::default();
                    self.rich_cache.borrow_mut().clear();
                    self.note_previews.clear();
                    self.course_quizzes.clear();
                    *self.feed_index.borrow_mut() = None;
                    *self.dashboard_cache.borrow_mut() = None;
                    self.module_banners.clear();
                    self.content_index.borrow_mut().take();
                    *self.palette_cache.borrow_mut() = Default::default();
                    self.app_icons.clear();
                    self.full_text.clear();
                    self.index_epoch += 1;
                    self.index_revision += 1;
                    self.lightbox_image = None;
                    let keep_course = self.course.as_ref().map(|c| c.id);
                    let visible_ids: HashSet<u64> =
                        self.visible_courses_cache.iter().map(|c| c.id).collect();
                    let keep = |cid: &u64| visible_ids.contains(cid) || keep_course == Some(*cid);
                    self.content_cache.retain(|cid, _| keep(cid));
                    let organization = self.account.organization.as_ref().map(|o| o.id);
                    self.news_cache
                        .retain(|cid, _| keep(cid) || organization == Some(*cid));
                    self.activity_cache.retain(|cid, _| keep(cid));
                    // Grades stay: they're small, and the Grades page shows every year.
                    self.deadlines_cache.retain(|cid, _| keep(cid));
                    let upcoming = self.all_upcoming_modules();
                    self.decoded_images.retain(|path, _| {
                        self.visible_courses_cache
                            .iter()
                            .chain(&upcoming)
                            .any(|c| self.images.get(&c.id) == Some(path))
                            || self.reader.is_some() && self.page_images.values().any(|p| p == path)
                    });
                    if self.reader.is_none() {
                        self.page_images.clear();
                        self.image_order.0.clear();
                    }
                    if let Some(prev) = &mut self.doc_preview {
                        let visible = prev.visible_range.0..prev.visible_range.1;
                        prev.page_images.retain(|ix, _| visible.contains(ix));
                        prev.fresh_pages.retain(|ix| visible.contains(ix));
                        prev.deferred_pages
                            .extend(prev.desired_range.0..prev.desired_range.1);
                    }
                    #[cfg(target_os = "android")]
                    android_bridge::purge_heap();
                }
                AppMsg::Tool(update) => self.course_tools.finish(update),
                AppMsg::StartupThemes(themes) => self.available_themes = themes,
                AppMsg::SystemFontsReady => theme::apply(theme::Theme::load_with_overrides(
                    self.state.theme_override.as_deref(),
                    self.state.ui_font_override.as_deref(),
                    self.state.ui_font_size,
                )),
                AppMsg::SystemThemeChanged => {
                    if self.state.theme_override.is_none() {
                        self.theme_stamp = theme::ThemeStamp::current(&theme::theme_source_path());
                        let loaded = theme::Theme::load_with_overrides(
                            None,
                            self.state.ui_font_override.as_deref(),
                            self.state.ui_font_size,
                        );
                        theme::apply(loaded);
                    }
                }
                AppMsg::StartupCredentials(saved) => self.has_saved_credentials = saved,
                AppMsg::StartupDownloads(mut manifest) => {
                    let _s = crate::prof_span!("AppMsg::StartupDownloads");
                    if !self.downloads.entries.is_empty() {
                        manifest.entries.extend(self.downloads.entries.drain());
                        manifest.save();
                    }
                    self.downloads = manifest;
                    rows_dirty = true;
                }
                AppMsg::StartupHydrated(h) => {
                    let _s = crate::prof_span!("AppMsg::StartupHydrated");
                    startup::record("cache batch");
                    if self.fetches.startup {
                        self.fetches.fresh.extend(h.fresh);
                    }
                    self.fetches.awaiting_cache = false;
                    for (cid, path) in h.images {
                        self.images.entry(cid).or_insert_with(|| path.clone());
                        if self.visible_courses_cache.iter().any(|c| c.id == cid) {
                            self.ensure_course_image_loaded(path);
                        }
                    }
                    for (cid, toc) in h.content {
                        self.content_cache.entry(cid).or_insert(toc);
                    }
                    for (cid, news) in h.news {
                        if let std::collections::hash_map::Entry::Vacant(entry) =
                            self.news_cache.entry(cid)
                        {
                            self.new_announcements.extend(
                                news.iter()
                                    .filter(|n| {
                                        !n.is_hidden
                                            && !self.state.seen_announcements.contains(&n.id)
                                    })
                                    .map(|n| n.id),
                            );
                            entry.insert(news);
                        }
                    }
                    for (cid, act) in h.activity {
                        self.activity_cache.entry(cid).or_insert(act);
                    }
                    for (cid, grades) in h.grades {
                        self.grades_cache.entry(cid).or_insert(grades);
                    }
                    for (cid, scheme) in h.schemes {
                        self.grade_schemes.entry(cid).or_insert(scheme);
                    }
                    for (cid, deadlines) in h.deadlines {
                        self.deadlines_cache.entry(cid).or_insert(deadlines);
                    }
                    self.bump_data_rev();
                    self.start_cached_fetches();
                    if self.offline && !self.fetches.listing {
                        self.check_alerts();
                    }
                    if self.fetches.startup && self.client.is_some() && !self.fetches.listing {
                        self.queue_refresh();
                    }
                    if let Some(cid) = self.course.as_ref().map(|c| c.id) {
                        if self.toc.is_none() {
                            self.toc = self.content_cache.get(&cid).cloned();
                            self.load_module_banners();
                        }
                        rows_dirty = true;
                        if let Some(posts) = self.activity_cache.get(&cid) {
                            let avatar_paths: Vec<PathBuf> = posts
                                .iter()
                                .filter_map(|p| p.author_image.clone())
                                .collect();
                            for p in avatar_paths {
                                self.ensure_avatar_loaded(p);
                            }
                        }
                    }
                    #[cfg(target_os = "android")]
                    android_bridge::purge_heap();
                }
                AppMsg::LecturerManaged {
                    course_id,
                    generation,
                    result,
                } => {
                    self.finish_lecturer_management(course_id, generation, result);
                }
                AppMsg::LecturerPublished { course_id, result } => {
                    self.finish_lecturer_publish(course_id, result);
                }
                AppMsg::FetchFinished(id, kind, error) => {
                    self.fetches.finish((id, kind), error.is_none());
                    self.fetches.note_result((id, kind), error);
                    self.run_fetches();
                    self.poll_lost_loads(tx);
                    if self.fetches.is_idle() {
                        self.check_alerts();
                    }
                }
                AppMsg::CoursesLoaded(client, courses, user) => {
                    if user.is_some()
                        && self.state.read_user.is_some()
                        && user != self.state.read_user
                    {
                        self.reset_session();
                        self.onboarding_open = false;
                        self.onboarding_signed_in = true;
                        self.state.onboarded = true;
                    }
                    if user.is_none() || self.state.read_user != user {
                        self.fetches.startup = false;
                        self.fetches.fresh.clear();
                    }
                    if self.state.read_user != user {
                        self.course_tools.reset();
                        self.state.read_user = user;
                        self.state.save();
                    }
                    if matches!(self.course_tab, CourseTab::Teaching(_))
                        && !self
                            .course
                            .as_ref()
                            .is_some_and(|c| client.is_lecturer(c.id))
                    {
                        self.course_tab = CourseTab::Activity;
                    }
                    self.client = Some(client);
                    if let Some(cid) = self.course.as_ref().map(|c| c.id) {
                        if matches!(self.course_tab, CourseTab::Grades | CourseTab::Quizzes) {
                            self.fetch_course_quizzes(cid);
                        }
                        if self.view == View::Course {
                            self.fetches
                                .select(cid, fetch::resources_for_tab(self.course_tab));
                        }
                    }
                    self.courses = courses;
                    self.bump_data_rev();
                    self.loading = false;
                    self.offline = false;
                    self.flush_reads();
                    self.error = None;
                    self.silent_reauth_tried = false;
                    if self.year.is_none() {
                        self.year = self.courses.iter().filter_map(Course::year).max();
                    }
                    self.rebuild_visible_courses();
                    if let Some(cid) = self.initial_course.take()
                        && let Some(c) = self.courses.iter().find(|c| c.id == cid).cloned()
                    {
                        self.open_course(c);
                    }
                    self.fetches.startup_client = None;
                    self.fetches.listing = false;
                    self.sync_pins();
                    self.fetch_account();
                    if !self.fetches.startup || !self.fetches.awaiting_cache {
                        self.queue_refresh();
                    }
                }
                AppMsg::AppIcons(icons) => {
                    if let Some(cache) = &self.image_cache {
                        self.app_icons.load(cache, icons);
                    }
                }
                AppMsg::CourseImage(id, path) => {
                    self.images.insert(id, path.clone());
                    self.ensure_course_image_loaded(path);
                }
                AppMsg::ContentLoaded(id, toc) => {
                    self.note_opened_files(&toc);
                    self.content_cache.insert(id, Arc::clone(&toc));
                    self.bump_course_rev(fetch::Resource::Content, id);
                    if self.course.as_ref().map(|c| c.id) == Some(id) {
                        self.toc = Some(Arc::clone(&toc));
                        self.load_module_banners();
                        self.rebuild_rows();
                        self.ensure_content_preview_for_selected();
                        self.prefetch_course_files();
                        if let Some(pid) = self.initial_page.take()
                            && let Some(t) =
                                toc.modules.iter().find_map(|m| m.find_topic(pid)).cloned()
                        {
                            self.read_page(Arc::new(t));
                        }
                    }
                }
                AppMsg::NewsLoaded(id, news) => {
                    for item in &news {
                        if !self.state.seen_announcements.contains(&item.id) {
                            self.new_announcements.insert(item.id);
                        }
                    }
                    self.news_cache.insert(id, news);
                    self.bump_course_rev(fetch::Resource::News, id);
                }
                AppMsg::ActivityLoaded(id, items) => {
                    if self.course.as_ref().map(|c| c.id) == Some(id) {
                        for post in &items {
                            if let Some(p) = &post.author_image {
                                self.ensure_avatar_loaded(p.clone());
                            }
                        }
                    }
                    self.activity_cache.insert(id, items);
                    self.bump_course_rev(fetch::Resource::Activity, id);
                }
                AppMsg::GradesLoaded(id, grades) => {
                    self.observe_grades(id, &grades);
                    self.grades_cache.insert(id, grades);
                    self.load_grade_picture(id);
                    self.bump_course_rev(fetch::Resource::Grades, id);
                    if self.course.as_ref().is_some_and(|c| c.id == id) {
                        rows_dirty = true;
                    }
                }
                AppMsg::DeadlinesLoaded(id, update) => {
                    let complete = update.complete();
                    let deadlines =
                        update.merge(self.deadlines_cache.get(&id).map_or(&[], Vec::as_slice));
                    if complete && !self.is_demo_scene {
                        cache::save_deadlines(id, &deadlines);
                    }
                    self.deadlines_cache.insert(id, deadlines);
                    self.bump_course_rev(fetch::Resource::Deadlines, id);
                    if self.course.as_ref().is_some_and(|c| c.id == id) {
                        rows_dirty = true;
                    }
                }
                AppMsg::AuthFinished {
                    silent,
                    from_credentials_form,
                    saved_username,
                    result,
                } => {
                    self.auth_in_progress = false;
                    let cancelled = self
                        .auth_cancel
                        .take()
                        .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed));
                    self.status_message = None;
                    // Cancel can arrive after a silent result was queued. Never open
                    // another window in that case. Honor a completed sign-in.
                    let result = result.map(|mut report| {
                        if cancelled
                            && matches!(
                                report.outcome,
                                auth::LoginOutcome::MfaRequired
                                    | auth::LoginOutcome::NeedsInteractive(_)
                            )
                        {
                            report.outcome = auth::LoginOutcome::Cancelled;
                        }
                        report
                    });
                    match result {
                        Ok(report) => match report.outcome {
                            auth::LoginOutcome::SignedIn => {
                                self.cookie_modal = false;
                                self.cookie_modal_error = None;
                                self.onboarding_error = None;
                                self.settings_account_error = None;
                                self.error = None;
                                self.pending_login_creds = None;
                                self.silent_reauth_tried = false;
                                self.onboarding_signed_in = true;
                                if from_credentials_form {
                                    self.cred_password_edit.clear();
                                }
                                if report.credentials_saved {
                                    self.has_saved_credentials = true;
                                    if let Some(u) = saved_username {
                                        self.saved_username = Some(u);
                                    }
                                }
                                if self.onboarding_open && self.onboarding_step == 1 {
                                    self.onboarding_step = 2;
                                }
                                if let Some(warn) = report.keyring_warning {
                                    self.push_toast(format!(
                                        "Signed in (could not save to keyring: {warn})"
                                    ));
                                } else if report.credentials_saved {
                                    self.push_toast("Signed in and saved");
                                } else {
                                    self.push_toast("Signed in to LearningZone");
                                }
                                self.refresh();
                            }
                            auth::LoginOutcome::InvalidCredentials => {
                                self.pending_login_creds = None;
                                self.cred_password_edit.clear();
                                let msg = if from_credentials_form {
                                    "Username or password was rejected. Check your credentials and try again.".to_owned()
                                } else {
                                    "Saved DMU credentials were rejected. Update your password or sign in via browser.".to_owned()
                                };
                                self.error = Some(msg.clone());
                                if self.onboarding_open {
                                    self.onboarding_error = Some(msg);
                                } else if instance::dmu() {
                                    self.settings_modal = true;
                                    self.settings_tab = 1;
                                    self.settings_account_error = Some(msg);
                                } else {
                                    self.cookie_modal = true;
                                    self.cookie_modal_error = Some(msg);
                                }
                            }
                            auth::LoginOutcome::MfaRequired => {
                                if silent {
                                    if let Some((creds, persist)) = self.pending_login_creds.clone()
                                    {
                                        let options = auth::LoginOptions {
                                            silent: false,
                                            credentials_override: Some(creds),
                                            use_saved_credentials: false,
                                            persist_override: persist,
                                            cancel: None,
                                            on_mfa: None,
                                        };
                                        self.start_browser_login_with_options(
                                            options,
                                            from_credentials_form,
                                        );
                                    } else {
                                        self.start_browser_login(false);
                                    }
                                    self.status_message = Some("Approve MFA in browser…".into());
                                } else {
                                    self.pending_login_creds = None;
                                    let msg = "MFA approval did not complete.".to_owned();
                                    if self.onboarding_open {
                                        self.onboarding_error = Some(msg);
                                    } else if self.settings_modal {
                                        self.settings_account_error = Some(msg);
                                    } else {
                                        self.cookie_modal_error = Some(msg);
                                    }
                                }
                            }
                            auth::LoginOutcome::NeedsInteractive(reason) => {
                                if silent {
                                    if let Some((creds, persist)) = self.pending_login_creds.clone()
                                    {
                                        let options = auth::LoginOptions {
                                            silent: false,
                                            credentials_override: Some(creds),
                                            use_saved_credentials: false,
                                            persist_override: persist,
                                            cancel: None,
                                            on_mfa: None,
                                        };
                                        self.start_browser_login_with_options(
                                            options,
                                            from_credentials_form,
                                        );
                                        self.status_message =
                                            Some(format!("Auto sign-in needs browser ({reason})…"));
                                    } else if cfg!(target_os = "linux")
                                        && !self.has_saved_credentials
                                        && reason == auth::KEYRING_UNAVAILABLE
                                    {
                                        // A later Refresh can retry once the keyring is unlocked.
                                        self.has_saved_credentials = false;
                                        self.silent_reauth_tried = false;
                                        self.error = Some(
                                            "Saved sign-in unavailable. Unlock your keyring and refresh, or sign in.".into(),
                                        );
                                    } else if self.has_saved_credentials {
                                        self.start_browser_login(false);
                                        self.status_message =
                                            Some(format!("Auto sign-in needs browser ({reason})…"));
                                    } else {
                                        self.error = Some(
                                            "Your session needs sign-in. Click Sign in to continue."
                                                .into(),
                                        );
                                    }
                                } else {
                                    self.pending_login_creds = None;
                                    let msg =
                                        format!("Browser sign-in did not complete ({reason}).");
                                    if self.onboarding_open {
                                        self.onboarding_error = Some(msg);
                                    } else if self.settings_modal {
                                        self.settings_account_error = Some(msg);
                                    } else {
                                        self.cookie_modal_error = Some(msg);
                                    }
                                }
                            }
                            auth::LoginOutcome::Offline => {
                                self.pending_login_creds = None;
                                // Nothing was submitted. A later Refresh can try again.
                                self.silent_reauth_tried = false;
                                let msg = "Could not reach the sign-in page. Check your connection and try again.".to_owned();
                                if self.onboarding_open {
                                    self.onboarding_error = Some(msg.clone());
                                } else if self.settings_modal {
                                    self.settings_account_error = Some(msg.clone());
                                }
                                self.error = Some(msg);
                            }
                            auth::LoginOutcome::Cancelled => {
                                self.pending_login_creds = None;
                                self.push_toast("Sign-in cancelled");
                            }
                        },
                        Err(e) => {
                            self.pending_login_creds = None;
                            if self.onboarding_open {
                                self.onboarding_error = Some(e.clone());
                            } else if self.settings_modal {
                                self.settings_account_error = Some(e.clone());
                            } else if !silent {
                                self.cookie_modal_error = Some(e.clone());
                            }
                            self.error = Some(e);
                        }
                    }
                }
                AppMsg::ReaderPageLoaded { nav, key, result } => {
                    if nav == self.navigation {
                        match result {
                            Ok(doc) => {
                                if let Some(r) = &self.reader
                                    && !r.is_announcement
                                {
                                    self.record_file_read(r.topic.topic_id);
                                }
                                if !key.is_empty() {
                                    self.reader_order.make_room(&mut self.page_cache, &key, 24);
                                    self.page_cache.insert(key, Arc::clone(&doc));
                                }
                                let mut missing_imgs = Vec::new();
                                let mut cached_paths = Vec::new();
                                for b in &doc.blocks {
                                    if let reader::Block::Image { url, .. } = b {
                                        if let Some(path) = self.page_images.get(url) {
                                            self.image_order.touch(url);
                                            cached_paths.push(path.clone());
                                        } else {
                                            missing_imgs.push(url.clone());
                                        }
                                    }
                                }
                                if let Some(r) = &mut self.reader {
                                    r.document = Some(doc);
                                    r.loading = false;
                                    r.error = None;
                                }
                                for path in cached_paths {
                                    self.ensure_image_loaded(path);
                                }
                                if !missing_imgs.is_empty() {
                                    self.fetch_reader_images(missing_imgs);
                                }
                            }
                            Err(e) => {
                                if let Some(r) = &mut self.reader {
                                    r.loading = false;
                                    r.error = Some(e);
                                }
                            }
                        }
                    }
                }
                AppMsg::ReaderImageLoaded { url, path } => {
                    self.image_order.make_room(&mut self.page_images, &url, 512);
                    self.page_images.insert(url, path.clone());
                    self.ensure_image_loaded(path);
                }
                AppMsg::DocPreviewProgress { nav, progress } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                    {
                        prev.progress = Some(progress);
                    }
                }
                AppMsg::SourceReady { nav, source } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                    {
                        prev.source = Some(source);
                    }
                }
                AppMsg::VideoStream { nav, stream } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                    {
                        prev.loading = false;
                        prev.progress = None;
                        prev.loading_more = false;
                        match preview::media::start_stream(*stream, self.waker.clone()) {
                            #[allow(unused_mut)]
                            Ok(mut player) => {
                                let resumed = restore_playback(&mut player, prev, &self.state);
                                prev.player = Some(player);
                                tx.wake_after(Duration::from_millis(100));
                                let tid = prev.topic.topic_id;
                                self.record_file_read(tid);
                                if let Some(msg) = resumed {
                                    self.push_toast(msg);
                                }
                            }
                            Err(e) => prev.error = Some(e.to_string()),
                        }
                    }
                }
                AppMsg::ZipReady { nav, listing } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                    {
                        prev.zip = Some(listing);
                    }
                }
                AppMsg::DocPreviewReady {
                    nav,
                    local_path,
                    document,
                    office,
                    total_pages,
                    layouts,
                    mut error,
                } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                    {
                        let mut pending_toast: Option<String> = None;
                        let mut pending_fingerprint: Option<(u64, PathBuf)> = None;
                        if !local_path.as_os_str().is_empty() {
                            if prev.archive_parent.is_none() {
                                let rev = cache::topic_revision(&prev.topic);
                                self.downloads
                                    .record(prev.topic.topic_id, local_path.clone(), rev);
                            }
                            if preview::archive::image_kind(&prev.kind) {
                                let max_logical = if cfg!(target_os = "android") {
                                    1024.0
                                } else {
                                    1536.0
                                };
                                let scale = self
                                    .preview_display
                                    .lock()
                                    .map(|d| d.1.clamp(1.0, 2.0))
                                    .unwrap_or(1.0);
                                prev.image = self.image_cache.as_ref().map(|cache| {
                                    cache.file_scaled(&local_path, max_logical, scale)
                                });
                            }
                            if preview::media::supported(&prev.kind) {
                                let result = url::Url::from_file_path(&local_path)
                                    .map_err(|_| anyhow::anyhow!("Invalid media path"))
                                    .and_then(|uri| {
                                        preview::media::start(
                                            uri.as_str(),
                                            preview::media::audio(&prev.kind),
                                            self.waker.clone(),
                                        )
                                    });
                                match result {
                                    #[allow(unused_mut)]
                                    Ok(mut player) => {
                                        pending_toast =
                                            restore_playback(&mut player, prev, &self.state);
                                        prev.player = Some(player);
                                    }
                                    Err(e) => error = Some(e.to_string()),
                                }
                            }
                            // Silent file-change detection off the UI thread (streaming 64 KiB SHA-256)
                            let fp_tid = prev.topic.topic_id;
                            let fp_path = local_path.clone();
                            prev.local_path = Some(local_path);
                            pending_fingerprint = Some((fp_tid, fp_path));
                        }
                        prev.document = document;
                        prev.office = office;
                        prev.total_pages = total_pages;
                        let init_end = total_pages.min(preview::INITIAL_RENDER_PAGES);
                        prev.in_flight_pages = (0..init_end).collect();
                        prev.bottoms.get_mut().take();
                        prev.page_layouts = layouts;
                        prev.sync_ranges_from_scroll();
                        if total_pages > 0 {
                            prev.page_label.set(format!("1 / {total_pages}"));
                        }
                        let pending_jump = prev.pending_page_jump.take();
                        prev.loading = false;
                        prev.progress = None;
                        if prev.document.is_none() || total_pages == 0 || error.is_some() {
                            prev.loading_more = false;
                            prev.in_flight_pages.clear();
                        }
                        prev.error = error;
                        let id = prev.topic.topic_id;
                        if prev.error.is_none() {
                            self.record_file_read(id);
                        }
                        self.place_preview_highlights();
                        if let Some(page_ix) = pending_jump
                            && total_pages > 0
                        {
                            self.jump_preview_to_page(page_ix, Some(tx));
                        }
                        if let Some((tid, fp_path)) = pending_fingerprint {
                            self.spawn_bulk(move |tx, waker| {
                                if let Some(fp) = cache::file_fingerprint(&fp_path) {
                                    let _ = tx.send_blocking(AppMsg::Ui(Box::new(move |s| {
                                        let changed = s
                                            .state
                                            .file_fingerprints
                                            .get(&tid)
                                            .is_some_and(|old| old != &fp);
                                        if changed {
                                            s.push_toast(
                                                "This file was updated since it was last cached",
                                            );
                                        }
                                        if s.state.file_fingerprints.get(&tid) != Some(&fp) {
                                            s.state.file_fingerprints.insert(tid, fp);
                                            s.state.save();
                                        }
                                    })));
                                    if let Some(w) = waker {
                                        w();
                                    }
                                }
                            });
                        }
                        if let Some(msg) = pending_toast {
                            self.push_toast(msg);
                        }
                        rows_dirty = true;
                    }
                }
                AppMsg::DocPreviewLayoutsReady { nav, layouts } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                        && layouts.len() == prev.total_pages
                    {
                        if prev.text_mode {
                            prev.page_texts =
                                (0..layouts.len()).map(|_| Default::default()).collect();
                        }
                        prev.bottoms.get_mut().take();
                        prev.page_layouts = layouts;
                        self.place_preview_highlights();
                    }
                }
                AppMsg::DocPreviewPage {
                    nav,
                    zoom_gen,
                    page_ix,
                    pixels,
                    aspect,
                } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                        && prev.zoom_gen == zoom_gen
                    {
                        if let Some(layout) = prev.page_layouts.get_mut(page_ix)
                            && (layout.aspect - aspect).abs() > 0.01
                        {
                            layout.aspect = aspect;
                            prev.bottoms.get_mut().take();
                        }
                        prev.page_images.insert(page_ix, pixels);
                        prev.fresh_pages.insert(page_ix);
                        prev.in_flight_pages.remove(&page_ix);
                        prev.failed_attempts.remove(&page_ix);
                        prev.failed_pages.remove(&page_ix);
                        prev.trim_pages();
                    }
                }
                AppMsg::DocPreviewBatchDone {
                    nav,
                    render_gen,
                    requested_pages,
                } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                        && prev.render_gen == render_gen
                    {
                        prev.loading_more = false;
                        prev.in_flight_pages.clear();
                        for ix in requested_pages {
                            if !prev.fresh_pages.contains(&ix) && !prev.deferred_pages.contains(&ix)
                            {
                                let attempts = prev.failed_attempts.entry(ix).or_insert(0);
                                *attempts = attempts.saturating_add(1);
                                if *attempts >= 2 {
                                    prev.failed_pages.insert(ix);
                                }
                            }
                        }
                        self.ensure_preview_pages();
                    }
                }
                AppMsg::DocPreviewEnsurePages {
                    nav,
                    vis_start,
                    vis_end,
                    start,
                    end,
                } => {
                    if nav == self.navigation
                        && let Some(prev) = &mut self.doc_preview
                    {
                        prev.deferred_pages.clear();
                        prev.visible_range = (
                            vis_start.min(prev.total_pages),
                            vis_end.min(prev.total_pages),
                        );
                        prev.desired_range =
                            (start.min(prev.total_pages), end.min(prev.total_pages));
                        prev.trim_pages();
                        self.ensure_preview_pages();
                    }
                }
                AppMsg::ContentPreviewProgress { topic_id, progress } => {
                    if self.content_preview_pending.contains(&topic_id) {
                        self.content_preview_progress.insert(topic_id, progress);
                    }
                }
                AppMsg::ContentPreviewCached {
                    topic_id,
                    rev,
                    path,
                } => {
                    if path.is_file() {
                        self.downloads.record(topic_id, path, rev);
                        rows_dirty = true;
                    }
                }
                AppMsg::ContentPreviewReady { topic_id, preview } => {
                    if !self.content_preview_pending.remove(&topic_id) {
                        continue;
                    }
                    if self.inspector_read == Some(topic_id) {
                        self.inspector_read = None;
                        if !matches!(preview, ContentPreview::Error(_)) {
                            self.record_file_read(topic_id);
                        }
                    }
                    self.content_preview_progress.remove(&topic_id);
                    let ready = !matches!(preview, ContentPreview::Error(_));
                    match &preview {
                        ContentPreview::Html(doc) if self.reader.is_none() => {
                            let mut missing = Vec::new();
                            let mut cached_paths = Vec::new();
                            for block in &doc.blocks {
                                if let reader::Block::Image { url, .. } = block {
                                    if let Some(path) = self.page_images.get(url) {
                                        self.image_order.touch(url);
                                        cached_paths.push(path.clone());
                                    } else {
                                        missing.push(url.clone());
                                    }
                                }
                            }
                            for path in cached_paths {
                                self.ensure_image_loaded(path);
                            }
                            if !missing.is_empty() {
                                self.fetch_reader_images(missing);
                            }
                        }
                        ContentPreview::Assignment {
                            detail,
                            instructions,
                            ..
                        } => {
                            self.load_receipts(detail);
                            self.update_assessment_status(
                                api::DeadlineKind::Assignment,
                                detail.course_id,
                                detail.id,
                                detail.submitted,
                                detail.score.clone(),
                            );
                            if let Some(doc) = instructions {
                                let mut missing = Vec::new();
                                let mut cached_paths = Vec::new();
                                for block in &doc.blocks {
                                    if let reader::Block::Image { url, .. } = block {
                                        if let Some(path) = self.page_images.get(url) {
                                            self.image_order.touch(url);
                                            cached_paths.push(path.clone());
                                        } else {
                                            missing.push(url.clone());
                                        }
                                    }
                                }
                                for path in cached_paths {
                                    self.ensure_image_loaded(path);
                                }
                                if !missing.is_empty() {
                                    self.fetch_reader_images(missing);
                                }
                            }
                        }
                        ContentPreview::Quiz(summary) => {
                            let (course, quiz) = (summary.course_id, summary.quiz_id);
                            if !summary.attempts.is_empty()
                                && let Some(item) = self
                                    .course_quizzes
                                    .get_mut(&course)
                                    .and_then(|list| list.iter_mut().find(|q| q.quiz_id == quiz))
                            {
                                item.history = Some(crate::quiz::QuizHistory::from_records(
                                    &summary.attempts,
                                    summary.overall_grade.clone(),
                                ));
                            }
                            if summary.completed_attempts > 0 {
                                self.update_assessment_status(
                                    api::DeadlineKind::Quiz,
                                    course,
                                    quiz,
                                    true,
                                    None,
                                );
                            }
                        }
                        _ => {}
                    }
                    self.content_previews.insert(topic_id, preview);
                    if ready && self.course_tab == CourseTab::Content {
                        self.prefetch_course_files();
                    }
                }
                AppMsg::InspectorVisibilityChanged => {
                    self.ensure_content_preview_for_selected();
                }
                AppMsg::ContentPreviewWindow {
                    topic_id,
                    generation,
                    window,
                } => {
                    if generation == self.content_preview_gen.load(Ordering::Relaxed) {
                        self.change_inline_pages(topic_id, window);
                    }
                }
                AppMsg::ContentPreviewMorePages {
                    topic_id,
                    generation,
                    pages,
                } => {
                    if generation == self.content_preview_gen.load(Ordering::Relaxed)
                        && let Some(ContentPreview::Pages {
                            pages: existing,
                            aspects,
                            window,
                            loading_more,
                            ..
                        }) = self.content_previews.get_mut(&topic_id)
                    {
                        for (ix, px, aspect) in pages {
                            if let Some(slot) = aspects.get_mut(ix) {
                                *slot = aspect;
                            }
                            existing.insert(ix, Some(px));
                        }
                        for ix in window.clone() {
                            existing.entry(ix).or_insert(None);
                        }
                        *loading_more = false;
                    }
                }
                AppMsg::AssessmentLoadProgress { nav, progress } => {
                    if nav == self.navigation {
                        self.assessment_load_progress = Some(progress);
                    }
                }
                AppMsg::AssignmentLoaded {
                    nav,
                    instructions,
                    result,
                } => {
                    if let Ok(detail) = &result {
                        self.load_receipts(detail);
                        self.update_assessment_status(
                            api::DeadlineKind::Assignment,
                            detail.course_id,
                            detail.id,
                            detail.submitted,
                            detail.score.clone(),
                        );
                    }
                    if nav == self.navigation
                        && let Some(a) = &mut self.assignment
                    {
                        a.loading = false;
                        match result {
                            Ok(detail) => {
                                a.instructions_doc = instructions;
                                a.detail = Some(detail);
                            }
                            Err(e) => a.error = Some(e),
                        }
                    }
                }
                AppMsg::AssignmentSubmitted {
                    nav,
                    course_id,
                    folder_id,
                    result,
                } => {
                    // The upload belongs to the assignment, even if the user navigated away.
                    // Reopening its page mid-upload still counts as watching it.
                    let active = self.assignment.as_ref().is_some_and(|a| {
                        a.course_id == course_id
                            && a.folder_id == folder_id
                            && (nav == self.navigation || a.submitting)
                    });
                    let watching = active && self.assignment_on_screen();
                    tx.animated();
                    if active && let Some(a) = &mut self.assignment {
                        a.submitting = false;
                    }
                    match result {
                        Ok(()) => {
                            let mut cleared_inspector_comment = false;
                            for (&tid, prev) in &mut self.content_previews {
                                if let ContentPreview::Assignment { detail, submit, .. } = prev
                                    && detail.course_id == course_id
                                    && detail.id == folder_id
                                {
                                    submit.submitting = false;
                                    detail.submitted = true;
                                    submit.selected_files.clear();
                                    submit.show_submission_form = false;
                                    submit.error = None;
                                    submit.success = Some(
                                        "Assignment submitted! Refreshing submission history…"
                                            .into(),
                                    );
                                    if self.inspector_comment_topic == Some(tid) {
                                        cleared_inspector_comment = true;
                                    }
                                }
                            }
                            if cleared_inspector_comment {
                                self.assignment_comment_edit.clear();
                            }
                            self.update_assessment_status(
                                api::DeadlineKind::Assignment,
                                course_id,
                                folder_id,
                                true,
                                None,
                            );
                            if let Some(a) = &mut self.assignment
                                && a.course_id == course_id
                                && a.folder_id == folder_id
                            {
                                if let Some(detail) = &mut a.detail {
                                    detail.submitted = true;
                                }
                                if active {
                                    a.success = Some("Updating your submissions…".into());
                                    a.flow.refreshing = true;
                                    a.selected_files.clear();
                                    a.show_submission_form = false;
                                    self.assignment_comment_edit.clear();
                                }
                            }
                            if !watching {
                                self.push_toast("Assignment submitted!");
                            }
                        }
                        Err(e) => {
                            let mut shown = false;
                            for prev in self.content_previews.values_mut() {
                                if let ContentPreview::Assignment { detail, submit, .. } = prev
                                    && detail.course_id == course_id
                                    && detail.id == folder_id
                                {
                                    submit.submitting = false;
                                    submit.error = Some(e.clone());
                                    shown = true;
                                }
                            }
                            if active && let Some(a) = &mut self.assignment {
                                a.error = Some(e);
                            } else if !shown {
                                self.push_toast(format!("Assignment submission failed: {e}"));
                            }
                        }
                    }
                }
                AppMsg::UploadChecked {
                    folder_id,
                    path,
                    facts,
                } => {
                    tx.animated();
                    self.note_upload(folder_id, path, facts);
                }
                AppMsg::Receipt { receipt, checking } => {
                    tx.animated();
                    self.receive_receipt(*receipt, checking);
                }
                AppMsg::AssignmentSubmissionRefreshed {
                    course_id,
                    folder_id,
                    result,
                } => {
                    match result {
                        Ok(mut detail) => {
                            // A successful POST confirms submission even if the history endpoint
                            // has not caught up yet.
                            detail.submitted = true;
                            self.update_assessment_status(
                                api::DeadlineKind::Assignment,
                                course_id,
                                folder_id,
                                true,
                                detail.score.clone(),
                            );
                            for prev in self.content_previews.values_mut() {
                                if let ContentPreview::Assignment {
                                    detail: preview_detail,
                                    submit,
                                    ..
                                } = prev
                                    && preview_detail.course_id == course_id
                                    && preview_detail.id == folder_id
                                {
                                    **preview_detail = detail.clone();
                                    submit.success =
                                        Some("Assignment submitted successfully!".into());
                                }
                            }
                            if let Some(a) = &mut self.assignment
                                && a.course_id == course_id
                                && a.folder_id == folder_id
                            {
                                tx.animated();
                                a.show_refreshed(detail, now_secs);
                            }
                        }
                        Err(e) => {
                            if let Some(a) = &mut self.assignment
                                && a.course_id == course_id
                                && a.folder_id == folder_id
                                && a.success.is_some()
                            {
                                tx.animated();
                                a.flow.refreshing = false;
                                a.success = Some(format!(
                                    "Your work was submitted, but the list below could not be refreshed: {e}"
                                ));
                            } else {
                                self.push_toast(
                                    "Assignment submitted; could not refresh submission history.",
                                );
                            }
                        }
                    }
                }
                AppMsg::QuizSummaryLoaded { nav, result } => {
                    if nav == self.navigation
                        && let Some(qs) = &mut self.quiz
                    {
                        qs.loading = false;
                        match result {
                            Ok(summary) => {
                                let completed = summary.completed_attempts > 0;
                                let (course, quiz) = (summary.course_id, summary.quiz_id);
                                if !summary.attempts.is_empty()
                                    && let Some(item) =
                                        self.course_quizzes.get_mut(&course).and_then(|list| {
                                            list.iter_mut().find(|q| q.quiz_id == quiz)
                                        })
                                {
                                    item.history = Some(crate::quiz::QuizHistory::from_records(
                                        &summary.attempts,
                                        summary.overall_grade.clone(),
                                    ));
                                }
                                qs.summary = Some(summary);
                                if completed {
                                    self.update_assessment_status(
                                        api::DeadlineKind::Quiz,
                                        course,
                                        quiz,
                                        true,
                                        None,
                                    );
                                }
                            }
                            Err(e) => qs.error = Some(e),
                        }
                    }
                }
                AppMsg::QuizPageLoaded { nav, result } => {
                    if nav == self.navigation
                        && let Some(qs) = &mut self.quiz
                    {
                        qs.loading = false;
                        match result {
                            Ok(data) => {
                                let (course, quiz) = (qs.course_id, qs.quiz_id);
                                self.content_previews.retain(|_, p| {
                                    !matches!(
                                        p,
                                        ContentPreview::Quiz(summary)
                                            if summary.course_id == course && summary.quiz_id == quiz
                                    )
                                });
                                let imgs: Vec<String> = data
                                    .questions
                                    .iter()
                                    .flat_map(|q| {
                                        q.prompt_doc
                                            .iter()
                                            .chain(
                                                q.options
                                                    .iter()
                                                    .filter_map(|opt| opt.label_doc.as_ref()),
                                            )
                                            .chain(
                                                q.inputs
                                                    .iter()
                                                    .filter_map(|inp| inp.label_doc.as_ref()),
                                            )
                                            .chain(q.segments.iter().filter_map(|seg| match seg {
                                                quiz::PromptSegment::Html { doc, .. } => {
                                                    doc.as_ref()
                                                }
                                                quiz::PromptSegment::Blank { .. } => None,
                                            }))
                                    })
                                    .flat_map(|d| d.blocks.iter())
                                    .filter_map(|b| match b {
                                        reader::Block::Image { url, .. } => Some(url.clone()),
                                        _ => None,
                                    })
                                    .collect();
                                if qs.started_at.is_none() {
                                    qs.started_at = Some(Instant::now());
                                }
                                if let Some(mins) = data.time_limit_minutes
                                    && let Some(summary) = &mut qs.summary
                                    && summary.time_limit_minutes.is_none()
                                {
                                    summary.time_limit_minutes = Some(mins);
                                }
                                let total_limit_secs = data
                                    .time_limit_minutes
                                    .or_else(|| {
                                        qs.summary.as_ref().and_then(|s| s.time_limit_minutes)
                                    })
                                    .map(|m| i64::from(m) * 60);
                                let now = Instant::now();
                                if let Some(rem) = data.remaining_seconds {
                                    qs.timer = Some(views::quiz::QuizTimer {
                                        attempt_id: data.attempt_id,
                                        synced_remaining_secs: rem,
                                        synced_at: now,
                                        total_limit_secs,
                                    });
                                } else if let Some(existing) = &mut qs.timer
                                    && existing.attempt_id == data.attempt_id
                                {
                                    if existing.total_limit_secs.is_none() {
                                        existing.total_limit_secs = total_limit_secs;
                                    }
                                } else if let Some(limit_secs) = total_limit_secs {
                                    qs.timer = Some(views::quiz::QuizTimer {
                                        attempt_id: data.attempt_id,
                                        synced_remaining_secs: limit_secs,
                                        synced_at: qs.started_at.unwrap_or(now),
                                        total_limit_secs: Some(limit_secs),
                                    });
                                } else {
                                    qs.timer = None;
                                }
                                qs.last_timer_display_secs = None;
                                qs.focused_question = 0;
                                self.quiz_picker = None;
                                self.quiz_failed.clear();
                                qs.saving = false;
                                self.quiz_text_edit = data
                                    .questions
                                    .iter()
                                    .map(|q| {
                                        q.inputs.iter().map(|f| TextEdit::new(&f.value)).collect()
                                    })
                                    .collect();
                                qs.page_data = Some(data);
                                qs.error = None;
                                if !imgs.is_empty() {
                                    self.fetch_reader_images(imgs);
                                }
                            }
                            Err(e) => qs.error = Some(e),
                        }
                    }
                }
                AppMsg::CredentialsCleared(result) => self.credentials_cleared(result),
                AppMsg::QuizSaved {
                    nav,
                    revision,
                    question_ix,
                    result,
                } => {
                    if nav == self.navigation
                        && let Some(qs) = &mut self.quiz
                    {
                        self.quiz_pending.retain(|&ix, rev| {
                            if *rev != revision || question_ix.is_some_and(|i| i != ix) {
                                return true;
                            }
                            if result.is_ok()
                                && let Some(q) =
                                    qs.page_data.as_mut().and_then(|d| d.questions.get_mut(ix))
                            {
                                q.saved = true;
                            } else if result.is_err() {
                                self.quiz_failed.insert(ix);
                            }
                            false
                        });
                        qs.saving = !self.quiz_pending.is_empty();
                        if let Err(e) = result
                            && !self.quiz_failed.is_empty()
                        {
                            self.push_toast(format!("Auto-save error: {e}"));
                        }
                    }
                }
                AppMsg::QuizSubmitSending { nav } => {
                    if nav == self.navigation
                        && let Some(qs) = self.quiz.as_mut().filter(|q| q.submitting)
                    {
                        qs.submit_step = Some(views::quiz::SubmitStep::Sending);
                        tx.animated();
                    }
                }
                AppMsg::QuizSubmitted { nav, result } => {
                    if nav == self.navigation
                        && let Some(qs) = &mut self.quiz
                    {
                        // Nothing the server sends animates unless asked to.
                        tx.animated();
                        qs.submitting = false;
                        match result {
                            Ok(attempt_id) => {
                                qs.submitted = true;
                                qs.submit_step = Some(views::quiz::SubmitStep::Results);
                                qs.page_data = None;
                                qs.timer = None;
                                let (course, quiz) = (qs.course_id, qs.quiz_id);
                                self.content_previews.retain(|_, p| {
                                    !matches!(
                                        p,
                                        ContentPreview::Quiz(summary)
                                            if summary.course_id == course && summary.quiz_id == quiz
                                    )
                                });
                                if let Some(item) = self
                                    .course_quizzes
                                    .get_mut(&course)
                                    .and_then(|list| list.iter_mut().find(|q| q.quiz_id == quiz))
                                    && let Some(summary) = &qs.summary
                                {
                                    item.history = Some(crate::quiz::QuizHistory {
                                        fetched: std::time::Instant::now(),
                                        used: summary.completed_attempts + 1,
                                        ongoing: false,
                                        review: Some(attempt_id),
                                        grade: None,
                                    });
                                }
                                self.update_assessment_status(
                                    api::DeadlineKind::Quiz,
                                    course,
                                    quiz,
                                    true,
                                    None,
                                );
                                self.open_quiz_attempt_result(attempt_id);
                            }
                            Err(e) => {
                                // The card stays open to say so and offer another go.
                                qs.submit_step = None;
                                qs.error = Some(e);
                            }
                        }
                    }
                }
                AppMsg::QuizHistoryLoaded(course, id, history) => {
                    if let Some(item) = self
                        .course_quizzes
                        .get_mut(&course)
                        .and_then(|list| list.iter_mut().find(|q| q.quiz_id == id))
                        && item
                            .history
                            .as_ref()
                            .is_none_or(|h| h.fetched < history.fetched)
                    {
                        item.history = Some(history);
                    }
                }
                AppMsg::CourseQuizzesLoaded {
                    course_id,
                    mut items,
                } => {
                    self.course_quizzes_loading.remove(&course_id);
                    if let Some(previous) = self.course_quizzes.get(&course_id) {
                        for item in &mut items {
                            item.history = previous
                                .iter()
                                .find(|q| q.quiz_id == item.quiz_id)
                                .and_then(|q| q.history.clone());
                        }
                    }
                    if self.course_tab == CourseTab::Quizzes
                        && self.course.as_ref().is_some_and(|c| c.id == course_id)
                        && let Some(client) = self.client.clone()
                    {
                        let ids: Vec<_> = items
                            .iter()
                            .filter(|q| {
                                q.history
                                    .as_ref()
                                    .is_none_or(|h| h.fetched.elapsed().as_secs() >= 60)
                            })
                            .map(|q| q.quiz_id)
                            .collect();
                        if !ids.is_empty() {
                            let client = client.clone();
                            self.spawn_bulk(move |tx, waker| {
                                let next = std::sync::atomic::AtomicUsize::new(0);
                                let workers = ids.len().min(4);
                                std::thread::scope(|scope| {
                                    for _ in 0..workers {
                                        let tx = tx.clone();
                                        let waker = waker.clone();
                                        let client = &client;
                                        let ids = &ids;
                                        let next = &next;
                                        scope.spawn(move || {
                                            loop {
                                                let idx = next.fetch_add(
                                                    1,
                                                    std::sync::atomic::Ordering::Relaxed,
                                                );
                                                let Some(&id) = ids.get(idx) else { break };
                                                let started = std::time::Instant::now();
                                                if let Ok(Some(mut history)) =
                                                    client.quiz_history(course_id, id)
                                                {
                                                    history.fetched = started;
                                                    let _ = tx.send_blocking(
                                                        AppMsg::QuizHistoryLoaded(
                                                            course_id, id, history,
                                                        ),
                                                    );
                                                    if let Some(w) = &waker {
                                                        w();
                                                    }
                                                }
                                            }
                                        });
                                    }
                                });
                            });
                        }
                    }
                    self.course_quizzes.insert(course_id, items);
                    self.bump_course_rev(None, course_id);
                }
                AppMsg::QuizAttemptResultLoaded { nav, result } => {
                    if nav == self.navigation
                        && let Some(qs) = &mut self.quiz
                    {
                        if qs.submit_card_open() {
                            tx.animated();
                        }
                        qs.loading = false;
                        qs.confirm_submit = false;
                        qs.submit_step = None;
                        match result {
                            Ok(res) => {
                                let imgs: Vec<String> = res
                                    .questions
                                    .iter()
                                    .flat_map(|q| {
                                        q.prompt_doc.iter().chain(
                                            q.options
                                                .iter()
                                                .filter_map(|opt| opt.label_doc.as_ref()),
                                        )
                                    })
                                    .flat_map(|d| d.blocks.iter())
                                    .filter_map(|b| match b {
                                        reader::Block::Image { url, .. } => Some(url.clone()),
                                        _ => None,
                                    })
                                    .collect();
                                if let Some(history) = self
                                    .course_quizzes
                                    .get_mut(&res.course_id)
                                    .and_then(|list| {
                                        list.iter_mut().find(|q| q.quiz_id == res.quiz_id)
                                    })
                                    .and_then(|q| q.history.as_mut())
                                    && history.review == Some(res.attempt_id)
                                {
                                    history.grade = [&res.overall_grade, &res.attempt_score]
                                        .into_iter()
                                        .find(|g| !g.trim().is_empty())
                                        .cloned()
                                        .or_else(|| history.grade.clone());
                                }
                                qs.attempt_result = Some(res);
                                qs.error = None;
                                if !imgs.is_empty() {
                                    self.fetch_reader_images(imgs);
                                }
                            }
                            Err(e) => qs.error = Some(e),
                        }
                    }
                }
                AppMsg::ReadsSynced(done, failed) => {
                    self.read_sending = false;
                    let removed = !done.is_empty();
                    for (item, accepted) in done {
                        self.state.pending_reads.remove(&item);
                        if accepted {
                            self.account.viewed.insert(item.2);
                        }
                    }
                    if removed {
                        self.state.save();
                    }
                    if failed {
                        self.push_toast("Read status queued. RustZone will retry on refresh.");
                    } else {
                        self.flush_reads()
                    }
                }
                AppMsg::TopicDownloaded {
                    transfer_id,
                    topic_id,
                    title,
                    revision,
                    open,
                    reveal,
                    result,
                } => {
                    self.transfers.finish(transfer_id);
                    self.downloading.remove(&topic_id);
                    match result {
                        Ok(path) => {
                            if let Some(prev) = &mut self.doc_preview
                                && prev.topic.topic_id == topic_id
                                && prev.player.is_some()
                            {
                                prev.local_path = Some(path.clone());
                            }
                            self.downloads.record(topic_id, path.clone(), revision);
                            if !reveal {
                                self.record_file_read(topic_id);
                            }
                            rows_dirty = true;
                            if reveal {
                                match platform::show_in_folder(&path) {
                                    Ok(()) => self.push_toast(format!("Showing {title}")),
                                    Err(e) => self.push_toast(format!("Could not show file: {e}")),
                                }
                            } else if open {
                                match platform::open_target(&path) {
                                    Ok(()) => self.push_toast(format!("Opened {title}")),
                                    Err(e) => self.push_toast(format!("Could not open file: {e}")),
                                }
                            } else {
                                self.push_toast(format!("Downloaded {title}"));
                            }
                        }
                        Err(e) => self.push_toast(format!("Download failed: {e}")),
                    }
                }
                AppMsg::NoteLoaded(key, value) => {
                    if let Some(slot @ None) = self.note_previews.get_mut(&key) {
                        *slot = Some(value);
                    }
                }
                AppMsg::NoteSaved(result) => self.push_toast(match result {
                    Ok(()) => "Note saved".into(),
                    Err(e) => format!("Could not save note: {e}"),
                }),
                AppMsg::FileCacheCleared(result, stats, missing) => {
                    self.clearing_file_cache = false;
                    self.cache_stats = stats;
                    for (id, path) in missing {
                        if self
                            .downloads
                            .entries
                            .get(&id)
                            .is_some_and(|e| e.path == path)
                        {
                            self.downloads.entries.remove(&id);
                        }
                    }
                    self.downloads.save();
                    rows_dirty = true;
                    // Fetch the author photos on screen again.
                    self.fetches.forget_recent();
                    if let Some(id) = self.course.as_ref().map(|c| c.id) {
                        self.request_resources(id, fetch::resources_for_tab(self.course_tab));
                    }
                    match result {
                        Ok(bytes) => self.push_toast(format!(
                            "Cleared {} of cached files and previews",
                            cache::format_bytes(bytes)
                        )),
                        Err(e) => self.push_toast(format!("Could not clear cache: {e}")),
                    }
                }
                AppMsg::BatchDownloadDone {
                    ids,
                    saved,
                    failed,
                    error,
                    cancelled,
                } => {
                    self.batch_cancel = None;
                    for id in ids {
                        self.downloading.remove(&id);
                    }
                    let count = saved.len();
                    for (id, path, revision) in saved {
                        self.downloads.record_unsaved(id, path, revision);
                    }
                    self.downloads.save();
                    rows_dirty = true;
                    self.push_toast(if cancelled {
                        format!("Download cancelled after {count} files")
                    } else if let Some(error) = error {
                        format!("Downloaded {count} files, {failed} failed: {error}")
                    } else {
                        format!("Downloaded {count} files")
                    });
                }
                AppMsg::SyncPlanned {
                    course_id,
                    files,
                    missing,
                    total,
                } => self.sync_planned(course_id, files, missing, total),
                AppMsg::SyncProgress {
                    course_id,
                    completed,
                    fraction,
                    saved,
                } => self.sync_progress(course_id, completed, fraction, saved),
                AppMsg::SyncDone {
                    course_id,
                    files,
                    completed,
                    cancelled,
                    failed,
                    error,
                } => {
                    rows_dirty |=
                        self.sync_done(course_id, files, completed, cancelled, failed, error);
                }
                AppMsg::UpdateChecked { manual, result } => {
                    self.update_checking = false;
                    match result {
                        Ok(updater::UpdateCheckResult::Available(info)) => {
                            let ver = info.version.clone();
                            self.update_status = Some(format!("RustZone v{ver} is available"));
                            self.update_available = Some(info);
                            if manual {
                                self.update_dismissed = false;
                                self.push_toast(format!("RustZone v{ver} is available"));
                            }
                        }
                        Ok(updater::UpdateCheckResult::UpToDate) => {
                            self.update_available = None;
                            if manual {
                                self.update_status = Some(format!(
                                    "You're up to date (v{})",
                                    updater::CURRENT_VERSION
                                ));
                                self.push_toast(format!(
                                    "RustZone v{} is up to date",
                                    updater::CURRENT_VERSION
                                ));
                            }
                        }
                        Err(e) => {
                            if manual {
                                self.update_status = Some(format!("Update check failed: {e}"));
                                self.push_toast("Could not check for updates");
                            }
                        }
                    }
                }
                AppMsg::UpdateProgress(progress) => {
                    let detail = match progress.total {
                        Some(t) if progress.downloaded > 0 => format!(
                            " ({} / {})",
                            cache::format_bytes(progress.downloaded),
                            cache::format_bytes(t)
                        ),
                        _ if progress.downloaded > 0 => {
                            format!(" ({})", cache::format_bytes(progress.downloaded))
                        }
                        _ => String::new(),
                    };
                    self.update_status = Some(format!("{}{}", progress.stage, detail));
                    self.update_progress = Some(progress);
                }
                AppMsg::UpdateInstallFinished(result) => {
                    self.update_installing = false;
                    self.update_progress = None;
                    self.status_message = None;
                    match result {
                        Ok(updater::InstallOutcome::Restarting(msg)) => {
                            self.update_status = Some(msg.clone());
                            self.push_toast(msg);
                            std::thread::spawn(|| {
                                std::thread::sleep(Duration::from_millis(350));
                                {
                                    cache::flush_writes();
                                    std::process::exit(0)
                                };
                            });
                        }
                        Ok(updater::InstallOutcome::ManualAction(msg)) => {
                            self.update_status = Some(msg.clone());
                            self.push_toast(msg);
                        }
                        Err(e) => {
                            self.update_status = Some(format!("Update failed: {e}"));
                            self.push_toast(format!("Update failed: {e}"));
                        }
                    }
                }
                AppMsg::SettingsInfoLoaded {
                    themes,
                    fonts,
                    cache_stats,
                    has_saved_credentials,
                    saved_username,
                } => {
                    self.available_themes = themes;
                    if let Some(f) = fonts {
                        self.font_search_names = f.iter().map(|n| n.to_lowercase()).collect();
                        self.available_fonts = f;
                    }
                    self.cache_stats = cache_stats;
                    self.has_saved_credentials = has_saved_credentials;
                    if let Some(u) = saved_username {
                        if self.cred_username_edit.text.trim().is_empty() {
                            self.cred_username_edit = rune::TextEdit::new(&u);
                        }
                        self.saved_username = Some(u);
                    }
                }
                AppMsg::PullRefresh => {
                    if !self.loading && !self.auth_in_progress {
                        self.refresh();
                    }
                }
                AppMsg::AssignmentFileCached { url, path } => {
                    self.downloads
                        .record(cache::assignment_file_id(&url), path, String::new());
                }
                AppMsg::TransferProgress {
                    id,
                    downloaded,
                    total,
                } => {
                    self.transfers.update(id, downloaded, total);
                    if self.assignment_shows_transfer(id) {
                        tx.animated();
                    }
                }
                AppMsg::TransferFinished { id, message } => {
                    let on_page = self.assignment_shows_transfer(id);
                    if self.transfers.finish(id) && !on_page {
                        self.push_toast(message);
                    }
                }
                AppMsg::Toast(msg) => self.push_toast(msg),
                AppMsg::SilentReauthCheckResult {
                    saved_credentials,
                    can_reauth,
                    original_error,
                } => {
                    self.checking_reauth = false;
                    self.has_saved_credentials = saved_credentials;
                    if can_reauth && !self.auth_in_progress {
                        self.error = None;
                        self.start_browser_login(true);
                    } else {
                        if !can_reauth {
                            self.silent_reauth_tried = false;
                        }
                        self.error = Some(original_error);
                    }
                }
                AppMsg::Error(e) => {
                    self.fetches.startup_client = None;
                    self.fetches.listing = false;
                    self.fetches.startup_client = None;
                    self.fetches.clear_pending();
                    self.loading = false;
                    self.offline = true;
                    if !self.fetches.awaiting_cache {
                        // Saved deadlines still get their reminders.
                        self.check_alerts();
                    }
                    if looks_like_auth_error(&e)
                        && !self.silent_reauth_tried
                        && !self.auth_in_progress
                    {
                        self.silent_reauth_tried = true;
                        if self.has_saved_credentials {
                            self.error = None;
                            self.start_browser_login(true);
                        } else {
                            // Check saved WebView/browser profile off the UI thread so Android
                            // CookieManager.getInstance() never cold-loads Chromium on the main thread.
                            self.checking_reauth = true;
                            let orig = e;
                            let cookie = self.cookie_file.clone();
                            // The keyring can take many seconds, so not in the shared pool.
                            self.spawn_dedicated(move |tx, waker| {
                                let saved_credentials = auth::probe_saved_credentials(
                                    cfg!(target_os = "linux")
                                        && instance::dmu()
                                        && cookie.is_file()
                                        && auth::keyring_available(),
                                    auth::has_saved_credentials,
                                    std::thread::sleep,
                                );
                                let can_reauth = saved_credentials || auth::has_saved_profile();
                                let _ = tx.send_blocking(AppMsg::SilentReauthCheckResult {
                                    saved_credentials,
                                    can_reauth,
                                    original_error: orig,
                                });
                                if let Some(w) = waker {
                                    w();
                                }
                            });
                        }
                    } else {
                        self.error = Some(e);
                    }
                }
            }
        }
        if rows_dirty {
            self.rebuild_rows();
        }
        if changed {
            self.resume_pending_assignment();
            self.resume_pending_quiz();
            self.resume_pending_preview();
        }
        if let Some(a) = &mut self.assignment
            && let Some(left) = a.flow.confirmation_left(now_secs)
        {
            if left.is_zero() {
                a.dismiss_confirmation();
                tx.animated();
                changed = true;
            } else {
                tx.wake_after(left);
            }
        }
        if let Some((_, at)) = &self.toast {
            tx.wake_after(Duration::from_secs(4).saturating_sub(at.elapsed()));
        }
        let quiz_save_due = self.quiz.as_mut().and_then(|qs| {
            let (at, q_ix) = qs.pending_text_save?;
            let debounce = Duration::from_millis(400);
            if at.elapsed() >= debounce {
                qs.pending_text_save = None;
                Some(q_ix)
            } else {
                tx.wake_after(debounce - at.elapsed());
                None
            }
        });
        if let Some(q_ix) = quiz_save_due {
            self.save_active_quiz_page(q_ix);
            changed = true;
        }
        if let Some(qs) = &mut self.quiz
            && qs.page_data.is_some()
            && !qs.submitted
            && let Some(timer) = qs.timer
        {
            let now = Instant::now();
            let displayed = timer.remaining_secs(now).max(0);
            if qs.last_timer_display_secs != Some(displayed) {
                let prev = qs.last_timer_display_secs;
                qs.last_timer_display_secs = Some(displayed);
                qs.timer_label
                    .set(crate::views::quiz::format_quiz_countdown(displayed));
                let warn = timer
                    .total_limit_secs
                    .map(|limit| (limit / 5).clamp(60, 300))
                    .unwrap_or(300);
                let bucket = |s: i64| {
                    if s <= 0 {
                        0
                    } else if s <= 60 {
                        1
                    } else if s <= warn {
                        2
                    } else {
                        3
                    }
                };
                if prev.is_none_or(|p| bucket(p) != bucket(displayed)) {
                    changed = true;
                }
            }
            if let Some(delay) = timer.next_tick_delay(now) {
                tx.wake_after(delay);
            }
        }
        changed
    }
}

/// Applies the saved speed and goes back to where the topic was left. Returns what to tell
/// the user when it did.
#[allow(clippy::unnecessary_mut_passed)]
fn restore_playback(
    player: &mut preview::media::Player,
    prev: &mut DocPreview,
    state: &cache::AppState,
) -> Option<String> {
    let rate = state.media_playback_rate;
    if (rate - 1.0).abs() > 0.01 {
        player.set_rate(rate);
    }
    let saved = || state.media_positions.get(&prev.topic.topic_id).copied();
    let pos = prev
        .pending_media_seek
        .take()
        .or_else(saved)
        .filter(|pos| *pos >= 5.0)?;
    player.seek(pos);
    let secs = pos as u64;
    Some(format!(
        "Resumed playback at {}:{:02}",
        secs / 60,
        secs % 60
    ))
}

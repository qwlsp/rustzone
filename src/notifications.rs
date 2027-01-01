//! Local updates from the same data as Activity, News, Grades and Deadlines.
use crate::{
    CourseTab, RustZone,
    api::{self, DeadlineKind, GradeValue},
    theme::palette,
    ui::*,
};
use rune::{Color, Cursor, El, col, el, row, text};
use std::hash::{DefaultHasher, Hash, Hasher};

#[derive(Default)]
pub(crate) struct NoticeCache {
    revision: u64,
    expires: i64,
    items: Vec<Notice>,
}

#[derive(Clone)]
struct Reminder {
    kind: DeadlineKind,
    id: u64,
    url: String,
    when: String,
}

struct Notice {
    /// A deadline whose work is already in, so there is nothing left to do.
    done: bool,
    reminder: Option<Reminder>,
    key: String,
    course: String,
    title: String,
    kind: &'static str,
    glyph: &'static str,
    score: Option<String>,
    time: i64,
    cid: u64,
    news: Option<u64>,
    topic: Option<u64>,
    target: Option<(CourseTab, String)>,
}
fn topic_notice_time(t: &crate::api::Topic) -> Option<i64> {
    t.last_modified_date
        .as_deref()
        .or(t.created_date.as_deref())
        .and_then(api::parse_iso_unix)
        .filter(|&ts| ts > 0)
}
pub(crate) fn visit_visible_topics<'a>(
    mods: &'a [crate::api::Module],
    f: &mut impl FnMut(&'a crate::api::Topic) -> bool,
) -> bool {
    for m in mods {
        if m.is_hidden {
            continue;
        }
        for t in &m.topics {
            if !t.is_hidden && !f(t) {
                return false;
            }
        }
        if !visit_visible_topics(&m.modules, f) {
            return false;
        }
    }
    true
}
/// Drops the "Subject:" label and greeting that hide the point of a post.
pub(crate) fn post_preview(title: &str) -> &str {
    let mut rest = title;
    if let Some((label, body)) = rest.split_once(':')
        && label.eq_ignore_ascii_case("subject")
    {
        rest = body.trim_start();
    }
    if let Some((intro, body)) = rest.split_once(',') {
        let mut words = intro.split_whitespace();
        let greeting = words.next().is_some_and(|w| {
            ["dear", "hi", "hello"]
                .iter()
                .any(|g| w.eq_ignore_ascii_case(g))
        });
        let group = words.next().is_some_and(|w| {
            ["all", "students", "everyone"]
                .iter()
                .any(|g| w.eq_ignore_ascii_case(g))
        });
        if greeting && group && words.next().is_none() {
            rest = body.trim_start();
        }
    }
    if rest.is_empty() { title } else { rest }
}
fn fingerprint(g: &GradeValue) -> u64 {
    let mut h = DefaultHasher::new();
    g.display_score().hash(&mut h);
    if let Some(c) = &g.comments {
        c.text.hash(&mut h);
        c.html.hash(&mut h);
    }
    h.finish()
}
impl RustZone {
    fn grade_notice_time(&self, cid: u64, g: &GradeValue) -> Option<i64> {
        let feedback = crate::alerts::has_feedback(g);
        (feedback || g.display_score() != "—").then(|| self.grade_time(cid, g))
    }
    fn grade_time(&self, cid: u64, g: &GradeValue) -> i64 {
        crate::alerts::grade_time(&self.state, cid, g)
    }
    pub(crate) fn observe_grades(&mut self, id: u64, grades: &[GradeValue]) {
        let Some(old) = self.grades_cache.get(&id) else {
            return;
        };
        let mut changed = false;
        for g in grades {
            let key = &g.grade_object_identifier;
            if key.is_empty()
                || g.last_modified
                    .as_deref()
                    .and_then(api::parse_iso_unix)
                    .is_some()
                || old
                    .iter()
                    .find(|v| v.grade_object_identifier == *key)
                    .is_some_and(|v| fingerprint(v) == fingerprint(g))
            {
                continue;
            }
            self.state
                .grade_updates
                .insert(format!("{id}/{key}"), api::now_unix_secs());
            changed = true;
        }
        if changed {
            self.state.save()
        }
    }
    fn notices(&self) -> std::cell::Ref<'_, Vec<Notice>> {
        let now = api::now_unix_secs();
        if self.notice_cache.borrow().revision != self.data_rev
            || self.notice_cache.borrow().expires <= now
        {
            *self.notice_cache.borrow_mut() = self.build_notices(now);
        }
        std::cell::Ref::map(self.notice_cache.borrow(), |cache| &cache.items)
    }
    fn build_notices(&self, now: i64) -> NoticeCache {
        let lead = self.state.reminder_window();
        let mut expires = i64::MAX;
        let mut out = Vec::new();
        for course in self.news_sources() {
            let cid = course.id;
            let course = course.title();
            for d in self.deadlines_cache.get(&cid).into_iter().flatten() {
                let Some(iso) = d.due_date.as_deref() else {
                    continue;
                };
                let Some(due) = api::parse_iso_unix(iso) else {
                    continue;
                };
                if due <= now {
                    continue;
                }
                let time = due - lead;
                if time > now {
                    expires = expires.min(time);
                    continue;
                }
                expires = expires.min(due);
                let (kind, glyph, prefix) = match d.kind {
                    DeadlineKind::Assignment => ("Assignment", "file_text", "Due"),
                    DeadlineKind::Quiz => ("Quiz", "clipboard-check", "Due"),
                    DeadlineKind::Event if d.is_checklist() => {
                        ("Checklist", "clipboard-check", "Due")
                    }
                    DeadlineKind::Event => ("Event", "calendar", "Starts"),
                };
                let when = format!("{prefix} {}", crate::views::feeds::format_compact_due(iso));
                out.push(Notice {
                    done: d.submitted == Some(true),
                    key: format!("deadline/{cid}/{}/{}/{due}", d.kind.label(), d.id),
                    course: course.to_owned(),
                    cid,
                    title: d.title.clone(),
                    kind,
                    glyph,
                    score: (d.submitted == Some(true)).then(|| "Submitted".to_owned()),
                    time,
                    target: None,
                    reminder: Some(Reminder {
                        kind: d.kind,
                        id: d.id,
                        url: d.url.clone(),
                        when,
                    }),
                    news: None,
                    topic: None,
                });
            }
            for a in self.activity_cache.get(&cid).into_iter().flatten() {
                let time = a
                    .published
                    .as_deref()
                    .and_then(api::parse_iso_unix)
                    .unwrap_or_default();
                let title = a.text.clone();
                out.push(Notice {
                    done: false,
                    reminder: None,
                    key: format!("post/{cid}/{}/{time}", a.id),
                    course: course.to_owned(),
                    cid,
                    title: if title.trim().is_empty() {
                        a.author.clone()
                    } else {
                        title
                    },
                    kind: "Activity Feed",
                    glyph: "discussion",
                    score: None,
                    time,
                    target: Some((CourseTab::Activity, format!("activity/{}", a.id))),
                    news: None,
                    topic: None,
                });
            }
            for n in self
                .news_cache
                .get(&cid)
                .into_iter()
                .flatten()
                .filter(|n| !n.is_hidden)
            {
                out.push(Notice {
                    done: false,
                    reminder: None,
                    key: format!("news/{cid}/{}", n.id),
                    course: course.to_owned(),
                    cid,
                    title: n.title.clone(),
                    kind: "Announcement",
                    glyph: "news",
                    score: None,
                    time: n
                        .start_date
                        .as_deref()
                        .and_then(api::parse_iso_unix)
                        .unwrap_or_default(),
                    news: Some(n.id),
                    topic: None,
                    target: None,
                });
            }
            for (ix, g) in self
                .grades_cache
                .get(&cid)
                .into_iter()
                .flatten()
                .enumerate()
            {
                let key = format!("{cid}/{}", g.grade_object_identifier);
                let Some(time) = self.grade_notice_time(cid, g) else {
                    continue;
                };
                out.push(Notice {
                    done: false,
                    reminder: None,
                    key: format!("grade/{key}/{time}"),
                    course: course.to_owned(),
                    cid,
                    title: g.grade_object_name.clone(),
                    score: Some(g.display_score().replace(" %", "%")).filter(|s| s != "—"),
                    kind: if time == 0 { "Grade" } else { "Grade updated" },
                    glyph: "grade",
                    target: Some((CourseTab::Grades, format!("cgrade/{cid}/{ix}"))),
                    time,
                    news: None,
                    topic: None,
                });
            }
            if let Some(toc) = self.content_cache.get(&cid) {
                visit_visible_topics(&toc.modules, &mut |t| {
                    let Some(time) = topic_notice_time(t) else {
                        return true;
                    };
                    let updated = self.state.file_updated(t);
                    out.push(Notice {
                        done: false,
                        reminder: None,
                        key: format!("content/{cid}/{}/{time}", t.topic_id),
                        course: course.to_owned(),
                        cid,
                        title: t.title.clone(),
                        kind: if updated {
                            "File updated"
                        } else {
                            "Content added"
                        },
                        glyph: if updated { "edit" } else { "file_text" },
                        score: None,
                        time,
                        news: None,
                        topic: Some(t.topic_id),
                        target: None,
                    });
                    true
                });
            }
        }
        out.sort_by_key(|n| std::cmp::Reverse(n.time));
        NoticeCache {
            revision: self.data_rev,
            expires,
            items: out,
        }
    }
    fn unread_notice(&self, n: &Notice) -> bool {
        if n.done {
            false
        } else if let Some(id) = n.news {
            !self.state.seen_announcements.contains(&id)
        } else {
            n.time > self.state.notifications_seen
                && !self.state.read_notifications.contains(&n.key)
        }
    }
    pub(crate) fn mark_notice_read(&mut self, key: &str) {
        self.state.read_notifications.insert(key.to_owned());
        #[cfg(not(test))]
        self.state.save();
    }
    pub(crate) fn has_notifications(&self) -> bool {
        let now = api::now_unix_secs();
        let since = self.state.notifications_seen;
        let seen = self.state.seen_announcements.len();
        let read = self.state.read_notifications.len();
        if let Some(summary) = self.notification_cache.get()
            && summary.revision == self.data_rev
            && summary.expires > now
            && summary.since == since
            && summary.announcements == seen
            && summary.read == read
        {
            return summary.unread;
        }
        // Short-circuit scan without building or sorting NoticeCache.
        let lead = self.state.reminder_window();
        let mut expires = i64::MAX;
        let mut value = false;
        'scan: for course in self.news_sources() {
            let cid = course.id;
            for n in self
                .news_cache
                .get(&cid)
                .into_iter()
                .flatten()
                .filter(|n| !n.is_hidden)
            {
                if !self.state.seen_announcements.contains(&n.id) {
                    value = true;
                    break 'scan;
                }
            }
            for d in self.deadlines_cache.get(&cid).into_iter().flatten() {
                let Some(due) = d.due_date.as_deref().and_then(api::parse_iso_unix) else {
                    continue;
                };
                if due <= now {
                    continue;
                }
                let time = due - lead;
                if time > now {
                    expires = expires.min(time);
                    continue;
                }
                expires = expires.min(due);
                if d.submitted != Some(true)
                    && time > since
                    && !self.state.read_notifications.contains(&format!(
                        "deadline/{cid}/{}/{}/{due}",
                        d.kind.label(),
                        d.id
                    ))
                {
                    value = true;
                    break 'scan;
                }
            }
            for a in self.activity_cache.get(&cid).into_iter().flatten() {
                let time = a
                    .published
                    .as_deref()
                    .and_then(api::parse_iso_unix)
                    .unwrap_or_default();
                if time > since
                    && !self
                        .state
                        .read_notifications
                        .contains(&format!("post/{cid}/{}/{time}", a.id))
                {
                    value = true;
                    break 'scan;
                }
            }
            for g in self.grades_cache.get(&cid).into_iter().flatten() {
                let Some(time) = self.grade_notice_time(cid, g) else {
                    continue;
                };
                if time > since
                    && !self
                        .state
                        .read_notifications
                        .contains(&format!("grade/{cid}/{}/{time}", g.grade_object_identifier))
                {
                    value = true;
                    break 'scan;
                }
            }
            if let Some(toc) = self.content_cache.get(&cid) {
                let mut found = false;
                visit_visible_topics(&toc.modules, &mut |t| {
                    let Some(time) = topic_notice_time(t) else {
                        return true;
                    };
                    if time > since
                        && !self
                            .state
                            .read_notifications
                            .contains(&format!("content/{cid}/{}/{time}", t.topic_id))
                    {
                        found = true;
                        return false;
                    }
                    true
                });
                if found {
                    value = true;
                    break 'scan;
                }
            }
        }
        self.notification_cache
            .set(Some(crate::NotificationSummary {
                revision: self.data_rev,
                expires,
                since,
                announcements: seen,
                read,
                unread: value,
            }));
        value
    }
    /// A dropdown under the bell, or a page of its own on a phone.
    pub(crate) fn notification_panel(
        &self,
        [width, height]: [f32; 2],
        [top, right]: [f32; 2],
        [safe_top, safe_bottom]: [f32; 2],
    ) -> El {
        let p = palette();
        let is_mobile = width < 600.0;
        let notices = self.notices();
        let grade_total = notices
            .iter()
            .filter(|n| matches!(n.target, Some((CourseTab::Grades, _))))
            .count();
        let mut items: Vec<_> = notices.iter().collect();
        if self.notification_grades {
            items.retain(|n| matches!(n.target, Some((CourseTab::Grades, _))));
        }
        // Upcoming deadlines lead; everything else stays newest first.
        items.sort_by_key(|n| (n.reminder.is_none(), n.done));
        // A phone keeps finished work folded away under what is still due.
        let done_total = items.iter().filter(|n| n.done).count();
        let due_total = items.iter().filter(|n| n.reminder.is_some()).count() - done_total;
        let fold = is_mobile && done_total > 0;
        if fold && !self.notification_done {
            items.retain(|n| !n.done);
        }
        let unread_total = items.iter().filter(|n| self.unread_notice(n)).count();
        // Theme `muted` can be too faint for small text, so derive it from the foreground.
        let secondary = tint(p.foreground, 0x99);

        let mut rows = col()
            .w_full()
            .px(6.)
            .pb(if is_mobile { safe_bottom + 20. } else { 8. });
        if items.is_empty() && !fold {
            rows = rows.child(
                col()
                    .w_full()
                    .py(40.)
                    .center()
                    .gap(10.)
                    .child(icon("bell", 24., rgb(p.muted)))
                    .child(caption(if self.notification_grades {
                        "No grade updates yet"
                    } else {
                        "You're all caught up"
                    })),
            );
        }
        let now_secs = api::now_unix_secs();
        let now = api::format_iso_short(&api::utc_iso(now_secs));
        let yesterday = api::format_iso_short(&api::utc_iso(now_secs - 86_400));
        let tomorrow = api::format_iso_short(&api::utc_iso(now_secs + 86_400));
        let mut section = "";
        if fold && due_total == 0 {
            rows = rows.child(self.submitted_fold(done_total));
        }
        for (ix, n) in items.iter().take(self.notification_limit).enumerate() {
            if fold && due_total > 0 && ix == due_total {
                rows = rows.child(self.submitted_fold(done_total));
            }
            let unread = self.unread_notice(n);
            let color = match n.glyph {
                "grade" => p.green,
                "news" => p.purple,
                _ => p.blue,
            };
            let reminder = n.reminder.clone();
            let (time_label, time_full, time_color) = if let Some(r) = &reminder {
                let due =
                    api::format_iso_short(&api::utc_iso(n.time + self.state.reminder_window()));
                let clock = due.get(11..16).unwrap_or_default();
                let label = if is_mobile && due.get(..10) == now.get(..10) {
                    format!("Today {clock}")
                } else if is_mobile && due.get(..10) == tomorrow.get(..10) {
                    format!("Tomorrow {clock}")
                } else {
                    r.when.clone()
                };
                (
                    label,
                    format!("{} ({})", n.kind, r.when),
                    if n.done { secondary } else { rgb(p.accent) },
                )
            } else if n.time > 0 {
                let iso = api::utc_iso(n.time);
                let full = api::format_iso_short(&iso);
                let date = if [now.get(..10), yesterday.get(..10)].contains(&full.get(..10)) {
                    full.get(11..16).unwrap_or(&full).to_owned()
                } else if now_secs - n.time < 300 * 86_400 {
                    crate::views::feeds::format_compact_due(&iso)
                        .split(',')
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    full.get(..10).unwrap_or(&full).to_owned()
                };
                (date, full, secondary)
            } else {
                (String::new(), String::new(), secondary)
            };
            let group = if reminder.is_some() {
                "Due soon"
            } else if n.time > 0 && time_full.get(..10) == now.get(..10) {
                "Today"
            } else if n.time > 0 && time_full.get(..10) == yesterday.get(..10) {
                "Yesterday"
            } else if n.time > now_secs - 7 * 86_400 {
                "Last 7 days"
            } else {
                "Earlier"
            };
            if group != section && !(fold && n.done) {
                section = group;
                rows = rows.child(
                    text(group)
                        .px(10.)
                        .pt(if is_mobile { 18. } else { 12. })
                        .pb(if is_mobile { 6. } else { 4. })
                        .font(font_ui(if is_mobile { 13. } else { 11. }, 600.))
                        .color(secondary),
                );
            }

            let cid = n.cid;
            let news = n.news;
            let topic = n.topic;
            let target = n.target.clone();
            let key = n.key.clone();
            let title = n.title.split_whitespace().collect::<Vec<_>>().join(" ");
            let preview = if n.glyph == "discussion" {
                post_preview(&title)
            } else {
                &title
            };

            let mut headline = row().w_full().items_start().gap(10.).child(
                text(preview.to_owned())
                    .grow(1.)
                    .min_w(0.)
                    .max_lines(2)
                    .help_when_truncated(preview.to_owned())
                    .font(font_ui(
                        if is_mobile { 15. } else { 13. },
                        if unread { 600. } else { 400. },
                    ))
                    .color(if unread {
                        rgb(p.foreground)
                    } else {
                        tint(p.foreground, 0xd8)
                    }),
            );
            // On a phone finished work sits under "Submitted", so it needn't say so again.
            if let Some(score) = n.score.as_ref().filter(|_| !(fold && n.done)) {
                headline = headline.child(pill(score.clone(), color).shrink_by(0.));
            }
            if unread {
                headline = headline.child(
                    el().size(7., 7.)
                        .mt(6.)
                        .radius(3.5)
                        .shrink_by(0.)
                        .fill(rgb(p.accent)),
                );
            }

            let mut subline = row().w_full().items_center().gap(12.).child(
                text(n.course.to_owned())
                    .font(font_ui(if is_mobile { 13. } else { 11.5 }, 400.))
                    .color(secondary)
                    .grow(1.)
                    .min_w(0.)
                    .truncate(),
            );
            if !time_label.is_empty() {
                subline = subline.child(
                    text(time_label)
                        .font(font_ui(if is_mobile { 13. } else { 11.5 }, 400.))
                        .color(time_color)
                        .shrink_by(0.)
                        .help(time_full),
                );
            }

            let hint = format!(
                "{}\n{}\n{} {}",
                reminder
                    .as_ref()
                    .map_or_else(|| n.kind.to_owned(), |r| format!("{} ({})", n.kind, r.when)),
                n.course,
                title,
                n.score.as_deref().unwrap_or_default()
            );

            let lead = if is_mobile { [48., 44.] } else { [30., 30.] };
            let picture = is_mobile.then(|| self.course_cover(cid)).flatten();
            let glyph_color = if picture.is_some() {
                Color::WHITE
            } else {
                rgb(color)
            };
            let menu_key = n.key.clone();
            let menu_title = title.clone();
            let item_row = row()
                .key(format!("notifications/{}", n.key))
                .on_secondary_press_local(move |s: &mut RustZone, point, tx| {
                    let target = match news {
                        Some(id) => crate::context_menu::Target::News(cid, id),
                        None => crate::context_menu::Target::Notice {
                            key: menu_key.clone(),
                            course: cid,
                            title: menu_title.clone(),
                            unread,
                        },
                    };
                    s.open_context_menu(target, point, tx);
                })
                .has_popup(rune::HasPopup::Menu)
                .role("button")
                .label(&hint)
                .w_full()
                .items_start()
                .gap(if is_mobile { 14. } else { 12. })
                .px(10.)
                .py(if is_mobile { 12. } else { 9. })
                .radius(r_md())
                .continuous_corners()
                .cursor(Cursor::Pointer)
                .hover_fill(tint(p.foreground, 0x0e))
                .child(
                    el().size(lead[0], lead[1])
                        .mt(if is_mobile { 0. } else { 2. })
                        .radius(r_md())
                        .clip_rounded(r_md())
                        .shrink_by(0.)
                        .center()
                        .fill(tint(color, 0x18))
                        .help(n.kind)
                        .children(picture)
                        .child(icon(
                            n.glyph,
                            if is_mobile { 20. } else { 15. },
                            glyph_color,
                        )),
                )
                .child(
                    col()
                        .min_w(0.)
                        .grow(1.)
                        .gap(4.)
                        .child(headline)
                        .child(subline),
                )
                .on_press_tx(move |s: &mut RustZone, tx: &mut rune::Tx| {
                    s.notification_limit = 0;
                    if let Some(id) = news {
                        s.new_announcements.remove(&id);
                        s.state.seen_announcements.insert(id);
                    } else {
                        s.state.read_notifications.insert(key.clone());
                    }
                    #[cfg(not(test))]
                    s.state.save();
                    if let Some(r) = &reminder {
                        match r.kind {
                            DeadlineKind::Assignment => s.open_assignment(cid, r.id, None),
                            DeadlineKind::Quiz => s.open_quiz(cid, r.id),
                            DeadlineKind::Event if !r.url.is_empty() => s.open_url(&r.url),
                            DeadlineKind::Event => s.set_view(crate::View::Deadlines),
                        }
                    } else if let Some(tid) = topic {
                        if let Some(course) = s.courses.iter().find(|c| c.id == cid).cloned() {
                            s.open_course_at(course, CourseTab::Content);
                            s.focus_content_topic(tid);
                        }
                    } else if let Some((tab, anchor)) = &target {
                        if let Some(course) = s.courses.iter().find(|c| c.id == cid).cloned() {
                            s.open_course_at(course, *tab);
                            tx.scroll_into_view(anchor.clone());
                        }
                    } else if let Some(id) = news {
                        s.open_announcement(cid, id);
                    }
                });
            rows = rows.child(crate::motion::interactive_row(item_row));
        }

        if fold && due_total > 0 && items.len() == due_total {
            rows = rows.child(self.submitted_fold(done_total));
        }
        if items.len() > self.notification_limit {
            let remaining = items.len() - self.notification_limit;
            let hint = format!("Show {} older notifications", remaining.min(12));
            rows = rows.child(
                row().w_full().justify_center().pt(10.).pb(4.).child(
                    crate::motion::interactive_row(
                        row()
                            .key("notifications/more")
                            .role("button")
                            .label(&hint)
                            .help(&hint)
                            .cursor(Cursor::Pointer)
                            .items_center()
                            .gap(6.)
                            .h(if is_mobile { 44. } else { 30. })
                            .px(if is_mobile { 20. } else { 12. })
                            .radius(r_sm())
                            .fill(tint(p.foreground, 0x0c))
                            .hover_fill(tint(p.foreground, 0x16))
                            .child(
                                text(if is_mobile {
                                    "Show older".to_owned()
                                } else {
                                    format!("Load {remaining} older")
                                })
                                .font(font_ui(if is_mobile { 14. } else { 12. }, 500.))
                                .color(rgb(p.foreground)),
                            )
                            .on_press(|s: &mut RustZone| s.notification_limit += 12),
                    ),
                ),
            );
        }

        let max_card_h = (height - top - 24.).clamp(220., 600.);
        let max_list_h = (max_card_h - 96.).clamp(80., 504.);

        let scroll_list = col()
            .key(if self.notification_grades {
                "notifications/grade-list"
            } else {
                "notifications/list"
            })
            .w_full()
            .min_h(0.)
            .scroll(scroll_spec())
            .scroll_edge_fade(16.0)
            .scroll_margin(20.0)
            .child(rows);
        let scroll_list = if is_mobile {
            scroll_list.grow(1.)
        } else {
            scroll_list.max_h(max_list_h)
        };

        let filter_tab =
            |key: &'static str, label: &str, count: usize, active: bool, to_grades: bool| {
                crate::motion::interactive_row(
                    row()
                        .key(key)
                        .role("tab")
                        .items_center()
                        .gap(7.)
                        .justify_center()
                        .px(if is_mobile { 18. } else { 10. })
                        .h(if is_mobile { 40. } else { 28. })
                        .radius(if is_mobile { 20. } else { r_sm() })
                        .continuous_corners()
                        .cursor(Cursor::Pointer)
                        .fill(if active {
                            tint(p.foreground, 0x16)
                        } else {
                            Color::TRANSPARENT
                        })
                        .hover_fill(if active {
                            tint(p.foreground, 0x1c)
                        } else {
                            tint(p.foreground, 0x10)
                        })
                        .on_press(move |s: &mut RustZone| {
                            s.notification_grades = to_grades;
                            s.notification_limit = 30;
                            if to_grades && !s.offline {
                                s.fetch_all_grades();
                            }
                        })
                        .child(
                            text(label)
                                .font(font_ui(
                                    if is_mobile { 14. } else { 12. },
                                    if active { 600. } else { 500. },
                                ))
                                .color(if active { rgb(p.foreground) } else { secondary }),
                        )
                        .children((!is_mobile).then(|| {
                            text(count.to_string())
                                .font(font_ui(11., 400.))
                                .color(secondary)
                        })),
                )
            };

        let mut header_left = row().items_center().gap(10.).grow(1.).min_w(0.).child(
            text("Notifications")
                .font(font_ui(
                    if is_mobile { 24. } else { 15. },
                    if is_mobile { 750. } else { 650. },
                ))
                .color(rgb(p.foreground)),
        );
        let new_count = (unread_total > 0).then(|| {
            text(format!("{unread_total} new"))
                .font(font_ui(if is_mobile { 13.5 } else { 11.5 }, 500.))
                .color(rgb(p.accent))
        });
        // Beside the title there's no room for it on a phone.
        let (title_count, tabs_count) = if is_mobile {
            (None, new_count)
        } else {
            (new_count, None)
        };
        header_left = header_left.children(title_count);

        let button = if is_mobile { 44. } else { 30. };
        let header = col()
            .w_full()
            .shrink_by(0.)
            .child(
                row()
                    .w_full()
                    .pl(16.)
                    .pr(10.)
                    .pt(10.)
                    .pb(6.)
                    .gap(6.)
                    .items_center()
                    .child(header_left)
                    .children((!is_mobile || unread_total > 0).then(|| {
                        icon_button("notifications/read", "check", "Mark all as read")
                            .size(button, button)
                            .on_press(|s: &mut RustZone| {
                                if s.notification_grades {
                                    let keys = s
                                        .notices()
                                        .iter()
                                        .filter(|n| {
                                            matches!(n.target, Some((CourseTab::Grades, _)))
                                        })
                                        .map(|n| n.key.clone())
                                        .collect::<Vec<_>>();
                                    s.state.read_notifications.extend(keys);
                                    s.state.save();
                                    return;
                                }
                                s.state.notifications_seen = api::now_unix_secs();
                                s.state.read_notifications.clear();
                                for n in s.news_cache.values().flatten().filter(|n| !n.is_hidden) {
                                    s.state.seen_announcements.insert(n.id);
                                    s.new_announcements.remove(&n.id);
                                }
                                s.state.save();
                            })
                    }))
                    .child(
                        icon_button("notifications/close", "close", "Close")
                            .size(button, button)
                            .on_press(|s: &mut RustZone| s.notification_limit = 0),
                    ),
            )
            .child(
                row()
                    .w_full()
                    .pl(if is_mobile { 16. } else { 12. })
                    .pr(if is_mobile { 20. } else { 12. })
                    .pb(8.)
                    .gap(4.)
                    .items_center()
                    .child(filter_tab(
                        "notifications/all",
                        "All",
                        notices.len(),
                        !self.notification_grades,
                        false,
                    ))
                    .child(filter_tab(
                        "notifications/grades",
                        "Grades",
                        grade_total,
                        self.notification_grades,
                        true,
                    ))
                    .child(el().grow(1.))
                    .children(tabs_count),
            )
            .children((!is_mobile).then(crate::ui::h_divider));

        if is_mobile {
            return col()
                .key("notifications/card")
                .absolute(0., 0.)
                .w_full()
                .h_full()
                .pt(safe_top)
                .fill(rgb(p.background))
                .transition(crate::motion::menu_transition([0.5, 1.], true))
                .transition_motion(
                    crate::motion::menu_enter(true),
                    crate::motion::menu_exit(true),
                )
                .modal(true, |s: &mut RustZone| s.notification_limit = 0)
                .child(header)
                .child(scroll_list);
        }

        let card_w = (width - right - 10.).clamp(280., 424.);

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("notifications/card")
            .w(card_w)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1., rim_top, rim_bot)
            .box_shadow(crate::ui::modal_shadow())
            .transition(crate::motion::modal_transition())
            .transition_motion(crate::motion::snappy(), crate::motion::snappy())
            .child(header)
            .child(scroll_list);

        el().key("notifications/backdrop")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(
                card.pin(None, Some(top), Some(right), None)
                    .modal(true, |s: &mut RustZone| s.notification_limit = 0),
            )
    }

    /// Shows or hides the deadlines whose work is already in.
    fn submitted_fold(&self, count: usize) -> El {
        let p = palette();
        let open = self.notification_done;
        let secondary = tint(p.foreground, 0x99);
        crate::motion::interactive_row(
            row()
                .key("notifications/submitted")
                .role("button")
                .w_full()
                .h(48.)
                .px(10.)
                .gap(8.)
                .items_center()
                .radius(r_md())
                .continuous_corners()
                .cursor(Cursor::Pointer)
                .hover_fill(tint(p.foreground, 0x0e))
                .on_press(|s: &mut RustZone| s.notification_done = !s.notification_done)
                .child(
                    text(format!("Submitted ({count})"))
                        .font(font_ui(13., 600.))
                        .color(secondary)
                        .grow(1.),
                )
                .child(dropdown_arrow(open)),
        )
    }

    /// A module's picture, darkened so that an icon can go over it.
    fn course_cover(&self, course: u64) -> Option<El> {
        let image = self.cached_image(self.images.get(&course)?)?;
        image.size()?;
        let layer = || el().absolute(0., 0.).w_full().h_full();
        Some(
            layer()
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
                .child(layer().fill(Color::BLACK.alpha(0.5))),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_previews_skip_boilerplate() {
        assert_eq!(post_preview("Subject: Practice Test 1"), "Practice Test 1");
        assert_eq!(
            post_preview("Dear all, I have a request"),
            "I have a request"
        );
        assert_eq!(post_preview("Subject: Hi everyone, hello"), "hello");
        assert_eq!(post_preview("Dear all,"), "Dear all,");
        assert_eq!(
            post_preview("All labs, both groups"),
            "All labs, both groups"
        );
    }

    #[test]
    fn reminder_window_and_read_state() {
        let mut rt = crate::assignment_submission_tests::runtime();
        let s = &mut rt.state;
        s.courses.truncate(1);
        s.courses[0].id = 101;
        s.activity_cache.clear();
        s.grades_cache.clear();
        s.news_cache.clear();
        s.content_cache.clear();
        let due = api::now_unix_secs() + 3600;
        let mut d = s.deadlines_cache[&101][0].clone();
        d.due_date = Some(api::utc_iso(due));
        d.submitted = Some(true);
        let mut quiz = d.clone();
        quiz.kind = DeadlineKind::Quiz;
        quiz.submitted = None;
        let mut event = quiz.clone();
        event.kind = DeadlineKind::Event;
        s.deadlines_cache.insert(101, vec![d, quiz, event]);
        s.bump_data_rev();
        let early = s.build_notices(due - s.state.reminder_window() - 1);
        assert!(early.items.is_empty());
        assert_eq!(early.expires, due - s.state.reminder_window());
        let active = s.build_notices(due - s.state.reminder_window());
        assert_eq!(active.items.len(), 3);
        assert_eq!(active.expires, due);
        assert_eq!(active.items[0].score.as_deref(), Some("Submitted"));
        assert!(s.build_notices(due).items.is_empty());
        assert!(s.has_notifications());
        s.state.notifications_seen = api::now_unix_secs();
        assert!(!s.has_notifications());
    }

    #[test]
    fn clicking_assignment_reminder_marks_it_read_across_refresh() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 740.), 1.);
        let due = api::now_unix_secs() + 3600;
        rt.update(|s, tx| {
            s.home();
            s.client = None;
            s.courses.truncate(1);
            s.courses[0].id = 101;
            s.activity_cache.clear();
            s.grades_cache.clear();
            s.news_cache.clear();
            s.content_cache.clear();
            s.deadlines_cache.get_mut(&101).unwrap()[0].due_date = Some(api::utc_iso(due));
            s.bump_data_rev();
            s.notification_limit = 8;
            tx.instant();
        });
        rt.frame(0.1);
        assert!(rt.state.has_notifications());
        rt.click(&format!("notifications/deadline/101/ASSIGNMENT/42/{due}"));
        rt.frame(0.2);
        let assignment = rt.state.assignment.as_ref().unwrap();
        assert_eq!((assignment.course_id, assignment.folder_id), (101, 42));
        rt.state.bump_data_rev();
        assert!(!rt.state.has_notifications());
    }

    #[test]
    fn content_added_notifications_route_and_mark_read() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280., 740.), 1.);
        let added = "2026-12-17T07:15:28Z";
        let stamp = api::parse_iso_unix(added).unwrap();
        let toc: api::Toc = serde_json::from_value(serde_json::json!({
            "Modules": [
                {
                    "ModuleId": 10,
                    "Title": "Week 4",
                    "Modules": [
                        {
                            "ModuleId": 11,
                            "Title": "Lecture Materials",
                            "Topics": [
                                {
                                    "TopicId": 7099200,
                                    "Title": "The Bridge Problem",
                                    "TypeIdentifier": "File",
                                    "Url": "/content/enforced/101/bridge.pdf",
                                    "LastModifiedDate": added
                                },
                                {
                                    "TopicId": 7099201,
                                    "Title": "Hidden Draft",
                                    "TypeIdentifier": "File",
                                    "Url": "/content/enforced/101/draft.pdf",
                                    "IsHidden": true,
                                    "LastModifiedDate": added
                                },
                                {
                                    "TopicId": 7099202,
                                    "Title": "Undated Item",
                                    "TypeIdentifier": "File",
                                    "Url": "/content/enforced/101/undated.pdf"
                                }
                            ]
                        }
                    ]
                },
                {
                    "ModuleId": 12,
                    "Title": "Hidden Module",
                    "IsHidden": true,
                    "Topics": [
                        {
                            "TopicId": 7099203,
                            "Title": "Secret File",
                            "TypeIdentifier": "File",
                            "Url": "/content/enforced/101/secret.pdf",
                            "LastModifiedDate": added
                        }
                    ]
                }
            ]
        }))
        .unwrap();

        rt.update(|s, tx| {
            s.home();
            s.client = None;
            s.courses.truncate(1);
            s.courses[0].id = 101;
            s.activity_cache.clear();
            s.grades_cache.clear();
            s.news_cache.clear();
            s.deadlines_cache.clear();
            s.content_cache
                .insert(101, std::sync::Arc::new(toc.with_course(101)));
            s.bump_data_rev();
            s.notification_limit = 8;
            tx.instant();
        });
        rt.frame(0.1);

        let notices = rt.state.build_notices(api::now_unix_secs());
        assert_eq!(notices.items.len(), 1);
        assert_eq!(notices.items[0].title, "The Bridge Problem");
        assert_eq!(notices.items[0].time, stamp);
        assert!(rt.state.has_notifications());

        rt.click(&format!("notifications/content/101/7099200/{stamp}"));
        rt.frame(0.2);

        assert_eq!(rt.state.notification_limit, 0);
        assert_eq!(rt.state.course_tab, CourseTab::Content);
        assert_eq!(rt.state.module, Some(11));
        assert_eq!(
            rt.state.selected_content_topic().map(|t| t.topic_id),
            Some(7099200)
        );
        rt.state.bump_data_rev();
        assert!(!rt.state.has_notifications());
    }

    #[test]
    fn submitted_work_is_never_new_and_folds_away_on_a_phone() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((390., 760.), 1.);
        let due = api::now_unix_secs() + 3600;
        rt.update(|s, tx| {
            s.home();
            s.client = None;
            s.courses.truncate(1);
            s.courses[0].id = 101;
            s.activity_cache.clear();
            s.grades_cache.clear();
            s.news_cache.clear();
            s.content_cache.clear();
            let mut d = s.deadlines_cache[&101][0].clone();
            d.due_date = Some(api::utc_iso(due));
            d.submitted = Some(true);
            s.deadlines_cache.insert(101, vec![d]);
            s.bump_data_rev();
            s.notification_limit = 8;
            tx.instant();
        });
        rt.frame(0.1);
        assert!(!rt.state.has_notifications());
        let key = format!("notifications/deadline/101/ASSIGNMENT/42/{due}");
        assert!(rt.find(&key).is_none());
        rt.click("notifications/submitted");
        rt.frame(0.2);
        assert!(rt.find(&key).is_some());
        rt.click("notifications/close");
        rt.frame(0.3);
        assert_eq!(rt.state.notification_limit, 0);
    }
}

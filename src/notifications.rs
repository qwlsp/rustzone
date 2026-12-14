//! Local updates from the same data as Activity, News, Grades and Deadlines.
use crate::{
    CourseTab, RustZone,
    api::{self, DeadlineKind, GradeValue},
    theme::palette,
    ui::*,
};
use rune::{Cursor, El, col, el, row, text};
use std::hash::{DefaultHasher, Hash, Hasher};

const REMINDER_LEAD: i64 = 48 * 3600;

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
    target: Option<(CourseTab, String)>,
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
        let feedback = g.comments.as_ref().is_some_and(|c| {
            !c.text.trim().is_empty() || !api::strip_html_plain(&c.html).trim().is_empty()
        });
        (feedback || g.display_score() != "—").then(|| self.grade_time(cid, g))
    }
    fn grade_time(&self, cid: u64, g: &GradeValue) -> i64 {
        [g.last_modified.as_deref(), g.released_date.as_deref()]
            .into_iter()
            .flatten()
            .filter_map(api::parse_iso_unix)
            .max()
            .or_else(|| {
                self.state
                    .grade_updates
                    .get(&format!("{cid}/{}", g.grade_object_identifier))
                    .copied()
            })
            .unwrap_or_default()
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
        let mut expires = i64::MAX;
        let mut out = Vec::new();
        for course in &self.courses {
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
                let time = due - REMINDER_LEAD;
                if time > now {
                    expires = expires.min(time);
                    continue;
                }
                expires = expires.min(due);
                let (kind, glyph, prefix) = match d.kind {
                    DeadlineKind::Assignment => ("Assignment", "file_text", "Due"),
                    DeadlineKind::Quiz => ("Quiz", "clipboard-check", "Due"),
                    DeadlineKind::Event => ("Event", "calendar", "Starts"),
                };
                let when = format!("{prefix} {}", crate::views::feeds::format_compact_due(iso));
                out.push(Notice {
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
                    reminder: None,
                    key: format!("grade/{key}/{time}"),
                    course: course.to_owned(),
                    cid,
                    title: g.grade_object_name.clone(),
                    score: Some(g.display_score().replace(" %", "%")).filter(|s| s != "—"),
                    kind: if time == 0 { "Grade" } else { "Grade updated" },
                    glyph: "award",
                    target: Some((CourseTab::Grades, format!("cgrade/{cid}/{ix}"))),
                    time,
                    news: None,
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
        if let Some(id) = n.news {
            !self.state.seen_announcements.contains(&id)
        } else {
            n.time > self.state.notifications_seen
                && !self.state.read_notifications.contains(&n.key)
        }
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
        let mut expires = i64::MAX;
        let mut value = false;
        'scan: for course in &self.courses {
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
                let time = due - REMINDER_LEAD;
                if time > now {
                    expires = expires.min(time);
                    continue;
                }
                expires = expires.min(due);
                if time > since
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
                    && !self.state.read_notifications.contains(&format!(
                        "grade/{cid}/{}/{time}",
                        g.grade_object_identifier
                    ))
                {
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
    pub(crate) fn notification_panel(&self, width: f32, height: f32, top: f32, right: f32) -> El {
        let p = palette();
        let notices = self.notices();
        let mut items: Vec<_> = notices.iter().collect();
        if self.notification_grades {
            items.retain(|n| matches!(n.target, Some((CourseTab::Grades, _))));
        }
        let mut list = col()
            .key(if self.notification_grades {
                "notifications/grade-list"
            } else {
                "notifications/list"
            })
            .w_full()
            .min_h(0.)
            .max_h((height - top - 80.).clamp(50., 540.))
            .scroll(scroll_spec());
        if items.is_empty() {
            list = list.child(
                col()
                    .w_full()
                    .py(36.)
                    .center()
                    .gap(12.)
                    .child(icon("bell", 28., rgb(p.muted)))
                    .child(caption("No updates yet")),
            );
        }
        let now = api::format_iso_short(&api::utc_iso(api::now_unix_secs()));
        for n in items.iter().take(self.notification_limit) {
            let unread = self.unread_notice(n);
            let color = match n.glyph {
                "award" => p.green,
                "news" => p.purple,
                _ => p.blue,
            };
            let mut metadata = row()
                .w_full()
                .items_center()
                .gap(5.)
                .child(icon("book", 12., rgb(p.muted)))
                .child(
                    text(n.course.to_owned())
                        .font(font_ui(11.5, 450.))
                        .color(rgb(p.muted))
                        .grow(1.)
                        .min_w(0.)
                        .truncate(),
                );
            let reminder = n.reminder.clone();
            if let Some(r) = &reminder {
                metadata = metadata.child(icon("clock", 11., rgb(p.muted))).child(
                    text(r.when.clone())
                        .font(font_ui(11.5, 550.))
                        .color(rgb(p.accent)),
                );
            } else if n.time > 0 {
                let iso = api::utc_iso(n.time);
                let full = api::format_iso_short(&iso);
                let date = if now.get(..10) == full.get(..10) {
                    full.get(11..16).unwrap_or(&full).to_owned()
                } else if now.get(..4) == full.get(..4) {
                    crate::views::feeds::format_compact_due(&iso)
                        .split(',')
                        .next()
                        .unwrap_or_default()
                        .to_owned()
                } else {
                    full.get(..10).unwrap_or(&full).to_owned()
                };
                metadata = metadata.child(icon("clock", 11., rgb(p.muted))).child(
                    text(date)
                        .font(font_ui(11., 450.))
                        .color(rgb(p.muted))
                        .help(full),
                );
            }
            let cid = n.cid;
            let news = n.news;
            let target = n.target.clone();
            let key = n.key.clone();
            let title = n.title.split_whitespace().collect::<Vec<_>>().join(" ");
            let preview = if n.glyph == "discussion" {
                title
                    .split_once(',')
                    .filter(|(intro, body)| {
                        intro.eq_ignore_ascii_case("dear students") && !body.trim().is_empty()
                    })
                    .map_or(title.as_str(), |(_, body)| body.trim())
            } else {
                &title
            };
            let mut headline = row().w_full().items_center().gap(8.).child(
                text(preview.to_owned())
                    .grow(1.)
                    .min_w(0.)
                    .truncate()
                    .font(font_ui(14., if unread { 650. } else { 500. }))
                    .color(rgb(p.foreground)),
            );
            if let Some(score) = &n.score {
                headline = headline.child(pill(score.clone(), color).shrink_by(0.));
            }
            let hint = format!(
                "{}\n{}\n{} {}",
                reminder
                    .as_ref()
                    .map_or_else(|| n.kind.to_owned(), |r| format!("{} · {}", n.kind, r.when)),
                n.course,
                title,
                n.score.as_deref().unwrap_or_default()
            );
            list = list.child(
                row()
                    .key(format!("notifications/{}", n.key))
                    .role("button")
                    .label(&hint)
                    .w_full()
                    .items_center()
                    .gap(11.)
                    .px(14.)
                    .py(11.)
                    .cursor(Cursor::Pointer)
                    .fill(tint(p.accent, if unread { 0x09 } else { 0 }))
                    .hover_fill(rgb(p.raised))
                    .border_sides([1., 0., 0., if unread { 3. } else { 0. }], divider_subtle())
                    .child(
                        el().size(34., 34.)
                            .radius(11.)
                            .center()
                            .fill(tint(color, 0x1c))
                            .help(n.kind)
                            .child(icon(n.glyph, 18., rgb(color))),
                    )
                    .child(
                        col()
                            .min_w(0.)
                            .grow(1.)
                            .gap(4.)
                            .child(headline)
                            .child(metadata),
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
                        } else if let Some((tab, anchor)) = &target {
                            if let Some(course) = s.courses.iter().find(|c| c.id == cid).cloned() {
                                s.open_course_at(course, *tab);
                                tx.scroll_into_view(anchor.clone());
                            }
                        } else if let Some(id) = news {
                            let html = s
                                .news_cache
                                .get(&cid)
                                .and_then(|list| list.iter().find(|n| n.id == id))
                                .map(|n| {
                                    if n.body.html.is_empty() {
                                        n.body
                                            .text
                                            .replace('&', "&amp;")
                                            .replace('<', "&lt;")
                                            .replace('\n', "<br>")
                                    } else {
                                        n.body.html.clone()
                                    }
                                })
                                .unwrap_or_default();
                            s.read_announcement(
                                title.clone(),
                                html,
                                format!("/d2l/home/{cid}"),
                            );
                        }
                    }),
            );
        }
        if items.len() > self.notification_limit {
            let remaining = items.len() - self.notification_limit;
            let hint = format!("Show {} older notifications", remaining.min(8));
            list = list.child(
                row()
                    .w_full()
                    .justify_center()
                    .py(8.)
                    .child(crate::motion::interactive(
                        row()
                            .key("notifications/more")
                            .role("button")
                            .label(&hint)
                            .help(&hint)
                            .cursor(Cursor::Pointer)
                            .items_center()
                            .gap(6.)
                            .h(34.)
                            .px(15.)
                            .radius(17.)
                            .fill(tint(p.accent, 0x12))
                            .border(1., tint(p.accent, 0x34))
                            .hover_fill(tint(p.accent, 0x24))
                            .press_fill(tint(p.accent, 0x38))
                            .child(
                                icon("chevron", 15., rgb(p.accent))
                                    .icon_rotation(std::f32::consts::FRAC_PI_2),
                            )
                            .child(
                                text(format!("{remaining} more"))
                                    .font(font_ui(12., 600.))
                                    .color(rgb(p.accent)),
                            )
                            .on_press(|s: &mut RustZone| s.notification_limit += 8),
                    )),
            );
        }
        let card = col()
            .key("notifications/card")
            .w((width - right - 10.).clamp(1., 426.))
            .radius(r_lg())
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border(1., divider_color())
            .shadow(8., 28., tint(0, 0x48))
            .child(
                row()
                    .w_full()
                    .px(14.)
                    .py(8.)
                    .gap(10.)
                    .items_center()
                    .child(icon("bell", 18., rgb(p.accent)))
                    .child(
                        text(if self.notification_grades {
                            "Grades"
                        } else {
                            "Notifications"
                        })
                        .font(font_ui(16., 650.))
                        .color(rgb(p.foreground))
                        .grow(1.),
                    )
                    .child(
                        icon_button(
                            "notifications/grades",
                            if self.notification_grades {
                                "bell"
                            } else {
                                "award"
                            },
                            if self.notification_grades {
                                "All notifications"
                            } else {
                                "Grades and feedback"
                            },
                        )
                        .on_press(|s: &mut RustZone| {
                            s.notification_grades = !s.notification_grades;
                            s.notification_limit = 8;
                            if s.notification_grades && !s.offline {
                                s.fetch_all_grades();
                            }
                        }),
                    )
                    .child(
                        icon_button("notifications/read", "check", "Mark all as read").on_press(
                            |s: &mut RustZone| {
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
                            },
                        ),
                    )
                    .child(
                        icon_button("notifications/close", "close", "Close")
                            .on_press(|s: &mut RustZone| s.notification_limit = 0),
                    ),
            )
            .child(list);
        el().key("notifications/backdrop")
            .absolute(0., 0.)
            .w_full()
            .h_full()
            .child(
                card.pin(None, Some(top), Some(right), None)
                    .modal(true, |s: &mut RustZone| s.notification_limit = 0),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminder_window_and_read_state() {
        let mut rt = crate::assignment_submission_tests::runtime();
        let s = &mut rt.state;
        s.courses.truncate(1);
        s.courses[0].id = 101;
        s.activity_cache.clear();
        s.grades_cache.clear();
        s.news_cache.clear();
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
        let early = s.build_notices(due - REMINDER_LEAD - 1);
        assert!(early.items.is_empty());
        assert_eq!(early.expires, due - REMINDER_LEAD);
        let active = s.build_notices(due - REMINDER_LEAD);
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
}

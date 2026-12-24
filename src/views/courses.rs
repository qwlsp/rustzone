//! Clean, calm responsive student dashboard:
//! - Courses (with grade average badge, progress, and quick tab icons)
//! - Course content panel (New / Recent / Pinned tabs with 1-click yank)
//! - Calendar + Upcoming Deadlines & Recent Marks
//! - Latest News
use crate::{
    CalendarFor, CourseTab, DashboardItem, DeadlineTab, RustZone, View,
    api::{
        Course, Deadline, DeadlineKind, DeadlineUrgency, Module, Topic, format_iso_short,
        now_unix_secs, today_local_ymd,
    },
    cache::CourseViewMode,
    motion,
    theme::palette,
    ui::{
        button, button_accent, caption, card_shadow, contrast_text, divider_subtle, font_mono,
        font_ui, h_divider, icon, icon_button, pill, r_lg, r_md, r_pill, r_sm, rgb, scroll_spec,
        tint,
    },
    views::{display_file_title, feeds::format_compact_due, kind_icon_and_color},
};
use rune::{Color, Cursor, El, SurfaceFit, col, el, row, spacer, text};
use std::sync::Arc;

/// Rows shown at first, and how many more each "Show more" adds.
const FIRST_ROWS: usize = 7;
const MORE_ROWS: usize = 14;
/// How far back an unopened file still counts as new.
const NEW_DAYS: i64 = 14;
/// How long an announcement stays on the dashboard once read.
const NEWS_DAYS: i64 = 30;

/// The colour that stands for a course wherever it has no picture.
fn course_color(id: u64) -> u32 {
    let p = palette();
    match id % 5 {
        0 => p.accent,
        1 => p.blue,
        2 => p.purple,
        3 => p.green,
        _ => p.yellow,
    }
}

/// Days since 1970 of the local date `ts` falls on.
pub(super) fn local_day(ts: i64) -> Option<i64> {
    let local = format_iso_short(&crate::api::utc_iso(ts));
    crate::api::parse_iso_unix(local.get(..10)?).map(|t| t.div_euclid(86_400))
}

/// Heading for content published on `day`, both in days since 1970.
pub(super) fn day_group(day: Option<i64>, today: i64) -> String {
    let Some(day) = day else {
        return "No date".into();
    };
    // 1 January 1970 was a Thursday; weeks start on Monday.
    let week = |d: i64| (d + 3).div_euclid(7);
    match today - day {
        ..0 => "Upcoming".into(),
        0 => "Today".into(),
        1 => "Yesterday".into(),
        _ if week(day) == week(today) => "This week".into(),
        _ if week(day) + 1 == week(today) => "Last week".into(),
        _ => {
            let iso = |d: i64| crate::api::utc_iso(d * 86_400);
            let (then, now) = (iso(day), iso(today));
            let month = match &then[5..7] {
                "01" => "January",
                "02" => "February",
                "03" => "March",
                "04" => "April",
                "05" => "May",
                "06" => "June",
                "07" => "July",
                "08" => "August",
                "09" => "September",
                "10" => "October",
                "11" => "November",
                _ => "December",
            };
            if then[..4] == now[..4] {
                month.into()
            } else {
                format!("{month} {}", &then[..4])
            }
        }
    }
}

/// The course a row belongs to, quieter than the row's title.
pub(super) fn course_line(name: &str) -> El {
    text(name)
        .font(font_ui(11.5, 400.))
        .color(tint(palette().foreground, 0x88))
        .min_w(0.)
        .truncate()
}

pub(super) fn group_heading(label: &str) -> El {
    text(label)
        .font(font_ui(11.5, 600.))
        .color(tint(palette().foreground, 0x90))
}

/// A score as marked: the marks earned stand out from the marks available.
pub(super) fn grade_mark(key: &str, score: &str, color: u32) -> El {
    let p = palette();
    let short = score.split(" (").next().unwrap_or(score).trim();
    let (earned, total) = match short.split_once('/') {
        Some((earned, total)) => (earned.trim(), Some(total.trim())),
        None => (short, None),
    };
    let mut mark = row()
        .key(format!("{key}/score"))
        .shrink_by(0.)
        .items_end()
        .gap(1.)
        .label(short)
        .child(text(earned).font(font_ui(16., 700.)).color(rgb(color)));
    if let Some(total) = total {
        mark = mark.child(
            text(format!("/{total}"))
                .font(font_ui(11., 500.))
                // Lifts it onto the larger number's baseline.
                .pb(crate::ui::fs(2.))
                .color(tint(p.foreground, 0x88)),
        );
    }
    mark
}

/// Whether a linked page is a test going by its title, which is all a link has.
pub(super) fn names_a_test(title: &str) -> bool {
    title.split(|c: char| !c.is_alphanumeric()).any(|word| {
        ["test", "quiz", "exam"]
            .iter()
            .any(|t| word.eq_ignore_ascii_case(t))
    })
}

fn content_type(kind: &str) -> &str {
    match kind {
        "ASSIGNMENT" | "QUIZ" => "ASSESSMENTS",
        other => other,
    }
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || y % 400 == 0
}

fn days_in_month(y: i32, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap_year(y) {
                29
            } else {
                28
            }
        }
        _ => 30,
    }
}

/// Returns Monday=0 .. Sunday=6 for the 1st of `(year, month)`.
fn first_weekday_mon0(year: i32, month: u32) -> u32 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if month < 3 { year - 1 } else { year };
    let sun0 = (y + y / 4 - y / 100 + y / 400 + T[(month - 1) as usize] + 1).rem_euclid(7) as u32;
    (sun0 + 6) % 7
}

pub(super) fn add_months(year: i32, month: u32, offset: i32) -> (i32, u32) {
    let total = year * 12 + (month as i32 - 1) + offset;
    let y = total.div_euclid(12);
    let m = (total.rem_euclid(12) + 1) as u32;
    (y, m)
}

pub(super) fn month_name(m: u32) -> &'static str {
    match m {
        1 => "January",
        2 => "February",
        3 => "March",
        4 => "April",
        5 => "May",
        6 => "June",
        7 => "July",
        8 => "August",
        9 => "September",
        10 => "October",
        11 => "November",
        12 => "December",
        _ => "",
    }
}

fn collect_all_topics(modules: &[Module], out: &mut Vec<Topic>) {
    for m in modules {
        out.extend(m.topics.iter().cloned());
        collect_all_topics(&m.modules, out);
    }
}

/// The full error names files and command-line flags, which only help in a terminal.
fn signed_out_message(error: Option<&str>) -> &str {
    match error {
        None => "Sign in to load your courses",
        Some(e)
            if e.starts_with("Cannot read session file") || e == crate::ANDROID_SESSION_MISSING =>
        {
            "Sign in to load your courses"
        }
        Some(e) if e.contains("session expired") => "Your session expired",
        Some(e) if e.contains("denied access") => "LearningZone denied access",
        Some(e) => e,
    }
}

#[cfg(test)]
#[test]
fn signed_out_messages_are_short_but_keep_useful_errors() {
    for (error, shown) in [
        (None, "Sign in to load your courses"),
        (
            Some("Cannot read session file /home/a/cookie. Click the key icon"),
            "Sign in to load your courses",
        ),
        (
            Some("Your LearningZone session expired. Sign in in your browser"),
            "Your session expired",
        ),
        (Some("Network unreachable"), "Network unreachable"),
    ] {
        assert_eq!(signed_out_message(error), shown);
    }
}

impl RustZone {
    pub(super) fn course_avg_grade(&self, course_id: u64) -> Option<f64> {
        if let Some(result) = self
            .grades_cache
            .get(&course_id)
            .and_then(|grades| super::feeds::module_result(grades))
        {
            return Some(result);
        }
        let mut sum = 0.0f64;
        let mut cnt = 0usize;
        if let Some(dls) = self.deadlines_cache.get(&course_id) {
            for d in dls {
                if let Some(sc) = &d.score
                    && let Some((a, b)) = sc.split(" (").next().unwrap_or(sc).split_once('/')
                    && let (Ok(num), Ok(den)) = (a.trim().parse::<f64>(), b.trim().parse::<f64>())
                    && den > 0.0
                {
                    sum += (num / den) * 100.0;
                    cnt += 1;
                }
            }
        }
        (cnt > 0).then_some(sum / cnt as f64)
    }

    /// Brightspace says nobody has opened this file, and it wasn't opened here either.
    /// Only files report being read, so links never count.
    fn topic_unread(&self, topic: &Topic) -> bool {
        topic.unread == Some(true)
            && topic.file()
            && !topic.is_locked
            && !self.state.is_topic_completed(topic.topic_id)
    }

    fn count_new(&self, module: &Module, since: i64) -> usize {
        if module.is_hidden {
            return 0;
        }
        let here = module.topics.iter().filter(|t| {
            !t.is_hidden
                && self.topic_unread(t)
                && t.last_modified_date
                    .as_deref()
                    .and_then(crate::api::parse_iso_unix)
                    .is_some_and(|at| at >= since)
        });
        here.count()
            + module
                .modules
                .iter()
                .map(|m| self.count_new(m, since))
                .sum::<usize>()
    }

    /// The course's picture, or a book in the course's color until there is one.
    pub(super) fn course_thumb(&self, id: u64, width: f32, height: f32) -> El {
        let thumb = el().w(width).h(height).shrink_by(0.0).radius(r_md());
        let picture = self
            .images
            .get(&id)
            .and_then(|path| self.cached_image(path))
            .filter(|image| image.size().is_some());
        if let Some(image) = picture {
            return thumb
                .clip_rounded(r_md())
                .pixels_fit(image.pixels(), SurfaceFit::Fill);
        }
        let color = course_color(id);
        thumb
            .continuous_corners()
            .fill(tint(color, 0x20))
            .border(1.0, tint(color, 0x33))
            .center()
            .child(icon("book", (height * 0.375).max(16.0), rgb(color)))
    }

    fn course_card(&self, course: &Course, is_narrow: bool) -> El {
        let p = palette();
        let id = course.id;
        let pinned = self.state.is_course_pinned(id);
        let ((done, total), avg) = self
            .feed_index()
            .course_stats
            .get(&id)
            .copied()
            .unwrap_or_default();
        let unread_news = self.news_cache.get(&id).map_or(0, |ns| {
            ns.iter()
                .filter(|n| self.new_announcements.contains(&n.id))
                .count()
        });
        let course_open = course.clone();

        let (thumb_w, thumb_h) = if is_narrow {
            (60.0, 60.0)
        } else {
            (104.0, 64.0)
        };
        let thumb = self.course_thumb(id, thumb_w, thumb_h);

        let pin_btn = motion::interactive(
            el().key(format!("course/{id}/pin"))
                .role("button")
                .label(if pinned { "Unpin course" } else { "Pin course" })
                .help(if pinned { "Unpin course" } else { "Pin course" })
                .size(26.0, 26.0)
                .center()
                .radius(r_sm())
                .continuous_corners()
                .fill(if pinned {
                    tint(p.yellow, 0x26)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(tint(p.foreground, 0x18))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut RustZone| {
                    s.state.toggle_pin_course(id);
                    s.state.save();
                    s.rebuild_visible_courses();
                })
                .child(icon(
                    if pinned { "star_filled" } else { "star" },
                    13.5,
                    if pinned { rgb(p.yellow) } else { rgb(p.muted) },
                )),
        );

        let pct = if total > 0 {
            ((done as f32 / total as f32) * 100.0).round() as u32
        } else {
            0
        };
        let frac = if total > 0 {
            (done as f32 / total as f32).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let progress_bar = el()
            .w_full()
            .h(3.0)
            .radius(2.0)
            .fill(tint(p.foreground, 0x14))
            .child(
                el().h(3.0)
                    .w_frac(frac)
                    .radius(2.0)
                    .fill(rgb(p.accent))
                    .motion(motion::smooth()),
            );

        let quick_tab_btn = |key_suffix: &str, ic: &str, hint: &str, tab: CourseTab| {
            let c_tab = course.clone();
            motion::interactive(
                el().key(format!("course/{id}/tab/{key_suffix}"))
                    .size(26.0, 26.0)
                    .center()
                    .radius(r_sm())
                    .continuous_corners()
                    .hover_fill(tint(p.foreground, 0x16))
                    .cursor(Cursor::Pointer)
                    .help(hint)
                    .on_press(move |s: &mut RustZone| {
                        s.open_course_at(c_tab.clone(), tab);
                    })
                    .child(icon(ic, 13.5, rgb(p.muted))),
            )
        };

        let mut footer_left = row().items_center().gap(6.0);
        if total > 0 {
            footer_left = footer_left.child(caption(format!("{pct}%")));
        }
        if let Some(a) = avg {
            let c = if a >= 70.0 {
                p.green
            } else if a >= 60.0 {
                p.blue
            } else if a >= 50.0 {
                p.yellow
            } else {
                p.red
            };
            footer_left = footer_left.child(
                row()
                    .px(6.0)
                    .py(2.0)
                    .items_center()
                    .gap(4.0)
                    .radius(r_pill())
                    .fill(tint(c, 0x22))
                    .help("Module average")
                    .child(icon("grade", 11.0, rgb(c)))
                    .child(
                        text(format!("{a:.0}%"))
                            .font(font_ui(11.0, 600.0))
                            .color(rgb(c)),
                    ),
            );
        }
        if unread_news > 0 {
            footer_left = footer_left.child(
                row()
                    .px(6.0)
                    .py(2.0)
                    .items_center()
                    .gap(4.0)
                    .radius(r_pill())
                    .fill(tint(p.accent, 0x22))
                    .help("Unread announcements")
                    .child(icon("bell", 11.0, rgb(p.accent)))
                    .child(
                        text(format!("{unread_news}"))
                            .font(font_ui(11.0, 600.0))
                            .color(rgb(p.accent)),
                    ),
            );
        }

        let quick_tabs = row()
            .items_center()
            .gap(2.0)
            .child(quick_tab_btn(
                "content",
                "book",
                "Content",
                CourseTab::Content,
            ))
            .child(quick_tab_btn(
                "files",
                "folder_open",
                "Files",
                CourseTab::Files,
            ))
            .child(quick_tab_btn(
                "quizzes",
                "clipboard-check",
                "Quizzes",
                CourseTab::Quizzes,
            ))
            .child(quick_tab_btn(
                "grades",
                "grade",
                "Grades",
                CourseTab::Grades,
            ));

        let footer = row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(8.0)
            .flex_wrap()
            .child(footer_left.min_w(0.0).flex_wrap())
            .child(quick_tabs.shrink_by(0.0));

        let card_body = if is_narrow {
            let mut mobile_meta = row().items_center().gap(8.0).flex_wrap();
            if total > 0 {
                mobile_meta = mobile_meta.child(
                    text(format!("{pct}%"))
                        .font(font_mono(11.5, 600.0))
                        .color(rgb(p.muted)),
                );
            }
            if let Some(a) = avg {
                let c = if a >= 70.0 {
                    p.green
                } else if a >= 60.0 {
                    p.blue
                } else if a >= 50.0 {
                    p.yellow
                } else {
                    p.red
                };
                mobile_meta = mobile_meta.child(
                    el().px(7.0)
                        .py(2.0)
                        .radius(r_pill())
                        .fill(tint(c, 0x22))
                        .border(1.0, tint(c, 0x44))
                        .child(
                            text(format!("{a:.0}%"))
                                .font(font_mono(11.0, 700.0))
                                .color(rgb(c)),
                        ),
                );
            }
            if unread_news > 0 {
                mobile_meta = mobile_meta.child(
                    el().px(7.0)
                        .py(2.0)
                        .radius(r_pill())
                        .fill(tint(p.accent, 0x20))
                        .border(1.0, tint(p.accent, 0x40))
                        .child(
                            text(format!("{unread_news} new"))
                                .font(font_ui(10.5, 600.0))
                                .color(rgb(p.accent)),
                        ),
                );
            }
            let mobile_progress = el()
                .w_full()
                .h(4.0)
                .radius(2.0)
                .fill(tint(p.foreground, 0x12))
                .child(
                    el().h(4.0)
                        .w_frac(frac)
                        .radius(2.0)
                        .fill(rgb(p.accent))
                        .motion(motion::smooth()),
                );

            col()
                .key(format!("course-card/{id}"))
                .on_secondary_press_local(crate::context_menu::course_handler(course.clone()))
                .has_popup(rune::HasPopup::Menu)
                .grow(1.0)
                .w_full()
                .min_w(0.0)
                .padding(14.0)
                .gap(12.0)
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .hover_fill(rgb(p.raised))
                .hover_border(tint(p.accent, 0x66))
                .motion(motion::snappy())
                .cursor(Cursor::Pointer)
                .on_hover_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                    s.course_interest(id, inside, tx)
                })
                .on_focus_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                    s.course_interest(id, inside, tx)
                })
                .on_press(move |s: &mut RustZone| s.open_course(course_open.clone()))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(12.0)
                        .child(thumb.shrink_by(0.0))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(6.0)
                                .child(
                                    row()
                                        .w_full()
                                        .items_start()
                                        .justify_between()
                                        .gap(6.0)
                                        .child(
                                            text(course.title())
                                                .w_full()
                                                .grow(1.0)
                                                .min_w(0.0)
                                                .font(font_ui(14.5, 600.0))
                                                .color(rgb(p.foreground))
                                                .wrap()
                                                .max_lines(2),
                                        )
                                        .child(pin_btn.shrink_by(0.0)),
                                )
                                .child(mobile_meta),
                        ),
                )
                .child(mobile_progress)
        } else {
            let (rim_top, rim_bot) = crate::ui::rim_colors();
            col()
                .key(format!("course-card/{id}"))
                .on_secondary_press_local(crate::context_menu::course_handler(course.clone()))
                .on_middle_press(move |s: &mut RustZone, _| {
                    s.open_url(&format!("/d2l/home/{id}"));
                })
                .has_popup(rune::HasPopup::Menu)
                .grow(1.0)
                .min_w(0.0)
                .padding(12.0)
                .gap(10.0)
                .justify_between()
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border_gradient(1.0, rim_top, rim_bot)
                .hover_fill(rgb(p.raised))
                .hover_border(tint(p.accent, 0x78))
                .box_shadow(card_shadow())
                .motion(motion::snappy())
                .cursor(Cursor::Pointer)
                .on_hover_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                    s.course_interest(id, inside, tx)
                })
                .on_focus_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                    s.course_interest(id, inside, tx)
                })
                .on_press(move |s: &mut RustZone| s.open_course(course_open.clone()))
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(12.0)
                        .child(thumb.shrink_by(0.0))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    row()
                                        .w_full()
                                        .items_start()
                                        .justify_between()
                                        .gap(6.0)
                                        .child(
                                            text(course.title())
                                                .grow(1.0)
                                                .min_w(0.0)
                                                .font(font_ui(14.0, 600.0))
                                                .color(rgb(p.foreground))
                                                .wrap()
                                                .max_lines(2),
                                        )
                                        .child(pin_btn.shrink_by(0.0)),
                                )
                                .child(
                                    text(course.label())
                                        .font(font_ui(11.0, 400.0))
                                        .color(rgb(p.muted))
                                        .truncate(),
                                ),
                        ),
                )
                .child(col().w_full().gap(8.0).child(progress_bar).child(footer))
        };

        motion::interactive_card(card_body)
    }

    fn course_list_row(&self, course: &Course) -> El {
        let p = palette();
        let id = course.id;
        let pinned = self.state.is_course_pinned(id);
        let (done, total) = self
            .content_cache
            .get(&id)
            .map_or((0, 0), |t| t.completion(&self.state.completed_topics));
        let course_open = course.clone();

        motion::interactive(
            row()
                .key(format!("course-row/{id}"))
                .on_secondary_press_local(crate::context_menu::course_handler(course.clone()))
                .has_popup(rune::HasPopup::Menu)
                .w_full()
                .px(14.0)
                .py(11.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .hover_fill(rgb(p.raised))
                .hover_border(tint(p.accent, 0x55))
                .cursor(Cursor::Pointer)
                .on_hover_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                    s.course_interest(id, inside, tx)
                })
                .on_focus_change(move |s: &mut RustZone, inside, tx: &mut rune::Tx| {
                    s.course_interest(id, inside, tx)
                })
                .on_press(move |s: &mut RustZone| s.open_course(course_open.clone()))
                .child(
                    row()
                        .items_center()
                        .gap(12.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            el().size(32.0, 32.0)
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(tint(p.accent, 0x22))
                                .center()
                                .child(icon("book", 16.0, rgb(p.accent))),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(course.title())
                                        .font(font_ui(13.5, 600.0))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                )
                                .child(
                                    text(course.label())
                                        .font(font_ui(11.5, 400.0))
                                        .color(rgb(p.muted))
                                        .truncate(),
                                ),
                        ),
                )
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .child(if total > 0 {
                            caption(format!("{done}/{total}"))
                        } else {
                            el()
                        })
                        .child(motion::interactive(
                            el().key(format!("course-row/{id}/pin"))
                                .role("button")
                                .label(if pinned { "Unpin course" } else { "Pin course" })
                                .help(if pinned { "Unpin course" } else { "Pin course" })
                                .size(26.0, 26.0)
                                .center()
                                .radius(r_sm())
                                .continuous_corners()
                                .fill(if pinned {
                                    tint(p.yellow, 0x26)
                                } else {
                                    Color::TRANSPARENT
                                })
                                .hover_fill(tint(p.foreground, 0x18))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.state.toggle_pin_course(id);
                                    s.state.save();
                                    s.rebuild_visible_courses();
                                })
                                .child(icon(
                                    if pinned { "star_filled" } else { "star" },
                                    13.5,
                                    if pinned { rgb(p.yellow) } else { rgb(p.muted) },
                                )),
                        ))
                        .child(icon("chevron", 14.0, rgb(p.muted))),
                ),
        )
    }

    pub(super) fn calendar_grid(&self, now: i64, year: i32, month: u32, owner: CalendarFor) -> El {
        let p = palette();
        let (today_y, today_m, today_d) = today_local_ymd();
        let (scope, selected, course) = match owner {
            CalendarFor::Dashboard => ("dash", self.cal_selected_day, None),
            CalendarFor::Deadlines => ("dl", self.deadline_day, None),
            CalendarFor::Course(id) => ("activity", self.course_calendar_day, Some(id)),
        };
        let total_days = days_in_month(year, month);
        let offset = first_weekday_mon0(year, month);
        let month_prefix = format!("{year:04}-{month:02}-");

        let deadline_color = |d: &Deadline| -> u32 {
            let is_sub = d.submitted == Some(true) || d.score.is_some();
            if is_sub {
                p.green
            } else if d.urgency(now) == DeadlineUrgency::Overdue
                || (d.due_date.is_none() && d.has_closed(now))
            {
                p.muted
            } else if d.urgency(now) == DeadlineUrgency::DueSoon {
                p.yellow
            } else {
                p.accent
            }
        };

        let index = self.feed_index();
        let empty = super::feeds::CalendarMonth::default();
        let grouped = index.calendar.get(&month_prefix).unwrap_or(&empty);
        let day_events = &grouped.days;

        let color = |&(cid, _, ix): &(u64, usize, usize)| {
            let deadline = &index.records[&cid][ix];
            if course.is_some() && self.deadline_status(cid, deadline).1.is_some() {
                p.green
            } else {
                deadline_color(deadline)
            }
        };
        let selected_day_in_month =
            selected.and_then(|(sy, sm, sd)| (sy == year && sm == month).then_some(sd));

        // The course sidebar is short on height; its cells already space the numbers out.
        let mut cal_grid = col().w_full().gap(if course.is_some() { 0.0 } else { 4.0 });
        let mut dow_row = row().w_full().gap(4.0);
        for d in ["M", "T", "W", "T", "F", "S", "S"] {
            dow_row = dow_row.child(
                el().grow(1.0).min_w(0.0).h(18.0).center().child(
                    text(d)
                        .font(font_ui(10.5, 600.0))
                        .color(tint(p.foreground, 0x80)),
                ),
            );
        }
        cal_grid = cal_grid.child(dow_row);

        let total_cells = offset + total_days;
        let weeks = total_cells.div_ceil(7);
        for w in 0..weeks {
            let mut week_row = row().w_full().gap(4.0);
            for col_i in 0..7 {
                let idx = w * 7 + col_i;
                if idx < offset || idx >= offset + total_days {
                    week_row = week_row.child(el().grow(1.0).min_w(0.0).h(38.0));
                } else {
                    let day = idx - offset + 1;
                    let is_today = year == today_y && month == today_m && day == today_d;
                    let is_selected = selected_day_in_month == Some(day);
                    let events;
                    let evs = if let Some(cid) = course {
                        events = day_events
                            .get(&day)
                            .into_iter()
                            .flatten()
                            .filter(|entry| entry.0 == cid)
                            .copied()
                            .collect::<Vec<_>>();
                        (!events.is_empty()).then_some(&events)
                    } else {
                        day_events.get(&day)
                    };

                    // One dot a day: work still to do, else work that was missed, else done.
                    let dot = evs.and_then(|list| {
                        let find = |wanted: &dyn Fn(u32) -> bool| {
                            list.iter().map(color).find(|&c| wanted(c))
                        };
                        find(&|c| c == p.yellow)
                            .or_else(|| find(&|c| c != p.green && c != p.muted))
                            .or_else(|| find(&|c| c == p.muted))
                            .or_else(|| find(&|_| true))
                    });

                    let tip = if let Some(list) = evs {
                        list.iter()
                            .map(|&(cid, _, ix)| index.records[&cid][ix].title.as_str())
                            .collect::<Vec<_>>()
                            .join("\n")
                    } else {
                        format!("{day} {}", month_name(month))
                    };

                    let cell = motion::interactive(
                        col()
                            .key(format!("{scope}/cal-day/{year}-{month}-{day}"))
                            .grow(1.0)
                            .min_w(0.0)
                            .h(38.0)
                            .center()
                            .gap(2.0)
                            .cursor(Cursor::Pointer)
                            .help(tip)
                            .on_press(move |s: &mut RustZone| {
                                let selection = match owner {
                                    CalendarFor::Dashboard => &mut s.cal_selected_day,
                                    CalendarFor::Deadlines => &mut s.deadline_day,
                                    CalendarFor::Course(_) => &mut s.course_calendar_day,
                                };
                                let date = (year, month, day);
                                *selection = (*selection != Some(date)).then_some(date);
                            })
                            .child(
                                el().size(28.0, 28.0)
                                    .center()
                                    .radius(14.0)
                                    .fill(if is_today {
                                        rgb(p.accent)
                                    } else if is_selected {
                                        rgb(p.raised)
                                    } else {
                                        Color::TRANSPARENT
                                    })
                                    .hover_fill(if is_today {
                                        rgb(p.accent)
                                    } else {
                                        rgb(p.raised)
                                    })
                                    .border(
                                        1.5,
                                        if is_selected {
                                            rgb(if is_today { p.foreground } else { p.accent })
                                        } else {
                                            Color::TRANSPARENT
                                        },
                                    )
                                    .motion(motion::snappy())
                                    .child(
                                        text(format!("{day}"))
                                            .font(font_ui(
                                                11.5,
                                                if is_selected || is_today {
                                                    700.0
                                                } else {
                                                    500.0
                                                },
                                            ))
                                            .color(if is_today {
                                                contrast_text(p.accent)
                                            } else if course.is_some()
                                                && (year, month, day) < (today_y, today_m, today_d)
                                            {
                                                tint(p.foreground, 0x88)
                                            } else {
                                                rgb(p.foreground)
                                            }),
                                    ),
                            )
                            .child(
                                el().size(5.0, 5.0)
                                    .radius(2.5)
                                    .fill(dot.map_or(Color::TRANSPARENT, rgb)),
                            ),
                    );
                    week_row = week_row.child(cell);
                }
            }
            cal_grid = cal_grid.child(week_row);
        }

        cal_grid
    }

    fn mini_calendar_panel(
        &self,
        now: i64,
        upcoming_deadlines: &[(u64, String, Deadline)],
        recent_graded: &[(u64, String, Deadline)],
        open_quizzes: &[(u64, String, Deadline)],
        [more, done]: [usize; 2],
    ) -> El {
        let p = palette();
        let (today_y, today_m, today_d) = today_local_ymd();
        let (year, month) = add_months(today_y, today_m, self.cal_month_offset);
        let cal_grid = self.calendar_grid(now, year, month, CalendarFor::Dashboard);
        let index = self.feed_index();
        let month_deadlines = index
            .calendar
            .get(&format!("{year:04}-{month:02}-"))
            .map(|group| group.all.as_slice())
            .unwrap_or_default();

        // Helper to build a clickable deadline row
        let make_dl_row = |key: String, cid: u64, cname: &str, d: &Deadline| {
            let (submitted, score) = self.deadline_status(cid, d);
            let due = d.due_date.as_deref();
            let left = due.and_then(crate::api::parse_iso_unix).map(|at| at - now);
            let due_txt = due.map(format_compact_due).unwrap_or_default();
            let status = if let Some(score) = &score {
                grade_mark(&key, score, p.green)
            } else if submitted == Some(true) {
                el().size(22.0, 22.0)
                    .center()
                    .label("Submitted")
                    .help("Submitted")
                    .child(icon("grade", 16.0, rgb(p.green)))
            } else {
                let (label, color) = match left {
                    Some(left) if left > 0 => (
                        super::assignment::duration_label(left),
                        if left < 86_400 {
                            rgb(p.red)
                        } else if left < 3 * 86_400 {
                            rgb(p.yellow)
                        } else {
                            rgb(p.foreground)
                        },
                    ),
                    None if d.is_open_quiz(now) => ("Open".into(), rgb(p.foreground)),
                    None if d.has_closed(now) => ("Closed".into(), rgb(p.muted)),
                    None => ("Opens".into(), rgb(p.foreground)),
                    _ if submitted == Some(false) => ("Overdue".into(), rgb(p.muted)),
                    _ => ("Past".into(), rgb(p.muted)),
                };
                text(label).font(font_ui(12.0, 650.0)).color(color)
            };
            let tip = match &score {
                Some(score) => format!("{}\n{cname}\n{score}", d.title),
                None if due.is_none() => format!("{}\n{cname}", d.title),
                None => format!("{}\n{cname}\nDue {due_txt}", d.title),
            };
            motion::interactive(
                row()
                    .key(key)
                    .w_full()
                    .px(8.0)
                    .py(7.0)
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .help(tip)
                    .on_press(Self::deadline_action(cid, d))
                    .child(
                        text(d.title.as_str())
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(status.shrink_by(0.0)),
            )
        };

        let mut list_col = col().w_full().gap(4.0);
        if let Some((sy, sm, sd)) = self.cal_selected_day {
            // Selected-day detail view
            let is_sel_today = sy == today_y && sm == today_m && sd == today_d;
            let day_label = format!("{sd} {}", month_name(sm));
            let sel_hdr = row()
                .w_full()
                .px(4.0)
                .pb(4.0)
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(
                            text(day_label.clone())
                                .font(font_ui(12.0, 700.0))
                                .color(rgb(p.foreground)),
                        )
                        .child(if is_sel_today {
                            pill("Today", p.accent)
                        } else {
                            el()
                        }),
                )
                .child(
                    icon_button("dash/cal-clear-day", "close", "Show overview")
                        .on_press(|s: &mut RustZone| s.cal_selected_day = None),
                );
            list_col = list_col.child(sel_hdr);

            let selected_items = index
                .calendar
                .get(&format!("{sy:04}-{sm:02}-"))
                .and_then(|m| m.days.get(&sd))
                .map(Vec::as_slice)
                .unwrap_or_default();
            if selected_items.is_empty() {
                list_col = list_col.child(
                    row()
                        .w_full()
                        .px(4.0)
                        .py(8.0)
                        .items_center()
                        .gap(8.0)
                        .child(icon("check", 13.5, rgb(p.muted)))
                        .child(caption(format!("Nothing due on {day_label}"))),
                );
            } else {
                for (ix, (cid, pos, di)) in selected_items.iter().enumerate() {
                    let cname = self.courses[*pos].title();
                    let d = &index.records[cid][*di];
                    list_col = list_col.child(make_dl_row(
                        format!("dash/cal-sel/{sy}-{sm}-{sd}/{ix}"),
                        *cid,
                        cname,
                        d,
                    ));
                }
            }
        } else if self.cal_month_offset != 0 {
            // Browsing another month without a specific day selected: show that month's deadlines
            if month_deadlines.is_empty() {
                list_col = list_col.child(
                    row()
                        .w_full()
                        .px(4.0)
                        .py(8.0)
                        .items_center()
                        .gap(8.0)
                        .child(icon("calendar", 13.5, rgb(p.muted)))
                        .child(caption(format!(
                            "No deadlines in {} {year}",
                            month_name(month)
                        ))),
                );
            } else {
                for (ix, (cid, pos, di)) in month_deadlines.iter().enumerate() {
                    let cname = self.courses[*pos].title();
                    let d = &index.records[cid][*di];
                    list_col = list_col.child(make_dl_row(
                        format!("dash/cal-mo/{year}-{month}/{ix}"),
                        *cid,
                        cname,
                        d,
                    ));
                }
            }
        } else {
            let clear = upcoming_deadlines.is_empty();
            if !clear {
                let mut heading = row()
                    .w_full()
                    .px(8.0)
                    .pb(2.0)
                    .items_center()
                    .justify_between()
                    .child(group_heading("Due next"));
                if more > 0 {
                    heading = heading.child(motion::interactive(
                        caption(format!("{more} more"))
                            .key("dash/cal-more")
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut RustZone| s.show_deadlines(DeadlineTab::Todo)),
                    ));
                }
                list_col = list_col.child(heading);
            }
            for (ix, (cid, cname, d)) in upcoming_deadlines.iter().enumerate() {
                list_col = list_col.child(make_dl_row(format!("dash/cal-dl/{ix}"), *cid, cname, d));
            }
            if clear || done > 0 {
                let label = if clear {
                    "All caught up".to_owned()
                } else {
                    format!("{done} submitted")
                };
                list_col = list_col.child(motion::interactive(
                    row()
                        .key("dash/cal-done")
                        .w_full()
                        .px(8.0)
                        .py(6.0)
                        .items_center()
                        .gap(7.0)
                        .radius(r_sm())
                        .hover_fill(rgb(p.raised))
                        .cursor(Cursor::Pointer)
                        .help("View all deadlines")
                        .on_press(|s: &mut RustZone| s.show_deadlines(DeadlineTab::Done))
                        .child(icon("check", 13.0, rgb(p.green)))
                        .child(
                            text(label)
                                .font(font_ui(11.5, 500.0))
                                .color(tint(p.foreground, 0xa0)),
                        ),
                ));
            }
            if !open_quizzes.is_empty() {
                list_col = list_col.child(el().h(6.0));
                let mut heading = row()
                    .w_full()
                    .px(8.0)
                    .pb(2.0)
                    .items_center()
                    .justify_between()
                    .child(group_heading("Quizzes"));
                if open_quizzes.len() > 3 {
                    heading = heading.child(motion::interactive(
                        caption(format!("{} more", open_quizzes.len() - 3))
                            .key("dash/quizzes-more")
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut RustZone| s.show_deadlines(DeadlineTab::Todo)),
                    ));
                }
                list_col = list_col.child(heading);
                for (ix, (cid, cname, d)) in open_quizzes.iter().take(3).enumerate() {
                    let (submitted, score) = self.deadline_status(*cid, d);
                    let taken = submitted == Some(true) || score.is_some();
                    list_col = list_col.child(motion::interactive(
                        row()
                            .key(format!("dash/quiz/{ix}"))
                            .w_full()
                            .px(8.0)
                            .py(7.0)
                            .items_center()
                            .gap(12.0)
                            .radius(r_sm())
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .help(format!("{}\n{cname}", d.title))
                            .on_press(Self::deadline_action(*cid, d))
                            .child(icon("clipboard-check", 17.0, rgb(p.accent)).shrink_by(0.0))
                            .child(
                                col()
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .gap(3.0)
                                    .child(
                                        text(d.title.as_str())
                                            .font(font_ui(12.5, 500.0))
                                            .color(rgb(p.foreground))
                                            .truncate(),
                                    )
                                    .child(course_line(cname)),
                            )
                            .child(if taken {
                                el().shrink_by(0.0).label("Taken").help("Taken").child(icon(
                                    "check",
                                    14.0,
                                    rgb(p.green),
                                ))
                            } else {
                                el()
                            }),
                    ));
                }
            }
            if !recent_graded.is_empty() {
                list_col = list_col.child(el().h(6.0));
                for (ix, (cid, cname, d)) in recent_graded.iter().enumerate() {
                    let score = d.score.as_deref().unwrap_or_default();
                    let key = format!("dash/mark/{ix}");
                    list_col = list_col.child(motion::interactive(
                        row()
                            .key(key.as_str())
                            .w_full()
                            .px(8.0)
                            .py(7.0)
                            .items_center()
                            .justify_between()
                            .gap(12.0)
                            .radius(r_sm())
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .help(format!("{}\n{cname}\n{score}", d.title))
                            .on_press(Self::deadline_action(*cid, d))
                            .child(el().shrink_by(0.0).label("Grade").child(icon(
                                "grade",
                                17.0,
                                rgb(p.green),
                            )))
                            .child(
                                col()
                                    .key(format!("{key}/title"))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .gap(3.0)
                                    .child(
                                        text(d.title.as_str())
                                            .font(font_ui(12.5, 500.0))
                                            .color(rgb(p.foreground))
                                            .truncate(),
                                    )
                                    .child(course_line(cname)),
                            )
                            .child(
                                row()
                                    .key(format!("{key}/badge"))
                                    .shrink_by(0.0)
                                    .child(grade_mark(&key, score, p.green)),
                            ),
                    ));
                }
            }
        }

        let mut nav_controls = row().items_center().gap(2.0);
        if self.cal_month_offset != 0 {
            nav_controls = nav_controls.child(motion::interactive(
                el().key("dash/cal-today")
                    .px(8.0)
                    .py(3.0)
                    .mr(4.0)
                    .radius(r_pill())
                    .fill(tint(p.accent, 0x1c))
                    .hover_fill(tint(p.accent, 0x2e))
                    .cursor(Cursor::Pointer)
                    .help("Jump to current month")
                    .on_press(|s: &mut RustZone| {
                        s.cal_month_offset = 0;
                        s.cal_selected_day = None;
                    })
                    .child(
                        text("Today")
                            .font(font_ui(11.0, 600.0))
                            .color(rgb(p.accent)),
                    ),
            ));
        }
        nav_controls = nav_controls
            .child(
                icon_button("dash/cal-prev", "chevron-left", "Previous month")
                    .on_press(|s: &mut RustZone| s.cal_month_offset -= 1),
            )
            .child(
                icon_button("dash/cal-next", "chevron", "Next month")
                    .on_press(|s: &mut RustZone| s.cal_month_offset += 1),
            )
            .child(
                icon_button("dash/all-deadlines", "list", "View all deadlines")
                    .on_press(|s: &mut RustZone| s.set_view(View::Deadlines)),
            );

        col()
            .w_full()
            .padding(20.0)
            .gap(14.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(motion::interactive(
                        row()
                            .key("dash/cal-title")
                            .items_center()
                            .gap(7.0)
                            .px(4.0)
                            .py(2.0)
                            .radius(r_sm())
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .help("View all deadlines")
                            .on_press(|s: &mut RustZone| s.set_view(View::Deadlines))
                            .child(icon("calendar", 14.5, rgb(p.accent)))
                            .child(
                                text(format!("{} {year}", month_name(month)))
                                    .font(font_ui(13.5, 700.0))
                                    .color(rgb(p.foreground)),
                            ),
                    ))
                    .child(nav_controls),
            )
            .child(cal_grid)
            .child(h_divider())
            .child(list_col)
    }

    pub(crate) fn dashboard_type_menu(&self) -> El {
        let cache = self.dashboard_cache.borrow();
        let kinds = cache
            .as_ref()
            .map_or(&[][..], |d| d.content_types.as_slice());
        self.type_menu(
            "dash/filter",
            "All content",
            kinds,
            self.dashboard_filter.as_ref(),
            |s, selection| {
                s.dashboard_filter_open = false;
                s.dashboard_filter = selection;
                s.dashboard_page = 0;
            },
            |s| s.dashboard_filter_open = false,
        )
    }

    pub fn dashboard(&self, viewport_w: f32) -> El {
        let p = palette();
        let now = now_unix_secs();
        let is_wide = viewport_w >= 1120.0;
        let is_narrow = viewport_w > 0.0 && viewport_w < 720.0;
        let card_cols: usize = if is_narrow { 1 } else { 2 };

        let active_courses: Vec<&Course> =
            self.courses.iter().filter(|c| c.year().is_some()).collect();

        // Reuse cached sorted deadlines, recent uploads, pinned files, and announcements
        // unless underlying course data or the minute bucket changed.
        let minute_bucket = now / 60;
        let derived: Arc<crate::DashboardDerived> = {
            let cached = self.dashboard_cache.borrow();
            if let Some(d) = cached.as_ref()
                && d.rev == self.feed_rev
                && d.minute == minute_bucket
                && d.files_tab == self.dashboard_files_tab
                && d.content_filter == self.dashboard_filter
                && d.content_page == self.dashboard_page
            {
                Arc::clone(d)
            } else {
                drop(cached);
                let index = self.feed_index();
                let mut upcoming_refs: Vec<(u64, &str, &Deadline)> = Vec::new();
                let mut graded_refs: Vec<(u64, &str, &Deadline)> = Vec::new();
                let mut open_quizzes: Vec<(u64, String, Deadline)> = Vec::new();
                let newest = self.courses.iter().filter_map(Course::year).max();
                let mut upcoming_done = 0;
                for (cid, list) in &index.records {
                    let Some(course) = self.courses.iter().find(|c| c.id == *cid) else {
                        continue;
                    };
                    if course.year().is_none() {
                        continue;
                    }
                    let cname = course.title();
                    for d in list {
                        // Overdue work has its own section on the Deadlines page.
                        let ahead = !matches!(
                            d.urgency(now),
                            DeadlineUrgency::Overdue | DeadlineUrgency::NoDueDate
                        );
                        // One still to take by a date is under "Due next".
                        if course.year() == newest
                            && d.is_open_quiz(now)
                            && (!ahead || d.submitted == Some(true) || d.score.is_some())
                        {
                            open_quizzes.push((*cid, cname.to_owned(), d.clone()));
                        }
                        if d.score.is_some() {
                            graded_refs.push((*cid, cname, d));
                        } else if ahead && d.submitted == Some(true) {
                            upcoming_done += 1;
                        } else if ahead {
                            upcoming_refs.push((*cid, cname, d));
                        }
                    }
                }
                open_quizzes.sort_by_cached_key(|(cid, cname, d)| {
                    let (submitted, score) = self.deadline_status(*cid, d);
                    let taken = submitted == Some(true) || score.is_some();
                    (taken, cname.clone(), d.title.clone())
                });
                upcoming_refs.sort_by(|a, b| a.2.due_date.cmp(&b.2.due_date));
                graded_refs.sort_by(|a, b| b.2.due_date.cmp(&a.2.due_date));
                let upcoming_more = upcoming_refs.len().saturating_sub(3);
                let upcoming_deadlines: Vec<(u64, String, Deadline)> = upcoming_refs
                    .into_iter()
                    .take(3)
                    .map(|(cid, cname, d)| (cid, cname.to_owned(), d.clone()))
                    .collect();
                let recent_graded: Vec<(u64, String, Deadline)> = graded_refs
                    .into_iter()
                    .take(3)
                    .map(|(cid, cname, d)| (cid, cname.to_owned(), d.clone()))
                    .collect();

                let mut types = std::collections::BTreeSet::new();
                let mut include = |kind: &str| {
                    let category = content_type(kind);
                    types.insert(category.to_owned());
                    self.dashboard_filter
                        .as_deref()
                        .is_none_or(|v| v == category)
                };
                // Keep references while sorting. Only clone the current page.
                enum Source<'a> {
                    Topic(&'a Topic),
                    Assessment(&'a Deadline),
                }
                let mut entries = Vec::new();
                if self.dashboard_files_tab == 0 {
                    fn collect<'a>(modules: &'a [Module], topics: &mut Vec<&'a Topic>) {
                        for m in modules.iter().filter(|m| !m.is_hidden) {
                            topics.extend(m.topics.iter().filter(|t| {
                                !t.is_hidden
                                    && (!t.url.is_empty() || t.dropbox_folder_id().is_some())
                            }));
                            collect(&m.modules, topics);
                        }
                    }
                    for c in &self.visible_courses_cache {
                        let mut topics = Vec::new();
                        if let Some(toc) = self.content_cache.get(&c.id) {
                            collect(&toc.modules, &mut topics);
                        }
                        for d in index.records.get(&c.id).into_iter().flatten() {
                            if d.kind != DeadlineKind::Event && include(d.kind.label()) {
                                entries.push((c.id, c.title(), Source::Assessment(d)));
                            }
                        }
                        for t in topics {
                            if t.assessment_key().is_some() || !include(&t.kind()) {
                                continue;
                            }
                            entries.push((c.id, c.title(), Source::Topic(t)));
                        }
                    }
                    // Sort all content chronologically by published/modified timestamp
                    // (or effective assessment date when Brightspace omits Availability.StartDate).
                    // Precompute parsed timestamps via sort_by_cached_key (O(N) instead of O(N log N)).
                    entries.sort_by_cached_key(|(cid, _, source)| match source {
                        Source::Topic(t) => {
                            let ts = t
                                .last_modified_date
                                .as_deref()
                                .and_then(crate::api::parse_iso_unix);
                            match ts {
                                Some(time) => {
                                    (0u8, std::cmp::Reverse(time), i64::MAX, t.title.as_str())
                                }
                                None => (1, std::cmp::Reverse(0), i64::MAX, t.title.as_str()),
                            }
                        }
                        Source::Assessment(d) => {
                            let ts = index.assessment_dates.get(&(*cid, d.kind, d.id)).copied();
                            let due = d
                                .due_date
                                .as_deref()
                                .and_then(crate::api::parse_iso_unix)
                                .unwrap_or(i64::MAX);
                            match ts {
                                Some(time) => (0u8, std::cmp::Reverse(time), due, d.title.as_str()),
                                None => (1, std::cmp::Reverse(0), due, d.title.as_str()),
                            }
                        }
                    });
                } else {
                    let mut push_topic = |cid: u64, tid: u64| {
                        if let Some(course) = self.courses.iter().find(|c| c.id == cid)
                            && let Some(t) = self
                                .content_cache
                                .get(&cid)
                                .and_then(|toc| toc.modules.iter().find_map(|m| m.find_topic(tid)))
                                .or_else(|| {
                                    index
                                        .standalone
                                        .get(&cid)?
                                        .iter()
                                        .find(|t| t.topic_id == tid)
                                        .map(Arc::as_ref)
                                })
                            && !t.is_hidden
                            && include(&t.kind())
                        {
                            entries.push((cid, course.title(), Source::Topic(t)));
                        }
                    };
                    if self.dashboard_files_tab == 1 {
                        for item in &self.state.recent_topics {
                            push_topic(item.course_id, item.topic_id);
                        }
                    } else {
                        for &(cid, tid) in &self.state.pinned_topics {
                            push_topic(cid, tid);
                        }
                    }
                }
                let content_total = entries.len();
                let shown = FIRST_ROWS + self.dashboard_page * MORE_ROWS;
                let mut content_dates = Vec::new();
                let content_items: Vec<_> = entries
                    .into_iter()
                    .take(shown)
                    .map(|(cid, name, source)| {
                        content_dates.push(match source {
                            Source::Topic(t) => t
                                .last_modified_date
                                .as_deref()
                                .and_then(crate::api::parse_iso_unix),
                            Source::Assessment(d) => {
                                index.assessment_dates.get(&(cid, d.kind, d.id)).copied()
                            }
                        });
                        (
                            cid,
                            name.to_owned(),
                            match source {
                                Source::Topic(t) => DashboardItem::Topic(Arc::new(t.clone())),
                                Source::Assessment(d) => DashboardItem::Assessment(d.clone()),
                            },
                        )
                    })
                    .collect();
                let new_since = now - NEW_DAYS * 86_400;
                let mut content_new = 0;
                for c in &self.visible_courses_cache {
                    if let Some(toc) = self.content_cache.get(&c.id) {
                        toc.modules.iter().for_each(|m| {
                            content_new += self.count_new(m, new_since);
                        });
                    }
                }
                let icon_kinds: Vec<_> = content_items
                    .iter()
                    .filter_map(|(_, _, item)| match item {
                        DashboardItem::Topic(t) => Some(t.kind()),
                        _ => None,
                    })
                    .collect();
                self.request_app_icons(&icon_kinds);

                let mut news_refs: Vec<(u64, &str, &crate::api::NewsItem)> = Vec::new();
                for c in &active_courses {
                    if let Some(list) = self.news_cache.get(&c.id) {
                        news_refs.extend(
                            list.iter()
                                .filter(|item| {
                                    self.new_announcements.contains(&item.id)
                                        || item
                                            .start_date
                                            .as_deref()
                                            .and_then(crate::api::parse_iso_unix)
                                            .is_some_and(|at| now - at < NEWS_DAYS * 86_400)
                                })
                                .map(|item| (c.id, c.title(), item)),
                        );
                    }
                }
                news_refs.sort_by(|a, b| b.2.start_date.cmp(&a.2.start_date));
                let recent_news: Vec<(u64, String, crate::api::NewsItem)> = news_refs
                    .into_iter()
                    .take(5)
                    .map(|(cid, title, item)| (cid, title.to_owned(), item.clone()))
                    .collect();

                let fresh = Arc::new(crate::DashboardDerived {
                    rev: self.feed_rev,
                    years: {
                        let mut years: Vec<u32> =
                            self.courses.iter().filter_map(Course::year).collect();
                        years.sort_unstable_by(|a, b| b.cmp(a));
                        years.dedup();
                        years
                    },
                    minute: minute_bucket,
                    files_tab: self.dashboard_files_tab,
                    content_filter: self.dashboard_filter.clone(),
                    content_types: types.into_iter().collect(),
                    upcoming_deadlines,
                    upcoming_counts: [upcoming_more, upcoming_done],
                    recent_graded,
                    open_quizzes,
                    content_items,
                    content_dates,
                    content_new,
                    content_page: self.dashboard_page,
                    content_total,
                    recent_news,
                });
                *self.dashboard_cache.borrow_mut() = Some(Arc::clone(&fresh));
                fresh
            }
        };
        let upcoming_deadlines = &derived.upcoming_deadlines;
        let recent_graded = &derived.recent_graded;
        let recent_news = &derived.recent_news;

        // ── Courses section ──────────────────────────────────────────────────
        let years = &derived.years;

        let bg_luma = (((p.background >> 16) & 0xff) as f32 * 0.299)
            + (((p.background >> 8) & 0xff) as f32 * 0.587)
            + ((p.background & 0xff) as f32 * 0.114);
        let is_light = bg_luma > 128.0;
        let glass_fill = if is_light {
            tint(p.panel, 0xCC)
        } else {
            tint(p.panel, 0xB8)
        };
        let glass_rim = if is_light {
            tint(0xffffff, 0x90)
        } else {
            tint(0xffffff, 0x24)
        };
        let glass_shadow = if is_light {
            tint(0x000000, 0x1A)
        } else {
            tint(0x000000, 0x3C)
        };

        let year_bar = if is_narrow {
            let shown_years: Vec<u32> = years.iter().copied().take(3).collect();
            let count = 1 + shown_years.len();
            let seg_pad = 3.5;
            let seg_h = 36.0;
            let seg_item_w = 56.0;
            let seg_w = seg_item_w * count as f32 + seg_pad * 2.0;
            let seg_pill_h = seg_h - seg_pad * 2.0;
            let active_ix = match self.year {
                None => 0,
                Some(y) => shown_years
                    .iter()
                    .position(|&sy| sy == y)
                    .map_or(0, |i| i + 1),
            };
            let pill_x = seg_pad + active_ix as f32 * seg_item_w;
            let all_active = self.year.is_none();
            let mut seg_row = row().w_full().h_full().px(seg_pad).items_center().child(
                el().key("year/all")
                    .w(seg_item_w)
                    .h(seg_pill_h)
                    .center()
                    .radius(seg_pill_h * 0.5)
                    .continuous_corners()
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| {
                        s.year = None;
                        s.rebuild_visible_courses();
                        if s.client.is_some() && !s.offline {
                            s.queue_refresh();
                        }
                    })
                    .child(
                        text("All")
                            .font(font_ui(12.0, if all_active { 600.0 } else { 500.0 }))
                            .color(if all_active {
                                rgb(p.accent)
                            } else {
                                rgb(p.muted)
                            }),
                    ),
            );
            for y in shown_years {
                let active = self.year == Some(y);
                seg_row = seg_row.child(
                    el().key(format!("year/{y}"))
                        .w(seg_item_w)
                        .h(seg_pill_h)
                        .center()
                        .radius(seg_pill_h * 0.5)
                        .continuous_corners()
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            s.year = Some(y);
                            s.rebuild_visible_courses();
                            if s.client.is_some() && !s.offline {
                                s.queue_refresh();
                            }
                        })
                        .child(
                            text(format!("{y}"))
                                .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                                .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
                        ),
                );
            }
            el().key("courses/year-glass")
                .size(seg_w, seg_h)
                .radius(seg_h * 0.5)
                .continuous_corners()
                .fill(glass_fill)
                .border(1.0, glass_rim)
                .shadow(4.0, 14.0, glass_shadow)
                .clip_rounded(seg_h * 0.5)
                .child(
                    el().key("courses/year-pill")
                        .absolute(pill_x, seg_pad)
                        .size(seg_item_w, seg_pill_h)
                        .radius(seg_pill_h * 0.5)
                        .continuous_corners()
                        .fill(tint(p.accent, 0x24))
                        .border(1.0, tint(p.accent, 0x52))
                        .motion(motion::pop()),
                )
                .child(seg_row)
        } else {
            let mut bar = row().items_center().gap(6.0);
            let all_active = self.year.is_none();
            bar = bar.child(motion::interactive(
                el().key("year/all")
                    .px(9.0)
                    .py(4.0)
                    .radius(r_pill())
                    .continuous_corners()
                    .fill(if all_active {
                        rgb(p.accent)
                    } else {
                        rgb(p.panel)
                    })
                    .border(
                        1.0,
                        if all_active {
                            rgb(p.accent)
                        } else {
                            tint(p.foreground, 0x16)
                        },
                    )
                    .motion(motion::snappy())
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| {
                        s.year = None;
                        s.rebuild_visible_courses();
                        if s.client.is_some() && !s.offline {
                            s.queue_refresh();
                        }
                    })
                    .child(
                        text("All")
                            .font(font_ui(11.5, if all_active { 600.0 } else { 500.0 }))
                            .color(if all_active {
                                contrast_text(p.accent)
                            } else {
                                rgb(p.muted)
                            }),
                    ),
            ));
            for &y in years {
                let active = self.year == Some(y);
                bar = bar.child(motion::interactive(
                    el().key(format!("year/{y}"))
                        .px(9.0)
                        .py(4.0)
                        .radius(r_pill())
                        .continuous_corners()
                        .fill(if active { rgb(p.accent) } else { rgb(p.panel) })
                        .border(
                            1.0,
                            if active {
                                rgb(p.accent)
                            } else {
                                tint(p.foreground, 0x16)
                            },
                        )
                        .motion(motion::snappy())
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            s.year = Some(y);
                            s.rebuild_visible_courses();
                            if s.client.is_some() && !s.offline {
                                s.queue_refresh();
                            }
                        })
                        .child(
                            text(format!("{y}"))
                                .font(font_ui(11.5, if active { 600.0 } else { 500.0 }))
                                .color(if active {
                                    contrast_text(p.accent)
                                } else {
                                    rgb(p.muted)
                                }),
                        ),
                ));
            }
            bar
        };

        let sort_btn = icon_button(
            "courses/sort",
            "sort",
            &format!("Sort: {}", self.state.course_sort.label()),
        )
        .on_press(|s: &mut RustZone| {
            s.state.course_sort = s.state.course_sort.next();
            s.state.save();
            s.rebuild_visible_courses();
        });

        let view_toggle = icon_button(
            "courses/view-mode",
            match self.state.course_view_mode {
                CourseViewMode::Grid => "list",
                CourseViewMode::List => "grid",
            },
            match self.state.course_view_mode {
                CourseViewMode::Grid => "List view",
                CourseViewMode::List => "Grid view",
            },
        )
        .on_press(|s: &mut RustZone| {
            s.state.course_view_mode = match s.state.course_view_mode {
                CourseViewMode::Grid => CourseViewMode::List,
                CourseViewMode::List => CourseViewMode::Grid,
            };
            s.state.save();
        });

        let courses_header = if is_narrow {
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(year_bar)
                .child(
                    row()
                        .h(36.0)
                        .px(4.0)
                        .items_center()
                        .gap(2.0)
                        .radius(18.0)
                        .continuous_corners()
                        .fill(glass_fill)
                        .border(1.0, glass_rim)
                        .shadow(4.0, 14.0, glass_shadow)
                        .child(sort_btn)
                        .child(view_toggle),
                )
        } else {
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    row()
                        .items_center()
                        .gap(8.0)
                        .child(icon("book", 15.5, rgb(p.accent)))
                        .child(
                            text("Courses")
                                .font(font_ui(15.5, 700.0))
                                .color(rgb(p.foreground)),
                        ),
                )
                .child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .child(year_bar)
                        .child(sort_btn)
                        .child(view_toggle),
                )
        };

        let courses_section = if self.visible_courses_cache.is_empty() {
            if self.session_pending() {
                col()
                    .w_full()
                    .py(60.0)
                    .center()
                    .child(crate::ui::loading_state(
                        "spinner/courses",
                        self.session_progress_label(),
                    ))
            } else {
                let is_dmu = crate::instance::dmu();
                let message = signed_out_message(self.error.as_deref());
                let sign_in_label = if cfg!(target_os = "android") {
                    if is_dmu {
                        "Sign in with DMU SSO"
                    } else {
                        "Sign in with SSO"
                    }
                } else {
                    "Sign in with Browser"
                };
                let actions = if is_narrow {
                    col()
                        .w_full()
                        .max_w(280.0)
                        .gap(10.0)
                        .child(
                            button_accent("courses/sign-in", sign_in_label)
                                .w_full()
                                .justify_center()
                                .on_press(|s: &mut RustZone| s.start_browser_login(false)),
                        )
                        .child(
                            button("courses/paste-cookie", "Paste cookie")
                                .w_full()
                                .justify_center()
                                .on_press(|s: &mut RustZone| s.cookie_modal = true),
                        )
                } else {
                    row()
                        .gap(10.0)
                        .child(
                            button_accent("courses/sign-in", sign_in_label)
                                .on_press(|s: &mut RustZone| s.start_browser_login(false)),
                        )
                        .child(
                            button("courses/paste-cookie", "Paste cookie")
                                .on_press(|s: &mut RustZone| s.cookie_modal = true),
                        )
                };
                col()
                    .w_full()
                    .px(16.0)
                    .py(40.0)
                    .items_center()
                    .gap(16.0)
                    .child(icon("lock", 28.0, rgb(p.muted)))
                    .child(
                        el().w_full().max_w(420.0).child(
                            text(message)
                                .w_full()
                                .align(rune::Align::Center)
                                .font(font_ui(13.5, 400.0))
                                .color(rgb(p.muted))
                                .wrap(),
                        ),
                    )
                    .child(actions)
            }
        } else {
            let list_el = match self.state.course_view_mode {
                CourseViewMode::Grid => self.windowed_rows(
                    col().w_full().gap(if is_narrow { 10. } else { 16. }),
                    "dashboard/course-grid".into(),
                    (0..self.visible_courses_cache.len())
                        .step_by(card_cols)
                        .collect(),
                    240.,
                    |_, i, _| format!("dashboard/grid/{i}"),
                    move |s, _, &start| {
                        let mut r = row().w_full().gap(16.);
                        let Some(chunk) = s.visible_courses_cache.get(start..) else {
                            return el();
                        };
                        for c in chunk.iter().take(card_cols) {
                            r = r.child(s.course_card(c, is_narrow));
                        }
                        if card_cols == 2 && chunk.len() == 1 {
                            r = r.child(el().grow(1.).min_w(0.));
                        }
                        r
                    },
                ),
                CourseViewMode::List => self.windowed_rows(
                    col().w_full().gap(8.),
                    "dashboard/course-list".into(),
                    (0..self.visible_courses_cache.len()).collect(),
                    84.,
                    |_, i, _| format!("dashboard/list/{i}"),
                    |s, i, _| {
                        s.visible_courses_cache
                            .get(i)
                            .map_or_else(el, |c| s.course_list_row(c))
                    },
                ),
            };
            col()
                .w_full()
                .gap(12.0)
                .child(courses_header)
                .child(list_el)
        };

        // ── Course Content Panel (New / Recent / Pinned — flat rows, no nested cards) ──
        let files_tab = self.dashboard_files_tab;
        let files_tab_btn = |ix: usize, ic: &str, label: &str| {
            let active = files_tab == ix;
            let fg = if active {
                contrast_text(p.accent)
            } else {
                rgb(p.muted)
            };
            let tab = row()
                .key(format!("dash/files-tab/{ix}"))
                .px(if is_narrow { 6. } else { 9. })
                .py(if is_narrow { 9. } else { 4. })
                .items_center()
                .gap(5.0)
                .radius(r_pill())
                .continuous_corners()
                .fill(if active {
                    rgb(p.accent)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(if active {
                    rgb(p.accent)
                } else {
                    tint(p.foreground, 0x12)
                })
                .motion(motion::snappy())
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut RustZone| {
                    if s.dashboard_files_tab != ix {
                        s.dashboard_files_tab = ix;
                        s.dashboard_filter = None;
                        s.dashboard_page = 0;
                    }
                });
            let tab = if is_narrow {
                tab
            } else {
                tab.child(icon(ic, 12., fg))
            };
            let mut tab = tab.child(
                text(label)
                    .font(font_ui(11.5, if active { 600.0 } else { 500.0 }))
                    .color(fg),
            );
            if ix == 0 && derived.content_new > 0 {
                let count = derived.content_new;
                tab = tab
                    .help(format!("{count} unopened from the last two weeks"))
                    .child(
                        text(if count > 99 {
                            "99+".into()
                        } else {
                            count.to_string()
                        })
                        .font(font_ui(11.5, 700.0))
                        .color(if active { fg } else { rgb(p.accent) }),
                    );
            }
            motion::interactive(tab)
        };

        let mut files_list = col().w_full().gap(2.0);
        let today = local_day(now).unwrap_or_default();
        let mut group = String::new();
        for (ix, (cid, cname, item)) in derived.content_items.iter().enumerate() {
            let cid = *cid;
            let (tid, title, kind, topic, assessment) = match item {
                DashboardItem::Topic(t) => {
                    (t.topic_id, &t.title, t.kind(), Some(Arc::clone(t)), None)
                }
                DashboardItem::Assessment(d) => {
                    (d.id, &d.title, d.kind.label().to_owned(), None, Some(d))
                }
            };
            let kind = kind.as_str();
            let prefix = match files_tab {
                0 => "new",
                1 => "rec",
                _ => "pin",
            };
            // Only the New tab is in date order.
            let day = derived.content_dates[ix].and_then(local_day);
            if files_tab == 0 {
                let heading = day_group(day, today);
                if heading != group {
                    files_list = files_list.child(
                        group_heading(&heading)
                            .key(format!("dash/group/{heading}"))
                            .px(10.)
                            .pt(if ix == 0 { 0. } else { 12. })
                            .pb(4.),
                    );
                    group = heading;
                }
            }
            // Web pages would all get the browser's icon, so say what they are instead.
            let glyph = match &topic {
                Some(t) if kind == "LINK" && !t.is_locked && names_a_test(title) => {
                    icon("clipboard-check", 17., rgb(p.accent))
                }
                Some(t) if matches!(kind, "LINK" | "HTML" | "HTM") => {
                    let (glyph, color) = super::topic_icon_and_color(t, kind);
                    icon(glyph, 17., rgb(color))
                }
                Some(t) => self.topic_icon(t, kind, 28.).0,
                None => {
                    let (glyph, color) = kind_icon_and_color(kind);
                    icon(glyph, 17., rgb(color))
                }
            };
            let unread = topic.as_ref().is_some_and(|t| self.topic_unread(t));
            let done = files_tab == 0
                && topic
                    .as_ref()
                    .is_some_and(|t| t.is_completed() || self.state.is_topic_completed(t.topic_id));
            let mut glyph = el().size(28., 28.).shrink_by(0.).center().child(glyph);
            if unread {
                glyph = glyph.child(
                    el().key(format!("dash/unread/{ix}"))
                        .pin(Some(-2.), Some(-2.), None, None)
                        .size(10., 10.)
                        .radius(5.)
                        .fill(rgb(p.accent))
                        .border(2., rgb(p.panel))
                        .label("Not opened yet"),
                );
            }
            let is_file = topic.as_ref().is_some_and(|t| t.file());
            let action = assessment.map(|d| d.kind);
            let short = |date: &str| {
                let date = format_compact_due(date);
                date.split(',').next().unwrap_or(&date).to_owned()
            };
            let date = if let Some(d) = assessment {
                match (d.due_date.as_deref(), d.start_date.as_deref()) {
                    (Some(due), _) => Some(format!("Due {}", short(due))),
                    (None, Some(start)) => Some(short(start)),
                    _ => None,
                }
            } else if files_tab == 0 && day.is_some_and(|d| today - d > 1) {
                topic
                    .as_ref()
                    .and_then(|t| t.last_modified_date.as_deref())
                    .map(short)
            } else {
                None
            };

            // Touch has no hover, and the row's menu offers all of these.
            let hovers = !is_narrow;
            let row_button = |key: String, glyph: &str, hint: &str, color: Color| {
                motion::interactive(
                    el().key(key)
                        .role("button")
                        .label(hint)
                        .help(hint)
                        .size(28., 28.)
                        .center()
                        .radius(r_sm())
                        .focusable(true)
                        .hover_fill(tint(p.foreground, 0x16))
                        .cursor(Cursor::Pointer)
                        .child(icon(glyph, 14., color)),
                )
            };
            let quiet = tint(p.foreground, 0xb0);
            let mut buttons = row().items_center().gap(2.);
            let mut has_buttons = false;
            if files_tab != 2 && hovers && topic.is_some() {
                let pinned = self.state.is_topic_pinned(cid, tid);
                has_buttons = true;
                buttons = buttons.child(
                    row_button(
                        format!("dash/{prefix}-pin/{ix}"),
                        if pinned { "star_filled" } else { "star" },
                        if pinned { "Unpin" } else { "Pin" },
                        if pinned { rgb(p.yellow) } else { quiet },
                    )
                    .on_press(move |s: &mut RustZone| s.toggle_pin_topic_ui(cid, tid)),
                );
            }
            if let Some(file) = topic.as_ref().filter(|t| t.file() && !t.is_locked).cloned() {
                has_buttons = true;
                if hovers {
                    let file = Arc::clone(&file);
                    buttons = buttons.child(
                        row_button(
                            format!("dash/{prefix}-download/{ix}"),
                            "download",
                            "Download",
                            quiet,
                        )
                        .on_press(move |s: &mut RustZone| {
                            s.resource(Arc::clone(&file), false, false)
                        }),
                    );
                }
                buttons = buttons.child(
                    row_button(
                        format!("dash/{prefix}-yank/{ix}"),
                        "copy",
                        "Copy file to clipboard",
                        quiet,
                    )
                    .on_press(move |s: &mut RustZone| s.yank_topic_file(Arc::clone(&file))),
                );
            }
            let mut trailing = row().items_center().gap(6.).shrink_by(0.).min_h(28.);
            if let Some(date) = date {
                let date = caption(date);
                trailing = trailing.child(if hovers && has_buttons {
                    date.group_opacity(1., 0.)
                } else {
                    date
                });
            }
            if has_buttons && hovers {
                // Room for all three, so titles never run underneath.
                trailing = trailing.min_w(88.).justify_end();
                // Laid over the date, which steps aside while the row is hovered.
                trailing = trailing.child(
                    buttons
                        .justify_end()
                        .pin(Some(0.), Some(0.), Some(0.), None)
                        .group_opacity(0., 1.),
                );
            } else if has_buttons {
                trailing = trailing.child(buttons);
            }
            if files_tab == 2 {
                trailing = trailing.child(
                    row_button(
                        format!("dash/unpin/{ix}"),
                        "star_filled",
                        "Unpin",
                        rgb(p.yellow),
                    )
                    .on_press(move |s: &mut RustZone| s.toggle_pin_topic_ui(cid, tid)),
                );
            }
            let mut item_row = row().key(format!("dash/{prefix}-file/{ix}"));
            if let Some(t) = topic {
                item_row = item_row
                    .on_secondary_press_local(crate::context_menu::topic_handler(cid, t))
                    .has_popup(rune::HasPopup::Menu);
            }
            files_list = files_list.child(motion::interactive(
                item_row
                    .hover_group()
                    .w_full()
                    .px(10.)
                    .py(8.)
                    .items_center()
                    .gap(12.)
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| match action {
                        Some(DeadlineKind::Assignment) => s.open_assignment(cid, tid, None),
                        Some(DeadlineKind::Quiz) => s.open_quiz(cid, tid),
                        _ => s.open_course_topic(cid, tid),
                    })
                    .child(glyph)
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(3.)
                            .child(
                                text(display_file_title(title, kind, is_file))
                                    .font(font_ui(12.5, if unread { 650. } else { 500. }))
                                    .color(if done {
                                        tint(p.foreground, 0xa0)
                                    } else {
                                        rgb(p.foreground)
                                    })
                                    .truncate(),
                            )
                            .child(course_line(cname)),
                    )
                    .child(trailing),
            ));
        }
        let left = derived
            .content_total
            .saturating_sub(derived.content_items.len());
        if left > 0 || self.dashboard_page > 0 {
            let mut more = row().w_full().pt(8.).justify_center().gap(8.);
            if self.dashboard_page > 0 {
                more = more.child(
                    button("dash/less", "Show less")
                        .on_press(|s: &mut RustZone| s.dashboard_page = 0),
                );
            }
            if left > 0 {
                more = more.child(
                    button("dash/more", "Show more")
                        .help(format!("{left} more"))
                        .on_press(|s: &mut RustZone| s.dashboard_page += 1),
                );
            }
            files_list = files_list.child(more);
        }
        if derived.content_total == 0 {
            files_list = files_list.child(caption(match files_tab {
                0 => "No matching course content.",
                1 => "Course items you open will appear here.",
                _ => "Star an item in Content to pin it here.",
            }));
        }

        let header = row().w_full().items_center().justify_between();
        let header = if is_narrow {
            header.gap(4.)
        } else {
            header.gap(10.).flex_wrap()
        };
        let files_panel = col()
            .w_full()
            .padding(if is_narrow { 12. } else { 20. })
            .gap(14.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .child(
                header
                    .child(
                        super::lecturer::compact_dropdown_trigger(
                            "dash/filter",
                            "filter",
                            self.dashboard_filter
                                .as_deref()
                                .map(super::course::kind_label)
                                .unwrap_or(if viewport_w < 380. {
                                    "All"
                                } else {
                                    "All content"
                                }),
                            self.dashboard_filter_open,
                        )
                        .px(if is_narrow { 6. } else { 12. })
                        .gap(if is_narrow { 4. } else { 8. })
                        .min_w(0.)
                        .focusable(true)
                        .on_press(|s: &mut RustZone| {
                            s.dashboard_filter_open = !s.dashboard_filter_open
                        }),
                    )
                    .child(
                        row()
                            .items_center()
                            .shrink_by(0.)
                            .gap(if is_narrow { 2. } else { 4. })
                            .child(files_tab_btn(0, "file_text", "New"))
                            .child(files_tab_btn(1, "clock", "Recent"))
                            .child(files_tab_btn(2, "star", "Pinned")),
                    ),
            )
            .child(files_list);

        // ── Calendar + Deadlines & Marks panel ───────────────────────────────
        let cal_panel = self.mini_calendar_panel(
            now,
            upcoming_deadlines,
            recent_graded,
            &derived.open_quizzes,
            derived.upcoming_counts,
        );

        // ── Latest News panel ────────────────────────────────────────────────
        let mut news_list = col().w_full().gap(4.0);
        if recent_news.is_empty() {
            news_list = news_list.child(caption("No new announcements"));
        } else {
            for (ix, (cid, cname, item)) in recent_news.iter().take(5).enumerate() {
                let is_new = self.new_announcements.contains(&item.id);
                let date_str = item
                    .start_date
                    .as_deref()
                    .map(format_compact_due)
                    .map(|s| s.split(',').next().unwrap_or(&s).to_owned())
                    .unwrap_or_default();
                let (cid, id) = (*cid, item.id);
                news_list = news_list.child(motion::interactive(
                    row()
                        .key(format!("dash/news/{ix}"))
                        .w_full()
                        .px(8.0)
                        .py(7.0)
                        .items_center()
                        .justify_between()
                        .gap(10.0)
                        .radius(r_sm())
                        .hover_fill(rgb(p.raised))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| s.open_announcement(cid, id))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(3.0)
                                .child(
                                    text(item.title.as_str())
                                        .font(font_ui(12.5, if is_new { 650.0 } else { 500.0 }))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                )
                                .child(course_line(cname)),
                        )
                        .child(if is_new {
                            el().size(6.0, 6.0)
                                .shrink_by(0.0)
                                .radius(3.0)
                                .fill(rgb(p.accent))
                                .label("Unread")
                        } else {
                            el()
                        })
                        .child(caption(date_str)),
                ));
            }
        }

        let news_panel = col()
            .w_full()
            .padding(20.0)
            .gap(14.0)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(
                        row()
                            .items_center()
                            .gap(7.0)
                            .child(icon("bell", 14.5, rgb(p.blue)))
                            .child(
                                text("News")
                                    .font(font_ui(14.0, 700.0))
                                    .color(rgb(p.foreground)),
                            ),
                    )
                    .child(
                        icon_button("dash/all-news", "chevron", "View all announcements")
                            .on_press(|s: &mut RustZone| s.set_view(View::Announcements)),
                    ),
            )
            .child(news_list);

        // ── Responsive layout: 2-column on wide, clean stack on narrow/half ──
        let pad_x = if is_narrow {
            18.0
        } else if is_wide {
            32.0
        } else {
            24.0
        };

        let content = if is_wide {
            let avail_w = (viewport_w - pad_x * 2.0 - 20.0).max(600.0);
            let (left_w, _right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
                "split/dashboard",
                crate::layout::SplitterStyle::Gap,
                avail_w,
                self.state.dashboard_split,
                0.64,
                420.0,
                280.0,
                |s| s.state.dashboard_split,
                |s, r| s.state.dashboard_split = r,
            );
            row()
                .w_full()
                .items_stretch()
                .gap(10.0)
                .child(
                    col()
                        .w(left_w.round())
                        .shrink_by(0.0)
                        .min_w(0.0)
                        .gap(22.0)
                        .child(courses_section)
                        .child(files_panel),
                )
                .child(splitter)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(22.0)
                        .child(cal_panel)
                        .child(news_panel),
                )
        } else {
            col()
                .w_full()
                .gap(20.0)
                .child(courses_section)
                .child(if !is_narrow {
                    row()
                        .w_full()
                        .items_start()
                        .gap(18.0)
                        .child(col().grow(1.15).min_w(0.0).child(files_panel))
                        .child(col().grow(1.0).min_w(0.0).child(cal_panel))
                } else {
                    col().w_full().gap(18.0).child(cal_panel).child(files_panel)
                })
                .child(news_panel)
        };

        self.attach_pull_to_refresh(
            col()
                .key("scroll/courses")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(pad_x)
                        .pt(if is_narrow { 6.0 } else { 10.0 })
                        .pb(if is_narrow { 96.0 } else { 24.0 })
                        .child(content)
                        .child(spacer().h(20.0)),
                ),
        )
    }
}

#[cfg(test)]
mod recent_grade_layout_tests {
    use super::*;

    fn view(app: &RustZone, _: &mut rune::Cx<RustZone>) -> El {
        let grades: Vec<_> = ["45 / 50", "47/50", "9.5 / 10"].iter().enumerate().map(|(ix, score)| (
            101, "Course".into(), Deadline {
                id: ix as u64, course_id: 101, kind: DeadlineKind::Assignment, start_date: None, end_date: None,
                title: "Lab Journal for W02-P02 - The ArrayList and other long assessment names".into(),
                due_date: None, url: String::new(), submitted: Some(true), score: Some((*score).into()),
            },
        )).collect();
        app.mini_calendar_panel(now_unix_secs(), &[], &grades, &[], [0, 0])
    }

    #[test]
    fn dashboard_lists_only_work_still_to_do_and_opens_news() {
        let mut app = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/tmp/rustzone-due-next-test-no-cookie".into(),
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: false,
            },
            crate::cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        crate::demo_scene_content(&mut app);
        let _ = app.dashboard(1280.0);
        {
            let cache = app.dashboard_cache.borrow();
            let data = cache.as_ref().unwrap();
            let ids: Vec<_> = data.upcoming_deadlines.iter().map(|d| d.2.id).collect();
            // Not the submitted 9205 and 9206, nor the overdue 9207.
            assert_eq!(ids, [9201, 9202, 9203]);
            assert_eq!(data.upcoming_counts, [1, 2]);
            let news: Vec<_> = data.recent_news.iter().map(|n| n.2.id).collect();
            assert_eq!(news, [9301]);
        }
        app.open_announcement(101, 9301);
        assert!(app.reader.is_some() && !app.new_announcements.contains(&9301));
    }

    #[test]
    fn content_groups_follow_calendar_days_and_weeks() {
        // Thursday 24 December 2026.
        let today = crate::api::parse_iso_unix("2026-12-24T12:00:00Z").unwrap() / 86_400;
        for (ago, heading) in [
            (-1, "Upcoming"),
            (0, "Today"),
            (1, "Yesterday"),
            (3, "This week"),
            (4, "Last week"),
            (10, "Last week"),
            (11, "December"),
            (30, "November"),
            (400, "November 2025"),
        ] {
            assert_eq!(day_group(Some(today - ago), today), heading, "{ago}");
        }
        assert_eq!(day_group(None, today), "No date");
        assert!(names_a_test("Mock Phase Test 1") && !names_a_test("Latest contest news"));
    }

    #[test]
    fn recent_grade_scores_fit_their_badges_without_overlapping_titles() {
        for width in [280.0, 390.0, 450.0] {
            for font_size in [14.0, 22.0] {
                let mut app = RustZone::from_state(
                    crate::cli::CliOptions {
                        cookie: "/tmp/rustzone-recent-grades-test-no-cookie".into(),
                        initial_course: None,
                        initial_page: None,
                        benchmark: false,
                        scroll_check: false,
                        onboarding: false,
                    },
                    crate::cache::AppState {
                        onboarded: true,
                        ..Default::default()
                    },
                );
                crate::demo_scene_populate(&mut app);
                let mut theme = (*palette()).clone();
                theme.font_size = font_size;
                crate::theme::apply(theme);
                let mut rt =
                    rune::Runtime::new(app, view, (width, 900.0), rune::Env::new(true, 1.0));
                rt.frame(0.0);
                for ix in 0..3 {
                    let bounds = |suffix: &str| {
                        rt.elements()
                            .iter()
                            .find(|e| {
                                e.key.as_deref() == Some(format!("dash/mark/{ix}{suffix}").as_str())
                            })
                            .unwrap()
                            .rect
                    };
                    let row = bounds("");
                    let title = bounds("/title");
                    let badge = bounds("/badge");
                    let score = bounds("/score");
                    assert!(
                        title[0] + title[2] + 9.9 <= badge[0],
                        "title overlaps badge: {title:?} {badge:?}"
                    );
                    assert!(
                        score[0] >= badge[0] && score[0] + score[2] <= badge[0] + badge[2] + 0.1,
                        "score overflows badge: {score:?} {badge:?}"
                    );
                    assert!(badge[0] + badge[2] <= row[0] + row[2] - 7.9);
                }
            }
        }
    }
}

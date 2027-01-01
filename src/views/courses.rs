//! Clean, calm responsive student dashboard:
//! - Courses (with grade average badge, progress, and quick tab icons)
//! - Course content panel (New / Recent / Pinned tabs with 1-click yank)
//! - Calendar + Upcoming Deadlines & Recent Marks
//! - Latest News
use crate::{
    CalendarFor, CourseTab, DashboardItem, RustZone, View,
    api::{
        Course, Deadline, DeadlineKind, DeadlineUrgency, Module, Topic, now_unix_secs,
        today_local_ymd,
    },
    motion,
    theme::palette,
    ui::{
        button, button_accent, caption, card_shadow, contrast_text, divider_color, divider_subtle,
        font_mono, font_ui, icon, icon_button, pill, r_lg, r_md, r_pill, r_sm, rgb, scroll_spec,
        tint,
    },
    views::{
        course::file_stripe, display_file_title, feeds::format_compact_due, kind_icon_and_color,
    },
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
    Some(crate::api::local_day(ts))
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
            let (year, month, _) = crate::api::civil_from_days(day);
            let month = month_name(month as u32);
            if year == crate::api::civil_from_days(today).0 {
                month.into()
            } else {
                format!("{month} {year:04}")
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

/// The course under a piece of work, after an icon for what kind of work it is.
pub(super) fn work_line(glyph: &str, kind: &str, course: &str) -> El {
    row()
        .w_full()
        .min_w(0.0)
        .items_center()
        .gap(6.0)
        .child(el().shrink_by(0.0).help(kind).child(icon(
            glyph,
            13.0,
            tint(palette().foreground, 0x90),
        )))
        .child(course_line(course))
}

pub(super) fn group_heading(label: &str) -> El {
    text(label)
        .font(font_ui(11.5, 600.))
        .color(tint(palette().foreground, 0x90))
}

/// As wide as a row's icon tile, so titles and rows start their text on one line.
fn lead_icon(glyph: &str, size: f32, color: Color) -> El {
    el().size(32.0, 32.0)
        .shrink_by(0.0)
        .center()
        .child(icon(glyph, size, color))
}

/// What a dashboard list holds, in large type over its rows.
pub(super) fn panel_title(glyph: &str, color: u32, label: &str) -> El {
    row()
        .w_full()
        .pl(8.0)
        .min_h(34.0)
        .items_center()
        .gap(12.0)
        .child(lead_icon(glyph, 18.0, rgb(color)))
        .child(
            text(label)
                .font(font_ui(16.0, 700.0))
                .color(rgb(palette().foreground))
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        )
}

/// The space above a main page's title, the same on each so it stays put between them.
pub(super) const PAGE_TOP: f32 = 14.0;

/// A main page's title, as tall as the controls beside it on any of them.
pub(super) fn page_title(label: &str) -> El {
    row().min_h(34.0).items_center().child(
        text(label)
            .font(font_ui(22.0, 700.0))
            .color(rgb(palette().foreground)),
    )
}

/// The space between dashboard and deadline cards, the same both ways.
pub(super) const CARD_GAP: f32 = 16.0;

/// A faint band across the top of a card, which sets its heading apart from what's under it.
pub(super) fn card_band(heading: El) -> El {
    heading
        .fill(tint(palette().foreground, 0x07))
        .border_sides([0.0, 0.0, 1.0, 0.0], divider_subtle())
}

/// A dashboard or deadlines card: one section, its heading over its rows. The rows add their own side padding,
/// which their hover fill needs.
pub(super) fn section_card(heading: El, rows: Vec<El>) -> El {
    section_card_inset(heading, rows, 12.0)
}

/// [`section_card`] with its own side padding.
fn section_card_inset(heading: El, rows: Vec<El>, side: f32) -> El {
    let card = col()
        .w_full()
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(palette().panel))
        .border(1.0, divider_color());
    let heading = col()
        .w_full()
        .min_h(44.0)
        .px(side)
        .py(6.0)
        .justify_center()
        .child(heading);
    if rows.is_empty() {
        // Nothing under the heading to set it apart from.
        return card.child(heading.py(12.0));
    }
    // Rounded itself, as clipping the card would lose clicks on a list that just grew.
    let band = card_band(heading)
        .corners([r_lg(), r_lg(), 0.0, 0.0])
        .continuous_corners();
    card.child(band).child(
        col()
            .w_full()
            .px(side)
            .pt(10.0)
            .pb(12.0)
            .gap(4.0)
            .children(rows),
    )
}

/// A score as marked: the marks earned stand out from the marks available.
pub(crate) fn grade_mark(key: &str, score: &str, color: u32) -> El {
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
            .and_then(|grades| self.course_result(course_id, grades))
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

    /// Marks a file that changed since it was last opened.
    pub(super) fn updated_mark(&self, topic: &Topic) -> Option<El> {
        self.state.file_updated(topic).then(|| {
            el().key(format!("updated/{}", topic.topic_id))
                .shrink_by(0.)
                .label("Updated since you opened it")
                .help("Updated since you opened it")
                .child(icon("edit", 14., rgb(palette().accent)))
        })
    }

    /// A module whose course has not opened: a course card with nothing to press.
    fn upcoming_card(&self, module: &Course, ix: usize, is_narrow: bool) -> El {
        let p = palette();
        let (width, height) = if is_narrow { (60., 60.) } else { (104., 64.) };
        let thumb = self.course_thumb(module.id, width, height).opacity(0.7);
        let status = row()
            .items_center()
            .gap(5.)
            .child(icon("clock", 13., rgb(p.muted)))
            .child(
                text("Not open yet")
                    .font(font_ui(12., 500.))
                    .color(rgb(p.muted)),
            );
        let title = text(module.title())
            .min_w(0.)
            .color(tint(p.foreground, 0xb0))
            .wrap()
            .max_lines(2);
        let bar = |height: f32| {
            el().w_full()
                .h(height)
                .radius(2.)
                .fill(tint(p.foreground, 0x12))
        };
        let card = col()
            .key(format!("dash/upcoming/{ix}"))
            .grow(1.)
            .min_w(0.)
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel));
        if is_narrow {
            card.w_full()
                .padding(14.)
                .gap(12.)
                .border(1., divider_subtle())
                .child(
                    row().w_full().items_center().gap(12.).child(thumb).child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(6.)
                            .child(title.font(font_ui(14.5, 600.)))
                            .child(status),
                    ),
                )
                .child(bar(4.))
        } else {
            let (rim_top, rim_bot) = crate::ui::rim_colors();
            card.padding(12.)
                .gap(10.)
                .justify_between()
                .border_gradient(1., rim_top, rim_bot)
                .box_shadow(card_shadow())
                .child(
                    row().w_full().items_center().gap(12.).child(thumb).child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .gap(2.)
                            .child(title.font(font_ui(14., 600.)))
                            .child(
                                text(module.label())
                                    .font(font_ui(11., 400.))
                                    .color(rgb(p.muted))
                                    .truncate(),
                            ),
                    ),
                )
                .child(
                    col()
                        .w_full()
                        .gap(8.)
                        .child(bar(3.))
                        .child(row().h(26.).items_center().child(status)),
                )
        }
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
            .child(icon(
                if self.is_organization(id) {
                    "news"
                } else {
                    "book"
                },
                (height * 0.375).max(16.0),
                rgb(color),
            ))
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
                    s.send_pins();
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
            let deadline = &index.records(cid)[ix];
            if course.is_some() && self.deadline_status(cid, deadline).1.is_some() {
                p.green
            } else {
                deadline_color(deadline)
            }
        };
        let selected_day_in_month =
            selected.and_then(|(sy, sm, sd)| (sy == year && sm == month).then_some(sd));

        // The course sidebar is short on height; its cells already space the numbers out.
        let mut cal_grid = col().w_full().gap(if course.is_some() { 0.0 } else { 3.0 });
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
                            .map(|&(cid, _, ix)| index.records(cid)[ix].title.as_str())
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
                                col()
                                    .size(36.0, 36.0)
                                    .center()
                                    .gap(2.0)
                                    .radius(r_sm())
                                    .continuous_corners()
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
                                    // Balances the dot, so the number stays centred.
                                    .child(el().size(4.0, 4.0))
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
                                            } else if (year, month, day)
                                                < (today_y, today_m, today_d)
                                            {
                                                tint(p.foreground, 0x88)
                                            } else {
                                                rgb(p.foreground)
                                            }),
                                    )
                                    .child(el().size(4.0, 4.0).radius(2.0).fill(match dot {
                                        // Its own colour could vanish into today's fill.
                                        Some(_) if is_today => contrast_text(p.accent),
                                        Some(color) => rgb(color),
                                        None => Color::TRANSPARENT,
                                    })),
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

        // Every list in the panel shares this row: the course's picture, the work
        // over its course, and how it stands.
        let list_row = |key: String, cid: u64, cname: &str, d: &Deadline, tip: String, end: El| {
            let (glyph, kind) = match d.kind {
                DeadlineKind::Quiz => ("clipboard-check", "Quiz"),
                DeadlineKind::Assignment => ("file_text", "Assignment"),
                DeadlineKind::Event => ("calendar", "Event"),
            };
            motion::interactive(
                row()
                    .key(key.as_str())
                    .w_full()
                    .px(8.0)
                    .py(6.0)
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .help(tip)
                    .on_secondary_press_local(crate::context_menu::deadline_handler(cid, d))
                    .has_popup(rune::HasPopup::Menu)
                    .on_press(Self::deadline_action(cid, d))
                    .child(self.course_thumb(cid, 52.0, 36.0))
                    .child(
                        col()
                            .key(format!("{key}/title"))
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(d.title.as_str())
                                    .font(font_ui(13.0, 500.0))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            )
                            .child(work_line(glyph, kind, cname)),
                    )
                    .child(row().key(format!("{key}/badge")).shrink_by(0.0).child(end)),
            )
        };
        let status_icon = |glyph: &str, color: u32, label: &str| {
            // The margin takes up the glyph's own blank edge, lining it up with the marks.
            el().size(17.0, 22.0)
                .center()
                .mr(-2.0)
                .label(label)
                .help(label)
                .child(icon(glyph, 17.0, rgb(color)))
        };

        // Helper to build a clickable deadline row
        let make_dl_row = |key: String, cid: u64, cname: &str, d: &Deadline| {
            let (submitted, score) = self.deadline_status(cid, d);
            let due = d.due_date.as_deref();
            let left = due.and_then(crate::api::parse_iso_unix).map(|at| at - now);
            let due_txt = due.map(format_compact_due).unwrap_or_default();
            let status = if let Some(score) = &score {
                grade_mark(&key, score, p.green)
            } else if submitted == Some(true) {
                status_icon("send", p.green, "Submitted")
            } else {
                match left {
                    Some(left) if left > 0 => text(match left {
                        172_800.. => format!("{}d", left / 86_400),
                        3_600.. => format!("{}h", left / 3_600),
                        _ => format!("{}m", (left / 60).max(1)),
                    })
                    .label(format!("{} left", super::assignment::duration_label(left)))
                    .font(font_ui(16.0, 700.0))
                    .color(if left < 86_400 {
                        rgb(p.red)
                    } else if left < 3 * 86_400 {
                        rgb(p.yellow)
                    } else {
                        rgb(p.foreground)
                    }),
                    None if d.is_open_quiz(now) => status_icon("play", p.accent, "Open"),
                    None if d.has_closed(now) => status_icon("lock", p.muted, "Closed"),
                    None => status_icon("clock", p.muted, "Not open yet"),
                    _ if submitted == Some(false) => status_icon("missed", p.red, "Overdue"),
                    _ => status_icon("clock", p.muted, "Past"),
                }
            };
            let tip = match &score {
                Some(score) => format!("{}\n{cname}\n{score}", d.title),
                None if due.is_none() => format!("{}\n{cname}", d.title),
                None => format!("{}\n{cname}\nDue {due_txt}", d.title),
            };
            list_row(key, cid, cname, d, tip, status)
        };

        let mut cards: Vec<El> = Vec::new();
        let mut rows: Vec<El> = Vec::new();
        if let Some((sy, sm, sd)) = self.cal_selected_day {
            // Selected-day detail view
            let is_sel_today = sy == today_y && sm == today_m && sd == today_d;
            let day_label = format!("{sd} {}", month_name(sm));
            let mut sel_hdr = panel_title("calendar", p.accent, &day_label);
            if is_sel_today {
                sel_hdr = sel_hdr.child(pill("Today", p.accent).shrink_by(0.0));
            }
            let sel_hdr = sel_hdr.child(
                icon_button("dash/cal-clear-day", "close", "Show overview")
                    .mr(-4.0)
                    .on_press(|s: &mut RustZone| s.cal_selected_day = None),
            );
            let selected_items = index
                .calendar
                .get(&format!("{sy:04}-{sm:02}-"))
                .and_then(|m| m.days.get(&sd))
                .map(Vec::as_slice)
                .unwrap_or_default();
            if selected_items.is_empty() {
                rows.push(
                    row()
                        .w_full()
                        .px(8.0)
                        .items_center()
                        .gap(12.0)
                        .child(lead_icon("calendar", 17.0, rgb(p.muted)))
                        .child(caption(format!("Nothing due on {day_label}"))),
                );
            } else {
                for (ix, (cid, pos, di)) in selected_items.iter().enumerate() {
                    let cname = self.courses[*pos].title();
                    let d = &index.records(*cid)[*di];
                    rows.push(
                        make_dl_row(format!("dash/cal-sel/{sy}-{sm}-{sd}/{ix}"), *cid, cname, d)
                            .fill(file_stripe(ix)),
                    );
                }
            }
            cards.push(section_card(sel_hdr, rows));
        } else if self.cal_month_offset != 0 {
            // Browsing another month without a specific day selected: show that month's deadlines
            if month_deadlines.is_empty() {
                rows.push(
                    row()
                        .w_full()
                        .px(8.0)
                        .items_center()
                        .gap(12.0)
                        .child(lead_icon("calendar", 17.0, rgb(p.muted)))
                        .child(caption(format!(
                            "No deadlines in {} {year}",
                            month_name(month)
                        ))),
                );
            } else {
                for (ix, (cid, pos, di)) in month_deadlines.iter().enumerate() {
                    let cname = self.courses[*pos].title();
                    let d = &index.records(*cid)[*di];
                    rows.push(
                        make_dl_row(format!("dash/cal-mo/{year}-{month}/{ix}"), *cid, cname, d)
                            .fill(file_stripe(ix)),
                    );
                }
            }
            let heading = panel_title("clock", p.accent, "Deadlines");
            cards.push(section_card(heading, rows));
        } else {
            let clear = upcoming_deadlines.is_empty();
            let mut heading = if clear {
                panel_title("cap", p.green, "All caught up")
            } else {
                panel_title("clock", p.accent, "Due next")
            };
            if clear || done > 0 {
                let hint = if done > 0 {
                    format!("{done} submitted")
                } else {
                    "View submitted work".to_owned()
                };
                heading = heading.child(
                    icon_button(
                        "dash/cal-done",
                        if clear { "chevron" } else { "send" },
                        &hint,
                    )
                    .mr(if more == 0 { -6.0 } else { 0.0 })
                    .on_press_tx(|s: &mut RustZone, tx: &mut rune::Tx| {
                        s.show_done_deadlines = true;
                        s.show_deadlines();
                        tx.scroll_center("dl/toggle-done");
                    }),
                );
            }
            if more > 0 {
                heading = heading.child(
                    icon_button("dash/cal-more", "chevron", &format!("{more} more"))
                        .mr(-6.0)
                        .on_press(|s: &mut RustZone| s.show_deadlines()),
                );
            }
            for (ix, (cid, cname, d)) in upcoming_deadlines.iter().enumerate() {
                rows.push(
                    make_dl_row(format!("dash/cal-dl/{ix}"), *cid, cname, d).fill(file_stripe(ix)),
                );
            }
            cards.push(section_card(heading, rows));
            if !open_quizzes.is_empty() {
                let mut rows = Vec::new();
                let mut heading = panel_title("clipboard-check", p.accent, "Quizzes");
                if open_quizzes.len() > 3 {
                    heading = heading.child(
                        icon_button(
                            "dash/quizzes-more",
                            "chevron",
                            &format!("{} more", open_quizzes.len() - 3),
                        )
                        .mr(-6.0)
                        .on_press(|s: &mut RustZone| s.show_deadlines()),
                    );
                }
                for (ix, (cid, cname, d)) in open_quizzes.iter().take(3).enumerate() {
                    let (submitted, score) = self.deadline_status(*cid, d);
                    let taken = submitted == Some(true) || score.is_some();
                    let status = if taken {
                        status_icon("refresh", p.green, "Taken, open to retake")
                    } else {
                        status_icon("play", p.accent, "Open")
                    };
                    rows.push(
                        list_row(
                            format!("dash/quiz/{ix}"),
                            *cid,
                            cname,
                            d,
                            format!("{}\n{cname}", d.title),
                            status,
                        )
                        .fill(file_stripe(ix)),
                    );
                }
                cards.push(section_card(heading, rows));
            }
            if !recent_graded.is_empty() {
                let heading = panel_title("grade", p.green, "Marks").child(
                    icon_button("dash/marks-all", "chevron", "View all grades")
                        .mr(-6.0)
                        .on_press(|s: &mut RustZone| s.set_view(View::Grades)),
                );
                let mut rows = Vec::new();
                for (ix, (cid, cname, d)) in recent_graded.iter().enumerate() {
                    let score = d.score.as_deref().unwrap_or_default();
                    let key = format!("dash/mark/{ix}");
                    let mark = grade_mark(&key, score, p.green);
                    rows.push(
                        list_row(
                            key,
                            *cid,
                            cname,
                            d,
                            format!("{}\n{cname}\n{score}", d.title),
                            mark,
                        )
                        .fill(file_stripe(ix)),
                    );
                }
                cards.push(section_card(heading, rows));
            }
        }

        let last_has_rows = self.cal_month_offset != 0
            || self.cal_selected_day.is_some()
            || !(upcoming_deadlines.is_empty()
                && open_quizzes.is_empty()
                && recent_graded.is_empty());

        // The last slot changes while browsing, so the arrows stay under the pointer.
        let last = if self.cal_month_offset == 0 {
            icon_button("dash/all-deadlines", "list", "View all deadlines")
                .on_press(|s: &mut RustZone| s.set_view(View::Deadlines))
        } else {
            icon_button("dash/cal-today", "calendar", "This month").on_press(|s: &mut RustZone| {
                s.cal_month_offset = 0;
                s.cal_selected_day = None;
            })
        };
        let nav_controls = row()
            .items_center()
            .gap(2.0)
            .child(
                icon_button("dash/cal-prev", "chevron-left", "Previous month")
                    .on_press(|s: &mut RustZone| s.cal_month_offset -= 1),
            )
            .child(
                icon_button("dash/cal-next", "chevron", "Next month")
                    .on_press(|s: &mut RustZone| s.cal_month_offset += 1),
            )
            .child(last.mr(-3.0));

        let header = row()
            .w_full()
            .items_center()
            .justify_between()
            .gap(8.0)
            .child(motion::interactive(
                row()
                    .key("dash/cal-title")
                    .items_center()
                    .gap(12.0)
                    .pl(8.0)
                    .min_w(0.0)
                    .shrink()
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .help("View all deadlines")
                    .on_press(|s: &mut RustZone| s.set_view(View::Deadlines))
                    .child(lead_icon("calendar", 18.0, rgb(p.accent)))
                    .child(
                        text(if self.cal_month_offset == 0 {
                            month_name(month).to_owned()
                        } else {
                            format!("{} {year}", &month_name(month)[..3])
                        })
                        .font(font_ui(16.0, 700.0))
                        .color(rgb(p.foreground))
                        .min_w(0.0)
                        .truncate(),
                    ),
            ))
            .child(nav_controls.shrink_by(0.0));
        // The last list reaches down to the bottom of the column beside it.
        let filled = cards.len().checked_sub(1).filter(|_| last_has_rows);
        col()
            .w_full()
            .gap(CARD_GAP)
            .child(section_card(header, vec![cal_grid]))
            .children(cards.into_iter().enumerate().map(|(ix, card)| {
                if Some(ix) == filled {
                    card.grow(1.0)
                } else {
                    card
                }
            }))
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
                for (cid, list) in index.course_records() {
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
                        for d in index.records(c.id) {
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
                            let ts = index.assessment_date(*cid, d);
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
                                        .course(cid)?
                                        .standalone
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
                    } else if self.dashboard_files_tab == 3 {
                        for item in &self.account.completed {
                            push_topic(item.course, item.topic);
                        }
                    } else {
                        for &(cid, tid) in &self.state.pinned_topics {
                            push_topic(cid, tid);
                        }
                    }
                }
                let done_at: std::collections::HashMap<(u64, u64), i64> =
                    if self.dashboard_files_tab == 3 {
                        let done = self.account.completed.iter();
                        done.map(|c| ((c.course, c.topic), c.at)).collect()
                    } else {
                        Default::default()
                    };
                let content_total = entries.len();
                let shown = FIRST_ROWS + self.dashboard_page * MORE_ROWS;
                let mut content_dates = Vec::new();
                let content_items: Vec<_> = entries
                    .into_iter()
                    .take(shown)
                    .map(|(cid, name, source)| {
                        content_dates.push(match source {
                            Source::Topic(t) if self.dashboard_files_tab == 3 => {
                                done_at.get(&(cid, t.topic_id)).copied()
                            }
                            Source::Topic(t) => t
                                .last_modified_date
                                .as_deref()
                                .and_then(crate::api::parse_iso_unix),
                            Source::Assessment(d) => index.assessment_date(cid, d),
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
                for c in active_courses
                    .iter()
                    .copied()
                    .chain(&self.account.organization)
                {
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
                        .child(sort_btn),
                )
        } else {
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(page_title("Courses"))
                .child(
                    row()
                        .items_center()
                        .gap(6.0)
                        .child(year_bar)
                        .child(sort_btn),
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
            // Modules that are coming up fill the grid after the courses.
            let upcoming = self.upcoming_modules();
            let cards = self.visible_courses_cache.len() + upcoming.len();
            let list_el = self.windowed_rows(
                col().w_full().gap(if is_narrow { 10. } else { 16. }),
                "dashboard/course-grid".into(),
                (0..cards).step_by(card_cols).collect(),
                240.,
                |_, i, _| format!("dashboard/grid/{i}"),
                move |s, _, &start| {
                    let mut r = row().w_full().gap(16.);
                    let courses = &s.visible_courses_cache;
                    for ix in start..start + card_cols {
                        let coming = ix.checked_sub(courses.len());
                        r = r.child(if let Some(course) = courses.get(ix) {
                            s.course_card(course, is_narrow)
                        } else if let Some((ix, module)) =
                            coming.and_then(|ix| Some((ix, upcoming.get(ix)?)))
                        {
                            s.upcoming_card(module, ix, is_narrow)
                        } else {
                            // Padded like a card, or the one beside it would be wider.
                            el().grow(1.).min_w(0.).px(12.)
                        });
                    }
                    r
                },
            );
            col()
                .w_full()
                .gap(if is_narrow { 12.0 } else { 18.0 })
                .child(courses_header)
                .child(list_el)
        };

        // ── Course Content Panel (New / Recent / Pinned — flat rows, no nested cards) ──
        let files_tab = self.dashboard_files_tab;
        let pad_x = if is_narrow { 18.0 } else { 32.0 };
        let split = is_wide.then(|| {
            let avail_w = (viewport_w - pad_x * 2.0 - 20.0).max(600.0);
            let (left_w, _, splitter) = crate::layout::two_pane_horizontal_splitter(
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
            (left_w, splitter)
        });
        let is_phone = viewport_w < 480.;
        let panel_w = match &split {
            Some((left_w, _)) => *left_w,
            None if is_narrow => viewport_w - pad_x * 2.,
            None => (viewport_w - pad_x * 2. - CARD_GAP) / 2.,
        };
        // Without room to name every tab beside the filter, only the open one is named.
        let is_compact = is_phone || (!is_narrow && panel_w < crate::ui::fs(510.));
        let is_tight = is_phone || (!is_narrow && panel_w < crate::ui::fs(400.));
        let files_tab_btn = |ix: usize, ic: &str, label: &str| {
            let active = files_tab == ix;
            let fg = if active {
                contrast_text(p.accent)
            } else {
                rgb(p.muted)
            };
            let tab = row()
                .key(format!("dash/files-tab/{ix}"))
                .label(label)
                .px(if !is_narrow {
                    9.
                } else if !active && is_compact {
                    10.
                } else {
                    6.
                })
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
            // A phone only has room to name the open tab.
            let mut tab = if is_compact && !active {
                tab.help(label).child(icon(ic, 15., fg))
            } else {
                tab.children((!is_narrow && !is_tight).then(|| icon(ic, 12., fg)))
                    .child(
                        text(label)
                            .font(font_ui(11.5, if active { 600.0 } else { 500.0 }))
                            .color(fg),
                    )
            };
            if ix == 0 && derived.content_new > 0 {
                let count = derived.content_new;
                tab = tab.help(format!("{count} unopened from the last two weeks"));
                // The open tab marks each unopened item itself.
                if !active {
                    tab = tab.child(el().size(6.0, 6.0).radius(3.0).fill(rgb(p.accent)));
                }
            }
            motion::interactive(tab)
        };

        let mut files_list = col().w_full().gap(2.0);
        let today = local_day(now).unwrap_or_default();
        let mut group = String::new();
        // Where the group starts, as its rows alternate from there.
        let mut group_start = 0;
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
                3 => "done",
                _ => "pin",
            };
            // The New and Done tabs are in date order.
            let day = derived.content_dates[ix].and_then(local_day);
            if matches!(files_tab, 0 | 3) {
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
                    group_start = ix;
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
            let updated = topic.as_ref().and_then(|t| self.updated_mark(t));
            let done = files_tab == 0
                && updated.is_none()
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
            } else if files_tab == 3 && day.is_some_and(|d| today - d > 1) {
                derived.content_dates[ix].map(|at| short(&crate::api::utc_iso(at)))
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
            let trailing = row().items_center().gap(6.).shrink_by(0.).min_h(28.);
            let mut trailing = trailing.children(updated);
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
            } else if let Some(d) = assessment {
                item_row = item_row
                    .on_secondary_press_local(crate::context_menu::deadline_handler(cid, d))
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
                    .fill(file_stripe(ix - group_start))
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
                3 => "Course items you complete will appear here.",
                _ => "Star an item in Content to pin it here.",
            }));
        }

        let header = row()
            .key("dash/content-head")
            .w_full()
            .px(10.)
            .items_center()
            .justify_between();
        let header = if is_narrow {
            header.gap(4.)
        } else {
            header.gap(10.)
        };
        let header = header
            .child(
                super::lecturer::compact_dropdown_trigger(
                    "dash/filter",
                    "filter",
                    self.dashboard_filter
                        .as_deref()
                        .map(super::course::kind_label)
                        .unwrap_or(if is_tight { "All" } else { "All content" }),
                    self.dashboard_filter_open,
                )
                .px(if is_narrow || is_tight { 6. } else { 12. })
                .gap(if is_narrow || is_tight { 4. } else { 8. })
                .min_w(0.)
                .focusable(true)
                .on_press(|s: &mut RustZone| s.dashboard_filter_open = !s.dashboard_filter_open),
            )
            .child(
                row()
                    .items_center()
                    .shrink_by(0.)
                    .gap(if is_narrow { 2. } else { 4. })
                    .child(files_tab_btn(0, "file_text", "New"))
                    .child(files_tab_btn(1, "clock", "Recent"))
                    .child(files_tab_btn(2, "star", "Pinned"))
                    .child(files_tab_btn(3, "clipboard-check", "Done")),
            );
        let files_panel =
            section_card_inset(header, vec![files_list], if is_narrow { 2. } else { 10. });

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
            news_list = news_list.child(
                row()
                    .px(8.0)
                    .items_center()
                    .gap(12.0)
                    .child(lead_icon("bell", 17.0, rgb(p.muted)))
                    .child(caption("No new announcements")),
            );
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
                        .gap(12.0)
                        .radius(r_sm())
                        .fill(file_stripe(ix))
                        .hover_fill(rgb(p.raised))
                        .cursor(Cursor::Pointer)
                        .on_secondary_press_local(crate::context_menu::news_handler(cid, id))
                        .has_popup(rune::HasPopup::Menu)
                        .on_press(move |s: &mut RustZone| s.open_announcement(cid, id))
                        .child(self.course_thumb(cid, 52.0, 36.0))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(item.title.as_str())
                                        .font(font_ui(13.0, if is_new { 650.0 } else { 500.0 }))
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

        let heading = panel_title("news", p.accent, "News").child(
            icon_button("dash/all-news", "chevron", "View all announcements")
                .mr(-6.0)
                .on_press(|s: &mut RustZone| s.set_view(View::Announcements)),
        );
        let news_panel = section_card(heading, vec![news_list]);

        // ── Responsive layout: 2-column on wide, clean stack on narrow/half ──
        let content = if let Some((left_w, splitter)) = split {
            row()
                .w_full()
                .items_stretch()
                .gap(10.0)
                .child(
                    col()
                        .w(left_w.round())
                        .shrink_by(0.0)
                        .min_w(0.0)
                        .gap(CARD_GAP)
                        .child(courses_section)
                        .child(files_panel),
                )
                .child(splitter)
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(CARD_GAP)
                        .child(cal_panel)
                        .child(news_panel),
                )
        } else {
            col()
                .w_full()
                .gap(CARD_GAP)
                .child(courses_section)
                .child(if !is_narrow {
                    row()
                        .w_full()
                        .items_stretch()
                        // The course cards above split the same way.
                        .gap(CARD_GAP)
                        .child(
                            col()
                                .w(0.0)
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(CARD_GAP)
                                .child(files_panel)
                                .child(news_panel.grow(1.0)),
                        )
                        .child(col().w(0.0).grow(1.0).min_w(0.0).child(cal_panel.grow(1.0)))
                } else {
                    col()
                        .w_full()
                        .gap(CARD_GAP)
                        .child(cal_panel)
                        .child(files_panel)
                        .child(news_panel)
                })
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
                        .pt(if is_narrow { 6.0 } else { PAGE_TOP })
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

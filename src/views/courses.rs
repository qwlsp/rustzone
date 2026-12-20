//! Clean, calm responsive student dashboard:
//! - Courses (with grade average badge, progress, and quick tab icons)
//! - Course content panel (New / Recent / Pinned tabs with 1-click yank)
//! - Calendar + Upcoming Deadlines & Recent Marks
//! - Latest News
use crate::{
    CourseTab, DashboardItem, RustZone, View,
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
    views::{
        display_file_title,
        feeds::{format_compact_due, format_relative_countdown},
        kind_icon_and_color,
    },
};
use rune::{Color, Cursor, El, SurfaceFit, col, el, row, spacer, text};
use std::sync::Arc;

const PAGE_SIZE: usize = 7;

fn content_pager(page: usize, total: usize, compact: bool) -> El {
    let p = palette();
    let pages = total.div_ceil(PAGE_SIZE);
    let last = pages - 1;
    let side = if compact { 30. } else { 32. };
    let cell = || {
        el().size(side, side)
            .min_w(0.)
            .center()
            .radius(r_sm())
            .continuous_corners()
    };
    let arrow = |key: &str, glyph: &str, label: &str, target: Option<usize>| {
        if let Some(target) = target {
            motion::interactive(
                cell()
                    .key(key)
                    .role("button")
                    .label(label)
                    .help(label)
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .hover_fill(rgb(p.raised))
                    .on_press(move |s: &mut RustZone| s.dashboard_page = target)
                    .child(icon(glyph, 14., rgb(p.foreground))),
            )
        } else {
            cell().child(icon(glyph, 14., tint(p.foreground, 0x38)))
        }
    };
    let mut strip = row()
        .key("dash/pager")
        .items_center()
        .gap(2.)
        .padding(3.)
        .min_w(0.)
        .radius(r_md())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1., divider_subtle())
        .child(arrow(
            "dash/prev",
            "chevron-left",
            "Previous page",
            page.checked_sub(1),
        ));

    // Keep both ends reachable and the arrows stationary as the window moves.
    let slots = if compact { 5 } else { 7 };
    let middle = slots - 2;
    let start = page
        .saturating_sub(middle / 2)
        .max(1)
        .min(last.saturating_sub(middle).max(1));
    for slot in 0..pages.min(slots) {
        let index = if pages <= slots || slot == 0 {
            slot
        } else if slot == slots - 1 {
            last
        } else if (slot == 1 && start > 1) || (slot == middle && start + middle < last) {
            strip =
                strip.child(cell().child(text("…").font(font_ui(12., 500.)).color(rgb(p.muted))));
            continue;
        } else {
            start + slot - 1
        };
        let active = index == page;
        let label = format!(
            "{}–{} of {}",
            index * PAGE_SIZE + 1,
            ((index + 1) * PAGE_SIZE).min(total),
            total
        );
        let button = cell()
            .key(format!("dash/page/{index}"))
            .role("button")
            .label(format!("Page {}, {label}", index + 1))
            .help(label)
            .child(
                text((index + 1).to_string())
                    .font(font_ui(12., if active { 700. } else { 500. }))
                    .color(if active {
                        contrast_text(p.accent)
                    } else {
                        rgb(p.foreground)
                    }),
            );
        strip = strip.child(if active {
            button.fill(rgb(p.accent))
        } else {
            motion::interactive(
                button
                    .focusable(true)
                    .cursor(Cursor::Pointer)
                    .hover_fill(rgb(p.raised))
                    .on_press(move |s: &mut RustZone| s.dashboard_page = index),
            )
        });
    }
    strip = strip.child(arrow(
        "dash/next",
        "chevron",
        "Next page",
        (page < last).then_some(page + 1),
    ));
    col()
        .w_full()
        .pt(6.)
        .gap(12.)
        .items_center()
        .child(el().w_full().h(1.).fill(divider_subtle()))
        .child(strip)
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

impl RustZone {
    pub(super) fn course_avg_grade(&self, course_id: u64) -> Option<f64> {
        let mut sum = 0.0f64;
        let mut cnt = 0usize;
        if let Some(grades) = self.grades_cache.get(&course_id) {
            for g in grades {
                if let Some(r) = g.ratio() {
                    sum += r * 100.0;
                    cnt += 1;
                }
            }
        }
        if cnt == 0
            && let Some(dls) = self.deadlines_cache.get(&course_id)
        {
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
        let img = self
            .images
            .get(&id)
            .and_then(|path| self.cached_image(path));
        let course_open = course.clone();

        let (thumb_w, thumb_h) = if is_narrow {
            (60.0, 60.0)
        } else {
            (104.0, 64.0)
        };
        let thumb = if let Some(image) = img.filter(|i| i.size().is_some()) {
            el().w(thumb_w)
                .h(thumb_h)
                .radius(r_md())
                .clip_rounded(r_md())
                .pixels_fit(image.pixels(), SurfaceFit::Fill)
        } else {
            let accent_hue = match id % 5 {
                0 => p.accent,
                1 => p.blue,
                2 => p.purple,
                3 => p.green,
                _ => p.yellow,
            };
            el().w(thumb_w)
                .h(thumb_h)
                .radius(r_md())
                .continuous_corners()
                .fill(tint(accent_hue, 0x20))
                .border(1.0, tint(accent_hue, 0x33))
                .center()
                .child(icon(
                    "book",
                    if is_narrow { 20.0 } else { 24.0 },
                    rgb(accent_hue),
                ))
        };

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
                    .child(icon("award", 11.0, rgb(c)))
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
                "award",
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

    pub(super) fn calendar_grid(&self, now: i64, year: i32, month: u32, course: Option<u64>) -> El {
        let p = palette();
        let (today_y, today_m, today_d) = today_local_ymd();
        let (scope, selected) = if course.is_some() {
            ("activity", self.course_calendar_day)
        } else {
            ("dash", self.cal_selected_day)
        };
        let total_days = days_in_month(year, month);
        let offset = first_weekday_mon0(year, month);
        let month_prefix = format!("{year:04}-{month:02}-");

        let deadline_color = |d: &Deadline| -> u32 {
            let is_sub = d.submitted == Some(true) || d.score.is_some();
            if is_sub {
                p.green
            } else if d.urgency(now) == DeadlineUrgency::Overdue {
                if d.submitted == Some(false) {
                    p.red
                } else {
                    p.muted
                }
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

        let mut cal_grid = col().w_full().gap(4.0);
        let mut dow_row = row().w_full().gap(4.0);
        for d in ["M", "T", "W", "T", "F", "S", "S"] {
            dow_row = dow_row.child(
                el().grow(1.0).min_w(0.0).h(18.0).center().child(
                    text(d)
                        .font(font_ui(10.5, 600.0))
                        .color(tint(p.muted, 0xaa)),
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
                    week_row = week_row.child(el().grow(1.0).min_w(0.0).h(34.0));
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

                    let primary_color = evs.and_then(|list| {
                        list.iter()
                            .map(color)
                            .find(|&c| c == p.red)
                            .or_else(|| list.iter().map(color).find(|&c| c == p.yellow))
                            .or_else(|| list.first().map(color))
                    });

                    let cell_fill = if is_selected {
                        rgb(p.accent)
                    } else if is_today {
                        tint(p.accent, 0x24)
                    } else if let Some(c) = primary_color {
                        tint(c, 0x16)
                    } else {
                        Color::TRANSPARENT
                    };
                    let cell_hover = if is_selected {
                        rgb(p.accent)
                    } else if is_today {
                        tint(p.accent, 0x34)
                    } else if let Some(c) = primary_color {
                        tint(c, 0x28)
                    } else {
                        rgb(p.raised)
                    };
                    let cell_border = if is_selected || is_today {
                        rgb(p.accent)
                    } else if let Some(c) = primary_color {
                        tint(c, 0x33)
                    } else {
                        Color::TRANSPARENT
                    };
                    let num_color = if is_selected {
                        contrast_text(p.accent)
                    } else if is_today {
                        rgb(p.accent)
                    } else {
                        rgb(p.foreground)
                    };

                    let mut dots_row = row().h(4.0).items_center().justify_center().gap(2.5);
                    if let Some(list) = evs {
                        for event in list.iter().take(3) {
                            let dot_c = if is_selected {
                                contrast_text(p.accent)
                            } else {
                                rgb(color(event))
                            };
                            dots_row = dots_row.child(el().size(4.0, 4.0).radius(2.0).fill(dot_c));
                        }
                    }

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
                            .h(34.0)
                            .center()
                            .gap(2.0)
                            .radius(r_sm())
                            .continuous_corners()
                            .fill(cell_fill)
                            .hover_fill(cell_hover)
                            .border(if is_selected { 1.5 } else { 1.0 }, cell_border)
                            .motion(motion::snappy())
                            .cursor(Cursor::Pointer)
                            .help(tip)
                            .on_press(move |s: &mut RustZone| {
                                let selection = if course.is_some() {
                                    &mut s.course_calendar_day
                                } else {
                                    &mut s.cal_selected_day
                                };
                                let date = (year, month, day);
                                *selection = (*selection != Some(date)).then_some(date);
                            })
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
                                    .color(num_color),
                            )
                            .child(dots_row),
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
    ) -> El {
        let p = palette();
        let (today_y, today_m, today_d) = today_local_ymd();
        let (year, month) = add_months(today_y, today_m, self.cal_month_offset);
        let cal_grid = self.calendar_grid(now, year, month, None);
        let index = self.feed_index();
        let month_deadlines = index
            .calendar
            .get(&format!("{year:04}-{month:02}-"))
            .map(|group| group.all.as_slice())
            .unwrap_or_default();

        // Helper to build a clickable deadline row
        let make_dl_row = |key: String, cid: u64, cname: &str, d: &Deadline, show_date: bool| {
            let is_sub = d.submitted == Some(true) || d.score.is_some();
            let color = if is_sub {
                p.green
            } else if d.urgency(now) == DeadlineUrgency::Overdue {
                p.red
            } else if d.urgency(now) == DeadlineUrgency::DueSoon {
                p.yellow
            } else {
                p.blue
            };
            let due_txt = d
                .due_date
                .as_deref()
                .map(format_compact_due)
                .unwrap_or_default();
            let time_only = d
                .due_date
                .as_deref()
                .map(format_iso_short)
                .and_then(|s| s.get(11..16).map(str::to_owned))
                .unwrap_or_else(|| due_txt.clone());
            let cd = d
                .due_date
                .as_deref()
                .and_then(|iso| format_relative_countdown(iso, now));
            let short_score = d
                .score
                .as_deref()
                .map(|sc| sc.split(" (").next().unwrap_or(sc).to_owned());

            let subtitle = if show_date {
                text(due_txt.clone())
                    .font(font_ui(10.5, 400.0))
                    .color(rgb(p.muted))
                    .truncate()
            } else {
                row()
                    .w_full()
                    .items_center()
                    .gap(8.0)
                    .child(
                        text(cname.to_owned())
                            .font(font_ui(10.5, 500.0))
                            .color(rgb(p.muted))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        text(time_only)
                            .font(font_ui(10.5, 400.0))
                            .color(tint(p.muted, 0xcc)),
                    )
            };

            let right_badge = if let Some(sc) = short_score {
                row()
                    .px(7.0)
                    .py(2.0)
                    .items_center()
                    .gap(4.0)
                    .radius(r_pill())
                    .fill(tint(p.green, 0x22))
                    .child(icon("award", 11.0, rgb(p.green)))
                    .child(text(sc).font(font_ui(11.0, 600.0)).color(rgb(p.green)))
            } else if is_sub {
                el().size(22.0, 22.0)
                    .center()
                    .radius(r_pill())
                    .fill(tint(p.green, 0x20))
                    .help("Submitted")
                    .child(icon("upload", 11.5, rgb(p.green)))
            } else {
                pill(
                    cd.unwrap_or_else(|| {
                        if d.urgency(now) == DeadlineUrgency::Overdue {
                            "Overdue".into()
                        } else {
                            "Soon".into()
                        }
                    }),
                    color,
                )
            };

            motion::interactive(
                row()
                    .key(key)
                    .w_full()
                    .px(8.0)
                    .py(6.0)
                    .items_center()
                    .justify_between()
                    .gap(10.0)
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .help(format!("{cname} ({due_txt})"))
                    .on_press(Self::deadline_action(cid, d))
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(1.0)
                            .child(
                                text(d.title.as_str())
                                    .font(font_ui(12.0, 500.0))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            )
                            .child(subtitle),
                    )
                    .child(right_badge.shrink_by(0.0)),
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
                    let cname = &self.courses[*pos].name;
                    let d = &index.records[cid][*di];
                    list_col = list_col.child(make_dl_row(
                        format!("dash/cal-sel/{sy}-{sm}-{sd}/{ix}"),
                        *cid,
                        cname,
                        d,
                        false,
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
                    let cname = &self.courses[*pos].name;
                    let d = &index.records[cid][*di];
                    list_col = list_col.child(make_dl_row(
                        format!("dash/cal-mo/{year}-{month}/{ix}"),
                        *cid,
                        cname,
                        d,
                        true,
                    ));
                }
            }
        } else if upcoming_deadlines.is_empty() && recent_graded.is_empty() {
            list_col = list_col.child(
                row()
                    .w_full()
                    .py(6.0)
                    .items_center()
                    .gap(8.0)
                    .child(icon("check", 13.5, rgb(p.green)))
                    .child(caption("All caught up")),
            );
        } else {
            for (ix, (cid, cname, d)) in upcoming_deadlines.iter().take(3).enumerate() {
                list_col = list_col.child(make_dl_row(
                    format!("dash/cal-dl/{ix}"),
                    *cid,
                    cname,
                    d,
                    true,
                ));
            }
            if !recent_graded.is_empty() {
                if !upcoming_deadlines.is_empty() {
                    list_col = list_col.child(h_divider());
                }
                for (ix, (cid, cname, d)) in recent_graded.iter().take(3).enumerate() {
                    let cid = *cid;
                    let sc = d.score.clone().unwrap_or_default();
                    let short_sc = sc.split(" (").next().unwrap_or(&sc).to_owned();
                    list_col = list_col.child(motion::interactive(
                        row()
                            .key(format!("dash/mark/{ix}"))
                            .w_full()
                            .px(8.0)
                            .py(6.0)
                            .items_center()
                            .justify_between()
                            .gap(10.0)
                            .radius(r_sm())
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .help(format!("{cname} ({sc})"))
                            .on_press(Self::deadline_action(cid, d))
                            .child(
                                text(d.title.as_str())
                                    .key(format!("dash/mark/{ix}/title"))
                                    .font(font_ui(12.0, 500.0))
                                    .color(rgb(p.foreground))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .truncate(),
                            )
                            .child(
                                row()
                                    .key(format!("dash/mark/{ix}/badge"))
                                    .min_w(66.0)
                                    .shrink_by(0.0)
                                    .items_center()
                                    .justify_end()
                                    .child(
                                        row()
                                            .px(7.0)
                                            .py(2.0)
                                            .items_center()
                                            .gap(4.0)
                                            .radius(r_pill())
                                            .fill(tint(p.green, 0x22))
                                            .child(icon("award", 11.0, rgb(p.green)))
                                            .child(
                                                text(short_sc)
                                                    .key(format!("dash/mark/{ix}/score"))
                                                    .font(font_ui(11.0, 600.0))
                                                    .color(rgb(p.green)),
                                            ),
                                    ),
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
                for (cid, list) in &index.records {
                    let Some(course) = self.courses.iter().find(|c| c.id == *cid) else {
                        continue;
                    };
                    if course.year().is_none() {
                        continue;
                    }
                    let cname = course.title();
                    for d in list {
                        let urg = d.urgency(now);
                        if urg != DeadlineUrgency::Overdue && urg != DeadlineUrgency::NoDueDate {
                            upcoming_refs.push((*cid, cname, d));
                        } else if d.score.is_some() {
                            graded_refs.push((*cid, cname, d));
                        }
                    }
                }
                upcoming_refs.sort_by(|a, b| a.2.due_date.cmp(&b.2.due_date));
                graded_refs.sort_by(|a, b| b.2.due_date.cmp(&a.2.due_date));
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
                let page = self
                    .dashboard_page
                    .min(content_total.saturating_sub(1) / PAGE_SIZE);
                let content_items: Vec<_> = entries
                    .into_iter()
                    .skip(page * PAGE_SIZE)
                    .take(PAGE_SIZE)
                    .map(|(cid, name, source)| {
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
                        for item in list {
                            news_refs.push((c.id, c.title(), item));
                        }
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
                    recent_graded,
                    content_items,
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
                let err_text = self.error.clone().unwrap_or_else(|| {
                    if is_dmu {
                        "Sign in to DMU LearningZone to load your courses.".into()
                    } else {
                        format!(
                            "Sign in to {} to load your courses.",
                            crate::instance::host()
                        )
                    }
                });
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
                            button("courses/paste-cookie", "Paste Session Cookie")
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
                            button("courses/paste-cookie", "Paste Session Cookie")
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
                            text(err_text)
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
            motion::interactive(
                tab.child(
                    text(label)
                        .font(font_ui(11.5, if active { 600.0 } else { 500.0 }))
                        .color(fg),
                ),
            )
        };

        let mut files_list = col().w_full().gap(4.0);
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
            let glyph = if let Some(t) = &topic {
                self.topic_icon(t, kind, 24.).0
            } else {
                let (ic, color) = kind_icon_and_color(kind);
                el().size(24., 24.)
                    .center()
                    .child(icon(ic, 16., rgb(color)))
            };
            let is_file = topic.as_ref().is_some_and(|t| t.file());
            let action = assessment.map(|d| d.kind);
            let mut actions = row().items_center().gap(4.);
            if let Some(d) = assessment {
                if let Some(date) = d.due_date.as_deref() {
                    actions = actions.child(caption(format!(
                        "Due {}",
                        format_compact_due(date).split(',').next().unwrap_or(date)
                    )));
                } else if let Some(date) = d.start_date.as_deref() {
                    let date = format_compact_due(date);
                    actions =
                        actions.child(caption(date.split(',').next().unwrap_or(&date).to_owned()));
                }
            } else if files_tab == 0
                && let Some(date) = topic.as_ref().and_then(|t| t.last_modified_date.as_deref())
            {
                let date = format_compact_due(date);
                actions =
                    actions.child(caption(date.split(',').next().unwrap_or(&date).to_owned()));
            }
            if let Some(file) = topic.as_ref().filter(|t| t.file() && !t.is_locked).cloned() {
                actions = actions.child(motion::interactive(
                    el().key(format!("dash/{prefix}-yank/{ix}"))
                        .size(24., 24.)
                        .center()
                        .radius(r_sm())
                        .hover_fill(tint(p.foreground, 0x16))
                        .cursor(Cursor::Pointer)
                        .help("Copy file to clipboard")
                        .on_press(move |s: &mut RustZone| s.yank_topic_file(Arc::clone(&file)))
                        .child(icon("copy", 12.5, rgb(p.muted))),
                ));
            }
            if files_tab == 2 {
                actions = actions.child(motion::interactive(
                    el().key(format!("dash/unpin/{ix}"))
                        .size(24., 24.)
                        .center()
                        .radius(r_sm())
                        .hover_fill(tint(p.foreground, 0x16))
                        .cursor(Cursor::Pointer)
                        .help("Unpin")
                        .on_press(move |s: &mut RustZone| s.toggle_pin_topic_ui(cid, tid))
                        .child(icon("star_filled", 12.5, rgb(p.yellow))),
                ));
            }
            let mut item_row = row().key(format!("dash/{prefix}-file/{ix}"));
            if let Some(t) = topic {
                item_row = item_row
                    .on_secondary_press_local(crate::context_menu::topic_handler(cid, t))
                    .has_popup(rune::HasPopup::Menu);
            }
            files_list = files_list.child(motion::interactive(
                item_row
                    .w_full()
                    .px(10.)
                    .py(8.)
                    .items_center()
                    .gap(10.)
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
                            .gap(1.)
                            .child(
                                text(display_file_title(title, kind, is_file))
                                    .font(font_ui(12.5, 500.))
                                    .color(rgb(p.foreground))
                                    .truncate(),
                            )
                            .child(
                                text(cname.as_str())
                                    .font(font_ui(11., 400.))
                                    .color(rgb(p.muted))
                                    .truncate(),
                            ),
                    )
                    .child(actions),
            ));
        }
        let pages = derived.content_total.div_ceil(PAGE_SIZE);
        if pages > 1 {
            let page = self.dashboard_page.min(pages - 1);
            let compact = viewport_w < 410. || (720.0..840.0).contains(&viewport_w);
            files_list = files_list.child(content_pager(page, derived.content_total, compact));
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
        let cal_panel = self.mini_calendar_panel(now, upcoming_deadlines, recent_graded);

        // ── Latest News panel ────────────────────────────────────────────────
        let mut news_list = col().w_full().gap(4.0);
        if recent_news.is_empty() {
            news_list = news_list.child(caption("No announcements"));
        } else {
            for (ix, (cid, cname, item)) in recent_news.iter().take(5).enumerate() {
                let is_new = self.new_announcements.contains(&item.id);
                let date_str = item
                    .start_date
                    .as_deref()
                    .map(format_compact_due)
                    .map(|s| s.split(',').next().unwrap_or(&s).to_owned())
                    .unwrap_or_default();
                let course_opt = self.courses.iter().find(|c| c.id == *cid).cloned();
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
                        .on_press(move |s: &mut RustZone| {
                            if let Some(c) = &course_opt {
                                s.open_course(c.clone());
                            } else {
                                s.set_view(View::Announcements);
                            }
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(1.0)
                                .child(
                                    text(item.title.as_str())
                                        .font(font_ui(12.5, if is_new { 600.0 } else { 500.0 }))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                )
                                .child(
                                    text(cname.as_str())
                                        .font(font_ui(11.0, 400.0))
                                        .color(rgb(p.muted))
                                        .truncate(),
                                ),
                        )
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
        app.mini_calendar_panel(now_unix_secs(), &[], &grades)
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

//! Course detail shell: animated tabs (Content, Activity, Files, Grades), offline sync, and Files/Activity/Grades tabs.
use crate::{
    CourseTab, RustZone,
    api::{DeadlineKind, DeadlineUrgency, format_iso_short, now_unix_secs, today_local_ymd},
    cache::{ResourceSort, ResourceViewMode},
    motion,
    theme::palette,
    ui::{
        button, button_icon, caption, divider_subtle, font_mono, font_ui, glass_circle_button,
        glass_pill_button, icon, icon_button, icon_control, pill, r_lg, r_md, r_pill, r_sm, rgb,
        scroll_spec, tint,
    },
    views::{display_file_title, feeds::format_compact_due, kind_icon_and_color},
};
use rune::{Cursor, El, SurfaceFit, col, el, row, text};
use std::sync::Arc;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum GradeSort {
    #[default]
    Course,
    Highest,
    Lowest,
    Feedback,
}

/// One button that steps through the orders, where a row of them would not fit.
fn grade_sort_button(sort: GradeSort, comments: usize) -> El {
    use GradeSort::*;
    let p = palette();
    let (label, next) = match sort {
        Course => (None, Highest),
        Highest => (Some("Highest"), Lowest),
        Lowest if comments > 0 => (Some("Lowest"), Feedback),
        Lowest => (Some("Lowest"), Course),
        Feedback => (Some("Feedback"), Course),
    };
    motion::interactive(
        row()
            .key("grades/sort")
            .role("button")
            .focusable(true)
            .label(format!(
                "Sorted by {}. Change order",
                label.unwrap_or("course")
            ))
            .items_center()
            .gap(7.)
            .h(44.)
            .px(14.)
            .radius(r_md())
            .continuous_corners()
            .fill(tint(p.foreground, 0x0a))
            .hover_fill(tint(p.foreground, 0x14))
            .border(1., divider_subtle())
            .cursor(Cursor::Pointer)
            .on_press(move |s: &mut RustZone| s.course_grade_sort = next)
            .child(icon("sort", 15., rgb(p.foreground)))
            .children(label.map(|label| {
                text(label)
                    .font(font_ui(12., 600.))
                    .color(rgb(p.foreground))
            })),
    )
}

fn grade_sort_control(sort: GradeSort, comments: usize) -> El {
    use GradeSort::*;
    let p = palette();
    let segment = |mode| {
        let active = mode == sort;
        let fg = if active {
            rgb(p.foreground)
        } else {
            tint(p.foreground, 0x99)
        };
        let (label, hint, glyph) = match mode {
            Course => (
                "Course",
                "Show grades in course order",
                icon("list", 14., fg),
            ),
            Highest => (
                "Highest",
                "Highest scores first",
                icon("arrow", 14., fg).icon_rotation(-std::f32::consts::FRAC_PI_2),
            ),
            Lowest => (
                "Lowest",
                "Lowest scores first",
                icon("arrow", 14., fg).icon_rotation(std::f32::consts::FRAC_PI_2),
            ),
            Feedback => (
                "Feedback",
                "Show grades with feedback first",
                icon("discussion", 14., fg),
            ),
        };
        let mut item = row()
            .key(format!("grades/sort/{}", mode as u8))
            .role("button")
            .focusable(true)
            .label(hint)
            .help(hint)
            .cursor(Cursor::Pointer)
            .items_center()
            .justify_center()
            .gap(6.)
            .px(11.)
            .min_h(32.)
            .radius(r_sm())
            .continuous_corners()
            .fill(if active {
                tint(p.foreground, 0x16)
            } else {
                rune::Color::TRANSPARENT
            })
            .hover_fill(tint(p.foreground, if active { 0x1c } else { 0x10 }))
            .on_press(move |s: &mut RustZone| s.course_grade_sort = mode);
        item = item.child(glyph.shrink_by(0.));
        if active {
            item = item.child(
                text(label)
                    .font(font_ui(12., 600.))
                    .color(fg)
                    .min_w(0.)
                    .truncate(),
            );
        }
        if mode == Feedback {
            item = item.child(
                row()
                    .px(5.)
                    .min_h(18.)
                    .items_center()
                    .radius(r_pill())
                    .fill(fg.alpha(0.13))
                    .child(
                        text(comments.to_string())
                            .font(font_ui(11., 650.))
                            .color(fg),
                    ),
            );
        }
        motion::interactive(item)
    };
    let strip = || row().items_center().gap(3.);
    let mut group = strip()
        .child(segment(Course))
        .child(segment(Highest))
        .child(segment(Lowest));
    if comments > 0 {
        group = group.child(segment(Feedback));
    }
    group
        .key("grades/sort")
        .padding(4.)
        .radius(r_md())
        .continuous_corners()
        .fill(rgb(p.background))
        .border(1., divider_subtle())
}

fn quiz_score_parts(grade: &str) -> (&str, Option<&str>) {
    let grade = grade.trim();
    if let Some((points, percent)) = grade.rsplit_once(char::is_whitespace)
        && percent
            .strip_suffix('%')
            .is_some_and(|n| n.parse::<f64>().is_ok())
        && points.contains('/')
    {
        return (percent, Some(points.trim()));
    }
    (grade, None)
}

/// Readable small print. Theme `muted` can be too faint, so derive it from the foreground.
fn small(label: impl Into<String>) -> El {
    text(label.into())
        .font(font_ui(12., 400.))
        .color(tint(palette().foreground, 0x99))
}

fn percent_color(percent: f64) -> u32 {
    let p = palette();
    match percent {
        v if v >= 70. => p.green,
        v if v >= 40. => p.yellow,
        _ => p.red,
    }
}

fn percent_label(percent: f64) -> String {
    let label = format!("{percent:.1}");
    format!("{}%", label.strip_suffix(".0").unwrap_or(&label))
}

fn score_meter(fraction: f64, color: u32) -> El {
    let filled = fraction.clamp(0., 1.) as f32;
    row()
        .w_full()
        .h(6.)
        .radius(3.)
        .clip_rounded(3.)
        .fill(tint(palette().foreground, 0x14))
        .child(el().w_frac(filled).h_full().radius(3.).fill(rgb(color)))
}

/// An icon, a number and one or two words. The full story is in the tooltip.
fn stat_tile(glyph: &'static str, value: String, label: &str, detail: String) -> El {
    let p = palette();
    row()
        .w(0.)
        .grow(1.)
        .min_w(0.)
        .px(14.)
        .py(12.)
        .gap(12.)
        .items_center()
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1., divider_subtle())
        .label(format!("{label}: {value}. {detail}"))
        .help(detail)
        .child(
            el().size(32., 32.)
                .center()
                .shrink_by(0.)
                .radius(r_md())
                .continuous_corners()
                .fill(tint(p.foreground, 0x0e))
                .child(icon(glyph, 16., tint(p.foreground, 0xb0))),
        )
        .child(
            col()
                .w(0.)
                .grow(1.)
                .min_w(0.)
                .child(
                    text(value)
                        .font(font_ui(18., 650.))
                        .color(rgb(p.foreground))
                        .truncate(),
                )
                .child(small(label).truncate()),
        )
}

fn grade_columns([name, points, weight, score, feedback]: [El; 5]) -> El {
    row()
        .w_full()
        .px(16.)
        .gap(14.)
        .items_center()
        .child(name.w(0.).min_w(0.).grow(1.3))
        .child(points.w(108.))
        .child(weight.w(126.))
        .child(score.w(88.))
        .child(feedback.w(0.).min_w(0.).grow(1.))
}

/// The day alone, with the hour once it is close enough to matter.
fn day_label(date: &str, now: i64) -> String {
    let label = format_compact_due(date);
    let near =
        crate::api::parse_iso_unix(date).is_some_and(|at| (0..3 * 86_400).contains(&(at - now)));
    match label.split_once(',') {
        Some((day, _)) if !near => day.to_owned(),
        _ => label,
    }
}

/// A quiz on a phone: its name, what happens next and the score.
fn quiz_phone_row(q: &crate::quiz::QuizListItem) -> El {
    use crate::quiz::QuizAvailability::*;
    let p = palette();
    let now = now_unix_secs();
    let id = q.quiz_id;
    let history = q.history.as_ref();
    let exhausted = !q.unlimited_attempts
        && history
            .zip(q.attempts_allowed)
            .is_some_and(|(h, limit)| h.used >= limit as usize);
    let dated = |label: &str, date: Option<&str>, plain: &str| {
        date.map_or(plain.to_owned(), |d| {
            format!("{label} {}", day_label(d, now))
        })
    };
    let quiet = tint(p.foreground, 0x99);
    let (status, color) = match q.availability {
        Open if history.is_some_and(|h| h.ongoing) => ("In progress".into(), rgb(p.yellow)),
        Open if exhausted => ("No attempts left".into(), quiet),
        Open => (
            dated("Closes", quiz_deadline(q, now).map(|(_, d)| d), "Open"),
            quiet,
        ),
        NotYetOpen => (dated("Opens", q.start_date.as_deref(), "Upcoming"), quiet),
        Closed => (dated("Closed", q.end_date.as_deref(), "Closed"), quiet),
        Inactive => ("Unavailable".into(), quiet),
        NoAttemptsLeft => ("No attempts left".into(), quiet),
    };
    let mut title = row().w_full().gap(7.).items_center().child(
        text(q.name.clone())
            .font(font_ui(14., 600.))
            .color(rgb(p.foreground))
            .min_w(0.)
            .wrap(),
    );
    if q.requires_password {
        title = title.child(icon("lock", 13., quiet).shrink_by(0.));
    }
    let mut line = row()
        .w_full()
        .items_center()
        .gap(12.)
        .px(14.)
        .py(13.)
        .child(
            col()
                .w(0.)
                .grow(1.)
                .min_w(0.)
                .gap(4.)
                .child(title)
                .child(small(status).color(color)),
        );
    if let Some(grade) = history.and_then(|h| h.grade.as_deref()) {
        let color =
            crate::quiz::score_percent(grade).map_or(p.foreground, |v| percent_color(f64::from(v)));
        line = line.child(
            text(quiz_score_parts(grade).0.to_owned())
                .key(format!("quiz-score/{id}"))
                .font(font_ui(16., 700.))
                .color(rgb(color))
                .max_w(110.)
                .wrap(),
        );
    }
    line.child(icon("chevron", 14., tint(p.foreground, 0x88)).shrink_by(0.))
}

/// A grade on a phone: its name, the day it came out, the mark and one line of feedback.
fn grade_phone_row(
    grade: &crate::api::GradeValue,
    comment: Option<&str>,
    score: El,
    key: String,
    comment_open: bool,
    details_open: bool,
) -> El {
    let p = palette();
    let quiet = tint(p.foreground, 0x99);
    let mut name = col().w(0.).grow(1.).min_w(0.).gap(4.).child(
        text(grade.grade_object_name.as_str())
            .font(font_ui(14., 600.))
            .color(rgb(p.foreground))
            .wrap(),
    );
    if let Some(date) = grade.released_date.as_deref().filter(|d| !d.is_empty()) {
        // Release days are in the past, so the hour never matters.
        name = name.child(small(day_label(date, i64::MAX / 2)));
    }
    let mut body = col().w_full().px(14.).py(13.).gap(6.).child(
        row()
            .w_full()
            .items_center()
            .gap(12.)
            .child(name)
            .child(score.max_w(110.))
            .child(
                icon("chevron", 14., tint(p.foreground, 0x88))
                    .icon_rotation(if details_open {
                        std::f32::consts::FRAC_PI_2
                    } else {
                        0.
                    })
                    .shrink_by(0.),
            ),
    );
    if let Some(comment) = comment {
        let line = text(comment.to_owned())
            .font(font_ui(12.5, 400.))
            .color(tint(p.foreground, 0xc0))
            .w(0.)
            .grow(1.)
            .min_w(0.);
        body = body.child(motion::interactive(
            row()
                .key(key.clone())
                .role("button")
                .label(if comment_open {
                    "Show less feedback"
                } else {
                    "Show all feedback"
                })
                .w_full()
                .min_h(32.)
                .gap(7.)
                .items_center()
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut RustZone| {
                    if !s.expanded_posts.remove(&key) {
                        s.expanded_posts.insert(key.clone());
                    }
                })
                .child(icon("discussion", 13., quiet).shrink_by(0.))
                .child(if comment_open {
                    line.wrap()
                } else {
                    line.truncate()
                }),
        ));
    }
    body
}

/// The best mark known for a quiz, from its overall grade or its attempts.
fn quiz_percent(quiz: &crate::quiz::QuizListItem) -> Option<f64> {
    let history = quiz.history.as_ref()?;
    history
        .grade
        .as_deref()
        .and_then(crate::quiz::score_percent)
        .map(f64::from)
}

/// The next date that ends a quiz, unless it has passed.
fn quiz_deadline(quiz: &crate::quiz::QuizListItem, now: i64) -> Option<(i64, &str)> {
    [quiz.due_date.as_deref(), quiz.end_date.as_deref()]
        .into_iter()
        .flatten()
        .filter_map(|date| Some((crate::api::parse_iso_unix(date)?, date)))
        .filter(|(at, _)| *at > now)
        .min_by_key(|(at, _)| *at)
}

fn quiz_average(quizzes: &[crate::quiz::QuizListItem]) -> Option<f64> {
    let marks: Vec<f64> = quizzes.iter().filter_map(quiz_percent).collect();
    (!marks.is_empty()).then(|| marks.iter().sum::<f64>() / marks.len() as f64)
}

fn quiz_summary(quizzes: &[crate::quiz::QuizListItem]) -> El {
    use crate::quiz::QuizAvailability::*;
    let now = now_unix_secs();
    let histories = || quizzes.iter().filter_map(|q| q.history.as_ref());
    let open = quizzes.iter().filter(|q| q.availability == Open);
    let upcoming = quizzes
        .iter()
        .filter(|q| q.availability == NotYetOpen)
        .count();
    let ongoing = histories().filter(|h| h.ongoing).count();
    let tried = histories().filter(|h| h.used > 0).count();
    let marked = quizzes.iter().filter_map(quiz_percent).count();
    let (average, average_detail) = match quiz_average(quizzes) {
        Some(average) => (percent_label(average), format!("Across {marked} marked")),
        None => ("—".into(), "No marks yet".into()),
    };
    let next = open
        .clone()
        .filter_map(|q| Some((quiz_deadline(q, now)?, q)))
        .min_by_key(|((at, _), _)| *at);
    let (next, next_detail) = match next {
        Some(((at, date), q)) => (
            match at - now {
                left @ 172_800.. => format!("{}d", left / 86_400),
                left @ 3_600.. => format!("{}h", left / 3_600),
                left => format!("{}m", (left / 60).max(1)),
            },
            format!("{} closes {}", q.name, format_compact_due(date)),
        ),
        None => ("—".into(), "No closing dates".into()),
    };
    let tiles = vec![
        stat_tile("grade", average, "Average", average_detail),
        stat_tile(
            "refresh",
            histories().map(|h| h.used).sum::<usize>().to_string(),
            "Attempts",
            format!("On {tried} of {} quizzes", quizzes.len()),
        ),
        stat_tile(
            "clipboard-check",
            open.count().to_string(),
            "Open",
            match (ongoing, upcoming) {
                (0, 0) => "None in progress".into(),
                (0, n) => format!("{n} opening later"),
                (n, _) => format!("{n} in progress"),
            },
        ),
        stat_tile("calendar", next, "Closes in", next_detail),
    ];
    let mut line = row().w_full().items_stretch().gap(12.);
    for tile in tiles {
        line = line.child(tile);
    }
    line
}

fn grade_summary(grades: &[crate::api::GradeValue], is_mobile: bool) -> Option<El> {
    let p = palette();
    let items = crate::grade_calc::build_items(grades, &Default::default());
    let average = crate::grade_calc::summarize(&items).current_pct?;
    let hero = col()
        .key("grades/average")
        .px(16.)
        .py(12.)
        .gap(8.)
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border(1., divider_subtle())
        .child(
            row()
                .w_full()
                .items_center()
                .gap(12.)
                .child(
                    text(percent_label(average))
                        .font(font_ui(28., 700.))
                        .color(rgb(p.foreground)),
                )
                .child(small("Average").w(0.).grow(1.).min_w(0.).truncate())
                .child(
                    if average >= 40. {
                        pill("Passing", p.green)
                    } else {
                        pill("Below pass", p.red)
                    }
                    .help("The pass mark is 40%")
                    .shrink_by(0.),
                ),
        )
        .child(score_meter(average / 100., percent_color(average)));

    let mut tiles = Vec::new();
    if let Some(best) = items
        .iter()
        .filter(|i| i.actual_pct.is_some())
        .max_by(|a, b| {
            a.actual_pct
                .partial_cmp(&b.actual_pct)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
    {
        tiles.push(stat_tile(
            "star",
            percent_label(best.actual_pct.unwrap_or_default()),
            "Highest",
            best.name.clone(),
        ));
    }
    let date = |g: &crate::api::GradeValue| {
        g.last_modified
            .as_deref()
            .or(g.released_date.as_deref())
            .and_then(crate::api::parse_iso_unix)
    };
    if let Some(latest) = grades
        .iter()
        .filter(|g| g.display_score() != "—" && date(g).is_some())
        .max_by_key(|g| date(g))
    {
        tiles.push(stat_tile(
            "clock",
            latest.display_score().replace(" %", "%"),
            "Latest",
            latest.grade_object_name.clone(),
        ));
    }
    Some(if is_mobile {
        hero.w_full()
    } else {
        row()
            .w_full()
            .gap(12.)
            .items_stretch()
            .child(hero.w(0.).min_w(0.).grow(1.))
            .child(col().w(0.).min_w(0.).grow(1.6).child({
                let mut line = row().w_full().h_full().gap(12.).items_stretch();
                for tile in tiles {
                    line = line.child(tile.justify_center());
                }
                line
            }))
    })
}

fn grade_pair(n: Option<f64>, d: Option<f64>) -> Option<String> {
    let (n, d) = (n?, d?);
    let number = |v: f64| {
        format!("{v:.2}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    };
    (d > 0.).then(|| format!("{} / {}", number(n), number(d)))
}

fn grade_fraction(grade: &crate::api::GradeValue) -> Option<f64> {
    for (earned, possible) in [
        (grade.points_numerator, grade.points_denominator),
        (grade.weighted_numerator, grade.weighted_denominator),
    ] {
        if let (Some(n), Some(d)) = (earned, possible)
            && d > 0.
        {
            return Some(n / d);
        }
    }
    let percent = grade
        .displayed_grade
        .as_deref()?
        .trim()
        .strip_suffix('%')?
        .trim()
        .parse::<f64>()
        .ok()?;
    percent.is_finite().then_some(percent / 100.)
}

pub(super) fn kind_label(kind: &str) -> &str {
    match kind {
        "ASSIGNMENT" => "Assignment",
        "QUIZ" => "Quiz",
        "EVENT" => "Event",
        "ASSESSMENTS" => "Assessments",
        "LINK" => "Link",
        other => other,
    }
}

fn folder_link(label: El, file: &crate::ResourceRow) -> El {
    let tid = file.topic.topic_id;
    let p = palette();
    row()
        .items_center()
        .gap(5.)
        .py(4.)
        .radius(r_sm())
        .child(icon("folder", 13., rgb(p.accent)).shrink_by(0.))
        .child(label.min_w(0.).shrink())
        .key(format!("files/folder/{tid}"))
        .role("button")
        .focusable(true)
        .label(format!("Show {} in Content", file.folder))
        .help(format!("Show {} in Content", file.folder))
        .cursor(Cursor::Pointer)
        .hover_fill(tint(p.accent, 0x20))
        .on_press(move |s: &mut RustZone| s.show_file_in_content(tid))
}

fn file_stripe(ix: usize) -> rune::Color {
    let p = palette();
    if ix.is_multiple_of(2) {
        rgb(p.panel)
    } else {
        tint(p.foreground, 0x09)
    }
}

/// A panel in the column beside the activity feed.
fn side_card() -> El {
    col()
        .w_full()
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(palette().panel))
        .border(1.0, divider_subtle())
        .clip_rounded(r_lg())
}

fn activity_key(post: &crate::api::ActivityPost, ix: usize) -> String {
    if post.id.is_empty() {
        format!("activity/unknown/{ix}")
    } else {
        format!("activity/{}", post.id)
    }
}

/// "Today, 14:05", "Yesterday, 09:30", "Dec 17, 14:05", with the year once it differs.
fn post_date_label(local: &str, now: i64) -> String {
    let Some((day, time)) = local.split_once(' ') else {
        return local.to_owned();
    };
    let day_of = |secs| format_iso_short(&crate::api::utc_iso(secs));
    let today = day_of(now);
    if today.starts_with(day) {
        format!("Today, {time}")
    } else if day_of(now - 86_400).starts_with(day) {
        format!("Yesterday, {time}")
    } else {
        let label = format_compact_due(day);
        if today.get(..4) == day.get(..4) {
            format!("{label}, {time}")
        } else {
            format!("{label} {}", day.get(..4).unwrap_or_default())
        }
    }
}

impl RustZone {
    pub fn course_view(&self, is_mobile: bool, viewport_w: f32, viewport_h: f32) -> El {
        let p = palette();
        let Some(course) = &self.course else {
            return col()
                .w_full()
                .h_full()
                .center()
                .child(caption("No course selected"));
        };
        let course_id = course.id;

        let sync_control = if let Some(sync) = &self.course_sync
            && sync.course_id == course_id
        {
            let pct = if sync.total > 0 {
                (sync.completed as f32 / sync.total as f32).clamp(0.0, 1.0)
            } else {
                0.0
            };
            row()
                .items_center()
                .gap(10.0)
                .child(
                    col()
                        .w(140.0)
                        .gap(4.0)
                        .child(caption(format!(
                            "Syncing {}/{}…",
                            sync.completed, sync.total
                        )))
                        .child(
                            el().w_full()
                                .h(4.0)
                                .radius(2.0)
                                .fill(tint(p.foreground, 0x18))
                                .child(
                                    el().h(4.0)
                                        .w_frac(pct)
                                        .radius(2.0)
                                        .fill(rgb(p.accent))
                                        .motion(motion::smooth()),
                                ),
                        ),
                )
                .child(
                    button("course/cancel-sync", "Cancel")
                        .on_press(|s: &mut RustZone| s.cancel_course_offline_sync()),
                )
        } else {
            let mut actions = row().items_center().gap(6.0);
            if !is_mobile && self.course_tab == CourseTab::Content {
                let open = self.state.sidebar_open;
                actions = actions.child(
                    icon_button(
                        "course/sidebar-toggle",
                        "sidebar",
                        if open {
                            "Hide modules sidebar"
                        } else {
                            "Show modules sidebar"
                        },
                    )
                    .help_keys([crate::ui::cmd_key(), "\\"])
                    .fill(if open {
                        tint(p.accent, 0x20)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .on_press(|s: &mut RustZone| {
                        s.state.sidebar_open = !s.state.sidebar_open;
                        s.state.save();
                    }),
                );
            }
            actions
                .child(
                    button_icon("course/sync", "download", "Sync offline")
                        .on_press(|s: &mut RustZone| s.start_course_offline_sync()),
                )
                .child(
                    icon_button("course/web", "external", "Open in LearningZone").on_press(
                        move |s: &mut RustZone| {
                            s.open_url(&format!("/d2l/home/{course_id}"));
                        },
                    ),
                )
        };

        let is_syncing = self
            .course_sync
            .as_ref()
            .is_some_and(|s| s.course_id == course_id);

        let tab_bar = if is_mobile && is_syncing {
            Some(
                row()
                    .key("course/tabbar")
                    .w_full()
                    .px(14.0)
                    .py(6.0)
                    .items_center()
                    .justify_between()
                    .child(sync_control),
            )
        } else {
            None
        };

        let (tab_key, tab_body) = match self.course_tab {
            CourseTab::Teaching(tab) => (
                match tab {
                    crate::lecturer_manage::ManageTab::Create => "course-tab/create",
                    crate::lecturer_manage::ManageTab::Items => "course-tab/manage",
                    crate::lecturer_manage::ManageTab::Marking => "course-tab/marking",
                    crate::lecturer_manage::ManageTab::Classlist => "course-tab/classlist",
                    crate::lecturer_manage::ManageTab::AtRisk => "course-tab/at-risk",
                },
                self.lecturer_page(viewport_w),
            ),
            CourseTab::Content => {
                if self.has_teaching_access(course_id)
                    && self.lecturer.content_mode != crate::lecturer::ContentMode::Browse
                {
                    (
                        "course-tab/content-editor",
                        if self.lecturer.content_mode == crate::lecturer::ContentMode::Upload {
                            self.content_upload_page(viewport_w)
                        } else {
                            self.lecturer_page(viewport_w)
                        },
                    )
                } else {
                    (
                        "course-tab/content",
                        self.content_browser_view(is_mobile, viewport_w, viewport_h),
                    )
                }
            }
            CourseTab::Tools => (
                "course-tab/tools",
                self.tool_view(is_mobile, viewport_w, viewport_h),
            ),
            CourseTab::Activity => (
                "course-tab/activity",
                self.course_activity_view(course_id, is_mobile),
            ),
            CourseTab::Files => (
                "course-tab/files",
                self.course_files_view(course_id, is_mobile, viewport_w),
            ),
            CourseTab::Quizzes => (
                "course-tab/quizzes",
                self.course_quizzes_view(course_id, is_mobile),
            ),
            CourseTab::Grades => (
                "course-tab/grades",
                self.course_grades_list(course_id, is_mobile),
            ),
        };

        let mut root = col().w_full().grow(1.0).min_h(0.0);
        if let Some(tb) = tab_bar {
            root = root.child(tb);
        }
        if let Some((what, why)) = self.fetch_failure() {
            root = root.child(
                row()
                    .key("course/load-error")
                    .w_full()
                    .px(16.0)
                    .py(8.0)
                    .gap(10.0)
                    .items_center()
                    .child(
                        caption(format!("Could not load {what}. {why}"))
                            .grow(1.0)
                            .min_w(0.0),
                    )
                    .child(
                        button("course/load-retry", "Retry")
                            .shrink_by(0.0)
                            .on_press(|s: &mut RustZone| s.retry_failed()),
                    ),
            );
        }
        root.child(
            col()
                .key(tab_key)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .transition(motion::view_transition())
                .transition_motion(motion::snappy(), motion::snappy())
                .child(tab_body),
        )
    }

    pub(super) fn course_search_bar(&self, count: usize, mobile: bool) -> El {
        let p = palette();
        let active = !self.course_search.edit.text.is_empty();
        let mut bar = row()
            .w_full()
            .h(38.)
            .px(11.)
            .gap(8.)
            .items_center()
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(
                1.,
                if active {
                    tint(p.accent, 0x80)
                } else {
                    divider_subtle()
                },
            )
            .child(icon(
                "search",
                15.,
                rgb(if active { p.accent } else { p.muted }),
            ))
            .child(
                rune::text_input(&self.course_search.edit, font_ui(13., 400.))
                    .key("course/search")
                    .label("Search course files")
                    .single_line()
                    .grow(1.)
                    .min_w(0.)
                    .color(rgb(p.foreground))
                    .placeholder("Search files", rgb(p.muted))
                    .on_edit(|s: &mut RustZone| &mut s.course_search.edit)
                    .on_submit(|_: &mut RustZone, tx| tx.blur()),
            );
        if active {
            bar = bar
                .child(crate::ui::count_badge(count.to_string(), count > 0))
                .child(
                    icon_button("course/search-clear", "close", "Clear search").on_press_tx(
                        |s: &mut RustZone, tx: &mut rune::Tx| {
                            s.course_search.edit.clear();
                            tx.focus("course/search", false);
                        },
                    ),
                );
        } else if !mobile {
            bar = bar.child(crate::ui::kbd("/"));
        }
        col()
            .w_full()
            .px(if mobile { 12. } else { 16. })
            .pt(if mobile {
                4.
            } else if self.course_tab == CourseTab::Files {
                8.
            } else {
                12.
            })
            .child(bar)
    }

    pub(crate) fn file_type_menu(&self) -> El {
        self.type_menu(
            "files/filter",
            "All types",
            &self.available_kinds,
            self.resource_filter.as_ref(),
            |s, selection| {
                s.resource_filters_open = false;
                s.resource_filter = selection;
                s.rebuild_rows();
            },
            |s| s.resource_filters_open = false,
        )
    }

    pub(super) fn type_menu(
        &self,
        anchor: &'static str,
        all_label: &'static str,
        kinds: &[String],
        current: Option<&String>,
        select: fn(&mut RustZone, Option<String>),
        close: fn(&mut RustZone),
    ) -> El {
        let p = palette();
        let mut items = col().w_full().gap(2.0);
        for selection in std::iter::once(None).chain(kinds.iter().map(Some)) {
            let active = current == selection;
            let kind = selection.map(String::as_str);
            let label = kind.map(kind_label).unwrap_or(all_label);
            let selection = selection.cloned();
            let mut option = row()
                .key(format!("{anchor}-{}", kind.unwrap_or("all")))
                .role("menuitem")
                .label(label)
                .focusable(true)
                .w_full()
                .h(34.0)
                .shrink_by(0.0)
                .px(10.0)
                .items_center()
                .justify_between()
                .radius(r_sm())
                .continuous_corners()
                .hover_fill(rgb(p.raised))
                .focus_highlight(tint(p.accent, 0x28))
                .cursor(Cursor::Pointer)
                .child(text(label).font(font_ui(13., 500.)).color(rgb(if active {
                    p.accent
                } else {
                    p.foreground
                })))
                .on_press(move |s: &mut RustZone| {
                    select(s, selection.clone());
                });
            if active {
                option = option
                    .fill(tint(p.accent, 0x1c))
                    .child(icon("check", 14., rgb(p.accent)));
            }
            items = items.child(option);
        }
        super::lecturer::anchored_popover(
            anchor,
            &format!("{anchor}-menu"),
            "Content type",
            rune::Side::Bottom,
            rune::Align::Start,
            180.,
            col()
                .key(format!("{anchor}-scroll"))
                .w_full()
                .min_h(0.)
                .max_h(344.)
                .scroll(scroll_spec())
                .child(items),
            close,
        )
    }

    fn course_files_view(&self, course_id: u64, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();

        let display_title = |r: &crate::ResourceRow| -> String {
            display_file_title(&r.title, &r.kind, r.topic.file())
        };

        let filters = super::lecturer::compact_dropdown_trigger(
            "files/filter",
            "filter",
            self.resource_filter
                .as_deref()
                .map(kind_label)
                .unwrap_or("All types"),
            self.resource_filters_open,
        )
        .focusable(true)
        .min_w(0.0)
        .shrink()
        .on_press(|s: &mut RustZone| s.resource_filters_open = !s.resource_filters_open);

        let mode_btn = |key: &str, ic: &str, hint: &str, target: ResourceViewMode| {
            let active = self.state.resource_view_mode == target;
            motion::interactive(
                el().key(key)
                    .size(28.0, 26.0)
                    .center()
                    .radius(r_sm())
                    .continuous_corners()
                    .fill(if active {
                        tint(p.accent, 0x26)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(if active {
                        tint(p.accent, 0x32)
                    } else {
                        rgb(p.raised)
                    })
                    .motion(motion::snappy())
                    .cursor(Cursor::Pointer)
                    .help(hint)
                    .on_press(move |s: &mut RustZone| {
                        s.state.resource_view_mode = target;
                        s.state.save();
                    })
                    .child(icon(
                        ic,
                        13.5,
                        if active { rgb(p.accent) } else { rgb(p.muted) },
                    )),
            )
        };

        let mode_switcher = row()
            .padding(3.0)
            .gap(2.0)
            .items_center()
            .radius(r_md())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .child(mode_btn(
                "files/mode-list",
                "list",
                "Grouped list view",
                ResourceViewMode::List,
            ))
            .child(mode_btn(
                "files/mode-compact",
                "compact",
                "Compact list view",
                ResourceViewMode::Compact,
            ))
            .child(mode_btn(
                "files/mode-grid",
                "grid",
                "Grid card view",
                ResourceViewMode::Grid,
            ));

        let indices = self.course_search.file_indices(&self.rows);
        let table = !is_mobile && self.state.resource_view_mode != ResourceViewMode::Grid;
        let show_folder =
            viewport_w >= 900. && self.state.resource_view_mode == ResourceViewMode::Compact;
        let created = table && self.has_creation_dates();
        let date_label = if created {
            "Date created"
        } else {
            "Date modified"
        };
        let default_folder_w = (viewport_w * 0.16).clamp(100.0, 200.0);
        let raw_folder_w = if self.state.files_col_folder > 0.0 {
            self.state.files_col_folder
        } else {
            default_folder_w
        };
        let raw_type_w = if self.state.files_col_type > 0.0 {
            self.state.files_col_type
        } else {
            92.0
        };
        let raw_date_w = if self.state.files_col_date > 0.0 {
            self.state.files_col_date
        } else {
            134.0
        };
        // Clamp column widths proportionally so Name always keeps at least 180px on narrow windows.
        let fixed_budget = (viewport_w - 48.0 - 28.0 - 142.0 - 36.0 - 180.0 - 50.0).max(200.0);
        let max_folder_w = (fixed_budget - 160.0).clamp(100.0, 420.0);
        let mut folder_width = raw_folder_w.clamp(80.0, max_folder_w);
        let mut type_width = raw_type_w.clamp(64.0, 220.0);
        let mut date_width = raw_date_w.clamp(90.0, 220.0);
        let sum_cols = (if show_folder { folder_width } else { 0.0 }) + type_width + date_width;
        if sum_cols > fixed_budget && sum_cols > 0.0 {
            let k = fixed_budget / sum_cols;
            folder_width = (folder_width * k).max(72.0);
            type_width = (type_width * k).max(58.0);
            date_width = (date_width * k).max(80.0);
        }
        let mut eligible = Vec::new();
        if table {
            eligible.extend(
                indices
                    .iter()
                    .map(|&i| &self.rows[i])
                    .filter(|r| r.selectable(self))
                    .map(|r| r.topic.topic_id),
            );
        }
        let selected = eligible
            .iter()
            .filter(|id| self.selected_downloads.contains(*id))
            .count();
        let download_label = if selected > 0 {
            format!("Download ({selected})")
        } else {
            "Download all".to_owned()
        };
        let action_controls = row()
            .items_center()
            .gap(8.0)
            .shrink_by(0.0)
            .child(mode_switcher)
            .child(
                button(
                    "files/sort",
                    format!("Sort: {}", self.state.resource_sort.label()),
                )
                .on_press(|s: &mut RustZone| {
                    s.state.resource_sort = s.state.resource_sort.next();
                    s.state.save();
                    s.sort_rows();
                }),
            )
            .child(if self.batch_cancel.is_some() {
                button_icon("files/download-cancel", "close", "Cancel download")
                    .on_press(|s: &mut RustZone| s.cancel_batch_download())
            } else {
                button_icon("files/download-all", "download", download_label)
                    .on_press(move |s: &mut RustZone| s.download_resources(selected > 0))
            });

        let controls = if is_mobile {
            let control_w = ((viewport_w - 32.0 - 36.0 - 16.0) / 2.0).max(64.0);
            let filter_pill = filters.max_w(control_w);
            let sort_pill =
                glass_pill_button("files/sort", "sort", self.state.resource_sort.label())
                    .max_w(control_w)
                    .on_press(|s: &mut RustZone| {
                        s.state.resource_sort = s.state.resource_sort.next();
                        s.state.save();
                        s.sort_rows();
                    });

            let dl_all_btn = if self.batch_cancel.is_some() {
                glass_circle_button("files/download-cancel", "close", "Cancel download")
                    .on_press(|s: &mut RustZone| s.cancel_batch_download())
            } else {
                glass_circle_button("files/download-all", "download", "Download all")
                    .on_press(|s: &mut RustZone| s.download_visible_resources())
            };

            row()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(
                    row()
                        .min_w(0.0)
                        .grow(1.0)
                        .flex_wrap()
                        .items_center()
                        .gap(8.0)
                        .child(filter_pill)
                        .child(sort_pill),
                )
                .child(dl_all_btn)
        } else {
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(filters)
                .child(action_controls)
        };

        let checkbox = move |key: String, label: &str, checked: bool, partial: bool| {
            let p = palette();
            let mut mark = el()
                .size(15., 15.)
                .radius(4.)
                .center()
                .border(1., rgb(p.muted));
            if checked || partial {
                mark = mark
                    .fill(rgb(p.accent))
                    .border(1., rgb(p.accent))
                    .child(if partial {
                        el().size(9., 2.).fill(rgb(p.panel))
                    } else {
                        icon("check", 12., rgb(p.panel))
                    });
            }
            icon_control(key, label, mark)
                .size(26., 30.)
                .focusable(true)
        };
        let desktop_row =
            move |state: &RustZone, ix: usize, row_ix: usize, compact: bool| {
                let Some(r) = state.rows.get(row_ix) else {
                    return el();
                };
                let p = palette();
                let (file_icon, color) = state.topic_icon(&r.topic, &r.kind, 28.0);
                let topic_open = Arc::clone(&r.topic);
                let topic_dl = Arc::clone(&r.topic);
                let tid = r.topic.topic_id;
                let title_note = r.title.clone();
                let is_dl = state.downloading.contains(&tid);
                let is_cached = r.is_cached;
                let is_pinned = state.state.is_topic_pinned(course_id, tid);
                let topic_copy = Arc::clone(&r.topic);
                let is_file = r.topic.file();
                let pin_btn = icon_control(
                    format!("file-pin/{tid}"),
                    if is_pinned {
                        "Unpin"
                    } else {
                        "Pin to dashboard"
                    },
                    icon(
                        if is_pinned { "star_filled" } else { "star" },
                        14.5,
                        if is_pinned {
                            rgb(p.yellow)
                        } else {
                            rgb(p.muted)
                        },
                    ),
                )
                .on_press(move |s: &mut RustZone| s.toggle_pin_topic_ui(course_id, tid));
                let note_btn = icon_button(format!("file-note/{tid}"), "file_text", "Notes")
                    .on_press(move |s: &mut RustZone| {
                        s.open_note_editor(course_id, tid, title_note.clone());
                    });
                let copy_btn = if is_file {
                    icon_button(
                        format!("file-copy/{tid}"),
                        "copy",
                        "Copy file to clipboard (y)",
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.yank_topic_file(Arc::clone(&topic_copy));
                    })
                } else {
                    el().size(34.0, 34.0)
                };
                let dl_btn = if is_dl {
                    el().size(34., 34.)
                        .center()
                        .help("Downloading…")
                        .child(icon("download", 16., rgb(p.yellow)))
                } else {
                    let (glyph, hint, color) = if is_cached {
                        ("folder_open", "Available offline · Show in folder", p.green)
                    } else {
                        ("download", "Download", p.foreground)
                    };
                    icon_control(format!("file-dl/{tid}"), hint, icon(glyph, 16., rgb(color)))
                        .on_press(move |s: &mut RustZone| {
                            s.resource(Arc::clone(&topic_dl), false, is_cached);
                        })
                };

                let mut item = row()
                    .key(format!("file-row/{tid}"))
                    .on_secondary_press_local(crate::context_menu::topic_handler(
                        course_id,
                        Arc::clone(&r.topic),
                    ))
                    .has_popup(rune::HasPopup::Menu)
                    .w_full()
                    .px(14.0)
                    .h(if compact { 46.0 } else { 52.0 })
                    .items_center()
                    .gap(10.0)
                    .fill(file_stripe(ix))
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.open_topic(Arc::clone(&topic_open)))
                    .child(
                        if r.selectable(state) {
                            let checked = state.selected_downloads.contains(&tid);
                            checkbox(
                                format!("files/select/{tid}"),
                                if checked {
                                    "Deselect file"
                                } else {
                                    "Select for download"
                                },
                                checked,
                                false,
                            )
                            .on_press(move |s: &mut RustZone| {
                                if !s.selected_downloads.remove(&tid) {
                                    s.selected_downloads.insert(tid);
                                }
                            })
                        } else {
                            el().size(26., 30.)
                        }
                        .shrink_by(0.),
                    )
                    .child(file_icon)
                    .child(
                        text(display_title(r))
                            .font(font_ui(13.0, 500.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    );
                if show_folder {
                    let folder = r.folder_label();
                    item = item.child(
                        folder_link(
                            text(folder)
                                .font(font_ui(11.5, 500.0))
                                .color(rgb(p.accent))
                                .truncate(),
                            r,
                        )
                        .w(folder_width)
                        .shrink_by(0.),
                    );
                }
                let date = r
                    .date(created)
                    .map(format_iso_short)
                    .unwrap_or_else(|| "—".into());
                let kind = if !is_file {
                    pill(kind_label(&r.kind), color)
                } else {
                    text(kind_label(&r.kind))
                        .font(font_ui(11.5, 400.))
                        .color(rgb(p.muted))
                        .truncate()
                };
                motion::interactive(
                    item.child(
                        row()
                            .w(type_width)
                            .shrink_by(0.0)
                            .items_center()
                            .child(kind),
                    )
                    .child(
                        text(date.split_whitespace().next().unwrap_or("—"))
                            .font(font_ui(11.5, 400.))
                            .color(rgb(p.muted))
                            .w(date_width)
                            .shrink_by(0.)
                            .help(&date)
                            .truncate(),
                    )
                    .child(
                        row()
                            .items_center()
                            .gap(2.0)
                            .shrink_by(0.0)
                            .child(pin_btn)
                            .child(note_btn)
                            .child(copy_btn)
                            .child(if r.topic.assessment_key().is_some() {
                                el().size(34., 34.)
                            } else {
                                dl_btn
                            }),
                    ),
                )
            };

        let mut body = col().w_full().gap(if is_mobile { 14.0 } else { 6.0 });

        let search = self.course_search_bar(indices.len(), is_mobile);
        if indices.is_empty() {
            body = body.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("folder", 28.0, rgb(p.muted)))
                    .child(caption("No matching files")),
            );
        } else if is_mobile {
            let mut folder_groups: Vec<(String, Vec<usize>)> = Vec::new();
            for &row_ix in indices.iter() {
                let r = &self.rows[row_ix];
                let folder_label = r
                    .folder
                    .rsplit('/')
                    .next()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("FILES")
                    .to_uppercase();
                if let Some(last) = folder_groups.last_mut()
                    && self.rows[last.1[0]].folder == r.folder
                {
                    last.1.push(row_ix);
                } else {
                    folder_groups.push((folder_label, vec![row_ix]));
                }
            }
            for (group, (folder_label, group_rows)) in folder_groups.into_iter().enumerate() {
                let hdr = el().pl(4.0).child(
                    text(folder_label)
                        .font(font_ui(11.0, 700.0))
                        .color(rgb(p.accent))
                        .truncate(),
                );
                let hdr = folder_link(hdr, &self.rows[group_rows[0]]);
                let mut card = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .clip_rounded(r_lg());
                card = self.windowed_rows(
                    card,
                    format!("files/mobile/{course_id}/{group}"),
                    group_rows,
                    56.0,
                    |state, ix, &row_ix| {
                        state
                            .rows
                            .get(row_ix)
                            .map(|r| format!("file-row/{}", r.topic.topic_id))
                            .unwrap_or_else(|| format!("missing/{ix}"))
                    },
                    move |state, ix, &row_ix| {
                        let Some(r) = state.rows.get(row_ix) else {
                            return el();
                        };
                        let p = palette();
                        let (file_icon, _) = state.topic_icon(&r.topic, &r.kind, 32.0);
                        let topic_open = Arc::clone(&r.topic);
                        let topic_dl = Arc::clone(&r.topic);
                        let tid = r.topic.topic_id;
                        let is_dl = state.downloading.contains(&tid);
                        let is_cached = r.is_cached;

                        let dl_btn = icon_button(
                            format!("file-dl/{tid}"),
                            if is_cached { "check" } else { "download" },
                            if is_cached { "Cached" } else { "Download" },
                        )
                        .on_press(move |s: &mut RustZone| {
                            s.resource(Arc::clone(&topic_dl), false, is_cached);
                        });

                        let mut item_row = row()
                            .key(format!("file-row/{tid}"))
                            .on_secondary_press_local(crate::context_menu::topic_handler(
                                course_id,
                                Arc::clone(&r.topic),
                            ))
                            .has_popup(rune::HasPopup::Menu)
                            .w_full()
                            .px(12.0)
                            .py(11.0)
                            .fill(file_stripe(ix))
                            .items_center()
                            .justify_between()
                            .gap(10.0)
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| s.open_topic(Arc::clone(&topic_open)))
                            .on_middle_press({
                                let url = r.topic.url.clone();
                                move |s: &mut RustZone, _| {
                                    if !url.is_empty() {
                                        s.open_url(&url);
                                    }
                                }
                            });
                        if ix > 0 {
                            item_row =
                                item_row.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                        }
                        item_row = item_row
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(file_icon)
                                    .child(
                                        text(r.title.as_str())
                                            .font(font_ui(13.5, 500.0))
                                            .color(rgb(p.foreground))
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .help_when_truncated(r.title.as_str())
                                            .truncate(),
                                    ),
                            )
                            .child(
                                row()
                                    .items_center()
                                    .gap(6.0)
                                    .shrink_by(0.0)
                                    .child(if is_dl {
                                        text("…").font(font_mono(11.0, 600.0)).color(rgb(p.yellow))
                                    } else {
                                        text(r.kind.as_str())
                                            .font(font_mono(10.5, 600.0))
                                            .color(rgb(if is_cached { p.green } else { p.muted }))
                                    })
                                    .child(if r.topic.assessment_key().is_some() {
                                        el()
                                    } else {
                                        dl_btn
                                    }),
                            );
                        motion::interactive_row(item_row)
                    },
                );
                body = body.child(col().w_full().gap(6.0).child(hdr).child(card));
            }
        } else if self.state.resource_view_mode == ResourceViewMode::Grid {
            let cols = ((viewport_w - 48.0) / 154.0).floor().max(1.0) as usize;
            let grid = self.windowed_rows(
                col().w_full().gap(8.0),
                format!("files/grid/{course_id}/{cols}"),
                (0..indices.len()).step_by(cols).collect(),
                136.0,
                |_, _, start| format!("file-grid-row/{start}"),
                move |state, _, &start| {
                    let p = palette();
                    let mut line = row().w_full().gap(8.0);
                    for ix in start..start + cols {
                        let cell = col().w(0.0).grow(1.0).min_w(0.0).h(128.0);
                        let Some(r) = indices.get(ix).and_then(|&i| state.rows.get(i)) else {
                            line = line.child(cell);
                            continue;
                        };
                        let (file_icon, _) = state.topic_icon(&r.topic, &r.kind, 48.0);
                        let topic = Arc::clone(&r.topic);
                        let title = display_title(r);
                        let tile = cell
                            .key(format!("file-grid/{}", topic.topic_id))
                            .on_secondary_press_local(crate::context_menu::topic_handler(
                                course_id,
                                Arc::clone(&topic),
                            ))
                            .has_popup(rune::HasPopup::Menu)
                            .help(title.clone())
                            .label(title.clone())
                            .cursor(Cursor::Pointer)
                            .radius(r_md())
                            .continuous_corners()
                            .hover_fill(rgb(p.raised))
                            .press_fill(tint(p.accent, 0x24))
                            .on_press(move |s: &mut RustZone| s.open_topic(Arc::clone(&topic)))
                            .items_center()
                            .pt(10.0)
                            .px(6.0)
                            .gap(9.0)
                            .child(file_icon)
                            .child(
                                text(crate::ui::breakable_name(&title))
                                    .w_full()
                                    .font(font_ui(12.0, 500.0))
                                    .color(rgb(p.foreground))
                                    .align(rune::Align::Center)
                                    .wrap()
                                    .max_lines(3),
                            );
                        line = line.child(motion::interactive(tile));
                    }
                    line
                },
            );
            body = body.child(grid);
        } else if self.state.resource_view_mode == ResourceViewMode::Compact {
            let mut card = col()
                .w_full()
                .radius(r_lg())
                .continuous_corners()
                .fill(rgb(p.panel))
                .clip_rounded(r_lg());
            card = self.windowed_rows(
                card,
                format!("files/compact/{course_id}"),
                indices.as_ref().clone(),
                46.0,
                |state, ix, &row_ix| {
                    state
                        .rows
                        .get(row_ix)
                        .map(|r| format!("file-row/{}", r.topic.topic_id))
                        .unwrap_or_else(|| format!("missing/{ix}"))
                },
                move |state, ix, &row_ix| desktop_row(state, ix, row_ix, true),
            );
            body = body.child(card);
        } else {
            // Clean single-line grouped list: merge all rows per folder so sections never split,
            // show breadcrumb context once in each section header, and keep rows crisp and single-line.
            let mut folder_groups: Vec<(String, String, String, Vec<usize>)> = Vec::new();
            let mut positions = std::collections::HashMap::<&str, usize>::new();
            for &row_ix in indices.iter() {
                let r = &self.rows[row_ix];
                let folder = r.folder.trim();
                if let Some(&pos) = positions.get(folder) {
                    folder_groups[pos].3.push(row_ix);
                } else {
                    positions.insert(folder, folder_groups.len());
                    let key = folder.to_owned();
                    let segments: Vec<&str> = key
                        .split('/')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .collect();
                    let title = segments
                        .last()
                        .copied()
                        .unwrap_or("Course Files")
                        .to_owned();
                    let parent = if segments.len() > 1 {
                        // Show up to the last two parent segments for concise orientation.
                        let start = segments.len().saturating_sub(3);
                        segments[start..segments.len() - 1].join(" / ")
                    } else {
                        String::new()
                    };
                    folder_groups.push((key, title, parent, vec![row_ix]));
                }
            }
            let mut groups_col = col().w_full().gap(18.0);
            for (group, (_, folder_title, folder_parent, group_rows)) in
                folder_groups.into_iter().enumerate()
            {
                let mut hdr_left = row().items_center().gap(8.0).grow(1.0).min_w(0.0).child(
                    text(folder_title)
                        .font(font_ui(12.5, 600.0))
                        .color(rgb(p.accent))
                        .truncate(),
                );
                if !folder_parent.is_empty() {
                    hdr_left = hdr_left.child(
                        text(folder_parent)
                            .font(font_ui(11.5, 400.0))
                            .color(rgb(p.muted))
                            .truncate(),
                    );
                }
                let hdr = row()
                    .w_full()
                    .px(4.0)
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .child(folder_link(hdr_left, &self.rows[group_rows[0]]))
                    .child(caption(format!("{}", group_rows.len())));
                let mut card = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .clip_rounded(r_lg());
                card = self.windowed_rows(
                    card,
                    format!("files/desktop/{course_id}/{group}"),
                    group_rows,
                    52.0,
                    |state, ix, &row_ix| {
                        state
                            .rows
                            .get(row_ix)
                            .map(|r| format!("file-row/{}", r.topic.topic_id))
                            .unwrap_or_else(|| format!("missing/{ix}"))
                    },
                    move |state, ix, &row_ix| desktop_row(state, ix, row_ix, false),
                );
                groups_col = groups_col.child(col().w_full().gap(6.0).child(hdr).child(card));
            }
            body = body.child(groups_col);
        }

        let mut panel = col().w_full().grow(1.).min_h(0.).child(search);
        let mut content = col()
            .w_full()
            .px(if is_mobile { 14.0 } else { 24.0 })
            .pb(104.);
        if table {
            let sort = match self.state.resource_sort {
                ResourceSort::Modified if !created => ResourceSort::DateNewest,
                other => other,
            };
            let heading = |label: &'static str, column: ResourceSort, descending: ResourceSort| {
                let next = if sort == column
                    || (column == ResourceSort::DateOldest && sort != descending)
                {
                    descending
                } else {
                    column
                };
                let active = sort == column || sort == descending;
                let color = rgb(if active { p.foreground } else { p.muted });
                let mut cell = row()
                    .key(format!("files/sort/{label}"))
                    .role("button")
                    .focusable(true)
                    .label(format!("Sort by {label}"))
                    .help(next.label())
                    .cursor(Cursor::Pointer)
                    .h(32.)
                    .items_center()
                    .gap(7.)
                    .radius(r_sm())
                    .hover_fill(rgb(p.raised))
                    .on_press(move |s: &mut RustZone| {
                        s.state.resource_sort = next;
                        s.state.save();
                        s.sort_rows();
                    })
                    .child(text(label).font(font_ui(12., 550.)).color(color));
                if active {
                    cell = cell.child(
                        text(if sort == column { "↑" } else { "↓" })
                            .font(font_ui(14., 600.))
                            .color(color),
                    );
                }
                cell
            };
            let all = selected > 0 && selected == eligible.len();
            let select = if eligible.is_empty() {
                el().size(26., 30.)
            } else {
                checkbox(
                    "files/select-all".into(),
                    if all {
                        "Deselect visible files"
                    } else {
                        "Select visible files for download"
                    },
                    all,
                    selected > 0 && !all,
                )
                .on_press(move |s: &mut RustZone| {
                    for &id in &eligible {
                        if all {
                            s.selected_downloads.remove(&id);
                        } else {
                            s.selected_downloads.insert(id);
                        }
                    }
                })
            };
            let divider = || el().size(1., 16.).fill(divider_subtle()).shrink_by(0.);
            let mut header = row()
                .w_full()
                .px(14.)
                .h(38.)
                .items_center()
                .gap(10.)
                .fill(rgb(p.panel))
                .radius(r_md())
                .child(select.shrink_by(0.))
                .child(
                    heading("Name", ResourceSort::Name, ResourceSort::NameDesc)
                        .grow(1.)
                        .min_w(0.),
                );
            if show_folder {
                let folder_handle = crate::layout::col_resize_handle("files/col/folder")
                    .on_drag(
                        move |s: &mut RustZone, drag: &mut rune::Drag, tx: &mut rune::Tx| match drag
                            .phase
                        {
                            rune::Phase::Down => {
                                drag.data = folder_width;
                            }
                            rune::Phase::Move => {
                                s.state.files_col_folder =
                                    (drag.data - drag.dx).clamp(80.0, max_folder_w);
                                tx.instant();
                            }
                            rune::Phase::Up => {
                                s.state.files_col_folder =
                                    (drag.data - drag.dx).clamp(80.0, max_folder_w);
                                s.state.save();
                            }
                        },
                    )
                    .on_double_press(|s: &mut RustZone| {
                        s.state.files_col_folder = 0.0;
                        s.state.save();
                    });
                header = header.child(folder_handle).child(
                    heading("Folder", ResourceSort::Folder, ResourceSort::FolderDesc)
                        .w((folder_width - 17.).max(48.))
                        .shrink_by(0.),
                );
            }
            let type_handle = crate::layout::col_resize_handle("files/col/type")
                .on_drag(
                    move |s: &mut RustZone, drag: &mut rune::Drag, tx: &mut rune::Tx| match drag
                        .phase
                    {
                        rune::Phase::Down => {
                            drag.data = type_width;
                        }
                        rune::Phase::Move => {
                            s.state.files_col_type = (drag.data - drag.dx).clamp(64.0, 220.0);
                            tx.instant();
                        }
                        rune::Phase::Up => {
                            s.state.files_col_type = (drag.data - drag.dx).clamp(64.0, 220.0);
                            s.state.save();
                        }
                    },
                )
                .on_double_press(|s: &mut RustZone| {
                    s.state.files_col_type = 92.0;
                    s.state.save();
                });
            let date_handle = crate::layout::col_resize_handle("files/col/date")
                .on_drag(
                    move |s: &mut RustZone, drag: &mut rune::Drag, tx: &mut rune::Tx| match drag
                        .phase
                    {
                        rune::Phase::Down => {
                            drag.data = date_width;
                        }
                        rune::Phase::Move => {
                            s.state.files_col_date = (drag.data - drag.dx).clamp(90.0, 220.0);
                            tx.instant();
                        }
                        rune::Phase::Up => {
                            s.state.files_col_date = (drag.data - drag.dx).clamp(90.0, 220.0);
                            s.state.save();
                        }
                    },
                )
                .on_double_press(|s: &mut RustZone| {
                    s.state.files_col_date = 134.0;
                    s.state.save();
                });
            header = header
                .child(type_handle)
                .child(
                    heading("Type", ResourceSort::Type, ResourceSort::TypeDesc)
                        .w((type_width - 17.).max(44.))
                        .shrink_by(0.),
                )
                .child(date_handle)
                .child(
                    heading(
                        date_label,
                        ResourceSort::DateOldest,
                        ResourceSort::DateNewest,
                    )
                    .w((date_width - 17.).max(64.))
                    .shrink_by(0.),
                )
                .child(divider())
                .child(
                    el().w(142.)
                        .shrink_by(0.)
                        .center()
                        .child(text("Actions").font(font_ui(12., 550.)).color(rgb(p.muted))),
                );
            panel = panel.child(
                col()
                    .w_full()
                    .px(24.)
                    .pt(12.)
                    .gap(8.)
                    .child(controls)
                    .child(header),
            );
            content = content.pt(4.);
        } else {
            content = content
                .pt(if is_mobile { 10. } else { 18. })
                .gap(14.)
                .child(controls);
        }
        let list = self.attach_pull_to_refresh(
            col()
                .key("scroll/resources")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(content.child(body)),
        );
        panel.child(list)
    }

    fn activity_row(&self, course_id: u64, ix: usize, is_mobile: bool, today: i64) -> El {
        let Some(post) = self
            .activity_cache
            .get(&course_id)
            .and_then(|posts| posts.get(ix))
        else {
            return el();
        };
        let p = palette();
        // Theme `muted` can be too faint for small text, so derive it from the foreground.
        let secondary = tint(p.foreground, 0x99);
        let key = activity_key(post, ix);

        let av_size = 32.0;
        let avatar = if let Some(path) = post.author_image.as_ref()
            && let Some(img) = self.cached_image(path).filter(|i| i.size().is_some())
        {
            el().size(av_size, av_size)
                .clip_rounded(av_size / 2.0)
                .shrink_by(0.0)
                .pixels_fit(img.pixels(), SurfaceFit::Fill)
        } else {
            let initials: String = post
                .author
                .split_whitespace()
                .filter_map(|w| w.chars().next())
                .take(2)
                .collect::<String>()
                .to_uppercase();
            // A steady color per author makes the feed quicker to scan.
            let colors = [p.accent, p.blue, p.green, p.purple];
            let color = colors[post
                .author
                .bytes()
                .fold(0usize, |h, b| h.wrapping_mul(31).wrapping_add(b.into()))
                % colors.len()];
            el().size(av_size, av_size)
                .radius(av_size / 2.0)
                .fill(tint(color, 0x26))
                .center()
                .shrink_by(0.0)
                .child(text(initials).font(font_ui(11.0, 700.0)).color(rgb(color)))
        };

        let date = post
            .published
            .as_deref()
            .map(format_iso_short)
            .unwrap_or_default();
        let mut date_label = post_date_label(&date, today);
        // Phones have no room for a name and a full date; older posts keep just the day.
        if is_mobile
            && !date_label.starts_with("Today")
            && let Some((day, _)) = date_label.split_once(',')
        {
            date_label = day.to_owned();
        }
        let read_title = format!("{} — {}", post.author, date);
        let comment = crate::ui::quiet_icon_button(
            format!("activity/comment/{ix}"),
            "discussion",
            "Comments in Brightspace",
        )
        .on_press(move |s: &mut RustZone| {
            let target = s
                .activity_cache
                .get(&course_id)
                .and_then(|list| list.get(ix))
                .map(|p| p.text.clone());
            s.activity_window(course_id, target.as_deref());
        });
        let read =
            crate::ui::quiet_icon_button(format!("read-post/{ix}"), "book", "Open in reader")
                .on_press(move |s: &mut RustZone| {
                    let html = s
                        .activity_cache
                        .get(&course_id)
                        .and_then(|list| list.get(ix))
                        .map(|p| p.html.clone())
                        .unwrap_or_default();
                    s.read_announcement(read_title.clone(), html, format!("/d2l/home/{course_id}"));
                });

        let mut body = col().grow(1.0).min_w(0.0).gap(6.0).child(
            row()
                .w_full()
                .h(32.0)
                .items_center()
                .gap(8.0)
                .child(
                    text(post.author.as_str())
                        .font(font_ui(13.5, 650.0))
                        .color(rgb(p.foreground))
                        .min_w(0.0)
                        .truncate(),
                )
                .child(
                    text(date_label)
                        .font(font_ui(11.5, 400.0))
                        .color(secondary)
                        .shrink_by(0.0)
                        .help(date),
                )
                .child(el().grow(1.0))
                .child(comment)
                .child(read),
        );

        let paras: Vec<&str> = post
            .text
            .split("\n\n")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();
        let long = post.text.chars().count() > if is_mobile { 220 } else { 360 }
            || paras.iter().flat_map(|s| s.lines()).count() > 5;
        let expanded = self.expanded_posts.contains(&key);
        let body_text = |s: &str| {
            text(s)
                .w_full()
                .max_w(860.0)
                .font(font_ui(13.0, 400.0).lh(crate::ui::fs(13.0) * 1.5))
                .color(tint(p.foreground, 0xe0))
                .wrap()
        };
        if long && !expanded {
            let flat = post.text.split_whitespace().collect::<Vec<_>>().join(" ");
            body = body.child(body_text(crate::notifications::post_preview(&flat)).max_lines(3));
        } else {
            for para in paras {
                body = body.child(body_text(para).selectable(true));
            }
        }
        if long {
            let toggle = key.clone();
            body = body.child(
                row().child(motion::interactive(
                    text(if expanded { "Show less" } else { "Show more" })
                        .key(format!("activity-more/{ix}"))
                        .role("button")
                        .focusable(true)
                        .py(2.0)
                        .font(font_ui(12.0, 600.0))
                        .color(rgb(p.accent))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            if !s.expanded_posts.remove(&toggle) {
                                s.expanded_posts.insert(toggle.clone());
                            }
                        }),
                )),
            );
        }

        if !post.attachments.is_empty() {
            let mut files = row().w_full().pt(2.0).gap(8.0).flex_wrap();
            for (aix, att) in post.attachments.iter().enumerate() {
                let (ic, color) = kind_icon_and_color(&att.kind);
                let att_clone = att.clone();
                files = files.child(motion::interactive(
                    row()
                        .key(format!("post-att/{ix}/{aix}"))
                        .role("button")
                        .label(&att.name)
                        .min_w(0.0)
                        .max_w(if is_mobile { 236.0 } else { 400.0 })
                        .h(if is_mobile { 38.0 } else { 32.0 })
                        .px(10.0)
                        .items_center()
                        .gap(8.0)
                        .radius(r_md())
                        .continuous_corners()
                        .fill(tint(p.foreground, 0x0a))
                        .border(1.0, divider_subtle())
                        .hover_fill(tint(p.foreground, 0x16))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            s.open_activity_attachment(att_clone.clone());
                        })
                        .child(icon(ic, 15.0, rgb(color)).shrink_by(0.0))
                        .child(
                            text(att.name.as_str())
                                .font(font_ui(12.0, 500.0))
                                .color(rgb(p.foreground))
                                .min_w(0.0)
                                .truncate()
                                .help_when_truncated(att.name.clone()),
                        ),
                ));
            }
            body = body.child(files);
        }

        let mut item = row()
            .key(key)
            .w_full()
            .items_start()
            .gap(12.0)
            .px(if is_mobile { 12.0 } else { 16.0 })
            .pt(10.0)
            .pb(14.0)
            .child(avatar)
            .child(body);
        if ix > 0 {
            item = item.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
        }
        item
    }

    fn course_activity_view(&self, course_id: u64, is_mobile: bool) -> El {
        let p = palette();
        let posts = self
            .activity_cache
            .get(&course_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let news: Vec<_> = self
            .news_cache
            .get(&course_id)
            .into_iter()
            .flatten()
            .filter(|n| !n.is_hidden)
            .collect();
        let now = now_unix_secs();

        // Left column: one compact panel of posts
        let mut feed = if is_mobile {
            col().w_full().min_w(0.0).gap(14.0)
        } else {
            col().grow(1.0).min_w(0.0).gap(14.0)
        };
        if self.has_teaching_access(course_id) {
            let mut title_row = row()
                .items_center()
                .gap(8.0)
                .child(icon("bell", 15.0, rgb(p.accent)))
                .child(
                    text("Activity")
                        .font(font_ui(15.0, 600.0))
                        .color(rgb(p.foreground)),
                );
            if !posts.is_empty() {
                title_row = title_row.child(pill(format!("{}", posts.len()), p.muted));
            }
            feed = feed.child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(12.0)
                    .child(title_row)
                    .child(
                        crate::ui::button_icon_accent("activity/create", "plus", "New post")
                            .h(34.0)
                            .on_press(move |s: &mut RustZone| s.activity_window(course_id, None)),
                    ),
            );
        }
        if posts.is_empty() {
            feed = feed.child(
                if self.loading
                    || self
                        .fetches
                        .contains((course_id, crate::fetch::Resource::Activity))
                {
                    col()
                        .w_full()
                        .py(56.0)
                        .center()
                        .child(crate::ui::loading_state(
                            "spinner/activity",
                            "Loading posts…",
                        ))
                } else {
                    col()
                        .w_full()
                        .py(48.0)
                        .center()
                        .gap(8.0)
                        .radius(r_lg())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .child(icon("bell", 24.0, rgb(p.muted)))
                        .child(caption("No posts to show."))
                },
            );
        }

        if !posts.is_empty() {
            let mounted = self.windowed_rows(
                col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle()),
                format!("course/posts/{course_id}"),
                (0..posts.len()).collect(),
                130.0,
                move |s, ix, _| {
                    s.activity_cache
                        .get(&course_id)
                        .and_then(|posts| posts.get(ix))
                        .map(|post| activity_key(post, ix))
                        .unwrap_or_else(|| format!("missing/{ix}"))
                },
                move |s, ix, _| s.activity_row(course_id, ix, is_mobile, now),
            );
            feed = feed.child(mounted);
        }

        // Course calendar and announcements
        let deadlines = self.course_calendar(course_id);
        let has_side = deadlines.is_some() || !news.is_empty();
        let mut sidebar = col().w_full().gap(14.0);

        if let Some(card) = deadlines {
            sidebar = sidebar.child(card);
        }

        if !news.is_empty() {
            let mut news_card = side_card().child(
                text("Announcements")
                    .px(14.0)
                    .pt(12.0)
                    .pb(6.0)
                    .font(font_ui(13.0, 650.0))
                    .color(rgb(p.foreground)),
            );
            for (ix, item) in news.into_iter().take(6).enumerate() {
                let date = item
                    .start_date
                    .as_deref()
                    .map(format_compact_due)
                    .map(|s| s.split(',').next().unwrap_or(&s).trim().to_owned())
                    .unwrap_or_default();
                let item_id = item.id;

                let item_row = row()
                    .key(format!("course-news/{ix}"))
                    .role("button")
                    .label(&item.title)
                    .w_full()
                    .px(14.0)
                    .py(8.0)
                    .items_center()
                    .gap(12.0)
                    .hover_fill(tint(p.foreground, 0x0e))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| {
                        if let Some(n) = s
                            .news_cache
                            .get(&course_id)
                            .and_then(|list| list.iter().find(|n| n.id == item_id))
                        {
                            let title = n.title.clone();
                            let html = n.body.html.clone();
                            s.read_announcement(title, html, format!("/d2l/home/{course_id}"));
                        }
                    })
                    .child(
                        text(item.title.as_str())
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate()
                            .help_when_truncated(item.title.clone()),
                    )
                    .child(
                        text(date)
                            .font(font_ui(11.5, 400.0))
                            .color(tint(p.foreground, 0x99))
                            .shrink_by(0.0),
                    );
                news_card = news_card.child(motion::interactive(item_row));
            }
            news_card = news_card.pb(6.0);
            sidebar = sidebar.child(news_card);
        }

        let scroller = |key: &'static str, content: El| {
            col()
                .key(key)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(content)
        };
        if is_mobile {
            let mut stacked = col()
                .w_full()
                .px(14.0)
                .pt(10.0)
                .pb(104.0)
                .gap(18.0)
                .child(feed);
            if has_side {
                stacked = stacked.child(sidebar);
            }
            return self.attach_pull_to_refresh(scroller("scroll/activity", stacked));
        }
        let feed = row().w_full().pt(10.0).pb(104.0).items_start().child(feed);
        if !has_side {
            return self.attach_pull_to_refresh(scroller("scroll/activity", feed.px(28.0)));
        }

        // Each side scrolls alone, so the calendar stays in view beside a long feed.
        let viewport_w = self.preview_display.lock().map(|d| d.0).unwrap_or(1080.0);
        let avail_w = (viewport_w - 56.0 - 20.0).max(560.0);
        let (left_w, _right_w, splitter) = crate::layout::two_pane_horizontal_splitter(
            "split/activity",
            crate::layout::SplitterStyle::Gap,
            avail_w,
            self.state.activity_split,
            0.68,
            340.0,
            240.0,
            |s| s.state.activity_split,
            |s, r| s.state.activity_split = r,
        );
        row()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .px(28.0)
            .items_stretch()
            .gap(10.0)
            .child(
                col()
                    .w(left_w.round())
                    .h_full()
                    .shrink_by(0.0)
                    .min_w(0.0)
                    .child(self.attach_pull_to_refresh(scroller("scroll/activity", feed))),
            )
            .child(splitter)
            .child(
                col()
                    .grow(1.0)
                    .h_full()
                    .min_w(0.0)
                    .child(scroller("scroll/activity-side", sidebar.pt(10.0).pb(104.0))),
            )
    }

    fn course_calendar(&self, course_id: u64) -> Option<El> {
        let p = palette();
        let index = self.feed_index();
        let deadlines = index
            .records
            .get(&course_id)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let now = now_unix_secs();

        if deadlines.is_empty() {
            return None;
        }
        // Theme `muted` can be too faint for small text, so derive it from the foreground.
        let secondary = tint(p.foreground, 0x99);
        let (y, m, _) = today_local_ymd();
        let (year, month) = super::courses::add_months(y, m, self.course_month_offset);
        let month_name = super::courses::month_name(month);
        let filter = self
            .course_calendar_day
            .map(|(y, m, d)| format!("{y:04}-{m:02}-{d:02}"))
            .or_else(|| (self.course_month_offset != 0).then(|| format!("{year:04}-{month:02}-")));
        let mut submitted_dls = Vec::new();
        let mut active_dls = Vec::new();
        let mut done_dls = Vec::new();
        let mut day_dls = Vec::new();
        for &(_, ix) in index.deadlines.iter().filter(|(cid, _)| *cid == course_id) {
            let dl = &deadlines[ix];
            if let Some(prefix) = &filter
                && dl
                    .calendar_date()
                    .is_some_and(|date| format_iso_short(date).starts_with(prefix))
            {
                day_dls.push(dl);
            }
            let (submitted, score) = self.deadline_status(course_id, dl);
            if submitted == Some(true) || score.is_some() {
                submitted_dls.push(dl);
            } else if dl.urgency(now) == DeadlineUrgency::Overdue {
                done_dls.push(dl);
            } else {
                active_dls.push(dl);
            }
        }
        active_dls.sort_by_key(|d| d.due_date.is_none());
        done_dls.reverse();

        let render_dl_item = |key_prefix: &str, ix: usize, dl: &crate::api::Deadline| {
            let is_event = dl.kind == DeadlineKind::Event;
            let is_assignment = dl.kind == DeadlineKind::Assignment;
            let (submitted, score) = self.deadline_status(course_id, dl);
            let is_sub = submitted == Some(true) || score.is_some();
            let urgency = dl.urgency(now);
            let due = dl
                .due_date
                .as_deref()
                .map(format_compact_due)
                .unwrap_or_else(|| {
                    if !is_assignment {
                        "No due date".into()
                    } else if is_sub {
                        "Submitted".into()
                    } else if submitted == Some(false) {
                        "No due date".into()
                    } else if self
                        .fetches
                        .contains((course_id, crate::fetch::Resource::Deadlines))
                    {
                        "Checking submission…".into()
                    } else {
                        "Submission status unavailable".into()
                    }
                });
            let cd = dl
                .due_date
                .as_deref()
                .and_then(|iso| crate::views::feeds::format_relative_countdown(iso, now));
            let dl_id = dl.id;

            let missed = !is_sub && urgency == DeadlineUrgency::Overdue && submitted == Some(false);
            let status_el = if let Some(sc) = &score {
                let short_sc = sc.split(" (").next().unwrap_or(sc).to_owned();
                pill(short_sc, p.green).help(sc.clone())
            } else if is_sub || missed {
                el()
            } else if urgency == DeadlineUrgency::Overdue {
                icon("clock", 12.5, rgb(p.muted))
            } else if let Some(cd) = cd {
                let c = if urgency == DeadlineUrgency::DueSoon {
                    p.yellow
                } else {
                    p.blue
                };
                pill(cd, c)
            } else {
                el()
            };

            // Finished work shows how it went; anything else shows what it is.
            let (glyph, color, hint) = match dl.kind {
                _ if is_sub => ("grade", p.green, "Submitted"),
                _ if missed => ("missed", p.red, "Not submitted"),
                DeadlineKind::Event => ("calendar", p.yellow, "Event"),
                DeadlineKind::Assignment => ("file_text", p.blue, "Assignment"),
                DeadlineKind::Quiz => ("clipboard-check", p.purple, "Quiz"),
            };
            motion::interactive(
                row()
                    .key(format!("course-dl/{key_prefix}/{ix}"))
                    .role("button")
                    .label(&dl.title)
                    .w_full()
                    .px(14.0)
                    .py(8.0)
                    .items_center()
                    .gap(10.0)
                    .hover_fill(tint(p.foreground, 0x0e))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| {
                        if is_event {
                            s.open_url(&format!("/d2l/le/calendar/{course_id}"));
                        } else if is_assignment {
                            s.open_assignment(course_id, dl_id, None);
                        } else {
                            s.open_quiz(course_id, dl_id);
                        }
                    })
                    .child(
                        el().size(30.0, 30.0)
                            .center()
                            .radius(r_md())
                            .continuous_corners()
                            .shrink_by(0.0)
                            .fill(tint(color, 0x18))
                            .help(hint)
                            .child(icon(glyph, 16.0, rgb(color))),
                    )
                    .child(
                        col()
                            .grow(1.0)
                            .min_w(0.0)
                            .gap(2.0)
                            .child(
                                text(dl.title.as_str())
                                    .font(font_ui(12.5, 500.0))
                                    .color(rgb(p.foreground))
                                    .max_lines(2)
                                    .help_when_truncated(dl.title.clone()),
                            )
                            .child(
                                text(due)
                                    .font(font_ui(11.5, 400.0))
                                    .color(secondary)
                                    .truncate(),
                            ),
                    )
                    .child(status_el.shrink_by(0.0)),
            )
        };

        // What is left to do comes first, with finished and past work one tab away.
        let lists = [
            ("active", "Open", active_dls),
            ("submitted", "Done", submitted_dls),
            ("done", "Past", done_dls),
        ];
        let shown = if lists[self.course_work_tab].2.is_empty() {
            0
        } else {
            self.course_work_tab
        };
        let mut tabs = row().w_full().px(8.0).pt(8.0).pb(4.0).gap(4.0).flex_wrap();
        for (ix, (key, title, items)) in lists.iter().enumerate() {
            if ix > 0 && items.is_empty() {
                continue;
            }
            let active = ix == shown;
            tabs = tabs.child(motion::interactive(
                row()
                    .key(format!("course-dl/toggle-{key}"))
                    .role("tab")
                    .focusable(true)
                    .label(format!("{title} ({})", items.len()))
                    .px(9.0)
                    .py(5.0)
                    .items_center()
                    .gap(6.0)
                    .radius(r_sm())
                    .continuous_corners()
                    .fill(if active {
                        tint(p.foreground, 0x16)
                    } else {
                        rune::Color::TRANSPARENT
                    })
                    .hover_fill(tint(p.foreground, if active { 0x1c } else { 0x10 }))
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| {
                        s.course_work_tab = ix;
                        s.course_work_all = false;
                    })
                    .child(
                        text(*title)
                            .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                            .color(if active { rgb(p.foreground) } else { secondary }),
                    )
                    .child(
                        text(items.len().to_string())
                            .font(font_ui(11.0, 500.0))
                            .color(if ix == 0 && !items.is_empty() {
                                rgb(p.accent)
                            } else {
                                secondary
                            }),
                    ),
            ));
        }
        let mut work = side_card().child(tabs);
        let (key, _, items) = &lists[shown];
        if items.is_empty() {
            work = work.child(
                row()
                    .w_full()
                    .px(16.0)
                    .pt(6.0)
                    .pb(14.0)
                    .items_center()
                    .gap(8.0)
                    .child(icon("check", 14.0, rgb(p.green)))
                    .child(
                        text("Nothing left to do")
                            .font(font_ui(12.5, 400.0))
                            .color(secondary),
                    ),
            );
        } else {
            // Finished lists run long and would push the calendar away.
            let limit = if shown == 0 || self.course_work_all {
                items.len()
            } else {
                5
            };
            for (ix, dl) in items.iter().take(limit).enumerate() {
                work = work.child(render_dl_item(key, ix, dl));
            }
            if items.len() > limit {
                work = work.child(motion::interactive(
                    text(format!("Show all {}", items.len()))
                        .key("course-dl/show-all")
                        .role("button")
                        .focusable(true)
                        .px(14.0)
                        .py(8.0)
                        .font(font_ui(12.0, 600.0))
                        .color(rgb(p.accent))
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut RustZone| s.course_work_all = true),
                ));
            }
            work = work.pb(6.0);
        }

        let mut header = row().w_full().h(34.0).pl(4.0).items_center().child(
            text(format!("{month_name} {year}"))
                .font(font_ui(13.0, 650.0))
                .color(rgb(p.foreground))
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
        );
        if filter.is_some() {
            header = header.child(motion::interactive(
                text("Today")
                    .key("activity/cal-reset")
                    .role("button")
                    .label("Return to this month")
                    .focusable(true)
                    .px(8.0)
                    .py(5.0)
                    .radius(r_sm())
                    .hover_fill(tint(p.foreground, 0x10))
                    .font(font_ui(12.0, 600.0))
                    .color(rgb(p.accent))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| {
                        s.course_month_offset = 0;
                        s.course_calendar_day = None;
                    }),
            ));
        }
        let header = header
            .child(
                icon_button("activity/cal-prev", "chevron-left", "Previous month").on_press(
                    |s: &mut RustZone| {
                        s.course_calendar_day = None;
                        s.course_month_offset -= 1;
                    },
                ),
            )
            .child(
                icon_button("activity/cal-next", "chevron", "Next month").on_press(
                    |s: &mut RustZone| {
                        s.course_calendar_day = None;
                        s.course_month_offset += 1;
                    },
                ),
            );
        let mut calendar = side_card().child(
            col()
                .key("activity/calendar")
                .w_full()
                .px(10.0)
                .pt(8.0)
                .pb(6.0)
                .gap(6.0)
                .child(header)
                .child(self.calendar_grid(now, year, month, crate::CalendarFor::Course(course_id))),
        );
        // A picked day opens under the grid, so the calendar never moves.
        if filter.is_some() {
            let label = match self.course_calendar_day {
                Some((_, _, d)) => format!("{d} {month_name}"),
                None => format!("All of {month_name}"),
            };
            calendar = calendar.child(crate::ui::h_divider()).child(
                row()
                    .w_full()
                    .px(14.0)
                    .pt(10.0)
                    .pb(if day_dls.is_empty() { 12.0 } else { 4.0 })
                    .gap(8.0)
                    .child(
                        text(label)
                            .font(font_ui(12.0, 600.0))
                            .color(rgb(p.foreground))
                            .grow(1.0),
                    )
                    .child(
                        text(if day_dls.is_empty() {
                            "Nothing due"
                        } else {
                            ""
                        })
                        .font(font_ui(12.0, 400.0))
                        .color(secondary),
                    ),
            );
            for (ix, dl) in day_dls.iter().enumerate() {
                calendar = calendar.child(render_dl_item("day", ix, dl));
            }
            if !day_dls.is_empty() {
                calendar = calendar.pb(6.0);
            }
        }

        Some(col().w_full().gap(14.0).child(work).child(calendar))
    }

    fn course_grades_list(&self, course_id: u64, is_mobile: bool) -> El {
        let p = palette();
        let mut list = col().w_full();
        let mut layout = col().w_full().gap(14.);
        let mut header = row().w_full().items_center().gap(10.).flex_wrap().child(
            text("Grades")
                .font(font_ui(if is_mobile { 20. } else { 24. }, 700.))
                .color(rgb(p.foreground)),
        );
        match self.grades_cache.get(&course_id) {
            Some(grades) if !grades.is_empty() => {
                let index = self.feed_index();
                let infos = &index.grades[&course_id];
                let comments = infos.iter().filter(|info| info.comment.is_some()).count();
                let marked = grades.iter().filter(|g| g.display_score() != "—").count();
                let (earned, possible) = grades
                    .iter()
                    .filter_map(|g| Some((g.weighted_numerator?, g.weighted_denominator?)))
                    .fold((0., 0.), |(n, d), (gn, gd)| (n + gn, d + gd));
                let mut hint = format!("{marked} of {} marked", grades.len());
                if let Some(pair) = grade_pair(Some(earned), Some(possible)) {
                    hint.push_str(&format!(", {pair} weight earned"));
                }
                if !is_mobile {
                    header = header.child(
                        small(format!("{marked}/{}", grades.len()))
                            .font(font_ui(14., 500.))
                            .help(hint),
                    );
                }
                let calc_active = self.what_if_open;
                let color = if calc_active { p.accent } else { p.foreground };
                let calculator =
                    motion::interactive(
                        row()
                            .key("grades/what-if-toggle")
                            .role("button")
                            .focusable(true)
                            .label("What-If calculator")
                            .help("What-If calculator")
                            .items_center()
                            .gap(7.)
                            .px(12.)
                            .h(if is_mobile { 44. } else { 40. })
                            .radius(r_md())
                            .continuous_corners()
                            .fill(tint(color, if calc_active { 0x20 } else { 0x0a }))
                            .hover_fill(tint(color, if calc_active { 0x2a } else { 0x14 }))
                            .border(1., divider_subtle())
                            .cursor(Cursor::Pointer)
                            .on_press(|s: &mut RustZone| s.what_if_open = !s.what_if_open)
                            .child(icon("question-calculator", 15., rgb(color)))
                            .children(calc_active.then(|| {
                                text("What-If").font(font_ui(12., 600.)).color(rgb(color))
                            })),
                    );
                let mut order: Vec<_> = (0..grades.len()).collect();
                let sort = match self.course_grade_sort {
                    GradeSort::Feedback if comments == 0 => GradeSort::Course,
                    mode => mode,
                };
                match sort {
                    GradeSort::Course => {}
                    GradeSort::Feedback => order.sort_by_key(|&ix| infos[ix].comment.is_none()),
                    GradeSort::Highest | GradeSort::Lowest => {
                        order.sort_by(|&a, &b| {
                            match (grade_fraction(&grades[a]), grade_fraction(&grades[b])) {
                                (Some(a), Some(b)) if sort == GradeSort::Highest => b.total_cmp(&a),
                                (Some(a), Some(b)) => a.total_cmp(&b),
                                (a, b) => b.is_some().cmp(&a.is_some()),
                            }
                        });
                    }
                }
                header = header.child(el().grow(1.));
                if is_mobile {
                    if grades.len() > 1 {
                        header = header.child(grade_sort_button(sort, comments));
                    }
                    header = header.child(calculator);
                } else {
                    header = header.child(calculator);
                    if grades.len() > 1 {
                        header = header.child(grade_sort_control(sort, comments));
                    }
                }
                let mut table = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1., divider_subtle())
                    .clip_rounded(r_lg());
                if !is_mobile {
                    let labels = [
                        "Grade item",
                        "Points",
                        "Weight achieved",
                        "Grade",
                        "Feedback and assessments",
                    ]
                    .map(|label| {
                        col().child(
                            text(label)
                                .font(font_ui(12., 600.))
                                .color(tint(p.foreground, 0xc0))
                                .wrap(),
                        )
                    });
                    table = table.child(
                        grade_columns(labels)
                            .key("grades/columns")
                            .py(12.)
                            .fill(tint(p.foreground, 0x08)),
                    );
                }
                list = self.windowed_rows(
                    list,
                    format!("course/grades/{course_id}"),
                    order,
                    if is_mobile { 70. } else { 66. },
                    move |_, _, ix| format!("cgrade/{course_id}/{ix}"),
                    move |s, position, &ix| {
                        let Some(g) = s.grades_cache.get(&course_id).and_then(|v| v.get(ix)) else {
                            return el();
                        };
                        let p = palette();
                        let info = &index.grades[&course_id][ix];
                        let ratio = grade_fraction(g);
                        let color = match ratio {
                            Some(r) if r >= 0.7 => p.green,
                            Some(r) if r >= 0.4 => p.yellow,
                            Some(_) => p.red,
                            None => p.foreground,
                        };
                        let score = col().key(format!("grades/score/{ix}")).child(
                            text(
                                g.display_score()
                                    .replace(" %", if is_mobile { "%" } else { " %" }),
                            )
                            .font(font_ui(16., 700.))
                            .color(rgb(color))
                            .wrap(),
                        );
                        let content = if is_mobile {
                            let key = format!("grades/feedback/{course_id}/{ix}");
                            let open = s.expanded_posts.contains(&key);
                            grade_phone_row(
                                g,
                                info.comment.as_deref(),
                                score,
                                key,
                                open,
                                info.expanded(s, course_id, g),
                            )
                        } else {
                            let mut name = col().gap(4.).child(
                                text(g.grade_object_name.as_str())
                                    .font(font_ui(14., 600.))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            );
                            if let Some(date) = g.released_date.as_deref().filter(|d| !d.is_empty())
                            {
                                name = name.child(
                                    caption(format!(
                                        "Released {}",
                                        super::assignment::assignment_date(date)
                                    ))
                                    .wrap(),
                                );
                            }
                            let points = grade_pair(g.points_numerator, g.points_denominator);
                            let weight = grade_pair(g.weighted_numerator, g.weighted_denominator);
                            let mut feedback = col().gap(7.);
                            if let Some(comment) = &info.comment {
                                feedback = feedback.child(
                                    text(comment.clone())
                                        .font(font_ui(13., 400.))
                                        .color(rgb(p.foreground))
                                        .wrap(),
                                );
                            }
                            use super::feeds::GradeTarget;
                            let (label, glyph) = match info.target {
                                GradeTarget::Assignment(_) => ("View assignment", "chevron"),
                                GradeTarget::Quiz(_) => ("View quiz", "chevron"),
                                GradeTarget::Details if info.expanded(s, course_id, g) => {
                                    ("Hide grade details", "chevron")
                                }
                                GradeTarget::Details => ("View grade details", "chevron"),
                            };
                            feedback = feedback.child(
                                row()
                                    .items_center()
                                    .gap(5.)
                                    .child(
                                        text(label)
                                            .font(font_ui(12., 550.))
                                            .color(rgb(p.accent))
                                            .wrap(),
                                    )
                                    .child(icon(glyph, 13., rgb(p.accent))),
                            );
                            let cell = |value: Option<String>| {
                                let mut cell = col();
                                if let Some(value) = value {
                                    cell = cell.child(
                                        text(value)
                                            .font(font_ui(13., 500.))
                                            .color(rgb(p.foreground))
                                            .wrap(),
                                    );
                                }
                                cell
                            };
                            grade_columns([name, cell(points), cell(weight), score, feedback])
                                .py(16.)
                        };
                        let mut item = col()
                            .key(format!("cgrade/{course_id}/{ix}"))
                            .w_full()
                            .hover_fill(tint(p.foreground, 0x06));
                        if !is_mobile || position > 0 {
                            item = item.child(el().w_full().h(1.).fill(divider_subtle()));
                        }
                        info.interactive_row(s, course_id, g, item.child(content))
                    },
                );
                layout = layout.child(header);
                if let Some(summary) = grade_summary(grades, is_mobile) {
                    layout = layout.child(summary);
                }
                if self.what_if_open {
                    let overrides: std::collections::HashMap<String, f64> = self
                        .what_if_overrides
                        .iter()
                        .filter_map(|((cid, gid), &val)| {
                            (*cid == course_id).then_some((gid.clone(), val))
                        })
                        .collect();
                    let items = crate::grade_calc::build_items(grades, &overrides);
                    let summary = crate::grade_calc::summarize(&items);
                    let outcome = crate::grade_calc::needed_for_target(&items, self.what_if_target);

                    let proj_val = summary.projected_pct.unwrap_or(0.0);
                    let projected_str = summary
                        .projected_pct
                        .map(|v| format!("{v:.1}%"))
                        .unwrap_or_else(|| "—".into());
                    let proj_color = match summary.projected_pct {
                        Some(v) if v >= 70.0 => p.green,
                        Some(v) if v >= 40.0 => p.yellow,
                        Some(_) => p.red,
                        None => p.foreground,
                    };
                    let subtitle_str = match (summary.current_pct, summary.projected_pct) {
                        (Some(cur), Some(proj)) if summary.has_overrides => {
                            let delta = proj - cur;
                            let sign = if delta >= 0.0 { "+" } else { "" };
                            format!("Current {cur:.1}% ({sign}{delta:.1}%)")
                        }
                        (Some(cur), _) => format!("Current average {cur:.1}%"),
                        _ => "Adjust sliders below to estimate your grade".into(),
                    };

                    let (outcome_icon, outcome_text, outcome_color) = match outcome {
                        crate::grade_calc::TargetOutcome::AlreadyMet => (
                            "check",
                            format!("Target {:.0}% reached", self.what_if_target),
                            p.green,
                        ),
                        crate::grade_calc::TargetOutcome::NeededPct(n) => (
                            "grade",
                            format!(
                                "Need {n:.1}% on remaining work for {:.0}%",
                                self.what_if_target
                            ),
                            if n <= 75.0 { p.accent } else { p.yellow },
                        ),
                        crate::grade_calc::TargetOutcome::Unreachable { max_possible } => {
                            ("close", format!("Max possible {max_possible:.1}%"), p.red)
                        }
                        crate::grade_calc::TargetOutcome::NoRemainingWeight => {
                            ("check", "All grade items scored".into(), p.muted)
                        }
                    };

                    let status_badge = row()
                        .items_center()
                        .gap(6.)
                        .px(10.)
                        .py(5.)
                        .radius(r_pill())
                        .fill(tint(outcome_color, 0x18))
                        .border(1., tint(outcome_color, 0x38))
                        .child(icon(outcome_icon, 13., rgb(outcome_color)))
                        .child(
                            text(outcome_text)
                                .font(font_ui(12., 600.))
                                .color(rgb(outcome_color)),
                        );

                    let bar_frac = (proj_val as f32 / 100.0).clamp(0.0, 1.0);
                    let progress_bar = row()
                        .w_full()
                        .h(6.)
                        .radius(3.)
                        .clip_rounded(3.)
                        .fill(tint(p.foreground, 0x10))
                        .child(
                            el().w(0.)
                                .h_full()
                                .grow(bar_frac)
                                .radius(3.)
                                .fill(rgb(proj_color)),
                        )
                        .child(el().w(0.).h_full().grow((1.0 - bar_frac).max(0.0)));

                    let mut target_seg = row()
                        .items_center()
                        .padding(3.)
                        .gap(2.)
                        .radius(r_pill())
                        .fill(rgb(p.background))
                        .border(1., divider_subtle());
                    for &(label, pct) in crate::grade_calc::TARGET_PRESETS {
                        let active = (self.what_if_target - pct).abs() < 0.1;
                        target_seg = target_seg.child(
                            el().key(format!("whatif/target/{pct}"))
                                .px(if is_mobile { 8. } else { 11. })
                                .py(4.5)
                                .radius(r_pill())
                                .fill(if active {
                                    rgb(p.raised)
                                } else {
                                    rune::Color::TRANSPARENT
                                })
                                .hover_fill(if active {
                                    rgb(p.raised)
                                } else {
                                    tint(p.foreground, 0x08)
                                })
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| s.what_if_target = pct)
                                .child(
                                    text(label)
                                        .font(font_ui(11.5, if active { 600. } else { 500. }))
                                        .color(rgb(if active { p.foreground } else { p.muted })),
                                ),
                        );
                    }

                    let mut target_bar = row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(10.)
                        .flex_wrap()
                        .child(
                            row()
                                .items_center()
                                .gap(10.)
                                .flex_wrap()
                                .child(caption("Target"))
                                .child(target_seg),
                        );
                    if summary.has_overrides {
                        target_bar = target_bar.child(
                            el().key("whatif/reset")
                                .px(10.)
                                .py(5.)
                                .radius(r_pill())
                                .fill(tint(p.foreground, 0x08))
                                .hover_fill(tint(p.red, 0x1a))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.what_if_overrides.retain(|(cid, _), _| *cid != course_id);
                                })
                                .child(
                                    text("Reset all")
                                        .font(font_ui(11.5, 600.))
                                        .color(rgb(p.muted)),
                                ),
                        );
                    }

                    let mut item_rows = col().w_full();
                    for (ix, item) in items.iter().enumerate() {
                        let gid = item.id.clone();
                        let val = item.effective_pct();
                        let slider_val = val.unwrap_or(70.0) as f32;
                        let val_label = val
                            .map(|v| format!("{v:.0}%"))
                            .unwrap_or_else(|| "—".into());
                        let is_overridden = item.override_pct.is_some();
                        let sub = match item.actual_pct {
                            Some(a) if is_overridden => format!("Actual {a:.0}%"),
                            Some(_) => "Graded".into(),
                            None if is_overridden => "Hypothetical".into(),
                            None => "Ungraded".into(),
                        };

                        let gid_slide = gid.clone();
                        let slider = crate::syntax::slider(
                            format!("whatif/slider/{course_id}/{ix}"),
                            slider_val,
                            0.0,
                            100.0,
                            1.0,
                            rgb(if is_overridden { p.accent } else { p.muted }),
                            true,
                            move |s: &mut RustZone, v, _, _| {
                                s.what_if_overrides
                                    .insert((course_id, gid_slide.clone()), v.round() as f64);
                            },
                        );

                        let mut readout = row().items_center().gap(6.).shrink_by(0.).child(
                            text(val_label)
                                .w(40.)
                                .align(rune::Align::End)
                                .font(font_mono(13., 700.))
                                .color(rgb(if is_overridden {
                                    p.accent
                                } else {
                                    p.foreground
                                })),
                        );
                        if is_overridden {
                            let gid_c = gid.clone();
                            readout = readout.child(
                                icon_button(
                                    format!("whatif/clr/{course_id}/{ix}"),
                                    "close",
                                    "Reset to actual grade",
                                )
                                .size(22., 22.)
                                .on_press(
                                    move |s: &mut RustZone| {
                                        s.what_if_overrides.remove(&(course_id, gid_c.clone()));
                                    },
                                ),
                            );
                        } else {
                            readout = readout.child(el().size(22., 22.));
                        }

                        let title_col = col()
                            .gap(2.)
                            .child(
                                text(item.name.clone())
                                    .font(font_ui(13., 550.))
                                    .color(rgb(p.foreground))
                                    .wrap(),
                            )
                            .child(caption(sub));

                        let row_body = if is_mobile {
                            col()
                                .w_full()
                                .px(16.)
                                .py(11.)
                                .gap(8.)
                                .child(
                                    row()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(10.)
                                        .child(title_col.w(0.).grow(1.).min_w(0.))
                                        .child(readout),
                                )
                                .child(slider.w_full())
                        } else {
                            row()
                                .w_full()
                                .items_center()
                                .px(20.)
                                .py(11.)
                                .gap(18.)
                                .child(title_col.w(0.).grow(1.2).min_w(0.))
                                .child(col().w(220.).shrink_by(0.).child(slider))
                                .child(readout)
                        };

                        item_rows = item_rows
                            .child(el().w_full().h(1.).fill(divider_subtle()))
                            .child(row_body);
                    }

                    let calc_card = col()
                        .key(format!("grades/whatif-card/{course_id}"))
                        .w_full()
                        .radius(r_lg())
                        .continuous_corners()
                        .clip_rounded(r_lg())
                        .fill(rgb(p.panel))
                        .border(1., divider_subtle())
                        .child(
                            col()
                                .w_full()
                                .padding(if is_mobile { 16. } else { 20. })
                                .gap(14.)
                                .child(
                                    row()
                                        .w_full()
                                        .items_center()
                                        .justify_between()
                                        .gap(12.)
                                        .flex_wrap()
                                        .child(
                                            col()
                                                .gap(2.)
                                                .child(
                                                    text(projected_str)
                                                        .font(font_ui(28., 700.))
                                                        .color(rgb(proj_color)),
                                                )
                                                .child(caption(subtitle_str)),
                                        )
                                        .child(status_badge),
                                )
                                .child(progress_bar)
                                .child(target_bar),
                        )
                        .child(item_rows);
                    layout = layout.child(calc_card);
                }
                layout = layout.child(table.child(list));
            }
            _ => {
                list = list.child(
                    col()
                        .w_full()
                        .py(56.0)
                        .center()
                        .gap(8.0)
                        .child(icon("grade", 28.0, rgb(palette().muted)))
                        .child(caption("No grades published for this course yet.")),
                );
                layout = layout.child(header).child(list);
            }
        }
        self.attach_pull_to_refresh(
            col()
                .key("scroll/course-grades")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 24.0 })
                        .pt(if is_mobile { 4.0 } else { 10.0 })
                        .pb(104.0)
                        .child(layout),
                ),
        )
    }

    fn course_quizzes_view(&self, course_id: u64, is_mobile: bool) -> El {
        let p = palette();
        let mut list = col().w_full().gap(10.0);

        if self.course_quizzes_loading.contains(&course_id)
            && !self.course_quizzes.contains_key(&course_id)
        {
            list = list.child(
                col()
                    .w_full()
                    .py(64.0)
                    .center()
                    .child(crate::ui::loading_state(
                        "spinner/quizzes",
                        "Loading quizzes…",
                    )),
            );
        } else if let Some(items) = self.course_quizzes.get(&course_id)
            && !items.is_empty()
        {
            let mut active = Vec::new();
            let mut past = Vec::new();
            for (index, item) in items.iter().enumerate() {
                match item.availability {
                    crate::quiz::QuizAvailability::Open
                    | crate::quiz::QuizAvailability::NotYetOpen => active.push(index),
                    _ => past.push(index),
                }
            }

            let columns = |name: El, status: El, attempts: El, score: El, action: El| {
                row()
                    .w_full()
                    .items_center()
                    .gap(12.)
                    .px(16.)
                    .child(name.w(0.).min_w(0.).grow(1.))
                    .child(status.w(104.))
                    .child(attempts.w(86.))
                    .child(score.w(94.))
                    .child(action.w(84.))
            };
            let mut heading = row().w_full().items_center().gap(10.).child(
                text("Quizzes")
                    .font(font_ui(if is_mobile { 20. } else { 24. }, 700.))
                    .color(rgb(p.foreground)),
            );
            if !is_mobile {
                heading = heading.child(small(items.len().to_string()).font(font_ui(14., 500.)));
            } else if let Some(average) = quiz_average(items) {
                heading = heading
                    .child(el().grow(1.))
                    .child(small(format!("Average {}", percent_label(average))));
            }
            list = list.gap(14.).child(heading);
            if !is_mobile {
                list = list.child(quiz_summary(items));
            }
            for (title, quizzes) in [("Current quizzes", active), ("Past quizzes", past)] {
                if quizzes.is_empty() {
                    continue;
                }
                let label = |name: &str| {
                    col().child(
                        text(name.to_owned())
                            .font(font_ui(12., 600.))
                            .color(tint(p.foreground, 0xc0)),
                    )
                };
                let header = if is_mobile {
                    label(title.trim_end_matches(" quizzes")).px(14.)
                } else {
                    columns(
                        label(title),
                        label("Status"),
                        label("Attempts"),
                        label("Score"),
                        el(),
                    )
                };
                let mut table = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1., divider_subtle())
                    .clip_rounded(r_lg())
                    .child(header.w_full().py(12.).fill(tint(p.foreground, 0x08)));
                let rows = self.windowed_rows(
                    col().w_full(),
                    format!("course/{course_id}/{title}"),
                    quizzes,
                    if is_mobile { 66. } else { 62. },
                    |_, _, index| format!("course/quiz-row/{index}"),
                    move |s, _, &index| {
                        let Some(q) = s
                            .course_quizzes
                            .get(&course_id)
                            .and_then(|items| items.get(index))
                        else {
                            return el();
                        };
                        let id = q.quiz_id;
                        let shell = |body: El| {
                            motion::interactive(
                                col()
                                    .key(format!("course-quiz/{id}"))
                                    .w_full()
                                    .border_sides([1., 0., 0., 0.], divider_subtle())
                                    .hover_fill(rgb(palette().raised))
                                    .cursor(Cursor::Pointer)
                                    .help("View quiz details and attempts")
                                    .on_press(move |s: &mut RustZone| s.open_quiz(course_id, id))
                                    .child(body),
                            )
                        };
                        if is_mobile {
                            return shell(quiz_phone_row(q));
                        }
                        let p = palette();
                        use crate::quiz::QuizAvailability::*;
                        let history = q.history.as_ref();
                        let exhausted = !q.unlimited_attempts
                            && history
                                .zip(q.attempts_allowed)
                                .is_some_and(|(h, limit)| h.used >= limit as usize);
                        let (state, color) = match q.availability {
                            Open if history.is_some_and(|h| h.ongoing) => ("In progress", p.yellow),
                            Open if exhausted => ("Limit reached", p.muted),
                            Open => ("Open", p.green),
                            NotYetOpen => ("Upcoming", p.yellow),
                            Closed => ("Closed", p.muted),
                            Inactive => ("Unavailable", p.muted),
                            NoAttemptsLeft => ("Limit reached", p.muted),
                        };
                        let status = row().items_center().child(pill(state, color));
                        let limit = if q.unlimited_attempts {
                            Some("∞".to_string())
                        } else {
                            q.attempts_allowed.map(|v| v.to_string())
                        };
                        let count = match (history, limit) {
                            (Some(h), Some(limit)) => format!("{} / {limit}", h.used),
                            (Some(h), None) => format!("{} used", h.used),
                            (None, _) if q.unlimited_attempts => "Unlimited".into(),
                            (None, Some(limit)) => format!("Up to {limit}"),
                            _ => "See details".into(),
                        };
                        let attempts = col()
                            .key(format!("quiz-count/{id}"))
                            .help(if q.unlimited_attempts {
                                "Unlimited attempts"
                            } else {
                                "Attempts used and allowed"
                            })
                            .child(
                                text(count)
                                    .font(font_ui(12.5, 500.))
                                    .color(tint(p.foreground, 0xc8))
                                    .wrap(),
                            );
                        let mut name = col().gap(4.).child(
                            row()
                                .w_full()
                                .gap(7.)
                                .items_center()
                                .child(
                                    text(q.name.clone())
                                        .font(font_ui(14., 600.))
                                        .color(rgb(p.foreground))
                                        .wrap()
                                        .min_w(0.),
                                )
                                .child(if q.requires_password {
                                    icon("lock", 13., rgb(p.muted))
                                } else {
                                    el()
                                }),
                        );
                        let mut details = row().w_full().items_center().gap(10.).flex_wrap();
                        if let Some(minutes) = q.time_limit_minutes {
                            details = details.child(
                                row()
                                    .items_center()
                                    .gap(4.)
                                    .child(icon("clock", 12., rgb(p.muted)))
                                    .child(caption(format!("{minutes} min"))),
                            );
                        }
                        for (label, date) in [
                            (
                                "Opens",
                                q.start_date
                                    .as_deref()
                                    .filter(|_| q.availability == NotYetOpen),
                            ),
                            ("Due", q.due_date.as_deref()),
                            ("Closes", q.end_date.as_deref()),
                        ] {
                            if let Some(date) = date {
                                if label == "Closes" && q.due_date.as_deref() == Some(date) {
                                    continue;
                                }
                                details = details.child(
                                    caption(format!("{label} {}", format_compact_due(date))).wrap(),
                                );
                            }
                        }
                        if q.time_limit_minutes.is_some()
                            || (q.availability == NotYetOpen && q.start_date.is_some())
                            || q.due_date.is_some()
                            || q.end_date.is_some()
                        {
                            name = name.child(details);
                        }
                        let mut score = col().key(format!("quiz-score/{id}")).gap(2.);
                        if let Some(grade) = history.and_then(|h| h.grade.as_deref()) {
                            let (primary, points) = quiz_score_parts(grade);
                            let color = match primary
                                .strip_suffix('%')
                                .and_then(|v| v.parse::<f64>().ok())
                            {
                                Some(v) if v >= 70. => p.green,
                                Some(v) if v >= 40. => p.yellow,
                                Some(_) => p.red,
                                None => p.foreground,
                            };
                            score = score.child(
                                text(primary.to_owned())
                                    .font(font_ui(15., 650.))
                                    .color(rgb(color))
                                    .wrap(),
                            );
                            if let Some(points) = points {
                                score = score.child(caption(points.replace('/', " / ")).wrap());
                            }
                        }
                        let review = history.and_then(|h| h.review);
                        let label = if review.is_some() {
                            "Review"
                        } else {
                            "Details"
                        };
                        let hint = if review.is_some() {
                            "Review latest completed attempt"
                        } else {
                            "View quiz details and attempts"
                        };
                        let action = motion::interactive(
                            row()
                                .key(format!("quiz-review/{id}"))
                                .role("button")
                                .focusable(true)
                                .label(hint)
                                .help(hint)
                                .items_center()
                                .justify_center()
                                .gap(5.)
                                .h(34.)
                                .px(8.)
                                .radius(r_md())
                                .hover_fill(tint(p.accent, 0x18))
                                .cursor(Cursor::Pointer)
                                .on_press(move |s: &mut RustZone| {
                                    s.open_quiz_view(course_id, id, review)
                                })
                                .child(text(label).font(font_ui(12.5, 600.)).color(rgb(p.accent)))
                                .child(icon("chevron", 13., rgb(p.accent))),
                        );
                        shell(columns(name, status, attempts, score, action).py(12.))
                    },
                );
                table = table.child(rows);
                list = list.child(table);
            }
        } else {
            list = list.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("clipboard-check", 28.0, rgb(p.muted)))
                    .child(caption("No quizzes in this course.")),
            );
        }

        self.attach_pull_to_refresh(
            col()
                .key("scroll/course-quizzes")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 24.0 })
                        .pt(if is_mobile { 4.0 } else { 10.0 })
                        .pb(104.0)
                        .child(list),
                ),
        )
    }
}

#[test]
fn quiz_scores_keep_non_numeric_grades_intact() {
    assert_eq!(quiz_score_parts("57/59  96.61%"), ("96.61%", Some("57/59")));
    assert_eq!(quiz_score_parts("100/100  100%"), ("100%", Some("100/100")));
    assert_eq!(quiz_score_parts("Pending review"), ("Pending review", None));
}

#[test]
fn quiz_scores_become_percentages() {
    use crate::quiz::score_percent;
    assert_eq!(score_percent("57/59  96.61%"), Some(96.61));
    assert_eq!(score_percent("15/20"), Some(75.));
    assert_eq!(score_percent("Pending review"), None);
    assert_eq!(score_percent("0/0"), None);
}

#[test]
fn quiz_table_fits_and_reviews_only_finished_attempts() {
    use crate::quiz::{QuizAvailability, QuizHistory, QuizListItem, parse_submissions_html};
    let (records, _) = parse_submissions_html(
        r#"
        <tr><td><a href="quiz_submissions_attempt.d2l?ai=43">Attempt 3</a>In Progress</td></tr>
        <tr><td><a href="quiz_submissions_attempt.d2l?ai=42">Attempt 2</a></td></tr>
        <tr><td><a href="quiz_submissions_attempt.d2l?ai=41">Attempt 1</a></td></tr>"#,
    );
    let history = QuizHistory::from_records(&records, Some("57/59  96.61%".into()));
    assert_eq!(history.used, 3);
    assert_eq!(history.review, Some(42));
    assert!(history.ongoing);
    for width in [320., 720., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 1100.), 1.);
        rt.update(|s, tx| {
            s.assignment = None;
            s.course = Some(s.courses[0].clone());
            s.course_tab = CourseTab::Quizzes;
            s.view = crate::View::Course;
            s.course_quizzes.insert(
                101,
                vec![QuizListItem {
                    course_id: 101,
                    quiz_id: 11,
                    history: Some(history.clone()),
                    grade_item_id: None,
                    name: "Practice Phase Test 1 with a long descriptive quiz name".into(),
                    start_date: Some("2026-12-12".into()),
                    end_date: Some("2027-01-08".into()),
                    due_date: None,
                    time_limit_minutes: Some(40),
                    attempts_allowed: None,
                    unlimited_attempts: true,
                    requires_password: true,
                    availability: QuizAvailability::Open,
                }],
            );
            tx.instant();
        });
        rt.frame(0.);
        rt.frame(0.8);
        let score = rt.presented("quiz-score/11").unwrap().0;
        assert!(score[0] + score[2] <= width);
        if width < 720. {
            // Phones keep the row short; attempts and reviews are one tap away.
            assert!(rt.presented("quiz-review/11").is_none());
            assert!(rt.presented("quiz-count/11").is_none());
        } else {
            let count = rt.presented("quiz-count/11").unwrap().0;
            let review = rt.presented("quiz-review/11").unwrap().0;
            assert!(score[0] + score[2] <= review[0]);
            assert!(review[0] + review[2] <= width);
            assert!(count[0] + count[2] <= review[0]);
        }
        rt.click("course-quiz/11");
        rt.frame(1.);
        assert_eq!(rt.state.quiz.as_ref().unwrap().quiz_id, 11);
    }
}

#[test]
fn grade_pairs_keep_fractional_weights_and_skip_missing_scores() {
    assert_eq!(
        grade_pair(Some(9.2), Some(10.)).as_deref(),
        Some("9.2 / 10")
    );
    assert_eq!(
        grade_pair(Some(0.), Some(16.666)).as_deref(),
        Some("0 / 16.67")
    );
    assert_eq!(grade_pair(None, Some(50.)), None);
}

#[test]
fn grade_controls_fit_and_sort_without_changing_assignment_links() {
    for width in [320., 390., 720., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 1300.), 1.);
        rt.update(|s, tx| {
            s.assignment = None;
            s.course = Some(s.courses[0].clone());
            s.course_tab = CourseTab::Grades;
            s.view = crate::View::Course;
            s.grades_cache.insert(101, serde_json::from_str(r#"[
                {"GradeObjectName":"Project","DisplayedGrade":"90 %"},
                {"GradeObjectName":"Assignment","DisplayedGrade":"94 %","PointsNumerator":47,"PointsDenominator":50,"WeightedNumerator":9.2,"WeightedDenominator":10,"Comments":{"Text":"See attached feedback file."}},
                {"GradeObjectName":"Presentation","DisplayedGrade":"Pass"}
            ]"#).unwrap());
            s.bump_data_rev();
            tx.instant();
        });
        rt.frame(0.);
        rt.frame(0.8);
        assert!(rt.presented("grades/deadlines").is_none());
        assert!(rt.presented("grades/range").is_none());
        let (first, _) = rt.presented("cgrade/101/0").unwrap();
        assert!(first[2] >= width - 52., "{width} {first:?}");
        assert_eq!(rt.presented("grades/columns").is_some(), width >= 720.);
        if width >= 720. {
            let x = |i| rt.presented(&format!("grades/score/{i}")).unwrap().0[0];
            assert_eq!(x(0), x(1));
            assert_eq!(x(1), x(2));
        }
        let (group, _) = rt.presented("grades/sort").unwrap();
        assert!(group[0] >= 0. && group[0] + group[2] <= width + 1.);
        if width < 720. {
            assert!(group[3] >= 44.);
        } else {
            let mut buttons: Vec<[f32; 4]> = Vec::new();
            for i in 0..4 {
                let (r, _) = rt.presented(&format!("grades/sort/{i}")).unwrap();
                assert!(r[0] >= group[0] && r[0] + r[2] <= group[0] + group[2] + 1.);
                assert!(r[2] > 0. && r[3] >= 32.);
                for other in &buttons {
                    assert!(
                        r[0] >= other[0] + other[2]
                            || other[0] >= r[0] + r[2]
                            || r[1] >= other[1] + other[3]
                            || other[1] >= r[1] + r[3]
                    );
                }
                buttons.push(r);
            }
        }
        for (mode, first) in [(1, 1), (2, 0), (3, 1)] {
            if width < 720. {
                rt.click("grades/sort");
            } else {
                rt.click(&format!("grades/sort/{mode}"));
            }
            rt.frame(1. + mode as f64);
            rt.frame(1.8 + mode as f64);
            let y = |i: usize| rt.presented(&format!("cgrade/101/{i}")).unwrap().0[1];
            assert!(
                y(first) < y(1 - first) && y(1 - first) < y(2),
                "{width} {mode}"
            );
        }
        if width < 720. {
            // Reading the feedback stays on the page.
            rt.click("grades/feedback/101/1");
            rt.frame(4.9);
            assert!(rt.state.expanded_posts.contains("grades/feedback/101/1"));
            assert!(rt.state.assignment.is_none());
        }
        rt.click("grades/score/1");
        rt.frame(5.);
        assert_eq!(rt.state.assignment.as_ref().unwrap().folder_id, 42);
    }
}

#[test]
fn phase_test_grades_open_quiz_summaries_after_quizzes_load() {
    use super::feeds::GradeTarget;
    use crate::quiz::{QuizAvailability, QuizListItem};
    let mut rt = crate::assignment_submission_tests::runtime();
    rt.update(|s, tx| {
        s.assignment = None;
        s.course = Some(s.courses[0].clone());
        s.course_tab = CourseTab::Grades;
        s.view = crate::View::Course;
        s.grades_cache.insert(
            101,
            serde_json::from_str(
                r#"[
            {"GradeObjectName":"Logic Phase Test","GradeObjectIdentifier":"75"},
            {"GradeObjectName":"Sets Phase Test (Phase Test 2)"},
            {"GradeObjectName":"Phase Test 3"},
            {"GradeObjectName":"Phase Test 1"}
        ]"#,
            )
            .unwrap(),
        );
        s.bump_data_rev();
        tx.instant();
    });
    rt.frame(0.);
    let items = [
        (51, "Logic", Some(75)),
        (52, "Phase Test 2", None),
        (53, "Phase Test 3", None),
        (54, "Phase Test 10", None),
    ]
    .into_iter()
    .map(|(quiz_id, name, grade_item_id)| QuizListItem {
        history: None,
        course_id: 101,
        quiz_id,
        grade_item_id,
        name: name.into(),
        start_date: None,
        end_date: None,
        due_date: None,
        time_limit_minutes: None,
        attempts_allowed: Some(1),
        unlimited_attempts: false,
        requires_password: false,
        availability: QuizAvailability::Closed,
    })
    .collect();
    rt.update(|s, tx| {
        s.tx_msg
            .try_send(crate::AppMsg::CourseQuizzesLoaded {
                course_id: 101,
                items,
            })
            .unwrap();
        s.poll(0.1, tx);
        tx.instant();
    });
    rt.frame(0.2);
    let index = rt.state.feed_index();
    let grades = &index.grades[&101];
    assert!(matches!(grades[0].target, GradeTarget::Quiz(51)));
    assert!(matches!(grades[1].target, GradeTarget::Quiz(52)));
    assert!(matches!(grades[2].target, GradeTarget::Quiz(53)));
    assert!(matches!(grades[3].target, GradeTarget::Details));
    rt.click("cgrade/101/1");
    rt.frame(0.4);
    let q = rt.state.quiz.as_ref().unwrap();
    assert_eq!((q.course_id, q.quiz_id), (101, 52));
    assert!(q.page_data.is_none());
    rt.state.navigate_back();
    assert!(rt.state.quiz.is_none());
    assert_eq!(rt.state.course_tab, CourseTab::Grades);
}

#[test]
fn standalone_phase_test_expands_and_graded_portfolio_wins() {
    let mut rt = crate::assignment_submission_tests::runtime();
    rt.set_viewport((390., 1100.), 1.);
    rt.update(|s, tx| {
        s.assignment = None;
        s.course = Some(s.courses[0].clone());
        s.course_tab = CourseTab::Grades;
        s.view = crate::View::Course;
        let mut portfolio = s.deadlines_cache[&101][0].clone();
        portfolio.title = "Portfolio".into();
        let mut graded = portfolio.clone();
        graded.id = 88;
        graded.score = Some("85/100".into());
        s.deadlines_cache.insert(101, vec![portfolio, graded]);
        s.grades_cache.insert(
            101,
            serde_json::from_str(
                r#"[
            {"GradeObjectName":"Logic Phase Test ","GradeObjectIdentifier":"75",
             "DisplayedGrade":"100 %","PointsNumerator":40,"PointsDenominator":40,
             "WeightedNumerator":16.66,"WeightedDenominator":16.66,
             "LastModified":"2026-02-03T09:35:28.397Z"},
            {"GradeObjectName":"Portfolio","GradeObjectIdentifier":"76"}
        ]"#,
            )
            .unwrap(),
        );
        s.bump_data_rev();
        tx.instant();
    });
    rt.frame(0.);
    rt.click("cgrade/101/0");
    rt.frame(0.4);
    assert!(rt.presented("grade/details/101/75").is_some());
    assert!(rt.state.quiz.is_none());
    rt.click("cgrade/101/0");
    rt.frame(0.8);
    assert!(rt.state.expanded_grade.is_none());
    rt.click("cgrade/101/1");
    rt.frame(1.2);
    assert_eq!(rt.state.assignment.as_ref().unwrap().folder_id, 88);
}

#[test]
fn post_dates_read_naturally() {
    let now = now_unix_secs();
    let local = |secs| format_iso_short(&crate::api::utc_iso(secs));
    let time = |s: &str| s.split_once(' ').unwrap().1.to_owned();
    let today = local(now);
    assert_eq!(
        post_date_label(&today, now),
        format!("Today, {}", time(&today))
    );
    let yesterday = local(now - 86_400);
    assert_eq!(
        post_date_label(&yesterday, now),
        format!("Yesterday, {}", time(&yesterday))
    );
    assert_eq!(post_date_label("2001-02-03 04:05", now), "Feb 3 2001");
    assert_eq!(post_date_label("", now), "");
}

//! Global feeds: Deadlines, Announcements, and All Grades views.
use crate::{
    CalendarFor, DeadlineFilter, DeadlineTab, RustZone,
    api::{
        Deadline, DeadlineKind, Module, Topic, format_iso_short, now_unix_secs, parse_iso_unix,
        strip_html_plain, today_local_ymd,
    },
    motion,
    theme::palette,
    ui::{
        caption, contrast_text, divider_subtle, font_ui, icon, icon_button, r_lg, r_md, r_pill,
        r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{Color, Cursor, El, col, el, row, text};
use std::{collections::HashMap, sync::Arc};

pub(crate) fn format_compact_due(iso: &str) -> String {
    let short = format_iso_short(iso);
    let b = short.as_bytes();
    if short.is_ascii() && b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let month = match &short[5..7] {
            "01" => "Jan",
            "02" => "Feb",
            "03" => "Mar",
            "04" => "Apr",
            "05" => "May",
            "06" => "Jun",
            "07" => "Jul",
            "08" => "Aug",
            "09" => "Sep",
            "10" => "Oct",
            "11" => "Nov",
            "12" => "Dec",
            _ => return short,
        };
        let day = short[8..10].trim_start_matches('0');
        if short.len() >= 16 {
            return format!("{month} {day}, {}", &short[11..16]);
        }
        return format!("{month} {day}");
    }
    short
}

pub(crate) fn format_relative_countdown(due_iso: &str, now: i64) -> Option<String> {
    let due = parse_iso_unix(due_iso)?;
    let diff = due - now;
    if diff <= 0 {
        return None;
    }
    let hours = diff / 3600;
    if hours < 1 {
        let mins = (diff / 60).max(1);
        Some(format!("{mins}m"))
    } else if hours < 48 {
        Some(format!("{hours}h"))
    } else {
        let days = (hours + 12) / 24;
        Some(format!("{days}d"))
    }
}

fn format_day_group_header(iso: &str, today: (i32, u32, u32)) -> (String, bool) {
    let short = format_iso_short(iso);
    let compact = format_compact_due(iso);
    let date_only = compact.split(',').next().unwrap_or(&compact).trim();
    let b = short.as_bytes();
    if short.is_ascii() && b.len() >= 10 && b[4] == b'-' && b[7] == b'-' {
        let y = short[0..4].parse::<i32>().unwrap_or(0);
        let m = short[5..7].parse::<u32>().unwrap_or(0);
        let d = short[8..10].parse::<u32>().unwrap_or(0);
        if (y, m, d) == today {
            return (format!("TODAY, {}", date_only.to_uppercase()), true);
        }
        // Simple next-day check (handles normal days and month rollovers approximately via unix secs)
        if let (Some(due_ts), Some(now_ts)) = (parse_iso_unix(iso), Some(now_unix_secs())) {
            let diff_days = (due_ts - now_ts) / 86_400;
            if diff_days == 0 && (y, m, d) != today {
                return (format!("TOMORROW, {}", date_only.to_uppercase()), false);
            }
            if diff_days == 1 {
                return (format!("TOMORROW, {}", date_only.to_uppercase()), false);
            }
        }
        return (date_only.to_uppercase(), false);
    }
    (date_only.to_uppercase(), false)
}

fn format_month_group_header(iso: &str) -> String {
    let short = format_iso_short(iso);
    let b = short.as_bytes();
    if short.is_ascii() && b.len() >= 7 && b[4] == b'-' {
        let month = match &short[5..7] {
            "01" => "JANUARY",
            "02" => "FEBRUARY",
            "03" => "MARCH",
            "04" => "APRIL",
            "05" => "MAY",
            "06" => "JUNE",
            "07" => "JULY",
            "08" => "AUGUST",
            "09" => "SEPTEMBER",
            "10" => "OCTOBER",
            "11" => "NOVEMBER",
            "12" => "DECEMBER",
            _ => "RECENT",
        };
        return month.to_owned();
    }
    "RECENT".to_owned()
}

type DeadlineDayGroup = (String, bool, Vec<(u64, Arc<str>, usize)>);
type NewsMonthGroup = (String, Vec<(u64, Arc<str>, usize)>);

/// A deadline's course, that course's title, and its place in the course's records.
type DeadlineRef = (u64, Arc<str>, usize);

fn deadline_panel() -> El {
    col()
        .padding(16.0)
        .gap(16.0)
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(palette().panel))
        .border(1.0, divider_subtle())
}

#[derive(Default)]
pub(crate) struct FeedIndex {
    revision: u64,
    courses: HashMap<u64, CourseLabel>,
    news_titles: HashMap<u64, Vec<String>>,
    deadline_info: HashMap<u64, Vec<DeadlineInfo>>,
    scores: HashMap<u64, HashMap<String, String>>,
    news: Vec<(u64, usize)>,
    pub(super) deadlines: Vec<(u64, usize)>,
    pub(super) records: HashMap<u64, Vec<Deadline>>,
    pub(crate) assessment_ids: HashMap<(u64, DeadlineKind, u64), u64>,
    pub(crate) assessment_dates: HashMap<(u64, DeadlineKind, u64), i64>,
    pub(crate) standalone: HashMap<u64, Vec<Arc<Topic>>>,
    pub calendar: HashMap<String, CalendarMonth>,
    pub course_stats: HashMap<u64, ((usize, usize), Option<f64>)>,
    pub grades: std::collections::HashMap<u64, Vec<GradeInfo>>,
}
#[derive(Default)]
pub(crate) struct CalendarMonth {
    pub days: HashMap<u32, Vec<(u64, usize, usize)>>,
    pub all: Vec<(u64, usize, usize)>,
}
struct CourseLabel {
    title: Arc<str>,
    search: String,
    academic: bool,
}
fn normalize_assessment_key(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn titles_match_pre(a: &str, na: &str, b: &str, nb: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.contains(b) || b.contains(a) {
        return true;
    }
    !na.is_empty() && !nb.is_empty() && (na.contains(nb) || nb.contains(na))
}

fn titles_match(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a.contains(b) || b.contains(a) {
        return true;
    }
    let na = normalize_assessment_key(a);
    let nb = normalize_assessment_key(b);
    !na.is_empty() && !nb.is_empty() && (na.contains(&nb) || nb.contains(&na))
}

struct DeadlineInfo {
    title: String,
    norm: String,
    due: Option<i64>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GradeTarget {
    Assignment(u64),
    Quiz(u64),
    Details,
}

pub(crate) struct GradeInfo {
    name: String,
    norm: String,
    pub comment: Option<String>,
    pub(super) target: GradeTarget,
}

impl GradeInfo {
    pub(super) fn expanded(
        &self,
        state: &RustZone,
        cid: u64,
        grade: &crate::api::GradeValue,
    ) -> bool {
        self.target == GradeTarget::Details
            && state
                .expanded_grade
                .as_ref()
                .is_some_and(|(id, key)| *id == cid && key == grade_key(grade))
    }

    pub(super) fn interactive_row(
        &self,
        state: &RustZone,
        course_id: u64,
        grade: &crate::api::GradeValue,
        item: El,
    ) -> El {
        let item = self.pressable(state, course_id, grade, item);
        if !self.expanded(state, course_id, grade) {
            return item;
        }
        col()
            .w_full()
            .gap(4.)
            .child(item)
            .child(grade_details(course_id, grade))
    }

    /// Opens the graded work, or shows the grade's details when there is none.
    fn pressable(
        &self,
        state: &RustZone,
        course_id: u64,
        grade: &crate::api::GradeValue,
        item: El,
    ) -> El {
        let target = self.target;
        let expanded = self.expanded(state, course_id, grade);
        let hint = match target {
            GradeTarget::Assignment(_) => "View assignment",
            GradeTarget::Quiz(_) => "View quiz and previous attempts",
            GradeTarget::Details if expanded => "Hide grade details",
            GradeTarget::Details => "View grade details",
        };
        let key = grade_key(grade).to_owned();
        motion::interactive(item.cursor(Cursor::Pointer).help(hint).on_press(
            move |s: &mut RustZone| match target {
                GradeTarget::Assignment(id) => s.open_assignment(course_id, id, None),
                GradeTarget::Quiz(id) => s.open_quiz(course_id, id),
                GradeTarget::Details => {
                    s.expanded_grade = (!expanded).then(|| (course_id, key.clone()));
                }
            },
        ))
    }
}

fn grade_details(course_id: u64, grade: &crate::api::GradeValue) -> El {
    let p = palette();
    let mut details = col()
        .w_full()
        .padding(16.)
        .gap(10.)
        .key(format!("grade/details/{course_id}/{}", grade_key(grade)))
        .radius(r_md())
        .fill(tint(p.foreground, 0x08));
    let mut values = vec![("Grade", grade.display_score())];
    for (label, earned, maximum) in [
        ("Points", grade.points_numerator, grade.points_denominator),
        (
            "Weighted score",
            grade.weighted_numerator,
            grade.weighted_denominator,
        ),
    ] {
        if let (Some(n), Some(d)) = (earned, maximum)
            && d > 0.
        {
            values.push((label, format!("{n} / {d}")));
        }
    }
    if let Some(date) = grade.last_modified.as_deref().filter(|v| !v.is_empty()) {
        values.push(("Last updated", super::assignment::assignment_date(date)));
    }
    for (label, value) in values {
        details = details.child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap(6.)
                .child(
                    text(label)
                        .font(font_ui(12.5, 500.))
                        .color(tint(p.foreground, 0xb8)),
                )
                .child(
                    text(value)
                        .font(font_ui(13., 600.))
                        .color(rgb(p.foreground))
                        .wrap(),
                ),
        );
    }
    details
}

fn grade_key(grade: &crate::api::GradeValue) -> &str {
    if grade.grade_object_identifier.is_empty() {
        &grade.grade_object_name
    } else {
        &grade.grade_object_identifier
    }
}

fn unique_target(mut candidates: impl Iterator<Item = GradeTarget>) -> Option<GradeTarget> {
    let first = candidates.next()?;
    candidates.all(|other| other == first).then_some(first)
}

fn grade_target(
    identifier: &str,
    norm: &str,
    quizzes: &[crate::quiz::QuizListItem],
    assessments: &[(GradeTarget, String, bool)],
) -> GradeTarget {
    if let Ok(id) = identifier.trim().parse::<u64>()
        && id != 0
        && let Some(target) = unique_target(
            quizzes
                .iter()
                .filter(|q| q.grade_item_id == Some(id))
                .map(|q| GradeTarget::Quiz(q.quiz_id)),
        )
    {
        return target;
    }
    if norm.is_empty() {
        return GradeTarget::Details;
    }
    let mut exact = assessments
        .iter()
        .filter(|(_, key, _)| key == norm)
        .peekable();
    if exact.peek().is_some() {
        // Duplicate folders can have the same name but only one published mark.
        let scored = exact.clone().filter(|(_, _, scored)| *scored);
        return unique_target(scored.map(|(target, _, _)| *target))
            .or_else(|| unique_target(exact.map(|(target, _, _)| *target)))
            .unwrap_or(GradeTarget::Details);
    }
    unique_target(assessments.iter().filter_map(|(target, key, _)| {
        let (short, long) = if key.len() < norm.len() {
            (key.as_str(), norm)
        } else {
            (norm, key.as_str())
        };
        if short.is_empty() || (matches!(target, GradeTarget::Quiz(_)) && short.len() < 5) {
            return None;
        }
        // Avoid matching Phase Test 1 to Phase Test 10.
        let (_, rest) = long.split_once(short)?;
        if short.ends_with(|c: char| c.is_ascii_digit())
            && rest.starts_with(|c: char| c.is_ascii_digit())
        {
            return None;
        }
        Some(*target)
    }))
    .unwrap_or(GradeTarget::Details)
}

// A Brightspace assessment can be linked in a module, listed by its tool, or both.
// Keep the server caches intact and join the two lists by course, tool and ID.
fn collect_links<'a>(modules: &'a [Module], out: &mut Vec<&'a Topic>) {
    for m in modules.iter().filter(|m| !m.is_hidden) {
        out.extend(
            m.topics
                .iter()
                .filter(|t| !t.is_hidden && t.assessment_key().is_some()),
        );
        collect_links(&m.modules, out);
    }
}

fn compute_effective_dates(
    deadlines: &[Deadline],
    grades: &[crate::api::GradeValue],
    now: i64,
) -> Vec<Option<i64>> {
    const DAY: i64 = 86_400;
    const WEEK: i64 = 7 * DAY;
    let grade_dates: Vec<(String, i64)> = grades
        .iter()
        .filter_map(|g| {
            let ts = g.last_modified.as_deref().and_then(parse_iso_unix)?;
            let title = g.grade_object_name.trim().to_lowercase();
            (!title.is_empty()).then_some((title, ts))
        })
        .collect();

    // 1. Real timestamps: explicit start_date (Availability.StartDate, quiz StartDate,
    //    or linked module Topic.last_modified_date) or a matching grade's LastModified.
    let mut dates: Vec<Option<i64>> = deadlines
        .iter()
        .map(|d| {
            d.start_date
                .as_deref()
                .and_then(parse_iso_unix)
                .or_else(|| {
                    let title = d.title.trim().to_lowercase();
                    (!title.is_empty()).then(|| {
                        grade_dates
                            .iter()
                            .find(|(gt, _)| titles_match(gt, &title))
                            .map(|(_, ts)| *ts)
                    })?
                })
        })
        .collect();

    // 2. Propagate a real timestamp across siblings created for the same due date
    //    (e.g. a batch of assignments where one has a start or grade timestamp).
    for (i, d) in deadlines.iter().enumerate() {
        if dates[i].is_some() || d.kind == DeadlineKind::Event {
            continue;
        }
        let Some(due) = d.due_date.as_deref() else {
            continue;
        };
        dates[i] = deadlines
            .iter()
            .zip(&dates)
            .filter(|(other, ts)| {
                other.kind == d.kind && other.due_date.as_deref() == Some(due) && ts.is_some()
            })
            .filter_map(|(_, ts)| *ts)
            .min();
    }

    // 3. Fallback for remaining dated assessments without a start or grade timestamp:
    //    past due dates land in their own week; upcoming ones land in the recent week
    //    without jumping above today's uploads.
    for (i, d) in deadlines.iter().enumerate() {
        if dates[i].is_some() || d.kind == DeadlineKind::Event {
            continue;
        }
        if let Some(due) = d.due_date.as_deref().and_then(parse_iso_unix) {
            dates[i] = Some(if due <= now {
                due
            } else {
                (due - WEEK).min(now - DAY)
            });
        }
    }

    // 4. Undated assessments inherit the latest date of a lower-ID sibling of the
    //    same kind (Brightspace IDs grow monotonically with creation).
    for (i, d) in deadlines.iter().enumerate() {
        if dates[i].is_some() || d.kind == DeadlineKind::Event {
            continue;
        }
        dates[i] = deadlines
            .iter()
            .zip(&dates)
            .filter(|(other, ts)| other.kind == d.kind && other.id < d.id && ts.is_some())
            .max_by_key(|(other, _)| other.id)
            .and_then(|(_, ts)| *ts);
    }
    dates
}

fn standalone_topic(d: &Deadline, effective_ts: Option<i64>) -> Arc<Topic> {
    // Keep local row, note and pin IDs separate from Brightspace topic IDs.
    let namespace = if d.kind == DeadlineKind::Assignment {
        1
    } else {
        2
    };
    Arc::new(Topic {
        media_course: 0,
        topic_id: (namespace << 62) | d.id,
        title: d.title.clone(),
        url: d.url.clone(),
        type_identifier: if d.kind == DeadlineKind::Quiz {
            "Quiz"
        } else {
            "Link"
        }
        .into(),
        is_locked: false,
        is_hidden: false,
        created_date: None,
        last_modified_date: d
            .start_date
            .clone()
            .or_else(|| effective_ts.map(crate::api::utc_iso)),
        tool_item_id: Some(d.id),
        activity_type: (d.kind == DeadlineKind::Assignment).then_some(3),
        unread: None,
    })
}

impl RustZone {
    pub(super) fn deadline_action(cid: u64, d: &Deadline) -> impl Fn(&mut RustZone) + use<> {
        let (kind, id) = (d.kind, d.id);
        let url = (kind == DeadlineKind::Event).then(|| d.url.clone());
        move |s| match kind {
            DeadlineKind::Assignment => s.open_assignment(cid, id, None),
            DeadlineKind::Quiz => s.open_quiz(cid, id),
            DeadlineKind::Event => {
                if let Some(url) = url.as_deref().filter(|url| !url.is_empty()) {
                    s.open_url(url);
                }
            }
        }
    }

    pub(crate) fn feed_index(&self) -> std::sync::Arc<FeedIndex> {
        if let Some(index) = self.feed_index.borrow().as_ref()
            && index.revision == self.feed_rev
        {
            return index.clone();
        }
        let mut index = FeedIndex {
            revision: self.feed_rev,
            ..Default::default()
        };
        let positions: HashMap<_, _> = self
            .courses
            .iter()
            .enumerate()
            .filter(|(_, c)| c.year().is_some())
            .map(|(i, c)| (c.id, i))
            .collect();
        for course in &self.courses {
            let completed = self
                .content_cache
                .get(&course.id)
                .map_or((0, 0), |t| t.completion(&self.state.completed_topics));
            index
                .course_stats
                .insert(course.id, (completed, self.course_avg_grade(course.id)));
            index.courses.insert(
                course.id,
                CourseLabel {
                    title: course.title().into(),
                    search: course.title().to_lowercase(),
                    academic: course.year().is_some(),
                },
            );
        }
        for (&cid, news) in &self.news_cache {
            index
                .news_titles
                .insert(cid, news.iter().map(|n| n.title.to_lowercase()).collect());
            index.news.extend(
                news.iter()
                    .enumerate()
                    .filter(|(_, n)| !n.is_hidden)
                    .map(|(ix, _)| (cid, ix)),
            );
        }
        index.news.sort_by(|&(a, i), &(b, j)| {
            self.news_cache[&b][j]
                .start_date
                .cmp(&self.news_cache[&a][i].start_date)
        });
        index.records = self.deadlines_cache.clone();
        for (&cid, toc) in &self.content_cache {
            let mut links = Vec::new();
            collect_links(&toc.modules, &mut links);
            let records = index.records.entry(cid).or_default();
            let mut known: HashMap<_, usize> = records
                .iter()
                .enumerate()
                .map(|(i, d)| ((d.kind, d.id), i))
                .collect();
            for t in links {
                let Some((kind, id)) = t.assessment_key() else {
                    continue;
                };
                index.assessment_ids.insert((cid, kind, id), t.topic_id);
                if let Some(&ix) = known.get(&(kind, id)) {
                    if records[ix].start_date.is_none() {
                        records[ix].start_date = t.last_modified_date.clone();
                    }
                } else if !t.is_locked {
                    known.insert((kind, id), records.len());
                    records.push(Deadline {
                        course_id: cid,
                        kind,
                        id,
                        title: t.title.clone(),
                        url: t.url.clone(),
                        start_date: t.last_modified_date.clone(),
                        due_date: None,
                        end_date: None,
                        submitted: None,
                        score: None,
                    });
                }
            }
        }
        let now = now_unix_secs();
        for (&cid, deadlines) in &index.records {
            let grades = self
                .grades_cache
                .get(&cid)
                .map(Vec::as_slice)
                .unwrap_or_default();
            let effective = compute_effective_dates(deadlines, grades, now);
            for (d, &ts) in deadlines
                .iter()
                .zip(&effective)
                .filter(|(d, _)| d.kind != DeadlineKind::Event)
            {
                if let Some(ts) = ts {
                    index.assessment_dates.insert((cid, d.kind, d.id), ts);
                }
                if let std::collections::hash_map::Entry::Vacant(entry) =
                    index.assessment_ids.entry((cid, d.kind, d.id))
                {
                    let t = standalone_topic(d, ts);
                    entry.insert(t.topic_id);
                    index.standalone.entry(cid).or_default().push(t);
                }
            }
            index.deadline_info.insert(
                cid,
                deadlines
                    .iter()
                    .map(|d| {
                        let title = d.title.trim().to_lowercase();
                        let norm = normalize_assessment_key(&title);
                        DeadlineInfo {
                            title,
                            norm,
                            due: d.due_date.as_deref().and_then(crate::api::parse_iso_unix),
                        }
                    })
                    .collect(),
            );
            index
                .deadlines
                .extend((0..deadlines.len()).map(|ix| (cid, ix)));
        }
        index.deadlines.sort_by(|&(a, i), &(b, j)| {
            index.records[&a][i]
                .due_date
                .cmp(&index.records[&b][j].due_date)
        });
        for &(cid, ix) in &index.deadlines {
            if let Some(iso) = index.records[&cid][ix].calendar_date() {
                let date = format_iso_short(iso);
                if let (Some(month), Some(day)) =
                    (date.get(..8), date.get(8..10).and_then(|d| d.parse().ok()))
                    && let Some(&pos) = positions.get(&cid)
                {
                    let grouped = index.calendar.entry(month.to_owned()).or_default();
                    grouped.days.entry(day).or_default().push((cid, pos, ix));
                    grouped.all.push((cid, pos, ix));
                }
            }
        }
        for (&cid, grades) in &self.grades_cache {
            let mut assessments: Vec<_> = index
                .records
                .get(&cid)
                .into_iter()
                .flatten()
                .enumerate()
                .filter_map(|(pos, d)| {
                    let target = match d.kind {
                        DeadlineKind::Assignment => GradeTarget::Assignment(d.id),
                        DeadlineKind::Quiz => GradeTarget::Quiz(d.id),
                        DeadlineKind::Event => return None,
                    };
                    Some((
                        target,
                        index.deadline_info[&cid][pos].norm.clone(),
                        d.score.is_some(),
                    ))
                })
                .collect();
            let quizzes = self
                .course_quizzes
                .get(&cid)
                .map(Vec::as_slice)
                .unwrap_or_default();
            assessments.extend(quizzes.iter().map(|q| {
                (
                    GradeTarget::Quiz(q.quiz_id),
                    normalize_assessment_key(&q.name),
                    false,
                )
            }));
            index.grades.insert(
                cid,
                grades
                    .iter()
                    .map(|g| {
                        let comment = g
                            .comments
                            .as_ref()
                            .map(|c| {
                                if c.text.trim().is_empty() {
                                    strip_html_plain(&c.html)
                                } else {
                                    c.text.trim().to_owned()
                                }
                            })
                            .filter(|s| !s.is_empty());
                        let name = g.grade_object_name.trim().to_lowercase();
                        let norm = normalize_assessment_key(&name);
                        let target =
                            grade_target(&g.grade_object_identifier, &norm, quizzes, &assessments);
                        GradeInfo {
                            name,
                            norm,
                            comment,
                            target,
                        }
                    })
                    .collect(),
            );
            if let Some(deadlines) = index.records.get(&cid) {
                let mut scores = HashMap::new();
                for (d, info) in deadlines.iter().zip(&index.deadline_info[&cid]) {
                    if d.score.is_some() || d.kind == DeadlineKind::Event || info.title.is_empty() {
                        continue;
                    }
                    if let Some((g, _)) =
                        grades.iter().zip(&index.grades[&cid]).find(|(g, grade)| {
                            titles_match_pre(&grade.name, &grade.norm, &info.title, &info.norm)
                                && (g.points_numerator.is_some()
                                    || g.displayed_grade
                                        .as_deref()
                                        .is_some_and(|s| !s.trim().is_empty() && s.trim() != "-"))
                        })
                    {
                        scores.insert(d.title.clone(), g.display_score());
                    }
                }
                index.scores.insert(cid, scores);
            }
        }
        let index = std::sync::Arc::new(index);
        *self.feed_index.borrow_mut() = Some(index.clone());
        index
    }

    /// Returns `(submitted, score_label)` using real Brightspace submission status and grades.
    pub(super) fn deadline_status(
        &self,
        course_id: u64,
        d: &Deadline,
    ) -> (Option<bool>, Option<String>) {
        if d.kind == DeadlineKind::Event {
            return (None, None);
        }
        if d.score.is_none()
            && let Some(score) = self
                .feed_index()
                .scores
                .get(&course_id)
                .and_then(|scores| scores.get(&d.title))
        {
            return (d.submitted.or(Some(true)), Some(score.clone()));
        }
        (d.submitted, d.score.clone())
    }

    /// One deadline. `grouped` rows sit under a heading that already gives the
    /// course and date.
    #[allow(clippy::too_many_arguments)]
    fn deadline_row(
        &self,
        key_prefix: &str,
        ix: usize,
        cid: u64,
        cname: &str,
        d: &Deadline,
        now: i64,
        is_mobile: bool,
        grouped: bool,
    ) -> El {
        let p = palette();
        let key = format!("deadline/{key_prefix}/{cid}/{ix}");
        let (submitted, score) = self.deadline_status(cid, d);
        let left = d
            .due_date
            .as_deref()
            .and_then(parse_iso_unix)
            .map(|due| due - now);
        let is_done = submitted == Some(true) || score.is_some();
        let words =
            |label: String, color: u32| text(label).font(font_ui(12.5, 650.0)).color(rgb(color));
        let status = if let Some(score) = &score {
            super::courses::grade_mark(&key, score, p.green).help(score.clone())
        } else if is_done {
            el().label("Submitted")
                .help("Submitted")
                .child(icon("grade", 17.0, rgb(p.green)))
        } else {
            match left {
                Some(left) if left > 0 => words(
                    super::assignment::duration_label(left),
                    if left < 86_400 {
                        p.red
                    } else if left < 3 * 86_400 {
                        p.yellow
                    } else {
                        p.foreground
                    },
                ),
                Some(_) if grouped => el(),
                Some(_) if submitted == Some(false) => {
                    words("Overdue".into(), p.foreground).opacity(0.6)
                }
                Some(_) => words("Past".into(), p.foreground).opacity(0.6),
                None => el(),
            }
        };
        let (kind_icon, kind_hint) = match d.kind {
            DeadlineKind::Assignment => ("file_text", "Assignment"),
            DeadlineKind::Quiz => ("clipboard-check", "Quiz"),
            DeadlineKind::Event => ("calendar", "Event"),
        };
        let mut title = text(d.title.as_str())
            .font(font_ui(13.0, 550.0))
            .color(rgb(p.foreground))
            .w_full();
        title = if is_mobile {
            title.wrap().max_lines(2)
        } else {
            title.truncate()
        };
        let mut lines = col().grow(1.0).min_w(0.0).gap(4.0).child(title);
        if !grouped {
            lines = lines.child(super::courses::course_line(cname));
        }
        let mut date = row().key(format!("{key}/due")).shrink_by(0.0).justify_end();
        if !grouped && let Some(due) = d.due_date.as_deref() {
            date = date.child(
                text(format_compact_due(due))
                    .font(font_ui(11.5, 400.0))
                    .color(tint(p.foreground, 0x88)),
            );
        }
        let status = row()
            .key(format!("{key}/status"))
            .shrink_by(0.0)
            .items_center()
            .justify_end()
            .child(status);
        let trailing = if is_mobile {
            col().items_end().gap(4.0).child(status).child(date)
        } else {
            row()
                .items_center()
                .gap(20.0)
                .child(date)
                .child(status.min_w(92.0))
        };
        motion::interactive(
            row()
                .key(key)
                .w_full()
                .px(14.0)
                .py(if grouped { 9.0 } else { 10.0 })
                .items_center()
                .gap(12.0)
                .radius(r_sm())
                .continuous_corners()
                .hover_fill(rgb(p.raised))
                .cursor(Cursor::Pointer)
                .on_press(Self::deadline_action(cid, d))
                .child(el().shrink_by(0.0).help(kind_hint).child(icon(
                    kind_icon,
                    15.0,
                    tint(p.foreground, 0x80),
                )))
                .child(lines)
                .child(trailing.shrink_by(0.0)),
        )
    }

    fn deadline_rows(
        &self,
        prefix: String,
        items: Vec<DeadlineRef>,
        now: i64,
        mobile: bool,
        grouped: bool,
    ) -> El {
        let key_prefix = prefix.clone();
        self.windowed_rows(
            col().w_full().gap(2.0),
            format!("deadlines/{prefix}"),
            items,
            if grouped { 40.0 } else { 58.0 },
            move |_, ix, (cid, _, _)| format!("deadline/{key_prefix}/{cid}/{ix}"),
            move |s, ix, (cid, cname, pos)| {
                let index = s.feed_index();
                let Some(d) = index.records.get(cid).and_then(|v| v.get(*pos)) else {
                    return el();
                };
                s.deadline_row(&prefix, ix, *cid, cname, d, now, mobile, grouped)
            },
        )
    }

    pub(super) fn show_deadlines(&mut self, tab: DeadlineTab) {
        self.deadline_tab = tab;
        self.deadline_day = None;
        self.set_view(crate::View::Deadlines);
    }

    pub(crate) fn deadline_type_menu(&self) -> El {
        let kinds = ["ASSIGNMENT", "QUIZ", "EVENT"].map(str::to_owned);
        let current = match self.deadline_filter {
            DeadlineFilter::All => None,
            DeadlineFilter::Assignments => Some(&kinds[0]),
            DeadlineFilter::Quizzes => Some(&kinds[1]),
            DeadlineFilter::Events => Some(&kinds[2]),
        };
        self.type_menu(
            "dl/filter",
            "All types",
            &kinds,
            current,
            |s, selection| {
                s.deadline_filter_open = false;
                s.deadline_filter = match selection.as_deref() {
                    Some("ASSIGNMENT") => DeadlineFilter::Assignments,
                    Some("QUIZ") => DeadlineFilter::Quizzes,
                    Some("EVENT") => DeadlineFilter::Events,
                    _ => DeadlineFilter::All,
                };
            },
            |s| s.deadline_filter_open = false,
        )
    }

    /// The month beside the list; picking a day shows everything due on it.
    fn deadline_calendar(&self, now: i64) -> El {
        let p = palette();
        let (year, month, _) = today_local_ymd();
        let (year, month) = super::courses::add_months(year, month, self.deadline_month_offset);
        let mut controls = row().items_center().gap(2.0);
        if self.deadline_month_offset != 0 {
            controls = controls.child(
                icon_button("dl/cal-today", "calendar", "This month")
                    .on_press(|s: &mut RustZone| s.deadline_month_offset = 0),
            );
        }
        controls = controls
            .child(
                icon_button("dl/cal-prev", "chevron-left", "Previous month")
                    .on_press(|s: &mut RustZone| s.deadline_month_offset -= 1),
            )
            .child(
                icon_button("dl/cal-next", "chevron", "Next month")
                    .on_press(|s: &mut RustZone| s.deadline_month_offset += 1),
            );
        deadline_panel()
            .w(340.0)
            .shrink_by(0.0)
            .child(
                row()
                    .w_full()
                    .pl(6.0)
                    .items_center()
                    .justify_between()
                    .child(
                        text(format!("{} {year}", super::courses::month_name(month)))
                            .font(font_ui(13.5, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(controls),
            )
            .child(self.calendar_grid(now, year, month, CalendarFor::Deadlines))
    }

    /// Opens an announcement to read and marks it read.
    pub(super) fn open_announcement(&mut self, cid: u64, id: u64) {
        self.state.seen_announcements.insert(id);
        #[cfg(not(test))]
        self.state.save();
        self.new_announcements.remove(&id);
        let Some(item) = self
            .news_cache
            .get(&cid)
            .and_then(|items| items.iter().find(|n| n.id == id))
        else {
            return;
        };
        self.read_announcement(
            item.title.clone(),
            item.body.html.clone(),
            format!("/d2l/home/{cid}"),
        );
    }

    pub fn deadlines_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let now = now_unix_secs();
        let today = super::courses::local_day(now).unwrap_or_default();
        let q = self.query().trim().to_lowercase();
        let index = self.feed_index();

        let mut todo: Vec<DeadlineRef> = Vec::new();
        let mut overdue: Vec<DeadlineRef> = Vec::new();
        let mut done: Vec<DeadlineRef> = Vec::new();
        let mut quizzes: Vec<DeadlineRef> = Vec::new();
        let mut undated: Vec<DeadlineRef> = Vec::new();
        let mut other: Vec<DeadlineRef> = Vec::new();
        let mut ahead = 0;
        let years: HashMap<u64, u32> = self
            .courses
            .iter()
            .filter_map(|c| Some((c.id, c.year()?)))
            .collect();
        let newest = years.values().max();
        for (cid, ix) in &index.deadlines {
            let d = &index.records[cid][*ix];
            let course = index.courses.get(cid);
            let info = &index.deadline_info[cid][*ix];
            let kind_ok = match self.deadline_filter {
                DeadlineFilter::Events => d.kind == DeadlineKind::Event,
                DeadlineFilter::All => true,
                DeadlineFilter::Assignments => d.kind == DeadlineKind::Assignment,
                DeadlineFilter::Quizzes => d.kind == DeadlineKind::Quiz,
            };
            let found = q.is_empty()
                || info.title.contains(&q)
                || course.is_some_and(|c| c.search.contains(&q));
            if !kind_ok || !found {
                continue;
            }
            let cname = course
                .map(|c| c.title.clone())
                .unwrap_or_else(|| format!("Course {cid}").into());
            let (submitted, score) = self.deadline_status(*cid, d);
            let is_past = info.due.is_some_and(|due| due < now);
            let item = (*cid, cname, *ix);
            let current = years.get(cid).is_some_and(|year| Some(year) == newest);
            // One that is open can be taken, often again, so it's listed even once done.
            let open_quiz = current && d.is_open_quiz(now);
            if submitted == Some(true) || score.is_some() {
                ahead += usize::from(info.due.is_some() && !is_past);
                if open_quiz {
                    quizzes.push(item.clone());
                }
                done.push(item);
            } else if !course.is_some_and(|c| c.academic) || (info.due.is_none() && !current) {
                other.push(item);
            } else if info.due.is_some() && !is_past {
                todo.push(item);
            } else if submitted == Some(false) && is_past {
                overdue.push(item);
            } else if open_quiz {
                quizzes.push(item);
            } else if info.due.is_none() && !d.has_closed(now) {
                undated.push(item);
            } else {
                // Events, and work Brightspace has no answer for, are simply over.
                done.push(item);
            }
        }
        let due = |item: &DeadlineRef| index.deadline_info[&item.0][item.2].due;
        let day = |item: &DeadlineRef| due(item).and_then(super::courses::local_day);
        // Soonest first for what's ahead, latest first for what's behind.
        todo.sort_by_key(&due);
        overdue.sort_by_key(|item| (std::cmp::Reverse(day(item)), item.0));
        done.sort_by_key(|item| std::cmp::Reverse(due(item)));
        for list in [&mut quizzes, &mut undated, &mut other] {
            list.sort_by(|a, b| {
                let title = |item: &DeadlineRef| &index.records[&item.0][item.2].title;
                a.1.cmp(&b.1).then_with(|| title(a).cmp(title(b)))
            });
        }

        // A search or a picked day looks everywhere, whichever tab is open.
        let everywhere = !q.is_empty() || self.deadline_day.is_some();
        let tab = self.deadline_tab;
        let mut tabs = row().items_center().gap(4.0);
        for (target, key, label, count) in [
            (DeadlineTab::Todo, "dl/todo", "To do", todo.len()),
            (DeadlineTab::Overdue, "dl/overdue", "Overdue", overdue.len()),
            (DeadlineTab::Done, "dl/done", "Done", 0),
        ] {
            let active = !everywhere && tab == target;
            let color = if active {
                contrast_text(p.accent)
            } else {
                tint(p.foreground, 0xa0)
            };
            let mut button = row()
                .key(key)
                .role("button")
                .focusable(true)
                .px(12.0)
                .py(7.0)
                .items_center()
                .gap(6.0)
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
                    s.deadline_tab = target;
                    s.deadline_day = None;
                })
                .child(
                    text(label)
                        .font(font_ui(12.5, if active { 650.0 } else { 500.0 }))
                        .color(color),
                );
            if count > 0 {
                let late = target == DeadlineTab::Overdue && !active;
                button = button.child(
                    row()
                        .h(20.0)
                        .min_w(20.0)
                        .px(5.0)
                        .center()
                        .radius(10.0)
                        .fill(if late {
                            tint(p.red, 0x2c)
                        } else {
                            color.alpha(0.16)
                        })
                        .child(
                            text(count.to_string())
                                .font(font_ui(11.0, 700.0))
                                .color(if late { rgb(p.red) } else { color }),
                        ),
                );
            }
            tabs = tabs.child(motion::interactive(button));
        }

        let mut panel = deadline_panel().w_full();
        // Work without a day to do it by gets a card of its own below the dated work.
        let mut cards: Vec<El> = Vec::new();
        let card_title = |label: &str| {
            text(label)
                .font(font_ui(13.5, 700.0))
                .color(rgb(p.foreground))
        };
        let heading = |label: &str| super::courses::group_heading(label).px(14.0).pb(4.0);
        // Consecutive items with the same label share a heading.
        let grouped = |items: Vec<DeadlineRef>, label: &dyn Fn(&DeadlineRef) -> String| {
            let mut groups: Vec<(String, Vec<DeadlineRef>)> = Vec::new();
            for item in items {
                let label = label(&item);
                match groups.last_mut() {
                    Some(last) if last.0 == label => last.1.push(item),
                    _ => groups.push((label, vec![item])),
                }
            }
            groups
        };
        let message = |glyph: &str, color: u32, title: &str, note: Option<String>| {
            let mut message = col()
                .w_full()
                .py(44.0)
                .items_center()
                .gap(8.0)
                .child(icon(glyph, 26.0, rgb(color)))
                .child(
                    text(title)
                        .font(font_ui(14.0, 650.0))
                        .color(rgb(p.foreground)),
                );
            if let Some(note) = note {
                message = message.child(
                    text(note)
                        .font(font_ui(12.0, 400.0))
                        .color(tint(p.foreground, 0x98)),
                );
            }
            message
        };
        if everywhere {
            quizzes.retain(|quiz| !done.contains(quiz));
            let mut found = [todo, overdue, done, quizzes, undated, other].concat();
            let mut label = "Results".to_owned();
            if let Some((year, month, date)) = self.deadline_day {
                let month_name = super::courses::month_name(month);
                label = format!("{date} {month_name}");
                let picked = parse_iso_unix(&format!("{year:04}-{month:02}-{date:02}T00:00:00Z"))
                    .map(|t| t.div_euclid(86_400));
                found.retain(|item| {
                    let date = index.records[&item.0][item.2].calendar_date();
                    let date = date.and_then(parse_iso_unix);
                    date.and_then(super::courses::local_day) == picked
                });
            }
            let mut top = row()
                .w_full()
                .min_h(30.0)
                .items_center()
                .justify_between()
                .child(heading(&label).pb(0.0));
            if self.deadline_day.is_some() {
                top = top.child(
                    icon_button("dl/clear-day", "close", "Show all days")
                        .on_press(|s: &mut RustZone| s.deadline_day = None),
                );
            }
            panel = panel.child(tabs).child(top).child(if found.is_empty() {
                let title = if self.deadline_day.is_some() {
                    "Nothing due"
                } else {
                    "No matching deadlines"
                };
                message("calendar", p.muted, title, None)
            } else {
                self.deadline_rows("found".into(), found, now, is_mobile, false)
            });
        } else {
            panel = panel.child(tabs);
            let mut list = col().w_full().gap(18.0);
            match tab {
                DeadlineTab::Todo => {
                    if todo.is_empty() {
                        let note = match ahead {
                            0 => None,
                            1 => Some("1 upcoming deadline is already submitted".into()),
                            n => Some(format!("{n} upcoming deadlines are already submitted")),
                        };
                        list = list.child(message("check", p.green, "You’re all caught up", note));
                    }
                    let label = |item: &DeadlineRef| {
                        let day = day(item).unwrap_or(today);
                        // Weeks start on Monday; day 0 was a Thursday.
                        let week = |d: i64| (d + 3).div_euclid(7);
                        match (day - today, week(day) - week(today)) {
                            (..=0, _) => "Today",
                            (1, _) => "Tomorrow",
                            (_, 0) => "This week",
                            (_, 1) => "Next week",
                            _ => "Later",
                        }
                        .to_owned()
                    };
                    for (n, (label, items)) in grouped(todo, &label).into_iter().enumerate() {
                        list = list.child(col().w_full().child(heading(&label)).child(
                            self.deadline_rows(format!("todo-{n}"), items, now, is_mobile, false),
                        ));
                    }
                    for (label, prefix, items) in [
                        ("Quizzes", "quizzes", quizzes),
                        ("No due date", "undated", undated),
                    ] {
                        if !items.is_empty() {
                            cards.push(
                                deadline_panel()
                                    .w_full()
                                    .gap(8.0)
                                    .child(card_title(label).px(14.0).py(4.0))
                                    .child(self.deadline_rows(
                                        prefix.into(),
                                        items,
                                        now,
                                        is_mobile,
                                        false,
                                    )),
                            );
                        }
                    }
                    if !other.is_empty() {
                        let open = self.show_other_deadlines;
                        let mut card =
                            deadline_panel()
                                .w_full()
                                .gap(8.0)
                                .child(motion::interactive(
                                    row()
                                        .key("dl/toggle-other")
                                        .role("button")
                                        .focusable(true)
                                        .w_full()
                                        .px(14.0)
                                        .py(8.0)
                                        .items_center()
                                        .justify_between()
                                        .radius(r_sm())
                                        .hover_fill(rgb(p.raised))
                                        .cursor(Cursor::Pointer)
                                        .help("Work from earlier years or outside your modules")
                                        .on_press(|s: &mut RustZone| {
                                            s.show_other_deadlines = !s.show_other_deadlines
                                        })
                                        .child(card_title("Other courses"))
                                        .child(
                                            icon("chevron", 13.0, tint(p.foreground, 0x90))
                                                .icon_rotation(if open {
                                                    std::f32::consts::FRAC_PI_2
                                                } else {
                                                    0.0
                                                })
                                                .motion(motion::snappy()),
                                        ),
                                ));
                        if open {
                            card = card.child(self.deadline_rows(
                                "other".into(),
                                other,
                                now,
                                is_mobile,
                                false,
                            ));
                        }
                        cards.push(card);
                    }
                }
                DeadlineTab::Overdue => {
                    if overdue.is_empty() {
                        list = list.child(message("check", p.green, "Nothing overdue", None));
                    }
                    let label =
                        |item: &DeadlineRef| format!("{}/{}", item.0, day(item).unwrap_or(0));
                    for (n, (_, items)) in grouped(overdue, &label).into_iter().enumerate() {
                        let (cid, cname, pos) = &items[0];
                        let date = index.records[cid][*pos]
                            .due_date
                            .as_deref()
                            .map(format_compact_due)
                            .unwrap_or_default();
                        let top = row()
                            .w_full()
                            .px(14.0)
                            .pb(4.0)
                            .items_center()
                            .gap(14.0)
                            .child(
                                text(date.split(',').next().unwrap_or_default())
                                    .font(font_ui(12.5, 650.0))
                                    .color(rgb(p.foreground))
                                    .shrink_by(0.0),
                            )
                            .child(super::courses::course_line(cname));
                        list = list.child(col().w_full().child(top).child(self.deadline_rows(
                            format!("overdue-{n}"),
                            items,
                            now,
                            is_mobile,
                            true,
                        )));
                    }
                }
                DeadlineTab::Done => {
                    if done.is_empty() {
                        list = list.child(message(
                            "calendar",
                            p.muted,
                            "Work you submit will appear here",
                            None,
                        ));
                    }
                    let label = |item: &DeadlineRef| super::courses::day_group(day(item), today);
                    for (n, (label, items)) in grouped(done, &label).into_iter().enumerate() {
                        list = list.child(col().w_full().child(heading(&label)).child(
                            self.deadline_rows(format!("done-{n}"), items, now, is_mobile, false),
                        ));
                    }
                }
            }
            panel = panel.child(list);
        }

        let filter = super::lecturer::compact_dropdown_trigger(
            "dl/filter",
            "filter",
            match self.deadline_filter {
                DeadlineFilter::All => "All types",
                DeadlineFilter::Assignments => "Assignments",
                DeadlineFilter::Quizzes => "Quizzes",
                DeadlineFilter::Events => "Events",
            },
            self.deadline_filter_open,
        )
        .focusable(true)
        .on_press(|s: &mut RustZone| s.deadline_filter_open = !s.deadline_filter_open);
        let export = icon_button("dl/export", "download", "Export to a calendar file")
            .on_press(|s: &mut RustZone| s.export_deadlines_ics());
        let header = row().w_full().items_center().justify_between().gap(8.0);
        let header = if is_mobile {
            header.child(filter).child(export)
        } else {
            header
                .child(
                    text("Deadlines")
                        .font(font_ui(22.0, 700.0))
                        .color(rgb(p.foreground)),
                )
                .child(row().items_center().gap(8.0).child(filter).child(export))
        };

        let lists = col().gap(16.0).child(panel).children(cards);
        let body = if !is_mobile && viewport_w >= 960.0 {
            row()
                .w_full()
                .items_start()
                .gap(20.0)
                .child(lists.grow(1.0).min_w(0.0))
                .child(self.deadline_calendar(now))
        } else {
            lists.w_full()
        };

        self.attach_pull_to_refresh(
            col()
                .key("scroll/deadlines")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 32.0 })
                        .pt(if is_mobile { 14.0 } else { 24.0 })
                        .pb(if is_mobile { 104.0 } else { 24.0 })
                        .gap(if is_mobile { 12.0 } else { 18.0 })
                        .child(header)
                        .child(body),
                ),
        )
    }

    pub fn announcements_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let q = self.query().trim().to_lowercase();

        let mut items = Vec::new();
        let mut unread_ids = Vec::new();
        let index = self.feed_index();
        for (cid, ix) in &index.news {
            let n = &self.news_cache[cid][*ix];
            let course = index.courses.get(cid);
            {
                if self.new_announcements.contains(&n.id) {
                    unread_ids.push(n.id);
                }
                if self.news_unread_only && !self.new_announcements.contains(&n.id) {
                    continue;
                }
                if !q.is_empty()
                    && !index.news_titles[cid][*ix].contains(&q)
                    && !course.is_some_and(|c| c.search.contains(&q))
                {
                    continue;
                }
                let cname = course
                    .map(|c| c.title.clone())
                    .unwrap_or_else(|| format!("Course {cid}").into());
                items.push((*cid, cname, *ix));
            }
        }

        let unread_count = unread_ids.len();
        let total_count = items.len();

        let news_stats = row()
            .items_center()
            .gap(14.0)
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Unread")
                    .child(icon(
                        "bell",
                        12.5,
                        rgb(if unread_count > 0 { p.accent } else { p.muted }),
                    ))
                    .child(caption(format!("{unread_count}"))),
            )
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Total announcements")
                    .child(icon("layers", 12.5, rgb(p.muted)))
                    .child(caption(format!("{total_count}"))),
            );

        let header = if is_mobile {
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

            let seg_pad = 3.5;
            let seg_h = 36.0;
            let seg_item_w = ((viewport_w
                - 28.0
                - if unread_count > 0 && viewport_w >= 280.0 {
                    48.0
                } else {
                    0.0
                }
                - seg_pad * 2.0)
                / 2.0)
                .clamp(1.0, 88.0);
            let seg_w = seg_item_w * 2.0 + seg_pad * 2.0;
            let seg_pill_h = seg_h - seg_pad * 2.0;
            let pill_x = seg_pad
                + if self.news_unread_only {
                    seg_item_w
                } else {
                    0.0
                };
            let unread_label = if unread_count > 0 {
                format!("Unread ({unread_count})")
            } else {
                "Unread".to_owned()
            };

            let segmented = el()
                .key("news/segmented-glass")
                .size(seg_w, seg_h)
                .radius(seg_h * 0.5)
                .continuous_corners()
                .fill(glass_fill)
                .border(1.0, glass_rim)
                .shadow(4.0, 14.0, glass_shadow)
                .clip_rounded(seg_h * 0.5)
                .child(
                    el().key("news/filter-pill")
                        .absolute(pill_x, seg_pad)
                        .size(seg_item_w, seg_pill_h)
                        .radius(seg_pill_h * 0.5)
                        .continuous_corners()
                        .fill(tint(p.accent, 0x24))
                        .border(1.0, tint(p.accent, 0x52))
                        .motion(rune::Spring::new(0.32, 0.16)),
                )
                .child(
                    row()
                        .w_full()
                        .h_full()
                        .px(seg_pad)
                        .items_center()
                        .child(
                            el().key("news/filter-all")
                                .w(seg_item_w)
                                .h(seg_pill_h)
                                .center()
                                .radius(seg_pill_h * 0.5)
                                .continuous_corners()
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut RustZone| s.news_unread_only = false)
                                .child(
                                    text("All")
                                        .max_w((seg_item_w - 8.0).max(1.0))
                                        .truncate()
                                        .font(font_ui(
                                            12.0,
                                            if !self.news_unread_only { 600.0 } else { 500.0 },
                                        ))
                                        .color(if !self.news_unread_only {
                                            rgb(p.accent)
                                        } else {
                                            rgb(p.muted)
                                        }),
                                ),
                        )
                        .child(
                            el().key("news/filter-unread")
                                .w(seg_item_w)
                                .h(seg_pill_h)
                                .center()
                                .radius(seg_pill_h * 0.5)
                                .continuous_corners()
                                .cursor(Cursor::Pointer)
                                .on_press(|s: &mut RustZone| s.news_unread_only = true)
                                .child(
                                    text(unread_label)
                                        .max_w((seg_item_w - 8.0).max(1.0))
                                        .truncate()
                                        .font(font_ui(
                                            12.0,
                                            if self.news_unread_only { 600.0 } else { 500.0 },
                                        ))
                                        .color(if self.news_unread_only {
                                            rgb(p.accent)
                                        } else {
                                            rgb(p.muted)
                                        }),
                                ),
                        ),
                );

            row()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(segmented)
                .child(if unread_count > 0 {
                    let ids = unread_ids.clone();
                    motion::interactive(
                        row()
                            .key("news/mark-all-read")
                            .label("Mark all as read")
                            .help("Mark all as read")
                            .h(36.0)
                            .px(12.0)
                            .items_center()
                            .gap(6.0)
                            .radius(18.0)
                            .continuous_corners()
                            .fill(glass_fill)
                            .border(1.0, glass_rim)
                            .shadow(4.0, 14.0, glass_shadow)
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| {
                                for id in &ids {
                                    s.state.seen_announcements.insert(*id);
                                    s.new_announcements.remove(id);
                                }
                                s.state.save();
                                s.push_toast("Marked all announcements as read");
                            })
                            .child(icon("check", 12.5, rgb(p.foreground)))
                            .child(if viewport_w >= 420.0 {
                                text("Mark read")
                                    .font(font_ui(11.5, 600.0))
                                    .color(rgb(p.foreground))
                            } else {
                                el()
                            }),
                    )
                } else {
                    el()
                })
        } else {
            let unread_label = if unread_count > 0 {
                format!("Unread ({unread_count})")
            } else {
                "Unread".to_owned()
            };
            let filter_pill = |key: &str, label: String, active: bool, target: bool| {
                motion::interactive(
                    el().key(key)
                        .px(11.0)
                        .py(5.0)
                        .radius(r_pill())
                        .fill(if active {
                            tint(p.accent, 0x22)
                        } else {
                            rune::Color::TRANSPARENT
                        })
                        .hover_fill(if active {
                            tint(p.accent, 0x2c)
                        } else {
                            rgb(p.raised)
                        })
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| s.news_unread_only = target)
                        .child(
                            text(label)
                                .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                                .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
                        ),
                )
            };

            let mut right_actions = row().items_center().gap(6.0).child(
                row()
                    .padding(3.0)
                    .gap(2.0)
                    .radius(r_pill())
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(filter_pill(
                        "news/filter-all",
                        "All".to_owned(),
                        !self.news_unread_only,
                        false,
                    ))
                    .child(filter_pill(
                        "news/filter-unread",
                        unread_label,
                        self.news_unread_only,
                        true,
                    )),
            );
            if unread_count > 0 {
                let ids = unread_ids.clone();
                right_actions = right_actions.child(
                    icon_button("news/mark-all-read", "check", "Mark all as read").on_press(
                        move |s: &mut RustZone| {
                            for id in &ids {
                                s.state.seen_announcements.insert(*id);
                                s.new_announcements.remove(id);
                            }
                            s.state.save();
                            s.push_toast("Marked all announcements as read");
                        },
                    ),
                );
            }

            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("News")
                                .font(font_ui(22.0, 700.0))
                                .color(rgb(p.foreground)),
                        )
                        .child(news_stats),
                )
                .child(right_actions)
        };

        let mut list = col().w_full().gap(if is_mobile { 14.0 } else { 16.0 });
        if items.is_empty() {
            list = list.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("bell", 28.0, rgb(p.muted)))
                    .child(caption("No announcements yet.")),
            );
        } else if is_mobile {
            let mut month_groups: Vec<NewsMonthGroup> = Vec::new();
            for entry in items {
                let label = self.news_cache[&entry.0][entry.2]
                    .start_date
                    .as_deref()
                    .map(format_month_group_header)
                    .unwrap_or_else(|| "RECENT".to_owned());
                if let Some(last) = month_groups.last_mut()
                    && last.0 == label
                {
                    last.1.push(entry);
                } else {
                    month_groups.push((label, vec![entry]));
                }
            }
            for (group, (month_label, group_items)) in month_groups.into_iter().enumerate() {
                let hdr = el().pl(4.0).child(
                    text(month_label)
                        .font(font_ui(11.0, 700.0))
                        .color(rgb(p.muted)),
                );
                let mut card = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .clip_rounded(r_lg());
                card = self.windowed_rows(
                    card,
                    format!("news-group/{group}"),
                    group_items,
                    76.0,
                    |s, ix, (cid, _, pos)| {
                        s.news_cache
                            .get(cid)
                            .and_then(|v| v.get(*pos))
                            .map(|item| format!("news/{cid}/{}", item.id))
                            .unwrap_or_else(|| format!("missing/{ix}"))
                    },
                    |state, ix, (cid, cname, pos)| {
                        let p = palette();
                        let cid = *cid;
                        let Some(item) = state.news_cache.get(&cid).and_then(|v| v.get(*pos))
                        else {
                            return el();
                        };
                        let cname = cname.as_ref();
                        let unread = state.new_announcements.contains(&item.id);
                        let date = item
                            .start_date
                            .as_deref()
                            .map(format_compact_due)
                            .unwrap_or_default();
                        let short_date = date.split(',').next().unwrap_or(&date).trim().to_owned();

                        let id = item.id;
                        let mut item_col = col()
                            .key(format!("news/{cid}/{id}"))
                            .w_full()
                            .px(14.0)
                            .py(12.0)
                            .gap(4.0)
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| s.open_announcement(cid, id));
                        if ix > 0 {
                            item_col =
                                item_col.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                        }
                        let mut title_left = row().items_start().gap(7.0).grow(1.0).min_w(0.0);
                        if unread {
                            title_left = title_left.child(
                                el().pt(5.5)
                                    .shrink_by(0.0)
                                    .child(el().size(6.0, 6.0).radius(3.0).fill(rgb(p.accent))),
                            );
                        }
                        title_left = title_left.child(
                            text(item.title.as_str())
                                .font(font_ui(13.5, if unread { 600.0 } else { 500.0 }))
                                .color(rgb(p.foreground))
                                .w_full()
                                .grow(1.0)
                                .min_w(0.0)
                                .wrap()
                                .max_lines(2),
                        );
                        let title_row = row()
                            .w_full()
                            .items_start()
                            .justify_between()
                            .gap(10.0)
                            .child(title_left)
                            .child(if !short_date.is_empty() {
                                el().pt(1.5).shrink_by(0.0).child(
                                    text(short_date)
                                        .font(font_ui(11.0, 500.0))
                                        .color(rgb(p.muted)),
                                )
                            } else {
                                el()
                            });
                        item_col = item_col.child(title_row).child(
                            el().pl(if unread { 13.0 } else { 0.0 }).child(
                                text(cname)
                                    .font(font_ui(11.5, 400.0))
                                    .color(rgb(p.muted))
                                    .truncate(),
                            ),
                        );
                        motion::interactive(item_col)
                    },
                );
                list = list.child(col().w_full().gap(6.0).child(hdr).child(card));
            }
        } else {
            let mut month_groups: Vec<NewsMonthGroup> = Vec::new();
            for entry in items {
                let label = self.news_cache[&entry.0][entry.2]
                    .start_date
                    .as_deref()
                    .map(format_month_group_header)
                    .unwrap_or_else(|| "RECENT".to_owned());
                if let Some(last) = month_groups.last_mut()
                    && last.0 == label
                {
                    last.1.push(entry);
                } else {
                    month_groups.push((label, vec![entry]));
                }
            }
            for (group, (month_label, group_items)) in month_groups.into_iter().enumerate() {
                let hdr = el().pl(4.0).child(
                    text(month_label)
                        .font(font_ui(11.0, 700.0))
                        .color(rgb(p.muted)),
                );
                let mut card = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .clip_rounded(r_lg());
                card = self.windowed_rows(
                    card,
                    format!("news-group/{group}"),
                    group_items,
                    76.0,
                    |s, ix, (cid, _, pos)| {
                        s.news_cache
                            .get(cid)
                            .and_then(|v| v.get(*pos))
                            .map(|item| format!("news/{cid}/{}", item.id))
                            .unwrap_or_else(|| format!("missing/{ix}"))
                    },
                    |state, ix, (cid, cname, pos)| {
                        let p = palette();
                        let cid = *cid;
                        let Some(item) = state.news_cache.get(&cid).and_then(|v| v.get(*pos))
                        else {
                            return el();
                        };
                        let cname = cname.as_ref();
                        let unread = state.new_announcements.contains(&item.id);
                        let date = item
                            .start_date
                            .as_deref()
                            .map(format_compact_due)
                            .unwrap_or_default();
                        let short_date = date.split(',').next().unwrap_or(&date).trim().to_owned();

                        let id = item.id;

                        let mut item_row = row()
                            .key(format!("news/{cid}/{id}"))
                            .w_full()
                            .px(16.0)
                            .py(12.0)
                            .items_center()
                            .justify_between()
                            .gap(16.0)
                            .hover_fill(rgb(p.raised))
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| {
                                s.state.seen_announcements.insert(id);
                                s.state.save();
                                s.new_announcements.remove(&id);
                                let Some(item) = s
                                    .news_cache
                                    .get(&cid)
                                    .and_then(|items| items.iter().find(|n| n.id == id))
                                else {
                                    return;
                                };
                                s.read_announcement(
                                    item.title.clone(),
                                    item.body.html.clone(),
                                    format!("/d2l/home/{cid}"),
                                );
                            })
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(el().size(6.0, 6.0).shrink_by(0.0).radius(3.0).fill(
                                        if unread {
                                            rgb(p.accent)
                                        } else {
                                            rune::Color::TRANSPARENT
                                        },
                                    ))
                                    .child(
                                        text(item.title.as_str())
                                            .font(font_ui(13.5, if unread { 600.0 } else { 500.0 }))
                                            .color(if unread {
                                                rgb(p.foreground)
                                            } else {
                                                tint(p.foreground, 0xd8)
                                            })
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .truncate(),
                                    ),
                            )
                            .child(
                                row()
                                    .items_center()
                                    .gap(14.0)
                                    .shrink_by(0.0)
                                    .child(
                                        el().max_w(260.0).child(
                                            text(cname)
                                                .font(font_ui(12.0, 400.0))
                                                .color(rgb(p.muted))
                                                .truncate(),
                                        ),
                                    )
                                    .child(
                                        el().w(54.0).items_end().child(
                                            text(short_date)
                                                .font(font_ui(12.0, 500.0))
                                                .color(tint(p.muted, 0xcc)),
                                        ),
                                    )
                                    .child(icon("chevron", 13.0, tint(p.muted, 0x99))),
                            );
                        if ix > 0 {
                            item_row =
                                item_row.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
                        }
                        motion::interactive(item_row)
                    },
                );
                list = list.child(col().w_full().gap(6.0).child(hdr).child(card));
            }
        }

        self.attach_pull_to_refresh(
            col()
                .key("scroll/announcements")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 32.0 })
                        .pt(if is_mobile { 14.0 } else { 24.0 })
                        .pb(if is_mobile { 104.0 } else { 28.0 })
                        .gap(if is_mobile { 12.0 } else { 20.0 })
                        .child(header)
                        .child(list),
                ),
        )
    }

    pub fn all_grades_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let q = self.query().trim().to_lowercase();
        let index = self.feed_index();

        // Newest year first; anything without a year goes last.
        type Modules<'a> = Vec<(&'a crate::api::Course, Vec<usize>)>;
        let mut years: std::collections::BTreeMap<std::cmp::Reverse<Option<u32>>, Modules> =
            Default::default();
        for course in &self.courses {
            let Some(grades) = self.grades_cache.get(&course.id) else {
                continue;
            };
            let course_found = q.is_empty() || index.courses[&course.id].search.contains(&q);
            let shown: Vec<usize> = (0..grades.len())
                .filter(|pos| course_found || index.grades[&course.id][*pos].name.contains(&q))
                .collect();
            if !shown.is_empty() {
                years
                    .entry(std::cmp::Reverse(course.year()))
                    .or_default()
                    .push((course, shown));
            }
        }
        let loading = self.courses.iter().any(|c| {
            !self.grades_cache.contains_key(&c.id)
                && self
                    .fetches
                    .contains((c.id, crate::fetch::Resource::Grades))
        });

        let page_w = viewport_w - if is_mobile { 28.0 } else { 64.0 };

        let mut sections = col().w_full().gap(if is_mobile { 20.0 } else { 28.0 });
        if years.is_empty() {
            sections = sections.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("grade", 28.0, rgb(p.muted)))
                    .child(caption(if !q.is_empty() {
                        "No matching grades"
                    } else if loading {
                        "Loading grades…"
                    } else {
                        "No grades yet"
                    })),
            );
        }
        let any = !years.is_empty();
        for (n, (std::cmp::Reverse(year), modules)) in years.into_iter().enumerate() {
            let open = !q.is_empty() || self.grade_years_open.get(&year).copied().unwrap_or(n == 0);
            let results: Vec<f64> = modules
                .iter()
                .filter_map(|(course, _)| module_result(&self.grades_cache[&course.id]))
                .collect();
            let average =
                (!results.is_empty()).then(|| results.iter().sum::<f64>() / results.len() as f64);
            let label = year.map_or_else(|| "Other".to_owned(), |y| y.to_string());
            let mut heading = row()
                .key(format!("grades/year-{label}"))
                .role("button")
                .focusable(true)
                .w_full()
                .px(8.0)
                .py(8.0)
                .items_center()
                .gap(10.0)
                .radius(r_sm())
                .continuous_corners()
                .hover_fill(tint(p.foreground, 0x0a))
                .cursor(Cursor::Pointer)
                .on_press(move |s: &mut RustZone| {
                    s.grade_years_open.insert(year, !open);
                })
                .child(
                    icon("chevron", 14.0, tint(p.foreground, 0x90))
                        .icon_rotation(if open {
                            std::f32::consts::FRAC_PI_2
                        } else {
                            0.0
                        })
                        .motion(motion::snappy()),
                )
                .child(
                    text(label)
                        .font(font_ui(18.0, 700.0))
                        .color(rgb(p.foreground))
                        .grow(1.0),
                );
            if let Some(average) = average {
                heading = heading.child(
                    row()
                        .shrink_by(0.0)
                        .items_center()
                        .gap(8.0)
                        .child(
                            text("Average")
                                .font(font_ui(12.0, 400.0))
                                .color(tint(p.foreground, 0x88)),
                        )
                        .child(
                            text(format!("{average:.0}%"))
                                .font(font_ui(18.0, 700.0))
                                .color(rgb(p.foreground)),
                        ),
                );
            }
            let mut section = col().w_full().gap(10.0).child(motion::interactive(heading));
            if open {
                section = section.child(self.year_grades(modules, &index, page_w));
            }
            sections = sections.child(section);
        }
        if any && loading {
            sections = sections.child(
                row()
                    .w_full()
                    .justify_center()
                    .child(caption("Loading more grades…")),
            );
        }

        let mut page = col()
            .w_full()
            .px(if is_mobile { 14.0 } else { 32.0 })
            .pt(if is_mobile { 14.0 } else { 24.0 })
            .pb(if is_mobile { 104.0 } else { 24.0 })
            .gap(16.0);
        if !is_mobile {
            page = page.child(
                text("Grades")
                    .font(font_ui(22.0, 700.0))
                    .color(rgb(p.foreground)),
            );
        }
        self.attach_pull_to_refresh(
            col()
                .key("scroll/grades")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(page.child(sections)),
        )
    }

    /// A year's modules, one under the other, with their marks in shared columns.
    fn year_grades(
        &self,
        modules: Vec<(&crate::api::Course, Vec<usize>)>,
        index: &Arc<FeedIndex>,
        width: f32,
    ) -> El {
        const RESULT_W: f32 = 84.0;
        const PAD: f32 = 10.0;
        let p = palette();
        let modules: Vec<_> = modules
            .into_iter()
            .map(|(course, mut shown)| {
                // The overall mark is the module's result, not another piece of work.
                let grades = &self.grades_cache[&course.id];
                shown.retain(|pos| !is_overall(&grades[*pos]));
                (course, shown)
            })
            .collect();
        let stacked = width < 760.0;
        let title_w = (width * 0.3).clamp(280.0, 500.0);
        let fit = ((width - title_w - RESULT_W - PAD * 2.0) / 170.0).max(1.0) as usize;
        let most = modules.iter().map(|(_, shown)| shown.len()).max();
        let columns = if stacked {
            1
        } else {
            most.unwrap_or(1).clamp(1, fit)
        };

        let mut table = col()
            .w_full()
            .radius(r_lg())
            .continuous_corners()
            .fill(rgb(p.panel))
            .border(1.0, divider_subtle())
            .clip_rounded(r_lg());
        for (n, (course, shown)) in modules.into_iter().enumerate() {
            let cid = course.id;
            let open = course.clone();
            let title = motion::interactive(
                row()
                    .key(format!("grades-mod/{cid}"))
                    .role("button")
                    .focusable(true)
                    .px(12.0)
                    .py(8.0)
                    .min_h(54.0)
                    .items_center()
                    .gap(14.0)
                    .radius(r_sm())
                    .continuous_corners()
                    .hover_fill(rgb(p.raised))
                    .cursor(Cursor::Pointer)
                    .help(course.label().to_owned())
                    .on_press(move |s: &mut RustZone| {
                        s.open_course_at(open.clone(), crate::CourseTab::Grades);
                    })
                    .child(if stacked {
                        self.course_thumb(cid, 52.0, 36.0)
                    } else {
                        self.course_thumb(cid, 68.0, 42.0)
                    })
                    .child(
                        text(course.title())
                            .font(font_ui(14.0, 600.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap()
                            .max_lines(2),
                    ),
            );
            let mut result = row()
                .key(format!("grades-result/{cid}"))
                .w(RESULT_W)
                .min_h(54.0)
                .shrink_by(0.0)
                .pr(12.0)
                .items_center()
                .justify_end();
            if let Some(percent) = module_result(&self.grades_cache[&cid]) {
                result = result.help("Module result").child(
                    text(format!("{}%", (percent * 10.0).round() / 10.0))
                        .font(font_ui(17.0, 700.0))
                        .color(rgb(grade_color(percent / 100.0))),
                );
            }
            let lines: Vec<(usize, Vec<usize>)> = shown
                .chunks(columns)
                .enumerate()
                .map(|(line, cells)| (line * columns, cells.to_vec()))
                .collect();
            let index = index.clone();
            let marks = self.windowed_rows(
                col().gap(2.0),
                format!("grade-group/{cid}"),
                lines,
                if stacked { 40.0 } else { 54.0 },
                move |_, line, _| format!("grade-line/{cid}/{line}"),
                move |s, line, (first, cells)| {
                    let mut marks = row().w_full();
                    let mut details = None;
                    for column in 0..columns {
                        let mut cell = el().w(0.0).min_w(0.0).grow(1.0);
                        if let Some(&pos) = cells.get(column)
                            && let Some(g) = s.grades_cache.get(&cid).and_then(|v| v.get(pos))
                            && let Some(info) = index.grades.get(&cid).and_then(|v| v.get(pos))
                        {
                            let key = format!("grade/{cid}/{}", first + column);
                            cell = cell.child(info.pressable(
                                s,
                                cid,
                                g,
                                grade_cell(key, g, info.comment.clone(), stacked),
                            ));
                            if info.expanded(s, cid, g) {
                                details = Some(grade_details(cid, g));
                            }
                        }
                        marks = marks.child(cell);
                    }
                    let mut lines = col()
                        .key(format!("grade-line/{cid}/{line}"))
                        .w_full()
                        .gap(4.0)
                        .child(marks);
                    if let Some(details) = details {
                        lines = lines.child(details);
                    }
                    lines
                },
            );
            let mut module = if stacked {
                col()
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .child(title.grow(1.0).min_w(0.0))
                            .child(result),
                    )
                    .child(marks.w_full())
            } else {
                row()
                    .items_start()
                    .child(title.w(title_w).shrink_by(0.0))
                    .child(marks.grow(1.0).min_w(0.0))
                    .child(result)
            }
            .key(format!("grades-row/{cid}"))
            .w_full()
            .px(PAD)
            .py(8.0);
            if n > 0 {
                module = module.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
            }
            table = table.child(module);
        }
        table
    }
}

/// One piece of graded work: its name over its mark, or beside it when stacked.
fn grade_cell(
    key: String,
    grade: &crate::api::GradeValue,
    comment: Option<String>,
    stacked: bool,
) -> El {
    let p = palette();
    let mark = super::courses::grade_mark(&key, &earned_mark(grade), p.foreground);
    let mut marks = row().shrink_by(0.0).items_center().gap(8.0);
    let feedback = comment.map(|comment| {
        el().shrink_by(0.0)
            .help(comment)
            .label("Feedback")
            .child(icon("file_text", 13.0, tint(p.foreground, 0x80)))
    });
    let name = text(grade.grade_object_name.as_str())
        .font(font_ui(12.0, 450.0))
        .color(tint(p.foreground, 0xa0))
        .min_w(0.0);
    let cell = if stacked {
        if let Some(feedback) = feedback {
            marks = marks.child(feedback);
        }
        row()
            .min_h(40.0)
            .items_center()
            .gap(12.0)
            .child(name.grow(1.0).wrap().max_lines(2))
            .child(marks.child(mark))
    } else {
        marks = marks.child(mark);
        if let Some(feedback) = feedback {
            marks = marks.child(feedback);
        }
        col()
            .min_h(54.0)
            .justify_center()
            .gap(3.0)
            .child(name.w_full().truncate())
            .child(marks)
    };
    cell.key(key)
        .w_full()
        .px(12.0)
        .py(6.0)
        .radius(r_sm())
        .continuous_corners()
        .hover_fill(rgb(p.raised))
}

fn grade_color(ratio: f64) -> u32 {
    let p = palette();
    match ratio {
        r if r >= 0.7 => p.green,
        r if r >= 0.6 => p.blue,
        r if r >= 0.5 => p.yellow,
        _ => p.red,
    }
}

/// LearningZone lists a module's overall mark among its work, under the name SAP.
fn is_overall(grade: &crate::api::GradeValue) -> bool {
    grade.grade_object_name.trim().eq_ignore_ascii_case("sap") && grade.ratio().is_some()
}

/// A module's overall mark as a percentage, or the mean of its marks without one.
pub(super) fn module_result(grades: &[crate::api::GradeValue]) -> Option<f64> {
    if let Some(overall) = grades.iter().find(|g| is_overall(g)) {
        return overall.ratio().map(|r| r * 100.0);
    }
    let marks: Vec<f64> = grades.iter().filter_map(|g| g.ratio()).collect();
    (!marks.is_empty()).then(|| marks.iter().sum::<f64>() / marks.len() as f64 * 100.0)
}

/// The marks earned, such as 45/50, unless the grade is a word or a letter.
fn earned_mark(grade: &crate::api::GradeValue) -> String {
    let shown = grade.display_score();
    let numeric = shown.ends_with('%') || shown.contains('/');
    if numeric
        && let (Some(earned), Some(total)) = (grade.points_numerator, grade.points_denominator)
        && total > 0.0
    {
        let short = |n: f64| (n * 100.0).round() / 100.0;
        return format!("{}/{}", short(earned), short(total));
    }
    shown.replace(" %", "%")
}

#[cfg(test)]
mod grades_page_tests {
    use super::*;

    #[test]
    fn every_year_is_listed_and_older_years_unfold() {
        for width in [412.0, 1280.0, 1800.0] {
            let mut rt = crate::assignment_submission_tests::runtime();
            rt.set_viewport((width, 1400.0), 1.0);
            rt.update(|s, tx| {
                crate::demo_scene_grades(s);
                tx.instant();
            });
            rt.frame(0.1);
            // The dashboard shows 2026 only, which must not limit this page.
            assert!(rt.state.visible_courses_cache.iter().all(|c| c.id < 200));
            assert!(rt.find("grade/102/0").is_some(), "{width}");
            assert!(rt.find("grade/201/0").is_none(), "{width}");
            rt.click("grades/year-2025");
            rt.frame(1.0);
            assert!(rt.find("grade/201/0").is_some(), "{width}");
            // Every module spans the page, and their marks share columns.
            rt.click("grades/year-2024");
            rt.frame(1.5);
            let rect = |key: &str| rt.presented(key).unwrap().0;
            let year = rect("grades/year-2024");
            for id in 301..=306 {
                let module = rect(&format!("grades-row/{id}"));
                assert!((module[2] - year[2]).abs() < 3.0, "{width} {id}");
                assert!(
                    (rect(&format!("grade/{id}/0"))[0] - rect("grade/301/0")[0]).abs() < 0.5,
                    "{width} {id}"
                );
            }
            // The overall mark is the result, not a piece of work.
            assert!(rt.find("grade/301/1").is_some());
            assert!(rt.find("grade/301/2").is_none());
            rt.click("grades/year-2026");
            rt.frame(2.0);
            assert!(rt.find("grade/102/0").is_none(), "{width}");
            assert!(rt.find("grades/year-2024").is_some(), "{width}");
        }
    }

    #[test]
    fn an_overall_mark_is_the_result_and_is_not_averaged_in() {
        let grades = |json| serde_json::from_value::<Vec<crate::api::GradeValue>>(json).unwrap();
        let mark = |name: &str, earned: f64| serde_json::json!({"GradeObjectName": name, "PointsNumerator": earned, "PointsDenominator": 100.0});
        let with = grades(serde_json::json!([
            mark("SAP", 85.8),
            mark("Test", 78.0),
            mark("Exam", 90.0)
        ]));
        assert!((module_result(&with).unwrap() - 85.8).abs() < 1e-9);
        let without = grades(serde_json::json!([mark("Test", 78.0), mark("Exam", 90.0)]));
        assert!((module_result(&without).unwrap() - 84.0).abs() < 1e-9);
        assert_eq!(module_result(&[]), None);
    }

    #[test]
    fn marks_show_points_but_keep_words() {
        let mark = |json| earned_mark(&serde_json::from_value(json).unwrap());
        assert_eq!(
            mark(
                serde_json::json!({"DisplayedGrade": "46 %", "PointsNumerator": 11.5, "PointsDenominator": 25.0})
            ),
            "11.5/25"
        );
        assert_eq!(mark(serde_json::json!({"DisplayedGrade": "99 %"})), "99%");
        assert_eq!(
            mark(
                serde_json::json!({"DisplayedGrade": "Merit", "PointsNumerator": 6.0, "PointsDenominator": 10.0})
            ),
            "Merit"
        );
        assert_eq!(mark(serde_json::json!({})), "—");
    }
}

#[cfg(test)]
mod deadline_layout_tests {
    use super::*;

    fn view(state: &(RustZone, Deadline), _: &mut rune::Cx<(RustZone, Deadline)>) -> El {
        col().w_full().padding(24.0).child(state.0.deadline_row(
            "test",
            0,
            101,
            "Data Structures and Algorithms",
            &state.1,
            0,
            false,
            false,
        ))
    }

    #[test]
    fn score_badge_and_due_date_fit_without_overlapping() {
        for width in [640.0, 800.0, 1240.0] {
            for font_size in [14.0, 22.0] {
                for score in ["99 / 100", "1000 / 1000 (100%)"] {
                    let mut app = RustZone::from_state(
                        crate::cli::CliOptions {
                            cookie: "/tmp/rustzone-layout-test-no-cookie".into(),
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
                    let deadline = Deadline {
                        id: 42,
                        course_id: 101,
                        kind: DeadlineKind::Assignment,
                        start_date: None,
                        end_date: None,
                        title: "The Back Button".into(),
                        due_date: Some("2026-12-15T23:59:00Z".into()),
                        url: String::new(),
                        submitted: Some(true),
                        score: Some(score.into()),
                    };
                    let mut rt = rune::Runtime::new(
                        (app, deadline),
                        view,
                        (width, 400.0),
                        rune::Env::new(true, 1.0),
                    );
                    rt.frame(0.0);
                    let bounds = |key: &str| {
                        rt.elements()
                            .iter()
                            .find(|e| e.key.as_deref() == Some(key))
                            .unwrap()
                            .rect
                    };
                    let row = bounds("deadline/test/101/0");
                    let due = bounds("deadline/test/101/0/due");
                    let badge = bounds("deadline/test/101/0/status");
                    let text = bounds("deadline/test/101/0/score");
                    assert!(
                        due[0] + due[2] + 11.9 <= badge[0],
                        "date overlaps badge: {due:?}, {badge:?}"
                    );
                    assert!(
                        text[0] >= badge[0] && text[0] + text[2] <= badge[0] + badge[2] + 0.1,
                        "score overflows badge: {text:?}, {badge:?}"
                    );
                    assert!(
                        badge[0] + badge[2] <= row[0] + row[2] - 13.9,
                        "badge overflows row: {badge:?}, {row:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn grade_and_assignment_titles_match_across_punctuation() {
        assert!(titles_match(
            "assessment 2 - guioo specification module selector",
            "assessment 2 - gui/oo specification, module selector"
        ));
        assert!(titles_match("portfolio", "assessment 1 - portfolio"));
        assert!(!titles_match("sap", "assessment 1 - portfolio"));
    }

    #[test]
    fn deadlines_view_separates_todo_overdue_and_done_and_merges_module_links() {
        let mut app = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/tmp/rustzone-deadlines-view-no-cookie".into(),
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
        app.deadlines_cache.clear();
        app.deadlines_cache.insert(
            101,
            vec![
                Deadline {
                    id: 601,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: "Submitted Future Work".into(),
                    start_date: None,
                    due_date: Some("2099-01-15T23:59:00Z".into()),
                    end_date: None,
                    url: String::new(),
                    submitted: Some(true),
                    score: Some("99 / 100".into()),
                },
                Deadline {
                    id: 602,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: "Past Work".into(),
                    start_date: None,
                    due_date: Some("2020-01-15T23:59:00Z".into()),
                    end_date: None,
                    url: String::new(),
                    submitted: Some(false),
                    score: None,
                },
                Deadline {
                    id: 603,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: "Undated Work".into(),
                    start_date: None,
                    due_date: None,
                    end_date: None,
                    url: String::new(),
                    submitted: None,
                    score: None,
                },
            ],
        );
        app.view = crate::View::Deadlines;
        app.show_other_deadlines = true;
        app.bump_data_rev();

        let mut rt =
            rune::Runtime::new(app, crate::view, (1240.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);

        // Nothing is left to hand in: submitted work isn't listed, however far off it is due.
        assert!(rt.find("deadline/todo-0/101/0").is_none());
        // Undated standalone item + module-linked assignment from demo_scene (501).
        assert!(rt.find("deadline/undated/101/0").is_some());
        assert!(rt.find("deadline/undated/101/1").is_some());
        for (tab, row) in [("overdue", "overdue-0"), ("done", "done-0")] {
            rt.click(&format!("dl/{tab}"));
            rt.frame(rt.state.deadline_tab as u8 as f64);
            assert!(rt.find(&format!("deadline/{row}/101/0")).is_some(), "{tab}");
            assert!(rt.find(&format!("deadline/{row}/101/1")).is_none(), "{tab}");
        }
        // A picked day shows what was due on it, whichever tab is open.
        rt.update(|s, tx| {
            // The local date: late evening UTC is already the 16th further east.
            let local = format_iso_short("2020-01-15T23:59:00Z");
            s.deadline_day = Some((2020, 1, local[8..10].parse().unwrap()));
            tx.instant();
        });
        rt.frame(4.0);
        assert!(rt.find("deadline/found/101/0").is_some());
        assert!(rt.find("deadline/found/101/1").is_none());
    }

    #[test]
    fn open_quizzes_are_listed_even_once_taken() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, _| {
            let quiz = |id, start: Option<&str>, end: Option<&str>, due: Option<&str>, taken| {
                let mut d = s.deadlines_cache[&101][0].clone();
                d.id = id;
                d.kind = DeadlineKind::Quiz;
                d.title = format!("Quiz {id}");
                d.start_date = start.map(str::to_owned);
                d.end_date = end.map(str::to_owned);
                d.due_date = due.map(str::to_owned);
                d.submitted = taken;
                d.score = None;
                d
            };
            let (past, future) = (Some("2020-01-15T12:00:00Z"), Some("2099-01-15T12:00:00Z"));
            let quizzes = vec![
                quiz(1, None, None, None, None),       // open
                quiz(2, past, None, None, Some(true)), // open, taken before
                quiz(3, past, future, past, None),     // late, but not closed yet
                quiz(4, past, past, None, Some(true)), // closed
                quiz(5, past, None, past, None),       // over
                quiz(6, future, None, None, None),     // not open yet
                quiz(7, past, None, future, None),     // due, so it's under a date
            ];
            s.content_cache.clear();
            s.grades_cache.clear();
            s.deadlines_cache.clear();
            s.deadlines_cache.insert(101, quizzes);
            s.assignment = None;
            s.view = crate::View::Deadlines;
            s.bump_data_rev();
        });
        rt.set_viewport((1240.0, 1400.0), 1.0);
        rt.frame(0.0);
        let count = |rt: &rune::Runtime<RustZone>, list: &str| {
            (0..9)
                .filter(|ix| rt.find(&format!("deadline/{list}/101/{ix}")).is_some())
                .count()
        };
        assert_eq!(count(&rt, "quizzes"), 3);
        assert_eq!(count(&rt, "undated"), 1);
        assert_eq!(count(&rt, "todo-0"), 1);
        // Without a due date, each is on the day it closes or opened.
        let june = Some("2020-06-10T12:00:00Z");
        let mut quiz = rt.state.deadlines_cache[&101][0].clone();
        assert_eq!(quiz.calendar_date(), None);
        quiz.start_date = june.map(str::to_owned);
        assert_eq!(quiz.calendar_date(), june);
        rt.update(|s, _| {
            s.deadlines_cache.insert(102, vec![quiz]);
            s.bump_data_rev();
            s.deadline_day = Some((2020, 6, 10));
        });
        rt.frame(0.5);
        assert!(rt.find("deadline/found/102/0").is_some());
        // The dashboard lists the open ones too, and opens them.
        rt.update(|s, _| s.set_view(crate::View::Courses));
        rt.frame(0.7);
        rt.frame(1.5);
        assert!(rt.find("dash/quiz/2").is_some() && rt.find("dash/quizzes-more").is_some());
        rt.click("dash/quiz/0");
        assert!(rt.state.quiz.is_some());
        rt.update(|s, _| {
            s.quiz = None;
            s.deadlines_cache.remove(&102);
            s.view = crate::View::Deadlines;
            s.bump_data_rev();
        });
        // One is due that day and another opens on it.
        rt.update(|s, _| s.deadline_day = Some((2099, 1, 15)));
        rt.frame(2.0);
        assert_eq!(count(&rt, "found"), 2);
    }

    #[test]
    fn effective_dates_fall_back_from_start_to_clamped_due_and_sibling_id() {
        let now = parse_iso_unix("2026-12-14T12:00:00Z").unwrap();
        let make = |id, title: &str, start: Option<&str>, due: Option<&str>| Deadline {
            id,
            course_id: 101,
            kind: DeadlineKind::Assignment,
            title: title.into(),
            start_date: start.map(str::to_owned),
            due_date: due.map(str::to_owned),
            end_date: None,
            url: String::new(),
            submitted: None,
            score: None,
        };
        let grades = vec![crate::api::GradeValue {
            last_modified: Some("2026-12-10T04:23:33Z".into()),
            released_date: None,
            grade_object_identifier: "1".into(),
            grade_object_name: "The Back Button".into(),
            displayed_grade: Some("99 %".into()),
            points_numerator: Some(99.0),
            points_denominator: Some(100.0),
            weighted_numerator: None,
            weighted_denominator: None,
            comments: None,
        }];
        let items = vec![
            make(10, "Early Undated", None, None),
            make(
                20,
                "Mock Test 1",
                Some("2026-12-05T17:00:00Z"),
                Some("2026-12-07T16:59:59Z"),
            ),
            make(30, "Group Project", None, Some("2026-12-11T16:59:59Z")),
            make(40, "The Emergency Room", None, Some("2026-12-15T16:59:59Z")),
            make(41, "The Back Button", None, Some("2026-12-15T16:59:59Z")),
            make(42, "Who Gets the Next Ride", None, None),
            make(50, "Future Ungraded", None, Some("2026-12-20T16:59:59Z")),
        ];
        let dates = compute_effective_dates(&items, &grades, now);
        assert_eq!(dates[0], None);
        assert_eq!(dates[1], parse_iso_unix("2026-12-05T17:00:00Z"));
        assert_eq!(dates[2], parse_iso_unix("2026-12-11T16:59:59Z"));
        // Batch shares The Back Button's Dec 10 grade timestamp rather than jumping to `now`.
        let dec10 = parse_iso_unix("2026-12-10T04:23:33Z");
        assert_eq!(dates[3], dec10);
        assert_eq!(dates[4], dec10);
        // Undated sibling inherits Dec 10 from its lower-ID sibling.
        assert_eq!(dates[5], dec10);
        // Ungraded future item lands in the recent week without jumping above today's uploads.
        assert_eq!(dates[6], Some(now - 86_400));
    }
}

#[test]
fn malformed_dates_keep_utf8_boundaries() {
    for value in [
        "2026-01-日",
        "2026-01-01T12:日",
        "2026-日-01",
        "2026-01-01T12:3日",
    ] {
        assert!(!format_compact_due(value).is_empty());
        let _ = format_day_group_header(value, (2026, 1, 1));
        let _ = format_month_group_header(value);
    }
}

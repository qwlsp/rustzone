//! Global feeds: Deadlines, Announcements, and All Grades views.
use crate::{
    DeadlineFilter, RustZone,
    api::{
        Deadline, DeadlineKind, DeadlineUrgency, Module, Topic, format_iso_short, now_unix_secs,
        parse_iso_unix, strip_html_plain, today_local_ymd,
    },
    motion,
    theme::palette,
    ui::{
        caption, contrast_text, divider_subtle, font_mono, font_ui, icon, icon_button, pill, r_lg,
        r_md, r_pill, r_sm, rgb, scroll_spec, tint,
    },
};
use rune::{Cursor, El, col, el, row, text};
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
        let target = self.target;
        let expanded = self.expanded(state, course_id, grade);
        let hint = match target {
            GradeTarget::Assignment(_) => "View assignment",
            GradeTarget::Quiz(_) => "View quiz and previous attempts",
            GradeTarget::Details if expanded => "Hide grade details",
            GradeTarget::Details => "View grade details",
        };
        let key = grade_key(grade).to_owned();
        let item = motion::interactive(item.cursor(Cursor::Pointer).help(hint).on_press(
            move |s: &mut RustZone| match target {
                GradeTarget::Assignment(id) => s.open_assignment(course_id, id, None),
                GradeTarget::Quiz(id) => s.open_quiz(course_id, id),
                GradeTarget::Details => {
                    s.expanded_grade = (!expanded).then(|| (course_id, key.clone()));
                }
            },
        ));
        if !expanded {
            return item;
        }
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
        col().w_full().gap(4.).child(item).child(details)
    }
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
            if let Some(iso) = &index.records[&cid][ix].due_date {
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
    ) -> El {
        let p = palette();
        let (submitted, score) = self.deadline_status(cid, d);
        let is_submitted = submitted == Some(true) || score.is_some();
        let urgency = d.urgency(now);
        let countdown = d
            .due_date
            .as_deref()
            .and_then(|iso| format_relative_countdown(iso, now));

        let status_color = if is_submitted {
            p.green
        } else {
            match urgency {
                DeadlineUrgency::Overdue => {
                    if submitted == Some(false) {
                        p.red
                    } else {
                        p.muted
                    }
                }
                DeadlineUrgency::DueSoon => p.yellow,
                DeadlineUrgency::ThisWeek => p.blue,
                DeadlineUrgency::Later => p.accent,
                DeadlineUrgency::NoDueDate => p.muted,
            }
        };

        let status_el = if let Some(sc) = score {
            let short_sc = sc.split(" (").next().unwrap_or(&sc).to_owned();
            row()
                .px(8.0)
                .py(3.0)
                .items_center()
                .gap(5.0)
                .radius(r_pill())
                .continuous_corners()
                .fill(tint(p.green, 0x24))
                .border(1.0, tint(p.green, 0x48))
                .help(sc)
                .child(icon("award", 12.0, rgb(p.green)))
                .child(
                    text(short_sc)
                        .key(format!("deadline/{key_prefix}/{cid}/{ix}/score"))
                        .font(font_ui(11.5, 600.0))
                        .color(rgb(p.green)),
                )
        } else if is_submitted {
            el().size(24.0, 24.0)
                .center()
                .radius(r_pill())
                .fill(tint(p.green, 0x20))
                .help("Submitted")
                .child(icon("upload", 12.5, rgb(p.green)))
        } else {
            match urgency {
                DeadlineUrgency::Overdue => {
                    if submitted == Some(false) {
                        el().size(24.0, 24.0)
                            .center()
                            .radius(r_pill())
                            .fill(tint(p.red, 0x20))
                            .help("Not submitted")
                            .child(icon("close", 12.5, rgb(p.red)))
                    } else {
                        el().size(24.0, 24.0).center().help("Past").child(icon(
                            "clock",
                            13.0,
                            rgb(p.muted),
                        ))
                    }
                }
                DeadlineUrgency::DueSoon | DeadlineUrgency::ThisWeek | DeadlineUrgency::Later => {
                    pill(countdown.unwrap_or_else(|| "Soon".into()), status_color)
                }
                DeadlineUrgency::NoDueDate => el(),
            }
        };

        let due_str = d.due_date.as_deref().map(format_compact_due);
        let (kind_icon, kind_hint) = match d.kind {
            DeadlineKind::Assignment => ("file_text", "Assignment"),
            DeadlineKind::Quiz => ("clipboard-check", "Quiz"),
            DeadlineKind::Event => ("calendar", "Event"),
        };
        let is_past_done = urgency == DeadlineUrgency::Overdue && is_submitted;

        let row_body = if is_mobile {
            let mut item_row = row()
                .key(format!("deadline/{key_prefix}/{cid}/{ix}"))
                .w_full()
                .px(14.0)
                .py(12.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .hover_fill(rgb(p.raised))
                .cursor(Cursor::Pointer)
                .on_press(Self::deadline_action(cid, d));
            if ix > 0 {
                item_row = item_row.border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle());
            }
            let subtitle_el = if key_prefix.starts_with("up") || due_str.is_none() {
                text(cname.to_owned())
                    .font(font_ui(11.5, 400.0))
                    .color(rgb(p.muted))
                    .truncate()
            } else {
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .gap(8.0)
                    .child(
                        text(cname.to_owned())
                            .font(font_ui(11.5, 400.0))
                            .color(rgb(p.muted))
                            .grow(1.0)
                            .min_w(0.0)
                            .truncate(),
                    )
                    .child(
                        text(due_str.unwrap_or_default())
                            .font(font_ui(11.0, 500.0))
                            .color(rgb(p.muted))
                            .shrink_by(0.0),
                    )
            };
            item_row
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .child(
                            text(d.title.as_str())
                                .font(font_ui(13.5, 600.0))
                                .color(if is_past_done {
                                    tint(p.foreground, 0xc8)
                                } else {
                                    rgb(p.foreground)
                                })
                                .w_full()
                                .wrap()
                                .max_lines(2),
                        )
                        .child(subtitle_el),
                )
                .child(status_el.shrink_by(0.0))
        } else {
            row()
                .key(format!("deadline/{key_prefix}/{cid}/{ix}"))
                .w_full()
                .px(14.0)
                .py(10.0)
                .items_center()
                .justify_between()
                .gap(16.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.panel))
                .border(1.0, divider_subtle())
                .hover_fill(rgb(p.raised))
                .hover_border(tint(status_color, 0x66))
                .cursor(Cursor::Pointer)
                .on_press(Self::deadline_action(cid, d))
                .child(
                    row()
                        .items_center()
                        .gap(12.0)
                        .grow(1.0)
                        .min_w(0.0)
                        .child(
                            el().help(kind_hint)
                                .child(icon(kind_icon, 14.5, rgb(p.muted))),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(d.title.as_str())
                                        .font(font_ui(13.5, 600.0))
                                        .color(if is_past_done {
                                            tint(p.foreground, 0xc8)
                                        } else {
                                            rgb(p.foreground)
                                        })
                                        .truncate(),
                                )
                                .child(
                                    text(cname.to_owned())
                                        .font(font_ui(12.0, 400.0))
                                        .color(rgb(p.muted))
                                        .truncate(),
                                ),
                        ),
                )
                .child(
                    row()
                        .shrink_by(0.0)
                        .items_center()
                        .gap(12.0)
                        .child(
                            row()
                                .key(format!("deadline/{key_prefix}/{cid}/{ix}/due"))
                                .min_w(118.0)
                                .shrink_by(0.0)
                                .items_center()
                                .justify_end()
                                .gap(5.0)
                                .child(if let Some(due) = due_str {
                                    row()
                                        .items_center()
                                        .gap(5.0)
                                        .child(icon("clock", 12.0, rgb(p.muted)))
                                        .child(caption(due))
                                } else {
                                    el()
                                }),
                        )
                        .child(
                            row()
                                .key(format!("deadline/{key_prefix}/{cid}/{ix}/status"))
                                .min_w(76.0)
                                .shrink_by(0.0)
                                .items_center()
                                .justify_end()
                                .child(status_el.shrink_by(0.0)),
                        ),
                )
        };

        motion::interactive(row_body)
    }

    fn deadline_rows(
        &self,
        list: El,
        prefix: String,
        items: Vec<(u64, Arc<str>, usize)>,
        now: i64,
        mobile: bool,
    ) -> El {
        let key_prefix = prefix.clone();
        self.windowed_rows(
            list,
            format!("deadlines/{prefix}"),
            items,
            72.0,
            move |_, ix, (cid, _, _)| format!("deadline/{key_prefix}/{cid}/{ix}"),
            move |s, ix, (cid, cname, pos)| {
                let index = s.feed_index();
                let Some(d) = index.records.get(cid).and_then(|v| v.get(*pos)) else {
                    return el();
                };
                s.deadline_row(&prefix, ix, *cid, cname, d, now, mobile)
            },
        )
    }

    pub fn deadlines_view(&self, is_mobile: bool, viewport_w: f32) -> El {
        let p = palette();
        let now = now_unix_secs();
        let q = self.query().trim().to_lowercase();

        let mut upcoming: Vec<(u64, Arc<str>, usize)> = Vec::new();
        let mut past: Vec<(u64, Arc<str>, usize)> = Vec::new();
        let mut other: Vec<(u64, Arc<str>, usize)> = Vec::new();

        let index = self.feed_index();
        for (cid, ix) in &index.deadlines {
            let d = &index.records[cid][*ix];
            let course = index.courses.get(cid);
            let info = &index.deadline_info[cid][*ix];
            let is_academic_module = course.is_some_and(|c| c.academic);
            {
                let kind_ok = match self.deadline_filter {
                    DeadlineFilter::Events => d.kind == DeadlineKind::Event,
                    DeadlineFilter::All => true,
                    DeadlineFilter::Assignments => d.kind == DeadlineKind::Assignment,
                    DeadlineFilter::Quizzes => d.kind == DeadlineKind::Quiz,
                };
                if !kind_ok {
                    continue;
                }
                if !q.is_empty()
                    && !info.title.contains(&q)
                    && !course.is_some_and(|c| c.search.contains(&q))
                {
                    continue;
                }
                let cname = course
                    .map(|c| c.title.clone())
                    .unwrap_or_else(|| format!("Course {cid}").into());
                if !is_academic_module || d.due_date.is_none() {
                    other.push((*cid, cname, *ix));
                } else if info.due.is_some_and(|due| due < now) {
                    past.push((*cid, cname, *ix));
                } else {
                    upcoming.push((*cid, cname, *ix));
                }
            }
        }

        // Soonest due first for upcoming; most recently passed first for past; alphabetical for other.
        past.reverse();
        other.sort_by(|a, b| {
            a.1.cmp(&b.1).then_with(|| {
                index.records[&a.0][a.2]
                    .title
                    .cmp(&index.records[&b.0][b.2].title)
            })
        });

        let filter_pill = |key: &str, ic: &str, label: &str, target: DeadlineFilter| {
            let active = self.deadline_filter == target;
            let fg = if active {
                contrast_text(p.accent)
            } else {
                rgb(p.muted)
            };
            let mut pill_row = row()
                .key(key)
                .px(if is_mobile { 12.0 } else { 10.0 })
                .py(5.5)
                .items_center()
                .gap(6.0)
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
                .on_press(move |s: &mut RustZone| s.deadline_filter = target);
            if !is_mobile {
                pill_row = pill_row.child(icon(ic, 12.5, fg));
            }
            motion::interactive(
                pill_row.child(
                    text(label)
                        .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                        .color(fg),
                ),
            )
        };

        let stats_row = row()
            .items_center()
            .gap(14.0)
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Upcoming")
                    .child(icon("calendar", 12.5, rgb(p.accent)))
                    .child(caption(format!("{}", upcoming.len()))),
            )
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Past")
                    .child(icon("clock", 12.5, rgb(p.muted)))
                    .child(caption(format!("{}", past.len()))),
            )
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Undated / other")
                    .child(icon("layers", 12.5, rgb(p.muted)))
                    .child(caption(format!("{}", other.len()))),
            );

        let title_block = if is_mobile {
            stats_row
        } else {
            col()
                .gap(4.0)
                .child(
                    text("Deadlines")
                        .font(font_ui(22.0, 700.0))
                        .color(rgb(p.foreground)),
                )
                .child(stats_row)
        };

        let filters_row = row()
            .items_center()
            .gap(6.0)
            .child(filter_pill("dl/all", "grid", "All", DeadlineFilter::All))
            .child(filter_pill(
                "dl/assign",
                "file_text",
                if is_mobile { "Tasks" } else { "Assignments" },
                DeadlineFilter::Assignments,
            ))
            .child(filter_pill(
                "dl/quiz",
                "clipboard-check",
                "Quizzes",
                DeadlineFilter::Quizzes,
            ))
            .child(filter_pill(
                "dl/events",
                "calendar",
                "Events",
                DeadlineFilter::Events,
            ))
            .child(
                icon_button("dl/export", "download", "Export .ics")
                    .on_press(|s: &mut RustZone| s.export_deadlines_ics()),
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
            let seg_item_w =
                ((viewport_w - 28.0 - if viewport_w < 280.0 { 0.0 } else { 44.0 } - seg_pad * 2.0)
                    / 4.0)
                    .clamp(1.0, 72.0);
            let seg_w = seg_item_w * 4.0 + seg_pad * 2.0;
            let seg_pill_h = seg_h - seg_pad * 2.0;
            let active_ix = match self.deadline_filter {
                DeadlineFilter::All => 0,
                DeadlineFilter::Assignments => 1,
                DeadlineFilter::Quizzes => 2,
                DeadlineFilter::Events => 3,
            };
            let pill_x = seg_pad + active_ix as f32 * seg_item_w;
            let seg_btn = |key: &str, label: &str, target: DeadlineFilter| {
                let active = self.deadline_filter == target;
                el().key(key)
                    .w(seg_item_w)
                    .h(seg_pill_h)
                    .center()
                    .radius(seg_pill_h * 0.5)
                    .continuous_corners()
                    .cursor(Cursor::Pointer)
                    .on_press(move |s: &mut RustZone| s.deadline_filter = target)
                    .child(
                        text(label)
                            .max_w((seg_item_w - 8.0).max(1.0))
                            .truncate()
                            .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                            .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
                    )
            };

            let segmented = el()
                .key("dl/segmented-glass")
                .size(seg_w, seg_h)
                .radius(seg_h * 0.5)
                .continuous_corners()
                .fill(glass_fill)
                .border(1.0, glass_rim)
                .shadow(4.0, 14.0, glass_shadow)
                .clip_rounded(seg_h * 0.5)
                .child(
                    el().key("dl/filter-pill")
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
                        .child(seg_btn("dl/all", "All", DeadlineFilter::All))
                        .child(seg_btn("dl/assign", "Tasks", DeadlineFilter::Assignments))
                        .child(seg_btn("dl/quiz", "Quizzes", DeadlineFilter::Quizzes))
                        .child(seg_btn("dl/events", "Events", DeadlineFilter::Events)),
                );

            let export_glass = motion::interactive(
                el().key("dl/export")
                    .size(36.0, 36.0)
                    .center()
                    .radius(18.0)
                    .continuous_corners()
                    .fill(glass_fill)
                    .border(1.0, glass_rim)
                    .shadow(4.0, 14.0, glass_shadow)
                    .cursor(Cursor::Pointer)
                    .help("Export .ics")
                    .on_press(|s: &mut RustZone| s.export_deadlines_ics())
                    .child(icon("download", 15.0, rgb(p.foreground))),
            );

            row()
                .w_full()
                .flex_wrap()
                .items_center()
                .justify_between()
                .gap(8.0)
                .child(segmented)
                .child(export_glass)
        } else {
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(title_block)
                .child(filters_row)
        };

        let mut sections = col().w_full().gap(if is_mobile { 14.0 } else { 18.0 });

        // 1. Upcoming deadlines
        if upcoming.is_empty() {
            sections = sections.child(
                row()
                    .w_full()
                    .px(16.0)
                    .py(18.0)
                    .items_center()
                    .gap(10.0)
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .child(icon("calendar", 15.0, rgb(p.muted)))
                    .child(caption("No upcoming deadlines.")),
            );
        } else if is_mobile {
            let today = today_local_ymd();
            let mut groups: Vec<DeadlineDayGroup> = Vec::new();
            for (cid, cname, pos) in upcoming {
                let d = &index.records[&cid][pos];
                let (label, is_today) = d
                    .due_date
                    .as_deref()
                    .map(|iso| format_day_group_header(iso, today))
                    .unwrap_or_else(|| ("UPCOMING".to_owned(), false));
                if let Some(last) = groups.last_mut()
                    && last.0 == label
                {
                    last.2.push((cid, cname, pos));
                } else {
                    groups.push((label, is_today, vec![(cid, cname, pos)]));
                }
            }
            for (g_ix, (label, is_today, items)) in groups.into_iter().enumerate() {
                let mut hdr = row().items_center().gap(6.0).pl(4.0);
                if is_today {
                    hdr = hdr.child(el().size(6.0, 6.0).radius(3.0).fill(rgb(p.accent)));
                }
                hdr = hdr.child(text(label).font(font_ui(11.0, 700.0)).color(if is_today {
                    rgb(p.accent)
                } else {
                    rgb(p.muted)
                }));
                let mut card = col()
                    .w_full()
                    .radius(r_lg())
                    .continuous_corners()
                    .fill(rgb(p.panel))
                    .border(1.0, divider_subtle())
                    .clip_rounded(r_lg());
                let g_prefix = format!("up-{g_ix}");
                card = self.deadline_rows(card, g_prefix, items, now, true);
                sections = sections.child(col().w_full().gap(6.0).child(hdr).child(card));
            }
        } else {
            let mut up_col = col().w_full().gap(6.0);
            up_col = self.deadline_rows(up_col, "up".into(), upcoming, now, is_mobile);
            sections = sections.child(up_col);
        }

        // 2. Past deadlines (collapsible)
        if !past.is_empty() {
            let open = self.show_past_deadlines;
            let mut past_sec = col().w_full().gap(6.0).child(motion::interactive(
                row()
                    .key("dl/toggle-past")
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .items_center()
                    .gap(8.0)
                    .radius(r_sm())
                    .hover_fill(tint(p.foreground, 0x0e))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| s.show_past_deadlines = !s.show_past_deadlines)
                    .child(
                        icon("chevron", 13.0, rgb(p.muted))
                            .icon_rotation(if open {
                                std::f32::consts::FRAC_PI_2
                            } else {
                                0.0
                            })
                            .motion(motion::snappy()),
                    )
                    .child(icon("clock", 13.5, rgb(p.muted)))
                    .child(
                        text(format!("Past ({})", past.len()))
                            .font(font_ui(12.5, 600.0))
                            .color(rgb(p.muted)),
                    ),
            ));
            if open {
                let mut past_list = if is_mobile {
                    col()
                        .w_full()
                        .radius(r_lg())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .clip_rounded(r_lg())
                } else {
                    col().w_full().gap(6.0)
                };
                past_list = self.deadline_rows(past_list, "past".into(), past, now, is_mobile);
                past_sec = past_sec.child(past_list);
            }
            sections = sections.child(past_sec);
        }

        // 3. Other / Non-module & No Due Date (collapsible, collapsed by default)
        if !other.is_empty() {
            let open = self.show_other_deadlines;
            let mut other_sec = col().w_full().gap(6.0).child(motion::interactive(
                row()
                    .key("dl/toggle-other")
                    .w_full()
                    .px(10.0)
                    .py(7.0)
                    .items_center()
                    .gap(8.0)
                    .radius(r_sm())
                    .hover_fill(tint(p.foreground, 0x0e))
                    .cursor(Cursor::Pointer)
                    .on_press(|s: &mut RustZone| s.show_other_deadlines = !s.show_other_deadlines)
                    .child(
                        icon("chevron", 13.0, rgb(p.muted))
                            .icon_rotation(if open {
                                std::f32::consts::FRAC_PI_2
                            } else {
                                0.0
                            })
                            .motion(motion::snappy()),
                    )
                    .child(icon("layers", 13.5, rgb(p.muted)))
                    .child(
                        text(format!("Undated & other ({})", other.len()))
                            .font(font_ui(12.5, 600.0))
                            .color(rgb(p.muted)),
                    ),
            ));
            if open {
                let mut other_list = if is_mobile {
                    col()
                        .w_full()
                        .radius(r_lg())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .clip_rounded(r_lg())
                } else {
                    col().w_full().gap(6.0)
                };
                other_list = self.deadline_rows(other_list, "other".into(), other, now, is_mobile);
                other_sec = other_sec.child(other_list);
            }
            sections = sections.child(other_sec);
        }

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
                        .gap(if is_mobile { 12.0 } else { 20.0 })
                        .child(header)
                        .child(sections),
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
                            });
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
        let mut sections = col().w_full().gap(20.0);
        let mut module_count = 0usize;
        let mut graded_count = 0usize;
        let mut avg_sum = 0.0f64;

        let index = self.feed_index();
        let mut grade_years: Vec<u32> = self
            .courses
            .iter()
            .filter(|c| self.grades_cache.get(&c.id).is_some_and(|g| !g.is_empty()))
            .filter_map(|c| c.year())
            .collect();
        grade_years.sort_unstable();
        grade_years.dedup();
        grade_years.reverse();

        for course in &self.courses {
            if is_mobile
                && let Some(y) = self.grades_year
                && course.year() != Some(y)
            {
                continue;
            }
            let Some(grades) = self.grades_cache.get(&course.id) else {
                continue;
            };
            let filtered: Vec<_> = grades
                .iter()
                .enumerate()
                .filter(|(pos, _)| {
                    q.is_empty()
                        || index.grades[&course.id][*pos].name.contains(&q)
                        || index.courses[&course.id].search.contains(&q)
                })
                .collect();
            if filtered.is_empty() {
                continue;
            }
            module_count += 1;

            let mut mod_sum = 0.0f64;
            let mut mod_cnt = 0usize;
            for (_, g) in &filtered {
                if let Some(r) = g.ratio() {
                    mod_sum += r * 100.0;
                    mod_cnt += 1;
                    avg_sum += r * 100.0;
                    graded_count += 1;
                }
            }
            let mod_avg = (mod_cnt > 0).then_some(mod_sum / mod_cnt as f64);

            let mut rows = if is_mobile {
                col().w_full()
            } else {
                col().w_full().gap(6.0)
            };
            let cid = course.id;
            let grade_index = index.clone();
            rows = self.windowed_rows(
                rows,
                format!("grade-group/{cid}"),
                filtered.iter().map(|(i, _)| *i).collect(),
                72.0,
                move |_, ix, _| format!("grade/{cid}/{ix}"),
                move |s, ix, &pos| {
                    let p = palette();
                    let Some(g) = s.grades_cache.get(&cid).and_then(|v| v.get(pos)) else {
                        return el();
                    };
                    let Some(info) = grade_index.grades.get(&cid).and_then(|v| v.get(pos)) else {
                        return el();
                    };
                    let score = g.display_score();
                    let ratio = g.ratio();
                    let color = match ratio {
                        Some(r) if r >= 0.7 => p.green,
                        Some(r) if r >= 0.6 => p.blue,
                        Some(r) if r >= 0.5 => p.yellow,
                        Some(_) => p.red,
                        None => p.muted,
                    };
                    let comment = info.comment.clone();

                    let score_badge = if ratio.is_some() {
                        row()
                            .px(8.0)
                            .py(3.0)
                            .items_center()
                            .gap(5.0)
                            .radius(r_pill())
                            .continuous_corners()
                            .fill(tint(color, 0x22))
                            .border(1.0, tint(color, 0x44))
                            .child(icon("award", 11.5, rgb(color)))
                            .child(
                                text(score.clone())
                                    .font(font_ui(11.5, 600.0))
                                    .color(rgb(color)),
                            )
                    } else {
                        caption(score.clone())
                    };

                    let row_el = if is_mobile {
                        let mut item = col()
                            .key(format!("grade/{cid}/{ix}"))
                            .w_full()
                            .px(14.0)
                            .py(11.0)
                            .gap(6.0)
                            .border_sides([1.0, 0.0, 0.0, 0.0], divider_subtle())
                            .hover_fill(rgb(p.raised))
                            .child(
                                row()
                                    .w_full()
                                    .items_center()
                                    .justify_between()
                                    .gap(12.0)
                                    .child(
                                        row()
                                            .items_center()
                                            .gap(6.0)
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .child(
                                                text(g.grade_object_name.as_str())
                                                    .font(font_ui(13.0, 500.0))
                                                    .color(rgb(p.foreground))
                                                    .w_full()
                                                    .grow(1.0)
                                                    .min_w(0.0)
                                                    .wrap()
                                                    .max_lines(2),
                                            )
                                            .child(if let Some(cmt) = comment {
                                                el().help(cmt).shrink_by(0.0).child(icon(
                                                    "file_text",
                                                    12.5,
                                                    rgb(p.accent),
                                                ))
                                            } else {
                                                el()
                                            }),
                                    )
                                    .child(
                                        text(score)
                                            .font(font_mono(13.0, 700.0))
                                            .color(rgb(color))
                                            .shrink_by(0.0),
                                    ),
                            );
                        if let Some(r) = ratio {
                            item = item.child(
                                el().w_full()
                                    .h(3.0)
                                    .radius(1.5)
                                    .fill(tint(p.foreground, 0x10))
                                    .child(
                                        el().h(3.0)
                                            .w_frac((r as f32).clamp(0.0, 1.0))
                                            .radius(1.5)
                                            .fill(rgb(color)),
                                    ),
                            );
                        }
                        item
                    } else {
                        row()
                            .key(format!("grade/{cid}/{ix}"))
                            .w_full()
                            .px(14.0)
                            .py(10.0)
                            .items_center()
                            .justify_between()
                            .gap(16.0)
                            .radius(r_md())
                            .continuous_corners()
                            .fill(rgb(p.panel))
                            .border(1.0, divider_subtle())
                            .hover_fill(rgb(p.raised))
                            .hover_border(tint(color, 0x55))
                            .child(
                                row()
                                    .items_center()
                                    .gap(10.0)
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .child(
                                        text(g.grade_object_name.as_str())
                                            .font(font_ui(13.0, 500.0))
                                            .color(rgb(p.foreground))
                                            .grow(1.0)
                                            .min_w(0.0)
                                            .truncate(),
                                    )
                                    .child(if let Some(cmt) = comment {
                                        el().help(cmt).child(icon("file_text", 13.0, rgb(p.accent)))
                                    } else {
                                        el()
                                    }),
                            )
                            .child(
                                row()
                                    .items_center()
                                    .gap(14.0)
                                    .child(if let Some(r) = ratio {
                                        el().w(96.0)
                                            .h(4.0)
                                            .radius(2.0)
                                            .fill(tint(p.foreground, 0x14))
                                            .child(
                                                el().h(4.0)
                                                    .w_frac((r as f32).clamp(0.0, 1.0))
                                                    .radius(2.0)
                                                    .fill(rgb(color)),
                                            )
                                    } else {
                                        el().w(96.0)
                                    })
                                    .child(
                                        row()
                                            .w(96.0)
                                            .items_center()
                                            .justify_end()
                                            .child(score_badge),
                                    ),
                            )
                    };

                    info.interactive_row(s, cid, g, row_el)
                },
            );

            let c_open = course.clone();
            if is_mobile {
                let mod_header = motion::interactive(
                    row()
                        .key(format!("grades-mod/{}", course.id))
                        .w_full()
                        .px(14.0)
                        .py(12.0)
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .hover_fill(tint(p.foreground, 0x0a))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            s.open_course_at(c_open.clone(), crate::CourseTab::Grades);
                        })
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(course.title())
                                        .font(font_ui(14.5, 600.0))
                                        .color(rgb(p.foreground))
                                        .truncate(),
                                )
                                .child(
                                    text(course.label())
                                        .font(font_ui(11.0, 400.0))
                                        .color(rgb(p.muted))
                                        .truncate(),
                                ),
                        )
                        .child(if let Some(avg) = mod_avg {
                            let ac = if avg >= 70.0 {
                                p.green
                            } else if avg >= 60.0 {
                                p.blue
                            } else if avg >= 50.0 {
                                p.yellow
                            } else {
                                p.red
                            };
                            el().px(10.0)
                                .py(4.0)
                                .radius(r_pill())
                                .fill(tint(ac, 0x22))
                                .border(1.0, tint(ac, 0x44))
                                .shrink_by(0.0)
                                .child(
                                    text(format!("{avg:.0}%"))
                                        .font(font_mono(12.5, 700.0))
                                        .color(rgb(ac)),
                                )
                        } else {
                            el()
                        }),
                );

                sections = sections.child(
                    col()
                        .w_full()
                        .radius(r_lg())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .clip_rounded(r_lg())
                        .child(mod_header)
                        .child(rows),
                );
            } else {
                let mod_header = motion::interactive(
                    row()
                        .key(format!("grades-mod/{}", course.id))
                        .w_full()
                        .px(10.0)
                        .py(6.0)
                        .items_center()
                        .justify_between()
                        .gap(12.0)
                        .radius(r_sm())
                        .hover_fill(tint(p.foreground, 0x0e))
                        .cursor(Cursor::Pointer)
                        .on_press(move |s: &mut RustZone| {
                            s.open_course_at(c_open.clone(), crate::CourseTab::Grades);
                        })
                        .child(
                            row()
                                .items_center()
                                .gap(8.0)
                                .grow(1.0)
                                .min_w(0.0)
                                .child(icon("book", 14.5, rgb(p.accent)))
                                .child(
                                    row()
                                        .items_center()
                                        .gap(8.0)
                                        .grow(1.0)
                                        .min_w(0.0)
                                        .child(
                                            text(course.title())
                                                .font(font_ui(14.5, 600.0))
                                                .color(rgb(p.foreground))
                                                .truncate(),
                                        )
                                        .child(
                                            text(course.label())
                                                .font(font_ui(12.0, 400.0))
                                                .color(rgb(p.muted))
                                                .truncate(),
                                        ),
                                ),
                        )
                        .child(if let Some(avg) = mod_avg {
                            let ac = if avg >= 70.0 {
                                p.green
                            } else if avg >= 60.0 {
                                p.blue
                            } else if avg >= 50.0 {
                                p.yellow
                            } else {
                                p.red
                            };
                            row()
                                .px(8.0)
                                .py(3.0)
                                .items_center()
                                .gap(5.0)
                                .radius(r_pill())
                                .fill(tint(ac, 0x22))
                                .help("Module average")
                                .child(icon("award", 12.0, rgb(ac)))
                                .child(
                                    text(format!("{avg:.0}%"))
                                        .font(font_ui(12.0, 700.0))
                                        .color(rgb(ac)),
                                )
                        } else {
                            el()
                        }),
                );

                sections = sections.child(col().w_full().gap(8.0).child(mod_header).child(rows));
            }
        }

        if module_count == 0 {
            sections = sections.child(
                col()
                    .w_full()
                    .py(56.0)
                    .center()
                    .gap(8.0)
                    .child(icon("award", 28.0, rgb(p.muted)))
                    .child(caption("No grades loaded yet.")),
            );
        }

        let grades_stats = row()
            .items_center()
            .gap(14.0)
            .child(if graded_count > 0 {
                let overall = avg_sum / graded_count as f64;
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Overall average")
                    .child(icon("award", 12.5, rgb(p.green)))
                    .child(caption(format!("{overall:.0}%")))
            } else {
                el()
            })
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Courses with grades")
                    .child(icon("book", 12.5, rgb(p.muted)))
                    .child(caption(format!("{module_count}"))),
            )
            .child(
                row()
                    .items_center()
                    .gap(5.0)
                    .help("Graded items")
                    .child(icon("check", 12.5, rgb(p.muted)))
                    .child(caption(format!("{graded_count}"))),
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

            let mut hdr_col = col().w_full().gap(12.0);
            if !grade_years.is_empty() {
                let shown_years: Vec<u32> = grade_years.iter().copied().take(3).collect();
                let count = 1 + shown_years.len();
                let seg_pad = 3.5;
                let seg_h = 36.0;
                let seg_item_w =
                    ((viewport_w - 28.0 - seg_pad * 2.0) / count as f32).clamp(1.0, 64.0);
                let seg_w = seg_item_w * count as f32 + seg_pad * 2.0;
                let seg_pill_h = seg_h - seg_pad * 2.0;
                let active_ix = match self.grades_year {
                    None => 0,
                    Some(y) => shown_years
                        .iter()
                        .position(|&sy| sy == y)
                        .map_or(0, |i| i + 1),
                };
                let pill_x = seg_pad + active_ix as f32 * seg_item_w;
                let mut seg_row = row().w_full().h_full().px(seg_pad).items_center().child(
                    el().key("grades/year-all")
                        .w(seg_item_w)
                        .h(seg_pill_h)
                        .center()
                        .radius(seg_pill_h * 0.5)
                        .continuous_corners()
                        .cursor(Cursor::Pointer)
                        .on_press(|s: &mut RustZone| s.grades_year = None)
                        .child(
                            text("All")
                                .max_w((seg_item_w - 6.0).max(1.0))
                                .truncate()
                                .font(font_ui(
                                    12.0,
                                    if self.grades_year.is_none() {
                                        600.0
                                    } else {
                                        500.0
                                    },
                                ))
                                .color(if self.grades_year.is_none() {
                                    rgb(p.accent)
                                } else {
                                    rgb(p.muted)
                                }),
                        ),
                );
                for y in shown_years {
                    let active = self.grades_year == Some(y);
                    seg_row = seg_row.child(
                        el().key(format!("grades/year-{y}"))
                            .w(seg_item_w)
                            .h(seg_pill_h)
                            .center()
                            .radius(seg_pill_h * 0.5)
                            .continuous_corners()
                            .cursor(Cursor::Pointer)
                            .on_press(move |s: &mut RustZone| s.grades_year = Some(y))
                            .child(
                                text(format!("{y}"))
                                    .max_w((seg_item_w - 6.0).max(1.0))
                                    .truncate()
                                    .font(font_ui(12.0, if active { 600.0 } else { 500.0 }))
                                    .color(if active { rgb(p.accent) } else { rgb(p.muted) }),
                            ),
                    );
                }
                let segmented = el()
                    .key("grades/segmented-glass")
                    .size(seg_w, seg_h)
                    .radius(seg_h * 0.5)
                    .continuous_corners()
                    .fill(glass_fill)
                    .border(1.0, glass_rim)
                    .shadow(4.0, 14.0, glass_shadow)
                    .clip_rounded(seg_h * 0.5)
                    .child(
                        el().key("grades/year-pill")
                            .absolute(pill_x, seg_pad)
                            .size(seg_item_w, seg_pill_h)
                            .radius(seg_pill_h * 0.5)
                            .continuous_corners()
                            .fill(tint(p.accent, 0x24))
                            .border(1.0, tint(p.accent, 0x52))
                            .motion(rune::Spring::new(0.32, 0.16)),
                    )
                    .child(seg_row);
                hdr_col = hdr_col.child(segmented);
            }
            if graded_count > 0 {
                let overall = avg_sum / graded_count as f64;
                let overall_color = if overall >= 70.0 {
                    p.green
                } else if overall >= 60.0 {
                    p.blue
                } else if overall >= 50.0 {
                    p.yellow
                } else {
                    p.red
                };
                hdr_col = hdr_col.child(
                    col()
                        .w_full()
                        .padding(16.0)
                        .gap(12.0)
                        .radius(r_lg())
                        .continuous_corners()
                        .fill(rgb(p.panel))
                        .border(1.0, divider_subtle())
                        .child(
                            row()
                                .w_full()
                                .items_end()
                                .justify_between()
                                .gap(12.0)
                                .child(
                                    col()
                                        .gap(2.0)
                                        .child(
                                            text(format!("{overall:.0}%"))
                                                .font(font_ui(32.0, 700.0))
                                                .color(rgb(overall_color)),
                                        )
                                        .child(caption("Overall average")),
                                )
                                .child(
                                    row()
                                        .items_center()
                                        .gap(20.0)
                                        .child(
                                            col()
                                                .items_end()
                                                .gap(1.0)
                                                .child(
                                                    text(format!("{module_count}"))
                                                        .font(font_ui(16.0, 700.0))
                                                        .color(rgb(p.foreground)),
                                                )
                                                .child(caption("Courses")),
                                        )
                                        .child(
                                            col()
                                                .items_end()
                                                .gap(1.0)
                                                .child(
                                                    text(format!("{graded_count}"))
                                                        .font(font_ui(16.0, 700.0))
                                                        .color(rgb(p.foreground)),
                                                )
                                                .child(caption("Graded")),
                                        ),
                                ),
                        )
                        .child(
                            el().w_full()
                                .h(5.0)
                                .radius(2.5)
                                .fill(tint(p.foreground, 0x12))
                                .child(
                                    el().h(5.0)
                                        .w_frac(((overall / 100.0) as f32).clamp(0.0, 1.0))
                                        .radius(2.5)
                                        .fill(rgb(overall_color)),
                                ),
                        ),
                );
            }
            hdr_col
        } else {
            col()
                .gap(4.0)
                .child(
                    text("Grades")
                        .font(font_ui(22.0, 700.0))
                        .color(rgb(p.foreground)),
                )
                .child(grades_stats)
        };

        self.attach_pull_to_refresh(
            col()
                .key("scroll/grades")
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
                        .gap(if is_mobile { 14.0 } else { 20.0 })
                        .child(header)
                        .child(sections),
                ),
        )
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
    fn deadlines_view_keeps_submitted_future_work_in_upcoming_and_merges_module_links() {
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
        app.show_past_deadlines = true;
        app.show_other_deadlines = true;
        app.bump_data_rev();

        let mut rt =
            rune::Runtime::new(app, crate::view, (1240.0, 900.0), rune::Env::new(true, 1.0));
        rt.frame(0.0);

        // Submitted work with a future due date stays in Upcoming (index 0).
        assert!(rt.find("deadline/up/101/0").is_some());
        assert!(rt.find("deadline/up/101/1").is_none());
        // Only the overdue item goes into Past (index 0).
        assert!(rt.find("dl/toggle-past").is_some());
        assert!(rt.find("deadline/past/101/0").is_some());
        assert!(rt.find("deadline/past/101/1").is_none());
        // Undated standalone item + module-linked assignment from demo_scene (501) appear in Undated & other.
        assert!(rt.find("dl/toggle-other").is_some());
        assert!(rt.find("deadline/other/101/0").is_some());
        assert!(rt.find("deadline/other/101/1").is_some());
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

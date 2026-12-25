//! Native Brightspace (D2L) Quiz client: metadata, attempt discovery, HTML question parser,
//! instant auto-save (`quiz_attempt_save_auto.d2l`), and submission.
use crate::api::{BASE, Client, strip_html_plain};
use anyhow::{Context, Result, anyhow, ensure};
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

static HIT_CODE_COUNT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuizAvailability {
    Open,
    NotYetOpen,
    Closed,
    Inactive,
    NoAttemptsLeft,
}

#[derive(Clone, Debug)]
pub struct QuizHistory {
    pub fetched: std::time::Instant,
    pub used: usize,
    pub ongoing: bool,
    pub review: Option<u64>,
    pub grade: Option<String>,
}

/// The percentage in "57/59  96.61%", or the one "57/59" works out to.
pub(crate) fn score_percent(score: &str) -> Option<f32> {
    let score = score.trim();
    let percent = if let Some(percent) = score.strip_suffix('%') {
        percent
            .split_whitespace()
            .next_back()?
            .parse::<f32>()
            .ok()?
    } else {
        let (earned, total) = score.split_once('/')?;
        let total = total.trim().parse::<f32>().ok().filter(|t| *t > 0.)?;
        earned.trim().parse::<f32>().ok()? / total * 100.
    };
    percent.is_finite().then_some(percent)
}

impl QuizHistory {
    pub fn from_records(records: &[QuizAttemptRecord], grade: Option<String>) -> Self {
        let latest = records
            .iter()
            .filter(|r| !r.in_progress)
            .max_by_key(|r| r.attempt_id);
        Self {
            fetched: std::time::Instant::now(),
            used: records.len(),
            ongoing: records.iter().any(|r| r.in_progress),
            review: latest.map(|r| r.attempt_id),
            grade: grade.filter(|g| !g.is_empty()).or_else(|| {
                latest
                    .filter(|r| !r.score.is_empty())
                    .map(|r| r.score.clone())
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub struct QuizListItem {
    pub history: Option<QuizHistory>,
    pub grade_item_id: Option<u64>,
    pub course_id: u64,
    pub quiz_id: u64,
    pub name: String,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub due_date: Option<String>,
    pub time_limit_minutes: Option<u32>,
    pub attempts_allowed: Option<u32>,
    pub unlimited_attempts: bool,
    pub requires_password: bool,
    pub availability: QuizAvailability,
}

#[derive(Clone, Debug)]
pub struct QuizAttemptRecord {
    pub attempt_id: u64,
    pub label: String,
    pub score: String,
    pub in_progress: bool,
}

#[derive(Clone, Debug)]
pub struct QuizResultOption {
    pub label_doc: Option<std::sync::Arc<crate::reader::Document>>,
    pub label: String,
    pub selected: bool,
    pub is_multi: bool,
    pub correct_mark: Option<bool>,
    pub is_expected: bool,
}

#[derive(Clone, Debug)]
pub struct QuizResultMatch {
    pub choice_num: String,
    pub choice_label: String,
    pub prompt: String,
    pub correct: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct QuizResultBlank {
    pub user_answer: String,
    pub expected: Option<String>,
    pub correct: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct QuizResultOrderItem {
    pub label: String,
    pub user_rank: String,
    pub expected_rank: Option<String>,
    pub correct: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct QuizResultQuestion {
    pub number: usize,
    pub score: String,
    pub prompt: String,
    pub prompt_doc: Option<std::sync::Arc<crate::reader::Document>>,
    pub options: Vec<QuizResultOption>,
    pub matches: Vec<QuizResultMatch>,
    pub blanks: Vec<QuizResultBlank>,
    pub order_items: Vec<QuizResultOrderItem>,
    pub answers: Vec<String>,
    pub feedback: Option<String>,
    pub correct: Option<bool>,
}

#[derive(Clone, Debug)]
pub struct QuizAttemptResult {
    pub course_id: u64,
    pub quiz_id: u64,
    pub attempt_id: u64,
    pub attempt_label: String,
    pub written: String,
    pub attempt_score: String,
    pub overall_grade: String,
    pub questions: Vec<QuizResultQuestion>,
}

// Keep the already downloaded form in memory only until Start is pressed.
#[derive(Clone)]
pub(crate) struct StartForm {
    fetched: std::time::Instant,
    html: String,
}

impl std::fmt::Debug for StartForm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("StartForm")
    }
}

impl StartForm {
    fn fresh(self) -> Option<String> {
        (self.fetched.elapsed() < std::time::Duration::from_secs(60)).then_some(self.html)
    }
}

#[derive(Clone, Debug)]
pub struct QuizSummary {
    pub(crate) start_form: Option<StartForm>,
    pub course_id: u64,
    pub quiz_id: u64,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub start_date: Option<String>,
    pub end_date: Option<String>,
    pub due_date: Option<String>,
    pub time_limit_minutes: Option<u32>,
    pub attempts_allowed: Option<u32>,
    pub unlimited_attempts: bool,
    pub in_progress_attempt_id: Option<u64>,
    pub completed_attempts: usize,
    pub attempts: Vec<QuizAttemptRecord>,
    pub overall_grade: Option<String>,
    pub requires_password: bool,
    pub availability: QuizAvailability,
    pub can_take: bool,
    pub retake_incorrect_only: bool,
    pub retake_questions_count: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestionKind {
    SingleChoice,
    MultiChoice,
    TextInput,
    Ordering,
}

#[derive(Clone, Debug)]
pub enum PromptSegment {
    Html {
        text: String,
        doc: Option<std::sync::Arc<crate::reader::Document>>,
    },
    Blank {
        index: usize,
        suffix: String,
    },
}

#[derive(Clone, Debug)]
pub struct QuizOption {
    pub label_doc: Option<std::sync::Arc<crate::reader::Document>>,
    pub input_name: String,
    pub value: String,
    pub label: String,
}

#[derive(Clone, Debug)]
pub struct AnswerField {
    pub name: String,
    pub label: String,
    pub label_doc: Option<std::sync::Arc<crate::reader::Document>>,
    pub value: String,
    pub choices: Vec<(String, String)>,
    pub multiline: bool,
}

#[derive(Clone, Debug)]
pub struct QuizQuestion {
    pub number: usize,
    pub object_id: String,
    pub tid: String,
    pub tvid: String,
    pub points: String,
    pub prompt: String,
    pub prompt_doc: Option<std::sync::Arc<crate::reader::Document>>,
    pub segments: Vec<PromptSegment>,
    pub kind: QuestionKind,
    pub options: Vec<QuizOption>,
    pub inputs: Vec<AnswerField>,
    pub selected_values: Vec<String>,
    pub saved: bool,
    pub flagged: bool,
    pub is_retake: bool,
    pub eliminated: HashSet<String>,
}

impl QuizQuestion {
    pub fn is_answered(&self) -> bool {
        match self.kind {
            QuestionKind::SingleChoice | QuestionKind::MultiChoice => {
                !self.selected_values.is_empty()
            }
            QuestionKind::TextInput => {
                !self.inputs.is_empty() && self.inputs.iter().all(|f| !f.value.trim().is_empty())
            }
            QuestionKind::Ordering => self.is_ordering_committed(),
        }
    }

    pub fn is_ordering_committed(&self) -> bool {
        if self.kind != QuestionKind::Ordering || self.inputs.is_empty() {
            return false;
        }
        let n = self.inputs.len();
        let mut seen = vec![false; n];
        for f in &self.inputs {
            let Some(rank) = field_order_rank(f, n) else {
                return false;
            };
            if seen[rank - 1] {
                return false;
            }
            seen[rank - 1] = true;
        }
        seen.into_iter().all(|ok| ok)
    }

    pub fn rank(&self, item: usize) -> Option<usize> {
        field_order_rank(self.inputs.get(item)?, self.inputs.len())
    }

    // Place saved ranks in their exact slots, with unranked items filling the gaps.
    pub fn display_order(&self) -> Vec<usize> {
        let mut slots = vec![None; self.inputs.len()];
        let mut remaining = Vec::new();
        for item in 0..self.inputs.len() {
            if let Some(rank) = self.rank(item)
                && slots[rank - 1].is_none()
            {
                slots[rank - 1] = Some(item);
            } else {
                remaining.push(item);
            }
        }
        let mut remaining = remaining.into_iter();
        slots
            .into_iter()
            .map(|slot| slot.or_else(|| remaining.next()).unwrap())
            .collect()
    }

    pub fn assign_rank(&mut self, item: usize, rank: usize) -> bool {
        let n = self.inputs.len();
        if self.kind != QuestionKind::Ordering || item >= n || !(1..=n).contains(&rank) {
            return false;
        }
        let mut order = self.display_order();
        let from = order.iter().position(|&i| i == item).unwrap();
        if from == rank - 1 && self.is_ordering_committed() {
            return false;
        }
        order.remove(from);
        order.insert(rank - 1, item);
        // Encode every position with that field's own Brightspace option value.
        let values: Option<Vec<_>> = order
            .iter()
            .enumerate()
            .map(|(pos, &i)| field_value_for_rank(&self.inputs[i], pos + 1))
            .collect();
        let Some(values) = values else { return false };
        for (i, value) in order.into_iter().zip(values) {
            self.inputs[i].value = value;
        }
        self.saved = false;
        true
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuizNavSlot {
    pub number: usize,
    pub question_ix: Option<usize>,
}

#[derive(Clone, Debug)]
pub struct QuizPageData {
    pub course_id: u64,
    pub quiz_id: u64,
    pub attempt_id: u64,
    pub page: usize,
    pub total_pages: usize,
    pub questions: Vec<QuizQuestion>,
    pub nav_slots: Vec<QuizNavSlot>,
    pub retake_incorrect_only: bool,
    pub time_limit_minutes: Option<u32>,
    pub remaining_seconds: Option<i64>,
    pub hidden_fields: Vec<(String, String)>,
    pub xsrf_token: String,
    pub hit_code_seed: String,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizListResponse {
    #[serde(default)]
    objects: Vec<QuizApiDetail>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizApiDetail {
    #[serde(default)]
    grade_item_id: Option<u64>,
    #[serde(default)]
    quiz_id: u64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    start_date: Option<String>,
    #[serde(default)]
    end_date: Option<String>,
    #[serde(default)]
    due_date: Option<String>,
    #[serde(default = "default_true")]
    is_active: bool,
    #[serde(default)]
    description: Option<QuizRichWrapper>,
    #[serde(default)]
    instructions: Option<QuizRichWrapper>,
    #[serde(default)]
    submission_time_limit: Option<QuizTimeLimit>,
    #[serde(default)]
    attempts_allowed: Option<QuizAttemptsAllowed>,
    #[serde(default)]
    password: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizRichWrapper {
    #[serde(default)]
    text: Option<crate::api::RichTextField>,
    #[serde(default)]
    is_displayed: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizTimeLimit {
    #[serde(default)]
    is_enforced: bool,
    #[serde(default)]
    show_clock: bool,
    #[serde(default)]
    time_limit_value: u32,
}

impl QuizTimeLimit {
    fn effective_minutes(&self) -> Option<u32> {
        ((self.is_enforced || self.show_clock) && self.time_limit_value > 0)
            .then_some(self.time_limit_value)
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct QuizAttemptsAllowed {
    #[serde(default)]
    is_unlimited: bool,
    #[serde(default)]
    number_of_attempts_allowed: Option<u32>,
}

fn cached_detail(text: &str, quiz_id: u64) -> Option<QuizApiDetail> {
    serde_json::from_str::<QuizListResponse>(text)
        .ok()?
        .objects
        .into_iter()
        .find(|quiz| quiz.quiz_id == quiz_id)
}

impl Client {
    pub fn quiz_history(&self, course: u64, quiz: u64) -> Result<Option<QuizHistory>> {
        let path = format!("/d2l/lms/quizzing/user/quiz_submissions.d2l?qi={quiz}&ou={course}");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let html = self
            .quiz_response(&path, deadline)?
            .body_mut()
            .read_to_string()?;
        let (records, grade) = parse_submissions_html(&html);
        Ok((!records.is_empty() || grade.is_some())
            .then(|| QuizHistory::from_records(&records, grade)))
    }

    pub fn course_quizzes(&self, course_id: u64) -> Result<Vec<QuizListItem>> {
        let resp: QuizListResponse = self
            .quiz_list(course_id)
            .with_context(|| format!("Could not load quizzes for course {course_id}"))?;
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let mut items = Vec::with_capacity(resp.objects.len());
        for d in resp.objects {
            let start_unix = d.start_date.as_deref().and_then(crate::api::parse_iso_unix);
            let end_unix = d.end_date.as_deref().and_then(crate::api::parse_iso_unix);
            let availability = if !d.is_active {
                QuizAvailability::Inactive
            } else if start_unix.is_some_and(|s| now_unix > 0 && now_unix < s) {
                QuizAvailability::NotYetOpen
            } else if end_unix.is_some_and(|e| now_unix > 0 && now_unix > e) {
                QuizAvailability::Closed
            } else {
                QuizAvailability::Open
            };
            let time_limit_minutes = d
                .submission_time_limit
                .as_ref()
                .and_then(QuizTimeLimit::effective_minutes);
            let (unlimited_attempts, attempts_allowed) = d
                .attempts_allowed
                .map(|a| (a.is_unlimited, a.number_of_attempts_allowed))
                .unwrap_or((false, Some(1)));
            items.push(QuizListItem {
                history: None,
                grade_item_id: d.grade_item_id,
                course_id,
                quiz_id: d.quiz_id,
                name: d.name.trim().to_owned(),
                start_date: d.start_date,
                end_date: d.end_date,
                due_date: d.due_date,
                time_limit_minutes,
                attempts_allowed,
                unlimited_attempts,
                requires_password: d.password.as_deref().is_some_and(|p| !p.is_empty()),
                availability,
            });
        }
        Ok(items)
    }

    /// Loads detailed results for a submitted quiz attempt (`quiz_submissions_attempt.d2l`).
    pub fn quiz_attempt_result(
        &self,
        course_id: u64,
        quiz_id: u64,
        attempt_id: u64,
        mut progress: impl FnMut(&str, usize, usize),
    ) -> Result<QuizAttemptResult> {
        progress("Loading quiz results…", 0, 2);
        let html = self.get_text(&format!(
            "/d2l/lms/quizzing/user/quiz_submissions_attempt.d2l?isprv=&qi={quiz_id}&ai={attempt_id}&isInPopup=0&cfql=0&fromQB=0&fromSubmissionsList=1&ou={course_id}"
        ))?;
        progress("Preparing feedback and answers…", 1, 2);
        Ok(parse_attempt_result_html(
            &html, course_id, quiz_id, attempt_id,
        ))
    }

    /// Fetches quiz metadata from the LE API plus attempt state from `quiz_submissions.d2l`
    /// and `quiz_summary.d2l`.
    pub fn quiz_summary(
        &self,
        course_id: u64,
        quiz_id: u64,
        mut progress: impl FnMut(&str, usize, usize),
    ) -> Result<QuizSummary> {
        progress("Loading quiz details…", 0, 3);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        let page = |name: &str| -> Result<String> {
            let path =
                format!("/d2l/lms/quizzing/user/quiz_{name}.d2l?qi={quiz_id}&ou={course_id}");
            Ok(self
                .quiz_response(&path, deadline)?
                .body_mut()
                .read_to_string()?)
        };
        let (detail, summary_html, submissions_html) = std::thread::scope(|scope| {
            let summary = scope.spawn(|| page("summary"));
            let submissions = scope.spawn(|| page("submissions"));
            // Deadline refresh already fetched the course's quiz details.
            let detail = self
                .cached_quiz_list(course_id)
                .and_then(|text| cached_detail(&text, quiz_id))
                .map_or_else(
                    || {
                        let path = format!("/d2l/api/le/{}/{course_id}/quizzes/{quiz_id}", self.le);
                        Self::read_json_response(self.quiz_response(&path, deadline)?)
                    },
                    Ok,
                );
            progress("Checking quiz availability…", 1, 3);
            let summary = summary
                .join()
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Quiz worker failed")));
            progress("Loading previous attempts and grades…", 2, 3);
            (
                detail,
                summary,
                submissions
                    .join()
                    .unwrap_or_else(|_| Err(anyhow::anyhow!("Quiz worker failed"))),
            )
        });
        let detail = detail.with_context(|| format!("Could not load quiz {quiz_id}"))?;
        let summary_html = summary_html.context("Could not check quiz availability")?;
        let submissions_html = submissions_html.unwrap_or_default();

        let in_progress =
            summary_html.contains("in progress") || summary_html.contains("Continue Quiz");
        let (mut attempts, overall_grade) = parse_submissions_html(&submissions_html);
        let attempt_ids = extract_attempt_ids(&submissions_html);
        let in_progress_attempt_id = if in_progress {
            attempt_ids.last().copied()
        } else {
            None
        };
        if let Some(ip_id) = in_progress_attempt_id
            && let Some(rec) = attempts.iter_mut().find(|a| a.attempt_id == ip_id)
        {
            rec.in_progress = true;
        }
        let completed_attempts = if in_progress {
            attempt_ids.len().saturating_sub(1)
        } else {
            attempt_ids.len()
        };

        let description = detail
            .description
            .filter(|d| d.is_displayed)
            .and_then(|d| d.text)
            .map(|r| {
                if !r.text.trim().is_empty() {
                    r.text.trim().to_owned()
                } else {
                    strip_html_plain(&r.html)
                }
            })
            .unwrap_or_default();

        let instructions = detail
            .instructions
            .filter(|d| d.is_displayed)
            .and_then(|d| d.text)
            .map(|r| {
                if !r.text.trim().is_empty() {
                    r.text.trim().to_owned()
                } else {
                    strip_html_plain(&r.html)
                }
            })
            .unwrap_or_default();

        let time_limit_minutes = parse_summary_time_limit_minutes(&summary_html).or_else(|| {
            detail
                .submission_time_limit
                .as_ref()
                .and_then(QuizTimeLimit::effective_minutes)
        });

        let (unlimited_attempts, attempts_allowed) = detail
            .attempts_allowed
            .map(|a| (a.is_unlimited, a.number_of_attempts_allowed))
            .unwrap_or((false, Some(1)));

        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let start_unix = detail
            .start_date
            .as_deref()
            .and_then(crate::api::parse_iso_unix);
        let end_unix = detail
            .end_date
            .as_deref()
            .and_then(crate::api::parse_iso_unix);
        let server_blocks_start = summary_html.contains("var canTakeQuiz = false")
            || summary_html.contains("canTakeQuiz = false");

        let availability = if in_progress {
            QuizAvailability::Open
        } else if !detail.is_active {
            QuizAvailability::Inactive
        } else if start_unix.is_some_and(|s| now_unix > 0 && now_unix < s) {
            QuizAvailability::NotYetOpen
        } else if end_unix.is_some_and(|e| now_unix > 0 && now_unix > e) {
            QuizAvailability::Closed
        } else if !unlimited_attempts
            && attempts_allowed.is_some_and(|max| completed_attempts >= max as usize)
        {
            QuizAvailability::NoAttemptsLeft
        } else if server_blocks_start {
            QuizAvailability::Closed
        } else {
            QuizAvailability::Open
        };
        let can_take = availability == QuizAvailability::Open;

        let (retake_incorrect_only, retake_questions_count) =
            parse_summary_retake_info(&summary_html);

        Ok(QuizSummary {
            start_form: (can_take && !in_progress).then_some(StartForm {
                fetched: std::time::Instant::now(),
                html: summary_html,
            }),
            course_id,
            quiz_id,
            name: detail.name.trim().to_owned(),
            description,
            instructions,
            start_date: detail.start_date,
            end_date: detail.end_date,
            due_date: detail.due_date,
            time_limit_minutes,
            attempts_allowed,
            unlimited_attempts,
            in_progress_attempt_id,
            completed_attempts,
            attempts,
            overall_grade,
            requires_password: detail.password.as_deref().is_some_and(|p| !p.is_empty()),
            availability,
            can_take,
            retake_incorrect_only,
            retake_questions_count,
        })
    }

    /// Loads (or starts) an active quiz attempt page and parses its questions.
    pub(crate) fn quiz_load_page(
        &self,
        course_id: u64,
        quiz_id: u64,
        attempt_id: Option<u64>,
        start_form: Option<StartForm>,
        page: usize,
        mut progress: impl FnMut(&str, usize, usize),
    ) -> Result<QuizPageData> {
        progress("Opening quiz attempt…", 0, 6);
        let ai = match attempt_id {
            Some(id) => id,
            None => {
                // Skip the redundant quiz_start_process_auto.d2l probe when we already have
                // a fresh start_form (which quiz_summary only populates when no attempt is in progress).
                let proc_url = format!(
                    "/d2l/lms/quizzing/user/attempt/quiz_start_process_auto.d2l?ou={course_id}&isprv=&qi={quiz_id}&dnb=0&cfql=0&fromQB=0&inProgress=0&cft=&d2l_body_type=3"
                );
                let fresh_form = start_form.and_then(StartForm::fresh);
                let mut found = if fresh_form.is_some() {
                    None
                } else {
                    // 1. Try quiz_start_process_auto.d2l directly first (works if already in progress).
                    let proc_html = self.get_text(&proc_url).unwrap_or_default();
                    extract_goto_attempt_id(&proc_html)
                        .or_else(|| extract_attempt_ids(&proc_html).last().copied())
                };

                // 2. If no attempt exists yet, POST the quiz_summary.d2l Start Quiz form
                //    (multipart/form-data + Brightspace hitCode + xsrf) to create the attempt.
                if found.is_none() {
                    let summary_path = format!(
                        "/d2l/lms/quizzing/user/quiz_summary.d2l?qi={quiz_id}&ou={course_id}"
                    );
                    progress("Opening quiz start form…", 1, 6);
                    let summary = fresh_form.map_or_else(|| self.get_text(&summary_path), Ok);
                    if let Ok(summary_html) = summary {
                        let mut fields: HashMap<String, Vec<String>> = HashMap::new();
                        let hidden = extract_hidden_inputs(&summary_html);
                        let xsrf = extract_xsrf_from(&summary_html, &hidden).unwrap_or_default();
                        for (k, v) in hidden {
                            fields.entry(k).or_default().push(v);
                        }
                        let seed = extract_hit_code_seed(&summary_html);
                        let in_progress_flag = if summary_html.contains("Continue Quiz") {
                            "true"
                        } else {
                            "false"
                        };
                        fields.insert("d2l_action".into(), vec!["Custom".into()]);
                        fields.insert("d2l_actionparam".into(), vec!["1".into()]);
                        fields.insert("d2l_hitCode".into(), vec![next_hit_code(&seed)]);
                        fields.insert("cfql".into(), vec!["0".into()]);
                        fields.insert("inProgress".into(), vec![in_progress_flag.into()]);
                        if !xsrf.is_empty() {
                            fields.insert("d2l_referrer".into(), vec![xsrf]);
                        }
                        let (ct, body) = encode_multipart(&fields);
                        if let Ok(mut resp) = self
                            .agent
                            .post(&format!("{BASE}{summary_path}"))
                            .header("Cookie", &self.cookie)
                            .header("Origin", crate::instance::origin())
                            .header("Referer", &format!("{BASE}{summary_path}"))
                            .header("Content-Type", &ct)
                            .send(&body[..])
                        {
                            if let Some(loc) = resp
                                .headers()
                                .get("location")
                                .and_then(|h| h.to_str().ok())
                                .map(ToOwned::to_owned)
                            {
                                found = extract_attempt_ids(&loc).last().copied();
                                if found.is_none() && !loc.contains("/d2l/error/") {
                                    // Follow quiz_start_frame_auto.d2l -> quiz_start_iframe_2_auto.d2l
                                    if let Ok(frame_html) = self.get_text(&loc) {
                                        found = extract_goto_attempt_id(&frame_html);
                                        if found.is_none()
                                            && let Some(iframe_src) = extract_iframe_src(
                                                &frame_html,
                                                "quiz_start_iframe_2_auto.d2l",
                                            )
                                        {
                                            found = self
                                                .get_text(&iframe_src)
                                                .ok()
                                                .and_then(|html| extract_goto_attempt_id(&html));
                                        }
                                    }
                                }
                            } else if let Ok(txt) = resp.body_mut().read_to_string() {
                                found = extract_goto_attempt_id(&txt)
                                    .or_else(|| extract_attempt_ids(&txt).last().copied());
                            }
                        }
                    }
                    // After starting, fetch quiz_start_process_auto.d2l (creates attempt & returns GoToAttemptQuizAuto)
                    if found.is_none() {
                        progress("Opening quiz attempt…", 2, 6);
                        let proc2 = self.get_text(&proc_url).unwrap_or_default();
                        found = extract_goto_attempt_id(&proc2)
                            .or_else(|| extract_attempt_ids(&proc2).last().copied());
                    }
                    if found.is_none() {
                        found = self
                            .get_text(&format!(
                                "/d2l/lms/quizzing/user/quiz_submissions.d2l?qi={quiz_id}&ou={course_id}"
                            ))
                            .ok()
                            .and_then(|subs| extract_attempt_ids(&subs).last().copied());
                    }
                }

                found.ok_or_else(|| {
                    anyhow!(
                        "Could not start quiz attempt automatically. Use 'Open in Browser' to start the attempt, then return here."
                    )
                })?
            }
        };

        progress("Loading questions…", 3, 6);
        let page = page.max(1);
        let page_url = format!(
            "/d2l/lms/quizzing/user/attempt/quiz_attempt_page_auto.d2l?ou={course_id}&isprv=&impcf=&qi={quiz_id}&ai={ai}&dnb=0&cfql=0&fromQB=0&showIncorrectOnly=1&cft=&pg={page}&d2l_body_type=3"
        );
        let info_url = format!(
            "/d2l/lms/quizzing/user/attempt/quiz_attempt_info_auto.d2l?ou={course_id}&isprv=&pg={page}&qi={quiz_id}&ai={ai}&dnb=0&cfql=0&cft=&d2l_body_type=3"
        );
        let iframe_url = format!(
            "/d2l/lms/quizzing/user/attempt/quiz_attempt_iframe_auto.d2l?ou={course_id}&qi={quiz_id}&ai={ai}&isprv=&dnb=0&drc=&pg={page}&cfql=0&fromQB=0&d2l_body_type=1"
        );
        let (parsed, info_html, iframe_html) = std::thread::scope(|scope| {
            let info = scope.spawn(|| self.get_text(&info_url).ok());
            let iframe = scope.spawn(|| self.get_text(&iframe_url).ok());
            let page_res = self.get_text(&page_url);
            progress("Preparing question navigation…", 4, 6);
            let parsed =
                page_res.map(|html| parse_quiz_page_html(&html, course_id, quiz_id, ai, page));
            (
                parsed,
                info.join().unwrap_or(None),
                iframe.join().unwrap_or(None),
            )
        });
        progress("Preparing question navigation…", 5, 6);
        let mut parsed = parsed?;
        // Check infoFrame for total pages, full question navigator slots (including locked questions), and timer
        if let Some(info_html) = &info_html {
            let max_pg = extract_max_page(info_html);
            if max_pg > parsed.total_pages {
                parsed.total_pages = max_pg;
            }
            let slots = parse_info_page_slots(info_html, page, &parsed.questions);
            if !slots.is_empty() {
                if slots.iter().any(|s| s.question_ix.is_none()) {
                    parsed.retake_incorrect_only = true;
                }
                parsed.nav_slots = slots;
            }
            let (rem, lim) = parse_attempt_timer(info_html);
            if parsed.remaining_seconds.is_none() {
                parsed.remaining_seconds = rem;
            }
            if parsed.time_limit_minutes.is_none() {
                parsed.time_limit_minutes = lim;
            }
        }
        if let Some(iframe_html) = &iframe_html
            && (parsed.remaining_seconds.is_none() || parsed.time_limit_minutes.is_none())
        {
            let (rem, lim) = parse_attempt_timer(iframe_html);
            if parsed.remaining_seconds.is_none() {
                parsed.remaining_seconds = rem;
            }
            if parsed.time_limit_minutes.is_none() {
                parsed.time_limit_minutes = lim;
            }
        }
        if parsed.questions.is_empty() && parsed.nav_slots.is_empty() {
            return Err(anyhow!(
                "No interactive questions found on page {page}. This quiz may require browser-only components."
            ));
        }
        Ok(parsed)
    }

    /// Saves answers on the current quiz page via Brightspace's native JSON auto-save endpoint.
    /// Pass `question_ix = Some(i)` for single-question auto-save (`actionParam = "3,pg,tid,tvid,num"`),
    /// or `None` for save-all (`"1,pg,pg,"`) / submit (`"5,pg"`).
    pub fn quiz_save_page(
        &self,
        data: &QuizPageData,
        question_ix: Option<usize>,
        submit_action: bool,
    ) -> Result<()> {
        let mut fields: HashMap<String, Vec<String>> = HashMap::new();
        for (k, v) in &data.hidden_fields {
            fields.entry(k.clone()).or_default().push(v.clone());
        }
        let action_param = if submit_action {
            format!("5,{}", data.page)
        } else if let Some(q) = question_ix.and_then(|i| data.questions.get(i))
            && !q.tid.is_empty()
            && !q.tvid.is_empty()
        {
            format!("3,{},{},{},{}", data.page, q.tid, q.tvid, q.number)
        } else {
            format!("1,{},{},", data.page, data.page)
        };

        fields.insert("d2l_action".into(), vec!["Update".into()]);
        fields.insert("d2l_actionparam".into(), vec![action_param]);
        fields.insert(
            "d2l_hitCode".into(),
            vec![next_hit_code(&data.hit_code_seed)],
        );
        fields.insert("d2l_fetch".into(), vec!["1".into()]);
        if !data.xsrf_token.is_empty() {
            fields.insert("d2l_referrer".into(), vec![data.xsrf_token.clone()]);
        }

        // Add current answers
        for q in &data.questions {
            match q.kind {
                QuestionKind::SingleChoice => {
                    if let Some(opt) = q.options.first()
                        && let Some(val) = q.selected_values.first()
                    {
                        fields.insert(opt.input_name.clone(), vec![val.clone()]);
                    }
                }
                QuestionKind::MultiChoice => {
                    for opt in &q.options {
                        if q.selected_values.contains(&opt.value) {
                            fields
                                .entry(opt.input_name.clone())
                                .or_default()
                                .push(opt.value.clone());
                        }
                    }
                }
                QuestionKind::TextInput | QuestionKind::Ordering => {
                    for input in &q.inputs {
                        fields
                            .entry(input.name.clone())
                            .or_default()
                            .push(input.value.clone());
                    }
                }
            }
        }

        let (ct, body) = encode_multipart(&fields);
        let url = format!(
            "{BASE}/d2l/lms/quizzing/user/attempt/quiz_attempt_save_auto.d2l?d2l_body_type=1&ou={}&fromQB=0",
            data.course_id
        );
        let mut resp = self
            .agent
            .post(&url)
            .header("Cookie", &self.cookie)
            .header("Origin", crate::instance::origin())
            .header("Content-Type", &ct)
            .header(
                "Referer",
                &format!(
                    "{BASE}/d2l/lms/quizzing/user/attempt/quiz_attempt_page_auto.d2l?ou={}&qi={}&ai={}&pg={}",
                    data.course_id, data.quiz_id, data.attempt_id, data.page
                ),
            )
            .send(&body[..])
            .context("Failed to save quiz responses")?;

        let status = resp.status().as_u16();
        let loc = resp
            .headers()
            .get("location")
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .to_owned();
        ensure!(
            (200..=299).contains(&status),
            "Quiz save failed (HTTP {status}{})",
            if loc.is_empty() {
                String::new()
            } else {
                format!(" -> {loc}")
            }
        );
        if let Ok(text) = resp.body_mut().read_to_string()
            && text.trim_start().starts_with('{')
            && text.contains("\"success\":false")
        {
            return Err(anyhow!("LearningZone rejected the save response"));
        }
        Ok(())
    }

    /// Saves answers and submits the quiz attempt via Brightspace's `ProcessQuizSubmission` RPC.
    /// `on_saved` runs once the answers are in, just before the attempt itself is submitted.
    pub fn quiz_submit(&self, data: &QuizPageData, on_saved: impl FnOnce()) -> Result<()> {
        self.quiz_save_page(data, None, true)?;
        on_saved();

        // Brightspace's quiz_confirm_submit_auto.d2l submits via:
        // window.parent.D2L.Rpc.Create('ProcessQuizSubmission', cb)
        //   .Call(quizId, attemptId, isPreview, canBeGraded, isRldbUse, shouldAutoSubmit, cameFromTab)
        // where window.parent is quiz_attempt_iframe_auto.d2l (rewritten to .d2lfile by D2L.Rpc.Manager).
        let referer = format!(
            "{BASE}/d2l/lms/quizzing/user/attempt/quiz_attempt_iframe_auto.d2l?ou={}&qi={}&ai={}&isprv=&dnb=0&drc=&pg={}&cfql=0&fromQB=0&d2l_body_type=1",
            data.course_id, data.quiz_id, data.attempt_id, data.page
        );
        let rpc_url = format!(
            "{BASE}/d2l/lms/quizzing/user/attempt/quiz_attempt_iframe_auto.d2lfile?ou={}&qi={}&ai={}&isprv=&dnb=0&drc=&pg={}&cfql=0&fromQB=0&d2l_body_type=1&d2l_rh=rpc&d2l_rt=call",
            data.course_id, data.quiz_id, data.attempt_id, data.page
        );
        let params_json = format!(
            r#"{{"param1":"{}","param2":"{}","param3":false,"param4":true,"param5":false,"param6":false,"param7":""}}"#,
            data.quiz_id, data.attempt_id
        );
        let hit_code = next_hit_code(&data.hit_code_seed);
        let form_body = format!(
            "d2l_rf=ProcessQuizSubmission&params={}&d2l_referrer={}&d2l_hitcode={}&d2l_action=rpc",
            url_encode(&params_json),
            url_encode(&data.xsrf_token),
            url_encode(&hit_code),
        );

        let mut resp = self
            .agent
            .post(&rpc_url)
            .header("Cookie", &self.cookie)
            .header("Origin", crate::instance::origin())
            .header("Referer", &referer)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(form_body.as_bytes())
            .context("Failed to submit quiz")?;

        let status = resp.status().as_u16();
        let loc = resp
            .headers()
            .get("location")
            .and_then(|h| h.to_str().ok())
            .unwrap_or("")
            .to_owned();
        ensure!(
            (200..=299).contains(&status),
            "Quiz submission rejected (HTTP {status}{})",
            if loc.is_empty() {
                String::new()
            } else {
                format!(" -> {loc}")
            }
        );
        if let Ok(text) = resp.body_mut().read_to_string()
            && text.contains("\"ResponseType\":1")
        {
            return Err(anyhow!(
                "LearningZone returned an RPC error during submission"
            ));
        }
        Ok(())
    }
}

/// Generates Brightspace's `d2l_hitCode` matching `UI.GenerateHitCode()` in `D2L.LP.Web.Core.js`:
/// `hitCodeSeed + (now.getTime() + 100000000) % 100000000 + (count % 10)` (string concatenation).
fn next_hit_code(seed: &str) -> String {
    let count = (HIT_CODE_COUNT.fetch_add(1, Ordering::Relaxed) + 1) % 10;
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let mod_part = (now_ms + 100_000_000) % 100_000_000;
    format!("{seed}{mod_part}{count}")
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

fn extract_iframe_src(html: &str, needle: &str) -> Option<String> {
    let pos = html.find(needle)?;
    let start = html[..pos].rfind('"')? + 1;
    let end = html[pos..].find('"')? + pos;
    Some(html_unescape(&html[start..end]))
}

fn encode_multipart(fields: &HashMap<String, Vec<String>>) -> (String, Vec<u8>) {
    let boundary = format!("----RustZoneQuiz{}", next_hit_code(""));
    let mut body = Vec::new();
    for (k, vals) in fields {
        for v in vals {
            body.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
            body.extend_from_slice(
                format!("Content-Disposition: form-data; name=\"{k}\"\r\n\r\n").as_bytes(),
            );
            body.extend_from_slice(v.as_bytes());
            body.extend_from_slice(b"\r\n");
        }
    }
    body.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

fn extract_goto_attempt_id(html: &str) -> Option<u64> {
    let needle = "GoToAttemptQuizAuto(";
    let mut rest = html;
    while let Some(idx) = rest.find(needle) {
        rest = &rest[idx + needle.len()..];
        let trimmed = rest.trim_start();
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(id) = digits.parse::<u64>() {
            return Some(id);
        }
    }
    None
}

fn extract_attempt_ids(html: &str) -> Vec<u64> {
    let mut ids = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let bytes = html.as_bytes();
    let mut i = 0;
    while i + 3 < bytes.len() {
        if &bytes[i..i + 3] == b"ai=" {
            let start = i + 3;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start
                && let Ok(id) = html[start..end].parse::<u64>()
                && seen.insert(id)
            {
                ids.push(id);
            }
            i = end;
        } else {
            i += 1;
        }
    }
    ids
}

fn extract_max_page(html: &str) -> usize {
    let mut max_pg = 1usize;
    let mut rest = html;
    while let Some(idx) = rest.find("Page ") {
        rest = &rest[idx + 5..];
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<usize>()
            && n > max_pg
            && n < 200
        {
            max_pg = n;
        }
    }
    max_pg
}

fn html_unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

fn extract_attr<'a>(tag: &'a str, attr: &str) -> Option<&'a str> {
    let pattern = format!("{attr}=");
    tag.match_indices(&pattern).find_map(|(i, _)| {
        if i > 0 && !tag.as_bytes()[i - 1].is_ascii_whitespace() {
            return None;
        }
        let value = &tag[i + pattern.len()..];
        let quote = value.chars().next()?;
        if matches!(quote, '"' | '\'') {
            value[1..].split_once(quote).map(|(s, _)| s)
        } else {
            value.split([' ', '\n', '\t', '>']).next()
        }
    })
}

fn extract_hidden_inputs(html: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = html;
    while let Some(idx) = rest.find("<input") {
        rest = &rest[idx..];
        let Some(end) = rest.find('>') else { break };
        let tag = &rest[..=end];
        rest = &rest[end + 1..];
        if extract_attr(tag, "type") == Some("hidden")
            && let Some(name) = extract_attr(tag, "name")
        {
            let val = extract_attr(tag, "value")
                .map(html_unescape)
                .unwrap_or_default();
            out.push((name.to_owned(), val));
        }
    }
    out
}

fn extract_xsrf_from(html: &str, hidden_fields: &[(String, String)]) -> Option<String> {
    for (k, v) in hidden_fields {
        if k == "d2l_referrer" && !v.is_empty() {
            return Some(v.clone());
        }
    }
    let needle = "XSRF.Token','";
    let start = html.find(needle)? + needle.len();
    let end = html[start..].find('\'')? + start;
    Some(html[start..end].to_owned())
}

/// Extracts the 3rd parameter (`hitCodeSeed`, a signed 32-bit integer) from Brightspace's
/// `D2L.LP.Web.Authentication.Xsrf.Init` JSON payload:
/// `Xsrf.Init\",\"P\":[\"d2l_referrer\",\"<token>\",-1597558589]`
fn extract_hit_code_seed(html: &str) -> String {
    let Some(idx) = html.find("Xsrf.Init") else {
        return String::new();
    };
    let tail = &html[idx..html.floor_char_boundary(idx + 256)];
    let Some(close) = tail.find(']') else {
        return String::new();
    };
    let slice = &tail[..close];
    let Some(comma) = slice.rfind(',') else {
        return String::new();
    };
    let candidate = slice[comma + 1..].trim();
    if !candidate.is_empty()
        && candidate
            .bytes()
            .enumerate()
            .all(|(i, b)| b.is_ascii_digit() || (i == 0 && b == b'-'))
    {
        candidate.to_owned()
    } else {
        String::new()
    }
}

fn strip_blocks(html: &str, tag: &str) -> String {
    let open_pat = format!("<{tag}");
    let close_pat = format!("</{tag}>");
    let lower = html.to_ascii_lowercase();
    let mut out = String::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        if let Some(rel) = lower[i..].find(&open_pat) {
            out.push_str(&html[i..i + rel]);
            let after_open = i + rel + open_pat.len();
            if let Some(close_rel) = lower[after_open..].find(&close_pat) {
                i = after_open + close_rel + close_pat.len();
            } else {
                break;
            }
        } else {
            out.push_str(&html[i..]);
            break;
        }
    }
    out
}

/// Strips `<script>`/`<style>` blocks and replaces every HTML tag with a space so adjacent
/// inline elements (`<a>1</a><a>2</a>`) remain separate tokens.
fn strip_tags_spaced(html: &str) -> String {
    let cleaned = strip_blocks(&strip_blocks(html, "script"), "style");
    let mut out = String::with_capacity(cleaned.len());
    let mut in_tag = false;
    for ch in cleaned.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    html_unescape(&out)
        .replace("&ndash;", "–")
        .replace("&mdash;", "—")
}

/// Parses Brightspace's `quiz_summary.d2l` HTML for "Retake Incorrect Questions Only"
/// mode and the "Questions to answer – N" count.
pub fn parse_summary_retake_info(html: &str) -> (bool, Option<usize>) {
    let plain = strip_tags_spaced(html);
    let lower = plain.to_ascii_lowercase();
    let retake = lower.contains("retake incorrect questions only")
        || lower.contains("only answer questions that were answered incorrectly");
    let count = lower.find("questions to answer").and_then(|pos| {
        let after = &plain[pos + "questions to answer".len()..];
        let trimmed = after
            .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '-' | '–' | '—'));
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<usize>().ok()
    });
    (retake || count.is_some(), count)
}

fn trim_label_separator(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim_start();
        if let Some(rest) = trimmed
            .strip_prefix(':')
            .or_else(|| trimmed.strip_prefix('–'))
            .or_else(|| trimmed.strip_prefix('—'))
        {
            s = rest;
        } else if let Some(rest) = trimmed.strip_prefix('-')
            && !rest.chars().next().is_some_and(|c| c.is_ascii_digit())
        {
            s = rest;
        } else {
            return trimmed;
        }
    }
}

/// Parses a `[-]H:MM:SS` or `[-]MM:SS` clock string at the start of `s` into seconds.
fn parse_clock_duration_secs(s: &str) -> Option<i64> {
    let mut s = trim_label_separator(s);
    let negative = if let Some(rest) = s.strip_prefix('-')
        && rest.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        s = rest;
        true
    } else {
        false
    };
    let token: String = s
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == ':')
        .collect();
    let mut parts = token.split(':');
    let a = parts.next()?.parse::<i64>().ok()?;
    let b = parts.next()?.parse::<i64>().ok()?;
    let secs = match (parts.next(), parts.next()) {
        (Some(c), None) => {
            let c = c.parse::<i64>().ok()?;
            if b >= 60 || c >= 60 {
                return None;
            }
            a.checked_mul(3600)?
                .checked_add(b.checked_mul(60)?)?
                .checked_add(c)?
        }
        (None, None) => {
            if b >= 60 {
                return None;
            }
            a.checked_mul(60)?.checked_add(b)?
        }
        _ => return None,
    };
    Some(if negative { -secs } else { secs })
}

/// Parses a human-readable time limit such as `1:00:00`, `60 minutes`, or `1 hour 30 min` into minutes.
fn parse_minutes_text(s: &str) -> Option<u32> {
    let trimmed = trim_label_separator(s);
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("unlimited") || lower.starts_with("no time limit") {
        return None;
    }
    if let Some(secs) = parse_clock_duration_secs(trimmed)
        && secs > 0
    {
        return Some(((secs + 59) / 60) as u32);
    }
    let tokens: Vec<&str> = lower.split_whitespace().take(6).collect();
    let mut total_mins: u32 = 0;
    let mut matched = false;
    let mut i = 0;
    while i + 1 < tokens.len() {
        let num_str = tokens[i].trim_matches(|c: char| !c.is_ascii_digit());
        let unit = tokens[i + 1].trim_matches(|c: char| !c.is_ascii_alphabetic());
        if let Ok(n) = num_str.parse::<u32>() {
            if unit.starts_with("hour") || unit == "hr" || unit == "hrs" || unit == "h" {
                total_mins = total_mins.saturating_add(n.saturating_mul(60));
                matched = true;
                i += 2;
                continue;
            }
            if unit.starts_with("min") || unit == "m" {
                total_mins = total_mins.saturating_add(n);
                matched = true;
                i += 2;
                continue;
            }
        }
        if matched {
            break;
        }
        i += 1;
    }
    (matched && total_mins > 0).then_some(total_mins)
}

/// Parses Brightspace's `quiz_summary.d2l` HTML for student-specific time limits
/// (including Special Access overrides and recommended time limits).
pub fn parse_summary_time_limit_minutes(html: &str) -> Option<u32> {
    let plain = strip_tags_spaced(html);
    let lower = plain.to_ascii_lowercase();
    for label in [
        "time allowed",
        "time limit",
        "est. length",
        "recommended time limit",
    ] {
        let mut scan = 0usize;
        while let Some(rel) = lower[scan..].find(label) {
            let after_start = scan + rel + label.len();
            let after_end = plain.floor_char_boundary((after_start + 64).min(plain.len()));
            if let Some(mins) = parse_minutes_text(&plain[after_start..after_end]) {
                return Some(mins);
            }
            scan = after_start;
        }
    }
    None
}

fn parse_embedded_timer_seconds(html: &str, time_limit_minutes: Option<u32>) -> Option<i64> {
    for needle in [
        "\"TimeLeft\"",
        "\"timeLeft\"",
        "\"TimeRemaining\"",
        "\"timeRemaining\"",
        "\"SecondsRemaining\"",
        "\"secondsRemaining\"",
        "\"RemainingSeconds\"",
        "\"remainingSeconds\"",
        "time-left=",
        "seconds-remaining=",
        "timeLeft:",
        "secondsRemaining:",
    ] {
        let mut scan = 0usize;
        while let Some(rel) = html[scan..].find(needle) {
            let after_idx = scan + rel + needle.len();
            let tail = html[after_idx..html.floor_char_boundary((after_idx + 48).min(html.len()))]
                .trim_start();
            let tail = tail
                .strip_prefix(':')
                .or_else(|| tail.strip_prefix('='))
                .unwrap_or(tail)
                .trim_start();
            let parsed = if let Some(quote) = tail.chars().next().filter(|&c| c == '"' || c == '\'')
            {
                tail[1..].split_once(quote).and_then(|(val, _)| {
                    parse_clock_duration_secs(val).or_else(|| val.trim().parse::<i64>().ok())
                })
            } else {
                let mut chars = tail.chars().peekable();
                let mut token = String::new();
                if chars.peek() == Some(&'-') {
                    token.push('-');
                    chars.next();
                }
                while let Some(&c) = chars.peek() {
                    if c.is_ascii_digit() {
                        token.push(c);
                        chars.next();
                    } else {
                        break;
                    }
                }
                token.parse::<i64>().ok()
            };
            if let Some(mut secs) = parsed {
                if let Some(lim) = time_limit_minutes {
                    let lim_secs = lim as i64 * 60;
                    if secs > lim_secs + 60 && secs / 1000 <= lim_secs + 60 {
                        secs /= 1000;
                    }
                }
                if (-604_800..=604_800).contains(&secs) {
                    return Some(secs);
                }
            }
            scan = after_idx;
        }
    }
    None
}

/// Parses Brightspace quiz attempt HTML (`quiz_attempt_info_auto.d2l`, `quiz_attempt_iframe_auto.d2l`,
/// or `quiz_attempt_page_auto.d2l`) for `(remaining_seconds, time_limit_minutes)`.
pub fn parse_attempt_timer(html: &str) -> (Option<i64>, Option<u32>) {
    let plain = strip_tags_spaced(html);
    let lower = plain.to_ascii_lowercase();

    let mut time_limit_minutes = None;
    for label in ["time limit", "time allowed"] {
        let mut scan = 0usize;
        while let Some(rel) = lower[scan..].find(label) {
            let after_start = scan + rel + label.len();
            let after_end = plain.floor_char_boundary((after_start + 64).min(plain.len()));
            if let Some(mins) = parse_minutes_text(&plain[after_start..after_end]) {
                time_limit_minutes = Some(mins);
                break;
            }
            scan = after_start;
        }
        if time_limit_minutes.is_some() {
            break;
        }
    }

    let mut remaining_seconds = None;
    for label in ["time left", "time remaining"] {
        let mut scan = 0usize;
        while let Some(rel) = lower[scan..].find(label) {
            let after_start = scan + rel + label.len();
            let after_end = plain.floor_char_boundary((after_start + 40).min(plain.len()));
            if let Some(secs) = parse_clock_duration_secs(&plain[after_start..after_end]) {
                remaining_seconds = Some(secs);
                break;
            }
            scan = after_start;
        }
        if remaining_seconds.is_some() {
            break;
        }
    }
    if remaining_seconds.is_none() {
        let mut scan = 0usize;
        while let Some(rel) = lower[scan..].find("time exceeded") {
            let after_start = scan + rel + "time exceeded".len();
            let after_end = plain.floor_char_boundary((after_start + 40).min(plain.len()));
            if let Some(secs) = parse_clock_duration_secs(&plain[after_start..after_end]) {
                remaining_seconds = Some(-secs.abs());
                break;
            }
            scan = after_start;
        }
    }
    if remaining_seconds.is_none() {
        remaining_seconds = parse_embedded_timer_seconds(html, time_limit_minutes);
    }

    (remaining_seconds, time_limit_minutes)
}

fn extract_question_number(header_html: &str, fallback: usize) -> usize {
    let plain = strip_tags_spaced(header_html);
    let lower = plain.to_ascii_lowercase();
    let mut rest = lower.as_str();
    while let Some(pos) = rest.find("question") {
        let after = &rest[pos + "question".len()..];
        let trimmed = after.trim_start();
        let digits: String = trimmed.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<usize>()
            && n > 0
            && n < 10_000
        {
            return n;
        }
        rest = after;
    }
    fallback
}

fn is_retake_header(header_html: &str) -> bool {
    let lower = header_html.to_ascii_lowercase();
    lower.contains("retake question")
        || lower.contains("retake-question")
        || lower.contains("d2l-quiz-retake")
}

/// Parses Brightspace's `quiz_attempt_info_auto.d2l` sidebar HTML to recover all question
/// slots on `page`, marking questions absent from `questions` as locked (`question_ix: None`).
pub fn parse_info_page_slots(
    info_html: &str,
    page: usize,
    questions: &[QuizQuestion],
) -> Vec<QuizNavSlot> {
    let mut q_ix_by_num: HashMap<usize, usize> = HashMap::with_capacity(questions.len());
    for (ix, q) in questions.iter().enumerate() {
        q_ix_by_num.entry(q.number).or_insert(ix);
    }

    let cleaned = strip_blocks(&strip_blocks(info_html, "script"), "style");
    let plain = strip_tags_spaced(&cleaned);

    // Locate the `Page {page}` section up to the next `Page <N>` marker.
    let page_marker = format!("Page {page}");
    let mut search_from = 0usize;
    let mut section_start = None;
    while let Some(rel) = plain[search_from..].find(&page_marker) {
        let end = search_from + rel + page_marker.len();
        let next_ch = plain[end..].chars().next();
        if !next_ch.is_some_and(|c| c.is_ascii_digit()) {
            section_start = Some(end);
            break;
        }
        search_from = end;
    }

    let section = if let Some(start) = section_start {
        let tail = &plain[start..];
        // Find next "Page <digits>"
        let mut end = tail.len();
        let mut scan = 0usize;
        while let Some(rel) = tail[scan..].find("Page ") {
            let after_idx = scan + rel + 5;
            if tail[after_idx..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit())
            {
                end = scan + rel;
                break;
            }
            scan = after_idx;
        }
        &tail[..end]
    } else {
        plain.as_str()
    };

    // Extract contiguous ascending runs of question numbers (1..=500), ignoring immediate duplicates.
    let mut runs: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    for tok in section.split_whitespace() {
        let trimmed = tok.trim_matches(|c: char| !c.is_ascii_digit());
        if trimmed.is_empty() || trimmed.len() != tok.trim_matches([':', '.', ',', ')', '(']).len()
        {
            continue;
        }
        let Ok(n) = trimmed.parse::<usize>() else {
            continue;
        };
        if !(1..=500).contains(&n) {
            continue;
        }
        if let Some(&last) = cur.last() {
            if n == last {
                continue;
            }
            if n == last + 1 {
                cur.push(n);
            } else {
                runs.push(std::mem::take(&mut cur));
                cur.push(n);
            }
        } else {
            cur.push(n);
        }
    }
    if !cur.is_empty() {
        runs.push(cur);
    }

    let best_run = if !questions.is_empty() {
        runs.iter()
            .filter(|r| r.iter().any(|n| q_ix_by_num.contains_key(n)))
            .max_by_key(|r| r.len())
            .or_else(|| runs.iter().max_by_key(|r| r.len()))
    } else {
        runs.iter().max_by_key(|r| r.len())
    };

    if let Some(run) = best_run
        && (run.len() > questions.len()
            || (run.len() == questions.len() && run.iter().all(|n| q_ix_by_num.contains_key(n))))
    {
        let mut slots: Vec<QuizNavSlot> = run
            .iter()
            .map(|&n| QuizNavSlot {
                number: n,
                question_ix: q_ix_by_num.get(&n).copied(),
            })
            .collect();
        // Defensively ensure every parsed editable question has a slot
        for (ix, q) in questions.iter().enumerate() {
            if !slots.iter().any(|s| s.number == q.number) {
                slots.push(QuizNavSlot {
                    number: q.number,
                    question_ix: Some(ix),
                });
            }
        }
        return slots;
    }

    questions
        .iter()
        .enumerate()
        .map(|(ix, q)| QuizNavSlot {
            number: q.number,
            question_ix: Some(ix),
        })
        .collect()
}

// Use the innermost table rows so an outer layout row cannot supply the
// question prompt as an option or merge two different answer controls.
fn answer_rows(html: &str) -> impl Iterator<Item = &str> {
    html.split("</tr>")
        .filter_map(|part| part.rsplit_once("<tr").map(|(_, row)| row))
}

fn numbered_choices(html: &str) -> HashMap<String, String> {
    answer_rows(html)
        .filter_map(|row| {
            let (_, strong) = row.split_once("<strong")?;
            let (_, body) = strong.split_once('>')?;
            let (number, after) = body.split_once("</strong>")?;
            let number = number.trim().trim_end_matches('.');
            number.parse::<usize>().ok()?;
            Some((number.to_owned(), extract_first_html_block(after)?))
        })
        .collect()
}

fn response_mark(row: &str) -> Option<bool> {
    if row.contains("Incorrect Response") || row.contains("infIncorrect") {
        Some(false)
    } else if row.contains("Correct Response") || row.contains("tier1:check") {
        Some(true)
    } else {
        None
    }
}

fn extract_expected_span(html: &str) -> Option<String> {
    let mut rest = html;
    while let Some(pos) = rest.find("<span") {
        rest = &rest[pos + 5..];
        let Some((attrs, body)) = rest.split_once('>') else {
            break;
        };
        if extract_attr(attrs, "class")
            .is_some_and(|c| c.split_whitespace().any(|cls| cls == "ds_c"))
            && let Some((value, _)) = body.split_once("</span>")
        {
            let plain = strip_html_plain(&html_unescape(value)).trim().to_owned();
            let trimmed = plain
                .strip_prefix('(')
                .and_then(|s| s.strip_suffix(')'))
                .unwrap_or(&plain)
                .trim()
                .to_owned();
            if !trimmed.is_empty() {
                return Some(trimmed);
            }
        }
    }
    None
}

fn parse_blank_slots(html: &str) -> Vec<QuizResultBlank> {
    let mut out = Vec::new();
    // Each slot is `(start_byte, end_byte, user_answer)`.
    // Answered blanks use `<span class="ds_d">answer</span>`;
    // unanswered blanks use `<label>________</label>` with no `ds_d`.
    let mut slots: Vec<(usize, usize, String)> = Vec::new();
    let mut search_from = 0;
    while search_from < html.len() {
        let next_span = html[search_from..].find("<span").map(|p| search_from + p);
        let next_label = html[search_from..].find("<label").map(|p| search_from + p);
        let pick_span = match (next_span, next_label) {
            (Some(sp), Some(lb)) => sp < lb,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        if pick_span {
            let sp = next_span.unwrap();
            let after = &html[sp + 5..];
            if let Some((attrs, body)) = after.split_once('>')
                && extract_attr(attrs, "class")
                    .is_some_and(|c| c.split_whitespace().any(|cls| cls == "ds_d"))
                && let Some((value, _)) = body.split_once("</span>")
            {
                let val = strip_html_plain(&html_unescape(value)).trim().to_owned();
                let end = sp + 5 + attrs.len() + 1 + value.len() + 7;
                slots.push((sp, end, val));
                search_from = end;
                continue;
            }
            search_from = sp + 5;
        } else {
            let lb = next_label.unwrap();
            let after = &html[lb + 6..];
            if let Some((_, body)) = after.split_once('>')
                && let Some((inner, _)) = body.split_once("</label>")
            {
                let end = lb + 6 + (after.len() - body.len()) + inner.len() + 8;
                if !inner.contains("ds_d") && !inner.contains("ds_c") {
                    let plain = strip_html_plain(&html_unescape(inner)).trim().to_owned();
                    if plain.len() >= 4 && plain.bytes().all(|b| b == b'_') {
                        slots.push((lb, end, String::new()));
                        search_from = end;
                        continue;
                    }
                }
            }
            search_from = lb + 6;
        }
    }
    for (i, &(_, end, ref val)) in slots.iter().enumerate() {
        let next_start = slots.get(i + 1).map_or(html.len(), |p| p.0);
        let tail = &html[end..next_start];
        let slot_tail = tail.find("<d2l-html-block").map_or(tail, |p| &tail[..p]);
        let correct = response_mark(slot_tail);
        let expected = extract_expected_span(slot_tail)
            .or_else(|| (correct == Some(true) && !val.is_empty()).then(|| val.clone()));
        out.push(QuizResultBlank {
            user_answer: val.clone(),
            expected,
            correct,
        });
    }
    if out.is_empty() {
        // Fallback for Short Answer (SA) / Multi-Short Answer (MSA) review markup where
        // Brightspace renders `Answer: <value> [icon] <span class="ds_c">(expected)</span>`
        // without `<span class="ds_d">`.
        let after_prompt = extract_all_html_blocks_with_offsets(html)
            .last()
            .map(|&(_, end, _)| &html[end..])
            .unwrap_or(html);
        let parse_sa_fragment = |frag: &str| -> Option<QuizResultBlank> {
            let expected = extract_expected_span(frag);
            let correct = response_mark(frag);
            if expected.is_none() && correct.is_none() && !frag.contains("Answer") {
                return None;
            }
            let without_expected = strip_ds_c_spans(frag);
            let plain = strip_html_plain(&html_unescape(&without_expected));
            let cleaned = plain
                .replace("Incorrect Response", "")
                .replace("Correct Response", "");
            let user_raw = if let Some(pos) = cleaned.find("Answer") {
                let after = &cleaned[pos + "Answer".len()..];
                after
                    .split_once(':')
                    .map(|(_, v)| v)
                    .unwrap_or(after)
                    .trim()
            } else {
                cleaned.trim()
            };
            let user_answer = if user_raw.len() >= 4 && user_raw.bytes().all(|b| b == b'_') {
                String::new()
            } else {
                user_raw.to_owned()
            };
            let expected = expected.or_else(|| {
                (correct == Some(true) && !user_answer.is_empty()).then(|| user_answer.clone())
            });
            if user_answer.is_empty() && expected.is_none() && correct.is_none() {
                return None;
            }
            Some(QuizResultBlank {
                user_answer,
                expected,
                correct,
            })
        };
        for tr in answer_rows(after_prompt) {
            if let Some(blank) = parse_sa_fragment(tr) {
                out.push(blank);
            }
        }
        if out.is_empty()
            && let Some(blank) = parse_sa_fragment(after_prompt)
        {
            out.push(blank);
        }
    }
    out
}

fn strip_ds_c_spans(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(pos) = rest.find("<span") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 5..];
        if let Some((attrs, body)) = after.split_once('>')
            && extract_attr(attrs, "class")
                .is_some_and(|c| c.split_whitespace().any(|cls| cls == "ds_c"))
            && let Some((_, tail)) = body.split_once("</span>")
        {
            rest = tail;
            continue;
        }
        out.push_str("<span");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn written_answers(html: &str) -> impl Iterator<Item = String> {
    html.split("<span").skip(1).filter_map(|part| {
        let (attrs, body) = part.split_once('>')?;
        if !extract_attr(attrs, "class")?
            .split_whitespace()
            .any(|class| class == "ds_d")
        {
            return None;
        }
        let (value, _) = body.split_once("</span>")?;
        Some(strip_html_plain(&html_unescape(value)).trim().to_owned())
    })
}

fn answer_label(chunk: &str, tag: &str, i: usize) -> String {
    extract_attr(tag, "aria-label")
        .map(html_unescape)
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            extract_attr(tag, "title")
                .map(html_unescape)
                .filter(|s| !s.trim().is_empty())
        })
        .or_else(|| {
            let id = extract_attr(tag, "id")?;
            chunk.split("<label").skip(1).find_map(|part| {
                let (attrs, body) = part.split_once('>')?;
                if extract_attr(attrs, "for") != Some(id) {
                    return None;
                }
                let content = body.split_once("</label>")?.0;
                extract_first_html_block(content)
                    .or_else(|| Some(strip_html_plain(content).trim().to_owned()))
                    .filter(|s| !s.trim().is_empty())
            })
        })
        .unwrap_or_else(|| format!("Answer {}", i + 1))
}

fn parse_order_rank(label: &str) -> Option<usize> {
    let trimmed = label.trim().trim_end_matches('.');
    if trimmed.is_empty() || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    trimmed.parse::<usize>().ok().filter(|&n| n >= 1)
}

fn is_ordering_question(inputs: &[AnswerField], has_numbered_choices: bool) -> bool {
    if has_numbered_choices || inputs.len() < 2 {
        return false;
    }
    let n = inputs.len();
    inputs.iter().all(|field| {
        if field.choices.is_empty() {
            return false;
        }
        let mut seen = vec![false; n];
        let mut non_numeric = 0usize;
        for (_, label) in &field.choices {
            if let Some(rank) = parse_order_rank(label) {
                if rank == 0 || rank > n || seen[rank - 1] {
                    return false;
                }
                seen[rank - 1] = true;
            } else {
                non_numeric += 1;
                if non_numeric > 1 {
                    return false;
                }
            }
        }
        seen.into_iter().all(|ok| ok)
    })
}

fn field_order_rank(field: &AnswerField, n: usize) -> Option<usize> {
    let (_, label) = field.choices.iter().find(|(v, _)| v == &field.value)?;
    parse_order_rank(label).filter(|&r| r >= 1 && r <= n)
}

fn field_value_for_rank(field: &AnswerField, rank: usize) -> Option<String> {
    field
        .choices
        .iter()
        .find(|(_, label)| parse_order_rank(label) == Some(rank))
        .map(|(v, _)| v.clone())
}

fn find_html_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote = 0u8;
    for (i, &b) in bytes.iter().enumerate() {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
    }
    None
}

fn escape_html_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn escape_html_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn dom_attr<'a>(attrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attrs
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

fn dom_plain_text(node: &crate::html::Handle, out: &mut String) {
    match &node.data {
        crate::html::NodeData::Text(t) => out.push_str(t),
        crate::html::NodeData::Element { name, attrs } => {
            if matches!(name.as_str(), "script" | "style") {
                return;
            }
            if name == "d2l-html-block"
                && let Some(raw) = dom_attr(attrs, "html")
            {
                out.push_str(&strip_html_plain(raw));
                return;
            }
            for child in &node.children {
                dom_plain_text(child, out);
            }
        }
        crate::html::NodeData::Document => {
            for child in &node.children {
                dom_plain_text(child, out);
            }
        }
    }
}

fn is_generic_blank_label(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    let stripped = lower.trim_end_matches(':').trim();
    for prefix in ["blank", "answer", "response"] {
        if let Some(rest) = stripped.strip_prefix(prefix) {
            let rest = rest.trim().trim_start_matches('#').trim();
            if rest.is_empty() || rest.bytes().all(|b| b.is_ascii_digit()) {
                return true;
            }
        }
    }
    false
}

fn is_fib_chrome_element(name: &str, attrs: &[(String, String)]) -> bool {
    if matches!(
        name,
        "script"
            | "style"
            | "legend"
            | "button"
            | "d2l-button-icon"
            | "d2l-icon"
            | "select"
            | "textarea"
            | "noscript"
    ) {
        return true;
    }
    if let Some(class) = dom_attr(attrs, "class") {
        for tok in class.split_whitespace() {
            if matches!(
                tok,
                "d2l-offscreen"
                    | "vui-offscreen"
                    | "sr-only"
                    | "d2l-spellcheck"
                    | "d2l-imagelink"
                    | "d2l-quiz-question-header-row"
                    | "d2l-quiz-question-autosave-status"
                    | "d2l-quiz-question-autosave-is-saved"
                    | "d2l-quiz-question-autosave-tid"
                    | "d2l-quiz-question-autosave-tvid"
                    | "d2l-quiz-question-object-id"
            ) || tok.contains("offscreen")
                || tok.contains("spellcheck")
            {
                return true;
            }
        }
    }
    if name == "a" {
        let title_spell = dom_attr(attrs, "title")
            .or_else(|| dom_attr(attrs, "aria-label"))
            .is_some_and(|t| t.to_ascii_lowercase().contains("spell"));
        if title_spell {
            return true;
        }
    }
    false
}

fn node_is_matching_blank_input(
    node: &crate::html::Handle,
    target_names: &[&str],
) -> Option<String> {
    if let crate::html::NodeData::Element { name, attrs } = &node.data
        && name == "input"
    {
        let typ = dom_attr(attrs, "type").unwrap_or("");
        if matches!(typ, "text" | "number")
            && let Some(input_name) = dom_attr(attrs, "name")
            && target_names.contains(&input_name)
        {
            return Some(input_name.to_owned());
        }
    }
    None
}

fn node_contains_blank_input(node: &crate::html::Handle, target_names: &[&str]) -> bool {
    if node_is_matching_blank_input(node, target_names).is_some() {
        return true;
    }
    node.children
        .iter()
        .any(|child| node_contains_blank_input(child, target_names))
}

fn serialize_clean_html(node: &crate::html::Handle, input_ids: &HashSet<String>, out: &mut String) {
    match &node.data {
        crate::html::NodeData::Document => {
            for child in &node.children {
                serialize_clean_html(child, input_ids, out);
            }
        }
        crate::html::NodeData::Text(t) => out.push_str(&escape_html_text(t)),
        crate::html::NodeData::Element { name, attrs } => {
            if is_fib_chrome_element(name, attrs) || name == "input" {
                return;
            }
            if name == "d2l-html-block" {
                if let Some(raw) = dom_attr(attrs, "html") {
                    out.push_str(raw);
                    return;
                }
                for child in &node.children {
                    serialize_clean_html(child, input_ids, out);
                }
                return;
            }
            if name == "label" {
                let for_input = dom_attr(attrs, "for").is_some_and(|id| input_ids.contains(id));
                let mut label_text = String::new();
                dom_plain_text(node, &mut label_text);
                if (for_input || node.children.len() <= 2) && is_generic_blank_label(&label_text) {
                    return;
                }
            }
            if name == "br" {
                out.push_str("<br/>");
                return;
            }
            if name == "img" {
                out.push_str("<img");
                for (k, v) in attrs {
                    if matches!(k.as_str(), "src" | "alt" | "title" | "width" | "height") {
                        out.push(' ');
                        out.push_str(k);
                        out.push_str("=\"");
                        out.push_str(&escape_html_attr(v));
                        out.push('"');
                    }
                }
                out.push_str("/>");
                return;
            }
            let keep_tag = matches!(
                name.as_str(),
                "p" | "div"
                    | "span"
                    | "b"
                    | "strong"
                    | "i"
                    | "em"
                    | "u"
                    | "sup"
                    | "sub"
                    | "code"
                    | "pre"
                    | "ul"
                    | "ol"
                    | "li"
                    | "table"
                    | "thead"
                    | "tbody"
                    | "tr"
                    | "th"
                    | "td"
                    | "blockquote"
                    | "a"
            );
            if keep_tag {
                out.push('<');
                out.push_str(name);
                if name == "a"
                    && let Some(href) = dom_attr(attrs, "href")
                    && !href
                        .trim_start()
                        .to_ascii_lowercase()
                        .starts_with("javascript:")
                {
                    out.push_str(" href=\"");
                    out.push_str(&escape_html_attr(href));
                    out.push('"');
                }
                out.push('>');
                for child in &node.children {
                    serialize_clean_html(child, input_ids, out);
                }
                out.push_str("</");
                out.push_str(name);
                out.push('>');
            } else {
                for child in &node.children {
                    serialize_clean_html(child, input_ids, out);
                }
            }
        }
    }
}

fn peel_leading_html_punctuation(raw: &str) -> (String, String) {
    let mut s = raw;
    loop {
        let before = s;
        s = s.trim_start();
        if let Some(rest) = s.strip_prefix("&nbsp;") {
            s = rest;
            continue;
        }
        // Skip empty opening inline/block tags before punctuation (e.g. "<p>.</p>").
        if s.starts_with('<')
            && let Some(end) = find_html_tag_end(s)
        {
            let tag = &s[1..end];
            let name = tag
                .trim_start_matches('/')
                .split(|c: char| c.is_ascii_whitespace() || c == '/')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(name.as_str(), "p" | "span" | "div" | "br") {
                s = &s[end + 1..];
                continue;
            }
        }
        if s.len() == before.len() {
            break;
        }
    }
    let punct_len = s
        .chars()
        .take(3)
        .take_while(|c| matches!(c, '.' | ',' | ';' | ':' | '?' | '!' | ')' | ']' | '%'))
        .map(char::len_utf8)
        .sum::<usize>();
    if punct_len == 0 {
        return (String::new(), raw.to_owned());
    }
    let after = &s[punct_len..];
    let boundary = after.is_empty()
        || after.starts_with('<')
        || after.starts_with("&nbsp;")
        || after.chars().next().is_some_and(char::is_whitespace);
    if !boundary {
        return (String::new(), raw.to_owned());
    }
    let punct = s[..punct_len].to_owned();
    let mut rest = after;
    loop {
        let before = rest;
        rest = rest.trim_start();
        if let Some(r) = rest.strip_prefix("&nbsp;") {
            rest = r;
            continue;
        }
        if rest.starts_with('<')
            && let Some(end) = find_html_tag_end(rest)
        {
            let inner = rest[1..end].trim();
            let lower = inner.to_ascii_lowercase();
            if lower == "br"
                || lower == "br/"
                || lower == "br /"
                || lower == "/p"
                || lower == "/span"
                || lower == "/div"
            {
                rest = &rest[end + 1..];
                continue;
            }
        }
        if rest.len() == before.len() {
            break;
        }
    }
    (punct, rest.to_owned())
}

fn push_html_segment(buf: &mut String, out: &mut Vec<PromptSegment>) {
    let mut raw = std::mem::take(buf);
    if raw.trim().is_empty() {
        return;
    }
    if let Some(PromptSegment::Blank { suffix, .. }) = out.last_mut()
        && suffix.is_empty()
    {
        let (punct, rest) = peel_leading_html_punctuation(&raw);
        if !punct.is_empty() {
            *suffix = punct;
            raw = rest;
        }
    }
    if raw.trim().is_empty() {
        return;
    }
    let plain = strip_html_plain(&raw).trim().to_owned();
    let has_media = raw.contains("<img") || raw.contains("<table") || raw.contains("<pre");
    if plain.is_empty() && !has_media {
        return;
    }
    let doc = parse_rich_prompt(&raw);
    if !plain.is_empty() || doc.is_some() {
        out.push(PromptSegment::Html { text: plain, doc });
    }
}

struct FibWalker<'a> {
    target_names: &'a [&'a str],
    used: Vec<bool>,
    input_ids: HashSet<String>,
    d2l_blocks_only: bool,
    buf: String,
    out: Vec<PromptSegment>,
}

impl<'a> FibWalker<'a> {
    fn claim_blank(&mut self, name: &str) -> Option<usize> {
        for (i, &target) in self.target_names.iter().enumerate() {
            if !self.used[i] && target == name {
                self.used[i] = true;
                return Some(i);
            }
        }
        None
    }

    fn walk(&mut self, node: &crate::html::Handle) {
        match &node.data {
            crate::html::NodeData::Document => {
                for child in &node.children {
                    self.walk(child);
                }
            }
            crate::html::NodeData::Text(t) => {
                if !self.d2l_blocks_only {
                    self.buf.push_str(&escape_html_text(t));
                }
            }
            crate::html::NodeData::Element { name, attrs } => {
                if let Some(input_name) = node_is_matching_blank_input(node, self.target_names) {
                    if let Some(blank_ix) = self.claim_blank(&input_name) {
                        push_html_segment(&mut self.buf, &mut self.out);
                        self.out.push(PromptSegment::Blank {
                            index: blank_ix,
                            suffix: String::new(),
                        });
                    }
                    return;
                }
                if is_fib_chrome_element(name, attrs) || name == "input" {
                    return;
                }
                if name == "d2l-html-block" {
                    if let Some(raw) = dom_attr(attrs, "html") {
                        self.buf.push_str(raw);
                        return;
                    }
                    for child in &node.children {
                        self.walk(child);
                    }
                    return;
                }
                if self.d2l_blocks_only {
                    for child in &node.children {
                        self.walk(child);
                    }
                    return;
                }
                if node_contains_blank_input(node, self.target_names) {
                    let is_block = matches!(name.as_str(), "p" | "div" | "li" | "tr");
                    if is_block && !self.buf.trim().is_empty() && !self.buf.ends_with("<br/>") {
                        self.buf.push_str("<br/>");
                    }
                    for child in &node.children {
                        self.walk(child);
                    }
                    if is_block && !self.buf.trim().is_empty() && !self.buf.ends_with("<br/>") {
                        self.buf.push_str("<br/>");
                    }
                } else {
                    serialize_clean_html(node, &self.input_ids, &mut self.buf);
                }
            }
        }
    }
}

fn find_lca_for_inputs<'a>(
    node: &'a crate::html::Handle,
    target_names: &[&str],
) -> Option<&'a crate::html::Handle> {
    let count_matching = |n: &crate::html::Handle| -> usize {
        fn rec(n: &crate::html::Handle, target_names: &[&str]) -> usize {
            let here = usize::from(node_is_matching_blank_input(n, target_names).is_some());
            here + n
                .children
                .iter()
                .map(|c| rec(c, target_names))
                .sum::<usize>()
        }
        rec(n, target_names)
    };
    let total = count_matching(node);
    if total == 0 {
        return None;
    }
    let mut cur = node;
    loop {
        let mut next = None;
        for child in &cur.children {
            if count_matching(child) == total {
                next = Some(child);
                break;
            }
        }
        match next {
            Some(child) => cur = child,
            None => return Some(cur),
        }
    }
}

fn extract_all_html_blocks_with_offsets(s: &str) -> Vec<(usize, usize, String)> {
    let mut blocks = Vec::new();
    let mut offset = 0usize;
    while let Some(rel) = s[offset..].find("<d2l-html-block") {
        let start = offset + rel;
        let sub = &s[start..];
        let Some(tag_end) = find_html_tag_end(sub) else {
            break;
        };
        let open_tag = &sub[..=tag_end];
        let end = start + tag_end + 1;
        if let Some(raw) = extract_attr(open_tag, "html") {
            let unescaped = html_unescape(raw);
            if !unescaped.trim().is_empty() {
                blocks.push((start, end, unescaped));
            }
        }
        offset = end;
    }
    blocks
}

#[allow(dead_code)]
fn extract_all_html_blocks_raw(s: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut rest = s;
    while let Some(pos) = rest.find("<d2l-html-block") {
        let sub = &rest[pos..];
        let Some(tag_end) = find_html_tag_end(sub) else {
            break;
        };
        let open_tag = &sub[..=tag_end];
        if let Some(raw) = extract_attr(open_tag, "html") {
            let unescaped = html_unescape(raw);
            if !unescaped.trim().is_empty() {
                blocks.push(unescaped);
            }
        }
        rest = &sub[tag_end + 1..];
    }
    blocks
}

fn extract_fib_segments(
    chunk: &str,
    inputs: &[AnswerField],
    input_ids: &HashSet<String>,
) -> Vec<PromptSegment> {
    if inputs.is_empty() {
        return Vec::new();
    }
    let target_names: Vec<&str> = inputs.iter().map(|f| f.name.as_str()).collect();
    let body_all = chunk.find('>').map(|i| &chunk[i + 1..]).unwrap_or(chunk);

    // Check if a <fieldset>...</fieldset> encloses the first blank input.
    let first_name = target_names[0];
    let mut fieldset_span: Option<(usize, usize)> = None;
    let mut scan_offset = 0usize;
    while let Some(rel) = body_all[scan_offset..].find("<fieldset") {
        let start = scan_offset + rel;
        let end = body_all[start..]
            .find("</fieldset>")
            .map(|e| start + e + "</fieldset>".len())
            .unwrap_or(body_all.len());
        if body_all[start..end].contains(first_name) {
            fieldset_span = Some((start, end));
            break;
        }
        scan_offset = end;
    }

    let mut out = Vec::new();
    if let Some((fs_start, fs_end)) = fieldset_span {
        // Preserve any <d2l-html-block> intro placed before <fieldset>.
        let prefix_blocks = extract_all_html_blocks_raw(&body_all[..fs_start]);
        let mut walker = FibWalker {
            target_names: &target_names,
            used: vec![false; target_names.len()],
            input_ids: input_ids.clone(),
            d2l_blocks_only: false,
            buf: prefix_blocks.join(""),
            out: Vec::new(),
        };
        let dom = crate::html::parse_document(&body_all[fs_start..fs_end]);
        walker.walk(&dom.document);
        push_html_segment(&mut walker.buf, &mut walker.out);
        out = walker.out;
    } else if body_all.contains("<d2l-html-block") {
        let mut walker = FibWalker {
            target_names: &target_names,
            used: vec![false; target_names.len()],
            input_ids: input_ids.clone(),
            d2l_blocks_only: true,
            buf: String::new(),
            out: Vec::new(),
        };
        let dom = crate::html::parse_document(body_all);
        walker.walk(&dom.document);
        push_html_segment(&mut walker.buf, &mut walker.out);
        out = walker.out;
    } else {
        let dom = crate::html::parse_document(body_all);
        if let Some(container) = find_lca_for_inputs(&dom.document, &target_names) {
            let mut walker = FibWalker {
                target_names: &target_names,
                used: vec![false; target_names.len()],
                input_ids: input_ids.clone(),
                d2l_blocks_only: false,
                buf: String::new(),
                out: Vec::new(),
            };
            // Skip heading elements at the top level of the container (e.g. <h2>Question 1</h2>).
            for child in &container.children {
                if let crate::html::NodeData::Element { name, .. } = &child.data
                    && matches!(name.as_str(), "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
                    && !node_contains_blank_input(child, &target_names)
                {
                    continue;
                }
                walker.walk(child);
            }
            push_html_segment(&mut walker.buf, &mut walker.out);
            out = walker.out;
        }
    }

    // Ensure every blank index appears at least once if any segments were parsed.
    let blank_count = out
        .iter()
        .filter(|s| matches!(s, PromptSegment::Blank { .. }))
        .count();
    let has_html = out.iter().any(|s| matches!(s, PromptSegment::Html { .. }));
    if !has_html || blank_count != inputs.len() {
        return Vec::new();
    }
    out
}

fn plain_prompt_from_segments(segments: &[PromptSegment]) -> String {
    let mut parts = Vec::new();
    for seg in segments {
        match seg {
            PromptSegment::Html { text, .. } if !text.is_empty() => parts.push(text.clone()),
            PromptSegment::Blank { suffix, .. } => {
                if suffix.is_empty() {
                    parts.push("_____".into());
                } else {
                    parts.push(format!("_____{suffix}"));
                }
            }
            _ => {}
        }
    }
    parts.join(" ")
}

pub fn parse_quiz_page_html(
    html: &str,
    course_id: u64,
    quiz_id: u64,
    attempt_id: u64,
    page: usize,
) -> QuizPageData {
    let hidden_fields = extract_hidden_inputs(html);
    let xsrf_token = extract_xsrf_from(html, &hidden_fields).unwrap_or_default();
    let hit_code_seed = extract_hit_code_seed(html);
    let mut questions = Vec::new();

    // Split by question header rows
    let marker = "d2l-quiz-question-header-row";
    let parts: Vec<&str> = html.split(marker).collect();
    for (idx, chunk) in parts.iter().skip(1).enumerate() {
        // Header scope ends before the prompt HTML block or answer fieldset
        let header_end = [
            chunk.find("<d2l-html-block"),
            chunk.find("<fieldset"),
            Some(chunk.floor_char_boundary(1200)),
        ]
        .into_iter()
        .flatten()
        .min()
        .unwrap_or(chunk.len());
        let header_scope = &chunk[..header_end];

        let number = extract_question_number(header_scope, idx + 1);
        let is_retake = is_retake_header(header_scope);
        let points = {
            let header_plain = strip_tags_spaced(header_scope);
            let mut found = String::new();
            let mut rest = header_plain.as_str();
            while let Some(s) = rest.find('(') {
                let sub = &rest[s + 1..];
                if let Some(e) = sub.find(')') {
                    let inner = sub[..e].trim();
                    if inner.to_ascii_lowercase().contains("point") {
                        found = inner.to_owned();
                        break;
                    }
                    rest = &sub[e + 1..];
                } else {
                    break;
                }
            }
            found
        };

        let object_id = chunk
            .find("d2l-quiz-question-object-id")
            .and_then(|p| {
                let sub = &chunk[p..chunk.floor_char_boundary(p + 180)];
                extract_attr(sub, "value").map(ToOwned::to_owned)
            })
            .unwrap_or_else(|| number.to_string());

        let tid = chunk
            .find("d2l-quiz-question-autosave-tid")
            .and_then(|p| {
                let sub = &chunk[p..chunk.floor_char_boundary(p + 180)];
                extract_attr(sub, "value").map(ToOwned::to_owned)
            })
            .unwrap_or_default();

        let tvid = chunk
            .find("d2l-quiz-question-autosave-tvid")
            .and_then(|p| {
                let sub = &chunk[p..chunk.floor_char_boundary(p + 180)];
                extract_attr(sub, "value").map(ToOwned::to_owned)
            })
            .unwrap_or_default();

        let saved = chunk
            .find("d2l-quiz-question-autosave-is-saved")
            .is_some_and(|p| {
                let sub = &chunk[p..chunk.floor_char_boundary(p + 180)];
                extract_attr(sub, "value").is_some_and(|v| v.eq_ignore_ascii_case("true"))
            });

        // First <d2l-html-block html="..."> before <fieldset> (or in the chunk) is the question prompt
        let prompt_scope = chunk
            .find("<fieldset")
            .map(|i| &chunk[..i])
            .unwrap_or(chunk);
        let prompt_html = extract_first_html_block_raw(prompt_scope).unwrap_or_default();
        let mut prompt = strip_html_plain(&prompt_html).trim().to_owned();
        let mut prompt_doc = parse_rich_prompt(&prompt_html);

        // Parse radio/checkbox options inside the chunk
        let mut options = Vec::new();
        let mut selected_values = Vec::new();
        let mut kind = QuestionKind::SingleChoice;
        let mut inputs = vec![];
        let mut text_input_ids = HashSet::new();

        let mut scan = *chunk;
        while let Some(inp_pos) = scan.find("<input") {
            let after_inp = &scan[inp_pos..];
            let Some(tag_end) = find_html_tag_end(after_inp) else {
                break;
            };
            let tag = &after_inp[..=tag_end];
            scan = &after_inp[tag_end + 1..];

            let typ = extract_attr(tag, "type").unwrap_or("");
            let Some(name) = extract_attr(tag, "name") else {
                continue;
            };
            if !name.starts_with("tAtom") && !name.starts_with("z_") {
                continue;
            }
            match typ {
                "radio" | "checkbox" => {
                    if typ == "checkbox" {
                        kind = QuestionKind::MultiChoice;
                    }
                    let val = extract_attr(tag, "value").unwrap_or("").to_owned();
                    let checked = tag.contains("checked");
                    if checked && !val.is_empty() {
                        selected_values.push(val.clone());
                    }
                    // Next <d2l-html-block> after this input is the option label
                    let next_inp = scan.find("<input").unwrap_or(scan.len());
                    let (mut label, label_doc) = option_content(&scan[..next_inp]);
                    if label.is_empty() && label_doc.is_none() {
                        label = val.clone();
                    }
                    options.push(QuizOption {
                        label_doc,
                        input_name: name.to_owned(),
                        value: val,
                        label,
                    });
                }
                "text" | "number" if name.starts_with("tAtom") || name.starts_with("z_") => {
                    kind = QuestionKind::TextInput;
                    if let Some(id) = extract_attr(tag, "id") {
                        text_input_ids.insert(id.to_owned());
                    }
                    inputs.push(AnswerField {
                        name: name.into(),
                        label: answer_label(chunk, tag, inputs.len()),
                        label_doc: None,
                        value: extract_attr(tag, "value")
                            .map(html_unescape)
                            .unwrap_or_default(),
                        choices: vec![],
                        multiline: false,
                    });
                }
                _ => {}
            }
        }

        if options.is_empty() {
            for part in chunk.split("<textarea").skip(1) {
                let Some(tag_end) = find_html_tag_end(part) else {
                    continue;
                };
                let (tag, body) = (&part[..tag_end], &part[tag_end + 1..]);
                if let Some(name) = extract_attr(tag, "name") {
                    inputs.push(AnswerField {
                        name: name.into(),
                        label: answer_label(chunk, tag, inputs.len()),
                        label_doc: None,
                        value: html_unescape(body.split("</textarea>").next().unwrap_or("")),
                        choices: vec![],
                        multiline: true,
                    });
                }
            }
            let numbered = numbered_choices(chunk);
            let has_numbered_choices = !numbered.is_empty();
            for (offset, _) in chunk.match_indices("<select") {
                let part = &chunk[offset + "<select".len()..];
                let Some(tag_end) = find_html_tag_end(part) else {
                    continue;
                };
                let (tag, body) = (&part[..tag_end], &part[tag_end + 1..]);
                let Some(name) = extract_attr(tag, "name")
                    .filter(|n| n.starts_with("tAtom") || n.starts_with("z_"))
                else {
                    continue;
                };
                let mut choices = Vec::new();
                let mut value = String::new();
                for option in body
                    .split("</select>")
                    .next()
                    .unwrap_or("")
                    .split("<option")
                    .skip(1)
                {
                    let Some((attrs, content)) = option.split_once('>') else {
                        continue;
                    };
                    let Some(v) = extract_attr(attrs, "value").map(html_unescape) else {
                        continue;
                    };
                    if attrs
                        .split_whitespace()
                        .any(|a| a.split('=').next() == Some("selected"))
                    {
                        value = v.clone()
                    }
                    let label = strip_html_plain(content).trim().to_owned();
                    let label = numbered
                        .get(label.trim_end_matches('.'))
                        .map(|description| format!("{label}  {description}"))
                        .unwrap_or(label);
                    choices.push((v, label));
                }
                if !choices.is_empty() {
                    let row_content = chunk[..offset].rfind("<tr").and_then(|start| {
                        if chunk[start..offset].contains("</tr>") {
                            return None;
                        }
                        let (row, _) = chunk[start..].split_once("</tr>")?;
                        let (label, doc) = option_content(row);
                        (!label.is_empty() || doc.is_some()).then_some((label, doc))
                    });
                    let (label, label_doc) = row_content
                        .unwrap_or_else(|| (answer_label(chunk, tag, inputs.len()), None));
                    inputs.push(AnswerField {
                        name: name.into(),
                        label,
                        label_doc,
                        value,
                        choices,
                        multiline: false,
                    });
                }
            }
            if !inputs.is_empty() {
                kind = if is_ordering_question(&inputs, has_numbered_choices) {
                    QuestionKind::Ordering
                } else {
                    QuestionKind::TextInput
                };
            }
        }

        // Parse inline Fill-in-the-Blank prose + blank segments when text inputs are interleaved with prompt HTML.
        let mut segments = Vec::new();
        if options.is_empty()
            && kind == QuestionKind::TextInput
            && !inputs.is_empty()
            && inputs.iter().all(|f| f.choices.is_empty() && !f.multiline)
        {
            let extracted = extract_fib_segments(chunk, &inputs, &text_input_ids);
            let first_blank_ix = extracted
                .iter()
                .position(|s| matches!(s, PromptSegment::Blank { .. }));
            let has_text_after_first_blank = first_blank_ix.is_some_and(|bi| {
                extracted[bi + 1..]
                    .iter()
                    .any(|s| matches!(s, PromptSegment::Html { .. }))
                    || matches!(
                        &extracted[bi],
                        PromptSegment::Blank { suffix, .. } if !suffix.is_empty()
                    )
            });
            if !extracted.is_empty() && (prompt_html.is_empty() || has_text_after_first_blank) {
                prompt = plain_prompt_from_segments(&extracted);
                prompt_doc = None;
                segments = extracted;
            }
        }

        if !prompt.is_empty() || !options.is_empty() || !inputs.is_empty() {
            questions.push(QuizQuestion {
                number,
                object_id,
                tid,
                tvid,
                points,
                prompt,
                prompt_doc,
                segments,
                kind,
                options,
                inputs,
                selected_values,
                saved,
                flagged: false,
                is_retake,
                eliminated: HashSet::new(),
            });
        }
    }

    let retake_incorrect_only = questions.iter().any(|q| q.is_retake);
    let nav_slots = questions
        .iter()
        .enumerate()
        .map(|(ix, q)| QuizNavSlot {
            number: q.number,
            question_ix: Some(ix),
        })
        .collect();

    let (remaining_seconds, time_limit_minutes) = parse_attempt_timer(html);

    QuizPageData {
        course_id,
        quiz_id,
        attempt_id,
        page,
        total_pages: page.max(1),
        questions,
        nav_slots,
        retake_incorrect_only,
        time_limit_minutes,
        remaining_seconds,
        hidden_fields,
        xsrf_token,
        hit_code_seed,
    }
}

fn extract_first_html_block_raw(s: &str) -> Option<String> {
    let mut rest = s;
    while let Some(pos) = rest.find("<d2l-html-block") {
        let sub = &rest[pos..];
        let Some(tag_end) = find_html_tag_end(sub) else {
            break;
        };
        let open_tag = &sub[..=tag_end];
        if let Some(raw) = extract_attr(open_tag, "html") {
            let unescaped = html_unescape(raw);
            if !unescaped.trim().is_empty() {
                return Some(unescaped);
            }
        }
        rest = &sub[tag_end + 1..];
    }
    None
}

fn extract_first_html_block(s: &str) -> Option<String> {
    let raw = extract_first_html_block_raw(s)?;
    let (label, _) = quiz_label(&raw);
    (!label.is_empty()).then_some(label)
}

fn option_content(html: &str) -> (String, Option<std::sync::Arc<crate::reader::Document>>) {
    quiz_label(&extract_first_html_block_raw(html).unwrap_or_default())
}

fn quiz_label(raw: &str) -> (String, Option<std::sync::Arc<crate::reader::Document>>) {
    let lower = raw.to_ascii_lowercase();
    let rich = [
        "<table",
        "<pre",
        "<img",
        "<ul",
        "<ol",
        "<code",
        "<sup",
        "<sub",
        "vertical-align",
    ]
    .iter()
    .any(|tag| lower.contains(tag));
    let doc = if rich { parse_rich_prompt(raw) } else { None };
    let label = match &doc {
        Some(doc) => doc
            .blocks
            .iter()
            .map(crate::reader::Block::plain)
            .collect::<Vec<_>>()
            .join(" "),
        None => strip_html_plain(raw),
    };
    (label.trim().to_owned(), doc)
}

fn parse_rich_prompt(raw_html: &str) -> Option<std::sync::Arc<crate::reader::Document>> {
    if raw_html.trim().is_empty() {
        return None;
    }
    let base = url::Url::parse(crate::instance::origin()).ok()?;
    let doc = crate::reader::Document::parse(raw_html, base);
    (!doc.blocks.is_empty()).then(|| std::sync::Arc::new(doc))
}

fn extract_label_starting_with(html: &str, prefix: &str) -> String {
    let mut rest = html;
    while let Some(pos) = rest.find("<label") {
        rest = &rest[pos..];
        let Some(gt) = rest.find('>') else { break };
        let after = &rest[gt + 1..];
        let Some(close) = after.find("</label>") else {
            break;
        };
        let txt = strip_html_plain(&html_unescape(&after[..close]))
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if txt.starts_with(prefix) {
            return txt;
        }
        rest = &after[close + 8..];
    }
    String::new()
}

fn clean_score_text(s: &str) -> String {
    let collapsed: String = strip_html_plain(&html_unescape(s))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    collapsed
        .replace(" / ", "/")
        .replace(" - ", "  ")
        .replace(" %", "%")
        .trim()
        .to_owned()
}

/// Parses `quiz_submissions.d2l` HTML table into individual attempts + overall grade.
pub fn parse_submissions_html(html: &str) -> (Vec<QuizAttemptRecord>, Option<String>) {
    let mut attempts = Vec::new();
    let mut overall_grade = None;
    let mut rest = html;
    while let Some(tr_start) = rest.find("<tr") {
        rest = &rest[tr_start..];
        let Some(tr_end) = rest.find("</tr>") else {
            break;
        };
        let row = &rest[..tr_end];
        rest = &rest[tr_end + 5..];

        let score = row.find("d2l-grades-score").and_then(|p| {
            let sub = &row[p..];
            let start = sub.find('>')? + 1;
            let end = sub[start..]
                .find("</td>")
                .map(|i| start + i)
                .unwrap_or(sub.len());
            Some(clean_score_text(&sub[start..end]))
        });

        if row.contains("Overall Grade") {
            if let Some(s) = score
                && !s.is_empty()
            {
                overall_grade = Some(s);
            }
            continue;
        }

        let ids = extract_attempt_ids(row);
        if let Some(&ai) = ids.first() {
            let label = row
                .find("quiz_submissions_attempt.d2l")
                .and_then(|p| {
                    let after = &row[p..];
                    let gt = after.find('>')? + 1;
                    let close = after[gt..].find("</a>")? + gt;
                    let txt = strip_html_plain(&after[gt..close]).trim().to_owned();
                    (!txt.is_empty()).then_some(txt)
                })
                .unwrap_or_else(|| format!("Attempt {}", attempts.len() + 1));
            attempts.push(QuizAttemptRecord {
                attempt_id: ai,
                label,
                score: score.unwrap_or_default(),
                in_progress: row.to_ascii_lowercase().contains("in progress"),
            });
        }
    }
    (attempts, overall_grade)
}

/// Parses `quiz_submissions_attempt.d2l` HTML into score summary + rich question-by-question results.
pub fn parse_attempt_result_html(
    html: &str,
    course_id: u64,
    quiz_id: u64,
    attempt_id: u64,
) -> QuizAttemptResult {
    let written = extract_label_starting_with(html, "Written ");
    let attempt_label = extract_label_starting_with(html, "Attempt ");

    let extract_score_after = |needle: &str| -> String {
        let Some(pos) = html.find(needle) else {
            return String::new();
        };
        let tail = &html[pos..html.floor_char_boundary(pos + 900)];
        let Some(sc) = tail.find("d2l-grades-score") else {
            return String::new();
        };
        let sub = &tail[sc..];
        let Some(start) = sub.find('>').map(|i| i + 1) else {
            return String::new();
        };
        let end = sub[start..]
            .find("</td>")
            .map(|i| start + i)
            .unwrap_or(sub.len());
        clean_score_text(&sub[start..end])
    };
    let attempt_score = extract_score_after("Attempt Score");
    let overall_grade = extract_score_after("Overall Grade");

    let mut questions = Vec::new();
    let marker = "updated-submission-question-header";
    let parts: Vec<&str> = html.split(marker).collect();
    for (idx, chunk) in parts.iter().skip(1).enumerate() {
        let header_end = chunk
            .find("<d2l-html-block")
            .unwrap_or_else(|| chunk.floor_char_boundary(600));
        let number = extract_question_number(&chunk[..header_end], idx + 1);
        let score = chunk
            .find("dlay_r")
            .and_then(|p| {
                let sub = &chunk[p..chunk.floor_char_boundary(p + 200)];
                let start = sub.find('>')? + 1;
                let end = sub[start..].find("</td>")? + start;
                let txt = strip_html_plain(&html_unescape(&sub[start..end]))
                    .trim()
                    .to_owned();
                (!txt.is_empty()).then_some(txt)
            })
            .unwrap_or_default();

        // Separate feedback section if present so it doesn't bleed into prompt/options
        let (body_chunk, feedback) = if let Some(fb_pos) = chunk.find("d2l-question-feedback-text")
        {
            let fb = extract_first_html_block(&chunk[fb_pos..]);
            (&chunk[..fb_pos], fb)
        } else {
            (*chunk, None)
        };

        // First <d2l-html-block> is the rich HTML question prompt (may contain tables, images, code)
        let prompt_html = extract_first_html_block_raw(body_chunk).unwrap_or_default();
        let mut prompt = strip_html_plain(&prompt_html).trim().to_owned();
        let mut prompt_doc = parse_rich_prompt(&prompt_html);

        // 1. Parse Multiple-Choice / Multi-Select option rows (d2l-qc-controls-container)
        let mut options = Vec::new();
        if body_chunk.contains("d2l-qc-controls-container") {
            for tr in answer_rows(body_chunk) {
                if !tr.contains("d2l-qc-controls-container") {
                    continue;
                }
                let selected = tr.contains("alt=\"Selected\"")
                    || tr.contains("alt='Selected'")
                    || tr.contains("radioChecked")
                    || (tr.contains("check-box.svg")
                        && !tr.contains("unchecked")
                        && !tr.contains("Not Selected"));
                let is_multi = tr.contains("check-box");
                let correct_mark = response_mark(tr);
                let is_expected = tr.contains("infRight");
                let (label, label_doc) = option_content(tr);
                if !label.is_empty() || label_doc.is_some() {
                    options.push(QuizResultOption {
                        label_doc,
                        label,
                        selected,
                        is_multi,
                        correct_mark,
                        is_expected,
                    });
                }
            }
        }

        // 2. Parse Matching, Ordering, Fill-in-the-Blank, and Short-Answer/Written questions
        let mut matches = Vec::new();
        let mut blanks = Vec::new();
        let mut order_items = Vec::new();
        let mut answers = Vec::new();
        if options.is_empty() {
            if body_chunk.contains("ds_d") || body_chunk.contains("ds_c") {
                let choices = numbered_choices(body_chunk);
                if !choices.is_empty() {
                    for row in answer_rows(body_chunk) {
                        let Some(number) = written_answers(row).next() else {
                            continue;
                        };
                        let Some(prompt) = extract_first_html_block(row) else {
                            continue;
                        };
                        matches.push(QuizResultMatch {
                            choice_label: choices.get(&number).cloned().unwrap_or_default(),
                            choice_num: if number.is_empty() {
                                "Unanswered".into()
                            } else {
                                number
                            },
                            prompt,
                            correct: response_mark(row),
                        });
                    }
                }
                // Ordering questions use `<table class="d_t">` rows with `ds_d` (user rank) or `_____`
                // (unanswered), optional `ds_c` (expected rank), and `<d2l-html-block>` (statement text).
                if matches.is_empty() && body_chunk.contains("class=\"d_t\"") {
                    let table_chunk = body_chunk
                        .split_once("class=\"d_t\"")
                        .map(|(_, rest)| rest)
                        .unwrap_or(body_chunk);
                    for row in answer_rows(table_chunk) {
                        let user_rank_opt = written_answers(row).next();
                        let expected_opt = extract_expected_span(row);
                        if user_rank_opt.is_none() && expected_opt.is_none() {
                            continue;
                        }
                        let Some(label) = extract_first_html_block(row) else {
                            continue;
                        };
                        let user_rank = user_rank_opt.unwrap_or_default();
                        let correct = response_mark(row);
                        let expected_rank = expected_opt.or_else(|| {
                            (correct == Some(true) && !user_rank.is_empty())
                                .then(|| user_rank.clone())
                        });
                        order_items.push(QuizResultOrderItem {
                            label,
                            user_rank,
                            expected_rank,
                            correct,
                        });
                    }
                }
            }
            if matches.is_empty() && order_items.is_empty() {
                let parsed_blanks = parse_blank_slots(body_chunk);
                let has_fib_metadata = parsed_blanks.iter().any(|b| {
                    b.expected.is_some() || b.correct.is_some() || b.user_answer.is_empty()
                }) || parsed_blanks.len() > 1;
                if has_fib_metadata {
                    answers.extend(
                        parsed_blanks
                            .iter()
                            .filter(|b| !b.user_answer.is_empty())
                            .map(|b| b.user_answer.clone()),
                    );
                    blanks = parsed_blanks;
                } else {
                    answers.extend(written_answers(body_chunk).filter(|s| !s.is_empty()));
                }
                // Always stitch multi-block non-MCQ prompts (e.g., intro + code/expression block
                // or fill-in-the-blank segments), including any trailing blank after the last block.
                let blocks = extract_all_html_blocks_with_offsets(body_chunk);
                if blocks.len() > 1 || (!blanks.is_empty() && !blocks.is_empty()) {
                    let mut combined = String::new();
                    let mut blank_num = 0usize;
                    for (bi, (start, _end, blk)) in blocks.iter().enumerate() {
                        if bi > 0 {
                            let prev_end = blocks[bi - 1].1;
                            let gap = &body_chunk[prev_end..*start];
                            let gap_has_blank = !blanks.is_empty()
                                && (gap.contains("ds_d") || gap.contains("____"));
                            if gap_has_blank {
                                blank_num += 1;
                                combined.push_str(&format!(" <strong>[{blank_num}]</strong> "));
                            } else {
                                combined.push('\n');
                            }
                        }
                        combined.push_str(blk);
                    }
                    // Append trailing blank markers (e.g. `p = [1] k = [2]` where Blank 2 sits
                    // after the final `<d2l-html-block>`).
                    if blank_num > 0
                        && blank_num < blanks.len()
                        && let Some(&(_, last_end, _)) = blocks.last()
                    {
                        let tail = &body_chunk[last_end..];
                        if tail.contains("ds_d") || tail.contains("____") {
                            while blank_num < blanks.len() {
                                blank_num += 1;
                                combined.push_str(&format!(" <strong>[{blank_num}]</strong>"));
                            }
                        }
                    }
                    prompt = strip_html_plain(&combined).trim().to_owned();
                    prompt_doc = parse_rich_prompt(&combined);
                }
            }
        }

        // Compute question-level correctness from score first (e.g. "3 / 4 points" -> partial/false, "6 / 6" -> true)
        let correct = if let Some((earned_s, total_s)) = score.split_once('/') {
            let earned = earned_s.trim().parse::<f32>().ok();
            let possible = total_s
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<f32>().ok());
            match (earned, possible) {
                (Some(e), Some(p)) if p > 0.0 => Some((e - p).abs() < 0.001),
                _ => None,
            }
        } else if body_chunk.contains("Incorrect Response") || body_chunk.contains("infIncorrect") {
            Some(false)
        } else if body_chunk.contains("Correct Response") || body_chunk.contains("tier1:check") {
            Some(true)
        } else if options.iter().any(|o| o.is_expected) {
            // Unanswered MCQ where Brightspace shows the expected answer (`infRight`) without
            // an `infIncorrect` icon on any selected option.
            let all_expected_picked = options.iter().all(|o| {
                if o.is_expected {
                    o.selected
                } else {
                    !o.selected
                }
            });
            Some(all_expected_picked)
        } else if !blanks.is_empty() && blanks.iter().any(|b| b.expected.is_some()) {
            let all_ok = blanks.iter().all(|b| b.correct == Some(true));
            Some(all_ok)
        } else if !order_items.is_empty() && order_items.iter().any(|o| o.expected_rank.is_some()) {
            let all_ok = order_items.iter().all(|o| o.correct == Some(true));
            Some(all_ok)
        } else {
            None
        };

        if !prompt.is_empty()
            || !score.is_empty()
            || !options.is_empty()
            || !matches.is_empty()
            || !blanks.is_empty()
            || !order_items.is_empty()
            || !answers.is_empty()
        {
            questions.push(QuizResultQuestion {
                number,
                score,
                prompt,
                prompt_doc,
                options,
                matches,
                blanks,
                order_items,
                answers,
                feedback,
                correct,
            });
        }
    }

    QuizAttemptResult {
        course_id,
        quiz_id,
        attempt_id,
        attempt_label,
        written,
        attempt_score,
        overall_grade,
        questions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiz_start_reuses_only_recent_forms() {
        let form = StartForm {
            fetched: std::time::Instant::now(),
            html: "start form".into(),
        };
        assert_eq!(form.clone().fresh().as_deref(), Some("start form"));
        let expired = StartForm {
            fetched: form.fetched - std::time::Duration::from_secs(61),
            ..form
        };
        assert!(expired.fresh().is_none());
    }

    #[test]
    fn quiz_start_frame_requires_an_explicit_attempt_target() {
        assert_eq!(extract_goto_attempt_id("previous?ai=123"), None);
        assert_eq!(
            extract_goto_attempt_id("GoToAttemptQuizAuto(456, 1)"),
            Some(456)
        );
    }

    #[test]
    fn cached_quiz_details_require_a_matching_id() {
        let list = r#"{"Objects":[{"QuizId":1},{"QuizId":2,"Name":"Week 2"}]}"#;
        assert_eq!(cached_detail(list, 2).unwrap().name, "Week 2");
        assert!(cached_detail(list, 3).is_none());
        assert!(cached_detail("invalid", 2).is_none());
    }

    #[test]
    fn quiz_request_expires_before_connecting() {
        let client = Client::test_with_teaching_courses(&[]);
        let expired = std::time::Instant::now() - std::time::Duration::from_secs(1);
        let error = client.quiz_response("/d2l/", expired).unwrap_err();
        assert!(error.to_string().contains("timed out"));
    }

    #[test]
    fn parses_brightspace_quiz_questions_and_options() {
        let sample = r#"
            <input type="hidden" name="d2l_referrer" value="tok123" />
            <div class="d2l-quiz-question-header-row">
                <h2><strong>Question 1</strong> <span>(4 points)</span></h2>
                <div class="d2l-quiz-question-autosave-is-saved"><input type="hidden" value="False" /></div>
                <div class="d2l-quiz-question-object-id"><input type="hidden" value="638306" /></div>
                <d2l-html-block html="&lt;p>What is Big O of stack push?&lt;/p>"></d2l-html-block>
                <fieldset>
                    <input type="radio" name="tAtom1_1" value="o1" checked="checked" />
                    <d2l-html-block html="&lt;p>O(1)&lt;/p>"></d2l-html-block>
                    <input type="radio" name="tAtom1_1" value="o2" />
                    <d2l-html-block html="&lt;p>O(n)&lt;/p>"></d2l-html-block>
                </fieldset>
            </div>
        "#;
        let data = parse_quiz_page_html(sample, 10, 20, 30, 1);
        assert_eq!(data.xsrf_token, "tok123");
        assert_eq!(data.questions.len(), 1);
        let q = &data.questions[0];
        assert_eq!(q.points, "4 points");
        assert_eq!(q.prompt, "What is Big O of stack push?");
        assert_eq!(q.options.len(), 2);
        assert_eq!(q.options[0].label, "O(1)");
        assert_eq!(q.selected_values, vec!["o1"]);
        assert!(q.is_answered());
    }

    #[test]
    fn extracts_brightspace_hit_code_seed() {
        let escaped = r#"D2L.OR["__gctl_1"]["0"]="{\"_type\":\"func\",\"N\":\"D2L.LP.Web.Authentication.Xsrf.Init\",\"P\":[\"d2l_referrer\",\"abc123\",-1597558589]}";"#;
        assert_eq!(extract_hit_code_seed(escaped), "-1597558589");
        let positive = r#"Xsrf.Init","P":["d2l_referrer","abc123",424242]"#;
        assert_eq!(extract_hit_code_seed(positive), "424242");
        let hit = next_hit_code("-1597558589");
        assert!(hit.starts_with("-1597558589"));
        assert!(hit.len() > "-1597558589".len());
    }

    #[test]
    fn parses_quiz_submissions_and_attempt_results() {
        let subs = r#"
            <table class="d2l-table">
              <tr>
                <td><a href="/d2l/lms/quizzing/user/quiz_submissions_attempt.d2l?qi=454014&amp;ai=257389&amp;ou=818881">Attempt 1</a></td>
                <td><div class="dco d2l-grades-score"><label>50</label><label> / </label><label>50</label><label> - </label><label>100 %</label></div></td>
              </tr>
              <tr>
                <td><label><strong>Overall Grade</strong> (highest attempt):</label></td>
                <td><div class="dco d2l-grades-score"><label>50</label><label> / </label><label>50</label><label> - </label><label>100 %</label></div></td>
              </tr>
            </table>
        "#;
        let (attempts, overall) = parse_submissions_html(subs);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].attempt_id, 257389);
        assert_eq!(attempts[0].label, "Attempt 1");
        assert_eq!(attempts[0].score, "50/50  100%");
        assert_eq!(overall.as_deref(), Some("50/50  100%"));

        let res_html = r#"
            <label>Written 25 October 2024 10:47 AM</label>
            <label>Attempt 1 of Unlimited</label>
            <td><label>Attempt Score</label></td><td><div class="dco d2l-grades-score"><label>50</label><label> / </label><label>50</label><label> - </label><label>100 %</label></div></td>
            <div class="dco updated-submission-question-header">
              <td class="dlay_l"><label><strong>Question 1</strong></label></td>
              <td class="dlay_r"><label>5 / 5 points</label></td>
              <d2l-html-block html="Calculate 101 x 1000"></d2l-html-block>
              <label>___<span class="ds_d">101000</span>___</label>
              <d2l-icon icon="tier1:check" alt="Correct Response"></d2l-icon>
            </div>
        "#;
        let res = parse_attempt_result_html(res_html, 818881, 454014, 257389);
        assert_eq!(res.attempt_score, "50/50  100%");
        assert_eq!(res.questions.len(), 1);
        assert_eq!(res.questions[0].prompt, "Calculate 101 x 1000");
        assert_eq!(res.questions[0].answers, vec!["101000"]);
        assert_eq!(res.questions[0].correct, Some(true));
    }

    #[test]
    fn parses_retake_incorrect_summary_page_and_sidebar_slots() {
        let summary_html = r#"
            <h3>Retake Incorrect Questions Only</h3>
            <p>You can only answer questions that were answered incorrectly on previous attempts.</p>
            <div>Questions to answer &ndash; 1</div>
        "#;
        assert_eq!(parse_summary_retake_info(summary_html), (true, Some(1)));
        assert_eq!(
            parse_summary_retake_info("<h3>Attempts</h3><p>Allowed - 3</p>"),
            (false, None)
        );

        let retake_page_html = r#"
            <input type="hidden" name="d2l_referrer" value="tok_retake" />
            <div class="d2l-quiz-question-header-row">
                <h2><strong>Question 15</strong> <span>(2 points)</span> <span>Retake question</span></h2>
                <div class="d2l-quiz-question-autosave-is-saved"><input type="hidden" value="True" /></div>
                <div class="d2l-quiz-question-object-id"><input type="hidden" value="99915" /></div>
                <d2l-html-block html="&lt;p>The nested loop in Question 12 is run with n = 3. How many lines does it print?&lt;/p>"></d2l-html-block>
                <fieldset>
                    <input type="radio" name="tAtom15_1" value="o27" checked="checked" />
                    <d2l-html-block html="&lt;p>27&lt;/p>"></d2l-html-block>
                    <input type="radio" name="tAtom15_1" value="o9" />
                    <d2l-html-block html="&lt;p>9&lt;/p>"></d2l-html-block>
                </fieldset>
            </div>
        "#;
        let data = parse_quiz_page_html(retake_page_html, 10, 20, 30, 1);
        assert!(data.retake_incorrect_only);
        assert_eq!(data.questions.len(), 1);
        assert_eq!(data.questions[0].number, 15);
        assert_eq!(data.questions[0].points, "2 points");
        assert!(data.questions[0].is_retake);
        assert!(data.questions[0].saved);

        let mut info_html = String::from("<script>var x = 999;</script><h2>Page 1:</h2><ul>");
        for n in 1..=30 {
            if n == 15 {
                info_html.push_str(&format!(
                    "<li><a href=\"#q15\">{n}</a><d2l-icon icon=\"tier1:check\"></d2l-icon></li>"
                ));
            } else {
                info_html.push_str(&format!(
                    "<li><span>{n}</span><d2l-icon icon=\"tier1:lock-closed\"></d2l-icon></li>"
                ));
            }
        }
        info_html.push_str("</ul>");

        let slots = parse_info_page_slots(&info_html, 1, &data.questions);
        assert_eq!(slots.len(), 30);
        assert_eq!(
            slots[0],
            QuizNavSlot {
                number: 1,
                question_ix: None
            }
        );
        assert_eq!(
            slots[14],
            QuizNavSlot {
                number: 15,
                question_ix: Some(0)
            }
        );
        assert_eq!(
            slots[29],
            QuizNavSlot {
                number: 30,
                question_ix: None
            }
        );
        assert_eq!(slots.iter().filter(|s| s.question_ix.is_none()).count(), 29);
    }
}

#[test]
fn independent_answer_controls() {
    let data = parse_quiz_page_html(
        r#"<div class="d2l-quiz-question-header-row"><h2>Question 1</h2>
 <input type="text" name="tAtom1" value="one"><input type="text" name="tAtom2" value="two">
 <select name="tAtom3" aria-label="Match"><option value="">Choose</option><option selected value="b">Beta</option></select></div>"#,
        1,
        2,
        3,
        1,
    );
    let q = &data.questions[0];
    assert_eq!(
        q.inputs
            .iter()
            .map(|f| f.value.as_str())
            .collect::<Vec<_>>(),
        ["one", "two", "b"]
    );
    assert_eq!(q.inputs[2].choices[1].1, "Beta");
    assert!(q.is_answered());
}

#[test]
fn answer_controls_parse_single_quotes_and_ignore_data_attributes() {
    let tag = "<select data-name='other' name='tAtom7'>";
    assert_eq!(extract_attr(tag, "name"), Some("tAtom7"));
    assert_eq!(
        answer_label("<label for='item1'>Stack</label>", " id='item1'", 0),
        "Stack"
    );
}

// Only adjacent edits to the same question can supersede one another. Page
// transitions and final submission are FIFO barriers, even during a slow save.
type Write = (Option<(u64, usize)>, Box<dyn FnOnce() + Send>);
#[derive(Default)]
pub(crate) struct Writes(Option<std::sync::mpsc::Sender<Write>>);
impl Writes {
    pub fn push(&mut self, key: Option<(u64, usize)>, task: impl FnOnce() + Send + 'static) {
        let mut item: Write = (key, Box::new(task));
        loop {
            let tx = self.0.get_or_insert_with(|| {
                let (tx, rx) = std::sync::mpsc::channel::<Write>();
                std::thread::spawn(move || {
                    let mut next = None;
                    while let Some((key, mut run)) = next.take().or_else(|| rx.recv().ok()) {
                        if key.is_some() {
                            while let Ok(item) =
                                rx.recv_timeout(std::time::Duration::from_millis(300))
                            {
                                if key != item.0 {
                                    next = Some(item);
                                    break;
                                }
                                run = item.1;
                            }
                        }
                        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(run)).is_err() {
                            eprintln!("Quiz write panicked");
                        }
                    }
                });
                tx
            });
            match tx.send(item) {
                Ok(()) => break,
                Err(e) => {
                    item = e.0;
                    self.0 = None;
                }
            }
        }
    }
}

#[test]
fn quiz_edits_coalesce_in_order_before_submission() {
    let mut writes = Writes::default();
    let (tx, rx) = std::sync::mpsc::channel();
    let (start, wait) = std::sync::mpsc::channel();
    writes.push(None, move || wait.recv().unwrap());
    for (key, value) in [
        (Some((1, 2)), 1),
        (Some((1, 2)), 2),
        (Some((1, 3)), 3),
        (None, 4),
    ] {
        let tx = tx.clone();
        writes.push(key, move || tx.send(value).unwrap());
    }
    drop(tx);
    start.send(()).unwrap();
    assert_eq!(rx.iter().collect::<Vec<_>>(), [2, 3, 4]);
}

#[test]
fn quiz_writes_recovers_after_task_panic() {
    let mut writes = Writes::default();
    let (tx, rx) = std::sync::mpsc::channel();
    writes.push(None, || panic!("simulated quiz writer panic"));
    writes.push(None, move || {
        let _ = tx.send(7);
    });
    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_secs(2)).unwrap(),
        7
    );
}

#[test]
fn utf8_multibyte_boundaries_do_not_panic_quiz_parsers() {
    let filler = "—’é∑".repeat(400);
    let seed_html = format!("D2L.LP.Web.Authentication.Xsrf.Init{filler}");
    let _ = extract_hit_code_seed(&seed_html);

    let page_html = format!(
        r#"<div class="d2l-quiz-question-header-row">{filler}
        <input name="d2l-quiz-question-object-id" value="1" />{filler}
        <input name="d2l-quiz-question-autosave-tid" value="2" />{filler}
        <input name="d2l-quiz-question-autosave-tvid" value="3" />{filler}
        <input name="d2l-quiz-question-autosave-is-saved" value="true" />{filler}
        <d2l-html-block html="&lt;p&gt;Prompt — café&lt;/p&gt;"></d2l-html-block>
        <fieldset></fieldset></div>"#
    );
    let parsed = parse_quiz_page_html(&page_html, 1, 1, 1, 1);
    assert_eq!(parsed.questions.len(), 1);

    let result_html = format!(
        r#"<div class="d2l-quiz-question-number">Question 1 {filler}
        <d2l-icon icon="tier1:check-circle"></d2l-icon>{filler}</div>"#
    );
    let _ = parse_attempt_result_html(&result_html, 1, 1, 1);
}

#[test]
fn matching_inputs_and_review_keep_the_numbered_choice_with_its_prompt() {
    let choices = r#"<tr><td><label class="choice"><strong>2.</strong></label></td>
        <td><d2l-html-block html="A long second choice"></d2l-html-block></td></tr>"#;
    let page = parse_quiz_page_html(
        &format!(
            r#"<div class="d2l-quiz-question-header-row">Question 1
        <d2l-html-block html="Match the pairs"></d2l-html-block>
        <table><tr><td><select name="tAtom7"><option value="b" selected>2</option></select></td>
        <td><d2l-html-block html="Prompt A"></d2l-html-block></td></tr>{choices}</table></div>"#
        ),
        1,
        2,
        3,
        1,
    );
    let field = &page.questions[0].inputs[0];
    assert_eq!(field.label, "Prompt A");
    assert_eq!(
        field.choices[0],
        ("b".into(), "2  A long second choice".into())
    );
    assert_eq!(field.value, "b");
    let result = parse_attempt_result_html(
        &format!(
            r#"<div class="updated-submission-question-header">
        <d2l-html-block html="Match the pairs"></d2l-html-block>
        <table><tr><td><span class='answer ds_d'>2</span></td>
        <td><d2l-html-block html="Prompt A"></d2l-html-block></td></tr>{choices}</table></div>"#
        ),
        1,
        2,
        3,
    );
    let pair = &result.questions[0].matches[0];
    assert_eq!(pair.prompt, "Prompt A");
    assert_eq!(pair.choice_label, "A long second choice");
    assert_eq!(pair.correct, None);
}

#[test]
fn review_preserves_code_and_image_only_options() {
    let result = parse_attempt_result_html(
        r#"
        <div class="updated-submission-question-header">Question 1
        <d2l-html-block html="Choose"></d2l-html-block>
        <tr><td class="d2l-qc-controls-container"><img alt="Selected">
        <d2l-html-block html="&lt;pre&gt;SELECT 1;&lt;/pre&gt;"></d2l-html-block></td></tr>
        <tr><td class="d2l-qc-controls-container"><img alt="Not Selected">
        <d2l-html-block html="&lt;img src='/content/diagram.png'&gt;"></d2l-html-block></td></tr></div>"#,
        1,
        2,
        3,
    );
    let opts = &result.questions[0].options;
    assert_eq!(opts.len(), 2);
    assert!(opts[0].selected && !opts[1].selected);
    assert!(matches!(
        opts[0].label_doc.as_ref().unwrap().blocks[0],
        crate::reader::Block::Code(_)
    ));
    assert!(matches!(
        opts[1].label_doc.as_ref().unwrap().blocks[0],
        crate::reader::Block::Image { .. }
    ));
}

#[test]
fn parses_quiz_time_limits_and_attempt_timers() {
    // Enforced and clock-shown (recommended) time limits are both recognized; unlimited is not.
    let enforced = QuizTimeLimit {
        is_enforced: true,
        show_clock: false,
        time_limit_value: 60,
    };
    let recommended_clock = QuizTimeLimit {
        is_enforced: false,
        show_clock: true,
        time_limit_value: 45,
    };
    let unlimited = QuizTimeLimit {
        is_enforced: false,
        show_clock: false,
        time_limit_value: 120,
    };
    assert_eq!(enforced.effective_minutes(), Some(60));
    assert_eq!(recommended_clock.effective_minutes(), Some(45));
    assert_eq!(unlimited.effective_minutes(), None);

    // Summary HTML time limit parsing (including Special Access overrides and Unlimited).
    assert_eq!(
        parse_summary_time_limit_minutes("<div>Time Allowed: 1:00:00</div>"),
        Some(60)
    );
    assert_eq!(
        parse_summary_time_limit_minutes("<div>Time Allowed &ndash; 0:45:00</div>"),
        Some(45)
    );
    assert_eq!(
        parse_summary_time_limit_minutes("<p>Time Limit: 1 hour 30 minutes</p>"),
        Some(90)
    );
    assert_eq!(
        parse_summary_time_limit_minutes("<p>Time Allowed: Unlimited</p>"),
        None
    );

    // Attempt info/iframe HTML timer parsing: plain text, exceeded, and embedded JSON/attributes.
    assert_eq!(
        parse_attempt_timer(
            "<div><span>Time Limit:</span> 1:00:00</div><div><span>Time Left:</span> 0:42:15</div>"
        ),
        (Some(42 * 60 + 15), Some(60))
    );
    assert_eq!(
        parse_attempt_timer("<div>Time Limit: 30 minutes</div><div>Time Exceeded: 0:02:10</div>"),
        (Some(-(2 * 60 + 10)), Some(30))
    );
    assert_eq!(
        parse_attempt_timer(
            r#"<d2l-quiz-timer time-left="1845"></d2l-quiz-timer><div>Time Limit: 45 min</div>"#
        ),
        (Some(1845), Some(45))
    );
    assert_eq!(
        parse_attempt_timer(r#"<script>var cfg = {"TimeRemaining": 3590};</script>"#),
        (Some(3590), None)
    );
    assert_eq!(
        parse_attempt_timer("<div>No timer on this quiz</div>"),
        (None, None)
    );
}

#[test]
fn parses_fill_in_the_blank_with_d2l_html_blocks_inside_fieldset() {
    let html = r#"
        <div class="d2l-quiz-question-header-row">
            <h2><strong>Question 1</strong> <span>(8 points)</span></h2>
            <div class="d2l-quiz-question-object-id"><input type="hidden" value="101" /></div>
        </div>
        <fieldset>
            <legend class="d2l-offscreen">Question 1</legend>
            <d2l-html-block inline html="&lt;p&gt;Fill in the following blanks: (For O(n) write n, for O(n&lt;sup&gt;2&lt;/sup&gt;) write n2, for O(n&lt;sup&gt;3&lt;/sup&gt;) write n3).&lt;/p&gt;&lt;p&gt;The worst-case time complexity of the insertTail operation in a singly-linked list with a tail reference is &lt;/p&gt;"></d2l-html-block>
            <input type="text" id="z_1" name="tAtom1_1" value="" title="" />
            <d2l-button-icon text="Check Spelling"></d2l-button-icon>
            <d2l-html-block inline html=".&lt;br/&gt;The worst-case time complexity of the deleteBefore operation in a doubly-linked list is "></d2l-html-block>
            <input type="text" id="z_2" name="tAtom1_2" value="" title="" />
            <d2l-button-icon text="Check Spelling"></d2l-button-icon>
            <d2l-html-block inline html="."></d2l-html-block>
        </fieldset>
    "#;
    let data = parse_quiz_page_html(html, 10, 20, 30, 1);
    assert_eq!(data.questions.len(), 1);
    let q = &data.questions[0];
    assert_eq!(q.kind, QuestionKind::TextInput);
    assert_eq!(q.inputs.len(), 2);
    assert_eq!(q.segments.len(), 4);
    assert!(q.prompt.contains("insertTail"));
    assert!(q.prompt.contains("deleteBefore"));
    match &q.segments[0] {
        PromptSegment::Html { text, doc } => {
            assert!(text.contains("insertTail"));
            let rendered = doc.as_ref().unwrap().to_markdown();
            assert!(rendered.contains("O(n²)"), "got: {rendered}");
            assert!(rendered.contains("O(n³)"), "got: {rendered}");
        }
        other => panic!("expected first Html segment, got {other:?}"),
    }
    match &q.segments[1] {
        PromptSegment::Blank { index, suffix } => {
            assert_eq!(*index, 0);
            assert_eq!(suffix, ".");
        }
        other => panic!("expected Blank 0, got {other:?}"),
    }
    match &q.segments[2] {
        PromptSegment::Html { text, .. } => {
            assert!(text.starts_with("The worst-case time complexity of the deleteBefore"));
        }
        other => panic!("expected second Html segment, got {other:?}"),
    }
    match &q.segments[3] {
        PromptSegment::Blank { index, suffix } => {
            assert_eq!(*index, 1);
            assert_eq!(suffix, ".");
        }
        other => panic!("expected Blank 1, got {other:?}"),
    }
}

#[test]
fn parses_fill_in_the_blank_with_raw_html_and_strips_chrome() {
    let html = r#"
        <div class="d2l-quiz-question-header-row">
            <h2><strong>Question 1</strong> <span>(8 points)</span></h2>
        </div>
        <fieldset>
            <legend class="d2l-offscreen">Question 1</legend>
            <div class="dco"><div class="dco_c">
                The complexity of insertTail is
                <label class="d2l-offscreen" for="z_a">Blank # 1</label>
                <input type="text" id="z_a" name="tAtom9_1" value="1" />
                <a class="d2l-imagelink" title="Check Spelling" href="javascript:void(0);"><span class="d2l-offscreen">Check Spelling</span></a>
                .<br/>
                The complexity of deleteBefore is
                <label for="z_b">Blank 2:</label>
                <input type="text" id="z_b" name="tAtom9_2" value="1" />
                .
            </div></div>
        </fieldset>
        <div class="page-footer"><button>Next Page</button></div>
    "#;
    let data = parse_quiz_page_html(html, 10, 20, 30, 1);
    let q = &data.questions[0];
    assert_eq!(q.kind, QuestionKind::TextInput);
    assert_eq!(q.inputs.len(), 2);
    assert!(q.is_answered());
    assert_eq!(q.segments.len(), 4);
    assert!(!q.prompt.contains("Check Spelling"));
    assert!(!q.prompt.contains("Next Page"));
    assert!(!q.prompt.contains("Blank # 1"));
    assert!(q.prompt.contains("insertTail"));
    assert!(q.prompt.contains("deleteBefore"));
}

#[test]
fn parses_fill_in_the_blank_attempt_result_full_prompt() {
    let res_html = r#"
        <div class="dco updated-submission-question-header">
          <td class="dlay_l"><label><strong>Question 1</strong></label></td>
          <td class="dlay_r"><label>8 / 8 points</label></td>
          <d2l-html-block html="Complexity of insertTail is "></d2l-html-block>
          <label>___<span class="ds_d">1</span>___</label>
          <d2l-html-block html=". Complexity of deleteBefore is "></d2l-html-block>
          <label>___<span class="ds_d">1</span>___</label>
          <d2l-html-block html="."></d2l-html-block>
        </div>
    "#;
    let res = parse_attempt_result_html(res_html, 1, 2, 3);
    assert_eq!(res.questions.len(), 1);
    assert!(res.questions[0].prompt.contains("insertTail"));
    assert!(res.questions[0].prompt.contains("deleteBefore"));
    assert_eq!(res.questions[0].answers, vec!["1", "1"]);
}

#[test]
fn parses_and_reorders_ordering_questions_without_affecting_matching() {
    let ordering_html = r#"
        <div class="d2l-quiz-question-header-row">
            <h2><strong>Question 10</strong> <span>(12 points)</span></h2>
            <d2l-html-block html="&lt;p&gt;Rearrange the statements in the code below the factorial recursive program.&lt;/p&gt;"></d2l-html-block>
            <fieldset>
                <table>
                    <tr>
                        <td><select name="tAtom10_1"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option><option value="5">5</option></select></td>
                        <td><d2l-html-block html="if (num == 0){"></d2l-html-block></td>
                    </tr>
                    <tr>
                        <td><select name="tAtom10_2"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option><option value="5">5</option></select></td>
                        <td><d2l-html-block html="return 1;"></d2l-html-block></td>
                    </tr>
                    <tr>
                        <td><select name="tAtom10_3"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option><option value="5">5</option></select></td>
                        <td><d2l-html-block html="return num * factorial(num-1); }"></d2l-html-block></td>
                    </tr>
                    <tr>
                        <td><select name="tAtom10_4"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option><option value="5">5</option></select></td>
                        <td><d2l-html-block html="public int factorial(int num){"></d2l-html-block></td>
                    </tr>
                    <tr>
                        <td><select name="tAtom10_5"><option value="" selected>--</option><option value="1">1</option><option value="2">2</option><option value="3">3</option><option value="4">4</option><option value="5">5</option></select></td>
                        <td><d2l-html-block html="}"></d2l-html-block></td>
                    </tr>
                </table>
            </fieldset>
        </div>
    "#;
    let mut page = parse_quiz_page_html(ordering_html, 1, 2, 3, 1);
    assert_eq!(page.questions.len(), 1);
    let q = &mut page.questions[0];
    assert_eq!(q.kind, QuestionKind::Ordering);
    assert_eq!(q.inputs.len(), 5);
    assert!(!q.is_answered());
    assert!(q.assign_rank(3, 1));
    assert_eq!(q.display_order(), [3, 0, 1, 2, 4]);
    assert!(!q.assign_rank(3, 1));
    assert!(q.is_answered());
    // Verify each Brightspace <select> field receives its exact 1-based rank.
    assert_eq!(q.inputs[3].value, "1");
    assert_eq!(q.inputs[0].value, "2");
    assert_eq!(q.inputs[1].value, "3");
    assert_eq!(q.inputs[2].value, "4");
    assert_eq!(q.inputs[4].value, "5");

    // Reloading with saved ranks restores the assigned ranks.
    let saved_html = r#"
        <div class="d2l-quiz-question-header-row">
            <h2><strong>Question 10</strong></h2>
            <d2l-html-block html="Order"></d2l-html-block>
            <table>
                <tr><td><select name="tAtom1"><option value="1">1</option><option value="2" selected>2</option></select></td><td><d2l-html-block html="Second"></d2l-html-block></td></tr>
                <tr><td><select name="tAtom2"><option value="1" selected>1</option><option value="2">2</option></select></td><td><d2l-html-block html="First"></d2l-html-block></td></tr>
            </table>
        </div>
    "#;
    let reloaded = parse_quiz_page_html(saved_html, 1, 2, 3, 1);
    let rq = &reloaded.questions[0];
    assert_eq!(rq.kind, QuestionKind::Ordering);
    assert_eq!((rq.rank(0), rq.rank(1)), (Some(2), Some(1)));
    let mut swapped = rq.clone();
    assert!(swapped.assign_rank(0, 1));
    assert_eq!((swapped.rank(0), swapped.rank(1)), (Some(1), Some(2)));
    assert!(rq.is_answered());
}

#[test]
fn quiz_labels_preserve_scripts() {
    for (raw, expected) in [
        ("O(2&lt;sup&gt;n&lt;/sup&gt;)", "O(2ⁿ)"),
        ("O(n&lt;SUP&gt;6&lt;/SUP&gt;)", "O(n⁶)"),
        ("a&lt;sub&gt;i+1&lt;/sub&gt;", "aᵢ₊₁"),
        (
            "x&lt;span style='vertical-align: super'&gt;4&lt;/span&gt;",
            "x⁴",
        ),
        ("b&lt;sub&gt;XYZ&lt;/sub&gt;", "b_(XYZ)"),
    ] {
        let html = format!(r#"<d2l-html-block html="{raw}"></d2l-html-block>"#);
        let (label, doc) = option_content(&html);
        assert_eq!(label, expected);
        assert_eq!(doc.unwrap().to_markdown(), expected);
    }
}

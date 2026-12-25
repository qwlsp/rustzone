//! Lecturer authoring with local recovery and real LearningZone publishing.
use crate::{RustZone, cache};
use rune::TextEdit;
use serde::{Deserialize, Serialize};

pub fn is_teaching_role(role: &str) -> bool {
    // LIS roles may be URNs or URLs. Match role components, not substrings
    // ("Student Instructor Preview" must not grant teaching access).
    let role = role
        .rsplit(['/', '#', ':'])
        .next()
        .unwrap_or(role)
        .to_ascii_lowercase();
    matches!(
        role.as_str(),
        "instructor"
            | "lecturer"
            | "teacher"
            | "teachingassistant"
            | "teaching assistant"
            | "course instructor"
            | "course leader"
    )
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Lesson,
    Module,
    Quiz,
    Assignment,
    Announcement,
}

impl Kind {
    pub const ALL: [Self; 5] = [
        Self::Lesson,
        Self::Module,
        Self::Quiz,
        Self::Assignment,
        Self::Announcement,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Lesson => "Lesson",
            Self::Module => "Module",
            Self::Quiz => "Quiz",
            Self::Assignment => "Assignment",
            Self::Announcement => "Announcement",
        }
    }
    pub fn prompt(self) -> &'static str {
        match self {
            Self::Module => "Describe this module…",
            Self::Lesson => "Write learning objectives, lesson content, examples, and resources…",
            Self::Quiz => "Instructions students will see before starting the quiz…",
            Self::Assignment => "Describe the task, submission requirements, and marking criteria…",
            Self::Announcement => "Write an announcement for your students…",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Question {
    pub text: String,
    pub answers: Vec<String>,
    pub correct: usize,
    pub points: f64,
    #[serde(default)]
    pub kind: crate::author_quiz::QuestionType,
    #[serde(default)]
    pub info: serde_json::Value,
    #[serde(default)]
    pub hint: String,
    #[serde(default)]
    pub feedback: String,
    #[serde(default)]
    pub bonus: bool,
    #[serde(default)]
    pub mandatory: bool,
    #[serde(default)]
    pub editor: Option<crate::author_quiz::EditorSnapshot>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Draft {
    pub kind: Kind,
    pub title: String,
    pub body: String,
    pub due: String,
    pub points: String,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub module_id: Option<u64>,
    #[serde(default)]
    pub remote_id: Option<u64>,
    #[serde(default)]
    pub remote_url: Option<String>,
    #[serde(default)]
    pub quiz: crate::author_quiz::QuizSnapshot,
    #[serde(default)]
    pub resources: Vec<std::path::PathBuf>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ContentMode {
    #[default]
    Browse,
    Upload,
    Create,
    Manage,
}

#[derive(Default)]
pub struct Studio {
    pub manage: crate::lecturer_manage::Management,
    pub content_mode: ContentMode,
    pub content_add_open: bool,
    pub content_add_selected: usize,
    pub teach_menu_open: bool,
    pub teach_menu_selected: usize,
    pub active_dropdown: Option<&'static str>,
    pub content_files: Vec<crate::lecturer_files::ContentFile>,
    pub content_upload_module: Option<u64>,
    pub content_upload_back: ContentMode,
    pub content_upload_hidden: bool,
    pub course_id: u64,
    pub loading_drafts: bool,
    pub drafts: Vec<Draft>,
    pub selected: Option<usize>,
    pub kind: Kind,
    pub title: TextEdit,
    pub body: TextEdit,
    pub due: TextEdit,
    pub points: TextEdit,
    pub hidden: bool,
    pub error: Option<String>,
    pub loaded: bool,
    pub show_drafts: bool,
    pub show_modules: bool,
    pub module_id: Option<u64>,
    pub questions: Vec<Question>,
    pub quiz: crate::author_quiz::QuizWorkspace,
    pub publishing: bool,
    pub receipt: Option<crate::lecturer_api::Published>,
    pub resources: Vec<std::path::PathBuf>,
    pub attachment_hover: bool,
}

impl Studio {
    pub fn draft(&self) -> Draft {
        Draft {
            kind: self.kind,
            title: self.title.text.trim().into(),
            body: self.body.text.clone(),
            due: self.due.text.trim().into(),
            points: self.points.text.trim().into(),
            hidden: self.hidden,
            questions: self.questions.clone(),
            module_id: self.module_id,
            remote_id: self.receipt.as_ref().map(|r| r.id),
            remote_url: self.receipt.as_ref().map(|r| r.url.clone()),
            quiz: self.quiz.snapshot(),
            resources: self.resources.clone(),
        }
    }
    pub fn dirty(&self) -> bool {
        let d = self.draft();
        match self.selected.and_then(|i| self.drafts.get(i)) {
            Some(saved) => {
                saved.kind != d.kind
                    || saved.title != d.title
                    || saved.body != d.body
                    || saved.due != d.due
                    || saved.points != d.points
                    || saved.questions != d.questions
                    || saved.module_id != d.module_id
                    || saved.quiz != d.quiz
                    || saved.hidden != d.hidden
                    || saved.resources != d.resources
            }
            None => {
                !d.resources.is_empty()
                    || !d.title.is_empty()
                    || !d.body.is_empty()
                    || !d.due.is_empty()
                    || !d.points.is_empty()
                    || !d.questions.is_empty()
                    || d.quiz != crate::author_quiz::QuizSnapshot::default()
            }
        }
    }
    pub fn edit(&mut self, index: usize) {
        if self.publishing {
            return;
        }
        if self.dirty() {
            self.error = Some("Save your current draft before opening another.".into());
            return;
        }
        if let Some(d) = self.drafts.get(index) {
            self.selected = Some(index);
            self.kind = d.kind;
            self.resources = d.resources.clone();
            self.hidden = d.hidden;
            self.title = TextEdit::new(&d.title);
            self.body = TextEdit::new(&d.body);
            self.due = TextEdit::new(&d.due);
            self.points = TextEdit::new(&d.points);
            self.questions = d.questions.clone();
            self.quiz = crate::author_quiz::QuizWorkspace::from_snapshot(&d.quiz);
            if self.quiz.get("due_date").is_empty() && d.due.is_ascii() && d.due.len() >= 16 {
                self.quiz
                    .fields
                    .insert("due_date".into(), TextEdit::new(&d.due[..10]));
                self.quiz
                    .fields
                    .insert("due_time".into(), TextEdit::new(&d.due[11..16]));
            }
            self.module_id = d.module_id;
            self.receipt = d.remote_id.map(|id| crate::lecturer_api::Published {
                id,
                url: d.remote_url.clone().unwrap_or_default(),
                complete: true,
                message: format!("LearningZone item {id}. Manage this item in LearningZone."),
            });
            self.error = None;
        }
    }
    pub fn new_draft(&mut self) {
        if self.publishing {
            return;
        }
        if self.dirty() {
            self.error = Some("Save your current draft before starting another.".into());
            return;
        }
        self.selected = None;
        self.hidden = false;
        self.resources.clear();
        self.questions.clear();
        self.module_id = None;
        self.receipt = None;
        self.quiz = crate::author_quiz::QuizWorkspace::default();
        self.title = TextEdit::default();
        self.body = TextEdit::default();
        self.due = TextEdit::default();
        self.points = TextEdit::default();
        self.error = None;
    }
}

fn path(course_id: u64) -> std::path::PathBuf {
    cache::study_dir()
        .join("lecturer-drafts")
        .join(format!("{course_id}.json"))
}

impl RustZone {
    pub fn has_teaching_access(&self, course_id: u64) -> bool {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            return course_id == 101;
        }
        self.client
            .as_ref()
            .is_some_and(|c| c.is_lecturer(course_id))
    }
    pub fn publish_lecturer_item(&mut self) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            self.lecturer.error = Some("UI preview only: publishing is disabled.".into());
            return;
        }
        if self.lecturer.publishing || self.lecturer.receipt.is_some() {
            return;
        }
        let Some(client) = self
            .client
            .clone()
            .filter(|c| c.is_lecturer(self.lecturer.course_id))
        else {
            self.lecturer.error = Some("No teaching role was detected for this course.".into());
            return;
        };
        if !self.lecturer.loaded {
            self.lecturer.error = Some("Resolve the draft storage error before publishing.".into());
            return;
        }
        if self.lecturer.kind == Kind::Assignment
            && let Err(error) = self.apply_author_due()
        {
            self.lecturer.error = Some(error.to_string());
            return;
        }
        if self.lecturer.kind == Kind::Quiz {
            if self.commit_quiz_question().is_err() {
                return;
            }
            if let Err(e) = self.quiz_settings() {
                self.lecturer.error = Some(e.to_string());
                return;
            }
        }
        let draft = self.lecturer.draft();
        if let Err(e) = crate::lecturer_api::validate(&draft) {
            self.lecturer.error = Some(e.to_string());
            return;
        }
        self.save_lecturer_draft();
        if self.lecturer.error.is_some() {
            return;
        }
        self.lecturer.publishing = true;
        let course_id = self.lecturer.course_id;
        self.spawn_bulk(move |tx, waker| {
            cache::flush_writes();
            let result = cache::read_json::<Vec<Draft>>(&path(course_id))
                .filter(|saved| {
                    saved
                        .iter()
                        .any(|d| serde_json::to_value(d).ok() == serde_json::to_value(&draft).ok())
                })
                .ok_or_else(|| anyhow::anyhow!("Save the draft successfully before publishing."))
                .and_then(|_| client.publish_teaching_item(course_id, &draft))
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(crate::AppMsg::LecturerPublished { course_id, result });
            if let Some(w) = waker {
                w();
            }
        });
    }

    pub fn finish_lecturer_publish(
        &mut self,
        course_id: u64,
        result: Result<crate::lecturer_api::Published, String>,
    ) {
        if self.lecturer.course_id != course_id {
            return;
        }
        self.lecturer.publishing = false;
        match result {
            Ok(receipt) => {
                let message = receipt.message.clone();
                if receipt.complete {
                    let staging = cache::cache_dir().join("lecturer-attachments");
                    self.lecturer.resources.retain(|p| !p.starts_with(&staging));
                }
                self.lecturer.receipt = Some(receipt);
                self.save_lecturer_draft();
                self.push_toast(message);
                self.refresh_lecturer_course(course_id);
            }
            Err(error) => self.lecturer.error = Some(error),
        }
    }

    pub fn refresh_lecturer_course(&mut self, course_id: u64) {
        self.course_quizzes.remove(&course_id);
        self.bump_course_rev(None, course_id);
        self.fetch_course_quizzes(course_id);
        if let Some(client) = self.client.clone() {
            self.spawn_bg(move |tx, waker| {
                if let Ok(toc) = client.toc(course_id) {
                    let _ = tx.send_blocking(crate::AppMsg::ContentLoaded(
                        course_id,
                        std::sync::Arc::new(toc),
                    ));
                }
                if let Ok(news) = client.news(course_id) {
                    let _ = tx.send_blocking(crate::AppMsg::NewsLoaded(course_id, news));
                }
                let _ = tx.send_blocking(crate::AppMsg::DeadlinesLoaded(
                    course_id,
                    client.deadlines_batch(course_id, None),
                ));
                if let Some(w) = waker {
                    w();
                }
            });
        }
    }

    pub fn open_lecturer_studio(&mut self, course_id: u64) {
        if !self.has_teaching_access(course_id) {
            return;
        }
        if self.lecturer.publishing || self.lecturer.manage.loading {
            return;
        }
        if self.lecturer.loaded
            && self.lecturer.course_id != course_id
            && (self.lecturer.dirty() || self.lecturer.manage.dirty())
        {
            self.push_toast("Save or discard the open lecturer edits before switching courses");
            return;
        }
        if (!self.lecturer.loaded && !self.lecturer.loading_drafts)
            || self.lecturer.course_id != course_id
        {
            self.lecturer = Studio {
                loading_drafts: true,
                course_id,
                ..Default::default()
            };
            self.bulk_result(
                move || {
                    cache::flush_writes();
                    match std::fs::read(path(course_id)) {
                        Ok(bytes) => serde_json::from_slice::<Vec<Draft>>(&bytes).map_err(|e| {
                            format!("Cannot read drafts: {e}. Your saved file has been preserved.")
                        }),
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
                        Err(e) => Err(format!("Cannot load drafts: {e}")),
                    }
                },
                move |s, result| {
                    let studio = &mut s.lecturer;
                    if studio.course_id == course_id && !studio.loaded {
                        studio.loading_drafts = false;
                        match result {
                            Ok(drafts) => {
                                studio.drafts = drafts;
                                studio.loaded = true;
                            }
                            Err(e) => studio.error = Some(e),
                        }
                    }
                },
            );
        }
        self.lecturer.manage.tab = crate::lecturer_manage::ManageTab::Create;
        self.course_tab = crate::CourseTab::Teaching(crate::lecturer_manage::ManageTab::Create);
        self.view = crate::View::Course;
    }

    pub fn save_lecturer_draft(&mut self) {
        if self.lecturer.kind == Kind::Assignment
            && let Err(error) = self.apply_author_due()
        {
            self.lecturer.error = Some(error.to_string());
            return;
        }
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            self.debug_save_lecturer_draft();
            return;
        }
        let studio = &mut self.lecturer;
        if !studio.loaded || studio.publishing {
            return;
        }
        let draft = studio.draft();
        let error = if draft.title.is_empty() {
            Some("Give the draft a title.")
        } else if !matches!(draft.kind, Kind::Quiz | Kind::Module) && draft.body.trim().is_empty() {
            Some("Add some content before saving.")
        } else if matches!(draft.kind, Kind::Quiz | Kind::Assignment)
            && !draft.points.is_empty()
            && !draft
                .points
                .parse::<f64>()
                .is_ok_and(|p| p.is_finite() && p > 0.0)
        {
            Some("Points must be a positive number.")
        } else {
            None
        };
        if let Some(error) = error {
            studio.error = Some(error.into());
            return;
        }
        let mut drafts = studio.drafts.clone();
        let mut removed = Vec::new();
        let index = studio.selected.unwrap_or(drafts.len());
        if index < drafts.len() {
            removed = drafts[index]
                .resources
                .iter()
                .filter(|p| {
                    !draft.resources.contains(p)
                        && !drafts
                            .iter()
                            .enumerate()
                            .any(|(i, d)| i != index && d.resources.contains(p))
                })
                .cloned()
                .collect();
            drafts[index] = draft;
        } else {
            drafts.push(draft);
        }
        let course = studio.course_id;
        studio.drafts = drafts.clone();
        studio.selected = Some(index);
        studio.error = None;
        let tx = self.tx_msg.clone();
        let w = self.waker.clone();
        cache::queue_write(path(course), move || {
            let result = cache::write_json_atomic(&path(course), &drafts);
            if result.is_ok() {
                for p in removed {
                    crate::lecturer_files::discard(p);
                }
            }
            let _ = tx.try_send(crate::AppMsg::Ui(Box::new(move |s| {
                if s.lecturer.course_id == course {
                    match result {
                        Ok(()) => s.push_toast("Draft saved on this device"),
                        Err(e) => s.lecturer.error = Some(format!("Could not save draft: {e}")),
                    }
                }
            })));
            if let Some(w) = w {
                w();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn roles_match_known_teaching_roles_without_matching_students() {
        for role in [
            "Lecturer",
            "Instructor",
            "urn:lti:role:ims/lis/Instructor",
            "http://purl.imsglobal.org/vocab/lis/v2/membership#TeachingAssistant",
        ] {
            assert!(is_teaching_role(role), "{role}");
        }
        for role in [
            "Student",
            "Learner",
            "Student Instructor Preview",
            "Administrator",
            "",
            "Non-Lecturer",
        ] {
            assert!(!is_teaching_role(role), "{role}");
        }
    }
    #[test]
    fn switching_drafts_preserves_unsaved_work() {
        let mut studio = Studio::default();
        studio.title = TextEdit::new("Unsaved lesson");
        studio.new_draft();
        assert_eq!(studio.title.text, "Unsaved lesson");
        studio.edit(0);
        assert!(studio.error.is_some());
    }
    #[test]
    fn saved_draft_round_trip_tracks_changes() {
        let drafts = vec![Draft {
            resources: Vec::new(),
            hidden: false,
            kind: Kind::Quiz,
            title: "Review".into(),
            body: "1. What is a stack?".into(),
            due: "Friday 17:00".into(),
            points: "10".into(),
            questions: Vec::new(),
            module_id: None,
            remote_id: None,
            remote_url: None,
            quiz: Default::default(),
        }];
        let bytes = serde_json::to_vec(&drafts).unwrap();
        let mut studio = Studio {
            drafts: serde_json::from_slice(&bytes).unwrap(),
            ..Default::default()
        };
        studio.edit(0);
        assert!(!studio.dirty());
        assert_eq!(studio.kind, Kind::Quiz);
        studio.body = TextEdit::new("Changed question");
        assert!(studio.dirty());
    }

    #[test]
    fn only_teaching_courses_show_authoring_controls_and_students_have_no_toggle() {
        let mut state = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/tmp/rustzone-lecturer-test-no-cookie".into(),
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: false,
            },
            cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        state.course = Some(crate::api::Course {
            id: 101,
            name: "Teaching course".into(),
            code: String::new(),
            image_url: String::new(),
        });
        state.view = crate::View::Course;
        state.client = Some(crate::api::Client::test_with_teaching_courses(&[102]));
        state.lecturer.loaded = true;
        state.lecturer.course_id = 101;
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (800.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("cmnav/create").is_none());
        rt.update(|s, _| s.open_lecturer_studio(101));
        assert!(!matches!(
            rt.state.course_tab,
            crate::CourseTab::Teaching(_)
        ));
        rt.update(|s, _| {
            s.settings_modal = true;
            s.settings_tab = 1;
        });
        rt.frame(1.0);
        assert!(rt.find("settings/lecturer-preview").is_none());
        rt.update(|s, _| {
            s.settings_modal = false;
            s.client = Some(crate::api::Client::test_with_teaching_courses(&[101]));
        });
        rt.frame(2.0);
        assert!(rt.find("cmnav/teach").is_some());
        rt.update(|s, _| s.open_lecturer_studio(101));
        rt.frame(3.0);
        assert!(rt.find("lecturer/publish").is_some());
        rt.update(|s, _| {
            s.lecturer.kind = Kind::Quiz;
            s.lecturer.quiz.pane = crate::author_quiz::QuizPane::Questions;
        });
        rt.frame(4.0);
        assert!(rt.find("quiz-builder/add").is_some());
        assert!(rt.find("quiz-builder/types").is_some());
    }
}

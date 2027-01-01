//! Compiled only with debug assertions. No Client is attached to this workspace.
use crate::{
    RustZone,
    lecturer::{Draft, Kind},
    lecturer_manage::{ClassMember, ManageTab, ManagedItem, MarkingEntry},
};
use serde_json::json;

pub fn items(kind: Kind) -> Vec<ManagedItem> {
    match kind {
        Kind::Module | Kind::Lesson => vec![
            ManagedItem {
                kind: Kind::Module,
                id: 1,
                title: "Week 1: Processes & Scheduling".into(),
                raw: json!({
                "Id": 1, "Title": "Week 1: Processes & Scheduling", "ShortTitle": "", "Type": 0,
                "ModuleStartDate": null, "ModuleEndDate": null, "ModuleDueDate": null,
                "IsHidden": false, "IsLocked": false, "Description": {"Text": "Learning objectives and weekly resources.", "Html": null}}),
            },
            ManagedItem {
                kind: Kind::Lesson,
                id: 1002,
                title: "Lab 1: Process Scheduler Overview".into(),
                raw: json!({
                "Id": 1002, "Title": "Lab 1: Process Scheduler Overview", "ShortTitle": "", "Type": 1,
                "TopicType": 1, "Url": "/sample/lab1.html", "StartDate": null, "EndDate": null, "DueDate": null,
                "IsHidden": false, "IsLocked": false, "Description": {"Text": "Explore scheduling algorithms in this practical lab.", "Html": null}}),
            },
        ],
        Kind::Assignment => vec![ManagedItem {
            kind,
            id: 501,
            title: "Coursework 1: Memory Allocator".into(),
            raw: json!({
            "Id": 501, "Name": "Coursework 1: Memory Allocator", "IsHidden": false,
            "DueDate": "2026-12-18T17:00:00Z", "Assessment": {"ScoreDenominator": 100.0},
            "CustomInstructions": {"Text": "Implement an allocator and discuss your design. Submit source code and a short report.", "Html": null},
            "Availability": null, "DisplayInCalendar": true, "GroupTypeId": null}),
        }],
        Kind::Quiz => vec![ManagedItem {
            kind,
            id: 601,
            title: "Week 1: Knowledge check".into(),
            raw: json!({
            "QuizId": 601, "Name": "Week 1: Knowledge check", "IsActive": true, "DueDate": null,
            "Instructions": {"Text": {"Text": "Answer all questions. One attempt is allowed.", "Html": null}, "IsDisplayed": true},
            "AttemptsAllowed": {"IsUnlimited": false, "NumberOfAttemptsAllowed": 1},
            "SubmissionTimeLimit": {"IsEnforced": false, "TimeLimitValue": 0, "ShowClock": false}}),
        }],
        Kind::Announcement => vec![ManagedItem {
            kind,
            id: 701,
            title: "Welcome to the module".into(),
            raw: json!({
            "Id": 701, "Title": "Welcome to the module", "Body": {"Text": "Our first lab is on Tuesday. Please read the introductory material before attending.", "Html": null},
            "StartDate": "2026-12-01T09:00:00Z", "EndDate": null, "IsPublished": true, "IsGlobal": false,
            "IsAuthorInfoShown": true, "IsPinned": false, "IsStartDateShown": true, "SortOrder": 0}),
        }],
    }
}

pub fn entries() -> Vec<MarkingEntry> {
    (1..=3).map(|i| MarkingEntry {edited_rubrics:None,id: 9000 + i, entity_type: "user".into(), name: format!("Sample learner {i:03}"),
        feedback: json!({"Score": if i == 1 {Some(78.0)} else {None},
            "Feedback": {"Text": if i == 1 {"Clear design and good test coverage. Explain fragmentation in more detail."} else {""}, "Html": null},
            "RubricAssessments": [], "IsGraded": i == 1, "GradedSymbol": null}),
        submissions: vec![crate::api::SubmissionRecord {id: 8000 + i,
            submission_date: Some("2026-12-09T13:20:00Z".into()), comment_text: "Source code and report attached.".into(),
            files: vec![crate::api::SubmissionFile {file_id: 7000 + i, file_name: "allocator-report.pdf".into(), size: 204_800, download_url: None, turnitin: None}]}]
    }).collect()
}

fn members() -> Vec<ClassMember> {
    (1..=4)
        .map(|i| ClassMember {
            search: Default::default(),
            name: format!("Sample learner {i:03}"),
            role: "Learner".into(),
            email: format!("learner{i}@example.invalid"),
            student_id: format!("SAMPLE{i:03}"),
            last_access: "2026-12-10T08:30:00Z".into(),
        })
        .collect()
}

impl RustZone {
    pub fn populate_lecturer_debug_ui(&mut self) {
        crate::demo_scene_populate(self);
        self.lecturer_ui = true;
        self.client = None;
        self.started_data_load = true;
        self.onboarding_open = false;
        if let Some(toc) = self.content_cache.get_mut(&101) {
            fn clean(modules: &mut [crate::api::Module]) {
                for m in modules {
                    m.title = m.title.replace(" — ", ": ");
                    for t in &mut m.topics {
                        t.title = t.title.replace(" — ", ": ");
                    }
                    clean(&mut m.modules);
                }
            }
            clean(&mut std::sync::Arc::make_mut(toc).modules);
        }
        self.courses.truncate(1);
        self.rebuild_visible_courses();
        self.course = self.courses.first().cloned();
        self.toc = self.content_cache.get(&101).cloned();
        self.view = crate::View::Course;
        self.course_tab = crate::CourseTab::Teaching(ManageTab::Create);
        self.lecturer = crate::lecturer::Studio {loaded: true, course_id: 101,
            drafts: vec![Draft {resources: Vec::new(), hidden: false, kind: Kind::Lesson, title: "Week 3: Synchronisation".into(),
                body: "Learning objectives\n\nExplain race conditions, mutexes, and semaphores.\n\nActivity: identify the critical section in a shared counter.".into(),
                due: String::new(), points: String::new(), module_id: Some(1), questions: Vec::new(), remote_id: None, remote_url: None, quiz: Default::default()}],
            ..Default::default()};
    }
    pub fn debug_lecturer_tab(&mut self, tab: ManageTab) {
        let m = &mut self.lecturer.manage;
        m.error = None;
        m.message = None;
        match tab {
            ManageTab::Create => {}
            ManageTab::Items => {
                m.list_kind = Kind::Module;
                m.items = items(Kind::Module);
                m.selected = None;
            }
            ManageTab::Marking => {
                m.folders = items(Kind::Assignment);
            }
            ManageTab::Classlist => {
                m.members = members();
            }
            ManageTab::AtRisk => {
                let classlist: Vec<_> = (1..=4)
                    .map(|i| {
                        json!({"Identifier": (9000 + i).to_string(),
                            "DisplayName": format!("Sample learner {i:03}"),
                            "ClasslistRoleDisplayName": "Learner",
                            "LastAccessed": "2026-12-10T08:30:00Z"})
                    })
                    .collect();
                let folder = items(Kind::Assignment).remove(0);
                let mut marked = entries();
                marked[1].feedback["IsGraded"] = json!(true);
                marked[1].feedback["Score"] = json!(34.0);
                m.folders = vec![folder.clone()];
                m.risk = Some(crate::risk::build(
                    &classlist,
                    vec![(folder, Some(marked))],
                    crate::api::parse_iso_unix("2026-12-19T00:00:00Z").unwrap_or_default(),
                ));
            }
        }
    }
    pub fn debug_save_lecturer_draft(&mut self) {
        let draft = self.lecturer.draft();
        if draft.title.is_empty() || (draft.kind != Kind::Quiz && draft.body.trim().is_empty()) {
            self.lecturer.error = Some("Give the sample draft a title and content.".into());
            return;
        }
        let index = self.lecturer.selected.unwrap_or(self.lecturer.drafts.len());
        if index < self.lecturer.drafts.len() {
            self.lecturer.drafts[index] = draft;
        } else {
            self.lecturer.drafts.push(draft);
        }
        self.lecturer.selected = Some(index);
        self.lecturer.error = None;
        self.push_toast("Preview draft saved in memory: discarded when this debug session ends");
    }
    pub fn populate_lecturer_scene(&mut self, scene: &str) {
        self.populate_lecturer_debug_ui();
        match scene {
            "create" => {
                if !self.lecturer.drafts.is_empty() {
                    self.lecturer.edit(0);
                }
            }
            "quiz" => {
                use crate::author_quiz::{QuestionEditor, QuestionType, QuizPane};
                self.lecturer.kind = Kind::Quiz;
                self.lecturer.title = rune::TextEdit::new("Week 3: Concurrency & Locks");
                self.lecturer.body = rune::TextEdit::new(
                    "Answer all questions. Focus on mutual exclusion, deadlocks, and semaphore semantics.",
                );
                let mut q1 = QuestionEditor::new(QuestionType::MultipleChoice);
                q1.set(
                    "text",
                    "Which condition is NOT one of Coffman's four necessary conditions for deadlock?",
                );
                q1.set("points", "4");
                q1.add_row("answers");
                q1.add_row("answers");
                let ids: Vec<u64> = q1.ids("answers").to_vec();
                for (i, (id, label)) in ids
                    .into_iter()
                    .zip([
                        "Preemption of held resources",
                        "Mutual exclusion",
                        "Hold and wait",
                        "Circular wait",
                    ])
                    .enumerate()
                {
                    q1.set(format!("row/{id}/text"), label);
                    if i == 0 {
                        q1.checked.insert(format!("correct/{id}"));
                    }
                }
                let mut q2 = QuestionEditor::new(QuestionType::TrueFalse);
                q2.set(
                    "text",
                    "A binary semaphore initialised to 1 can be used to enforce mutual exclusion on a critical section.",
                );
                q2.set("points", "2");
                q2.checked.insert("true".into());
                let mut q3 = QuestionEditor::new(QuestionType::WrittenResponse);
                q3.set(
                    "text",
                    "Explain priority inversion and describe how priority inheritance mitigates it.",
                );
                q3.set("points", "6");
                self.lecturer.questions = [q1, q2, q3]
                    .into_iter()
                    .filter_map(|e| e.build().ok())
                    .collect();
                self.lecturer.quiz.pane = QuizPane::Questions;
                self.edit_quiz_question(0);
            }
            "manage" => {
                self.course_tab = crate::CourseTab::Teaching(ManageTab::Items);
                self.lecturer_manage_tab(ManageTab::Items);
                self.load_lecturer_detail(Kind::Lesson, 1002);
            }
            "marking" => {
                self.course_tab = crate::CourseTab::Teaching(ManageTab::Marking);
                self.lecturer_manage_tab(ManageTab::Marking);
                self.load_marking_submissions(501);
                self.lecturer.manage.select_entry(0);
            }
            "classlist" => {
                self.course_tab = crate::CourseTab::Teaching(ManageTab::Classlist);
                self.lecturer_manage_tab(ManageTab::Classlist);
            }
            "at-risk" => {
                self.course_tab = crate::CourseTab::Teaching(ManageTab::AtRisk);
                self.lecturer_manage_tab(ManageTab::AtRisk);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> RustZone {
        let mut app = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/nonexistent/lecturer-debug-cookie".into(),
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
        app.populate_lecturer_debug_ui();
        app
    }

    #[test]
    fn moving_questions_across_pages_preserves_pending_edits() {
        use crate::author_quiz::{QUESTIONS_PER_PAGE, QuestionEditor, QuestionType, QuizPane};
        let mut state = app();
        state.lecturer.questions = (0..50)
            .map(|i| {
                let mut editor = QuestionEditor::new(QuestionType::TrueFalse);
                editor.set("text", format!("Prompt {i}"));
                editor.build().unwrap()
            })
            .collect();
        state.edit_quiz_question(3);
        state.lecturer.quiz.editor.as_mut().unwrap().set("text", "");
        state.move_quiz_question(0, 49);
        assert_eq!(state.lecturer.questions[49].text, "Prompt 0");
        assert_eq!(state.lecturer.questions[2].text, "Prompt 3");
        assert_eq!(
            state.lecturer.quiz.editor.as_ref().unwrap().editing,
            Some(2)
        );
        assert_eq!(state.lecturer.quiz.question_page, 49 / QUESTIONS_PER_PAGE);
        state.lecturer.quiz.pane = QuizPane::Questions;
        state.lecturer.quiz.moving_question = Some(49);
        let mut rt = rune::Runtime::new(
            state,
            |s, _| s.author_quiz_view(1240.0),
            (1240.0, 1200.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("quiz-builder/destination/49").is_some());
        assert!(rt.find("quiz-builder/edit/0").is_none());
        rt.update(|s, _| s.move_quiz_question(49, 0));
        rt.frame(0.0);
        assert!(rt.find("quiz-builder/edit/0").is_some());
        let (x, y) = rt.find("quiz-builder/move/0").unwrap();
        let (tx, ty) = rt.find("quiz-builder/edit/2").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_move(x, y + 12.0);
        rt.frame(0.0);
        rt.pointer_move(tx, ty);
        rt.frame(0.0);
        assert_eq!(rt.state.lecturer.quiz.question_drop_target, Some(2));
        rt.pointer_up(tx, ty);
        rt.frame(0.0);
        assert_eq!(rt.state.lecturer.questions[2].text, "Prompt 0");
        assert_eq!(rt.state.lecturer.quiz.moving_question, None);
        rt.pointer_down(tx, ty);
        rt.pointer_move(tx, ty - 12.0);
        rt.frame(0.0);
        rt.pointer_move(x, y);
        rt.frame(0.0);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert_eq!(rt.state.lecturer.questions[0].text, "Prompt 0");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.0);
        assert!(rt.find("quiz-builder/destination/0").is_some());
        let editor = rt.state.lecturer.quiz.editor.as_ref().unwrap();
        assert_eq!(editor.editing, Some(3));
        assert_eq!(editor.get("text"), "");
    }

    #[test]
    fn question_options_keep_answers_in_place() {
        use crate::author_quiz::{QuestionEditor, QuestionType, QuizPane};
        for kind in [QuestionType::MultipleChoice, QuestionType::MultiSelect] {
            let mut state = app();
            let editor = QuestionEditor::new(kind);
            let id = editor.ids("answers")[1];
            state.lecturer.quiz.editor = Some(editor);
            state.lecturer.quiz.pane = QuizPane::Questions;
            state.lecturer.quiz.picking = false;
            let mut rt = rune::Runtime::new(
                state,
                |s, _| s.author_quiz_view(1240.0),
                (1240.0, 1600.0),
                rune::Env::new(true, 1.0),
            );
            let mut positions = Vec::new();
            for open in [false, true] {
                rt.update(|s, _| s.lecturer.quiz.show_options = open);
                rt.frame(0.0);
                let bounds = |key: &str| {
                    rt.elements()
                        .iter()
                        .find(|e| e.key.as_deref() == Some(key))
                        .unwrap()
                        .rect
                };
                positions.push(bounds(&format!("quiz-builder/answer/{id}")));
                if open {
                    let feedback = bounds(&format!("quiz-builder/field/row/{id}/feedback"));
                    assert!(feedback[1] > bounds("quiz-builder/options")[1]);
                }
            }
            assert_eq!(positions[0], positions[1]);
        }
    }

    #[test]
    fn debug_flag_accepts_preview_and_rejects_live_account_flags() {
        assert!(
            crate::cli::validate_lecturer_ui_flag(&["rustzone".into(), "--lecturer-ui".into()])
                .unwrap()
        );
        for flag in ["--login", "--cookie", "--check", "--course"] {
            assert!(
                crate::cli::validate_lecturer_ui_flag(&[
                    "rustzone".into(),
                    "--lecturer-ui".into(),
                    flag.into()
                ])
                .is_err()
            );
        }
        assert!(!crate::cli::validate_lecturer_ui_flag(&["rustzone".into()]).unwrap());
    }

    #[test]
    fn debug_preview_browses_all_tabs_without_a_live_client_or_mutations() {
        let mut app = app();
        assert!(app.client.is_none());
        assert!(app.is_demo_scene);
        assert!(app.has_teaching_access(101));
        assert!(!app.has_teaching_access(102));
        app.publish_lecturer_item();
        assert!(app.lecturer.error.as_deref().unwrap().contains("disabled"));
        app.lecturer_manage_tab(ManageTab::Items);
        app.load_lecturer_detail(Kind::Module, 1);
        assert_eq!(app.lecturer.manage.selected.as_ref().unwrap().id, 1);
        app.save_lecturer_changes();
        assert!(
            app.lecturer
                .manage
                .error
                .as_deref()
                .unwrap()
                .contains("disabled")
        );
        app.lecturer.manage.confirm_delete = true;
        app.delete_lecturer_item();
        assert_eq!(app.lecturer.manage.items.len(), 2);
        app.lecturer_manage_tab(ManageTab::Marking);
        app.load_marking_submissions(501);
        app.lecturer.manage.select_entry(1);
        app.save_lecturer_feedback(true);
        assert_eq!(app.lecturer.manage.entries[1].feedback["IsGraded"], false);
        assert!(
            app.lecturer
                .manage
                .error
                .as_deref()
                .unwrap()
                .contains("disabled")
        );
        app.lecturer_manage_tab(ManageTab::Classlist);
        assert_eq!(app.lecturer.manage.members.len(), 4);
        assert!(!app.lecturer.manage.loading);
        assert!(app.client.is_none());
    }

    #[test]
    fn preview_renders_management_and_marking_controls_and_ignores_old_responses() {
        let mut rt = rune::Runtime::new(
            app(),
            crate::view,
            (1000.0, 1000.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("cmnav/teach").is_some());
        assert!(rt.find("lecturer/kind-dropdown").is_some());
        rt.update(|s, _| {
            s.lecturer_manage_tab(ManageTab::Items);
            s.load_lecturer_detail(Kind::Module, 1);
        });
        rt.frame(1.0);
        assert!(rt.find("lecturer/manage/title").is_some());
        assert!(rt.find("lecturer/manage/save").is_some());
        rt.update(|s, _| {
            s.lecturer_manage_tab(ManageTab::Marking);
            s.load_marking_submissions(501);
            s.lecturer.manage.select_entry(1);
        });
        rt.frame(2.0);
        assert!(rt.find("lecturer/marking/score").is_some());
        assert!(rt.find("lecturer/marking/save-draft").is_some());
        assert!(rt.find("lecturer/marking/publish").is_some());
        rt.update(|s, _| s.lecturer.manage.select_entry(0));
        rt.frame(3.0);
        assert!(rt.find("lecturer/marking/save-draft").is_none());
        rt.update(|s, _| {
            s.lecturer.manage.generation = 5;
            s.lecturer.manage.loading = true;
            s.finish_lecturer_management(101, 4, Err("Old error".into()));
        });
        assert!(rt.state.lecturer.manage.loading);
        assert!(rt.state.lecturer.manage.error.is_none());
    }

    fn press(rt: &mut rune::Runtime<RustZone>, key: rune::Key) {
        rt.update(|s, tx| {
            s.on_key(&event(key), tx);
        });
    }

    fn event(key: rune::Key) -> rune::KeyEvent {
        rune::KeyEvent {
            key,
            mods: Default::default(),
        }
    }

    #[test]
    fn n_walks_through_unmarked_work_without_losing_feedback() {
        let mut state = app();
        state.set_course_tab(crate::CourseTab::Teaching(ManageTab::Marking));
        state.load_marking_submissions(501);
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let n = || rune::Key::Text("n".into());
        let selected = |rt: &rune::Runtime<RustZone>| rt.state.lecturer.manage.selected_entry;
        assert!(rt.find("lecturer/marking/start").is_some());
        press(&mut rt, n());
        assert_eq!(selected(&rt), Some(1), "the first one is already marked");
        press(&mut rt, n());
        assert_eq!(selected(&rt), Some(2));
        press(&mut rt, n());
        assert_eq!(selected(&rt), Some(1), "wraps around");
        rt.update(|s, _| s.lecturer.manage.feedback.insert("Draft"));
        press(&mut rt, n());
        assert_eq!(selected(&rt), Some(1), "unsaved feedback stays open");
        assert!(rt.state.lecturer.manage.error.is_some());
        rt.update(|s, _| {
            s.discard_lecturer_changes();
            s.lecturer.manage.entries[2].submissions.clear();
        });
        press(&mut rt, n());
        assert_eq!(
            selected(&rt),
            Some(1),
            "nothing was handed in for the other"
        );
        assert!(rt.state.toast.is_some());
    }

    #[test]
    fn saved_comments_can_be_found_and_inserted_from_the_keyboard() {
        let mut state = app();
        state.lecturer_snippets = Default::default();
        state.set_course_tab(crate::CourseTab::Teaching(ManageTab::Marking));
        state.load_marking_submissions(501);
        state.lecturer.manage.select_entry(1);
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 1400.0),
            rune::Env::new(true, 1.0),
        );
        rt.on_key = Some(|s, event, tx| s.on_key(event, tx));
        rt.frame(0.0);
        rt.key(event(rune::Key::Text("c".into())));
        rt.frame(1.0);
        // "n" and "c" are ordinary letters while typing.
        for c in "boundary and".chars() {
            rt.key(event(rune::Key::Text(c.to_string())));
        }
        rt.frame(1.5);
        assert_eq!(rt.state.snippet_filter.text, "boundary and");
        assert_eq!(rt.state.lecturer.manage.selected_entry, Some(1));
        rt.frame(2.0);
        assert!(rt.find("lecturer/snippet/2").is_some());
        assert!(rt.find("lecturer/snippet/0").is_none());
        rt.key(event(rune::Key::Enter));
        rt.frame(3.0);
        assert!(rt.state.lecturer.manage.feedback.text.contains("boundary"));
        assert!(rt.state.snippet_filter.text.is_empty());
        rt.update(|s, tx| {
            assert_eq!(tx.focused(), Some("lecturer/marking/feedback"));
            s.toggle_snippet_form();
        });
        assert!(rt.state.snippet_body_edit.text.contains("boundary"));
    }

    #[test]
    fn a_long_at_risk_list_only_builds_the_rows_in_view() {
        let mut state = app();
        state.set_course_tab(crate::CourseTab::Teaching(ManageTab::AtRisk));
        let report = state.lecturer.manage.risk.as_mut().unwrap();
        let student = report.students[3].clone();
        report.students = (0..200)
            .map(|id| crate::risk::Student {
                id,
                ..student.clone()
            })
            .collect();
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 700.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.frame(1.0);
        assert!(rt.presented("lecturer/risk/student/0").is_some());
        assert!(rt.presented("lecturer/risk/student/199").is_none());
    }

    #[test]
    fn at_risk_students_are_listed_and_lead_to_their_assignment() {
        for (w, h) in [(390.0, 840.0), (1240.0, 900.0)] {
            let mut state = app();
            state.set_course_tab(crate::CourseTab::Teaching(ManageTab::AtRisk));
            let mut rt = rune::Runtime::new(state, crate::view, (w, h), rune::Env::new(true, 1.0));
            rt.frame(0.0);
            rt.frame(1.0);
            // One failed, one never submitted. The others are fine or waiting for a mark.
            for id in [9002, 9004] {
                let (r, _) = rt
                    .presented(&format!("lecturer/risk/{id}/501"))
                    .unwrap_or_else(|| panic!("{w} missing {id}"));
                assert!(r[0] >= 0.0 && r[0] + r[2] <= w, "{w} {r:?}");
            }
            assert!(rt.find("lecturer/risk/student/9001").is_none());
            assert!(rt.find("lecturer/risk/student/9003").is_none());
            rt.click("lecturer/risk/9002/501");
            rt.frame(2.0);
            assert_eq!(
                rt.state.course_tab,
                crate::CourseTab::Teaching(ManageTab::Marking)
            );
            assert_eq!(rt.state.lecturer.manage.folder.as_ref().unwrap().id, 501);
        }
    }

    #[test]
    fn content_authoring_is_integrated_and_student_controls_stay_absent() {
        let mut state = app();
        state.set_course_tab(crate::CourseTab::Content);
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("content/add").is_some());
        assert!(rt.find("cmnav/manage").is_none());
        assert!(rt.find("content/visibility/Module/1").is_some());
        rt.update(|s, _| {
            s.select_module(Some(1));
            s.create_from_content(Kind::Lesson);
        });
        rt.frame(1.0);
        assert_eq!(rt.state.course_tab, crate::CourseTab::Content);
        assert!(rt.state.lecturer.content_mode == crate::lecturer::ContentMode::Create);
        assert_eq!(rt.state.lecturer.module_id, Some(1));
        assert!(rt.state.lecturer.hidden);
        assert!(rt.find("lecturer/create-visibility").is_some());
        assert!(rt.find("content/editor/back").is_some());
        rt.update(|s, _| {
            s.return_to_content();
            s.lecturer_ui = false;
        });
        rt.frame(2.0);
        assert!(rt.find("content/add").is_none());
        assert!(rt.find("content/visibility/Module/1").is_none());
        rt.update(|s, _| s.open_content_management(Some((Kind::Module, 1))));
        assert!(rt.state.lecturer.content_mode == crate::lecturer::ContentMode::Browse);
    }

    #[test]
    fn confirmed_visibility_changes_update_the_content_tree() {
        let mut state = app();
        let mut item = items(Kind::Module).remove(0);
        item.raw["IsHidden"] = json!(true);
        state.finish_lecturer_management(
            101,
            0,
            Ok(crate::lecturer_manage::ManageData::Visibility(item)),
        );
        assert!(state.toc.as_ref().unwrap().modules[0].is_hidden);
    }

    #[test]
    fn native_drop_and_file_paste_preserve_text_and_route_to_the_active_destination() {
        let path = std::env::temp_dir().join(format!(
            "rustzone-drop-{}-{}.pdf",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, b"test attachment").unwrap();
        for kind in [
            Kind::Lesson,
            Kind::Module,
            Kind::Announcement,
            Kind::Assignment,
        ] {
            let mut state = app();
            state.set_course_tab(crate::CourseTab::Content);
            state.select_module(Some(1));
            state.create_from_content(kind);
            state.lecturer.body = rune::TextEdit::new("Keep this text");
            let mut rt = rune::Runtime::new(
                state,
                crate::view,
                (1240.0, 900.0),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            rt.drop_files(vec![path.clone()], Some((620.0, 500.0)));
            rt.frame(1.0);
            assert_eq!(rt.state.lecturer.body.text, "Keep this text");
            let encoded = serde_json::to_vec(&rt.state.lecturer.draft()).unwrap();
            let recovered: Draft = serde_json::from_slice(&encoded).unwrap();
            assert_eq!(recovered.resources, rt.state.lecturer.resources);
            let allowed = kind != Kind::Assignment;
            assert_eq!(rt.state.lecturer.resources.len(), usize::from(allowed));
            rt.update(|s, _| {
                assert_eq!(
                    s.accept_lecturer_attachment_paste(std::slice::from_ref(&path)),
                    allowed
                );
                assert!(!s.accept_lecturer_attachment_paste(&[]));
            });
            assert_eq!(
                rt.state.lecturer.resources.len(),
                usize::from(allowed),
                "duplicate files are ignored"
            );
            rt.update(|s, _| {
                s.settings_modal = true;
                assert!(!s.accept_lecturer_attachment_paste(std::slice::from_ref(&path)));
            });
        }
        let mut state = app();
        state.set_course_tab(crate::CourseTab::Teaching(ManageTab::Marking));
        state.load_marking_submissions(501);
        state.lecturer.manage.select_entry(1);
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        rt.drop_files(vec![path.clone()], Some((600.0, 500.0)));
        rt.frame(1.0);
        assert_eq!(rt.state.lecturer.manage.feedback_files, vec![path.clone()]);
        assert!(
            !rt.state.lecturer.manage.loading,
            "dropping stages files without uploading"
        );
        rt.update(|s, _| {
            s.lecturer_ui = false;
            assert!(!s.accept_lecturer_attachment_paste(std::slice::from_ref(&path)));
        });
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn add_menu_is_floating_consistent_and_keyboard_operable() {
        for width in [390.0, 1240.0] {
            let mut state = app();
            state.set_course_tab(crate::CourseTab::Content);
            state.select_module(Some(1));
            let mut rt = rune::Runtime::new(
                state,
                crate::view,
                (width, 900.0),
                rune::Env::new(true, 1.0),
            );
            rt.frame(0.0);
            let tools_before = rt
                .elements()
                .iter()
                .find(|e| e.key.as_deref() == Some("content/author-tools"))
                .unwrap()
                .rect;
            let (x, y) = rt.find("content/add").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            rt.frame(0.0);
            assert!(rt.state.lecturer.content_add_open);
            let bounds = |key: &str| {
                rt.elements()
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect
            };
            let tools_after = bounds("content/author-tools");
            assert_eq!(
                tools_before[3], tools_after[3],
                "the menu does not push content down"
            );
            let menu = bounds("content/add-menu");
            assert!(menu[2] <= 230.0 && menu[0] >= 0.0 && menu[0] + menu[2] <= width);
            let lesson = bounds("content/add/Lesson");
            let files = bounds("content/add/files");
            assert!((lesson[2] - files[2]).abs() < 0.1 && (lesson[3] - files[3]).abs() < 0.1);
            rt.key(rune::KeyEvent {
                key: rune::Key::Escape,
                mods: Default::default(),
            });
            rt.frame(0.0);
            assert!(!rt.state.lecturer.content_add_open);
            let (x, y) = rt.find("content/add").unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.0);
            rt.key(rune::KeyEvent {
                key: rune::Key::Down,
                mods: Default::default(),
            });
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: Default::default(),
            });
            rt.frame(0.0);
            assert_eq!(rt.state.lecturer.kind, Kind::Module);
            assert!(rt.state.lecturer.content_mode == crate::lecturer::ContentMode::Create);
            assert!(!rt.state.lecturer.content_add_open);
        }
    }

    #[test]
    fn marking_list_navigation_shares_one_compact_toolbar() {
        for width in [390.0, 1240.0] {
            let mut state = app();
            state.set_course_tab(crate::CourseTab::Teaching(ManageTab::Marking));
            state.load_marking_submissions(501);
            let mut rt = rune::Runtime::new(
                state,
                crate::view,
                (width, 900.0),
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
            let heading = bounds("lecturer/heading");
            let back = bounds("lecturer/marking/back");
            let reload = bounds("lecturer/marking/reload");
            assert!(heading[3] <= 44.0);
            assert!((back[1] - reload[1]).abs() < 0.1);
            assert!(
                back[0] >= heading[0] && reload[0] + reload[2] <= heading[0] + heading[2] + 0.1
            );
            assert!(rt.find("lecturer/marking/assignment-title").is_none());
        }
    }

    #[test]
    fn assignment_uses_date_controls_and_contextual_forms_do_not_repeat_type_tabs() {
        let mut state = app();
        state.set_course_tab(crate::CourseTab::Content);
        state.create_from_content(Kind::Assignment);
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert!(rt.find("quiz-builder/picker/due_date").is_some());
        assert!(rt.find("quiz-builder/picker/due_time").is_some());
        assert!(rt.find("lecturer/kind/Assignment").is_none());
        assert!(rt.find("lecturer/resource-drop").is_none());
        assert!(rt.find("content/editor/back").is_some());
        rt.update(|s, _| {
            s.lecturer
                .quiz
                .fields
                .insert("due_date".into(), rune::TextEdit::new("2026-12-18"));
            s.lecturer
                .quiz
                .fields
                .insert("due_hour".into(), rune::TextEdit::new("9"));
            s.lecturer
                .quiz
                .fields
                .insert("due_minute".into(), rune::TextEdit::new("5"));
            s.apply_author_due().unwrap();
        });
        assert_eq!(rt.state.lecturer.due.text, "2026-12-18T09:05:00Z");
    }

    #[test]
    fn pending_feedback_files_block_navigation_and_discard_clears_them() {
        let mut state = app();
        state.lecturer_manage_tab(ManageTab::Marking);
        state.load_marking_submissions(501);
        state.lecturer.manage.select_entry(1);
        state
            .lecturer
            .manage
            .feedback_files
            .push("/tmp/annotated-report.pdf".into());
        assert!(state.lecturer.manage.marking_dirty());
        state.lecturer.manage.select_entry(2);
        assert_eq!(state.lecturer.manage.selected_entry, Some(1));
        state.discard_lecturer_changes();
        assert!(state.lecturer.manage.feedback_files.is_empty());
        assert!(!state.lecturer.manage.marking_dirty());
    }

    #[test]
    fn resource_upload_screen_preserves_lesson_context_and_blocks_live_preview_uploads() {
        let mut state = app();
        state.course_tab = crate::CourseTab::Content;
        state.lecturer.content_mode = crate::lecturer::ContentMode::Upload;
        state.lecturer.content_upload_back = crate::lecturer::ContentMode::Create;
        state.lecturer.content_upload_module = Some(1);
        state
            .lecturer
            .content_files
            .push(crate::lecturer_files::ContentFile {
                path: "/tmp/resources.pdf".into(),
                published: None,
                error: None,
            });
        state.upload_content_files();
        assert!(
            state
                .lecturer
                .manage
                .error
                .as_deref()
                .unwrap()
                .contains("disabled")
        );
        state.return_to_content();
        assert!(state.lecturer.content_mode == crate::lecturer::ContentMode::Create);
        assert_eq!(state.lecturer.content_files.len(), 1);
    }

    #[test]
    fn marking_panels_fit_and_stack_on_small_windows() {
        for width in [390.0, 1240.0] {
            let mut state = app();
            state.set_course_tab(crate::CourseTab::Teaching(ManageTab::Marking));
            state.load_marking_submissions(501);
            state.lecturer.manage.select_entry(1);
            let mut rt = rune::Runtime::new(
                state,
                crate::view,
                (width, 1000.0),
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
            let files = bounds("lecturer/marking/submission-card");
            let grade = bounds("lecturer/marking/grading-card");
            let feedback = bounds("lecturer/marking/feedback");
            assert!(feedback[2] > 150.0, "feedback field stays usable");
            assert!(rt.find("lecturer/marking/attach").is_some());
            assert!(files[0] + files[2] <= width && grade[0] + grade[2] <= width);
            if width < 860.0 {
                assert!(
                    grade[1] > files[1] + files[3],
                    "grading stacks below the submission on narrow windows"
                );
            } else {
                assert!(
                    grade[0] >= files[0] + files[2],
                    "grading sits beside the submission on wide windows"
                );
            }
        }
    }

    #[test]
    fn notification_paging_keeps_the_first_row_in_place() {
        let mut state = app();
        state.notification_limit = 2;
        state.news_cache.clear();
        state.grades_cache.clear();
        state.content_cache.clear();
        state.activity_cache.insert(
            101,
            (0..5)
                .map(|i| crate::api::ActivityPost {
                    id: i.to_string(),
                    published: None,
                    text: format!("Message {i}"),
                    author: "Tutor".into(),
                    author_image: None,
                    html: String::new(),
                    attachments: vec![],
                })
                .collect(),
        );
        let mut rt = rune::Runtime::new(state, crate::view, (390., 760.), rune::Env::new(true, 1.));
        rt.frame(0.);
        let first = rt.find("notifications/post/101/0/0").unwrap();
        let (x, y) = rt.find("notifications/more").unwrap();
        assert!((x - 195.).abs() < 2.);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.3);
        assert_eq!(rt.find("notifications/post/101/0/0"), Some(first));
        assert!(rt.find("notifications/post/101/4/0").is_some());
        assert!(rt.find("notifications/more").is_none());
    }

    #[test]
    fn notifications_route_to_the_module_and_collapse_duplicate_posts() {
        use crate::{CourseTab, api};
        let when = "2026-12-11T12:32:00Z";
        let stamp = api::parse_iso_unix(when).unwrap();
        let post = |id: &str, body: &str| api::ActivityPost {
            id: id.into(),
            published: Some(when.into()),
            text: body.into(),
            author: "Tutor".into(),
            author_image: None,
            html: String::new(),
            attachments: vec![],
        };
        let posts = api::unique_posts(vec![
            post("a", "Lab update"),
            post("b", "Lab  update"),
            post("c", "Lab update tomorrow"),
        ]);
        assert_eq!(posts.len(), 2);
        for (target, key) in [
            (CourseTab::Activity, "post/101/a"),
            (CourseTab::Grades, "grade/101/42"),
        ] {
            let mut state = app();
            state.course_tab = CourseTab::Tools;
            state.activity_cache.insert(101, posts.clone());
            state.grades_cache.insert(101, vec![serde_json::from_value(serde_json::json!({
                "GradeObjectIdentifier":"42", "GradeObjectName":"Lab", "DisplayedGrade":"82%", "LastModified":when
            })).unwrap()]);
            state.notification_limit = 8;
            state.notification_grades = target == CourseTab::Grades;
            let mut rt =
                rune::Runtime::new(state, crate::view, (1024., 760.), rune::Env::new(true, 1.));
            rt.frame(0.);
            let (x, y) = rt.find(&format!("notifications/{key}/{stamp}")).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.3);
            assert_eq!(rt.state.notification_limit, 0);
            assert_eq!(rt.state.course_tab, target);
            assert!(rt.state.reader.is_none());
            assert!(
                rt.state
                    .state
                    .read_notifications
                    .contains(&format!("{key}/{stamp}"))
            );
        }
    }

    #[test]
    fn bell_opens_and_dismisses_on_mobile_home_and_desktop_course() {
        for width in [360., 1024.] {
            let mut state = app();
            state.course_tab = crate::CourseTab::Tools;
            if width == 360. {
                state.view = crate::View::Courses;
                state.course = None;
            }
            let mut rt =
                rune::Runtime::new(state, crate::view, (width, 760.), rune::Env::new(true, 1.));
            rt.frame(0.);
            let bell = rt
                .elements()
                .iter()
                .find(|e| e.key.as_deref() == Some("header/notifications"))
                .unwrap()
                .rect;
            let (x, y) = (bell[0] + 17., bell[1] + 17.);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.3);
            let card = rt
                .elements()
                .iter()
                .find(|e| e.key.as_deref() == Some("notifications/card"))
                .unwrap()
                .rect;
            assert!(card[0] >= 0. && card[0] + card[2] <= width && card[1] + card[3] <= 760.);
            rt.pointer_down(card[0] + 20., card[1] + 20.);
            rt.pointer_up(card[0] + 20., card[1] + 20.);
            rt.frame(0.4);
            assert!(rt.state.notification_limit > 0);
            // A phone's page has nothing outside it to press.
            let out = if width == 360. {
                "notifications/close"
            } else {
                "header/settings"
            };
            let (x, y) = rt.find(out).unwrap();
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
            rt.frame(0.6);
            assert_eq!(rt.state.notification_limit, 0);
            assert!(!rt.state.settings_modal);
            assert_eq!(rt.state.course_tab, crate::CourseTab::Tools);
        }
    }

    #[test]
    fn tools_are_separate_from_activity_and_fit_the_viewport() {
        for width in [360., 780., 1240.] {
            let mut state = app();
            state.course_tab = crate::CourseTab::Activity;
            let mut rt =
                rune::Runtime::new(state, crate::view, (width, 900.), rune::Env::new(true, 1.));
            rt.frame(0.);
            assert!(rt.find("tool/Discussions").is_none());
            rt.update(|s, _| s.set_course_tab(crate::CourseTab::Tools));
            rt.frame(0.5);
            let mut tiles: Vec<[f32; 4]> = Vec::new();
            for key in [
                "tool/Discussions",
                "tool/Course updates",
                "tool/Groups",
                "tool/Checklists",
                "tool/Surveys",
                "tool/Rubrics",
                "tool/gradebook",
                "tool/manage-quizzes",
            ] {
                let rect = rt
                    .elements()
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect;
                assert!(
                    rect[0] >= 0. && rect[0] + rect[2] <= width + 0.1 && rect[2] > width * 0.2,
                    "{width} {key} {rect:?}"
                );
                assert!(
                    rect[1] + rect[3] < 820. && rect[3] >= 108.,
                    "{width} {key} {rect:?}"
                );
                assert!(
                    tiles
                        .iter()
                        .all(|r| rect[0] >= r[0] + r[2] || rect[1] >= r[1] + r[3])
                );
                tiles.push(rect);
            }
        }
    }

    #[test]
    fn teaching_tabs_fit_course_navigation_on_narrow_and_wide_windows() {
        for width in [390.0, 780.0, 1240.0] {
            let mut rt = rune::Runtime::new(
                app(),
                crate::view,
                (width, 900.0),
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
            let bar = bounds("app/mobile-course-nav");
            if width >= 720.0 {
                assert!(
                    bar[2] <= 756.1 && bar[0] > 0.0,
                    "desktop navigation stays floating"
                );
                let content = bounds("scroll/lecturer");
                assert!(
                    (content[2] - (width - 56.0)).abs() < 1.0,
                    "tab content uses the available width"
                );
            }
            for key in [
                "cmnav/create",
                "cmnav/manage",
                "cmnav/marking",
                "cmnav/classlist",
                "cmnav/teach",
            ] {
                if width < 720.0 && matches!(key, "cmnav/classlist" | "cmnav/teach") {
                    assert!(rt.find(key).is_none(), "{key} is under More on a phone");
                    continue;
                }
                let tab = bounds(key);
                assert!(
                    tab[0] >= bar[0] - 0.1 && tab[0] + tab[2] <= bar[0] + bar[2] + 0.1,
                    "{width}: {key} overflows horizontally"
                );
                assert!(
                    tab[1] >= bar[1] - 0.1 && tab[1] + tab[3] <= bar[1] + bar[3] + 0.1,
                    "{width}: {key} overflows vertically"
                );
            }
            if width < 680.0 {
                let footer = bounds("lecturer/footer");
                assert!(
                    footer[1] + footer[3] <= bar[1] + 1.0,
                    "{width}: action bar overlaps navigation"
                );
            } else {
                let publish = bounds("lecturer/publish");
                assert!(
                    publish[1] + publish[3] <= bar[1] + 1.0,
                    "{width}: header actions stay clear of navigation"
                );
            }
            assert!(rt.find("modal/lecturer").is_none());
            rt.update(|s, _| s.set_course_tab(crate::CourseTab::Activity));
            rt.frame(1.0);
            let course_bar = rt
                .elements()
                .iter()
                .find(|e| e.key.as_deref() == Some("app/mobile-course-nav"))
                .unwrap()
                .rect;
            for key in [
                "cmnav/activity",
                "cmnav/content",
                "cmnav/files",
                "cmnav/quizzes",
                "cmnav/grades",
                "cmnav/tools",
                "cmnav/teach",
            ] {
                if width < 720.0
                    && !matches!(key, "cmnav/activity" | "cmnav/content" | "cmnav/files")
                {
                    assert!(rt.find(key).is_none(), "{key} is under More on a phone");
                    continue;
                }
                let item = rt
                    .elements()
                    .iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect;
                assert!(
                    item[0] >= course_bar[0] - 0.1
                        && item[0] + item[2] <= course_bar[0] + course_bar[2] + 0.1
                        && item[1] >= course_bar[1] - 0.1
                        && item[1] + item[3] <= course_bar[1] + course_bar[3] + 0.1,
                    "{width}: {key} overflows course nav"
                );
            }
            if width < 720.0 {
                rt.click("nav/more");
                rt.frame(2.0);
                for key in [
                    "cmnav/quizzes",
                    "cmnav/grades",
                    "cmnav/tools",
                    "cmnav/teach",
                ] {
                    assert!(rt.find(key).is_some(), "{key} is in the menu");
                }
                rt.click("cmnav/grades");
                rt.frame(3.0);
                assert_eq!(rt.state.course_tab, crate::CourseTab::Grades);
                assert!(!rt.state.nav_more_open);
                rt.click("nav/more");
                rt.frame(4.0);
                rt.click("cmnav/teach");
                rt.frame(5.0);
                assert!(matches!(rt.state.course_tab, crate::CourseTab::Teaching(_)));
            }
        }
    }
}

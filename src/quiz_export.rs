use crate::quiz::QuizAttemptResult;
use std::{fmt::Write, io::Write as _, path::PathBuf};

#[derive(Clone, Copy, PartialEq)]
pub enum Export {
    Answers,
    Missed,
    Full,
}

impl Export {
    pub fn label(self) -> &'static str {
        match self {
            Self::Answers => "My answers",
            Self::Missed => "Missed questions",
            Self::Full => "Full quiz",
        }
    }

    fn markdown(self, title: &str, result: &QuizAttemptResult) -> Option<String> {
        let mut out = format!("# {title}\n\n## {}\n", self.label());
        for line in [
            &result.attempt_label,
            &result.written,
            &result.attempt_score,
        ] {
            if !line.is_empty() {
                writeln!(out, "\n{line}").unwrap();
            }
        }
        let mut included = false;
        for q in &result.questions {
            if self == Self::Missed && q.correct != Some(false) {
                continue;
            }
            included = true;
            writeln!(out, "\n### Question {}\n", q.number).unwrap();
            if self != Self::Answers {
                let prompt = q.prompt_doc.as_ref().map(|doc| doc.to_markdown());
                writeln!(out, "{}\n", prompt.as_deref().unwrap_or(&q.prompt)).unwrap();
                if !q.score.is_empty() {
                    writeln!(out, "**Score** {}\n", q.score).unwrap();
                }
            }
            let mut answered = false;
            for opt in &q.options {
                if self == Self::Answers && !opt.selected {
                    continue;
                }
                answered |= opt.selected;
                let mark = if opt.selected { "x" } else { " " };
                let note = if self == Self::Answers {
                    ""
                } else if opt.is_expected || (opt.selected && opt.correct_mark == Some(true)) {
                    " **(correct answer)**"
                } else if opt.selected && opt.correct_mark == Some(false) {
                    " **(incorrect)**"
                } else {
                    ""
                };
                let label = opt.label_doc.as_ref().map(|doc| doc.to_markdown());
                writeln!(
                    out,
                    "- [{mark}] {}{note}",
                    label.as_deref().unwrap_or(&opt.label)
                )
                .unwrap();
            }
            for pair in &q.matches {
                let note = match (self, pair.correct) {
                    (Self::Answers, _) | (_, None) => "",
                    (_, Some(true)) => " (correct)",
                    (_, Some(false)) => " (incorrect)",
                };
                writeln!(
                    out,
                    "- {} → {} {}{note}",
                    pair.prompt, pair.choice_num, pair.choice_label
                )
                .unwrap();
            }
            for (i, blank) in q.blanks.iter().enumerate() {
                answered |= !blank.user_answer.is_empty();
                let user = if blank.user_answer.is_empty() {
                    "Unanswered"
                } else {
                    &blank.user_answer
                };
                if self == Self::Answers {
                    writeln!(out, "- Blank {}: {user}", i + 1).unwrap();
                } else if let Some(exp) = &blank.expected {
                    writeln!(out, "- Blank {}: {user} **(correct: {exp})**", i + 1).unwrap();
                } else {
                    writeln!(out, "- Blank {}: {user}", i + 1).unwrap();
                }
            }
            for item in &q.order_items {
                answered |= !item.user_rank.is_empty();
                if self == Self::Answers {
                    writeln!(out, "- [{}] {}", item.user_rank, item.label).unwrap();
                } else if let Some(exp) = &item.expected_rank {
                    writeln!(
                        out,
                        "- [{}] {} **(correct: {exp})**",
                        item.user_rank, item.label
                    )
                    .unwrap();
                } else {
                    writeln!(out, "- [{}] {}", item.user_rank, item.label).unwrap();
                }
            }
            if q.blanks.is_empty() {
                for (i, answer) in q.answers.iter().enumerate() {
                    writeln!(out, "**Answer {}**\n\n{answer}\n", i + 1).unwrap();
                }
            }
            if !answered && q.matches.is_empty() && q.answers.is_empty() {
                out.push_str("No response shown.\n");
            }
            if self != Self::Answers
                && let Some(feedback) = &q.feedback
            {
                writeln!(out, "\n**Feedback**\n\n{feedback}").unwrap();
            }
        }
        included.then_some(out)
    }

    fn save(self, result: &QuizAttemptResult, body: &str) -> std::io::Result<PathBuf> {
        let dir = crate::cache::downloads_dir();
        std::fs::create_dir_all(&dir)?;
        let name = self.label().to_lowercase().replace(' ', "-");
        let path = dir.join(format!(
            "quiz-{}-attempt-{}-{name}-{}.md",
            result.quiz_id,
            result.attempt_id,
            crate::api::now_unix_secs()
        ));
        let mut options = std::fs::OpenOptions::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.write(true).create_new(true).open(&path)?;
        file.write_all(body.as_bytes())?;
        Ok(path)
    }
}

impl crate::RustZone {
    pub fn export_quiz(&mut self, kind: Export) {
        let Some(quiz) = &self.quiz else { return };
        let Some(result) = quiz.attempt_result.clone() else {
            return;
        };
        let title = quiz
            .summary
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Quiz".into());
        self.spawn_bg(move |tx, waker| {
            let message = match kind.markdown(&title, &result) {
                None => "No missed questions shown for this attempt".to_owned(),
                Some(body) => match kind.save(&result, &body) {
                    Ok(path) => {
                        let _ = crate::platform::show_in_folder(&path);
                        format!("Saved {}", path.display())
                    }
                    Err(e) => format!("Export failed: {e}"),
                },
            };
            let _ = tx.send_blocking(crate::AppMsg::Ui(Box::new(move |s| s.push_toast(message))));
            if let Some(wake) = waker {
                wake();
            }
        });
    }

    pub fn export_quiz_flashcards(&mut self, missed_only: bool) {
        let Some(quiz) = &self.quiz else { return };
        let Some(result) = quiz.attempt_result.clone() else {
            return;
        };
        let title = quiz
            .summary
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Quiz".into());
        self.spawn_bg(move |tx, waker| {
            let cards = crate::flashcards::from_quiz_result(&title, &result, missed_only);
            let message = if cards.is_empty() {
                if missed_only {
                    "No missed questions to export as flashcards".to_owned()
                } else {
                    "No questions available to export as flashcards".to_owned()
                }
            } else {
                match crate::flashcards::export_anki_tsv(&title, &cards) {
                    Ok(path) => {
                        let _ = crate::platform::show_in_folder(&path);
                        format!("Exported {} Anki flashcards to {}", cards.len(), path.display())
                    }
                    Err(e) => format!("Flashcard export failed: {e}"),
                }
            };
            let _ = tx.send_blocking(crate::AppMsg::Ui(Box::new(move |s| s.push_toast(message))));
            if let Some(wake) = waker {
                wake();
            }
        });
    }

    pub fn start_quiz_flashcard_drill(&mut self, missed_only: bool) {
        let Some(quiz) = &self.quiz else { return };
        let Some(result) = quiz.attempt_result.as_ref() else {
            return;
        };
        let title = quiz
            .summary
            .as_ref()
            .map(|s| s.name.clone())
            .unwrap_or_else(|| "Quiz".into());
        let mut questions: Vec<_> = result
            .questions
            .iter()
            .filter(|q| !missed_only || q.correct == Some(false))
            .cloned()
            .collect();
        // Put questions with interactive choices or released answers first.
        questions.sort_by_key(|q| {
            let has_answer = !q.options.is_empty()
                || !q.matches.is_empty()
                || !q.blanks.is_empty()
                || !q.order_items.is_empty()
                || !q.answers.is_empty();
            !has_answer
        });
        match crate::flashcards::FlashcardDrill::from_quiz_questions(title, questions) {
            Some(drill) => self.flashcard_drill = Some(drill),
            None => self.push_toast(if missed_only {
                "No missed questions to drill for this attempt"
            } else {
                "No questions available to drill"
            }),
        }
    }
}

#[test]
fn quiz_exports_keep_review_details_separate_from_responses() {
    use crate::quiz::{QuizResultMatch, QuizResultOption, parse_attempt_result_html};
    let mut result = parse_attempt_result_html(
        r#"
        <div class="updated-submission-question-header">Question 1
        <td class="dlay_r">1 / 2 points</td>
        <d2l-html-block html="Choose two"></d2l-html-block></div>
        <div class="updated-submission-question-header">Question 2
        <td class="dlay_r">1 / 1 points</td>
        <d2l-html-block html="Explain"></d2l-html-block></div>
        <div class="updated-submission-question-header">Question 3
        <d2l-html-block html="Match these"></d2l-html-block></div>"#,
        1,
        2,
        3,
    );
    let first = &mut result.questions[0];
    first.feedback = Some("Try again".into());
    for (label, selected) in [("Chosen", true), ("Expected", false)] {
        first.options.push(QuizResultOption {
            label: label.into(),
            label_doc: None,
            selected,
            is_multi: true,
            correct_mark: None,
            is_expected: true,
        });
    }
    result.questions[1].answers.push("Written response".into());
    result.questions[2].matches.push(QuizResultMatch {
        choice_num: "1".into(),
        choice_label: "Paris".into(),
        prompt: "France".into(),
        correct: None,
    });
    let answers = Export::Answers.markdown("Practice", &result).unwrap();
    assert!(
        answers.contains("Chosen")
            && answers.contains("Written response")
            && answers.contains("France → 1 Paris")
    );
    assert!(!answers.contains("Expected") && !answers.contains("Try again"));
    let missed = Export::Missed.markdown("Practice", &result).unwrap();
    assert!(
        missed.contains("Choose two")
            && missed.contains("Expected")
            && missed.contains("Try again")
    );
    assert!(!missed.contains("Explain") && !missed.contains("Paris"));
    let full = Export::Full.markdown("Practice", &result).unwrap();
    assert!(full.contains("Expected") && full.contains("Explain") && full.contains("Paris"));
    result.questions.remove(0);
    assert!(Export::Missed.markdown("Practice", &result).is_none());
}

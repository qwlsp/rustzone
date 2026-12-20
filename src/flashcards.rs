//! Flashcard extraction from quiz attempts and Markdown study notes, Anki TSV export,
//! and lightweight built-in Quick Drill state.
use crate::{
    cache,
    quiz::{QuizAttemptResult, QuizResultQuestion},
};
use anyhow::Result;
use std::{
    collections::{HashSet, VecDeque},
    fs,
    io::Write as _,
    path::PathBuf,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flashcard {
    pub front: String,
    pub back: String,
    pub tag: String,
}

#[derive(Clone, Debug)]
pub enum DrillCard {
    Quiz(QuizResultQuestion),
    Note(Flashcard),
}

#[derive(Clone, Debug)]
pub struct FlashcardDrill {
    pub title: String,
    pub queue: VecDeque<DrillCard>,
    pub flipped: bool,
    pub picked_options: HashSet<usize>,
    pub order_perm: Vec<usize>,
    pub order_target: Option<(usize, bool)>,
    pub order_picker: Option<usize>,
    pub blank_edits: Vec<rune::TextEdit>,
    pub card_seq: u64,
    pub mastered: usize,
    pub total: usize,
}

impl FlashcardDrill {
    fn init_card_inputs(card: Option<&DrillCard>) -> (Vec<usize>, Vec<rune::TextEdit>) {
        match card {
            Some(DrillCard::Quiz(q)) => (
                (0..q.order_items.len()).collect(),
                (0..q.blanks.len()).map(|_| rune::TextEdit::default()).collect(),
            ),
            _ => (Vec::new(), Vec::new()),
        }
    }

    pub fn new(title: String, cards: Vec<Flashcard>) -> Option<Self> {
        if cards.is_empty() {
            return None;
        }
        let total = cards.len();
        let queue: VecDeque<DrillCard> = cards.into_iter().map(DrillCard::Note).collect();
        let (order_perm, blank_edits) = Self::init_card_inputs(queue.front());
        Some(Self {
            title,
            queue,
            flipped: false,
            picked_options: HashSet::new(),
            order_perm,
            order_target: None,
            order_picker: None,
            blank_edits,
            card_seq: 1,
            mastered: 0,
            total,
        })
    }

    pub fn from_quiz_questions(title: String, questions: Vec<QuizResultQuestion>) -> Option<Self> {
        if questions.is_empty() {
            return None;
        }
        let total = questions.len();
        let queue: VecDeque<DrillCard> = questions.into_iter().map(DrillCard::Quiz).collect();
        let (order_perm, blank_edits) = Self::init_card_inputs(queue.front());
        Some(Self {
            title,
            queue,
            flipped: false,
            picked_options: HashSet::new(),
            order_perm,
            order_target: None,
            order_picker: None,
            blank_edits,
            card_seq: 1,
            mastered: 0,
            total,
        })
    }

    pub fn current(&self) -> Option<&DrillCard> {
        self.queue.front()
    }

    pub fn toggle_option(&mut self, ix: usize, is_multi: bool) {
        if self.flipped {
            return;
        }
        if is_multi {
            if !self.picked_options.remove(&ix) {
                self.picked_options.insert(ix);
            }
        } else {
            self.picked_options.clear();
            self.picked_options.insert(ix);
        }
    }

    pub fn reorder_item(&mut self, from_pos: usize, to_pos: usize) {
        if self.flipped
            || from_pos >= self.order_perm.len()
            || to_pos >= self.order_perm.len()
            || from_pos == to_pos
        {
            return;
        }
        let item = self.order_perm.remove(from_pos);
        self.order_perm.insert(to_pos, item);
        self.order_target = None;
        self.order_picker = None;
    }

    pub fn flip(&mut self) {
        if !self.queue.is_empty() {
            self.flipped = !self.flipped;
            self.order_target = None;
            self.order_picker = None;
        }
    }

    pub fn mark_got_it(&mut self) {
        if self.queue.pop_front().is_some() {
            self.mastered += 1;
            self.flipped = false;
            self.picked_options.clear();
            let (order_perm, blank_edits) = Self::init_card_inputs(self.queue.front());
            self.order_perm = order_perm;
            self.order_target = None;
            self.order_picker = None;
            self.blank_edits = blank_edits;
            self.card_seq = self.card_seq.wrapping_add(1);
        }
    }

    pub fn mark_review_again(&mut self) {
        if let Some(card) = self.queue.pop_front() {
            self.queue.push_back(card);
            self.flipped = false;
            self.picked_options.clear();
            let (order_perm, blank_edits) = Self::init_card_inputs(self.queue.front());
            self.order_perm = order_perm;
            self.order_target = None;
            self.order_picker = None;
            self.blank_edits = blank_edits;
            self.card_seq = self.card_seq.wrapping_add(1);
        }
    }

    pub fn is_finished(&self) -> bool {
        self.queue.is_empty()
    }
}

/// Extracts flashcards from a quiz attempt result. If `missed_only` is true, only
/// incorrect questions are included.
pub fn from_quiz_result(
    quiz_title: &str,
    result: &QuizAttemptResult,
    missed_only: bool,
) -> Vec<Flashcard> {
    let tag = sanitize_tag(quiz_title);
    let mut cards = Vec::new();
    for q in &result.questions {
        if missed_only && q.correct != Some(false) {
            continue;
        }
        let front = q
            .prompt_doc
            .as_ref()
            .map(|d| d.to_markdown())
            .unwrap_or_else(|| q.prompt.clone())
            .trim()
            .to_owned();
        if front.is_empty() {
            continue;
        }
        let mut back_parts = Vec::new();
        for opt in &q.options {
            if opt.is_expected || (opt.selected && opt.correct_mark == Some(true)) {
                let text = opt
                    .label_doc
                    .as_ref()
                    .map(|d| d.to_markdown())
                    .unwrap_or_else(|| opt.label.clone());
                back_parts.push(text.trim().to_owned());
            }
        }
        for pair in &q.matches {
            back_parts.push(format!("{} -> {}", pair.prompt, pair.choice_label));
        }
        for (bi, blank) in q.blanks.iter().enumerate() {
            if let Some(exp) = &blank.expected {
                if q.blanks.len() == 1 {
                    back_parts.push(exp.clone());
                } else {
                    back_parts.push(format!("Blank {}: {exp}", bi + 1));
                }
            }
        }
        if !q.order_items.is_empty() {
            let mut sorted: Vec<_> = q.order_items.iter().collect();
            sorted.sort_by_key(|it| {
                it.expected_rank
                    .as_deref()
                    .and_then(|s| s.parse::<usize>().ok())
                    .unwrap_or(usize::MAX)
            });
            for (i, item) in sorted.iter().enumerate() {
                let rank = item
                    .expected_rank
                    .clone()
                    .unwrap_or_else(|| (i + 1).to_string());
                back_parts.push(format!("{rank}. {}", item.label));
            }
        }
        if back_parts.is_empty() && !q.answers.is_empty() {
            back_parts.extend(q.answers.iter().map(|a| a.trim().to_owned()));
        }
        if let Some(fb) = &q.feedback
            && !fb.trim().is_empty()
        {
            back_parts.push(format!("Feedback: {}", fb.trim()));
        }
        if back_parts.is_empty() {
            back_parts.push("Review this question in the quiz attempt.".into());
        }
        cards.push(Flashcard {
            front,
            back: back_parts.join("\n"),
            tag: tag.clone(),
        });
    }
    cards
}

/// Extracts flashcards from Markdown study notes. Supports:
/// - `Q: ...` followed by `A: ...`
/// - `## Question` followed by non-empty lines until the next heading
pub fn from_markdown_note(topic_title: &str, markdown: &str) -> Vec<Flashcard> {
    let tag = sanitize_tag(topic_title);
    let mut cards = Vec::new();
    let lines: Vec<&str> = markdown.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let trimmed = lines[i].trim();
        if let Some(q) = trimmed
            .strip_prefix("Q:")
            .or_else(|| trimmed.strip_prefix("q:"))
        {
            let front = q.trim().to_owned();
            let mut answer_lines = Vec::new();
            i += 1;
            while i < lines.len() {
                let next = lines[i].trim();
                if let Some(a) = next
                    .strip_prefix("A:")
                    .or_else(|| next.strip_prefix("a:"))
                {
                    answer_lines.push(a.trim().to_owned());
                    i += 1;
                    while i < lines.len() {
                        let cont = lines[i].trim();
                        if cont.is_empty()
                            || cont.starts_with("Q:")
                            || cont.starts_with("q:")
                            || cont.starts_with('#')
                        {
                            break;
                        }
                        answer_lines.push(cont.to_owned());
                        i += 1;
                    }
                    break;
                }
                if next.is_empty() {
                    i += 1;
                    continue;
                }
                break;
            }
            if !front.is_empty() && !answer_lines.is_empty() {
                cards.push(Flashcard {
                    front,
                    back: answer_lines.join("\n"),
                    tag: tag.clone(),
                });
            }
            continue;
        }
        if let Some(heading) = trimmed.strip_prefix("## ") {
            let front = heading.trim().to_owned();
            i += 1;
            let mut body = Vec::new();
            while i < lines.len() {
                let next = lines[i].trim();
                if next.starts_with('#') {
                    break;
                }
                if !next.is_empty() {
                    body.push(next.to_owned());
                }
                i += 1;
            }
            if !front.is_empty() && !body.is_empty() {
                cards.push(Flashcard {
                    front,
                    back: body.join("\n"),
                    tag: tag.clone(),
                });
            }
            continue;
        }
        i += 1;
    }
    cards
}

fn sanitize_tag(raw: &str) -> String {
    let tag: String = raw
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let trimmed = tag.trim_matches('_');
    if trimmed.is_empty() {
        "rustzone".into()
    } else {
        trimmed.to_owned()
    }
}

fn tsv_cell(s: &str) -> String {
    s.replace('\t', " ").replace('\r', "").replace('\n', "<br>")
}

/// Exports flashcards to an Anki-ready UTF-8 TSV file (`front\tback\ttag`).
pub fn export_anki_tsv(name: &str, cards: &[Flashcard]) -> Result<PathBuf> {
    let dir = cache::downloads_dir();
    fs::create_dir_all(&dir)?;
    let slug = cache::sanitize_name(name, "flashcards", 48)
        .to_lowercase()
        .replace(' ', "-");
    let path = dir.join(format!(
        "flashcards-{slug}-{}.tsv",
        crate::api::now_unix_secs()
    ));
    let mut options = fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.write(true).create_new(true).open(&path)?;
    writeln!(file, "#separator:tab")?;
    writeln!(file, "#html:true")?;
    writeln!(file, "#tags column:3")?;
    for card in cards {
        writeln!(
            file,
            "{}\t{}\t{}",
            tsv_cell(&card.front),
            tsv_cell(&card.back),
            tsv_cell(&card.tag)
        )?;
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_qa_and_heading_flashcards_and_drills() {
        let md = "\
Q: What is ACID?
A: Atomicity, Consistency, Isolation, Durability

## CAP Theorem
A distributed store can guarantee at most two of Consistency, Availability, and Partition tolerance.
";
        let cards = from_markdown_note("Databases", md);
        assert_eq!(cards.len(), 2);
        assert_eq!(cards[0].front, "What is ACID?");
        assert!(cards[0].back.contains("Atomicity"));
        assert_eq!(cards[1].front, "CAP Theorem");

        let mut drill = FlashcardDrill::new("Databases".into(), cards).unwrap();
        assert!(matches!(
            drill.current(),
            Some(DrillCard::Note(c)) if c.front == "What is ACID?"
        ));
        drill.flip();
        assert!(drill.flipped);
        drill.mark_review_again();
        assert!(matches!(
            drill.current(),
            Some(DrillCard::Note(c)) if c.front == "CAP Theorem"
        ));
        drill.mark_got_it();
        assert_eq!(drill.mastered, 1);
        assert!(matches!(
            drill.current(),
            Some(DrillCard::Note(c)) if c.front == "What is ACID?"
        ));
        drill.mark_got_it();
        assert!(drill.is_finished());
    }
}

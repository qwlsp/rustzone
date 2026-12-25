use crate::{
    quiz::QuizAttemptResult,
    reader::{Block, Document},
};
use std::{
    collections::HashMap,
    fmt::Write,
    io::Write as _,
    path::{Path, PathBuf},
};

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

    fn save_pdf(self, result: &QuizAttemptResult, pdf_bytes: &[u8]) -> std::io::Result<PathBuf> {
        let dir = crate::cache::downloads_dir();
        std::fs::create_dir_all(&dir)?;
        let name = self.label().to_lowercase().replace(' ', "-");
        let path = dir.join(format!(
            "quiz-{}-attempt-{}-{name}-{}.pdf",
            result.quiz_id,
            result.attempt_id,
            crate::api::now_unix_secs()
        ));
        crate::cache::export_file(&path, pdf_bytes)
    }

    pub fn pdf(
        self,
        title: &str,
        result: &QuizAttemptResult,
        images: &HashMap<String, PathBuf>,
    ) -> Option<Vec<u8>> {
        let mut pdf = PdfBuilder::new(title);
        pdf.document_header(title, self, &result.attempt_score);

        let mut included = false;
        for q in &result.questions {
            if self == Self::Missed && q.correct != Some(false) {
                continue;
            }
            included = true;
            pdf.group(20.0, |pdf| {
                let score_text = if self != Self::Answers {
                    q.score.as_str()
                } else {
                    ""
                };
                pdf.question_header(q.number, score_text);

                if self != Self::Answers {
                    let diagram = match &q.prompt_doc {
                        Some(doc)
                            if doc.blocks.iter().all(|b| matches!(b, Block::Paragraph(_))) =>
                        {
                            pdf.sort_steps(&doc.to_markdown())
                        }
                        None => pdf.sort_steps(&q.prompt),
                        _ => false,
                    };
                    if !diagram {
                        if let Some(doc) = &q.prompt_doc {
                            pdf.doc(doc, images, 0.0);
                        } else {
                            pdf.paragraph(&q.prompt, 10.5, 0.0);
                        }
                    }
                    pdf.gap(4.0);
                }

                let mut answered = false;
                for (oi, opt) in q.options.iter().enumerate() {
                    if self == Self::Answers && !opt.selected {
                        continue;
                    }
                    answered |= opt.selected;
                    let letter = (b'A' + (oi % 26) as u8) as char;
                    let review = self != Self::Answers;
                    let expected = review && opt.is_expected;
                    let status = if review && opt.selected {
                        opt.correct_mark.or(expected.then_some(true))
                    } else {
                        None
                    };
                    pdf.group(4.0, |pdf| {
                        pdf.badge(&letter.to_string(), opt.selected);
                        if expected && !opt.selected {
                            pdf.status(Some(true));
                        } else {
                            pdf.status(status);
                        }
                        let indent = 48.0;
                        let doc = opt.label_doc.as_ref();
                        let plain = doc.and_then(|d| match d.blocks.as_slice() {
                            [Block::Paragraph(spans)] => Some(crate::reader::plain(spans)),
                            _ => None,
                        });
                        let label = plain.as_deref().unwrap_or(&opt.label).trim();
                        if label.contains("return ")
                            && label.contains(';')
                            && doc.is_none_or(|d| {
                                d.blocks.iter().all(|b| matches!(b, Block::Paragraph(_)))
                            })
                        {
                            pdf.code_block(label, indent - 12.0);
                        } else if let Some(doc) =
                            doc.filter(|d| plain.is_none() && !d.blocks.is_empty())
                        {
                            pdf.doc(doc, images, indent);
                        } else if !pdf.sequence(label, indent, expected) {
                            pdf.gap(3.0);
                            pdf.line(label, 10.0, indent, expected || opt.selected, false);
                        }
                        pdf.y = pdf.y.min(PdfBuilder::TOP - 19.0);
                    });
                }

                for pair in &q.matches {
                    pdf.group(6.0, |pdf| {
                        pdf.status((self != Self::Answers).then_some(pair.correct).flatten());
                        let choice = format!("{} {}", pair.choice_num, pair.choice_label);
                        pdf.connection(&pair.prompt, choice.trim());
                    });
                }

                for (i, blank) in q.blanks.iter().enumerate() {
                    answered |= !blank.user_answer.is_empty();
                    pdf.group(5.0, |pdf| {
                        pdf.badge(&(i + 1).to_string(), false);
                        pdf.correction(
                            self,
                            &blank.user_answer,
                            blank.expected.as_deref(),
                            blank.correct,
                        );
                    });
                }

                for item in &q.order_items {
                    answered |= !item.user_rank.is_empty();
                    pdf.group(5.0, |pdf| {
                        let rank = item.user_rank.trim();
                        let expected = item
                            .expected_rank
                            .as_deref()
                            .filter(|_| self != Self::Answers && item.correct != Some(true));
                        let short = |v: &str| v.len() <= 3 && v.bytes().all(|b| b.is_ascii_digit());
                        if short(rank) && expected.is_none_or(short) {
                            if self != Self::Answers {
                                pdf.status(item.correct);
                            }

                            pdf.badge(if rank.is_empty() { "-" } else { rank }, !rank.is_empty());
                            if let Some(key) = expected {
                                pdf.arrow(45.0);
                                pdf.badge_at(key, false, 75.0);
                            }
                            pdf.gap(3.0);
                            pdf.line(&item.label, 10.5, 105.0, true, false);
                        } else {
                            pdf.correction(self, rank, expected, item.correct);
                            pdf.line(&item.label, 10.0, 48.0, false, false);
                        }
                    });
                }

                if q.blanks.is_empty() {
                    for (i, answer) in q.answers.iter().enumerate() {
                        pdf.group(5.0, |pdf| {
                            pdf.badge(&(i + 1).to_string(), true);
                            pdf.gap(3.0);
                            pdf.paragraph(answer, 10.0, 48.0);
                        });
                    }
                }

                if !answered
                    && q.matches.is_empty()
                    && q.answers.is_empty()
                    && q.blanks.is_empty()
                    && q.order_items.is_empty()
                    && (self == Self::Answers || q.options.is_empty())
                {
                    pdf.line("Unanswered", 9.5, 0.0, false, true);
                }
            });
        }

        included.then(|| pdf.finish())
    }
}

struct PdfImage {
    width: u32,
    height: u32,
    zlib_gray: Vec<u8>,
}

struct PdfBuilder {
    title: String,
    pages: Vec<Vec<u8>>,
    images: Vec<PdfImage>,
    cur: Vec<u8>,
    y: f32,
}

impl PdfBuilder {
    const PAGE_W: f32 = 595.0; // A4
    const PAGE_H: f32 = 842.0;
    const MARGIN_X: f32 = 52.0;
    const MARGIN_TOP: f32 = 54.0;
    const MARGIN_BOTTOM: f32 = 54.0;
    const CONTENT_W: f32 = Self::PAGE_W - Self::MARGIN_X * 2.0;

    fn new(title: &str) -> Self {
        Self {
            title: sanitize_pdf_text(title),
            pages: Vec::new(),
            images: Vec::new(),
            cur: Vec::new(),
            y: Self::PAGE_H - Self::MARGIN_TOP,
        }
    }

    fn new_page(&mut self) {
        if !self.cur.is_empty() {
            self.pages.push(std::mem::take(&mut self.cur));
        }
        self.y = Self::PAGE_H - Self::MARGIN_TOP;
    }

    fn ensure_space(&mut self, height: f32) {
        if self.y - height < Self::MARGIN_BOTTOM && !self.cur.is_empty() {
            self.new_page();
        }
    }

    fn gap(&mut self, pts: f32) {
        self.y -= pts;
        if self.y < Self::MARGIN_BOTTOM {
            self.new_page();
        }
    }

    fn rule(&mut self, gray: f32, width: f32) {
        self.ensure_space(8.0);
        let y = self.y;
        let _ = writeln!(
            self.cur,
            "q {gray:.2} {gray:.2} {gray:.2} RG {width:.2} w {:.2} {:.2} m {:.2} {:.2} l S Q",
            Self::MARGIN_X,
            y,
            Self::PAGE_W - Self::MARGIN_X,
            y
        );
        self.y -= 6.0;
    }

    const TOP: f32 = Self::PAGE_H - Self::MARGIN_TOP;

    // Lay out once at the page origin, then translate the entire group if it fits.
    // Image indices must remain global across nested groups.
    fn group(&mut self, gap: f32, draw: impl FnOnce(&mut Self)) {
        let mut part = Self::new("");
        part.images = std::mem::take(&mut self.images);
        draw(&mut part);
        self.images = part.images;
        if !part.pages.is_empty() {
            self.new_page();
            self.pages.extend(part.pages);
            self.cur = part.cur;
            self.y = part.y;
            return;
        }
        let height = Self::TOP - part.y;
        self.ensure_space(height + gap);
        if !self.cur.is_empty() {
            self.y -= gap;
        }
        let _ = writeln!(self.cur, "q 1 0 0 1 0 {:.2} cm", self.y - Self::TOP);
        self.cur.extend(part.cur);
        self.cur.extend_from_slice(b"Q\n");
        self.y -= height;
    }

    fn document_header(&mut self, title: &str, mode: Export, score: &str) {
        let percent = score.split_whitespace().find(|value| {
            value
                .strip_suffix('%')
                .is_some_and(|n| n.replace(',', ".").parse::<f32>().is_ok())
        });
        let value = match mode {
            Export::Full => percent.unwrap_or(score.trim()),
            _ => mode.label(),
        };
        let value = sanitize_pdf_text(value);
        let size = if mode == Export::Full { 18.0 } else { 10.0 };
        let width = bold_width(&value, size);
        let inline = width <= 145.0;
        if inline && !value.is_empty() {
            let _ = writeln!(
                self.cur,
                "BT 0 g /F2 {size} Tf {:.2} {:.2} Td ({}) Tj ET",
                Self::PAGE_W - Self::MARGIN_X - width,
                self.y - 18.0,
                pdf_escape(&value)
            );
        }
        let available = if inline && width > 0.0 {
            Self::CONTENT_W - width - 20.0
        } else {
            Self::CONTENT_W
        };
        let title = sanitize_pdf_text(&title.split_whitespace().collect::<Vec<_>>().join(" "));
        let mut limit = (available / 5.0) as usize;
        let lines = loop {
            let lines = wrap_words(&title, limit);
            if lines.iter().all(|line| bold_width(line, 18.0) <= available) {
                break lines;
            }
            limit -= 1;
        };
        for line in lines {
            self.ensure_space(23.0);
            let _ = writeln!(
                self.cur,
                "BT 0 g /F2 18 Tf {} {} Td ({}) Tj ET",
                Self::MARGIN_X,
                self.y - 18.0,
                pdf_escape(&line)
            );
            self.y -= 23.0;
        }
        if title.is_empty() {
            self.gap(23.0);
        }
        if !inline {
            self.line(&value, 10.0, 0.0, false, true);
        }
        self.gap(8.0);
        self.rule(0.65, 0.5);
    }

    fn question_header(&mut self, number: usize, score: &str) {
        let top = self.y;
        self.line(&format!("Q{number:02}"), 12.0, 0.0, true, false);
        if !score.is_empty() {
            self.y = top - 2.0;
            self.line(score, 9.0, 48.0, false, true);
        }
        self.gap(6.0);
    }

    fn badge(&mut self, label: &str, filled: bool) {
        self.badge_at(label, filled, 19.0);
    }

    fn badge_at(&mut self, label: &str, filled: bool, offset: f32) {
        let (paint, ink) = if filled {
            ("0 g f", 1)
        } else {
            ("0.55 G S", 0)
        };
        let x = Self::MARGIN_X + offset;
        let _ = writeln!(
            self.cur,
            "q 0.7 w {x} {} 18 18 re {paint} {ink} g BT /F2 9 Tf {} {} Td ({label}) Tj ET Q",
            self.y - 18.0,
            x + 9.0 - label.len() as f32 * 3.0,
            self.y - 12.0
        );
    }

    fn arrow(&mut self, offset: f32) {
        let _ = writeln!(
            self.cur,
            "q 1 0 0 1 {} {} cm 1 J 1 w 0 0 m 16 0 l S 15 3.4 m 22 0 l 15 -3.4 l 16 0 l h f Q",
            Self::MARGIN_X + offset,
            self.y - 9.0
        );
    }

    fn status(&mut self, correct: Option<bool>) {
        let path = match correct {
            Some(true) => "1 0 m 5 -4 l 12 5 l",
            Some(false) => "2 4 m 10 -4 l 2 -4 m 10 4 l",
            None => return,
        };
        let _ = writeln!(
            self.cur,
            "q 1 0 0 1 {} {} cm 1 J 1 j 1.45 w {path} S Q",
            Self::MARGIN_X,
            self.y - 9.0
        );
    }

    // Only abbreviate known wording. Keep arbitrary prompts and rich content intact.
    fn sort_steps(&mut self, prompt: &str) -> bool {
        let text = prompt.split_whitespace().collect::<Vec<_>>().join(" ");
        let Some((initial, rest)) = text
            .strip_prefix("An array contains the following: ")
            .and_then(|s| s.split_once(". The "))
        else {
            return false;
        };
        let Some((algorithm, rest)) =
            rest.split_once(" algorithm is applied to it. The first step (i = ")
        else {
            return false;
        };
        let Some((index, rest)) = rest.split_once(") is: ") else {
            return false;
        };
        let Some((first, question)) = rest.split_once(". What is the ") else {
            return false;
        };
        if !matches!(algorithm, "selection sort" | "insertion sort")
            || !matches!(index, "0" | "1")
            || !matches!(
                question,
                "second step (i = 1)?"
                    | "second step (i = 2)?"
                    | "resultant array after the second iteration or step (i = 2)?"
            )
            || !Self::valid_sequence(initial)
            || !Self::valid_sequence(first)
        {
            return false;
        }
        self.line(
            if algorithm == "selection sort" {
                "Selection sort"
            } else {
                "Insertion sort"
            },
            11.0,
            0.0,
            true,
            false,
        );
        self.gap(6.0);
        for (label, values) in [
            ("Start".to_owned(), initial),
            (format!("i = {index}"), first),
        ] {
            let top = self.y;
            self.gap(3.0);
            self.line(&label, 9.5, 0.0, false, true);
            self.y = top;
            self.sequence(values, 48.0, false);
            self.gap(3.0);
        }
        self.gap(5.0);
        self.line(
            &format!("Step 2 {}", &question[question.find('(').unwrap()..]),
            10.0,
            0.0,
            true,
            false,
        );
        true
    }

    fn valid_sequence(label: &str) -> bool {
        let cells = label.split(',').map(str::trim);
        (3..=13).contains(&cells.clone().count())
            && cells
                .into_iter()
                .all(|v| v.len() <= 4 && v.parse::<i32>().is_ok())
    }

    fn sequence(&mut self, label: &str, indent: f32, bold: bool) -> bool {
        if !Self::valid_sequence(label) {
            return false;
        }
        let cells = label.split(',').map(str::trim);
        let x = Self::MARGIN_X + indent;
        let font = if bold { "F2" } else { "F1" };
        for (i, v) in cells.enumerate() {
            let left = x + i as f32 * 32.0;
            let _ = writeln!(
                self.cur,
                "q 0.5 w 0.45 G {left} {} 32 18 re S BT /{font} 10 Tf {} {} Td ({v}) Tj ET Q",
                self.y - 18.0,
                left + 16.0 - v.len() as f32 * 2.78,
                self.y - 12.5
            );
        }
        self.y -= 19.0;
        true
    }

    fn connection(&mut self, left: &str, right: &str) {
        if left.chars().count() <= 20 && !left.contains('\n') && !left.trim().is_empty() {
            self.arrow(180.0);
            self.gap(3.0);
            let top = self.y;
            self.line(left, 10.0, 48.0, false, false);
            self.y = top;
            self.line(right, 10.0, 214.0, true, false);
            return;
        }
        self.gap(3.0);
        self.line(left, 10.0, 48.0, false, false);
        self.gap(3.0);
        self.arrow(48.0);
        self.gap(3.0);
        self.line(right, 10.0, 80.0, true, false);
    }

    fn correction(
        &mut self,
        mode: Export,
        answer: &str,
        expected: Option<&str>,
        correct: Option<bool>,
    ) {
        let answer = if answer.is_empty() {
            "Unanswered"
        } else {
            answer
        };
        if mode != Export::Answers {
            self.status(correct);
            if let Some(expected) = expected
                && correct != Some(true)
            {
                self.connection(answer, expected);
                return;
            }
        }
        self.gap(3.0);
        self.line(answer, 10.0, 48.0, false, false);
    }

    fn line(&mut self, text: &str, size: f32, indent: f32, bold: bool, muted: bool) {
        let font = if bold { "/F2" } else { "/F1" };
        let gray = if muted { 0.38 } else { 0.0 };
        self.write_wrapped(text, size, indent, font, gray, size * 1.42);
    }

    fn paragraph(&mut self, text: &str, size: f32, indent: f32) {
        self.write_wrapped(text, size, indent, "/F1", 0.0, size * 1.44);
    }

    fn code_block(&mut self, code: &str, indent: f32) {
        let font_size = 9.0;
        let leading = 12.5;
        let avail = (Self::CONTENT_W - indent - 16.0).max(120.0);
        let max_chars = (avail / (font_size * 0.6)).floor().max(20.0) as usize;
        self.gap(2.0);
        for raw in code.lines() {
            let clean = sanitize_pdf_text(raw);
            if clean.is_empty() {
                self.gap(leading * 0.7);
            } else {
                for chunk in wrap_chars(&clean, max_chars) {
                    self.ensure_space(leading + 2.0);
                    let _ = writeln!(
                        self.cur,
                        "BT 0 0 0 rg /F3 {:.2} Tf {:.2} {:.2} Td ({}) Tj ET",
                        font_size,
                        Self::MARGIN_X + indent + 12.0,
                        self.y - font_size,
                        pdf_escape(&chunk)
                    );
                    self.y -= leading;
                }
            }
        }
        self.gap(4.0);
    }

    fn doc(&mut self, doc: &Document, images: &HashMap<String, PathBuf>, indent: f32) {
        for block in &doc.blocks {
            match block {
                Block::Heading { level, text } => {
                    let size = match level {
                        1 => 13.0,
                        2 => 11.5,
                        _ => 10.5,
                    };
                    self.gap(3.0);
                    self.line(&crate::reader::plain(text), size, indent, true, false);
                }
                Block::Paragraph(spans) => {
                    let t = crate::reader::plain(spans);
                    if !t.trim().is_empty() {
                        self.paragraph(&t, 10.2, indent);
                        self.gap(3.0);
                    }
                }
                Block::Item {
                    marker,
                    depth,
                    text,
                } => {
                    let extra = indent + (*depth as f32) * 12.0 + 10.0;
                    self.paragraph(
                        &format!("{marker} {}", crate::reader::plain(text)),
                        10.0,
                        extra,
                    );
                }
                Block::Quote(spans) => {
                    let t = crate::reader::plain(spans);
                    if !t.trim().is_empty() {
                        self.line(&t, 9.8, indent + 14.0, false, true);
                        self.gap(3.0);
                    }
                }
                Block::Code(code) => self.code_block(code, indent),
                Block::Table(rows) => {
                    for (ri, r) in rows.iter().enumerate() {
                        let line = r
                            .iter()
                            .map(|c| crate::reader::plain(&c.text).trim().to_owned())
                            .collect::<Vec<_>>()
                            .join("  |  ");
                        self.line(&line, 9.5, indent + 6.0, ri == 0, false);
                    }
                    self.gap(4.0);
                }
                Block::Image { url, alt } => {
                    if let Some(path) = images.get(url)
                        && self.embed_image_file(path, indent)
                    {
                        self.gap(6.0);
                    } else if !alt.trim().is_empty() {
                        self.line(
                            &format!("[Image: {}]", alt.trim()),
                            9.2,
                            indent,
                            false,
                            true,
                        );
                    }
                }
                Block::Embed { title, url } => {
                    let label = if title.trim().is_empty() { url } else { title };
                    self.line(&format!("[Link: {label}]"), 9.2, indent, false, true);
                }
                Block::Rule => self.rule(0.80, 0.5),
            }
        }
    }

    fn embed_image_file(&mut self, path: &Path, indent: f32) -> bool {
        let Ok(bytes) = std::fs::read(path) else {
            return false;
        };
        let Some(mut img) = image::ImageReader::new(std::io::Cursor::new(&bytes))
            .with_guessed_format()
            .ok()
            .and_then(crate::api::decode_image)
        else {
            return false;
        };
        if img.width() == 0 || img.height() == 0 {
            return false;
        }
        if img.width() > 1600 || img.height() > 1600 {
            img = img.resize(1600, 1600, image::imageops::FilterType::Triangle);
        }
        let gray = img.to_luma_alpha8();
        let (w, h) = gray.dimensions();
        let pixels: Vec<u8> = gray
            .pixels()
            .map(|px| {
                let a = u16::from(px[1]);
                ((u16::from(px[0]) * a + 255 * (255 - a)) / 255) as u8
            })
            .collect();
        let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        if encoder.write_all(&pixels).is_err() {
            return false;
        }
        let Ok(zlib_gray) = encoder.finish() else {
            return false;
        };
        let img_idx = self.images.len();
        self.images.push(PdfImage {
            width: w,
            height: h,
            zlib_gray,
        });

        let max_w = (Self::CONTENT_W - indent).clamp(120.0, 460.0);
        let max_h = 280.0f32;
        let aspect = h as f32 / w as f32;
        let mut draw_w = (w as f32 * 0.75).min(max_w);
        let mut draw_h = draw_w * aspect;
        if draw_h > max_h {
            draw_h = max_h;
            draw_w = draw_h / aspect;
        }
        self.ensure_space(draw_h + 8.0);
        let x = Self::MARGIN_X + indent;
        let y_bot = self.y - draw_h;
        let _ = writeln!(
            self.cur,
            "q {:.2} 0 0 {:.2} {:.2} {:.2} cm /Im{} Do Q",
            draw_w, draw_h, x, y_bot, img_idx
        );
        self.y = y_bot - 4.0;
        true
    }

    fn write_wrapped(
        &mut self,
        text: &str,
        size: f32,
        indent: f32,
        font: &str,
        gray: f32,
        leading: f32,
    ) {
        let avail = (Self::CONTENT_W - indent).max(80.0);
        let avg_char = if font == "/F2" {
            size * 0.56
        } else {
            size * 0.52
        };
        let max_chars = (avail / avg_char).floor().max(16.0) as usize;
        for para in text.lines() {
            let clean = sanitize_pdf_text(para);
            if clean.trim().is_empty() {
                self.gap(leading * 0.45);
                continue;
            }
            for line in wrap_words(&clean, max_chars) {
                self.ensure_space(leading + 2.0);
                let escaped = pdf_escape(&line);
                let _ = writeln!(
                    self.cur,
                    "BT {gray:.2} {gray:.2} {gray:.2} rg {font} {:.2} Tf {:.2} {:.2} Td ({escaped}) Tj ET",
                    size,
                    Self::MARGIN_X + indent,
                    self.y - size
                );
                self.y -= leading;
            }
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if !self.cur.is_empty() || self.pages.is_empty() {
            self.pages.push(self.cur);
        }
        let num_pages = self.pages.len();
        let num_images = self.images.len();

        let img_base = 6usize;
        let page_base = img_base + num_images;

        let mut out = Vec::with_capacity(16 * 1024);
        out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = vec![0usize];

        let mut push_obj = |body: &[u8]| {
            offsets.push(out.len());
            let id = offsets.len() - 1;
            out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        };

        push_obj(b"<< /Type /Catalog /Pages 2 0 R >>");
        let kids: String = (0..num_pages)
            .map(|i| format!("{} 0 R", page_base + 2 * i))
            .collect::<Vec<_>>()
            .join(" ");
        push_obj(format!("<< /Type /Pages /Kids [{kids}] /Count {num_pages} >>").as_bytes());
        push_obj(
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        );
        push_obj(
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
        );
        push_obj(
            b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
        );

        for img in &self.images {
            let mut obj = format!(
                "<< /Type /XObject /Subtype /Image /Width {} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
                img.width,
                img.height,
                img.zlib_gray.len()
            )
            .into_bytes();
            obj.extend_from_slice(&img.zlib_gray);
            obj.extend_from_slice(b"\nendstream");
            push_obj(&obj);
        }

        let xobject_dict = if num_images == 0 {
            String::new()
        } else {
            let refs: String = (0..num_images)
                .map(|i| format!("/Im{i} {} 0 R", img_base + i))
                .collect::<Vec<_>>()
                .join(" ");
            format!(" /XObject << {refs} >>")
        };

        let short_title: String = self.title.chars().take(64).collect();
        for (i, mut stream) in self.pages.into_iter().enumerate() {
            let _ = writeln!(
                stream,
                "q 0.85 0.85 0.85 RG 0.5 w {:.2} 38.0 m {:.2} 38.0 l S Q",
                Self::MARGIN_X,
                Self::PAGE_W - Self::MARGIN_X
            );
            let _ = writeln!(
                stream,
                "BT 0.45 0.45 0.45 rg /F1 8.2 Tf {:.2} 25.0 Td ({}) Tj ET",
                Self::MARGIN_X,
                pdf_escape(&short_title)
            );
            let footer = format!("Page {} of {num_pages}", i + 1);
            let _ = writeln!(
                stream,
                "BT 0.45 0.45 0.45 rg /F1 8.2 Tf {:.2} 25.0 Td ({footer}) Tj ET",
                Self::PAGE_W - Self::MARGIN_X - (footer.len() as f32 * 4.4)
            );
            let content_id = page_base + 2 * i + 1;
            push_obj(
                format!(
                    "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {:.0} {:.0}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >>{xobject_dict} >> /Contents {content_id} 0 R >>",
                    Self::PAGE_W,
                    Self::PAGE_H
                )
                .as_bytes(),
            );
            let mut compressed =
                flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            let _ = compressed.write_all(&stream);
            let data = compressed.finish().unwrap_or(stream);
            let mut obj = format!(
                "<< /Filter /FlateDecode /Length {} >>\nstream\n",
                data.len()
            )
            .into_bytes();
            obj.extend_from_slice(&data);
            obj.extend_from_slice(b"\nendstream");
            push_obj(&obj);
        }

        let xref_offset = out.len();
        out.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes(),
        );
        for &off in &offsets[1..] {
            out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
                offsets.len()
            )
            .as_bytes(),
        );
        out
    }
}

// Advance widths in thousandths of an em for the built-in Helvetica-Bold font.
fn bold_width(text: &str, size: f32) -> f32 {
    const ASCII: [u16; 95] = [
        278, 333, 474, 556, 556, 889, 722, 238, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556,
        556, 556, 556, 556, 556, 556, 556, 556, 333, 333, 584, 584, 584, 611, 975, 722, 722, 722,
        722, 667, 611, 778, 722, 278, 556, 722, 611, 833, 722, 778, 667, 778, 722, 667, 611, 722,
        667, 944, 667, 667, 611, 333, 278, 333, 584, 556, 333, 556, 611, 556, 611, 556, 333, 611,
        611, 278, 278, 556, 278, 889, 611, 611, 611, 611, 389, 556, 333, 611, 556, 778, 556, 556,
        500, 389, 280, 389, 584,
    ];
    text.chars()
        .map(|c| {
            ASCII
                .get((c as usize).wrapping_sub(32))
                .copied()
                .unwrap_or(1000) as f32
        })
        .sum::<f32>()
        * size
        / 1000.0
}

fn sanitize_pdf_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\t' => out.push_str("    "),
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            '–' | '—' | '−' => out.push('-'),
            '“' | '”' => out.push('"'),
            '‘' | '’' => out.push('\''),
            '•' | '·' => out.push('-'),
            '…' => out.push_str("..."),
            '×' => out.push('x'),
            '÷' => out.push('/'),
            '≤' => out.push_str("<="),
            '≥' => out.push_str(">="),
            '≠' => out.push_str("!="),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c if (0xA0..=0xFF).contains(&(c as u32)) => out.push(c),
            _ => out.push(' '),
        }
    }
    out
}

fn pdf_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '(' => out.push_str("\\("),
            ')' => out.push_str("\\)"),
            c if c.is_ascii() => out.push(c),
            c if (0xA0..=0xFF).contains(&(c as u32)) => {
                let _ = write!(out, "\\{:03o}", c as u8);
            }
            _ => out.push(' '),
        }
    }
    out
}

fn wrap_words(s: &str, max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        if cur.is_empty() {
            if word.chars().count() > max_chars {
                out.extend(wrap_chars(word, max_chars));
            } else {
                cur.push_str(word);
            }
        } else if cur.chars().count() + 1 + word.chars().count() <= max_chars {
            cur.push(' ');
            cur.push_str(word);
        } else {
            out.push(std::mem::take(&mut cur));
            if word.chars().count() > max_chars {
                out.extend(wrap_chars(word, max_chars));
            } else {
                cur.push_str(word);
            }
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn wrap_chars(s: &str, max_chars: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in s.chars() {
        cur.push(ch);
        if cur.chars().count() >= max_chars {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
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
        let cached_images = self.page_images.clone();
        let client = self.client.clone();
        self.spawn_bulk(move |tx, waker| {
            // Ensure any quiz images not yet in `page_images` are downloaded before building PDF.
            let mut images = cached_images;
            if let Some(c) = client {
                let missing: Vec<String> = result
                    .questions
                    .iter()
                    .flat_map(|q| {
                        q.prompt_doc
                            .iter()
                            .chain(q.options.iter().filter_map(|o| o.label_doc.as_ref()))
                    })
                    .flat_map(|d| d.blocks.iter())
                    .filter_map(|b| match b {
                        Block::Image { url, .. } if !images.contains_key(url) => Some(url.clone()),
                        _ => None,
                    })
                    .collect();
                if !missing.is_empty() {
                    let fetched = std::sync::Mutex::new(Vec::new());
                    let next = std::sync::atomic::AtomicUsize::new(0);
                    let workers = missing.len().min(4);
                    std::thread::scope(|scope| {
                        for _ in 0..workers {
                            scope.spawn(|| {
                                loop {
                                    let idx =
                                        next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                    let Some(url) = missing.get(idx) else { break };
                                    if let Ok(path) = c.page_image(url) {
                                        fetched
                                            .lock()
                                            .unwrap_or_else(|e| e.into_inner())
                                            .push((url.clone(), path));
                                    }
                                }
                            });
                        }
                    });
                    for (url, path) in fetched.into_inner().unwrap() {
                        images.insert(url, path);
                    }
                }
            }
            let message = match kind.pdf(&title, &result, &images) {
                None => "No missed questions shown for this attempt".to_owned(),
                Some(bytes) => match kind.save_pdf(&result, &bytes) {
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
                        format!(
                            "Exported {} Anki flashcards to {}",
                            cards.len(),
                            path.display()
                        )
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
    let responses = Export::Answers
        .pdf("Practice", &result, &HashMap::new())
        .unwrap();
    fn first_page(pdf: &[u8]) -> String {
        use std::io::Read;
        let marker = b"stream\n";
        let start = pdf.windows(marker.len()).position(|w| w == marker).unwrap() + marker.len();
        let mut page = String::new();
        flate2::read::ZlibDecoder::new(&pdf[start..])
            .read_to_string(&mut page)
            .unwrap();
        page
    }
    let responses = first_page(&responses);
    assert!(responses.contains("Chosen") && responses.contains("Paris"));
    assert!(!responses.contains("Expected") && !responses.contains("Try again"));
    let review = Export::Full
        .pdf("Practice", &result, &HashMap::new())
        .unwrap();
    let review = first_page(&review);
    assert!(!review.contains("Try again") && review.contains("(Expected)"));
    assert!(!review.contains("[Expected]") && !review.contains("[x]"));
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

#[test]
fn quiz_pdf_export_embeds_inline_images_and_produces_valid_pdf() {
    use crate::quiz::parse_attempt_result_html;
    let mut result = parse_attempt_result_html(
        r#"<div class="updated-submission-question-header">Question 1
        <td class="dlay_r">2 / 2 points</td>
        <d2l-html-block html="<p>Inspect the diagram:</p><img src='https://example.test/diagram.png' alt='Diagram'>"></d2l-html-block></div>"#,
        10,
        20,
        30,
    );
    result.questions[0].answers.push("O(n log n)".into());

    let dir = std::env::temp_dir().join(format!("rz-quiz-pdf-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let img_path = dir.join("diagram.png");
    let img = image::RgbaImage::from_pixel(4, 4, image::Rgba([40, 120, 220, 255]));
    img.save(&img_path).unwrap();

    let mut images = HashMap::new();
    images.insert("https://example.test/diagram.png".to_owned(), img_path);

    let pdf = Export::Full
        .pdf("Algorithms Quiz", &result, &images)
        .unwrap();
    assert!(pdf.starts_with(b"%PDF-1.4\n"));
    let lossy = String::from_utf8_lossy(&pdf);
    assert!(lossy.contains("/Subtype /Image"));
    assert!(lossy.contains("/DeviceGray"));
    assert!(lossy.contains("/Filter /FlateDecode"));
    assert!(lossy.contains("%%EOF"));

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn quiz_pdf_keeps_question_and_sequence_together() {
    let mut pdf = PdfBuilder::new("Test");
    pdf.line("Previous", 10.0, 0.0, false, false);
    pdf.y = PdfBuilder::MARGIN_BOTTOM + 35.0;
    pdf.group(0.0, |part| {
        part.question_header(3, "");
        assert!(part.sequence("6, 8, 12, 17, 4, 9", 48.0, true));
        assert!(!part.sequence("one, two, three", 48.0, false));
    });
    assert_eq!(pdf.pages.len(), 1);
    assert!(!String::from_utf8_lossy(&pdf.pages[0]).contains("Q03"));
    let page = String::from_utf8_lossy(&pdf.cur);
    assert!(page.contains("Q03") && page.contains("(17)"));
    assert_eq!(page.matches("32 18 re").count(), 6);
}

#[test]
fn quiz_pdf_sort_diagram_preserves_unrecognized_prompts() {
    let prompt = "An array contains the following: 13, 4, 11. The selection sort algorithm is applied to it. The first step (i = 0) is: 4, 13, 11. What is the second step (i = 1)?";
    let mut pdf = PdfBuilder::new("Sort");
    assert!(!pdf.sort_steps(&format!("{prompt} Explain your answer.")));
    assert!(pdf.cur.is_empty());
    assert!(pdf.sort_steps(prompt));
    assert_eq!(
        String::from_utf8_lossy(&pdf.cur)
            .matches("32 18 re")
            .count(),
        6
    );
}

#[test]
fn quiz_pdf_header_reserves_space_for_one_score() {
    let mut pdf = PdfBuilder::new("Test");
    pdf.document_header(
        "Practice Test - Block B (Set 2)",
        Export::Full,
        "75/100  75%",
    );
    let page = String::from_utf8_lossy(&pdf.cur);
    assert!(page.contains("(75%)"));
    assert!(!page.contains("75/100") && !page.contains("Yours") && !page.contains("Full quiz"));
    let mut long = PdfBuilder::new("Test");
    long.document_header(&"W".repeat(60), Export::Full, "75%");
    assert!(long.y < pdf.y);
    let page = String::from_utf8_lossy(&long.cur);
    for line in page.lines().filter(|line| line.contains("(W")) {
        let title = line.split_once('(').unwrap().1.split_once(')').unwrap().0;
        assert!(bold_width(title, 18.0) + 20.0 + bold_width("75%", 18.0) <= PdfBuilder::CONTENT_W);
    }
}

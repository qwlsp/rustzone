//! Quiz authoring model and Brightspace LE 1.100 question contracts.
use crate::{RustZone, lecturer::Question};
use anyhow::{Context, Result, ensure};
use rune::TextEdit;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum QuestionType {
    #[default]
    MultipleChoice,
    TrueFalse,
    MultiSelect,
    ShortAnswer,
    MultiShortAnswer,
    FillBlanks,
    Matching,
    Ordering,
    WrittenResponse,
    Arithmetic,
    SignificantFigures,
}
impl QuestionType {
    pub const ALL: [Self; 11] = [
        Self::MultipleChoice,
        Self::TrueFalse,
        Self::MultiSelect,
        Self::ShortAnswer,
        Self::MultiShortAnswer,
        Self::FillBlanks,
        Self::Matching,
        Self::Ordering,
        Self::WrittenResponse,
        Self::Arithmetic,
        Self::SignificantFigures,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::MultipleChoice => "Multiple choice",
            Self::TrueFalse => "True or false",
            Self::MultiSelect => "Multi-select",
            Self::ShortAnswer => "Short answer",
            Self::MultiShortAnswer => "Multi-short answer",
            Self::FillBlanks => "Fill in the blanks",
            Self::Matching => "Matching",
            Self::Ordering => "Ordering",
            Self::WrittenResponse => "Written response",
            Self::Arithmetic => "Arithmetic",
            Self::SignificantFigures => "Significant figures",
        }
    }
    pub fn hint(self) -> &'static str {
        match self {
            Self::MultipleChoice => "Choose one answer",
            Self::TrueFalse => "Choose true or false",
            Self::MultiSelect => "Choose several answers",
            Self::ShortAnswer => "Accepted words or phrases",
            Self::MultiShortAnswer => "Several answers in any order",
            Self::FillBlanks => "Complete missing words",
            Self::Matching => "Match prompts to answers",
            Self::Ordering => "Arrange items in order",
            Self::WrittenResponse => "Manually graded response",
            Self::Arithmetic => "Calculate with variables",
            Self::SignificantFigures => "Calculate with significant figures",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::MultipleChoice => "question-choice",
            Self::TrueFalse => "question-toggle",
            Self::MultiSelect => "question-select",
            Self::ShortAnswer => "question-short",
            Self::MultiShortAnswer => "question-multi-short",
            Self::FillBlanks => "question-blanks",
            Self::Matching => "question-matching",
            Self::Ordering => "question-ordering",
            Self::WrittenResponse => "question-written",
            Self::Arithmetic => "question-calculator",
            Self::SignificantFigures => "question-significant",
        }
    }
    pub fn api_id(self) -> u8 {
        match self {
            Self::MultipleChoice => 1,
            Self::TrueFalse => 2,
            Self::FillBlanks => 3,
            Self::MultiSelect => 4,
            Self::Matching => 5,
            Self::Ordering => 6,
            Self::WrittenResponse => 7,
            Self::ShortAnswer => 8,
            Self::Arithmetic => 12,
            Self::SignificantFigures => 13,
            Self::MultiShortAnswer => 14,
        }
    }
    pub fn numeric(self) -> bool {
        matches!(self, Self::Arithmetic | Self::SignificantFigures)
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum QuestionGroup {
    #[default]
    Choice,
    Text,
    Arrange,
    Calculate,
}
impl QuestionGroup {
    pub const ALL: [Self; 4] = [Self::Choice, Self::Text, Self::Arrange, Self::Calculate];
    pub fn label(self) -> &'static str {
        match self {
            Self::Choice => "Choice",
            Self::Text => "Text",
            Self::Arrange => "Arrange",
            Self::Calculate => "Calculate",
        }
    }
    pub fn icon(self) -> &'static str {
        match self {
            Self::Choice => "question-choice",
            Self::Text => "question-short",
            Self::Arrange => "question-matching",
            Self::Calculate => "question-calculator",
        }
    }
}
impl QuestionType {
    pub fn group(self) -> QuestionGroup {
        match self {
            Self::MultipleChoice | Self::TrueFalse | Self::MultiSelect => QuestionGroup::Choice,
            Self::ShortAnswer
            | Self::MultiShortAnswer
            | Self::FillBlanks
            | Self::WrittenResponse => QuestionGroup::Text,
            Self::Matching | Self::Ordering => QuestionGroup::Arrange,
            Self::Arithmetic | Self::SignificantFigures => QuestionGroup::Calculate,
        }
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub enum QuizPane {
    #[default]
    Details,
    Questions,
    Settings,
    Preview,
}

#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditorSnapshot {
    pub kind: QuestionType,
    pub editing: Option<usize>,
    pub fields: BTreeMap<String, String>,
    pub groups: BTreeMap<String, Vec<u64>>,
    pub checked: BTreeSet<String>,
    pub next_id: u64,
}
#[derive(Clone, Default, Debug, PartialEq, Serialize, Deserialize)]
pub struct QuizSnapshot {
    pub editor: Option<EditorSnapshot>,
    pub fields: BTreeMap<String, String>,
    pub shuffle: bool,
}

pub const QUESTIONS_PER_PAGE: usize = 7;

pub struct QuizWorkspace {
    pub question_page: usize,
    pub question_search: TextEdit,
    pub question_drop_target: Option<usize>,
    pub moving_question: Option<usize>,
    pub destination: TextEdit,
    pub pane: QuizPane,
    pub group: QuestionGroup,
    pub editor: Option<QuestionEditor>,
    pub fields: BTreeMap<String, TextEdit>,
    pub shuffle: bool,
    pub picking: bool,
    pub preview: bool,
    pub show_options: bool,
    pub settings_open: Option<&'static str>,
    pub calendar_month: Option<(i32, u32)>,
    pub scratch: TextEdit,
    pub preview_fields: BTreeMap<String, TextEdit>,
    pub preview_checked: BTreeSet<String>,
}
impl Default for QuizWorkspace {
    fn default() -> Self {
        Self::from_snapshot(&QuizSnapshot::default())
    }
}
impl QuizWorkspace {
    pub fn snapshot(&self) -> QuizSnapshot {
        QuizSnapshot {
            editor: self.editor.as_ref().map(QuestionEditor::snapshot),
            fields: self
                .fields
                .iter()
                .filter(|(_, v)| !v.text.is_empty())
                .map(|(k, v)| (k.clone(), v.text.clone()))
                .collect(),
            shuffle: self.shuffle,
        }
    }
    pub fn from_snapshot(snapshot: &QuizSnapshot) -> Self {
        Self {
            question_page: 0,
            question_search: TextEdit::default(),
            question_drop_target: None,
            moving_question: None,
            destination: TextEdit::default(),
            pane: QuizPane::Details,
            group: QuestionGroup::default(),
            editor: snapshot.editor.as_ref().map(QuestionEditor::from_snapshot),
            fields: snapshot
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), TextEdit::new(v)))
                .collect(),
            shuffle: snapshot.shuffle,
            picking: false,
            preview: false,
            show_options: false,
            settings_open: None,
            calendar_month: None,
            scratch: TextEdit::default(),
            preview_fields: BTreeMap::new(),
            preview_checked: BTreeSet::new(),
        }
    }
    pub fn due_clock(&self) -> Result<String> {
        if !self.fields.contains_key("due_hour") && !self.fields.contains_key("due_minute") {
            return Ok(self.get("due_time").to_owned());
        }
        let hour = self
            .get("due_hour")
            .trim()
            .parse::<u32>()
            .context("Enter an hour from 0 to 23.")?;
        let minute = self
            .get("due_minute")
            .trim()
            .parse::<u32>()
            .context("Enter minutes from 0 to 59.")?;
        ensure!(hour < 24, "Enter an hour from 0 to 23.");
        ensure!(minute < 60, "Enter minutes from 0 to 59.");
        Ok(format!("{hour:02}:{minute:02}"))
    }
    pub fn open_time_editor(&mut self) {
        let value = self.due_clock().unwrap_or_default();
        let (hour, minute) = value.split_once(':').unwrap_or(("17", "00"));
        if !self.fields.contains_key("due_hour") {
            self.fields.insert("due_hour".into(), TextEdit::new(hour));
        }
        if !self.fields.contains_key("due_minute") {
            self.fields
                .insert("due_minute".into(), TextEdit::new(minute));
        }
    }
    pub fn get(&self, key: &str) -> &str {
        self.fields
            .get(key)
            .map(|v| v.text.as_str())
            .unwrap_or_default()
    }
}

/// Gregorian calendar cells, Monday first. Empty cells pad the first week.
pub fn calendar_days(year: i32, month: u32) -> Vec<Option<u32>> {
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let count = match month {
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    let first = crate::api::parse_iso_unix(&format!("{year:04}-{month:02}-01T00:00:00Z"))
        .unwrap_or_default()
        .div_euclid(86400);
    let offset = (first + 3).rem_euclid(7) as usize;
    let mut cells = vec![None; offset];
    cells.extend((1..=count).map(Some));
    while !cells.len().is_multiple_of(7) {
        cells.push(None);
    }
    cells
}

pub struct QuestionEditor {
    pub kind: QuestionType,
    pub editing: Option<usize>,
    pub fields: BTreeMap<String, TextEdit>,
    pub groups: BTreeMap<String, Vec<u64>>,
    pub checked: BTreeSet<String>,
    pub next_id: u64,
}
impl QuestionEditor {
    pub fn new(kind: QuestionType) -> Self {
        let mut e = Self {
            kind,
            editing: None,
            fields: BTreeMap::new(),
            groups: BTreeMap::new(),
            checked: BTreeSet::new(),
            next_id: 1,
        };
        e.set("points", "1");
        e.set("evaluation", "0");
        e.set("grading", "0");
        e.set("tolerance", "0");
        e.set("tolerance_type", "0");
        e.set("units_worth", "0");
        e.set("precision", "2");
        e.set("sig_figs", "3");
        e.set("sig_worth", "20");
        e.set("boxes", "2");
        e.set("units_evaluation", "0");
        if kind == QuestionType::WrittenResponse {
            e.checked.insert("student_editor".into());
        }
        match kind {
            QuestionType::MultipleChoice | QuestionType::MultiSelect => {
                e.add_row("answers");
                e.add_row("answers");
            }
            QuestionType::Matching => {
                e.add_row("pairs");
                e.add_row("pairs");
            }
            QuestionType::Ordering => {
                e.add_row("items");
                e.add_row("items");
            }
            QuestionType::MultiShortAnswer => {
                e.add_row("accepted");
                e.add_row("accepted");
            }
            QuestionType::ShortAnswer => {
                e.add_blank();
            }
            _ => {}
        }
        e
    }
    pub fn get(&self, key: &str) -> &str {
        self.fields
            .get(key)
            .map(|v| v.text.as_str())
            .unwrap_or_default()
    }
    pub fn set(&mut self, key: impl Into<String>, value: impl AsRef<str>) {
        self.fields
            .insert(key.into(), TextEdit::new(value.as_ref()));
    }
    pub fn ids(&self, group: &str) -> &[u64] {
        self.groups
            .get(group)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }
    pub fn add_row(&mut self, group: &str) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.groups.entry(group.into()).or_default().push(id);
        let credit = if self.kind == QuestionType::MultiShortAnswer {
            50.0
        } else {
            100.0
        };
        self.set(format!("row/{id}/weight"), credit.to_string());
        self.set(format!("row/{id}/min"), "1");
        self.set(format!("row/{id}/max"), "10");
        self.set(format!("row/{id}/step"), "1");
        self.set(format!("row/{id}/decimals"), "0");
        id
    }
    pub fn add_blank(&mut self) {
        let id = self.add_row("blanks");
        self.add_row(&format!("accepted/{id}"));
        if self.kind == QuestionType::FillBlanks {
            let text = format!("{}[blank]", self.get("text"));
            self.set("text", text);
        }
    }
    pub fn remove_row(&mut self, group: &str, id: u64) {
        if let Some(rows) = self.groups.get_mut(group) {
            rows.retain(|i| *i != id);
        }
        self.checked.remove(&format!("correct/{id}"));
        if group == "blanks" && self.kind == QuestionType::FillBlanks {
            // Remove the corresponding marker as well as its accepted answers.
            // Callers use remove_blank to preserve the marker's position.
            self.groups.remove(&format!("accepted/{id}"));
        }
    }
    pub fn remove_blank(&mut self, id: u64) {
        if let Some(index) = self.ids("blanks").iter().position(|i| *i == id)
            && self.kind == QuestionType::FillBlanks
        {
            let text = self.get("text").to_owned();
            let mut occurrence = 0;
            self.set(
                "text",
                text.split_inclusive("[blank]")
                    .map(|s| {
                        if s.ends_with("[blank]") {
                            let remove = occurrence == index;
                            occurrence += 1;
                            if remove {
                                s.trim_end_matches("[blank]")
                            } else {
                                s
                            }
                        } else {
                            s
                        }
                    })
                    .collect::<String>(),
            );
        }
        self.remove_row("blanks", id);
    }
    pub fn snapshot(&self) -> EditorSnapshot {
        EditorSnapshot {
            kind: self.kind,
            editing: self.editing,
            fields: self
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), v.text.clone()))
                .collect(),
            groups: self.groups.clone(),
            checked: self.checked.clone(),
            next_id: self.next_id,
        }
    }
    pub fn from_snapshot(s: &EditorSnapshot) -> Self {
        Self {
            kind: s.kind,
            editing: s.editing,
            fields: s
                .fields
                .iter()
                .map(|(k, v)| (k.clone(), TextEdit::new(v)))
                .collect(),
            groups: s.groups.clone(),
            checked: s.checked.clone(),
            next_id: s.next_id,
        }
    }
    fn number(&self, key: &str, label: &str) -> Result<f64> {
        let value = self
            .get(key)
            .trim()
            .parse::<f64>()
            .with_context(|| format!("Enter a number for {label}."))?;
        ensure!(value.is_finite(), "{label} must be finite.");
        Ok(value)
    }
    fn integer(&self, key: &str, label: &str, min: u32, max: u32) -> Result<u32> {
        let value = self
            .get(key)
            .trim()
            .parse::<u32>()
            .with_context(|| format!("Enter a whole number for {label}."))?;
        ensure!(
            (min..=max).contains(&value),
            "{label} must be between {min} and {max}."
        );
        Ok(value)
    }
    fn percent(&self, key: &str, label: &str) -> Result<f64> {
        let n = self.number(key, label)?;
        ensure!(
            (0.0..=100.0).contains(&n),
            "{label} must be between 0 and 100."
        );
        Ok(n / 100.0)
    }
    fn row_text(&self, id: u64, field: &str) -> Result<String> {
        let text = self.get(&format!("row/{id}/{field}")).trim();
        ensure!(!text.is_empty(), "Complete each answer row.");
        Ok(text.into())
    }
    fn accepted(&self, group: &str) -> Result<Vec<Value>> {
        ensure!(!self.ids(group).is_empty(), "Add an accepted answer.");
        self.ids(group).iter().map(|id| Ok(json!({"Text":self.row_text(*id,"text")?,
            "Weight":self.percent(&format!("row/{id}/weight"),"Answer credit")?,"Evaluation":self.integer("evaluation","Answer matching",0,2)?}))).collect()
    }
    pub fn build(&self) -> Result<Question> {
        let text = self.get("text").trim().to_owned();
        ensure!(!text.is_empty(), "Write the question text.");
        let points = self.number("points", "Points")?;
        ensure!(points > 0.0, "Points must be positive.");
        let mut legacy_answers = Vec::new();
        let mut legacy_correct = 0;
        let info = match self.kind {
            QuestionType::MultipleChoice | QuestionType::MultiSelect => {
                ensure!(self.ids("answers").len() >= 2, "Add at least two answers.");
                let mut answers = Vec::new();
                let mut correct = 0;
                for (i, id) in self.ids("answers").iter().enumerate() {
                    let answer = self.row_text(*id, "text")?;
                    let chosen = self.checked.contains(&format!("correct/{id}"));
                    if chosen {
                        correct += 1;
                        legacy_correct = i;
                    }
                    legacy_answers.push(answer.clone());
                    let feedback = optional_rich(self.get(&format!("row/{id}/feedback")));
                    answers.push(if self.kind==QuestionType::MultipleChoice{json!({"Answer":rich(&answer),"Weight":if chosen{1.0}else{0.0},"AnswerFeedback":feedback})}
                        else{json!({"Answer":rich(&answer),"IsCorrect":chosen,"AnswerFeedback":feedback})});
                }
                ensure!(correct > 0, "Select the correct answer.");
                if self.kind == QuestionType::MultipleChoice {
                    ensure!(correct == 1, "Select exactly one correct answer.");
                }
                let mut v = json!({"QuestionText":rich(&text),"Answers":answers,"Randomize":self.checked.contains("shuffle"),"Enumeration":6});
                if self.kind == QuestionType::MultiSelect {
                    v["GradingType"] = json!(self.integer("grading", "Grading rule", 0, 3)?);
                }
                v
            }
            QuestionType::TrueFalse => {
                json!({"QuestionText":rich(&text),"IsTrue":self.checked.contains("true"),"Enumeration":6,
                "TrueFeedback":optional_rich(self.get("true_feedback")),"FalseFeedback":optional_rich(self.get("false_feedback"))})
            }
            QuestionType::FillBlanks => {
                let parts: Vec<_> = text.split("[blank]").collect();
                ensure!(
                    parts.len() > 1 && parts.len() - 1 == self.ids("blanks").len(),
                    "Use Insert blank for each missing word. The question and answer blanks must match."
                );
                let mut segments = Vec::new();
                for (i, part) in parts.iter().enumerate() {
                    if !part.is_empty() {
                        segments.push(json!({"Text":rich(part),"Blank":null}));
                    }
                    if let Some(id) = self.ids("blanks").get(i) {
                        segments.push(json!({"Text":null,"Blank":{"Size":20,"Answers":self.accepted(&format!("accepted/{id}"))?}}));
                    }
                }
                json!({"Segments":segments})
            }
            QuestionType::ShortAnswer => {
                ensure!(!self.ids("blanks").is_empty(), "Add a response box.");
                let blanks=self.ids("blanks").iter().map(|id| {
                    let answers=self.accepted(&format!("accepted/{id}"))?.iter().map(|a|a["Text"].clone()).collect::<Vec<_>>();
                    Ok(json!({"Answers":answers,"EvaluationType":self.integer("evaluation","Answer matching",0,2)?}))
                }).collect::<Result<Vec<_>>>()?;
                json!({"QuestionText":rich(&text),"GradingType":self.integer("grading","Grading rule",0,1)?,"Blanks":blanks})
            }
            QuestionType::MultiShortAnswer => {
                let boxes = self.integer("boxes", "Response boxes", 1, 50)?;
                let answers=self.ids("accepted").iter().map(|id|Ok(json!({"AnswerText":self.row_text(*id,"text")?,
                    "Weight":self.percent(&format!("row/{id}/weight"),"Answer credit")?,"EvaluationType":self.integer("evaluation","Answer matching",0,2)?}))).collect::<Result<Vec<_>>>()?;
                ensure!(
                    answers.len() >= boxes as usize,
                    "Add at least as many accepted answers as response boxes."
                );
                let mut weights: Vec<f64> = answers
                    .iter()
                    .filter_map(|a| a["Weight"].as_f64())
                    .collect();
                weights.sort_by(|a, b| b.total_cmp(a));
                let best: f64 = weights.iter().take(boxes as usize).sum();
                ensure!(
                    best > 0.0 && best <= 1.000001,
                    "Credit for the response boxes must be greater than zero and no more than 100% combined. Use Equal credit to distribute it."
                );
                json!({"QuestionText":rich(&text),"Boxes":boxes,"Rows":1,"Columns":30,"Answers":answers})
            }
            QuestionType::WrittenResponse => {
                json!({"QuestionText":rich(&text),"InitialText":optional_rich(self.get("initial")),"AnswerKey":optional_rich(self.get("answer_key")),
                "EnableStudentEditor":self.checked.contains("student_editor"),"EnableAttachments":self.checked.contains("attachments")})
            }
            QuestionType::Matching => {
                ensure!(
                    self.ids("pairs").len() >= 2,
                    "Add at least two matching pairs."
                );
                let mut choices = Vec::new();
                let mut prompts = Vec::new();
                let mut seen: BTreeMap<String, String> = BTreeMap::new();
                for id in self.ids("pairs") {
                    let answer = self.row_text(*id, "answer")?;
                    let prompt = self.row_text(*id, "prompt")?;
                    let choice_id = if let Some(id) = seen.get(&answer) {
                        id.clone()
                    } else {
                        let id = format!("choice{}", choices.len() + 1);
                        choices.push(json!({"ChoiceId":id,"Choice":rich(&answer)}));
                        seen.insert(answer, id.clone());
                        id
                    };
                    prompts.push(json!({"Prompt":rich(&prompt),"CorrectChoiceId":choice_id}));
                }
                json!({"QuestionText":rich(&text),"GradingType":self.integer("grading","Grading rule",0,2)?,"Choices":choices,"Prompts":prompts})
            }
            QuestionType::Ordering => {
                ensure!(
                    self.ids("items").len() >= 2,
                    "Add at least two items in the correct order."
                );
                let items=self.ids("items").iter().map(|id|Ok(json!({"Item":rich(&self.row_text(*id,"text")?),"ItemFeedback":optional_rich(self.get(&format!("row/{id}/feedback")))}))).collect::<Result<Vec<_>>>()?;
                json!({"QuestionText":rich(&text),"GradingType":self.integer("grading","Grading rule",0,2)?,"Items":items})
            }
            QuestionType::Arithmetic | QuestionType::SignificantFigures => {
                ensure!(
                    !self.get("formula").trim().is_empty(),
                    "Enter the answer formula."
                );
                let mut names = BTreeSet::new();
                let mut vars = Vec::new();
                for id in self.ids("variables") {
                    let name = self.row_text(*id, "name")?;
                    ensure!(
                        name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
                        "Variable names must start with a letter and contain only letters, numbers or underscores."
                    );
                    ensure!(names.insert(name.clone()), "Variable names must be unique.");
                    let min = self.number(&format!("row/{id}/min"), "Minimum")?;
                    let max = self.number(&format!("row/{id}/max"), "Maximum")?;
                    let step = self.number(&format!("row/{id}/step"), "Step")?;
                    ensure!(
                        min <= max && step > 0.0,
                        "Each variable needs a minimum no greater than its maximum and a positive step."
                    );
                    let mut var =
                        json!({"Name":name,"MinValue":min,"MaxValue":max,"StepValue":step});
                    if self.kind == QuestionType::Arithmetic {
                        var["DecimalPlaces"] = json!(self.integer(
                            &format!("row/{id}/decimals"),
                            "Variable decimal places",
                            0,
                            10
                        )?);
                    }
                    vars.push(var);
                }
                let tolerance = self.number("tolerance", "Tolerance")?;
                ensure!(tolerance >= 0.0, "Tolerance must not be negative.");
                let units_worth = self.percent("units_worth", "Units credit")?;
                ensure!(
                    units_worth == 0.0 || !self.get("units").trim().is_empty(),
                    "Enter units before allocating credit to them."
                );
                let mut v = json!({"QuestionText":rich(&text),"Formula":self.get("formula").trim(),"Variables":vars,
                    "EnableFileUpload":self.checked.contains("attachments"),"ToleranceType":self.integer("tolerance_type","Tolerance type",0,if self.kind==QuestionType::Arithmetic{1}else{2})?,
                    "ToleranceValue":tolerance,"Units":if self.get("units").trim().is_empty(){None}else{Some(self.get("units").trim())},"UnitsWorth":units_worth * 100.0,
                    "UnitsGradingType":self.integer("units_evaluation","Units matching",0,2)?});
                if self.kind == QuestionType::Arithmetic {
                    v["PrecisionLength"] =
                        json!(self.integer("precision", "Decimal places", 0, 15)?);
                    v["EnforcePrecision"] = json!(self.checked.contains("enforce_precision"));
                } else {
                    let sig = self.percent("sig_worth", "Significant figures credit")?;
                    ensure!(
                        sig + units_worth <= 1.0,
                        "Significant figures and units credit cannot exceed 100% combined."
                    );
                    v["SigFigCount"] =
                        json!(self.integer("sig_figs", "Significant figures", 1, 15)?);
                    v["SigFigWorth"] = json!(sig * 100.0);
                }
                v
            }
        };
        Ok(Question {
            text,
            answers: legacy_answers,
            correct: legacy_correct,
            points,
            kind: self.kind,
            info,
            hint: self.get("hint").into(),
            feedback: self.get("feedback").into(),
            bonus: self.checked.contains("bonus"),
            mandatory: self.checked.contains("mandatory"),
            editor: Some(self.snapshot()),
        })
    }
    pub fn from_question(q: &Question, index: usize) -> Self {
        if let Some(s) = &q.editor {
            let mut e = Self::from_snapshot(s);
            e.editing = Some(index);
            return e;
        }
        // Version 0.7.15 drafts contained only multiple-choice fields.
        let mut e = Self::new(q.kind);
        e.editing = Some(index);
        e.set("text", &q.text);
        e.set("points", q.points.to_string());
        if q.kind == QuestionType::MultipleChoice {
            e.groups.insert("answers".into(), Vec::new());
            for (i, a) in q.answers.iter().enumerate() {
                let id = e.add_row("answers");
                e.set(format!("row/{id}/text"), a);
                if i == q.correct {
                    e.checked.insert(format!("correct/{id}"));
                }
            }
        }
        e
    }
}
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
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

fn base64_encode_into(bytes: &[u8], out: &mut String) {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    out.reserve(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 0x3f) as usize] as char);
        out.push(TABLE[((n >> 12) & 0x3f) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((n >> 6) & 0x3f) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(n & 0x3f) as usize] as char
        } else {
            '='
        });
    }
}

fn image_data(path: &std::path::Path) -> Result<String> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "jpeg",
        "png" | "gif" | "webp" => ext.as_str(),
        _ => anyhow::bail!("Choose a PNG, JPG, GIF, or WebP image"),
    };
    ensure!(
        path.metadata()?.len() <= 8 * 1024 * 1024,
        "Image exceeds 8 MiB"
    );
    let bytes = std::fs::read(path)?;
    let prefix = format!("data:image/{mime};base64,");
    let mut out = String::with_capacity(prefix.len() + bytes.len().div_ceil(3) * 4);
    out.push_str(&prefix);
    base64_encode_into(&bytes, &mut out);
    Ok(out)
}

pub fn has_rich_markup(text: &str) -> bool {
    text.contains("```")
        || text.contains("**")
        || text.contains('`')
        || text.contains("![")
        || text.contains("](")
        || text.lines().any(|line| {
            let t = line.trim_start();
            t.starts_with("# ")
                || t.starts_with("## ")
                || t.starts_with("### ")
                || t.starts_with("- ")
                || t.starts_with("* ")
                || (t.len() > 2
                    && t.as_bytes()[0].is_ascii_digit()
                    && t.contains(". ")
                    && t.split_once(". ").is_some_and(|(n, _)| {
                        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                    }))
        })
        || (text.contains('*') && {
            let mut count = 0usize;
            for ch in text.chars() {
                if ch == '*' {
                    count += 1;
                }
            }
            count >= 2 && !text.contains(" * ")
        })
}

fn render_inline_md(input: &str, _inline_local_images: bool) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Inline code: `...`
        if bytes[i] == b'`'
            && let Some(end) = input[i + 1..].find('`')
        {
            out.push_str("<code>");
            out.push_str(&html_escape(&input[i + 1..i + 1 + end]));
            out.push_str("</code>");
            i += end + 2;
            continue;
        }
        // Image: ![alt](url)
        if bytes[i] == b'!'
            && bytes.get(i + 1) == Some(&b'[')
            && let Some(close_bracket) = input[i + 2..].find("](")
        {
            let url_start = i + 2 + close_bracket + 2;
            if let Some(close_paren) = input[url_start..].find(')') {
                let alt = &input[i + 2..i + 2 + close_bracket];
                let raw_src = input[url_start..url_start + close_paren].trim();
                let src = raw_src;
                out.push_str("<img src=\"");
                out.push_str(&html_escape(src));
                out.push_str("\" alt=\"");
                out.push_str(&html_escape(alt));
                out.push_str("\" style=\"max-width:100%;height:auto;\">");
                i = url_start + close_paren + 1;
                continue;
            }
        }
        // Link: [label](url)
        if bytes[i] == b'['
            && let Some(close_bracket) = input[i + 1..].find("](")
        {
            let url_start = i + 1 + close_bracket + 2;
            if let Some(close_paren) = input[url_start..].find(')') {
                let label = &input[i + 1..i + 1 + close_bracket];
                let href = input[url_start..url_start + close_paren].trim();
                if href.starts_with("https://")
                    || href.starts_with("http://")
                    || href.starts_with("mailto:")
                {
                    out.push_str("<a href=\"");
                    out.push_str(&html_escape(href));
                    out.push_str("\">");
                    out.push_str(&html_escape(label));
                    out.push_str("</a>");
                    i = url_start + close_paren + 1;
                    continue;
                }
            }
        }
        // Bold: **...**
        if input[i..].starts_with("**")
            && let Some(end) = input[i + 2..].find("**")
            && end > 0
        {
            out.push_str("<strong>");
            out.push_str(&render_inline_md(
                &input[i + 2..i + 2 + end],
                _inline_local_images,
            ));
            out.push_str("</strong>");
            i += end + 4;
            continue;
        }
        // Italic: *...*
        if bytes[i] == b'*'
            && !input[i..].starts_with("**")
            && bytes.get(i + 1).is_some_and(|b| !b.is_ascii_whitespace())
            && let Some(end) = input[i + 1..].find('*')
            && end > 0
        {
            out.push_str("<em>");
            out.push_str(&render_inline_md(
                &input[i + 1..i + 1 + end],
                _inline_local_images,
            ));
            out.push_str("</em>");
            i += end + 2;
            continue;
        }
        let ch = input[i..].chars().next().unwrap();
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
        i += ch.len_utf8();
    }
    out
}

pub fn markdown_to_html(text: &str, inline_local_images: bool) -> String {
    let mut out = String::with_capacity(text.len() + 32);
    let lines: Vec<&str> = text.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }
        // Fenced code block
        if let Some(lang) = trimmed.strip_prefix("```") {
            let lang = lang.trim();
            i += 1;
            let mut code_lines = Vec::new();
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            if lang.is_empty() {
                out.push_str("<pre><code>");
            } else {
                out.push_str("<pre><code class=\"language-");
                out.push_str(&html_escape(lang));
                out.push_str("\">");
            }
            out.push_str(&html_escape(&code_lines.join("\n")));
            out.push_str("</code></pre>");
            continue;
        }
        // Headings
        if let Some(rest) = trimmed.strip_prefix("### ") {
            out.push_str("<h4>");
            out.push_str(&render_inline_md(rest, inline_local_images));
            out.push_str("</h4>");
            i += 1;
            continue;
        }
        if let Some(rest) = trimmed
            .strip_prefix("## ")
            .or_else(|| trimmed.strip_prefix("# "))
        {
            out.push_str("<h3>");
            out.push_str(&render_inline_md(rest, inline_local_images));
            out.push_str("</h3>");
            i += 1;
            continue;
        }
        // Unordered list
        if trimmed.starts_with("- ") || trimmed.starts_with("* ") {
            out.push_str("<ul>");
            while i < lines.len() {
                let t = lines[i].trim();
                let Some(item) = t.strip_prefix("- ").or_else(|| t.strip_prefix("* ")) else {
                    break;
                };
                out.push_str("<li>");
                out.push_str(&render_inline_md(item, inline_local_images));
                out.push_str("</li>");
                i += 1;
            }
            out.push_str("</ul>");
            continue;
        }
        // Ordered list
        if trimmed
            .split_once(". ")
            .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        {
            out.push_str("<ol>");
            while i < lines.len() {
                let t = lines[i].trim();
                let Some((_, item)) = t
                    .split_once(". ")
                    .filter(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
                else {
                    break;
                };
                out.push_str("<li>");
                out.push_str(&render_inline_md(item, inline_local_images));
                out.push_str("</li>");
                i += 1;
            }
            out.push_str("</ol>");
            continue;
        }
        // Paragraph (collect consecutive plain lines)
        let mut para = Vec::new();
        while i < lines.len() {
            let t = lines[i].trim();
            if t.is_empty()
                || t.starts_with("```")
                || t.starts_with("# ")
                || t.starts_with("## ")
                || t.starts_with("### ")
                || t.starts_with("- ")
                || t.starts_with("* ")
                || t.split_once(". ")
                    .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
            {
                break;
            }
            para.push(render_inline_md(lines[i], inline_local_images));
            i += 1;
        }
        out.push_str("<p>");
        out.push_str(&para.join("<br>"));
        out.push_str("</p>");
    }
    out
}

fn rich(text: &str) -> Value {
    if has_rich_markup(text) {
        json!({"Content": markdown_to_html(text, true), "Type": "Html"})
    } else {
        json!({"Content": text, "Type": "Text"})
    }
}
fn optional_rich(text: &str) -> Value {
    if text.trim().is_empty() {
        Value::Null
    } else {
        rich(text)
    }
}

pub fn payload(q: &Question) -> Value {
    let mut info = if q.info.is_object() {
        q.info.clone()
    } else {
        json!({"QuestionText":rich(&q.text),"Randomize":false,"Enumeration":6,
        "Answers":q.answers.iter().enumerate().map(|(i,a)|json!({"Answer":rich(a),"Weight":if i==q.correct{1.0}else{0.0},"AnswerFeedback":null})).collect::<Vec<_>>()})
    };
    if q.kind != QuestionType::FillBlanks {
        info["QuestionText"] = rich(&q.text);
    }
    json!({"QuestionTypeId":q.kind.api_id(),"Name":null,"Hint":optional_rich(&q.hint),"Feedback":optional_rich(&q.feedback),
        "Points":q.points,"Bonus":q.bonus,"Mandatory":q.mandatory,"Difficulty":1,"QuestionInfo":info})
}

pub fn validate(q: &Question) -> Result<()> {
    ensure!(!q.text.trim().is_empty(), "Write the question text.");
    ensure!(
        q.points.is_finite() && q.points > 0.0,
        "Points must be positive."
    );
    if let Some(snapshot) = &q.editor {
        let rebuilt = QuestionEditor::from_snapshot(snapshot).build()?;
        ensure!(
            payload(q) == payload(&rebuilt),
            "The saved question does not match its editor. Reopen and save it before publishing."
        );
        return Ok(());
    }
    ensure!(
        q.kind == QuestionType::MultipleChoice && q.info.is_null(),
        "Reopen and save this question before publishing."
    );
    ensure!(
        q.answers.len() >= 2 && q.answers.iter().all(|a| !a.trim().is_empty()),
        "Add at least two answers."
    );
    ensure!(q.correct < q.answers.len(), "Select a correct answer.");
    Ok(())
}

impl RustZone {
    pub fn start_quiz_question(&mut self, kind: QuestionType) {
        if self.lecturer.publishing {
            return;
        }
        if self.lecturer.quiz.editor.is_some() && self.commit_quiz_question().is_err() {
            return;
        }
        self.lecturer.quiz.editor = Some(QuestionEditor::new(kind));
        self.lecturer.quiz.pane = QuizPane::Questions;
        self.lecturer.quiz.picking = false;
        self.lecturer.quiz.preview = false;
        self.lecturer.quiz.preview_fields.clear();
        self.lecturer.quiz.preview_checked.clear();
        self.lecturer.error = None;
    }
    pub fn commit_quiz_question(&mut self) -> Result<()> {
        let Some(editor) = self.lecturer.quiz.editor.as_ref() else {
            return Ok(());
        };
        let q = match editor.build() {
            Ok(q) => q,
            Err(e) => {
                self.lecturer.error = Some(e.to_string());
                return Err(e);
            }
        };
        if let Some(index) = editor.editing {
            ensure!(
                index < self.lecturer.questions.len(),
                "The selected question is no longer available."
            );
            self.lecturer.questions[index] = q;
        } else {
            self.lecturer.questions.push(q);
            self.lecturer.quiz.question_page =
                (self.lecturer.questions.len() - 1) / QUESTIONS_PER_PAGE;
            self.lecturer.quiz.question_search = TextEdit::default();
            self.lecturer.quiz.moving_question = None;
        }
        self.lecturer.quiz.editor = None;
        self.lecturer.error = None;
        Ok(())
    }
    pub fn edit_quiz_question(&mut self, index: usize) {
        if self.lecturer.quiz.editor.is_some() && self.commit_quiz_question().is_err() {
            return;
        }
        if let Some(q) = self.lecturer.questions.get(index) {
            self.lecturer.quiz.editor = Some(QuestionEditor::from_question(q, index));
            self.lecturer.quiz.pane = QuizPane::Questions;
            self.lecturer.quiz.preview = false;
            self.lecturer.quiz.preview_fields.clear();
            self.lecturer.quiz.preview_checked.clear();
            self.lecturer.quiz.picking = false;
            self.lecturer.error = None;
        }
    }
    pub fn move_quiz_question(&mut self, from: usize, to: usize) {
        let questions = &mut self.lecturer.questions;
        if from >= questions.len() || to >= questions.len() {
            return;
        }
        let quiz = &mut self.lecturer.quiz;
        let question = questions.remove(from);
        questions.insert(to, question);
        if let Some(index) = quiz.editor.as_mut().and_then(|e| e.editing.as_mut()) {
            if *index == from {
                *index = to;
            } else if from < *index && *index <= to {
                *index -= 1;
            } else if to <= *index && *index < from {
                *index += 1;
            }
        }
        quiz.moving_question = None;
        quiz.question_search = TextEdit::default();
        quiz.question_page = to / QUESTIONS_PER_PAGE;
        quiz.preview_fields
            .retain(|key, _| !key.starts_with("saved/"));
        quiz.preview_checked
            .retain(|key| !key.starts_with("saved/"));
    }
    pub fn delete_quiz_question(&mut self, index: usize) {
        self.lecturer.quiz.moving_question = None;
        if let Some(e) = &mut self.lecturer.quiz.editor {
            if e.editing == Some(index) {
                self.lecturer.quiz.editor = None;
            } else if e.editing.is_some_and(|i| i > index) {
                e.editing = e.editing.map(|i| i - 1);
            }
        }
        if index < self.lecturer.questions.len() {
            self.lecturer.questions.remove(index);
        }
    }

    pub fn insert_question_markup(
        &mut self,
        prefix: &str,
        placeholder: &str,
        suffix: &str,
        block: bool,
    ) {
        let Some(e) = &mut self.lecturer.quiz.editor else {
            return;
        };
        let entry = e.fields.entry("text".into()).or_default();
        let mut s = entry.text.clone();
        if block && !s.is_empty() && !s.ends_with('\n') {
            s.push('\n');
        }
        if block && !s.is_empty() && !s.ends_with("\n\n") {
            s.push('\n');
        }
        if !block && !s.is_empty() && !s.ends_with(|c: char| c.is_whitespace()) {
            s.push(' ');
        }
        s.push_str(prefix);
        s.push_str(placeholder);
        s.push_str(suffix);
        if block {
            s.push('\n');
        }
        *entry = TextEdit::new(s);
    }

    pub fn choose_quiz_question_image(&mut self, tx: &mut rune::Tx) {
        if self.lecturer.quiz.editor.is_none() {
            return;
        }
        tx.pick_files(
            rune::FileDialogOptions::default(),
            |s: &mut RustZone, result, _| {
                let Ok(Some(handles)) = result else {
                    return;
                };
                let course = s.lecturer.course_id;
                let editing = s.lecturer.quiz.editor.as_ref().map(|e| e.editing);
                s.bulk_result(
                    move || {
                        handles
                            .iter()
                            .map(|handle| {
                                let path = crate::lecturer_files::materialize_file(handle)?;
                                let data = image_data(&path);
                                if handle.path().is_none() {
                                    let _ = std::fs::remove_file(path);
                                }
                                data
                            })
                            .collect::<Vec<_>>()
                    },
                    move |s, images| {
                        if s.lecturer.course_id != course
                            || s.lecturer.quiz.editor.as_ref().map(|e| e.editing) != editing
                        {
                            return;
                        }
                        for result in images {
                            match result {
                                Ok(data) => s.insert_question_markup("![Image](", &data, ")", true),
                                Err(e) => s.push_toast(format!("Cannot read image: {e}")),
                            }
                        }
                    },
                );
            },
        );
    }
    pub fn apply_author_due(&mut self) -> Result<()> {
        let q = &self.lecturer.quiz;
        let date = q.get("due_date").trim();
        let clock = q.due_clock()?;
        let clock = clock.trim();
        if !date.is_empty() {
            let iso = format!(
                "{date}T{}:00Z",
                if clock.is_empty() { "17:00" } else { clock }
            );
            crate::lecturer_api::due_date(&iso)?;
            self.lecturer.due = TextEdit::new(iso);
        } else {
            ensure!(
                clock.is_empty(),
                "Choose a due date before setting its time."
            );
            self.lecturer.due = TextEdit::default();
        }
        Ok(())
    }
    pub fn quiz_settings(&mut self) -> Result<(Option<u32>, Option<u32>)> {
        let q = &self.lecturer.quiz;
        let attempts = if q.get("attempts").trim() == "unlimited" {
            None
        } else {
            Some(if q.get("attempts").trim().is_empty() {
                1
            } else {
                q.get("attempts")
                    .trim()
                    .parse::<u32>()
                    .context("Attempts must be 1 to 10, or unlimited.")?
            })
        };
        ensure!(
            attempts.is_none_or(|n| (1..=10).contains(&n)),
            "Attempts must be 1 to 10, or unlimited."
        );
        let time = if q.get("time_limit").trim().is_empty() {
            None
        } else {
            let n = q
                .get("time_limit")
                .trim()
                .parse::<u32>()
                .context("Enter a time limit in minutes.")?;
            ensure!(
                (1..=9999).contains(&n),
                "Time limit must be between 1 and 9999 minutes."
            );
            Some(n)
        };
        self.apply_author_due()?;
        Ok((attempts, time))
    }
}

pub fn saved_settings(snapshot: &QuizSnapshot) -> Result<(Option<u32>, Option<u32>)> {
    let get = |key: &str| {
        snapshot
            .fields
            .get(key)
            .map(String::as_str)
            .unwrap_or_default()
    };
    let attempts = if get("attempts") == "unlimited" {
        None
    } else {
        Some(if get("attempts").is_empty() {
            1
        } else {
            get("attempts")
                .parse::<u32>()
                .context("Attempts must be 1 to 10, or unlimited.")?
        })
    };
    ensure!(
        attempts.is_none_or(|n| (1..=10).contains(&n)),
        "Attempts must be 1 to 10, or unlimited."
    );
    let time = if get("time_limit").is_empty() {
        None
    } else {
        let n = get("time_limit")
            .parse::<u32>()
            .context("Enter a time limit in minutes.")?;
        ensure!(
            (1..=9999).contains(&n),
            "Time limit must be between 1 and 9999 minutes."
        );
        Some(n)
    };
    Ok((attempts, time))
}

#[cfg(test)]
mod tests {
    use super::*;

    pub fn filled(kind: QuestionType) -> QuestionEditor {
        let mut e = QuestionEditor::new(kind);
        e.set("text", "A sample question");
        match kind {
            QuestionType::MultipleChoice | QuestionType::MultiSelect => {
                for (i, id) in e.ids("answers").to_vec().iter().enumerate() {
                    e.set(format!("row/{id}/text"), format!("Answer {i}"));
                }
                let id = e.ids("answers")[0];
                e.checked.insert(format!("correct/{id}"));
            }
            QuestionType::FillBlanks => {
                e.add_blank();
                let id = e.ids("blanks")[0];
                let answer = e.ids(&format!("accepted/{id}"))[0];
                e.set(format!("row/{answer}/text"), "Paris");
            }
            QuestionType::ShortAnswer => {
                let id = e.ids("blanks")[0];
                let answer = e.ids(&format!("accepted/{id}"))[0];
                e.set(format!("row/{answer}/text"), "Paris");
            }
            QuestionType::MultiShortAnswer => {
                for (i, id) in e.ids("accepted").to_vec().iter().enumerate() {
                    e.set(format!("row/{id}/text"), format!("Answer {i}"));
                }
            }
            QuestionType::Matching => {
                for (i, id) in e.ids("pairs").to_vec().iter().enumerate() {
                    e.set(format!("row/{id}/prompt"), format!("Prompt {i}"));
                    e.set(format!("row/{id}/answer"), format!("Match {i}"));
                }
            }
            QuestionType::Ordering => {
                for (i, id) in e.ids("items").to_vec().iter().enumerate() {
                    e.set(format!("row/{id}/text"), format!("Step {i}"));
                }
            }
            QuestionType::Arithmetic | QuestionType::SignificantFigures => {
                e.set("formula", "{a} + 2");
                let id = e.add_row("variables");
                e.set(format!("row/{id}/name"), "a");
            }
            QuestionType::TrueFalse | QuestionType::WrittenResponse => {}
        }
        e
    }

    #[test]
    fn every_documented_quiz_type_builds_a_valid_payload_and_round_trips() {
        for kind in QuestionType::ALL {
            let editor = filled(kind);
            let q = editor.build().unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            validate(&q).unwrap();
            let wire = payload(&q);
            assert_eq!(wire["QuestionTypeId"], kind.api_id());
            assert_eq!(wire["Points"], 1.0);
            let saved: Question = serde_json::from_slice(&serde_json::to_vec(&q).unwrap()).unwrap();
            assert_eq!(payload(&saved), wire);
            let reopened = QuestionEditor::from_question(&saved, 0).build().unwrap();
            assert_eq!(payload(&reopened), wire);
        }
    }

    #[test]
    fn each_type_uses_its_own_contract_and_keeps_keys_out_of_question_text() {
        let mc = payload(&filled(QuestionType::MultipleChoice).build().unwrap());
        assert_eq!(mc["QuestionInfo"]["Answers"][0]["Weight"], 1.0);
        let ms = payload(&filled(QuestionType::MultiSelect).build().unwrap());
        assert_eq!(ms["QuestionInfo"]["Answers"][0]["IsCorrect"], true);
        assert!(ms["QuestionInfo"]["Answers"][0].get("Weight").is_none());
        let matching = payload(&filled(QuestionType::Matching).build().unwrap());
        assert_eq!(
            matching["QuestionInfo"]["Prompts"][0]["CorrectChoiceId"],
            matching["QuestionInfo"]["Choices"][0]["ChoiceId"]
        );
        let written = payload(&filled(QuestionType::WrittenResponse).build().unwrap());
        assert_eq!(written["QuestionTypeId"], 7);
        assert_eq!(written["QuestionInfo"]["EnableStudentEditor"], true);
        let ar = payload(&filled(QuestionType::Arithmetic).build().unwrap());
        assert_eq!(ar["QuestionInfo"]["Formula"], "{a} + 2");
        assert!(ar["QuestionInfo"].get("PrecisionLength").is_some());
        assert!(ar["QuestionInfo"].get("SigFigCount").is_none());
        let sf = payload(&filled(QuestionType::SignificantFigures).build().unwrap());
        assert_eq!(sf["QuestionInfo"]["SigFigCount"], 3);
        assert_eq!(sf["QuestionInfo"]["SigFigWorth"], 20.0);
        assert!(
            sf["QuestionInfo"]["Variables"][0]
                .get("DecimalPlaces")
                .is_none()
        );
    }

    #[test]
    fn invalid_questions_cannot_reach_publishing() {
        for kind in QuestionType::ALL {
            assert!(QuestionEditor::new(kind).build().is_err());
        }
        let mut e = filled(QuestionType::MultipleChoice);
        e.checked.clear();
        assert!(e.build().is_err());
        let mut e = filled(QuestionType::Matching);
        let id = e.ids("pairs")[0];
        e.set(format!("row/{id}/answer"), "");
        assert!(e.build().is_err());
        let mut e = filled(QuestionType::FillBlanks);
        e.set("text", "The marker is missing");
        assert!(e.build().is_err());
        let mut e = filled(QuestionType::Arithmetic);
        let id = e.ids("variables")[0];
        e.set(format!("row/{id}/step"), "0");
        assert!(e.build().is_err());
        let mut e = filled(QuestionType::SignificantFigures);
        e.set("sig_worth", "90");
        e.set("units", "m");
        e.set("units_worth", "20");
        assert!(e.build().is_err());
        let mut e = filled(QuestionType::ShortAnswer);
        e.set("points", "NaN");
        assert!(e.build().is_err());
    }

    #[test]
    fn old_multiple_choice_drafts_remain_readable() {
        let q: Question = serde_json::from_value(
            json!({"text":"Old question","answers":["A","B"],"correct":1,"points":2.0}),
        )
        .unwrap();
        validate(&q).unwrap();
        let e = QuestionEditor::from_question(&q, 0);
        let updated = e.build().unwrap();
        assert_eq!(updated.correct, 1);
        assert_eq!(updated.points, 2.0);
        assert_eq!(
            payload(&updated)["QuestionInfo"]["Answers"][1]["Weight"],
            1.0
        );
    }

    #[test]
    fn incomplete_editors_survive_draft_serialization_without_becoming_questions() {
        let mut workspace = QuizWorkspace::default();
        let mut e = QuestionEditor::new(QuestionType::Matching);
        e.set("text", "Unfinished matching question");
        let id = e.ids("pairs")[0];
        e.set(format!("row/{id}/prompt"), "Half written prompt");
        workspace.editor = Some(e);
        let bytes = serde_json::to_vec(&workspace.snapshot()).unwrap();
        let restored = QuizWorkspace::from_snapshot(&serde_json::from_slice(&bytes).unwrap());
        assert_eq!(
            restored
                .editor
                .as_ref()
                .unwrap()
                .get(&format!("row/{id}/prompt")),
            "Half written prompt"
        );
        assert!(restored.editor.as_ref().unwrap().build().is_err());
    }

    #[test]
    fn rich_markdown_and_code_blocks_convert_to_brightspace_html_while_plain_text_stays_text() {
        assert_eq!(rich("Simple question")["Type"], "Text");
        let md = "Consider the following:\n\n```rust\nfn main() { println!(\"hi <3\"); }\n```\n\nWhat does `main` print for **bold** and *italic*?";
        let out = rich(md);
        assert_eq!(out["Type"], "Html");
        let html = out["Content"].as_str().unwrap();
        assert!(html.contains("<pre><code class=\"language-rust\">"));
        assert!(html.contains("&lt;3"));
        assert!(html.contains("<code>main</code>"));
        assert!(html.contains("<strong>bold</strong>"));
        assert!(html.contains("<em>italic</em>"));
    }

    #[test]
    fn calendar_handles_week_alignment_and_gregorian_leap_years() {
        let jan = calendar_days(2026, 1);
        assert_eq!(&jan[..4], &[None, None, None, Some(1)]);
        for (year, expected) in [(2024, 29), (2025, 28), (2100, 28), (2000, 29)] {
            let days = calendar_days(year, 2);
            assert_eq!(days.iter().flatten().count(), expected);
            assert_eq!(days.len() % 7, 0);
        }
        assert_eq!(calendar_days(2026, 4).iter().flatten().count(), 30);
    }

    #[test]
    fn typed_time_normalizes_validates_and_survives_draft_recovery() {
        let mut q = QuizWorkspace::default();
        q.fields.insert("due_time".into(), TextEdit::new("17:45"));
        q.open_time_editor();
        assert_eq!(q.get("due_hour"), "17");
        assert_eq!(q.get("due_minute"), "45");
        q.fields.insert("due_hour".into(), TextEdit::new("9"));
        q.fields.insert("due_minute".into(), TextEdit::new("5"));
        assert_eq!(q.due_clock().unwrap(), "09:05");
        let restored = QuizWorkspace::from_snapshot(&q.snapshot());
        assert_eq!(restored.due_clock().unwrap(), "09:05");
        for invalid in ["24", "-1", "abc", ""] {
            q.fields.insert("due_hour".into(), TextEdit::new(invalid));
            assert!(q.due_clock().is_err());
        }
        q.fields.insert("due_hour".into(), TextEdit::new("23"));
        q.fields.insert("due_minute".into(), TextEdit::new("60"));
        assert!(q.due_clock().is_err());
        q.fields.insert("due_minute".into(), TextEdit::new("59"));
        assert_eq!(q.due_clock().unwrap(), "23:59");
    }

    #[test]
    fn settings_validate_limits_and_map_unlimited_correctly() {
        let mut s = QuizSnapshot::default();
        assert_eq!(saved_settings(&s).unwrap(), (Some(1), None));
        s.fields.insert("attempts".into(), "unlimited".into());
        s.fields.insert("time_limit".into(), "45".into());
        assert_eq!(saved_settings(&s).unwrap(), (None, Some(45)));
        s.fields.insert("time_limit".into(), "-5".into());
        assert!(saved_settings(&s).is_err());
    }

    #[cfg(debug_assertions)]
    #[test]
    fn typed_time_editor_fits_its_panel_at_all_window_widths() {
        for width in [390.0, 780.0, 1240.0] {
            let mut state = RustZone::from_state(
                crate::cli::CliOptions {
                    cookie: "/nonexistent/time-picker-test".into(),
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
            state.populate_lecturer_debug_ui();
            state.lecturer.kind = crate::lecturer::Kind::Quiz;
            state.lecturer.quiz.pane = QuizPane::Settings;
            state
                .lecturer
                .quiz
                .fields
                .insert("due_date".into(), TextEdit::new("2026-12-18"));
            state.lecturer.quiz.settings_open = Some("due_time");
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
            let panel = bounds("quiz-builder/picker-panel/due_time");
            for key in ["quiz-builder/time/hour", "quiz-builder/time/minute"] {
                let cell = bounds(key);
                assert!(
                    cell[2] >= 50.0 && cell[3] >= 40.0,
                    "{width}: time field is too small"
                );
                assert!(
                    cell[0] >= panel[0] && cell[0] + cell[2] <= panel[0] + panel[2] + 0.1,
                    "{width}: time field overflows horizontally"
                );
                assert!(
                    cell[1] >= panel[1] && cell[1] + cell[3] <= panel[1] + panel[3] + 0.1,
                    "{width}: time field overflows vertically"
                );
            }
        }
    }

    #[cfg(debug_assertions)]
    #[test]
    fn type_picker_and_all_editors_render_in_the_real_course_layout() {
        let mut state = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/nonexistent/quiz-author-test".into(),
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
        state.populate_lecturer_debug_ui();
        state.lecturer.kind = crate::lecturer::Kind::Quiz;
        state.lecturer.quiz.pane = QuizPane::Questions;
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 900.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        for kind in QuestionType::ALL {
            rt.update(|s, _| s.lecturer.quiz.group = kind.group());
            rt.frame(0.0);
            assert!(rt.find(&format!("quiz-builder/type/{kind:?}")).is_some());
        }
        for picker in ["due_date", "due_time", "attempts", "time_limit"] {
            rt.update(|s, _| {
                s.lecturer.quiz.pane = QuizPane::Settings;
                s.lecturer
                    .quiz
                    .fields
                    .insert("due_date".into(), TextEdit::new("2026-12-18"));
                s.lecturer.quiz.settings_open = Some(picker);
            });
            rt.frame(0.0);
            assert!(
                rt.find(&format!("quiz-builder/picker-panel/{picker}"))
                    .is_some()
            );
        }
        for (i, kind) in QuestionType::ALL.iter().enumerate() {
            rt.update(|s, _| {
                s.lecturer.quiz.editor = None;
                s.start_quiz_question(*kind);
            });
            rt.frame(i as f64 + 1.0);
            assert!(rt.find("quiz-builder/field/text").is_some(), "{kind:?}");
            assert!(rt.find("quiz-builder/save-question").is_some());
            rt.update(|s, _| s.lecturer.quiz.preview = true);
            rt.frame(i as f64 + 1.5);
            assert!(rt.find("quiz-builder/student-preview/current").is_some());
        }
    }
}

//! Existing course items, classlist, and assignment assessment.
//! Contracts: Brightspace res/content.html, quiz.html, news.html, dropbox.html,
//! enroll.html. Server permissions remain authoritative for every request.
use crate::{
    RustZone,
    api::{Client, SubmissionFile, SubmissionRecord},
    lecturer::Kind,
};
use anyhow::{Context, Result, bail, ensure};
use rune::TextEdit;
use serde_json::{Value, json};
use std::collections::HashSet;
mod files;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ManageTab {
    #[default]
    Create,
    Items,
    Marking,
    Classlist,
    AtRisk,
}

#[derive(Clone, Debug)]
pub struct ManagedItem {
    pub kind: Kind,
    pub id: u64,
    pub title: String,
    pub raw: Value,
}

impl ManagedItem {
    fn setting(&self, key: &str) -> String {
        let v = if key == "GradeItemId" {
            &self.raw[key]
        } else {
            match self.kind {
                Kind::Module => &self.raw[format!("Module{key}")],
                Kind::Assignment => &self.raw["Availability"][key],
                _ => &self.raw[key],
            }
        };
        v.as_str()
            .map(str::to_owned)
            .or_else(|| v.as_u64().map(|n| n.to_string()))
            .unwrap_or_default()
    }

    pub fn hidden(&self) -> bool {
        match self.kind {
            Kind::Quiz => !self.raw["IsActive"].as_bool().unwrap_or(false),
            Kind::Announcement => !self.raw["IsPublished"].as_bool().unwrap_or(false),
            _ => self.raw["IsHidden"].as_bool().unwrap_or(false),
        }
    }
    pub fn body(&self) -> String {
        plain(match self.kind {
            Kind::Quiz => &self.raw["Instructions"]["Text"],
            Kind::Assignment => &self.raw["CustomInstructions"],
            Kind::Announcement => &self.raw["Body"],
            _ => &self.raw["Description"],
        })
    }
    pub fn due(&self) -> String {
        self.raw[if self.kind == Kind::Module {
            "ModuleDueDate"
        } else {
            "DueDate"
        }]
        .as_str()
        .unwrap_or_default()
        .to_owned()
    }
}

#[derive(Clone, Debug)]
pub struct ClassMember {
    pub search: std::sync::OnceLock<String>,
    pub name: String,
    pub role: String,
    pub email: String,
    pub student_id: String,
    pub last_access: String,
}

#[derive(Clone, Debug)]
pub struct MarkingEntry {
    pub edited_rubrics: Option<Value>,
    pub id: u64,
    pub entity_type: String,
    pub name: String,
    pub feedback: Value,
    pub submissions: Vec<SubmissionRecord>,
}

#[derive(Default)]
pub struct Management {
    pub conditions: crate::views::release_conditions::Conditions,
    pub criteria: Vec<crate::rubric::Criterion>,
    pub replacement: Option<std::path::PathBuf>,
    pub tab: ManageTab,
    pub list_kind: Kind,
    pub generation: u64,
    pub loading: bool,
    pub error: Option<String>,
    pub message: Option<String>,
    pub items: Vec<ManagedItem>,
    pub selected: Option<ManagedItem>,
    pub title: TextEdit,
    pub body: TextEdit,
    pub due: TextEdit,
    pub grade_item: TextEdit,
    pub end: TextEdit,
    pub start: TextEdit,
    pub hidden: bool,
    pub confirm_delete: bool,
    pub folders: Vec<ManagedItem>,
    pub folder: Option<ManagedItem>,
    pub entries: Vec<MarkingEntry>,
    pub selected_entry: Option<usize>,
    pub role_filter: Option<String>,
    pub score: TextEdit,
    pub feedback: TextEdit,
    pub members: Vec<ClassMember>,
    pub risk: Option<crate::risk::Report>,
    pub search: TextEdit,
    pub pending_mutation: bool,
    pub feedback_files: Vec<std::path::PathBuf>,
}

impl Management {
    pub fn select_detail(&mut self, item: ManagedItem) {
        self.conditions = Default::default();
        if let Some(path) = self.replacement.take() {
            crate::lecturer_files::discard(path);
        }
        self.title = TextEdit::new(&item.title);
        self.body = TextEdit::new(item.body());
        self.start = TextEdit::new(item.setting("StartDate"));
        self.end = TextEdit::new(item.setting("EndDate"));
        self.grade_item = TextEdit::new(item.setting("GradeItemId"));
        self.due = TextEdit::new(item.due());
        self.hidden = item.hidden();
        self.selected = Some(item);
        self.confirm_delete = false;
    }
    pub fn item_dirty(&self) -> bool {
        self.selected.as_ref().is_some_and(|i| {
            self.title.text != i.title
                || self.body.text != i.body()
                || self.start.text != i.setting("StartDate")
                || self.end.text != i.setting("EndDate")
                || self.grade_item.text != i.setting("GradeItemId")
                || self.due.text != i.due()
                || self.hidden != i.hidden()
        })
    }
    pub fn marking_dirty(&self) -> bool {
        self.selected_entry
            .and_then(|i| self.entries.get(i))
            .is_some_and(|e| {
                !self.feedback_files.is_empty()
                    || self.criteria.iter().any(|c| c.dirty())
                    || self.score.text != score_text(&e.feedback)
                    || self.feedback.text != plain(&e.feedback["Feedback"])
            })
    }
    pub fn dirty(&self) -> bool {
        self.item_dirty() || self.marking_dirty()
    }
    /// The next submission without a published mark, wrapping past the end of the list.
    pub fn next_unmarked(&self) -> Option<usize> {
        let count = self.entries.len();
        let start = self.selected_entry.map_or(0, |i| i + 1);
        (0..count)
            .map(|i| (start + i) % count)
            .filter(|&i| Some(i) != self.selected_entry)
            .find(|&i| {
                let entry = &self.entries[i];
                entry.feedback["IsGraded"].as_bool() != Some(true) && !entry.submissions.is_empty()
            })
    }
    pub fn select_entry(&mut self, index: usize) {
        if self.loading {
            return;
        }
        if self.marking_dirty() {
            self.error = Some("Save the feedback before selecting another submission.".into());
            return;
        }
        if let Some(entry) = self.entries.get(index) {
            self.criteria = crate::rubric::Criterion::load(&entry.feedback);
            self.score = TextEdit::new(score_text(&entry.feedback));
            self.feedback = TextEdit::new(plain(&entry.feedback["Feedback"]));
            self.selected_entry = Some(index);
            self.feedback_files.clear();
            self.error = None;
            self.message = None;
        }
    }
}

#[derive(Debug)]
pub enum ManageData {
    Conditions(Value),
    ContentAction(String),
    Items(Vec<ManagedItem>),
    Detail(ManagedItem),
    Updated(ManagedItem),
    Visibility(ManagedItem),
    ContentFiles(
        Vec<(
            std::path::PathBuf,
            Result<crate::lecturer_api::Published, String>,
        )>,
    ),
    FeedbackFiles {
        index: usize,
        saved: crate::feedback_files::SavedFiles,
    },
    Deleted {
        kind: Kind,
        id: u64,
    },
    Folders(Vec<ManagedItem>),
    Submissions {
        folder: ManagedItem,
        entries: Vec<MarkingEntry>,
    },
    Classlist(Vec<ClassMember>),
    AtRisk {
        report: crate::risk::Report,
        folders: Vec<ManagedItem>,
    },
    Feedback {
        index: usize,
        value: Value,
    },
}

#[derive(Clone)]
pub struct ItemChanges {
    pub title: String,
    pub body: String,
    pub due: String,
    pub grade_item: String,
    pub end: String,
    pub start: String,
    pub hidden: bool,
}

pub fn plain(value: &Value) -> String {
    value["Text"]
        .as_str()
        .filter(|s| !s.is_empty())
        .or(value["Content"]
            .as_str()
            .filter(|_| value["Type"].as_str() != Some("Html")))
        .map(str::to_owned)
        .unwrap_or_else(|| {
            crate::api::strip_html_plain(
                value["Html"]
                    .as_str()
                    .or(value["Content"].as_str())
                    .unwrap_or_default(),
            )
        })
}
fn score_text(feedback: &Value) -> String {
    if let Some(symbol) = feedback["GradedSymbol"].as_str().filter(|s| !s.is_empty()) {
        return symbol.into();
    }
    feedback["Score"]
        .as_f64()
        .map(|s| s.to_string())
        .unwrap_or_default()
}
fn number(v: &Value) -> Result<u64> {
    v.as_u64()
        .or_else(|| v.as_str()?.parse().ok())
        .context("LearningZone returned an invalid item identifier")
}
fn fields(v: &Value, names: &[&str]) -> Value {
    let mut map = serde_json::Map::new();
    for name in names {
        if let Some(value) = v.get(*name) {
            map.insert((*name).into(), value.clone());
        }
    }
    Value::Object(map)
}
pub(crate) fn rich_input(value: &Value) -> Value {
    if value.is_null() {
        return Value::Null;
    }
    if value.get("Content").is_some() {
        return value.clone();
    }
    if let Some(html) = value["Html"].as_str().filter(|s| !s.is_empty()) {
        json!({"Content": html, "Type": "Html"})
    } else {
        json!({"Content": value["Text"].as_str().unwrap_or_default(), "Type": "Text"})
    }
}
fn input_or_original(new: &str, old: &Value) -> Value {
    if new == plain(old) {
        rich_input(old)
    } else {
        json!({"Content": new, "Type": "Text"})
    }
}

pub fn update_payload(item: &ManagedItem, changes: &ItemChanges) -> Result<Value> {
    ensure!(!changes.title.trim().is_empty(), "Give the item a title.");
    // Server timestamps may include milliseconds. Preserve unedited values verbatim.
    let due = if changes.due == item.due() {
        item.raw[if item.kind == Kind::Module {
            "ModuleDueDate"
        } else {
            "DueDate"
        }]
        .clone()
    } else {
        json!(crate::lecturer_api::due_date(changes.due.trim())?)
    };
    let raw = &item.raw;
    let mut body = match item.kind {
        Kind::Module => {
            let mut v = fields(
                raw,
                &[
                    "Title",
                    "ShortTitle",
                    "Type",
                    "ModuleStartDate",
                    "ModuleEndDate",
                    "ModuleDueDate",
                    "IsHidden",
                    "IsLocked",
                ],
            );
            v["Description"] = input_or_original(&changes.body, &raw["Description"]);
            v["ModuleDueDate"] = due;
            v
        }
        Kind::Lesson => {
            let mut v = fields(
                raw,
                &[
                    "Title",
                    "ShortTitle",
                    "Type",
                    "TopicType",
                    "Url",
                    "StartDate",
                    "EndDate",
                    "DueDate",
                    "IsHidden",
                    "IsLocked",
                    "OpenAsExternalResource",
                ],
            );
            v["Description"] = input_or_original(&changes.body, &raw["Description"]);
            v["DueDate"] = due;
            v["MajorUpdate"] = Value::Null;
            v["MajorUpdateText"] = Value::Null;
            v["ResetCompletionTracking"] = Value::Null;
            v
        }
        Kind::Assignment => {
            let mut v = fields(
                raw,
                &[
                    "CategoryId",
                    "Name",
                    "Availability",
                    "GroupTypeId",
                    "DueDate",
                    "DisplayInCalendar",
                    "NotificationEmail",
                    "IsHidden",
                    "IsAnonymous",
                    "DropboxType",
                    "SubmissionType",
                    "CompletionType",
                    "SubmissionRule",
                    "GradeItemId",
                    "AllowOnlyUsersWithSpecialAccess",
                ],
            );
            v["CustomInstructions"] = input_or_original(&changes.body, &raw["CustomInstructions"]);
            v["Assessment"] = if raw["Assessment"].is_null() {
                Value::Null
            } else {
                fields(&raw["Assessment"], &["ScoreDenominator"])
            };
            v["DueDate"] = due;
            if v["DueDate"].is_null()
                && raw["Availability"]["StartDate"].is_null()
                && raw["Availability"]["EndDate"].is_null()
            {
                v["DisplayInCalendar"] = json!(false);
            }
            v
        }
        Kind::Announcement => {
            let mut v = fields(
                raw,
                &[
                    "Title",
                    "Body",
                    "StartDate",
                    "EndDate",
                    "IsGlobal",
                    "IsPublished",
                    "ShowOnlyInCourseOfferings",
                    "IsAuthorInfoShown",
                    "IsPinned",
                    "IsStartDateShown",
                    "SortOrder",
                ],
            );
            if changes.body != item.body() {
                v["Body"] = json!({"Text": changes.body, "Html": null});
            }
            v
        }
        Kind::Quiz => {
            let mut v = fields(
                raw,
                &[
                    "Name",
                    "IsActive",
                    "SortOrder",
                    "AutoExportToGrades",
                    "GradeItemId",
                    "IsAutoSetGraded",
                    "Instructions",
                    "Description",
                    "StartDate",
                    "EndDate",
                    "DueDate",
                    "DisplayInCalendar",
                    "LateSubmissionInfo",
                    "SubmissionTimeLimit",
                    "SubmissionGracePeriod",
                    "Password",
                    "Header",
                    "Footer",
                    "AllowHints",
                    "DisableRightClick",
                    "DisablePagerAndAlerts",
                    "NotificationEmail",
                    "CalcTypeId",
                    "RestrictIPAddressRange",
                    "CategoryId",
                    "PreventMovingBackwards",
                    "Shuffle",
                    "AllowOnlyUsersWithSpecialAccess",
                    "IsRetakeIncorrectOnly",
                    "PagingTypeId",
                    "IsSynchronous",
                    "DeductionPercentage",
                    "HideQuestionPoints",
                    "IsSingleSession",
                    "AnnotationToolsEnabled",
                ],
            );
            for key in ["Instructions", "Description", "Header", "Footer"] {
                v[key]["Text"] = rich_input(&raw[key]["Text"]);
            }
            v["Instructions"]["Text"] =
                input_or_original(&changes.body, &raw["Instructions"]["Text"]);
            v["NumberOfAttemptsAllowed"] =
                if raw["AttemptsAllowed"]["IsUnlimited"].as_bool() == Some(true) {
                    Value::Null
                } else {
                    raw["AttemptsAllowed"]["NumberOfAttemptsAllowed"].clone()
                };
            v["DueDate"] = due;
            v
        }
    };
    body[if matches!(item.kind, Kind::Quiz | Kind::Assignment) {
        "Name"
    } else {
        "Title"
    }] = json!(changes.title.trim());
    match item.kind {
        Kind::Quiz => body["IsActive"] = json!(!changes.hidden),
        Kind::Announcement => body["IsPublished"] = json!(!changes.hidden),
        _ => body["IsHidden"] = json!(changes.hidden),
    }
    if matches!(item.kind, Kind::Assignment | Kind::Quiz)
        && changes.grade_item != item.setting("GradeItemId")
    {
        body["GradeItemId"] = json!(crate::lecturer_api::grade_item(&changes.grade_item)?);
    }
    if changes.start != item.setting("StartDate") || changes.end != item.setting("EndDate") {
        crate::lecturer_api::check_window(changes.start.trim(), changes.end.trim())?;
        for (key, edit) in [("StartDate", &changes.start), ("EndDate", &changes.end)] {
            if *edit == item.setting(key) {
                continue;
            }
            let date = json!(crate::lecturer_api::due_date(edit.trim())?);
            match item.kind {
                Kind::Assignment => body["Availability"][key] = date,
                Kind::Module => body[format!("Module{key}")] = date,
                _ => body[key] = date,
            }
        }
        if item.kind == Kind::Assignment
            && changes.start.trim().is_empty()
            && changes.end.trim().is_empty()
        {
            body["Availability"] = Value::Null;
        }
    }
    Ok(body)
}

fn item_from(kind: Kind, raw: Value) -> Result<ManagedItem> {
    let item_id = number(&raw[if kind == Kind::Quiz { "QuizId" } else { "Id" }])?;
    let title = raw[if matches!(kind, Kind::Quiz | Kind::Assignment) {
        "Name"
    } else {
        "Title"
    }]
    .as_str()
    .unwrap_or("Untitled")
    .into();
    Ok(ManagedItem {
        kind,
        id: item_id,
        title,
        raw,
    })
}

fn content_items(modules: &[Value], out: &mut Vec<ManagedItem>) -> Result<()> {
    for module in modules {
        out.push(ManagedItem {
            kind: Kind::Module,
            id: number(&module["ModuleId"])?,
            title: module["Title"].as_str().unwrap_or("Module").into(),
            raw: module.clone(),
        });
        if let Some(topics) = module["Topics"].as_array() {
            for topic in topics {
                out.push(ManagedItem {
                    kind: Kind::Lesson,
                    id: number(&topic["TopicId"])?,
                    title: topic["Title"].as_str().unwrap_or("Topic").into(),
                    raw: topic.clone(),
                });
            }
        }
        if let Some(children) = module["Modules"].as_array() {
            content_items(children, out)?;
        }
    }
    Ok(())
}

pub(crate) fn collect_pages(
    first: &str,
    prefix: &str,
    mut get: impl FnMut(&str) -> Result<Value>,
) -> Result<Vec<Value>> {
    const MAX_PAGED_ITEMS: usize = 20_000;
    let mut path = first.to_owned();
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    loop {
        ensure!(
            seen.len() < 1000 && seen.insert(path.clone()),
            "LearningZone repeated a page or returned too many pages."
        );
        let page = get(&path)?;
        let objects = page["Objects"]
            .as_array()
            .context("LearningZone returned an invalid paged response")?;
        ensure!(
            out.len().saturating_add(objects.len()) <= MAX_PAGED_ITEMS,
            "LearningZone returned too many paged items."
        );
        out.extend(objects.iter().cloned());
        let Some(next) = page["Next"].as_str().filter(|s| !s.is_empty()) else {
            return Ok(out);
        };
        let url = url::Url::parse(crate::instance::origin())?.join(next)?;
        ensure!(
            url.origin() == url::Url::parse(crate::instance::origin())?.origin()
                && url.path().starts_with(prefix),
            "LearningZone returned an unexpected pagination destination."
        );
        path = url.to_string();
    }
}

fn parse_entry(raw: Value) -> Result<MarkingEntry> {
    let entity = &raw["Entity"];
    let entity_type = match entity["EntityType"].as_str() {
        Some("User") => "user",
        Some("Group") => "group",
        _ => bail!("Unknown submission entity type"),
    }
    .into();
    let mut submissions = Vec::new();
    if let Some(values) = raw["Submissions"].as_array() {
        for value in values {
            let mut files = Vec::new();
            if let Some(values) = value["Files"].as_array() {
                for file in values {
                    files.push(SubmissionFile {
                        file_id: number(&file["FileId"])?,
                        file_name: file["FileName"].as_str().unwrap_or("submission").into(),
                        size: file["Size"].as_u64().unwrap_or(0),
                        download_url: None,
                        turnitin: None,
                    });
                }
            }
            submissions.push(SubmissionRecord {
                id: number(&value["Id"])?,
                submission_date: value["SubmissionDate"].as_str().map(str::to_owned),
                comment_text: plain(&value["Comment"]),
                files,
            });
        }
    }
    Ok(MarkingEntry {
        edited_rubrics: None,
        id: number(&entity["EntityId"])?,
        entity_type,
        name: entity["DisplayName"]
            .as_str()
            .or(entity["Name"].as_str())
            .unwrap_or("Anonymous submission")
            .into(),
        feedback: raw["Feedback"].clone(),
        submissions,
    })
}

fn feedback_projection(value: &Value) -> Value {
    let feedback = &value["Feedback"];
    json!({"Score": value["Score"].as_f64(),
        "Feedback": {"Text": feedback["Text"].as_str().unwrap_or_default(),
            "Html": feedback["Html"].as_str().filter(|s| !s.is_empty())},
        "IsGraded": value["IsGraded"].as_bool().unwrap_or(false),
        "RubricAssessments": value["RubricAssessments"].as_array().cloned().unwrap_or_default(),
        "GradedSymbol": value["GradedSymbol"].as_str().filter(|s| !s.is_empty())})
}

pub fn feedback_payload(
    current: &Value,
    score: &str,
    comment: &str,
    publish: bool,
) -> Result<Value> {
    let symbol = current["GradedSymbol"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(|_| score.trim());
    let score = if let Some(grade) = symbol {
        ensure!(!grade.is_empty(), "Enter a grade scheme symbol.");
        current["Score"].as_f64()
    } else if score.trim().is_empty() {
        None
    } else {
        Some(
            score
                .trim()
                .parse::<f64>()
                .context("Enter a numeric score, or leave it blank for feedback only.")?,
        )
    };
    ensure!(
        score.is_none_or(|s| s.is_finite() && s >= 0.0),
        "The score must be a non-negative finite number."
    );
    let mut v = feedback_projection(current);
    if let Some(symbol) = symbol {
        v["GradedSymbol"] = json!(symbol);
    }
    v["Score"] = json!(score);
    if comment != plain(&current["Feedback"]) {
        v["Feedback"] = json!({"Text": comment, "Html": null});
    }
    if v["Feedback"].is_null() {
        v["Feedback"] = json!({"Text": "", "Html": null});
    }
    v["IsGraded"] = json!(publish || current["IsGraded"].as_bool().unwrap_or(false));
    Ok(v)
}

impl Client {
    fn require_teaching(&self, course: u64) -> Result<()> {
        ensure!(
            self.is_lecturer(course),
            "No teaching role was detected for this course."
        );
        Ok(())
    }
    fn managed_path(&self, course: u64, kind: Kind, id: u64) -> String {
        let suffix = match kind {
            Kind::Module => "content/modules",
            Kind::Lesson => "content/topics",
            Kind::Quiz => "quizzes",
            Kind::Assignment => "dropbox/folders",
            Kind::Announcement => "news",
        };
        format!("/d2l/api/le/{}/{course}/{suffix}/{id}", self.le)
    }
    pub fn managed_items(&self, course: u64, kind: Kind) -> Result<Vec<ManagedItem>> {
        self.require_teaching(course)?;
        let root = format!("/d2l/api/le/{}/{course}/", self.le);
        if matches!(kind, Kind::Module | Kind::Lesson) {
            let toc: Value = self.json(&format!("{root}content/toc"))?;
            let mut items = Vec::new();
            content_items(
                toc["Modules"]
                    .as_array()
                    .context("Missing course modules")?,
                &mut items,
            )?;
            return Ok(items);
        }
        let values = if kind == Kind::Quiz {
            collect_pages(&format!("{root}quizzes/"), &root, |p| self.json(p))?
        } else {
            self.json::<Vec<Value>>(&format!(
                "{root}{}",
                if kind == Kind::Assignment {
                    "dropbox/folders/"
                } else {
                    "news/"
                }
            ))?
        };
        values.into_iter().map(|raw| item_from(kind, raw)).collect()
    }
    pub fn managed_detail(&self, course: u64, kind: Kind, item_id: u64) -> Result<ManagedItem> {
        self.require_teaching(course)?;
        item_from(kind, self.json(&self.managed_path(course, kind, item_id))?)
    }
    pub fn update_managed(
        &self,
        course: u64,
        original: &ManagedItem,
        changes: &ItemChanges,
    ) -> Result<ManagedItem> {
        self.require_teaching(course)?;
        let current = self.managed_detail(course, original.kind, original.id)?;
        // Comparing the writable projection ignores harmless read counters while
        // preventing the form from silently overwriting another lecturer's edit.
        let baseline = ItemChanges {
            title: original.title.clone(),
            body: original.body(),
            due: original.due(),
            grade_item: original.setting("GradeItemId"),
            end: original.setting("EndDate"),
            start: original.setting("StartDate"),
            hidden: original.hidden(),
        };
        let latest = ItemChanges {
            title: current.title.clone(),
            body: current.body(),
            due: current.due(),
            grade_item: current.setting("GradeItemId"),
            end: current.setting("EndDate"),
            start: current.setting("StartDate"),
            hidden: current.hidden(),
        };
        ensure!(
            update_payload(original, &baseline)? == update_payload(&current, &latest)?,
            "This item changed in LearningZone. Reload it before saving your changes."
        );
        let body = update_payload(&current, changes)?;
        let response = self.author_json(
            course,
            "PUT",
            &self.managed_path(course, current.kind, current.id),
            body,
        )?;
        item_from(current.kind, response)
    }
    pub fn delete_managed(&self, course: u64, item: &ManagedItem) -> Result<()> {
        self.require_teaching(course)?;
        self.author_request(
            course,
            "DELETE",
            &self.managed_path(course, item.kind, item.id),
            "application/json",
            Vec::new(),
        )?;
        Ok(())
    }
    pub fn teaching_classlist(&self, course: u64) -> Result<Vec<ClassMember>> {
        self.require_teaching(course)?;
        let root = format!("/d2l/api/le/{}/{course}/", self.le);
        let values = collect_pages(&format!("{root}classlist/paged/"), &root, |p| self.json(p))?;
        Ok(values
            .into_iter()
            .map(|v| ClassMember {
                search: Default::default(),
                name: v["DisplayName"].as_str().unwrap_or("Name withheld").into(),
                role: v["ClasslistRoleDisplayName"]
                    .as_str()
                    .unwrap_or_default()
                    .into(),
                email: v["Email"].as_str().unwrap_or_default().into(),
                student_id: v["OrgDefinedId"].as_str().unwrap_or_default().into(),
                last_access: v["LastAccessed"].as_str().unwrap_or_default().into(),
            })
            .collect())
    }
    pub fn teaching_submissions(&self, course: u64, folder: u64) -> Result<Vec<MarkingEntry>> {
        self.require_teaching(course)?;
        let root = format!("/d2l/api/le/{}/{course}/", self.le);
        collect_pages(
            &format!("{root}dropbox/folders/{folder}/submissions/paged/"),
            &root,
            |p| self.json(p),
        )?
        .into_iter()
        .map(parse_entry)
        .collect()
    }
    pub fn assess_submission(
        &self,
        course: u64,
        folder: u64,
        entry: &MarkingEntry,
        score: &str,
        comment: &str,
        publish: bool,
    ) -> Result<Value> {
        self.require_teaching(course)?;
        ensure!(
            matches!(entry.entity_type.as_str(), "user" | "group"),
            "Invalid submission entity type"
        );
        let path = format!(
            "/d2l/api/le/{}/{course}/dropbox/folders/{folder}/feedback/{}/{}",
            self.le, entry.entity_type, entry.id
        );
        let current: Value = self.json(&path)?;
        ensure!(
            feedback_projection(&current) == feedback_projection(&entry.feedback),
            "This feedback changed in LearningZone. Reload the submissions before saving."
        );
        let mut body = feedback_payload(&current, score, comment, publish)?;
        if let Some(edited) = &entry.edited_rubrics {
            body["RubricAssessments"] = edited.clone();
        }
        self.author_json(course, "POST", &path, body.clone())?;
        let mut saved = current;
        for (key, value) in body
            .as_object()
            .ok_or_else(|| anyhow::anyhow!("Invalid feedback payload"))?
        {
            saved[key] = value.clone();
        }
        Ok(self.json(&path).unwrap_or(saved))
    }
}

impl RustZone {
    pub(crate) fn run_lecturer_management(
        &mut self,
        mutation: bool,
        task: impl FnOnce(Client, u64) -> Result<ManageData> + Send + 'static,
    ) {
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            self.lecturer.manage.error = Some("UI preview only: live changes are disabled.".into());
            return;
        }
        if self.lecturer.manage.loading || self.lecturer.publishing {
            return;
        }
        let course_id = self.lecturer.course_id;
        let Some(client) = self.client.clone().filter(|c| c.is_lecturer(course_id)) else {
            return;
        };
        let m = &mut self.lecturer.manage;
        m.generation += 1;
        let generation = m.generation;
        m.loading = true;
        m.pending_mutation = mutation;
        m.error = None;
        m.message = None;
        self.spawn_bg(move |tx, waker| {
            let result = task(client, course_id).map_err(|e| format!("{e:#}"));
            let _ = tx.send_blocking(crate::AppMsg::LecturerManaged {
                course_id,
                generation,
                result,
            });
            if let Some(w) = waker {
                w();
            }
        });
    }
    pub fn upload_content_files(&mut self) {
        let Some(module) = self.lecturer.content_upload_module else {
            return;
        };
        let files = self
            .lecturer
            .content_files
            .iter()
            .filter(|f| f.pending())
            .map(|f| f.path.clone())
            .collect::<Vec<_>>();
        if files.is_empty() {
            return;
        }
        let hidden = self.lecturer.content_upload_hidden;
        self.run_lecturer_management(true, move |client, course| {
            let mut uploaded = Vec::new();
            for path in files {
                let result = client
                    .publish_content_file(course, module, &path, hidden)
                    .map_err(|e| format!("{e:#}"));
                let failed = result.is_err();
                if !failed {
                    crate::lecturer_files::discard(path.clone());
                }
                uploaded.push((path, result));
                if failed {
                    break;
                }
            }
            Ok(ManageData::ContentFiles(uploaded))
        });
    }
    pub fn set_content_visibility(&mut self, kind: Kind, item_id: u64, hidden: bool) {
        let Some(course_id) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        if !self.has_teaching_access(course_id)
            || self.lecturer.manage.loading
            || self.lecturer.publishing
        {
            return;
        }
        if self.lecturer.manage.dirty() {
            self.lecturer.manage.error = Some("Save or discard your changes first.".into());
            return;
        }
        if self.lecturer.course_id != course_id || !self.lecturer.loaded {
            self.open_lecturer_studio(course_id);
            self.course_tab = crate::CourseTab::Content;
        }
        if self.lecturer.course_id != course_id {
            return;
        }
        self.run_lecturer_management(true, move |client, course| {
            let original = client.managed_detail(course, kind, item_id)?;
            let changes = ItemChanges {
                title: original.title.clone(),
                body: original.body(),
                due: original.due(),
                grade_item: original.setting("GradeItemId"),
                end: original.setting("EndDate"),
                start: original.setting("StartDate"),
                hidden,
            };
            Ok(ManageData::Visibility(
                client.update_managed(course, &original, &changes)?,
            ))
        });
    }
    pub fn lecturer_manage_tab(&mut self, tab: ManageTab) {
        if self.lecturer.manage.loading || self.lecturer.publishing {
            return;
        }
        if self.lecturer.manage.dirty() {
            self.lecturer.manage.error =
                Some("Save or discard the current changes before switching tabs.".into());
            return;
        }
        self.lecturer.manage.tab = tab;
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            self.debug_lecturer_tab(tab);
            return;
        }
        match tab {
            ManageTab::Create => {}
            ManageTab::Items => self.load_lecturer_items(Kind::Module),
            ManageTab::Marking => self.run_lecturer_management(false, |c, id| {
                Ok(ManageData::Folders(c.managed_items(id, Kind::Assignment)?))
            }),
            ManageTab::Classlist => self.run_lecturer_management(false, |c, id| {
                Ok(ManageData::Classlist(c.teaching_classlist(id)?))
            }),
            ManageTab::AtRisk => {
                self.lecturer.manage.risk = None;
                self.run_lecturer_management(false, |c, id| c.at_risk(id));
            }
        }
    }
    pub fn load_lecturer_items(&mut self, kind: Kind) {
        if self.lecturer.manage.loading {
            return;
        }
        if self.lecturer.manage.dirty() {
            self.lecturer.manage.error = Some("Save or discard the current changes first.".into());
            return;
        }
        self.lecturer.manage.list_kind = kind;
        self.lecturer.manage.selected = None;
        self.lecturer.manage.items.clear();
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            self.lecturer.manage.items = crate::lecturer_debug::items(kind);
            return;
        }
        self.run_lecturer_management(false, move |c, id| {
            Ok(ManageData::Items(c.managed_items(id, kind)?))
        });
    }
    pub fn load_lecturer_detail(&mut self, kind: Kind, item_id: u64) {
        if self.lecturer.manage.dirty() {
            self.lecturer.manage.error = Some("Save or discard the current changes first.".into());
            return;
        }
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            if let Some(item) = crate::lecturer_debug::items(kind)
                .into_iter()
                .find(|i| i.kind == kind && i.id == item_id)
            {
                self.lecturer.manage.select_detail(item);
            }
            return;
        }
        self.run_lecturer_management(false, move |c, id| {
            Ok(ManageData::Detail(c.managed_detail(id, kind, item_id)?))
        });
    }
    pub fn save_lecturer_changes(&mut self) {
        let m = &self.lecturer.manage;
        let Some(original) = m.selected.clone() else {
            return;
        };
        let changes = ItemChanges {
            title: m.title.text.clone(),
            body: m.body.text.clone(),
            due: m.due.text.clone(),
            grade_item: m.grade_item.text.clone(),
            end: m.end.text.clone(),
            start: m.start.text.clone(),
            hidden: m.hidden,
        };
        if let Err(error) = update_payload(&original, &changes) {
            self.lecturer.manage.error = Some(error.to_string());
            return;
        }
        self.run_lecturer_management(true, move |c, id| {
            Ok(ManageData::Updated(
                c.update_managed(id, &original, &changes)?,
            ))
        });
    }
    pub fn delete_lecturer_item(&mut self) {
        if !self.lecturer.manage.confirm_delete {
            return;
        }
        let Some(item) = self.lecturer.manage.selected.clone() else {
            return;
        };
        self.run_lecturer_management(true, move |c, id| {
            c.delete_managed(id, &item)?;
            Ok(ManageData::Deleted {
                kind: item.kind,
                id: item.id,
            })
        });
    }
    pub fn load_marking_submissions(&mut self, folder_id: u64) {
        if self.lecturer.manage.marking_dirty() {
            self.lecturer.manage.error = Some("Save or discard the current feedback first.".into());
            return;
        }
        #[cfg(debug_assertions)]
        if self.lecturer_ui {
            let m = &mut self.lecturer.manage;
            m.folder = crate::lecturer_debug::items(Kind::Assignment)
                .into_iter()
                .find(|i| i.id == folder_id);
            m.entries = crate::lecturer_debug::entries();
            m.selected_entry = None;
            return;
        }
        self.run_lecturer_management(false, move |c, id| {
            let (folder, entries) = std::thread::scope(|s| {
                let folder_h = s.spawn(|| c.managed_detail(id, Kind::Assignment, folder_id));
                let entries = c.teaching_submissions(id, folder_id);
                (
                    folder_h
                        .join()
                        .unwrap_or_else(|_| Err(anyhow::anyhow!("Assignment worker failed"))),
                    entries,
                )
            });
            Ok(ManageData::Submissions {
                folder: folder?,
                entries: entries?,
            })
        });
    }
    pub fn mark_next(&mut self) {
        match self.lecturer.manage.next_unmarked() {
            Some(index) => {
                self.lecturer.manage.select_entry(index);
                self.lecturer_active_criterion = 0;
                self.lecturer.active_dropdown = None;
            }
            None => self.push_toast("No other submissions need marking"),
        }
    }
    /// Comments whose title or text contains the filter, with their position in the bank.
    pub fn matching_snippets(&self) -> Vec<usize> {
        let query = self.snippet_filter.text.trim().to_lowercase();
        self.lecturer_snippets
            .items
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.label.to_lowercase().contains(&query) || s.body.to_lowercase().contains(&query)
            })
            .map(|(i, _)| i)
            .collect()
    }
    pub fn insert_snippet(&mut self, index: usize) {
        let Some(snippet) = self.lecturer_snippets.items.get(index) else {
            return;
        };
        let feedback = &mut self.lecturer.manage.feedback;
        if !feedback.text.trim().is_empty() {
            feedback.insert("\n");
        }
        feedback.insert(&snippet.body);
        self.snippet_filter.clear();
    }
    pub fn toggle_snippet_form(&mut self) {
        self.snippet_form_open = !self.snippet_form_open;
        // Feedback that is worth reusing is usually already written.
        if self.snippet_form_open && self.snippet_body_edit.text.trim().is_empty() {
            self.snippet_body_edit = TextEdit::new(self.lecturer.manage.feedback.text.trim());
        }
    }
    pub fn save_lecturer_feedback(&mut self, publish: bool) {
        let m = &self.lecturer.manage;
        let (Some(folder), Some(index)) = (m.folder.as_ref(), m.selected_entry) else {
            return;
        };
        let Some(mut entry) = m.entries.get(index).cloned() else {
            return;
        };
        if m.criteria.iter().any(|c| c.dirty()) {
            let mut edited = entry.feedback.clone();
            for criterion in &m.criteria {
                if let Err(e) = criterion.apply(&mut edited) {
                    self.lecturer.manage.error = Some(e.to_string());
                    return;
                }
            }
            entry.edited_rubrics = Some(edited["RubricAssessments"].clone());
        }
        if let Err(e) = feedback_payload(&entry.feedback, &m.score.text, &m.feedback.text, publish)
        {
            self.lecturer.manage.error = Some(e.to_string());
            return;
        }
        let folder_id = folder.id;
        let score = m.score.text.clone();
        let comment = m.feedback.text.clone();
        let files = m.feedback_files.clone();
        self.run_lecturer_management(true, move |c, id| {
            if !files.is_empty() {
                return Ok(ManageData::FeedbackFiles {
                    index,
                    saved: c.save_feedback_files(
                        id,
                        folder_id,
                        &entry,
                        (&score, &comment, publish),
                        &files,
                    )?,
                });
            }
            Ok(ManageData::Feedback {
                index,
                value: c.assess_submission(id, folder_id, &entry, &score, &comment, publish)?,
            })
        });
    }
    pub fn discard_lecturer_changes(&mut self) {
        let m = &mut self.lecturer.manage;
        if m.loading {
            return;
        }
        if let Some(item) = m.selected.clone() {
            m.select_detail(item);
        }
        if let Some(index) = m.selected_entry {
            for p in m.feedback_files.drain(..) {
                crate::lecturer_files::discard(p);
            }
            m.selected_entry = None;
            m.select_entry(index);
        }
        m.error = None;
    }
    pub fn finish_lecturer_management(
        &mut self,
        course_id: u64,
        generation: u64,
        result: Result<ManageData, String>,
    ) {
        if self.lecturer.course_id != course_id || self.lecturer.manage.generation != generation {
            return;
        }
        let m = &mut self.lecturer.manage;
        m.loading = false;
        let mutation = m.pending_mutation;
        m.pending_mutation = false;
        match result {
            Err(error) => {
                m.error = Some(error);
                return;
            }
            Ok(data) => {
                match data {
                    ManageData::ContentFiles(files) => {
                        for (path, result) in files {
                            if let Some(file) = self
                                .lecturer
                                .content_files
                                .iter_mut()
                                .find(|f| f.path == path)
                            {
                                match result {
                                    Ok(item) => file.published = Some(item),
                                    Err(error) => file.error = Some(error),
                                }
                            }
                        }
                    }
                    ManageData::Visibility(item) => {
                        fn apply(
                            modules: &mut [crate::api::Module],
                            kind: Kind,
                            id: u64,
                            hidden: bool,
                        ) {
                            for module in modules {
                                if kind == Kind::Module && module.module_id == id {
                                    module.is_hidden = hidden;
                                }
                                for topic in &mut module.topics {
                                    if kind == Kind::Lesson && topic.topic_id == id {
                                        topic.is_hidden = hidden;
                                    }
                                }
                                apply(&mut module.modules, kind, id, hidden);
                            }
                        }
                        if self.course.as_ref().map(|c| c.id) == Some(course_id)
                            && let Some(toc) = self.toc.as_mut()
                        {
                            apply(
                                &mut std::sync::Arc::make_mut(toc).modules,
                                item.kind,
                                item.id,
                                item.hidden(),
                            );
                        }
                        m.message = Some(
                            if item.hidden() {
                                "Hidden from students"
                            } else {
                                "Visible to students"
                            }
                            .into(),
                        );
                    }
                    ManageData::Items(items) => m.items = items,
                    ManageData::Conditions(data) => {
                        m.conditions = crate::views::release_conditions::Conditions {
                            data: Some(data),
                            ..Default::default()
                        }
                    }
                    ManageData::ContentAction(message) => m.message = Some(message),
                    ManageData::Detail(item) => m.select_detail(item),
                    ManageData::Updated(item) => {
                        if let Some(old) = m
                            .items
                            .iter_mut()
                            .find(|i| i.kind == item.kind && i.id == item.id)
                        {
                            *old = item.clone();
                        }
                        m.select_detail(item);
                        m.message = Some("Changes saved to LearningZone.".into());
                    }
                    ManageData::Deleted { kind, id } => {
                        m.items.retain(|i| i.kind != kind || i.id != id);
                        m.selected = None;
                        m.confirm_delete = false;
                        m.message = Some("Item deleted from LearningZone. Reload the list to refresh its structure.".into());
                    }
                    ManageData::Folders(folders) => m.folders = folders,
                    ManageData::Submissions { folder, entries } => {
                        m.folder = Some(folder);
                        m.entries = entries;
                        m.selected_entry = None;
                    }
                    ManageData::Classlist(members) => m.members = members,
                    ManageData::AtRisk { report, folders } => {
                        m.risk = Some(report);
                        m.folders = folders;
                    }
                    ManageData::FeedbackFiles { index, saved } => {
                        if let Some(entry) = m.entries.get_mut(index) {
                            entry.feedback = saved.feedback;
                        }
                        m.selected_entry = None;
                        m.feedback_files.clear();
                        m.select_entry(index);
                        m.feedback_files = saved.remaining;
                        m.error = saved.error;
                        if m.error.is_none() {
                            m.message =
                                Some("Feedback and attachments saved to LearningZone.".into());
                        }
                    }
                    ManageData::Feedback { index, value } => {
                        if let Some(entry) = m.entries.get_mut(index) {
                            entry.feedback = value;
                        }
                        m.selected_entry = None;
                        m.select_entry(index);
                        m.message = Some("Grade and feedback saved to LearningZone.".into());
                    }
                }
            }
        }
        if mutation {
            self.rebuild_rows();
            self.content_cache.remove(&course_id);
            self.news_cache.remove(&course_id);
            self.deadlines_cache.remove(&course_id);
            self.course_quizzes.remove(&course_id);
            self.bump_data_rev();
            self.refresh_lecturer_course(course_id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(item: &ManagedItem) -> ItemChanges {
        ItemChanges {
            title: item.title.clone(),
            body: item.body(),
            due: item.due(),
            grade_item: item.setting("GradeItemId"),
            end: item.setting("EndDate"),
            start: item.setting("StartDate"),
            hidden: item.hidden(),
        }
    }

    #[test]
    fn quiz_updates_preserve_restrictions_attempts_and_rich_text() {
        let item = item_from(Kind::Quiz, json!({"QuizId": 42, "Name": "Quiz", "IsActive": true,
            "Instructions": {"Text": {"Text": "Read carefully", "Html": "<p><b>Read carefully</b></p>"}, "IsDisplayed": true},
            "Description": {"Text": {"Text": "Description", "Html": null}, "IsDisplayed": false},
            "Header": {"Text": {"Text": "", "Html": null}, "IsDisplayed": false},
            "Footer": {"Text": {"Text": "", "Html": null}, "IsDisplayed": false},
            "DueDate": "2026-12-18T17:00:00.000Z", "AttemptsAllowed": {"IsUnlimited": false, "NumberOfAttemptsAllowed": 3},
            "SubmissionTimeLimit": {"IsEnforced": true, "ShowClock": true, "TimeLimitValue": 45},
            "Password": "fixture-password", "GradeItemId": 8, "Shuffle": true,
            "StartDate": "2026-12-17T09:00:00Z", "AllowOnlyUsersWithSpecialAccess": true})).unwrap();
        let mut edit = changes(&item);
        edit.title = "Renamed quiz".into();
        edit.hidden = true;
        let payload = update_payload(&item, &edit).unwrap();
        assert_eq!(payload["Name"], "Renamed quiz");
        assert_eq!(payload["IsActive"], false);
        assert_eq!(payload["NumberOfAttemptsAllowed"], 3);
        assert_eq!(payload["SubmissionTimeLimit"]["TimeLimitValue"], 45);
        assert_eq!(payload["Password"], "fixture-password");
        assert_eq!(payload["GradeItemId"], 8);
        assert_eq!(payload["Instructions"]["Text"]["Type"], "Html");
        assert_eq!(
            payload["Instructions"]["Text"]["Content"],
            "<p><b>Read carefully</b></p>"
        );
        assert_eq!(payload["DueDate"], "2026-12-18T17:00:00.000Z");
        assert!(payload.get("QuizId").is_none());
        assert!(payload.get("AttemptsAllowed").is_none());
    }

    #[test]
    fn assignment_updates_keep_submission_rules_grade_links_and_availability() {
        let item = item_from(Kind::Assignment, json!({"Id": 9, "Name": "Essay", "IsHidden": false,
            "CustomInstructions": {"Text": "Instructions", "Html": "<p>Instructions</p>"},
            "DueDate": "2026-12-18T17:00:00Z", "Availability": {"StartDate": "2026-12-01T09:00:00Z", "EndDate": null},
            "Assessment": {"ScoreDenominator": 100, "Rubrics": [{"Id": 3}]}, "GradeItemId": 55,
            "SubmissionType": 1, "SubmissionRule": 4, "DropboxType": 2, "IsAnonymous": true, "DisplayInCalendar": true})).unwrap();
        let mut edit = changes(&item);
        edit.body = "New instructions".into();
        edit.due.clear();
        let payload = update_payload(&item, &edit).unwrap();
        assert_eq!(payload["SubmissionType"], 1);
        assert_eq!(payload["SubmissionRule"], 4);
        assert_eq!(payload["GradeItemId"], 55);
        assert_eq!(payload["IsAnonymous"], true);
        assert_eq!(payload["Availability"], item.raw["Availability"]);
        assert_eq!(payload["DisplayInCalendar"], true);
        assert_eq!(payload["CustomInstructions"]["Content"], "New instructions");
        assert!(payload["DueDate"].is_null());
        assert!(payload["Assessment"].get("Rubrics").is_none());
        edit.due = "not a date".into();
        assert!(update_payload(&item, &edit).is_err());
    }

    #[test]
    fn select_box_uses_a_scheme_symbol() {
        let current = json!({"GradedSymbol":"B","Score":70});
        let payload = feedback_payload(&current, "A", "Great", true).unwrap();
        assert_eq!(payload["GradedSymbol"], "A");
        assert_eq!(score_text(&payload), "A");
    }

    #[test]
    fn feedback_preserves_rubrics_and_never_unpublishes_existing_grades() {
        let current = json!({"Score": 70, "Feedback": {"Text": "Good work", "Html": "<b>Good work</b>"},
            "IsGraded": true, "RubricAssessments": [{"RubricId": 12, "OverallScore": 70}], "GradedSymbol": null});
        let payload = feedback_payload(&current, "75", "Good work", false).unwrap();
        assert_eq!(payload["Score"], 75.0);
        assert_eq!(payload["IsGraded"], true);
        assert_eq!(payload["RubricAssessments"], current["RubricAssessments"]);
        assert_eq!(payload["Feedback"]["Html"], "<b>Good work</b>");
        for invalid in ["-1", "NaN", "inf", "abc"] {
            assert!(feedback_payload(&current, invalid, "Feedback", true).is_err());
        }
        let fresh = feedback_payload(&Value::Null, "", "Please revise", false).unwrap();
        assert!(fresh["Score"].is_null());
        assert_eq!(fresh["IsGraded"], false);
        assert_eq!(fresh["Feedback"]["Text"], "Please revise");
        assert_eq!(
            feedback_projection(&Value::Null),
            feedback_projection(&json!({"Score": null,
            "Feedback": {"Text": "", "Html": ""}, "IsGraded": false, "RubricAssessments": [], "GradedSymbol": null}))
        );
    }

    #[test]
    fn submissions_respect_anonymous_display_names_and_support_groups() {
        let raw = json!({"Entity": {"EntityId": 11, "EntityType": "User", "DisplayName": "Anonymous learner 001"},
            "Feedback": null, "Submissions": [{"Id": 22, "SubmittedBy": {"DisplayName": "Do not use this name"},
                "SubmissionDate": "2026-12-09T12:00:00Z", "Comment": {"Text": "My report", "Html": null},
                "Files": [{"FileId": 33, "FileName": "report.pdf", "Size": 1234}]}]});
        let entry = parse_entry(raw).unwrap();
        assert_eq!(entry.name, "Anonymous learner 001");
        assert_eq!(entry.entity_type, "user");
        assert_eq!(entry.submissions[0].files[0].file_id, 33);
        assert_eq!(entry.submissions[0].comment_text, "My report");
        let group = parse_entry(json!({"Entity": {"EntityId": "55", "EntityType": "Group", "Name": "Team A"}, "Submissions": []})).unwrap();
        assert_eq!(group.entity_type, "group");
        assert_eq!(group.name, "Team A");
    }

    #[test]
    fn paging_follows_next_links_and_rejects_cross_course_or_external_destinations() {
        let first = "/d2l/api/le/1.100/101/classlist/paged/";
        let prefix = "/d2l/api/le/1.100/101/";
        let mut calls = 0;
        let values = collect_pages(first, prefix, |_| {
            calls += 1;
            Ok(if calls == 1 {
                json!({"Objects": [{"DisplayName": "A"}], "Next": format!("{first}?bookmark=2")})
            } else {
                json!({"Objects": [{"DisplayName": "B"}], "Next": null})
            })
        })
        .unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(calls, 2);
        for next in [
            "https://example.invalid/steal",
            "/d2l/api/le/1.100/999/classlist/paged/",
        ] {
            let mut calls = 0;
            assert!(
                collect_pages(first, prefix, |_| {
                    calls += 1;
                    Ok(json!({"Objects": [], "Next": next}))
                })
                .is_err()
            );
            assert_eq!(calls, 1);
        }
        assert!(
            collect_pages(first, prefix, |_| Ok(json!({"Objects": [], "Next": first}))).is_err()
        );
    }

    #[test]
    fn all_management_operations_reject_student_accounts_before_network_access() {
        let client = Client::test_with_teaching_courses(&[]);
        let item = item_from(Kind::Assignment, json!({"Id": 1, "Name": "Essay"})).unwrap();
        assert!(client.managed_items(101, Kind::Assignment).is_err());
        assert!(client.managed_detail(101, Kind::Assignment, 1).is_err());
        assert!(client.update_managed(101, &item, &changes(&item)).is_err());
        assert!(client.delete_managed(101, &item).is_err());
        assert!(client.teaching_classlist(101).is_err());
        assert!(client.teaching_submissions(101, 1).is_err());
        let entry = MarkingEntry {
            edited_rubrics: None,
            id: 1,
            entity_type: "user".into(),
            name: "Sample".into(),
            feedback: Value::Null,
            submissions: Vec::new(),
        };
        assert!(
            client
                .assess_submission(101, 1, &entry, "5", "Feedback", true)
                .is_err()
        );
    }
}

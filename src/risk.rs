//! Which students have missing work or low marks, from the course's individual assignments.
use crate::{
    api::{self, Client},
    lecturer::{Kind, is_teaching_role},
    lecturer_manage::{ManageData, ManagedItem, MarkingEntry, collect_pages},
};
use anyhow::Result;
use serde_json::Value;
use std::{collections::HashMap, sync::Mutex};

const WORKERS: usize = 4;
pub const PASS_MARKS: [u32; 4] = [40, 50, 60, 70];

#[derive(Clone, Debug, PartialEq)]
pub struct Student {
    pub id: u64,
    pub name: String,
    pub last_access: String,
    /// Assignment indexes that are past due with nothing submitted.
    pub missing: Vec<usize>,
    /// Published marks as an assignment index and a percentage.
    pub marks: Vec<(usize, f64)>,
}

impl Student {
    pub fn low(&self, pass: u32) -> impl Iterator<Item = (usize, f64)> + '_ {
        self.marks
            .iter()
            .copied()
            .filter(move |(_, mark)| *mark < f64::from(pass))
    }
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub assignments: Vec<(u64, String)>,
    pub students: Vec<Student>,
    /// Assignments that are left out on purpose, with the reason.
    pub excluded: Vec<(String, &'static str)>,
    /// Assignments that could not be loaded, so the list may be incomplete.
    pub failed: Vec<String>,
}

impl Report {
    /// Students to look at, those with the most problems first.
    pub fn flagged(&self, pass: u32) -> Vec<usize> {
        let problems = |s: &Student| (s.missing.len() + s.low(pass).count(), s.missing.len());
        let mut rows: Vec<_> = (0..self.students.len())
            .filter(|&i| problems(&self.students[i]).0 > 0)
            .collect();
        rows.sort_by(|&a, &b| {
            let (a, b) = (&self.students[a], &self.students[b]);
            problems(b)
                .cmp(&problems(a))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        rows
    }
}

/// Why an assignment says nothing about individual students.
fn exclusion(folder: &Value) -> Option<&'static str> {
    if folder["IsAnonymous"].as_bool() == Some(true) {
        // Combining its marks with names would undo the anonymity.
        Some("anonymous marking")
    } else if !folder["GroupTypeId"].is_null() {
        Some("group work")
    } else {
        None
    }
}

/// Whether students hand something in through LearningZone (a file or text).
fn collects_work(folder: &Value) -> bool {
    folder["SubmissionType"].as_u64().is_none_or(|t| t <= 1)
}

fn id(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}

pub fn build(
    classlist: &[Value],
    folders: Vec<(ManagedItem, Option<Vec<MarkingEntry>>)>,
    now: i64,
) -> Report {
    let mut report = Report::default();
    let mut index = HashMap::new();
    let role = |v: &Value| {
        v["ClasslistRoleDisplayName"]
            .as_str()
            .unwrap_or_default()
            .to_lowercase()
    };
    let learner = |role: &str| role.contains("learner") || role.contains("student");
    // Leave out moderators and observers where the roles say who the students are.
    let named = classlist.iter().any(|v| learner(&role(v)));
    for v in classlist {
        let role = role(v);
        let student = !is_teaching_role(&role) && (!named || learner(&role));
        let Some(id) = id(&v["Identifier"]).filter(|_| student) else {
            continue;
        };
        index.insert(id, report.students.len());
        report.students.push(Student {
            id,
            name: v["DisplayName"].as_str().unwrap_or("Name withheld").into(),
            last_access: v["LastAccessed"].as_str().unwrap_or_default().into(),
            missing: Vec::new(),
            marks: Vec::new(),
        });
    }
    for (folder, entries) in folders {
        if folder.hidden() {
            continue;
        }
        if let Some(reason) = exclusion(&folder.raw) {
            report.excluded.push((folder.title, reason));
            continue;
        }
        let Some(entries) = entries else {
            report.failed.push(folder.title);
            continue;
        };
        let ix = report.assignments.len();
        let total = folder.raw["Assessment"]["ScoreDenominator"]
            .as_f64()
            .filter(|n| *n > 0.0);
        let overdue = collects_work(&folder.raw)
            && api::parse_iso_unix(&folder.due()).is_some_and(|due| due < now);
        report.assignments.push((folder.id, folder.title));
        let mut done = vec![false; report.students.len()];
        for entry in entries.iter().filter(|e| e.entity_type == "user") {
            let Some(&row) = index.get(&entry.id) else {
                continue;
            };
            let marked = entry.feedback["IsGraded"].as_bool() == Some(true);
            done[row] = marked || !entry.submissions.is_empty();
            if marked
                && let Some(total) = total
                && let Some(score) = entry.feedback["Score"].as_f64()
            {
                report.students[row].marks.push((ix, score / total * 100.0));
            }
        }
        if overdue {
            for (student, done) in report.students.iter_mut().zip(done) {
                if !done {
                    student.missing.push(ix);
                }
            }
        }
    }
    report
}

impl Client {
    pub(crate) fn at_risk(&self, course: u64) -> Result<ManageData> {
        let folders = self.managed_items(course, Kind::Assignment)?;
        let root = format!("/d2l/api/le/{}/{course}/", self.le);
        let classlist = collect_pages(&format!("{root}classlist/paged/"), &root, |p| self.json(p))?;
        let queue = Mutex::new(folders.iter().enumerate());
        let loaded = Mutex::new(HashMap::new());
        std::thread::scope(|scope| {
            for _ in 0..WORKERS {
                scope.spawn(|| {
                    loop {
                        let next = queue.lock().unwrap_or_else(|e| e.into_inner()).next();
                        let Some((i, folder)) = next else { break };
                        if folder.hidden() || exclusion(&folder.raw).is_some() {
                            continue;
                        }
                        if let Ok(entries) = self.teaching_submissions(course, folder.id) {
                            loaded
                                .lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .insert(i, entries);
                        }
                    }
                });
            }
        });
        let mut loaded = loaded.into_inner().unwrap_or_else(|e| e.into_inner());
        let input = folders
            .iter()
            .cloned()
            .enumerate()
            .map(|(i, folder)| (folder, loaded.remove(&i)))
            .collect();
        Ok(ManageData::AtRisk {
            report: build(&classlist, input, api::now_unix_secs()),
            folders,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: i64 = 1_800_000_000;

    fn folder(id: u64, due: i64, extra: Value) -> ManagedItem {
        let mut raw = json!({"Id": id, "Name": format!("Work {id}"), "DueDate": api::utc_iso(due),
            "Assessment": {"ScoreDenominator": 50.0}, "GroupTypeId": null, "SubmissionType": 0});
        for (k, v) in extra.as_object().unwrap() {
            raw[k] = v.clone();
        }
        ManagedItem {
            kind: Kind::Assignment,
            id,
            title: format!("Work {id}"),
            raw,
        }
    }

    fn entry(id: u64, submitted: bool, score: Option<f64>) -> MarkingEntry {
        MarkingEntry {
            edited_rubrics: None,
            id,
            entity_type: "user".into(),
            name: String::new(),
            feedback: json!({"Score": score, "IsGraded": score.is_some()}),
            submissions: if submitted {
                vec![api::SubmissionRecord {
                    id: 1,
                    submission_date: None,
                    comment_text: String::new(),
                    files: vec![],
                }]
            } else {
                vec![]
            },
        }
    }

    fn classlist() -> Vec<Value> {
        vec![
            json!({"Identifier": "1", "DisplayName": "Ash", "ClasslistRoleDisplayName": "Learner"}),
            json!({"Identifier": "2", "DisplayName": "Blake", "ClasslistRoleDisplayName": "Learner"}),
            json!({"Identifier": "3", "DisplayName": "Casey", "ClasslistRoleDisplayName": "Learner"}),
            json!({"Identifier": "9", "DisplayName": "Tutor", "ClasslistRoleDisplayName": "Lecturer"}),
            json!({"Identifier": "8", "DisplayName": "Guest", "ClasslistRoleDisplayName": "Observer"}),
        ]
    }

    #[test]
    fn missing_work_and_low_marks_are_flagged_worst_first() {
        let report = build(
            &classlist(),
            vec![
                // Casey has no entry at all, which also means nothing was handed in.
                (
                    folder(10, NOW - 60, json!({})),
                    Some(vec![entry(1, true, Some(40.0)), entry(2, false, None)]),
                ),
                (
                    folder(11, NOW - 60, json!({})),
                    Some(vec![
                        entry(1, true, Some(15.0)),
                        entry(2, true, None),
                        // Marked without an upload, for example after a presentation.
                        entry(3, false, Some(45.0)),
                    ]),
                ),
                (folder(12, NOW + 60, json!({})), Some(vec![])),
            ],
            NOW,
        );
        assert_eq!(report.students.len(), 3);
        let names = |pass| -> Vec<&str> {
            report
                .flagged(pass)
                .into_iter()
                .map(|i| report.students[i].name.as_str())
                .collect()
        };
        assert_eq!(names(40), ["Blake", "Casey", "Ash"]);
        assert_eq!(report.students[0].low(40).collect::<Vec<_>>(), [(1, 30.0)]);
        assert!(report.students[0].missing.is_empty());
        assert_eq!(report.students[1].missing, [0]);
        assert_eq!(report.students[2].missing, [0]);
    }

    #[test]
    fn work_that_cannot_be_judged_is_reported_instead_of_counted() {
        let report = build(
            &classlist(),
            vec![
                (folder(10, NOW - 60, json!({"IsAnonymous": true})), None),
                (folder(11, NOW - 60, json!({"GroupTypeId": 4})), None),
                (folder(12, NOW - 60, json!({"IsHidden": true})), None),
                (folder(13, NOW - 60, json!({})), None),
                (
                    folder(14, NOW - 60, json!({"SubmissionType": 2})),
                    Some(vec![]),
                ),
            ],
            NOW,
        );
        assert!(report.flagged(40).is_empty());
        assert_eq!(
            report.excluded,
            [
                ("Work 10".to_owned(), "anonymous marking"),
                ("Work 11".to_owned(), "group work")
            ]
        );
        assert_eq!(report.failed, ["Work 13"]);
    }
}

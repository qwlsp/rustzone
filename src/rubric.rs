use crate::lecturer_manage::plain;
use anyhow::{Context, Result, ensure};
use rune::TextEdit;
use serde_json::{Value, json};

pub struct Criterion {
    rubric: usize,
    index: usize,
    pub label: String,
    original_score: String,
    original_comment: String,
    pub score: TextEdit,
    pub comment: TextEdit,
}
impl Criterion {
    pub fn dirty(&self) -> bool {
        self.score.text != self.original_score || self.comment.text != self.original_comment
    }
    pub fn load(feedback: &Value) -> Vec<Self> {
        let mut rows = vec![];
        for (rubric, r) in feedback["RubricAssessments"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            for (index, c) in r["CriteriaOutcome"]
                .as_array()
                .into_iter()
                .flatten()
                .enumerate()
            {
                let label = format!("Rubric {}, criterion {}", r["RubricId"], c["CriterionId"]);
                let original_score = c["Score"]
                    .as_f64()
                    .map(|v| v.to_string())
                    .unwrap_or_default();
                let original_comment = plain(&c["Feedback"]);
                rows.push(Self {
                    rubric,
                    index,
                    label,
                    score: TextEdit::new(&original_score),
                    comment: TextEdit::new(&original_comment),
                    original_comment,
                    original_score,
                });
            }
        }
        rows
    }
    pub fn apply(&self, feedback: &mut Value) -> Result<()> {
        if !self.dirty() {
            return Ok(());
        }
        let rubric = &mut feedback["RubricAssessments"][self.rubric];
        let c = &mut rubric["CriteriaOutcome"][self.index];
        if self.score.text != self.original_score {
            let value = self
                .score
                .text
                .trim()
                .parse::<f64>()
                .context("Enter a numeric criterion score.")?;
            ensure!(
                value.is_finite() && value >= 0.,
                "Criterion scores must be finite and non-negative."
            );
            c["Score"] = json!(value);
            c["ScoreIsOverridden"] = json!(true);
        }
        if self.comment.text != self.original_comment {
            c["Feedback"] = json!({"Text":self.comment.text,"Html":null});
            c["FeedbackIsOverridden"] = json!(true);
        }
        Ok(())
    }
}
#[test]
fn criterion_edits_preserve_unrelated_fields() {
    let mut f = json!({"RubricAssessments":[{"RubricId":4,"CriteriaOutcome":[{"CriterionId":5,"Score":2,"LevelId":3,"Feedback":{"Text":"Try again"}}]}]});
    let mut fields = Criterion::load(&f);
    fields[0].score = TextEdit::new("3.5");
    fields[0].apply(&mut f).unwrap();
    let c = &f["RubricAssessments"][0]["CriteriaOutcome"][0];
    assert_eq!(c["Score"], 3.5);
    assert_eq!(c["LevelId"], 3);
    assert_eq!(c["Feedback"]["Text"], "Try again");
}

use serde::{Deserialize, Serialize};
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Report {
    pub name: String,
    pub overall: String,
    pub feedback: String,
    pub rows: Vec<Row>,
    pub incomplete: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Row {
    pub group: String,
    pub name: String,
    pub score: String,
    pub feedback: String,
    pub levels: Vec<Level>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Level {
    pub label: String,
    pub description: String,
    pub points: Option<f64>,
    pub selected: bool,
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn id(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
fn name(v: &Value) -> String {
    v["Name"].as_str().unwrap_or_default().trim().to_owned()
}
fn score(v: &Value, show: bool, max: Option<f64>) -> String {
    match (v["Score"].as_f64(), show, max) {
        (Some(n), true, Some(m)) => format!("{n} / {m}"),
        (Some(n), true, None) => format!("{n} pts"),
        _ => String::new(),
    }
}
impl Report {
    pub fn build(def: &Value, assessment: &Value) -> Self {
        let show = def["IsScoreVisibleToAssessedUsers"] != false;
        let result = &assessment["OverallOutcome"];
        let overall_level = list(&def["OverallLevels"])
            .iter()
            .find(|l| id(&l["Id"]).is_some() && id(&l["Id"]) == id(&result["LevelId"]));
        let overall = [
            overall_level.map(name).unwrap_or_default(),
            score(result, show, None),
        ]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
        let mut report = Self {
            name: name(def),
            overall,
            feedback: plain(&result["Feedback"]),
            rows: vec![],
            incomplete: def.is_null(),
        };
        if report.name.is_empty() {
            report.name = "Rubric".into()
        }
        let results = list(&assessment["CriteriaOutcome"]);
        let mut matched = vec![false; results.len()];
        for group in list(&def["CriteriaGroups"]) {
            for criterion in list(&group["Criteria"]) {
                let outcome = results
                    .iter()
                    .enumerate()
                    .find(|(_, v)| {
                        id(&criterion["Id"]).is_some()
                            && id(&v["CriterionId"]) == id(&criterion["Id"])
                    })
                    .map(|(i, v)| {
                        matched[i] = true;
                        v
                    })
                    .unwrap_or(&Value::Null);
                let selected = id(&outcome["LevelId"]);
                let mut levels = vec![];
                for (i, l) in list(&group["Levels"]).iter().enumerate() {
                    let cell = &criterion["Cells"][i];
                    levels.push(Level {
                        label: name(l),
                        description: plain(&cell["Description"]),
                        points: if show {
                            cell["Points"].as_f64().or_else(|| l["Points"].as_f64())
                        } else {
                            None
                        },
                        selected: selected.is_some() && selected == id(&l["Id"]),
                    });
                }
                if def["ReverseLevelDisplayOrder"] == true {
                    levels.reverse()
                }
                let max = levels.iter().filter_map(|l| l.points).reduce(f64::max);
                report.rows.push(Row {
                    group: name(group),
                    name: name(criterion),
                    score: score(outcome, show, max),
                    feedback: plain(&outcome["Feedback"]),
                    levels,
                });
            }
        }
        for (i, c) in results.iter().enumerate().filter(|(i, _)| !matched[*i]) {
            report.incomplete = true;
            report.rows.push(Row {
                group: String::new(),
                name: format!("Criterion {}", i + 1),
                score: score(c, show, None),
                feedback: plain(&c["Feedback"]),
                levels: vec![],
            });
        }
        if report.rows.is_empty() && !list(&def["OverallLevels"]).is_empty() {
            let levels = list(&def["OverallLevels"])
                .iter()
                .map(|l| Level {
                    label: name(l),
                    description: plain(&l["Description"]),
                    points: None,
                    selected: overall_level == Some(l),
                })
                .collect();
            report.rows.push(Row {
                group: String::new(),
                name: "Overall".into(),
                score: String::new(),
                feedback: String::new(),
                levels,
            });
        }
        report
    }
}
impl crate::api::Client {
    pub(crate) fn rubric_reports(&self, course: u64, folder: u64, feedback: &Value) -> Vec<Report> {
        let assessments = list(&feedback["RubricAssessments"]);
        if assessments.is_empty() {
            return vec![];
        }
        let root = format!("/d2l/api/le/{}/{course}/rubrics/", self.le);
        let defs = self
            .json::<Vec<Value>>(&format!("{root}?objectType=Dropbox&objectId={folder}"))
            .unwrap_or_default();
        self.rubric_reports_with_defs(course, &defs, feedback)
    }

    pub(crate) fn rubric_reports_with_defs(
        &self,
        course: u64,
        defs: &[Value],
        feedback: &Value,
    ) -> Vec<Report> {
        let assessments = list(&feedback["RubricAssessments"]);
        if assessments.is_empty() {
            return vec![];
        }
        let root = format!("/d2l/api/le/{}/{course}/rubrics/", self.le);
        // Fetch any rubric definitions missing from the bulk response in parallel.
        let missing: Vec<u64> = assessments
            .iter()
            .filter_map(|a| id(&a["RubricId"]))
            .filter(|rid| !defs.iter().any(|v| id(&v["RubricId"]) == Some(*rid)))
            .collect();
        let extra: std::collections::HashMap<u64, Value> = if missing.is_empty() {
            std::collections::HashMap::new()
        } else {
            std::thread::scope(|scope| {
                let handles: Vec<_> = missing
                    .into_iter()
                    .map(|rid| {
                        let url = format!("{root}{rid}");
                        scope.spawn(move || {
                            self.json::<Value>(&url)
                                .ok()
                                .filter(|v| id(&v["RubricId"]) == Some(rid))
                                .map(|v| (rid, v))
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .filter_map(|h| h.join().ok().flatten())
                    .collect()
            })
        };
        assessments
            .iter()
            .filter_map(|a| {
                let rid = id(&a["RubricId"])?;
                let def = defs
                    .iter()
                    .find(|v| id(&v["RubricId"]) == Some(rid))
                    .or_else(|| extra.get(&rid))?;
                (def["Visibility"] != 2).then(|| Report::build(def, a))
            })
            .collect()
    }
}

use crate::{
    RustZone,
    theme::palette,
    ui::*,
    views::submission::{banded_panel, section_title},
};
use rune::{Color, El, col, row, text};

fn label(value: &str, size: f32, weight: f32, color: Color) -> El {
    text(value.to_owned())
        .font(font_ui(size, weight).lh(size * 1.43))
        .color(color)
        .wrap()
}
fn column() -> El {
    col().w(0.).min_w(0.).grow(1.).px(16.).py(14.).gap(6.)
}
/// The narrowest a rubric's levels can sit side by side.
pub(crate) fn table_width(report: &Report) -> f32 {
    let levels = report.rows.iter().map(|r| r.levels.len()).max();
    (levels.unwrap_or(0) + 1) as f32 * 132.
}
/// One level. The one awarded is lit and its text full strength; the rest stay quiet.
fn level_view(level: &Level, wide: bool) -> El {
    let p = palette();
    let quiet = tint(p.foreground, 0xa0);
    let (title, body) = if level.selected {
        (rgb(p.accent), rgb(p.foreground))
    } else {
        (quiet, quiet)
    };
    let mut cell = if wide {
        column().border_sides([0., 0., 0., 1.], divider_subtle())
    } else {
        col()
            .w_full()
            .padding(12.)
            .gap(6.)
            .radius(r_sm())
            .continuous_corners()
            .fill(tint(p.foreground, 0x09))
    };
    if level.selected {
        cell = cell.fill(tint(p.accent, 0x1a));
    }
    let mut head = row().w_full().items_center().gap(6.);
    if !wide {
        head = head.child(label(&level.label, 13., 600., title).min_w(0.).grow(1.));
    }
    if let Some(points) = level.points {
        head = head.child(label(&format!("{points} pts"), 13., 600., title).shrink_by(0.))
    }
    if !wide || level.selected || level.points.is_some() {
        cell = cell.child(head)
    }
    if !level.description.is_empty() {
        cell = cell.child(label(&level.description, 12.5, 400., body).selectable(true))
    }
    cell
}
/// A criterion's mark over a bar of how much of it was earned.
fn score_view(key: &str, score: &str) -> El {
    let p = palette();
    let ratio = score.split_once('/').and_then(|(earned, total)| {
        let (earned, total): (f32, f32) = (earned.trim().parse().ok()?, total.trim().parse().ok()?);
        (total > 0.).then(|| (earned / total).clamp(0., 1.))
    });
    let color = match ratio {
        Some(r) if r >= 0.7 => p.green,
        Some(r) if r >= 0.4 => p.yellow,
        Some(_) => p.red,
        None => p.foreground,
    };
    let view = col()
        .w_full()
        .max_w(180.)
        .gap(6.)
        .child(row().child(crate::views::courses::grade_mark(key, score, color)));
    view.children(ratio.map(|ratio| crate::ui::meter(ratio, color)))
}
pub(crate) fn report_view(
    report: &Report,
    width: f32,
    index: usize,
    expanded: Option<&std::collections::HashSet<(usize, usize)>>,
) -> El {
    let p = palette();
    let side = if width <= 600. { 14. } else { 20. };
    let mut header = row()
        .w_full()
        .items_center()
        .flex_wrap()
        .gap(9.)
        .child(icon("grade", 16., rgb(p.accent)))
        .child(section_title(&report.name).min_w(0.).grow(1.).wrap());
    if !report.overall.is_empty() {
        header =
            header.child(label(&report.overall, 13., 600., rgb(p.foreground)).max_w(width * 0.4));
    }
    let mut body = col().w_full();
    if !report.feedback.is_empty() {
        body = body.child(
            label(&report.feedback, 14., 450., rgb(p.foreground))
                .w_full()
                .px(side)
                .py(14.)
                .selectable(true),
        )
    }
    if report.incomplete {
        body = body.child(
            caption("Brightspace did not return all criterion descriptions.")
                .px(side)
                .py(12.)
                .wrap(),
        )
    }
    // A lone group only repeats that these are the criteria.
    let grouped = report.rows.iter().any(|r| r.group != report.rows[0].group);
    let last = report.rows.len().saturating_sub(1);
    for (i, r) in report.rows.iter().enumerate() {
        let wide = !r.levels.is_empty() && width >= (r.levels.len() + 1) as f32 * 132.;
        let first = i == 0
            || report.rows[i - 1].group != r.group
            || !report.rows[i - 1]
                .levels
                .iter()
                .map(|l| &l.label)
                .eq(r.levels.iter().map(|l| &l.label));
        if first && grouped && !r.group.is_empty() {
            body = body.child(
                label(&r.group, 12.5, 600., tint(p.foreground, 0xb0))
                    .w_full()
                    .px(side)
                    .pt(16.)
                    .pb(8.),
            )
        }
        if wide && first {
            let quiet = tint(p.foreground, 0xb0);
            let heading = |name: &str| column().py(10.).child(label(name, 12., 600., quiet));
            body = body.child(
                row()
                    .w_full()
                    .items_stretch()
                    .border_sides([0., 0., 1., 0.], divider_subtle())
                    .child(heading("Criteria").pl(side))
                    .children(r.levels.iter().map(|l| {
                        heading(&l.label).border_sides([0., 0., 0., 1.], divider_subtle())
                    })),
            );
        }
        let key = format!("rubric/{index}/{i}");
        // The card's bottom corners are its last row's to round.
        let ends = i == last && r.feedback.is_empty();
        let round = |el: El, ends: bool| {
            if ends {
                el.corners([0., 0., r_lg(), r_lg()]).continuous_corners()
            } else {
                el
            }
        };
        let name = label(&r.name, 14., 600., rgb(p.foreground));
        let mut line = if wide {
            let mut criterion = column().pl(side).gap(8.).child(name);
            if !r.score.is_empty() {
                criterion = criterion.child(score_view(&key, &r.score))
            }
            let end = r.levels.len() - 1;
            row().w_full().items_stretch().child(criterion).children(
                r.levels.iter().enumerate().map(|(ix, l)| {
                    let cell = level_view(l, true);
                    if ends && ix == end {
                        cell.corners([0., 0., r_lg(), 0.]).continuous_corners()
                    } else {
                        cell
                    }
                }),
            )
        } else {
            let mut criterion = col().w_full().px(side).py(14.).gap(10.).child(name);
            if !r.score.is_empty() {
                criterion = criterion.child(score_view(&key, &r.score))
            }
            let toggle =
                expanded.is_some() && r.levels.len() > 1 && r.levels.iter().any(|l| l.selected);
            let open = expanded.is_some_and(|set| set.contains(&(index, i)));
            for l in r.levels.iter().filter(|l| l.selected) {
                criterion = criterion.child(level_view(l, false))
            }
            if !toggle || open {
                for l in r.levels.iter().filter(|l| !l.selected) {
                    criterion = criterion.child(level_view(l, false))
                }
            }
            if toggle {
                criterion = criterion.child(
                    row().child(
                        button(
                            format!("rubric/{index}/{i}/levels"),
                            if open {
                                "Hide other levels"
                            } else {
                                "Compare levels"
                            },
                        )
                        .on_press(move |s: &mut RustZone| {
                            if let Some(a) = &mut s.assignment
                                && !a.expanded_rubrics.remove(&(index, i))
                            {
                                a.expanded_rubrics.insert((index, i));
                            }
                        }),
                    ),
                );
            }
            criterion
        };
        if crate::ui::striped(i) {
            line = line.fill(tint(p.foreground, 0x07));
        }
        line = round(line, ends).key(key);
        if !first || !wide {
            let top = if i == 0 { 0. } else { 1. };
            line = line.border_sides([top, 0., 0., 0.], divider_subtle());
        }
        body = body.child(line);
        if !r.feedback.is_empty() {
            body = body.child(round(
                row()
                    .w_full()
                    .px(side)
                    .py(12.)
                    .gap(10.)
                    .fill(tint(p.green, 0x10))
                    .border_sides([1., 0., 0., 0.], divider_subtle())
                    .child(icon("discussion", 15., rgb(p.green)).shrink_by(0.))
                    .child(
                        label(&r.feedback, 13., 450., rgb(p.foreground))
                            .min_w(0.)
                            .grow(1.)
                            .selectable(true),
                    ),
                i == last,
            ));
        }
    }
    banded_panel(side, header, body).key(format!("rubric/{index}"))
}

pub(crate) fn demo_report() -> Report {
    let def = json!({"Name":"Module Selector GUI rubric", "CriteriaGroups":[{
        "Levels":[{"Id":1,"Name":"Not achieved"},{"Id":2,"Name":"Significant room for improvement"},{"Id":3,"Name":"Some room for improvement"},{"Id":4,"Name":"Minor room for improvement"},{"Id":5,"Name":"Excellent"}],
        "Criteria":[{"Id":21,"Name":"User Interface (UI)","Cells":[
            {"Points":0,"Description":{"Text":"The application does not load."}},
            {"Points":8,"Description":{"Text":"Only one of the three forms is implemented."}},
            {"Points":12,"Description":{"Text":"Two forms are complete, with minor omissions."}},
            {"Points":16,"Description":{"Text":"All three forms capture the required information. Minor layout improvements would make the interface clearer."}},
            {"Points":20,"Description":{"Text":"All forms are complete and make effective use of available space."}}]},
            {"Id":22,"Name":"Input validation","Cells":[{"Points":0},{"Points":4},{"Points":6},{"Points":8},{"Points":10,"Description":{"Text":"All invalid inputs are handled safely."}}]}]
    }]});
    Report::build(
        &def,
        &json!({"CriteriaOutcome":[{"CriterionId":22,"Score":10,"LevelId":5},{"CriterionId":21,"LevelId":4,"Score":16,"Feedback":{"Text":"Keep the button spacing consistent across all three forms."}}]}),
    )
}

#[test]
fn joins_by_id_and_preserves_custom_points() {
    let report = demo_report();
    assert_eq!(report.rows[0].score, "16 / 20");
    assert!(report.rows[0].levels[3].selected);
    assert!(report.rows[0].feedback.contains("spacing"));
    assert_eq!(report.rows[1].score, "10 / 10");
    assert!(report.rows[1].levels[4].selected);
}

#[test]
fn missing_definition_preserves_awarded_scores_and_comments() {
    let result = json!({"CriteriaOutcome":[{"CriterionId":52034,"LevelId":139685,"Score":16,"Feedback":{"Html":"<p>Good work</p>"}}]});
    let report = Report::build(&Value::Null, &result);
    assert!(report.incomplete);
    assert_eq!(report.rows[0].name, "Criterion 1");
    assert_eq!(report.rows[0].feedback, "Good work");
    assert_eq!(report.rows[0].score, "16 pts");
    assert!(report.rows[0].levels.is_empty());
}

#[test]
fn override_is_distinct_from_selected_level_and_visibility_is_respected() {
    let mut def = json!({"CriteriaGroups":[{"Levels":[{"Id":5,"Name":"Good","Points":8},{"Id":6,"Name":"Excellent","Points":10}],"Criteria":[{"Id":2,"Name":"Testing","Cells":[{"Description":{"Text":"Basic coverage"}},{}]}]}]});
    let result = json!({"CriteriaOutcome":[{"CriterionId":"2","LevelId":5,"Score":9}]});
    let report = Report::build(&def, &result);
    assert_eq!(report.rows[0].score, "9 / 10");
    assert!(report.rows[0].levels[0].selected);
    assert_eq!(report.rows[0].levels[0].points, Some(8.));
    def["IsScoreVisibleToAssessedUsers"] = json!(false);
    let report = Report::build(&def, &result);
    assert!(report.rows[0].score.is_empty());
    assert!(report.rows[0].levels.iter().all(|l| l.points.is_none()));
}

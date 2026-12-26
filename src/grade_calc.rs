//! Local "What-If" Grade Calculator and Target Score Planner.
use crate::api::GradeValue;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A course's gradebook: every item and its weight, also those without a mark yet.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct GradeScheme {
    pub items: Vec<GradeItem>,
    pub categories: Vec<GradeCategory>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GradeItem {
    pub id: u64,
    pub name: String,
    pub grade_type: String,
    /// 0 or missing for an item outside every category.
    pub category_id: Option<u64>,
    pub weight: Option<f64>,
    pub max_points: Option<f64>,
    pub is_bonus: bool,
    pub is_hidden: bool,
    pub exclude_from_final_grade_calculation: bool,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct GradeCategory {
    pub id: u64,
    pub name: String,
    pub weight: Option<f64>,
    pub exclude_from_final_grade: bool,
}

/// LearningZone lists a module's overall mark among its work, under the name SAP.
pub fn is_overall_name(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("sap")
}

impl GradeScheme {
    /// Whether every graded item is listed. If not, the gradebook has changed since.
    pub fn covers(&self, grades: &[GradeValue]) -> bool {
        grades.iter().filter(|g| !g.is_total()).all(|g| {
            self.items
                .iter()
                .any(|i| i.id.to_string() == g.grade_object_identifier)
        })
    }

    /// The items that make up the course mark, with their share of it.
    fn weighted_items(&self, grades: &HashMap<u64, &GradeValue>) -> Vec<(&GradeItem, f64)> {
        let weighted = self.items.iter().any(|i| i.weight.is_some_and(|w| w > 0.0));
        let basis = |i: &GradeItem| {
            let value = if weighted { i.weight } else { i.max_points };
            value.unwrap_or(0.0).max(0.0)
        };
        let counts = |i: &&GradeItem| {
            !i.exclude_from_final_grade_calculation
                && !i.grade_type.eq_ignore_ascii_case("text")
                && (!i.is_hidden || grades.contains_key(&i.id))
        };
        let in_category = |id: u64| {
            let items = self.items.iter().filter(counts);
            items.filter(move |i| i.category_id == Some(id))
        };
        let outside = || {
            self.items
                .iter()
                .filter(counts)
                .filter(|i| !self.categories.iter().any(|c| Some(c.id) == i.category_id))
        };
        // A category's weight is its share of the course. Its items split that share, and
        // lecturers enter their weights as parts of either the category or the course.
        let split = |id: u64, share: f64| {
            let total: f64 = in_category(id).filter(|i| !i.is_bonus).map(basis).sum();
            let count = in_category(id).filter(|i| !i.is_bonus).count().max(1) as f64;
            in_category(id)
                .map(|i| {
                    let part = if total > 0.0 {
                        basis(i) / total
                    } else {
                        1.0 / count
                    };
                    (i, share * part)
                })
                .collect::<Vec<_>>()
        };
        let overall = self
            .categories
            .iter()
            .find(|c| is_overall_name(&c.name) && in_category(c.id).next().is_some());
        if let Some(overall) = overall {
            // The overall category alone is the module's mark. Work outside it is practice or
            // a resit, unless the weights add up to a whole course. Bonus work adds to the mark
            // and not to what it is out of, and an excluded category to neither.
            let categories = self.categories.iter();
            let total = categories
                .filter(|c| c.id == overall.id || !c.exclude_from_final_grade)
                .filter_map(|c| c.weight)
                .sum::<f64>()
                + outside().filter(|i| !i.is_bonus).map(basis).sum::<f64>();
            if !weighted || (total - 100.0).abs() > 0.5 {
                let mut out = split(overall.id, 100.0);
                out.retain(|(_, weight)| *weight > 0.0);
                return out;
            }
        }
        let mut out: Vec<_> = outside().map(|i| (i, basis(i))).collect();
        for category in &self.categories {
            if category.exclude_from_final_grade && !is_overall_name(&category.name) {
                continue;
            }
            if weighted {
                out.extend(split(category.id, category.weight.unwrap_or(0.0)));
            } else {
                // Points count for the same wherever an item is filed.
                out.extend(in_category(category.id).map(|i| (i, basis(i))));
            }
        }
        out.retain(|(_, weight)| *weight > 0.0);
        out
    }
}

#[derive(Clone, Debug)]
pub struct WhatIfItem {
    pub id: String,
    pub name: String,
    pub actual_pct: Option<f64>,
    pub weight: f64,
    /// Adds to the mark without adding to what it is out of.
    pub bonus: bool,
    pub override_pct: Option<f64>,
}

impl WhatIfItem {
    pub fn effective_pct(&self) -> Option<f64> {
        self.override_pct.or(self.actual_pct)
    }
}

#[derive(Clone, Debug, Default)]
pub struct WhatIfSummary {
    pub current_pct: Option<f64>,
    pub projected_pct: Option<f64>,
    pub graded_weight: f64,
    pub remaining_weight: f64,
    pub total_weight: f64,
    pub has_overrides: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TargetOutcome {
    AlreadyMet,
    NeededPct(f64),
    Unreachable { max_possible: f64 },
    NoRemainingWeight,
}

fn by_id(grades: &[GradeValue]) -> HashMap<u64, &GradeValue> {
    grades
        .iter()
        .filter_map(|g| Some((g.grade_object_identifier.parse().ok()?, g)))
        .collect()
}

fn percent(g: &GradeValue) -> Option<f64> {
    [
        (g.weighted_numerator, g.weighted_denominator),
        (g.points_numerator, g.points_denominator),
    ]
    .into_iter()
    .find_map(|(n, d)| Some(n? / d.filter(|d| *d > 0.0)? * 100.0))
    .or_else(|| g.displayed_grade.as_deref().and_then(parse_percentage_str))
}

/// Every item that counts, marked or not. Uses the marks alone without a gradebook.
pub fn course_items(
    grades: &[GradeValue],
    scheme: Option<&GradeScheme>,
    overrides: &HashMap<String, f64>,
) -> Vec<WhatIfItem> {
    let by_id = by_id(grades);
    let items: Vec<_> = scheme
        .map(|s| s.weighted_items(&by_id))
        .unwrap_or_default()
        .into_iter()
        .map(|(item, weight)| {
            let id = item.id.to_string();
            WhatIfItem {
                actual_pct: by_id.get(&item.id).and_then(|g| percent(g)),
                override_pct: overrides.get(&id).copied(),
                name: item.name.trim().to_owned(),
                bonus: item.is_bonus,
                weight,
                id,
            }
        })
        .collect();
    if items.is_empty() {
        build_items(grades, overrides)
    } else {
        items
    }
}

/// The course mark so far, or `None` if nothing that counts has a mark.
pub fn course_mark(grades: &[GradeValue], scheme: Option<&GradeScheme>) -> Option<f64> {
    // Every grade card asks for this on every frame, so it does without the items' names.
    let by_id = by_id(grades);
    let items = scheme?.weighted_items(&by_id);
    if items.is_empty() {
        return summarize(&build_items(grades, &HashMap::new())).current_pct;
    }
    let (mut earned, mut out_of) = (0.0, 0.0);
    for (item, weight) in items {
        if let Some(mark) = by_id.get(&item.id).and_then(|g| percent(g)) {
            earned += mark * weight;
            out_of += if item.is_bonus { 0.0 } else { weight };
        }
    }
    (out_of > 0.0).then_some(earned / out_of)
}

pub fn build_items(grades: &[GradeValue], overrides: &HashMap<String, f64>) -> Vec<WhatIfItem> {
    // A category's own row repeats the marks inside it.
    let work = || grades.iter().filter(|g| !g.is_total());
    let any_weighted = work().any(|g| g.weighted_denominator.is_some_and(|d| d > 0.0));

    work()
        .map(|g| {
            let actual_pct = percent(g);

            let weight = if any_weighted {
                g.weighted_denominator.filter(|d| *d > 0.0).unwrap_or(10.0)
            } else {
                g.points_denominator.filter(|d| *d > 0.0).unwrap_or(100.0)
            };

            let override_pct = overrides.get(&g.grade_object_identifier).copied();
            WhatIfItem {
                id: g.grade_object_identifier.clone(),
                name: g.grade_object_name.clone(),
                actual_pct,
                weight,
                bonus: false,
                override_pct,
            }
        })
        .collect()
}

fn parse_percentage_str(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if let Some(prefix) = s.strip_suffix('%') {
        return prefix.trim().parse::<f64>().ok();
    }
    if let Some((a, b)) = s.split_once('/') {
        let num = a.trim().parse::<f64>().ok()?;
        let den = b.trim().parse::<f64>().ok()?;
        if den > 0.0 {
            return Some((num / den) * 100.0);
        }
    }
    None
}

pub fn summarize(items: &[WhatIfItem]) -> WhatIfSummary {
    let mut actual_num = 0.0;
    let mut actual_den = 0.0;
    let mut proj_num = 0.0;
    let mut proj_den = 0.0;
    let mut total_weight = 0.0;
    let mut has_overrides = false;

    for item in items {
        let counted = if item.bonus { 0.0 } else { item.weight };
        total_weight += counted;
        if let Some(a) = item.actual_pct {
            actual_num += a * item.weight;
            actual_den += counted;
        }
        if item.override_pct.is_some() {
            has_overrides = true;
        }
        if let Some(e) = item.effective_pct() {
            proj_num += e * item.weight;
            proj_den += counted;
        }
    }

    let current_pct = (actual_den > 0.0).then_some(actual_num / actual_den);
    let projected_pct = (proj_den > 0.0).then_some(proj_num / proj_den);
    let remaining_weight = (total_weight - proj_den).max(0.0);

    WhatIfSummary {
        current_pct,
        projected_pct,
        graded_weight: proj_den,
        remaining_weight,
        total_weight,
        has_overrides,
    }
}

/// Computes the average percentage needed across all remaining ungraded/un-overridden weight
/// to achieve `target_pct` overall.
pub fn needed_for_target(items: &[WhatIfItem], target_pct: f64) -> TargetOutcome {
    let summary = summarize(items);
    if summary.total_weight <= 0.0 {
        return TargetOutcome::NoRemainingWeight;
    }
    let earned_points = items
        .iter()
        .filter_map(|i| i.effective_pct().map(|p| p * i.weight))
        .sum::<f64>();

    if summary.remaining_weight <= 0.0001 {
        let final_pct = earned_points / summary.total_weight;
        if final_pct + 0.001 >= target_pct {
            return TargetOutcome::AlreadyMet;
        }
        return TargetOutcome::NoRemainingWeight;
    }

    let required_total = target_pct * summary.total_weight;
    let needed = (required_total - earned_points) / summary.remaining_weight;
    if needed <= 0.0 {
        TargetOutcome::AlreadyMet
    } else if needed > 100.0 {
        let max_possible =
            (earned_points + 100.0 * summary.remaining_weight) / summary.total_weight;
        TargetOutcome::Unreachable { max_possible }
    } else {
        TargetOutcome::NeededPct(needed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: &str, name: &str, wn: Option<f64>, wd: Option<f64>) -> GradeValue {
        GradeValue {
            last_modified: None,
            released_date: None,
            grade_object_identifier: id.into(),
            grade_object_name: name.into(),
            displayed_grade: None,
            points_numerator: None,
            points_denominator: None,
            weighted_numerator: wn,
            weighted_denominator: wd,
            comments: None,
            grade_object_type: 0,
        }
    }

    fn scheme(json: serde_json::Value) -> GradeScheme {
        GradeScheme {
            items: serde_json::from_value(json["items"].clone()).unwrap(),
            categories: serde_json::from_value(json["categories"].clone()).unwrap(),
        }
    }

    fn mark(id: &str, pct: f64) -> GradeValue {
        let mut grade = mk(id, id, None, None);
        grade.points_numerator = Some(pct);
        grade.points_denominator = Some(100.0);
        grade
    }

    #[test]
    fn a_category_row_is_not_counted_beside_its_own_items() {
        let mut total = mark("9", 0.0);
        total.grade_object_type = 9;
        let items = build_items(&[total, mark("1", 80.0)], &HashMap::new());
        assert_eq!(items.len(), 1);
        assert_eq!(summarize(&items).current_pct, Some(80.0));
    }

    #[test]
    fn the_overall_category_ignores_practice_work_and_includes_unmarked_items() {
        // Weights outside the category take the total past 100, so they are practice.
        let scheme = scheme(serde_json::json!({
            "items": [
                {"Id":1,"Name":"Phase Test 1","CategoryId":7,"Weight":30.0,"GradeType":"Numeric"},
                {"Id":2,"Name":"Phase Test 2","CategoryId":7,"Weight":30.0,"GradeType":"Numeric"},
                {"Id":3,"Name":"Project","CategoryId":7,"Weight":40.0,"GradeType":"Numeric"},
                {"Id":4,"Name":"Exercise","CategoryId":0,"Weight":10.0,"GradeType":"Numeric"}
            ],
            "categories": [{"Id":7,"Name":"SAP","Weight":10.0,"ExcludeFromFinalGrade":true}]
        }));
        let grades = [mark("1", 100.0), mark("4", 20.0)];
        let items = course_items(&grades, Some(&scheme), &HashMap::new());
        assert_eq!(items.len(), 3);
        let summary = summarize(&items);
        assert_eq!(summary.current_pct, Some(100.0));
        assert!((summary.remaining_weight - 70.0).abs() < 1e-9);
        // 30 are in. 40 more are needed from the 70 that are left.
        let TargetOutcome::NeededPct(needed) = needed_for_target(&items, 70.0) else {
            panic!("the target is still open");
        };
        assert!((needed - 4000.0 / 70.0).abs() < 1e-9);
        assert_eq!(course_mark(&[mark("4", 20.0)], Some(&scheme)), None);
        assert!(scheme.covers(&grades) && !scheme.covers(&[mark("5", 1.0)]));
    }

    #[test]
    fn a_gradebook_that_adds_up_to_100_counts_everything() {
        // Here the items carry shares of the course, 30 + 20, not of the category.
        let scheme = scheme(serde_json::json!({
            "items": [
                {"Id":1,"Name":"Portfolio","CategoryId":7,"Weight":30.0},
                {"Id":2,"Name":"Case study","CategoryId":7,"Weight":20.0},
                {"Id":3,"Name":"Tests","CategoryId":0,"Weight":50.0}
            ],
            "categories": [{"Id":7,"Name":"SAP","Weight":50.0,"ExcludeFromFinalGrade":true}]
        }));
        let grades = [mark("1", 80.0), mark("2", 90.0), mark("3", 100.0)];
        let result = course_mark(&grades, Some(&scheme)).unwrap();
        assert!((result - 92.0).abs() < 1e-9, "{result}");
    }

    #[test]
    fn points_exclusions_and_bonus_marks_follow_the_gradebook() {
        let scheme = scheme(serde_json::json!({
            "items": [
                {"Id":1,"Name":"Essay","MaxPoints":60.0},
                {"Id":2,"Name":"Exam","MaxPoints":40.0},
                {"Id":3,"Name":"Extra","MaxPoints":10.0,"IsBonus":true},
                {"Id":4,"Name":"Left out","MaxPoints":50.0,"ExcludeFromFinalGradeCalculation":true},
                {"Id":5,"Name":"Remark","GradeType":"Text"}
            ],
            "categories": []
        }));
        let grades = [
            mark("1", 50.0),
            mark("2", 100.0),
            mark("3", 100.0),
            mark("4", 0.0),
        ];
        assert_eq!(course_mark(&grades, Some(&scheme)), Some(80.0));
        // An empty gradebook leaves the marks as they were.
        let none = GradeScheme::default();
        assert_eq!(course_items(&grades, Some(&none), &HashMap::new()).len(), 4);
    }

    #[test]
    fn bonus_work_in_a_category_leaves_the_other_points_as_they_are() {
        let scheme = scheme(serde_json::json!({
            "items": [
                {"Id":1,"Name":"Lab","CategoryId":7,"MaxPoints":50.0},
                {"Id":2,"Name":"Extra","CategoryId":7,"MaxPoints":50.0,"IsBonus":true},
                {"Id":3,"Name":"Exam","MaxPoints":50.0},
                {"Id":4,"Name":"Quiz","CategoryId":8,"MaxPoints":10.0,"IsBonus":true}
            ],
            "categories": [{"Id":7,"Name":"Labs"}, {"Id":8,"Name":"Bonus"}]
        }));
        let grades = [mark("1", 100.0), mark("3", 40.0)];
        let items = course_items(&grades, Some(&scheme), &HashMap::new());
        let weight = |id: &str| items.iter().find(|i| i.id == id).unwrap().weight;
        assert_eq!(["1", "2", "3", "4"].map(weight), [50.0, 50.0, 50.0, 10.0]);
        assert_eq!(course_mark(&grades, Some(&scheme)), Some(70.0));
        assert_eq!(summarize(&items).current_pct, Some(70.0));
    }

    #[test]
    fn excluded_and_bonus_work_does_not_hide_a_gradebook_of_100() {
        let scheme = scheme(serde_json::json!({
            "items": [
                {"Id":1,"Name":"Portfolio","CategoryId":7,"Weight":50.0},
                {"Id":2,"Name":"Unused","CategoryId":7,"Weight":0.0},
                {"Id":3,"Name":"Tests","CategoryId":0,"Weight":50.0},
                {"Id":4,"Name":"Extra","CategoryId":0,"Weight":5.0,"IsBonus":true},
                {"Id":5,"Name":"Practice","CategoryId":8,"Weight":100.0}
            ],
            "categories": [
                {"Id":7,"Name":"SAP","Weight":50.0,"ExcludeFromFinalGrade":true},
                {"Id":8,"Name":"Formative","Weight":30.0,"ExcludeFromFinalGrade":true}
            ]
        }));
        let grades = [mark("1", 80.0), mark("3", 60.0), mark("5", 0.0)];
        assert_eq!(course_mark(&grades, Some(&scheme)), Some(70.0));
        // With other work left over, the overall category is the mark, without empty items.
        let mut partial = scheme.clone();
        partial.items[2].weight = Some(20.0);
        let items = course_items(&grades, Some(&partial), &HashMap::new());
        assert_eq!(items.iter().map(|i| &*i.id).collect::<Vec<_>>(), ["1"]);
    }

    #[test]
    fn calculates_needed_score_for_first() {
        let grades = vec![
            mk("1", "Coursework 1", Some(30.0), Some(50.0)), // 60% on 50% weight
            mk("2", "Final Exam", None, Some(50.0)),         // ungraded 50% weight
        ];
        let items = build_items(&grades, &HashMap::new());
        let summary = summarize(&items);
        assert!((summary.current_pct.unwrap() - 60.0).abs() < 0.01);
        assert_eq!(
            needed_for_target(&items, 70.0),
            TargetOutcome::NeededPct(80.0)
        );

        let mut overrides = HashMap::new();
        overrides.insert("2".into(), 80.0);
        let items2 = build_items(&grades, &overrides);
        let summary2 = summarize(&items2);
        assert!((summary2.projected_pct.unwrap() - 70.0).abs() < 0.01);
        assert_eq!(needed_for_target(&items2, 70.0), TargetOutcome::AlreadyMet);
    }

    #[test]
    fn detects_unreachable_target() {
        let grades = vec![
            mk("1", "CW1", Some(10.0), Some(50.0)), // 20%
            mk("2", "Exam", None, Some(50.0)),
        ];
        let items = build_items(&grades, &HashMap::new());
        match needed_for_target(&items, 70.0) {
            TargetOutcome::Unreachable { max_possible } => {
                assert!((max_possible - 60.0).abs() < 0.01);
            }
            other => panic!("expected unreachable, got {other:?}"),
        }
    }
}

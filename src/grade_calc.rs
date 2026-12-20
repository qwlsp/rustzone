//! Local "What-If" Grade Calculator and Target Score Planner.
use crate::api::GradeValue;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct WhatIfItem {
    pub id: String,
    pub name: String,
    pub actual_pct: Option<f64>,
    pub weight: f64,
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

pub fn build_items(grades: &[GradeValue], overrides: &HashMap<String, f64>) -> Vec<WhatIfItem> {
    let any_weighted = grades
        .iter()
        .any(|g| g.weighted_denominator.is_some_and(|d| d > 0.0));

    grades
        .iter()
        .map(|g| {
            let actual_pct = if let (Some(n), Some(d)) = (g.weighted_numerator, g.weighted_denominator)
                && d > 0.0
            {
                Some((n / d) * 100.0)
            } else if let (Some(n), Some(d)) = (g.points_numerator, g.points_denominator)
                && d > 0.0
            {
                Some((n / d) * 100.0)
            } else {
                g.displayed_grade
                    .as_deref()
                    .and_then(parse_percentage_str)
            };

            let weight = if any_weighted {
                g.weighted_denominator
                    .filter(|d| *d > 0.0)
                    .unwrap_or(10.0)
            } else {
                g.points_denominator.filter(|d| *d > 0.0).unwrap_or(100.0)
            };

            let override_pct = overrides.get(&g.grade_object_identifier).copied();
            WhatIfItem {
                id: g.grade_object_identifier.clone(),
                name: g.grade_object_name.clone(),
                actual_pct,
                weight,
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
        total_weight += item.weight;
        if let Some(a) = item.actual_pct {
            actual_num += a * item.weight;
            actual_den += item.weight;
        }
        if item.override_pct.is_some() {
            has_overrides = true;
        }
        if let Some(e) = item.effective_pct() {
            proj_num += e * item.weight;
            proj_den += item.weight;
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
        let max_possible = (earned_points + 100.0 * summary.remaining_weight) / summary.total_weight;
        TargetOutcome::Unreachable { max_possible }
    } else {
        TargetOutcome::NeededPct(needed)
    }
}

pub const TARGET_PRESETS: &[(&str, f64)] = &[
    ("Pass 40%", 40.0),
    ("2:2 50%", 50.0),
    ("2:1 60%", 60.0),
    ("First 70%", 70.0),
    ("80%", 80.0),
];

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
        }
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
        assert_eq!(needed_for_target(&items, 70.0), TargetOutcome::NeededPct(80.0));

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

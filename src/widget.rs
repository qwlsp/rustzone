//! The Android home screen widget's deadlines.
use crate::api::{self, Course, Deadline, DeadlineKind};
use serde_json::json;

/// Enough for the tallest widget; Android shows as many as fit.
const MAX_ITEMS: usize = 10;

/// What the widget draws. Times stay absolute because it redraws without RustZone running.
/// Without `fresh` data from LearningZone, the widget keeps showing its last update time.
pub fn payload<'a>(
    courses: impl IntoIterator<Item = (&'a Course, &'a [Deadline])>,
    now: i64,
    signed_in: bool,
    fresh: bool,
) -> String {
    let mut items: Vec<_> = courses
        .into_iter()
        .flat_map(|(course, deadlines)| deadlines.iter().map(move |d| (course, d)))
        .filter(|(_, d)| d.submitted != Some(true))
        .filter_map(|(course, d)| {
            let iso = d.due_date.as_deref()?;
            let due = api::parse_iso_unix(iso).filter(|due| *due > now)?;
            Some((due, course, d, iso.len() == 10))
        })
        .collect();
    items.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.2.title.cmp(&b.2.title)));
    let items: Vec<_> = items
        .into_iter()
        .take(MAX_ITEMS)
        .map(|(due, course, d, all_day)| {
            json!({
                "title": d.title.trim(),
                "course": course.title(),
                "due": due,
                "allDay": all_day,
                "event": d.kind == DeadlineKind::Event,
            })
        })
        .collect();
    let mut payload = json!({"signedIn": signed_in, "items": items});
    if fresh {
        payload["updated"] = now.into();
    }
    payload.to_string()
}

/// Redraws the widget, or clears it after signing out.
pub fn publish(payload: Option<&str>) {
    #[cfg(target_os = "android")]
    crate::android_bridge::update_widget(
        payload
            // A check may finish after its user signed out.
            .filter(|_| crate::cache::default_cookie_path().exists())
            .unwrap_or_default(),
    );
    #[cfg(not(target_os = "android"))]
    let _ = payload;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upcoming_work_is_listed_soonest_first() {
        const NOW: i64 = 1_800_000_000;
        let course: Course = serde_json::from_value(
            json!({"Id": 7, "Name": "Databases - CTEC_2026", "Code": "", "ImageUrl": ""}),
        )
        .unwrap();
        let deadline = |id, due, submitted| Deadline {
            start_date: None,
            end_date: None,
            id,
            course_id: 7,
            kind: DeadlineKind::Assignment,
            title: format!("Essay {id}"),
            due_date: Some(api::utc_iso(due)),
            url: String::new(),
            submitted,
            score: None,
        };
        let mut list = vec![
            deadline(1, NOW + 900, None),
            deadline(2, NOW + 60, Some(false)),
            deadline(3, NOW + 30, Some(true)),
            deadline(4, NOW - 30, None),
        ];
        list.extend((5..40).map(|i| deadline(i, NOW + 9000, None)));
        let draw = |fresh| -> serde_json::Value {
            let json = payload([(&course, list.as_slice())], NOW, true, fresh);
            serde_json::from_str(&json).unwrap()
        };
        assert!(draw(false)["updated"].is_null());
        let value = draw(true);
        assert_eq!(value["updated"], NOW);
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.len(), MAX_ITEMS);
        assert_eq!(items[0]["title"], "Essay 2");
        assert_eq!(items[1]["title"], "Essay 1");
        assert_eq!(items[0]["course"], "Databases");
        assert_eq!(value["signedIn"], true);
    }
}

//! What the Android home screen widgets show: deadlines, classes and other calendar events.
use crate::api::{self, Course, Deadline, DeadlineKind};
use crate::{cache, calendars::Imported, views::calendar::course_named};
use serde_json::{Value, json};

/// Each kind has its own limit, so a full timetable can't push deadlines out.
const MAX_WORK: usize = 30;
const MAX_EVENTS: usize = 60;
/// How far ahead events are listed, in seconds.
const AHEAD: i64 = 60 * 86_400;

/// What the widgets draw. Times stay absolute because they redraw without RustZone running.
/// Without `fresh` data from LearningZone, they keep showing their last update time.
pub fn payload<'a>(
    courses: impl IntoIterator<Item = (&'a Course, &'a [Deadline])>,
    calendars: &[Imported],
    now: i64,
    signed_in: bool,
    fresh: bool,
) -> String {
    let courses: Vec<_> = courses.into_iter().collect();
    let picture = |id: u64| cache::cached_course_image(id);
    let mut work: Vec<(i64, Value)> = courses
        .iter()
        .flat_map(|(course, deadlines)| deadlines.iter().map(move |d| (course, d)))
        .filter(|(_, d)| d.submitted != Some(true))
        .filter_map(|(course, d)| {
            let iso = d.due_date.as_deref()?;
            let due = api::parse_iso_unix(iso).filter(|due| *due > now)?;
            let item = json!({
                "work": true,
                "title": d.title.trim(),
                "detail": course.title(),
                "start": due,
                "end": due,
                "allDay": iso.len() == 10,
                "event": d.kind == DeadlineKind::Event,
                "module": true,
                "image": picture(course.id),
                "color": course.id % 5,
            });
            Some((due, item))
        })
        .collect();
    let mut events: Vec<(i64, Value)> = calendars
        .iter()
        .filter(|calendar| !calendar.hidden)
        .flat_map(|calendar| calendar.events.iter().map(move |event| (calendar, event)))
        .filter(|(_, e)| e.end.max(e.start) > now && e.start < now + AHEAD)
        .map(|(calendar, e)| {
            let module = course_named(courses.iter().map(|c| c.0), &e.title);
            let item = json!({
                "work": false,
                "title": e.title.trim(),
                "detail": e.place.lines().next().unwrap_or_default().trim(),
                "start": e.start,
                "end": e.end,
                "allDay": e.all_day,
                "module": module.is_some(),
                "image": module.and_then(picture),
                "color": calendar.color,
            });
            (e.start, item)
        })
        .collect();
    let by_time = |a: &(i64, Value), b: &(i64, Value)| {
        let title = |v: &Value| v["title"].as_str().unwrap_or_default().to_owned();
        a.0.cmp(&b.0).then_with(|| title(&a.1).cmp(&title(&b.1)))
    };
    work.sort_by(by_time);
    work.truncate(MAX_WORK);
    events.sort_by(by_time);
    events.truncate(MAX_EVENTS);
    work.extend(events);
    work.sort_by(by_time);
    let items: Vec<Value> = work.into_iter().map(|(_, item)| item).collect();
    let mut payload = json!({
        "signedIn": signed_in,
        "calendars": !calendars.is_empty(),
        "items": items,
    });
    if fresh {
        payload["updated"] = now.into();
    }
    payload.to_string()
}

/// Redraws the widgets, or clears them after signing out.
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
            let json = payload([(&course, list.as_slice())], &[], NOW, true, fresh);
            serde_json::from_str(&json).unwrap()
        };
        assert!(draw(false)["updated"].is_null());
        let value = draw(true);
        assert_eq!(value["updated"], NOW);
        let items = value["items"].as_array().unwrap();
        assert_eq!(items.len(), MAX_WORK);
        assert_eq!(items[0]["title"], "Essay 2");
        assert_eq!(items[1]["title"], "Essay 1");
        assert_eq!(items[0]["detail"], "Databases");
        assert_eq!(value["signedIn"], true);
    }

    #[test]
    fn classes_are_listed_with_their_module_between_deadlines() {
        const NOW: i64 = 1_800_000_000;
        let course: Course = serde_json::from_value(
            json!({"Id": 7, "Name": "Databases - CTEC_2026", "Code": "", "ImageUrl": ""}),
        )
        .unwrap();
        let due = |id, at| Deadline {
            start_date: None,
            end_date: None,
            id,
            course_id: 7,
            kind: DeadlineKind::Assignment,
            title: format!("Essay {id}"),
            due_date: Some(api::utc_iso(at)),
            url: String::new(),
            submitted: None,
            score: None,
        };
        let event = |title: &str, start, end| {
            std::sync::Arc::new(crate::ics::Event {
                title: title.into(),
                place: "Room 5.3\nSecond floor".into(),
                start,
                end,
                ..Default::default()
            })
        };
        let calendar = |hidden, events| Imported {
            hidden,
            color: 2,
            events: std::sync::Arc::new(events),
            ..Default::default()
        };
        let shown = calendar(
            false,
            vec![
                event("Over", NOW - 900, NOW - 60),
                event("Databases lab", NOW + 600, NOW + 7200),
                event("Gym", NOW - 60, NOW + 300),
                event("Next year", NOW + 300 * 86_400, NOW + 300 * 86_400 + 60),
            ],
        );
        let hidden = calendar(true, vec![event("Secret", NOW + 60, NOW + 90)]);
        let list = [due(1, NOW + 60), due(2, NOW + 9000)];
        let json = payload([(&course, &list[..])], &[shown, hidden], NOW, true, true);
        let value: Value = serde_json::from_str(&json).unwrap();
        let items = value["items"].as_array().unwrap();
        let titles: Vec<_> = items.iter().map(|i| i["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["Gym", "Essay 1", "Databases lab", "Essay 2"]);
        assert_eq!(items[2]["detail"], "Room 5.3");
        assert_eq!(
            (&items[2]["module"], &items[0]["module"]),
            (&json!(true), &json!(false))
        );
        assert_eq!(items[2]["color"], 2);
    }
}

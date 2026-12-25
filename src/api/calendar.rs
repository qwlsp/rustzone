use super::*;
use serde_json::Value;

/// Events by course.
type Groups = HashMap<u64, Vec<Value>>;

#[derive(Default)]
pub(crate) struct CalendarBatch {
    pub ids: Vec<u64>,
    /// Empty until the shared request was made. `Some(None)` means that it was no use, and
    /// that each course has to ask for its own events.
    events: Mutex<Option<Option<Groups>>>,
}

impl CalendarBatch {
    pub fn new(ids: Vec<u64>) -> Self {
        Self {
            ids,
            ..Default::default()
        }
    }
}

pub(super) struct Events {
    rows: Vec<Value>,
    series: bool,
}
struct SeenEvents {
    events: std::collections::HashSet<(i64, u64)>,
    titles: std::collections::HashSet<(i64, String)>,
}

impl SeenEvents {
    fn from_items(items: &[Deadline]) -> Self {
        let mut events = std::collections::HashSet::with_capacity(items.len());
        let mut titles = std::collections::HashSet::with_capacity(items.len());
        for d in items {
            if let Some(time) = d.due_date.as_deref().and_then(parse_iso_unix) {
                if d.kind == DeadlineKind::Event {
                    events.insert((time, d.id));
                } else {
                    titles.insert((time, d.title.trim().to_ascii_lowercase()));
                }
            }
        }
        Self { events, titles }
    }
}

impl Events {
    pub fn merge(&self, course: u64, items: &mut Vec<Deadline>) {
        let mut seen = SeenEvents::from_items(items);
        for row in &self.rows {
            if self.series {
                merge_series(items, &mut seen, course, row);
            } else {
                merge_event(items, &mut seen, course, row, row);
            }
        }
    }
}

fn group_events(ids: &[u64], rows: Vec<Value>) -> Option<HashMap<u64, Vec<Value>>> {
    let mut groups = HashMap::new();
    for row in rows {
        let info = &row["EventDataInfo"];
        let mut owners = [
            &info["OrgUnitId"],
            &info["OrgUnit"]["Id"],
            &row["OrgUnitId"],
            &row["OrgUnit"]["Id"],
        ]
        .into_iter()
        .filter(|v| !v.is_null())
        .map(|v| v.as_u64().or_else(|| v.as_str()?.parse().ok()));
        let id = owners.next()??;
        if !owners.all(|owner| owner == Some(id)) {
            return None;
        }
        drop(owners);
        if !ids.contains(&id) {
            continue;
        }
        groups.entry(id).or_insert_with(Vec::new).push(row);
    }
    Some(groups)
}

impl Client {
    pub(crate) fn remember_calendar(&self, batch: Arc<CalendarBatch>) {
        self.caches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .calendar = Some((std::time::Instant::now(), batch));
    }

    pub(super) fn calendar_events(
        &self,
        course: u64,
        batch: Option<&CalendarBatch>,
    ) -> Option<Events> {
        let now = now_unix_secs();
        let root = format!("/d2l/api/le/{}/", self.le);
        let range = format!(
            "startDateTime={}&endDateTime={}",
            calendar_timestamp(now - 30 * 86400),
            calendar_timestamp(now + 365 * 86400)
        );
        let get = |route: &str| {
            crate::lecturer_manage::collect_pages(&format!("{root}{route}{range}"), &root, |path| {
                self.json(path)
            })
        };
        let series = |csv: &str| {
            get(&format!(
                "calendar/events/myEventsWithOccurrences/?orgUnitIdsCSV={csv}&"
            ))
        };
        if self
            .le
            .strip_prefix("1.")
            .and_then(|v| v.parse::<u32>().ok())
            .is_some_and(|v| v >= 94)
        {
            if let Some(batch) = batch.filter(|b| b.ids.contains(&course)) {
                let mut events = batch.events.lock().unwrap_or_else(|e| e.into_inner());
                if events.is_none() {
                    let csv = batch
                        .ids
                        .iter()
                        .map(u64::to_string)
                        .collect::<Vec<_>>()
                        .join(",");
                    *events = Some(
                        series(&csv)
                            .ok()
                            .and_then(|rows| group_events(&batch.ids, rows)),
                    );
                }
                if let Some(Some(groups)) = events.as_ref() {
                    return Some(Events {
                        rows: groups.get(&course).cloned().unwrap_or_default(),
                        series: true,
                    });
                }
            }
            // Older servers may omit the course ID. Never guess the owner.
            if let Ok(rows) = series(&course.to_string()) {
                return Some(Events { rows, series: true });
            }
        }
        Some(Events {
            rows: get(&format!("{course}/calendar/events/myEvents/?")).ok()?,
            series: false,
        })
    }
}

#[test]
fn batch_requires_unambiguous_course_ids() {
    use serde_json::json;
    let rows = vec![
        json!({"EventDataInfo":{"OrgUnitId":3}}),
        json!({"OrgUnit":{"Id":"2"}}),
    ];
    assert_eq!(group_events(&[2, 3], rows).unwrap()[&3].len(), 1);
    assert!(
        group_events(
            &[2, 3],
            vec![json!({"OrgUnitId":2,"EventDataInfo":{"OrgUnitId":3}})]
        )
        .is_none()
    );
    assert!(group_events(&[2, 3], vec![json!({})]).is_none());
    assert!(
        group_events(&[2, 3], vec![json!({"OrgUnitId":4})])
            .unwrap()
            .is_empty()
    );
}

fn merge_series(items: &mut Vec<Deadline>, seen: &mut SeenEvents, course: u64, series: &Value) {
    let event = &series["EventDataInfo"];
    if let Some(rows) = series["Occurrences"]
        .as_array()
        .filter(|rows| !rows.is_empty())
    {
        for occurrence in rows {
            merge_event(items, seen, course, event, occurrence);
        }
    } else {
        merge_event(items, seen, course, event, event)
    }
}

fn merge_event(
    items: &mut Vec<Deadline>,
    seen: &mut SeenEvents,
    course: u64,
    event: &Value,
    occurrence: &Value,
) {
    let (Some(id), Some(title)) = (event["CalendarEventId"].as_u64(), event["Title"].as_str())
    else {
        return;
    };
    let date = |key: &str, day: &str| {
        occurrence[key]
            .as_str()
            .or_else(|| occurrence[day].as_str()?.get(..10))
    };
    let Some(start) = date("StartDateTime", "StartDay") else {
        return;
    };
    let Some(time) = parse_iso_unix(start) else {
        return;
    };
    if seen.events.contains(&(time, id))
        || seen
            .titles
            .contains(&(time, title.trim().to_ascii_lowercase()))
    {
        return;
    }
    seen.events.insert((time, id));
    items.push(Deadline {
        id,
        course_id: course,
        kind: DeadlineKind::Event,
        title: title.into(),
        start_date: None,
        due_date: Some(start.into()),
        end_date: date("EndDateTime", "EndDay")
            .filter(|s| parse_iso_unix(s) > Some(time))
            .map(str::to_owned),
        url: format!("{BASE}/d2l/le/calendar/{course}"),
        submitted: None,
        score: None,
    });
}

#[test]
fn event_duration_and_duplicates() {
    let mut list = vec![];
    let mut seen = SeenEvents::from_items(&list);
    for _ in 0..2 {
        merge_series(
            &mut list,
            &mut seen,
            7,
            &serde_json::json!({"EventDataInfo":{"CalendarEventId":3,"Title":"Lab"},"Occurrences":[{"StartDateTime":"2026-10-12T08:00:00Z","EndDateTime":"2026-10-12T09:00:00Z"},{"StartDay":"2026-10-14","EndDay":"2026-10-15"}]}),
        );
    }
    assert_eq!(list.len(), 2);
    assert!(export_deadlines_ics(&list, &[]).contains("DTSTART;VALUE=DATE:20261014"));
    assert!(export_deadlines_ics(&list, &[]).contains("DTEND:20261012T090000Z"));
}

// Brightspace rejects whole-second timestamps without a fractional part.
fn calendar_timestamp(seconds: i64) -> String {
    utc_iso(seconds).replace('Z', ".000Z")
}

#[test]
fn calendar_query_uses_milliseconds() {
    assert_eq!(calendar_timestamp(1), "1970-01-01T00:00:01.000Z");
}

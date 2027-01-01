//! Calendars brought in from elsewhere: a file, or a link that is checked again for changes.
//! Links are often private, so they stay on this device and out of every message.
use crate::{
    AppMsg, RustZone,
    api::{self, local_day, now_unix_secs},
    cache, ics,
};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::{Arc, atomic::AtomicBool},
};

/// How often links are checked while the app is open.
const INTERVAL: i64 = 30 * 60;
const MAX_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Imported {
    pub id: u64,
    pub name: String,
    /// Which of the theme's colours it has.
    pub color: u8,
    #[serde(default)]
    pub hidden: bool,
    /// A calendar without a link came from a file, and doesn't change.
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub updated: i64,
    #[serde(skip)]
    pub failed: bool,
    #[serde(skip)]
    pub events: Arc<Vec<Arc<ics::Event>>>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(crate) struct Saved {
    pub list: Vec<Imported>,
    #[serde(default)]
    pub hide_work: bool,
    #[serde(default)]
    pub week: bool,
}

#[derive(Default)]
pub(crate) struct Calendars {
    pub saved: Saved,
    loaded: bool,
    checking: bool,
    checked_at: i64,
    /// The local day the page is on. None follows today.
    pub day: Option<i64>,
    pub dialog: bool,
    pub adding: bool,
    pub error: Option<String>,
    pub link_edit: rune::TextEdit,
    /// Whose link the dialog says how to find.
    pub help: Option<usize>,
    pub renaming: Option<u64>,
    pub name_edit: rune::TextEdit,
    /// The event whose details are open, and its calendar.
    pub open: Option<(u64, Arc<ics::Event>)>,
    /// Whether its notes are unfolded.
    pub notes: bool,
}

impl Calendars {
    pub fn show(&mut self, id: u64, event: Arc<ics::Event>) {
        self.notes = false;
        self.open = Some((id, event));
    }
    pub fn get(&self, id: u64) -> Option<&Imported> {
        self.saved.list.iter().find(|c| c.id == id)
    }
    fn get_mut(&mut self, id: u64) -> Option<&mut Imported> {
        self.saved.list.iter_mut().find(|c| c.id == id)
    }
}

fn list_path() -> PathBuf {
    cache::state_dir().join("calendars.json")
}
fn file_path(id: u64) -> PathBuf {
    cache::state_dir()
        .join("calendars")
        .join(format!("{id}.ics"))
}

type Contents = (Option<String>, Vec<Arc<ics::Event>>);

/// A year back and two ahead covers a whole degree year from either end.
fn read(data: &[u8]) -> Result<Contents, &'static str> {
    let today = local_day(now_unix_secs());
    let calendar = ics::parse(data, today - 366, today + 731)?;
    Ok((
        calendar.name,
        calendar.events.into_iter().map(Arc::new).collect(),
    ))
}

/// The address to ask, from whatever a calendar app gave out.
pub(crate) fn normal_link(link: &str) -> Option<String> {
    let link = link.trim();
    let (scheme, rest) = link.split_once("://")?;
    let link = match scheme.to_ascii_lowercase().as_str() {
        "webcal" | "webcals" => format!("https://{rest}"),
        "http" | "https" => link.to_owned(),
        _ => return None,
    };
    let url = url::Url::parse(&link).ok()?;
    url.host_str()?;
    Some(url.into())
}

/// Errors here never name the link.
fn fetch(link: &str) -> Result<Vec<u8>, String> {
    // Not the client's own requests, which would add the session cookie.
    let response = api::network::shared_agent()
        .get(link)
        .header("User-Agent", "RustZone")
        .header("Accept", "text/calendar, */*;q=0.5")
        .call();
    let mut response = match response {
        Ok(response) if response.status().is_success() => response,
        Ok(response) => return Err(refused(response.status().as_u16())),
        Err(ureq::Error::StatusCode(status)) => return Err(refused(status)),
        Err(_) => return Err("Could not reach that calendar".into()),
    };
    let mut data = Vec::new();
    response
        .body_mut()
        .as_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|_| "The calendar stopped downloading partway")?;
    check_size(data)
}

fn refused(status: u16) -> String {
    match status {
        401 | 403 => "That calendar is private. Use its secret or published link".into(),
        404 | 410 => "There is no calendar at that link any more".into(),
        _ => format!("The calendar's website answered with error {status}"),
    }
}

fn check_size(data: Vec<u8>) -> Result<Vec<u8>, String> {
    if data.len() as u64 > MAX_BYTES {
        return Err("That calendar is too big".into());
    }
    Ok(data)
}

fn store(id: u64, data: &[u8]) -> Result<(), String> {
    cache::write_atomic(&file_path(id), |file| Ok(file.write_all(data)?))
        .map_err(|_| "Could not save the calendar".into())
}

/// The calendars on disk, for a check without a window. With `refresh`, links are downloaded
/// again first; one that can't be keeps what it had.
pub(crate) fn stored(refresh: bool, cancel: &AtomicBool) -> Vec<Imported> {
    let list = || {
        cache::read_json::<Saved>(&list_path())
            .unwrap_or_default()
            .list
    };
    let mut calendars = list();
    for calendar in calendars.iter_mut().filter(|c| !c.hidden) {
        let id = calendar.id;
        let link = (calendar.link.as_deref())
            .filter(|_| refresh && !cancel.load(std::sync::atomic::Ordering::Relaxed));
        let fresh = link.and_then(|link| {
            let data = fetch(link).ok()?;
            let (_, events) = read(&data).ok()?;
            // The open app may have removed it meanwhile.
            if list().iter().any(|c| c.id == id) {
                let _ = store(id, &data);
            }
            Some(events)
        });
        let events = fresh.or_else(|| {
            let data = std::fs::read(file_path(id)).ok()?;
            Some(read(&data).ok()?.1)
        });
        calendar.events = Arc::new(events.unwrap_or_default());
    }
    calendars
}

fn new_id() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap_or_default().as_nanos() as u64
}

impl RustZone {
    fn calendars_on_disk(&self) -> bool {
        !cfg!(test) && !self.state.transient
    }

    /// The calendars, once they have been read.
    pub(crate) fn loaded_calendars(&self) -> Option<&[Imported]> {
        (self.calendars.loaded).then_some(self.calendars.saved.list.as_slice())
    }

    pub(crate) fn save_calendars(&self) {
        self.publish_widget();
        // Saving before the list was read would lose what's in it.
        if self.calendars_on_disk() && self.calendars.loaded {
            cache::save_snapshot(list_path(), self.calendars.saved.clone());
        }
    }

    pub(crate) fn load_calendars(&mut self) {
        if !self.calendars_on_disk() || self.calendars.loaded {
            return;
        }
        self.bulk_result(
            || {
                let mut saved: Saved = cache::read_json(&list_path()).unwrap_or_default();
                for calendar in &mut saved.list {
                    let data = std::fs::read(file_path(calendar.id)).ok();
                    match data.and_then(|data| read(&data).ok()) {
                        Some((_, events)) => calendar.events = Arc::new(events),
                        // A link is downloaded again at once.
                        None => (calendar.failed, calendar.updated) = (true, 0),
                    }
                }
                saved
            },
            |s, saved| {
                if s.calendars.loaded {
                    return;
                }
                s.calendars.loaded = true;
                let added = std::mem::replace(&mut s.calendars.saved, saved).list;
                if !added.is_empty() {
                    s.calendars.saved.list.extend(added);
                    s.save_calendars();
                }
                s.publish_widget();
                s.refresh_calendars(false);
            },
        );
    }

    /// Keeps the calendars when the session they were opened in ends.
    pub(crate) fn restore_calendars(&mut self, old: Calendars) {
        self.calendars = Calendars {
            saved: old.saved,
            loaded: old.loaded,
            ..Default::default()
        };
        self.load_calendars();
    }

    /// Checks the links again, if it's time or the user asked.
    pub(crate) fn refresh_calendars(&mut self, asked: bool) {
        let now = now_unix_secs();
        let c = &mut self.calendars;
        let wait = if asked { 15 } else { INTERVAL };
        if !c.loaded || c.checking || (now - c.checked_at).abs() < wait {
            return;
        }
        let links: Vec<(u64, String)> = c
            .saved
            .list
            .iter()
            .filter_map(|c| Some((c.id, c.link.clone()?)))
            .collect();
        if links.is_empty() {
            return;
        }
        (c.checking, c.checked_at) = (true, now);
        self.spawn_dedicated(move |tx, waker| {
            let send = |f: Box<dyn FnOnce(&mut RustZone) + Send>| {
                let _ = tx.send_blocking(AppMsg::Ui(f));
                if let Some(w) = &waker {
                    w();
                }
            };
            for (id, link) in links {
                let result = fetch(&link).and_then(|data| {
                    let (_, events) = read(&data)?;
                    Ok((data, events))
                });
                send(Box::new(move |s| s.calendar_refreshed(id, result)));
            }
            send(Box::new(|s| {
                s.calendars.checking = false;
                s.save_calendars();
            }));
        });
    }

    fn calendar_refreshed(
        &mut self,
        id: u64,
        result: Result<(Vec<u8>, Vec<Arc<ics::Event>>), String>,
    ) {
        let on_disk = self.calendars_on_disk();
        // It may have been removed meanwhile.
        let Some(calendar) = self.calendars.get_mut(id) else {
            return;
        };
        // What was there before is better than nothing.
        calendar.failed = result.is_err();
        if let Ok((data, events)) = result {
            calendar.events = Arc::new(events);
            calendar.updated = now_unix_secs();
            if on_disk {
                cache::queue_write(file_path(id), move || {
                    let _ = store(id, &data);
                });
            }
        }
    }

    pub(crate) fn calendars_checking(&self) -> bool {
        self.calendars.checking
    }

    pub(crate) fn open_calendar_dialog(&mut self) {
        self.calendars.dialog = true;
        self.calendars.error = None;
        self.calendars.help = None;
        self.calendars.link_edit.clear();
    }

    pub(crate) fn add_calendar_link(&mut self) {
        let Some(link) = normal_link(&self.calendars.link_edit.text) else {
            self.calendars.error =
                Some("Paste a link that starts with https:// or webcal://".into());
            return;
        };
        let known = |c: &Imported| c.link.as_deref() == Some(link.as_str());
        if self.calendars.saved.list.iter().any(known) {
            self.calendars.error = Some("You already have that calendar".into());
            return;
        }
        let name = url::Url::parse(&link)
            .ok()
            .and_then(|url| Some(url.host_str()?.trim_start_matches("www.").to_owned()));
        self.add_calendar(name.unwrap_or_default(), Some(link.clone()), move || {
            fetch(&link)
        });
    }

    pub(crate) fn pick_calendar_file(&mut self, tx: &mut rune::Tx) {
        let options = rune::FileDialogOptions::default()
            .filter("Calendars", &["ics", "ical", "ifb", "text/calendar"]);
        tx.pick_files(options, |s: &mut RustZone, picked, _| match picked {
            Ok(Some(files)) => s.add_calendar_files(files),
            Ok(None) => {}
            Err(_) => s.calendars.error = Some("Could not open the file picker".into()),
        });
    }

    pub(crate) fn add_calendar_files(&mut self, files: Vec<rune::FileHandle>) {
        for file in files {
            let name = file.name().to_owned();
            let name = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            self.add_calendar(name.to_owned(), None, move || {
                let unreadable = |_| "Could not read that file".to_owned();
                let path = crate::lecturer_files::materialize_file(&file)
                    .map_err(|_| "Could not read that file".to_owned())?;
                let file = std::fs::File::open(path).map_err(unreadable)?;
                let mut data = Vec::new();
                file.take(MAX_BYTES + 1)
                    .read_to_end(&mut data)
                    .map_err(unreadable)?;
                check_size(data)
            });
        }
    }

    fn add_calendar(
        &mut self,
        fallback: String,
        link: Option<String>,
        get: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        if link.is_some() && self.calendars.adding {
            return;
        }
        self.calendars.adding = true;
        self.calendars.error = None;
        let on_disk = self.calendars_on_disk();
        let linked = link.is_some();
        self.bulk_result(
            move || {
                let data = get()?;
                let (name, events) = read(&data).map_err(|_| {
                    if linked {
                        "That link opens a web page, not a calendar. Look for one ending in .ics"
                    } else {
                        "That file isn't a calendar"
                    }
                })?;
                let id = new_id();
                if on_disk {
                    store(id, &data)?;
                }
                Ok::<_, String>((id, name.unwrap_or(fallback), events))
            },
            move |s, result| {
                s.calendars.adding = false;
                match result {
                    Ok((id, name, events)) => s.calendar_added(id, name, link, events),
                    Err(error) if s.calendars.dialog => s.calendars.error = Some(error),
                    Err(error) => s.push_toast(error),
                }
            },
        );
    }

    fn calendar_added(
        &mut self,
        id: u64,
        name: String,
        link: Option<String>,
        events: Vec<Arc<ics::Event>>,
    ) {
        let list = &mut self.calendars.saved.list;
        // The first colour nobody has, then round again.
        let free = (0..COLORS).find(|n| list.iter().all(|c| c.color != *n));
        let color = free.unwrap_or((list.len() % COLORS as usize) as u8);
        let count = events.len();
        let name = name.chars().take(80).collect::<String>();
        let name = match name.trim() {
            "" => "Calendar".to_owned(),
            name => name.to_owned(),
        };
        list.push(Imported {
            id,
            name: name.clone(),
            color,
            link,
            updated: now_unix_secs(),
            events: Arc::new(events),
            ..Default::default()
        });
        self.calendars.dialog = false;
        self.save_calendars();
        self.push_toast(match count {
            0 => format!("{name} added. It has nothing on around now"),
            1 => format!("{name} added with 1 event"),
            n => format!("{name} added with {n} events"),
        });
    }

    pub(crate) fn toggle_calendar(&mut self, id: u64) {
        if let Some(calendar) = self.calendars.get_mut(id) {
            calendar.hidden = !calendar.hidden;
            self.save_calendars();
        }
    }

    pub(crate) fn recolor_calendar(&mut self, id: u64) {
        if let Some(calendar) = self.calendars.get_mut(id) {
            calendar.color = (calendar.color + 1) % COLORS;
            self.save_calendars();
        }
    }

    pub(crate) fn start_renaming_calendar(&mut self, id: u64) {
        if let Some(name) = self.calendars.get(id).map(|c| c.name.clone()) {
            self.calendars.name_edit.clear();
            self.calendars.name_edit.focus = name.len();
            self.calendars.name_edit.text = name;
            self.calendars.renaming = Some(id);
        }
    }

    pub(crate) fn finish_renaming_calendar(&mut self) {
        let name = self.calendars.name_edit.text.trim().to_owned();
        if let Some(id) = self.calendars.renaming.take()
            && !name.is_empty()
            && let Some(calendar) = self.calendars.get_mut(id)
        {
            calendar.name = name.chars().take(80).collect();
            self.save_calendars();
        }
    }

    pub(crate) fn remove_calendar(&mut self, id: u64) {
        self.calendars.saved.list.retain(|c| c.id != id);
        if self.calendars.open.as_ref().is_some_and(|o| o.0 == id) {
            self.calendars.open = None;
        }
        self.save_calendars();
        if self.calendars_on_disk() {
            // Queued, so that it comes after a write that is still waiting.
            cache::queue_write(file_path(id), move || {
                let _ = std::fs::remove_file(file_path(id));
            });
        }
    }
}

pub(crate) const COLORS: u8 = 5;

/// A timetable and a personal calendar for this week, for the demo and tests.
pub(crate) fn demo(s: &mut RustZone) {
    let week = {
        let today = local_day(now_unix_secs());
        today - (today + 3).rem_euclid(7)
    };
    let date = |day: i64| {
        let (y, m, d) = api::civil_from_days(week + day);
        format!("{y:04}{m:02}{d:02}")
    };
    let calendar = |body: String| {
        let text = format!("BEGIN:VCALENDAR\n{body}END:VCALENDAR\n");
        read(text.as_bytes()).unwrap().1
    };
    let weekly = |title: &str, place: &str, day: i64, from: &str, to: &str| {
        let day = date(day - 14);
        format!(
            "BEGIN:VEVENT\nUID:{title}{from}\nSUMMARY:{title}\nLOCATION:{place}\nDTSTART:{day}T{from}00\nDTEND:{day}T{to}00\nRRULE:FREQ=WEEKLY;COUNT=12\nEND:VEVENT\n"
        )
    };
    let timetable = [
        weekly(
            "Operating Systems lecture",
            "GH 3.21\nDESCRIPTION:Four sessions: 8:30-9:20 AM\\, 9:30-10:20 AM\\, 10:30-11:20 AM\\, 11:30-12:20 PM.",
            0,
            "0830",
            "1220",
        ),
        weekly("Operating Systems lab", "GH 5.82", 1, "1300", "1500"),
        weekly("Data Structures lecture", "HU 1.07", 1, "1000", "1100"),
        weekly("Data Structures lab", "GH 6.52", 3, "1400", "1600"),
        weekly("Personal tutor", "GH 2.10", 3, "1500", "1530"),
    ];
    let own = format!(
        "{}BEGIN:VEVENT\nUID:trip\nSUMMARY:Reading week trip\nDTSTART;VALUE=DATE:{}\nDTEND;VALUE=DATE:{}\nEND:VEVENT\nBEGIN:VEVENT\nUID:call\nSUMMARY:Project call\nDESCRIPTION:Join at https://example.com/meet/42\nDTSTART:{3}T113000\nDTEND:{3}T121500\nEND:VEVENT\n",
        weekly("Gym", "", 2, "1730", "1830"),
        date(4),
        date(7),
        date(3),
    );
    let add = |id, name: &str, color, link: Option<&str>, body| Imported {
        id,
        name: name.into(),
        color,
        link: link.map(str::to_owned),
        events: Arc::new(calendar(body)),
        ..Default::default()
    };
    s.calendars.saved.list = vec![
        add(
            1,
            "Timetable",
            1,
            Some("https://example.com/t.ics"),
            timetable.concat(),
        ),
        add(2, "Personal", 3, None, own),
    ];
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_cleaned_up_and_others_refused() {
        assert_eq!(
            normal_link(" webcal://example.com/a.ics?k=1 ").as_deref(),
            Some("https://example.com/a.ics?k=1")
        );
        assert!(normal_link("https://example.com/a.ics").is_some());
        for bad in [
            "",
            "example",
            "file:///etc/passwd",
            "https://",
            "javascript://x",
        ] {
            assert_eq!(normal_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn saved_lists_keep_links_but_not_events() {
        let saved = Saved {
            list: vec![Imported {
                id: 4,
                name: "Work".into(),
                link: Some("https://example.com/a.ics".into()),
                events: Arc::new(vec![Arc::default()]),
                ..Default::default()
            }],
            ..Default::default()
        };
        let text = serde_json::to_string(&saved).unwrap();
        assert!(!text.contains("events"));
        let back: Saved = serde_json::from_str(&text).unwrap();
        assert_eq!(back.list[0].link, saved.list[0].link);
    }

    const ONE: &str = "BEGIN:VCALENDAR\nX-WR-CALNAME:Uni\nBEGIN:VEVENT\nUID:a\nSUMMARY:Seminar\nDTSTART:20270105T100000Z\nDTEND:20270105T110000Z\nEND:VEVENT\nEND:VCALENDAR\n";

    /// Answers one request with `status` and `body`, and gives back what was asked.
    fn serve(status: &str, body: &str) -> (String, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let link = format!("http://{}/a.ics?key=k3y", listener.local_addr().unwrap());
        let length = body.len();
        let answer = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        );
        let asked = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut part = [0; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                let n = stream.read(&mut part).unwrap();
                request.extend_from_slice(&part[..n]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8_lossy(&request).to_ascii_lowercase()
        });
        (link, asked)
    }

    #[test]
    fn links_download_without_the_session_and_errors_keep_them_secret() {
        let (link, asked) = serve("200 OK", ONE);
        assert_eq!(fetch(&link).unwrap(), ONE.as_bytes());
        assert!(!asked.join().unwrap().contains("cookie:"));
        for status in ["403 Forbidden", "404 Not Found", "500 Oops"] {
            let (link, asked) = serve(status, "");
            let error = fetch(&link).unwrap_err();
            assert!(
                !error.contains("k3y") && !error.contains("127.0.0.1"),
                "{error}"
            );
            asked.join().unwrap();
        }
    }

    fn app() -> rune::Runtime<RustZone> {
        let mut state = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: "/tmp/rustzone-calendar-no-cookie".into(),
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: false,
            },
            cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        crate::demo_scene_calendar(&mut state);
        let env = rune::Env::new(true, 1.0);
        let mut rt = rune::Runtime::new(state, crate::view, (1400.0, 900.0), env);
        rt.frame(0.0);
        rt
    }

    /// Applies the next result from the background.
    fn settle(s: &mut RustZone) {
        match s.rx_msg.recv_blocking().unwrap() {
            AppMsg::Ui(apply) => apply(s),
            _ => panic!("unexpected message"),
        }
    }

    #[test]
    fn a_link_is_added_once_and_a_failed_update_keeps_its_events() {
        let mut rt = app();
        let s = &mut rt.state;
        let (link, asked) = serve("200 OK", ONE);
        s.open_calendar_dialog();
        s.calendars.link_edit.text = link.clone();
        s.add_calendar_link();
        settle(s);
        asked.join().unwrap();
        let added = s.calendars.saved.list.last().unwrap().clone();
        assert_eq!((added.name.as_str(), added.events.len()), ("Uni", 1));
        assert!(!s.calendars.dialog);

        s.open_calendar_dialog();
        s.calendars.link_edit.text = link;
        s.add_calendar_link();
        assert!(s.calendars.error.is_some() && !s.calendars.adding);

        s.calendar_refreshed(added.id, Err("offline".into()));
        let kept = s.calendars.get(added.id).unwrap();
        assert!(kept.failed && kept.events.len() == 1);
        s.remove_calendar(added.id);
        // A late answer doesn't bring it back.
        s.calendar_refreshed(added.id, Ok((Vec::new(), Vec::new())));
        assert!(s.calendars.get(added.id).is_none());
    }

    #[test]
    fn web_pages_are_refused_and_the_dialog_says_so() {
        let mut rt = app();
        let s = &mut rt.state;
        let (link, asked) = serve("200 OK", "<!doctype html>");
        let before = s.calendars.saved.list.len();
        s.open_calendar_dialog();
        s.calendars.link_edit.text = link;
        s.add_calendar_link();
        settle(s);
        asked.join().unwrap();
        assert!(s.calendars.dialog && s.calendars.error.is_some());
        assert_eq!(s.calendars.saved.list.len(), before);
    }

    #[test]
    fn hiding_a_calendar_and_changing_view_update_the_page() {
        let mut rt = app();
        let shown = |rt: &rune::Runtime<RustZone>, part: &str| {
            let has = |e: &rune::ElementInfo| e.key.as_deref().is_some_and(|k| k.starts_with(part));
            rt.elements().iter().filter(|e| has(e)).count()
        };
        let all = shown(&rt, "cal/chip/");
        rt.update(|s, _| s.toggle_calendar(1));
        rt.frame(1.0);
        assert!(shown(&rt, "cal/chip/") < all);
        rt.update(|s, _| {
            s.toggle_calendar(1);
            s.calendars.saved.week = true;
        });
        rt.frame(2.0);
        assert!(shown(&rt, "cal/block/") >= 6);

        let today = local_day(now_unix_secs());
        rt.state.step_calendar(1);
        assert_eq!(rt.state.calendars.day, Some(today + 7));
        rt.state.step_calendar(-1);
        assert_eq!(rt.state.calendars.day, None);
        rt.state.calendars.saved.week = false;
        for _ in 0..14 {
            rt.state.step_calendar(1);
        }
        for _ in 0..14 {
            rt.state.step_calendar(-1);
        }
        assert_eq!(rt.state.calendars.day, None);
    }

    #[test]
    fn events_about_a_module_are_matched_to_it() {
        let rt = app();
        let find = |title: &str| rt.state.course_named_in(title);
        assert_eq!(find("Operating systems lecture"), Some(101));
        assert_eq!(find("COMP3402/Lab 2"), Some(102));
        assert_eq!(find("Gym"), None);
        assert_eq!(find(""), None);
    }
}

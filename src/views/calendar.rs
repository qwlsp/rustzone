//! The calendar page: LearningZone's work and events together with imported calendars, as a
//! month or a week, beside everything on the chosen day.
use super::courses::{CARD_GAP, PAGE_TOP, month_name, page_title, section_card};
use super::lecturer::{segmented_item, segmented_track};
use crate::{
    RustZone,
    api::{
        Deadline, DeadlineKind, civil_from_days, days_from_civil, local_clock, local_day,
        now_unix_secs, parse_iso_unix, strip_html_plain,
    },
    calendars::Imported,
    ics,
    motion::{self, MotionExt as _},
    theme::palette,
    ui::{
        button, button_accent, button_icon, caption, contrast_text, divider_color, divider_subtle,
        font_ui, h_divider, icon, icon_button, modal_shadow, quiet_icon_button, r_lg, r_md, r_sm,
        rgb, scroll_spec, tint,
    },
};
use rune::{Color, Cursor, El, col, el, row, text, text_input};
use std::sync::Arc;

const DAY: i64 = 86_400;
const HOUR_H: f32 = 46.0;
const HOURS_W: f32 = 46.0;
/// Where each calendar app keeps its link, and the page to find it on.
const LINK_HELP: [(&str, &str, &str); 3] = [
    (
        "Google",
        "One link per calendar: Settings, pick it, Secret address in iCal format",
        "https://calendar.google.com/calendar/r/settings",
    ),
    (
        "Outlook",
        "Settings, Shared calendars, Publish, ICS link",
        "https://outlook.office.com/calendar/",
    ),
    (
        "Apple",
        "Share the calendar, Public Calendar, Copy link",
        "https://www.icloud.com/calendar/",
    ),
];
const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];

/// A calendar's colour in the current theme.
pub(crate) fn calendar_color(color: u8) -> u32 {
    let p = palette();
    let color = [p.blue, p.purple, p.yellow, p.green, p.red][usize::from(color) % 5];
    // The accent is LearningZone's own colour here.
    if color == p.accent { 0xe8894a } else { color }
}

/// The module an imported event is about, going by its name or code.
pub(crate) fn course_named<'a>(
    courses: impl IntoIterator<Item = &'a crate::api::Course>,
    title: &str,
) -> Option<u64> {
    let title = title.to_lowercase();
    let named = |words: &str| words.len() >= 5 && title.contains(&words.to_lowercase());
    // This year's, where a module has run before.
    courses
        .into_iter()
        .filter(|c| {
            let name = c.title();
            let code = name.split(' ').next().unwrap_or_default();
            let has_code = code.len() >= 5 && code.ends_with(|c: char| c.is_ascii_digit());
            let plain = if has_code {
                name[code.len()..].trim()
            } else {
                name
            };
            named(plain) || (has_code && named(code))
        })
        .max_by_key(|c| (c.year(), c.title().len()))
        .map(|c| c.id)
}

#[derive(Clone)]
enum Source {
    Work(u64, Arc<Deadline>),
    Event(u64, Arc<ics::Event>),
}

/// Something on the calendar, wherever it came from.
#[derive(Clone)]
struct Item {
    title: String,
    /// Its course, or where it is.
    detail: String,
    first_day: i64,
    last_day: i64,
    all_day: bool,
    start: i64,
    end: i64,
    color: u32,
    done: bool,
    /// The module it belongs to, whose picture it shows.
    course: Option<u64>,
    source: Source,
}

impl Item {
    /// Whether it takes up hours of a day, rather than being a deadline or lasting all day.
    fn timed(&self) -> bool {
        !self.all_day && self.end > self.start && self.end - self.start < DAY
    }

    /// The minutes of `day` it takes up.
    fn minutes(&self, day: i64) -> (i64, i64) {
        let at = |ts| ((local_clock(ts) - day * DAY) / 60).clamp(0, 1440);
        let from = at(self.start);
        // Long enough to read, even when the clocks go back during it.
        (from.min(1440 - 20), at(self.end).max(from + 20).min(1440))
    }

    fn when(&self, day: i64) -> String {
        if self.all_day {
            return "All day".into();
        }
        if self.end <= self.start {
            return clock(self.start);
        }
        match (self.first_day == day, self.last_day == day) {
            (true, true) => format!("{} to {}", clock(self.start), clock(self.end)),
            (true, false) => format!("From {}", clock(self.start)),
            (false, true) => format!("Until {}", clock(self.end)),
            (false, false) => "All day".into(),
        }
    }

    /// Its time, and what kind of work it is.
    fn summary(&self, day: i64) -> String {
        let when = self.when(day);
        match &self.source {
            Source::Work(_, d) => match d.kind {
                DeadlineKind::Assignment if self.done => format!("Submitted, due {when}"),
                DeadlineKind::Quiz if self.done => format!("Quiz done, {when}"),
                DeadlineKind::Assignment => format!("Due {when}"),
                DeadlineKind::Quiz => format!("Quiz, {when}"),
                DeadlineKind::Event => when,
            },
            Source::Event(..) => when,
        }
    }

    fn actions(&self, node: El) -> El {
        let node = node
            .role("button")
            .cursor(Cursor::Pointer)
            .has_popup(rune::HasPopup::Menu);
        match &self.source {
            Source::Work(course, d) => node
                .on_press(RustZone::deadline_action(*course, d))
                .on_secondary_press_local(crate::context_menu::deadline_handler(*course, d)),
            Source::Event(id, event) => {
                let (id, open) = (*id, Arc::clone(event));
                node.on_press(move |s: &mut RustZone| s.calendars.show(id, Arc::clone(&open)))
                    .on_secondary_press_local(crate::context_menu::event_handler(id, event))
            }
        }
    }
}

/// Seven columns of events don't fit on a phone.
fn listed_week(is_mobile: bool, week: bool) -> bool {
    is_mobile && week
}

fn clock(ts: i64) -> String {
    let minutes = local_clock(ts).rem_euclid(DAY) / 60;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn civil(day: i64) -> (i32, u32, u32) {
    let (y, m, d) = civil_from_days(day);
    (y as i32, m as u32, d as u32)
}

fn monday(day: i64) -> i64 {
    day - (day + 3).rem_euclid(7)
}

fn weekday(day: i64) -> &'static str {
    WEEKDAYS[(day + 3).rem_euclid(7) as usize]
}

fn date_label(day: i64) -> String {
    let (_, m, d) = civil(day);
    format!("{} {d} {}", weekday(day), month_name(m))
}

/// When an imported event is, in full.
pub(crate) fn event_when(event: &ics::Event) -> String {
    let (first, last) = (event.first_day, event.last_day);
    if event.all_day {
        return if first == last {
            format!("{}, all day", date_label(first))
        } else {
            format!("{} to {}", date_label(first), date_label(last))
        };
    }
    if event.end <= event.start {
        format!("{}, {}", date_label(first), clock(event.start))
    } else if first == last {
        let (from, to) = (clock(event.start), clock(event.end));
        format!("{}, {from} to {to}", date_label(first))
    } else {
        let (from, to) = (clock(event.start), clock(event.end));
        format!(
            "{}, {from} to {}, {to}",
            date_label(first),
            date_label(last)
        )
    }
}

/// The event's own page, else a link in its text, which is where meetings are joined.
/// Only web addresses count, as the calendar could hold anything.
pub(crate) fn event_link(event: &ics::Event) -> Option<String> {
    [&event.link, &event.place, &event.notes]
        .into_iter()
        .find_map(|text| {
            let from = text.find("https://").or_else(|| text.find("http://"))?;
            let link = text[from..]
                .split(|c: char| c.is_whitespace() || matches!(c, '"' | '<' | '>' | '\''))
                .next()?
                .trim_end_matches(['.', ',', ')', ';']);
            url::Url::parse(link).ok()?.host_str()?;
            Some(link.to_owned())
        })
}

/// Lanes for events that overlap: each one's lane, grouped with those it touches.
fn lanes(spans: &[(i64, i64)]) -> Vec<(Vec<Vec<usize>>, i64, i64)> {
    let mut groups: Vec<(Vec<Vec<usize>>, i64, i64)> = Vec::new();
    for (ix, &(from, to)) in spans.iter().enumerate() {
        match groups.last_mut() {
            Some((lanes, _, end)) if from < *end => {
                let free =
                    |lane: &&mut Vec<usize>| lane.last().is_none_or(|&last| spans[last].1 <= from);
                match lanes.iter_mut().find(free) {
                    Some(lane) => lane.push(ix),
                    None => lanes.push(vec![ix]),
                }
                *end = to.max(*end);
            }
            _ => groups.push((vec![vec![ix]], from, to)),
        }
    }
    groups
}

impl RustZone {
    fn calendar_day(&self, today: i64) -> i64 {
        self.calendars.day.unwrap_or(today)
    }

    /// Goes to the next month or week, or the one before.
    pub(crate) fn step_calendar(&mut self, by: i64) {
        let today = local_day(now_unix_secs());
        let day = self.calendar_day(today);
        let next = if self.calendars.saved.week {
            day + by * 7
        } else {
            let (y, m, _) = civil(day);
            let (y, m) = super::courses::add_months(y, m, by as i32);
            let first = days_from_civil(i64::from(y), i64::from(m), 1);
            // Back in this month, today is the day to show.
            let (ty, tm, _) = civil(today);
            if (ty, tm) == (y, m) { today } else { first }
        };
        self.calendars.day = (next != today).then_some(next);
    }

    /// Everything from one local day to another, both included, in order.
    fn calendar_items(&self, from: i64, to: i64) -> Vec<Item> {
        let p = palette();
        let now = now_unix_secs();
        let mut items = Vec::new();
        if !self.calendars.saved.hide_work {
            let index = self.feed_index();
            // They are listed under the month they start in, which may be the one before.
            let (y, m, _) = civil(from);
            let (mut y, mut m) = super::courses::add_months(y, m, -1);
            let (ly, lm, _) = civil(to);
            while (y, m) <= (ly, lm) {
                let month = index.calendar.get(&format!("{y:04}-{m:02}-"));
                for &(course, pos, ix) in month.into_iter().flat_map(|month| &month.all) {
                    let d = &index.records(course)[ix];
                    let Some(date) = d.calendar_date() else {
                        continue;
                    };
                    let Some(start) = parse_iso_unix(date) else {
                        continue;
                    };
                    let event = d.kind == DeadlineKind::Event;
                    let all_day = date.len() == 10;
                    let day_of = |ts: i64| {
                        if all_day {
                            ts.div_euclid(DAY)
                        } else {
                            local_day(ts)
                        }
                    };
                    let end = d.end_date.as_deref().filter(|_| event);
                    let end = end.and_then(parse_iso_unix).unwrap_or(start).max(start);
                    let first_day = day_of(start);
                    let last_day = day_of(end.max(start + 1) - 1);
                    if last_day < from || first_day > to {
                        continue;
                    }
                    let (submitted, score) = self.deadline_status(course, d);
                    let done = submitted == Some(true) || score.is_some();
                    let late = !done && submitted == Some(false) && start < now;
                    items.push(Item {
                        title: d.title.clone(),
                        detail: self.courses[pos].title().to_owned(),
                        first_day,
                        last_day,
                        all_day,
                        start,
                        end,
                        color: if late { p.red } else { p.accent },
                        done,
                        course: Some(course),
                        source: Source::Work(course, Arc::new(d.clone())),
                    });
                }
                (y, m) = super::courses::add_months(y, m, 1);
            }
        }
        for calendar in self.calendars.saved.list.iter().filter(|c| !c.hidden) {
            let color = calendar_color(calendar.color);
            for event in calendar.events.iter() {
                if event.last_day < from || event.first_day > to {
                    continue;
                }
                let place = event.place.lines().next().unwrap_or_default();
                items.push(Item {
                    title: event.title.clone(),
                    detail: if place.is_empty() {
                        calendar.name.clone()
                    } else {
                        place.to_owned()
                    },
                    first_day: event.first_day,
                    last_day: event.last_day,
                    all_day: event.all_day,
                    start: event.start,
                    end: event.end,
                    color,
                    done: false,
                    course: self.course_named_in(&event.title),
                    source: Source::Event(calendar.id, Arc::clone(event)),
                });
            }
        }
        items.sort_by(|a, b| (!a.all_day, a.start, &a.title).cmp(&(!b.all_day, b.start, &b.title)));
        items
    }

    pub(crate) fn calendar_view(&self, is_mobile: bool, [viewport_w, viewport_h]: [f32; 2]) -> El {
        let today = local_day(now_unix_secs());
        let day = self.calendar_day(today);
        let week = self.calendars.saved.week;
        let (y, m, _) = civil(day);
        let first = days_from_civil(i64::from(y), i64::from(m), 1);
        let (from, to) = if week {
            (monday(day), monday(day) + 6)
        } else {
            let (ny, nm) = super::courses::add_months(y, m, 1);
            let last = days_from_civil(i64::from(ny), i64::from(nm), 1) - 1;
            (monday(first), monday(last) + 6)
        };
        let items = self.calendar_items(from, to);
        let wide = !is_mobile && viewport_w >= 960.0;

        let title = if listed_week(is_mobile, week) {
            let ((_, m1, d1), (_, m2, d2)) = (civil(from), civil(to));
            let short = |m| &month_name(m)[..3];
            if m1 == m2 {
                format!("{d1} to {d2} {}", short(m1))
            } else {
                format!("{d1} {} to {d2} {}", short(m1), short(m2))
            }
        } else if week {
            let ((_, m1, d1), (y2, m2, d2)) = (civil(from), civil(to));
            let short = |m| &month_name(m)[..3];
            if m1 == m2 {
                format!("{d1} to {d2} {} {y2}", month_name(m1))
            } else {
                format!("{d1} {} to {d2} {} {y2}", short(m1), short(m2))
            }
        } else {
            format!("{} {y}", month_name(m))
        };
        let (back, on) = if week {
            ("Previous week", "Next week")
        } else {
            ("Previous month", "Next month")
        };
        let mut steps = row()
            .items_center()
            .gap(2.0)
            .shrink_by(0.0)
            .child(
                icon_button("cal/prev", "chevron-left", back)
                    .on_press(|s: &mut RustZone| s.step_calendar(-1)),
            )
            .child(
                icon_button("cal/next", "chevron", on)
                    .on_press(|s: &mut RustZone| s.step_calendar(1)),
            );
        if self.calendars.day.is_some_and(|day| day != today) {
            steps = steps.child(
                button("cal/today", "Today").on_press(|s: &mut RustZone| s.calendars.day = None),
            );
        }
        let mode = |key: &str, glyph, label, value: bool| {
            segmented_item(key, glyph, label, week == value).on_press(move |s: &mut RustZone| {
                s.calendars.saved.week = value;
                s.save_calendars();
            })
        };
        let modes = segmented_track(
            "cal/modes",
            vec![
                mode("cal/month", "calendar-month", "Month", false),
                mode("cal/week", "calendar-week", "Week", true),
            ],
        )
        .w(if is_mobile { 188.0 } else { 208.0 })
        .shrink_by(if is_mobile { 1.0 } else { 0.0 })
        .min_w(0.0);
        let import = if is_mobile {
            icon_button("cal/import", "calendar-add", "Import a calendar")
        } else {
            button_icon("cal/import", "calendar-add", "Import")
        }
        .shrink_by(0.0)
        .on_press(|s: &mut RustZone| s.open_calendar_dialog());
        let header = if is_mobile {
            col()
                .w_full()
                .gap(10.0)
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .child(page_title(&title).min_w(0.0))
                        .child(steps),
                )
                .child(
                    row()
                        .w_full()
                        .items_center()
                        .justify_between()
                        .gap(8.0)
                        .child(modes)
                        .child(import),
                )
        } else {
            row()
                .w_full()
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    row()
                        .min_w(0.0)
                        .items_center()
                        .gap(10.0)
                        .child(steps)
                        .child(page_title(&title)),
                )
                .child(
                    row()
                        .items_center()
                        .gap(10.0)
                        .shrink_by(0.0)
                        .child(modes)
                        .child(import),
                )
        };

        // A phone is too narrow for seven columns of events, so its week is a list.
        let listed = listed_week(is_mobile, week);
        let main = if listed {
            let days = (from..=to).map(|d| self.calendar_day_card(d, today, &items));
            col().w_full().gap(12.0).children(days)
        } else if week {
            week_grid(self, from, day, today, &items)
        } else {
            {
                // As tall as the window allows, past the bar above and the page's own heading.
                let weeks = ((to + 1 - from) / 7) as f32;
                let cell = ((viewport_h - 176.0) / weeks).clamp(108.0, 260.0);
                let cell = if is_mobile { 48.0 } else { cell.floor() };
                month_grid(self, [from, to], m, day, today, &items, (is_mobile, cell))
            }
        };
        let mut side = col().w_full().gap(CARD_GAP);
        if !listed {
            side = side.child(self.calendar_day_card(day, today, &items));
        }
        // With nothing imported there is nothing to choose between, and the button above imports.
        if !self.calendars.saved.list.is_empty() || self.calendars.saved.hide_work {
            side = side.child(self.calendar_list());
        }
        let body = if wide {
            row()
                .w_full()
                .items_start()
                .gap(CARD_GAP)
                .child(main.grow(1.0).min_w(0.0))
                .child(side.w(300.0).shrink_by(0.0))
        } else {
            col().w_full().gap(CARD_GAP).child(main).child(side)
        };

        self.attach_pull_to_refresh(
            col()
                .key("scroll/calendar")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(scroll_spec())
                .scroll_edge_fade(20.0)
                .scroll_margin(24.0)
                .child(
                    col()
                        .w_full()
                        .px(if is_mobile { 14.0 } else { 32.0 })
                        .pt(PAGE_TOP)
                        .pb(if is_mobile { 104.0 } else { 24.0 })
                        .gap(if is_mobile { 12.0 } else { 18.0 })
                        .child(header)
                        .child(body),
                ),
        )
    }

    pub(crate) fn course_named_in(&self, title: &str) -> Option<u64> {
        course_named(&self.courses, title)
    }

    /// The module's picture, darkened so that words can go over it.
    fn calendar_cover(&self, item: &Item) -> Option<El> {
        let path = self.images.get(&item.course?)?;
        let image = self.cached_image(path).filter(|i| i.size().is_some())?;
        let layer = || el().absolute(0.0, 0.0).w_full().h_full();
        Some(
            layer()
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
                .child(layer().fill(Color::BLACK.alpha(0.62))),
        )
    }

    /// What starts a row: the module's picture, or when it is.
    fn calendar_lead(&self, item: &Item, day: i64) -> El {
        let p = palette();
        const W: f32 = 52.0;
        const H: f32 = 44.0;
        let Some(course) = item.course else {
            let words = |label: String, size: f32| {
                text(label)
                    .font(font_ui(size, 700.0))
                    .color(rgb(item.color))
            };
            return el()
                .size(W, H)
                .shrink_by(0.0)
                .center()
                .radius(r_md())
                .continuous_corners()
                .fill(tint(item.color, 0x26))
                .child(if item.all_day || item.first_day != day {
                    words(format!("{}", civil(day).2), 17.0)
                } else {
                    words(clock(item.start), 13.0)
                });
        };
        let thumb = self.course_thumb(course, W, H);
        if !item.done {
            return thumb;
        }
        el().size(W, H).shrink_by(0.0).child(thumb).child(
            el().absolute(W - 15.0, H - 15.0)
                .size(20.0, 20.0)
                .center()
                .radius(10.0)
                .fill(rgb(p.green))
                .border(2.0, rgb(p.panel))
                .label("Done")
                .child(icon("send", 10.0, contrast_text(p.green))),
        )
    }

    /// The one thing a row still has to say: its picture shows the module, its badge that the
    /// work is in, and its tile when it starts.
    fn calendar_note(&self, item: &Item, day: i64) -> Option<String> {
        let pictured = item.course.is_some_and(|id| self.images.contains_key(&id));
        match &item.source {
            Source::Work(..) => match (item.done, pictured) {
                (true, true) => None,
                (true, false) => Some(item.detail.clone()),
                (false, true) => Some(item.when(day)),
                (false, false) => Some(format!("{}, {}", item.when(day), item.detail)),
            },
            Source::Event(_, event) => {
                let place = event.place.lines().next().filter(|place| !place.is_empty());
                // A tile already shows the start.
                let when = if item.all_day || (item.course.is_none() && item.first_day == day) {
                    None
                } else if item.first_day == day {
                    Some(clock(item.start))
                } else {
                    Some(item.when(day))
                };
                match (when, place) {
                    (Some(when), Some(place)) => Some(format!("{when}, {place}")),
                    (when, place) => when.or(place.map(str::to_owned)),
                }
            }
        }
    }

    /// Everything on one day.
    fn calendar_day_card(&self, day: i64, today: i64, items: &[Item]) -> El {
        let p = palette();
        let label = match day - today {
            0 => "Today".to_owned(),
            1 => "Tomorrow".to_owned(),
            _ => {
                let (_, m, d) = civil(day);
                format!("{} {d} {}", &weekday(day)[..3], month_name(m))
            }
        };
        let on_day = items
            .iter()
            .filter(|item| (item.first_day..=item.last_day).contains(&day));
        let mut rows: Vec<El> = on_day
            .enumerate()
            .map(|(ix, item)| {
                let fade = if item.done { 0.6 } else { 1.0 };
                item.actions(motion::interactive(
                    row()
                        .key(format!("cal/row/{day}/{ix}"))
                        .focusable(true)
                        .w_full()
                        .px(8.0)
                        .py(6.0)
                        .items_center()
                        .help(format!(
                            "{}\n{}\n{}",
                            item.title,
                            item.summary(day),
                            item.detail
                        ))
                        .gap(10.0)
                        .radius(r_sm())
                        .continuous_corners()
                        .hover_fill(rgb(p.raised)),
                ))
                .child(self.calendar_lead(item, day).opacity(fade))
                .child(
                    col()
                        .grow(1.0)
                        .min_w(0.0)
                        .gap(3.0)
                        .opacity(fade)
                        .child(
                            text(item.title.clone())
                                .font(font_ui(13.0, 550.0))
                                .color(rgb(p.foreground))
                                .w_full()
                                .wrap()
                                .max_lines(2),
                        )
                        .children(self.calendar_note(item, day).map(|note| {
                            text(note)
                                .font(font_ui(12.0, 450.0))
                                .color(tint(p.foreground, 0xa0))
                                .w_full()
                                .truncate()
                        })),
                )
            })
            .collect();
        if rows.is_empty() {
            rows.push(caption("Nothing on").px(8.0).py(4.0));
        }
        section_card(heading(&label), rows)
    }

    /// The calendars shown, with a switch for each.
    fn calendar_list(&self) -> El {
        let p = palette();
        let hidden = self.calendars.saved.hide_work;
        let eye = |key: String, hidden: bool, name: &str| {
            let (glyph, verb) = if hidden {
                ("eye-off", "Show")
            } else {
                ("eye", "Hide")
            };
            quiet_icon_button(key, glyph, &format!("{verb} {name}"))
        };
        let line = |key: String| {
            row()
                .key(key)
                .w_full()
                .min_h(38.0)
                .pl(8.0)
                .items_center()
                .gap(10.0)
                .radius(r_sm())
                .continuous_corners()
        };
        let name = |label: &str, hidden: bool| {
            text(label)
                .font(font_ui(13.0, 500.0))
                .color(tint(p.foreground, if hidden { 0x70 } else { 0xff }))
                .truncate()
        };
        let mut rows = vec![
            line("cal/source/work".into())
                .child(swatch(p.accent, hidden))
                .child(name("LearningZone", hidden).grow(1.0).min_w(0.0))
                .child(
                    eye("cal/hide-work".into(), hidden, "LearningZone").on_press(
                        |s: &mut RustZone| {
                            s.calendars.saved.hide_work = !s.calendars.saved.hide_work;
                            s.save_calendars();
                        },
                    ),
                ),
        ];
        for calendar in &self.calendars.saved.list {
            let Imported {
                id, color, hidden, ..
            } = *calendar;
            let mut entry = line(format!("cal/source/{id}"))
                .hover_fill(tint(p.foreground, 0x0a))
                .has_popup(rune::HasPopup::Menu)
                .on_secondary_press_local(crate::context_menu::calendar_handler(id))
                .child(
                    swatch(calendar_color(color), hidden)
                        .key(format!("cal/color/{id}"))
                        .role("button")
                        .cursor(Cursor::Pointer)
                        .label("Change colour")
                        .help("Change colour")
                        .on_press(move |s: &mut RustZone| s.recolor_calendar(id)),
                );
            if self.calendars.renaming == Some(id) {
                entry = entry
                    .child(
                        text_input(&self.calendars.name_edit, font_ui(13.0, 500.0))
                            .key("cal/rename")
                            .label("Calendar name")
                            .single_line()
                            .grow(1.0)
                            .min_w(0.0)
                            .color(rgb(p.foreground))
                            .on_edit(|s: &mut RustZone| &mut s.calendars.name_edit)
                            .on_submit(|s: &mut RustZone, tx: &mut rune::Tx| {
                                s.finish_renaming_calendar();
                                tx.blur();
                            }),
                    )
                    .child(
                        quiet_icon_button("cal/rename-save", "save", "Save name")
                            .on_press(|s: &mut RustZone| s.finish_renaming_calendar()),
                    );
            } else {
                let mut words = col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(name(&calendar.name, hidden).w_full());
                if calendar.failed {
                    let why = if calendar.link.is_some() {
                        "Could not update"
                    } else {
                        "Could not read"
                    };
                    words = words.child(
                        text(why)
                            .font(font_ui(11.0, 500.0))
                            .color(rgb(p.yellow))
                            .truncate(),
                    );
                }
                entry = entry.child(words).child(
                    eye(format!("cal/hide/{id}"), hidden, &calendar.name)
                        .on_press(move |s: &mut RustZone| s.toggle_calendar(id)),
                );
            }
            rows.push(entry);
        }
        let mut title = heading("Calendars");
        if self.calendars.saved.list.iter().any(|c| c.link.is_some()) {
            title = title.child(if self.calendars_checking() {
                el().size(30.0, 30.0)
                    .center()
                    .label("Updating calendars")
                    .child(
                        icon("loader", 15.0, rgb(p.accent))
                            .animate_if_enabled(rune::LoopSpec::rotation(0.85)),
                    )
            } else {
                quiet_icon_button("cal/refresh", "refresh", "Update calendars")
                    .on_press(|s: &mut RustZone| s.refresh_calendars(true))
            });
        }
        section_card(title, rows)
    }

    pub(crate) fn calendar_dialog(&self) -> El {
        let p = palette();
        let c = &self.calendars;
        let add: El = if c.adding {
            el().size(64.0, 32.0)
                .shrink_by(0.0)
                .center()
                .label("Adding calendar")
                .child(
                    icon("loader", 17.0, rgb(p.accent))
                        .animate_if_enabled(rune::LoopSpec::rotation(0.85)),
                )
        } else {
            button_accent("cal/add-link", "Add")
                .shrink_by(0.0)
                .on_press(|s: &mut RustZone| s.add_calendar_link())
        };
        let mut content = col().w_full().padding(20.0).gap(14.0).child(
            row()
                .w_full()
                .items_center()
                .gap(10.0)
                .child(
                    row()
                        .grow(1.0)
                        .min_w(0.0)
                        .px(12.0)
                        .py(9.0)
                        .items_center()
                        .gap(9.0)
                        .radius(r_md())
                        .fill(rgb(p.background))
                        .border(1.0, divider_color())
                        .child(icon("link", 14.0, rgb(p.muted)))
                        .child(
                            text_input(&c.link_edit, font_ui(13.0, 400.0))
                                .key("cal/link")
                                .label("Calendar link")
                                .single_line()
                                .grow(1.0)
                                .min_w(0.0)
                                .color(rgb(p.foreground))
                                .placeholder("Paste a calendar link", rgb(p.muted))
                                .on_edit(|s: &mut RustZone| &mut s.calendars.link_edit)
                                .on_submit(|s: &mut RustZone, _: &mut rune::Tx| {
                                    s.add_calendar_link()
                                }),
                        ),
                )
                .child(add),
        );
        if let Some(error) = &c.error {
            content = content.child(
                text(error.as_str())
                    .font(font_ui(12.5, 500.0))
                    .color(rgb(p.red))
                    .w_full()
                    .wrap(),
            );
        }
        let mut sources = row().w_full().flex_wrap().items_center().gap(8.0);
        for (ix, (name, ..)) in LINK_HELP.iter().enumerate() {
            let open = c.help == Some(ix);
            sources = sources.child(
                button(format!("cal/help/{ix}"), *name)
                    .help(format!("Find your {name} link"))
                    .border(
                        1.0,
                        if open {
                            rgb(p.accent)
                        } else {
                            Color::TRANSPARENT
                        },
                    )
                    .on_press(move |s: &mut RustZone| {
                        s.calendars.help = (s.calendars.help != Some(ix)).then_some(ix)
                    }),
            );
        }
        content = content.child(
            sources.child(el().grow(1.0)).child(
                button_icon("cal/add-file", "folder_open", "File")
                    .help("Choose an .ics file")
                    .on_press_tx(|s: &mut RustZone, tx| s.pick_calendar_file(tx)),
            ),
        );
        if let Some((name, steps, page)) = c.help.and_then(|ix| LINK_HELP.get(ix)) {
            content = content.child(
                row()
                    .w_full()
                    .items_center()
                    .gap(10.0)
                    .child(
                        text(*steps)
                            .font(font_ui(12.5, 450.0))
                            .color(tint(p.foreground, 0xb8))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap(),
                    )
                    .child(
                        icon_button("cal/help-open", "external", &format!("Open {name}"))
                            .shrink_by(0.0)
                            .on_press(move |s: &mut RustZone| s.open_url(page)),
                    ),
            );
        }
        let card = dialog_card(
            "modal/calendar-card",
            "Import a calendar",
            "cal/close",
            |s| s.calendars.dialog = false,
            content,
        );
        super::modals::modal_backdrop(
            "modal/calendar",
            |s: &mut RustZone| s.calendars.dialog = false,
            card,
        )
    }

    /// An imported event in full: what it is, over its module's picture, then when and where.
    pub(crate) fn calendar_event_modal(&self) -> El {
        let p = palette();
        let Some((id, event)) = &self.calendars.open else {
            return el();
        };
        let calendar = self.calendars.get(*id);
        let color = calendar.map_or(p.accent, |c| calendar_color(c.color));
        let secondary = tint(p.foreground, 0x99);
        let course = self.course_named_in(&event.title);

        let cover = course
            .and_then(|id| self.cached_image(self.images.get(&id)?))
            .filter(|image| image.size().is_some());
        let pictured = cover.is_some();
        // A picture isn't rounded by the card around it.
        let corners = [r_lg(), r_lg(), 0.0, 0.0];
        let layer = || {
            el().absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .corners(corners)
                .continuous_corners()
        };
        let banner = el()
            .w_full()
            .h(if pictured { 148.0 } else { 104.0 })
            .shrink_by(0.0)
            .fill(tint(color, 0x30))
            .children(cover.map(|image| {
                layer()
                    .clip_corners(corners)
                    .pixels_fit(image.pixels(), rune::SurfaceFit::Fill)
                    .child(layer().gradient(Color::BLACK.alpha(0.2), Color::BLACK.alpha(0.82)))
            }))
            .child(
                col()
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .justify_end()
                    .px(20.0)
                    .pb(16.0)
                    .child(
                        text(event.title.as_str())
                            .font(font_ui(20.0, 750.0))
                            .color(if pictured {
                                Color::WHITE
                            } else {
                                rgb(p.foreground)
                            })
                            .w_full()
                            .wrap()
                            .max_lines(2)
                            .help_when_truncated(event.title.clone()),
                    ),
            )
            .child(
                row()
                    .absolute(0.0, 0.0)
                    .w_full()
                    .padding(10.0)
                    .justify_end()
                    .child(
                        icon_button("cal/event-close", "close", "Close (Esc)")
                            .size(34.0, 34.0)
                            .radius(17.0)
                            .fill(rgb(p.panel).alpha(0.8))
                            .on_press(|s: &mut RustZone| s.calendars.open = None),
                    ),
            );

        let now = now_unix_secs();
        let (soon, live) = event_distance(event, now);
        let mut body = col().w_full().px(20.0).py(18.0).gap(16.0).child(
            row()
                .w_full()
                .items_center()
                .gap(10.0)
                .child(
                    text(event_date(event))
                        .font(font_ui(14.0, 600.0))
                        .color(rgb(p.foreground))
                        .grow(1.0)
                        .min_w(0.0),
                )
                .children(soon.map(|soon| {
                    crate::ui::pill(soon, if live { p.green } else { p.accent }).shrink_by(0.0)
                })),
        );
        let sessions = event_sessions(event);
        if !event.all_day {
            body = body.child(event_hours(event, &sessions, color, now));
        }

        let fact = |lead: El, words: &str| {
            row().min_w(0.0).items_center().gap(8.0).child(lead).child(
                text(words)
                    .font(font_ui(13.0, 500.0))
                    .color(rgb(p.foreground))
                    .min_w(0.0)
                    .wrap_anywhere()
                    .max_lines(3)
                    .selectable(true),
            )
        };
        let mut facts = row().w_full().flex_wrap().items_center().gap(18.0);
        if !event.place.is_empty() {
            facts = facts.child(fact(
                icon("place", 16.0, secondary).shrink_by(0.0),
                &event.place,
            ));
        }
        if let Some(calendar) = calendar {
            facts = facts.child(fact(swatch(color, false), &calendar.name));
        }
        body = body.child(facts);

        let notes = strip_html_plain(&event.notes);
        let notes = notes.trim();
        // The hours above already say what a list of sessions does.
        let folded = !sessions.is_empty() && !self.calendars.notes;
        if !notes.is_empty() && !folded {
            // An invitation can be very long.
            let short: String = notes.chars().take(4000).collect();
            body = body.child(
                col()
                    .key("scroll/calendar-event")
                    .w_full()
                    .max_h(220.0)
                    .scroll(scroll_spec())
                    .child(
                        text(short)
                            .font(font_ui(13.0, 400.0).lh(19.0))
                            .color(tint(p.foreground, 0xc0))
                            .w_full()
                            .wrap_anywhere()
                            .selectable(true),
                    ),
            );
        }
        let link = event_link(event).map(|link| {
            button_icon("cal/event-link", "external", "Open link")
                .help(link.clone())
                .on_press(move |s: &mut RustZone| s.open_url(&link))
        });
        let module = course
            .and_then(|id| self.courses.iter().find(|c| c.id == id))
            .cloned()
            .map(|course| {
                button_icon("cal/event-course", "book", "Open module").on_press(
                    move |s: &mut RustZone| {
                        s.calendars.open = None;
                        s.open_course(course.clone());
                    },
                )
            });
        let more = (folded && !notes.is_empty()).then(|| {
            button_icon("cal/event-notes", "file_text", "Notes")
                .on_press(|s: &mut RustZone| s.calendars.notes = true)
        });
        if link.is_some() || module.is_some() || more.is_some() {
            body = body.child(
                row()
                    .w_full()
                    .flex_wrap()
                    .gap(8.0)
                    .children(module)
                    .children(link)
                    .children(more),
            );
        }

        let (rim_top, rim_bot) = crate::ui::rim_colors();
        let card = col()
            .key("modal/calendar-event-card")
            .w_full()
            .max_w(440.0)
            .radius(r_lg())
            .continuous_corners()
            .clip_rounded(r_lg())
            .fill(rgb(p.panel))
            .border_gradient(1.0, rim_top, rim_bot)
            .box_shadow(modal_shadow())
            .transition(motion::modal_transition())
            .transition_motion(motion::pop(), motion::snappy())
            .child(banner)
            .child(body);
        super::modals::modal_backdrop(
            "modal/calendar-event",
            |s: &mut RustZone| s.calendars.open = None,
            card,
        )
    }
}

/// The days an event is on. Its hours are shown apart.
fn event_date(event: &ics::Event) -> String {
    if event.first_day == event.last_day {
        date_label(event.first_day)
    } else {
        format!(
            "{} to {}",
            date_label(event.first_day),
            date_label(event.last_day)
        )
    }
}

/// How far off an event is, and whether it's on now. Nothing once it's over.
fn event_distance(event: &ics::Event, now: i64) -> (Option<String>, bool) {
    if (event.start..event.end).contains(&now) {
        return (
            Some(if event.all_day { "Today" } else { "Now" }.into()),
            true,
        );
    }
    if event.start < now {
        return (None, false);
    }
    let label = match event.first_day - local_day(now) {
        ..=0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        days => format!("In {days} days"),
    };
    (Some(label), false)
}

fn span_label(seconds: i64) -> String {
    let minutes = seconds / 60;
    match (minutes / 60, minutes % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h {m}m"),
    }
}

/// From when to when, over a bar split into its sessions, filled as far as it has got.
fn event_hours(event: &ics::Event, sessions: &[(i64, i64)], color: u32, now: i64) -> El {
    let p = palette();
    let time = |ts| {
        text(clock(ts))
            .font(font_ui(22.0, 700.0))
            .shrink_by(0.0)
            .color(rgb(p.foreground))
    };
    if event.end <= event.start {
        return row().w_full().child(time(event.start));
    }
    let whole = [(event.start, event.end)];
    let parts = if sessions.is_empty() {
        &whole[..]
    } else {
        sessions
    };
    let mut bar = row().w_full().gap(4.0);
    for &(from, to) in parts {
        let done = ((now - from) as f32 / (to - from) as f32).clamp(0.0, 1.0);
        let mut block = el()
            .w_full()
            .h(8.0)
            .radius(4.0)
            .clip_rounded(4.0)
            .fill(tint(color, 0x80));
        if done > 0.0 && now < event.end {
            block = block.child(
                row()
                    .absolute(0.0, 0.0)
                    .w_full()
                    .h_full()
                    .child(el().grow(done).h_full().fill(rgb(color)))
                    .child(el().grow(1.0 - done)),
            );
        }
        bar = bar.child(
            col()
                .grow((to - from) as f32)
                .min_w(0.0)
                .gap(6.0)
                .help(format!("{} to {}", clock(from), clock(to)))
                .child(block)
                .children((!sessions.is_empty()).then(|| {
                    text(clock(from))
                        .font(font_ui(11.0, 500.0))
                        .color(tint(p.foreground, 0x99))
                })),
        );
    }
    col()
        .w_full()
        .gap(10.0)
        .child(
            row()
                .w_full()
                .items_center()
                .justify_between()
                .child(time(event.start))
                .child(
                    text(span_label(event.end - event.start))
                        .font(font_ui(13.0, 500.0))
                        .color(tint(p.foreground, 0x99)),
                )
                .child(time(event.end)),
        )
        .child(bar)
}

/// The sessions a class's notes split it into, as in "8:30-9:20 AM and 9:30-10:20 AM".
/// None unless they all fit within the event, one after another.
fn event_sessions(event: &ics::Event) -> Vec<(i64, i64)> {
    if event.all_day || event.end <= event.start || event.end - event.start >= DAY {
        return Vec::new();
    }
    let notes = strip_html_plain(&event.notes);
    let base = local_clock(event.start).rem_euclid(DAY) / 60;
    // Minutes into the event, for a time of day.
    let into = |minute: i64| (minute - base).rem_euclid(1440);
    let length = (event.end - event.start) / 60;
    let mut found: Vec<(i64, i64)> = Vec::new();
    let mut rest = notes.as_str();
    while let Some(at) = rest.find(|c: char| c.is_ascii_digit()) {
        rest = &rest[at..];
        let Some((from, to, after)) = time_range(rest) else {
            rest = rest.trim_start_matches(|c: char| c.is_ascii_digit() || c == ':');
            continue;
        };
        rest = after;
        let last = found.last().map_or(0, |s| s.1);
        // Without am or pm it could be either.
        let fit = from.iter().flatten().find_map(|&a| {
            let to = to.iter().flatten().map(|&b| into(b));
            let a = into(a);
            to.filter(|&b| last <= a && a < b && b <= length)
                .min()
                .map(|b| (a, b))
        });
        match fit {
            Some(session) => found.push(session),
            None => return Vec::new(),
        }
    }
    if found.len() < 2 || found.len() > 12 {
        return Vec::new();
    }
    let at = |minutes: i64| event.start + minutes * 60;
    found.into_iter().map(|(a, b)| (at(a), at(b))).collect()
}

/// The minutes of the day a written time can mean.
type Meanings = [Option<i64>; 2];

/// Reads "8:30-9:20 AM" from the start of `s`, and returns what follows it.
fn time_range(s: &str) -> Option<(Meanings, Meanings, &str)> {
    let (from, s) = time_of_day(s)?;
    let s = s.trim_start();
    let s = s
        .strip_prefix(['-', '\u{2013}', '\u{2014}'])
        .or_else(|| s.strip_prefix("to "))?;
    let (to, s) = time_of_day(s.trim_start())?;
    Some((from, to, s))
}

fn time_of_day(s: &str) -> Option<(Meanings, &str)> {
    let digits = s.bytes().take_while(u8::is_ascii_digit).count();
    let (hour, s) = s.split_at_checked(digits)?;
    let (minute, s) = s.strip_prefix(':')?.split_at_checked(2)?;
    let (hour, minute): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
    if hour > 23 || minute > 59 {
        return None;
    }
    let time = hour * 60 + minute;
    let word = s.trim_start();
    let half = word.get(..2).map(str::to_ascii_lowercase);
    let noon = hour % 12 * 60 + minute;
    Some(match half.as_deref() {
        Some("am") => ([Some(noon), None], &word[2..]),
        Some("pm") => ([Some(noon + 720), None], &word[2..]),
        _ => (
            [Some(time), (1..12).contains(&hour).then_some(time + 720)],
            s,
        ),
    })
}

fn heading(label: &str) -> El {
    row()
        .w_full()
        .min_h(34.0)
        .pl(8.0)
        .items_center()
        .justify_between()
        .child(
            text(label)
                .font(font_ui(16.0, 700.0))
                .color(rgb(palette().foreground))
                .min_w(0.0)
                .truncate(),
        )
}

fn swatch(color: u32, hidden: bool) -> El {
    el().size(12.0, 12.0)
        .shrink_by(0.0)
        .radius(4.0)
        .fill(if hidden {
            Color::TRANSPARENT
        } else {
            rgb(color)
        })
        .border(1.5, rgb(color))
}

fn dialog_card(key: &str, title: &str, close: &str, dismiss: fn(&mut RustZone), content: El) -> El {
    let p = palette();
    let (rim_top, rim_bot) = crate::ui::rim_colors();
    col()
        .key(key)
        .w_full()
        .max_w(500.0)
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(p.panel))
        .border_gradient(1.0, rim_top, rim_bot)
        .box_shadow(modal_shadow())
        .transition(motion::modal_transition())
        .transition_motion(motion::pop(), motion::snappy())
        .child(
            row()
                .w_full()
                .px(20.0)
                .py(14.0)
                .items_center()
                .justify_between()
                .gap(12.0)
                .child(
                    text(title)
                        .font(font_ui(15.5, 700.0))
                        .color(rgb(p.foreground))
                        .min_w(0.0)
                        .wrap()
                        .max_lines(3),
                )
                .child(
                    icon_button(close, "close", "Close (Esc)")
                        .shrink_by(0.0)
                        .on_press(dismiss),
                ),
        )
        .child(h_divider())
        .child(content)
}

/// A card that grids fill to its edges.
fn grid_card() -> El {
    col()
        .w_full()
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(palette().panel))
        .border(1.0, divider_color())
}

fn select_day(day: i64) -> impl Fn(&mut RustZone) {
    move |s| s.calendars.day = (day != local_day(now_unix_secs())).then_some(day)
}

/// One line for an event in a cell.
fn chip(app: &RustZone, key: String, item: &Item, day: i64, height: f32) -> El {
    let two = height > 30.0;
    let (node, color) = event_face(app, item, day, 5.0);
    let words = text(item.title.clone())
        .font(font_ui(11.0, 600.0).lh(14.0))
        .color(color)
        .w_full();
    node.key(key)
        .w_full()
        .min_w(0.0)
        .h(height)
        .shrink_by(0.0)
        .child(
            col()
                .w_full()
                .h_full()
                .px(6.0)
                .justify_center()
                .child(if two {
                    words.wrap_anywhere().max_lines(2)
                } else {
                    words.truncate()
                }),
        )
}

/// The surface an event is written on, and the colour to write in.
fn event_face(app: &RustZone, item: &Item, day: i64, radius: f32) -> (El, Color) {
    let fade = if item.done { 0.6 } else { 1.0 };
    let node = item.actions(
        el().radius(radius)
            .clip_rounded(radius)
            .opacity(fade)
            .help(format!(
                "{}\n{}\n{}",
                item.title,
                item.summary(day),
                item.detail
            )),
    );
    match app.calendar_cover(item) {
        Some(cover) => (node.hover_brightness(1.2).child(cover), Color::WHITE),
        None => (
            node.fill(tint(item.color, 0x38))
                .hover_fill(tint(item.color, 0x54)),
            rgb(palette().foreground),
        ),
    }
}

fn day_number(day: i64, today: i64, selected: bool, faint: bool) -> El {
    let p = palette();
    let is_today = day == today;
    el().size(24.0, 24.0)
        .shrink_by(0.0)
        .center()
        .radius(12.0)
        .fill(if is_today {
            rgb(p.accent)
        } else {
            Color::TRANSPARENT
        })
        .child(
            text(civil(day).2.to_string())
                .font(font_ui(
                    12.0,
                    if is_today || selected { 700.0 } else { 500.0 },
                ))
                .color(if is_today {
                    contrast_text(p.accent)
                } else {
                    tint(p.foreground, if faint { 0x60 } else { 0xe0 })
                }),
        )
}

fn month_grid(
    app: &RustZone,
    [from, to]: [i64; 2],
    month: u32,
    selected: i64,
    today: i64,
    items: &[Item],
    (compact, cell_h): (bool, f32),
) -> El {
    const SHOWN: usize = 3;
    // Titles get a second line where there is room for it.
    let chip_h = if cell_h >= 130.0 { 34.0 } else { 20.0 };
    let fits = (((cell_h - 34.0) / (chip_h + 3.0)) as usize).max(1);
    let p = palette();
    let mut names = row().w_full().h(30.0).items_center();
    for name in WEEKDAYS {
        names = names.child(
            el().grow(1.0).min_w(0.0).center().child(
                text(if compact { &name[..1] } else { &name[..3] })
                    .font(font_ui(11.0, 600.0))
                    .color(tint(p.foreground, 0x90)),
            ),
        );
    }
    let mut grid = grid_card().child(names);
    let weeks = (to + 1 - from) / 7;
    for week in 0..weeks {
        let mut line = row().w_full().items_stretch();
        for column in 0..7 {
            let day = from + week * 7 + column;
            let on_day: Vec<&Item> = items
                .iter()
                .filter(|item| (item.first_day..=item.last_day).contains(&day))
                .collect();
            let is_selected = day == selected;
            let outside = civil(day).1 != month;
            let radius = |corner: bool| if corner { r_lg() } else { 0.0 };
            let last = week + 1 == weeks;
            let mut cell = col()
                .key(format!("cal/day/{day}"))
                .role("button")
                .label(date_label(day))
                .grow(1.0)
                .min_w(0.0)
                .h(cell_h)
                .padding(if compact { 3.0 } else { 5.0 })
                .gap(3.0)
                .corners([
                    0.0,
                    0.0,
                    radius(last && column == 6),
                    radius(last && column == 0),
                ])
                .border_sides(
                    [1.0, 0.0, 0.0, if column > 0 { 1.0 } else { 0.0 }],
                    divider_subtle(),
                )
                .fill(if is_selected {
                    tint(p.accent, 0x16)
                } else {
                    Color::TRANSPARENT
                })
                .hover_fill(tint(
                    if is_selected { p.accent } else { p.foreground },
                    if is_selected { 0x20 } else { 0x08 },
                ))
                .cursor(Cursor::Pointer)
                .on_press(select_day(day));
            let number = day_number(day, today, is_selected, outside);
            if compact {
                let mut dots = row().h(6.0).gap(3.0).items_center().justify_center();
                let mut colors: Vec<u32> = Vec::new();
                for item in &on_day {
                    if !colors.contains(&item.color) && colors.len() < SHOWN {
                        colors.push(item.color);
                    }
                }
                for color in colors {
                    dots = dots.child(el().size(5.0, 5.0).radius(2.5).fill(rgb(color)));
                }
                cell = cell
                    .items_center()
                    .justify_center()
                    .child(number)
                    .child(dots);
            } else {
                cell = cell.child(number);
                // The count is shorter than an event, but still needs a line.
                let room = cell_h - 34.0 - 18.0;
                let shown = if on_day.len() > fits {
                    ((room / (chip_h + 3.0)) as usize).max(1)
                } else {
                    on_day.len()
                };
                for (ix, item) in on_day.iter().take(shown).enumerate() {
                    let line = chip(app, format!("cal/chip/{day}/{ix}"), item, day, chip_h);
                    cell = cell.child(if outside { line.opacity(0.5) } else { line });
                }
                if on_day.len() > shown {
                    cell = cell.child(
                        text(format!("{} more", on_day.len() - shown))
                            .font(font_ui(11.0, 600.0))
                            .color(tint(p.foreground, 0x98))
                            .px(5.0),
                    );
                }
            }
            line = line.child(cell);
        }
        grid = grid.child(line);
    }
    grid
}

fn week_grid(app: &RustZone, from: i64, selected: i64, today: i64, items: &[Item]) -> El {
    let p = palette();
    let on = |day: i64| {
        items
            .iter()
            .filter(move |item| (item.first_day..=item.last_day).contains(&day))
    };
    // The working day, and whatever else the week needs.
    let (mut first_hour, mut last_hour) = (8, 18);
    for day in from..from + 7 {
        for item in on(day).filter(|item| item.timed()) {
            let (start, end) = item.minutes(day);
            first_hour = first_hour.min(start / 60);
            last_hour = last_hour.max((end + 59) / 60);
        }
    }
    let height = (last_hour - first_hour) as f32 * HOUR_H;
    let y = |minute: i64| (minute - first_hour * 60) as f32 * HOUR_H / 60.0;

    let side = |column: i64| [0.0, 0.0, 0.0, if column >= 0 { 1.0 } else { 0.0 }];
    let mut heads = row().w_full().child(el().w(HOURS_W).shrink_by(0.0));
    let mut tops = row()
        .w_full()
        .items_stretch()
        .border_sides([0.0, 0.0, 1.0, 0.0], divider_color())
        .child(el().w(HOURS_W).shrink_by(0.0));
    let mut hours = col().w(HOURS_W).h(height).shrink_by(0.0);
    for hour in first_hour..last_hour {
        hours = hours.child(
            row().w_full().h(HOUR_H).justify_end().px(7.0).child(
                text(format!("{hour:02}:00"))
                    .font(font_ui(10.5, 500.0))
                    .color(tint(p.foreground, 0x80)),
            ),
        );
    }
    let mut columns = row().w_full().h(height).child(hours);
    for column in 0..7 {
        let day = from + column;
        heads =
            heads.child(
                motion::interactive(
                    row()
                        .key(format!("cal/day/{day}"))
                        .role("button")
                        .label(date_label(day))
                        .grow(1.0)
                        .min_w(0.0)
                        .h(44.0)
                        .center()
                        .gap(4.0)
                        .radius(r_sm())
                        .cursor(Cursor::Pointer)
                        .hover_fill(tint(p.foreground, 0x0a))
                        .on_press(select_day(day)),
                )
                .child(text(&weekday(day)[..3]).font(font_ui(11.5, 600.0)).color(
                    if day == selected {
                        rgb(p.accent)
                    } else {
                        tint(p.foreground, 0x98)
                    },
                ))
                .child(day_number(day, today, day == selected, false)),
            );
        let mut top = col()
            .grow(1.0)
            .min_w(0.0)
            .min_h(8.0)
            .px(3.0)
            .pb(5.0)
            .gap(3.0);
        for (ix, item) in on(day).filter(|item| !item.timed()).enumerate() {
            top = top.child(chip(app, format!("cal/top/{day}/{ix}"), item, day, 34.0));
        }
        tops = tops.child(top);

        let timed: Vec<&Item> = on(day).filter(|item| item.timed()).collect();
        let mut timed: Vec<(&Item, (i64, i64))> =
            timed.into_iter().map(|i| (i, i.minutes(day))).collect();
        timed.sort_by_key(|(_, (start, end))| (*start, -end));
        let spans: Vec<(i64, i64)> = timed.iter().map(|(_, span)| *span).collect();
        let mut area = el()
            .grow(1.0)
            .min_w(0.0)
            .h(height)
            .border_sides(side(column), divider_subtle())
            .fill(if day == today {
                tint(p.accent, 0x0a)
            } else {
                Color::TRANSPARENT
            });
        for hour in 1..last_hour - first_hour {
            area = area.child(
                el().absolute(0.0, hour as f32 * HOUR_H)
                    .w_full()
                    .h(1.0)
                    .fill(divider_subtle()),
            );
        }
        for (lanes, start, end) in lanes(&spans) {
            let mut group = row()
                .absolute(0.0, y(start))
                .w_full()
                .h(y(end) - y(start))
                .px(2.0)
                .gap(2.0);
            for lane in lanes {
                let mut stack = col().grow(1.0).min_w(0.0);
                let mut at = start;
                for ix in lane {
                    let (item, (from, to)) = timed[ix];
                    if from > at {
                        stack = stack.child(el().h(y(from) - y(at)).shrink_by(0.0));
                    }
                    at = to;
                    stack = stack.child(
                        el().w_full()
                            .h(y(to) - y(from))
                            .shrink_by(0.0)
                            .pb(1.0)
                            .child(
                                el().w_full()
                                    .h_full()
                                    .radius(6.0)
                                    // Keeps the hour lines from showing through.
                                    .fill(rgb(p.panel))
                                    .child(block(
                                        app,
                                        format!("cal/block/{day}/{ix}"),
                                        item,
                                        day,
                                        to - from,
                                    )),
                            ),
                    );
                }
                group = group.child(stack);
            }
            area = area.child(group);
        }
        if day == today {
            let minute = (local_clock(now_unix_secs()) - day * DAY) / 60;
            if (first_hour * 60..last_hour * 60).contains(&minute) {
                area = area.child(
                    el().absolute(0.0, y(minute) - 1.0)
                        .w_full()
                        .h(2.0)
                        .radius(1.0)
                        .fill(rgb(p.red)),
                );
            }
        }
        columns = columns.child(area);
    }
    grid_card()
        .child(heads.px(1.0))
        .child(tops)
        .child(columns.mb(6.0).mt(6.0))
}

/// An event in the week, as tall as it is long.
fn block(app: &RustZone, key: String, item: &Item, day: i64, minutes: i64) -> El {
    let (node, color) = event_face(app, item, day, 6.0);
    let lines = ((minutes as f32 * HOUR_H / 60.0 - 6.0) / 14.0) as usize;
    let mut words = col().grow(1.0).min_w(0.0).child(
        text(item.title.clone())
            .font(font_ui(11.0, 600.0).lh(14.0))
            .color(color)
            .w_full()
            .wrap_anywhere()
            .max_lines(lines.saturating_sub(2).clamp(1, 3)),
    );
    // Its height says how long it is.
    let starts = if item.first_day == day {
        clock(item.start)
    } else {
        item.when(day)
    };
    for (line, needed) in [(starts, 2), (item.detail.clone(), 3)] {
        if lines >= needed {
            words = words.child(
                text(line)
                    .font(font_ui(10.5, 400.0).lh(14.0))
                    .color(color.alpha(0.72))
                    .w_full()
                    .truncate(),
            );
        }
    }
    node.key(key).w_full().h_full().child(
        row()
            .w_full()
            .h_full()
            .px(5.0)
            .py(if lines > 1 { 3.0 } else { 1.0 })
            .child(words),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_that_began_last_month_are_still_on() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, _| {
            s.courses.truncate(1);
            s.courses[0].id = 101;
            let mut d = s.deadlines_cache[&101][0].clone();
            d.kind = DeadlineKind::Event;
            d.title = "Placement".into();
            d.due_date = Some("2027-01-20T12:00:00.000Z".into());
            d.end_date = Some("2027-02-10T12:00:00.000Z".into());
            s.deadlines_cache.insert(101, vec![d]);
            s.bump_data_rev();
            let from = days_from_civil(2027, 2, 1);
            let on = |from, to| s.calendar_items(from, to).len();
            assert_eq!(on(from, from + 6), 1);
            assert_eq!(on(from + 14, from + 20), 0);
        });
    }

    #[test]
    fn sessions_are_read_from_notes_only_when_they_fit() {
        let midnight = crate::api::local_to_unix(20_000 * DAY);
        let read = |from: i64, to: i64, notes: &str| {
            let event = ics::Event {
                title: String::new(),
                place: String::new(),
                notes: notes.into(),
                link: String::new(),
                all_day: false,
                start: midnight + from * 60,
                end: midnight + to * 60,
                first_day: 20_000,
                last_day: 20_000,
            };
            event_sessions(&event)
                .into_iter()
                .map(|(a, b)| ((a - midnight) / 60, (b - midnight) / 60))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            read(
                510,
                740,
                "Block 2 (Room 3.1). Four sessions: 8:30-9:20 AM, 9:30-10:20 AM, 10:30-11:20 AM, 11:30-12:20 PM."
            ),
            [(510, 560), (570, 620), (630, 680), (690, 740)]
        );
        assert_eq!(
            read(780, 900, "1:00 \u{2013} 1:50 and 2:00 to 3:00 pm"),
            [(780, 830), (840, 900)]
        );
        for notes in [
            "",
            "8:30-9:20 AM",
            "Ratio 3:1, call 012 345",
            "8:30-9:20 AM, office hours 14:00-15:00",
            "9:30-10:20 AM, 8:30-9:20 AM",
            "8:3\u{e9}-9:20 99:99-10:00",
        ] {
            assert!(read(510, 740, notes).is_empty(), "{notes}");
        }
    }

    #[test]
    fn overlapping_events_sit_side_by_side() {
        let found = lanes(&[(540, 660), (600, 660), (660, 720), (700, 760)]);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].0, [vec![0], vec![1]]);
        assert_eq!(found[1].0, [vec![2], vec![3]]);
        // A free lane is used again.
        let found = lanes(&[(0, 100), (0, 50), (50, 90)]);
        assert_eq!(found[0].0, [vec![0], vec![1, 2]]);
    }

    #[test]
    fn links_come_from_the_event_or_its_text() {
        let mut event = ics::Event {
            notes: "Join <a href=\"https://example.com/meet?x=1\">here</a>.".into(),
            ..Default::default()
        };
        assert_eq!(event_link(&event).unwrap(), "https://example.com/meet?x=1");
        event.link = "https://example.com/event".into();
        assert_eq!(event_link(&event).unwrap(), "https://example.com/event");
        event.link = "file:///etc/passwd".into();
        event.notes.clear();
        assert_eq!(event_link(&event), None);
    }
}

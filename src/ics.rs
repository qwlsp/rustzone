//! Reads iCalendar (RFC 5545) files: the format Google, Outlook, Apple and timetables share.
//! Repeating events are written out one by one for a window of days around today.
use crate::api::{civil_from_days, days_from_civil, local_day, local_to_unix};
use std::collections::{HashMap, HashSet};

const DAY: i64 = 86_400;
/// Bounds the work a strange or hostile file can ask for.
const MAX_EVENTS: usize = 20_000;
const MAX_STEPS: usize = 1_000_000;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Event {
    pub title: String,
    pub place: String,
    pub notes: String,
    pub link: String,
    pub all_day: bool,
    /// Unix seconds. An event that lasts all day runs between local midnights.
    pub start: i64,
    pub end: i64,
    /// Local days since 1970, both included.
    pub first_day: i64,
    pub last_day: i64,
}

#[derive(Debug, Default)]
pub(crate) struct Calendar {
    pub name: Option<String>,
    pub events: Vec<Event>,
}

/// A date or time as written, before its zone is applied.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stamp {
    /// Seconds since 1970 on the clock of whoever wrote it.
    clock: i64,
    date_only: bool,
    utc: bool,
}

struct Prop {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Prop {
    fn param(&self, name: &str) -> Option<&str> {
        let found = self.params.iter().find(|(key, _)| key == name);
        found.map(|(_, value)| value.as_str())
    }
}

#[derive(Default)]
struct Component(Vec<Prop>);

impl Component {
    fn get(&self, name: &str) -> Option<&Prop> {
        self.0.iter().find(|p| p.name == name)
    }
    fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Prop> {
        self.0.iter().filter(move |p| p.name == name)
    }
    fn text(&self, name: &str) -> String {
        self.get(name)
            .map(|p| unescape(&p.value))
            .unwrap_or_default()
    }
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match (c, if c == '\\' { chars.next() } else { None }) {
            ('\\', Some('n' | 'N')) => out.push('\n'),
            ('\\', Some(next)) => out.push(next),
            ('\\', None) => {}
            _ => out.push(c),
        }
    }
    out.trim().to_owned()
}

fn prop(line: &str) -> Option<Prop> {
    // Quoted parameters may hold the characters that separate everything else.
    let mut quoted = false;
    let mut parts = Vec::new();
    let mut from = 0;
    let mut colon = None;
    for (ix, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' | ':' if !quoted => {
                parts.push(&line[from..ix]);
                from = ix + 1;
                if c == ':' {
                    colon = Some(ix);
                    break;
                }
            }
            _ => {}
        }
    }
    let value = line[colon? + 1..].to_owned();
    let mut parts = parts.into_iter();
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts
        .filter_map(|part| part.split_once('='))
        .map(|(key, value)| (key.to_ascii_uppercase(), value.trim_matches('"').to_owned()))
        .collect();
    Some(Prop {
        name,
        params,
        value,
    })
}

fn stamp(value: &str) -> Option<Stamp> {
    let value = value.trim();
    let number = |range: std::ops::Range<usize>| -> Option<i64> {
        let digits = value.get(range)?;
        digits
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| digits.parse().ok())?
    };
    let (y, m, d) = (number(0..4)?, number(4..6)?, number(6..8)?);
    if !(1..=12).contains(&m) || !(1..=days_in_month(y, m)).contains(&d) {
        return None;
    }
    let day = days_from_civil(y, m, d) * DAY;
    if value.len() == 8 {
        return Some(Stamp {
            clock: day,
            date_only: true,
            utc: false,
        });
    }
    let (h, min) = (number(9..11)?, number(11..13)?);
    let s = number(13..15).unwrap_or(0);
    (value.as_bytes()[8] == b'T' && h < 24 && min < 60 && s <= 60).then(|| Stamp {
        clock: day + h * 3600 + min * 60 + s.min(59),
        date_only: false,
        utc: value.ends_with(['Z', 'z']),
    })
}

/// `PT1H30M`, `P2D` or `P1W`, in seconds.
fn duration(value: &str) -> Option<i64> {
    let value = value.trim();
    let (sign, rest) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let mut total = 0i64;
    let mut number = 0i64;
    for c in rest.strip_prefix('P')?.chars() {
        let unit = match c {
            '0'..='9' => {
                number = number
                    .checked_mul(10)?
                    .checked_add(i64::from(c as u8 - b'0'))?;
                continue;
            }
            'T' => continue,
            'W' => 7 * DAY,
            'D' => DAY,
            'H' => 3600,
            'M' => 60,
            'S' => 1,
            _ => return None,
        };
        total = total.checked_add(number.checked_mul(unit)?)?;
        number = 0;
    }
    Some(sign * total)
}

#[derive(Clone, Copy, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

struct Rule {
    freq: Freq,
    interval: i64,
    count: Option<usize>,
    until: Option<Stamp>,
    /// Which one in the month or year, if it says, and the weekday from Monday.
    by_day: Vec<(i64, i64)>,
    by_month: Vec<i64>,
    by_month_day: Vec<i64>,
    by_set_pos: Vec<i64>,
    week_start: i64,
}

fn weekday_name(name: &str) -> Option<i64> {
    ["MO", "TU", "WE", "TH", "FR", "SA", "SU"]
        .iter()
        .position(|day| day.eq_ignore_ascii_case(name))
        .map(|ix| ix as i64)
}

/// Monday is 0. Day 0, in 1970, was a Thursday.
fn weekday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

fn days_in_month(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)
}

fn civil(day: i64) -> (i64, i64, i64) {
    let (y, m, d) = civil_from_days(day);
    (y, m as i64, d as i64)
}

impl Rule {
    /// `None` for rules within a day, which nothing in a calendar like this needs.
    fn parse(value: &str) -> Option<Self> {
        let fields: HashMap<String, &str> = value
            .split(';')
            .filter_map(|part| part.split_once('='))
            .map(|(key, value)| (key.trim().to_ascii_uppercase(), value.trim()))
            .collect();
        let numbers = |key: &str| -> Vec<i64> {
            let list = fields.get(key).copied().unwrap_or_default();
            list.split(',')
                .filter_map(|n| n.trim().parse().ok())
                .collect()
        };
        let by_day = fields.get("BYDAY").copied().unwrap_or_default();
        Some(Self {
            freq: match fields.get("FREQ")?.to_ascii_uppercase().as_str() {
                "DAILY" => Freq::Daily,
                "WEEKLY" => Freq::Weekly,
                "MONTHLY" => Freq::Monthly,
                "YEARLY" => Freq::Yearly,
                _ => return None,
            },
            interval: numbers("INTERVAL")
                .first()
                .map_or(1, |n| (*n).clamp(1, 10_000)),
            count: fields.get("COUNT").and_then(|n| n.parse().ok()),
            until: fields.get("UNTIL").and_then(|v| stamp(v)),
            by_day: by_day
                .split(',')
                .filter_map(|part| {
                    let part = part.trim();
                    let split = part.len().checked_sub(2)?;
                    let nth = part.get(..split)?;
                    let nth = if nth.is_empty() { 0 } else { nth.parse().ok()? };
                    Some((nth, weekday_name(part.get(split..)?)?))
                })
                .collect(),
            by_month: numbers("BYMONTH"),
            by_month_day: numbers("BYMONTHDAY"),
            by_set_pos: numbers("BYSETPOS"),
            week_start: fields
                .get("WKST")
                .and_then(|d| weekday_name(d))
                .unwrap_or(0),
        })
    }

    /// Days from `from` up to `to` (not included) that the weekday rules pick.
    fn weekdays_in(&self, from: i64, to: i64) -> Vec<i64> {
        let mut out = Vec::new();
        for &(nth, wanted) in &self.by_day {
            let first = from + (wanted - weekday(from)).rem_euclid(7);
            let all: Vec<i64> = (first..to).step_by(7).collect();
            match nth {
                0 => out.extend(all),
                1.. => out.extend(all.get(nth as usize - 1)),
                _ => out.extend(
                    all.len()
                        .checked_sub(nth.unsigned_abs() as usize)
                        .map(|ix| all[ix]),
                ),
            }
        }
        out
    }

    fn month(&self, y: i64, m: i64, start_day: i64) -> Vec<i64> {
        let first = days_from_civil(y, m, 1);
        let length = days_in_month(y, m);
        let pick = |d: i64| {
            let d = if d < 0 { length + 1 + d } else { d };
            (1..=length).contains(&d).then(|| first + d - 1)
        };
        if !self.by_month_day.is_empty() {
            let days = self.by_month_day.iter().filter_map(|&d| pick(d));
            days.filter(|&day| self.on_weekday(day)).collect()
        } else if !self.by_day.is_empty() {
            self.weekdays_in(first, first + length)
        } else {
            pick(start_day).into_iter().collect()
        }
    }

    fn on_weekday(&self, day: i64) -> bool {
        self.by_day.is_empty() || self.by_day.iter().any(|&(_, d)| d == weekday(day))
    }

    /// The days in the `n`th period after the one `start` is in, and the day it begins.
    fn period(&self, start: i64, n: i64) -> (i64, Vec<i64>) {
        let (y, m, d) = civil(start);
        let step = n * self.interval;
        let in_month =
            |day: &i64| self.by_month.is_empty() || self.by_month.contains(&civil(*day).1);
        let (begins, mut days) = match self.freq {
            Freq::Daily => {
                let day = start + step;
                let (y, m, d) = civil(day);
                let from_end = d - days_in_month(y, m) - 1;
                let listed = self.by_month_day.is_empty()
                    || self.by_month_day.iter().any(|&n| n == d || n == from_end);
                let keep = listed && self.on_weekday(day) && in_month(&day);
                (day, if keep { vec![day] } else { vec![] })
            }
            Freq::Weekly => {
                let monday = start - (weekday(start) - self.week_start).rem_euclid(7) + step * 7;
                let days = if self.by_day.is_empty() {
                    vec![start + step * 7]
                } else {
                    let offset = |d: i64| (d - self.week_start).rem_euclid(7);
                    self.by_day
                        .iter()
                        .map(|&(_, d)| monday + offset(d))
                        .collect()
                };
                (monday, days.into_iter().filter(in_month).collect())
            }
            Freq::Monthly => {
                let months = y * 12 + m - 1 + step;
                let (y, m) = (months.div_euclid(12), months.rem_euclid(12) + 1);
                let first = days_from_civil(y, m, 1);
                let days = self.month(y, m, d);
                (first, days.into_iter().filter(in_month).collect())
            }
            Freq::Yearly => {
                let y = y + step;
                let first = days_from_civil(y, 1, 1);
                let days = if !self.by_month.is_empty() {
                    let months = self.by_month.iter().filter(|m| (1..=12).contains(*m));
                    months.flat_map(|&m| self.month(y, m, d)).collect()
                } else if !self.by_day.is_empty() && self.by_month_day.is_empty() {
                    self.weekdays_in(first, days_from_civil(y + 1, 1, 1))
                } else {
                    self.month(y, m, d)
                };
                (first, days)
            }
        };
        days.sort_unstable();
        days.dedup();
        if !self.by_set_pos.is_empty() {
            let count = days.len() as i64;
            let picked = self.by_set_pos.iter().filter_map(|&n| {
                let ix = if n < 0 { count + n } else { n - 1 };
                days.get(usize::try_from(ix).ok()?).copied()
            });
            let mut picked: Vec<i64> = picked.collect();
            picked.sort_unstable();
            days = picked;
        }
        (begins, days)
    }
}

/// One of a zone's clocks: standard or summer time, and when it takes over.
struct Observance {
    onset: i64,
    from: i64,
    to: i64,
    rule: Option<Rule>,
}

impl Observance {
    /// The last time this clock took over, at or before `clock`.
    fn last_onset(&self, clock: i64) -> Option<i64> {
        if clock < self.onset {
            return None;
        }
        let Some(rule) = self.rule.as_ref().filter(|r| r.freq == Freq::Yearly) else {
            return Some(self.onset);
        };
        let (day, time) = (self.onset.div_euclid(DAY), self.onset.rem_euclid(DAY));
        let years = civil(clock.div_euclid(DAY)).0 - civil(day).0;
        let until = rule
            .until
            .map_or(i64::MAX, |u| u.clock + if u.utc { self.from } else { 0 });
        (0..=1)
            .filter_map(|back| {
                let days = rule.period(day, (years - back).max(0) / rule.interval).1;
                let onsets = days.into_iter().map(|d| d * DAY + time);
                onsets.filter(|&at| at <= clock && at <= until).max()
            })
            .max()
            .or(Some(self.onset))
    }
}

#[derive(Default)]
struct Zones(HashMap<String, Vec<Observance>>);

impl Zones {
    fn unix(&self, stamp: Stamp, zone: Option<&str>) -> i64 {
        if stamp.utc {
            return stamp.clock;
        }
        let Some(zone) = zone.filter(|_| !stamp.date_only) else {
            return local_to_unix(stamp.clock);
        };
        if let Some(clocks) = self.0.get(zone).filter(|clocks| !clocks.is_empty()) {
            let current = clocks
                .iter()
                .filter_map(|c| Some((c.last_onset(stamp.clock)?, c.to)))
                .max();
            let first = || clocks.iter().min_by_key(|c| c.onset).map(|c| c.from);
            let offset = current.map(|(_, to)| to).or_else(first).unwrap_or(0);
            return stamp.clock - offset;
        }
        if matches!(zone, "UTC" | "Etc/UTC" | "Z") {
            return stamp.clock;
        }
        // Files have to describe the zones they use. One that doesn't is most likely from here.
        local_to_unix(stamp.clock)
    }

    fn read(&self, prop: &Prop) -> Option<(Stamp, i64)> {
        let stamp = stamp(&prop.value)?;
        Some((stamp, self.unix(stamp, prop.param("TZID"))))
    }

    /// Every date in a list such as `EXDATE`.
    fn list(&self, prop: &Prop) -> Vec<(Stamp, i64)> {
        let zone = prop.param("TZID");
        let stamps = prop.value.split(',').filter_map(stamp);
        stamps.map(|s| (s, self.unix(s, zone))).collect()
    }
}

/// `+0100`, in seconds.
fn offset(value: &str) -> Option<i64> {
    let value = value.trim();
    let sign = if value.starts_with('-') { -1 } else { 1 };
    let digits = value.trim_start_matches(['+', '-']);
    let hours: i64 = digits.get(..2)?.parse().ok()?;
    let minutes: i64 = digits.get(2..4)?.parse().ok()?;
    Some(sign * (hours * 3600 + minutes * 60))
}

/// Reads a calendar, keeping what happens between the local days `from` and `to`.
pub(crate) fn parse(data: &[u8], from: i64, to: i64) -> Result<Calendar, &'static str> {
    // Long lines continue on the next, sometimes in the middle of a letter, so join them first.
    let mut joined = Vec::with_capacity(data.len());
    for line in data.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        match line.first() {
            Some(b' ' | b'\t') => joined.extend_from_slice(&line[1..]),
            _ => {
                joined.push(b'\n');
                joined.extend_from_slice(line);
            }
        }
    }
    let text = String::from_utf8_lossy(&joined);
    let mut calendar = Calendar::default();
    let mut zones = Zones::default();
    let mut events = Vec::new();
    let mut open: Vec<(String, Component)> = Vec::new();
    let mut clocks = Vec::new();
    let mut found = false;
    for line in text.lines() {
        let Some(prop) = prop(line.trim_start_matches('\u{feff}')) else {
            continue;
        };
        match prop.name.as_str() {
            "BEGIN" => {
                let name = prop.value.trim().to_ascii_uppercase();
                found |= name == "VCALENDAR";
                open.push((name, Component::default()));
            }
            "END" => {
                let Some((name, part)) = open.pop() else {
                    continue;
                };
                match name.as_str() {
                    "VEVENT" => events.push(part),
                    "STANDARD" | "DAYLIGHT" => {
                        let at = |name| part.get(name).and_then(|p| offset(&p.value));
                        if let (Some(onset), Some(to)) = (
                            part.get("DTSTART").and_then(|p| stamp(&p.value)),
                            at("TZOFFSETTO"),
                        ) {
                            clocks.push(Observance {
                                onset: onset.clock,
                                from: at("TZOFFSETFROM").unwrap_or(to),
                                to,
                                rule: part.get("RRULE").and_then(|p| Rule::parse(&p.value)),
                            });
                        }
                    }
                    "VTIMEZONE" => {
                        let id = part.get("TZID").map(|p| p.value.trim().to_owned());
                        zones
                            .0
                            .insert(id.unwrap_or_default(), std::mem::take(&mut clocks));
                    }
                    "VCALENDAR" => {
                        let name = part.text("X-WR-CALNAME");
                        calendar.name = calendar.name.or((!name.is_empty()).then_some(name));
                    }
                    _ => {}
                }
            }
            _ => {
                if let Some((_, part)) = open.last_mut() {
                    part.0.push(prop);
                }
            }
        }
    }
    if !found {
        return Err("That isn't a calendar");
    }
    // A changed occurrence is an event of its own, which replaces the one it names.
    let mut replaced: HashSet<(&str, i64)> = HashSet::new();
    for event in &events {
        if let Some((_, at)) = event.get("RECURRENCE-ID").and_then(|p| zones.read(p)) {
            replaced.insert((event.get("UID").map_or("", |p| p.value.as_str()), at));
        }
    }
    let mut steps = 0;
    for event in &events {
        let uid = event.get("UID").map_or("", |p| p.value.as_str());
        expand(
            event,
            &zones,
            [from, to],
            &mut steps,
            &mut calendar.events,
            |at| replaced.contains(&(uid, at)),
        );
    }
    calendar.events.sort_by(|a, b| {
        (a.first_day, !a.all_day, a.start, &a.title).cmp(&(
            b.first_day,
            !b.all_day,
            b.start,
            &b.title,
        ))
    });
    Ok(calendar)
}

fn expand(
    event: &Component,
    zones: &Zones,
    [from, to]: [i64; 2],
    steps: &mut usize,
    out: &mut Vec<Event>,
    replaced: impl Fn(i64) -> bool,
) {
    let cancelled = |p: &Prop| p.value.trim().eq_ignore_ascii_case("CANCELLED");
    if event.get("STATUS").is_some_and(cancelled) {
        return;
    }
    let Some(begins) = event.get("DTSTART") else {
        return;
    };
    let Some((start, start_unix)) = zones.read(begins) else {
        return;
    };
    let zone = begins.param("TZID");
    let lasts = if let Some((end, end_unix)) = event.get("DTEND").and_then(|p| zones.read(p)) {
        if start.date_only {
            end.clock - start.clock
        } else {
            end_unix - start_unix
        }
    } else if let Some(lasts) = event.get("DURATION").and_then(|p| duration(&p.value)) {
        lasts
    } else if start.date_only {
        DAY
    } else {
        0
    }
    // No real event is longer, and a made-up one shouldn't overflow the dates below.
    .clamp(0, 3660 * DAY);
    let title = event.text("SUMMARY");
    let template = Event {
        title: if title.is_empty() {
            "Busy".into()
        } else {
            title
        },
        place: event.text("LOCATION"),
        notes: event.text("DESCRIPTION"),
        link: event.text("URL"),
        all_day: start.date_only,
        ..Event::default()
    };
    let add = |clock: i64, unix: i64, out: &mut Vec<Event>| {
        let mut event = template.clone();
        if start.date_only {
            event.first_day = clock.div_euclid(DAY);
            // The end is the day after the last one.
            event.last_day = event.first_day + (lasts / DAY - 1).max(0);
        } else {
            (event.start, event.end) = (unix, unix.saturating_add(lasts));
            event.first_day = local_day(unix);
            // One that ends at midnight isn't on the next day.
            event.last_day = local_day(event.end.max(unix + 1) - 1);
        }
        if event.last_day >= from && event.first_day <= to && out.len() < MAX_EVENTS {
            if start.date_only {
                event.start = local_to_unix(event.first_day * DAY);
                event.end = local_to_unix((event.last_day + 1) * DAY);
            }
            out.push(event);
        }
    };
    if event.get("RECURRENCE-ID").is_some() {
        add(start.clock, start_unix, out);
        return;
    }
    let skipped: Vec<(Stamp, i64)> = event.all("EXDATE").flat_map(|p| zones.list(p)).collect();
    let skip = |clock: i64, unix: i64| {
        replaced(unix)
            || skipped.iter().any(|(stamp, at)| {
                *at == unix
                    || (stamp.date_only && stamp.clock.div_euclid(DAY) == clock.div_euclid(DAY))
            })
    };
    let mut seen = HashSet::new();
    let mut visit = |clock: i64, unix: i64, out: &mut Vec<Event>| {
        if seen.insert(unix) && !skip(clock, unix) {
            add(clock, unix, out);
        }
    };
    let rule = event.get("RRULE").and_then(|p| Rule::parse(&p.value));
    if let Some(rule) = rule {
        let (day, time) = (start.clock.div_euclid(DAY), start.clock.rem_euclid(DAY));
        let mut count = 0;
        'periods: for n in 0.. {
            *steps += 1;
            let (period, days) = rule.period(day, n);
            if period > to || *steps > MAX_STEPS {
                break;
            }
            for day in days.into_iter().filter(|&d| d >= day) {
                let clock = day * DAY + time;
                let at = Stamp { clock, ..start };
                let unix = zones.unix(at, zone);
                let over = rule.until.is_some_and(|until| {
                    if until.date_only {
                        day > until.clock.div_euclid(DAY)
                    } else if until.utc && !start.date_only {
                        unix > until.clock
                    } else {
                        clock > until.clock
                    }
                });
                if over || rule.count.is_some_and(|limit| count >= limit) {
                    break 'periods;
                }
                count += 1;
                visit(clock, unix, out);
            }
        }
    } else {
        visit(start.clock, start_unix, out);
    }
    for (stamp, unix) in event.all("RDATE").flat_map(|p| zones.list(p)) {
        visit(stamp.clock, unix, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absurd_lengths_are_cut_short() {
        for start in ["DTSTART:20270105T100000Z", "DTSTART;VALUE=DATE:20270105"] {
            let text = format!(
                "BEGIN:VCALENDAR\nBEGIN:VEVENT\nUID:a\n{start}\nDURATION:P99999999999999D\nEND:VEVENT\nEND:VCALENDAR\n"
            );
            let day = days_from_civil(2027, 1, 5);
            let events = parse(text.as_bytes(), day, day + 1).unwrap().events;
            assert_eq!(events.len(), 1);
            assert!(events[0].end > events[0].start && events[0].last_day < day + 3700);
        }
    }

    fn read(body: &str) -> Vec<Event> {
        let text = format!("BEGIN:VCALENDAR\r\n{body}\r\nEND:VCALENDAR\r\n");
        let from = days_from_civil(2026, 1, 1);
        let to = days_from_civil(2027, 12, 31);
        parse(text.as_bytes(), from, to).unwrap().events
    }

    fn event(body: &str) -> Vec<Event> {
        read(&format!(
            "BEGIN:VEVENT\nUID:a\nSUMMARY:x\n{body}\nEND:VEVENT"
        ))
    }

    /// Month and day of each, as all-day events don't depend on the computer's zone.
    fn dates(rule: &str) -> Vec<(i64, i64)> {
        let days = event(&format!("DTSTART;VALUE=DATE:20260105\n{rule}"));
        days.iter()
            .map(|e| civil(e.first_day))
            .map(|(_, m, d)| (m, d))
            .collect()
    }

    const LONDON: &str = "BEGIN:VTIMEZONE\nTZID:Europe/London\nBEGIN:DAYLIGHT\nTZOFFSETFROM:+0000\nTZOFFSETTO:+0100\nDTSTART:19700329T010000\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\nEND:DAYLIGHT\nBEGIN:STANDARD\nTZOFFSETFROM:+0100\nTZOFFSETTO:+0000\nDTSTART:19701025T020000\nRRULE:FREQ=YEARLY;BYMONTH=10;BYDAY=-1SU\nEND:STANDARD\nEND:VTIMEZONE\n";

    fn unix(iso: &str) -> i64 {
        crate::api::parse_iso_unix(iso).unwrap()
    }

    #[test]
    fn a_weekly_lecture_keeps_its_hour_when_the_clocks_change() {
        let events = read(&format!(
            "{LONDON}BEGIN:VEVENT\nUID:l\nSUMMARY:Lecture\nDTSTART;TZID=Europe/London:20260323T090000\nDTEND;TZID=Europe/London:20260323T110000\nRRULE:FREQ=WEEKLY;COUNT=3\nEND:VEVENT"
        ));
        let starts: Vec<i64> = events.iter().map(|e| e.start).collect();
        assert_eq!(
            starts,
            [
                unix("2026-03-23T09:00:00Z"),
                unix("2026-03-30T08:00:00Z"),
                unix("2026-04-06T08:00:00Z")
            ]
        );
        assert!(events.iter().all(|e| e.end - e.start == 7200));
    }

    /// As Google writes a class that repeats until a date, and an assessment week.
    #[test]
    fn a_google_timetable_is_read_in_full() {
        let events = read(
            "X-WR-TIMEZONE:Asia/Phnom_Penh\nBEGIN:VTIMEZONE\nTZID:Asia/Phnom_Penh\nX-LIC-LOCATION:Asia/Phnom_Penh\nBEGIN:STANDARD\nTZOFFSETFROM:+0700\nTZOFFSETTO:+0700\nTZNAME:GMT+7\nDTSTART:19700101T000000\nEND:STANDARD\nEND:VTIMEZONE\nBEGIN:VEVENT\nDTSTART;TZID=Asia/Phnom_Penh:20270105T083000\nDTEND;TZID=Asia/Phnom_Penh:20270105T102000\nRRULE:FREQ=WEEKLY;WKST=SU;UNTIL=20270201T165959Z;BYDAY=TU\nUID:c@google.com\nLOCATION:Room 5.3\nSUMMARY:Data Structures and Algorithms\nEND:VEVENT\nBEGIN:VEVENT\nDTSTART;VALUE=DATE:20270201\nDTEND;VALUE=DATE:20270204\nUID:w@google.com\nSUMMARY:Block 2 Assessment Week\nEND:VEVENT",
        );
        let classes: Vec<_> = events.iter().filter(|e| e.end - e.start == 6600).collect();
        let starts: Vec<i64> = classes.iter().map(|e| e.start).collect();
        assert_eq!(
            starts,
            [5, 12, 19, 26].map(|day| unix(&format!("2027-01-{day:02}T01:30:00Z")))
        );
        let week = events.iter().find(|e| e.title.contains("Week")).unwrap();
        assert_eq!(civil(week.first_day), (2027, 2, 1));
        assert_eq!(civil(week.last_day), (2027, 2, 3));
    }

    #[test]
    fn cancelled_and_moved_occurrences_are_respected() {
        let events = read(
            "BEGIN:VEVENT\nUID:l\nSUMMARY:Lab\nDTSTART:20260105T090000Z\nDURATION:PT1H\nRRULE:FREQ=WEEKLY;COUNT=4\nEXDATE:20260112T090000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:l\nSUMMARY:Lab moved\nRECURRENCE-ID:20260119T090000Z\nDTSTART:20260120T140000Z\nDTEND:20260120T150000Z\nEND:VEVENT\nBEGIN:VEVENT\nUID:l\nSTATUS:CANCELLED\nRECURRENCE-ID:20260126T090000Z\nDTSTART:20260126T090000Z\nEND:VEVENT",
        );
        let found: Vec<_> = events.iter().map(|e| (e.title.as_str(), e.start)).collect();
        assert_eq!(
            found,
            [
                ("Lab", unix("2026-01-05T09:00:00Z")),
                ("Lab moved", unix("2026-01-20T14:00:00Z"))
            ]
        );
    }

    #[test]
    fn repeat_rules_pick_the_right_days() {
        assert_eq!(
            dates("RRULE:FREQ=DAILY;INTERVAL=2;COUNT=3"),
            [(1, 5), (1, 7), (1, 9)]
        );
        assert_eq!(
            dates("RRULE:FREQ=WEEKLY;BYDAY=MO,WE;UNTIL=20260114"),
            [(1, 5), (1, 7), (1, 12), (1, 14)]
        );
        assert_eq!(
            dates("RRULE:FREQ=WEEKLY;INTERVAL=2;BYDAY=TU;COUNT=2"),
            [(1, 6), (1, 20)]
        );
        assert_eq!(
            dates("RRULE:FREQ=MONTHLY;BYDAY=-1FR;COUNT=3"),
            [(1, 30), (2, 27), (3, 27)]
        );
        assert_eq!(
            dates("RRULE:FREQ=MONTHLY;BYMONTHDAY=31;COUNT=3"),
            [(1, 31), (3, 31), (5, 31)]
        );
        assert_eq!(
            dates("RRULE:FREQ=MONTHLY;BYDAY=MO,TU,WE,TH,FR;BYSETPOS=-1;COUNT=2"),
            [(1, 30), (2, 27)]
        );
        assert_eq!(dates("RRULE:FREQ=YEARLY;COUNT=2"), [(1, 5), (1, 5)]);
        assert_eq!(dates("RDATE;VALUE=DATE:20260201"), [(1, 5), (2, 1)]);
    }

    #[test]
    fn all_day_events_end_the_day_before_their_end() {
        let trip = &event("DTSTART;VALUE=DATE:20260302\nDTEND;VALUE=DATE:20260305")[0];
        assert!(trip.all_day);
        assert_eq!(trip.last_day - trip.first_day, 2);
        let day = &event("DTSTART;VALUE=DATE:20260302")[0];
        assert_eq!(day.first_day, day.last_day);
    }

    #[test]
    fn text_is_joined_and_unescaped() {
        let folded = "BEGIN:VCALENDAR\r\nX-WR-CALNAME:My \r\n timetable\r\nBEGIN:VEVENT\r\nSUMMARY;LANGUAGE=\"en:GB\":Maths\\, caf\u{e9}\r\nLOCATION:Room 1\\nFloor 2\r\nDTSTART:20260105T090000Z\r\nBEGIN:VALARM\r\nDESCRIPTION:no\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR";
        let calendar = parse(folded.as_bytes(), 0, 100_000).unwrap();
        assert_eq!(calendar.name.as_deref(), Some("My timetable"));
        let event = &calendar.events[0];
        assert_eq!(event.title, "Maths, caf\u{e9}");
        assert_eq!(event.place, "Room 1\nFloor 2");
        assert!(event.notes.is_empty());
        // Split in the middle of a letter.
        let mut bytes =
            b"BEGIN:VCALENDAR\nBEGIN:VEVENT\nDTSTART:20260105T090000Z\nSUMMARY:caf\xc3".to_vec();
        bytes.extend(b"\n \xa9\nEND:VEVENT\nEND:VCALENDAR");
        assert_eq!(
            parse(&bytes, 0, 100_000).unwrap().events[0].title,
            "caf\u{e9}"
        );
    }

    #[test]
    fn other_files_and_endless_rules_are_harmless() {
        assert!(parse(b"<!doctype html><html>", 0, 1).is_err());
        assert!(event("DTSTART:99999999T990000\nRRULE:FREQ=DAILY").is_empty());
        assert!(event("DTSTART:nonsense").is_empty());
        // Never matches, so it must not search for ever.
        assert!(
            event("DTSTART:16010101T000000Z\nRRULE:FREQ=MONTHLY;BYMONTH=2;BYMONTHDAY=31")
                .is_empty()
        );
        assert_eq!(
            event("DTSTART:20260105T090000Z\nRRULE:FREQ=HOURLY").len(),
            1
        );
    }

    #[test]
    fn our_own_export_can_be_read_back() {
        let deadline = crate::api::Deadline {
            id: 1,
            course_id: 2,
            kind: crate::api::DeadlineKind::Assignment,
            title: "Essay; part 1".into(),
            start_date: None,
            end_date: None,
            due_date: Some("2026-03-01T12:00:00Z".into()),
            url: "https://example.com/a,b".into(),
            submitted: None,
            score: None,
        };
        let text = crate::api::export_deadlines_ics(&[deadline], &[]);
        let calendar = parse(text.as_bytes(), 0, 100_000).unwrap();
        assert!(calendar.events[0].title.contains("Essay; part 1"));
        assert_eq!(calendar.events[0].link, "https://example.com/a,b");
        assert_eq!(calendar.events[0].start, unix("2026-03-01T12:00:00Z"));
    }
}

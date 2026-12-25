//! Matching what's typed against file names, best first. Text is compared word by word, so
//! spacing, punctuation and case don't matter ("week4" is "Week 4") and a number is a whole
//! number ("1" isn't in "2711"). Small typos on either side still match, below the rest.

/// Where a word was found, from the strongest place to the weakest.
const TITLE: f32 = 100.;
const NAME: f32 = 60.;
const KIND: f32 = 50.;
const FOLDER: f32 = 35.;

/// Words that needn't be in a name when there are others to go by.
const FILLER: &[&str] = &[
    "a", "an", "and", "for", "from", "in", "my", "of", "on", "the", "to", "with",
];

#[derive(Clone, Debug)]
struct Word {
    text: String,
    number: bool,
    /// Its bytes in the text it's from.
    start: usize,
    end: usize,
}

/// Runs of letters and runs of digits, with "camelCase" taken as two words.
fn words(text: &str) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    let mut last: Option<char> = None;
    for (at, c) in text.char_indices() {
        if !c.is_alphanumeric() {
            last = None;
            continue;
        }
        let number = c.is_numeric();
        let joins = last
            .is_some_and(|l| l.is_numeric() == number && !(l.is_lowercase() && c.is_uppercase()));
        if !joins {
            out.push(Word {
                text: String::new(),
                number,
                start: at,
                end: at,
            });
        }
        let word = out.last_mut().unwrap();
        word.text.extend(c.to_lowercase());
        word.end = at + c.len_utf8();
        last = Some(c);
    }
    out
}

/// One way a typed word matches a run of words.
#[derive(Clone, Copy, Debug)]
struct Hit {
    first: usize,
    last: usize,
    quality: f32,
    typo: bool,
    /// The characters of the word that matched, if not all of it.
    part: Option<(usize, usize)>,
}

/// Edits between two words, a swapped pair counting as one.
fn edits(a: &[char], b: &[char]) -> usize {
    let mut before = vec![0; b.len() + 1];
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut next = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let swap = usize::from(a[i - 1] != b[j - 1]);
            next[j] = (row[j] + 1).min(next[j - 1] + 1).min(row[j - 1] + swap);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                next[j] = next[j].min(before[j - 2] + 1);
            }
        }
        before = std::mem::replace(&mut row, next);
    }
    row[b.len()]
}

/// How good a match `have` is for `typed` once typos are allowed.
fn misspelt(typed: &str, have: &str) -> Option<f32> {
    let (a, b): (Vec<char>, Vec<char>) = (typed.chars().collect(), have.chars().collect());
    if a.len() < 4 || b.len() < 3 {
        return None;
    }
    // Slips are rarely in the first letter, and allowing them there matches anything.
    if a[0] != b[0] && !(a[0] == b[1] && a[1] == b[0]) {
        return None;
    }
    let allowed = if a.len() >= 8 { 2 } else { 1 };
    let mut fewest = usize::MAX;
    if a.len().abs_diff(b.len()) <= allowed {
        fewest = edits(&a, &b);
    }
    // Still being typed.
    if a.len() >= 5 && b.len() > a.len() {
        fewest = fewest.min(edits(&a, &b[..a.len()]));
    }
    (fewest <= allowed).then_some(if fewest <= 1 { 0.35 } else { 0.25 })
}

/// Text to search in.
#[derive(Clone, Debug)]
struct Field {
    words: Vec<Word>,
    weight: f32,
    /// A set list of names, which only match from their start.
    strict: bool,
}

impl Field {
    fn new(text: &str, weight: f32) -> Self {
        Self {
            words: words(text),
            weight,
            strict: false,
        }
    }

    /// Everywhere `typed` matches. `last` is the word still being typed.
    fn hits(&self, typed: &Word, last: bool) -> Vec<Hit> {
        let want = typed.text.as_str();
        let len = want.chars().count();
        let mut hits = Vec::new();
        for (at, word) in self.words.iter().enumerate() {
            let have = word.text.as_str();
            let mut hit = Hit {
                first: at,
                last: at,
                quality: 0.,
                typo: false,
                part: None,
            };
            if typed.number || word.number {
                if typed.number != word.number {
                    continue;
                }
                if have.trim_start_matches('0') == want.trim_start_matches('0') {
                    hit.quality = 1.;
                } else if last && len >= 2 && have.starts_with(want) {
                    hit.quality = 0.5;
                    hit.part = Some((0, len));
                }
            } else if have == want {
                hit.quality = 1.;
            } else if have.strip_suffix('s') == Some(want) || want.strip_suffix('s') == Some(have) {
                hit.quality = 0.95;
            } else if have.starts_with(want) && (len > 1 || last) {
                let share = len as f32 / have.chars().count() as f32;
                hit.quality = 0.7 + 0.2 * share;
                hit.part = Some((0, len));
            } else if self.strict {
                continue;
            } else if len >= 3
                && let Some(from) = have.find(want)
            {
                hit.quality = 0.5;
                hit.part = Some((have[..from].chars().count(), len));
            } else if let Some(quality) = misspelt(want, have) {
                hit.quality = quality;
                hit.typo = true;
            }
            if hit.quality > 0. {
                hits.push(hit);
            }
        }
        if !self.strict && !typed.number {
            self.run_together(want, &mut hits);
            self.initials(want, &mut hits);
        }
        hits
    }

    /// "prereading" for "Pre-Reading".
    fn run_together(&self, want: &str, hits: &mut Vec<Hit>) {
        if want.len() < 5 {
            return;
        }
        for first in 0..self.words.len() {
            let mut rest = want;
            for (last, word) in self.words.iter().enumerate().skip(first) {
                if let Some(left) = rest
                    .strip_prefix(word.text.as_str())
                    .filter(|r| !r.is_empty())
                {
                    rest = left;
                    continue;
                }
                if last > first && word.text.starts_with(rest) {
                    hits.push(Hit {
                        first,
                        last,
                        quality: 0.85,
                        typo: false,
                        part: None,
                    });
                }
                break;
            }
        }
    }

    /// "dsa" for "Data Structures and Algorithms".
    fn initials(&self, want: &str, hits: &mut Vec<Hit>) {
        let len = want.chars().count();
        if len < 3 {
            return;
        }
        let main: Vec<(usize, char)> = self
            .words
            .iter()
            .enumerate()
            .filter(|(_, w)| !w.number && !FILLER.contains(&w.text.as_str()))
            .filter_map(|(at, w)| Some((at, w.text.chars().next()?)))
            .collect();
        for run in main.windows(len) {
            if run.iter().map(|&(_, c)| c).eq(want.chars()) {
                hits.push(Hit {
                    first: run[0].0,
                    last: run[len - 1].0,
                    quality: 0.6,
                    typo: false,
                    part: None,
                });
            }
        }
    }
}

/// Whether some match of one word is right before some match of the next.
fn together(before: &[Hit], after: &Hit) -> bool {
    before.iter().any(|b| b.last + 1 == after.first)
}

/// Something that can be found.
#[derive(Clone, Debug)]
pub(crate) struct Searchable([Field; 4]);

impl Searchable {
    pub fn new(title: &str, file_name: &str, kind: &str, folder: &str) -> Self {
        // What people call these.
        let also = match kind {
            "PPTX" | "PPT" | "KEY" => "powerpoint slides presentation",
            "DOCX" | "DOC" => "word document",
            "XLSX" | "XLS" | "CSV" => "excel spreadsheet",
            "HTML" | "HTM" => "web page",
            "ZIP" => "archive",
            "LINK" => "website url",
            "MP4" | "MOV" | "WEBM" => "video recording",
            _ => "",
        };
        let mut kind = Field::new(&format!("{kind} {also}"), KIND);
        kind.strict = true;
        Self([
            Field::new(title, TITLE),
            Field::new(file_name, NAME),
            kind,
            Field::new(folder, FOLDER),
        ])
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Score {
    value: f32,
    typo: bool,
}

/// What was typed.
#[derive(Clone, Debug, Default)]
pub(crate) struct Query(Vec<Word>);

impl Query {
    pub fn new(text: &str) -> Self {
        let all = words(text);
        let filler = |w: &Word| FILLER.contains(&w.text.as_str());
        if all.iter().all(filler) {
            return Self(all);
        }
        Self(all.into_iter().filter(|w| !filler(w)).collect())
    }

    /// `None` unless every word is somewhere in it.
    fn score(&self, item: &Searchable) -> Option<Score> {
        let mut value = 0.;
        let mut typo = false;
        let mut in_title = std::collections::HashSet::new();
        let mut before: [Vec<Hit>; 4] = Default::default();
        for (at, typed) in self.0.iter().enumerate() {
            let last = at + 1 == self.0.len();
            // "week 4" means the 4 that's next to the week.
            let belongs = typed.number && at > 0 && !self.0[at - 1].number;
            let mut best: Option<(f32, bool)> = None;
            let mut paired = false;
            let mut now: [Vec<Hit>; 4] = Default::default();
            for (ix, field) in item.0.iter().enumerate() {
                now[ix] = field.hits(typed, last);
                for hit in &now[ix] {
                    let next = at > 0 && together(&before[ix], hit);
                    paired |= next;
                    let mut worth = field.weight * hit.quality;
                    if next {
                        worth += 15.;
                    } else if belongs {
                        worth *= 0.4;
                    }
                    if best.is_none_or(|(most, _)| worth > most) {
                        best = Some((worth, hit.typo));
                    }
                    if ix == 0 {
                        in_title.extend(hit.first..=hit.last);
                    }
                }
            }
            let (worth, wrong) = best?;
            value += worth;
            typo |= wrong;
            if belongs && !paired {
                value -= 80.;
            }
            before = now;
        }
        // Of two that match alike, the one that says little else is the closer.
        let title = item.0[0].words.len().max(1);
        value += 20. * in_title.len() as f32 / title as f32;
        if in_title.contains(&0) {
            value += 10.;
        }
        Some(Score { value, typo })
    }

    /// The positions of the items that match, best first. Equals keep the order they came in.
    pub fn rank<'a>(&self, items: impl Iterator<Item = Option<&'a Searchable>>) -> Vec<usize> {
        if self.0.is_empty() {
            return items.enumerate().map(|(at, _)| at).collect();
        }
        let mut found: Vec<(usize, Score)> = items
            .enumerate()
            .filter_map(|(at, item)| Some((at, self.score(item?)?)))
            .collect();
        // A lone word that's spelled right somewhere needs no guesses beside it.
        if self.0.len() == 1 && found.iter().any(|(_, score)| !score.typo) {
            found.retain(|(_, score)| !score.typo);
        }
        found.sort_by(|a, b| b.1.value.total_cmp(&a.1.value));
        found.into_iter().map(|(at, _)| at).collect()
    }

    /// The bytes of `text` to light up, in order and apart.
    pub fn highlights(&self, text: &str) -> Vec<(usize, usize)> {
        let field = Field::new(text, 1.);
        let mut ranges = Vec::new();
        let mut before: Vec<Hit> = Vec::new();
        for (at, typed) in self.0.iter().enumerate() {
            let hits = field.hits(typed, at + 1 == self.0.len());
            let right = hits.iter().any(|h| !h.typo);
            let paired = typed.number && hits.iter().any(|h| together(&before, h));
            for hit in &hits {
                if (right && hit.typo) || (paired && !together(&before, hit)) {
                    continue;
                }
                let (start, end) = (field.words[hit.first].start, field.words[hit.last].end);
                ranges.push(match hit.part {
                    Some((from, len)) => {
                        let edge = |nth: usize| {
                            let mut chars = text[start..end].char_indices();
                            chars.nth(nth).map_or(end, |(at, _)| start + at)
                        };
                        (edge(from), edge(from + len))
                    }
                    None => (start, end),
                });
            }
            before = hits;
        }
        ranges.sort_unstable();
        let mut apart: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            match apart.last_mut() {
                Some(last) if start <= last.1 => last.1 = last.1.max(end),
                _ => apart.push((start, end)),
            }
        }
        apart
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILES: &[(&str, &str, &str)] = &[
        (
            "CTEC2711 Week 5 Pre Reading",
            "DOCX",
            "Week 5 / Week 5 Pre-Read",
        ),
        (
            "The Bridge Problem — General Semaphores- Weel 4 Day 4",
            "PPTX",
            "Week 4 / Lecture Materials",
        ),
        (
            "The Case of the Closed Gate — Java Threads, Locks and Semaphores-Wee4 Day 2",
            "PPTX",
            "Lecture Materials",
        ),
        (
            "Concurrent Programs and Race Con- Week 4-Day 1",
            "PPTX",
            "Lecture Materials",
        ),
        ("Sorting Recap Week 3 Day 4", "PPTX", "Lecture Materials"),
        ("Mock Phase Test 1", "QUIZ", "Mock Test 1, 2, & Coursework"),
        ("Mock Test 1", "ASSIGNMENT", "Mock Test 1, 2, & Coursework"),
        ("CTEC2711_Faster_Sorting_Workbench", "HTML", "Week 3 Labs"),
        (
            "Phase Test 2 Mock Test",
            "XLSX",
            "Mock Test 1, 2, & Coursework",
        ),
        ("Data Structures and Algorithms Handbook", "PDF", "Welcome"),
        ("Text Processing", "PDF", "Welcome"),
    ];

    fn find(query: &str) -> Vec<&'static str> {
        let items: Vec<_> = FILES
            .iter()
            .map(|(title, kind, folder)| Searchable::new(title, "", kind, folder))
            .collect();
        let found = Query::new(query).rank(items.iter().map(Some));
        found.into_iter().map(|at| FILES[at].0).collect()
    }

    #[test]
    fn the_closest_title_comes_first() {
        assert_eq!(find("mock test 1")[0], "Mock Test 1");
        assert_eq!(find("phase test 2")[0], "Phase Test 2 Mock Test");
        assert_eq!(
            find("faster sorting")[0],
            "CTEC2711_Faster_Sorting_Workbench"
        );
        assert_eq!(find("semaphore").len(), 2);
    }

    #[test]
    fn week_4_finds_the_lecturers_typos_before_other_weeks() {
        for query in ["week 4", "week4", "Week-4", "week 04"] {
            let found = find(query);
            assert!(found[0].contains("Week 4"), "{query} {found:?}");
            assert!(
                found[1..3].iter().all(|f| f.contains("Wee")),
                "{query} {found:?}"
            );
            assert!(!found.contains(&"CTEC2711 Week 5 Pre Reading"));
        }
    }

    #[test]
    fn spacing_typos_initials_and_kinds() {
        for (query, title) in [
            ("prereading", "CTEC2711 Week 5 Pre Reading"),
            ("pre-reading", "CTEC2711 Week 5 Pre Reading"),
            ("ctec 2711 sorting", "CTEC2711_Faster_Sorting_Workbench"),
            ("semaphroes gate", FILES[2].0),
            ("algoritms", "Data Structures and Algorithms Handbook"),
            ("dsa", "Data Structures and Algorithms Handbook"),
            ("the handbook", "Data Structures and Algorithms Handbook"),
            ("mock excel", "Phase Test 2 Mock Test"),
            ("bridge slides", FILES[1].0),
        ] {
            assert_eq!(find(query).first(), Some(&title), "{query}");
        }
        assert!(find("zebra").is_empty());
        assert!(find("mock zebra").is_empty());
    }

    #[test]
    fn numbers_are_whole_and_guesses_stay_out_of_the_way() {
        assert!(
            find("1")
                .iter()
                .all(|f| f.ends_with('1') || f.contains("Mock"))
        );
        assert!(!find("711").iter().any(|f| f.contains("2711")));
        assert!(!find("test").contains(&"Text Processing"));
        // Nothing is spelled that way, so the guesses are all there is.
        assert!(find("tezt").contains(&"Mock Test 1"));
    }

    #[test]
    fn highlights_cover_what_matched() {
        let lit = |query: &str, text: &'static str| -> Vec<&'static str> {
            let ranges = Query::new(query).highlights(text);
            ranges.into_iter().map(|(a, b)| &text[a..b]).collect()
        };
        assert_eq!(lit("week 4", "Weel 4 Day 4"), ["Weel", "4"]);
        assert_eq!(lit("sort", "Faster_Sorting"), ["Sort"]);
        assert_eq!(lit("prereading", "A Pre-Reading"), ["Pre-Reading"]);
        assert_eq!(lit("éco", "L’École"), ["Éco"]);
        assert!(lit("1", "CTEC2711").is_empty());
    }
}

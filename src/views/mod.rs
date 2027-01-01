pub(crate) mod assignment;
mod at_risk;
mod author_quiz;
pub(crate) mod calendar;
pub(crate) mod content;
mod content_author;
mod course;
pub(crate) use course::GradeSort;
pub(crate) use modals::PALETTE_PAGE;
pub(crate) mod courses;
pub(crate) mod feeds;
mod lecturer;
mod lecturer_manage;
mod modals;
mod onboarding;
pub mod ordering;
mod preview;
pub mod quiz;
pub(crate) mod release_conditions;
mod settings;
mod shortcuts;
mod status_badge;
pub mod submission;
mod what_if;

use crate::theme::palette;

fn contains_ascii_ignore_case(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || h.len() < n.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

pub(super) fn topic_icon_and_color(topic: &crate::api::Topic, kind: &str) -> (&'static str, u32) {
    let p = palette();
    if topic.is_locked {
        return ("lock", p.muted);
    }
    if kind == "QUIZ" {
        return ("clipboard-check", p.accent);
    }
    if matches!(kind, "MP4" | "MOV" | "WEBM" | "MKV")
        || contains_ascii_ignore_case(&topic.title, "panopto")
        || contains_ascii_ignore_case(&topic.title, "recording")
        || contains_ascii_ignore_case(&topic.title, "video")
    {
        return ("video", p.purple);
    }
    if topic.dropbox_folder_id().is_some() {
        return ("clipboard-check", p.accent);
    }
    if !topic.file() {
        return ("link", p.blue);
    }
    match kind {
        "PDF" => ("file-pdf", p.red),
        "PPTX" | "PPT" | "KEY" => ("file-slides", p.yellow),
        "XLSX" | "XLS" | "ODS" | "CSV" => ("file-sheet", p.green),
        "HTML" | "HTM" => ("book", p.accent),
        "ZIP" | "TAR" | "GZ" | "7Z" | "RAR" => ("file-zip", p.purple),
        "DOCX" | "DOC" | "TXT" | "MD" | "RTF" => ("file_text", p.blue),
        _ => ("file", p.accent),
    }
}

pub(super) fn display_file_title(title: &str, kind: &str, is_file: bool) -> String {
    if is_file && !matches!(kind, "FILE" | "LINK" | "ASSIGNMENT" | "QUIZ") {
        let already_has_ext = title.len() > kind.len()
            && title.as_bytes()[title.len() - kind.len() - 1] == b'.'
            && title.as_bytes()[title.len() - kind.len()..].eq_ignore_ascii_case(kind.as_bytes());
        if !already_has_ext {
            let mut out = String::with_capacity(title.len() + 1 + kind.len());
            out.push_str(title);
            out.push('.');
            for b in kind.bytes() {
                out.push(b.to_ascii_lowercase() as char);
            }
            return out;
        }
    }
    title.to_owned()
}

pub(super) fn kind_icon_and_color(kind: &str) -> (&'static str, u32) {
    let p = palette();
    match kind {
        "PDF" => ("file-pdf", p.red),
        "PPTX" | "PPT" | "KEY" => ("file-slides", p.yellow),
        "XLSX" | "XLS" | "ODS" | "CSV" => ("file-sheet", p.green),
        "HTML" | "HTM" => ("book", p.accent),
        "ZIP" | "TAR" | "GZ" | "7Z" | "RAR" => ("file-zip", p.purple),
        "DOCX" | "DOC" | "TXT" | "MD" => ("file_text", p.blue),
        "LINK" => ("link", p.blue),
        "ASSIGNMENT" | "QUIZ" => ("clipboard-check", p.accent),
        _ => ("file", p.accent),
    }
}

impl crate::RustZone {
    fn topic_icon(&self, topic: &crate::api::Topic, kind: &str, size: f32) -> (rune::El, u32) {
        let (glyph, color) = topic_icon_and_color(topic, kind);
        let slot = rune::el().size(size, size).center().shrink_by(0.);
        let icon = if !topic.is_locked
            && let Some(app) = self.app_icon(kind, size - 4.)
        {
            app
        } else {
            crate::ui::icon(glyph, size * 0.65, crate::ui::rgb(color))
        };
        (slot.child(icon), color)
    }
}

// Keep small groups cheap. For long lists retain only row identifiers, then
// look up the current state when Rune mounts a row in the scroll viewport.
impl crate::RustZone {
    fn windowed_rows<T: 'static>(
        &self,
        mut list: rune::El,
        key: String,
        rows: Vec<T>,
        height: f32,
        row_key: impl Fn(&Self, usize, &T) -> String + 'static,
        build: impl Fn(&Self, usize, &T) -> rune::El + 'static,
    ) -> rune::El {
        if rows.len() <= 16 {
            for (ix, item) in rows.iter().enumerate() {
                list = list.child(build(self, ix, item));
            }
            return list;
        }
        let rows = std::rc::Rc::new(rows);
        let keys = rows.clone();
        list.key(key)
            .growth(rune::GrowthSpec::default())
            .virtual_rows::<Self>(
                rows.len(),
                height,
                move |s, ix| row_key(s, ix, &keys[ix]).into(),
                move |s, ix| build(s, ix, &rows[ix]),
            )
    }

    /// Groups of rows under their labels. On a long page only the groups near the viewport are
    /// built: most hold a few rows, and Rune always mounts all of a list that short.
    /// `height` is one row's, and `heading` what a group adds to that.
    fn windowed_groups<T: 'static>(
        &self,
        list: rune::El,
        key: String,
        groups: Vec<(String, Vec<T>)>,
        (heading, height): (f32, f32),
        build: impl Fn(&Self, usize, &str, &[T]) -> rune::El + 'static,
    ) -> rune::El {
        let total: usize = groups.iter().map(|(_, rows)| rows.len()).sum();
        if total <= 48 {
            return list.children(
                groups
                    .iter()
                    .enumerate()
                    .map(|(ix, (label, rows))| build(self, ix, label, rows)),
            );
        }
        let groups = std::rc::Rc::new(groups);
        let (keys, sizes) = (groups.clone(), groups.clone());
        let row_key = key.clone();
        list.key(key)
            .growth(rune::GrowthSpec::default())
            .virtual_rows::<Self>(
                groups.len(),
                heading + height * (total as f32 / groups.len() as f32),
                move |_, ix| format!("{row_key}/{ix}/{}", keys[ix].0).into(),
                move |s, ix| build(s, ix, &groups[ix].0, &groups[ix].1),
            )
            .virtual_row_heights(move |_: &Self, ix| heading + height * sizes[ix].1.len() as f32)
    }
}

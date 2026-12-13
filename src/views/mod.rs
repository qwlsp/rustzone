mod assignment;
mod author_quiz;
pub(crate) mod content;
mod content_author;
mod course;
mod courses;
pub(crate) mod feeds;
mod lecturer;
mod lecturer_manage;
mod modals;
mod onboarding;
mod preview;
pub mod quiz;
pub(crate) mod release_conditions;

use crate::theme::palette;

pub(super) fn topic_icon_and_color(topic: &crate::api::Topic, kind: &str) -> (&'static str, u32) {
    let p = palette();
    if topic.is_locked {
        return ("lock", p.muted);
    }
    let title_lower = topic.title.to_lowercase();
    if matches!(kind, "MP4" | "MOV" | "WEBM" | "MKV")
        || title_lower.contains("panopto")
        || title_lower.contains("recording")
        || title_lower.contains("video")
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
        let ext = format!(".{}", kind.to_ascii_lowercase());
        if !title.to_ascii_lowercase().ends_with(&ext) {
            return format!("{title}{ext}");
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
        "ASSIGNMENT" => ("clipboard-check", p.accent),
        _ => ("file", p.accent),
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
}

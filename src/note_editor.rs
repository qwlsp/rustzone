//! Topic note editor metadata + helper methods (text buffer lives in `RustZone::note_edit: TextEdit`).
use rune::TextEdit;

#[derive(Clone, Debug, PartialEq)]
pub enum NoteLink {
    /// 0-based page or slide index + display label (e.g. "Page 4", "Slide 12").
    Page { index: usize, label: String },
    /// Media timestamp in seconds + display label (e.g. "12:34").
    Timestamp { seconds: f64, label: String },
}

pub struct NoteEditor {
    pub course_id: u64,
    pub topic_id: u64,
    pub title: String,
    pub saved_content: String,
    pub docked: bool,
}

impl NoteEditor {
    pub fn new(
        course_id: u64,
        topic_id: u64,
        title: String,
        content: String,
        edit: &mut TextEdit,
    ) -> Self {
        let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
        *edit = TextEdit::new(&normalized);
        Self {
            course_id,
            topic_id,
            title,
            saved_content: normalized,
            docked: false,
        }
    }

    pub fn is_dirty(&self, edit: &TextEdit) -> bool {
        edit.text != self.saved_content
    }

    pub fn word_count(edit: &TextEdit) -> usize {
        edit.text.split_whitespace().count()
    }

    pub fn line_count(edit: &TextEdit) -> usize {
        if edit.text.is_empty() {
            0
        } else {
            edit.text.bytes().filter(|&b| b == b'\n').count() + 1
        }
    }

    pub fn mark_saved(&mut self, edit: &TextEdit) {
        self.saved_content = edit.text.clone();
    }

    /// Extracts unique clickable `[Page N]`, `[Slide N]`, `[MM:SS]`, and `[HH:MM:SS]`
    /// references from the note body in order of appearance.
    pub fn extract_links(text: &str) -> Vec<NoteLink> {
        let mut out = Vec::new();
        let bytes = text.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'['
                && let Some(rel_end) = text[i + 1..].find(']')
            {
                let inner = text[i + 1..i + 1 + rel_end].trim();
                if let Some(link) = parse_note_link(inner)
                    && !out.contains(&link)
                {
                    out.push(link);
                }
                i += rel_end + 2;
                continue;
            }
            i += 1;
        }
        out
    }
}

fn parse_note_link(inner: &str) -> Option<NoteLink> {
    let lower = inner.to_ascii_lowercase();
    for (prefix, title) in [("page ", "Page"), ("slide ", "Slide"), ("p.", "Page")] {
        if let Some(rest) = lower.strip_prefix(prefix)
            && let Ok(num) = rest.trim().parse::<usize>()
            && num >= 1
        {
            return Some(NoteLink::Page {
                index: num - 1,
                label: format!("{title} {num}"),
            });
        }
    }
    let parts: Vec<&str> = inner.split(':').collect();
    if parts.len() == 2
        && let (Ok(m), Ok(s)) = (
            parts[0].trim().parse::<u64>(),
            parts[1].trim().parse::<u64>(),
        )
        && s < 60
    {
        return Some(NoteLink::Timestamp {
            seconds: (m * 60 + s) as f64,
            label: format!("{m}:{s:02}"),
        });
    }
    if parts.len() == 3
        && let (Ok(h), Ok(m), Ok(s)) = (
            parts[0].trim().parse::<u64>(),
            parts[1].trim().parse::<u64>(),
            parts[2].trim().parse::<u64>(),
        )
        && m < 60
        && s < 60
    {
        return Some(NoteLink::Timestamp {
            seconds: (h * 3600 + m * 60 + s) as f64,
            label: format!("{h}:{m:02}:{s:02}"),
        });
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_editor_tracks_dirty_word_and_line_counts() {
        let mut edit = TextEdit::default();
        let mut editor = NoteEditor::new(
            1,
            2,
            "Lecture 1".into(),
            "Hello world\nSecond line".into(),
            &mut edit,
        );
        assert!(!editor.is_dirty(&edit));
        assert_eq!(NoteEditor::word_count(&edit), 4);
        assert_eq!(NoteEditor::line_count(&edit), 2);

        edit.insert("!");
        assert!(editor.is_dirty(&edit));
        editor.mark_saved(&edit);
        assert!(!editor.is_dirty(&edit));

        edit.clear();
        assert_eq!(NoteEditor::word_count(&edit), 0);
        assert_eq!(NoteEditor::line_count(&edit), 0);
    }

    #[test]
    fn extracts_page_slide_and_timestamp_links() {
        let links = NoteEditor::extract_links(
            "See [Slide 14] and [Page 3] plus video at [08:42] and [1:02:05] (repeat [Slide 14]).",
        );
        assert_eq!(
            links,
            vec![
                NoteLink::Page {
                    index: 13,
                    label: "Slide 14".into()
                },
                NoteLink::Page {
                    index: 2,
                    label: "Page 3".into()
                },
                NoteLink::Timestamp {
                    seconds: 522.0,
                    label: "8:42".into()
                },
                NoteLink::Timestamp {
                    seconds: 3725.0,
                    label: "1:02:05".into()
                },
            ]
        );
    }
}

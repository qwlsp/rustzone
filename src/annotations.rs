//! Local PDF/Slide bookmarks, text highlights, and Markdown revision sheet export.
use crate::cache;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt::Write as _, fs, io::Write as _, path::PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageBookmark {
    pub page_ix: usize,
    pub label: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct TextHighlight {
    pub id: u64,
    pub page_ix: usize,
    pub text: String,
    pub color: String,
    pub created_at: i64,
    /// First page and word, then last page and word. Missing on older highlights.
    #[serde(default)]
    pub range: Option<[usize; 4]>,
    /// A few words before the highlight, to find it again if the document changes.
    #[serde(default)]
    pub before: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TopicAnnotations {
    pub bookmarks: Vec<PageBookmark>,
    pub highlights: Vec<TextHighlight>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AnnotationStore {
    /// Keyed by `"{course_id}-{topic_id}"`
    pub topics: HashMap<String, std::sync::Arc<TopicAnnotations>>,
    #[serde(default)]
    next_id: u64,
}

impl AnnotationStore {
    pub fn path() -> PathBuf {
        cache::study_dir().join("annotations.json")
    }

    pub fn load() -> Self {
        cache::read_json(&Self::path()).unwrap_or_default()
    }

    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        cache::save_snapshot(Self::path(), self.clone());
    }

    fn key(course_id: u64, topic_id: u64) -> String {
        format!("{course_id}-{topic_id}")
    }

    /// Zero-allocation lookup using a stack-formatted key buffer.
    pub fn get(&self, course_id: u64, topic_id: u64) -> Option<&TopicAnnotations> {
        let mut buf = [0u8; 48];
        let mut cur = std::io::Cursor::new(&mut buf[..]);
        let _ = write!(cur, "{course_id}-{topic_id}");
        let len = cur.position() as usize;
        let key = std::str::from_utf8(&buf[..len]).ok()?;
        self.topics.get(key).map(AsRef::as_ref)
    }

    pub fn is_bookmarked(&self, course_id: u64, topic_id: u64, page_ix: usize) -> bool {
        self.get(course_id, topic_id)
            .is_some_and(|t| t.bookmarks.iter().any(|b| b.page_ix == page_ix))
    }

    /// Toggles a bookmark on `page_ix`. Returns `true` if added, `false` if removed.
    pub fn toggle_bookmark(
        &mut self,
        course_id: u64,
        topic_id: u64,
        page_ix: usize,
        label: String,
    ) -> bool {
        let key = Self::key(course_id, topic_id);
        let entry = std::sync::Arc::make_mut(self.topics.entry(key.clone()).or_default());
        if let Some(pos) = entry.bookmarks.iter().position(|b| b.page_ix == page_ix) {
            entry.bookmarks.remove(pos);
            if entry.bookmarks.is_empty() && entry.highlights.is_empty() {
                self.topics.remove(&key);
            }
            self.save();
            false
        } else {
            entry.bookmarks.push(PageBookmark {
                page_ix,
                label,
                created_at: crate::api::now_unix_secs(),
            });
            entry.bookmarks.sort_by_key(|b| b.page_ix);
            self.save();
            true
        }
    }

    pub fn add_highlight(
        &mut self,
        course_id: u64,
        topic_id: u64,
        range: [usize; 4],
        text: String,
        before: String,
        color: &str,
    ) -> u64 {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return 0;
        }
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let id = self.next_id;
        let entry = self
            .topics
            .entry(Self::key(course_id, topic_id))
            .or_default();
        let entry = std::sync::Arc::make_mut(entry);
        entry.highlights.push(TextHighlight {
            id,
            page_ix: range[0],
            text: trimmed.to_owned(),
            color: color.to_owned(),
            created_at: crate::api::now_unix_secs(),
            range: Some(range),
            before,
        });
        entry
            .highlights
            .sort_by_key(|h| (h.page_ix, h.range.map_or(0, |r| r[1]), h.id));
        self.save();
        id
    }

    pub fn set_highlight_color(&mut self, course_id: u64, topic_id: u64, id: u64, color: &str) {
        if let Some(entry) = self.topics.get_mut(&Self::key(course_id, topic_id))
            && let Some(h) = std::sync::Arc::make_mut(entry)
                .highlights
                .iter_mut()
                .find(|h| h.id == id)
        {
            h.color = color.to_owned();
            self.save();
        }
    }

    pub fn remove_highlight(&mut self, course_id: u64, topic_id: u64, id: u64) {
        let key = Self::key(course_id, topic_id);
        if let Some(entry) = self.topics.get_mut(&key) {
            let entry = std::sync::Arc::make_mut(entry);
            entry.highlights.retain(|h| h.id != id);
            if entry.bookmarks.is_empty() && entry.highlights.is_empty() {
                self.topics.remove(&key);
            }
            self.save();
        }
    }

    /// Exports all bookmarks, highlights, and study notes for `course_id` into a single Markdown
    /// revision sheet.
    pub fn build_revision_markdown(
        &self,
        course_id: u64,
        course_title: &str,
        topic_titles: &HashMap<u64, String>,
    ) -> Option<String> {
        let mut topic_ids: Vec<u64> = Vec::new();
        let prefix = format!("{course_id}-");
        for key in self.topics.keys() {
            if let Some(rest) = key.strip_prefix(&prefix)
                && let Ok(tid) = rest.parse::<u64>()
            {
                topic_ids.push(tid);
            }
        }
        let notes: HashMap<_, _> = cache::list_notes_for_course(course_id)
            .into_iter()
            .collect();
        for &tid in notes.keys() {
            if !topic_ids.contains(&tid) {
                topic_ids.push(tid);
            }
        }
        topic_ids.sort_unstable();
        if topic_ids.is_empty() {
            return None;
        }

        let mut out = format!("# {course_title} Revision Sheet\n");
        let mut wrote_any = false;
        for tid in topic_ids {
            let title = topic_titles
                .get(&tid)
                .cloned()
                .unwrap_or_else(|| format!("Topic {tid}"));
            let ann = self.get(course_id, tid);
            let note = notes.get(&tid).map_or("", String::as_str);
            let has_ann = ann.is_some_and(|a| !a.bookmarks.is_empty() || !a.highlights.is_empty());
            let has_note = !note.trim().is_empty();
            if !has_ann && !has_note {
                continue;
            }
            wrote_any = true;
            writeln!(out, "\n## {title}\n").unwrap();
            if let Some(a) = ann {
                if !a.bookmarks.is_empty() {
                    writeln!(out, "### Bookmarked Pages\n").unwrap();
                    for b in &a.bookmarks {
                        writeln!(out, "- Page {}: {}", b.page_ix + 1, b.label).unwrap();
                    }
                    writeln!(out).unwrap();
                }
                if !a.highlights.is_empty() {
                    writeln!(out, "### Highlights\n").unwrap();
                    for h in &a.highlights {
                        writeln!(
                            out,
                            "> {} *(Page {})*\n",
                            h.text.replace('\n', "\n> "),
                            h.page_ix + 1
                        )
                        .unwrap();
                    }
                }
            }
            if has_note {
                writeln!(out, "### Study Notes\n\n{}\n", note.trim()).unwrap();
            }
        }
        wrote_any.then_some(out)
    }

    pub fn export_revision_sheet(
        &self,
        course_id: u64,
        course_title: &str,
        topic_titles: &HashMap<u64, String>,
    ) -> Result<Option<PathBuf>> {
        let Some(body) = self.build_revision_markdown(course_id, course_title, topic_titles) else {
            return Ok(None);
        };
        let dir = cache::downloads_dir();
        fs::create_dir_all(&dir)?;
        let slug = cache::sanitize_name(course_title, "course", 48)
            .to_lowercase()
            .replace(' ', "-");
        let path = dir.join(format!(
            "revision-{slug}-{}.md",
            crate::api::now_unix_secs()
        ));
        Ok(Some(cache::export_file(&path, body.as_bytes())?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bookmarks_highlights_and_revision_markdown_roundtrip() {
        let mut store = AnnotationStore::default();
        // Use in-memory mutation helpers without relying on disk state
        store.topics.insert(
            "42-100".into(),
            TopicAnnotations {
                bookmarks: vec![PageBookmark {
                    page_ix: 4,
                    label: "Key theorem".into(),
                    created_at: 1,
                }],
                highlights: vec![TextHighlight {
                    id: 1,
                    page_ix: 4,
                    text: "Every finite-dimensional vector space has a basis.".into(),
                    color: "accent".into(),
                    created_at: 1,
                    range: None,
                    before: String::new(),
                }],
            }
            .into(),
        );
        assert!(store.is_bookmarked(42, 100, 4));
        let mut titles = HashMap::new();
        titles.insert(100, "Linear Algebra Week 2".into());
        let md = store
            .build_revision_markdown(42, "Mathematics", &titles)
            .unwrap();
        assert!(md.contains("# Mathematics Revision Sheet"));
        assert!(md.contains("Page 5: Key theorem"));
        assert!(md.contains("Every finite-dimensional vector space has a basis."));
    }
}

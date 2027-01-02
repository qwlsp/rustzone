//! Local cross-document full-text search index over cached course files and study notes.
use crate::cache;
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// Course, topic, title, kind and path of a file to index.
pub type IndexFile = (u64, u64, String, String, PathBuf);

const MAX_TEXT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_PAGE_CHARS: usize = 32_000;
const MAX_PAGES_PER_DOC: usize = 120;
#[cfg(target_os = "android")]
const MAX_INDEXED_DOCS: usize = 64;
#[cfg(not(target_os = "android"))]
const MAX_INDEXED_DOCS: usize = 256;
#[cfg(target_os = "android")]
const MAX_INDEX_TEXT_BYTES: usize = 4 * 1024 * 1024;
#[cfg(not(target_os = "android"))]
const MAX_INDEX_TEXT_BYTES: usize = 24 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct IndexedDoc {
    pub course_id: u64,
    pub topic_id: u64,
    pub title: String,
    pub kind: String,
    pub is_note: bool,
    pub modified_secs: u64,
    pub byte_len: u64,
    pub pages: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct FullTextHit {
    pub course_id: u64,
    pub topic_id: u64,
    pub title: String,
    pub kind: String,
    pub is_note: bool,
    pub page_ix: usize,
    pub total_pages: usize,
    pub snippet: String,
    pub score: i32,
}

impl FullTextHit {
    /// Where in the document it is, or what the document is if it's all one page.
    pub fn place(&self) -> String {
        if self.is_note {
            "Note".to_owned()
        } else if self.total_pages > 1 {
            let slides = self.kind.eq_ignore_ascii_case("PPTX");
            let unit = if slides { "Slide" } else { "Page" };
            format!("{unit} {}", self.page_ix + 1)
        } else {
            self.kind.clone()
        }
    }

    pub fn action(&self) -> crate::PaletteAction {
        if self.is_note {
            crate::PaletteAction::OpenNote(self.course_id, self.topic_id)
        } else {
            crate::PaletteAction::TopicAtPage(self.course_id, self.topic_id, self.page_ix)
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct FullTextIndex {
    /// Keyed by `(course_id, topic_id, is_note)`
    docs: HashMap<(u64, u64, bool), Arc<IndexedDoc>>,
}

impl FullTextIndex {
    pub fn path() -> PathBuf {
        cache::cache_dir().join(cache::SEARCH_INDEX)
    }

    pub fn load() -> Self {
        let docs = cache::read_json(&Self::path()).unwrap_or_default();
        Self::from_docs(docs)
    }
    fn from_docs(docs: Vec<Arc<IndexedDoc>>) -> Self {
        let mut idx = Self {
            docs: docs
                .into_iter()
                .map(|d| ((d.course_id, d.topic_id, d.is_note), d))
                .collect(),
        };
        idx.enforce_limits();
        idx
    }

    pub fn save(&self) {
        if cfg!(test) {
            return;
        }
        cache::save_snapshot(Self::path(), self.snapshot());
    }
    fn snapshot(&self) -> Vec<Arc<IndexedDoc>> {
        self.docs.values().cloned().collect()
    }
    pub fn merge_loaded(&mut self, loaded: Self) {
        for (key, doc) in loaded.docs {
            self.docs.entry(key).or_insert(doc);
        }
        self.enforce_limits();
    }

    pub fn prune(
        &mut self,
        known: &std::collections::HashSet<u64>,
        present: &std::collections::HashSet<(u64, u64, bool)>,
    ) -> bool {
        let before = self.docs.len();
        self.docs
            .retain(|key, _| (!key.2 && !known.contains(&key.0)) || present.contains(key));
        before != self.docs.len()
    }

    pub fn clear(&mut self) {
        self.docs.clear();
        self.docs.shrink_to_fit();
    }

    pub fn is_up_to_date(
        &self,
        course_id: u64,
        topic_id: u64,
        title: &str,
        byte_len: u64,
        modified_secs: u64,
    ) -> bool {
        self.docs
            .get(&(course_id, topic_id, false))
            .is_some_and(|e| {
                e.byte_len == byte_len && e.modified_secs == modified_secs && e.title == title
            })
    }

    pub fn existing_file_meta(&self) -> HashMap<(u64, u64), (u64, u64, String)> {
        self.docs
            .iter()
            .filter(|(_, d)| !d.is_note)
            .map(|(&(cid, tid, _), d)| ((cid, tid), (d.byte_len, d.modified_secs, d.title.clone())))
            .collect()
    }

    pub fn extract_file_doc(
        course_id: u64,
        topic_id: u64,
        title: &str,
        kind: &str,
        path: &Path,
        existing: Option<&(u64, u64, String)>,
    ) -> Option<IndexedDoc> {
        let meta = fs::metadata(path).ok()?;
        let byte_len = meta.len();
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Some((old_len, old_mod, old_title)) = existing
            && *old_len == byte_len
            && *old_mod == modified_secs
            && old_title == title
        {
            return None;
        }
        let pages = extract_file_pages(path, kind)?;
        if pages.iter().all(|p| p.trim().is_empty()) {
            return None;
        }
        Some(IndexedDoc {
            course_id,
            topic_id,
            title: title.to_owned(),
            kind: kind.to_owned(),
            is_note: false,
            modified_secs,
            byte_len,
            pages,
        })
    }

    /// Reads the files that are new or changed since `existing`, several at a time, in the
    /// order given.
    pub fn extract_file_docs(
        files: &[IndexFile],
        existing: &HashMap<(u64, u64), (u64, u64, String)>,
    ) -> Vec<IndexedDoc> {
        // Half the cores at most, as this runs behind whatever the app is showing.
        let threads = if cfg!(target_os = "android") {
            1
        } else {
            std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4))
        };
        let next = AtomicUsize::new(0);
        let docs = Mutex::new(Vec::new());
        std::thread::scope(|scope| {
            for _ in 0..threads.min(files.len()) {
                scope.spawn(|| {
                    while let Some((ix, (cid, tid, title, kind, path))) = {
                        let ix = next.fetch_add(1, Ordering::Relaxed);
                        files.get(ix).map(|file| (ix, file))
                    } {
                        let old = existing.get(&(*cid, *tid));
                        if let Some(doc) =
                            Self::extract_file_doc(*cid, *tid, title, kind, path, old)
                        {
                            docs.lock()
                                .unwrap_or_else(|e| e.into_inner())
                                .push((ix, doc));
                        }
                    }
                });
            }
        });
        let mut docs = docs.into_inner().unwrap_or_else(|e| e.into_inner());
        docs.sort_unstable_by_key(|(ix, _)| *ix);
        docs.into_iter().map(|(_, doc)| doc).collect()
    }

    pub fn upsert_doc(&mut self, doc: IndexedDoc) {
        let key = (doc.course_id, doc.topic_id, doc.is_note);
        self.docs.insert(key, Arc::new(doc));
        self.enforce_limits();
    }

    fn total_text_bytes(&self) -> usize {
        self.docs
            .values()
            .map(|d| d.pages.iter().map(String::len).sum::<usize>())
            .sum()
    }

    fn enforce_limits(&mut self) {
        while self.docs.len() > MAX_INDEXED_DOCS || self.total_text_bytes() > MAX_INDEX_TEXT_BYTES {
            // Evict oldest non-note document first so user notes stay indexed.
            let victim = self
                .docs
                .iter()
                .filter(|(_, d)| !d.is_note)
                .min_by_key(|(_, d)| (d.modified_secs, d.topic_id))
                .map(|(k, _)| *k)
                .or_else(|| self.docs.keys().next().copied());
            let Some(key) = victim else {
                break;
            };
            self.docs.remove(&key);
        }
    }

    pub fn len(&self) -> usize {
        self.docs.len()
    }

    pub fn is_empty(&self) -> bool {
        self.docs.is_empty()
    }

    pub fn upsert_note(
        &mut self,
        course_id: u64,
        topic_id: u64,
        title: &str,
        content: &str,
    ) -> bool {
        let trimmed = content.trim();
        let key = (course_id, topic_id, true);
        if trimmed.is_empty() {
            return self.docs.remove(&key).is_some();
        }
        let page = truncate_chars(trimmed, MAX_PAGE_CHARS);
        if self.docs.get(&key).is_some_and(|d| {
            d.title == title && d.byte_len == trimmed.len() as u64 && d.pages.first() == Some(&page)
        }) {
            return false;
        }
        self.docs.insert(
            key,
            Arc::new(IndexedDoc {
                course_id,
                topic_id,
                title: title.to_owned(),
                kind: "Note".to_owned(),
                is_note: true,
                modified_secs: 0,
                byte_len: trimmed.len() as u64,
                pages: vec![page],
            }),
        );
        self.enforce_limits();
        true
    }

    pub fn index_file(
        &mut self,
        course_id: u64,
        topic_id: u64,
        title: &str,
        kind: &str,
        path: &Path,
    ) -> bool {
        let Ok(meta) = fs::metadata(path) else {
            return false;
        };
        let byte_len = meta.len();
        let modified_secs = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let key = (course_id, topic_id, false);
        if let Some(existing) = self.docs.get(&key)
            && existing.byte_len == byte_len
            && existing.modified_secs == modified_secs
            && existing.title == title
        {
            return false;
        }
        let Some(pages) = extract_file_pages(path, kind) else {
            return false;
        };
        if pages.iter().all(|p| p.trim().is_empty()) {
            return false;
        }
        self.docs.insert(
            key,
            Arc::new(IndexedDoc {
                course_id,
                topic_id,
                title: title.to_owned(),
                kind: kind.to_owned(),
                is_note: false,
                modified_secs,
                byte_len,
                pages,
            }),
        );
        self.enforce_limits();
        true
    }

    pub fn search(
        &self,
        query: &str,
        course_filter: Option<u64>,
        limit: usize,
    ) -> Vec<FullTextHit> {
        self.search_while(query, course_filter, limit, || true)
    }

    /// Gives up with no results once `wanted` is false.
    pub fn search_while(
        &self,
        query: &str,
        course_filter: Option<u64>,
        limit: usize,
        wanted: impl Fn() -> bool,
    ) -> Vec<FullTextHit> {
        let q = query.trim().to_lowercase();
        if q.len() < 2 {
            return Vec::new();
        }
        let tokens: Vec<&str> = q.split_whitespace().filter(|t| !t.is_empty()).collect();
        if tokens.is_empty() {
            return Vec::new();
        }
        let ascii_query = q.is_ascii();

        let mut hits = Vec::new();
        for doc in self.docs.values() {
            if !wanted() {
                return Vec::new();
            }
            if let Some(cid) = course_filter
                && doc.course_id != cid
            {
                continue;
            }
            let mut best: Option<(usize, i32, String)> = None;
            for (page_ix, page_text) in doc.pages.iter().enumerate() {
                if page_text.is_empty() {
                    continue;
                }
                let (exact_pos, first_pos, count) = if ascii_query {
                    let hay = page_text.as_bytes();
                    if !tokens
                        .iter()
                        .all(|tok| find_word(hay, tok.as_bytes()).is_some())
                    {
                        continue;
                    }
                    let exact = find_word(hay, q.as_bytes());
                    let first = exact
                        .or_else(|| find_word(hay, tokens[0].as_bytes()))
                        .unwrap_or(0);
                    let cnt = count_ascii_ci(hay, tokens[0].as_bytes(), 10) as i32;
                    (exact, first, cnt)
                } else {
                    let lower = page_text.to_lowercase();
                    let hay = lower.as_bytes();
                    if !tokens
                        .iter()
                        .all(|tok| find_word(hay, tok.as_bytes()).is_some())
                    {
                        continue;
                    }
                    let exact = find_word(hay, q.as_bytes());
                    let lower_pos = exact
                        .or_else(|| find_word(hay, tokens[0].as_bytes()))
                        .unwrap_or(0);
                    let char_idx = lower[..lower_pos].chars().count();
                    let orig_pos = page_text
                        .char_indices()
                        .nth(char_idx)
                        .map(|(b, _)| b)
                        .unwrap_or(0);
                    let cnt = lower.matches(tokens[0]).count().min(10) as i32;
                    (exact, orig_pos, cnt)
                };
                let mut score = if exact_pos.is_some() { 120 } else { 70 };
                score += count * 4;
                if doc.is_note {
                    score += 10;
                }
                if best.as_ref().is_none_or(|(_, s, _)| score > *s) {
                    let snippet = build_snippet(page_text, first_pos, q.len().max(tokens[0].len()));
                    best = Some((page_ix, score, snippet));
                }
            }
            if let Some((page_ix, score, snippet)) = best {
                hits.push(FullTextHit {
                    course_id: doc.course_id,
                    topic_id: doc.topic_id,
                    title: doc.title.clone(),
                    kind: doc.kind.clone(),
                    is_note: doc.is_note,
                    page_ix,
                    total_pages: doc.pages.len(),
                    snippet,
                    score,
                });
            }
        }

        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.page_ix.cmp(&b.page_ix))
        });
        hits.truncate(limit);
        hits
    }
}

/// [`find_ascii_ci`], but a number has to be the whole number: "1" isn't in "2711".
fn find_word(haystack: &[u8], needle_lower: &[u8]) -> Option<usize> {
    let digit = |at: Option<&u8>| at.is_some_and(u8::is_ascii_digit);
    let (first, last) = (digit(needle_lower.first()), digit(needle_lower.last()));
    let mut from = 0;
    loop {
        let at = from + find_ascii_ci(&haystack[from..], needle_lower)?;
        let before = at.checked_sub(1).and_then(|ix| haystack.get(ix));
        let after = haystack.get(at + needle_lower.len());
        if !(first && digit(before) || last && digit(after)) {
            return Some(at);
        }
        from = at + 1;
    }
}

/// Zero-allocation case-insensitive ASCII substring search (`needle_lower` must be lowercase ASCII).
fn find_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> Option<usize> {
    let nlen = needle_lower.len();
    if nlen == 0 {
        return Some(0);
    }
    if nlen > haystack.len() {
        return None;
    }
    let first = needle_lower[0];
    let first_upper = first.to_ascii_uppercase();
    let last_start = haystack.len() - nlen;
    let mut i = 0;
    while i <= last_start {
        let b = haystack[i];
        if (b == first || b == first_upper)
            && haystack[i..i + nlen]
                .iter()
                .zip(needle_lower.iter())
                .all(|(h, n)| h.to_ascii_lowercase() == *n)
        {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn count_ascii_ci(haystack: &[u8], needle_lower: &[u8], max_count: usize) -> usize {
    let nlen = needle_lower.len();
    if nlen == 0 || nlen > haystack.len() {
        return 0;
    }
    let mut count = 0;
    let mut offset = 0;
    while offset + nlen <= haystack.len() && count < max_count {
        match find_ascii_ci(&haystack[offset..], needle_lower) {
            Some(pos) => {
                count += 1;
                offset += pos + nlen;
            }
            None => break,
        }
    }
    count
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let normalized = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.chars().count() <= max_chars {
        normalized
    } else {
        normalized.chars().take(max_chars).collect()
    }
}

fn build_snippet(text: &str, byte_pos: usize, match_len: usize) -> String {
    let mut start = byte_pos.saturating_sub(44);
    while start > 0 && !text.is_char_boundary(start) {
        start -= 1;
    }
    if start > 0
        && let Some(ws) = text[start..byte_pos.min(text.len())].find(char::is_whitespace)
    {
        start += ws + 1;
    }
    let mut end = (byte_pos + match_len + 76).min(text.len());
    while end < text.len() && !text.is_char_boundary(end) {
        end += 1;
    }
    let slice = text[start..end].trim();
    let prefix = if start > 0 { "…" } else { "" };
    let suffix = if end < text.len() { "…" } else { "" };
    format!("{prefix}{slice}{suffix}")
}

fn extract_file_pages(path: &Path, kind: &str) -> Option<Vec<String>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let kind_up = kind.to_ascii_uppercase();

    if ext == "pdf" || kind_up == "PDF" {
        return extract_pdf_pages(path);
    }
    if ext == "pptx" || kind_up == "PPTX" {
        return extract_page_doc(crate::preview::PageSource::Pptx(path.to_path_buf()));
    }
    if ext == "docx" || kind_up == "DOCX" {
        return extract_page_doc(crate::preview::PageSource::Docx(path.to_path_buf()));
    }
    if matches!(ext.as_str(), "html" | "htm" | "xhtml") || kind_up == "HTML" {
        let meta = fs::metadata(path).ok()?;
        if meta.len() > MAX_TEXT_FILE_BYTES {
            return None;
        }
        let raw = fs::read_to_string(path).ok()?;
        let plain = crate::api::strip_html_plain(&raw);
        return Some(vec![truncate_chars(&plain, MAX_PAGE_CHARS)]);
    }
    if matches!(
        ext.as_str(),
        "txt"
            | "md"
            | "markdown"
            | "rs"
            | "py"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "java"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "cs"
            | "go"
            | "rb"
            | "php"
            | "sql"
            | "json"
            | "toml"
            | "yaml"
            | "yml"
            | "xml"
            | "csv"
            | "css"
            | "sh"
            | "bash"
    ) {
        let meta = fs::metadata(path).ok()?;
        if meta.len() > MAX_TEXT_FILE_BYTES {
            return None;
        }
        let raw = fs::read_to_string(path).ok()?;
        return Some(vec![truncate_chars(&raw, MAX_PAGE_CHARS)]);
    }
    None
}

fn extract_page_doc(source: crate::preview::PageSource) -> Option<Vec<String>> {
    let doc = source.open().ok()?;
    let layouts = doc.layouts(|| true).ok()?;
    let pages: Vec<String> = layouts
        .into_iter()
        .take(MAX_PAGES_PER_DOC)
        .map(|l| {
            let joined = l
                .words
                .iter()
                .map(|w| w.text.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            truncate_chars(&joined, MAX_PAGE_CHARS)
        })
        .collect();
    Some(pages)
}

#[cfg(not(target_os = "android"))]
fn extract_pdf_pages(path: &Path) -> Option<Vec<String>> {
    extract_page_doc(crate::preview::PageSource::Pdf(path.to_path_buf()))
}

#[cfg(target_os = "android")]
fn extract_pdf_pages(_path: &Path) -> Option<Vec<String>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshots_round_trip_and_preserve_early_edits() {
        let mut idx = FullTextIndex::default();
        assert!(idx.upsert_note(4, 5, "Topic", "old"));
        assert!(!idx.upsert_note(4, 5, "Topic", "old"));
        idx.upsert_note(4, 6, "Other", "another");
        let raw = serde_json::to_vec(&idx.snapshot()).unwrap();
        let mut edited = FullTextIndex::default();
        edited.upsert_note(4, 5, "Topic", "newer");
        edited.merge_loaded(FullTextIndex::from_docs(
            serde_json::from_slice(&raw).unwrap(),
        ));
        assert_eq!(edited.len(), 2);
        assert_eq!(edited.search("newer", None, 2).len(), 1);
        assert!(edited.upsert_note(4, 5, "Topic", ""));
        assert!(!edited.upsert_note(4, 5, "Topic", ""));
    }
    #[test]
    fn files_are_read_in_order_and_unchanged_ones_skipped() {
        let dir = std::env::temp_dir().join(format!("rustzone-index-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let files: Vec<IndexFile> = (0..40)
            .map(|n| {
                let (path, kind) = if n % 4 == 0 {
                    let path = dir.join(format!("{n}.pdf"));
                    let pdf = crate::preview::listing::plain_text_to_pdf(&format!("word{n}"));
                    fs::write(&path, pdf).unwrap();
                    (path, "PDF")
                } else {
                    let path = dir.join(format!("{n}.txt"));
                    fs::write(&path, format!("word{n}")).unwrap();
                    (path, "TXT")
                };
                (1, n, format!("File {n}"), kind.to_owned(), path)
            })
            .collect();
        let docs = FullTextIndex::extract_file_docs(&files, &HashMap::new());
        #[cfg(not(target_os = "android"))]
        assert_eq!(docs.len(), 40);
        for (n, doc) in docs.iter().enumerate() {
            assert_eq!(doc.topic_id, n as u64);
            assert!(
                doc.pages[0].contains(&format!("word{n}")),
                "{:?}",
                doc.pages
            );
        }
        let mut index = FullTextIndex::default();
        for doc in docs {
            index.upsert_doc(doc);
        }
        fs::write(&files[5].4, "changed text").unwrap();
        let again = FullTextIndex::extract_file_docs(&files, &index.existing_file_meta());
        assert_eq!(again.iter().map(|d| d.topic_id).collect::<Vec<_>>(), [5]);
        fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn full_text_search_indexes_notes_and_text_files_with_snippets() {
        let mut idx = FullTextIndex::default();
        idx.upsert_note(
            10,
            101,
            "Lecture 3 Notes",
            "Database normalization removes update anomalies in third normal form.",
        );
        let dir = std::env::temp_dir().join(format!("rz-ft-{}", std::process::id()));
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("week4.html");
        fs::write(
            &file,
            "<h1>Backpropagation</h1><p>Gradient descent updates neural network weights.</p>",
        )
        .unwrap();
        assert!(idx.index_file(10, 102, "Week 4 Slides", "HTML", &file));
        // Second call with unchanged mtime/size is a no-op
        assert!(!idx.index_file(10, 102, "Week 4 Slides", "HTML", &file));

        let hits = idx.search("gradient descent", Some(10), 10);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].topic_id, 102);
        assert!(hits[0].snippet.contains("Gradient descent"));

        let note_hits = idx.search("third normal", None, 10);
        assert_eq!(note_hits.len(), 1);
        assert!(note_hits[0].is_note);
        assert_eq!(note_hits[0].topic_id, 101);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn numbers_inside_files_are_whole() {
        let mut index = FullTextIndex::default();
        index.upsert_note(1, 1, "Paris", "The café in CTEC2711");
        index.upsert_note(1, 2, "Paris", "The café in week 1");
        let hits = index.search("café 1", None, 9);
        assert_eq!(hits.iter().map(|h| h.topic_id).collect::<Vec<_>>(), [2]);
        assert_eq!(find_word(b"CTEC2711 task 1", b"1"), Some(14));
        assert_eq!(find_word(b"CTEC2711", b"1"), None);
        assert_eq!(find_word(b"Week 41, week 4", b"week 4"), Some(9));
    }
}

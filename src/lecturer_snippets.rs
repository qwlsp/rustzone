//! Reusable lecturer feedback snippets persisted in `RUSTZONE_STUDY_DIR`.
use crate::cache;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct FeedbackSnippet {
    pub label: String,
    pub body: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SnippetStore {
    pub items: Vec<FeedbackSnippet>,
}

impl Default for SnippetStore {
    fn default() -> Self {
        Self {
            items: vec![
                FeedbackSnippet {
                    label: "Great structure".into(),
                    body: "Well-structured work with clear reasoning throughout.".into(),
                },
                FeedbackSnippet {
                    label: "Add citations".into(),
                    body: "Please include references to support your claims and methodology."
                        .into(),
                },
                FeedbackSnippet {
                    label: "Edge cases".into(),
                    body: "Good core solution, but consider handling boundary and error cases."
                        .into(),
                },
                FeedbackSnippet {
                    label: "More depth".into(),
                    body: "Expand on the critical analysis and justify your design choices.".into(),
                },
            ],
        }
    }
}

impl SnippetStore {
    pub fn path() -> PathBuf {
        cache::study_dir().join("feedback_snippets.json")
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

    pub fn add(&mut self, label: String, body: String) -> bool {
        let label = label.trim().to_owned();
        let body = body.trim().to_owned();
        if label.is_empty() || body.is_empty() {
            return false;
        }
        self.items.push(FeedbackSnippet { label, body });
        self.save();
        true
    }

    pub fn remove(&mut self, idx: usize) {
        if idx < self.items.len() {
            self.items.remove(idx);
            self.save();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_snippets_are_populated() {
        let store = SnippetStore::default();
        assert!(store.items.len() >= 4);
    }
}

use crate::api::{Topic, percent_decode};
use rune::TextEdit;
use std::{cell::RefCell, collections::HashMap, sync::Arc};

#[derive(Default)]
pub(crate) struct CourseSearch {
    pub edit: TextEdit,
    pub files_return: Option<TextEdit>,
    pub previous: String,
    pub topics: Vec<SearchTopic>,
    by_id: HashMap<u64, usize>,
    file_order: Vec<usize>,
    files: RefCell<Option<(String, Arc<Vec<usize>>)>>,
}

pub(crate) struct SearchTopic {
    pub topic: Arc<Topic>,
    pub folder: Arc<str>,
    key: String,
}

impl CourseSearch {
    pub fn reset_index(&mut self) {
        self.topics.clear();
        self.by_id.clear();
        self.file_order.clear();
        self.files.get_mut().take();
    }

    pub fn add(&mut self, topic: Arc<Topic>, folder: Arc<str>, kind: &str) {
        let name = if topic.file() {
            let path = topic.url.split(['?', '#']).next().unwrap_or_default();
            percent_decode(path.rsplit('/').next().unwrap_or_default())
        } else {
            String::new()
        };
        let key = format!("{} {name} {kind} {folder}", topic.title).to_lowercase();
        self.by_id.insert(topic.topic_id, self.topics.len());
        self.topics.push(SearchTopic { topic, folder, key });
    }

    pub fn query(&self) -> &str {
        self.edit.text.trim()
    }

    pub fn matcher(&self) -> impl Fn(&SearchTopic) -> bool + use<> {
        let words: Vec<_> = self
            .query()
            .to_lowercase()
            .split_whitespace()
            .map(str::to_owned)
            .collect();
        move |item| words.iter().all(|word| item.key.contains(word))
    }

    // Keep the Files tab's sort order and active type filter.
    pub fn set_file_order(&mut self, rows: &[crate::ResourceRow]) {
        self.files.get_mut().take();
        self.file_order.clear();
        self.file_order.extend(rows.iter().map(|row| {
            self.by_id
                .get(&row.topic.topic_id)
                .copied()
                .unwrap_or(usize::MAX)
        }));
    }

    pub fn file_indices(&self, rows: &[crate::ResourceRow]) -> Arc<Vec<usize>> {
        let q = self.query();
        let mut cache = self.files.borrow_mut();
        if let Some((cached_q, indices)) = cache.as_ref()
            && cached_q == q
            && (!q.is_empty() || indices.len() == rows.len())
        {
            return indices.clone();
        }
        let indices: Arc<Vec<usize>> = if q.is_empty() {
            Arc::new((0..rows.len()).collect())
        } else {
            let matches = self.matcher();
            Arc::new(
                self.file_order
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &topic)| {
                        self.topics.get(topic).is_some_and(&matches).then_some(i)
                    })
                    .collect(),
            )
        };
        *cache = Some((q.to_owned(), indices.clone()));
        indices
    }

    pub fn order(&self, id: u64) -> usize {
        self.by_id.get(&id).copied().unwrap_or(usize::MAX)
    }
    pub fn folder(&self, id: u64) -> &str {
        self.by_id
            .get(&id)
            .and_then(|&i| self.topics.get(i))
            .map_or("", |item| &item.folder)
    }
}

impl crate::RustZone {
    pub(crate) fn course_search_visible(&self) -> bool {
        self.view == crate::View::Course
            && self.reader.is_none()
            && self.doc_preview.is_none()
            && self.assignment.is_none()
            && self.quiz.is_none()
            && (self.course_tab == crate::CourseTab::Files
                || (self.course_tab == crate::CourseTab::Content
                    && self.toc.is_some()
                    && self.lecturer.content_mode == crate::lecturer::ContentMode::Browse))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CourseTab, assignment_submission_tests::runtime, cache::ResourceSort};

    #[test]
    fn nested_course_search() {
        let mut rt = runtime();
        let s = &mut rt.state;
        s.toc = Some(Arc::new(serde_json::from_str(r#"{"Modules":[
            {"ModuleId":1,"Title":"Intro","Topics":[{"TopicId":1,"Title":"Start"}]},
            {"ModuleId":2,"Title":"Biology","Modules":[{"ModuleId":3,"Title":"Lab",
            "Topics":[{"TopicId":2,"Title":"Zebra","TypeIdentifier":"File","Url":"/content/4/Cell%20Map.pdf?token=secret"},
            {"TopicId":3,"Title":"Ant"}]}]}]}"#).unwrap()));
        s.module = Some(1);
        s.state.resource_sort = ResourceSort::Name;
        s.rebuild_rows();
        s.course_search.edit.text = "  LAB biology ".into();
        let indices = s.course_search.file_indices(&s.rows);
        assert_eq!(indices.as_slice(), &[0, 2]);
        assert_eq!(s.selected_content_topic().unwrap().topic_id, 2);
        s.course_search.edit.text = "map Cell PDF".into();
        assert_eq!(s.course_search.file_indices(&s.rows).as_slice(), &[2]);
        s.resource_filter = Some("LINK".into());
        s.rebuild_rows();
        assert!(s.course_search.file_indices(&s.rows).is_empty());
        assert_eq!(s.selected_content_topic().unwrap().topic_id, 2);
        s.course_search.edit.text = "secret".into();
        assert!(s.selected_content_topic().is_none());
        s.course_search.edit.clear();
        assert_eq!(s.selected_content_topic().unwrap().topic_id, 1);
    }

    #[test]
    fn course_search_layout() {
        for width in [360., 1280.] {
            for tab in [CourseTab::Content, CourseTab::Files] {
                let mut rt = runtime();
                rt.set_viewport((width, 800.), 1.);
                rt.update(|s, tx| {
                    s.open_course(s.courses[0].clone());
                    s.set_course_tab(tab);
                    s.course_search.edit.text = "test".into();
                    tx.instant();
                });
                rt.frame(0.1);
                let (field, _) = rt.presented("course/search").unwrap();
                let (clear, _) = rt.presented("course/search-clear").unwrap();
                assert!(
                    field[2] > 100.
                        && field[0] + field[2] <= clear[0]
                        && clear[0] + clear[2] <= width,
                    "{field:?} {clear:?}"
                );
            }
        }
    }

    #[test]
    #[ignore = "manual search timing"]
    fn course_search_timing() {
        let mut rt = runtime();
        let s = &mut rt.state;
        let mut toc: crate::api::Toc =
            serde_json::from_str(r#"{"Modules":[{"ModuleId":1,"Title":"Materials"}]}"#).unwrap();
        toc.modules[0].topics = (0..10000).map(|i| serde_json::from_value(serde_json::json!({"TopicId":i,"Title":format!("Lecture {i}"),"TypeIdentifier":"File","Url":"/content/notes.pdf"})).unwrap()).collect();
        s.toc = Some(Arc::new(toc));
        s.rebuild_rows();
        let start = std::time::Instant::now();
        for i in 0..100 {
            s.course_search.edit.text = format!("{i} lecture");
            assert!(!s.course_search.file_indices(&s.rows).is_empty());
        }
        eprintln!("10k files per query {:?}", start.elapsed() / 100);
    }
}

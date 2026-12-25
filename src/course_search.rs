use crate::{
    api::{Topic, percent_decode},
    search_rank::{Query, Searchable},
};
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
    /// What's typed, taken apart once for every name it's compared with.
    parsed: RefCell<(String, Arc<Query>)>,
    /// The course whose saved files were last read for searching inside them.
    pub read_inside: Option<u64>,
}

pub(crate) struct SearchTopic {
    pub topic: Arc<Topic>,
    pub folder: Arc<str>,
    text: Searchable,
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
        let text = Searchable::new(&topic.title, &name, kind, &folder);
        self.by_id.insert(topic.topic_id, self.topics.len());
        self.topics.push(SearchTopic {
            topic,
            folder,
            text,
        });
    }

    pub fn query(&self) -> &str {
        self.edit.text.trim()
    }

    pub fn searching(&self) -> bool {
        !self.query().is_empty()
    }

    fn parsed(&self) -> Arc<Query> {
        let q = self.query();
        let mut parsed = self.parsed.borrow_mut();
        if parsed.0 != q {
            *parsed = (q.to_owned(), Arc::new(Query::new(q)));
        }
        Arc::clone(&parsed.1)
    }

    /// The topics that match, best first. Ranks them all, so keep the result.
    pub fn best_topics(&self) -> impl Iterator<Item = &Arc<Topic>> {
        let found = self
            .parsed()
            .rank(self.topics.iter().map(|t| Some(&t.text)));
        found.into_iter().map(|at| &self.topics[at].topic)
    }

    /// Lights up what was typed in `shown`.
    pub fn highlights(&self, shown: &str) -> Vec<rune::Span> {
        if !self.searching() {
            return Vec::new();
        }
        let accent = crate::ui::rgb(crate::theme::palette().accent);
        let ranges = self.parsed().highlights(shown);
        ranges
            .into_iter()
            .map(|(start, end)| {
                let mut span = rune::Span::new(start, end);
                span.color = Some(accent);
                span
            })
            .collect()
    }

    // Keep the Files tab's active type filter, and its sort order between equal matches.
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
            let rows = self.file_order.iter();
            Arc::new(
                self.parsed()
                    .rank(rows.map(|&at| Some(&self.topics.get(at)?.text))),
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

    /// A frame, with whatever the background has sent first.
    fn pump(rt: &mut rune::Runtime<crate::RustZone>) {
        rt.update(|s, _| {
            while let Ok(msg) = s.rx_msg.try_recv() {
                if let crate::AppMsg::Ui(apply) = msg {
                    apply(s);
                }
            }
        });
        rt.frame(0.1);
    }

    #[test]
    fn best_matches_then_inside_files() {
        for width in [390., 1280.] {
            let mut rt = runtime();
            rt.set_viewport((width, 800.), 1.);
            let toc: crate::api::Toc = serde_json::from_str(r#"{"Modules":[{"ModuleId":1,"Title":"Labs","Topics":[
                {"TopicId":1,"Title":"Alpha Weel 4","TypeIdentifier":"File","Url":"/content/a.pdf"},
                {"TopicId":2,"Title":"Zulu Week 4","TypeIdentifier":"File","Url":"/content/z.pdf"},
                {"TopicId":3,"Title":"Reading","TypeIdentifier":"File","Url":"/content/r.docx"}]}]}"#).unwrap();
            rt.update(|s, _| {
                // Or the documents below, which have no files, are tidied away.
                s.is_demo_scene = true;
                s.open_course(s.courses[0].clone());
                s.set_course_tab(CourseTab::Files);
                let toc = Arc::new(toc);
                s.content_cache.insert(s.courses[0].id, Arc::clone(&toc));
                s.toc = Some(toc);
                s.state.resource_sort = ResourceSort::Name;
                s.rebuild_rows();
                let course_id = s.course.as_ref().unwrap().id;
                for (course_id, topic_id) in [(course_id, 2), (course_id, 3), (course_id + 1, 1)] {
                    s.full_text.upsert_doc(crate::full_text::IndexedDoc {
                        course_id,
                        topic_id,
                        title: "Reading".into(),
                        kind: "DOCX".into(),
                        is_note: false,
                        modified_secs: 0,
                        byte_len: 0,
                        pages: vec!["Read this in week 4.".into()],
                    });
                }
                s.course_search.edit.text = "week 4".into();
            });
            let titles = |s: &crate::RustZone| -> Vec<u64> {
                let found = s.course_search.file_indices(&s.rows);
                found.iter().map(|&ix| s.rows[ix].topic.topic_id).collect()
            };
            assert_eq!(titles(&rt.state), [2, 1]);
            for _ in 0..100 {
                pump(&mut rt);
                if rt.presented("inside/3/false").is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            // Below the names, and only what they don't already list from this course.
            let (inside, _) = rt.presented("inside/3/false").expect("inside files");
            let (last, _) = rt.presented("file-row/1").unwrap();
            assert!(inside[1] >= last[1] + last[3], "{last:?} {inside:?}");
            assert!(rt.presented("inside/2/false").is_none());
            assert!(rt.presented("inside/1/false").is_none());

            // With no names to list, Enter opens the first of these.
            rt.update(|s, _| s.course_search.edit.text = "read this".into());
            for _ in 0..100 {
                pump(&mut rt);
                if rt.presented("inside/2/false").is_some() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            rt.frame(2.);
            assert!(titles(&rt.state).is_empty());
            rt.click("course/search");
            rt.frame(0.1);
            rt.key(rune::KeyEvent {
                key: rune::Key::Enter,
                mods: Default::default(),
            });
            rt.frame(0.1);
            let opened = rt.state.doc_preview.as_ref().map(|p| p.topic.topic_id);
            assert!(matches!(opened, Some(2 | 3)), "{opened:?}");
            rt.update(|s, _| {
                s.doc_preview = None;
                s.course_search.edit.text = "week 4".into();
            });
            rt.frame(1.);

            rt.update(|s, _| {
                s.resource_filter = Some("PDF".into());
                s.rebuild_rows();
            });
            rt.frame(1.);
            assert!(rt.presented("inside/3/false").is_none());

            rt.update(|s, _| {
                s.resource_filter = None;
                s.rebuild_rows();
                s.course_search.edit.clear();
            });
            // The chosen sort is back. The demo course adds an assignment of its own.
            let mut all = titles(&rt.state);
            all.retain(|id| *id <= 3);
            assert_eq!(all, [1, 3, 2]);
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
        s.course_search.edit.text = "semaphroes week 4".into();
        let title = "The Bridge Problem — General Semaphores- Weel 4 Day 4";
        let start = std::time::Instant::now();
        for _ in 0..1000 {
            assert!(!s.course_search.highlights(title).is_empty());
        }
        eprintln!("highlights per title {:?}", start.elapsed() / 1000);
    }
}

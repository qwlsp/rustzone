//! Pictures for modules whose course has not opened, from the library that Brightspace offers
//! lecturers for theirs. Searches need no sign-in and send only a subject such as
//! "programming", never the module or anything about the learner.
use crate::{AppMsg, RustZone, api, cache};
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{
    collections::HashMap,
    io::{Read, Write},
    path::Path,
};

type Reply = ureq::http::Response<ureq::Body>;
/// What to search for and the category to accept.
type Subject = (String, String);

const LIBRARY: &str = "https://course-image-catalog.api.brightspace.com/images";
const PICTURES: &str = "https://s.brightspace.com/course-images/images/";
const AGENT: &str = concat!(
    "RustZone/",
    env!("CARGO_PKG_VERSION"),
    " (student desktop client)"
);

/// Words in a title, what to search for and the category a picture must be filed under. The
/// first match wins. A search for the words themselves finds spider webs for "web".
const SUBJECTS: [(&[&str], &str, &str); 5] = [
    (
        &["team", "project", "agile", "group", "professional"],
        "team project",
        "higher ed",
    ),
    (
        &["network", "networks", "networking"],
        "network",
        "computer",
    ),
    (
        &["mathematics", "maths", "math", "statistics", "calculus"],
        "mathematics",
        "mathematics",
    ),
    (
        &[
            "web",
            "software",
            "programming",
            "application",
            "applications",
            "app",
            "algorithms",
            "computer",
            "computing",
            "data",
            "database",
            "databases",
            "systems",
            "security",
            "cyber",
            "coding",
            "development",
        ],
        "programming",
        "computer science",
    ),
    (
        &[
            "business",
            "marketing",
            "finance",
            "economics",
            "management",
        ],
        "business",
        "business",
    ),
];

const GENERAL: [&str; 9] = [
    "introduction",
    "fundamental",
    "fundamentals",
    "advanced",
    "principles",
    "foundations",
    "concepts",
    "studies",
    "module",
];

/// What to search for and the category to accept. Any other subject is searched for by its
/// own name, and used only if the library has a category for it.
fn subject(title: &str) -> Option<Subject> {
    let title = title.to_lowercase();
    let words: Vec<&str> = title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    SUBJECTS
        .iter()
        .find(|(known, ..)| words.iter().any(|w| known.contains(w)))
        .map(|(_, search, category)| ((*search).into(), (*category).into()))
        .or_else(|| {
            let word = words
                .iter()
                .filter(|w| w.len() > 4 && !GENERAL.contains(w))
                .max_by_key(|w| w.len())?;
            Some(((*word).to_owned(), (*word).to_owned()))
        })
}

/// Addresses of the pictures filed under a category, without those of school children.
fn pictures(found: &Value, category: &str) -> Vec<String> {
    let entities = found["entities"].as_array().map_or(&[][..], Vec::as_slice);
    entities
        .iter()
        .filter(|entity| {
            let categories: Vec<_> = entity["properties"]["categories"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            categories.iter().any(|c| c.contains(category)) && !categories.contains(&"k12")
        })
        .filter_map(|entity| {
            entity["links"]
                .as_array()?
                .iter()
                .filter_map(|link| link["href"].as_str())
                .find(|url| {
                    url.starts_with(PICTURES) && url.ends_with("/tile-high-density-mid-size.jpg")
                })
                .map(str::to_owned)
        })
        .collect()
}

fn get(request: ureq::RequestBuilder<ureq::typestate::WithoutBody>) -> Result<Reply> {
    let response = request.header("User-Agent", AGENT).call()?;
    let status = response.status();
    ensure!(status.is_success(), "The library returned HTTP {status}");
    Ok(response)
}

/// The library's pictures for a subject.
fn search((search, category): &Subject) -> Result<Vec<String>> {
    // Not the client's own requests, which would add the session cookie.
    let request = api::network::shared_agent()
        .get(LIBRARY)
        .query("search", search)
        .query("pageSize", "30");
    let pictures = pictures(&get(request)?.body_mut().read_json()?, category);
    ensure!(!pictures.is_empty(), "No picture for {search}");
    Ok(pictures)
}

fn save(target: &Path, url: &str) -> Result<()> {
    let mut response = get(api::network::shared_agent().get(url))?;
    let mut bytes = Vec::new();
    let limit = 4 * 1024 * 1024;
    response
        .body_mut()
        .as_reader()
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() as u64 <= limit && image::guess_format(&bytes).is_ok(),
        "Not a picture"
    );
    cache::write_atomic(target, |file| Ok(file.write_all(&bytes)?))
}

/// Stands in for the course a module does not have yet. The top bit keeps it clear of real ones.
pub fn placeholder_id(label: &str) -> u64 {
    let hash = label.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, b| {
        (hash ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    hash | 1 << 63
}

impl RustZone {
    /// Shows saved pictures and fetches any that are missing. A saved one never changes.
    pub(crate) fn load_upcoming_images(&mut self) {
        if self.is_demo_scene || cfg!(test) {
            return;
        }
        let online = self.client.is_some() && !self.offline;
        // `nth` keeps modules of one subject from sharing a picture.
        let mut used: HashMap<Option<Subject>, usize> = HashMap::new();
        let mut missing: Vec<(u64, Option<Subject>, usize)> = Vec::new();
        for module in self.all_upcoming_modules() {
            let subject = subject(module.title());
            let place = used.entry(subject.clone()).or_default();
            let nth = *place;
            *place += 1;
            if let Some(path) = self.images.get(&module.id).cloned() {
                self.ensure_course_image_loaded(path);
            } else if !online || self.account.pictures.insert(module.id) {
                missing.push((module.id, subject, nth));
            }
        }
        if missing.is_empty() {
            return;
        }
        self.spawn_bg(move |tx, waker| {
            let send = |message| {
                let _ = tx.send_blocking(message);
                if let Some(w) = &waker {
                    w();
                }
            };
            let ids: Vec<u64> = missing.iter().map(|(id, ..)| *id).collect();
            // Modules of one subject share a search, also one that failed.
            let mut found: HashMap<Subject, Vec<String>> = HashMap::new();
            for (id, subject, nth) in missing {
                let mut path = cache::cached_course_image(id);
                if path.is_none()
                    && online
                    && let Some(subject) = subject
                {
                    let pictures = found
                        .entry(subject)
                        .or_insert_with_key(|subject| search(subject).unwrap_or_default());
                    // Without one the card keeps its plain tile, and the next refresh tries again.
                    let target = cache::cache_dir().join(format!("course-{id}.image"));
                    path = pictures
                        .get(nth % pictures.len().max(1))
                        .is_some_and(|url| save(&target, url).is_ok())
                        .then_some(target);
                }
                if let Some(path) = path {
                    send(AppMsg::CourseImage(id, path));
                }
            }
            if online {
                send(AppMsg::Ui(Box::new(move |s| {
                    for id in ids {
                        s.account.pictures.remove(&id);
                    }
                })));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;

    #[test]
    fn subjects_come_from_the_title_and_never_send_it() {
        let search = |title: &str| subject(title).map(|(search, _)| search);
        assert_eq!(
            search("Agile Development Team Project").unwrap(),
            "team project"
        );
        assert_eq!(
            search("Web Application Development").unwrap(),
            "programming"
        );
        assert_eq!(search("Operating Systems and Networks").unwrap(), "network");
        assert_eq!(search("Introduction to Physics").unwrap(), "physics");
        assert_eq!(search("Art"), None);
    }

    #[test]
    fn only_pictures_filed_under_the_subject_are_used() {
        let entity = |id: &str, categories: &[&str], root: &str| {
            json!({"properties": {"categories": categories}, "links": [
                {"href": format!("{root}{id}/tile-low-density-max-size.jpg")},
                {"href": format!("{root}{id}/tile-high-density-mid-size.jpg")}
            ]})
        };
        let found = json!({"entities": [
            entity("spider", &["biology"], PICTURES),
            entity("children", &["computer science", "k12"], PICTURES),
            entity("elsewhere", &["computer science"], "https://example.com/"),
            entity("code", &["computer science"], PICTURES),
        ]});
        assert_eq!(
            pictures(&found, "computer science"),
            [format!("{PICTURES}code/tile-high-density-mid-size.jpg")]
        );
        assert!(pictures(&json!({}), "computer science").is_empty());
    }

    #[test]
    fn placeholders_are_stable_and_never_a_real_course() {
        let id = placeholder_id("CTEC2713C_2026_604");
        assert_eq!(id, placeholder_id("CTEC2713C_2026_604"));
        assert_ne!(id, placeholder_id("CTEC2712C_2026_603"));
        assert!(id > u64::from(u32::MAX));
    }

    /// Set RUSTZONE_PICTURES to a folder to keep the pictures.
    #[test]
    #[ignore]
    fn live_library_has_pictures() {
        let kept = std::env::var_os("RUSTZONE_PICTURES").map(PathBuf::from);
        let dir = kept.clone().unwrap_or_else(|| {
            std::env::temp_dir().join(format!("rustzone-pictures-{}", std::process::id()))
        });
        std::fs::create_dir_all(&dir).unwrap();
        for (nth, title) in [
            (0, "Agile Development Team Project"),
            (0, "Web Application Development"),
            (1, "Mobile Application Development"),
            (0, "Computer Networks"),
            (0, "Discrete Mathematics"),
        ] {
            let target = dir.join(format!("{title}.jpg"));
            let pictures = search(&subject(title).unwrap()).unwrap();
            save(&target, &pictures[nth % pictures.len()]).unwrap();
            assert!(target.metadata().unwrap().len() > 1000);
        }
        if kept.is_none() {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

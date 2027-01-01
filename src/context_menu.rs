//! Themed context actions shared by mouse, touch holds and keyboard menus.
use std::{borrow::Cow, path::PathBuf, sync::Arc};

use rune::{Cursor, El, Key, KeyEvent, PointerEvent, Tx, col, el, row, text};

use crate::{
    ContentPreview, Course, CourseTab, RustZone, Topic, View,
    api::{ActivityAttachment, ActivityPost, BASE, Deadline, DeadlineKind, Module},
    cache, motion, platform,
    quiz::QuizListItem,
    theme::palette,
    ui::{
        alt_key, cmd_key, divider_subtle, font_ui, fs, icon, modal_shadow, r_md, r_sm, rgb, tint,
    },
    views::calendar::{event_link, event_when},
    views::feeds::{GradeMenu, GradeTarget, format_compact_due},
};

#[derive(Clone)]
pub(crate) enum Target {
    Topic(u64, Arc<Topic>),
    DocPreview(u64, Arc<Topic>),
    Course(Course),
    Attachment {
        name: String,
        url: Option<String>,
    },
    LocalFile(PathBuf),
    Deadline(u64, Arc<Deadline>),
    /// An event in an imported calendar.
    Event(u64, Arc<crate::ics::Event>),
    /// An imported calendar.
    Calendar(u64),
    /// An announcement: its course and its own number.
    News(u64, u64),
    Post(u64, Arc<ActivityPost>),
    /// A file or link on a post. LearningZone's own files have a topic to act on.
    PostFile(ActivityAttachment, Arc<Topic>),
    Grade(Arc<GradeMenu>),
    Quiz(Arc<QuizListItem>),
    /// A content folder in the open course.
    Folder(u64, String),
    Notice {
        key: String,
        course: u64,
        title: String,
        unread: bool,
    },
    Workspace,
}

pub(crate) struct ContextMenu {
    target: Target,
    entries: Vec<Entry>,
    point: [f32; 2],
    touch: bool,
    selected: usize,
    /// Tells one opening from the next, so a new menu never slides over from the last one.
    serial: u64,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Open,
    Browser,
    Download,
    Reveal,
    CopyFile,
    CopyLink,
    CopyTitle,
    Pin,
    Complete,
    Notes,
    CopySelection,
    HighlightSelection,
    ToggleBookmark,
    ToggleMarks,
    ToggleTextMode,
    ResetZoom,
    ExportMarkdown,
    OpenExternal,
    Refresh,
    Settings,
    Home,
    Back,
    Forward,
    Search,
    Shortcuts,
    /// The item's course, at one of its tabs.
    GoTo(CourseTab),
    ShowInContent,
    Select,
    DownloadSelected,
    ClearSelection,
    DownloadAll,
    ToggleRead,
    MarkAllRead,
    Comment,
    CopyText,
    CopyDate,
    CopyScore,
    CopyFeedback,
    Review,
    WhatIf,
    Remove,
    CopyPlace,
    HideCalendar,
    Rename,
    Recolor,
}

struct Entry {
    action: Action,
    label: Cow<'static, str>,
    icon: &'static str,
    group: u8,
}

impl Entry {
    fn new(
        action: Action,
        label: impl Into<Cow<'static, str>>,
        icon: &'static str,
        group: u8,
    ) -> Self {
        Self {
            action,
            label: label.into(),
            icon,
            group,
        }
    }

    /// The keys that do the same thing, where the action has any.
    fn keys(&self, target: &Target) -> Option<String> {
        let cmd = cmd_key();
        match (target, self.action) {
            (Target::DocPreview(..), Action::CopySelection) => Some(format!("{cmd} C")),
            (Target::DocPreview(..), Action::ToggleBookmark) => Some(format!("{cmd} B")),
            (Target::DocPreview(..), Action::CopyFile) => Some("Y".into()),
            (Target::DocPreview(..), Action::ResetZoom) => Some("0".into()),
            (Target::Workspace, Action::Back) => Some(format!("{} ←", alt_key())),
            (Target::Workspace, Action::Forward) => Some(format!("{} →", alt_key())),
            (Target::Workspace, Action::Search) => Some(format!("{cmd} K")),
            (Target::Workspace, Action::Refresh) => Some(format!("{cmd} R")),
            (Target::Workspace, Action::Settings) => Some(format!("{cmd} ,")),
            (Target::Workspace, Action::Shortcuts) => Some("?".into()),
            _ => None,
        }
    }
}

fn files(count: usize) -> String {
    format!("Download {count} file{}", if count == 1 { "" } else { "s" })
}

pub fn topic_handler(
    course: u64,
    topic: Arc<Topic>,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| s.open_context_menu(Target::Topic(course, Arc::clone(&topic)), point, tx)
}

pub fn course_handler(course: Course) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| s.open_context_menu(Target::Course(course.clone()), point, tx)
}

pub fn attachment_handler(
    name: String,
    url: String,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        s.open_context_menu(
            Target::Attachment {
                name: name.clone(),
                url: Some(url.clone()),
            },
            point,
            tx,
        )
    }
}

pub fn submission_handler(
    name: String,
    url: Option<String>,
    ids: [u64; 4],
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        let url = url.clone().or_else(|| {
            s.client
                .as_ref()
                .map(|client| client.submission_file_url(ids[0], ids[1], ids[2], ids[3]))
        });
        s.open_context_menu(
            Target::Attachment {
                name: name.clone(),
                url,
            },
            point,
            tx,
        );
    }
}

pub fn local_file_handler(path: PathBuf) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| s.open_context_menu(Target::LocalFile(path.clone()), point, tx)
}

/// A row in the Files list, which can also be picked for a shared download.
pub fn file_handler(
    course: u64,
    topic: Arc<Topic>,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        let target = Target::Topic(course, Arc::clone(&topic));
        let mut entries = s.context_entries(&target);
        if !point.touch() {
            entries.extend(s.selection_entries(&topic));
        }
        s.show_context_menu(target, entries, point, tx);
    }
}

pub fn event_handler(
    calendar: u64,
    event: &Arc<crate::ics::Event>,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) + use<> {
    let event = Arc::clone(event);
    move |s, point, tx| s.open_context_menu(Target::Event(calendar, Arc::clone(&event)), point, tx)
}

pub fn calendar_handler(id: u64) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| s.open_context_menu(Target::Calendar(id), point, tx)
}

pub fn deadline_handler(
    course: u64,
    deadline: &Deadline,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) + use<> {
    let deadline = Arc::new(deadline.clone());
    move |s, point, tx| {
        s.open_context_menu(Target::Deadline(course, Arc::clone(&deadline)), point, tx)
    }
}

pub fn news_handler(course: u64, id: u64) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| s.open_context_menu(Target::News(course, id), point, tx)
}

pub fn post_handler(course: u64, ix: usize) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        let post = s.activity_cache.get(&course).and_then(|list| list.get(ix));
        if let Some(post) = post.cloned() {
            s.open_context_menu(Target::Post(course, Arc::new(post)), point, tx);
        }
    }
}

pub fn post_file_handler(
    attachment: ActivityAttachment,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        let topic = Arc::new(crate::attachment_topic(&attachment));
        s.open_context_menu(Target::PostFile(attachment.clone(), topic), point, tx)
    }
}

pub fn grade_handler(course: u64, key: String) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        if let Some(grade) = s.grade_menu(course, &key) {
            s.open_context_menu(Target::Grade(Arc::new(grade)), point, tx);
        }
    }
}

pub fn quiz_handler(course: u64, id: u64) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) {
    move |s, point, tx| {
        let quizzes = s.course_quizzes.get(&course);
        let quiz = quizzes.and_then(|list| list.iter().find(|q| q.quiz_id == id));
        if let Some(quiz) = quiz.cloned() {
            s.open_context_menu(Target::Quiz(Arc::new(quiz)), point, tx);
        }
    }
}

pub fn folder_handler(
    id: u64,
    title: &str,
) -> impl Fn(&mut RustZone, PointerEvent, &mut Tx) + use<> {
    let title = title.to_owned();
    move |s, point, tx| s.open_context_menu(Target::Folder(id, title.clone()), point, tx)
}

/// The page a piece of work has on LearningZone.
fn work_url(course: u64, kind: DeadlineKind, id: u64) -> Option<String> {
    match kind {
        DeadlineKind::Assignment => Some(format!(
            "/d2l/lms/dropbox/user/folder_submit_files.d2l?db={id}&ou={course}"
        )),
        DeadlineKind::Quiz => Some(format!(
            "/d2l/lms/quizzing/user/quiz_summary.d2l?qi={id}&ou={course}"
        )),
        DeadlineKind::Event => None,
    }
}

fn deadline_url(course: u64, d: &Deadline) -> Option<String> {
    if d.url.is_empty() {
        work_url(course, d.kind, d.id)
    } else {
        Some(d.url.clone())
    }
}

/// Menus are as wide as their longest row, within reason.
fn menu_width(entries: &[Entry], target: &Target, touch: bool) -> f32 {
    let measure = |label: &str, size| rune::text::measure(label, &[], font_ui(size, 500.0), None).0;
    let widest = entries
        .iter()
        .map(|entry| {
            let keys = entry.keys(target).filter(|_| !touch);
            measure(&entry.label, 13.0) + keys.map_or(0.0, |keys| 24.0 + measure(&keys, 11.5))
        })
        .fold(0.0, f32::max);
    // The icon, its gap and the padding on both sides.
    (widest + 17.0 + 11.0 + 20.0 + 12.0 + 2.0)
        .ceil()
        .clamp(196.0, 360.0)
}

/// Window-safe placement, including narrow windows and keyboard/safe-area insets.
fn placement(
    size: [f32; 2],
    insets: [f32; 4],
    point: [f32; 2],
    [width, height]: [f32; 2],
    sheet: bool,
) -> [f32; 4] {
    let [top, right, bottom, left] = insets;
    let x0 = left + 12.0;
    let y0 = top + 12.0;
    let available_w = (size[0] - x0 - right - 12.0).max(1.0);
    let available_h = (size[1] - y0 - bottom - 12.0).max(1.0);
    let w = available_w.min(if sheet { 480.0 } else { width });
    let h = height.min(available_h);
    let (x, y) = if sheet {
        (x0 + (available_w - w) * 0.5, y0 + available_h - h)
    } else {
        // Open to the other side only where the menu fits there; otherwise slide to stay inside.
        let x = if point[0] + w + 4.0 > x0 + available_w && point[0] - w >= x0 {
            point[0] - w
        } else {
            point[0] + 4.0
        };
        let y = if point[1] + h + 4.0 > y0 + available_h && point[1] - h >= y0 {
            point[1] - h
        } else {
            point[1] + 4.0
        };
        (
            x.clamp(x0, x0 + available_w - w),
            y.clamp(y0, y0 + available_h - h),
        )
    };
    [x, y, w, h]
}

impl RustZone {
    pub(crate) fn open_context_menu(&mut self, target: Target, point: PointerEvent, tx: &mut Tx) {
        let entries = self.context_entries(&target);
        self.show_context_menu(target, entries, point, tx);
    }

    fn show_context_menu(
        &mut self,
        target: Target,
        entries: Vec<Entry>,
        point: PointerEvent,
        tx: &mut Tx,
    ) {
        if entries.is_empty() {
            return;
        }
        self.context_opens += 1;
        self.context_menu = Some(ContextMenu {
            target,
            entries,
            // Rune already reports window points in the zoomed layout coordinate space.
            point: [point.window_x, point.window_y],
            touch: point.touch(),
            selected: 0,
            serial: self.context_opens,
        });
        tx.focus_when_shown("context/item/0", false);
    }

    pub fn open_workspace_context(&mut self, point: PointerEvent, tx: &mut Tx) {
        let target = if let Some(preview) = &self.doc_preview {
            Target::DocPreview(
                preview
                    .course_id
                    .or_else(|| self.course.as_ref().map(|c| c.id))
                    .unwrap_or(0),
                Arc::clone(&preview.topic),
            )
        } else if let Some(reader) = &self.reader {
            Target::Topic(
                reader
                    .course_id
                    .or_else(|| self.course.as_ref().map(|c| c.id))
                    .unwrap_or(0),
                Arc::clone(&reader.topic),
            )
        } else {
            Target::Workspace
        };
        self.open_context_menu(target, point, tx);
    }

    fn context_entries(&self, target: &Target) -> Vec<Entry> {
        use Action::*;
        let mut entries = Vec::new();
        match target {
            Target::Attachment { url, .. } => {
                entries.push(Entry::new(Open, "Open", "arrow", 0));
                entries.push(Entry::new(Download, "Download", "download", 0));
                if !cfg!(target_os = "android") {
                    entries.push(Entry::new(Reveal, "Show in folder", "folder", 0));
                    entries.push(Entry::new(CopyFile, "Copy file", "copy", 1));
                }
                if url.is_some() {
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 1));
                }
                entries.push(Entry::new(CopyTitle, "Copy filename", "type", 1));
            }
            Target::LocalFile(path) => {
                entries.push(Entry::new(Open, "Open", "arrow", 0));
                if !cfg!(target_os = "android") {
                    entries.push(Entry::new(Reveal, "Show in folder", "folder", 0));
                    entries.push(Entry::new(CopyFile, "Copy file", "copy", 1));
                }
                entries.push(Entry::new(CopyTitle, "Copy filename", "type", 1));
                if self
                    .staged_files()
                    .is_some_and(|files| files.contains(path))
                {
                    entries.push(Entry::new(Remove, "Remove", "trash", 2));
                }
            }
            Target::DocPreview(cid, topic) => {
                let has_selection = self.preview_selected_text().is_some();
                if has_selection {
                    entries.push(Entry::new(CopySelection, "Copy text", "copy", 0));
                    if *cid != 0 {
                        entries.push(Entry::new(HighlightSelection, "Highlight", "star", 0));
                    }
                }
                if let Some(prev) = &self.doc_preview {
                    let is_paged = prev.total_pages > 0;
                    if is_paged {
                        if *cid != 0 {
                            let cur_page = self.current_preview_page().unwrap_or(0);
                            let bookmarked =
                                self.annotations
                                    .is_bookmarked(*cid, topic.topic_id, cur_page);
                            entries.push(Entry::new(
                                ToggleBookmark,
                                if bookmarked {
                                    "Remove bookmark"
                                } else {
                                    "Bookmark page"
                                },
                                "book",
                                1,
                            ));
                            entries.push(Entry::new(
                                ToggleMarks,
                                if self.annotations_drawer_open {
                                    "Hide marks"
                                } else {
                                    "Marks"
                                },
                                "layers",
                                1,
                            ));
                        }
                        let can_text = !(cfg!(target_os = "android")
                            && matches!(prev.document, Some(crate::preview::PageDocument::Pdf(_))))
                            || prev.page_layouts.iter().any(|l| !l.words.is_empty());
                        if can_text {
                            entries.push(Entry::new(
                                ToggleTextMode,
                                if prev.text_mode { "Pages" } else { "Text view" },
                                "file_text",
                                1,
                            ));
                        }
                        if (prev.zoom - 1.0).abs() > 0.02 {
                            entries.push(Entry::new(ResetZoom, "Reset zoom", "search", 1));
                        }
                    }
                }
                if *cid != 0 {
                    entries.push(Entry::new(Notes, "Notes", "edit", 2));
                    entries.push(Entry::new(ExportMarkdown, "Export Markdown", "download", 2));
                    entries.push(Entry::new(
                        Pin,
                        if self.state.is_topic_pinned(*cid, topic.topic_id) {
                            "Unpin"
                        } else {
                            "Pin"
                        },
                        "star",
                        2,
                    ));
                }
                if self
                    .doc_preview
                    .as_ref()
                    .and_then(|p| p.local_path.as_ref())
                    .is_some()
                {
                    entries.push(Entry::new(OpenExternal, "Open externally", "external", 3));
                    if !cfg!(target_os = "android") {
                        entries.push(Entry::new(Reveal, "Show in folder", "folder", 3));
                        entries.push(Entry::new(CopyFile, "Copy file", "copy", 3));
                    }
                }
                if !topic.url.is_empty() {
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 3));
                }
            }
            Target::Topic(cid, topic) => {
                let reading = self.reader.as_ref().is_some_and(|r| {
                    r.topic.topic_id == topic.topic_id && r.topic.url == topic.url
                });
                if !topic.is_locked && !reading {
                    entries.push(Entry::new(Open, "Open", "arrow", 0));
                }
                if !topic.url.is_empty() {
                    entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                }
                // Announcements are read as topics, but have nothing to pin or finish.
                let listed = *cid != 0 && topic.topic_id != 0;
                if listed && self.can_show_in_content(*cid, topic.topic_id) {
                    entries.push(Entry::new(ShowInContent, "Show in content", "layers", 0));
                }
                entries.extend(self.file_entries(topic));
                if listed {
                    let pinned = self.state.is_topic_pinned(*cid, topic.topic_id);
                    entries.push(Entry::new(
                        Pin,
                        if pinned {
                            "Unpin from dashboard"
                        } else {
                            "Pin to dashboard"
                        },
                        if pinned { "star_filled" } else { "star" },
                        2,
                    ));
                    entries.push(Entry::new(Notes, "Notes", "edit", 2));
                }
                // LearningZone cannot take a completed topic back.
                if listed && !topic.is_completed() && !self.account.viewed.contains(&topic.topic_id)
                {
                    entries.push(Entry::new(
                        Complete,
                        if self.state.is_topic_completed(topic.topic_id) {
                            "Mark as incomplete"
                        } else {
                            "Mark as complete"
                        },
                        "check",
                        2,
                    ));
                }
                if !topic.url.is_empty() {
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 3));
                }
                entries.push(Entry::new(CopyTitle, "Copy title", "type", 3));
            }
            Target::PostFile(_, topic) => {
                entries.push(Entry::new(Open, "Open", "arrow", 0));
                entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                entries.extend(self.file_entries(topic));
                entries.push(Entry::new(CopyLink, "Copy link", "link", 3));
                entries.push(Entry::new(CopyTitle, "Copy name", "type", 3));
            }
            Target::Deadline(cid, d) => {
                match d.kind {
                    DeadlineKind::Assignment => {
                        entries.push(Entry::new(Open, "Open assignment", "file_text", 0));
                    }
                    DeadlineKind::Quiz => {
                        entries.push(Entry::new(Open, "Open quiz", "clipboard-check", 0));
                    }
                    // Events only have their page on LearningZone.
                    DeadlineKind::Event => {}
                }
                let linked = deadline_url(*cid, d).is_some();
                if linked {
                    entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                }
                entries.extend(self.course_entry(*cid, CourseTab::Activity));
                if linked {
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 2));
                }
                entries.push(Entry::new(CopyTitle, "Copy title", "type", 2));
                if d.due_date.is_some() {
                    entries.push(Entry::new(CopyDate, "Copy due date", "calendar", 2));
                }
            }
            Target::Event(id, event) => {
                entries.push(Entry::new(Open, "Show details", "calendar-day", 0));
                if event_link(event).is_some() {
                    entries.push(Entry::new(Browser, "Open link", "external", 0));
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 2));
                }
                entries.push(Entry::new(CopyTitle, "Copy title", "type", 2));
                entries.push(Entry::new(CopyDate, "Copy time", "clock", 2));
                if !event.place.is_empty() {
                    entries.push(Entry::new(CopyPlace, "Copy place", "place", 2));
                }
                if let Some(calendar) = self.calendars.get(*id) {
                    let label = format!("Hide {}", calendar.name);
                    let label = if label.chars().count() > 32 {
                        "Hide this calendar".to_owned()
                    } else {
                        label
                    };
                    entries.push(Entry::new(HideCalendar, label, "eye-off", 3));
                }
            }
            Target::Calendar(id) => {
                let Some(calendar) = self.calendars.get(*id) else {
                    return entries;
                };
                let (label, glyph) = if calendar.hidden {
                    ("Show", "eye")
                } else {
                    ("Hide", "eye-off")
                };
                entries.push(Entry::new(HideCalendar, label, glyph, 0));
                entries.push(Entry::new(Rename, "Rename", "type", 0));
                entries.push(Entry::new(Recolor, "Change colour", "edit", 0));
                if calendar.link.is_some() {
                    entries.push(Entry::new(Refresh, "Update now", "refresh", 1));
                }
                entries.push(Entry::new(Remove, "Remove from RustZone", "trash", 2));
            }
            Target::News(cid, id) => {
                let Some(item) = self.news_item(*cid, *id) else {
                    return entries;
                };
                entries.push(Entry::new(Open, "Read", "book", 0));
                let unread = self.new_announcements.contains(id);
                entries.push(Entry::new(
                    ToggleRead,
                    if unread {
                        "Mark as read"
                    } else {
                        "Mark as unread"
                    },
                    if unread { "eye" } else { "bell" },
                    1,
                ));
                if self.new_announcements.iter().any(|other| other != id) {
                    entries.push(Entry::new(MarkAllRead, "Mark all as read", "news", 1));
                }
                if !item.attachments.is_empty() && self.client.is_some() {
                    let label = files(item.attachments.len());
                    entries.push(Entry::new(DownloadAll, label, "download", 2));
                }
                entries.extend(self.course_entry(*cid, CourseTab::Activity));
                entries.push(Entry::new(CopyText, "Copy text", "copy", 3));
                entries.push(Entry::new(CopyTitle, "Copy title", "type", 3));
            }
            Target::Post(_, post) => {
                entries.push(Entry::new(Open, "Open in reader", "book", 0));
                entries.push(Entry::new(Comment, "Comments", "discussion", 0));
                let count = self.missing_post_files(post).len();
                if count > 0 && self.client.is_some() {
                    entries.push(Entry::new(DownloadAll, files(count), "download", 1));
                }
                if !post.text.trim().is_empty() {
                    entries.push(Entry::new(CopyText, "Copy text", "copy", 2));
                }
            }
            Target::Grade(grade) => {
                let (label, glyph) = match grade.target {
                    GradeTarget::Assignment(_) => ("Open assignment", "file_text"),
                    GradeTarget::Quiz(_) => ("Open quiz", "clipboard-check"),
                    GradeTarget::Details if grade.expanded => ("Hide details", "list"),
                    GradeTarget::Details => ("Show details", "list"),
                };
                entries.push(Entry::new(Open, label, glyph, 0));
                if self.grade_url(grade).is_some() {
                    entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                }
                entries.extend(self.course_entry(grade.course, CourseTab::Grades));
                let calculating = self.what_if_open && self.view == View::Course;
                if !calculating && self.courses.iter().any(|c| c.id == grade.course) {
                    entries.push(Entry::new(
                        WhatIf,
                        "What-If calculator",
                        "question-calculator",
                        1,
                    ));
                }
                if grade.score != "—" {
                    entries.push(Entry::new(CopyScore, "Copy mark", "copy", 2));
                }
                if grade.feedback.is_some() {
                    entries.push(Entry::new(CopyFeedback, "Copy feedback", "discussion", 2));
                }
                entries.push(Entry::new(CopyTitle, "Copy title", "type", 2));
            }
            Target::Quiz(quiz) => {
                entries.push(Entry::new(Open, "Open quiz", "clipboard-check", 0));
                if quiz.history.as_ref().is_some_and(|h| h.review.is_some()) {
                    entries.push(Entry::new(Review, "Review latest attempt", "eye", 0));
                }
                entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                entries.push(Entry::new(CopyLink, "Copy link", "link", 1));
                entries.push(Entry::new(CopyTitle, "Copy title", "type", 1));
                if quiz.due_date.is_some() {
                    entries.push(Entry::new(CopyDate, "Copy due date", "calendar", 1));
                }
            }
            Target::Folder(id, _) => {
                if self.module != Some(*id) {
                    entries.push(Entry::new(Open, "Open folder", "folder_open", 0));
                }
                let count = self.missing_folder_files(*id).len();
                if count > 0 && self.client.is_some() {
                    entries.push(Entry::new(DownloadAll, files(count), "download", 0));
                }
                entries.push(Entry::new(CopyTitle, "Copy folder name", "type", 1));
            }
            Target::Notice { course, unread, .. } => {
                if *unread {
                    entries.push(Entry::new(ToggleRead, "Mark as read", "eye", 0));
                }
                entries.extend(self.course_entry(*course, CourseTab::Activity));
                entries.push(Entry::new(CopyText, "Copy text", "copy", 2));
            }
            Target::Course(course) => {
                entries.push(Entry::new(Open, "Open course", "arrow", 0));
                entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                for (tab, label, glyph) in [
                    (CourseTab::Content, "Content", "layers"),
                    (CourseTab::Files, "Files", "folder"),
                    (CourseTab::Quizzes, "Quizzes", "clipboard-check"),
                    (CourseTab::Grades, "Grades", "grade"),
                ] {
                    entries.push(Entry::new(GoTo(tab), label, glyph, 1));
                }
                let pinned = self.state.pinned_courses.contains(&course.id);
                entries.push(Entry::new(
                    Pin,
                    if pinned { "Unpin course" } else { "Pin course" },
                    if pinned { "star_filled" } else { "star" },
                    2,
                ));
                entries.push(Entry::new(CopyLink, "Copy course link", "link", 2));
                entries.push(Entry::new(CopyTitle, "Copy course name", "type", 2));
            }
            Target::Workspace => {
                if self.can_navigate_back() {
                    entries.push(Entry::new(Back, "Back", "back", 0));
                }
                if self.can_navigate_forward() {
                    entries.push(Entry::new(Forward, "Forward", "arrow", 0));
                }
                if self.view != View::Courses {
                    entries.push(Entry::new(Home, "All courses", "home", 0));
                }
                entries.push(Entry::new(Search, "Search", "search", 1));
                entries.push(Entry::new(Refresh, "Refresh", "refresh", 1));
                if self.view == View::Announcements && !self.new_announcements.is_empty() {
                    entries.push(Entry::new(MarkAllRead, "Mark all as read", "news", 1));
                }
                if self.page_url().is_some() {
                    entries.push(Entry::new(Browser, "Open in browser", "external", 2));
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 2));
                }
                entries.push(Entry::new(Settings, "Settings", "settings", 3));
                entries.push(Entry::new(Shortcuts, "Keyboard shortcuts", "key", 3));
            }
        }
        entries
    }

    /// What can be done with a topic's file, wherever it is listed.
    fn file_entries(&self, topic: &Topic) -> Vec<Entry> {
        let mut entries = Vec::new();
        if !topic.file() || topic.is_locked {
            return entries;
        }
        // File actions validate the path on use. Avoid filesystem I/O on right-click.
        let cached = self.is_downloaded(topic);
        let fetchable = self.client.is_some() && !self.downloading.contains(&topic.topic_id);
        if !cached && fetchable {
            entries.push(Entry::new(Action::Download, "Download", "download", 1));
        }
        if !cfg!(target_os = "android") && (cached || fetchable) {
            entries.push(Entry::new(
                Action::OpenExternal,
                "Open in default app",
                "file",
                1,
            ));
            if cached {
                entries.push(Entry::new(Action::Reveal, "Show in folder", "folder", 1));
            }
            entries.push(Entry::new(Action::CopyFile, "Copy file", "copy", 1));
        }
        entries
    }

    /// Picking files in the Files list, and what to do with the ones already picked.
    fn selection_entries(&self, topic: &Topic) -> Vec<Entry> {
        let mut entries = Vec::new();
        let picked = self.selected_downloads.contains(&topic.topic_id);
        if topic.file()
            && !topic.is_locked
            && !self.is_downloaded(topic)
            && !self.downloading.contains(&topic.topic_id)
        {
            entries.push(Entry::new(
                Action::Select,
                if picked { "Deselect" } else { "Select" },
                if picked { "minus" } else { "plus" },
                4,
            ));
        }
        let count = self.selected_downloads.len();
        if count > 0 {
            entries.push(Entry::new(
                Action::DownloadSelected,
                format!("Download {count} selected"),
                "download",
                4,
            ));
            entries.push(Entry::new(
                Action::ClearSelection,
                "Clear selection",
                "close",
                4,
            ));
        }
        entries
    }

    fn is_downloaded(&self, topic: &Topic) -> bool {
        self.downloads
            .get_recorded(topic.topic_id, &cache::topic_revision(topic))
            .is_some()
    }

    /// The way to an item's course, unless that is already on screen.
    fn course_entry(&self, course: u64, tab: CourseTab) -> Option<Entry> {
        let here =
            self.view == View::Course && self.course.as_ref().is_some_and(|c| c.id == course);
        let label = if tab == CourseTab::Grades {
            "Course grades"
        } else {
            "Go to course"
        };
        (!here && self.courses.iter().any(|c| c.id == course))
            .then(|| Entry::new(Action::GoTo(tab), label, "cap", 1))
    }

    fn go_to_course(&mut self, course: u64, tab: CourseTab) -> bool {
        let course = self.courses.iter().find(|c| c.id == course).cloned();
        let found = course.is_some();
        if let Some(course) = course {
            self.notification_limit = 0;
            self.open_course_at(course, tab);
        }
        found
    }

    fn can_show_in_content(&self, course: u64, topic: u64) -> bool {
        let here = self.view == View::Course && self.course_tab == CourseTab::Content;
        !here
            && self.reader.is_none()
            && self.courses.iter().any(|c| c.id == course)
            && self
                .content_cache
                .get(&course)
                .is_some_and(|toc| toc.modules.iter().any(|m| m.find_topic(topic).is_some()))
    }

    fn news_item(&self, course: u64, id: u64) -> Option<&crate::api::NewsItem> {
        self.news_cache.get(&course)?.iter().find(|n| n.id == id)
    }

    fn mark_all_news_read(&mut self) {
        let ids = std::mem::take(&mut self.new_announcements);
        self.state.seen_announcements.extend(ids);
        #[cfg(not(test))]
        self.state.save();
        self.push_toast("Marked all announcements as read");
    }

    /// A post's own files that aren't on this device yet.
    fn missing_post_files(&self, post: &ActivityPost) -> Vec<Arc<Topic>> {
        post.attachments
            .iter()
            .map(crate::attachment_topic)
            .filter(|topic| topic.file() && !self.is_downloaded(topic))
            .map(Arc::new)
            .collect()
    }

    /// Everything in a folder, and the folders in it, that isn't on this device yet.
    fn missing_folder_files(&self, id: u64) -> Vec<Arc<Topic>> {
        fn collect<'a>(module: &'a Module, out: &mut Vec<&'a Topic>) {
            if module.is_locked || module.is_hidden {
                return;
            }
            out.extend(&module.topics);
            for child in &module.modules {
                collect(child, out);
            }
        }
        let mut topics = Vec::new();
        if let Some(toc) = &self.toc
            && let Some(module) = toc.modules.iter().find_map(|m| m.find(id))
        {
            collect(module, &mut topics);
        }
        topics
            .into_iter()
            .filter(|t| {
                t.file()
                    && !t.is_locked
                    && !t.is_hidden
                    && !self.downloading.contains(&t.topic_id)
                    && !self.is_downloaded(t)
            })
            .map(|t| Arc::new(t.clone()))
            .collect()
    }

    fn grade_url(&self, grade: &GradeMenu) -> Option<String> {
        match grade.target {
            GradeTarget::Assignment(id) => work_url(grade.course, DeadlineKind::Assignment, id),
            GradeTarget::Quiz(id) => work_url(grade.course, DeadlineKind::Quiz, id),
            GradeTarget::Details => None,
        }
    }

    /// Where the page on screen lives on LearningZone.
    fn page_url(&self) -> Option<String> {
        if let Some(quiz) = &self.quiz {
            work_url(quiz.course_id, DeadlineKind::Quiz, quiz.quiz_id)
        } else if let Some(a) = &self.assignment {
            work_url(a.course_id, DeadlineKind::Assignment, a.folder_id)
        } else if self.view == View::Course {
            self.course.as_ref().map(|c| format!("/d2l/home/{}", c.id))
        } else {
            None
        }
    }

    /// The files waiting to be handed in, in the form on screen.
    fn staged_files(&self) -> Option<&Vec<PathBuf>> {
        if let Some(a) = &self.assignment {
            return (!a.submitting).then_some(&a.selected_files);
        }
        let topic = self.selected_content_topic()?.topic_id;
        match self.content_previews.get(&topic) {
            Some(ContentPreview::Assignment { submit, .. }) if !submit.submitting => {
                Some(&submit.selected_files)
            }
            _ => None,
        }
    }

    fn unstage_file(&mut self, path: &PathBuf) {
        if let Some(a) = &mut self.assignment {
            a.selected_files.retain(|file| file != path);
        } else if let Some(topic) = self.selected_content_topic()
            && let Some(ContentPreview::Assignment { submit, .. }) =
                self.content_previews.get_mut(&topic.topic_id)
        {
            submit.selected_files.retain(|file| file != path);
        }
    }

    fn copy_text(&mut self, tx: &mut Tx, text: impl Into<String>, what: &str) {
        tx.copy(text.into());
        self.push_toast(format!("{what} copied"));
    }

    fn run_topic_action(&mut self, cid: u64, topic: Arc<Topic>, action: Action, tx: &mut Tx) {
        use Action::*;
        match action {
            Open => {
                if cid != 0 {
                    self.open_topic_in_course(Some(cid), topic);
                } else {
                    self.open_topic(topic);
                }
            }
            Browser => self.open_url(&topic.url),
            Download => self.resource(topic, false, false),
            OpenExternal => self.resource(topic, true, false),
            Reveal => self.resource(topic, false, true),
            CopyFile => self.yank_topic_file(topic),
            CopyLink => self.copy_text(tx, absolute_url(&topic.url), "Link"),
            CopyTitle => self.copy_text(tx, topic.title.clone(), "Title"),
            Pin => self.toggle_pin_topic_ui(cid, topic.topic_id),
            Notes => self.open_note_editor(cid, topic.topic_id, topic.title.clone()),
            Complete => self.toggle_topic_complete(cid, &topic),
            ShowInContent => {
                let here =
                    self.view == View::Course && self.course.as_ref().is_some_and(|c| c.id == cid);
                if here {
                    self.show_file_in_content(topic.topic_id);
                } else if self.go_to_course(cid, CourseTab::Content) {
                    self.focus_content_topic(topic.topic_id);
                }
            }
            Select => {
                let id = topic.topic_id;
                if !self.selected_downloads.remove(&id) {
                    self.selected_downloads.insert(id);
                }
            }
            DownloadSelected => self.download_resources(true),
            ClearSelection => self.selected_downloads.clear(),
            _ => {}
        }
    }

    fn run_context_action(&mut self, index: usize, tx: &mut Tx) {
        let Some(menu) = self.context_menu.take() else {
            return;
        };
        let Some(entry) = menu.entries.get(index).map(|e| e.action) else {
            return;
        };
        use Action::*;
        match menu.target {
            Target::Attachment { name, url } => {
                if entry == CopyTitle {
                    tx.copy(name);
                    self.push_toast("Filename copied");
                } else if let Some(url) = url {
                    match entry {
                        Open => self.open_assignment_file(name, url, false),
                        Download => self.open_assignment_file(name, url, true),
                        CopyFile => self.assignment_file_context_action(name, url, false),
                        Reveal => self.assignment_file_context_action(name, url, true),
                        CopyLink => {
                            tx.copy(absolute_url(&url));
                            self.push_toast("Link copied");
                        }
                        _ => {}
                    }
                } else {
                    self.push_toast("Offline — sign in to retrieve this submission file");
                }
            }
            Target::LocalFile(path) => match entry {
                Open => {
                    if let Err(error) = platform::open_target(&path) {
                        self.push_toast(format!("Could not open file: {error}"));
                    }
                }
                Reveal => {
                    if let Err(error) = platform::show_in_folder(&path) {
                        self.push_toast(format!("Could not show file: {error}"));
                    }
                }
                CopyFile => self.yank_file_to_clipboard(&path, "file", None),
                Remove => self.unstage_file(&path),
                CopyTitle => {
                    tx.copy(
                        path.file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                    );
                    self.push_toast("Filename copied");
                }
                _ => {}
            },
            Target::DocPreview(cid, topic) => match entry {
                CopySelection => {
                    if let Some(selected) = self.preview_selected_text() {
                        tx.copy(selected);
                        self.push_toast("Copied text");
                    }
                }
                HighlightSelection => self.highlight_preview("yellow"),
                ToggleBookmark => self.toggle_current_preview_bookmark(),
                ToggleMarks => self.annotations_drawer_open = !self.annotations_drawer_open,
                ToggleTextMode => self.toggle_preview_text(),
                ResetZoom => self.set_preview_zoom_target(0.0, None),
                Notes => self.open_note_editor(cid, topic.topic_id, topic.title.clone()),
                ExportMarkdown => self.export_course_revision_sheet(),
                Pin => self.toggle_pin_topic_ui(cid, topic.topic_id),
                OpenExternal => {
                    if let Some(path) = self.doc_preview.as_ref().and_then(|p| p.local_path.clone())
                        && let Err(e) = platform::open_target(&path)
                    {
                        self.push_toast(format!("Could not open file: {e}"));
                    }
                }
                Reveal => {
                    if let Some(path) = self.doc_preview.as_ref().and_then(|p| p.local_path.clone())
                        && let Err(e) = platform::show_in_folder(&path)
                    {
                        self.push_toast(format!("Could not show file: {e}"));
                    }
                }
                CopyFile => {
                    if let Some(path) = self.doc_preview.as_ref().and_then(|p| p.local_path.clone())
                    {
                        self.yank_file_to_clipboard(&path, &topic.title, None);
                    }
                }
                CopyLink => {
                    tx.copy(absolute_url(&topic.url));
                    self.push_toast("Link copied");
                }
                _ => {}
            },
            Target::Topic(cid, topic) => self.run_topic_action(cid, topic, entry, tx),
            Target::PostFile(attachment, topic) => match entry {
                Open => self.open_activity_attachment(attachment),
                _ => self.run_topic_action(0, topic, entry, tx),
            },
            Target::Deadline(cid, d) => match entry {
                Open if d.kind == DeadlineKind::Quiz => self.open_quiz(cid, d.id),
                Open => self.open_assignment(cid, d.id, None),
                Browser => {
                    if let Some(url) = deadline_url(cid, &d) {
                        self.open_url(&url);
                    }
                }
                GoTo(tab) => {
                    self.go_to_course(cid, tab);
                }
                CopyLink => {
                    if let Some(url) = deadline_url(cid, &d) {
                        self.copy_text(tx, absolute_url(&url), "Link");
                    }
                }
                CopyTitle => self.copy_text(tx, d.title.clone(), "Title"),
                CopyDate => {
                    let due = d.due_date.as_deref().map(format_compact_due);
                    self.copy_text(tx, due.unwrap_or_default(), "Due date");
                }
                _ => {}
            },
            Target::Event(id, event) => match entry {
                Open => self.calendars.show(id, event),
                Browser => {
                    if let Some(link) = event_link(&event) {
                        self.open_url(&link);
                    }
                }
                CopyLink => {
                    if let Some(link) = event_link(&event) {
                        self.copy_text(tx, link, "Link");
                    }
                }
                CopyTitle => self.copy_text(tx, event.title.clone(), "Title"),
                CopyDate => self.copy_text(tx, event_when(&event), "Time"),
                CopyPlace => self.copy_text(tx, event.place.clone(), "Place"),
                HideCalendar => self.toggle_calendar(id),
                _ => {}
            },
            Target::Calendar(id) => match entry {
                HideCalendar => self.toggle_calendar(id),
                Rename => {
                    self.start_renaming_calendar(id);
                    tx.focus("cal/rename", true);
                }
                Recolor => self.recolor_calendar(id),
                Refresh => self.refresh_calendars(true),
                Remove => self.remove_calendar(id),
                _ => {}
            },
            Target::News(cid, id) => match entry {
                Open => self.open_announcement(cid, id),
                ToggleRead => {
                    if self.new_announcements.remove(&id) {
                        self.state.seen_announcements.insert(id);
                    } else {
                        self.state.seen_announcements.remove(&id);
                        self.new_announcements.insert(id);
                    }
                    #[cfg(not(test))]
                    self.state.save();
                }
                MarkAllRead => self.mark_all_news_read(),
                GoTo(tab) => {
                    self.go_to_course(cid, tab);
                }
                DownloadAll => {
                    let files = self
                        .news_item(cid, id)
                        .map(|item| self.news_files(cid, item))
                        .unwrap_or_default();
                    for file in files {
                        self.open_assignment_file(file.name, file.url, true);
                    }
                }
                CopyText => {
                    let text = self.news_item(cid, id).map(|item| {
                        if item.body.text.trim().is_empty() {
                            crate::api::strip_html_plain(&item.body.html)
                        } else {
                            item.body.text.clone()
                        }
                    });
                    self.copy_text(tx, text.unwrap_or_default().trim(), "Text");
                }
                CopyTitle => {
                    let title = self.news_item(cid, id).map(|item| item.title.clone());
                    self.copy_text(tx, title.unwrap_or_default(), "Title");
                }
                _ => {}
            },
            Target::Post(cid, post) => match entry {
                Open => {
                    let date = post.published.as_deref().map(crate::api::format_iso_short);
                    self.read_announcement(
                        format!("{} — {}", post.author, date.unwrap_or_default()),
                        post.html.clone(),
                        format!("/d2l/home/{cid}"),
                    );
                }
                Comment => self.activity_window(cid, Some(&post.text)),
                DownloadAll => {
                    let files = self.missing_post_files(&post);
                    self.download_topics(files);
                }
                CopyText => self.copy_text(tx, post.text.trim(), "Text"),
                _ => {}
            },
            Target::Grade(grade) => match entry {
                Open => match grade.target {
                    GradeTarget::Assignment(id) => self.open_assignment(grade.course, id, None),
                    GradeTarget::Quiz(id) => self.open_quiz(grade.course, id),
                    GradeTarget::Details => {
                        self.expanded_grade =
                            (!grade.expanded).then(|| (grade.course, grade.key.clone()));
                    }
                },
                Browser => {
                    if let Some(url) = self.grade_url(&grade) {
                        self.open_url(&url);
                    }
                }
                GoTo(tab) => {
                    self.go_to_course(grade.course, tab);
                }
                WhatIf => {
                    let here = self.view == View::Course
                        && self.course.as_ref().is_some_and(|c| c.id == grade.course);
                    if here || self.go_to_course(grade.course, CourseTab::Grades) {
                        self.what_if_open = true;
                    }
                }
                CopyScore => self.copy_text(tx, grade.score.clone(), "Mark"),
                CopyFeedback => {
                    self.copy_text(tx, grade.feedback.clone().unwrap_or_default(), "Feedback");
                }
                CopyTitle => self.copy_text(tx, grade.title.clone(), "Title"),
                _ => {}
            },
            Target::Quiz(quiz) => {
                let url = work_url(quiz.course_id, DeadlineKind::Quiz, quiz.quiz_id);
                let url = url.unwrap_or_default();
                match entry {
                    Open => self.open_quiz(quiz.course_id, quiz.quiz_id),
                    Review => {
                        let attempt = quiz.history.as_ref().and_then(|h| h.review);
                        self.open_quiz_view(quiz.course_id, quiz.quiz_id, attempt);
                    }
                    Browser => self.open_url(&url),
                    CopyLink => self.copy_text(tx, absolute_url(&url), "Link"),
                    CopyTitle => self.copy_text(tx, quiz.name.clone(), "Title"),
                    CopyDate => {
                        let due = quiz.due_date.as_deref().map(format_compact_due);
                        self.copy_text(tx, due.unwrap_or_default(), "Due date");
                    }
                    _ => {}
                }
            }
            Target::Folder(id, title) => match entry {
                Open => self.select_module(Some(id)),
                DownloadAll => {
                    let files = self.missing_folder_files(id);
                    self.download_topics(files);
                }
                CopyTitle => self.copy_text(tx, title, "Folder name"),
                _ => {}
            },
            Target::Notice {
                key, course, title, ..
            } => match entry {
                ToggleRead => self.mark_notice_read(&key),
                GoTo(tab) => {
                    self.go_to_course(course, tab);
                }
                CopyText => self.copy_text(tx, title, "Text"),
                _ => {}
            },
            Target::Course(course) => match entry {
                Open => self.open_course(course),
                Browser => self.open_url(&format!("/d2l/home/{}", course.id)),
                Pin => {
                    self.state.toggle_pin_course(course.id);
                    self.send_pins();
                    self.rebuild_visible_courses();
                    self.bump_data_rev();
                }
                CopyLink => {
                    tx.copy(format!("{BASE}/d2l/home/{}", course.id));
                    self.push_toast("Course link copied");
                }
                CopyTitle => self.copy_text(tx, course.title(), "Course name"),
                GoTo(tab) => self.open_course_at(course, tab),
                _ => {}
            },
            Target::Workspace => match entry {
                Home => self.set_view(View::Courses),
                Refresh => self.refresh(),
                Settings => self.open_settings(),
                Back => self.navigate_back(),
                Forward => self.navigate_forward(),
                Search => self.open_palette(tx),
                Shortcuts => self.toggle_help(tx),
                MarkAllRead => self.mark_all_news_read(),
                Browser => {
                    if let Some(url) = self.page_url() {
                        self.open_url(&url);
                    }
                }
                CopyLink => {
                    if let Some(url) = self.page_url() {
                        self.copy_text(tx, absolute_url(&url), "Link");
                    }
                }
                _ => {}
            },
        }
    }

    pub fn context_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(menu) = &self.context_menu else {
            return false;
        };
        let count = menu.entries.len();
        let selected = tx
            .focused()
            .and_then(|key| key.rsplit('/').next()?.parse::<usize>().ok())
            .filter(|&index| index < count)
            .unwrap_or(menu.selected);
        let next = match event.key {
            Key::Escape => {
                self.context_menu = None;
                return true;
            }
            Key::Down => Some((selected + 1) % count),
            Key::Up => Some((selected + count - 1) % count),
            Key::Home => Some(0),
            Key::End => Some(count - 1),
            // A letter jumps to the next row that starts with it, as in native menus.
            Key::Text(ref typed) if typed.trim().chars().count() == 1 => {
                let typed = typed.to_lowercase();
                (1..=count)
                    .map(|step| (selected + step) % count)
                    .find(|&index| menu.entries[index].label.to_lowercase().starts_with(&typed))
            }
            Key::Enter => {
                self.run_context_action(selected, tx);
                return true;
            }
            Key::Tab => return false,
            _ => None,
        };
        if let Some(next) = next {
            if let Some(menu) = &mut self.context_menu {
                menu.selected = next;
            }
            let key = format!("context/item/{next}");
            tx.focus(&key, true);
            tx.scroll_into_view(key);
        }
        true // Keep application shortcuts from acting behind an open menu.
    }

    pub fn context_menu_view(&self, size: [f32; 2], insets: [f32; 4], mobile: bool) -> Option<El> {
        let menu = self.context_menu.as_ref()?;
        let p = palette();
        let entries = &menu.entries;
        let sheet = mobile && menu.touch;
        let row_h = (fs(13.0) * 1.4 + 12.0).max(if menu.touch { 48.0 } else { 30.0 });
        let groups = entries
            .windows(2)
            .filter(|pair| pair[0].group != pair[1].group)
            .count();
        // A sheet covers what was held, so it says what the actions are for.
        let header_h = if sheet { fs(13.0) * 1.4 + 20.0 } else { 0.0 };
        let height = header_h + 12.0 + entries.len() as f32 * row_h + groups as f32 * 9.0;
        let width = menu_width(entries, &menu.target, menu.touch);
        let [x, y, w, h] = placement(size, insets, menu.point, [width, height], sheet);
        let title = match &menu.target {
            Target::Attachment { name, .. } => name.as_str(),
            Target::LocalFile(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("File"),
            Target::Topic(_, topic) | Target::DocPreview(_, topic) => topic.title.as_str(),
            Target::PostFile(attachment, _) => attachment.name.as_str(),
            Target::Course(course) => course.title(),
            Target::Deadline(_, d) => d.title.as_str(),
            Target::Event(_, event) => event.title.as_str(),
            Target::Calendar(id) => self
                .calendars
                .get(*id)
                .map_or("Calendar", |c| c.name.as_str()),
            Target::News(cid, id) => self
                .news_item(*cid, *id)
                .map_or("Announcement", |item| item.title.as_str()),
            Target::Post(_, post) => post.author.as_str(),
            Target::Grade(grade) => grade.title.as_str(),
            Target::Quiz(quiz) => quiz.name.as_str(),
            Target::Folder(_, title) | Target::Notice { title, .. } => title.as_str(),
            Target::Workspace => "RustZone",
        };
        let mut items = col().w_full().padding(6.0);
        if sheet {
            items = items.child(
                row().w_full().h(header_h).px(10.0).items_center().child(
                    text(title)
                        .font(font_ui(13.0, 650.0))
                        .color(tint(p.foreground, 0xa8))
                        .truncate()
                        .min_w(0.0)
                        .grow(1.0),
                ),
            );
        }
        let mut previous = entries.first().map_or(0, |e| e.group);
        for (index, entry) in entries.iter().enumerate() {
            if entry.group != previous {
                items = items.child(el().w_full().h(1.0).my(4.0).fill(divider_subtle()));
            }
            previous = entry.group;
            let keys = entry.keys(&menu.target).filter(|_| !menu.touch);
            items = items.child(
                row()
                    .key(format!("context/item/{index}"))
                    .role("menuitem")
                    .label(entry.label.as_ref())
                    .focusable(true)
                    .w_full()
                    .h(row_h)
                    .px(10.0)
                    .gap(11.0)
                    .items_center()
                    .radius(r_sm())
                    .continuous_corners()
                    .hover_fill(tint(p.accent, 0x20))
                    .hover_motion(motion::menu_hover(), motion::menu_hover())
                    .focus_highlight(tint(p.accent, 0x28))
                    .cursor(Cursor::Pointer)
                    .child(icon(entry.icon, 17.0, tint(p.foreground, 0xb0)).shrink_by(0.0))
                    .child(
                        text(entry.label.as_ref())
                            .font(font_ui(13.0, 500.0))
                            .color(rgb(p.foreground))
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    )
                    .children(keys.map(|keys| {
                        text(keys)
                            .font(font_ui(11.5, 500.0))
                            .color(tint(p.foreground, 0x80))
                            .shrink_by(0.0)
                    }))
                    .on_press_tx(move |s: &mut RustZone, tx| s.run_context_action(index, tx)),
            );
        }
        // It grows out of the pointer, wherever along the card that is.
        let origin = [
            ((menu.point[0] - x) / w).clamp(0.0, 1.0),
            ((menu.point[1] - y) / h).clamp(0.0, 1.0),
        ];
        let card = col()
            .key("context/card")
            .transition(motion::menu_transition(origin, sheet))
            .transition_motion(motion::menu_enter(sheet), motion::menu_exit(sheet))
            .role("menu")
            .label(format!("{title} actions"))
            .absolute(x, y)
            .w(w)
            .h(h)
            .min_h(0.0)
            .fill(rgb(p.panel))
            // The usual rim fades out at the bottom, which loses the edge over dark panels.
            .border(1.0, tint(p.foreground, 0x26))
            .radius(r_md() + 3.0)
            .continuous_corners()
            .box_shadow(modal_shadow())
            .clip_rounded(r_md() + 3.0)
            .modal(true, |s: &mut RustZone| s.context_menu = None)
            .modal_secondary_repost(true)
            .modal_wheel_outside(true)
            .key_layer(|s: &mut RustZone, event, tx| s.context_key(event, tx))
            .child(
                col()
                    .key("context/scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(crate::ui::scroll_spec())
                    .child(items),
            );
        Some(
            el().key(format!("context/backdrop/{}", menu.serial))
                .transition(motion::backdrop_transition())
                .transition_motion(motion::menu_backdrop_enter(sheet), motion::menu_exit(sheet))
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .fill(tint(p.background, if sheet { 0x88 } else { 0x00 }))
                .child(card),
        )
    }
}

fn absolute_url(url: &str) -> String {
    if url.starts_with("https://") || url.starts_with("http://") {
        url.to_owned()
    } else {
        format!("{BASE}{url}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> RustZone {
        let mut s = RustZone::from_state(
            crate::cli::CliOptions {
                cookie: std::path::PathBuf::from("/tmp/rustzone-context-test-no-cookie"),
                initial_course: None,
                initial_page: None,
                benchmark: false,
                scroll_check: false,
                onboarding: false,
            },
            cache::AppState {
                onboarded: true,
                ..Default::default()
            },
        );
        crate::demo_scene_populate(&mut s);
        s
    }

    #[test]
    fn mobile_pills_fit_narrow_landscape_and_zoomed_layouts_with_large_fonts() {
        for (width, height) in [
            (240.0, 640.0),
            (320.0, 640.0),
            (390.0, 844.0),
            (640.0, 320.0),
        ] {
            for zoom in [1.0, 1.5, 2.0] {
                for font_size in [14.0, 22.0] {
                    for downloading in [false, true] {
                        let mut state = app();
                        state.ui_zoom = crate::zoom::UiZoom::new(zoom);
                        let mut theme = (*palette()).clone();
                        theme.font_size = font_size;
                        crate::theme::apply(theme);
                        let long_name = format!(
                            "{}_最终提交.zip",
                            "VeryLongSubmissionFilenameWithoutSpaces".repeat(8)
                        );
                        if downloading {
                            let id = state.transfers.begin(long_name);
                            state.transfers.update(id, 25_000, Some(100_000));
                        } else {
                            state.push_toast(format!("Copied {long_name}"));
                        }
                        let mut rt = rune::Runtime::new(
                            state,
                            crate::view,
                            (width, height),
                            rune::Env::new(true, 1.0),
                        );
                        rt.frame(0.0);
                        rt.settle_all();
                        rt.frame(0.0);
                        let elements = rt.elements();
                        let card = elements
                            .iter()
                            .find(|e| e.key.as_deref() == Some("app/toast-card"))
                            .unwrap();
                        let [x, y, w, h] = card.rect;
                        let vw = width / zoom;
                        let vh = height / zoom;
                        assert!(
                            x >= -0.1 && y >= -0.1 && x + w <= vw + 0.1 && y + h <= vh + 0.1,
                            "pill {:?} outside {vw}x{vh}, font={font_size}, download={downloading}",
                            card.rect
                        );
                        for e in &elements {
                            if e.key.as_deref().is_some_and(|key| {
                                (key.starts_with("download/") && !key.ends_with("/shimmer"))
                                    || key == "notification/message"
                            }) {
                                let [cx, cy, cw, ch] = e.rect;
                                assert!(
                                    cx >= x - 0.1
                                        && cy >= y - 0.1
                                        && cx + cw <= x + w + 0.1
                                        && cy + ch <= y + h + 0.1,
                                    "{:?} {:?} outside pill {:?}, font={font_size}, view={vw}x{vh}",
                                    e.key,
                                    e.rect,
                                    card.rect
                                );
                            }
                        }
                        let nav = elements
                            .iter()
                            .find(|e| e.key.as_deref() == Some("app/mobile-bottom-nav"))
                            .unwrap();
                        assert!(nav.rect[0] >= 0.0 && nav.rect[0] + nav.rect[2] <= vw + 0.1);
                    }
                }
            }
        }
    }

    #[test]
    fn long_status_badges_and_mobile_filter_capsules_stay_inside_the_screen() {
        fn badge_view(zoom: &f32, cx: &mut rune::Cx<f32>) -> El {
            cx.zoom(*zoom);
            col().w_full().h_full().padding(12.0).child(
                row()
                    .w_full()
                    .gap(8.0)
                    .flex_wrap()
                    .child(crate::ui::pill("Submitted", palette().green).key("badge/short"))
                    .child(
                        crate::ui::pill(
                            "VeryLongSubmissionFilenameWithoutAnySpacesOrBreaks_FinalVersion.docx",
                            palette().red,
                        )
                        .key("badge/long"),
                    ),
            )
        }
        for width in [240.0, 320.0, 390.0] {
            for zoom in [1.0, 2.0] {
                let mut theme = (*palette()).clone();
                theme.font_size = 22.0;
                crate::theme::apply(theme);
                let mut badges =
                    rune::Runtime::new(zoom, badge_view, (width, 640.0), rune::Env::new(true, 1.0));
                badges.frame(0.0);
                for badge in badges
                    .elements()
                    .iter()
                    .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("badge/")))
                {
                    assert!(
                        badge.rect[0] >= 0.0 && badge.rect[0] + badge.rect[2] <= width / zoom + 0.1,
                        "badge {:?} overflows {}",
                        badge.rect,
                        width / zoom
                    );
                }
                for view in [
                    View::Deadlines,
                    View::Announcements,
                    View::Grades,
                    View::Course,
                ] {
                    let mut state = app();
                    state.ui_zoom = crate::zoom::UiZoom::new(zoom);
                    state.view = view;
                    state.course = (view == View::Course).then(|| state.courses[0].clone());
                    state.course_tab = crate::CourseTab::Files;
                    state.toc = state.content_cache.get(&101).cloned();
                    state.rebuild_rows();
                    state
                        .grades_cache
                        .insert(101, vec![serde_json::from_str("{}").unwrap()]);
                    let mut theme = (*palette()).clone();
                    theme.font_size = 22.0;
                    crate::theme::apply(theme);
                    let mut rt = rune::Runtime::new(
                        state,
                        crate::view,
                        (width, 640.0),
                        rune::Env::new(true, 1.0),
                    );
                    rt.frame(0.0);
                    for item in rt.elements().iter().filter(|e| {
                        e.key.as_deref().is_some_and(|k| {
                            k.ends_with("segmented-glass")
                                || k == "app/course-bottom-nav"
                                || k == "files/filter"
                                || k == "files/sort"
                        })
                    }) {
                        assert!(
                            item.rect[0] >= -0.1
                                && item.rect[0] + item.rect[2] <= width / zoom + 0.1,
                            "{:?} {:?} overflows width {}, view={view:?}",
                            item.key,
                            item.rect,
                            width / zoom
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn download_pill_outlives_toast_timeout_then_switches_to_the_completion_message() {
        let mut state = app();
        let id = state.transfers.begin("Case 2.zip".into());
        state.transfers.update(id, 250, Some(1000));
        state.toast = Some((
            "Old notification".into(),
            std::time::Instant::now() - std::time::Duration::from_secs(10),
        ));
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (390.0, 844.0),
            rune::Env::new(true, 1.0),
        );
        rt.update(|s, tx| {
            s.poll(10.0, tx);
        });
        rt.frame(0.0);
        assert!(rt.state.toast.is_none());
        assert!(rt.find("download/percent").is_some());
        assert!(rt.find(&format!("download/progress/{id}/track")).is_some());
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(crate::AppMsg::TransferFinished {
                    id,
                    message: "Copied Case 2.zip".into(),
                })
                .unwrap();
            s.poll(11.0, tx);
        });
        rt.frame(0.0);
        assert_eq!(rt.state.toast.as_ref().unwrap().0, "Copied Case 2.zip");
        assert!(rt.find("download/percent").is_none());
    }

    #[test]
    fn submission_and_feedback_rows_offer_file_actions_instead_of_workspace_actions() {
        let mut state = app();
        state.assignment = Some(crate::AssignmentView {
            course_id: 101,
            folder_id: 42,
            topic: None,
            detail: Some(crate::api::AssignmentDetail {
                id: 42,
                course_id: 101,
                name: "Practical 3".into(),
                submitted: true,
                feedback_text: Some("Please see attached.".into()),
                feedback_attachments: vec![crate::api::FeedbackAttachment {
                    name: "Feedback.docx".into(),
                    url: "/d2l/common/viewFile.d2lfile/feedback".into(),
                }],
                submissions: vec![crate::api::SubmissionRecord {
                    id: 1,
                    files: vec![crate::api::SubmissionFile {
                        file_id: 7,
                        file_name: "LinkedList.docx".into(),
                        download_url: Some("/d2l/common/viewFile.d2lfile/submitted".into()),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }),
            instructions_doc: None,
            loading: false,
            submitting: false,
            error: None,
            success: None,
            selected_files: Vec::new(),
            expanded_rubrics: Default::default(),
            flow: Default::default(),
            pending_nav: None,
            drop_hover: false,
            show_submission_form: false,
        });
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 820.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        for (key, name) in [
            ("assign/fb-att/0", "Feedback.docx"),
            ("assign/prev/0/0", "LinkedList.docx"),
        ] {
            let (x, y) = rt.find(key).unwrap();
            rt.secondary_down(x, y);
            rt.secondary_up(x, y);
            rt.frame(0.0);
            let menu = rt
                .state
                .context_menu
                .as_ref()
                .expect("attachment has a context menu");
            assert!(
                matches!(&menu.target, Target::Attachment { name: actual, .. } if actual == name)
            );
            assert!(menu.entries.iter().any(|e| e.action == Action::CopyTitle));
            assert!(!menu.entries.iter().any(|e| e.action == Action::Settings));
            if !cfg!(target_os = "android") {
                assert!(menu.entries.iter().any(|e| e.action == Action::CopyFile));
                assert!(menu.entries.iter().any(|e| e.action == Action::Reveal));
            }
            rt.key(KeyEvent {
                key: Key::Escape,
                mods: Default::default(),
            });
            rt.frame(0.0);
            for _ in 0..30 {
                rt.frame(1.0 / 60.0);
            }
        }
        let entries = rt
            .state
            .context_entries(&Target::LocalFile(PathBuf::from("/tmp/selected.docx")));
        assert!(entries.iter().any(|e| e.action == Action::Open));
        assert!(entries.iter().any(|e| e.action == Action::CopyTitle));
        assert!(!entries.iter().any(|e| e.action == Action::Download));
    }

    #[test]
    fn mobile_hold_opens_context_without_opening_the_course_and_keyboard_dismisses_it() {
        let mut rt = rune::Runtime::new(
            app(),
            crate::view,
            (390.0, 844.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("course-card/101").unwrap();
        rt.touch(1, rune::TouchPhase::Started, x, y, 0.0);
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        let menu = rt.state.context_menu.as_ref().expect("hold opens menu");
        assert!(menu.touch);
        assert!(matches!(&menu.target, Target::Course(c) if c.id == 101));
        let last = menu.entries.len() - 1;
        let ([_, top, _, height], _) = rt.presented("context/card").unwrap();
        let ([_, first_y, ..], _) = rt.presented("context/item/0").unwrap();
        let ([_, last_y, _, last_h], _) = rt.presented(&format!("context/item/{last}")).unwrap();
        assert!(first_y - top > 30.0, "the sheet names what was held");
        assert!(last_y + last_h <= top + height && top + height <= 844.0);
        rt.touch(1, rune::TouchPhase::Ended, x, y, 0.7);
        rt.frame(1.0 / 60.0);
        assert!(rt.state.context_menu.is_some());
        assert!(
            rt.state.course.is_none(),
            "long-press release must not activate the row"
        );
        rt.key(KeyEvent {
            key: Key::Down,
            mods: Default::default(),
        });
        rt.frame(0.0);
        assert_eq!(rt.state.context_menu.as_ref().unwrap().selected, 1);
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.0);
        assert!(rt.state.context_menu.is_none());
    }

    #[test]
    fn moving_a_finger_to_scroll_cancels_the_menu_hold() {
        let mut rt = rune::Runtime::new(
            app(),
            crate::view,
            (390.0, 844.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("course-card/101").unwrap();
        rt.touch(1, rune::TouchPhase::Started, x, y, 0.0);
        rt.touch(1, rune::TouchPhase::Moved, x, y - 80.0, 0.1);
        for _ in 0..40 {
            rt.frame(1.0 / 60.0);
        }
        rt.touch(1, rune::TouchPhase::Ended, x, y - 80.0, 0.8);
        rt.frame(0.0);
        assert!(rt.state.context_menu.is_none());
    }

    #[test]
    fn files_align_actions_and_grid_opens_topic_menu() {
        use crate::cache::ResourceViewMode::{Compact, Grid, List};
        for mode in [List, Compact, Grid] {
            let mut state = app();
            state.course = Some(state.courses[0].clone());
            state.toc = state.content_cache.get(&101).cloned();
            state.view = View::Course;
            state.course_tab = crate::CourseTab::Files;
            state.state.resource_view_mode = mode;
            state.rebuild_rows();
            let mut file = state.rows.remove(0);
            let topic = Arc::make_mut(&mut file.topic);
            topic.type_identifier = "File".into();
            topic.url = "/content/test.pdf".into();
            topic.topic_id = 201;
            file.is_cached = true;
            let mut link = crate::ResourceRow {
                topic: Arc::clone(&file.topic),
                title: "Link".into(),
                folder: file.folder.clone(),
                kind: "LINK".into(),
                is_cached: false,
            };
            let topic = Arc::make_mut(&mut link.topic);
            topic.topic_id = 202;
            topic.type_identifier = "Link".into();
            state.rows = vec![file, link];
            let mut rt =
                rune::Runtime::new(state, crate::view, (1240., 820.), rune::Env::new(true, 1.));
            rt.frame(0.);
            rt.frame(0.8);
            if mode == Grid {
                let (x, y) = rt.find("file-grid/201").unwrap();
                let (next, _) = rt.find("file-grid/202").unwrap();
                assert!((140.0..210.0).contains(&(next - x)));
                assert!(rt.find("file-pin/201").is_none());
                rt.secondary_down(x, y);
                rt.secondary_up(x, y);
                rt.frame(1.);
                let menu = rt.state.context_menu.as_ref().unwrap();
                assert!(matches!(&menu.target, Target::Topic(101, topic) if topic.topic_id == 201));
                assert!(menu.entries.iter().any(|e| e.action == Action::Notes));
            } else {
                assert!(rt.find("file-dl/201").is_some() && rt.find("file-dl/202").is_none());
                for action in ["pin", "note"] {
                    let (x, _) = rt.find(&format!("file-{action}/201")).unwrap();
                    let (other, _) = rt.find(&format!("file-{action}/202")).unwrap();
                    assert!((x - other).abs() < 1.0, "{action} at {x} and {other}");
                }
            }
        }
    }

    #[test]
    fn dashboard_shows_more_content_in_steps_and_folds_back() {
        for width in [320., 390., 720., 840., 1272.] {
            let mut state = app();
            let toc = Arc::make_mut(state.content_cache.get_mut(&101).unwrap());
            let topics = &mut toc.modules[0].topics;
            for id in 0..157 {
                let mut topic = topics[0].clone();
                topic.topic_id = 8000 + id;
                topics.push(topic);
            }
            let mut rt =
                rune::Runtime::new(state, crate::view, (width, 9000.), rune::Env::new(true, 1.));
            rt.frame(0.);
            let shown = |rt: &rune::Runtime<RustZone>| {
                let cache = rt.state.dashboard_cache.borrow();
                cache.as_ref().unwrap().content_items.len()
            };
            assert_eq!(shown(&rt), 7);
            assert!(rt.find("dash/less").is_none());
            for (key, expected) in [("dash/more", 21), ("dash/more", 35), ("dash/less", 7)] {
                let (x, y) = rt.find(key).unwrap();
                assert!((0. ..=width).contains(&x), "{key} at {x} of {width}");
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.);
                assert_eq!(shown(&rt), expected, "width {width}");
            }
        }
    }

    #[test]
    fn content_filter_and_tabs_share_one_row() {
        for width in [
            320., 360., 390., 412., 480., 600., 720., 900., 1000., 1119., 1120., 1240., 1600.,
        ] {
            let mut rt =
                rune::Runtime::new(app(), crate::view, (width, 4000.), rune::Env::new(true, 1.));
            rt.frame(0.);
            for open in 0..4 {
                rt.click(&format!("dash/files-tab/{open}"));
                rt.frame(1.);
                let (filter, _) = rt.presented("dash/filter").unwrap();
                let mut right = filter[0] + filter[2];
                for ix in 0..4 {
                    let (tab, _) = rt.presented(&format!("dash/files-tab/{ix}")).unwrap();
                    let dy = tab[1] + tab[3] / 2. - filter[1] - filter[3] / 2.;
                    assert!(
                        dy.abs() < 2. && tab[0] >= right,
                        "{width}: {filter:?} {tab:?}"
                    );
                    right = tab[0] + tab[2];
                }
                let (head, _) = rt.presented("dash/content-head").unwrap();
                assert!(
                    right <= head[0] + head[2] - 9.,
                    "{width} {open}: {right} {head:?}"
                );
            }
        }
    }

    #[test]
    fn dashboard_content_filters_before_limiting_rows() {
        let mut state = app();
        let toc = Arc::make_mut(state.content_cache.get_mut(&101).unwrap());
        let topics = &mut toc.modules[0].topics;
        for ix in 0..9 {
            let mut topic = topics[0].clone();
            topic.topic_id = 5000 + ix;
            topic.last_modified_date = Some("2026-11-01T00:00:00Z".into());
            topic.url = format!("/content/{ix}.pdf");
            topics.push(topic);
        }
        let mut video = topics[0].clone();
        video.topic_id = 6000;
        video.url = "/content/lecture.mp4".into();
        video.last_modified_date = None;
        topics.push(video);
        let mut quiz = topics[0].clone();
        quiz.topic_id = 6001;
        quiz.url = "/d2l/lms/quizzing/quiz.d2l?qi=10".into();
        topics.push(quiz);
        let mut rt =
            rune::Runtime::new(state, crate::view, (1440., 1600.), rune::Env::new(true, 1.));
        rt.frame(0.);
        for (category, expected) in [("ASSESSMENTS", 2), ("MP4", 1), ("LINK", 2), ("all", 7)] {
            for key in ["dash/filter", &format!("dash/filter-{category}")] {
                let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.);
            }
            let cache = rt.state.dashboard_cache.borrow();
            let items = &cache.as_ref().unwrap().content_items;
            assert_eq!(items.len(), expected, "{category}");
            assert_eq!(
                rt.find("dash/new-yank/0").is_some(),
                matches!(category, "MP4" | "all")
            );
        }
        let (x, y) = rt.find("dash/more").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        rt.frame(0.);
        let cache = rt.state.dashboard_cache.borrow();
        let data = cache.as_ref().unwrap();
        assert_eq!((data.content_items.len(), data.content_total), (14, 14));
        drop(cache);
        assert!(rt.find("dash/more").is_none());
    }

    #[test]
    fn dashboard_includes_standalone_assessments_and_deduplicates_course_links() {
        let mut state = app();
        let assignment = |id, start: Option<&str>| crate::api::Deadline {
            id,
            course_id: 101,
            kind: crate::api::DeadlineKind::Assignment,
            title: format!("Assessment {id}"),
            start_date: start.map(str::to_owned),
            due_date: Some("2099-01-01T00:00:00Z".into()),
            url: String::new(),
            submitted: None,
            score: None,
            end_date: None,
        };
        state.deadlines_cache.insert(
            101,
            vec![
                assignment(601, Some("2026-12-20T12:00:00Z")),
                assignment(501, None),
            ],
        );
        let _ = state.dashboard(1440.);
        {
            let cache = state.dashboard_cache.borrow();
            let page = cache.as_ref().unwrap();
            assert_eq!(page.content_total, 4);
            assert!(
                matches!(&page.content_items[0].2, crate::DashboardItem::Assessment(d) if d.id == 601)
            );
        }
        state.dashboard_filter = Some("ASSESSMENTS".into());
        let _ = state.dashboard(1440.);
        assert_eq!(
            state
                .dashboard_cache
                .borrow()
                .as_ref()
                .unwrap()
                .content_total,
            2
        );
    }

    #[test]
    fn quiz_quick_links_open_in_the_app() {
        let mut state = app();
        let toc = Arc::make_mut(state.content_cache.get_mut(&101).unwrap());
        toc.modules[0].topics.push(
            serde_json::from_value(serde_json::json!({
                "TopicId": 7041076,
                "Title": "Mock Phase Test 1",
                "Url": "/d2l/common/dialogs/quickLink/quickLink.d2l?ou=101&type=quiz&rCode=A-1",
                "TypeIdentifier": "Link",
                "LastModifiedDate": "2099-12-16T02:50:19.240Z",
                "ToolItemId": 658147,
                "ActivityType": 4
            }))
            .unwrap(),
        );
        state.bump_data_rev();
        // It is listed as a quiz, dated by its link.
        let _ = state.dashboard(1273.);
        {
            let cache = state.dashboard_cache.borrow();
            let data = cache.as_ref().unwrap();
            assert!(
                matches!(&data.content_items[0].2, crate::DashboardItem::Assessment(d)
                    if d.id == 658147 && d.kind == crate::api::DeadlineKind::Quiz)
            );
            assert!(data.content_dates[0].is_some());
        }
        // Its own link, as opened from Recent, Pinned or the course, goes there too.
        state.open_course_topic(101, 7041076);
        assert_eq!(state.quiz.as_ref().unwrap().quiz_id, 658147);
    }

    #[test]
    fn assessments_survive_pagination_and_open_from_files_and_recent() {
        use crate::api::{Deadline, DeadlineKind};
        let mut state = app();
        let toc = Arc::make_mut(state.content_cache.get_mut(&101).unwrap());
        let topics = &mut toc.modules[0].topics;
        for id in 0..30 {
            let mut t = topics[0].clone();
            t.topic_id = 7000 + id;
            topics.push(t);
        }
        state.deadlines_cache.insert(
            101,
            (501..513)
                .map(|id| Deadline {
                    id,
                    course_id: 101,
                    kind: DeadlineKind::Assignment,
                    title: format!("Assessment {id}"),
                    start_date: (id != 512)
                        .then(|| format!("2026-12-{:02}T10:00:00Z", 10 + (id - 501))),
                    due_date: (id != 512).then(|| "2099-01-01T00:00:00Z".into()),
                    url: String::new(),
                    submitted: Some(id == 502),
                    score: None,
                    end_date: None,
                })
                .collect(),
        );
        state.course = Some(state.courses[0].clone());
        state.toc = state.content_cache.get(&101).cloned();
        state.state.resource_sort = crate::cache::ResourceSort::Modified;
        state.bump_data_rev();
        state.rebuild_rows();
        assert_eq!(
            state.rows.iter().filter(|r| r.kind == "ASSIGNMENT").count(),
            12
        );
        // Most recently published standalone assessment sorts to the top of Files (Recent).
        assert_eq!(state.rows[0].topic.dropbox_folder_id(), Some(511));
        for page in 0..4 {
            let mut seen = std::collections::HashSet::new();
            state.dashboard_page = page;
            let _ = state.dashboard(1273.);
            let cache = state.dashboard_cache.borrow();
            let data = cache.as_ref().unwrap();
            assert_eq!(data.content_total, 44);
            for (_, _, item) in &data.content_items {
                if let crate::DashboardItem::Assessment(d) = item {
                    assert!(seen.insert(d.id));
                }
            }
            if page == 0 {
                assert!(
                    matches!(&data.content_items[0].2, crate::DashboardItem::Assessment(d) if d.id == 511)
                );
            }
            if page == 3 {
                assert_eq!((data.content_items.len(), seen.len()), (44, 12));
            }
        }
        let topic = state
            .rows
            .iter()
            .find(|r| r.topic.dropbox_folder_id() == Some(502))
            .unwrap()
            .topic
            .clone();
        state.open_topic(topic);
        assert_eq!(state.assignment.as_ref().unwrap().folder_id, 502);
        state.dashboard_files_tab = 1;
        state.dashboard_page = 0;
        let _ = state.dashboard(1273.);
        assert!(
            matches!(&state.dashboard_cache.borrow().as_ref().unwrap().content_items[0].2, crate::DashboardItem::Topic(t) if t.dropbox_folder_id() == Some(502))
        );
        state.assignment = None;
        state.view = View::Course;
        state.course_tab = crate::CourseTab::Activity;
        let mut rt =
            rune::Runtime::new(state, crate::view, (1280., 1500.), rune::Env::new(true, 1.));
        rt.frame(0.);
        assert!(rt.find("course-dl/active/10").is_some());
        assert!(rt.find("course-dl/active/11").is_none());
        assert!(rt.find("course-dl/submitted/0").is_none());
        rt.click("course-dl/toggle-submitted");
        rt.frame(0.1);
        assert!(rt.find("course-dl/submitted/0").is_some());
        assert!(rt.find("course-dl/submitted/1").is_none());
        assert!(rt.find("course-dl/toggle-done").is_none());
    }

    #[test]
    fn demo_cleanup_keeps_real_recent_items() {
        let mut state = app();
        assert!(state.state.transient);
        let mut real = state.state.recent_topics[0].clone();
        real.course_id = 999;
        state.state.recent_topics.push(real);
        state.state.remove_demo_history();
        assert_eq!(state.state.recent_topics.len(), 1);
        assert_eq!(state.state.recent_topics[0].course_id, 999);
    }

    #[test]
    fn file_type_dropdown_selects_and_resets() {
        for size in [(1240., 820.), (390., 844.)] {
            let mut state = app();
            state.course = Some(state.courses[0].clone());
            state.toc = state.content_cache.get(&101).cloned();
            state.view = View::Course;
            state.course_tab = crate::CourseTab::Files;
            state.rebuild_rows();
            let count = state.rows.len();
            let kind = state.available_kinds[0].clone();
            let mut rt = rune::Runtime::new(state, crate::view, size, rune::Env::new(true, 1.0));
            rt.frame(0.);
            for key in [
                "files/filter",
                &format!("files/filter-{kind}"),
                "files/filter",
                "files/filter-all",
            ] {
                let (x, y) = rt
                    .find(key)
                    .unwrap_or_else(|| panic!("missing {key} at {size:?}"));
                rt.pointer_down(x, y);
                rt.pointer_up(x, y);
                rt.frame(0.);
                if key == "files/filter" {
                    assert!(rt.state.resource_filters_open);
                } else if key != "files/filter-all" {
                    assert_eq!(rt.state.resource_filter.as_ref(), Some(&kind));
                    assert!(rt.state.rows.iter().all(|r| r.kind == kind));
                }
            }
            assert!(!rt.state.resource_filters_open);
            assert!(rt.state.resource_filter.is_none());
            assert_eq!(rt.state.rows.len(), count);
        }
    }

    #[test]
    fn file_context_menu_opens_notes_and_outside_click_only_dismisses() {
        let mut state = app();
        state.course = Some(state.courses[0].clone());
        state.toc = state.content_cache.get(&101).cloned();
        state.view = View::Course;
        state.course_tab = crate::CourseTab::Files;
        state.rebuild_rows();
        let mut rt = rune::Runtime::new(
            state,
            crate::view,
            (1240.0, 820.0),
            rune::Env::new(true, 1.0),
        );
        rt.frame(0.0);
        let (x, y) = rt.find("file-row/1001").unwrap();
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.0);
        let menu = rt
            .state
            .context_menu
            .as_ref()
            .expect("file has context actions");
        assert!(matches!(&menu.target, Target::Topic(101, topic) if topic.topic_id == 1001));
        let notes = menu
            .entries
            .iter()
            .position(|entry| entry.action == Action::Notes)
            .unwrap();
        let (nx, ny) = rt.find(&format!("context/item/{notes}")).unwrap();
        // Keep the test independent of local study data.
        rt.state
            .note_previews
            .insert((101, 1001), Some(String::new()));
        rt.pointer_down(nx, ny);
        rt.pointer_up(nx, ny);
        rt.frame(0.0);
        assert!(rt.state.context_menu.is_none());
        assert!(rt.state.note_editor.is_some());
        // Drop the editor without saving: this test never writes user notes.
        rt.state.note_editor = None;
        rt.update(|_, _| {});
        rt.frame(0.0);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.0);
        assert!(rt.state.context_menu.is_some());
        rt.pointer_down(1.0, 1.0);
        rt.pointer_up(1.0, 1.0);
        rt.frame(0.0);
        assert!(rt.state.context_menu.is_none());
        assert!(rt.state.course.is_some());
        assert!(rt.state.doc_preview.is_none());
    }

    #[test]
    fn locked_and_offline_files_only_offer_available_actions() {
        let s = app();
        let mut topic = s.content_cache[&101]
            .modules
            .iter()
            .find_map(|module| module.find_topic(1001))
            .unwrap()
            .clone();
        topic.is_locked = true;
        let entries = s.context_entries(&Target::Topic(101, Arc::new(topic)));
        assert!(
            !entries
                .iter()
                .any(|e| matches!(e.action, Action::Open | Action::Download | Action::CopyFile))
        );
        assert!(entries.iter().any(|e| e.action == Action::CopyTitle));
        assert!(entries.iter().any(|e| e.action == Action::Notes));
    }

    #[test]
    fn mouse_menu_tracks_pointer_at_display_scale_and_ui_zoom() {
        for (scale, zoom) in [(1.0, 1.0), (1.5, 1.25), (2.0, 2.0)] {
            let mut state = app();
            state.ui_zoom = crate::zoom::UiZoom::new(zoom);
            let mut rt = rune::Runtime::new(
                state,
                crate::view,
                (1200.0, 900.0),
                rune::Env::new(true, scale),
            );
            rt.frame(0.0);
            for (x, y) in [(180.0, 120.0), (1140.0 / zoom, 855.0 / zoom)] {
                rt.secondary_down(x, y);
                rt.secondary_up(x, y);
                rt.frame(0.0);
                rt.frame(0.1);
                let ([left, top, w, h], _) = rt.presented("context/card").unwrap();
                if x == 180.0 {
                    assert!((left - x - 4.0).abs() < 1.0);
                    // At the largest zoom it is too tall to start at the pointer.
                    let lowest = 900.0 / zoom - 12.0 - h;
                    assert!((top - (y + 4.0).min(lowest)).abs() < 1.0);
                } else {
                    assert!((left + w - x).abs() < 1.0);
                    assert!((top + h - y).abs() < 1.0);
                }
            }
        }
    }

    #[test]
    fn menus_fit_edges_small_windows_and_mobile_safe_areas() {
        for size in [
            [320.0, 568.0],
            [390.0, 844.0],
            [640.0, 360.0],
            [1240.0, 820.0],
            [240.0, 240.0],
        ] {
            for sheet in [false, true] {
                for point in [
                    [0.0, 0.0],
                    [size[0], size[1]],
                    [size[0] / 2.0, size[1] / 2.0],
                ] {
                    let [x, y, w, h] =
                        placement(size, [24.0, 0.0, 34.0, 0.0], point, [232.0, 650.0], sheet);
                    assert!(x >= 12.0 && y >= 36.0);
                    assert!(x + w <= size[0] - 12.0 + 0.01);
                    assert!(y + h <= size[1] - 46.0 + 0.01);
                }
            }
        }
    }

    fn open_menu<'a>(rt: &'a mut rune::Runtime<RustZone>, key: &str) -> &'a ContextMenu {
        let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing {key}"));
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        rt.frame(0.0);
        rt.state
            .context_menu
            .as_ref()
            .unwrap_or_else(|| panic!("no menu for {key}"))
    }

    fn has(menu: &ContextMenu, action: Action) -> bool {
        menu.entries.iter().any(|e| e.action == action)
    }

    fn run(rt: &mut rune::Runtime<RustZone>, action: Action) {
        let menu = rt.state.context_menu.as_ref().unwrap();
        let index = menu.entries.iter().position(|e| e.action == action);
        rt.click(&format!("context/item/{}", index.unwrap()));
        rt.frame(0.0);
    }

    fn escape(rt: &mut rune::Runtime<RustZone>) {
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.0);
        rt.frame(0.5);
    }

    /// The first row whose key has `depth` slashes and ends in a number.
    fn first_key(rt: &rune::Runtime<RustZone>, prefix: &str, depth: usize) -> String {
        rt.elements()
            .iter()
            .filter_map(|e| e.key.clone())
            .find(|k| {
                k.starts_with(prefix)
                    && k.matches('/').count() == depth
                    && k.rsplit('/').next().unwrap().parse::<u64>().is_ok()
            })
            .unwrap_or_else(|| panic!("nothing starts with {prefix}"))
    }

    #[test]
    fn menus_open_and_close_in_a_few_frames() {
        let mut rt =
            rune::Runtime::new(app(), crate::view, (1240., 820.), rune::Env::new(true, 1.));
        rt.frame(0.);
        open_menu(&mut rt, "course-card/101");
        rt.frame(0.07);
        let (_, opacity) = rt.presented("context/card").unwrap();
        assert!(opacity > 0.99, "still fading in at {opacity}");
        rt.key(KeyEvent {
            key: Key::Escape,
            mods: Default::default(),
        });
        rt.frame(0.);
        rt.frame(0.05);
        rt.frame(0.);
        assert!(
            rt.presented("context/backdrop/1")
                .is_none_or(|(_, o)| o < 0.01)
        );
    }

    #[test]
    fn announcements_toggle_read_from_their_menu() {
        let mut state = app();
        state.view = View::Announcements;
        state.news_cache.insert(
            101,
            vec![
                serde_json::from_value(serde_json::json!({
                    "Id": 77, "Title": "Room change", "IsPublished": true,
                    "Body": { "Text": "We moved.", "Html": "" }
                }))
                .unwrap(),
            ],
        );
        state.new_announcements.insert(77);
        state.bump_data_rev();
        let mut rt =
            rune::Runtime::new(state, crate::view, (1240., 1200.), rune::Env::new(true, 1.));
        rt.frame(0.);
        let key = first_key(&rt, "news/", 2);
        let id: u64 = key.rsplit('/').next().unwrap().parse().unwrap();
        let before = rt.state.new_announcements.contains(&id);
        let menu = open_menu(&mut rt, &key);
        assert!(matches!(menu.target, Target::News(_, n) if n == id));
        assert!(has(menu, Action::GoTo(CourseTab::Activity)));
        run(&mut rt, Action::ToggleRead);
        assert_ne!(rt.state.new_announcements.contains(&id), before);
        rt.frame(0.5);
        open_menu(&mut rt, &key);
        run(&mut rt, Action::ToggleRead);
        assert_eq!(rt.state.new_announcements.contains(&id), before);
    }

    #[test]
    fn deadlines_grades_and_quizzes_have_their_own_menus() {
        let mut state = app();
        state.view = View::Deadlines;
        let mut rt =
            rune::Runtime::new(state, crate::view, (1240., 1600.), rune::Env::new(true, 1.));
        rt.frame(0.);
        let row = first_key(&rt, "deadline/", 3);
        let menu = open_menu(&mut rt, &row);
        assert!(matches!(menu.target, Target::Deadline(..)));
        assert!(has(menu, Action::Open) && has(menu, Action::CopyTitle));
        escape(&mut rt);

        rt.update(|s, _| {
            s.set_view(View::Grades);
            s.grades_cache.insert(
                101,
                vec![
                    serde_json::from_value(serde_json::json!({
                        "GradeObjectIdentifier": "9",
                        "GradeObjectName": "Essay",
                        "DisplayedGrade": "72 %",
                        "Comments": { "Text": "Good work", "Html": "" }
                    }))
                    .unwrap(),
                ],
            );
            s.bump_data_rev();
        });
        rt.frame(0.5);
        let menu = open_menu(&mut rt, "grade/101/0");
        let Target::Grade(grade) = &menu.target else {
            panic!("not a grade");
        };
        assert_eq!(
            (grade.title.as_str(), grade.score.as_str()),
            ("Essay", "72 %")
        );
        assert!(has(menu, Action::CopyScore) && has(menu, Action::CopyFeedback));
        run(&mut rt, Action::WhatIf);
        assert!(rt.state.what_if_open && rt.state.course_tab == CourseTab::Grades);
    }

    #[test]
    fn folders_open_from_their_menu_and_a_course_jumps_to_its_tabs() {
        let mut rt =
            rune::Runtime::new(app(), crate::view, (1240., 820.), rune::Env::new(true, 1.));
        rt.frame(0.);
        open_menu(&mut rt, "course-card/101");
        run(&mut rt, Action::GoTo(CourseTab::Files));
        assert!(rt.state.view == View::Course && rt.state.course_tab == CourseTab::Files);
        rt.frame(0.5);
        let menu = open_menu(&mut rt, "file-row/1001");
        assert!(has(menu, Action::ShowInContent));
        run(&mut rt, Action::ShowInContent);
        assert!(rt.state.course_tab == CourseTab::Content);
        let module = rt.state.toc.as_ref().unwrap().modules[0].clone();
        rt.update(|s, _| s.module = None);
        let entries = rt
            .state
            .context_entries(&Target::Folder(module.module_id, module.title.clone()));
        assert!(entries.iter().any(|e| e.action == Action::Open));
    }

    #[test]
    fn typing_a_letter_jumps_to_the_matching_row() {
        let mut rt =
            rune::Runtime::new(app(), crate::view, (1240., 820.), rune::Env::new(true, 1.));
        rt.frame(0.);
        open_menu(&mut rt, "course-card/101");
        rt.key(KeyEvent {
            key: Key::Text("g".into()),
            mods: Default::default(),
        });
        rt.frame(0.);
        let menu = rt.state.context_menu.as_ref().unwrap();
        assert_eq!(menu.entries[menu.selected].label, "Grades");
    }

    #[test]
    fn no_menu_lists_an_action_twice_and_rows_fit_their_labels() {
        let s = app();
        let topic = s.content_cache[&101].modules[0].topics[0].clone();
        for target in [
            Target::Workspace,
            Target::Course(s.courses[0].clone()),
            Target::Topic(101, Arc::new(topic)),
        ] {
            let entries = s.context_entries(&target);
            for (ix, entry) in entries.iter().enumerate() {
                assert!(!entries[..ix].iter().any(|e| e.action == entry.action));
            }
            assert!(
                entries
                    .windows(2)
                    .all(|pair| pair[0].group <= pair[1].group)
            );
            assert!((196.0..=360.0).contains(&menu_width(&entries, &target, false)));
        }
    }
}

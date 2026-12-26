//! Themed context actions shared by mouse, touch holds and keyboard menus.
use std::{path::PathBuf, sync::Arc};

use rune::{Cursor, El, Key, KeyEvent, PointerEvent, Tx, col, el, row, text};

use crate::{
    Course, RustZone, Topic, View,
    api::BASE,
    cache, platform,
    theme::palette,
    ui::{divider_subtle, font_ui, fs, icon, modal_shadow, r_md, r_sm, rgb, tint},
};

#[derive(Clone)]
pub enum Target {
    Topic(u64, Arc<Topic>),
    DocPreview(u64, Arc<Topic>),
    Course(Course),
    Attachment { name: String, url: Option<String> },
    LocalFile(PathBuf),
    Workspace,
}

pub struct ContextMenu {
    target: Target,
    entries: Vec<Entry>,
    point: [f32; 2],
    touch: bool,
    selected: usize,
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
}

struct Entry {
    action: Action,
    label: &'static str,
    icon: &'static str,
    group: u8,
}

impl Entry {
    fn new(action: Action, label: &'static str, icon: &'static str, group: u8) -> Self {
        Self {
            action,
            label,
            icon,
            group,
        }
    }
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

/// Window-safe placement, including narrow windows and keyboard/safe-area insets.
fn placement(
    size: [f32; 2],
    insets: [f32; 4],
    point: [f32; 2],
    height: f32,
    sheet: bool,
) -> [f32; 4] {
    let [top, right, bottom, left] = insets;
    let x0 = left + 12.0;
    let y0 = top + 12.0;
    let available_w = (size[0] - x0 - right - 12.0).max(1.0);
    let available_h = (size[1] - y0 - bottom - 12.0).max(1.0);
    let w = available_w.min(if sheet { 480.0 } else { 232.0 });
    let h = height.min(available_h);
    let (x, y) = if sheet {
        (x0 + (available_w - w) * 0.5, y0 + available_h - h)
    } else {
        let x = if point[0] + w + 4.0 > x0 + available_w {
            point[0] - w
        } else {
            point[0] + 4.0
        };
        let y = if point[1] + h + 4.0 > y0 + available_h {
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
    pub fn open_context_menu(&mut self, target: Target, point: PointerEvent, tx: &mut Tx) {
        let entries = self.context_entries(&target);
        self.context_menu = Some(ContextMenu {
            target,
            entries,
            // Rune already reports window points in the zoomed layout coordinate space.
            point: [point.window_x, point.window_y],
            touch: point.touch(),
            selected: 0,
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
                self.course.as_ref().map_or(0, |c| c.id),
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
                entries.push(Entry::new(Open, "Open", "external", 0));
                entries.push(Entry::new(Download, "Download file", "download", 0));
                if !cfg!(target_os = "android") {
                    entries.push(Entry::new(Reveal, "Show in folder", "folder", 0));
                    entries.push(Entry::new(CopyFile, "Copy file", "copy", 1));
                }
                if url.is_some() {
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 1));
                }
                entries.push(Entry::new(CopyTitle, "Copy filename", "file_text", 1));
            }
            Target::LocalFile(_) => {
                entries.push(Entry::new(Open, "Open", "external", 0));
                if !cfg!(target_os = "android") {
                    entries.push(Entry::new(Reveal, "Show in folder", "folder", 0));
                    entries.push(Entry::new(CopyFile, "Copy file", "copy", 1));
                }
                entries.push(Entry::new(CopyTitle, "Copy filename", "file_text", 1));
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
                    entries.push(Entry::new(Notes, "Notes", "file_text", 2));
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
                if !topic.is_locked {
                    entries.push(Entry::new(Open, "Open", "external", 0));
                }
                if !topic.url.is_empty() {
                    entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                }
                if topic.file() && !topic.is_locked {
                    // File actions validate the path on use. Avoid filesystem I/O on right-click.
                    let cached = self
                        .downloads
                        .get_recorded(topic.topic_id, &cache::topic_revision(topic))
                        .is_some();
                    if !cached
                        && !self.downloading.contains(&topic.topic_id)
                        && self.client.is_some()
                    {
                        entries.push(Entry::new(Download, "Download file", "download", 0));
                    }
                    if cached && !cfg!(target_os = "android") {
                        entries.push(Entry::new(Reveal, "Show in folder", "folder", 0));
                    }
                    if !cfg!(target_os = "android")
                        && (cached
                            || (self.client.is_some()
                                && !self.downloading.contains(&topic.topic_id)))
                    {
                        entries.push(Entry::new(CopyFile, "Copy file", "copy", 1));
                    }
                }
                if !topic.url.is_empty() {
                    entries.push(Entry::new(CopyLink, "Copy link", "link", 1));
                }
                if topic.url.is_empty() || topic.is_locked {
                    entries.push(Entry::new(CopyTitle, "Copy title", "file_text", 1));
                }
                if *cid != 0 {
                    entries.push(Entry::new(
                        Pin,
                        if self.state.is_topic_pinned(*cid, topic.topic_id) {
                            "Unpin from dashboard"
                        } else {
                            "Pin to dashboard"
                        },
                        "star",
                        2,
                    ));
                    entries.push(Entry::new(Notes, "Notes", "file_text", 2));
                }
                // LearningZone cannot take a completed topic back.
                if !topic.is_completed() && !self.account.viewed.contains(&topic.topic_id) {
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
            }
            Target::Course(course) => {
                entries.push(Entry::new(Open, "Open course", "layers", 0));
                entries.push(Entry::new(Browser, "Open in browser", "external", 0));
                entries.push(Entry::new(
                    Pin,
                    if self.state.pinned_courses.contains(&course.id) {
                        "Unpin course"
                    } else {
                        "Pin course"
                    },
                    "star",
                    1,
                ));
                entries.push(Entry::new(CopyLink, "Copy course link", "link", 1));
            }
            Target::Workspace => {
                if self.view != View::Courses {
                    entries.push(Entry::new(Home, "All courses", "layers", 0));
                }
                entries.push(Entry::new(Refresh, "Refresh", "refresh", 0));
                entries.push(Entry::new(Settings, "Settings", "settings", 1));
            }
        }
        entries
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
            Target::Topic(cid, topic) => match entry {
                Open => {
                    if cid != 0 {
                        self.open_topic_in_course(Some(cid), topic);
                    } else {
                        self.open_topic(topic);
                    }
                }
                Browser => self.open_url(&topic.url),
                Download => self.resource(topic, false, false),
                Reveal => self.resource(topic, false, true),
                CopyFile => self.yank_topic_file(topic),
                CopyLink => {
                    tx.copy(absolute_url(&topic.url));
                    self.push_toast("Link copied");
                }
                CopyTitle => {
                    tx.copy(topic.title.clone());
                    self.push_toast("Title copied");
                }
                Pin => self.toggle_pin_topic_ui(cid, topic.topic_id),
                Notes => self.open_note_editor(cid, topic.topic_id, topic.title.clone()),
                Complete => {
                    self.toggle_topic_complete(cid, &topic);
                }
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
                _ => {}
            },
            Target::Workspace => match entry {
                Home => self.set_view(View::Courses),
                Refresh => self.refresh(),
                Settings => self.open_settings(),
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
        let row_h = (fs(13.0) * 1.4 + 12.0).max(if sheet || menu.touch { 48.0 } else { 32.0 });
        let groups = entries
            .windows(2)
            .filter(|pair| pair[0].group != pair[1].group)
            .count();
        let height = 12.0 + entries.len() as f32 * row_h + groups as f32 * 9.0;
        let [x, y, w, h] = placement(size, insets, menu.point, height, sheet);
        let title = match &menu.target {
            Target::Attachment { name, .. } => name.as_str(),
            Target::LocalFile(path) => path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("File"),
            Target::Topic(_, topic) | Target::DocPreview(_, topic) => topic.title.as_str(),
            Target::Course(course) => course.title(),
            Target::Workspace => "RustZone",
        };
        let mut items = col().w_full().padding(6.0);
        let mut previous = entries.first().map_or(0, |e| e.group);
        for (index, entry) in entries.iter().enumerate() {
            if entry.group != previous {
                items = items.child(el().w_full().h(1.0).my(4.0).fill(divider_subtle()));
            }
            previous = entry.group;
            items = items.child(
                row()
                    .key(format!("context/item/{index}"))
                    .role("menuitem")
                    .label(entry.label)
                    .focusable(true)
                    .w_full()
                    .h(row_h)
                    .px(12.0)
                    .gap(12.0)
                    .items_center()
                    .radius(r_sm())
                    .continuous_corners()
                    .hover_fill(tint(p.accent, 0x20))
                    .focus_highlight(tint(p.accent, 0x28))
                    .cursor(Cursor::Pointer)
                    .child(icon(entry.icon, 17.0, rgb(p.accent)))
                    .child(
                        text(entry.label)
                            .font(font_ui(13.0, 500.0))
                            .color(rgb(p.foreground))
                            .truncate()
                            .min_w(0.0)
                            .grow(1.0),
                    )
                    .on_press_tx(move |s: &mut RustZone, tx| s.run_context_action(index, tx)),
            );
        }
        let card = col()
            .key("context/card")
            .role("menu")
            .label(format!("{title} actions"))
            .absolute(x, y)
            .w(w)
            .h(h)
            .min_h(0.0)
            .fill(rgb(p.panel))
            .border_gradient(1.0, crate::ui::rim_colors().0, crate::ui::rim_colors().1)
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
            el().key("context/backdrop")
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
                let ([left, top, w, h], _) = rt.presented("context/card").unwrap();
                if x == 180.0 {
                    assert!((left - x - 4.0).abs() < 1.0);
                    assert!((top - y - 4.0).abs() < 1.0);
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
                    let [x, y, w, h] = placement(size, [24.0, 0.0, 34.0, 0.0], point, 650.0, sheet);
                    assert!(x >= 12.0 && y >= 36.0);
                    assert!(x + w <= size[0] - 12.0 + 0.01);
                    assert!(y + h <= size[1] - 46.0 + 0.01);
                }
            }
        }
    }
}

//! All lecturer attachment entry points use the same role, destination and duplicate checks.
use crate::{
    CourseTab, RustZone, View,
    lecturer::{ContentMode, Kind},
    lecturer_manage::ManageTab,
};
use rune::FileHandle;
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttachmentTarget {
    Feedback(u64, u64),
    Composer(Kind),
    Content(u64),
}

impl RustZone {
    pub fn attachment_target(&self) -> Option<AttachmentTarget> {
        let course = self.course.as_ref()?;
        if self.view != View::Course
            || !self.has_teaching_access(course.id)
            || self.lecturer.manage.loading
            || self.lecturer.publishing
            || self.assignment.is_some()
            || self.quiz.is_some()
            || self.reader.is_some()
            || self.doc_preview.is_some()
            || self.palette_open
            || self.settings_modal
            || self.cookie_modal
            || self.help_open
            || self.note_editor.is_some()
            || self.context_menu.is_some()
            || self.lecturer.content_add_open
        {
            return None;
        }
        if self.course_tab == CourseTab::Teaching(ManageTab::Marking) {
            let m = &self.lecturer.manage;
            return Some(AttachmentTarget::Feedback(
                m.folder.as_ref()?.id,
                m.entries.get(m.selected_entry?)?.id,
            ));
        }
        let composing = self.course_tab == CourseTab::Teaching(ManageTab::Create)
            || (self.course_tab == CourseTab::Content
                && self.lecturer.content_mode == ContentMode::Create);
        if composing
            && matches!(
                self.lecturer.kind,
                Kind::Lesson | Kind::Module | Kind::Announcement
            )
            && self.lecturer.receipt.is_none()
        {
            return Some(AttachmentTarget::Composer(self.lecturer.kind));
        }
        if self.course_tab == CourseTab::Content {
            return match self.lecturer.content_mode {
                ContentMode::Upload => self
                    .lecturer
                    .content_upload_module
                    .map(AttachmentTarget::Content),
                ContentMode::Browse => self.module.map(AttachmentTarget::Content),
                _ => None,
            };
        }
        None
    }

    pub fn add_lecturer_attachment_paths(&mut self, paths: &[PathBuf]) -> usize {
        let Some(target) = self.attachment_target() else {
            return 0;
        };
        let Some(course) = self.course.as_ref().map(|c| c.id) else {
            return 0;
        };
        if self.lecturer.course_id != course || !self.lecturer.loaded {
            self.open_lecturer_studio(course);
            self.course_tab = CourseTab::Content;
        }
        if self.lecturer.course_id != course {
            return 0;
        }
        let valid = paths.iter().filter(|p| p.is_file());
        let mut added = 0;
        match target {
            AttachmentTarget::Feedback(_, _) => {
                for path in valid {
                    if !self.lecturer.manage.feedback_files.contains(path) {
                        self.lecturer.manage.feedback_files.push(path.clone());
                        added += 1;
                    }
                }
            }
            AttachmentTarget::Composer(_) => {
                for path in valid {
                    if !self.lecturer.resources.contains(path) {
                        self.lecturer.resources.push(path.clone());
                        added += 1;
                    }
                }
            }
            AttachmentTarget::Content(module) => {
                if self.lecturer.content_upload_module != Some(module) {
                    if self.lecturer.content_files.iter().any(|f| f.pending()) {
                        self.lecturer.manage.error = Some(
                            "Upload or remove the files selected for the other module first."
                                .into(),
                        );
                        return 0;
                    }
                    for file in self.lecturer.content_files.drain(..) {
                        crate::lecturer_files::discard(file.path);
                    }
                    self.lecturer.content_upload_hidden = true;
                }
                self.lecturer.content_upload_module = Some(module);
                for path in valid {
                    if !self.lecturer.content_files.iter().any(|f| f.path == *path) {
                        self.lecturer
                            .content_files
                            .push(crate::lecturer_files::ContentFile {
                                path: path.clone(),
                                published: None,
                                error: None,
                            });
                        added += 1;
                    }
                }
                if added > 0 {
                    self.lecturer.content_mode = ContentMode::Upload;
                    self.lecturer.content_upload_back = ContentMode::Browse;
                    self.course_tab = CourseTab::Content;
                }
            }
        }
        self.lecturer.attachment_hover = false;
        added
    }

    pub fn add_lecturer_attachment_handles(&mut self, handles: &[FileHandle]) -> usize {
        if self.attachment_target().is_none() {
            return 0;
        }
        if let Some(paths) = handles
            .iter()
            .map(|h| h.path().map(std::path::Path::to_owned))
            .collect::<Option<Vec<_>>>()
        {
            return self.add_lecturer_attachment_paths(&paths);
        }
        let count = handles.len();
        let handles = handles.to_vec();
        let target = self.attachment_target();
        let course = self.lecturer.course_id;
        self.bulk_result(
            move || {
                handles
                    .iter()
                    .map(crate::lecturer_files::materialize_file)
                    .collect::<Vec<_>>()
            },
            move |s, files| {
                if s.lecturer.course_id != course || s.attachment_target() != target {
                    for path in files.into_iter().flatten() {
                        crate::lecturer_files::discard(path);
                    }
                    return;
                }
                let mut paths = Vec::new();
                for file in files {
                    match file {
                        Ok(path) => paths.push(path),
                        Err(e) => s.push_toast(format!("Cannot read attachment: {e}")),
                    }
                }
                s.add_lecturer_attachment_paths(&paths);
            },
        );
        count
    }

    pub fn choose_lecturer_attachments(&mut self, tx: &mut rune::Tx) {
        let Some(target) = self.attachment_target() else {
            return;
        };
        let Some(course) = self.course.as_ref().map(|c| c.id) else {
            return;
        };
        tx.pick_files(
            rune::FileDialogOptions::default(),
            move |s: &mut RustZone, result, _| {
                if s.course.as_ref().map(|c| c.id) != Some(course)
                    || s.attachment_target() != Some(target)
                {
                    return;
                }
                if let Ok(Some(handles)) = result {
                    s.add_lecturer_attachment_handles(&handles);
                }
            },
        );
    }

    pub fn accept_lecturer_attachment_paste(&mut self, paths: &[PathBuf]) -> bool {
        if self.attachment_target().is_none() || !paths.iter().any(|p| p.is_file()) {
            return false;
        }
        self.add_lecturer_attachment_paths(paths);
        true
    }
    pub fn paste_lecturer_attachments(&mut self) -> bool {
        if self.attachment_target().is_none() {
            return false;
        }
        let target = self.attachment_target();
        let course = self.lecturer.course_id;
        self.clipboard_paths(move |s, paths| {
            if s.lecturer.course_id == course && s.attachment_target() == target {
                s.accept_lecturer_attachment_paste(&paths);
            }
        });
        true
    }
}

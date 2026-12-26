//! The assignment page's "Your work" panel: attach, upload, confirm, then show the new entry.
use super::{
    assignment::{assignment_date, submission_timestamp},
    status_badge::{Stage, status_badge},
};
use crate::{
    AppMsg, AssignmentView, RustZone, api, cache, motion,
    motion::MotionExt as _,
    theme::palette,
    ui::{self, button_icon, divider_subtle, font_ui, icon, icon_button, r_lg, r_md, rgb, tint},
};
use rune::{Beat, Cursor, Curve, Easing, El, Sequence, Spring, Transition, Tx, col, el, row, text};
use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    time::Duration,
};

/// How long the confirmation stays up once the refreshed history is on screen.
const CONFIRMATION_DWELL: f64 = 2.2;

/// Everything about a submission that only the page's animation and progress need.
#[derive(Default)]
pub struct SubmitFlow {
    pub transfer: Option<u64>,
    pub sizes: HashMap<PathBuf, u64>,
    pub refreshing: bool,
    /// When the refreshed history arrived, on the app clock.
    pub landed: Option<f64>,
    /// The entry this submission created, highlighted as it arrives.
    pub fresh: Option<u64>,
    /// Demo scenes only: what a server would send, and how long after the message before it.
    pub(crate) script: VecDeque<(f64, AppMsg)>,
    pub(crate) script_at: Option<f64>,
}

impl SubmitFlow {
    pub fn confirmation_left(&self, now: f64) -> Option<Duration> {
        self.landed
            .map(|at| Duration::from_secs_f64((CONFIRMATION_DWELL - (now - at)).max(0.0)))
    }

    /// The next scripted message once it is due, or how long until then.
    pub fn next_scripted(&mut self, now: f64) -> Option<Result<AppMsg, Duration>> {
        let (pause, _) = self.script.front()?;
        let due = *self.script_at.get_or_insert(now) + pause;
        if now < due {
            return Some(Err(Duration::from_secs_f64(due - now)));
        }
        self.script_at = Some(due);
        self.script.pop_front().map(|(_, message)| Ok(message))
    }
}

impl AssignmentView {
    /// Adds files that are not attached yet and opens the form. Returns how many were new.
    pub fn attach(&mut self, paths: Vec<PathBuf>) -> usize {
        if self.submitting {
            return 0;
        }
        let before = self.selected_files.len();
        for path in paths {
            if !self.selected_files.contains(&path) {
                self.selected_files.push(path);
            }
        }
        let added = self.selected_files.len() - before;
        if added > 0 {
            self.show_submission_form = true;
            self.error = None;
            self.dismiss_confirmation();
            self.measure_files();
        }
        added
    }

    /// Reads sizes once here, so drawing never touches the disk.
    pub fn measure_files(&mut self) {
        for path in &self.selected_files {
            if !self.flow.sizes.contains_key(path)
                && let Ok(meta) = std::fs::metadata(path)
            {
                self.flow.sizes.insert(path.clone(), meta.len());
            }
        }
    }

    pub fn show_refreshed(&mut self, detail: api::AssignmentDetail, now: f64) {
        if self.success.is_some() {
            let known: Vec<u64> = self
                .detail
                .iter()
                .flat_map(|d| d.submissions.iter().map(|s| s.id))
                .collect();
            self.flow.fresh = detail
                .submissions
                .iter()
                .map(|s| s.id)
                .filter(|id| !known.contains(id))
                .max();
            self.flow.refreshing = false;
            self.flow.landed = Some(now);
            self.success = Some(if self.flow.fresh.is_some() {
                "Added to your submissions".into()
            } else {
                "It can take a moment to appear in the list".into()
            });
        }
        self.detail = Some(detail);
    }

    pub fn dismiss_confirmation(&mut self) {
        self.success = None;
        self.flow.landed = None;
        self.flow.refreshing = false;
    }
}

const HIGHLIGHT: &[Beat] = &[
    Beat::new(0.0).opacity(0.0),
    Beat::new(0.3).opacity(1.0),
    Beat::new(1.6).opacity(1.0),
    Beat::new(2.8).opacity(0.0),
];

/// Fades and rises into place, for parts of the panel that arrive.
pub(super) fn arriving(node: El, delay: f32) -> El {
    if motion::reduced_motion() {
        return node.transition(Transition::identity());
    }
    node.transition(Transition::opacity().combined(Transition::offset(0.0, 10.0)))
        .transition_motion(
            Spring::new(0.36, 0.08),
            Curve::tween(0.05, Easing::EASE_OUT),
        )
        .enter_delay(delay)
}

/// Leaves almost at once, so parts being swapped out never ghost over what replaces them.
pub(super) fn swapped(node: El) -> El {
    node.transition(if motion::reduced_motion() {
        Transition::identity()
    } else {
        Transition::opacity()
    })
    .transition_motion(
        Curve::tween(0.18, Easing::EASE_OUT),
        Curve::tween(0.05, Easing::EASE_OUT),
    )
}

pub(super) fn panel(padding: f32) -> El {
    col()
        .w_full()
        .min_w(0.0)
        .padding(padding)
        .gap(14.0)
        .radius(r_lg())
        .continuous_corners()
        .fill(rgb(palette().panel))
        .border(1.0, divider_subtle())
}

/// A [`panel`] whose heading sits on a faint band over `body`.
pub(super) fn titled_panel(padding: f32, heading: El, body: El) -> El {
    banded_panel(padding, heading, body.w_full().min_w(0.0).padding(padding))
}

/// [`titled_panel`] for a body that runs to the card's edges.
pub(crate) fn banded_panel(padding: f32, heading: El, body: El) -> El {
    let band = super::courses::card_band(
        col()
            .w_full()
            .min_h(46.0)
            .px(padding)
            .py(8.0)
            .justify_center()
            .child(heading),
    )
    .corners([r_lg(), r_lg(), 0.0, 0.0])
    .continuous_corners();
    panel(0.0).gap(0.0).child(band).child(body)
}

/// A fact's name, its value and anything quieter to say beside it.
pub(super) type Fact = (&'static str, El, Option<El>);

pub(super) fn fact_value(label: impl Into<String>, color: rune::Color) -> El {
    text(label.into())
        .font(font_ui(14.0, 650.0))
        .color(color)
        .min_w(0.0)
        .wrap()
}

/// The facts about an assignment or quiz in one strip under its title. Narrow pages list
/// the same facts down instead of across.
pub(super) fn fact_strip(facts: Vec<Fact>, padding: f32, width: f32) -> El {
    let stacked = width < (facts.len() as f32 * 190.0).max(640.0);
    let strip = panel(0.0).gap(0.0);
    let label = |label: &str| {
        text(label)
            .font(font_ui(11.5, 500.0))
            .color(tint(palette().foreground, 0x90))
            .shrink_by(0.0)
    };
    let line_at = |ix: usize| if ix > 0 { 1.0 } else { 0.0 };
    let facts = facts.into_iter().enumerate();
    if stacked {
        return strip.children(facts.map(|(ix, (name, value, note))| {
            row()
                .w_full()
                .min_h(42.0)
                .px(padding)
                .py(8.0)
                .items_center()
                .justify_between()
                .gap(16.0)
                .border_sides([line_at(ix), 0.0, 0.0, 0.0], divider_subtle())
                .child(label(name))
                .child(
                    col()
                        .min_w(0.0)
                        .shrink()
                        .items_end()
                        .gap(2.0)
                        .child(value)
                        .children(note),
                )
        }));
    }
    strip.child(
        row()
            .w_full()
            .items_stretch()
            .children(facts.map(|(ix, (name, value, note))| {
                // Dates are the longest, so they get more of the width.
                let share = match name {
                    "Due" | "Feedback" => 1.9,
                    "Status" => 1.3,
                    _ => 1.0,
                };
                let mut line = row()
                    .key(format!("fact/{name}"))
                    .w_full()
                    .min_h(22.0)
                    .items_center()
                    .gap(10.0);
                // A note goes under a value it has no room beside.
                if note.is_some() {
                    line = line.flex_wrap();
                }
                col()
                    .key(format!("fact/{name}/cell"))
                    .w(0.0)
                    .min_w(0.0)
                    .grow(share)
                    .px(padding)
                    .py(12.0)
                    .gap(4.0)
                    .border_sides([0.0, 0.0, 0.0, line_at(ix)], divider_subtle())
                    .child(label(name))
                    .child(
                        line.child(
                            row()
                                .key(format!("fact/{name}/value"))
                                .min_w(0.0)
                                .shrink()
                                .child(value),
                        )
                        .children(note),
                    )
            })),
    )
}

pub(crate) fn section_title(label: &str) -> El {
    text(label)
        .font(font_ui(15.0, 650.0))
        .color(rgb(palette().foreground))
}

/// Readable secondary text; some themes make `muted` too faint for content.
fn quiet(label: impl Into<String>) -> El {
    text(label.into())
        .font(font_ui(11.5, 400.0))
        .color(tint(palette().foreground, 0x9c))
}

fn extension(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_uppercase())
        .filter(|ext| !ext.is_empty() && ext.len() <= 6)
        .unwrap_or_default()
}

impl RustZone {
    /// A file line: the icon of the app that opens it, name, small note and trailing controls.
    /// The icon of the app that opens `kind`, shown above its loading progress.
    pub(super) fn loading_art(&self, kind: &str) -> El {
        self.request_app_icons(&[kind.to_owned()]);
        let art = self.app_icon(kind, 52.0).unwrap_or_else(|| {
            let (glyph, color) = super::kind_icon_and_color(kind);
            icon(glyph, 40.0, rgb(color))
        });
        el().size(52.0, 52.0).shrink_by(0.0).center().child(art)
    }

    pub(super) fn file_row(
        &self,
        key: String,
        name: &str,
        note: Option<String>,
        trailing: El,
    ) -> El {
        let p = palette();
        let kind = extension(name);
        let mut label = col().grow(1.0).min_w(0.0).gap(2.0).child(
            text(ui::breakable_name(name))
                .w_full()
                .font(font_ui(12.5, 500.0))
                .color(rgb(p.foreground))
                .wrap(),
        );
        if let Some(note) = note {
            label = label.child(quiet(note));
        }
        // Until the system icon is found, or if the type has no default app.
        let icon = self.app_icon(&kind, 26.0).unwrap_or_else(|| {
            let (glyph, _) = super::kind_icon_and_color(&kind);
            icon(glyph, 20.0, tint(p.foreground, 0xa0))
        });
        row()
            .key(key)
            .w_full()
            .min_w(0.0)
            .items_center()
            .gap(12.0)
            .px(8.0)
            .py(7.0)
            .radius(r_md())
            .continuous_corners()
            .child(
                el().size(36.0, 36.0)
                    .shrink_by(0.0)
                    .center()
                    .radius(r_md())
                    .continuous_corners()
                    .fill(tint(p.foreground, 0x12))
                    .child(icon),
            )
            .child(label)
            .child(trailing.shrink_by(0.0))
    }

    /// Looks up the default app's icon for every file type this page lists.
    pub(crate) fn request_attachment_icons(&self, files: &[api::FeedbackAttachment]) {
        let mut kinds: Vec<String> = files.iter().map(|f| extension(&f.name)).collect();
        kinds.sort();
        kinds.dedup();
        self.request_app_icons(&kinds);
    }

    pub(super) fn request_file_icons(&self, selected: &[PathBuf], detail: &api::AssignmentDetail) {
        let mut kinds: Vec<String> = selected
            .iter()
            .filter_map(|path| path.file_name()?.to_str())
            .chain(detail.feedback_attachments.iter().map(|f| f.name.as_str()))
            .chain(detail.brief_attachments.iter().map(|f| f.name.as_str()))
            .chain(
                detail
                    .submissions
                    .iter()
                    .flat_map(|s| s.files.iter().map(|f| f.file_name.as_str())),
            )
            .map(extension)
            .collect();
        kinds.sort();
        kinds.dedup();
        self.request_app_icons(&kinds);
    }
}

/// Lets a file list line up with the text around it while its hover fill reaches past.
pub(super) fn file_list() -> El {
    col().mx(-8.0).gap(2.0)
}

/// Turns a file line into a button that opens the file.
pub(super) fn openable(row: El) -> El {
    let p = palette();
    motion::interactive_card(
        row.hover_fill(tint(p.foreground, 0x0e))
            .cursor(Cursor::Pointer)
            .has_popup(rune::HasPopup::Menu),
    )
}

fn drop_zone(a: &AssignmentView, touch: bool) -> El {
    let p = palette();
    let compact = !a.selected_files.is_empty();
    let hover = a.drop_hover;
    let tile = el()
        .key("assign/drop-tile")
        .size(36.0, 28.0)
        .shrink_by(0.0)
        .center()
        .scale(if hover && !motion::reduced_motion() {
            1.2
        } else {
            1.0
        })
        .child(icon(
            if compact && !hover { "plus" } else { "upload" },
            if compact { 16.0 } else { 24.0 },
            rgb(p.accent),
        ));
    let label = text(if hover {
        "Drop to attach"
    } else if compact {
        "Add more files"
    } else {
        "Choose files"
    })
    .font(font_ui(if compact { 12.5 } else { 13.5 }, 600.0))
    .color(rgb(p.foreground));
    let zone = if compact {
        row().px(8.0).py(7.0).gap(12.0)
    } else {
        col().px(14.0).py(24.0).gap(10.0).justify_center()
    };
    let mut zone = zone
        .key("assign/choose-files")
        .role("button")
        .w_full()
        .items_center()
        .radius(r_md())
        .continuous_corners()
        .fill(tint(
            p.accent,
            match (hover, compact) {
                (true, _) => 0x1c,
                (false, false) => 0x0a,
                (false, true) => 0x00,
            },
        ))
        .hover_fill(tint(p.accent, 0x16))
        .cursor(Cursor::Pointer)
        .on_press_tx(|s: &mut RustZone, tx: &mut Tx| s.pick_assignment_files(tx))
        .child(tile)
        .child(label);
    if !compact || hover {
        zone = zone
            .border(1.0, tint(p.accent, if hover { 0xc0 } else { 0x2a }))
            .hover_border(tint(p.accent, 0x66));
    }
    if !compact && !touch {
        zone = zone.child(
            quiet(if cfg!(target_os = "macos") {
                "or drag them here, or paste with Command+V"
            } else {
                "or drag them here, or paste with Ctrl+V"
            })
            .align(rune::Align::Center)
            .wrap(),
        );
    }
    let zone = motion::interactive_card(zone);
    // Line the icon up with the file icons above.
    swapped(if compact {
        file_list().child(zone)
    } else {
        zone
    })
}

/// How much of each file has gone, from the total sent so far.
fn file_fractions(sizes: &[u64], fraction: f32) -> Vec<f32> {
    let total: u64 = sizes.iter().sum();
    let mut left = total as f64 * f64::from(fraction);
    sizes
        .iter()
        .map(|&size| {
            let done = if size == 0 {
                fraction.floor()
            } else {
                (left / size as f64).clamp(0.0, 1.0) as f32
            };
            left = (left - size as f64).max(0.0);
            // Float rounding must not leave a finished upload one step short.
            if fraction >= 1.0 { 1.0 } else { done }
        })
        .collect()
}

impl RustZone {
    pub(crate) fn assignment_on_screen(&self) -> bool {
        self.assignment.is_some()
            && self.quiz.is_none()
            && self.doc_preview.is_none()
            && self.reader.is_none()
    }

    /// Whether the open page is already showing this upload.
    pub(crate) fn assignment_shows_transfer(&self, id: u64) -> bool {
        self.assignment_on_screen()
            && self
                .assignment
                .as_ref()
                .is_some_and(|a| a.flow.transfer == Some(id))
    }

    fn attached_files(&self, a: &AssignmentView, progress: Option<f32>) -> El {
        let p = palette();
        let sizes: Vec<u64> = a
            .selected_files
            .iter()
            .map(|path| a.flow.sizes.get(path).copied().unwrap_or(0))
            .collect();
        let sent = file_fractions(&sizes, progress.unwrap_or(0.0));
        let mut list = file_list().key("assign/files");
        for (ix, path) in a.selected_files.iter().enumerate() {
            let name = path
                .file_name()
                .map_or_else(|| "file".into(), |n| n.to_string_lossy().into_owned());
            let id = path.display();
            let done = sent[ix] >= 1.0;
            let trailing = if a.submitting {
                let (label, state) = if done {
                    ("Sent", icon("send", 16.0, rgb(p.accent)))
                } else if sent[ix] > 0.0 {
                    (
                        "Uploading",
                        icon("loader", 15.0, rgb(p.accent))
                            .animate_if_enabled(rune::LoopSpec::rotation(0.85)),
                    )
                } else {
                    ("Waiting", icon("clock", 15.0, tint(p.foreground, 0x70)))
                };
                swapped(
                    el().key(format!("assign/state/{label}/{id}"))
                        .label(label)
                        .px(6.0)
                        .child(state),
                )
            } else {
                let path = path.clone();
                swapped(
                    icon_button(format!("assign/rm/{id}"), "close", "Remove").on_press(
                        move |s: &mut RustZone| {
                            if let Some(a) = &mut s.assignment {
                                a.selected_files.retain(|file| *file != path);
                            }
                        },
                    ),
                )
            };
            let note = a.flow.sizes.get(path).map(|&n| cache::format_bytes(n));
            let line = self
                .file_row(format!("assign/file/{id}"), &name, note, trailing)
                .clip_rounded(r_md())
                .on_secondary_press_local(crate::context_menu::local_file_handler(path.clone()))
                .has_popup(rune::HasPopup::Menu);
            // The fill sits behind the line and grows as that file goes up.
            let mut slot = el().key(format!("assign/slot/{id}")).w_full();
            if a.submitting {
                slot = slot.child(
                    el().key(format!("assign/fill/{id}"))
                        .pin(Some(0.0), Some(0.0), None, Some(0.0))
                        .w_frac(sent[ix])
                        .radius(r_md())
                        .continuous_corners()
                        .fill(tint(p.accent, 0x20))
                        .motion(Spring::new(0.35, 0.0))
                        .a11y_hidden(),
                );
            }
            list = list.child(arriving(slot.child(line), ix as f32 * 0.04));
        }
        list
    }

    /// Replaces the form's controls while files go up.
    fn upload_progress(&self, a: &AssignmentView) -> El {
        let p = palette();
        let (fraction, facts) = a
            .flow
            .transfer
            .and_then(|id| self.transfers.progress(id))
            .unwrap_or((None, vec!["Connecting…".into()]));
        let finishing = fraction == Some(1.0);
        // Once everything is sent the wait is the server's, so the ring stops claiming a value.
        let shown = fraction.filter(|_| !finishing);
        let (label, title) = match shown {
            Some(value) => ("Uploading", format!("{:.0}%", (value * 100.0).floor())),
            None if finishing => ("Finishing up", "Finishing up".into()),
            None => ("Uploading", "Uploading".into()),
        };
        let name = if finishing { "send" } else { "upload" };
        let mut badge = status_badge("assign/progress", name, Stage::Busy(shown), 60.0)
            .role("progressbar")
            .label(label);
        if let Some(value) = shown {
            badge = badge.range_value(f64::from(value), 0.0, 1.0);
        }
        let mut words = col().key("assign/uploading").grow(1.0).min_w(0.0).gap(3.0);
        words = words.child(
            text(title)
                .key("assign/percent")
                .frame_motion(rune::Anim::INSTANT)
                .font(font_ui(20.0, 700.0))
                .color(rgb(p.foreground)),
        );
        if !finishing {
            words = words.children(facts.into_iter().next().map(quiet));
        }
        arriving(
            row()
                .key("assign/sending")
                .w_full()
                .items_center()
                .gap(16.0)
                .child(badge)
                .child(words),
            0.0,
        )
    }

    fn submission_form(&self, a: &AssignmentView, submitted: bool, touch: bool) -> El {
        let p = palette();
        let mut form = col().key("assign/form").w_full().gap(10.0);
        if a.submitting {
            let progress = a
                .flow
                .transfer
                .and_then(|id| self.transfers.progress(id))
                .and_then(|(fraction, _)| fraction);
            return form
                .child(self.attached_files(a, progress))
                .child(self.upload_progress(a));
        }
        if !a.selected_files.is_empty() {
            form = form.child(self.attached_files(a, None));
        }
        form = form.child(drop_zone(a, touch)).child(swapped(
            el().key("assign/comment-box")
                .w_full()
                .min_h(64.0)
                .padding(12.0)
                .radius(r_md())
                .continuous_corners()
                .fill(rgb(p.background))
                .border(1.0, divider_subtle())
                .child(
                    rune::text_input(&self.assignment_comment_edit, font_ui(12.5, 400.0))
                        .key("assign/comment")
                        .label("Submission comment")
                        .w_full()
                        .color(rgb(p.foreground))
                        .placeholder("Add a comment (optional)", tint(p.foreground, 0x78))
                        .on_edit(|s: &mut RustZone| &mut s.assignment_comment_edit),
                ),
        ));
        if let Some(error) = &a.error {
            form = form.child(arriving(
                row()
                    .key("assign/error")
                    .role("alert")
                    .w_full()
                    .items_start()
                    .gap(9.0)
                    .padding(11.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(tint(p.red, 0x18))
                    .child(icon("close", 14.0, rgb(p.red)).shrink_by(0.0))
                    .child(
                        text(error.as_str())
                            .font(font_ui(12.0, 500.0))
                            .color(rgb(p.foreground))
                            .grow(1.0)
                            .min_w(0.0)
                            .wrap_anywhere()
                            .selectable(true),
                    ),
                0.0,
            ));
        }
        let count = a.selected_files.len();
        let warnings = a
            .detail
            .as_ref()
            .map(|detail| self.submission_warnings(detail, &a.selected_files))
            .unwrap_or_default();
        let list = crate::submit_check::warning_list("assign/warnings", &warnings);
        form = form.children(list.map(|list| arriving(list, 0.0)));
        let label = match (count, &a.error) {
            (0, _) => "Submit".into(),
            _ if !warnings.is_empty() => "Submit anyway".into(),
            (_, Some(_)) => "Try again".into(),
            (1, _) => "Submit file".into(),
            _ => format!("Submit {count} files"),
        };
        let height = if touch { 46.0 } else { 40.0 };
        let submit = if count == 0 {
            row()
                .key("assign/submit")
                .role("button")
                .label("Submit")
                .disabled(true)
                .help("Choose a file first")
                .items_center()
                .radius(r_md())
                .continuous_corners()
                .fill(tint(p.foreground, 0x0c))
                .child(
                    text(label)
                        .font(font_ui(12.5, 600.0))
                        .color(tint(p.foreground, 0x70)),
                )
        } else {
            ui::button_icon_accent("assign/submit", "send", label)
                .on_press(|s: &mut RustZone| s.submit_assignment_work())
        };
        let mut actions = swapped(row().key("assign/actions").w_full().gap(8.0));
        if submitted {
            actions = actions.child(
                ui::button("assign/cancel", "Cancel")
                    .h(height)
                    .px(16.0)
                    .justify_center()
                    .shrink_by(0.0)
                    .on_press(|s: &mut RustZone| {
                        if let Some(a) = &mut s.assignment {
                            a.selected_files.clear();
                            a.show_submission_form = false;
                            a.error = None;
                        }
                        s.assignment_comment_edit.clear();
                    }),
            );
        }
        form.child(
            actions.child(
                submit
                    .h(height)
                    .grow(1.0)
                    .min_w(0.0)
                    .justify_center()
                    .motion(motion::smooth()),
            ),
        )
    }

    fn confirmation(&self, a: &AssignmentView, message: &str) -> El {
        let p = palette();
        let mut words = col().key("assign/success").grow(1.0).min_w(0.0).gap(3.0);
        words = words.child(
            text("Submitted")
                .font(font_ui(20.0, 700.0))
                .color(rgb(p.foreground)),
        );
        // The new entry in the list says the rest, unless it isn't there.
        if !a.flow.refreshing && a.flow.fresh.is_none() {
            words = words.child(quiet(message).key("assign/success-status").wrap());
        }
        // An element is known by its key and all its parents', so these are the upload's own and
        // its circle carries on and fills.
        let mut line = row()
            .key("assign/sending")
            .w_full()
            .items_center()
            .gap(16.0)
            .child(status_badge("assign/progress", "send", Stage::Done, 60.0))
            .child(words);
        if a.flow.refreshing {
            line = line.child(swapped(
                icon("loader", 15.0, tint(p.foreground, 0x90))
                    .key("assign/refreshing")
                    .shrink_by(0.0)
                    .animate_if_enabled(rune::LoopSpec::rotation(0.85)),
            ));
        }
        let mut body = col()
            .key("assign/form")
            .role("status")
            .label(format!("Submitted. {message}"))
            .w_full()
            .gap(14.0)
            .child(line);
        if !a.flow.refreshing && a.flow.landed.is_none() {
            body = body.child(ui::button("assign/success-done", "Done").on_press(
                |s: &mut RustZone| {
                    if let Some(a) = &mut s.assignment {
                        a.dismiss_confirmation();
                    }
                },
            ));
        }
        arriving(body, 0.0)
    }

    pub(super) fn work_panel(
        &self,
        a: &AssignmentView,
        detail: &api::AssignmentDetail,
        touch: bool,
        padding: f32,
        across: bool,
    ) -> El {
        let has_history = detail.submitted || !detail.submissions.is_empty();
        let idle = detail.submitted
            && !a.show_submission_form
            && a.selected_files.is_empty()
            && !a.submitting
            && a.success.is_none()
            && a.error.is_none()
            && self.assignment_comment_edit.text.is_empty();
        let mut body = col().gap(14.0);
        if idle && !a.drop_hover {
            body = body.child(arriving(
                ui::button_icon_accent("assign/show-form", "send", "New submission")
                    .w_full()
                    .h(if touch { 46.0 } else { 40.0 })
                    .justify_center()
                    .on_press(|s: &mut RustZone| {
                        if let Some(a) = &mut s.assignment {
                            a.show_submission_form = true;
                        }
                    }),
                0.0,
            ));
        }
        let confirmed = a
            .success
            .as_ref()
            .filter(|_| a.selected_files.is_empty() && !a.submitting);
        if let Some(message) = confirmed {
            body = body.child(self.confirmation(a, message));
        } else if !idle || a.drop_hover {
            body = body.child(arriving(
                self.submission_form(a, detail.submitted, touch),
                0.0,
            ));
        }
        let work = titled_panel(padding, section_title("Your work"), body);
        if !has_history {
            return work;
        }
        let history = banded_panel(
            padding,
            section_title("History"),
            self.submission_history(a.flow.fresh, detail, touch, padding),
        );
        if across {
            return row()
                .w_full()
                .items_start()
                .gap(20.0)
                .child(work.w(390.0).shrink_by(0.0))
                .child(history.w(0.0).grow(1.0));
        }
        col().w_full().gap(16.0).child(work).child(history)
    }

    /// `fresh` is the submission that was just sent, if any.
    pub(super) fn submission_history(
        &self,
        fresh: Option<u64>,
        detail: &api::AssignmentDetail,
        touch: bool,
        padding: f32,
    ) -> El {
        let (course_id, folder_id) = (detail.course_id, detail.id);
        // Rows of the one card, split by lines and alternating fills like the rubric's.
        let mut list = col().key("assign/history").w_full();
        let line = |ix: usize| [if ix > 0 { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0];
        if detail.submissions.is_empty() {
            list = list.child(
                quiet("RustZone couldn’t load the submission details. Check Brightspace for your files and any Turnitin reports.")
                    .px(padding)
                    .py(14.0)
                    .wrap(),
            );
        }
        if let Some(unlisted) = self.unlisted_receipt(detail) {
            list = list.child(unlisted.px(padding).py(8.0));
        }
        // API and HTML history can arrive in opposite orders. Keep original
        // indices for the file actions and use IDs for non-ISO dates.
        let mut history: Vec<_> = detail.submissions.iter().enumerate().collect();
        let stamp = |sub: &api::SubmissionRecord| {
            sub.submission_date.as_deref().and_then(api::parse_iso_unix)
        };
        let dated = history.iter().all(|(_, sub)| stamp(sub).is_some());
        history.sort_by_cached_key(|(_, sub)| {
            std::cmp::Reverse((if dated { stamp(sub) } else { None }, sub.id))
        });
        // One on its own is plainly the latest.
        let several = history.len() > 1;
        for (position, (s_ix, sub)) in history.into_iter().enumerate() {
            let mut record = self
                .submission_record(fresh, detail, s_ix, sub, several && position == 0)
                .px(padding)
                .border_sides(line(position), divider_subtle());
            if ui::striped(position) {
                record = record.fill(tint(palette().foreground, 0x07));
            }
            if !detail.submitted && position + 1 == detail.submissions.len() {
                record = record
                    .corners([0.0, 0.0, r_lg(), r_lg()])
                    .continuous_corners();
            }
            list = list.child(record);
        }
        if detail.submitted {
            let (hint, url) = match &detail.feedback_page {
                Some(path) => ("View feedback in Brightspace", path.clone()),
                None => (
                    "View submission history in Brightspace",
                    format!(
                        "/d2l/lms/dropbox/user/folders_history.d2l?db={folder_id}&ou={course_id}"
                    ),
                ),
            };
            let link = button_icon("assign/history-web", "external", "Open in Brightspace")
                .label(hint)
                .help(hint)
                .w_full()
                .h(if touch { 44.0 } else { 38.0 })
                .justify_center()
                .fill(rune::Color::TRANSPARENT)
                .border(0.0, rune::Color::TRANSPARENT)
                .on_press(move |s: &mut RustZone| s.open_url(&url));
            list = list.child(
                row()
                    .w_full()
                    .px(padding)
                    .py(6.0)
                    .border_sides(line(1), divider_subtle())
                    .child(link),
            );
        }
        list
    }

    fn submission_record(
        &self,
        fresh: Option<u64>,
        detail: &api::AssignmentDetail,
        s_ix: usize,
        sub: &api::SubmissionRecord,
        latest: bool,
    ) -> El {
        let p = palette();
        let (course_id, folder_id, sub_id) = (detail.course_id, detail.id, sub.id);
        let date = sub
            .submission_date
            .as_deref()
            .map(assignment_date)
            .unwrap_or_default();
        let (day, time) = submission_timestamp(&date);
        let mut parts = day.split(' ');
        let calendar = match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(number), Some(month), Some(year), None) if number.parse::<u8>().is_ok() => {
                Some((number, month.chars().take(3).collect::<String>(), year))
            }
            _ => None,
        };
        let time = time.map(|t| t.trim_start_matches("at ").to_owned());
        let mut heading = row().w_full().items_center().gap(12.0);
        let title = if let Some((number, month, year)) = calendar {
            heading = heading.child(
                col()
                    .key(format!("assign/day/{sub_id}"))
                    .size(44.0, 46.0)
                    .shrink_by(0.0)
                    .center()
                    .gap(1.0)
                    .radius(r_md())
                    .continuous_corners()
                    .fill(tint(p.foreground, 0x14))
                    .label(day)
                    .help(day)
                    .child(
                        text(number)
                            .font(font_ui(17.0, 700.0))
                            .color(rgb(p.foreground)),
                    )
                    .child(
                        text(month)
                            .font(font_ui(10.5, 600.0))
                            .color(tint(p.foreground, 0xb0)),
                    ),
            );
            // The tile leaves the year out, so say it when it isn't this one.
            let this_year = api::utc_iso(api::now_unix_secs()).starts_with(year);
            match time {
                Some(time) if this_year => time,
                Some(time) => format!("{time}, {year}"),
                None => year.to_owned(),
            }
        } else {
            date.clone()
        };
        heading = heading.child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .items_center()
                .gap(8.0)
                .child(
                    text(title)
                        .font(font_ui(13.0, 600.0))
                        .color(rgb(p.foreground))
                        .min_w(0.0),
                )
                .children(latest.then(|| quiet("Latest").shrink_by(0.0))),
        );
        if sub_id != 0 {
            heading = heading.child(
                text(format!("#{sub_id}"))
                    .key(format!("assign/id/{sub_id}"))
                    .font(font_ui(12.0, 500.0))
                    .color(tint(p.foreground, 0x88))
                    .shrink_by(0.0)
                    .selectable(true)
                    .help("Submission ID"),
            );
        }
        let mut record = col()
            .key(format!("assign/record/{sub_id}"))
            .w_full()
            .py(14.0);
        let fresh = fresh == Some(sub_id);
        if fresh && !motion::reduced_motion() {
            record = record
                .transition(Transition::opacity().combined(Transition::offset(0.0, -18.0)))
                .transition_motion(Spring::new(0.5, 0.12), Spring::new(0.16, 0.0))
                .child(
                    el().key(format!("assign/glow/{sub_id}"))
                        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                        .fill(tint(p.accent, 0x18))
                        .a11y_hidden()
                        .sequence(Sequence::new(HIGHLIGHT)),
                );
        }
        record = record.gap(10.0).child(heading);
        if !sub.comment_text.trim().is_empty() {
            record = record.child(
                text(sub.comment_text.trim())
                    .font(font_ui(12.5, 400.0))
                    .color(tint(p.foreground, 0xd8))
                    .wrap()
                    .selectable(true),
            );
        }
        let mut files = col().w_full().gap(2.0);
        for (fl_ix, file) in sub.files.iter().enumerate() {
            let fid = file.file_id;
            let open = |download: bool| {
                let (name, url) = (file.file_name.clone(), file.download_url.clone());
                move |s: &mut RustZone| match &url {
                    Some(url) => s.open_assignment_file(name.clone(), url.clone(), download),
                    None => s.open_submission_file(
                        course_id,
                        folder_id,
                        sub_id,
                        fid,
                        name.clone(),
                        download,
                    ),
                }
            };
            let size = cache::format_bytes(file.size);
            let file_line = openable(
                self.file_row(
                    format!("assign/prev/{s_ix}/{fl_ix}"),
                    &file.file_name,
                    None,
                    icon_button(
                        format!("assign/prev-dl/{s_ix}/{fl_ix}"),
                        "download",
                        "Download to Downloads",
                    )
                    .on_press(open(true)),
                )
                .help(format!("{} ({size})", file.file_name))
                .on_secondary_press_local(crate::context_menu::submission_handler(
                    file.file_name.clone(),
                    file.download_url.clone(),
                    [course_id, folder_id, sub_id, fid],
                ))
                .on_press(open(false)),
            );
            // Puts the file's icon under the middle of the date.
            files = files.child(file_line.px(4.0));
            if let Some(info) = &file.turnitin {
                files = files.child(turnitin_report(info, &format!("{s_ix}/{fl_ix}")));
            }
        }
        if !sub.files.is_empty() {
            record = record.child(files);
        }
        record.children(self.receipt_line(detail, sub_id))
    }

    /// Plays a whole submission in demo scenes, where nothing is sent anywhere.
    pub(crate) fn simulate_submission(&mut self, id: u64, comment: String) {
        let nav = self.navigation;
        let Some(a) = &mut self.assignment else {
            return;
        };
        let (course_id, folder_id) = (a.course_id, a.folder_id);
        let mut detail = a.detail.clone().unwrap_or_default();
        let files: Vec<_> = a
            .selected_files
            .iter()
            .map(|path| api::SubmissionFile {
                file_name: demo_name(path),
                size: a.flow.sizes.get(path).copied().unwrap_or(0),
                ..Default::default()
            })
            .collect();
        let total = files.iter().map(|f| f.size).sum::<u64>().max(1);
        detail.submitted = true;
        detail.submissions.push(api::SubmissionRecord {
            id: detail.submissions.iter().map(|s| s.id).max().unwrap_or(0) + 1,
            submission_date: Some(api::utc_iso(api::now_unix_secs())),
            comment_text: comment,
            files,
        });
        let progress = (1..=40).map(|step| {
            let downloaded = total * step / 40;
            let total = Some(total);
            (
                0.07,
                AppMsg::TransferProgress {
                    id,
                    downloaded,
                    total,
                },
            )
        });
        a.flow.script = progress
            .chain([
                (
                    0.7,
                    AppMsg::TransferFinished {
                        id,
                        message: "Assignment submitted!".into(),
                    },
                ),
                (
                    0.0,
                    AppMsg::AssignmentSubmitted {
                        nav,
                        course_id,
                        folder_id,
                        result: Ok(()),
                    },
                ),
                (
                    1.3,
                    AppMsg::AssignmentSubmissionRefreshed {
                        course_id,
                        folder_id,
                        result: Ok(detail),
                    },
                ),
            ])
            .collect();
    }
}

/// How much a similarity score should worry its reader, as Turnitin colours them.
pub(super) fn similarity_color(score: u8) -> u32 {
    let p = palette();
    match score {
        0..=24 => p.green,
        25..=49 => p.yellow,
        _ => p.red,
    }
}

/// What Turnitin made of a file, under its name.
fn turnitin_report(info: &api::Turnitin, key: &str) -> El {
    let p = palette();
    let mut result = col().min_w(130.0).grow(1.0).gap(6.0);
    let mut line = row().w_full().items_center().gap(8.0).child(
        text("Similarity")
            .font(font_ui(12.0, 500.0))
            .color(tint(p.foreground, 0xb0))
            .grow(1.0),
    );
    if let Some(score) = info.similarity {
        let color = similarity_color(score);
        line = line.child(
            text(format!("{score}%"))
                .font(font_ui(13.0, 700.0))
                .color(rgb(color)),
        );
        result = result
            .child(line)
            .child(ui::meter(f32::from(score) / 100.0, color));
    } else {
        let state = if info.pending {
            "Checking…"
        } else if info.report_url.is_some() {
            "Report ready"
        } else {
            "No report"
        };
        result = result.child(line.child(quiet(state)));
    }
    let mut buttons = row().items_center().gap(6.0);
    for (action, label, hint, url) in [
        (
            "report",
            "Report",
            "Turnitin similarity report",
            &info.report_url,
        ),
        (
            "grading",
            "Marking",
            "Turnitin online grading",
            &info.grading_url,
        ),
    ] {
        if let Some(url) = url.clone() {
            buttons = buttons.child(
                button_icon(format!("assign/turnitin/{key}/{action}"), "external", label)
                    .label(hint)
                    .help(hint)
                    .on_press(move |s: &mut RustZone| s.open_url(&url)),
            );
        }
    }
    row()
        .key(format!("assign/turnitin/{key}"))
        .w_full()
        .pl(52.0)
        .pr(4.0)
        .pb(8.0)
        .items_center()
        .flex_wrap()
        .gap(14.0)
        .child(result)
        .child(buttons)
}

fn demo_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

/// Sample assignment at one stage of a submission. Pressing Submit plays the rest.
pub(crate) fn demo_scene(s: &mut RustZone, stage: &str) {
    crate::demo_scene_populate(s);
    let file = |name: &str, size| api::SubmissionFile {
        file_name: name.into(),
        size,
        ..Default::default()
    };
    let record = |id, date: &str, comment: &str, files| api::SubmissionRecord {
        id,
        submission_date: Some(date.into()),
        comment_text: comment.into(),
        files,
    };
    let instructions = "<p>What matters about an algorithm is <b>how quickly the work grows as the input gets bigger</b>. That idea is called asymptotic analysis, and it is what Big-O describes.</p><p>Draw the functions and watch them grow. By the end you will have seen three rules:</p><ul><li><b>Adding a constant does not matter.</b> 2n and 2n+500 grow at the same speed.</li><li><b>Multiplying by a constant does not matter in the long run.</b> n squared eventually beats 1000n.</li><li><b>The kind of function is what matters.</b> Lines, curves and exponentials are in different leagues.</li></ul><p>Upload your spreadsheet and a short explanation.</p>";
    let detail = api::AssignmentDetail {
        id: 42,
        course_id: 101,
        name: "Practical 1: Asymptotic Analysis".into(),
        submitted: true,
        due_date: Some("2027-01-01T23:59:00Z".into()),
        score: Some("89 / 100".into()),
        feedback_date: Some("15 December 2026 9:44 PM".into()),
        feedback_text: Some("Clear charts. Explain why the constant stops mattering.".into()),
        feedback_attachments: vec![api::FeedbackAttachment {
            name: "Practical_1_Feedback.docx".into(),
            ..Default::default()
        }],
        submissions: vec![
            record(
                2,
                "2026-12-10T14:27:00Z",
                "Added the exponential chart.",
                vec![
                    file("growth.xlsx", 48_213),
                    file("TallestStudent.java", 597),
                ],
            ),
            record(1, "2026-12-01T09:49:00Z", "", vec![file("tallest.go", 173)]),
        ],
        ..Default::default()
    };
    let mut a = AssignmentView {
        course_id: 101,
        folder_id: 42,
        topic: None,
        detail: Some(detail),
        instructions_doc: Some(std::sync::Arc::new(crate::reader::Document::parse(
            instructions,
            url::Url::parse(crate::instance::origin()).unwrap(),
        ))),
        loading: false,
        submitting: false,
        error: None,
        success: None,
        selected_files: vec![],
        pending_nav: None,
        drop_hover: false,
        show_submission_form: false,
        expanded_rubrics: Default::default(),
        flow: SubmitFlow::default(),
    };
    if matches!(stage, "form" | "upload") {
        for (name, size) in [
            ("asymptotic-analysis.pdf", 1_840_000),
            ("growth-charts.xlsx", 912_000),
            ("source.zip", 640_000),
        ] {
            a.flow.sizes.insert(name.into(), size);
            a.selected_files.push(name.into());
        }
        a.show_submission_form = true;
    }
    if stage == "new" {
        let detail = a.detail.as_mut().unwrap();
        detail.submitted = false;
        detail.submissions.clear();
        detail.score = None;
        detail.feedback_text = None;
        detail.feedback_date = None;
        detail.feedback_attachments.clear();
    }
    if stage == "upload" {
        let id = s.transfers.begin_upload("3 files".into());
        s.transfers.update(id, 2_300_000, Some(3_392_000));
        a.flow.transfer = Some(id);
        a.submitting = true;
    }
    if stage == "done" {
        a.success = Some("Added to your submissions".into());
        a.flow.landed = Some(0.0);
        a.flow.fresh = Some(2);
    }
    if stage != "new" {
        s.receipts = vec![crate::receipts::Receipt {
            course_id: 101,
            folder_id: 42,
            submission_id: Some(2),
            sent: vec![Default::default(); 2],
            arrivals: vec![crate::receipts::Arrival::Same; 2],
            checked_at: Some(0),
            ..Default::default()
        }];
    }
    s.assignment = Some(a);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sent_bytes_fill_files_in_order() {
        assert_eq!(file_fractions(&[100, 300], 0.0), [0.0, 0.0]);
        assert_eq!(file_fractions(&[100, 300], 0.25), [1.0, 0.0]);
        assert_eq!(file_fractions(&[100, 300], 0.625), [1.0, 0.5]);
        assert_eq!(file_fractions(&[100, 0, 300], 1.0), [1.0, 1.0, 1.0]);
    }

    #[test]
    fn upload_becomes_a_confirmation_then_the_new_entry() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((1280.0, 900.0), 1.0);
        rt.update(|s, tx| {
            demo_scene(s, "upload");
            tx.instant();
        });
        rt.frame(0.0);
        let id = rt.state.assignment.as_ref().unwrap().flow.transfer.unwrap();
        assert!(rt.find("assign/uploading").is_some());
        assert!(rt.find("assign/choose-files").is_none());
        // The page shows the upload, so the toast does not repeat it.
        assert!(rt.find("upload/percent").is_none());

        rt.update(|s, tx| {
            for message in [
                AppMsg::TransferFinished {
                    id,
                    message: "Assignment submitted!".into(),
                },
                AppMsg::AssignmentSubmitted {
                    nav: s.navigation,
                    course_id: 101,
                    folder_id: 42,
                    result: Ok(()),
                },
            ] {
                s.tx_msg.try_send(message).unwrap();
            }
            s.poll(1.0, tx);
        });
        // The badge carries on in place, neither fading out nor in.
        let opaque = |rt: &rune::Runtime<RustZone>| rt.presented("assign/progress").unwrap().1;
        rt.frame(1.0);
        assert_eq!(opaque(&rt), 1.0);
        rt.frame(1.05);
        assert_eq!(opaque(&rt), 1.0);
        rt.frame(3.0);
        assert!(rt.find("assign/success").is_some());
        assert!(rt.find("assign/refreshing").is_some());
        assert!(rt.find("assign/uploading").is_none());
        assert!(rt.state.toast.is_none());

        rt.update(|s, tx| {
            let mut detail = s.assignment.as_ref().unwrap().detail.clone().unwrap();
            detail.submissions.push(api::SubmissionRecord {
                id: 3,
                submission_date: Some("2026-12-24T10:00:00Z".into()),
                ..Default::default()
            });
            s.tx_msg
                .try_send(AppMsg::AssignmentSubmissionRefreshed {
                    course_id: 101,
                    folder_id: 42,
                    result: Ok(detail),
                })
                .unwrap();
            s.poll(4.0, tx);
        });
        rt.frame(4.0);
        rt.frame(8.0);
        assert_eq!(rt.presented("assign/record/3").unwrap().1, 1.0);
        assert_eq!(rt.state.assignment.as_ref().unwrap().flow.fresh, Some(3));

        rt.update(|s, tx| {
            s.poll(9.0, tx);
        });
        rt.frame(9.0);
        rt.frame(12.0);
        assert!(rt.find("assign/success").is_none());
        assert!(rt.find("assign/show-form").is_some());
    }

    #[test]
    fn failed_upload_keeps_files_and_offers_a_retry() {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.update(|s, tx| {
            s.tx_msg
                .try_send(AppMsg::AssignmentSubmitted {
                    nav: s.navigation,
                    course_id: 101,
                    folder_id: 42,
                    result: Err("Connection lost".into()),
                })
                .unwrap();
            s.poll(0.0, tx);
        });
        rt.frame(0.0);
        assert!(rt.find("assign/error").is_some());
        assert!(rt.find("assign/submit").is_some());
        assert_eq!(
            rt.state.assignment.as_ref().unwrap().selected_files.len(),
            1
        );
    }
}

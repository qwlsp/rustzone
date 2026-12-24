//! Upload and download progress kept separately from short-lived notifications.
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::{
    AppMsg, RustZone, cache, motion,
    theme::palette,
    ui::{font_ui, fs, icon, modal_shadow, r_md, rgb, tint},
};
use rune::{El, Waker, col, row, text};

pub struct Download {
    label: String,
    uploading: bool,
    downloaded: u64,
    total: Option<u64>,
    started: Instant,
}

impl Download {
    fn fraction(&self) -> Option<f32> {
        self.total
            .filter(|&total| total > 0)
            .map(|total| (self.downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }

    /// Amount, speed and time left, each shown as its own item.
    fn facts(&self, elapsed: Duration) -> Vec<String> {
        let sent = cache::format_bytes(self.downloaded);
        let mut facts = vec![match self.total.filter(|&total| total > 0) {
            Some(total) => format!("{sent} of {}", cache::format_bytes(total)),
            None if self.downloaded > 0 && self.uploading => format!("{sent} uploaded"),
            None if self.downloaded > 0 => format!("{sent} downloaded"),
            None => return vec!["Connecting…".into()],
        }];
        if self.fraction() == Some(1.0) {
            facts.push("Finishing…".into());
        } else if elapsed.as_secs_f64() >= 0.5 && self.downloaded > 0 {
            let speed = self.downloaded as f64 / elapsed.as_secs_f64();
            facts.push(format!("{}/s", cache::format_bytes(speed as u64)));
            if let Some(total) = self.total.filter(|&total| total > self.downloaded) {
                let seconds = ((total - self.downloaded) as f64 / speed).ceil() as u64;
                facts.push(time_left(seconds));
            }
        }
        facts
    }
}

#[derive(Default)]
pub struct Transfers {
    next_id: u64,
    active: BTreeMap<u64, Download>,
}

pub(crate) fn time_left(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s left")
    } else {
        format!("{}m {}s left", seconds / 60, seconds % 60)
    }
}

impl Transfers {
    pub fn begin(&mut self, label: String) -> u64 {
        self.begin_transfer(label, false)
    }

    pub fn begin_upload(&mut self, label: String) -> u64 {
        self.begin_transfer(label, true)
    }

    fn begin_transfer(&mut self, label: String, uploading: bool) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.active.insert(
            id,
            Download {
                label,
                uploading,
                downloaded: 0,
                total: None,
                started: Instant::now(),
            },
        );
        id
    }

    pub fn update(&mut self, id: u64, downloaded: u64, total: Option<u64>) {
        if let Some(download) = self.active.get_mut(&id) {
            download.downloaded = downloaded;
            download.total = total.filter(|&total| total > 0);
        }
    }

    /// Fraction sent and the facts line of a running transfer.
    pub fn progress(&self, id: u64) -> Option<(Option<f32>, Vec<String>)> {
        let transfer = self.active.get(&id)?;
        Some((
            transfer.fraction(),
            transfer.facts(transfer.started.elapsed()),
        ))
    }

    pub fn finish(&mut self, id: u64) -> bool {
        self.active.remove(&id).is_some()
    }
}

pub fn reporter(
    id: u64,
    tx: async_channel::Sender<AppMsg>,
    waker: Option<Waker>,
) -> impl FnMut(u64, Option<u64>) {
    move |downloaded, total| {
        let _ = tx.try_send(AppMsg::TransferProgress {
            id,
            downloaded,
            total,
        });
        if let Some(waker) = &waker {
            waker();
        }
    }
}

fn facts_row(key: String, facts: Vec<String>, gap: f32) -> El {
    let p = palette();
    let mut line = row()
        .key(key)
        .min_w(0.0)
        .items_center()
        .flex_wrap()
        .gap(gap);
    for (ix, fact) in facts.into_iter().enumerate() {
        line = line.child(
            text(fact)
                .font(font_ui(10.5, 400.0))
                .color(if ix == 0 {
                    tint(p.foreground, 0xc8)
                } else {
                    tint(p.foreground, 0x90)
                })
                .shrink_by(0.0),
        );
    }
    line
}

impl RustZone {
    pub fn notification_pill(&self, width: f32, max_height: f32) -> Option<El> {
        let p = palette();
        let available = (width - 32.0).max(1.0);
        let compact = available < 360.0;
        let minimal = available < 200.0 || max_height < fs(12.5) * 2.8 + fs(10.5) * 2.8 + 38.0;
        let message_lines = ((max_height - if minimal { 12.0 } else { 20.0 }) / (fs(12.5) * 1.5))
            .floor()
            .clamp(1.0, 3.0) as usize;
        let mut card = col()
            .key("app/toast-card")
            .max_w(available.min(520.0))
            .max_h(max_height.max(1.0))
            .min_w(0.0)
            .px(if compact { 12.0 } else { 14.0 })
            .py(if minimal { 6.0 } else { 10.0 })
            .gap(if minimal { 6.0 } else { 9.0 })
            .radius(r_md())
            .clip_rounded(r_md())
            .continuous_corners()
            .fill(rgb(p.raised))
            .border(1.0, tint(p.accent, 0x55))
            .box_shadow(modal_shadow())
            .transition(motion::toast_transition())
            .transition_motion(motion::pop(), motion::snappy());
        // The assignment page draws its own upload, so the toast leaves that one out.
        let mut elsewhere = self
            .transfers
            .active
            .iter()
            .rev()
            .filter(|(id, _)| !self.assignment_shows_transfer(**id));
        if let Some((id, download)) = elsewhere.next() {
            let direction = if download.uploading {
                "upload"
            } else {
                "download"
            };
            let action = if download.uploading {
                "Uploading"
            } else {
                "Downloading"
            };
            let fraction = download.fraction();
            let percent = fraction.map_or("…".into(), |value| {
                format!("{:.0}%", (value * 100.0).floor())
            });
            let mut facts = download.facts(download.started.elapsed());
            let others = elsewhere.count();
            if others > 0 {
                facts.push(format!("{} transfers", others + 1));
            }
            let mut bar =
                crate::ui::progress_bar(format!("{direction}/progress/{id}"), fraction, 3.0)
                    .role("progressbar")
                    .label(format!("{action} {}", download.label));
            if let Some(value) = fraction {
                bar = bar.range_value(value as f64, 0.0, 1.0);
            }
            card = card.w(available.min(460.0));
            if minimal {
                card = card.child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(6.0)
                        .child(
                            text(&download.label)
                                .key(format!("{direction}/label"))
                                .font(font_ui(12.0, 500.0))
                                .color(rgb(p.foreground))
                                .grow(1.0)
                                .min_w(0.0)
                                .truncate()
                                .elide_middle()
                                .help(&download.label),
                        )
                        .child(
                            text(percent)
                                .key(format!("{direction}/percent"))
                                .font(font_ui(12.0, 600.0))
                                .color(rgb(p.accent))
                                .shrink_by(0.0),
                        ),
                );
            } else if compact {
                card = card
                    .child(
                        row()
                            .w_full()
                            .items_start()
                            .gap(8.0)
                            .child(icon(direction, 16.0, rgb(p.accent)).shrink_by(0.0))
                            .child(
                                text(&download.label)
                                    .key(format!("{direction}/label"))
                                    .font(font_ui(12.5, 500.0))
                                    .color(rgb(p.foreground))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap_anywhere()
                                    .max_lines(2)
                                    .elide_middle()
                                    .help(format!("{action} {}", download.label)),
                            ),
                    )
                    .child(
                        row()
                            .w_full()
                            .items_center()
                            .gap(8.0)
                            .child(facts_row(format!("{direction}/detail"), facts, 10.0).grow(1.0))
                            .child(
                                text(percent)
                                    .key(format!("{direction}/percent"))
                                    .font(font_ui(12.0, 600.0))
                                    .color(rgb(p.accent))
                                    .shrink_by(0.0),
                            ),
                    );
            } else {
                card = card.child(
                    row()
                        .w_full()
                        .items_center()
                        .gap(10.0)
                        .child(icon(direction, 16.0, rgb(p.accent)).shrink_by(0.0))
                        .child(
                            col()
                                .grow(1.0)
                                .min_w(0.0)
                                .gap(4.0)
                                .child(
                                    text(format!("{action} {}", download.label))
                                        .key(format!("{direction}/label"))
                                        .font(font_ui(12.5, 500.0))
                                        .color(rgb(p.foreground))
                                        .truncate()
                                        .help(&download.label),
                                )
                                .child(facts_row(format!("{direction}/detail"), facts, 16.0)),
                        )
                        .child(
                            text(percent)
                                .key(format!("{direction}/percent"))
                                .font(font_ui(12.0, 600.0))
                                .color(rgb(p.accent))
                                .shrink_by(0.0),
                        ),
                );
            }
            card = card.child(bar);
        } else {
            let (message, _) = self.toast.as_ref()?;
            if compact {
                card = card.w(available);
            }
            card = card.child(
                row()
                    .w_full()
                    .min_w(0.0)
                    .items_start()
                    .gap(8.0)
                    .child(icon("check", 14.0, rgb(p.accent)).shrink_by(0.0))
                    .child(
                        text(message)
                            .key("notification/message")
                            .font(font_ui(12.5, 500.0))
                            .color(rgb(p.foreground))
                            .wrap_anywhere()
                            .max_lines(message_lines)
                            .min_w(0.0)
                            .grow(1.0)
                            .help(message),
                    ),
            );
        }
        Some(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_tracks_known_and_unknown_sizes_without_inventing_percentages() {
        let mut jobs = Transfers::default();
        let id = jobs.begin("Case 2.zip".into());
        assert_eq!(jobs.active[&id].fraction(), None);
        jobs.update(id, 1024, None);
        assert_eq!(jobs.active[&id].fraction(), None);
        assert!(
            jobs.active[&id]
                .facts(Duration::ZERO)
                .concat()
                .contains("downloaded")
        );
        jobs.update(id, 1_048_576, Some(4_194_304));
        assert_eq!(jobs.active[&id].fraction(), Some(0.25));
        assert!(
            jobs.active[&id]
                .facts(Duration::from_secs(2))
                .contains(&"6s left".into())
        );
        jobs.update(id, 500, Some(400));
        assert_eq!(jobs.active[&id].fraction(), Some(1.0));
    }

    #[test]
    fn finishing_one_download_keeps_the_other_and_ignores_late_progress() {
        let mut jobs = Transfers::default();
        let first = jobs.begin("one.zip".into());
        let second = jobs.begin("two.zip".into());
        assert!(jobs.finish(second));
        jobs.update(second, 100, Some(100));
        assert_eq!(jobs.active.len(), 1);
        assert!(jobs.active.contains_key(&first));
        assert!(!jobs.finish(second));
        assert!(jobs.finish(first));
        assert!(jobs.active.is_empty());
    }
}

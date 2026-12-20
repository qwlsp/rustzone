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

    fn detail(&self, elapsed: Duration) -> String {
        let mut detail = match self.total.filter(|&total| total > 0) {
            Some(total) => format!(
                "{} / {}",
                cache::format_bytes(self.downloaded),
                cache::format_bytes(total)
            ),
            None if self.downloaded > 0 => {
                format!(
                    "{} {}",
                    cache::format_bytes(self.downloaded),
                    if self.uploading {
                        "uploaded"
                    } else {
                        "downloaded"
                    }
                )
            }
            None => return "Connecting…".into(),
        };
        if self.fraction() == Some(1.0) {
            return format!("{detail} · Finishing…");
        }
        if elapsed.as_secs_f64() >= 0.5 && self.downloaded > 0 {
            let speed = self.downloaded as f64 / elapsed.as_secs_f64();
            detail.push_str(&format!(" · {}/s", cache::format_bytes(speed as u64)));
            if let Some(total) = self.total.filter(|&total| total > self.downloaded) {
                let seconds = ((total - self.downloaded) as f64 / speed).ceil() as u64;
                let remaining = if seconds < 60 {
                    format!("{seconds}s")
                } else {
                    format!("{}m {}s", seconds / 60, seconds % 60)
                };
                detail.push_str(&format!(" · {remaining} left"));
            }
        }
        detail
    }
}

#[derive(Default)]
pub struct Transfers {
    next_id: u64,
    active: BTreeMap<u64, Download>,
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
        if let Some((id, download)) = self.transfers.active.last_key_value() {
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
            let mut detail = download.detail(download.started.elapsed());
            if self.transfers.active.len() > 1 {
                detail.push_str(&format!(" · {} transfers", self.transfers.active.len()));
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
                            .child(
                                text(detail)
                                    .key(format!("{direction}/detail"))
                                    .font(font_ui(10.5, 400.0))
                                    .color(rgb(p.muted))
                                    .grow(1.0)
                                    .min_w(0.0)
                                    .wrap_anywhere()
                                    .max_lines(2),
                            )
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
                                .child(
                                    text(detail)
                                        .key(format!("{direction}/detail"))
                                        .font(font_ui(10.5, 400.0))
                                        .color(rgb(p.muted))
                                        .truncate(),
                                ),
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
                .detail(Duration::ZERO)
                .contains("downloaded")
        );
        jobs.update(id, 1_048_576, Some(4_194_304));
        assert_eq!(jobs.active[&id].fraction(), Some(0.25));
        assert!(
            jobs.active[&id]
                .detail(Duration::from_secs(2))
                .contains("6s left")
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

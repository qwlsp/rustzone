use crate::{
    RustZone,
    theme::palette,
    ui::{caption, contrast_text, font_mono, glass_tokens, icon, icon_control, r_lg, rgb, tint},
};
use rune::{El, PlayerState, SurfaceFit, col, el, row, text};
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::Player;
#[cfg(not(target_os = "linux"))]
pub use rune::Player;

/// Loads the media library. The first time scans its plugins, so call this off the UI thread.
/// A failure is reported when the player starts.
pub fn prepare() {
    #[cfg(target_os = "linux")]
    let _ = gstreamer::init();
}

pub fn start_stream(
    stream: crate::api::video::Stream,
    waker: Option<rune::Waker>,
) -> anyhow::Result<Player> {
    #[cfg(target_os = "linux")]
    {
        Player::new("appsrc://", false, waker, Some(stream))
    }
    #[cfg(not(target_os = "linux"))]
    {
        start(&stream, false, waker)
    }
}

pub fn start(uri: &str, audio: bool, waker: Option<rune::Waker>) -> anyhow::Result<Player> {
    #[cfg(target_os = "linux")]
    {
        Player::new(uri, audio, waker, None)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let url = url::Url::parse(uri)?;
        let source = if url.scheme() == "file" {
            rune::MediaSource::File(
                url.to_file_path()
                    .map_err(|_| anyhow::anyhow!("Invalid media path"))?,
            )
        } else {
            rune::MediaSource::Url(uri.to_owned())
        };
        let player = if audio {
            Player::audio(source)
        } else {
            Player::new(source)
        };
        if let Some(w) = waker {
            player.set_waker(w);
        }
        player.set_muted(false);
        player.play();
        Ok(player)
    }
}
pub fn audio(kind: &str) -> bool {
    matches!(kind, "MP3" | "M4A" | "OGG" | "WAV" | "FLAC")
}
pub fn supported(kind: &str) -> bool {
    // rune-media currently has no Android backend; return false on Android so audio/video
    // delegates cleanly to Android's native ACTION_VIEW media player instead of failing inline.
    if cfg!(target_os = "android") {
        return false;
    }
    if audio(kind) {
        return true;
    }
    if cfg!(target_os = "linux") {
        matches!(kind, "MP4" | "WEBM" | "MOV" | "M4V")
    } else {
        // AVFoundation (macOS) and Media Foundation (Windows) do not natively decode WebM video.
        matches!(kind, "MP4" | "MOV" | "M4V")
    }
}

fn clock(seconds: f64) -> String {
    let t = seconds as u64;
    format!("{}:{:02}", t / 60, t % 60)
}
pub fn view(player: &Player, scrub: Option<f32>, viewport_w: f32) -> El {
    let p = palette();
    let mut view = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .center()
        .gap(14.)
        .padding(16.);
    if let PlayerState::Failed(e) = player.state() {
        return view.child(caption(format!("Playback failed. {e}")).wrap());
    }
    if player.is_audio() {
        view = view.child(icon("volume", 44., rgb(p.accent)));
    } else {
        let surface = el()
            .key("media/surface")
            .w_full()
            .grow(1.)
            .min_h(0.)
            .center()
            .radius(r_lg())
            .clip_rounded(r_lg())
            .on_press(|s: &mut RustZone| s.media_toggle());
        #[cfg(target_os = "linux")]
        let surface = match &player.frame {
            Some(frame) => surface.pixels_fit(frame, SurfaceFit::Fit),
            None => surface.child(caption("Buffering…")),
        };
        #[cfg(not(target_os = "linux"))]
        let surface = surface.video(player, SurfaceFit::Fit);
        view = view.child(surface);
    }
    let compact = viewport_w < 580.;
    let duration = player.duration().filter(|v| *v > 0.);
    let time = scrub.unwrap_or_else(|| player.time() as f32);
    let slider = if let Some(duration) = duration {
        let time = time.clamp(0., duration as f32);
        crate::syntax::slider(
            "media/position",
            time,
            0.0,
            duration as f32,
            0.1,
            rgb(p.accent),
            true,
            |s: &mut RustZone, t, done, _| {
                if let Some(prev) = &mut s.doc_preview {
                    prev.scrub = (!done).then_some(t);
                    if done && let Some(p) = &mut prev.player {
                        p.seek(t as f64);
                    }
                }
            },
        )
    } else {
        el().w_full().h(4.).radius(2.).fill(rgb(p.border))
    };
    let stamp = |value: String, color| {
        text(value)
            .font(font_mono(12., 500.))
            .color(rgb(color))
            .shrink_by(0.)
    };
    let timeline = row()
        .key("media/timeline")
        .items_center()
        .gap(10.)
        .child(stamp(clock(time as f64), p.foreground))
        .child(col().grow(1.).min_w(0.).child(slider))
        .child(stamp(
            duration.map(clock).unwrap_or_else(|| "–:––".into()),
            p.muted,
        ));
    let transport_icon =
        |key, hint, name| icon_control(key, hint, icon(name, 21., rgb(p.foreground))).radius(17.);
    let (glyph, hint) = if player.is_playing() {
        ("pause", "Pause (Space)")
    } else {
        ("play", "Play (Space)")
    };
    let transport = row()
        .items_center()
        .gap(5.)
        .shrink_by(0.)
        .child(
            transport_icon("media/prev", "Back 10 seconds (←)", "back-ten")
                .on_press(|s: &mut RustZone| s.media_seek(-10.)),
        )
        .child(
            icon_control(
                "media/play",
                hint,
                icon(glyph, 19., contrast_text(p.accent)),
            )
            .size(38., 38.)
            .radius(19.)
            .fill(rgb(p.accent))
            .hover_fill(rgb(p.accent))
            .hover_brightness(1.1)
            .on_press(|s: &mut RustZone| s.media_toggle()),
        )
        .child(
            transport_icon("media/next", "Forward 10 seconds (→)", "forward-ten")
                .on_press(|s: &mut RustZone| s.media_seek(10.)),
        );
    let rate = player.rate();
    let speed = icon_control(
        "media/rate",
        "Playback speed",
        text(format!("{rate}×"))
            .font(font_mono(12., 600.))
            .color(rgb(if rate == 1. { p.foreground } else { p.accent })),
    )
    .size(54., 30.)
    .radius(15.)
    .fill(tint(p.foreground, 0x0e))
    .on_press(|s: &mut RustZone| {
        if let Some(p) = s.media_player() {
            let next = [0.5, 0.75, 1., 1.25, 1.5, 1.75, 2.]
                .into_iter()
                .find(|&r| r > p.rate() + 0.01)
                .unwrap_or(0.5);
            p.set_rate(next);
            s.state.media_playback_rate = next;
            s.state.save();
        }
    });
    let note_stamp = icon_control(
        "media/note-stamp",
        "Insert timestamp into study note",
        icon("file_text", 16., rgb(p.foreground)),
    )
    .radius(17.)
    .on_press(|s: &mut RustZone| {
        if let Some((cid, tid, title)) = s.doc_preview.as_ref().and_then(|pr| {
            pr.course_id
                .map(|cid| (cid, pr.topic.topic_id, pr.topic.title.clone()))
        }) {
            if s.note_editor
                .as_ref()
                .is_none_or(|e| e.course_id != cid || e.topic_id != tid)
            {
                let secs = s
                    .doc_preview
                    .as_ref()
                    .and_then(|p| p.player.as_ref())
                    .map_or(0, |p| p.time().max(0.) as u64);
                let stamp = if secs >= 3600 {
                    format!(
                        "[{}:{:02}:{:02}] ",
                        secs / 3600,
                        (secs % 3600) / 60,
                        secs % 60
                    )
                } else {
                    format!("[{}:{:02}] ", secs / 60, secs % 60)
                };
                s.open_note_with_link(cid, tid, title, Some(stamp));
                return;
            }
            if let Some(ed) = &mut s.note_editor {
                ed.docked = true;
            }
            s.insert_preview_link_into_note();
        }
    });
    let (glyph, hint) = if player.muted() {
        ("muted", "Unmute")
    } else {
        ("volume", "Mute")
    };
    let sound = icon_control("media/mute", hint, icon(glyph, 18., rgb(p.foreground)))
        .radius(17.)
        .on_press(|s: &mut RustZone| {
            if let Some(p) = s.media_player() {
                p.set_muted(!p.muted())
            }
        });
    let (fill, rim, shadow) = glass_tokens();
    let bar = if compact {
        col()
            .w_full()
            .px(12.)
            .py(10.)
            .gap(6.)
            .radius(24.)
            .child(timeline.w_full())
            .child(
                row()
                    .w_full()
                    .items_center()
                    .justify_between()
                    .child(speed)
                    .child(transport)
                    .child(row().w(54.).justify_end().child(sound)),
            )
    } else {
        row()
            .w_full()
            .max_w(920.)
            .h(58.)
            .px(12.)
            .gap(14.)
            .items_center()
            .radius(29.)
            .child(transport)
            .child(timeline.grow(1.).min_w(0.))
            .child(speed)
            .child(note_stamp)
            .child(sound)
    };
    view.child(
        bar.key("media/toolbar")
            .shrink_by(0.)
            .continuous_corners()
            .fill(fill)
            .border(1., rim)
            .shadow(6., 18., shadow),
    )
}
impl RustZone {
    pub(crate) fn media_player(&mut self) -> Option<&mut Player> {
        self.doc_preview.as_mut()?.player.as_mut()
    }
    pub(crate) fn media_toggle(&mut self) {
        let was_playing = self.media_player().is_some_and(|p| p.is_playing());
        if let Some(p) = self.media_player() {
            if was_playing { p.pause() } else { p.play() }
        }
        if was_playing {
            self.save_current_media_position();
        }
    }
    pub(crate) fn media_step_rate(&mut self, delta: isize) {
        const RATES: &[f32] = &[0.5, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0];
        let Some(current) = self.media_player().map(|p| p.rate()) else {
            return;
        };
        let ix = RATES
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| (**a - current).abs().total_cmp(&(**b - current).abs()))
            .map(|(i, _)| i)
            .unwrap_or(2);
        let next_ix = (ix as isize + delta).clamp(0, RATES.len() as isize - 1) as usize;
        let next = RATES[next_ix];
        if let Some(p) = self.media_player() {
            p.set_rate(next);
        }
        self.state.media_playback_rate = next;
        self.state.save();
        self.push_toast(format!("Playback speed {next}×"));
    }
    pub(crate) fn media_seek(&mut self, delta: f64) {
        if let Some(player) = self.media_player() {
            player.seek(
                (player.time() + delta)
                    .max(0.)
                    .min(player.duration().unwrap_or(f64::MAX)),
            );
        }
    }
}

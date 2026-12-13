use crate::{
    RustZone,
    theme::palette,
    ui::{button, button_accent, caption, icon, r_lg, rgb},
};
use rune::{El, Player, PlayerState, SurfaceFit, col, el, row};
pub fn audio(kind: &str) -> bool {
    matches!(kind, "MP3" | "M4A" | "OGG" | "WAV" | "FLAC")
}
pub fn supported(kind: &str) -> bool {
    audio(kind) || matches!(kind, "MP4" | "WEBM" | "MOV" | "M4V")
}

fn clock(seconds: f64) -> String {
    let t = seconds as u64;
    format!("{}:{:02}", t / 60, t % 60)
}
pub fn view(player: &Player, label: &rune::LiveText) -> El {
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
        view = view.child(
            el().w_full()
                .grow(1.)
                .min_h(0.)
                .radius(r_lg())
                .clip_rounded(r_lg())
                .video(player, SurfaceFit::Fit),
        );
    }
    let controls = row()
        .gap(10.)
        .items_center()
        .child(button("media/prev", "−10s").on_press(|s: &mut RustZone| s.media_seek(-10.)))
        .child(
            button_accent(
                "media/play",
                if player.is_playing() { "Pause" } else { "Play" },
            )
            .on_press(|s: &mut RustZone| {
                if let Some(p) = s.doc_preview.as_ref().and_then(|d| d.player.as_ref()) {
                    if p.is_playing() { p.pause() } else { p.play() }
                }
            }),
        )
        .child(button("media/next", "+10s").on_press(|s: &mut RustZone| s.media_seek(10.)));
    label.set(timestamp(player));
    view.child(caption("").live_text(label)).child(controls)
}
pub(crate) fn timestamp(player: &Player) -> String {
    format!(
        "{} / {}",
        clock(player.time()),
        player
            .duration()
            .map(clock)
            .unwrap_or_else(|| "–:––".into())
    )
}
impl RustZone {
    fn media_seek(&self, delta: f64) {
        if let Some(player) = self.doc_preview.as_ref().and_then(|p| p.player.as_ref()) {
            player.seek(
                (player.time() + delta)
                    .max(0.)
                    .min(player.duration().unwrap_or(f64::MAX)),
            );
        }
    }
}

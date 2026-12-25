//! Rune has no Linux video decoder. GStreamer owns decoding and the audio clock.
//! Pull only the newest synchronized frame on GStreamer's streaming thread so the UI thread
//! never copies multi-megabyte RGBA frames.
use gstreamer::{self as gst, ClockTime, State, prelude::*};
use gstreamer_app::AppSink;
use rune::{Pixels, PlayerState};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

pub struct Player {
    pipeline: gst::Element,
    sink: Option<AppSink>,
    latest_frame: Arc<Mutex<Option<Pixels>>>,
    cancelled: Arc<AtomicBool>,
    pub frame: Option<Pixels>,
    audio: bool,
    playing: bool,
    ended: bool,
    error: Option<String>,
    rate: f32,
    cached_duration: Option<f64>,
    cached_position: f64,
    cached_muted: AtomicBool,
    preroll_done: bool,
    pending_seek: Option<f64>,
}

impl Player {
    pub fn new(
        uri: &str,
        audio: bool,
        waker: Option<rune::Waker>,
        stream: Option<crate::api::video::Stream>,
    ) -> anyhow::Result<Self> {
        gst::init()?;
        let latest_frame: Arc<Mutex<Option<Pixels>>> = Arc::new(Mutex::new(None));
        let cancelled = Arc::new(AtomicBool::new(false));
        let (pipeline, sink) = if audio {
            let fake = gst::ElementFactory::make("fakesink")
                .property("sync", false)
                .build()?;
            let pipeline = gst::ElementFactory::make("playbin")
                .property("uri", uri)
                .property("video-sink", &fake)
                .build()?;
            (pipeline, None)
        } else {
            let caps = gst::Caps::builder("video/x-raw")
                .field("format", "RGBA")
                .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                .field("width", gst::IntRange::new(1i32, 1920))
                .field("height", gst::IntRange::new(1i32, 1080))
                .build();
            let sink = AppSink::builder()
                .caps(&caps)
                .max_buffers(1)
                .drop(true)
                .sync(true)
                .build();
            let slot_preroll = latest_frame.clone();
            let slot_sample = latest_frame.clone();
            let spare_preroll: Spare = Default::default();
            let spare_sample = spare_preroll.clone();
            let wake_preroll = waker.clone();
            let wake_sample = waker;
            sink.set_callbacks(
                gstreamer_app::AppSinkCallbacks::builder()
                    .new_preroll(move |appsink| {
                        if let Ok(sample) = appsink.pull_preroll()
                            && let Some(px) = decode_frame(&sample, &spare_preroll)
                        {
                            let old = slot_preroll.lock().ok().and_then(|mut g| g.replace(px));
                            drop(old);
                            if let Some(w) = &wake_preroll {
                                w();
                            }
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .new_sample(move |appsink| {
                        if let Ok(sample) = appsink.pull_sample()
                            && slot_sample.lock().is_ok_and(|g| g.is_none())
                            && let Some(px) = decode_frame(&sample, &spare_sample)
                        {
                            let old = slot_sample.lock().ok().and_then(|mut g| g.replace(px));
                            drop(old);
                            if let Some(w) = &wake_sample {
                                w();
                            }
                        }
                        Ok(gst::FlowSuccess::Ok)
                    })
                    .build(),
            );
            let pipeline = gst::ElementFactory::make("playbin")
                .property("uri", uri)
                .property("video-sink", &sink)
                .build()?;
            (pipeline, Some(sink))
        };
        if let Some(stream) = stream {
            let stream = std::sync::Mutex::new(Some(stream));
            let cancel = cancelled.clone();
            pipeline.connect("source-setup", false, move |args| {
                if let Ok(src) = args[1].get::<gstreamer_app::AppSrc>()
                    && let Some(stream) = stream.lock().ok()?.take()
                {
                    configure_source(&src, stream, cancel.clone());
                }
                None
            });
        }
        if let Ok(tempo) = gst::ElementFactory::make("scaletempo").build() {
            pipeline.set_property("audio-filter", &tempo);
        }
        #[cfg(test)]
        pipeline.set_property(
            "audio-sink",
            gst::ElementFactory::make("fakesink")
                .property("sync", true)
                .build()?,
        );
        let mut player = Self {
            pipeline,
            sink,
            latest_frame,
            cancelled,
            audio,
            frame: None,
            playing: false,
            ended: false,
            error: None,
            rate: 1.,
            cached_duration: None,
            cached_position: 0.,
            cached_muted: AtomicBool::new(false),
            preroll_done: false,
            pending_seek: None,
        };
        player.play();
        Ok(player)
    }

    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        if let Some(bus) = self.pipeline.bus() {
            while let Some(message) = bus.pop() {
                match message.view() {
                    gst::MessageView::Error(_) => {
                        self.playing = false;
                        self.error = Some("Could not play this media. Try downloading it.".into());
                        // Otherwise the rest of it keeps downloading and decoding.
                        stop(&self.pipeline);
                        changed = true;
                    }
                    gst::MessageView::Eos(_) => {
                        self.playing = false;
                        self.ended = true;
                        changed = true;
                    }
                    gst::MessageView::DurationChanged(_) => {
                        if let Some(d) = self.pipeline.query_duration::<ClockTime>() {
                            self.cached_duration = Some(d.seconds_f64());
                            changed = true;
                        }
                    }
                    gst::MessageView::AsyncDone(_) => {
                        self.preroll_done = true;
                        if let Some(d) = self.pipeline.query_duration::<ClockTime>() {
                            self.cached_duration = Some(d.seconds_f64());
                            changed = true;
                        }
                        if let Some(target) = self.pending_seek.take() {
                            self.seek_at(target, self.rate);
                            changed = true;
                        }
                    }
                    _ => {}
                }
            }
        }
        if self.cached_duration.is_none()
            && let Some(d) = self.pipeline.query_duration::<ClockTime>()
        {
            self.cached_duration = Some(d.seconds_f64());
        }
        if let Some(pos) = self.pipeline.query_position::<ClockTime>() {
            let secs = pos.seconds_f64();
            if (secs - self.cached_position).abs() >= 0.05 {
                self.cached_position = secs;
                changed = true;
            }
        }
        if let Ok(mut slot) = self.latest_frame.try_lock()
            && let Some(frame) = slot.take()
        {
            self.frame = Some(frame);
            changed = true;
        }
        changed
    }

    pub fn state(&self) -> PlayerState {
        if let Some(error) = &self.error {
            PlayerState::Failed(error.clone())
        } else if self.ended {
            PlayerState::Ended
        } else if !self.audio && self.frame.is_none() {
            PlayerState::Loading
        } else if self.playing {
            PlayerState::Playing
        } else {
            PlayerState::Ready
        }
    }
    pub fn is_audio(&self) -> bool {
        self.audio
    }
    pub fn is_playing(&self) -> bool {
        self.playing
    }
    pub fn time(&self) -> f64 {
        self.cached_position
    }
    pub fn duration(&self) -> Option<f64> {
        self.cached_duration.or_else(|| {
            self.pipeline
                .query_duration::<ClockTime>()
                .map(|t| t.seconds_f64())
        })
    }
    pub fn rate(&self) -> f32 {
        self.rate
    }
    pub fn muted(&self) -> bool {
        self.cached_muted.load(Ordering::Relaxed)
    }
    pub fn set_muted(&self, value: bool) {
        self.cached_muted.store(value, Ordering::Relaxed);
        self.pipeline.set_property("mute", value);
    }
    pub fn play(&mut self) {
        if self.ended {
            self.seek(0.);
        }
        self.playing = self.pipeline.set_state(State::Playing).is_ok();
        if !self.playing {
            self.error = Some("Check the GStreamer plugins or open the downloaded file.".into());
        }
    }
    pub fn pause(&mut self) {
        let _ = self.pipeline.set_state(State::Paused);
        self.playing = false;
    }
    pub fn seek(&mut self, seconds: f64) {
        self.seek_at(seconds, self.rate);
    }
    pub fn set_rate(&mut self, rate: f32) {
        self.seek_at(self.time(), rate);
    }
    fn seek_at(&mut self, seconds: f64, rate: f32) {
        if !seconds.is_finite() {
            return;
        }
        let seconds = seconds.max(0.0);
        if !self.preroll_done {
            self.pending_seek = Some(seconds);
            self.rate = rate;
            self.cached_position = seconds;
            return;
        }
        if self
            .pipeline
            .seek(
                rate as f64,
                gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                gst::SeekType::Set,
                ClockTime::from_seconds_f64(seconds),
                gst::SeekType::None,
                ClockTime::NONE,
            )
            .is_ok()
        {
            self.rate = rate;
            self.cached_position = seconds;
            self.ended = false;
        }
    }
}

/// The buffers of the last few frames. A 1080p frame takes 8 MB, so one that is no longer
/// on screen is filled again instead of allocating another.
type Spare = Arc<Mutex<Vec<Arc<[u8]>>>>;

fn spare_buffer(spare: &Spare, len: usize) -> Arc<[u8]> {
    let mut spare = spare.lock().unwrap_or_else(|e| e.into_inner());
    spare.retain(|buf| buf.len() == len);
    match spare.iter_mut().position(|buf| Arc::get_mut(buf).is_some()) {
        Some(free) => spare.swap_remove(free),
        None => std::iter::repeat_n(0, len).collect(),
    }
}

fn decode_frame(sample: &gst::Sample, spare: &Spare) -> Option<Pixels> {
    let caps = sample.caps()?.structure(0)?;
    let width = caps.get::<i32>("width").ok()? as u32;
    let height = caps.get::<i32>("height").ok()? as u32;
    if width == 0 || height == 0 {
        return None;
    }
    let map = sample.buffer()?.map_readable().ok()?;
    let row_bytes = width as usize * 4;
    let expected = row_bytes.checked_mul(height as usize)?;
    if map.len() < expected || !map.len().is_multiple_of(height as usize) {
        return None;
    }
    let stride = map.len() / height as usize;
    let mut frame = spare_buffer(spare, expected);
    let out = Arc::get_mut(&mut frame)?;
    if stride == row_bytes {
        out.copy_from_slice(map.as_slice());
    } else {
        for (to, from) in out
            .chunks_exact_mut(row_bytes)
            .zip(map.as_slice().chunks_exact(stride))
        {
            to.copy_from_slice(&from[..row_bytes]);
        }
    }
    let mut kept = spare.lock().unwrap_or_else(|e| e.into_inner());
    if kept.len() < 4 {
        kept.push(frame.clone());
    }
    drop(kept);
    Some(Pixels::from_shared(width, height, frame))
}

#[test]
fn a_frame_buffer_is_reused_only_once_nothing_shows_it() {
    let spare: Spare = Default::default();
    let shown = spare_buffer(&spare, 16);
    spare.lock().unwrap().push(shown.clone());
    let first = shown.as_ptr();
    assert_ne!(spare_buffer(&spare, 16).as_ptr(), first);
    drop(shown);
    assert_eq!(spare_buffer(&spare, 16).as_ptr(), first);
}

impl Drop for Player {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(bus) = self.pipeline.bus() {
            bus.set_flushing(true);
        }
        if let Some(sink) = &self.sink {
            sink.set_callbacks(gstreamer_app::AppSinkCallbacks::builder().build());
        }
        // Network teardown may block, especially when closing during a seek.
        stop(&self.pipeline);
    }
}

fn stop(pipeline: &gst::Element) {
    let pipeline = pipeline.clone();
    std::thread::spawn(move || {
        let _ = pipeline.set_state(State::Null);
    });
}

fn configure_source(
    source: &gstreamer_app::AppSrc,
    mut stream: crate::api::video::Stream,
    cancelled: Arc<AtomicBool>,
) {
    use gstreamer_app::{AppSrcCallbacks, AppStreamType};
    use std::sync::atomic::AtomicU64;
    stream.set_cancel(cancelled.clone());
    source.set_stream_type(AppStreamType::Seekable);
    source.set_format(gst::Format::Bytes);
    source.set_size(stream.length as i64);
    source.set_max_bytes(1024 * 1024);
    let cursor = Arc::new(AtomicU64::new(0));
    let seek = cursor.clone();
    let length = stream.length;
    source.set_callbacks(
        AppSrcCallbacks::builder()
            .seek_data(move |_, offset| {
                if offset > length {
                    return false;
                }
                seek.store(offset, Ordering::Release);
                true
            })
            .need_data(move |src, _| {
                if cancelled.load(Ordering::Acquire) {
                    let _ = src.end_of_stream();
                    return;
                }
                let offset = cursor.load(Ordering::Acquire);
                let Ok(mut gst_buf) = gst::Buffer::with_size(64 * 1024) else {
                    let _ = src.end_of_stream();
                    return;
                };
                let read_res = {
                    let Some(mut map) = gst_buf.get_mut().and_then(|b| b.map_writable().ok())
                    else {
                        let _ = src.end_of_stream();
                        return;
                    };
                    stream.read_at(offset, map.as_mut_slice())
                };
                if cancelled.load(Ordering::Acquire) {
                    let _ = src.end_of_stream();
                    return;
                }
                match read_res {
                    Ok(0) => {
                        let _ = src.end_of_stream();
                    }
                    Ok(n) => {
                        if cursor
                            .compare_exchange(
                                offset,
                                offset + n as u64,
                                Ordering::AcqRel,
                                Ordering::Acquire,
                            )
                            .is_ok()
                        {
                            if let Some(b) = gst_buf.get_mut() {
                                b.set_size(n);
                            }
                            let _ = src.push_buffer(gst_buf);
                        }
                    }
                    Err(_) => {
                        gst::element_error!(
                            src,
                            gst::ResourceError::Read,
                            ("Could not read video")
                        );
                        let _ = src.end_of_stream();
                    }
                }
            })
            .build(),
    );
}

#[test]
#[ignore = "requires a local MP4 in RUSTZONE_TEST_VIDEO"]
fn local_media_playback() {
    let Ok(path) = std::env::var("RUSTZONE_TEST_VIDEO") else {
        return;
    };
    let uri = url::Url::from_file_path(path).unwrap();
    let mut p = Player::new(uri.as_str(), false, None, None).unwrap();
    let now = std::time::Instant::now();
    while p.frame.is_none() && now.elapsed().as_secs() < 5 {
        p.poll();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(p.frame.is_some());
    p.pause();
    assert!(!p.is_playing());
    p.set_muted(true);
    assert!(p.muted());
    p.set_rate(1.25);
    assert_eq!(p.rate(), 1.25);
    p.play();
    assert!(p.is_playing());
    for width in [320., 360., 579., 580., 1280.] {
        let mut rt = crate::assignment_submission_tests::runtime();
        rt.set_viewport((width, 740.), 1.);
        rt.update(|s,tx|{
            s.client=None;
            s.assignment=None;
            s.open_doc_preview(std::sync::Arc::new(serde_json::from_str(r#"{"TopicId":7,"Title":"Lesson.mp4","TypeIdentifier":"ContentService","Url":"d2l:brightspace:content:eu-west-1:aaaa:video:bbbb/latest"}"#).unwrap()));
            let prev=s.doc_preview.as_mut().unwrap();
            prev.loading=false;
            prev.player=Some(Player::new(uri.as_str(),false,None,None).unwrap());
            tx.instant();
        });
        rt.frame(0.1);
        let bounds = |key: &str| rt.presented(key).unwrap().0;
        let bar = bounds("media/toolbar");
        let timeline = bounds("media/timeline");
        let play = bounds("media/play");
        assert!(timeline[2] >= 190., "{width}: {timeline:?}");
        if width < 580. {
            assert!(timeline[1] + timeline[3] <= play[1]);
            assert!((play[0] + play[2] / 2. - width / 2.).abs() < 2.);
        } else {
            assert!(bounds("media/next")[0] + 34. <= timeline[0]);
            assert!(timeline[0] + timeline[2] <= bounds("media/rate")[0]);
        }
        assert!(bar[1] >= bounds("media/surface")[1] + bounds("media/surface")[3]);
        for key in [
            "media/prev",
            "media/next",
            "media/surface",
            "media/play",
            "media/rate",
            "media/mute",
            "media/download",
        ] {
            let (r, _) = rt.presented(key).unwrap_or_else(|| panic!("missing {key}"));
            assert!(
                r[0] >= 0. && r[0] + r[2] <= width + 1. && r[1] + r[3] <= 741.,
                "{key} {r:?}"
            );
        }
    }
}

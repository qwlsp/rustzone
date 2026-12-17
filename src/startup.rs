use std::{sync::OnceLock, time::Instant};

use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};

/// Measures UI construction cadence. Rune may combine several commits into
/// one presentation, so the numbers are never reported as GPU frame times.
pub(crate) struct Benchmark {
    last: Option<Instant>,
    start: Option<Instant>,
    intervals_ms: Vec<f64>,
    pub scroll: Option<Arc<AtomicU32>>,
    scroll_step: usize,
}

impl Benchmark {
    pub fn new(scroll: bool) -> Self {
        Self {
            last: None,
            start: None,
            intervals_ms: Vec::with_capacity(600),
            scroll: scroll.then(Default::default),
            scroll_step: 0,
        }
    }

    pub fn frame(&mut self) {
        let now = Instant::now();
        self.start.get_or_insert(now);
        if let Some(last) = self.last.replace(now) {
            self.intervals_ms.push((now - last).as_secs_f64() * 1000.);
        }
    }

    pub fn tick(&mut self, target: &str, tx: &mut rune::Tx) {
        let elapsed = self.start.map_or(0., |start| start.elapsed().as_secs_f64());
        if elapsed >= 4. {
            self.intervals_ms.sort_unstable_by(f64::total_cmp);
            let n = self.intervals_ms.len();
            if n > 0 {
                let percentile = |p| self.intervals_ms[(n - 1) * p / 100];
                eprintln!(
                    "benchmark: {} UI builds in {:.2}s, interval p50 {:.2} ms, p95 {:.2} ms",
                    n + 1,
                    elapsed,
                    percentile(50usize),
                    percentile(95usize)
                );
            } else {
                eprintln!("benchmark: one UI build in {elapsed:.2}s");
            }
            if let Some(peak) = &self.scroll {
                eprintln!(
                    "benchmark: maximum vertical scroll offset {:.1} pt",
                    f32::from_bits(peak.load(Ordering::Relaxed))
                );
            }
            tx.quit();
        } else {
            let step = (elapsed / 0.7) as usize;
            if self.scroll.is_some() && step > self.scroll_step {
                self.scroll_step = step;
                tx.scroll_page(target, if step % 2 == 1 { 1 } else { -1 });
            }
            tx.wake_after(std::time::Duration::ZERO);
        }
    }
}

static STARTED: OnceLock<Instant> = OnceLock::new();

pub fn init() {
    if std::env::var_os("RUSTZONE_STARTUP_TIMING").is_some() {
        let _ = STARTED.set(Instant::now());
    }
}

pub fn record(stage: &str) {
    crate::prof::message(stage);
    if let Some(started) = STARTED.get() {
        eprintln!(
            "startup: {stage}: {:.2} ms",
            started.elapsed().as_secs_f64() * 1000.
        );
    }
}

pub fn first_render() {
    static REPORTED: std::sync::Once = std::sync::Once::new();
    REPORTED.call_once(|| record("first UI built"));
}

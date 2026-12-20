//! Only the coordinator writes to disk. Late speculative responses cannot
//! modify the file, even after it has been renamed or the caller cancelled.
use super::*;
use std::io::{Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;
use ureq::{Body, http::Response};

const BLOCK: u64 = 128 * 1024;
pub(super) const PROBE: &str = "bytes=0-131071";
const MAX_STREAMS: usize = if cfg!(target_os = "android") { 6 } else { 10 };
const FOREGROUND_WORKERS: usize = if cfg!(target_os = "android") { 8 } else { 14 };
const HEDGE_WORKERS: usize = if cfg!(target_os = "android") { 2 } else { 3 };
const PREFETCH_WORKERS: usize = if cfg!(target_os = "android") { 2 } else { 4 };
const MAX_PIECE: u64 = 1024 * 1024;

pub(super) struct Probe {
    pub size: u64,
    tag: String,
}

#[allow(clippy::too_many_arguments)]
fn read_piece(
    response: &mut Response<Body>,
    start: u64,
    end: u64,
    size: u64,
    tag: &str,
    stop: &AtomicBool,
    piece_done: &AtomicBool,
    high_water: &AtomicUsize,
) -> Result<Vec<u8>> {
    let _span = crate::prof_span!("net::range_piece");
    let headers = response.headers();
    ensure!(
        response.status() == 206
            && !headers.contains_key("content-encoding")
            && headers.get("etag").is_some_and(|v| v == tag)
            && headers
                .get("content-range")
                .is_some_and(|v| v == format!("bytes {start}-{}/{size}", end - 1).as_str()),
        "File changed or invalid range response"
    );
    let mut data = Vec::with_capacity((end - start) as usize);
    let mut reader = response.body_mut().as_reader().take(end - start + 1);
    let mut buf = [0; 16384];
    loop {
        ensure!(
            !stop.load(Ordering::Acquire) && !piece_done.load(Ordering::Acquire),
            "Transfer cancelled"
        );
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        data.extend_from_slice(&buf[..n]);
        // Retries and speculative copies cover the same prefix. Count it once.
        high_water.fetch_max(data.len().min((end - start) as usize), Ordering::Relaxed);
    }
    if (data.len() as u64) < end - start {
        return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
    }
    ensure!(data.len() as u64 == end - start, "Unexpected range length");
    bench::record_bytes_in(data.len() as u64);
    Ok(data)
}

pub(super) fn parse(response: &Response<Body>) -> Option<Probe> {
    if response.status() != 206 {
        return None;
    }
    let _span = crate::prof_span!("net::range_piece");
    let headers = response.headers();
    let size = headers
        .get("content-range")?
        .to_str()
        .ok()?
        .split_once('/')?
        .1
        .parse::<u64>()
        .ok()?;
    let tag = headers.get("etag")?.to_str().ok()?.to_owned();
    if !(1..=transfer::LIMIT).contains(&size)
        || tag.len() < 2
        || !tag.starts_with('"')
        || !tag.ends_with('"')
    {
        return None;
    }
    if headers.contains_key("content-encoding")
        || headers.get("content-range")?
            != format!("bytes 0-{}/{size}", BLOCK.min(size) - 1).as_str()
    {
        return None;
    }
    Some(Probe { size, tag })
}

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

// Keep requests large during the bulk transfer. Split the last wave so a
// single slow socket can't monopolize a full MiB while other workers idle.
fn piece_offsets(size: u64, streams: usize) -> Vec<u64> {
    let remaining = size - BLOCK;
    let pieces = remaining
        .div_ceil(MAX_PIECE)
        .max(streams.saturating_sub(1) as u64);
    let tail = if pieces > streams as u64 {
        (streams.max(16) as u64).min(pieces - 1)
    } else {
        0
    };
    let bulk = pieces - tail;
    let mut offsets = vec![0];
    offsets.extend((0..=bulk).map(|i| BLOCK + remaining * i / pieces));
    if tail > 0 {
        let start = *offsets.last().unwrap();
        let parts = tail * 4;
        offsets.extend((1..=parts).map(|i| start + (size - start) * i / parts));
    }
    offsets
}

#[derive(Clone, Copy)]
enum Lane {
    Foreground,
    Hedge,
    Prefetch,
}

fn range_pool(lane: Lane) -> &'static crate::fetch::Pool {
    static FOREGROUND: OnceLock<crate::fetch::Pool> = OnceLock::new();
    static HEDGE: OnceLock<crate::fetch::Pool> = OnceLock::new();
    static PREFETCH: OnceLock<crate::fetch::Pool> = OnceLock::new();
    match lane {
        Lane::Foreground => FOREGROUND.get_or_init(|| crate::fetch::Pool::io(FOREGROUND_WORKERS)),
        Lane::Hedge => HEDGE.get_or_init(|| crate::fetch::Pool::io(HEDGE_WORKERS)),
        Lane::Prefetch => PREFETCH.get_or_init(|| crate::fetch::Pool::io(PREFETCH_WORKERS)),
    }
}

fn median_duration(durations: &[Duration]) -> Option<Duration> {
    if durations.is_empty() {
        return None;
    }
    let mut sorted = durations.to_vec();
    sorted.sort_unstable();
    Some(sorted[sorted.len() / 2])
}

pub(super) fn complete_single_chunk(response: &Response<Body>) -> Option<u64> {
    if response.status() != 206 {
        return None;
    }
    let headers = response.headers();
    if headers.contains_key("content-encoding") {
        return None;
    }
    let size = headers
        .get("content-range")?
        .to_str()
        .ok()?
        .split_once('/')?
        .1
        .parse::<u64>()
        .ok()?;
    if !(1..=BLOCK).contains(&size) {
        return None;
    }
    if headers.get("content-range")? != format!("bytes 0-{}/{size}", size - 1).as_str() {
        return None;
    }
    Some(size)
}

impl Probe {
    pub(super) fn save(
        &self,
        response: Response<Body>,
        file: &mut fs::File,
        mut progress: impl FnMut(u64, Option<u64>),
        cancel: Option<&AtomicBool>,
        is_prefetch: bool,
        fetch: impl Fn(&str, &str, &dyn Fn() -> bool) -> Result<Response<Body>> + Send + Sync + 'static,
    ) -> Result<()> {
        let size = self.size;
        ensure!(
            !cancel.is_some_and(|c| c.load(Ordering::Acquire)),
            "Transfer cancelled"
        );
        let stop = Cancel(Arc::new(AtomicBool::new(false)));
        if size <= BLOCK {
            let mut response = response;
            let never = AtomicBool::new(false);
            let data = read_piece(
                &mut response,
                0,
                size,
                size,
                &self.tag,
                &stop.0,
                &never,
                &AtomicUsize::new(0),
            )?;
            file.write_all(&data)?;
            progress(size, Some(size));
            return Ok(());
        }
        let _ = file.set_len(size);
        let mut done = 0;
        let limit = if is_prefetch {
            PREFETCH_WORKERS
        } else {
            MAX_STREAMS
        };
        let streams = size.div_ceil(BLOCK).clamp(2, limit as u64) as usize;
        let offsets = piece_offsets(size, streams);
        let count = offsets.len() - 1;
        let fetch = Arc::new(fetch);
        let bytes: Arc<[AtomicUsize]> = (0..count).map(|_| AtomicUsize::new(0)).collect();
        let piece_done: Arc<[AtomicBool]> = (0..count).map(|_| AtomicBool::new(false)).collect();
        let mut received = vec![false; count];
        let mut hedged = vec![false; count];
        let mut dispatched_at: Vec<Option<Instant>> = vec![None; count];
        let mut durations = Vec::with_capacity(count);
        let (tx, rx) = mpsc::sync_channel(streams.max(4));
        let base_lane = if is_prefetch {
            Lane::Prefetch
        } else {
            Lane::Foreground
        };
        let dispatch = |i: usize, first: Option<Response<Body>>, lane: Lane| {
            let bytes = bytes.clone();
            let piece_done = piece_done.clone();
            let start = offsets[i];
            let end = offsets[i + 1];
            let (fetch, tag, tx, stop) =
                (fetch.clone(), self.tag.clone(), tx.clone(), stop.0.clone());
            range_pool(lane).submit(move || {
                if stop.load(Ordering::Acquire) || piece_done[i].load(Ordering::Acquire) {
                    return;
                }
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    let range = format!("bytes={start}-{}", end - 1);
                    let mut part = match first {
                        Some(part) => part,
                        None => fetch(&range, &tag, &|| {
                            stop.load(Ordering::Acquire) || piece_done[i].load(Ordering::Acquire)
                        })?,
                    };
                    if stop.load(Ordering::Acquire) || piece_done[i].load(Ordering::Acquire) {
                        bail!("Transfer cancelled");
                    }
                    match read_piece(
                        &mut part,
                        start,
                        end,
                        size,
                        &tag,
                        &stop,
                        &piece_done[i],
                        &bytes[i],
                    ) {
                        Err(e)
                            if e.downcast_ref::<std::io::Error>().is_some()
                                && !stop.load(Ordering::Acquire)
                                && !piece_done[i].load(Ordering::Acquire) =>
                        {
                            for _ in 0..10 {
                                if stop.load(Ordering::Acquire)
                                    || piece_done[i].load(Ordering::Acquire)
                                {
                                    bail!("Transfer cancelled");
                                }
                                std::thread::sleep(Duration::from_millis(25));
                            }
                            let mut retry = fetch(&range, &tag, &|| {
                                stop.load(Ordering::Acquire)
                                    || piece_done[i].load(Ordering::Acquire)
                            })?;
                            read_piece(
                                &mut retry,
                                start,
                                end,
                                size,
                                &tag,
                                &stop,
                                &piece_done[i],
                                &bytes[i],
                            )
                        }
                        result => result,
                    }
                }))
                .unwrap_or_else(|_| Err(anyhow::anyhow!("Range worker failed")));
                let _ = tx.send((i, result));
            });
        };
        // Read the already-open probe on the fast lane so it never queues behind
        // bulk downloads, while remaining pieces use the regular worker lane.
        let now = Instant::now();
        dispatched_at[0] = Some(now);
        dispatch(
            0,
            Some(response),
            if is_prefetch {
                Lane::Prefetch
            } else {
                Lane::Hedge
            },
        );
        for (i, slot) in dispatched_at.iter_mut().enumerate().take(streams).skip(1) {
            *slot = Some(now);
            dispatch(i, None, base_lane);
        }
        let mut next = streams;
        let mut left = count;
        let mut last_progress = Instant::now();
        let mut reported = 0;
        let mut last_report = Instant::now();
        let mut failures = vec![false; count];
        let mut races = 0;
        let max_hedges = (streams / 2).clamp(2, HEDGE_WORKERS);
        while left > 0 {
            if cancel.is_some_and(|c| c.load(Ordering::Acquire)) {
                bail!("Prefetch cancelled")
            }
            match rx.recv_timeout(Duration::from_millis(30)) {
                Ok((i, result)) if !received[i] => {
                    let data = match result {
                        Ok(data) => data,
                        Err(_) if hedged[i] && !failures[i] => {
                            failures[i] = true;
                            continue;
                        }
                        Err(e) => return Err(e),
                    };
                    file.seek(SeekFrom::Start(offsets[i]))?;
                    file.write_all(&data)?;
                    received[i] = true;
                    piece_done[i].store(true, Ordering::Release);
                    left -= 1;
                    last_progress = Instant::now();
                    if !hedged[i]
                        && let Some(started) = dispatched_at[i]
                    {
                        durations.push(started.elapsed());
                    }
                    done += data.len() as u64;

                    if next < count {
                        dispatched_at[next] = Some(Instant::now());
                        dispatch(next, None, base_lane);
                        next += 1;
                    }
                }
                Ok(_) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => bail!("Range workers stopped"),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
            // Completed pieces can be seconds apart on large files. Sample
            // active sockets too, reserving 100% for verified writes.
            if left == 0 || last_report.elapsed() >= Duration::from_millis(16) {
                let current = if left == 0 {
                    done
                } else {
                    bytes[..next]
                        .iter()
                        .map(|b| b.load(Ordering::Relaxed) as u64)
                        .sum::<u64>()
                        .min(size - 1)
                };
                if current > reported {
                    progress(current, Some(size));
                    reported = current;
                    last_report = Instant::now();
                }
            }
            // Once enough pieces have completed to establish a baseline (or the
            // final wave stalls), hedge stragglers on the dedicated hedge lane.
            if !is_prefetch && left > 0 && races < max_hedges {
                let completed = count - left;
                let hedge_floor = if cfg!(target_os = "android") {
                    Duration::from_millis(500)
                } else {
                    Duration::from_millis(180)
                };
                let tail_stall = median_duration(&durations).unwrap_or(hedge_floor).max(
                    if cfg!(target_os = "android") {
                        Duration::from_millis(250)
                    } else {
                        Duration::from_millis(180)
                    },
                );
                let cutoff = if completed >= (count / 3).max(2) {
                    median_duration(&durations).map(|med| {
                        let mult = if cfg!(target_os = "android") {
                            med * 2
                        } else {
                            med * 3 / 2
                        };
                        mult.max(hedge_floor)
                    })
                } else {
                    None
                };
                let stalled = next == count
                    && left <= (streams / 3).max(2)
                    && last_progress.elapsed() >= tail_stall;
                if cutoff.is_some() || stalled {
                    let mut candidates: Vec<(usize, usize)> = (0..next)
                        .filter(|&i| {
                            !received[i]
                                && !hedged[i]
                                && (stalled
                                    || cutoff.is_some_and(|limit| {
                                        dispatched_at[i].is_some_and(|t| t.elapsed() >= limit)
                                    }))
                        })
                        .map(|i| (i, bytes[i].load(Ordering::Relaxed)))
                        .collect();
                    candidates.sort_by_key(|&(_, got)| got);
                    for (i, _) in candidates {
                        if races >= max_hedges {
                            break;
                        }
                        hedged[i] = true;
                        races += 1;
                        dispatch(i, None, Lane::Hedge);
                    }
                }
            }
        }
        if transfer::diagnostics() {
            eprintln!("Download streams={streams}, pieces={count}, hedges={races}");
        }
        ensure!(done == size, "Incomplete file");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_changed_truncated_or_misaligned_ranges() {
        for (range, tag, body, valid) in [
            ("bytes 0-2/3", "\"x\"", "abc", true),
            ("bytes 1-3/4", "\"x\"", "abc", false),
            ("bytes 0-2/3", "W/\"x\"", "abc", false),
            ("bytes 0-2/3", "\"x\"", "ab", false),
            ("bytes 0-2/3", "\"x\"", "abcd", false),
        ] {
            let mut r = Response::builder()
                .status(206)
                .header("content-range", range)
                .header("etag", tag)
                .body(Body::builder().data(body.as_bytes().to_vec()))
                .unwrap();
            assert_eq!(
                parse(&r).is_some_and(|p| read_piece(
                    &mut r,
                    0,
                    p.size,
                    p.size,
                    &p.tag,
                    &AtomicBool::new(false),
                    &AtomicBool::new(false),
                    &AtomicUsize::new(0)
                )
                .is_ok()),
                valid
            );
        }
    }

    #[test]
    fn complete_single_chunk_accepts_full_small_206_without_strong_etag() {
        let small = Response::builder()
            .status(206)
            .header("content-range", "bytes 0-2/3")
            .header("etag", "W/\"weak\"")
            .body(Body::builder().data(b"abc".to_vec()))
            .unwrap();
        assert_eq!(complete_single_chunk(&small), Some(3));

        let partial = Response::builder()
            .status(206)
            .header("content-range", format!("bytes 0-{}/{}", BLOCK - 1, BLOCK + 1))
            .body(Body::builder().data(vec![]))
            .unwrap();
        assert_eq!(complete_single_chunk(&partial), None);

        let encoded = Response::builder()
            .status(206)
            .header("content-range", "bytes 0-2/3")
            .header("content-encoding", "gzip")
            .body(Body::builder().data(b"abc".to_vec()))
            .unwrap();
        assert_eq!(complete_single_chunk(&encoded), None);
    }
}

#[cfg(test)]
mod transfer_tests {
    use super::*;
    fn piece(size: u64, range: &str) -> Response<Body> {
        let range = range.strip_prefix("bytes=").unwrap();
        let (a, b) = range.split_once('-').unwrap();
        let data = (a.parse::<u64>().unwrap()..=b.parse::<u64>().unwrap())
            .map(|i| (i % 251) as u8)
            .collect::<Vec<_>>();
        Response::builder()
            .status(206)
            .header("etag", "\"v1\"")
            .header("content-range", format!("bytes {range}/{size}"))
            .body(Body::builder().data(data))
            .unwrap()
    }

    fn run(
        size: u64,
        cancel: Option<&AtomicBool>,
        fetch: impl Fn(&str, &str) -> Result<Response<Body>> + Send + Sync + 'static,
    ) -> Result<()> {
        let path = crate::cache::unique_temp_path(&std::env::temp_dir().join("rz-probe"));
        let first = piece(size, PROBE);
        let mut last = 0;
        let result = parse(&first).unwrap().save(
            first,
            &mut fs::File::create(&path)?,
            |done, total| {
                assert!(done > last && done <= size);
                assert_eq!(total, Some(size));
                last = done;
            },
            cancel,
            cancel.is_some(),
            move |range, tag, _| fetch(range, tag),
        );
        let data = fs::read(&path)?;
        fs::remove_file(path)?;
        if result.is_ok() {
            assert_eq!(last, size);
            assert_eq!(data.len() as u64, size);
            assert!(data.iter().enumerate().all(|(i, &x)| x == (i % 251) as u8));
        }
        result
    }

    #[test]
    fn large_file_has_small_final_ranges() {
        for size in [20 * MAX_PIECE + 7, 84_083_229] {
            let offsets = piece_offsets(size, MAX_STREAMS);
            assert_eq!(&offsets[..2], &[0, BLOCK]);
            assert_eq!(offsets.last(), Some(&size));
            assert!(
                offsets
                    .windows(2)
                    .all(|w| w[1] > w[0] && w[1] - w[0] <= MAX_PIECE)
            );
            assert!(
                offsets
                    .windows(2)
                    .rev()
                    .take(64)
                    .all(|w| w[1] - w[0] <= MAX_PIECE / 4)
            );
        }
    }

    #[test]
    fn sub_64k_file_fetches_tail_in_parallel_with_probe() {
        let size = BLOCK + 4096;
        let (tx, rx) = mpsc::channel();
        let rx = Mutex::new(rx);
        struct WaitForTail {
            rx: Mutex<mpsc::Receiver<()>>,
            cursor: std::io::Cursor<Vec<u8>>,
        }
        impl Read for WaitForTail {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.cursor.position() == 0 {
                    self.rx
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .recv_timeout(Duration::from_secs(2))
                        .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "serial"))?;
                }
                self.cursor.read(buf)
            }
        }
        let mut first = piece(size, PROBE);
        let data0: Vec<u8> = (0..BLOCK).map(|i| (i % 251) as u8).collect();
        *first.body_mut() = Body::builder().reader(WaitForTail {
            rx,
            cursor: std::io::Cursor::new(data0),
        });
        let path = crate::cache::unique_temp_path(&std::env::temp_dir().join("rz-sub64k"));
        let res = parse(&first).unwrap().save(
            first,
            &mut fs::File::create(&path).unwrap(),
            |_, _| {},
            None,
            false,
            move |range, _, _| {
                let _ = tx.send(());
                Ok(piece(size, range))
            },
        );
        let written = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        res.unwrap();
        assert_eq!(written.len() as u64, size);
        assert!(
            written
                .iter()
                .enumerate()
                .all(|(i, &b)| b == (i % 251) as u8)
        );
    }

    #[test]
    fn dynamic_chunks_cover_uneven_files() {
        for size in [BLOCK + 1, BLOCK + 16 * 1024, 883281, 17 * MAX_PIECE + 13] {
            run(size, None, move |range, tag| {
                assert_eq!(tag, "\"v1\"");
                Ok(piece(size, range))
            })
            .unwrap();
        }
    }

    #[test]
    fn changed_and_ignored_ranges_fail_before_commit() {
        for ignored in [true, false] {
            assert!(
                run(BLOCK * 2, None, move |r, _| {
                    let mut part = piece(BLOCK * 2, r);
                    if ignored {
                        *part.status_mut() = ureq::http::StatusCode::OK;
                    } else {
                        part.headers_mut().insert("etag", "\"v2\"".parse().unwrap());
                    }
                    Ok(part)
                })
                .is_err()
            );
        }
    }

    #[test]
    fn progress_arrives_before_a_slow_range_finishes() {
        // Hold the second half until the coordinator reports the first half.
        struct Paused {
            resume: std::sync::Mutex<mpsc::Receiver<()>>,
            cursor: std::io::Cursor<Vec<u8>>,
        }
        impl Read for Paused {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                if self.cursor.position() == 16384 {
                    self.resume
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap();
                }
                let n = buf.len().min(16384);
                self.cursor.read(&mut buf[..n])
            }
        }
        let size = BLOCK * 2;
        let first = piece(size, PROBE);
        let path = crate::cache::unique_temp_path(&std::env::temp_dir().join("rz-slow"));
        let (tx, rx) = mpsc::channel();
        let resume = std::sync::Mutex::new(Some(rx));
        let mut updates = Vec::new();
        let result = parse(&first).unwrap().save(
            first,
            &mut fs::File::create(&path).unwrap(),
            |done, _| {
                updates.push(done);
                if done == BLOCK + 16384 {
                    tx.send(()).unwrap();
                }
            },
            None,
            false,
            move |range, _, _| {
                let mut part = piece(size, range);
                *part.body_mut() = Body::builder().reader(Paused {
                    resume: std::sync::Mutex::new(
                        resume
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .take()
                            .unwrap(),
                    ),
                    cursor: std::io::Cursor::new(vec![0; BLOCK as usize]),
                });
                Ok(part)
            },
        );
        fs::remove_file(path).unwrap();
        result.unwrap();
        assert!(updates.contains(&(BLOCK + 16384)));
        assert_eq!(updates.last(), Some(&size));
    }

    #[test]
    fn incomplete_range_retries_once() {
        let first = AtomicBool::new(true);
        run(BLOCK * 2, None, move |range, _| {
            let mut data = piece(BLOCK * 2, range);
            if first.swap(false, Ordering::AcqRel) {
                *data.body_mut() = Body::builder().data(vec![1; 15]);
            }
            Ok(data)
        })
        .unwrap();
    }

    #[test]
    fn cancelled_prefetch_skips_workers() {
        assert!(
            run(BLOCK * 3, Some(&AtomicBool::new(true)), |_, _| panic!(
                "cancelled"
            ))
            .is_err()
        );
    }

    #[test]
    fn straggler_cannot_delay_or_overwrite_the_winner() {
        let first = AtomicBool::new(true);
        let (release, wait) = mpsc::channel();
        let wait = Mutex::new(wait);
        let result = run(BLOCK * 4, None, move |range, _| {
            let first_tail = format!("bytes={BLOCK}-");
            if range.starts_with(&first_tail) && first.swap(false, Ordering::AcqRel) {
                wait.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .recv_timeout(Duration::from_secs(5))
                    .unwrap();
                bail!("late failure")
            }
            Ok(piece(BLOCK * 4, range))
        });
        release.send(()).unwrap();
        result.unwrap();
    }
}

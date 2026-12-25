//! Adaptive downloads. The first request asks for the opening of the file, which is all of
//! it for short documents. Other connections fetch the rest at the same time. They also take
//! over part of the opening when the measured speed says that it is worth another request.
//!
//! Only the coordinator writes to disk. Late responses cannot modify the file, even after it
//! has been renamed or the caller cancelled.
use super::*;
use std::io::{Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::time::Instant;
use ureq::{Body, http::Response};

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const MAX_STREAMS: usize = if cfg!(target_os = "android") { 6 } else { 10 };
const RANGE_WORKERS: usize = if cfg!(target_os = "android") { 8 } else { 14 };
const STREAM_WORKERS: usize = if cfg!(target_os = "android") { 6 } else { 12 };
/// Workers for duplicate requests. More than `MAX_HEDGES`, because one that is no longer
/// needed keeps its worker until its socket answers.
const HEDGE_WORKERS: usize = if cfg!(target_os = "android") { 4 } else { 8 };
/// Pieces of one download that may have duplicate requests at the same time.
const MAX_HEDGES: usize = if cfg!(target_os = "android") { 2 } else { 3 };
/// Duplicate requests per piece. The first one can get stuck as well.
const HEDGES_PER_PIECE: u32 = 2;
/// How long a new connection may take to open and answer. LearningZone needs up to 1.3 s,
/// compared to 0.35 s on one that is open already.
pub(super) const COLD_ANSWER: Duration = Duration::from_millis(1500);
/// Tries per piece after lost connections, and after the server refuses it.
const LOST_ATTEMPTS: u32 = 5;
const REFUSED_ATTEMPTS: u32 = 3;
/// The most one range request asks for.
const MAX_RUN: u64 = 4 * MIB;
const LONGEST_TURN: Duration = Duration::from_secs(5);
/// What the first request asks for. Bounded, so that its connection can be used again, and
/// small, because every connection starts slowly and several get going sooner than one.
const OPENING: u64 = 128 * KIB;
pub(super) const PREFETCH_LIMIT: u64 = 8 * MIB;
/// Up to this much per connection, the rest of a file is split evenly in a single round.
const EVEN_SHARE: u64 = 512 * KIB;
/// The run number of duplicate requests. Real runs count up from here.
const HEDGE: u32 = 0;
const TICK: Duration = Duration::from_millis(30);
/// Below this a file is quicker to fetch again than to keep track of.
const RESUMABLE: u64 = MIB;

/// The server cannot serve this file in pieces, so it has to be fetched whole.
#[derive(Debug)]
pub(super) struct Unsplittable(&'static str);
impl std::fmt::Display for Unsplittable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}
impl std::error::Error for Unsplittable {}

pub(super) type Fetch =
    dyn Fn(&str, &str, &dyn Fn() -> bool) -> Result<Response<Body>> + Send + Sync;

enum Lane {
    Stream,
    Range,
    Hedge,
}

fn pool(lane: Lane) -> &'static crate::fetch::Pool {
    static STREAM: OnceLock<crate::fetch::Pool> = OnceLock::new();
    static RANGE: OnceLock<crate::fetch::Pool> = OnceLock::new();
    static HEDGE: OnceLock<crate::fetch::Pool> = OnceLock::new();
    match lane {
        Lane::Stream => STREAM.get_or_init(|| crate::fetch::Pool::io(STREAM_WORKERS)),
        Lane::Range => RANGE.get_or_init(|| crate::fetch::Pool::io(RANGE_WORKERS)),
        Lane::Hedge => HEDGE.get_or_init(|| crate::fetch::Pool::io(HEDGE_WORKERS)),
    }
}

/// Runs blocking work on another thread, so that cancelling never waits for a socket. If
/// nothing has arrived after `hedge`, asks once more and takes whichever answers first.
pub(super) fn detached<T: Send + 'static>(
    cancelled: &dyn Fn() -> bool,
    hedge: Option<Duration>,
    work: impl Fn(&dyn Fn() -> bool) -> Result<T> + Send + Sync + 'static,
) -> Result<T> {
    let stop = Cancel(Arc::new(AtomicBool::new(false)));
    let work = Arc::new(work);
    let (tx, rx) = mpsc::channel();
    let start = |lane| {
        let (work, tx, stop) = (work.clone(), tx.clone(), stop.0.clone());
        pool(lane).submit(move || {
            if !stop.load(Ordering::Acquire) {
                let _ = tx.send(work(&|| stop.load(Ordering::Acquire)));
            }
        });
    };
    start(Lane::Stream);
    let began = Instant::now();
    let mut pending = 1;
    let mut hedged = false;
    loop {
        ensure!(!cancelled(), "Download cancelled");
        match rx.recv_timeout(TICK) {
            Ok(Err(_)) if pending > 1 => pending -= 1,
            Ok(result) => return result,
            Err(_) if !hedged && hedge.is_some_and(|after| began.elapsed() >= after) => {
                hedged = true;
                pending += 1;
                start(Lane::Hedge);
            }
            Err(_) => {}
        }
    }
}

/// Downloads in progress, which share the range workers evenly. Without this a file opened
/// during a bulk download would wait behind all of its requests.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);

struct Active;
impl Active {
    fn new() -> Self {
        ACTIVE.fetch_add(1, Ordering::Relaxed);
        Self
    }
    fn share() -> usize {
        (RANGE_WORKERS / ACTIVE.load(Ordering::Relaxed).max(1)).clamp(2, MAX_STREAMS - 1)
    }
}
impl Drop for Active {
    fn drop(&mut self) {
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Cancel(Arc<AtomicBool>);
impl Drop for Cancel {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Where a complete or partial response starts, with the size and strong validator that
/// every later piece must match.
#[derive(Debug, PartialEq)]
pub(super) struct Source {
    pub start: u64,
    pub end: u64,
    pub size: u64,
    pub tag: String,
}

pub(super) fn source(response: &Response<Body>) -> Option<Source> {
    let headers = response.headers();
    let text = |name: &str| headers.get(name)?.to_str().ok();
    let tag = text("etag")?;
    if tag.len() < 2
        || !tag.starts_with('"')
        || !tag.ends_with('"')
        || headers.contains_key("content-encoding")
    {
        return None;
    }
    let (start, end, size) = match response.status().as_u16() {
        200 => {
            let size = text("content-length")?.trim().parse().ok()?;
            (0, size, size)
        }
        206 => {
            let (range, size) = text("content-range")?
                .strip_prefix("bytes ")?
                .split_once('/')?;
            let (start, end) = range.split_once('-')?;
            let end = end.parse::<u64>().ok()?.checked_add(1)?;
            (start.parse().ok()?, end, size.parse().ok()?)
        }
        _ => return None,
    };
    (start < end && end <= size && size <= transfer::LIMIT).then(|| Source {
        start,
        end,
        size,
        tag: tag.to_owned(),
    })
}

/// Piece boundaries, which depend on the size alone so that a later run can resume. A piece
/// is the unit that is saved, retried and duplicated. Requests cover several at a time.
fn boundaries(size: u64) -> Vec<u64> {
    // OPENING has to be a boundary, also when counted from another one.
    let mut out: Vec<u64> = (0..size.div_ceil(OPENING)).map(|i| i * OPENING).collect();
    out.push(size);
    out
}

/// A partly downloaded file and its record of finished pieces. Closing the app or losing
/// the connection keeps both, and the next attempt continues from there.
pub(super) struct Partial {
    pub path: PathBuf,
    pub file: fs::File,
    record: Option<PathBuf>,
    saved: Option<Progress>,
    synced: Instant,
    /// The record being written, if it has not finished yet.
    writing: Option<mpsc::Receiver<()>>,
}

#[derive(Serialize, Deserialize)]
struct Progress {
    size: u64,
    tag: String,
    done: Vec<usize>,
}

impl Partial {
    /// `keep` names the folder for resumable files. Without it the file is temporary.
    pub(super) fn open(target: &Path, mode: u32, keep: Option<&Path>) -> Result<Self> {
        let mut options = fs::OpenOptions::new();
        options.read(true).write(true).create(true).truncate(false);
        let options = open_with_mode(&mut options, mode);
        if let Some(dir) = keep {
            private_dir(dir)?;
            let id = crate::cache::assignment_file_id(&target.to_string_lossy());
            let path = dir.join(format!("{id:x}.data"));
            let file = options.open(&path)?;
            // Another RustZone process may be fetching the same file.
            if file.try_lock().is_ok() {
                let record = dir.join(format!("{id:x}.json"));
                let saved = crate::cache::read_json::<Progress>(&record).filter(|p| {
                    p.done.iter().all(|&i| i + 1 < boundaries(p.size).len())
                        && (1..=transfer::LIMIT).contains(&p.size)
                        && file.metadata().is_ok_and(|m| m.len() == p.size)
                });
                return Ok(Self {
                    path,
                    file,
                    record: Some(record),
                    saved,
                    synced: Instant::now(),
                    writing: None,
                });
            }
        }
        let path = crate::cache::unique_temp_path(target);
        let file = options
            .open(&path)
            .with_context(|| format!("Could not create temporary file {}", path.display()))?;
        Ok(Self {
            path,
            file,
            record: None,
            saved: None,
            synced: Instant::now(),
            writing: None,
        })
    }

    /// The first range to ask for, and the validator if it continues an earlier attempt.
    pub(super) fn opening(&self, is_prefetch: bool) -> (String, String) {
        let length = if is_prefetch { PREFETCH_LIMIT } else { OPENING };
        let (start, tag) = self
            .saved
            .as_ref()
            .and_then(|saved| {
                let edges = boundaries(saved.size);
                let done: HashSet<usize> = saved.done.iter().copied().collect();
                let first = (0..edges.len() - 1).find(|i| !done.contains(i))?;
                Some((edges[first], saved.tag.clone()))
            })
            .unwrap_or_default();
        (format!("bytes={start}-{}", start + length - 1), tag)
    }

    /// Forgets everything received, for a file that has to start again.
    pub(super) fn reset(&mut self) -> Result<()> {
        self.finish_writing();
        self.saved = None;
        if let Some(record) = &self.record {
            let _ = fs::remove_file(record);
        }
        self.file.set_len(0)?;
        self.file.rewind()?;
        Ok(())
    }

    /// Whether it is time to note what has arrived. Never while the last note is being
    /// written, so a slow disk cannot build up a queue.
    fn remember_due(&mut self, source: &Source) -> bool {
        if self.record.is_none()
            || source.size < RESUMABLE
            || self.synced.elapsed() < Duration::from_secs(3)
        {
            return false;
        }
        if let Some(writing) = &self.writing
            && matches!(writing.try_recv(), Err(mpsc::TryRecvError::Empty))
        {
            return false;
        }
        self.writing = None;
        true
    }

    /// Notes the finished pieces on another thread. Waiting for the disk here would look
    /// like silence from every connection, and ask for their pieces again.
    fn remember(&mut self, source: &Source, state: &[Piece]) {
        if source.size < RESUMABLE {
            return;
        }
        let (Some(record), Ok(file)) = (self.record.clone(), self.file.try_clone()) else {
            return;
        };
        self.finish_writing();
        self.synced = Instant::now();
        let progress = Progress {
            size: source.size,
            tag: source.tag.clone(),
            done: (0..state.len())
                .filter(|&i| state[i] == Piece::Done)
                .collect(),
        };
        let (finished, writing) = mpsc::channel();
        self.writing = Some(writing);
        static POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
        POOL.get_or_init(|| crate::fetch::Pool::io(2))
            .submit(move || {
                // The record must never claim data that a power cut could lose.
                if file.sync_data().is_ok() {
                    let _ = crate::cache::write_json_atomic(&record, &progress);
                }
                // Holding on to the file would also hold on to its lock.
                drop(file);
                drop(finished);
            });
    }

    fn finish_writing(&mut self) {
        if let Some(writing) = self.writing.take() {
            let _ = writing.recv();
        }
    }

    /// Moves the finished file into place.
    pub(super) fn commit(mut self, target: &Path) -> Result<()> {
        self.finish_writing();
        self.file.flush()?;
        let Self {
            path, file, record, ..
        } = self;
        drop(file);
        let recorded = record.filter(|r| r.is_file());
        crate::cache::rename_replacing(&path, target)
            .inspect_err(|_| {
                // Something may only be holding the target open. With a record the next
                // attempt continues from what is here.
                if recorded.is_none() {
                    let _ = fs::remove_file(&path);
                }
            })
            .with_context(|| format!("Could not save downloaded file {}", target.display()))?;
        if let Some(record) = recorded {
            let _ = fs::remove_file(record);
        }
        Ok(())
    }

    /// Cleans up after a failure, unless there is something to continue from.
    pub(super) fn abandon(mut self) {
        self.finish_writing();
        let Self {
            path, file, record, ..
        } = self;
        drop(file);
        if !record.is_some_and(|r| r.is_file()) {
            let _ = fs::remove_file(path);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Piece {
    Free,
    Taken,
    Done,
}

enum Event {
    Data(usize, Vec<u8>),
    /// A connection is finished. If it broke off, the pieces from there on are unfetched.
    Ended {
        who: Who,
        broken: Option<(usize, anyhow::Error)>,
    },
}

#[derive(Clone, Copy, PartialEq)]
enum Who {
    Stream,
    /// The last piece of the requested run, and the run's number.
    Range(usize, u32),
    Hedge(usize),
}

struct Shared {
    edges: Vec<u64>,
    state: Mutex<Vec<Piece>>,
    /// Furthest byte seen per piece. Duplicates count once, and retries start again.
    bytes: Vec<AtomicU64>,
    /// Pieces whose request has a worker. Others wait their turn behind other downloads.
    begun: Vec<AtomicBool>,
    /// Which run each piece belongs to. A stuck connection loses the pieces it has queued.
    run: Vec<AtomicU32>,
    stop: Arc<AtomicBool>,
}

impl Shared {
    fn state(&self) -> std::sync::MutexGuard<'_, Vec<Piece>> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn read_piece(
        &self,
        i: usize,
        reader: &mut impl Read,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Vec<u8>> {
        let length = (self.edges[i + 1] - self.edges[i]) as usize;
        let mut data = Vec::with_capacity(length);
        let mut buf = [0; 16384];
        while data.len() < length {
            ensure!(!stopped(), "Transfer cancelled");
            let want = buf.len().min(length - data.len());
            let n = reader.read(&mut buf[..want])?;
            if n == 0 {
                return Err(std::io::Error::from(std::io::ErrorKind::UnexpectedEof).into());
            }
            data.extend_from_slice(&buf[..n]);
            self.bytes[i].fetch_max(data.len() as u64, Ordering::Relaxed);
        }
        bench::record_bytes_in(length as u64);
        Ok(data)
    }

    /// Reads consecutive pieces until it meets one that another connection has.
    fn stream(
        &self,
        pieces: std::ops::Range<usize>,
        response: Response<Body>,
        tx: &mpsc::SyncSender<Event>,
    ) {
        let _span = crate::prof_span!("net::stream");
        let stopped = || self.stop.load(Ordering::Acquire);
        let mut reader = response.into_body().into_reader();
        let stop = pieces.end;
        for i in pieces {
            {
                let mut state = self.state();
                if state[i] != Piece::Free {
                    break;
                }
                state[i] = Piece::Taken;
            }
            match self.read_piece(i, &mut reader, &stopped) {
                Ok(data) => {
                    if tx.send(Event::Data(i, data)).is_err() {
                        return;
                    }
                }
                Err(e) => {
                    let _ = tx.send(Event::Ended {
                        who: Who::Stream,
                        broken: Some((i, e)),
                    });
                    return;
                }
            }
            if i + 1 == stop {
                // Reading to the end hands the connection back for reuse.
                let _ = reader.read(&mut [0]);
            }
        }
        let _ = tx.send(Event::Ended {
            who: Who::Stream,
            broken: None,
        });
    }

    /// Fetches pieces `first..=last` with one request, reporting each as it completes.
    fn range(
        &self,
        (first, last, run): (usize, usize, u32),
        tag: &str,
        fetch: &Fetch,
        tx: &mpsc::SyncSender<Event>,
    ) -> std::result::Result<(), (usize, anyhow::Error)> {
        let _span = crate::prof_span!("net::range");
        let mut at = first;
        self.range_pieces(&mut at, last, run, tag, fetch, tx)
            .map_err(|e| (at, e))
    }

    #[allow(clippy::too_many_arguments)]
    fn range_pieces(
        &self,
        at: &mut usize,
        last: usize,
        run: u32,
        tag: &str,
        fetch: &Fetch,
        tx: &mpsc::SyncSender<Event>,
    ) -> Result<()> {
        // A duplicate request may have delivered the piece this one is stuck on.
        let stopped =
            |i: usize| self.stop.load(Ordering::Acquire) || self.state()[i] == Piece::Done;
        ensure!(!stopped(*at), "Transfer cancelled");
        let (start, end) = (self.edges[*at], self.edges[last + 1]);
        let first = *at;
        self.begun[first].store(true, Ordering::Release);
        let mut response = fetch(&format!("bytes={start}-{}", end - 1), tag, &|| {
            stopped(first)
        })?;
        let headers = response.headers();
        if response.status() != 206 {
            return Err(Unsplittable("Server ignored a byte range").into());
        }
        if headers.contains_key("content-encoding")
            || headers.get("etag").is_none_or(|v| v != tag)
            || headers.get("content-range").is_none_or(|v| {
                v != format!("bytes {start}-{}/{}", end - 1, self.edges.last().unwrap()).as_str()
            })
        {
            return Err(Unsplittable("File changed or invalid range response").into());
        }
        let mut reader = response.body_mut().as_reader();
        while *at <= last {
            let i = *at;
            if i > first && self.run[i].load(Ordering::Acquire) != run {
                break;
            }
            let data = self.read_piece(i, &mut reader, &|| stopped(i))?;
            if i == last {
                ensure!(reader.read(&mut [0])? == 0, "Unexpected range length");
            }
            *at += 1;
            if tx.send(Event::Data(i, data)).is_err() {
                break;
            }
        }
        Ok(())
    }
}

/// What the coordinator knows about a piece in flight.
#[derive(Clone)]
struct Flight {
    began: Instant,
    moved: Instant,
    seen: u64,
    attempts: u32,
    retry_at: Instant,
    /// Range requests currently covering this piece.
    copies: u32,
    /// How many of those are duplicates.
    hedges: u32,
    /// Its request has not been answered yet.
    unanswered: bool,
    /// Its request is still busy with an earlier piece.
    queued: bool,
    /// Whether `began` is real. The stream claims its pieces without telling us.
    timed: bool,
}

/// How quickly the range requests of one download are answered.
#[derive(Default)]
struct Answers {
    asked: u32,
    answered: u32,
    slowest: Duration,
}

impl Answers {
    fn note(&mut self, flight: &mut Flight, now: Instant) {
        if std::mem::take(&mut flight.unanswered) {
            self.answered += 1;
            // With duplicates around it is unclear which request this answers.
            if flight.hedges == 0 {
                self.slowest = self.slowest.max(now - flight.began);
            }
        }
    }

    /// How long silence is normal. While most requests are waiting they are probably still
    /// connecting. Once most have an answer, the others should not take much longer.
    fn patience(&self) -> Duration {
        if self.answered * 2 > self.asked {
            (self.slowest * 3 / 2).min(COLD_ANSWER)
        } else {
            COLD_ANSWER
        }
    }
}

/// Saves `response`, which must match `source`, and whatever `partial` still lacks.
/// `parallel` allows further connections through `fetch`.
#[allow(clippy::too_many_arguments)]
pub(super) fn save(
    source: &Source,
    response: Response<Body>,
    latency: Duration,
    partial: &mut Partial,
    parallel: bool,
    cancelled: &dyn Fn() -> bool,
    mut progress: impl FnMut(u64, Option<u64>),
    fetch: Arc<Fetch>,
) -> Result<()> {
    let size = source.size;
    let edges = boundaries(size);
    let count = edges.len() - 1;
    let mut state = vec![Piece::Free; count];
    match partial.saved.take() {
        Some(saved) if saved.size == size && saved.tag == source.tag => {
            for i in saved.done {
                state[i] = Piece::Done;
            }
        }
        _ => partial.reset()?,
    }
    let edge = |at| {
        edges
            .binary_search(&at)
            .map_err(|_| Unsplittable("Unexpected range"))
    };
    let (first, opening) = (edge(source.start)?, edge(source.end)?);
    ensure!(
        first == 0 || state[..first].iter().all(|s| *s == Piece::Done),
        Unsplittable("Unexpected range start")
    );
    partial.file.set_len(size)?;
    let stop = Cancel(Arc::new(AtomicBool::new(false)));
    let _active = Active::new();
    let shared = Arc::new(Shared {
        bytes: (0..count)
            .map(|i| {
                AtomicU64::new(if state[i] == Piece::Done {
                    edges[i + 1] - edges[i]
                } else {
                    0
                })
            })
            .collect(),
        begun: (0..count).map(|_| AtomicBool::new(false)).collect(),
        run: (0..count).map(|_| AtomicU32::new(0)).collect(),
        edges,
        state: Mutex::new(state),
        stop: stop.0.clone(),
    });
    let received = || {
        shared
            .bytes
            .iter()
            .map(|b| b.load(Ordering::Relaxed))
            .sum::<u64>()
    };
    let opened = || {
        shared.bytes[first..opening]
            .iter()
            .map(|b| b.load(Ordering::Relaxed))
            .sum::<u64>()
    };
    let mut left = shared.state().iter().filter(|s| **s != Piece::Done).count();
    let resumed = received();
    let (tx, rx) = mpsc::sync_channel(MAX_STREAMS + HEDGE_WORKERS);
    {
        let (shared, tx) = (shared.clone(), tx.clone());
        pool(Lane::Stream).submit(move || shared.stream(first..opening, response, &tx));
    }
    let began = Instant::now();
    let mut flights = vec![
        Flight {
            began,
            moved: began,
            seen: 0,
            attempts: 0,
            retry_at: began,
            copies: 0,
            hedges: 0,
            unanswered: false,
            queued: false,
            timed: false,
        };
        count
    ];
    let request = |first: usize, last: usize, run: u32| {
        let (shared, tx, fetch) = (shared.clone(), tx.clone(), fetch.clone());
        let tag = source.tag.clone();
        let (lane, who) = if run == HEDGE {
            (Lane::Hedge, Who::Hedge(last))
        } else {
            (Lane::Range, Who::Range(last, run))
        };
        pool(lane).submit(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                shared.range((first, last, run), &tag, &*fetch, &tx)
            }))
            .unwrap_or_else(|_| Err((first, anyhow::anyhow!("Range worker failed"))));
            let _ = tx.send(Event::Ended {
                who,
                broken: result.err(),
            });
        });
    };
    // A range request costs about one response delay before its first byte.
    let worthwhile =
        (latency * 3 / 2).clamp(Duration::from_millis(700), Duration::from_millis(1500));
    let patience = (latency * 3 / 2).clamp(Duration::from_millis(250), Duration::from_secs(3));
    let mut streaming = true;
    let mut spread = false;
    let mut ranges = 0usize;
    let mut runs = HEDGE + 1;
    let mut total_hedges = 0u32;
    let mut answers = Answers::default();
    let mut reported = 0;
    let mut last_report = began;
    let mut times: Vec<f64> = Vec::new();
    let outcome = loop {
        if left == 0 {
            break Ok(());
        }
        if cancelled() {
            break Err(anyhow::anyhow!("Download cancelled"));
        }
        match rx.recv_timeout(TICK) {
            Ok(Event::Data(i, data)) => {
                let now = Instant::now();
                let flight = &mut flights[i];
                flight.copies = flight.copies.saturating_sub(1);
                answers.note(flight, now);
                if shared.state()[i] != Piece::Done {
                    let written = partial
                        .file
                        .seek(SeekFrom::Start(shared.edges[i]))
                        .and_then(|_| partial.file.write_all(&data));
                    if let Err(e) = written {
                        break Err(e.into());
                    }
                    shared.state()[i] = Piece::Done;
                    shared.bytes[i].store(data.len() as u64, Ordering::Relaxed);
                    left -= 1;
                    if flight.timed {
                        let time = (now - flight.began).as_secs_f64() / data.len() as f64;
                        // Kept in order, for the median below.
                        let at = times.partition_point(|t| *t < time);
                        times.insert(at, time);
                    }
                    if left > 0 && partial.remember_due(source) {
                        let state = shared.state().clone();
                        partial.remember(source, &state);
                    }
                }
                if let Some(next) = flights.get_mut(i + 1).filter(|next| next.queued) {
                    (next.queued, next.began, next.moved) = (false, now, now);
                    shared.begun[i + 1].store(true, Ordering::Release);
                }
            }
            Ok(Event::Ended { who, broken }) => {
                let last = match who {
                    Who::Stream => {
                        streaming = false;
                        broken.as_ref().map(|(i, _)| *i)
                    }
                    Who::Range(last, _) => {
                        ranges -= 1;
                        Some(last)
                    }
                    Who::Hedge(last) => {
                        flights[last].hedges -= 1;
                        Some(last)
                    }
                };
                let (Some((at, error)), Some(last)) = (broken, last) else {
                    continue;
                };
                // Give back what this connection still had, unless another one has it too.
                for (i, flight) in flights.iter_mut().enumerate().take(last + 1).skip(at) {
                    if let Who::Range(_, run) = who
                        && shared.run[i].load(Ordering::Relaxed) != run
                    {
                        break;
                    }
                    flight.queued = false;
                    if who != Who::Stream {
                        flight.copies = flight.copies.saturating_sub(1);
                    }
                    let mut state = shared.state();
                    if state[i] == Piece::Taken && flight.copies == 0 {
                        state[i] = Piece::Free;
                        // The next request for it starts from nothing.
                        shared.bytes[i].store(0, Ordering::Relaxed);
                        flight.seen = 0;
                        if std::mem::take(&mut flight.unanswered) {
                            answers.asked -= 1;
                        }
                    }
                }
                if who == Who::Stream || shared.state()[at] != Piece::Free {
                    continue;
                }
                if error.is::<Unsplittable>() {
                    break Err(error);
                }
                let flight = &mut flights[at];
                flight.attempts += 1;
                // Lost connections are worth resuming. A server that keeps refusing one
                // piece may still serve the file whole.
                let lost = error.is::<network::Unreachable>() || error.is::<std::io::Error>();
                let limit = if lost {
                    LOST_ATTEMPTS
                } else {
                    REFUSED_ATTEMPTS
                };
                if flight.attempts >= limit {
                    break Err(if lost {
                        error
                    } else {
                        error.context(Unsplittable("Server refused part of the file"))
                    });
                }
                flight.retry_at = Instant::now() + backoff(flight.attempts - 1);
            }
            Err(_) => {}
        }

        let now = Instant::now();
        let got = received();
        if got > reported && got < size && last_report.elapsed() >= Duration::from_millis(16) {
            progress(got, Some(size));
            reported = got;
            last_report = now;
        }
        if !parallel {
            if !streaming && left > 0 {
                break Err(anyhow::anyhow!("Incomplete file"));
            }
            continue;
        }
        let age = began.elapsed();
        let speed = (got - resumed) as f64 / age.as_secs_f64();
        // Time left for the opening at its current speed. No data at all counts as forever.
        let opened = opened();
        spread |= !streaming
            || (age >= Duration::from_millis(150)
                && (source.end - source.start - opened) as f64 * age.as_secs_f64() / opened as f64
                    > worthwhile.as_secs_f64());
        // Until then the first connection keeps the opening to itself.
        let lowest = if spread { 0 } else { opening };
        let mut idle = false;
        let share = Active::share();
        while ranges < share {
            let run = {
                let mut state = shared.state();
                let ready = |i: usize, state: &[Piece]| {
                    i >= lowest && state[i] == Piece::Free && flights[i].retry_at <= now
                };
                let free = (lowest..count).filter(|&i| state[i] == Piece::Free).count();
                // Long runs save round trips. They shrink towards the end, so that all
                // connections finish together.
                let piece = shared.edges[1] - shared.edges[0];
                let limit = |bytes: u64| (bytes / piece) as usize;
                let longest = free
                    .div_ceil(2 * share)
                    .max(free.div_ceil(share).min(limit(EVEN_SHARE)))
                    .clamp(1, limit(MAX_RUN));
                (0..count).rev().find(|&i| ready(i, &state)).map(|last| {
                    let mut first = last;
                    // A piece that failed before is asked for alone.
                    while first > 0
                        && last - first + 1 < longest
                        && flights[last].attempts == 0
                        && flights[first - 1].attempts == 0
                        && ready(first - 1, &state)
                    {
                        first -= 1;
                    }
                    state[first..=last].fill(Piece::Taken);
                    (first, last)
                })
            };
            let Some((first, last)) = run else {
                idle = true;
                break;
            };
            for (i, flight) in flights.iter_mut().enumerate().take(last + 1).skip(first) {
                (flight.began, flight.moved, flight.timed) = (now, now, true);
                flight.queued = i > first;
                flight.unanswered = i == first;
                flight.copies += 1;
                shared.begun[i].store(false, Ordering::Relaxed);
                shared.run[i].store(runs, Ordering::Release);
            }
            ranges += 1;
            answers.asked += 1;
            request(first, last, runs);
            runs += 1;
        }
        let usual = (times.len() >= 3).then(|| times[times.len() / 2]);
        // On a slow line every connection waits its turn, which is not the same as being
        // stuck. Asking twice would only slow it down further.
        let turn = Duration::try_from_secs_f64(
            (ranges + usize::from(streaming)) as f64 * (32 * KIB) as f64 / speed,
        )
        .unwrap_or(LONGEST_TURN)
        .min(LONGEST_TURN);
        let patience = patience.max(turn);
        let taken: Vec<usize> = {
            let state = shared.state();
            (0..count).filter(|&i| state[i] == Piece::Taken).collect()
        };
        let mut hedged = taken.iter().filter(|&&i| flights[i].hedges > 0).count();
        for i in taken {
            // Given up just now, along with the stuck connection it was queued on.
            if shared.state()[i] != Piece::Taken {
                continue;
            }
            let seen = shared.bytes[i].load(Ordering::Relaxed);
            let flight = &mut flights[i];
            if flight.queued {
                continue;
            }
            // All here, and about to be written.
            if seen >= shared.edges[i + 1] - shared.edges[i] {
                continue;
            }
            if seen != flight.seen {
                (flight.seen, flight.moved) = (seen, now);
                if flight.unanswered {
                    answers.note(flight, now);
                    // Connecting says nothing about how fast the data arrives.
                    flight.began = now;
                }
            }
            let waiting = flight.copies > 0 && !shared.begun[i].load(Ordering::Acquire);
            if waiting || !flight.timed {
                (flight.began, flight.moved, flight.timed) = (now, now, true);
            }
            let patience = if flight.unanswered {
                patience.max(answers.patience())
            } else {
                patience
            };
            let stuck = now - flight.moved >= patience;
            // With nothing else to fetch, a piece far slower than the others gets help.
            let running = (now - flight.began).as_secs_f64();
            let slow = idle
                && now - flight.began > patience * 2
                && usual.is_some_and(|usual| running > 3.0 * usual * (seen + 16 * KIB) as f64);
            let allowed = match flight.hedges {
                0 => (stuck || slow) && hedged < MAX_HEDGES,
                n => stuck && n < HEDGES_PER_PIECE,
            };
            if allowed {
                hedged += usize::from(flight.hedges == 0);
                flight.hedges += 1;
                flight.moved = now;
                flight.copies += 1;
                total_hedges += 1;
                request(i, i, HEDGE);
                // Pieces queued behind this one go to connections that are moving.
                let run = shared.run[i].load(Ordering::Relaxed);
                let mut state = shared.state();
                for j in i + 1..count {
                    if !flights[j].queued || shared.run[j].load(Ordering::Relaxed) != run {
                        break;
                    }
                    shared.run[j].store(HEDGE, Ordering::Release);
                    flights[j].queued = false;
                    flights[j].copies -= 1;
                    if state[j] == Piece::Taken && flights[j].copies == 0 {
                        state[j] = Piece::Free;
                    }
                }
            }
        }
    };
    if transfer::diagnostics() {
        eprintln!(
            "Download pieces={count}, spread={spread}, hedges={total_hedges}, resumed={resumed}, ok={}",
            outcome.is_ok()
        );
    }
    if outcome.is_err() {
        let state = shared.state().clone();
        if state.contains(&Piece::Done) {
            partial.remember(source, &state);
        }
        return outcome;
    }
    progress(size, Some(size));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn byte(i: u64) -> u8 {
        (i % 251) as u8
    }

    fn whole(size: u64, reader: impl Read + Send + Sync + 'static) -> Response<Body> {
        Response::builder()
            .header("etag", "\"v1\"")
            .header("content-length", size)
            .body(Body::builder().reader(reader))
            .unwrap()
    }

    fn data(range: std::ops::Range<u64>) -> std::io::Cursor<Vec<u8>> {
        std::io::Cursor::new(range.map(byte).collect())
    }

    fn part(size: u64, range: &str) -> Response<Body> {
        let (a, b) = range
            .strip_prefix("bytes=")
            .and_then(|r| r.split_once('-'))
            .unwrap();
        let (a, b): (u64, u64) = (a.parse().unwrap(), b.parse().unwrap_or(size - 1));
        Response::builder()
            .status(206)
            .header("etag", "\"v1\"")
            .header("content-range", format!("bytes {a}-{b}/{size}"))
            .body(Body::builder().reader(data(a..b + 1)))
            .unwrap()
    }

    /// Delivers `good` bytes, then waits or breaks.
    struct Faulty {
        data: std::io::Cursor<Vec<u8>>,
        good: u64,
        pause: Option<Duration>,
    }
    impl Read for Faulty {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let room = self.good.saturating_sub(self.data.position()) as usize;
            if room == 0 {
                match self.pause.take() {
                    Some(pause) => {
                        std::thread::sleep(pause);
                        self.good = u64::MAX;
                    }
                    None => return Err(std::io::ErrorKind::ConnectionReset.into()),
                }
                return self.data.read(buf);
            }
            let n = buf.len().min(room);
            self.data.read(&mut buf[..n])
        }
    }

    /// Downloads running at the same time share the range workers. A test that needs all of
    /// them takes this for itself. Held from the start, so that no test times the wait.
    static WORKERS: std::sync::RwLock<()> = std::sync::RwLock::new(());

    struct Dir(PathBuf, #[allow(dead_code)] Box<dyn std::any::Any>);
    impl Dir {
        fn new() -> Self {
            Self::with(Box::new(WORKERS.read().unwrap_or_else(|e| e.into_inner())))
        }
        fn alone() -> Self {
            Self::with(Box::new(WORKERS.write().unwrap_or_else(|e| e.into_inner())))
        }
        fn with(workers: Box<dyn std::any::Any>) -> Self {
            let dir = crate::cache::unique_temp_path(&std::env::temp_dir().join("rz-ranges"));
            fs::create_dir_all(&dir).unwrap();
            Self(dir, workers)
        }
        fn open(&self) -> Partial {
            Partial::open(&self.0.join("file"), 0o600, Some(&self.0.join("partial"))).unwrap()
        }
        fn check(&self, partial: Partial, size: u64) {
            let target = self.0.join("file");
            partial.commit(&target).unwrap();
            let got = fs::read(target).unwrap();
            assert_eq!(got.len() as u64, size);
            assert!((0..size).all(|i| got[i as usize] == byte(i)));
            assert_eq!(fs::read_dir(self.0.join("partial")).unwrap().count(), 0);
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn run(
        partial: &mut Partial,
        response: Response<Body>,
        cancelled: &dyn Fn() -> bool,
        fetch: impl Fn(&str) -> Result<Response<Body>> + Send + Sync + 'static,
    ) -> Result<()> {
        let source = source(&response).unwrap();
        let mut last = 0;
        save(
            &source,
            response,
            Duration::from_millis(1),
            partial,
            true,
            cancelled,
            |done, total| {
                assert!(done > last && done <= source.size, "{done} after {last}");
                assert_eq!(total, Some(source.size));
                last = done;
            },
            Arc::new(move |range: &str, tag: &str, _: &dyn Fn() -> bool| {
                assert_eq!(tag, "\"v1\"");
                fetch(range)
            }),
        )
    }

    #[test]
    fn boundaries_cover_the_file_in_small_steps() {
        for size in [
            1,
            300,
            128 * KIB,
            128 * KIB + 1,
            883_281,
            3 * MIB,
            84_083_229,
        ] {
            let edges = boundaries(size);
            assert_eq!((edges[0], *edges.last().unwrap()), (0, size));
            assert!(size <= OPENING || edges.contains(&OPENING));
            assert!(
                edges
                    .windows(2)
                    .all(|w| w[1] > w[0] && w[1] - w[0] <= OPENING)
            );
        }
    }

    #[test]
    fn only_strong_complete_responses_can_be_split() {
        let build = |status: u16, headers: &[(&str, &str)]| {
            let mut r = Response::builder().status(status);
            for (k, v) in headers {
                r = r.header(*k, *v);
            }
            source(&r.body(Body::builder().data(vec![])).unwrap())
        };
        let ok = build(200, &[("etag", "\"a\""), ("content-length", "9")]).unwrap();
        assert_eq!((ok.start, ok.size), (0, 9));
        let rest = build(206, &[("etag", "\"a\""), ("content-range", "bytes 4-8/9")]).unwrap();
        assert_eq!((rest.start, rest.end, rest.size), (4, 9, 9));
        for (status, headers) in [
            (200, vec![("etag", "W/\"a\""), ("content-length", "9")]),
            (200, vec![("content-length", "9")]),
            (200, vec![("etag", "\"a\"")]),
            (200, vec![("etag", "\"a\""), ("content-length", "0")]),
            (
                206,
                vec![("etag", "\"a\""), ("content-range", "bytes 4-9/9")],
            ),
            (416, vec![("etag", "\"a\""), ("content-length", "9")]),
        ] {
            assert_eq!(build(status, &headers), None);
        }
    }

    #[test]
    fn a_quick_file_uses_one_connection() {
        let dir = Dir::new();
        let mut partial = dir.open();
        run(
            &mut partial,
            whole(3 * MIB, data(0..3 * MIB)),
            &|| false,
            |_| panic!("a range was not worth it"),
        )
        .unwrap();
        dir.check(partial, 3 * MIB);
    }

    #[test]
    fn a_stalled_stream_is_overtaken_by_ranges() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        let stream = Faulty {
            data: data(0..size),
            good: 100_000,
            pause: Some(Duration::from_secs(20)),
        };
        let began = Instant::now();
        run(&mut partial, whole(size, stream), &|| false, move |r| {
            Ok(part(size, r))
        })
        .unwrap();
        assert!(began.elapsed() < Duration::from_secs(5));
        dir.check(partial, size);
    }

    #[test]
    fn pieces_behind_a_stuck_connection_go_to_others() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        let stream = part(size, &format!("bytes=0-{}", OPENING - 1));
        let calls = AtomicUsize::new(0);
        let began = Instant::now();
        run(&mut partial, stream, &|| false, move |r| {
            if calls.fetch_add(1, Ordering::Relaxed) == 0 {
                std::thread::sleep(Duration::from_secs(4));
            }
            Ok(part(size, r))
        })
        .unwrap();
        assert!(began.elapsed() < Duration::from_secs(2));
        dir.check(partial, size);
    }

    #[test]
    fn connections_that_are_still_opening_are_not_asked_twice() {
        let (dir, size) = (Dir::alone(), 4 * MIB);
        let mut partial = dir.open();
        let stream = part(size, &format!("bytes=0-{}", OPENING - 1));
        let calls = AtomicUsize::new(0);
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        run(&mut partial, stream, &|| false, move |r| {
            let (a, b) = r[6..].split_once('-').unwrap();
            seen.lock()
                .unwrap()
                .push((a.parse::<u64>().unwrap(), b.parse::<u64>().unwrap()));
            let open = calls.fetch_add(1, Ordering::Relaxed) < 3;
            std::thread::sleep(Duration::from_millis(if open { 50 } else { 700 }));
            Ok(part(size, r))
        })
        .unwrap();
        dir.check(partial, size);
        let mut asked = asked.lock().unwrap().clone();
        asked.sort_unstable();
        assert!(asked.windows(2).all(|w| w[0].1 < w[1].0), "{asked:?}");
    }

    #[test]
    fn failed_requests_do_not_count_as_unanswered() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        let stream = part(size, &format!("bytes=0-{}", OPENING - 1));
        let calls = Arc::new(Mutex::new(HashMap::<u64, Vec<Instant>>::new()));
        let seen = calls.clone();
        run(&mut partial, stream, &|| false, move |r| {
            let start: u64 = r[6..].split_once('-').unwrap().0.parse().unwrap();
            let call = {
                let mut seen = seen.lock().unwrap();
                let times = seen.entry(start).or_default();
                times.push(Instant::now());
                times.len()
            };
            if call <= 2 {
                return Err(network::Unreachable("offline".into()).into());
            }
            if start == OPENING && call == 3 {
                std::thread::sleep(Duration::from_secs(4));
            }
            Ok(part(size, r))
        })
        .unwrap();
        dir.check(partial, size);
        let calls = calls.lock().unwrap();
        let stuck = &calls[&OPENING];
        let waited = stuck[3] - stuck[2];
        assert!(waited < Duration::from_millis(1200), "{waited:?}");
    }

    #[test]
    fn a_stuck_retry_of_a_fully_received_piece_is_asked_for_again() {
        let (dir, size) = (Dir::new(), 4 * OPENING);
        let mut partial = dir.open();
        let stream = part(size, &format!("bytes=0-{}", OPENING - 1));
        let calls = AtomicUsize::new(0);
        let began = Instant::now();
        run(&mut partial, stream, &|| false, move |r| {
            let mut response = part(size, r);
            if r.starts_with(&format!("bytes={OPENING}-")) {
                match calls.fetch_add(1, Ordering::Relaxed) {
                    // One byte too many, which only shows after the whole piece.
                    0 => {
                        *response.body_mut() =
                            Body::builder().reader(data(OPENING..2 * OPENING + 1));
                    }
                    1 => std::thread::sleep(Duration::from_secs(5)),
                    _ => {}
                }
            }
            Ok(response)
        })
        .unwrap();
        assert!(began.elapsed() < Duration::from_secs(3));
        dir.check(partial, size);
    }

    #[test]
    fn a_stuck_duplicate_is_asked_for_again() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        let stream = part(size, &format!("bytes=0-{}", OPENING - 1));
        let last = size - OPENING;
        let calls = AtomicUsize::new(0);
        let began = Instant::now();
        run(&mut partial, stream, &|| false, move |r| {
            let (a, b) = r[6..].split_once('-').unwrap();
            let covers = a.parse::<u64>().unwrap() <= last && b.parse::<u64>().unwrap() >= last;
            if covers && calls.fetch_add(1, Ordering::Relaxed) < 2 {
                std::thread::sleep(Duration::from_secs(4));
            }
            Ok(part(size, r))
        })
        .unwrap();
        assert!(began.elapsed() < Duration::from_secs(2));
        dir.check(partial, size);
    }

    #[test]
    fn a_broken_stream_and_failing_pieces_recover_without_starting_again() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        let stream = Faulty {
            data: data(0..size),
            good: MIB,
            pause: None,
        };
        let failures = AtomicUsize::new(0);
        run(&mut partial, whole(size, stream), &|| false, move |r| {
            let start: u64 = r[6..].split_once('-').unwrap().0.parse().unwrap();
            assert!(start >= MIB, "finished pieces were fetched again");
            match failures.fetch_add(1, Ordering::Relaxed) {
                0 => Err(network::Unreachable("offline".into()).into()),
                1 => bail!("LearningZone returned HTTP 500."),
                _ => Ok(part(size, r)),
            }
        })
        .unwrap();
        dir.check(partial, size);
    }

    #[test]
    fn a_cancelled_download_stops_at_once_and_resumes_later() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        let stream = Faulty {
            data: data(0..size),
            good: MIB + 5,
            pause: Some(Duration::from_secs(20)),
        };
        let began = Instant::now();
        let stop = move || began.elapsed() > Duration::from_millis(150);
        run(&mut partial, whole(size, stream), &stop, |_| {
            bail!("no ranges yet")
        })
        .unwrap_err();
        assert!(began.elapsed() < Duration::from_secs(2));
        partial.abandon();

        let mut partial = dir.open();
        let (range, tag) = partial.opening(false);
        assert_eq!(
            (range.as_str(), tag.as_str()),
            ("bytes=1048576-1179647", "\"v1\"")
        );
        run(&mut partial, part(size, &range), &|| false, move |r| {
            let start: u64 = r[6..].split_once('-').unwrap().0.parse().unwrap();
            assert!(
                start >= MIB + OPENING,
                "saved or streamed pieces were fetched again"
            );
            Ok(part(size, r))
        })
        .unwrap();
        dir.check(partial, size);
    }

    #[test]
    fn a_finished_download_survives_a_target_that_cannot_be_replaced() {
        let (dir, size) = (Dir::new(), 3 * MIB);
        let mut partial = dir.open();
        run(
            &mut partial,
            whole(size, data(0..size)),
            &|| false,
            move |r| Ok(part(size, r)),
        )
        .unwrap();
        let path = partial.path.clone();
        partial.record = Some(path.with_extension("test-record"));
        fs::write(partial.record.as_ref().unwrap(), "{}").unwrap();
        // A folder with something in it cannot be renamed over.
        let target = path.with_extension("taken");
        fs::create_dir_all(target.join("inside")).unwrap();
        partial.commit(&target).unwrap_err();
        assert_eq!(fs::metadata(&path).unwrap().len(), size);
        assert!(path.with_extension("test-record").is_file());
    }

    #[test]
    fn a_changed_file_discards_what_was_saved() {
        let (dir, size) = (Dir::new(), 2 * MIB);
        let mut partial = dir.open();
        partial.file.set_len(3 * MIB).unwrap();
        partial.saved = Some(Progress {
            size: 3 * MIB,
            tag: "\"old\"".into(),
            done: vec![0, 1],
        });
        run(&mut partial, whole(size, data(0..size)), &|| false, |_| {
            panic!("no ranges")
        })
        .unwrap();
        dir.check(partial, size);
    }

    #[test]
    fn mismatched_and_refused_ranges_ask_for_a_whole_copy() {
        for kind in 0..3 {
            let (dir, size) = (Dir::new(), 3 * MIB);
            let mut partial = dir.open();
            let stream = Faulty {
                data: data(0..size),
                good: 10,
                pause: None,
            };
            let error = run(&mut partial, whole(size, stream), &|| false, move |r| {
                let mut response = part(size, r);
                match kind {
                    0 => *response.status_mut() = ureq::http::StatusCode::OK,
                    1 => {
                        response
                            .headers_mut()
                            .insert("etag", "\"v2\"".parse().unwrap());
                    }
                    _ => bail!("LearningZone returned HTTP 500."),
                }
                Ok(response)
            })
            .unwrap_err();
            assert!(error.is::<Unsplittable>(), "{error:#}");
        }
    }

    #[test]
    fn a_silent_first_answer_is_asked_for_again() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = calls.clone();
        let began = Instant::now();
        let value = detached(&|| false, Some(Duration::from_millis(50)), move |_| {
            let call = seen.fetch_add(1, Ordering::Relaxed);
            if call == 0 {
                std::thread::sleep(Duration::from_secs(3));
            }
            Ok(call)
        })
        .unwrap();
        assert_eq!(value, 1);
        assert!(began.elapsed() < Duration::from_secs(1));
    }
}

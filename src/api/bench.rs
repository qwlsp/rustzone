//! Network telemetry (`RUSTZONE_NET_BENCH=1`) and deterministic mock-server benchmark suite.
//!
//! Zero overhead when `RUSTZONE_NET_BENCH` is unset (single `OnceLock<bool>` check).
use std::collections::BTreeMap;
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

static FORCE_ENABLED: AtomicBool = AtomicBool::new(false);

#[inline]
pub(crate) fn enabled() -> bool {
    static ENV: OnceLock<bool> = OnceLock::new();
    FORCE_ENABLED.load(Ordering::Relaxed)
        || *ENV.get_or_init(|| std::env::var_os("RUSTZONE_NET_BENCH").is_some())
}

#[derive(Clone, Debug)]
pub(crate) struct HttpEvent {
    pub endpoint: &'static str,
    pub method: &'static str,
    pub status: u16,
    pub ttfb_us: u64,
    pub retries: u32,
    pub redirects: u32,
    pub conditional: bool,
    pub h2: bool,
    pub bytes_in: u64,
    pub start_us: u64,
    pub end_us: u64,
}

#[derive(Default)]
struct NetRecorder {
    epoch: Option<Instant>,
    events: Vec<HttpEvent>,
    dns_hits: u64,
    dns_coalesced: u64,
    dns_cold: u64,
    dns_cold_us: u64,
    dns_wait_us: u64,
    bytes_in: u64,
}

fn recorder() -> &'static Mutex<NetRecorder> {
    static REC: OnceLock<Mutex<NetRecorder>> = OnceLock::new();
    REC.get_or_init(|| Mutex::new(NetRecorder::default()))
}

static BYTES_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn classify_path(path: &str, download: bool, has_range: bool) -> &'static str {
    if download {
        return if has_range {
            "download_range"
        } else {
            "download_whole"
        };
    }
    if path.contains("/api/versions") {
        "versions"
    } else if path.contains("/enrollments/myenrollments") {
        "enrollments"
    } else if path.contains("/users/whoami") {
        "whoami"
    } else if path.contains("/content/toc") {
        "toc"
    } else if path.contains("/news/") {
        "news"
    } else if path.contains("/grades/") {
        "grades"
    } else if path.contains("/calendar/events/") {
        "calendar"
    } else if path.contains("/dropbox/folders/") {
        "dropbox_folders"
    } else if path.contains("folder_list") || path.contains("folders_list") {
        "dropbox_status_html"
    } else if path.contains("folder_user_view_feedback") || path.contains("submissions") {
        "feedback_html"
    } else if path.contains("/quizzes/") {
        "quizzes"
    } else if path.contains("activityfeed") {
        "activity"
    } else if path.contains("/courses/") && path.contains("/image") {
        "banner"
    } else if path.contains("xsrf") || path.contains("csrf") {
        "csrf"
    } else if path.contains("oauth2/token") {
        "oauth"
    } else if path.contains("content-service") {
        "video"
    } else {
        "other"
    }
}

#[inline]
pub(crate) fn record_dns_hit() {
    if !enabled() {
        return;
    }
    if let Ok(mut rec) = recorder().lock() {
        rec.dns_hits += 1;
    }
}

#[inline]
pub(crate) fn record_dns_coalesced(dur: Duration) {
    if !enabled() {
        return;
    }
    if let Ok(mut rec) = recorder().lock() {
        rec.dns_coalesced += 1;
        rec.dns_wait_us += dur.as_micros() as u64;
    }
}

#[inline]
pub(crate) fn record_dns_cold(dur: Duration) {
    if !enabled() {
        return;
    }
    if let Ok(mut rec) = recorder().lock() {
        rec.dns_cold += 1;
        rec.dns_cold_us += dur.as_micros() as u64;
    }
}

#[inline]
pub(crate) fn record_bytes_in(bytes: u64) {
    if !enabled() {
        return;
    }
    BYTES_COUNTER.fetch_add(bytes, Ordering::Relaxed);
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn record_http(
    endpoint: &'static str,
    method: &'static str,
    status: u16,
    started: Instant,
    retries: u32,
    redirects: u32,
    conditional: bool,
    bytes_in: u64,
) {
    record_http_with_proto(
        endpoint,
        method,
        status,
        started,
        retries,
        redirects,
        conditional,
        false,
        bytes_in,
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn record_http_with_proto(
    endpoint: &'static str,
    method: &'static str,
    status: u16,
    started: Instant,
    retries: u32,
    redirects: u32,
    conditional: bool,
    h2: bool,
    bytes_in: u64,
) {
    if !enabled() {
        return;
    }
    let now = Instant::now();
    let ttfb_us = now.saturating_duration_since(started).as_micros() as u64;
    if let Ok(mut rec) = recorder().lock() {
        let epoch = *rec.epoch.get_or_insert(started);
        let start_us = started.saturating_duration_since(epoch).as_micros() as u64;
        let end_us = now.saturating_duration_since(epoch).as_micros() as u64;
        rec.bytes_in += bytes_in;
        rec.events.push(HttpEvent {
            endpoint,
            method,
            status,
            ttfb_us,
            retries,
            redirects,
            conditional,
            h2,
            bytes_in,
            start_us,
            end_us,
        });
    }
}

pub(crate) fn print_summary() {
    if !enabled() {
        return;
    }
    let Ok(rec) = recorder().lock() else {
        return;
    };
    if rec.events.is_empty() && rec.dns_cold == 0 && rec.dns_hits == 0 {
        return;
    }
    let total_reqs = rec.events.len();
    let h2_reqs = rec.events.iter().filter(|e| e.h2).count();
    let status_304 = rec.events.iter().filter(|e| e.status == 304).count();
    let status_err = rec
        .events
        .iter()
        .filter(|e| e.status == 0 || e.status >= 400)
        .count();
    let total_retries: u32 = rec.events.iter().map(|e| e.retries).sum();
    let sum_us: u64 = rec.events.iter().map(|e| e.ttfb_us).sum();
    let wall_us = rec
        .events
        .iter()
        .map(|e| e.end_us)
        .max()
        .unwrap_or(0)
        .saturating_sub(rec.events.iter().map(|e| e.start_us).min().unwrap_or(0));
    let total_bytes = rec.bytes_in + BYTES_COUNTER.load(Ordering::Relaxed);
    let concurrency = if wall_us > 0 {
        sum_us as f64 / wall_us as f64
    } else {
        0.0
    };

    eprintln!("\n=== RustZone Network Benchmark Summary ===");
    eprintln!(
        "Requests: {total_reqs} (h2: {h2_reqs}, 304 hits: {status_304}, errors: {status_err}, retries: {total_retries}) | Bytes: {:.1} KiB",
        total_bytes as f64 / 1024.0
    );
    eprintln!(
        "Wall span: {:.1} ms | Sum request time: {:.1} ms | Effective concurrency: {:.2}x",
        wall_us as f64 / 1000.0,
        sum_us as f64 / 1000.0,
        concurrency
    );
    eprintln!(
        "DNS: {} hits, {} coalesced ({:.1} ms wait), {} cold ({:.1} ms total)",
        rec.dns_hits,
        rec.dns_coalesced,
        rec.dns_wait_us as f64 / 1000.0,
        rec.dns_cold,
        rec.dns_cold_us as f64 / 1000.0
    );

    let mut groups: BTreeMap<&'static str, Vec<&HttpEvent>> = BTreeMap::new();
    for ev in &rec.events {
        groups.entry(ev.endpoint).or_default().push(ev);
    }
    eprintln!(
        "{:<22} {:>5} {:>5} {:>8} {:>8} {:>8} {:>9}",
        "Endpoint", "Count", "304s", "p50 ms", "p95 ms", "max ms", "sum ms"
    );
    for (name, list) in groups {
        let mut durs: Vec<u64> = list.iter().map(|e| e.ttfb_us).collect();
        durs.sort_unstable();
        let n = durs.len();
        let p50 = durs[(n - 1) * 50 / 100] as f64 / 1000.0;
        let p95 = durs[(n - 1) * 95 / 100] as f64 / 1000.0;
        let max = *durs.last().unwrap_or(&0) as f64 / 1000.0;
        let sum = durs.iter().sum::<u64>() as f64 / 1000.0;
        let hits = list.iter().filter(|e| e.status == 304).count();
        eprintln!("{name:<22} {n:>5} {hits:>5} {p50:>8.1} {p95:>8.1} {max:>8.1} {sum:>9.1}");
    }
}

#[cfg(test)]
pub(crate) fn reset_for_test() {
    FORCE_ENABLED.store(true, Ordering::Relaxed);
    BYTES_COUNTER.store(0, Ordering::Relaxed);
    if let Ok(mut rec) = recorder().lock() {
        *rec = NetRecorder::default();
    }
}

#[cfg(test)]
pub(crate) fn snapshot_for_test() -> (Vec<HttpEvent>, u64, u64, u64, u64) {
    let rec = recorder().lock().unwrap_or_else(|e| e.into_inner());
    (
        rec.events.clone(),
        rec.dns_hits,
        rec.dns_coalesced,
        rec.dns_cold,
        rec.bytes_in + BYTES_COUNTER.load(Ordering::Relaxed),
    )
}

#[cfg(test)]
mod suite {
    use super::*;
    use crate::api::{Client, network};
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::AtomicUsize;

    struct MockConfig {
        rtt_ms: u64,
        slow_range_every: usize,
        slow_range_ms: u64,
        file_1m: Arc<Vec<u8>>,
        file_4m: Arc<Vec<u8>>,
        range_hits: AtomicUsize,
        requests_served: AtomicUsize,
        connections_accepted: AtomicUsize,
    }

    struct MockServer {
        origin: String,
        stop: Arc<AtomicBool>,
        cfg: Arc<MockConfig>,
        handle: Option<std::thread::JoinHandle<()>>,
    }

    impl MockServer {
        fn start(rtt_ms: u64, slow_range_every: usize, slow_range_ms: u64) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = listener.local_addr().unwrap();
            listener.set_nonblocking(true).unwrap();
            let stop = Arc::new(AtomicBool::new(false));
            let cfg = Arc::new(MockConfig {
                rtt_ms,
                slow_range_every,
                slow_range_ms,
                file_1m: Arc::new((0..1024 * 1024).map(|i| (i % 251) as u8).collect()),
                file_4m: Arc::new(
                    (0..4 * 1024 * 1024)
                        .map(|i| ((i * 7) % 251) as u8)
                        .collect(),
                ),
                range_hits: AtomicUsize::new(0),
                requests_served: AtomicUsize::new(0),
                connections_accepted: AtomicUsize::new(0),
            });
            let stop_bg = stop.clone();
            let cfg_bg = cfg.clone();
            let handle = std::thread::spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    match listener.accept() {
                        Ok((stream, _)) => {
                            cfg_bg.connections_accepted.fetch_add(1, Ordering::Relaxed);
                            let cfg_conn = cfg_bg.clone();
                            let stop_conn = stop_bg.clone();
                            std::thread::spawn(move || handle_conn(stream, cfg_conn, stop_conn));
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        Err(_) => break,
                    }
                }
            });
            Self {
                origin: format!("http://127.0.0.1:{}", addr.port()),
                stop,
                cfg,
                handle: Some(handle),
            }
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            if let Some(h) = self.handle.take() {
                let _ = h.join();
            }
        }
    }

    fn handle_conn(stream: std::net::TcpStream, cfg: Arc<MockConfig>, stop: Arc<AtomicBool>) {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let Ok(mut writer) = stream.try_clone() else {
            return;
        };
        let mut reader = BufReader::new(stream);
        while !stop.load(Ordering::Relaxed) {
            let mut req_line = String::new();
            match reader.read_line(&mut req_line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let parts: Vec<&str> = req_line.split_whitespace().collect();
            if parts.len() < 2 {
                break;
            }
            let method = parts[0];
            let path = parts[1];
            let mut if_none_match = None;
            let mut range_hdr = None;
            let mut close = false;
            loop {
                let mut line = String::new();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => return,
                    Ok(_) => {
                        let t = line.trim();
                        if t.is_empty() {
                            break;
                        }
                        if let Some((k, v)) = t.split_once(':') {
                            let kl = k.trim().to_ascii_lowercase();
                            let vt = v.trim().to_owned();
                            if kl == "if-none-match" {
                                if_none_match = Some(vt);
                            } else if kl == "range" {
                                range_hdr = Some(vt);
                            } else if kl == "connection" && vt.eq_ignore_ascii_case("close") {
                                close = true;
                            }
                        }
                    }
                }
            }
            cfg.requests_served.fetch_add(1, Ordering::Relaxed);

            // Simulate WAN RTT
            if cfg.rtt_ms > 0 {
                std::thread::sleep(Duration::from_millis(cfg.rtt_ms));
            }

            let conn_hdr = if close { "close" } else { "keep-alive" };

            if method == "HEAD" {
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
                );
                if writer.write_all(resp.as_bytes()).is_err() {
                    break;
                }
            } else if path.starts_with("/bench/file-1m") || path.starts_with("/bench/file-4m") {
                let data = if path.starts_with("/bench/file-4m") {
                    &cfg.file_4m
                } else {
                    &cfg.file_1m
                };
                let allow_ranges = !path.contains("no-range");
                let etag = "\"bench-etag-v1\"";
                if allow_ranges
                    && let Some(r) = range_hdr.as_deref().and_then(|s| s.strip_prefix("bytes="))
                    && let Some((a, b)) = r.split_once('-')
                    && let (Ok(start), Ok(end_inc)) = (a.parse::<usize>(), b.parse::<usize>())
                    && start < data.len()
                {
                    let hit = cfg.range_hits.fetch_add(1, Ordering::Relaxed) + 1;
                    if cfg.slow_range_every > 0
                        && hit > 1
                        && hit.is_multiple_of(cfg.slow_range_every)
                    {
                        std::thread::sleep(Duration::from_millis(cfg.slow_range_ms));
                    }
                    let end = end_inc.min(data.len() - 1);
                    let slice = &data[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: application/octet-stream\r\nETag: {etag}\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{}\r\nContent-Length: {}\r\nConnection: {conn_hdr}\r\n\r\n",
                        data.len(),
                        slice.len()
                    );
                    if writer.write_all(hdr.as_bytes()).is_err() || writer.write_all(slice).is_err()
                    {
                        break;
                    }
                } else {
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nETag: {etag}\r\nContent-Length: {}\r\nConnection: {conn_hdr}\r\n\r\n",
                        data.len()
                    );
                    if writer.write_all(hdr.as_bytes()).is_err() || writer.write_all(data).is_err()
                    {
                        break;
                    }
                }
            } else {
                let (etag, content_type, body) = mock_api_response(path);
                if let Some(tag) = etag
                    && if_none_match.as_deref() == Some(tag)
                {
                    let resp = format!(
                        "HTTP/1.1 304 Not Modified\r\nETag: {tag}\r\nContent-Length: 0\r\nConnection: {conn_hdr}\r\n\r\n"
                    );
                    if writer.write_all(resp.as_bytes()).is_err() {
                        break;
                    }
                } else {
                    let etag_line = etag.map(|t| format!("ETag: {t}\r\n")).unwrap_or_default();
                    let hdr = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\n{etag_line}Content-Length: {}\r\nConnection: {conn_hdr}\r\n\r\n",
                        body.len()
                    );
                    if writer.write_all(hdr.as_bytes()).is_err()
                        || writer.write_all(body.as_bytes()).is_err()
                    {
                        break;
                    }
                }
            }
            if close {
                break;
            }
        }
    }

    fn mock_api_response(path: &str) -> (Option<&'static str>, &'static str, String) {
        if path.starts_with("/d2l/api/versions/") {
            return (
                None,
                "application/json",
                r#"[{"ProductCode":"lp","LatestVersion":"1.49"},{"ProductCode":"le","LatestVersion":"1.100"}]"#.into(),
            );
        }
        if path.contains("/enrollments/myenrollments/") {
            let page2 = path.contains("bookmark=p2");
            let range = if page2 { 9..=16 } else { 1..=8 };
            let items: Vec<String> = range
                .map(|id| {
                    format!(
                        r#"{{"OrgUnit":{{"Id":{id},"Name":"Module {id} - 2026_27"}},"Access":{{"CanAccess":true,"ClasslistRoleName":"Student"}}}}"#
                    )
                })
                .collect();
            let paging = if page2 {
                r#"{"Bookmark":null,"HasMoreItems":false}"#
            } else {
                r#"{"Bookmark":"p2","HasMoreItems":true}"#
            };
            return (
                None,
                "application/json",
                format!(r#"{{"PagingInfo":{paging},"Items":[{}]}}"#, items.join(",")),
            );
        }
        if path.contains("/content/toc") {
            return (
                Some("\"toc-v1\""),
                "application/json",
                r#"{"Modules":[{"ModuleId":1,"Title":"Week 1","Topics":[{"TopicId":101,"Title":"Slides.pptx","Url":"/bench/file-1m","TypeIdentifier":"File"}]}]}"#.into(),
            );
        }
        if path.contains("/news/") {
            return (
                Some("\"news-v1\""),
                "application/json",
                r#"[{"Id":1,"Title":"Welcome","StartDate":"2026-12-01T09:00:00Z","IsHidden":false,"Body":{"Text":"Hello","Html":"<p>Hello</p>"}}]"#.into(),
            );
        }
        if path.contains("/grades/values/myGradeValues/") {
            return (
                Some("\"grades-v1\""),
                "application/json",
                r#"[{"GradeObjectName":"CW1","DisplayedGrade":"85 %","PointsNumerator":85.0,"PointsDenominator":100.0}]"#.into(),
            );
        }
        if path.contains("/dropbox/folders/") {
            return (
                None,
                "application/json",
                r#"[{"Id":501,"Name":"Coursework 1","DueDate":"2026-12-30T23:59:00Z","IsHidden":false}]"#.into(),
            );
        }
        if path.contains("/quizzes/") {
            return (
                None,
                "application/json",
                r#"{"Objects":[{"QuizId":701,"Name":"Quiz 1","DueDate":"2026-12-28T23:59:00Z","IsActive":true}]}"#.into(),
            );
        }
        if path.contains("/calendar/events/myEvents/") {
            return (
                None,
                "application/json",
                r#"{"PagingInfo":{"Bookmark":null,"HasMoreItems":false},"Objects":[{"CalendarEventId":901,"OrgUnitId":1,"Title":"Lecture 1","StartDateTime":"2026-12-20T10:00:00Z"}]}"#.into(),
            );
        }
        if path.contains("folders_list") {
            return (
                None,
                "text/html",
                r#"<html><body><a href="folder_submit_files.d2l?db=501&ou=1">Coursework 1</a><td>1 Submission, 1 File</td><td>85 / 100</td></body></html>"#.into(),
            );
        }
        if path.contains("/d2l/lp/auth/xsrf-tokens") {
            return (
                None,
                "application/json",
                r#"{"referrerToken":"tok-abc"}"#.into(),
            );
        }
        (None, "application/json", "{}".into())
    }

    fn bench_client(_origin: &str, cache: PathBuf) -> Client {
        let _ = std::fs::create_dir_all(cache.join("meta"));
        let _ = std::fs::create_dir_all(cache.join("resources"));
        Client {
            agent: network::shared_agent().clone(),
            cookie: "d2lSessionVal=bench; d2lSecureSessionVal=bench".into(),
            lp: "1.49".into(),
            le: "1.100".into(),
            cache,
            caches: Arc::new(Mutex::new(Default::default())),
        }
    }

    #[test]
    fn html_download_decodes_gzip_and_revalidates_without_ranges() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/topic.html", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for cached in [false, true] {
                let (mut stream, _) = listener.accept().unwrap();
                let headers = BufReader::new(&stream)
                    .lines()
                    .map(|line| line.unwrap().to_ascii_lowercase())
                    .take_while(|line| !line.is_empty())
                    .collect::<Vec<_>>();
                assert!(!headers.iter().any(|h| h.starts_with("range:")));
                assert!(
                    headers
                        .iter()
                        .any(|h| h.starts_with("accept-encoding:") && h.contains("gzip"))
                );
                if cached {
                    assert!(headers.iter().any(|h| h == "if-none-match: \"v1\""));
                    stream
                        .write_all(b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n")
                        .unwrap();
                } else {
                    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), Default::default());
                    encoder.write_all(b"<p>Lesson</p>").unwrap();
                    let body = encoder.finish().unwrap();
                    write!(stream, "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html\r\nETag: \"v1\"\r\nContent-Encoding: gzip\r\nContent-Length: {}\r\n\r\n", body.len()).unwrap();
                    stream.write_all(&body).unwrap();
                }
            }
        });
        let tmp = crate::cache::unique_temp_path(&std::env::temp_dir().join("rustzone-html"));
        let client = bench_client(&url, tmp.clone());
        let target = tmp.join("resources/topic.html");
        let mut tag = None;
        for _ in 0..2 {
            tag = client
                .transfer_file(
                    &url,
                    &target,
                    0o600,
                    true,
                    |_, _| {},
                    None,
                    false,
                    tag.as_deref(),
                )
                .unwrap();
            assert_eq!(tag.as_deref(), Some("\"v1\""));
            assert_eq!(std::fs::read(&target).unwrap(), b"<p>Lesson</p>");
        }
        server.join().unwrap();
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn transient_retry_preserves_range_and_validator() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            for status in ["503 Service Unavailable", "206 Partial Content"] {
                let (mut stream, _) = listener.accept().unwrap();
                let headers = BufReader::new(&stream)
                    .lines()
                    .map(|line| line.unwrap())
                    .take_while(|line| !line.is_empty())
                    .map(|line| line.to_ascii_lowercase())
                    .collect::<Vec<_>>();
                assert!(headers.iter().any(|line| line == "range: bytes=5-9"));
                assert!(headers.iter().any(|line| line == r#"if-range: "v1""#));
                write!(stream,"HTTP/1.1 {status}\r\nConnection: close\r\nRetry-After: 0\r\nContent-Range: bytes 5-9/10\r\nContent-Length: 5\r\n\r\nabcde").unwrap();
            }
        });
        let tmp = crate::cache::unique_temp_path(&std::env::temp_dir().join("rustzone-retry"));
        let client = bench_client(&url, tmp.clone());
        let (response, _) = client
            .file_request(&url, Some(("bytes=5-9", r#""v1""#)), None, &|| false)
            .unwrap();
        assert_eq!(response.status().as_u16(), 206);
        server.join().unwrap();
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    fn cancellable_preview_can_save_and_refresh_under_its_own_lock() {
        let server = MockServer::start(1, 5, 0);
        let tmp = std::env::temp_dir().join(format!("rustzone-preview-{}", std::process::id()));
        let client = bench_client(&server.origin, tmp.clone());
        let target = tmp.join("resources/preview.html");
        let gate = crate::api::lock_download_target(&target);
        let _permit = gate
            .acquire_with_progress(&|| false, &mut |_, _| {})
            .unwrap();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        for refresh in [false, true] {
            if refresh {
                std::fs::write(&target, "stale").unwrap();
            }
            client
                .transfer_file(
                    &format!("{}/folders_list", server.origin),
                    &target,
                    0o600,
                    true,
                    |_, _| {},
                    Some(&cancel),
                    false,
                    None,
                )
                .unwrap();
            assert!(
                std::fs::read_to_string(&target)
                    .unwrap()
                    .contains("Coursework 1")
            );
        }
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    #[ignore]
    fn net_bench_all() {
        // Realistic WAN: 40 ms RTT, every 5th range stalls 350 ms to exercise hedging
        let server = MockServer::start(40, 5, 350);
        let origin = server.origin.clone();
        let tmp = std::env::temp_dir().join(format!("rustzone-net-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        let client = bench_client(&origin, tmp.clone());

        eprintln!("\n========================================================");
        eprintln!("RustZone Full Network Benchmark (mock RTT = 40 ms)");
        eprintln!("========================================================");

        // 1. Course listing (2 pages, sequential pagination)
        reset_for_test();
        let t0 = Instant::now();
        // Use request_until directly against loopback origin
        let p1: serde_json::Value = client
            .json(&format!(
                "{origin}/d2l/api/lp/1.49/enrollments/myenrollments/?orgUnitTypeId=3"
            ))
            .unwrap();
        let p2: serde_json::Value = client
            .json(&format!(
                "{origin}/d2l/api/lp/1.49/enrollments/myenrollments/?orgUnitTypeId=3&bookmark=p2"
            ))
            .unwrap();
        let courses_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert!(
            p1["Items"].as_array().unwrap().len() == 8
                && p2["Items"].as_array().unwrap().len() == 8
        );
        eprintln!("[1] Enrollments (2 pages): {courses_ms:.1} ms");

        // 2. Cold vs Warm ETag/304 across 12 courses x 3 resources (36 requests, 8 background workers)
        let pool = crate::fetch::Pool::new(8);
        for pass in ["Cold 200", "Warm 304"] {
            reset_for_test();
            let t0 = Instant::now();
            let done = Arc::new((Mutex::new(0usize), std::sync::Condvar::new()));
            let total_jobs = 12 * 3;
            for cid in 1..=12u64 {
                for (name, route) in [
                    ("toc", "content/toc"),
                    ("news", "news/"),
                    ("grades", "grades/values/myGradeValues/"),
                ] {
                    let c = client.clone();
                    let orig = origin.clone();
                    let d = done.clone();
                    pool.submit(move || {
                        let file = c.cache.join("meta").join(format!("{name}-{cid}.json"));
                        let url = format!("{orig}/d2l/api/le/1.100/{cid}/{route}");
                        let _ = crate::cache::revalidate::<serde_json::Value>(&file, &url, |tag| {
                            let mut resp = c.request(&url, tag)?;
                            if resp.status().as_u16() == 304 {
                                return Ok(None);
                            }
                            let etag = resp
                                .headers()
                                .get("etag")
                                .and_then(|v| v.to_str().ok())
                                .map(str::to_owned);
                            Ok(Some((resp.body_mut().read_json()?, etag)))
                        });
                        let mut g = d.0.lock().unwrap_or_else(|e| e.into_inner());
                        *g += 1;
                        if *g == total_jobs {
                            d.1.notify_one();
                        }
                    });
                }
            }
            let mut g = done.0.lock().unwrap_or_else(|e| e.into_inner());
            while *g < total_jobs {
                g = done.1.wait(g).unwrap();
            }
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let (evs, _, _, _, _) = snapshot_for_test();
            let hits = evs.iter().filter(|e| e.status == 304).count();
            eprintln!(
                "[2] 12-course metadata ({pass}, 8 workers): {ms:.1} ms ({} reqs, {hits} 304s)",
                evs.len()
            );
        }

        // 3. Ranged download 1 MiB & 4 MiB (with slow-tail 350 ms injection!)
        for (label, path, expected_len) in [
            ("1 MiB ranged (hedged)", "/bench/file-1m", 1024 * 1024u64),
            (
                "4 MiB ranged (hedged)",
                "/bench/file-4m",
                4 * 1024 * 1024u64,
            ),
            (
                "1 MiB whole fallback",
                "/bench/file-1m?no-range=1",
                1024 * 1024u64,
            ),
        ] {
            reset_for_test();
            server.cfg.range_hits.store(0, Ordering::Relaxed);
            let target = tmp.join(format!("dl-{}.bin", label.replace(' ', "_")));
            let t0 = Instant::now();
            client
                .download_url_to_with_progress(
                    &format!("{origin}{path}"),
                    &target,
                    0o600,
                    false,
                    |_, _| {},
                )
                .unwrap();
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            let sz = std::fs::metadata(&target).unwrap().len();
            assert_eq!(sz, expected_len);
            let mib_s = (sz as f64 / (1024.0 * 1024.0)) / (ms / 1000.0);
            let (evs, _, _, _, bytes) = snapshot_for_test();
            eprintln!(
                "[3] {label:<24}: {ms:>6.1} ms | {mib_s:>5.2} MiB/s | {} reqs | {:.1} KiB rx",
                evs.len(),
                bytes as f64 / 1024.0
            );
        }

        // 4. Prefetch cancellation latency
        let cancel = Arc::new(AtomicBool::new(false));
        let cancel_bg = cancel.clone();
        let c_bg = client.clone();
        let orig_bg = origin.clone();
        let target = tmp.join("cancel-test.bin");
        let h = std::thread::spawn(move || {
            let _ = c_bg.transfer_file(
                &format!("{orig_bg}/bench/file-4m"),
                &target,
                0o600,
                false,
                |_, _| {},
                Some(&cancel_bg),
                true,
                None,
            );
        });
        std::thread::sleep(Duration::from_millis(60));
        let tc = Instant::now();
        cancel.store(true, Ordering::Release);
        let _ = h.join();
        eprintln!(
            "[4] Prefetch cancellation latency: {:.1} ms",
            tc.elapsed().as_secs_f64() * 1000.0
        );

        // 5. Connection reuse summary
        let reqs = server.cfg.requests_served.load(Ordering::Relaxed);
        let conns = server.cfg.connections_accepted.load(Ordering::Relaxed);
        eprintln!(
            "[5] Server totals: {reqs} HTTP requests over {conns} TCP connections ({:.1} req/conn)",
            reqs as f64 / conns.max(1) as f64
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// A poor connection between the client and one file.
    #[derive(Clone, Copy, Default)]
    struct Link {
        rtt_ms: u64,
        /// What opening a connection costs, and how many are open already.
        handshake_ms: u64,
        open: usize,
        /// Size of the file.
        mib: usize,
        seed: u64,
        /// Added to each answer, up to this much.
        jitter_ms: u64,
        /// Bytes per second for all connections together, and for each one.
        shared: Option<f64>,
        each: Option<f64>,
        /// Every nth range request says nothing for `stall_ms`.
        stall_every: usize,
        stall_ms: u64,
        /// Out of a hundred requests, how many break off halfway or answer 503.
        drops: u64,
        busy: u64,
    }

    /// Sends at a fixed rate. Connections that share it wait for each other.
    struct Pace(Mutex<Instant>);
    impl Pace {
        fn wait(&self, bytes: usize, rate: f64) {
            let until = {
                let mut free = self.0.lock().unwrap();
                *free = (*free).max(Instant::now()) + Duration::from_secs_f64(bytes as f64 / rate);
                *free
            };
            std::thread::sleep(until.saturating_duration_since(Instant::now()));
        }
    }

    #[derive(Default)]
    struct Traffic {
        requests: AtomicUsize,
        connections: AtomicUsize,
        body: AtomicUsize,
        stop: AtomicBool,
    }

    fn poor_server(link: Link, file: Arc<Vec<u8>>) -> (String, Arc<Traffic>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/file", listener.local_addr().unwrap());
        let traffic = Arc::new(Traffic::default());
        let seen = traffic.clone();
        std::thread::spawn(move || {
            let shared = Arc::new(Pace(Mutex::new(Instant::now())));
            for stream in listener.incoming() {
                if seen.stop.load(Ordering::Relaxed) {
                    return;
                }
                let (seen, file, shared) = (seen.clone(), file.clone(), shared.clone());
                let number = seen.connections.fetch_add(1, Ordering::Relaxed);
                std::thread::spawn(move || {
                    let _ = poor_connection(stream.unwrap(), link, number, &file, &seen, &shared);
                });
            }
        });
        (url, traffic)
    }

    fn poor_connection(
        mut stream: std::net::TcpStream,
        link: Link,
        number: usize,
        file: &[u8],
        seen: &Traffic,
        shared: &Pace,
    ) -> std::io::Result<()> {
        let _ = stream.set_nodelay(true);
        let own = Pace(Mutex::new(Instant::now()));
        let mut reader = BufReader::new(stream.try_clone()?);
        if number >= link.open {
            std::thread::sleep(Duration::from_millis(link.handshake_ms));
        }
        loop {
            let mut range = None;
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line)? == 0 {
                    return Ok(());
                }
                let line = line.trim().to_ascii_lowercase();
                if line.is_empty() {
                    break;
                }
                if let Some((a, b)) = line
                    .strip_prefix("range: bytes=")
                    .and_then(|r| r.split_once('-'))
                {
                    range = Some((a.parse().unwrap(), b.parse().unwrap()));
                }
            }
            let hit = seen.requests.fetch_add(1, Ordering::Relaxed) + 1;
            // The same dice every run.
            let dice = (hit as u64 + link.seed * 1000).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 33;
            std::thread::sleep(Duration::from_millis(
                link.rtt_ms + dice % (link.jitter_ms + 1),
            ));
            if link.stall_every > 0 && (hit + link.seed as usize).is_multiple_of(link.stall_every) {
                std::thread::sleep(Duration::from_millis(link.stall_ms));
            }
            let roll = dice / 1000 % 100;
            if roll < link.busy {
                stream.write_all(
                    b"HTTP/1.1 503 Busy\r\nRetry-After: 0\r\nContent-Length: 0\r\n\r\n",
                )?;
                continue;
            }
            let (start, last): (usize, usize) = range.unwrap_or((0, file.len() - 1));
            let last = last.min(file.len() - 1);
            let mut data = &file[start..=last];
            write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nETag: \"v1\"\r\nContent-Range: bytes {start}-{last}/{}\r\nContent-Length: {}\r\n\r\n",
                file.len(),
                data.len()
            )?;
            let broken = roll < link.busy + link.drops;
            if broken {
                data = &data[..data.len() / 2];
            }
            for chunk in data.chunks(4096) {
                if let Some(rate) = link.each {
                    own.wait(chunk.len(), rate);
                }
                if let Some(rate) = link.shared {
                    shared.wait(chunk.len(), rate);
                }
                stream.write_all(chunk)?;
                seen.body.fetch_add(chunk.len(), Ordering::Relaxed);
            }
            if broken {
                return stream.shutdown(std::net::Shutdown::Both);
            }
        }
    }

    /// Set RUSTZONE_DOWNLOAD_DEBUG to see the number of hedges as well. RUSTZONE_LINK picks
    /// scenarios by name, and RUSTZONE_LINK_SEED other dice. Downloads share worker pools, so
    /// run several at once as separate processes only.
    #[test]
    #[ignore]
    fn bad_internet_bench() {
        const KIB: f64 = 1024.0;
        let only = std::env::var("RUSTZONE_LINK").unwrap_or_default();
        let seed = std::env::var("RUSTZONE_LINK_SEED").map_or(0, |s| s.parse().unwrap());
        let slow = Link {
            rtt_ms: 300,
            handshake_ms: 300,
            jitter_ms: 150,
            seed,
            shared: Some(512.0 * KIB),
            ..Link::default()
        };
        let stalls = Link {
            rtt_ms: 100,
            handshake_ms: 100,
            seed,
            stall_every: 3,
            stall_ms: 3000,
            ..Link::default()
        };
        for (name, link) in [
            ("jitter, 512 KiB/s shared", slow),
            (
                "jitter, 512 KiB/s, warm",
                Link {
                    handshake_ms: 0,
                    ..slow
                },
            ),
            // What LearningZone looks like after warm_download_pool.
            (
                "4 of 10 connections open",
                Link {
                    rtt_ms: 300,
                    handshake_ms: 600,
                    open: 4,
                    mib: 4,
                    jitter_ms: 60,
                    seed,
                    shared: Some(2560.0 * KIB),
                    ..Link::default()
                },
            ),
            (
                "jitter, 128 KiB/s shared",
                Link {
                    shared: Some(128.0 * KIB),
                    ..slow
                },
            ),
            (
                "150 KiB/s per connection",
                Link {
                    rtt_ms: 250,
                    handshake_ms: 250,
                    seed,
                    each: Some(150.0 * KIB),
                    ..Link::default()
                },
            ),
            (
                "20% drops, 15% busy",
                Link {
                    rtt_ms: 150,
                    handshake_ms: 150,
                    seed,
                    drops: 20,
                    busy: 15,
                    ..Link::default()
                },
            ),
            ("every 3rd stalls 3 s", stalls),
            (
                "every 5th stalls 3 s",
                Link {
                    stall_every: 5,
                    ..stalls
                },
            ),
        ] {
            if name.contains(&only) {
                let size = link.mib.max(2) * 1024 * 1024;
                let file: Arc<Vec<u8>> = Arc::new((0..size).map(|i| (i % 251) as u8).collect());
                let (url, traffic) = poor_server(link, file.clone());
                let tmp =
                    crate::cache::unique_temp_path(&std::env::temp_dir().join("rustzone-poor"));
                let client = bench_client(&url, tmp.clone());
                let target = tmp.join("resources/file");
                let began = Instant::now();
                client
                    .download_url_to_with_progress(&url, &target, 0o600, false, |_, _| {})
                    .unwrap();
                let took = began.elapsed().as_secs_f64();
                assert!(std::fs::read(&target).unwrap() == *file);
                // Duplicates still on their way count too.
                std::thread::sleep(Duration::from_millis(500));
                traffic.stop.store(true, Ordering::Relaxed);
                let _ = std::net::TcpStream::connect(&url[7..url.len() - 5]);
                eprintln!(
                    "{name:<25} {took:>6.2} s | {:>3} requests, {:>2} connections | {:>+6.1}% sent",
                    traffic.requests.load(Ordering::Relaxed),
                    traffic.connections.load(Ordering::Relaxed) - 1,
                    (traffic.body.load(Ordering::Relaxed) as f64 / file.len() as f64 - 1.0) * 100.0
                );
                std::fs::remove_dir_all(tmp).unwrap();
            }
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn seeking_in_a_video_drops_what_was_being_prefetched() {
        const MIB: usize = 1024 * 1024;
        let file: Arc<Vec<u8>> = Arc::new((0..4 * MIB).map(|i| (i % 251) as u8).collect());
        let link = Link {
            each: Some(2.0 * MIB as f64),
            ..Link::default()
        };
        let (url, traffic) = poor_server(link, file.clone());
        let tmp = crate::cache::unique_temp_path(&std::env::temp_dir().join("rustzone-video"));
        let client = bench_client(&url, tmp.clone());
        let mut video = crate::api::video::Stream::open(&client, url, None).unwrap();
        let mut buf = [0; 100];
        // Playing from the start fetches the second part ahead of time.
        assert_eq!(video.read_at(0, &mut buf).unwrap(), 100);
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(video.read_at(3 * MIB as u64, &mut buf).unwrap(), 100);
        assert_eq!(buf, file[3 * MIB..3 * MIB + 100]);
        std::thread::sleep(Duration::from_millis(200));
        // The first and last parts, and only the beginning of the second one.
        let sent = traffic.body.load(Ordering::Relaxed);
        assert!(sent < 5 * MIB / 2, "{sent}");
        assert_eq!(traffic.requests.load(Ordering::Relaxed), 3);
        std::fs::remove_dir_all(tmp).unwrap();
    }

    #[test]
    #[ignore]
    fn live_learningzone_bench() {
        let cookie = crate::cache::default_cookie_path();
        if !cookie.is_file() {
            eprintln!("Skipping live benchmark: no cookie file found");
            return;
        }
        reset_for_test();
        let tmp = std::env::temp_dir().join(format!("rustzone-live-bench-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("meta")).unwrap();
        std::fs::create_dir_all(tmp.join("resources")).unwrap();

        let t_all = Instant::now();
        let mut client = Client::connect(&cookie).expect("connect");
        client.cache = tmp.clone();
        let t_connect = t_all.elapsed().as_secs_f64() * 1000.0;

        let t_start = Instant::now();
        client.warm_connections();
        let (uid, courses) = std::thread::scope(|s| {
            let u = s.spawn(|| client.whoami_user_id());
            let c = client.courses().expect("courses");
            (u.join().unwrap_or(None), c)
        });
        let t_courses = t_start.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "\n=== Live LearningZone Benchmark (HTTP/2 APIs + Smart DNS) ===\nconnect: {t_connect:.1} ms | whoami+courses ({} courses, uid_ok={}): {t_courses:.1} ms",
            courses.len(),
            uid.is_some()
        );

        let sample: Vec<_> = courses.into_iter().take(4).collect();
        let ids: Vec<u64> = sample.iter().map(|c| c.id).collect();
        let batch = Arc::new(crate::api::CalendarBatch::new(ids));

        // 1. Cold parallel refresh across 4 courses (toc, news, grades, deadlines, activity)
        let t_refresh = Instant::now();
        std::thread::scope(|s| {
            for c in &sample {
                let c_id = c.id;
                let cl = client.clone();
                let b = batch.clone();
                s.spawn(move || {
                    let _ = cl.toc(c_id);
                });
                let cl = client.clone();
                s.spawn(move || {
                    let _ = cl.news(c_id);
                });
                let cl = client.clone();
                s.spawn(move || {
                    let _ = cl.grades(c_id);
                });
                let cl = client.clone();
                s.spawn(move || {
                    let _ = cl.progressive_deadlines(
                        c_id,
                        Some(&b),
                        &std::collections::HashSet::new(),
                        |_| {},
                    );
                });
                let cl = client.clone();
                s.spawn(move || {
                    let _ = cl.activity_feed(c_id, |_| {});
                });
            }
        });
        let refresh_ms = t_refresh.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "4-course full parallel refresh (toc+news+grades+deadlines+activity): {refresh_ms:.1} ms"
        );

        // 2. Direct apples-to-apples 12-request burst: HTTP/1.1 (fresh ureq) vs HTTP/2 (shared reqwest)
        let url = format!("{}/d2l/api/versions/", crate::instance::origin());
        let t_h1 = Instant::now();
        let fresh_agent = network::agent();
        std::thread::scope(|s| {
            for _ in 0..12 {
                let a = fresh_agent.clone();
                let u = url.clone();
                s.spawn(move || {
                    let _ = a.get(&u).call().map(|mut r| r.body_mut().read_to_string());
                });
            }
        });
        let h1_ms = t_h1.elapsed().as_secs_f64() * 1000.0;

        let t_h2 = Instant::now();
        let h2 = network::shared_h2_client();
        std::thread::scope(|s| {
            for _ in 0..12 {
                let u = url.clone();
                s.spawn(move || {
                    let _ = h2.get(&u).send().and_then(|r| r.text());
                });
            }
        });
        let h2_ms = t_h2.elapsed().as_secs_f64() * 1000.0;
        eprintln!(
            "12-request parallel burst (/d2l/api/versions/): HTTP/1.1 (ureq) = {h1_ms:.1} ms vs HTTP/2 (warm multiplexed) = {h2_ms:.1} ms ({:.2}x faster)",
            h1_ms / h2_ms.max(1.0)
        );

        print_summary();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}

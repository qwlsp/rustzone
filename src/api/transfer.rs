use super::*;
use std::io::{Seek, SeekFrom};
use std::sync::mpsc;
use std::time::Instant;
use ureq::{Body, http::Response};

pub(super) const LIMIT: u64 = 512 * 1024 * 1024;

const MIB: u64 = 1024 * 1024;

pub(super) fn diagnostics() -> bool {
    std::env::var_os("RUSTZONE_DOWNLOAD_DEBUG").is_some()
}

fn streams(size: u64) -> u64 {
    match size / MIB {
        0..=1 => 1,
        2..=7 => 2,
        _ => 4,
    }
}

// The original stream takes chunks from the front. Range workers take them
// from the back, leaving a contiguous prefix for a single-stream fallback.
fn parallel(
    reader: &mut impl Read,
    file: &mut fs::File,
    temp: &Path,
    size: u64,
    tag: &str,
    fetch: &(impl Fn(&str, &str) -> Result<Response<Body>> + Sync),
    mut update: impl FnMut(u64),
) -> Result<u64> {
    let count = streams(size);
    let chunks = count.max(size.div_ceil(4 * MIB));
    let queue = Mutex::new(1..chunks - (count - 1));
    let mut prefix = 0;
    file.set_len(size)?;
    std::thread::scope(|scope| -> Result<u64> {
        let (tx, rx) = mpsc::channel();
        let mut workers = Vec::new();
        for worker in 1..count {
            let tx = tx.clone();
            let queue = &queue;
            workers.push(scope.spawn(move || -> Result<()> {
                let mut out = fs::OpenOptions::new().write(true).open(temp)?;
                let mut buf = vec![0; 256 * 1024];
                let mut first = Some(chunks - worker);
                loop {
                    let next = first.take().or_else(|| queue.lock().unwrap().next_back());
                    let Some(i) = next else { return Ok(()) };
                    let mut start = size * i / chunks;
                    let end = size * (i + 1) / chunks;
                    out.seek(SeekFrom::Start(start))?;
                    for attempt in 0..2 {
                        let range = format!("{start}-{}", end - 1);
                        let mut part = fetch(&format!("bytes={range}"), tag)?;
                        let headers = part.headers();
                        if part.status() != 206
                            || !headers
                                .get("content-range")
                                .is_some_and(|v| v == format!("bytes {range}/{size}").as_str())
                            || !headers.get("etag").is_some_and(|v| v == tag)
                            || headers.contains_key("content-encoding")
                        {
                            *queue.lock().unwrap() = 0..0;
                            bail!("Unexpected file range");
                        }
                        let mut body = part.body_mut().as_reader();
                        let result = copy_exact(&mut body, &mut out, end - start, &mut buf, |n| {
                            start += n;
                            let _ = tx.send(n);
                        });
                        if result.is_ok() {
                            // Consume the terminating chunk so ureq can reuse the connection.
                            ensure!(body.read(&mut [0])? == 0, "Excess range data");
                            break;
                        }
                        if attempt == 1 {
                            result?;
                        }
                        if diagnostics() {
                            eprintln!("Retrying incomplete download range");
                        }
                        out.seek(SeekFrom::Start(start))?;
                    }
                }
            }));
        }
        drop(tx);
        let mut done = 0;
        let mut buf = vec![0; 256 * 1024];
        let mut i = 0;
        loop {
            let end = size * (i + 1) / chunks;
            copy_exact(&mut *reader, file, end - prefix, &mut buf, |n| {
                prefix += n;
                done += n + rx.try_iter().sum::<u64>();
                update(done);
            })?;
            let Some(next) = queue.lock().unwrap().next() else {
                break;
            };
            i = next;
        }
        for n in rx {
            done += n;
            update(done);
        }
        let mut complete = true;
        for worker in workers {
            complete &= matches!(worker.join(), Ok(Ok(())));
        }
        if diagnostics() {
            eprintln!(
                "Download streams={count}, chunks={chunks}, fallback={}",
                !complete
            );
        }
        Ok(if complete { size } else { prefix })
    })
}

fn validator(response: &Response<Body>, size: u64) -> Option<&str> {
    let headers = response.headers();
    if streams(size) == 1
        || headers.contains_key("content-encoding")
        || !headers
            .get("accept-ranges")?
            .to_str()
            .ok()?
            .eq_ignore_ascii_case("bytes")
    {
        return None;
    }
    let tag = headers.get("etag")?.to_str().ok()?;
    (tag.starts_with('"') && tag.ends_with('"')).then_some(tag)
}

fn copy_exact(
    mut reader: impl Read,
    file: &mut fs::File,
    mut left: u64,
    buf: &mut [u8],
    mut report: impl FnMut(u64),
) -> Result<()> {
    while left > 0 {
        let n = left.min(buf.len() as u64) as usize;
        reader.read_exact(&mut buf[..n])?;
        file.write_all(&buf[..n])?;
        report(n as u64);
        left -= n as u64;
    }
    Ok(())
}

pub(super) fn save(
    response: &mut Response<Body>,
    total: Option<u64>,
    file: &mut fs::File,
    temp: &Path,
    fetch: impl Fn(&str, &str) -> Result<Response<Body>> + Sync,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let size = total.unwrap_or_default();
    let tag = validator(response, size).map(str::to_owned);
    let started = Instant::now();
    if diagnostics() {
        let headers = response.headers();
        eprintln!(
            "Download size={total:?}, ranges={:?}, strong_etag={}, encoded={}, parallel={}",
            headers.get("accept-ranges"),
            headers
                .get("etag")
                .is_some_and(|v| v.as_bytes().starts_with(b"\"")),
            headers.contains_key("content-encoding"),
            tag.is_some()
        );
    }
    let mut reader = response.body_mut().as_reader();
    let mut emitted = 0;
    let mut last = Instant::now();
    let mut update = |done| {
        if done > emitted && last.elapsed() >= Duration::from_millis(45) {
            progress(done, total);
            emitted = done;
            last = Instant::now();
        }
    };
    let mut downloaded = 0;
    if let Some(tag) = tag.as_deref() {
        downloaded = parallel(&mut reader, file, temp, size, tag, &fetch, &mut update)?;
    }
    if let Some(size) = total {
        if downloaded < size {
            copy_exact(
                reader,
                file,
                size - downloaded,
                &mut vec![0; 256 * 1024],
                |n| {
                    downloaded += n;
                    update(downloaded);
                },
            )?;
        }
    } else {
        let mut buf = vec![0; 256 * 1024];
        loop {
            let n = reader.read(&mut buf)?;
            if n == 0 {
                break;
            }
            downloaded += n as u64;
            ensure!(
                downloaded <= LIMIT,
                "This file exceeds the 512 MB download limit. Open it in LearningZone instead."
            );
            file.write_all(&buf[..n])?;
            update(downloaded);
        }
    }
    if diagnostics() {
        eprintln!("Download body took {:?}", started.elapsed());
    }
    progress(downloaded, Some(downloaded));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn stream_count_and_version_requirements() {
        assert_eq!(streams(MIB), 1);
        assert_eq!(streams(2 * MIB), 2);
        assert_eq!(streams(100 * MIB), 4);
        let response = Response::builder()
            .header("etag", r#"W/"v1""#)
            .header("accept-ranges", "bytes")
            .body(Body::builder().data(vec![]))
            .unwrap();
        assert_eq!(validator(&response, 100 * MIB), None);
    }

    #[test]
    fn dynamic_chunks_cover_uneven_file() {
        let size = 17 * MIB + 11;
        let path = crate::cache::unique_temp_path(&std::env::temp_dir().join("chunks"));
        let mut response = Response::builder()
            .header("etag", r#""v1""#)
            .header("accept-ranges", "bytes")
            .body(Body::builder().reader(std::io::repeat(1).take(size)))
            .unwrap();
        let calls = AtomicUsize::new(0);
        save(
            &mut response,
            Some(size),
            &mut fs::File::create(&path).unwrap(),
            &path,
            |range, _| {
                calls.fetch_add(1, Ordering::Relaxed);
                let range = range.strip_prefix("bytes=").unwrap();
                let (a, b) = range.split_once('-').unwrap();
                let len = b.parse::<u64>()? - a.parse::<u64>()? + 1;
                assert!(len <= 4 * MIB);
                Ok(Response::builder()
                    .status(206)
                    .header("etag", r#""v1""#)
                    .header("content-range", format!("bytes {range}/{size}"))
                    .body(Body::builder().reader(std::io::repeat(1).take(len)))?)
            },
            |_, _| {},
        )
        .unwrap();
        assert!((3..=4).contains(&calls.load(Ordering::Relaxed)));
        assert!(fs::read(&path).unwrap().iter().all(|&b| b == 1));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn parallel_and_fallback_preserve_file() {
        let data: Vec<u8> = (0..8 * 1024 * 1024 + 13).map(|i| (i % 251) as u8).collect();
        for mode in ["single", "parallel", "ignored", "changed", "short", "retry"] {
            let body = |bytes: &[u8]| Body::builder().data(bytes.to_vec());
            let mut response = Response::builder()
                .header("etag", "\"v1\"")
                .header(
                    "accept-ranges",
                    if mode == "single" { "none" } else { "bytes" },
                )
                .body(body(if matches!(mode, "parallel" | "retry") {
                    &data[..data.len() / 4]
                } else {
                    &data
                }))
                .unwrap();
            let path = crate::cache::unique_temp_path(&std::env::temp_dir().join("transfer"));
            let calls = AtomicUsize::new(0);
            let mut last = 0;
            save(
                &mut response,
                Some(data.len() as u64),
                &mut fs::File::create(&path).unwrap(),
                &path,
                |range, tag| {
                    let call = calls.fetch_add(1, Ordering::Relaxed);
                    assert_eq!(tag, "\"v1\"");
                    let range = range.strip_prefix("bytes=").unwrap();
                    let (a, b) = range.split_once('-').unwrap();
                    let bytes = &data[a.parse::<usize>()?..=b.parse::<usize>()?];
                    Ok(Response::builder()
                        .status(if mode == "ignored" { 200 } else { 206 })
                        .header("content-range", format!("bytes {range}/{}", data.len()))
                        .header("etag", if mode == "changed" { "\"v2\"" } else { tag })
                        .body(if mode == "retry" && call == 0 {
                            body(&bytes[..256 * 1024])
                        } else if matches!(mode, "parallel" | "retry") {
                            body(bytes)
                        } else if mode == "short" {
                            Body::builder().data(vec![0; 65536])
                        } else {
                            Body::builder().data(vec![0; bytes.len()])
                        })?)
                },
                |done, _| {
                    assert!(done >= last);
                    last = done;
                },
            )
            .unwrap();
            assert_eq!(last as usize, data.len());
            assert_eq!(
                calls.load(Ordering::Relaxed),
                if mode == "single" {
                    0
                } else if mode == "retry" {
                    4
                } else if mode == "short" {
                    6
                } else {
                    3
                }
            );
            assert!(fs::read(&path).unwrap() == data);
            fs::remove_file(path).unwrap();
        }
    }
}

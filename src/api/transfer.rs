use super::*;
use std::time::Instant;
use ureq::{Body, http::Response};

pub(super) const LIMIT: u64 = 512 * 1024 * 1024;

pub(super) fn diagnostics() -> bool {
    std::env::var_os("RUSTZONE_DOWNLOAD_DEBUG").is_some()
}

/// Stream an ordinary 200 response, including servers without byte ranges or
/// strong validators. Consume the body through EOF for connection reuse.
pub(super) fn save_whole(
    response: &mut Response<Body>,
    total: Option<u64>,
    file: &mut impl Write,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<()> {
    let _span = crate::prof_span!("net::save_whole");
    let mut reader = response.body_mut().as_reader();
    let mut buf = vec![0; 256 * 1024];
    let mut last = Instant::now();
    let mut done = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        done += n as u64;
        ensure!(
            done <= total.unwrap_or(LIMIT).min(LIMIT),
            "File exceeds expected size"
        );
        file.write_all(&buf[..n])?;
        if last.elapsed() >= Duration::from_millis(45) {
            progress(done, total);
            last = Instant::now();
        }
    }
    ensure!(total.is_none_or(|size| size == done), "Incomplete file");
    bench::record_bytes_in(done);
    progress(done, Some(done));
    Ok(())
}

#[test]
fn full_transfer_checks_declared_length() {
    for total in [None, Some(2), Some(3), Some(4)] {
        let mut response = Response::new(Body::builder().data(b"abc".to_vec()));
        let mut out = vec![];
        let ok = save_whole(&mut response, total, &mut out, |_, _| {}).is_ok();
        assert_eq!(ok, total.is_none() || total == Some(3));
        if ok {
            assert_eq!(out, b"abc");
        }
    }
}

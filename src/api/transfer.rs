use super::*;
use std::time::Instant;
use ureq::{Body, http::Response};

pub(super) const LIMIT: u64 = 512 * 1024 * 1024;

pub(super) fn diagnostics() -> bool {
    std::env::var_os("RUSTZONE_DOWNLOAD_DEBUG").is_some()
}

/// Streams a response that cannot be split into ranges. The socket is read on another
/// thread, so cancelling takes effect even while the server is silent.
pub(super) fn save_whole(
    response: Response<Body>,
    total: Option<u64>,
    file: &mut impl Write,
    mut progress: impl FnMut(u64, Option<u64>),
    cancelled: &dyn Fn() -> bool,
) -> Result<()> {
    let _span = crate::prof_span!("net::save_whole");
    static POOL: OnceLock<crate::fetch::Pool> = OnceLock::new();
    let (tx, rx) = std::sync::mpsc::sync_channel::<std::io::Result<(Vec<u8>, usize)>>(4);
    // Written buffers go back to the reader.
    let (used, spare) = std::sync::mpsc::channel::<Vec<u8>>();
    POOL.get_or_init(|| crate::fetch::Pool::io(16))
        .submit(move || {
            let mut reader = response.into_body().into_reader();
            loop {
                let mut buf = spare.try_recv().unwrap_or_else(|_| vec![0; 64 * 1024]);
                let read = reader.read(&mut buf).map(|n| (buf, n));
                let last = !matches!(&read, Ok((_, n)) if *n > 0);
                if tx.send(read).is_err() || last {
                    return;
                }
            }
        });
    let mut last = Instant::now();
    let mut done = 0;
    loop {
        ensure!(!cancelled(), "Download cancelled");
        let (buf, n) = match rx.recv_timeout(Duration::from_millis(30)) {
            Ok(read) => read?,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => continue,
            Err(_) => bail!("Download worker stopped"),
        };
        if n == 0 {
            break;
        }
        done += n as u64;
        ensure!(
            done <= total.unwrap_or(LIMIT).min(LIMIT),
            "File exceeds expected size"
        );
        file.write_all(&buf[..n])?;
        let _ = used.send(buf);
        if last.elapsed() >= Duration::from_millis(16) {
            progress(done, total);
            last = Instant::now();
        }
    }
    if total.is_some_and(|size| size != done) {
        return Err(
            std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "Incomplete file").into(),
        );
    }
    bench::record_bytes_in(done);
    progress(done, Some(done));
    Ok(())
}

#[test]
fn full_transfer_checks_declared_length() {
    for total in [None, Some(2), Some(3), Some(4)] {
        let response = Response::new(Body::builder().data(b"abc".to_vec()));
        let mut out = vec![];
        let ok = save_whole(response, total, &mut out, |_, _| {}, &|| false).is_ok();
        assert_eq!(ok, total.is_none() || total == Some(3));
        if ok {
            assert_eq!(out, b"abc");
        }
    }
}

//! Minimal streaming USTAR/PAX/GNU tar reader replacing the `tar` crate.

use std::fs;
use std::io::{self, ErrorKind, Read};
use std::path::{Component, Path, PathBuf};

const BLOCK: usize = 512;

pub struct Archive<R: Read> {
    reader: R,
    pending_skip: u64,
    headers_left: usize,
    bytes_left: u64,
    global_pax_path: Option<String>,
    global_pax_size: Option<u64>,
}

pub struct Entry<'a, R: Read> {
    archive: &'a mut Archive<R>,
    path: PathBuf,
    size: u64,
    remaining: u64,
    typeflag: u8,
}

impl<R: Read> Archive<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader,
            pending_skip: 0,
            headers_left: 16384,
            bytes_left: 1024 * 1024 * 1024,
            global_pax_path: None,
            global_pax_size: None,
        }
    }

    pub fn next_entry(&mut self) -> io::Result<Option<Entry<'_, R>>> {
        self.skip_pending()?;
        let mut next_long_name: Option<String> = None;
        let mut next_pax_path: Option<String> = None;
        let mut next_pax_size: Option<u64> = None;

        loop {
            let Some(header) = read_block(&mut self.reader)? else {
                return Ok(None);
            };
            if header.iter().all(|&b| b == 0) {
                return Ok(None);
            }
            verify_checksum(&header)?;
            self.headers_left = self
                .headers_left
                .checked_sub(1)
                .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "Too many tar headers"))?;
            let raw_size = parse_size(&header[124..136])?;
            let typeflag = header[156];
            if raw_size > 1024 * 1024 * 1024 {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "Oversized tar entry",
                ));
            }
            if matches!(typeflag, b'L' | b'K' | b'x' | b'g') {
                self.charge(raw_size)?;
            }
            let padded = pad_to_block(raw_size);

            match typeflag {
                b'L' => {
                    let data = read_exact_vec(&mut self.reader, raw_size, 1024 * 1024)?;
                    skip_exact(&mut self.reader, padded - raw_size)?;
                    let trimmed = data.split(|&b| b == 0).next().unwrap_or(&data);
                    next_long_name = Some(String::from_utf8_lossy(trimmed).into_owned());
                }
                b'K' => {
                    // GNU long linkname — not needed for regular file extraction.
                    skip_exact(&mut self.reader, padded)?;
                }
                b'x' | b'g' => {
                    let data = read_exact_vec(&mut self.reader, raw_size, 1024 * 1024)?;
                    skip_exact(&mut self.reader, padded - raw_size)?;
                    let (pax_path, pax_size) = parse_pax(&data);
                    if typeflag == b'g' {
                        if pax_path.is_some() {
                            self.global_pax_path = pax_path;
                        }
                        if pax_size.is_some() {
                            self.global_pax_size = pax_size;
                        }
                    } else {
                        if pax_path.is_some() {
                            next_pax_path = pax_path;
                        }
                        if pax_size.is_some() {
                            next_pax_size = pax_size;
                        }
                    }
                }
                _ => {
                    let path_str = next_pax_path
                        .take()
                        .or_else(|| next_long_name.take())
                        .or_else(|| self.global_pax_path.clone())
                        .unwrap_or_else(|| parse_ustar_path(&header));
                    let size = next_pax_size
                        .take()
                        .or(self.global_pax_size)
                        .unwrap_or(raw_size);
                    self.charge(size)?;
                    let entry_padded = pad_to_block(size);
                    self.pending_skip = entry_padded;
                    return Ok(Some(Entry {
                        archive: self,
                        path: PathBuf::from(path_str),
                        size,
                        remaining: size,
                        typeflag,
                    }));
                }
            }
        }
    }

    pub fn unpack<P: AsRef<Path>>(&mut self, dst: P) -> io::Result<()> {
        let dst = dst.as_ref();
        fs::create_dir_all(dst)?;
        while let Some(mut entry) = self.next_entry()? {
            let rel = sanitize_path(entry.path())?;
            if rel.as_os_str().is_empty() {
                continue;
            }
            let mut target = dst.to_owned();
            for component in rel.components() {
                target.push(component);
                if target.is_symlink() {
                    return Err(io::Error::new(
                        ErrorKind::InvalidData,
                        "Symlink in extraction path",
                    ));
                }
            }
            if entry.is_dir() {
                fs::create_dir_all(&target)?;
            } else if entry.is_file() {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                let mut out = fs::File::create_new(&target)?;
                io::copy(&mut entry, &mut out)?;
                if entry.remaining != 0 {
                    return Err(io::ErrorKind::UnexpectedEof.into());
                }
            }
        }
        Ok(())
    }

    fn charge(&mut self, size: u64) -> io::Result<()> {
        self.bytes_left = self.bytes_left.checked_sub(size).ok_or_else(|| {
            io::Error::new(ErrorKind::InvalidData, "Tar expansion limit exceeded")
        })?;
        Ok(())
    }

    fn skip_pending(&mut self) -> io::Result<()> {
        if self.pending_skip > 0 {
            let n = self.pending_skip;
            self.pending_skip = 0;
            skip_exact(&mut self.reader, n)?;
        }
        Ok(())
    }
}

impl<R: Read> Entry<'_, R> {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn is_dir(&self) -> bool {
        self.typeflag == b'5' || (self.typeflag == 0 && self.path.to_string_lossy().ends_with('/'))
    }

    pub fn is_file(&self) -> bool {
        matches!(self.typeflag, 0 | b'0' | b'7') && !self.is_dir()
    }
}

impl<R: Read> Read for Entry<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.remaining == 0 || buf.is_empty() {
            return Ok(0);
        }
        let max = (self.remaining as usize).min(buf.len());
        let n = self.archive.reader.read(&mut buf[..max])?;
        self.remaining -= n as u64;
        self.archive.pending_skip = self.archive.pending_skip.saturating_sub(n as u64);
        Ok(n)
    }
}

fn read_block<R: Read>(r: &mut R) -> io::Result<Option<[u8; BLOCK]>> {
    let mut buf = [0u8; BLOCK];
    let mut filled = 0;
    while filled < BLOCK {
        match r.read(&mut buf[filled..])? {
            0 if filled == 0 => return Ok(None),
            0 => {
                return Err(io::Error::new(
                    ErrorKind::UnexpectedEof,
                    "Truncated tar header",
                ));
            }
            n => filled += n,
        }
    }
    Ok(Some(buf))
}

fn read_exact_vec<R: Read>(r: &mut R, len: u64, limit: u64) -> io::Result<Vec<u8>> {
    if len > limit {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Tar metadata entry too large",
        ));
    }
    let mut buf = vec![0u8; len as usize];
    r.read_exact(&mut buf)?;
    Ok(buf)
}

fn skip_exact<R: Read>(r: &mut R, mut remaining: u64) -> io::Result<()> {
    let mut scratch = [0u8; 4096];
    while remaining > 0 {
        let chunk = (remaining as usize).min(scratch.len());
        let n = r.read(&mut scratch[..chunk])?;
        if n == 0 {
            return Err(io::Error::new(
                ErrorKind::UnexpectedEof,
                "Unexpected EOF in tar archive",
            ));
        }
        remaining -= n as u64;
    }
    Ok(())
}

fn pad_to_block(size: u64) -> u64 {
    let rem = size % (BLOCK as u64);
    if rem == 0 {
        size
    } else {
        size.saturating_add(BLOCK as u64 - rem)
    }
}

fn verify_checksum(header: &[u8; BLOCK]) -> io::Result<()> {
    let expected = parse_octal(&header[148..156])?;
    let mut unsigned_sum: u64 = 0;
    let mut signed_sum: i64 = 0;
    for (i, &b) in header.iter().enumerate() {
        let byte = if (148..156).contains(&i) { b' ' } else { b };
        unsigned_sum += u64::from(byte);
        signed_sum += i64::from(byte as i8);
    }
    if expected == unsigned_sum || expected as i64 == signed_sum {
        Ok(())
    } else {
        Err(io::Error::new(
            ErrorKind::InvalidData,
            "Invalid tar header checksum",
        ))
    }
}

fn parse_octal(field: &[u8]) -> io::Result<u64> {
    let s = field
        .split(|&b| b == 0)
        .next()
        .unwrap_or(&[])
        .iter()
        .copied()
        .skip_while(|&b| b == b' ')
        .take_while(|&b| b != b' ' && b != 0);
    let mut val = 0u64;
    let mut any = false;
    for b in s {
        if !(b'0'..=b'7').contains(&b) {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "Invalid octal field in tar header",
            ));
        }
        val = val
            .checked_mul(8)
            .and_then(|v| v.checked_add(u64::from(b - b'0')))
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "Octal overflow"))?;
        any = true;
    }
    Ok(if any { val } else { 0 })
}

fn parse_size(field: &[u8]) -> io::Result<u64> {
    if field.first().copied() == Some(0x80) {
        let mut val = 0u64;
        for &b in &field[1..] {
            val = val
                .checked_mul(256)
                .ok_or_else(|| io::Error::new(ErrorKind::InvalidData, "Tar size overflow"))?
                | u64::from(b);
        }
        return Ok(val);
    }
    parse_octal(field)
}

fn parse_cstr(field: &[u8]) -> String {
    let end = field.iter().position(|&b| b == 0).unwrap_or(field.len());
    String::from_utf8_lossy(&field[..end]).into_owned()
}

fn parse_ustar_path(header: &[u8; BLOCK]) -> String {
    let name = parse_cstr(&header[0..100]);
    if &header[257..262] == b"ustar" {
        let prefix = parse_cstr(&header[345..500]);
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn parse_pax(data: &[u8]) -> (Option<String>, Option<u64>) {
    let mut path = None;
    let mut size = None;
    let mut pos = 0;
    while pos < data.len() {
        let Some(sp) = data[pos..].iter().position(|&b| b == b' ') else {
            break;
        };
        let Ok(len) = std::str::from_utf8(&data[pos..pos + sp])
            .unwrap_or("")
            .parse::<usize>()
        else {
            break;
        };
        if len <= sp + 1 || len > data.len() - pos {
            break;
        }
        let rec = &data[pos + sp + 1..pos + len];
        let rec = rec.strip_suffix(b"\n").unwrap_or(rec);
        if let Some(eq) = rec.iter().position(|&b| b == b'=') {
            let key = &rec[..eq];
            let val = &rec[eq + 1..];
            if key == b"path" {
                path = Some(String::from_utf8_lossy(val).into_owned());
            } else if key == b"size"
                && let Ok(v) = std::str::from_utf8(val).unwrap_or("").parse::<u64>()
            {
                size = Some(v);
            }
        }
        pos += len;
    }
    (path, size)
}

fn sanitize_path(path: &Path) -> io::Result<PathBuf> {
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(c) => out.push(c),
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(io::Error::new(
                    ErrorKind::InvalidData,
                    "Unsafe path in tar archive",
                ));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_tar_entry(name: &str, data: &[u8]) -> Vec<u8> {
        let mut h = [0u8; BLOCK];
        h[..name.len()].copy_from_slice(name.as_bytes());
        h[100..107].copy_from_slice(b"0000644");
        let sz = format!("{:011o}", data.len());
        h[124..135].copy_from_slice(sz.as_bytes());
        h[148..156].copy_from_slice(b"        ");
        h[156] = b'0';
        h[257..263].copy_from_slice(b"ustar\0");
        let sum: u32 = h.iter().map(|&b| u32::from(b)).sum();
        let chk = format!("{sum:06o}\0 ");
        h[148..156].copy_from_slice(chk.as_bytes());
        let mut out = h.to_vec();
        out.extend_from_slice(data);
        let pad = (pad_to_block(data.len() as u64) - data.len() as u64) as usize;
        out.resize(out.len() + pad, 0);
        out
    }

    #[test]
    fn rejects_tar_overflow_and_limits_before_reading_data() {
        let mut size = [0xff; 12];
        size[0] = 0x80;
        assert!(parse_size(&size).is_err());
        assert_eq!(parse_pax(b"1 a=b"), (None, None));
        let raw = make_tar_entry("item", b"abc");
        let mut ar = Archive::new(raw.as_slice());
        ar.bytes_left = 2;
        assert!(ar.next_entry().is_err());
        let mut ar = Archive::new(raw.as_slice());
        ar.headers_left = 0;
        assert!(ar.next_entry().is_err());
    }
    #[test]
    fn reads_multiple_entries() {
        let mut raw = make_tar_entry("dir/hello.txt", b"hello world");
        raw.extend_from_slice(&make_tar_entry("second.bin", b"12345"));
        raw.extend_from_slice(&[0u8; BLOCK * 2]);
        let mut ar = Archive::new(raw.as_slice());
        let mut first = ar.next_entry().unwrap().unwrap();
        assert_eq!(first.path(), Path::new("dir/hello.txt"));
        assert_eq!(first.size(), 11);
        let mut buf = String::new();
        first.read_to_string(&mut buf).unwrap();
        assert_eq!(buf, "hello world");
        drop(first);

        let mut second = ar.next_entry().unwrap().unwrap();
        assert_eq!(second.path(), Path::new("second.bin"));
        let mut bytes = Vec::new();
        second.read_to_end(&mut bytes).unwrap();
        assert_eq!(bytes, b"12345");
        drop(second);

        assert!(ar.next_entry().unwrap().is_none());
    }
}

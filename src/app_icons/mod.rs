//! Resolve system file associations once per extension, outside the render loop.
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct AppIcons {
    requested: std::cell::RefCell<HashSet<String>>,
    images: HashMap<String, rune::Image>,
    pending: Vec<rune::Image>,
}

impl AppIcons {
    pub(super) fn load(&mut self, cache: &rune::ImageCache, icons: Vec<(String, Vec<u8>)>) {
        for (ext, bytes) in icons {
            let image = cache.load_scaled(bytes, 48., 2.);
            if !image.is_ready() {
                self.pending.push(image.clone());
            }
            self.images.insert(ext.to_ascii_uppercase(), image);
        }
    }

    pub(super) fn poll(&mut self) -> bool {
        let before = self.pending.len();
        self.pending.retain(|image| !image.is_ready());
        before != self.pending.len()
    }

    pub(super) fn clear(&mut self) {
        self.images.clear();
        self.pending.clear();
        self.requested.borrow_mut().clear();
    }
}

fn extension(kind: &str) -> bool {
    !matches!(kind, "FILE" | "ASSIGNMENT" | "QUIZ")
        && (kind == "TAR.GZ"
            || (1..=6).contains(&kind.len()) && kind.bytes().all(|b| b.is_ascii_alphanumeric()))
}

impl crate::RustZone {
    pub(super) fn request_app_icons(&self, kinds: &[String]) {
        if self.image_cache.is_none() {
            return;
        }
        let mut requested = self.app_icons.requested.borrow_mut();
        let mut batch = Vec::new();
        for kind in kinds {
            if requested.len() >= 128 {
                break;
            }
            if extension(kind) && requested.insert(kind.clone()) {
                batch.push(kind.to_ascii_lowercase());
            }
        }
        if batch.is_empty() {
            return;
        }
        self.spawn_bg(move |tx, wake| {
            let icons = resolve(batch);
            if !icons.is_empty() {
                let _ = tx.send_blocking(crate::AppMsg::AppIcons(icons));
                if let Some(wake) = wake {
                    wake();
                }
            }
        });
    }

    pub(crate) fn app_icon(&self, kind: &str, size: f32) -> Option<rune::El> {
        let image = self.app_icons.images.get(kind)?;
        image.size()?;
        Some(
            rune::el()
                .size(size, size)
                .shrink_by(0.)
                .pixels_fit(image.pixels(), rune::SurfaceFit::Fit),
        )
    }
}

#[cfg(target_os = "android")]
fn resolve(batch: Vec<String>) -> Vec<(String, Vec<u8>)> {
    batch
        .into_iter()
        .filter_map(|ext| {
            let bytes = crate::android_bridge::app_icon(&ext)?;
            Some((ext, bytes))
        })
        .collect()
}

#[cfg(target_os = "linux")]
fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() * 3 / 4);
    let mut buf = 0u32;
    let mut bits = 0u8;
    for &b in bytes {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b' ' | b'\t' | b'\r' | b'\n' => continue,
            _ => return None,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "windows")]
use windows::resolve;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos::resolve;
#[cfg(target_os = "linux")]
fn resolve(batch: Vec<String>) -> Vec<(String, Vec<u8>)> {
    let mut cmd = std::process::Command::new("python3");
    cmd.args(["-I", "-c", include_str!("linux.py")]);
    cmd.env("RUSTZONE_EXTENSIONS", batch.join(" "));
    let limit = std::time::Duration::from_secs(20);
    let Some(output) = crate::platform::output_within(&mut cmd, limit) else {
        return vec![];
    };
    String::from_utf8_lossy(&output)
        .lines()
        .filter_map(|line| {
            let (ext, png) = line.split_once(' ')?;
            if !batch.iter().any(|k| k == ext) {
                return None;
            }
            Some((ext.to_owned(), base64_decode(png)?))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_resolve_file_types_and_links() {
        for kind in ["LINK", "PDF", "DOCX", "TAR.GZ", "7Z", "MP4"] {
            assert!(extension(kind));
        }
        for kind in ["", "FILE", "ASSIGNMENT", "QUIZ", "../pdf", "a b", "a\0b"] {
            assert!(!extension(kind));
        }
    }

    #[test]
    #[ignore = "requires a desktop with a default PDF application"]
    fn resolves_desktop_pdf_icon() {
        let icons = resolve(vec!["pdf".into()]);
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].0, "pdf");
        assert!(icons[0].1.starts_with(b"\x89PNG\r\n\x1a\n"));
    }
}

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

#[cfg(not(target_os = "android"))]
fn resolve(batch: Vec<String>) -> Vec<(String, Vec<u8>)> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::process::Command;
    #[cfg(target_os = "linux")]
    let mut cmd = Command::new("/usr/bin/python3");
    #[cfg(target_os = "linux")]
    cmd.args(["-I", "-c", include_str!("linux.py")]);
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/osascript");
    #[cfg(target_os = "macos")]
    cmd.args(["-l", "JavaScript", "-e", include_str!("macos.js")]);
    #[cfg(target_os = "windows")]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut cmd = Command::new(
            std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_default())
                .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        );
        // Preserve the embedded C# here-string across Windows argument quoting.
        let script: Vec<u8> = include_str!("windows.ps1")
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        cmd.creation_flags(0x08000000).args([
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &STANDARD.encode(script),
        ]);
        cmd
    };
    let Ok(output) = cmd.env("RUSTZONE_EXTENSIONS", batch.join(" ")).output() else {
        return vec![];
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (ext, png) = line.split_once(' ')?;
            if !batch.iter().any(|k| k == ext) {
                return None;
            }
            Some((ext.to_owned(), STANDARD.decode(png).ok()?))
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

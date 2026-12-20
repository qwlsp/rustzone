use super::*;
use std::io::Read;

pub(super) fn supports(kind: &str) -> bool {
    is_source(kind) || matches!(kind, "ZIP" | "TGZ" | "TAR.GZ" | "TAR")
}

pub(crate) fn is_source(kind: &str) -> bool {
    matches!(
        kind,
        "PY" | "RS"
            | "C"
            | "CPP"
            | "H"
            | "JAVA"
            | "JS"
            | "TS"
            | "SQL"
            | "JSON"
            | "MD"
            | "TXT"
            | "CSV"
            | "XML"
            | "CSS"
            | "SH"
            | "YAML"
            | "YML"
            | "TOML"
            | "CS"
            | "GO"
            | "KT"
            | "SWIFT"
            | "PHP"
            | "RB"
            | "JSX"
            | "TSX"
            | "HPP"
            | "SCALA"
            | "LUA"
            | "BASH"
    )
}

type HighlightCache = Option<(Option<&'static str>, (u32, u32, u32, u32, u32), Vec<rune::Span>)>;

pub struct Source {
    pub text: String,
    pub truncated: bool,
    pub wrap: Option<bool>,
    highlight_cache: std::sync::Mutex<HighlightCache>,
}

impl Source {
    pub fn highlighted_spans(
        &self,
        lang: Option<&'static str>,
        colors: (u32, u32, u32, u32, u32),
    ) -> Vec<rune::Span> {
        let mut cache = self
            .highlight_cache
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if let Some((cached_lang, cached_colors, spans)) = cache.as_ref()
            && *cached_lang == lang
            && (*cached_colors == colors || crate::theme::is_transitioning())
        {
            return spans.clone();
        }
        let spans = crate::syntax::highlight(lang, &self.text);
        *cache = Some((lang, colors, spans.clone()));
        spans
    }
}

pub(crate) fn read_source(input: impl Read) -> Result<Source> {
    const LIMIT: usize = 512 * 1024;
    let mut bytes = Vec::new();
    input.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > LIMIT;
    bytes.truncate(LIMIT);
    if let Err(e) = std::str::from_utf8(&bytes) {
        if !truncated || e.error_len().is_some() {
            bail!("Preview requires UTF-8 text");
        }
        bytes.truncate(e.valid_up_to());
    }
    Ok(Source {
        text: String::from_utf8(bytes)?,
        truncated,
        wrap: None,
        highlight_cache: std::sync::Mutex::new(None),
    })
}

pub(super) fn render(source: &Path, kind: &str) -> Result<Vec<u8>> {
    let file = fs::File::open(source)?;
    let mut text = String::new();
    let mut add = |name: &str, size: u64| {
        if text.len() >= 128 * 1024 {
            return false;
        }
        text.push_str(&format!("{size} bytes    {}\n", name.escape_debug()));
        true
    };
    match kind {
        "ZIP" => {
            let mut archive = zip::ZipArchive::new(std::io::BufReader::new(file))?;
            for i in 0..archive.len() {
                let entry = archive.by_index_raw(i)?;
                if !add(&entry.name()?, entry.size()) {
                    break;
                }
            }
        }
        "TGZ" | "TAR.GZ" | "TAR" => {
            let input: Box<dyn Read> = if kind == "TAR" {
                Box::new(std::io::BufReader::new(file))
            } else {
                Box::new(flate2::read::GzDecoder::new(std::io::BufReader::new(file)))
            };
            let mut archive = crate::tar::Archive::new(input.take(64 * 1024 * 1024));
            while let Some(entry) = archive.next_entry()? {
                if !add(&entry.path().to_string_lossy(), entry.size()) {
                    break;
                }
            }
        }
        _ => bail!("Expected an archive"),
    }
    if text.len() >= 128 * 1024 {
        text.truncate(text.floor_char_boundary(128 * 1024));
        text.push_str("\n[Preview truncated]");
    }
    anyhow::ensure!(!text.is_empty(), "Nothing to preview");
    Ok(plain_text_to_pdf(&text))
}

/// Minimal single/multi-page PDF writer using built-in Courier Type1 font.
pub(crate) fn plain_text_to_pdf(text: &str) -> Vec<u8> {
    const LINES_PER_PAGE: usize = 56;
    const CHARS_PER_LINE: usize = 84;
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if raw.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for ch in raw.chars() {
            let safe = if ch.is_ascii() && !ch.is_ascii_control() {
                ch
            } else {
                ' '
            };
            cur.push(safe);
            if cur.len() >= CHARS_PER_LINE {
                lines.push(std::mem::take(&mut cur));
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    let pages: Vec<&[String]> = lines.chunks(LINES_PER_PAGE).collect();
    let num_pages = pages.len();

    // Object numbering:
    // 1 = Catalog, 2 = Pages, 3 = Font (Courier),
    // for each page i (0..num_pages): page obj = 4 + 2*i, content obj = 5 + 2*i
    let mut out = Vec::new();
    out.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = vec![0usize]; // index 0 unused

    let mut push_obj = |body: &[u8]| {
        offsets.push(out.len());
        let id = offsets.len() - 1;
        out.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        out.extend_from_slice(body);
        out.extend_from_slice(b"\nendobj\n");
    };

    push_obj(b"<< /Type /Catalog /Pages 2 0 R >>");
    let kids: String = (0..num_pages)
        .map(|i| format!("{} 0 R", 4 + 2 * i))
        .collect::<Vec<_>>()
        .join(" ");
    push_obj(format!("<< /Type /Pages /Kids [{kids}] /Count {num_pages} >>").as_bytes());
    push_obj(b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>");

    for (i, chunk) in pages.iter().enumerate() {
        let content_id = 5 + 2 * i;
        push_obj(
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 3 0 R >> >> /Contents {content_id} 0 R >>"
            )
            .as_bytes(),
        );
        let mut stream = String::from("BT\n/F1 10 Tf\n13 TL\n42 750 Td\n");
        for (li, line) in chunk.iter().enumerate() {
            let escaped = line
                .replace('\\', "\\\\")
                .replace('(', "\\(")
                .replace(')', "\\)");
            if li == 0 {
                stream.push_str(&format!("({escaped}) Tj\n"));
            } else {
                stream.push_str(&format!("T* ({escaped}) Tj\n"));
            }
        }
        stream.push_str("ET\n");
        push_obj(
            format!(
                "<< /Length {} >>\nstream\n{}endstream",
                stream.len(),
                stream
            )
            .as_bytes(),
        );
    }

    let xref_offset = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len()).as_bytes());
    for &off in &offsets[1..] {
        out.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            offsets.len()
        )
        .as_bytes(),
    );
    out
}

#[test]
fn source_keeps_indentation_and_handles_utf8_at_limit() {
    let code = "class Demo {\n\tString s = \"<tag>\";\n}";
    let source = read_source(code.as_bytes()).unwrap();
    assert_eq!(source.text, code);
    assert!(!source.truncated);
    let long = "x".repeat(512 * 1024 - 1) + "λ";
    let source = read_source(long.as_bytes()).unwrap();
    assert!(source.truncated);
    assert_eq!(source.text.len(), 512 * 1024 - 1);
    assert!(read_source(&[0xff][..]).is_err());
}

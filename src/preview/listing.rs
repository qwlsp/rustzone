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

pub(crate) struct CodeChunk {
    pub text: String,
    pub spans: Vec<rune::Span>,
}
type HighlightCache = Option<(
    Option<&'static str>,
    (u32, u32, u32, u32, u32),
    Arc<Vec<CodeChunk>>,
)>;

pub struct Source {
    pub text: String,
    pub truncated: bool,
    pub wrap: Option<bool>,
    highlight_cache: std::sync::Mutex<HighlightCache>,
}

impl Source {
    pub(crate) fn highlighted_chunks(
        &self,
        lang: Option<&'static str>,
        colors: (u32, u32, u32, u32, u32),
    ) -> Arc<Vec<CodeChunk>> {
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
        let spans = crate::syntax::highlight(lang, &self.text, colors);
        let mut chunks = Vec::new();
        let mut start = 0;
        let mut offset = 0;
        let mut first = 0;
        for (i, line) in self.text.split_inclusive('\n').enumerate() {
            offset += line.len();
            if (i + 1) % 50 != 0 && offset < self.text.len() {
                continue;
            }
            let text = self.text[start..offset]
                .strip_suffix('\n')
                .unwrap_or(&self.text[start..offset]);
            let end = start + text.len();
            while first < spans.len() && spans[first].end as usize <= start {
                first += 1;
            }
            let local = spans[first..]
                .iter()
                .take_while(|s| (s.start as usize) < end)
                .filter(|s| s.end as usize > start)
                .map(|s| {
                    let mut span = s.clone();
                    span.start = span.start.saturating_sub(start as u32);
                    span.end = span.end.min(end as u32) - start as u32;
                    span
                })
                .collect();
            chunks.push(CodeChunk {
                text: text.to_owned(),
                spans: local,
            });
            start = offset;
        }
        let chunks = Arc::new(chunks);
        *cache = Some((lang, colors, chunks.clone()));
        chunks
    }
}

pub(crate) fn source_lang(title: &str, kind: &str) -> Option<&'static str> {
    crate::syntax::lang_for_path(title)
        .or_else(|| crate::syntax::lang_for_path(&format!("file.{}", kind.to_ascii_lowercase())))
}

/// The palette belongs to the UI thread, so a loader is handed these.
pub(crate) fn source_colors() -> (u32, u32, u32, u32, u32) {
    let p = crate::theme::palette();
    (p.muted, p.green, p.yellow, p.accent, p.blue)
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

#[test]
fn large_code_files_reuse_chunks_with_local_span_offsets() {
    let code = "let x = \"日\";\n".repeat(121);
    let src = read_source(code.as_bytes()).unwrap();
    let chunks = src.highlighted_chunks(Some("rust"), (1, 2, 3, 4, 5));
    assert_eq!(chunks.len(), 3);
    assert!(Arc::ptr_eq(
        &chunks,
        &src.highlighted_chunks(Some("rust"), (1, 2, 3, 4, 5))
    ));
    for chunk in chunks.iter() {
        assert!(
            chunk
                .spans
                .iter()
                .all(|s| chunk.text.get(s.start as usize..s.end as usize).is_some())
        );
    }
}

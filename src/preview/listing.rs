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

pub struct Source {
    pub text: String,
    pub truncated: bool,
    pub wrap: Option<bool>,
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
            let mut archive = tar::Archive::new(input.take(64 * 1024 * 1024));
            for entry in archive.entries()? {
                let entry = entry?;
                if !add(&entry.path()?.to_string_lossy(), entry.size()) {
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
    let doc = wordcraft_formats::txt::import(text.as_bytes());
    wordcraft_pdf::export(
        &doc,
        &wordcraft_pdf::PdfOptions {
            tagged: false,
            ..Default::default()
        },
    )
    .map_err(|e| anyhow::anyhow!("Could not render text: {e}"))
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

use anyhow::{Context, Result, bail};
use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, Read},
    path::Path,
    sync::{Arc, Mutex},
};
use zip::ZipArchive;

const MAX_ROWS: usize = 500;
const MAX_COLS: usize = 24;
const MAX_XML_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub text: String,
    pub numeric: bool,
    pub bold: bool,
    pub italic: bool,
    pub header_fill: bool,
    /// Number of columns spanned (1 = normal, >1 = horizontal merge origin, 0 = covered by merge).
    pub col_span: u16,
}

impl Cell {
    fn empty() -> Self {
        Self {
            col_span: 1,
            ..Default::default()
        }
    }
}

#[derive(Clone, Debug)]
pub struct SheetRow {
    pub row_num: u32,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Copy, Debug, Default)]
struct CellStyle {
    bold: bool,
    italic: bool,
    header_fill: bool,
}

struct XlsxWorkbook {
    zip: ZipArchive<BufReader<File>>,
    shared_strings: Arc<Vec<String>>,
    styles: Arc<Vec<CellStyle>>,
    sheet_paths: HashMap<String, String>,
}

#[derive(Clone)]
pub struct Sheet {
    pub name: String,
    pub rows: Arc<Vec<SheetRow>>,
    pub col_widths: Arc<Vec<f32>>,
    pub col_count: usize,
    pub loaded: bool,
    loading: bool,
    xlsx: Option<Arc<Mutex<XlsxWorkbook>>>,
}

#[derive(Clone)]
pub enum NativeOfficeDoc {
    Workbook(Vec<Sheet>),
}

/// Spreadsheets render natively as interactive tabbed grids without `calamine`.
/// Word & PowerPoint documents render via `wordcraft` / `deckcraft` + `mupdf`.
pub fn is_native_office(kind: &str) -> bool {
    matches!(kind, "XLSX" | "ODS")
}

pub fn col_letter(mut col: usize) -> String {
    let mut chars = Vec::new();
    loop {
        chars.push((b'A' + (col % 26) as u8) as char);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    chars.into_iter().rev().collect()
}

pub fn parse_office_file(
    source: &Path,
    _topic_id: u64,
    _revision: &str,
    kind: &str,
) -> Result<NativeOfficeDoc> {
    match kind {
        "XLSX" => parse_xlsx_file(source).map(NativeOfficeDoc::Workbook),
        "ODS" => parse_ods_file(source).map(NativeOfficeDoc::Workbook),
        _ => bail!("Unsupported native Office format: {kind}"),
    }
}

fn read_zip_entry(zip: &mut ZipArchive<BufReader<File>>, name: &str) -> Option<String> {
    let mut entry = zip.by_name(name).ok()?;
    let mut out = Vec::new();
    entry
        .by_ref()
        .take(MAX_XML_BYTES)
        .read_to_end(&mut out)
        .ok()?;
    // The limit can cut a character in half. Keep everything before it.
    Some(match String::from_utf8(out) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    })
}

fn parse_xlsx_file(source: &Path) -> Result<Vec<Sheet>> {
    let file = File::open(source).context("Could not open spreadsheet")?;
    let mut zip = ZipArchive::new(BufReader::new(file)).context("Could not open XLSX archive")?;

    let workbook_xml = read_zip_entry(&mut zip, "xl/workbook.xml")
        .context("XLSX archive is missing xl/workbook.xml")?;
    let rels_xml = read_zip_entry(&mut zip, "xl/_rels/workbook.xml.rels").unwrap_or_default();
    let rels = parse_xlsx_rels(&rels_xml);
    let shared_strings = Arc::new(
        read_zip_entry(&mut zip, "xl/sharedStrings.xml")
            .map(|xml| parse_shared_strings(&xml))
            .unwrap_or_default(),
    );
    let styles = Arc::new(
        read_zip_entry(&mut zip, "xl/styles.xml")
            .map(|xml| parse_xlsx_styles(&xml))
            .unwrap_or_default(),
    );

    let sheet_defs = parse_xlsx_workbook_sheets(&workbook_xml);
    let mut sheet_paths = HashMap::new();
    let mut names = Vec::new();
    for (idx, (name, rid)) in sheet_defs.into_iter().enumerate() {
        let path = rid
            .as_deref()
            .and_then(|id| rels.get(id))
            .map(|target| normalize_xl_target(target))
            .unwrap_or_else(|| format!("xl/worksheets/sheet{}.xml", idx + 1));
        sheet_paths.insert(name.clone(), path);
        names.push(name);
    }

    let reader = Arc::new(Mutex::new(XlsxWorkbook {
        zip,
        shared_strings,
        styles,
        sheet_paths,
    }));

    let mut sheets: Vec<_> = names
        .into_iter()
        .map(|name| Sheet {
            name,
            rows: Default::default(),
            col_widths: Default::default(),
            col_count: 0,
            loaded: false,
            loading: false,
            xlsx: Some(reader.clone()),
        })
        .collect();

    let first = sheets
        .first_mut()
        .context("Spreadsheet contains no worksheets")?;
    first.load()?;
    Ok(sheets)
}

fn parse_ods_file(source: &Path) -> Result<Vec<Sheet>> {
    let file = File::open(source).context("Could not open spreadsheet")?;
    let mut zip = ZipArchive::new(BufReader::new(file)).context("Could not open ODS archive")?;
    let content_xml =
        read_zip_entry(&mut zip, "content.xml").context("ODS archive is missing content.xml")?;
    let tables = parse_ods_tables(&content_xml);
    if tables.is_empty() {
        bail!("Spreadsheet contains no worksheets");
    }
    Ok(tables
        .into_iter()
        .map(|(name, rows)| {
            let (col_count, col_widths) = compute_column_layout(&rows, &HashMap::new());
            Sheet {
                name,
                rows: Arc::new(rows),
                col_widths: Arc::new(col_widths),
                col_count,
                loaded: true,
                loading: false,
                xlsx: None,
            }
        })
        .collect())
}

impl Sheet {
    pub fn load(&mut self) -> Result<()> {
        if self.loaded {
            return Ok(());
        }
        let Some(reader) = self.xlsx.as_ref() else {
            return Ok(());
        };
        let (xml, shared, styles) = {
            let mut wb = reader.lock().unwrap_or_else(|e| e.into_inner());
            let path = wb
                .sheet_paths
                .get(&self.name)
                .cloned()
                .context("Worksheet not found")?;
            let xml = read_zip_entry(&mut wb.zip, &path).context("Unable to read worksheet")?;
            (xml, wb.shared_strings.clone(), wb.styles.clone())
        };
        let (rows, col_hints) = parse_xlsx_sheet(&xml, &shared, &styles);
        let (col_count, col_widths) = compute_column_layout(&rows, &col_hints);
        self.rows = Arc::new(rows);
        self.col_widths = Arc::new(col_widths);
        self.col_count = col_count;
        self.loaded = true;
        self.loading = false;
        self.xlsx = None;
        Ok(())
    }
}

fn compute_column_layout(rows: &[SheetRow], hints: &HashMap<usize, f32>) -> (usize, Vec<f32>) {
    let col_count = rows
        .iter()
        .map(|r| r.cells.len())
        .max()
        .unwrap_or(0)
        .min(MAX_COLS);
    if col_count == 0 {
        return (0, Vec::new());
    }
    let mut max_chars = vec![0usize; col_count];
    let mut avg_acc = vec![0usize; col_count];
    let mut non_empty = vec![0usize; col_count];

    for r in rows {
        for (c, cell) in r.cells.iter().enumerate().take(col_count) {
            if cell.col_span != 1 || cell.text.is_empty() {
                continue;
            }
            let longest_line = cell
                .text
                .lines()
                .map(|l| l.chars().count())
                .max()
                .unwrap_or(0);
            max_chars[c] = max_chars[c].max(longest_line);
            avg_acc[c] += longest_line;
            non_empty[c] += 1;
        }
    }

    let mut widths = Vec::with_capacity(col_count);
    for c in 0..col_count {
        let chars = max_chars[c];
        let content_px = if chars == 0 {
            96.0
        } else {
            let avg = avg_acc[c] / non_empty[c].max(1);
            // Give long prose/instruction columns plenty of breathing room while keeping labels crisp.
            let target_chars = if chars > 45 && avg > 22 {
                chars.min(72)
            } else {
                chars.min(56)
            };
            (target_chars as f32 * 8.0 + 28.0).clamp(84.0, 560.0)
        };
        let px = match hints.get(&c).copied() {
            Some(hint_px) => hint_px.max(content_px.min(460.0)).clamp(72.0, 600.0),
            None => content_px,
        };
        widths.push(px.round());
    }
    (col_count, widths)
}

impl crate::RustZone {
    pub(crate) fn select_sheet(&mut self, ix: usize) {
        let Some(pr) = self.doc_preview.as_mut() else {
            return;
        };
        let Some(NativeOfficeDoc::Workbook(sheets)) = &mut pr.office else {
            return;
        };
        let Some(slot) = sheets.get_mut(ix) else {
            return;
        };
        pr.active_sheet = ix;
        if slot.loaded || slot.loading {
            return;
        }
        slot.loading = true;
        let mut sheet = slot.clone();
        let nav = self.navigation;
        self.bulk_result(
            move || sheet.load().map(|_| sheet),
            move |s, result| {
                if nav != s.navigation {
                    return;
                }
                match result {
                    Ok(sheet) => {
                        if let Some(NativeOfficeDoc::Workbook(sheets)) =
                            s.doc_preview.as_mut().and_then(|p| p.office.as_mut())
                            && let Some(slot) = sheets.get_mut(ix)
                        {
                            *slot = sheet;
                        }
                    }
                    Err(e) => {
                        if let Some(p) = s.doc_preview.as_mut() {
                            if let Some(NativeOfficeDoc::Workbook(sheets)) = p.office.as_mut()
                                && let Some(slot) = sheets.get_mut(ix)
                            {
                                slot.loading = false;
                            }
                            if p.active_sheet == ix {
                                p.active_sheet = 0;
                            }
                        }
                        s.push_toast(e.to_string());
                    }
                }
            },
        );
    }
}

// --- Lightweight XML helpers for XLSX and ODS ---

enum XmlToken<'a> {
    Start {
        name: &'a str,
        attrs: &'a str,
        empty: bool,
    },
    End(&'a str),
    Text(&'a str),
}

struct XmlScanner<'a> {
    src: &'a str,
    pos: usize,
}

impl<'a> XmlScanner<'a> {
    fn new(src: &'a str) -> Self {
        Self { src, pos: 0 }
    }

    fn next_token(&mut self) -> Option<XmlToken<'a>> {
        while self.pos < self.src.len() {
            let rest = &self.src[self.pos..];
            if let Some(after_lt) = rest.strip_prefix('<') {
                if after_lt.starts_with("!--") {
                    if let Some(end) = after_lt.find("-->") {
                        self.pos += 1 + end + 3;
                        continue;
                    }
                    self.pos = self.src.len();
                    return None;
                }
                if let Some(cdata) = after_lt.strip_prefix("![CDATA[") {
                    if let Some(end) = cdata.find("]]>") {
                        let text = &cdata[..end];
                        self.pos += 9 + end + 3;
                        return Some(XmlToken::Text(text));
                    }
                    self.pos = self.src.len();
                    return None;
                }
                if after_lt.starts_with('?') || after_lt.starts_with('!') {
                    if let Some(end) = after_lt.find('>') {
                        self.pos += 1 + end + 1;
                        continue;
                    }
                    self.pos = self.src.len();
                    return None;
                }
                let Some(gt) = find_tag_end(after_lt) else {
                    self.pos = self.src.len();
                    return None;
                };
                let inside = &after_lt[..gt];
                self.pos += 1 + gt + 1;
                if let Some(close) = inside.strip_prefix('/') {
                    let name = close.trim();
                    return Some(XmlToken::End(strip_ns(name)));
                }
                let (inside, empty) = match inside.trim_end().strip_suffix('/') {
                    Some(trimmed) => (trimmed, true),
                    None => (inside, false),
                };
                let (raw_name, attrs) = match inside.find(|c: char| c.is_ascii_whitespace()) {
                    Some(i) => (&inside[..i], &inside[i..]),
                    None => (inside, ""),
                };
                return Some(XmlToken::Start {
                    name: strip_ns(raw_name),
                    attrs,
                    empty,
                });
            } else {
                let end = rest.find('<').unwrap_or(rest.len());
                let text = &rest[..end];
                self.pos += end;
                return Some(XmlToken::Text(text));
            }
        }
        None
    }
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote = 0u8;
    for (i, &b) in bytes.iter().enumerate() {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'"' || b == b'\'' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
    }
    None
}

fn strip_ns(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

fn get_attr(attrs: &str, target: &str) -> Option<String> {
    let bytes = attrs.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let raw_name = &attrs[name_start..i];
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        i += 1;
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let quote = bytes[i];
        if quote != b'"' && quote != b'\'' {
            continue;
        }
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != quote {
            i += 1;
        }
        let raw_val = &attrs[val_start..i];
        if i < bytes.len() {
            i += 1;
        }
        if raw_name == target || strip_ns(raw_name) == target {
            return Some(decode_xml_entities(raw_val));
        }
    }
    None
}

fn decode_xml_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let Some(semi) = rest.find(';') else {
            out.push('&');
            out.push_str(rest);
            return out;
        };
        let ent = &rest[..semi];
        rest = &rest[semi + 1..];
        match ent {
            "amp" => out.push('&'),
            "lt" => out.push('<'),
            "gt" => out.push('>'),
            "quot" => out.push('"'),
            "apos" => out.push('\''),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                if let Some(ch) = u32::from_str_radix(&ent[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
                {
                    out.push(ch);
                }
            }
            _ if ent.starts_with('#') => {
                if let Some(ch) = ent[1..].parse::<u32>().ok().and_then(char::from_u32) {
                    out.push(ch);
                }
            }
            _ => {
                out.push('&');
                out.push_str(ent);
                out.push(';');
            }
        }
    }
    out.push_str(rest);
    out
}

fn normalize_xl_target(target: &str) -> String {
    let t = target.trim_start_matches('/');
    if t.starts_with("xl/") {
        t.to_owned()
    } else {
        format!("xl/{t}")
    }
}

fn parse_xlsx_rels(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut scan = XmlScanner::new(xml);
    while let Some(tok) = scan.next_token() {
        if let XmlToken::Start {
            name: "Relationship",
            attrs,
            ..
        } = tok
            && let (Some(id), Some(target)) = (get_attr(attrs, "Id"), get_attr(attrs, "Target"))
        {
            map.insert(id, target);
        }
    }
    map
}

fn parse_xlsx_workbook_sheets(xml: &str) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    let mut scan = XmlScanner::new(xml);
    while let Some(tok) = scan.next_token() {
        if let XmlToken::Start {
            name: "sheet",
            attrs,
            ..
        } = tok
            && let Some(name) = get_attr(attrs, "name")
        {
            let rid = get_attr(attrs, "r:id").or_else(|| get_attr(attrs, "id"));
            out.push((name, rid));
        }
    }
    out
}

fn parse_xlsx_styles(xml: &str) -> Vec<CellStyle> {
    let mut fonts: Vec<(bool, bool)> = Vec::new();
    let mut fills: Vec<bool> = Vec::new();
    let mut xfs: Vec<CellStyle> = Vec::new();

    let mut scan = XmlScanner::new(xml);
    let mut in_fonts = false;
    let mut in_font = false;
    let mut cur_bold = false;
    let mut cur_italic = false;

    let mut in_fills = false;
    let mut in_fill = false;
    let mut cur_solid = false;
    let mut cur_has_color = false;

    let mut in_cell_xfs = false;

    while let Some(tok) = scan.next_token() {
        match tok {
            XmlToken::Start {
                name: "fonts",
                empty: false,
                ..
            } => in_fonts = true,
            XmlToken::End("fonts") => in_fonts = false,
            XmlToken::Start {
                name: "font",
                empty,
                ..
            } if in_fonts => {
                cur_bold = false;
                cur_italic = false;
                if empty {
                    fonts.push((false, false));
                } else {
                    in_font = true;
                }
            }
            XmlToken::End("font") if in_font => {
                fonts.push((cur_bold, cur_italic));
                in_font = false;
            }
            XmlToken::Start {
                name: "b", attrs, ..
            } if in_font => {
                let off = get_attr(attrs, "val").is_some_and(|v| v == "0" || v == "false");
                cur_bold = !off;
            }
            XmlToken::Start {
                name: "i", attrs, ..
            } if in_font => {
                let off = get_attr(attrs, "val").is_some_and(|v| v == "0" || v == "false");
                cur_italic = !off;
            }

            XmlToken::Start {
                name: "fills",
                empty: false,
                ..
            } => in_fills = true,
            XmlToken::End("fills") => in_fills = false,
            XmlToken::Start {
                name: "fill",
                empty,
                ..
            } if in_fills => {
                cur_solid = false;
                cur_has_color = false;
                if empty {
                    fills.push(false);
                } else {
                    in_fill = true;
                }
            }
            XmlToken::End("fill") if in_fill => {
                fills.push(cur_solid && cur_has_color);
                in_fill = false;
            }
            XmlToken::Start {
                name: "patternFill",
                attrs,
                ..
            } if in_fill => {
                cur_solid = get_attr(attrs, "patternType").as_deref() == Some("solid");
            }
            XmlToken::Start {
                name: "fgColor",
                attrs,
                ..
            } if in_fill && cur_solid => {
                if let Some(rgb) = get_attr(attrs, "rgb") {
                    let upper = rgb.to_ascii_uppercase();
                    cur_has_color =
                        upper != "FFFFFFFF" && upper != "00FFFFFF" && upper != "00000000";
                } else if get_attr(attrs, "theme").is_some() || get_attr(attrs, "indexed").is_some()
                {
                    cur_has_color = true;
                }
            }

            XmlToken::Start {
                name: "cellXfs",
                empty: false,
                ..
            } => in_cell_xfs = true,
            XmlToken::End("cellXfs") => in_cell_xfs = false,
            XmlToken::Start {
                name: "xf", attrs, ..
            } if in_cell_xfs => {
                let font_id = get_attr(attrs, "fontId")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let fill_id = get_attr(attrs, "fillId")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(0);
                let (bold, italic) = fonts.get(font_id).copied().unwrap_or((false, false));
                let header_fill = fills.get(fill_id).copied().unwrap_or(false);
                xfs.push(CellStyle {
                    bold,
                    italic,
                    header_fill,
                });
            }
            _ => {}
        }
    }
    xfs
}

fn parse_shared_strings(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut scan = XmlScanner::new(xml);
    let mut in_si = false;
    let mut in_t = false;
    let mut in_rph = false;
    let mut current = String::new();
    while let Some(tok) = scan.next_token() {
        match tok {
            XmlToken::Start {
                name: "si", empty, ..
            } => {
                current.clear();
                if empty {
                    out.push(String::new());
                } else {
                    in_si = true;
                }
            }
            XmlToken::End("si") => {
                if in_si {
                    out.push(std::mem::take(&mut current));
                    in_si = false;
                }
            }
            XmlToken::Start {
                name: "rPh",
                empty: false,
                ..
            } => in_rph = true,
            XmlToken::End("rPh") => in_rph = false,
            XmlToken::Start {
                name: "t",
                empty: false,
                ..
            } if in_si && !in_rph => in_t = true,
            XmlToken::End("t") => in_t = false,
            XmlToken::Text(t) if in_t => current.push_str(&decode_xml_entities(t)),
            _ => {}
        }
    }
    out
}

fn parse_cell_ref(cell_ref: &str) -> Option<(usize, u32)> {
    let mut col = 0usize;
    let mut row = 0u32;
    let mut has_col = false;
    let mut has_row = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            col = col
                .saturating_mul(26)
                .saturating_add(usize::from(b.to_ascii_uppercase() - b'A' + 1));
            has_col = true;
        } else if b.is_ascii_digit() {
            row = row.saturating_mul(10).saturating_add(u32::from(b - b'0'));
            has_row = true;
        }
    }
    (has_col && has_row).then(|| (col - 1, row))
}

fn col_index_from_ref(cell_ref: &str) -> Option<usize> {
    let mut col = 0usize;
    let mut any = false;
    for b in cell_ref.bytes() {
        if b.is_ascii_alphabetic() {
            col = col
                .saturating_mul(26)
                .saturating_add(usize::from(b.to_ascii_uppercase() - b'A' + 1));
            any = true;
        } else {
            break;
        }
    }
    any.then(|| col - 1)
}

fn format_number(raw: &str) -> (String, bool) {
    if let Ok(f) = raw.trim().parse::<f64>() {
        let s = if f.fract().abs() < 1e-9 && f.abs() < (i64::MAX as f64) {
            format!("{}", f as i64)
        } else {
            format!("{f:.2}")
        };
        (s, true)
    } else {
        (raw.to_owned(), false)
    }
}

fn parse_xlsx_sheet(
    xml: &str,
    shared: &[String],
    styles: &[CellStyle],
) -> (Vec<SheetRow>, HashMap<usize, f32>) {
    let mut rows: Vec<SheetRow> = Vec::new();
    let mut col_hints: HashMap<usize, f32> = HashMap::new();
    let mut merges: Vec<(u32, usize, usize)> = Vec::new();

    let mut scan = XmlScanner::new(xml);
    let mut in_row = false;
    let mut cur_row_num = 0u32;
    let mut cur_row: Vec<Cell> = Vec::new();
    let mut next_col = 0usize;
    let mut in_cell = false;
    let mut cell_col = 0usize;
    let mut cell_type = String::new();
    let mut cell_style = CellStyle::default();
    let mut in_v = false;
    let mut in_is_t = false;
    let mut cell_buf = String::new();

    while let Some(tok) = scan.next_token() {
        match tok {
            XmlToken::Start {
                name: "col", attrs, ..
            } => {
                if let (Some(min), Some(max), Some(w)) = (
                    get_attr(attrs, "min").and_then(|v| v.parse::<usize>().ok()),
                    get_attr(attrs, "max").and_then(|v| v.parse::<usize>().ok()),
                    get_attr(attrs, "width").and_then(|v| v.parse::<f32>().ok()),
                ) {
                    let px = (w * 7.8 + 18.0).clamp(64.0, 600.0);
                    for c in min.saturating_sub(1)..max.min(MAX_COLS) {
                        col_hints.insert(c, px);
                    }
                }
            }
            XmlToken::Start {
                name: "mergeCell",
                attrs,
                ..
            } => {
                if let Some(r) = get_attr(attrs, "ref")
                    && let Some((a, b)) = r.split_once(':')
                    && let (Some((c0, r0)), Some((c1, r1))) = (parse_cell_ref(a), parse_cell_ref(b))
                    && c1 > c0
                    && c0 < MAX_COLS
                {
                    let end_c = c1.min(MAX_COLS - 1);
                    for rn in r0..=r1.min(r0.saturating_add(16)) {
                        merges.push((rn, c0, end_c));
                    }
                }
            }
            XmlToken::Start {
                name: "row",
                attrs,
                empty: false,
            } => {
                if rows.len() >= MAX_ROWS {
                    continue;
                }
                in_row = true;
                cur_row_num = get_attr(attrs, "r")
                    .and_then(|v| v.parse::<u32>().ok())
                    .unwrap_or(cur_row_num.saturating_add(1));
                cur_row.clear();
                next_col = 0;
            }
            XmlToken::End("row") => {
                if in_row {
                    if cur_row.iter().any(|c| !c.text.is_empty()) {
                        rows.push(SheetRow {
                            row_num: cur_row_num,
                            cells: std::mem::take(&mut cur_row),
                        });
                    }
                    in_row = false;
                }
            }
            XmlToken::Start {
                name: "c",
                attrs,
                empty,
            } if in_row => {
                let col = get_attr(attrs, "r")
                    .and_then(|r| col_index_from_ref(&r))
                    .unwrap_or(next_col);
                next_col = col.saturating_add(1);
                if !empty && col < MAX_COLS {
                    in_cell = true;
                    cell_col = col;
                    cell_type = get_attr(attrs, "t").unwrap_or_default();
                    cell_style = get_attr(attrs, "s")
                        .and_then(|v| v.parse::<usize>().ok())
                        .and_then(|i| styles.get(i).copied())
                        .unwrap_or_default();
                    cell_buf.clear();
                }
            }
            XmlToken::End("c") if in_cell => {
                let (value, numeric) = match cell_type.as_str() {
                    "s" => (
                        cell_buf
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|i| shared.get(i))
                            .cloned()
                            .unwrap_or_default(),
                        false,
                    ),
                    "b" => (
                        if cell_buf.trim() == "1" {
                            "true".to_owned()
                        } else {
                            "false".to_owned()
                        },
                        false,
                    ),
                    "inlineStr" | "str" | "e" => (std::mem::take(&mut cell_buf), false),
                    _ => format_number(&cell_buf),
                };
                if !value.is_empty() || cell_style.header_fill {
                    if cur_row.len() <= cell_col {
                        cur_row.resize_with(cell_col + 1, Cell::empty);
                    }
                    cur_row[cell_col] = Cell {
                        text: value,
                        numeric,
                        bold: cell_style.bold,
                        italic: cell_style.italic,
                        header_fill: cell_style.header_fill,
                        col_span: 1,
                    };
                }
                in_cell = false;
                in_v = false;
                in_is_t = false;
            }
            XmlToken::Start {
                name: "v",
                empty: false,
                ..
            } if in_cell => in_v = true,
            XmlToken::End("v") => in_v = false,
            XmlToken::Start {
                name: "t",
                empty: false,
                ..
            } if in_cell && cell_type == "inlineStr" => in_is_t = true,
            XmlToken::End("t") => in_is_t = false,
            XmlToken::Text(t) if in_v || in_is_t => cell_buf.push_str(&decode_xml_entities(t)),
            _ => {}
        }
    }

    // Apply horizontal merges so banner headers span across columns naturally.
    if !merges.is_empty() {
        let mut by_row: HashMap<u32, Vec<(usize, usize)>> = HashMap::new();
        for (rn, c0, c1) in merges {
            by_row.entry(rn).or_default().push((c0, c1));
        }
        for r in &mut rows {
            if let Some(spans) = by_row.get(&r.row_num) {
                for &(c0, c1) in spans {
                    if c0 < r.cells.len() {
                        if r.cells.len() <= c1 {
                            r.cells.resize_with(c1 + 1, Cell::empty);
                        }
                        r.cells[c0].col_span = (c1 - c0 + 1) as u16;
                        for covered in &mut r.cells[c0 + 1..=c1] {
                            covered.col_span = 0;
                        }
                    }
                }
            }
        }
    }

    (rows, col_hints)
}

fn parse_ods_tables(xml: &str) -> Vec<(String, Vec<SheetRow>)> {
    let mut tables = Vec::new();
    let mut scan = XmlScanner::new(xml);
    let mut in_table = false;
    let mut table_name = String::new();
    let mut rows: Vec<SheetRow> = Vec::new();
    let mut row_num = 0u32;
    let mut in_row = false;
    let mut remaining = 16usize * 1024 * 1024;
    let mut row_repeat = 1usize;
    let mut cur_row: Vec<Cell> = Vec::new();
    let mut in_cell = false;
    let mut cell_repeat = 1usize;
    let mut in_p = false;
    let mut cell_text = String::new();

    while let Some(tok) = scan.next_token() {
        match tok {
            XmlToken::Start {
                name: "table",
                attrs,
                empty: false,
            } => {
                if tables.len() >= 64 || remaining == 0 {
                    break;
                }
                in_table = true;
                table_name =
                    get_attr(attrs, "name").unwrap_or_else(|| format!("Sheet{}", tables.len() + 1));
                rows.clear();
                row_num = 0;
            }
            XmlToken::End("table") if in_table => {
                tables.push((std::mem::take(&mut table_name), std::mem::take(&mut rows)));
                in_table = false;
            }
            XmlToken::Start {
                name: "table-row",
                attrs,
                empty: false,
            } if in_table && rows.len() < MAX_ROWS => {
                in_row = true;
                cur_row.clear();
                row_repeat = get_attr(attrs, "number-rows-repeated")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1)
                    .min(MAX_ROWS - rows.len());
            }
            XmlToken::End("table-row") if in_row => {
                if cur_row.iter().any(|c| !c.text.is_empty()) {
                    let cost = cur_row
                        .iter()
                        .map(|c| std::mem::size_of::<Cell>() + c.text.len())
                        .sum::<usize>();
                    for _ in 0..row_repeat {
                        if cost > remaining {
                            remaining = 0;
                            break;
                        }
                        remaining -= cost;
                        if rows.len() >= MAX_ROWS {
                            break;
                        }
                        row_num += 1;
                        rows.push(SheetRow {
                            row_num,
                            cells: cur_row.clone(),
                        });
                    }
                } else {
                    row_num += row_repeat as u32;
                }
                in_row = false;
            }
            XmlToken::Start {
                name: "table-cell" | "covered-table-cell",
                attrs,
                empty,
            } if in_row => {
                let rep = get_attr(attrs, "number-columns-repeated")
                    .and_then(|v| v.parse::<usize>().ok())
                    .unwrap_or(1);
                if empty {
                    let take = rep.min(MAX_COLS.saturating_sub(cur_row.len()));
                    for _ in 0..take {
                        cur_row.push(Cell::empty());
                    }
                } else {
                    in_cell = true;
                    cell_repeat = rep;
                    cell_text.clear();
                }
            }
            XmlToken::End("table-cell" | "covered-table-cell") if in_cell => {
                let val = std::mem::take(&mut cell_text);
                let numeric = !val.is_empty() && val.trim().parse::<f64>().is_ok();
                let take = cell_repeat.min(MAX_COLS.saturating_sub(cur_row.len()));
                for _ in 0..take {
                    cur_row.push(Cell {
                        text: val.clone(),
                        numeric,
                        col_span: 1,
                        ..Default::default()
                    });
                }
                in_cell = false;
                in_p = false;
            }
            XmlToken::Start {
                name: "p",
                empty: false,
                ..
            } if in_cell => {
                if !cell_text.is_empty() && cell_text.len() < 4096 {
                    cell_text.push('\n');
                }
                in_p = true;
            }
            XmlToken::End("p") => in_p = false,
            XmlToken::Text(t) if in_p && cell_text.len() < 4096 => {
                let decoded = decode_xml_entities(t);
                cell_text.push_str(
                    &decoded[..decoded
                        .floor_char_boundary((4096 - cell_text.len()).min(decoded.len()))],
                );
            }
            _ => {}
        }
    }
    tables
}

#[cfg(debug_assertions)]
pub(crate) fn demo_workbook() -> NativeOfficeDoc {
    let header = |text: &str| Cell {
        text: text.into(),
        numeric: false,
        bold: true,
        italic: false,
        header_fill: true,
        col_span: 1,
    };
    let text_cell = |text: &str| Cell {
        text: text.into(),
        numeric: false,
        bold: false,
        italic: false,
        header_fill: false,
        col_span: 1,
    };
    let num_cell = |text: &str| Cell {
        text: text.into(),
        numeric: true,
        bold: false,
        italic: false,
        header_fill: false,
        col_span: 1,
    };
    let rows = vec![
        SheetRow {
            row_num: 1,
            cells: vec![
                header("Scheduler"),
                header("Workload"),
                header("Avg Wait (ms)"),
                header("Turnaround (ms)"),
                header("Throughput (jobs/s)"),
                header("Context Switches"),
            ],
        },
        SheetRow {
            row_num: 2,
            cells: vec![
                text_cell("FIFO"),
                text_cell("CPU-bound"),
                num_cell("14.2"),
                num_cell("28.6"),
                num_cell("412"),
                num_cell("18"),
            ],
        },
        SheetRow {
            row_num: 3,
            cells: vec![
                text_cell("Round Robin (4ms)"),
                text_cell("CPU-bound"),
                num_cell("6.8"),
                num_cell("21.4"),
                num_cell("468"),
                num_cell("142"),
            ],
        },
        SheetRow {
            row_num: 4,
            cells: vec![
                text_cell("Round Robin (8ms)"),
                text_cell("Mixed I/O"),
                num_cell("5.1"),
                num_cell("18.9"),
                num_cell("519"),
                num_cell("84"),
            ],
        },
        SheetRow {
            row_num: 5,
            cells: vec![
                text_cell("SJF (Preemptive)"),
                text_cell("Mixed I/O"),
                num_cell("3.4"),
                num_cell("14.7"),
                num_cell("584"),
                num_cell("63"),
            ],
        },
        SheetRow {
            row_num: 6,
            cells: vec![
                text_cell("MLFQ (3 queues)"),
                text_cell("Interactive"),
                num_cell("2.1"),
                num_cell("12.3"),
                num_cell("631"),
                num_cell("97"),
            ],
        },
        SheetRow {
            row_num: 7,
            cells: vec![
                text_cell("CFS (vruntime)"),
                text_cell("Interactive"),
                num_cell("2.4"),
                num_cell("12.8"),
                num_cell("618"),
                num_cell("105"),
            ],
        },
        SheetRow {
            row_num: 8,
            cells: vec![
                text_cell("Lottery (fair)"),
                text_cell("Mixed I/O"),
                num_cell("4.9"),
                num_cell("17.6"),
                num_cell("534"),
                num_cell("112"),
            ],
        },
        SheetRow {
            row_num: 9,
            cells: vec![
                text_cell("Stride"),
                text_cell("CPU-bound"),
                num_cell("4.3"),
                num_cell("16.5"),
                num_cell("556"),
                num_cell("91"),
            ],
        },
    ];
    let (col_count, col_widths) = compute_column_layout(&rows, &HashMap::new());
    let empty_sheet = |name: &str| Sheet {
        name: name.into(),
        rows: Arc::new(Vec::new()),
        col_widths: Arc::new(Vec::new()),
        col_count: 0,
        loaded: true,
        loading: false,
        xlsx: None,
    };
    NativeOfficeDoc::Workbook(vec![
        Sheet {
            name: "Benchmarks".into(),
            rows: Arc::new(rows),
            col_widths: Arc::new(col_widths),
            col_count,
            loaded: true,
            loading: false,
            xlsx: None,
        },
        empty_sheet("Summary"),
        empty_sheet("Raw Trace"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn absurd_cell_references_do_not_overflow() {
        for cell in [
            "ZZZZZZZZZZZZZZZZZZZZZZZZ1",
            "A99999999999999999999",
            "",
            "1",
            "é",
        ] {
            parse_cell_ref(cell);
            col_index_from_ref(cell);
        }
        assert_eq!(col_index_from_ref("AB3"), Some(27));
    }

    #[test]
    fn ods_repetitions_respect_the_combined_workbook_limit() {
        let cell = "日".repeat(5000);
        let table = format!(
            r#"<table:table><table:table-row table:number-rows-repeated="500"><table:table-cell table:number-columns-repeated="24"><text:p>{cell}</text:p></table:table-cell></table:table-row></table:table>"#
        );
        let sheets = parse_ods_tables(&table.repeat(3));
        assert!(!sheets[0].1.is_empty());
        let mut bytes = 0;
        for (_, rows) in sheets {
            for row in rows {
                for cell in row.cells {
                    assert!(cell.text.len() <= 4096);
                    bytes += cell.text.len();
                }
            }
        }
        assert!(bytes <= 16 * 1024 * 1024);
        assert_eq!(
            parse_ods_tables(&"<table:table></table:table>".repeat(100)).len(),
            64
        );
    }
    #[test]
    fn parses_xlsx_xml_with_styles_merges_and_widths() {
        let shared = parse_shared_strings(
            r#"<sst><si><t>Module</t></si><si><r><t>Mark </t></r><r><t>&amp; Grade</t></r></si></sst>"#,
        );
        assert_eq!(shared, vec!["Module", "Mark & Grade"]);
        let styles = parse_xlsx_styles(
            r#"<styleSheet>
                <fonts><font/><font><b/></font></fonts>
                <fills><fill/><fill><patternFill patternType="solid"><fgColor rgb="FF1F4E78"/></patternFill></fill></fills>
                <cellXfs><xf fontId="0" fillId="0"/><xf fontId="1" fillId="1"/></cellXfs>
            </styleSheet>"#,
        );
        assert!(styles[1].bold && styles[1].header_fill);
        let (sheet, hints) = parse_xlsx_sheet(
            r#"<worksheet>
                <cols><col min="1" max="1" width="22"/><col min="2" max="2" width="48"/></cols>
                <sheetData>
                    <row r="1"><c r="A1" t="s" s="1"><v>0</v></c><c r="C1" t="s"><v>1</v></c></row>
                    <row r="2"><c r="A2" t="inlineStr"><is><t>CS101</t></is></c><c r="B2"><v>85.0</v></c><c r="C2"><v>72.345</v></c></row>
                </sheetData>
                <mergeCells><mergeCell ref="A1:B1"/></mergeCells>
            </worksheet>"#,
            &shared,
            &styles,
        );
        assert_eq!(sheet.len(), 2);
        assert_eq!(sheet[0].cells[0].text, "Module");
        assert!(sheet[0].cells[0].bold && sheet[0].cells[0].header_fill);
        assert_eq!(sheet[0].cells[0].col_span, 2);
        assert_eq!(sheet[0].cells[1].col_span, 0);
        assert_eq!(sheet[0].cells[2].text, "Mark & Grade");
        assert_eq!(sheet[1].cells[0].text, "CS101");
        assert_eq!(sheet[1].cells[1].text, "85");
        assert!(sheet[1].cells[1].numeric);
        assert_eq!(sheet[1].cells[2].text, "72.34");
        assert!(hints.get(&1).copied().unwrap_or(0.0) > hints.get(&0).copied().unwrap_or(0.0));
        assert_eq!(col_letter(0), "A");
        assert_eq!(col_letter(25), "Z");
        assert_eq!(col_letter(26), "AA");
    }

    #[test]
    fn parses_ods_xml_correctly() {
        let tables = parse_ods_tables(
            r#"<office:document-content><office:body><office:spreadsheet>
                <table:table table:name="Grades">
                    <table:table-row>
                        <table:table-cell><text:p>Name</text:p></table:table-cell>
                        <table:table-cell table:number-columns-repeated="2"><text:p>Score</text:p></table:table-cell>
                    </table:table-row>
                </table:table>
            </office:spreadsheet></office:body></office:document-content>"#,
        );
        assert_eq!(tables.len(), 1);
        assert_eq!(tables[0].0, "Grades");
        assert_eq!(
            tables[0].1[0]
                .cells
                .iter()
                .map(|c| c.text.as_str())
                .collect::<Vec<_>>(),
            vec!["Name", "Score", "Score"]
        );
    }
}

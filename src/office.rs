use anyhow::{Context, Result, bail};
use calamine::{Data, Reader, open_workbook_auto};
use std::{
    path::Path,
    sync::{Arc, Mutex},
};
type ReaderHandle = Arc<Mutex<calamine::Sheets<std::io::BufReader<std::fs::File>>>>;

#[derive(Clone)]
pub struct Sheet {
    pub name: String,
    pub rows: Arc<Vec<Vec<String>>>,
    pub loaded: bool,
    loading: bool,
    reader: Option<ReaderHandle>,
}

#[derive(Clone)]
pub enum NativeOfficeDoc {
    Workbook(Vec<Sheet>),
}

/// Spreadsheets render natively as interactive tabbed grids via `calamine`.
/// Word & PowerPoint documents convert on the fly to cached PDFs so they get
/// pixel-perfect 220-DPI rendering with click-and-drag text selection.
pub fn is_native_office(kind: &str) -> bool {
    matches!(kind, "XLSX" | "XLS" | "ODS")
}

pub fn parse_office_file(
    source: &Path,
    _topic_id: u64,
    _revision: &str,
    kind: &str,
) -> Result<NativeOfficeDoc> {
    match kind {
        "XLSX" | "XLS" | "ODS" => parse_workbook_file(source).map(NativeOfficeDoc::Workbook),
        _ => bail!("Unsupported native Office format: {kind}"),
    }
}

fn parse_workbook_file(source: &Path) -> Result<Vec<Sheet>> {
    let wb = open_workbook_auto(source).context("Could not open spreadsheet")?;
    let names = wb.sheet_names().to_vec();
    let reader = Arc::new(Mutex::new(wb));
    let mut sheets: Vec<_> = names
        .into_iter()
        .map(|name| Sheet {
            name,
            rows: Default::default(),
            loaded: false,
            loading: false,
            reader: Some(reader.clone()),
        })
        .collect();
    let first = sheets
        .first_mut()
        .context("Spreadsheet contains no worksheets")?;
    first.load()?;
    Ok(sheets)
}
impl Sheet {
    pub fn load(&mut self) -> Result<()> {
        if self.loaded {
            return Ok(());
        }
        let Some(reader) = self.reader.as_ref() else {
            return Ok(());
        };
        let range = reader
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .worksheet_range(&self.name)
            .context("Unable to read worksheet")?;
        let mut rows = Vec::new();
        for r in range.rows().take(500) {
            let cells: Vec<String> = r
                .iter()
                .take(24)
                .map(|c| match c {
                    Data::Empty => String::new(),
                    Data::String(s) => s.clone(),
                    Data::Float(f) => {
                        if f.fract().abs() < 1e-9 {
                            format!("{}", *f as i64)
                        } else {
                            format!("{f:.2}")
                        }
                    }
                    Data::Int(i) => i.to_string(),
                    Data::Bool(b) => b.to_string(),
                    other => other.to_string(),
                })
                .collect();
            if cells.iter().any(|c| !c.is_empty()) {
                rows.push(cells);
            }
        }

        self.rows = Arc::new(rows);
        self.loaded = true;
        self.loading = false;
        self.reader = None;
        Ok(())
    }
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

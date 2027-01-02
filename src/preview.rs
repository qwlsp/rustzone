use crate::cache;
use anyhow::{Context, Result, bail};
#[cfg(not(target_os = "android"))]
use mupdf::{Colorspace, Document as MuDocument, Matrix, TextExtractOptions};
use rune::{ImageCache, Pixels};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, OnceLock},
};

#[cfg(not(target_os = "android"))]
fn open_pdf(path: &Path) -> Result<MuDocument> {
    // MuPDF accepts native path bytes on Unix and requires UTF-8 on Windows.
    #[cfg(windows)]
    let path = path.to_str().context("PDF path is not valid Unicode")?;
    Ok(MuDocument::open(path)?)
}

static CONVERSION_LOCKS: OnceLock<Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>> = OnceLock::new();
static IMAGES: Mutex<std::sync::Weak<ImageCache>> = Mutex::new(std::sync::Weak::new());
pub(crate) fn register_image_cache(cache: &Arc<ImageCache>) {
    *IMAGES.lock().unwrap_or_else(|e| e.into_inner()) = Arc::downgrade(cache);
}

/// Raw pixels show immediately; filtered mip levels replace them asynchronously.
/// Pixels' live source wakes the windows displaying the page when mips are ready.
fn pdf_pixels(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Pixels {
    let bytes: Arc<[u8]> = rgba.into();
    let pixels = Pixels::from_shared(width, height, Arc::clone(&bytes));
    let cache = IMAGES.lock().unwrap_or_else(|e| e.into_inner()).upgrade();
    #[cfg(test)]
    let cache = cache.or_else(|| Some(Arc::new(ImageCache::new(Arc::new(|| {})))));
    if let Some(cache) = cache {
        cache.rgba_into(&pixels, width, height, bytes);
    }
    pixels
}

/// A page as rendered, before it is handed to the view.
pub struct Raster {
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
}

impl Raster {
    pub(crate) fn new(width: u32, height: u32, rgba: impl Into<Arc<[u8]>>) -> Self {
        Self {
            width,
            height,
            rgba: rgba.into(),
        }
    }

    pub fn size(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// The whole page as one image, for small previews.
    pub fn into_pixels(self) -> Pixels {
        pdf_pixels(self.width, self.height, self.rgba)
    }

    /// The page cut into tiles, for the zoomable reader.
    pub fn tiles(&self) -> PageImage {
        let (w, h) = self.size();
        let row = w as usize * 4;
        let mut tiles = Vec::new();
        for y in (0..h).step_by(TILE_SIDE as usize) {
            for x in (0..w).step_by(TILE_SIDE as usize) {
                let (tw, th) = (TILE_SIDE.min(w - x), TILE_SIDE.min(h - y));
                let mut rgba = Vec::with_capacity(tw as usize * th as usize * 4);
                for line in y..y + th {
                    let at = line as usize * row + x as usize * 4;
                    rgba.extend_from_slice(&self.rgba[at..at + tw as usize * 4]);
                }
                tiles.push(Tile {
                    rect: [x, y, tw, th],
                    pixels: pdf_pixels(tw, th, rgba),
                });
            }
        }
        PageImage {
            size: (w, h),
            tiles,
        }
    }
}

/// Side of a page tile in pixels, 1 MiB each.
const TILE_SIDE: u32 = 512;

/// One page in the reader. Only tiles on screen reach the GPU. A zoomed page is up to
/// 72 MB, and uploading it whole can exhaust the memory window the GPU driver copies
/// through (256 MB on many cards), which stalls the UI for seconds.
pub struct PageImage {
    size: (u32, u32),
    tiles: Vec<Tile>,
}

struct Tile {
    /// `[x, y, width, height]` in page pixels.
    rect: [u32; 4],
    pixels: Pixels,
}

impl PageImage {
    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    /// Each tile with its `[x, y, width, height]` in points on a page drawn at `page`.
    pub fn place(&self, page: (f32, f32)) -> impl Iterator<Item = ([f32; 4], &Pixels)> {
        let (sx, sy) = (page.0 / self.size.0 as f32, page.1 / self.size.1 as f32);
        self.tiles.iter().map(move |tile| {
            let [x, y, w, h] = tile.rect.map(|v| v as f32);
            ([x * sx, y * sy, w * sx, h * sy], &tile.pixels)
        })
    }
}

pub const INITIAL_RENDER_PAGES: usize = 4;
pub const PAGE_CHUNK_SIZE: usize = 4;
#[cfg(target_os = "android")]
pub const MAX_CACHED_PREVIEW_PAGES: usize = 12;
#[cfg(not(target_os = "android"))]
pub const MAX_CACHED_PREVIEW_PAGES: usize = 32;
pub const MAX_CACHED_PREVIEW_BYTES: usize = if cfg!(target_os = "android") {
    32 * 1024 * 1024
} else {
    192 * 1024 * 1024
};

pub fn preview_display_scale(display_scale: f32) -> f32 {
    if display_scale.is_finite() && display_scale > 0.0 {
        display_scale
    } else {
        1.0
    }
}

/// Snap the layout width to whole physical pixels, matching the PDF raster.
pub fn preview_page_width(viewport_w: f32, zoom: f32, display_scale: f32) -> f32 {
    let density = preview_display_scale(display_scale);
    let display_w = (viewport_w.max(240.0) * zoom.max(0.25)).max(160.0);
    (display_w * density).round().max(1.0) / density
}

pub fn preview_page_height(page_w: f32, aspect: f32, display_scale: f32) -> f32 {
    let density = preview_display_scale(display_scale);
    (page_w * aspect * density).round().max(1.0) / density
}

/// Rasterize vector text at its final device size, without a second resampling pass.
pub fn preview_target_width_px(viewport_w: f32, zoom: f32, display_scale: f32) -> f32 {
    let density = preview_display_scale(display_scale);
    (preview_page_width(viewport_w, zoom, density) * density)
        .round()
        .clamp(
            1.0,
            if cfg!(target_os = "android") {
                2400.
            } else {
                8190.
            },
        )
}

pub fn preview_resolution_changed(rendered_width: f32, target_width: f32) -> bool {
    (rendered_width - target_width).abs() >= (rendered_width * 0.02).max(2.0)
}

/// Bound individual page allocations and texture dimensions, not PDF point scale.
fn bounded_raster_width(target: f32, aspect: f32) -> f32 {
    // MuPDF rounds transformed page edges outward. Leave room for that rounding
    // within the image decoder's 8192-pixel texture limit.
    let max_side = 8190.0;
    let aspect = aspect.max(0.01);
    let max_pixels: f32 = if cfg!(target_os = "android") {
        2_750_000.0
    } else {
        18_000_000.0
    };
    target
        .clamp(1.0, max_side)
        .min(max_side / aspect)
        .min((max_pixels / aspect).sqrt())
        .floor()
        .max(1.0)
}

/// The widest any page is rasterized, however far the reader zooms in. Past it a new
/// raster would be identical.
pub fn widest_raster(aspects: impl Iterator<Item = f32>) -> f32 {
    let widest_page = aspects.fold(f32::INFINITY, f32::min);
    bounded_raster_width(
        f32::MAX,
        if widest_page.is_finite() {
            widest_page
        } else {
            1.414
        },
    )
}

/// Computes the 0-based active page index for the floating page indicator.
/// Interpolates the probe point from the top of the viewport at scroll=0 to the bottom of the
/// document at max_scroll so short landscape slides still start at `1 / N` and reach `N / N`
/// when scrolled to the end.
pub fn compute_page_indicator(
    offset_y: f32,
    viewport_h: f32,
    bottom_pad: f32,
    page_bottoms: &[f32],
) -> usize {
    let total_pages = page_bottoms.len();
    if total_pages <= 1 {
        return 0;
    }
    let doc_h = page_bottoms[total_pages - 1];
    let total_content_h = doc_h + bottom_pad.max(0.0);
    let max_scroll = (total_content_h - viewport_h).max(0.0);
    if max_scroll > 1.0 && offset_y >= max_scroll - 2.0 {
        return total_pages - 1;
    }
    let frac = if max_scroll > 1.0 {
        (offset_y / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let visible_doc_h = (viewport_h - bottom_pad.max(0.0)).max(0.0);
    let probe_y = (offset_y.max(0.0) + frac * visible_doc_h).min((doc_h - 0.5).max(0.0));
    page_bottoms
        .partition_point(|&b| b <= probe_y)
        .min(total_pages - 1)
}

/// Returns `(visible_range, desired_range)` as half-open page index ranges `[start, end)`.
pub fn compute_visible_and_desired_range(
    offset_y: f32,
    viewport_h: f32,
    page_bottoms: &[f32],
) -> ((usize, usize), (usize, usize)) {
    let total_pages = page_bottoms.len();
    if total_pages == 0 {
        return ((0, 0), (0, 0));
    }
    let top_y = offset_y.max(0.0);
    let bot_y = top_y + viewport_h.max(400.0);
    let first_vis = page_bottoms
        .partition_point(|&b| b <= top_y)
        .min(total_pages - 1);
    let last_vis = page_bottoms
        .partition_point(|&b| b <= bot_y)
        .min(total_pages - 1);
    let vis_end = (last_vis + 1).min(total_pages);
    let want_start = first_vis.saturating_sub(1);
    let want_end = (last_vis + 3).min(total_pages);
    ((first_vis, vis_end), (want_start, want_end))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfWord {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PdfLink {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub uri: String,
    pub dest_page: Option<usize>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PdfPageLayout {
    pub aspect: f32,
    pub words: Vec<PdfWord>,
    #[serde(default)]
    pub links: Vec<PdfLink>,
}

impl PdfPageLayout {
    pub fn plain_text(&self) -> String {
        self.words
            .iter()
            .map(|w| w.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub fn hit_word_exact(&self, nx: f32, ny: f32) -> Option<usize> {
        self.words.iter().position(|w| {
            nx >= w.x0 - 0.006 && nx <= w.x1 + 0.006 && ny >= w.y0 - 0.004 && ny <= w.y1 + 0.004
        })
    }

    pub fn hit_word(&self, nx: f32, ny: f32) -> Option<usize> {
        if let Some(ix) = self.hit_word_exact(nx, ny) {
            return Some(ix);
        }
        self.words
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                let da =
                    ((a.x0 + a.x1) * 0.5 - nx).powi(2) + (((a.y0 + a.y1) * 0.5 - ny) * 3.0).powi(2);
                let db =
                    ((b.x0 + b.x1) * 0.5 - nx).powi(2) + (((b.y0 + b.y1) * 0.5 - ny) * 3.0).powi(2);
                da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
            })
            .map(|(ix, _)| ix)
    }

    pub fn hit_link(&self, nx: f32, ny: f32) -> Option<&PdfLink> {
        self.links
            .iter()
            .find(|l| nx >= l.x0 && nx <= l.x1 && ny >= l.y0 && ny <= l.y1)
    }

    /// Returns true if two words sit on the same visual horizontal line.
    fn same_line(a: &PdfWord, b: &PdfWord) -> bool {
        let a_h = (a.y1 - a.y0).max(0.008);
        let b_h = (b.y1 - b.y0).max(0.008);
        let tol = a_h.max(b_h) * 0.65;
        let a_cy = (a.y0 + a.y1) * 0.5;
        let b_cy = (b.y0 + b.y1) * 0.5;
        (a_cy - b_cy).abs() <= tol
    }

    /// Returns the inclusive `(start, end)` word index range for the visual line containing `word_ix`.
    pub fn line_range(&self, word_ix: usize) -> Option<(usize, usize)> {
        let anchor = self.words.get(word_ix)?;
        let mut start = word_ix;
        while start > 0 && Self::same_line(&self.words[start - 1], anchor) {
            start -= 1;
        }
        let mut end = word_ix;
        while end + 1 < self.words.len() && Self::same_line(&self.words[end + 1], anchor) {
            end += 1;
        }
        Some((start, end))
    }

    /// Merges selected words `[start..=end]` into one normalized `[x0, y0, x1, y1]` rect per line
    /// so rendering selection highlights stays fast even for large selections.
    pub fn selection_rects(&self, start: usize, end: usize) -> Vec<[f32; 4]> {
        if self.words.is_empty() || start > end || start >= self.words.len() {
            return Vec::new();
        }
        let end = end.min(self.words.len() - 1);
        let mut rects: Vec<[f32; 4]> = Vec::new();
        let mut cur_word = &self.words[start];
        let mut cur = [cur_word.x0, cur_word.y0, cur_word.x1, cur_word.y1];
        for w in &self.words[start + 1..=end] {
            if Self::same_line(cur_word, w) && w.x0 >= cur[0] - 0.02 {
                cur[0] = cur[0].min(w.x0);
                cur[1] = cur[1].min(w.y0);
                cur[2] = cur[2].max(w.x1);
                cur[3] = cur[3].max(w.y1);
            } else {
                rects.push(cur);
                cur = [w.x0, w.y0, w.x1, w.y1];
            }
            cur_word = w;
        }
        rects.push(cur);
        rects
    }

    /// Extracts clean text for the inclusive word range `[start..=end]`, preserving line breaks.
    pub fn extract_text(&self, start: usize, end: usize) -> String {
        if self.words.is_empty() || start > end || start >= self.words.len() {
            return String::new();
        }
        let end = end.min(self.words.len() - 1);
        let mut out = String::new();
        let mut prev: Option<&PdfWord> = None;
        for w in &self.words[start..=end] {
            if let Some(p) = prev {
                if Self::same_line(p, w) {
                    out.push(' ');
                } else {
                    out.push('\n');
                }
            }
            out.push_str(&w.text);
            prev = Some(w);
        }
        out
    }
}

pub mod archive;
pub(crate) mod listing;
pub mod media;

pub fn is_previewable(kind: &str) -> bool {
    media::supported(kind)
        || listing::supports(kind)
        || matches!(kind, "PDF" | "DOCX" | "PPTX" | "XLSX" | "ODS")
}

pub fn preview_target_dir(topic_id: u64, revision: &str) -> PathBuf {
    let safe_rev: String = if revision.is_empty() {
        "v0".into()
    } else {
        revision
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .take(32)
            .collect()
    };
    cache::cache_dir()
        .join("previews")
        .join(format!("{topic_id}-{safe_rev}"))
}

mod slides;
mod word;

/// Paths used to open a document before rendering its pages.
#[derive(Clone)]
pub enum PageSource {
    Pdf(PathBuf),
    Pptx(PathBuf),
    Docx(PathBuf),
}

#[derive(Clone)]
pub enum PageDocument {
    Pdf(PathBuf),
    Slides(Arc<slides::Slides>),
    Word(Arc<word::WordDoc>),
}

pub(crate) fn warm_slide_fonts() {
    static SCAN: std::sync::Once = std::sync::Once::new();
    SCAN.call_once(|| {
        deckcraft_fonts::FontDb::global().scan_in_background();
    });
}

fn straight_rgba(mut pixels: Vec<u8>) -> Vec<u8> {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        let alpha = u32::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for c in &mut pixel[..3] {
                *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    pixels
}
const INPUT_LIMIT: u64 = if cfg!(target_os = "android") {
    48 << 20
} else {
    256 << 20
};
fn office_bytes(path: &Path) -> Result<Vec<u8>> {
    use std::io::Read;
    let mut data = Vec::new();
    fs::File::open(path)?
        .take(INPUT_LIMIT + 1)
        .read_to_end(&mut data)?;
    anyhow::ensure!(
        data.len() as u64 <= INPUT_LIMIT,
        "Office document too large"
    );
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&data))?;
    anyhow::ensure!(zip.len() <= 16384, "Too many Office document parts");
    let mut remaining = INPUT_LIMIT * 2;
    for ix in 0..zip.len() {
        let entry = zip.by_index_raw(ix)?;
        remaining = remaining
            .checked_sub(entry.size())
            .ok_or_else(|| anyhow::anyhow!("Office document expands beyond preview limit"))?;
    }
    drop(zip);
    Ok(data)
}
impl PageSource {
    pub fn open(&self) -> Result<PageDocument> {
        match self {
            Self::Pdf(path) => Ok(PageDocument::Pdf(path.clone())),
            Self::Pptx(path) => {
                warm_slide_fonts();
                let deck = deckcraft_pptx::import(&office_bytes(path)?)
                    .map_err(|e| anyhow::anyhow!("Could not read PPTX presentation: {e}"))?;
                Ok(PageDocument::Slides(Arc::new(slides::Slides::new(deck)?)))
            }
            Self::Docx(path) => {
                let bytes = office_bytes(path)?;
                let doc = wordcraft_docx::read(&bytes)
                    .map_err(|e| anyhow::anyhow!("Could not read DOCX document: {e}"))?;
                drop(bytes);
                Ok(PageDocument::Word(Arc::new(word::WordDoc::new(doc)?)))
            }
        }
    }
}

impl PageDocument {
    pub fn aspects(&self) -> Result<(usize, Vec<f32>)> {
        match self {
            Self::Pdf(path) => inspect_pdf_aspects(path),
            Self::Slides(s) => Ok((s.len(), vec![s.aspect; s.len()])),
            Self::Word(doc) => Ok((doc.len(), doc.aspects())),
        }
    }

    // Text mode needs every page. Only the full reader requests this after first paint.
    pub fn layouts(&self, active: impl Fn() -> bool) -> Result<Vec<PdfPageLayout>> {
        match self {
            Self::Pdf(path) => inspect_pdf_layouts(path, active).map(|(_, layouts)| layouts),
            Self::Slides(s) => (0..s.len())
                .map(|i| {
                    anyhow::ensure!(active(), "Preview closed");
                    Ok(if i < 100 {
                        s.layout(i)
                    } else {
                        PdfPageLayout {
                            aspect: s.aspect,
                            words: vec![],
                            links: vec![],
                        }
                    })
                })
                .collect(),
            Self::Word(doc) => (0..doc.len())
                .map(|i| {
                    anyhow::ensure!(active(), "Preview closed");
                    Ok(if i < 100 {
                        doc.layout(i)
                    } else {
                        PdfPageLayout {
                            aspect: doc.aspect(i),
                            words: vec![],
                            links: vec![],
                        }
                    })
                })
                .collect(),
        }
    }

    pub fn stream(
        &self,
        indices: &[usize],
        width: f32,
        active: impl Fn() -> bool,
        mut on_page: impl FnMut(usize, Raster, f32) -> bool,
    ) -> Result<()> {
        match self {
            Self::Pdf(path) => stream_pdf_page_indices(path, indices, width, active, on_page),
            Self::Slides(s) => {
                // Render the opening window in bounded parallel chunks (1 on Android, 2 on desktop)
                // to cap peak RGBA slide memory while keeping initial slides responsive.
                let max_parallel = if cfg!(target_os = "android") { 1 } else { 2 };
                if max_parallel > 1
                    && indices.len() > 1
                    && indices.len() <= INITIAL_RENDER_PAGES
                    && active()
                {
                    let valid: Vec<usize> =
                        indices.iter().copied().filter(|&i| i < s.len()).collect();
                    for chunk in valid.chunks(max_parallel) {
                        if !active() {
                            break;
                        }
                        // Each page is shown as soon as it and those before it are ready.
                        let more = std::thread::scope(|scope| {
                            let tasks: Vec<_> = chunk
                                .iter()
                                .copied()
                                .map(|i| (i, scope.spawn(move || s.render(i, width))))
                                .collect();
                            for (i, task) in tasks {
                                let px = task
                                    .join()
                                    .map_err(|_| anyhow::anyhow!("Slide renderer failed"))??;
                                if !active() || !on_page(i, px, s.aspect) {
                                    return Ok(false);
                                }
                            }
                            anyhow::Ok(true)
                        })?;
                        if !more {
                            return Ok(());
                        }
                    }
                    return Ok(());
                }
                for &i in indices {
                    if !active() || (i < s.len() && !on_page(i, s.render(i, width)?, s.aspect)) {
                        break;
                    }
                }
                Ok(())
            }
            Self::Word(doc) => {
                let max_parallel = if cfg!(target_os = "android") { 1 } else { 2 };
                if max_parallel > 1
                    && indices.len() > 1
                    && indices.len() <= INITIAL_RENDER_PAGES
                    && active()
                {
                    let valid: Vec<usize> =
                        indices.iter().copied().filter(|&i| i < doc.len()).collect();
                    for chunk in valid.chunks(max_parallel) {
                        if !active() {
                            break;
                        }
                        let more = std::thread::scope(|scope| {
                            let tasks: Vec<_> = chunk
                                .iter()
                                .copied()
                                .map(|i| {
                                    (i, doc.aspect(i), scope.spawn(move || doc.render(i, width)))
                                })
                                .collect();
                            for (i, aspect, task) in tasks {
                                let px = task
                                    .join()
                                    .map_err(|_| anyhow::anyhow!("Word renderer failed"))??;
                                if !active() || !on_page(i, px, aspect) {
                                    return Ok(false);
                                }
                            }
                            anyhow::Ok(true)
                        })?;
                        if !more {
                            return Ok(());
                        }
                    }
                    return Ok(());
                }
                for &i in indices {
                    if !active()
                        || (i < doc.len() && !on_page(i, doc.render(i, width)?, doc.aspect(i)))
                    {
                        break;
                    }
                }
                Ok(())
            }
        }
    }
}

pub fn prepare_pages(
    source: &Path,
    topic_id: u64,
    revision: &str,
    kind: &str,
    cache_limit_mb: u64,
    active: impl Fn() -> bool,
) -> Result<PageSource> {
    anyhow::ensure!(active(), "Preview closed");
    if kind != "PDF" {
        anyhow::ensure!(
            fs::metadata(source)?.len() <= INPUT_LIMIT,
            "Preview input exceeds the size limit"
        );
    }
    match kind {
        "PDF" => return Ok(PageSource::Pdf(source.into())),
        "PPTX" => return Ok(PageSource::Pptx(source.into())),
        "DOCX" => return Ok(PageSource::Docx(source.into())),
        _ => {}
    }
    let previews_root = cache::cache_dir().join("previews");
    crate::api::private_dir(&previews_root)?;
    let target_dir = preview_target_dir(topic_id, revision);
    crate::api::private_dir(&target_dir)?;
    let converted_pdf = target_dir.join("converted.pdf");
    if converted_pdf.is_file() {
        // Touch a lightweight marker inside target_dir so its mtime reflects LRU access.
        let touch = target_dir.join(".lru");
        let _ = fs::write(&touch, b"");
        let _ = fs::remove_file(&touch);
        return Ok(PageSource::Pdf(converted_pdf));
    }

    // Deduplicate concurrent conversions of the same document (e.g. inline preview + full preview).
    let path_lock = {
        let map = CONVERSION_LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
        let mut guard = map.lock().unwrap_or_else(|e| e.into_inner());
        guard.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(
            guard
                .entry(converted_pdf.clone())
                .or_insert_with(|| Arc::new(Mutex::new(()))),
        )
    };
    let _conv_guard = path_lock.lock().unwrap_or_else(|e| e.into_inner());
    if converted_pdf.is_file() {
        return Ok(PageSource::Pdf(converted_pdf));
    }

    anyhow::ensure!(active(), "Preview closed");
    let pdf_bytes = if listing::supports(kind) {
        listing::render(source, kind)?
    } else {
        bail!("Inline preview is not supported for {kind} files. Use Open externally instead.")
    };

    anyhow::ensure!(active(), "Preview closed");
    let tmp_pdf = cache::unique_temp_path(&converted_pdf);
    if let Err(err) = fs::write(&tmp_pdf, &pdf_bytes)
        .and_then(|()| cache::rename_replacing(&tmp_pdf, &converted_pdf))
    {
        let _ = fs::remove_file(&tmp_pdf);
        return Err(err).context("Could not cache converted PDF");
    }

    if active() && cache_limit_mb > 0 {
        cache::maintain_previews(&target_dir, cache_limit_mb);
    }
    Ok(PageSource::Pdf(converted_pdf))
}

// PDF tasks run on dedicated threads. Each owns its native store, so closing
// the reader and stopping its worker also releases cached fonts and images.
#[cfg(not(target_os = "android"))]
fn init_pdf_worker() -> Result<()> {
    thread_local! { static READY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
    if !READY.get() {
        mupdf::context::init_thread_context(Some(32 * 1024 * 1024))?;
        READY.set(true);
    }
    Ok(())
}

/// Fast aspect-ratio-only inspection for inline thumbnails/previews (skips word/link extraction).
#[cfg(not(target_os = "android"))]
pub fn inspect_pdf_aspects(pdf_path: &Path) -> Result<(usize, Vec<f32>)> {
    with_pdf(pdf_path, |doc| {
        let total = doc
            .page_count()
            .map_err(|e| anyhow::anyhow!("MuPDF page_count failed: {e}"))?
            .max(0) as usize;
        // Large documents receive exact bounds from background layout and
        // completed rasters. Only sample cover and body before first paint.
        let mut aspects = Vec::with_capacity(total);
        for ix in 0..if total > 6 { 2 } else { total } {
            let aspect = doc
                .load_page(ix as i32)
                .ok()
                .and_then(|p| p.bounds().ok())
                .map(|b| ((b.y1 - b.y0).max(1.0) / (b.x1 - b.x0).max(1.0)).clamp(0.35, 2.5))
                .unwrap_or(1.414);
            aspects.push(aspect);
        }
        aspects.resize(total, aspects.last().copied().unwrap_or(1.414));
        Ok((total, aspects))
    })
}

#[cfg(target_os = "android")]
pub fn inspect_pdf_aspects(pdf_path: &Path) -> Result<(usize, Vec<f32>)> {
    let aspects = crate::android_bridge::pdf_inspect_aspects(pdf_path)?;
    let total = aspects.len();
    Ok((
        total,
        aspects.into_iter().map(|a| a.clamp(0.35, 2.5)).collect(),
    ))
}

/// Extracts all page aspect ratios, normalized word bounding boxes, and clickable links in-process
/// using bundled MuPDF on desktop or Android's native `PdfRenderer` on Android.
/// For very large PDFs (>100 pages), skips eager word extraction beyond page 100 to bound RAM.
#[cfg(not(target_os = "android"))]
fn inspect_pdf_layouts(
    pdf_path: &Path,
    active: impl Fn() -> bool,
) -> Result<(usize, Vec<PdfPageLayout>)> {
    const MAX_EAGER_TEXT_PAGES: usize = 100;
    with_pdf(pdf_path, |doc| {
        let total = doc
            .page_count()
            .map_err(|e| anyhow::anyhow!("MuPDF page_count failed: {e}"))?
            .max(0) as usize;
        let mut layouts = Vec::with_capacity(total);
        for ix in 0..total {
            anyhow::ensure!(active(), "Preview closed");
            let Ok(page) = doc.load_page(ix as i32) else {
                layouts.push(PdfPageLayout {
                    aspect: 1.414,
                    ..Default::default()
                });
                continue;
            };
            let bounds = page.bounds().unwrap_or(mupdf::Rect {
                x0: 0.0,
                y0: 0.0,
                x1: 595.0,
                y1: 842.0,
            });
            let w = (bounds.x1 - bounds.x0).max(1.0);
            let h = (bounds.y1 - bounds.y0).max(1.0);
            let aspect = (h / w).clamp(0.35, 2.5);

            let words = if ix < MAX_EAGER_TEXT_PAGES {
                page.words(TextExtractOptions::default())
                    .unwrap_or_default()
                    .into_iter()
                    .filter_map(|tw| {
                        let text = tw.text.trim().to_owned();
                        if text.is_empty() {
                            return None;
                        }
                        Some(PdfWord {
                            x0: ((tw.bounds.x0 - bounds.x0) / w).clamp(0.0, 1.0),
                            y0: ((tw.bounds.y0 - bounds.y0) / h).clamp(0.0, 1.0),
                            x1: ((tw.bounds.x1 - bounds.x0) / w).clamp(0.0, 1.0),
                            y1: ((tw.bounds.y1 - bounds.y0) / h).clamp(0.0, 1.0),
                            text,
                        })
                    })
                    .collect()
            } else {
                Vec::new()
            };

            let links = if ix < MAX_EAGER_TEXT_PAGES {
                page.links()
                    .into_iter()
                    .flatten()
                    .map(|l| PdfLink {
                        x0: ((l.bounds.x0 - bounds.x0) / w).clamp(0.0, 1.0),
                        y0: ((l.bounds.y0 - bounds.y0) / h).clamp(0.0, 1.0),
                        x1: ((l.bounds.x1 - bounds.x0) / w).clamp(0.0, 1.0),
                        y1: ((l.bounds.y1 - bounds.y0) / h).clamp(0.0, 1.0),
                        uri: l.uri,
                        dest_page: l.dest.map(|d| d.loc.page_number as usize),
                    })
                    .collect()
            } else {
                Vec::new()
            };

            layouts.push(PdfPageLayout {
                aspect,
                words,
                links,
            });
        }
        Ok((total, layouts))
    })
}

/// Renders a single PDF page directly in-memory via MuPDF
/// at physical pixel width `target_width_px`, bounded by the page allocation budget.
#[cfg(not(target_os = "android"))]
pub fn render_pdf_page(
    doc: &MuDocument,
    page_ix: usize,
    target_width_px: f32,
) -> Result<(Raster, f32)> {
    let page = doc
        .load_page(page_ix as i32)
        .map_err(|e| anyhow::anyhow!("MuPDF load_page({page_ix}) failed: {e}"))?;
    let bounds = page
        .bounds()
        .map_err(|e| anyhow::anyhow!("MuPDF page bounds failed: {e}"))?;
    let page_w_pts = (bounds.x1 - bounds.x0).max(1.0);
    let page_h_pts = (bounds.y1 - bounds.y0).max(1.0);
    let aspect = page_h_pts / page_w_pts;
    let raster_w = bounded_raster_width(target_width_px, aspect);
    let raster_h = (raster_w * aspect).round().max(1.0);
    // Align both page edges to the device grid. Fit-by-aspect after rasterization
    // can shrink a page by a fraction of a pixel and blur every text edge again.
    let sx = raster_w / page_w_pts;
    let sy = raster_h / page_h_pts;
    let matrix = Matrix::new(sx, 0.0, 0.0, sy, -bounds.x0 * sx, -bounds.y0 * sy);
    let pixmap = page
        .to_pixmap(&matrix, &Colorspace::device_rgb(), true, true)
        .map_err(|e| anyhow::anyhow!("MuPDF to_pixmap failed: {e}"))?;
    let width = pixmap.width().max(1);
    let height = pixmap.height().max(1);
    Ok((
        Raster::new(width, height, pixmap.samples()),
        (height as f32 / width as f32).clamp(0.35, 2.5),
    ))
}

/// Opens a PDF with MuPDF and streams rasters for the requested page indices.
/// Checks `should_continue()` BEFORE rendering each page so cancelled batches do zero wasted work.
#[cfg(not(target_os = "android"))]
pub fn stream_pdf_page_indices(
    pdf_path: &Path,
    page_indices: &[usize],
    target_width_px: f32,
    should_continue: impl Fn() -> bool,
    mut on_page: impl FnMut(usize, Raster, f32) -> bool,
) -> Result<()> {
    if page_indices.is_empty() || !should_continue() {
        return Ok(());
    }
    with_pdf(pdf_path, |doc| {
        let total = doc
            .page_count()
            .map_err(|e| anyhow::anyhow!("MuPDF page_count failed: {e}"))?
            .max(0) as usize;
        for &ix in page_indices {
            if !should_continue() {
                break;
            }
            if ix >= total {
                continue;
            }
            if let Ok((img, aspect)) = render_pdf_page(doc, ix, target_width_px)
                && !on_page(ix, img, aspect)
            {
                break;
            }
        }
        Ok(())
    })
}

/// Android implementation backed by `android.graphics.pdf.PdfRenderer` via JNI.
#[cfg(target_os = "android")]
fn inspect_pdf_layouts(
    pdf_path: &Path,
    active: impl Fn() -> bool,
) -> Result<(usize, Vec<PdfPageLayout>)> {
    let aspects = crate::android_bridge::pdf_inspect_aspects(pdf_path)?;
    let total = aspects.len();
    anyhow::ensure!(active(), "Preview closed");
    let mut layouts: Vec<_> = aspects
        .into_iter()
        .map(|aspect| PdfPageLayout {
            aspect: aspect.clamp(0.35, 2.5),
            ..Default::default()
        })
        .collect();
    for (ix, layout) in layouts.iter_mut().take(100).enumerate() {
        anyhow::ensure!(active(), "Preview closed");
        match crate::android_bridge::pdf_page_layout(pdf_path, ix) {
            Ok(Some(page)) => *layout = page,
            Ok(None) => break,
            Err(_) => continue,
        }
    }
    Ok((total, layouts))
}

/// Android implementation backed by `android.graphics.pdf.PdfRenderer` via JNI.
/// Checks `should_continue()` BEFORE rendering each page so cancelled batches never contend on
/// `PdfRendererHelper`'s synchronized lock.
#[cfg(target_os = "android")]
pub fn stream_pdf_page_indices(
    pdf_path: &Path,
    page_indices: &[usize],
    target_width_px: f32,
    should_continue: impl Fn() -> bool,
    mut on_page: impl FnMut(usize, Raster, f32) -> bool,
) -> Result<()> {
    if page_indices.is_empty() || !should_continue() {
        return Ok(());
    }
    for &ix in page_indices {
        if !should_continue() {
            break;
        }
        // Kotlin applies the pixel limit using the actual open page dimensions.
        let width_px = target_width_px.clamp(128., 2400.) as u32;
        let rendered =
            crate::android_bridge::pdf_render_page(pdf_path, ix, width_px).or_else(|_| {
                if !should_continue() {
                    return Err(anyhow::anyhow!("cancelled"));
                }
                let fallback_w = (width_px / 2).max(512);
                crate::android_bridge::pdf_render_page(pdf_path, ix, fallback_w)
            });
        if let Ok((w, h, rgba)) = rendered {
            let aspect = (h.max(1) as f32 / w.max(1) as f32).clamp(0.35, 2.5);
            let img = Raster::new(w, h, rgba);
            if !on_page(ix, img, aspect) {
                break;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_rgba_conversion_reuses_the_allocation() {
        let data = vec![64, 0, 128, 128, 1, 2, 3, 255];
        let ptr = data.as_ptr();
        let straight = straight_rgba(data);
        assert_eq!(ptr, straight.as_ptr());
        assert_eq!(straight, [128, 0, 255, 128, 1, 2, 3, 255]);
    }
    #[test]
    fn pdf_pages_gain_filtered_mipmaps_without_losing_the_full_resolution() {
        let pixels = pdf_pixels(256, 256, vec![255; 256 * 256 * 4]);
        assert_eq!(pixels.size(), (256, 256));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while pixels.with_rgba(|_, _, _| ()).is_some() {
            assert!(
                std::time::Instant::now() < deadline,
                "PDF mipmaps did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(pixels.size(), (256, 256));
    }

    #[test]
    fn page_tiles_are_small_and_rebuild_the_page_exactly() {
        let (w, h) = (1300u32, 700u32);
        let rgba: Vec<u8> = (0..w * h).flat_map(|i| i.to_le_bytes()).collect();
        let page = Raster::new(w, h, rgba.clone()).tiles();
        assert_eq!(page.size(), (w, h));
        let mut covered = 0;
        for tile in &page.tiles {
            let [x, y, tw, th] = tile.rect;
            assert!(tw <= TILE_SIDE && th <= TILE_SIDE);
            covered += tw * th;
            // The raw bytes are replaced by mipmaps in the background.
            tile.pixels.with_rgba(|_, _, bytes| {
                let at = ((y * w + x) * 4) as usize;
                assert_eq!(bytes[..4], rgba[at..at + 4]);
                let last = (((y + th - 1) * w + x + tw - 1) * 4) as usize;
                assert_eq!(bytes[bytes.len() - 4..], rgba[last..last + 4]);
            });
        }
        assert_eq!(covered, w * h);
        let right = page.place((650.0, 350.0)).map(|([x, _, w, _], _)| x + w);
        assert!((right.fold(0.0, f32::max) - 650.0).abs() < 0.01);
    }

    #[test]
    fn pdf_resolution_tracks_display_density_viewport_and_zoom() {
        assert_eq!(preview_target_width_px(1000.0, 1.0, 1.0), 1000.0);
        assert_eq!(preview_target_width_px(1000.0, 1.0, 2.0), 2000.0);
        assert_eq!(preview_target_width_px(1000.0, 1.0, 3.0), 3000.0);
        assert_eq!(preview_target_width_px(2000.0, 1.0, 2.0), 4000.0);
        assert_eq!(preview_target_width_px(1000.0, 2.0, 2.0), 4000.0);
        assert_eq!(preview_target_width_px(1000.0, 1.0, f32::NAN), 1000.0);
        assert_eq!(preview_target_width_px(2552.0, 0.25, 1.0), 638.0);
        for aspect in [0.5, 1.414, 4.0, 20.0] {
            let width = bounded_raster_width(8192.0, aspect);
            let max_pixels = if cfg!(target_os = "android") {
                2_750_000.0
            } else {
                24_000_000.0
            };
            assert!(width <= 8192.0 && width * aspect <= 8192.0);
            assert!(width * width * aspect <= max_pixels);
        }
    }

    #[test]
    fn settled_pdf_zoom_refreshes_in_both_directions_and_matches_layout_pixels() {
        assert!(preview_resolution_changed(2000.0, 1000.0));
        assert!(preview_resolution_changed(1000.0, 2000.0));
        assert!(!preview_resolution_changed(1000.0, 1000.0));
        for density in [1.0, 1.25, 1.5, 2.0, 3.0] {
            let width = preview_page_width(1273.0, 0.78, density);
            let pixels = width * density;
            assert!((pixels - pixels.round()).abs() < 0.001);
            assert!((preview_target_width_px(1273.0, 0.78, density) - pixels).abs() < 0.001);
            let height = preview_page_height(width, 0.5625, density);
            assert!((height * density - (pixels * 0.5625).round()).abs() < 0.001);
        }
        assert_eq!(preview_page_height(160.0, 0.5625, 1.0), 90.0);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn pdf_raster_honors_high_resolution_beyond_the_old_point_scale_cap() {
        let pdf = listing::plain_text_to_pdf("Sharp small text at high DPI");
        let path =
            std::env::temp_dir().join(format!("rustzone-dpi-test-{}.pdf", std::process::id()));
        fs::write(&path, pdf).unwrap();
        init_pdf_worker().unwrap();
        let doc = open_pdf(path.as_path()).unwrap();
        let (small, _) = render_pdf_page(&doc, 0, 638.0).unwrap();
        let (normal, _) = render_pdf_page(&doc, 0, 1200.0).unwrap();
        let (hidpi, _) = render_pdf_page(&doc, 0, 3600.0).unwrap();
        drop(doc);
        fs::remove_file(path).unwrap();
        assert_eq!(small.size().0, 638);
        assert_eq!(normal.size().0, 1200);
        assert_eq!(hidpi.size().0, 3600);
        assert!(hidpi.size().1 >= normal.size().1 * 2);
    }

    #[test]
    fn recognizes_previewable_kinds_and_hits_words_and_links() {
        assert!(is_previewable("PDF"));
        assert!(is_previewable("PPTX"));
        assert!(is_previewable("DOCX"));
        assert!(is_previewable("ZIP"));
        assert!(!is_previewable("HTML"));

        let layout = PdfPageLayout {
            aspect: 0.5625,
            words: vec![
                PdfWord {
                    x0: 0.1,
                    y0: 0.1,
                    x1: 0.25,
                    y1: 0.15,
                    text: "Hello".into(),
                },
                PdfWord {
                    x0: 0.3,
                    y0: 0.1,
                    x1: 0.45,
                    y1: 0.15,
                    text: "World".into(),
                },
            ],
            links: vec![PdfLink {
                x0: 0.1,
                y0: 0.2,
                x1: 0.5,
                y1: 0.25,
                uri: "https://example.com".into(),
                dest_page: None,
            }],
        };
        assert_eq!(layout.plain_text(), "Hello World");
        assert_eq!(layout.hit_word_exact(0.15, 0.12), Some(0));
        assert_eq!(layout.hit_word_exact(0.80, 0.80), None);
        assert_eq!(layout.hit_word(0.15, 0.12), Some(0));
        assert_eq!(layout.hit_word(0.35, 0.12), Some(1));
        assert_eq!(layout.line_range(0), Some((0, 1)));
        assert_eq!(layout.selection_rects(0, 1), vec![[0.10, 0.10, 0.45, 0.15]]);
        assert_eq!(layout.extract_text(0, 1), "Hello World");
        assert_eq!(
            layout.hit_link(0.2, 0.22).map(|l| l.uri.as_str()),
            Some("https://example.com")
        );
    }

    #[test]
    fn converts_plain_text_in_process_to_readable_pdf() {
        let pdf_bytes = listing::plain_text_to_pdf("Hello RustZone Preview");
        assert!(pdf_bytes.starts_with(b"%PDF-"));

        let tmp =
            std::env::temp_dir().join(format!("rustzone-rtf-test-{}.pdf", std::process::id()));
        fs::write(&tmp, &pdf_bytes).unwrap();
        assert!(inspect_pdf_layouts(&tmp, || false).is_err());
        let (pages, layouts) = inspect_pdf_layouts(&tmp, || true).unwrap();
        #[cfg(not(target_os = "android"))]
        for _ in 0..3 {
            let path = tmp.clone();
            std::thread::spawn(move || {
                for width in [96.0, 144.0] {
                    let mut count = 0;
                    stream_pdf_page_indices(
                        &path,
                        &[0],
                        width,
                        || true,
                        |_, pixels, _| {
                            assert_eq!(pixels.size().0, width as u32);
                            count += 1;
                            true
                        },
                    )
                    .unwrap();
                    assert_eq!(count, 1);
                }
            })
            .join()
            .unwrap();
        }
        let _ = fs::remove_file(&tmp);

        assert_eq!(pages, 1);
        assert!(layouts[0].plain_text().contains("RustZone"));
    }

    #[test]
    fn page_indicator_reaches_first_and_last_page_for_short_landscape_slides() {
        // 20 landscape slides, each 225px tall (total 4500px), viewport 750px, bottom_pad 80px
        let bottoms: Vec<f32> = (1..=20).map(|i| i as f32 * 225.0).collect();
        let vp_h = 750.0;
        let pad = 80.0;
        let max_scroll = 4500.0 + pad - vp_h; // 3830.0

        assert_eq!(compute_page_indicator(0.0, vp_h, pad, &bottoms), 0);
        assert_eq!(compute_page_indicator(max_scroll, vp_h, pad, &bottoms), 19);
        assert_eq!(
            compute_page_indicator(max_scroll - 1.5, vp_h, pad, &bottoms),
            19
        );
        // Halfway through should be near the middle (page 10/11, index 9 or 10)
        let mid = compute_page_indicator(max_scroll * 0.5, vp_h, pad, &bottoms);
        assert!((9..=10).contains(&mid), "mid was {mid}");
    }

    #[test]
    fn visible_and_desired_range_includes_last_page_when_zoomed_out() {
        // 28 slides at 89% zoom, each 200px tall (total 5600px), viewport 800px
        let bottoms: Vec<f32> = (1..=28).map(|i| i as f32 * 200.0).collect();
        let ((vis_s, vis_e), (des_s, des_e)) =
            compute_visible_and_desired_range(4800.0, 800.0, &bottoms);
        assert_eq!(vis_s, 24);
        assert_eq!(vis_e, 28);
        assert_eq!(des_s, 23);
        assert_eq!(des_e, 28);
    }
}

#[cfg(not(target_os = "android"))]
thread_local! {
    static OPEN_PDF: std::cell::RefCell<Option<(PathBuf, MuDocument)>> =
        const { std::cell::RefCell::new(None) };
}

/// Drops any cached `MuDocument` held on the current worker thread (used by long-lived pools
/// like `INSPECTOR_POOL` so they don't permanently retain open PDFs across views).
pub(crate) fn release_thread_pdf(_doc: &PageDocument) {
    #[cfg(target_os = "android")]
    if let PageDocument::Pdf(path) = _doc {
        crate::android_bridge::close_pdf(path);
    }
    #[cfg(not(target_os = "android"))]
    OPEN_PDF.with(|slot| {
        slot.borrow_mut().take();
    });
}

#[cfg(not(target_os = "android"))]
fn with_pdf<T>(pdf_path: &Path, read: impl FnOnce(&MuDocument) -> Result<T>) -> Result<T> {
    // Initialize the context first so the thread-local document drops before it.
    init_pdf_worker()?;
    OPEN_PDF.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.as_ref().is_none_or(|(path, _)| path != pdf_path) {
            let doc =
                open_pdf(pdf_path).map_err(|e| anyhow::anyhow!("MuPDF could not open PDF: {e}"))?;
            *slot = Some((pdf_path.to_owned(), doc));
        }
        let (_, doc) = slot.as_ref().unwrap();
        read(doc)
    })
}

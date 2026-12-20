use super::{PdfLink, PdfPageLayout, PdfWord, bounded_raster_width, pdf_pixels};
use anyhow::{Result, ensure};
use rune::Pixels;
use wordcraft_doc::Document;
use wordcraft_layout::{DocLayout, LayoutCache, LayoutOptions, Placed};
use wordcraft_render::{RenderOptions, render_page};

pub struct WordDoc {
    doc: Document,
    layout: DocLayout,
    aspects: Vec<f32>,
}

impl WordDoc {
    pub(super) fn new(doc: Document) -> Result<Self> {
        let mut cache = LayoutCache::default();
        let layout = wordcraft_layout::layout(&doc, &mut cache, &LayoutOptions::default());
        ensure!(!layout.pages.is_empty(), "Document has no pages");
        let aspects: Vec<f32> = layout
            .pages
            .iter()
            .map(|p| {
                let w = p.w.max(1.0);
                let h = p.h.max(1.0);
                (h / w).clamp(0.35, 2.5)
            })
            .collect();
        Ok(Self {
            doc,
            layout,
            aspects,
        })
    }

    pub(super) fn len(&self) -> usize {
        self.layout.pages.len()
    }

    pub(super) fn aspects(&self) -> Vec<f32> {
        self.aspects.clone()
    }

    pub(super) fn aspect(&self, page: usize) -> f32 {
        self.aspects.get(page).copied().unwrap_or(1.414)
    }

    pub(super) fn render(&self, page_ix: usize, target: f32) -> Result<Pixels> {
        let page = self
            .layout
            .pages
            .get(page_ix)
            .ok_or_else(|| anyhow::anyhow!("Word page {page_ix} out of range"))?;
        let aspect = self.aspect(page_ix);
        let width = bounded_raster_width(target, aspect);
        let scale = (width / page.w.max(1.0)).max(0.1);
        let opts = RenderOptions::default();
        let image = render_page(&self.doc, page, scale, &opts);
        ensure!(image.width > 0 && image.height > 0, "Empty Word page image");
        let (w, h, rgba) = (
            image.width,
            image.height,
            super::straight_rgba(image.pixels),
        );
        Ok(pdf_pixels(w, h, rgba))
    }

    pub(super) fn layout(&self, page_ix: usize) -> PdfPageLayout {
        let Some(page) = self.layout.pages.get(page_ix) else {
            return PdfPageLayout::default();
        };
        let aspect = self.aspect(page_ix);
        let pw = page.w.max(1.0);
        let ph = page.h.max(1.0);
        let nx = |v: f32| (v / pw).clamp(0.0, 1.0);
        let ny = |v: f32| (v / ph).clamp(0.0, 1.0);
        let mut words = Vec::new();
        let mut links = Vec::new();

        for item in page
            .header
            .iter()
            .chain(page.items.iter())
            .chain(page.footer.iter())
        {
            let Placed::Lines {
                story,
                path,
                para,
                l0,
                l1,
                x,
                y,
                ..
            } = item
            else {
                continue;
            };
            let Some(paragraph) = self.doc.para(*story, path) else {
                continue;
            };
            let text = paragraph.text.as_str();
            let base_top = para.lines.get(*l0).map_or(0.0, |l| l.top);
            for line in para.lines.get(*l0..*l1).into_iter().flatten() {
                let y0 = ny(y + (line.top - base_top));
                let y1 = ny(y + (line.top - base_top) + line.height);
                if y1 <= y0 {
                    continue;
                }
                let mut word_start: Option<(f32, usize)> = None;
                let mut word_end_x = 0.0f32;
                let mut word_end_byte = 0usize;
                let mut link_run: Option<(String, f32, f32)> = None;

                let flush_word = |words: &mut Vec<PdfWord>,
                                  ws: &mut Option<(f32, usize)>,
                                  end_x: f32,
                                  end_byte: usize| {
                    if let Some((sx, sb)) = ws.take()
                        && let Some(slice) = text.get(sb..end_byte)
                    {
                        let trimmed = slice.trim();
                        let x0 = nx(x + sx);
                        let x1 = nx(x + end_x);
                        if !trimmed.is_empty() && x1 > x0 {
                            words.push(PdfWord {
                                x0,
                                y0,
                                x1,
                                y1,
                                text: trimmed.to_owned(),
                            });
                        }
                    }
                };
                let flush_link = |links: &mut Vec<PdfLink>, lr: &mut Option<(String, f32, f32)>| {
                    if let Some((uri, sx, ex)) = lr.take() {
                        let x0 = nx(x + sx);
                        let x1 = nx(x + ex);
                        if x1 > x0 {
                            links.push(PdfLink {
                                x0,
                                y0,
                                x1,
                                y1,
                                uri,
                                dest_page: None,
                            });
                        }
                    }
                };

                for (rel, ci) in (line.c0..line.c1).enumerate() {
                    let Some(cl) = para.clusters.get(ci) else {
                        continue;
                    };
                    let Some(&cx0) = line.xs.get(rel) else {
                        continue;
                    };
                    let Some(&cx1) = line.xs.get(rel + 1) else {
                        continue;
                    };
                    let slice = text.get(cl.start..cl.end).unwrap_or("");
                    let is_ws = slice.is_empty() || slice.chars().all(char::is_whitespace);
                    if is_ws {
                        flush_word(&mut words, &mut word_start, word_end_x, word_end_byte);
                    } else {
                        if word_start.is_none() {
                            word_start = Some((cx0, cl.start));
                        }
                        word_end_x = cx1;
                        word_end_byte = cl.end;
                    }

                    let href = para
                        .styles
                        .get(cl.style as usize)
                        .and_then(|s| s.rc.link.as_deref())
                        .filter(|u| {
                            u.starts_with("https://")
                                || u.starts_with("http://")
                                || u.starts_with("mailto:")
                        });
                    match (href, &mut link_run) {
                        (Some(u), Some((cur, _, ex))) if cur == u => *ex = cx1,
                        (Some(u), _) => {
                            flush_link(&mut links, &mut link_run);
                            link_run = Some((u.to_owned(), cx0, cx1));
                        }
                        (None, Some(_)) => flush_link(&mut links, &mut link_run),
                        (None, None) => {}
                    }
                }
                flush_word(&mut words, &mut word_start, word_end_x, word_end_byte);
                flush_link(&mut links, &mut link_run);
            }
        }

        PdfPageLayout {
            aspect,
            words,
            links,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wordcraft_doc::{Block, para::Paragraph, props::CharProps};

    #[test]
    fn word_doc_renders_and_extracts_words_and_links() {
        let mut doc = Document::new();
        doc.body
            .push(std::sync::Arc::new(Block::Para(Paragraph::with_text(
                "Hello RustZone",
                CharProps::default(),
            ))));
        doc.body
            .push(std::sync::Arc::new(Block::Para(Paragraph::with_text(
                "Visit DMU",
                CharProps {
                    link: Some("https://www.dmu.ac.uk".into()),
                    ..Default::default()
                },
            ))));
        let word = WordDoc::new(doc).expect("layout word document");
        assert!(word.len() >= 1);
        let _px = word.render(0, 600.0).expect("render page 0");
        let layout = word.layout(0);
        let texts: Vec<&str> = layout.words.iter().map(|w| w.text.as_str()).collect();
        assert!(texts.contains(&"Hello"), "words: {texts:?}");
        assert!(texts.contains(&"RustZone"), "words: {texts:?}");
        assert!(
            layout
                .links
                .iter()
                .any(|l| l.uri == "https://www.dmu.ac.uk"),
            "links: {:?}",
            layout.links
        );
    }
}

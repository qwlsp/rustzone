use super::{PdfLink, PdfPageLayout, PdfWord, bounded_raster_width, pdf_pixels};
use anyhow::{Result, ensure};
use deckcraft_model::{
    Presentation,
    text::{Action, safe_url},
};
use deckcraft_render::{RenderOpts, place_slide, render_slide};
use rune::Pixels;

pub struct Slides {
    deck: Presentation,
    // Preview page numbers exclude hidden slides. Actions use original slide indices.
    visible: Vec<usize>,
    pub(super) aspect: f32,
}

impl Slides {
    pub(super) fn new(deck: Presentation) -> Result<Self> {
        let size = &deck.slide_size;
        let aspect = (size.height / size.width) as f32;
        ensure!(
            size.width > 0.0 && (1.0 / 8190.0..=8190.0).contains(&aspect),
            "Invalid slide dimensions"
        );
        let visible: Vec<_> = deck
            .slides
            .iter()
            .enumerate()
            .filter_map(|(i, s)| (!s.hidden).then_some(i))
            .collect();
        ensure!(!visible.is_empty(), "Presentation has no visible slides");
        Ok(Self {
            deck,
            visible,
            aspect,
        })
    }

    pub(super) fn len(&self) -> usize {
        self.visible.len()
    }

    pub(super) fn render(&self, page: usize, target: f32) -> Result<Pixels> {
        let width = bounded_raster_width(target, self.aspect);
        let height = (width * self.aspect).round().max(1.0);
        let opts = RenderOpts {
            scale: width as f64 / self.deck.slide_size.width,
            size: Some((width as u32, height as u32)),
            ..Default::default()
        };
        let image = render_slide(&self.deck, self.visible[page], &opts);
        ensure!(image.width > 0 && image.height > 0, "Empty slide image");
        let (w, h, rgba) = (
            image.width,
            image.height,
            super::straight_rgba(image.pixels),
        );
        Ok(pdf_pixels(w, h, rgba))
    }

    pub(super) fn layout(&self, page: usize) -> PdfPageLayout {
        let index = self.visible[page];
        let placed = place_slide(&self.deck, index);
        let size = &self.deck.slide_size;
        let x = |v: f64| (v / size.width).clamp(0., 1.) as f32;
        let y = |v: f64| (v / size.height).clamp(0., 1.) as f32;
        let mut words = Vec::new();
        for text in placed.texts {
            let paragraphs: Vec<Vec<char>> = text
                .body
                .paragraphs
                .iter()
                .map(|p| p.runs.iter().flat_map(|r| r.content().chars()).collect())
                .collect();
            for line in &text.layout.lines {
                let Some(chars) = paragraphs
                    .get(line.para)
                    .and_then(|p| p.get(line.start..line.end))
                else {
                    continue;
                };
                let mut offset = line.start;
                for part in chars.split(|c| c.is_whitespace()) {
                    let start = offset;
                    let end = start + part.len();
                    offset = end + 1;
                    let Some((left, right)) = line.span(start, end) else {
                        continue;
                    };
                    let bounds = kurbo::Rect::new(left, line.top, right, line.bottom);
                    let r = text.transform.transform_rect_bbox(bounds);
                    if x(r.x1) > x(r.x0) && y(r.y1) > y(r.y0) {
                        words.push(PdfWord {
                            x0: x(r.x0),
                            y0: y(r.y0),
                            x1: x(r.x1),
                            y1: y(r.y1),
                            text: part.iter().collect(),
                        });
                    }
                }
            }
        }
        // Hit-test foreground text links before their enclosing shape actions.
        let links = placed
            .links
            .into_iter()
            .rev()
            .filter_map(|l| {
                let r = l.rect;
                if x(r.x1) <= x(r.x0) || y(r.y1) <= y(r.y0) {
                    return None;
                }
                let (uri, dest_page) = match l.link.action {
                    Action::Url { url } if safe_url(&url) => (url, None),
                    action => {
                        let target = match action {
                            Action::Slide { slide } => {
                                self.deck.slides.iter().position(|s| s.id == slide)?
                            }
                            Action::NextSlide => index + 1,
                            Action::PreviousSlide => index.checked_sub(1)?,
                            Action::FirstSlide => 0,
                            Action::LastSlide => self.deck.slides.len() - 1,
                            _ => return None,
                        };
                        (
                            String::new(),
                            Some(self.visible.binary_search(&target).ok()?),
                        )
                    }
                };
                Some(PdfLink {
                    x0: x(r.x0),
                    y0: y(r.y0),
                    x1: x(r.x1),
                    y1: y(r.y1),
                    uri,
                    dest_page,
                })
            })
            .collect();
        PdfPageLayout {
            aspect: self.aspect,
            words,
            links,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preview::PageDocument;
    use deckcraft_model::{
        Shape, ShapeId, Xfrm,
        text::{Hyperlink, TextBody},
    };
    use std::sync::Arc;

    fn link(action: Action) -> Hyperlink {
        Hyperlink {
            action,
            tooltip: String::new(),
            highlight_click: false,
            sound: None,
            stop_sound: false,
            zoom_return: None,
        }
    }

    #[test]
    fn slide_text_and_actions_use_visible_page_coordinates() {
        let mut deck = Presentation::default();
        deck.slides.resize(3, deck.slides[0].clone());
        Arc::make_mut(&mut deck.slides[1]).hidden = true;
        let mut body = TextBody::from_text("Café  RustZone");
        body.paragraphs[0].runs[0].props.link = Some(link(Action::Url {
            url: "https://example.com".into(),
        }));
        Arc::make_mut(&mut deck.slides[0]).shapes = vec![Shape {
            id: ShapeId(701),
            xfrm: Some(Xfrm::new(100., 100., 400., 200.)),
            text: Some(body),
            click: Some(link(Action::LastSlide)),
            ..Default::default()
        }];
        let slides = Slides::new(deck).unwrap();
        assert_eq!(slides.len(), 2);
        let page = slides.layout(0);
        assert_eq!(page.plain_text(), "Café RustZone");
        assert!(page.words.iter().all(|w| w.x0 >= 100. / 960.
            && w.x1 <= 500. / 960.
            && w.y0 >= 100. / 540.
            && w.y1 <= 300. / 540.));
        assert!(page.links.iter().any(|l| l.dest_page == Some(1)));
        let word = &page.words[0];
        let hit = page
            .hit_link((word.x0 + word.x1) / 2., (word.y0 + word.y1) / 2.)
            .unwrap();
        assert_eq!(hit.uri, "https://example.com");
    }

    #[test]
    fn pptx_source_opens_without_an_intermediate_pdf() {
        let path =
            std::env::temp_dir().join(format!("rustzone-preview-{}.pptx", std::process::id()));
        let bytes = deckcraft_pptx::export(&Presentation::default()).unwrap();
        std::fs::write(&path, bytes).unwrap();
        let result = crate::preview::prepare_pages(&path, 0, "", "PPTX", 0, || true)
            .and_then(|source| source.open());
        let _ = std::fs::remove_file(path);
        assert!(matches!(result.unwrap(), PageDocument::Slides(_)));
    }

    #[test]
    fn native_stream_respects_requested_order_width_and_cancellation() {
        let mut deck = Presentation::default();
        deck.slides.resize(4, deck.slides[0].clone());
        let doc = PageDocument::Slides(Arc::new(Slides::new(deck).unwrap()));
        assert_eq!(doc.aspects().unwrap(), (4, vec![0.5625; 4]));
        let mut pages = Vec::new();
        doc.stream(
            &[3, 1, 0],
            688.,
            || true,
            |ix, px, _| {
                assert_eq!(px.size(), (688, 387));
                pages.push(ix);
                pages.len() < 2
            },
        )
        .unwrap();
        assert_eq!(pages, [3, 1]);
        doc.stream(&[0], 688., || false, |_, _, _| panic!("cancelled"))
            .unwrap();
    }
}

use html5ever::{parse_document, tendril::TendrilSink};
use markup5ever_rcdom::{Handle, NodeData, RcDom};
use std::collections::HashMap;
use std::sync::Arc;
use url::Url;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InlineStyle {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub link: Option<Arc<str>>,
}
#[derive(Clone, Debug)]
pub struct Span {
    pub text: String,
    pub style: InlineStyle,
}
pub type RichText = Vec<Span>;

#[derive(Clone, Debug)]
pub enum Block {
    Heading {
        level: u8,
        text: RichText,
    },
    Paragraph(RichText),
    Item {
        marker: String,
        depth: usize,
        text: RichText,
    },
    Quote(RichText),
    Code(String),
    Table(Vec<Vec<Cell>>),
    Image {
        url: String,
        alt: String,
    },
    Embed {
        url: String,
        title: String,
    },
    Rule,
}
#[derive(Clone, Debug)]
pub struct Cell {
    pub flat: FlatText,
    pub text: RichText,
    pub header: bool,
    pub columns: usize,
}

impl Block {
    pub fn plain(&self) -> String {
        match self {
            Self::Heading { text, .. }
            | Self::Paragraph(text)
            | Self::Item { text, .. }
            | Self::Quote(text) => plain(text),
            Self::Code(text) => text.clone(),
            Self::Table(rows) => rows
                .iter()
                .flatten()
                .map(|c| plain(&c.text))
                .collect::<Vec<_>>()
                .join(" "),
            Self::Image { alt, .. } => alt.clone(),
            Self::Embed { title, .. } => title.clone(),
            Self::Rule => String::new(),
        }
    }
}
pub fn plain(text: &[Span]) -> String {
    text.iter().map(|s| s.text.as_str()).collect()
}

fn spans_to_markdown(spans: &[Span]) -> String {
    let mut out = String::new();
    for s in spans {
        let mut piece = if s.style.code {
            format!("`{}`", s.text)
        } else if s.style.bold && s.style.italic {
            format!("***{}***", s.text)
        } else if s.style.bold {
            format!("**{}**", s.text)
        } else if s.style.italic {
            format!("*{}*", s.text)
        } else {
            s.text.clone()
        };
        if let Some(link) = &s.style.link {
            piece = format!("[{piece}]({link})");
        }
        out.push_str(&piece);
    }
    out
}

impl Document {
    /// Renders the parsed document cleanly to Markdown for clipboard export or notes.
    pub fn to_markdown(&self) -> String {
        let mut parts = Vec::new();
        for block in &self.blocks {
            match block {
                Block::Heading { level, text } => {
                    let hashes = "#".repeat((*level as usize).clamp(1, 6));
                    parts.push(format!("{hashes} {}", spans_to_markdown(text)));
                }
                Block::Paragraph(text) => {
                    parts.push(spans_to_markdown(text));
                }
                Block::Item {
                    marker,
                    depth,
                    text,
                } => {
                    let indent = "  ".repeat(*depth);
                    let m = if marker == "•" {
                        "-"
                    } else {
                        marker.as_str()
                    };
                    parts.push(format!("{indent}{m} {}", spans_to_markdown(text)));
                }
                Block::Quote(text) => {
                    parts.push(format!("> {}", spans_to_markdown(text)));
                }
                Block::Code(code) => {
                    parts.push(format!("```\n{code}\n```"));
                }
                Block::Table(rows) => {
                    let mut tbl = Vec::new();
                    for (ix, row) in rows.iter().enumerate() {
                        let cells: Vec<String> = row
                            .iter()
                            .map(|c| spans_to_markdown(&c.text).replace('|', "\\|"))
                            .collect();
                        tbl.push(format!("| {} |", cells.join(" | ")));
                        if ix == 0 {
                            let sep = vec!["---"; cells.len().max(1)].join(" | ");
                            tbl.push(format!("| {sep} |"));
                        }
                    }
                    parts.push(tbl.join("\n"));
                }
                Block::Image { url, alt } => {
                    parts.push(format!("![{alt}]({url})"));
                }
                Block::Embed { url, title } => {
                    parts.push(format!("[{title}]({url})"));
                }
                Block::Rule => parts.push("---".into()),
            }
        }
        parts.join("\n\n")
    }
}

#[derive(Debug)]
pub struct Document {
    pub flat: Vec<FlatText>,
    pub blocks: Vec<Block>,
    pub outline: Vec<(usize, u8, String)>,
    pub anchors: HashMap<String, usize>,
    pub base: Url,
}

fn tag(node: &Handle) -> &str {
    match &node.data {
        NodeData::Element { name, .. } => name.local.as_ref(),
        _ => "",
    }
}
fn attr(node: &Handle, key: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => attrs
            .borrow()
            .iter()
            .find(|a| a.name.local.as_ref() == key)
            .map(|a| a.value.to_string()),
        _ => None,
    }
}
fn contains_css_token(style: &str, needle: &[u8]) -> bool {
    let compact = style
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| b.to_ascii_lowercase());
    let mut matched = 0usize;
    for b in compact {
        if b == needle[matched] {
            matched += 1;
            if matched == needle.len() {
                return true;
            }
        } else {
            matched = usize::from(b == needle[0]);
        }
    }
    false
}
fn contains_display_none(style: &str) -> bool {
    contains_css_token(style, b"display:none")
}
fn hidden(node: &Handle) -> bool {
    if matches!(
        tag(node),
        "head" | "script" | "style" | "noscript" | "nav" | "footer" | "template" | "form"
    ) {
        return true;
    }
    if let NodeData::Element { attrs, .. } = &node.data {
        for a in attrs.borrow().iter() {
            match a.name.local.as_ref() {
                "hidden" => return true,
                "aria-hidden" if a.value.as_ref() == "true" => return true,
                "style" if contains_display_none(&a.value) => return true,
                _ => {}
            }
        }
    }
    false
}
pub fn resolve(base: &Url, value: &str) -> Option<String> {
    let url = base.join(value.trim()).ok()?;
    matches!(url.scheme(), "https" | "http" | "mailto").then(|| url.to_string())
}
fn push_raw_text(node: &Handle, out: &mut String, depth: usize) {
    if depth > 128 || out.len() >= 1_048_576 {
        return;
    }
    match &node.data {
        NodeData::Text { contents } => {
            let text = contents.borrow();
            out.push_str(&text[..text.floor_char_boundary(1_048_576 - out.len())]);
        }
        _ if hidden(node) => {}
        _ => {
            for child in node.children.borrow().iter() {
                push_raw_text(child, out, depth + 1);
            }
        }
    }
}
fn raw_text(node: &Handle) -> String {
    let mut out = String::new();
    push_raw_text(node, &mut out, 0);
    out
}
fn append_normalized(target: &mut String, text: &str, mut space: bool) {
    for c in text.chars() {
        if c.is_whitespace() {
            if !space {
                target.push(' ');
            }
            space = true;
        } else {
            target.push(c);
            space = false;
        }
    }
}
fn push(text: &str, style: &InlineStyle, output: &mut RichText) {
    let space = output
        .last()
        .is_some_and(|s| s.text.ends_with(char::is_whitespace));
    if let Some(previous) = output.last_mut().filter(|s| s.style == *style) {
        append_normalized(&mut previous.text, text, space);
    } else {
        let mut normalized = String::with_capacity(text.len());
        append_normalized(&mut normalized, text, space);
        if !normalized.is_empty() {
            output.push(Span {
                text: normalized,
                style: style.clone(),
            });
        }
    }
}
fn clean(text: &mut RichText) {
    if let Some(first) = text.first_mut() {
        first
            .text
            .drain(..first.text.len() - first.text.trim_start().len());
    }
    if let Some(last) = text.last_mut() {
        last.text.truncate(last.text.trim_end().len());
    }
    text.retain(|s| !s.text.is_empty());
}
fn styled(node: &Handle, parent: &InlineStyle, base: &Url, output: &mut RichText, depth: usize) {
    if depth > 128 || hidden(node) {
        return;
    }
    if let NodeData::Text { contents } = &node.data {
        push(&contents.borrow(), parent, output);
        return;
    }
    if matches!(
        tag(node),
        "ol" | "ul" | "img" | "iframe" | "video" | "audio"
    ) {
        return;
    }
    if tag(node) == "br" {
        output.push(Span {
            text: "\n".into(),
            style: parent.clone(),
        });
        return;
    }
    let mut style = parent.clone();
    match tag(node) {
        "b" | "strong" | "th" => style.bold = true,
        "i" | "em" => style.italic = true,
        "code" | "kbd" | "samp" => style.code = true,
        "a" => style.link = attr(node, "href").and_then(|s| resolve(base, &s)).map(Arc::from),
        _ => {}
    }
    if let NodeData::Element { attrs, .. } = &node.data {
        for a in attrs.borrow().iter() {
            if a.name.local.as_ref() == "style" {
                let css = a.value.as_ref();
                style.bold |= contains_css_token(css, b"font-weight:bold")
                    || contains_css_token(css, b"font-weight:700");
                style.italic |= contains_css_token(css, b"font-style:italic");
                break;
            }
        }
    }
    for child in node.children.borrow().iter() {
        styled(child, &style, base, output, depth + 1);
    }
}
fn rich(node: &Handle, base: &Url) -> RichText {
    let mut output = vec![];
    styled(node, &InlineStyle::default(), base, &mut output, 0);
    clean(&mut output);
    output
}

impl Document {
    pub fn parse(html: &str, base: Url) -> Self {
        let html = &html[..html.floor_char_boundary(8 * 1024 * 1024)];
        let dom = parse_document(RcDom::default(), Default::default()).one(html);
        let mut document = Self {
            flat: vec![],
            blocks: vec![],
            outline: vec![],
            anchors: HashMap::new(),
            base,
        };
        let mut pending = vec![];
        document.walk(&dom.document, &mut pending, 0);
        document.flush(&mut pending);
        document.blocks.truncate(10000);
        document.flat = document
            .blocks
            .iter()
            .map(|b| match b {
                Block::Heading { text, .. }
                | Block::Paragraph(text)
                | Block::Item { text, .. }
                | Block::Quote(text) => FlatText::new(text),
                _ => FlatText::default(),
            })
            .collect();
        document.outline = document
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(ix, b)| {
                if let Block::Heading { level, .. } = b {
                    Some((ix, *level, document.flat[ix].body.clone()))
                } else {
                    None
                }
            })
            .collect();
        document
    }
    fn flush(&mut self, pending: &mut RichText) {
        clean(pending);
        if !pending.is_empty() {
            self.blocks.push(Block::Paragraph(std::mem::take(pending)));
        }
    }
    fn walk(&mut self, node: &Handle, pending: &mut RichText, depth: usize) {
        if depth > 128 || self.blocks.len() >= 10_000 || hidden(node) {
            return;
        }
        if let NodeData::Text { contents } = &node.data {
            push(&contents.borrow(), &InlineStyle::default(), pending);
            return;
        }
        if let Some(id) = attr(node, "id").or_else(|| {
            if tag(node) == "a" {
                attr(node, "name")
            } else {
                None
            }
        }) {
            self.anchors.entry(id).or_insert(self.blocks.len());
        }
        let name = tag(node);
        match name {
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.flush(pending);
                let text = rich(node, &self.base);
                if !text.is_empty() {
                    self.blocks.push(Block::Heading {
                        level: name.as_bytes()[1] - b'0',
                        text,
                    });
                }
            }
            "pre" => {
                self.flush(pending);
                self.blocks
                    .push(Block::Code(raw_text(node).trim_matches('\n').to_owned()));
            }
            "blockquote" => {
                self.flush(pending);
                let text = rich(node, &self.base);
                if !text.is_empty() {
                    self.blocks.push(Block::Quote(text));
                }
            }
            "ul" | "ol" => {
                self.flush(pending);
                self.list(node, 0);
            }
            "table" => {
                self.flush(pending);
                let mut rows = vec![];
                self.table(node, &mut rows, 0);
                if !rows.is_empty() {
                    self.blocks.push(Block::Table(rows));
                }
            }
            "img" => {
                self.flush(pending);
                if let Some(url) = attr(node, "src").and_then(|s| resolve(&self.base, &s)) {
                    self.blocks.push(Block::Image {
                        url,
                        alt: attr(node, "alt").unwrap_or_default(),
                    });
                }
            }
            "iframe" | "video" | "audio" | "object" | "embed" => {
                self.flush(pending);
                let source = attr(node, "src")
                    .or_else(|| attr(node, "data"))
                    .or_else(|| node.children.borrow().iter().find_map(|n| attr(n, "src")));
                if let Some(url) = source.and_then(|s| resolve(&self.base, &s)) {
                    self.blocks.push(Block::Embed {
                        url,
                        title: attr(node, "title")
                            .filter(|s| !s.trim().is_empty())
                            .unwrap_or_else(|| "Embedded resource".into()),
                    });
                }
            }
            "hr" => {
                self.flush(pending);
                self.blocks.push(Block::Rule);
            }
            "p" | "div" | "section" | "article" | "main" | "body" | "header" | "details"
            | "summary" | "figure" | "figcaption" | "dl" | "dt" | "dd" => {
                self.flush(pending);
                for child in node.children.borrow().iter() {
                    self.walk(child, pending, depth + 1);
                }
                self.flush(pending);
            }
            "html" | "" => {
                for child in node.children.borrow().iter() {
                    self.walk(child, pending, depth + 1);
                }
            }
            _ => styled(node, &InlineStyle::default(), &self.base, pending, 0),
        }
    }
    fn list(&mut self, node: &Handle, depth: usize) {
        if depth > 32 {
            return;
        }
        let ordered = tag(node) == "ol";
        let mut number = attr(node, "start")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(1);
        for child in node.children.borrow().iter().filter(|n| tag(n) == "li") {
            if self.blocks.len() >= 10000 {
                return;
            }
            number = attr(child, "value")
                .and_then(|s| s.parse().ok())
                .unwrap_or(number);
            let text = rich(child, &self.base);
            if !text.is_empty() {
                self.blocks.push(Block::Item {
                    marker: if ordered {
                        format!("{number}.")
                    } else {
                        "•".into()
                    },
                    depth,
                    text,
                });
            }
            for nested in child.children.borrow().iter() {
                if matches!(tag(nested), "ul" | "ol") {
                    self.list(nested, depth + 1);
                }
            }
            number = number.saturating_add(1);
        }
    }
    fn table(&self, node: &Handle, rows: &mut Vec<Vec<Cell>>, depth: usize) {
        if depth > 64 || rows.len() >= 1000 {
            return;
        }
        if tag(node) == "tr" {
            let cells = node
                .children
                .borrow()
                .iter()
                .filter(|n| matches!(tag(n), "td" | "th"))
                .take(100)
                .map(|cell| {
                    let text = rich(cell, &self.base);
                    Cell {
                        flat: FlatText::new(&text),
                        text,
                        header: tag(cell) == "th",
                        columns: attr(cell, "colspan")
                            .and_then(|s| s.parse().ok())
                            .unwrap_or(1)
                            .clamp(1, 12),
                    }
                })
                .collect::<Vec<_>>();
            if !cells.is_empty() {
                rows.push(cells);
            }
        } else {
            for child in node.children.borrow().iter() {
                self.table(child, rows, depth + 1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(html: &str) -> Document {
        Document::parse(
            html,
            Url::parse("https://learningzone.dmu.ac.uk/content/enforced/course/week/page.html")
                .unwrap(),
        )
    }
    #[test]
    fn preserves_semantics_and_resolves_resource_links() {
        let doc = parse(
            "<h2 id='lab'>Lab &amp; practice</h2><p>Use <strong>Java</strong> and <a href='../notes.pdf'>the notes</a>.</p><ol start='3'><li>Compile<ul><li>Run</li></ul></li><li>Review</li></ol><pre>if (x) {\n  run();\n}</pre>",
        );
        assert_eq!(doc.outline[0].2, "Lab & practice");
        assert_eq!(doc.anchors["lab"], 0);
        let Block::Paragraph(text) = &doc.blocks[1] else {
            panic!()
        };
        assert_eq!(plain(text), "Use Java and the notes.");
        assert!(text.iter().any(|s| s.style.bold && s.text == "Java"));
        assert!(text.iter().any(|s| s.style.link.as_deref()
            == Some("https://learningzone.dmu.ac.uk/content/enforced/course/notes.pdf")));
        assert!(matches!(&doc.blocks[2],Block::Item{marker,depth:0,..}if marker=="3."));
        assert!(matches!(&doc.blocks[3], Block::Item { depth: 1, .. }));
        assert!(matches!(&doc.blocks[5],Block::Code(text)if text.contains("\n  run();")));
    }
    #[test]
    fn omits_scripts_and_unsafe_links_and_preserves_tables_and_embeds() {
        let doc = parse(
            "<script>alert('no')</script><p hidden>hidden</p><p><a href='javascript:evil()'>Visible</a></p><table><tr><th>Name</th><th>Value</th></tr><tr><td>A</td><td>1</td></tr></table><iframe src='/tool?a=1&amp;b=2'></iframe>",
        );
        assert_eq!(doc.blocks[0].plain(), "Visible");
        let Block::Paragraph(text) = &doc.blocks[0] else {
            panic!()
        };
        assert!(text[0].style.link.is_none());
        assert!(matches!(&doc.blocks[1],Block::Table(rows)if rows.len()==2&&rows[0][0].header));
        assert!(matches!(&doc.blocks[2],Block::Embed{url,..}if url.ends_with("/tool?a=1&b=2")));
    }

    #[test]
    fn renders_document_to_clean_markdown() {
        let doc = parse(
            "<h1>Lecture 1</h1><p>Read <strong>chapter 2</strong> and <code>main.rs</code>.</p><ul><li>Item A</li></ul><pre>fn hi() {}</pre>",
        );
        let md = doc.to_markdown();
        assert!(md.contains("# Lecture 1"));
        assert!(md.contains("Read **chapter 2** and `main.rs`."));
        assert!(md.contains("- Item A"));
        assert!(md.contains("```\nfn hi() {}```") || md.contains("```\nfn hi() {}\n```"));
    }

    #[test]
    fn inline_css_tokens_and_nested_tables_respect_bounds() {
        let doc = parse(
            "<p><span style=' FONT-WEIGHT : BOLD ; color:red '>Hi </span><span style='font-weight:700'>there</span> <span style='font-style: ITALIC'>friend</span></p>",
        );
        let Block::Paragraph(spans) = &doc.blocks[0] else {
            panic!()
        };
        assert_eq!(plain(spans), "Hi there friend");
        // Adjacent bold spans should merge directly.
        assert!(spans.iter().any(|s| s.style.bold && s.text == "Hi there"));
        assert!(spans.iter().any(|s| s.style.italic && s.text == "friend"));

        let mut nested = String::new();
        for _ in 0..80 {
            nested.push_str("<table><tr><td>");
        }
        nested.push_str("leaf");
        for _ in 0..80 {
            nested.push_str("</td></tr></table>");
        }
        let deep = parse(&nested);
        assert!(!deep.blocks.is_empty());
    }
}

#[derive(Default, Clone, Debug)]
pub struct FlatText {
    pub body: String,
    pub links: Vec<(String, String)>,
}
impl FlatText {
    fn new(spans: &[Span]) -> Self {
        Self {
            body: plain(spans),
            links: crate::reader_ui::extract_links(spans),
        }
    }
}

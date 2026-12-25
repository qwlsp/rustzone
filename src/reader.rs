use crate::html::{Handle, NodeData, parse_document};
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
    pub interactive: bool,
    pub local_path: Option<std::path::PathBuf>,
}

fn has_class(node: &Handle, needle: &str) -> bool {
    if let NodeData::Element { attrs, .. } = &node.data {
        for (k, v) in attrs {
            if k == "class" {
                return v.split_whitespace().any(|c| c == needle);
            }
        }
    }
    false
}

fn find_body(node: &Handle, depth: usize) -> Option<&Handle> {
    if depth > 32 {
        return None;
    }
    if tag(node) == "body" {
        return Some(node);
    }
    for child in &node.children {
        if let Some(body) = find_body(child, depth + 1) {
            return Some(body);
        }
    }
    None
}

fn is_boilerplate_script(body: &str) -> bool {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return true;
    }
    // Brightspace template back-to-top scroll helper and empty DOMContentLoaded shims.
    if trimmed.len() < 400
        && (trimmed.contains("window.onscroll")
            || trimmed.contains("href=\"#top\"")
            || trimmed.contains("href='#top'"))
    {
        return true;
    }
    false
}

fn detect_interactive_node(node: &Handle, depth: usize) -> bool {
    if depth > 64 {
        return false;
    }
    if let NodeData::Element { name, attrs } = &node.data {
        let t = name.as_str();
        if matches!(t, "head" | "style" | "noscript" | "template") {
            return false;
        }
        if matches!(t, "canvas" | "button" | "input" | "select" | "textarea") {
            return true;
        }
        if t == "script" {
            let is_json = attrs.iter().any(|(k, v)| {
                k == "type"
                    && (v.eq_ignore_ascii_case("application/json")
                        || v.eq_ignore_ascii_case("application/ld+json"))
            });
            if !is_json {
                let mut body = String::new();
                for child in &node.children {
                    if let NodeData::Text(txt) = &child.data {
                        body.push_str(txt);
                        if body.len() > 1024 {
                            break;
                        }
                    }
                }
                let trimmed = body.trim();
                if trimmed.len() > 16
                    && !is_boilerplate_script(trimmed)
                    && (trimmed.len() > 600
                        || trimmed.contains("addEventListener")
                        || trimmed.contains("getContext")
                        || trimmed.contains("requestAnimationFrame")
                        || trimmed.contains("createElement")
                        || trimmed.contains("innerHTML")
                        || trimmed.contains("onclick"))
                {
                    return true;
                }
            }
            return false;
        }
        for (k, _) in attrs {
            if matches!(
                k.as_str(),
                "onclick" | "oninput" | "onchange" | "onsubmit" | "onkeydown" | "onmousedown"
            ) {
                return true;
            }
        }
    }
    for child in &node.children {
        if detect_interactive_node(child, depth + 1) {
            return true;
        }
    }
    false
}

fn detect_interactive(root: &Handle) -> bool {
    let target = find_body(root, 0).unwrap_or(root);
    detect_interactive_node(target, 0)
}

fn tag(node: &Handle) -> &str {
    match &node.data {
        NodeData::Element { name, .. } => name.as_str(),
        _ => "",
    }
}
fn attr(node: &Handle, key: &str) -> Option<String> {
    match &node.data {
        NodeData::Element { attrs, .. } => {
            attrs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
        }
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
        for (k, v) in attrs {
            match k.as_str() {
                "hidden" => return true,
                "aria-hidden" if v == "true" => return true,
                "style" if contains_display_none(v) => return true,
                "class"
                    if v.split_whitespace().any(|c| {
                        matches!(
                            c,
                            "sr-only" | "visually-hidden" | "d2l-offscreen" | "screen-reader-text"
                        )
                    }) =>
                {
                    return true;
                }
                _ => {}
            }
        }
    }
    false
}
pub fn resolve(base: &Url, value: &str) -> Option<String> {
    let cleaned = clean_url_attr(value);
    let url = base.join(cleaned).ok()?;
    matches!(url.scheme(), "https" | "http" | "mailto").then(|| url.to_string())
}

/// Module tiles often have unescaped spaces in their quoted image paths.
pub(crate) fn module_banner(html: &str, base: &Url) -> Option<String> {
    if html.is_empty() {
        return None;
    }
    let dom = parse_document(html);
    let mut nodes = vec![&dom.document];
    while let Some(node) = nodes.pop() {
        if hidden(node) {
            continue;
        }
        if tag(node) == "img"
            && let Some(src) = attr(node, "src")
            && !src.trim().is_empty()
            && let Ok(url) = base.join(src.trim())
            && url.origin() == base.origin()
        {
            return Some(url.to_string());
        }
        nodes.extend(node.children.iter().rev());
    }
    None
}

fn clean_url_attr(raw: &str) -> &str {
    let s = raw.trim();
    // Guard against malformed HTML attributes where an unclosed quote leaked trailing
    // attributes into `src` (e.g. `...interactivity=all%22 style=` in Brightspace pages).
    let end = s
        .find('"')
        .into_iter()
        .chain(s.find("%22 "))
        .chain(s.find(|c: char| c.is_ascii_whitespace()))
        .min()
        .unwrap_or(s.len());
    s[..end].trim_end_matches("%22")
}

fn embed_title(node: &Handle, url: &str) -> String {
    for key in ["aria-description", "title", "aria-label"] {
        if let Some(val) = attr(node, key) {
            let trimmed = val.trim();
            if !trimmed.is_empty() {
                return trimmed.to_owned();
            }
        }
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains("panopto.") {
        "Panopto Recording".into()
    } else if lower.contains("youtube.com") || lower.contains("youtu.be") {
        "YouTube Video".into()
    } else if lower.contains("vimeo.com") {
        "Vimeo Video".into()
    } else if lower.contains("quicklink.d2l") && lower.contains("type=lti") {
        "Embedded Learning Tool".into()
    } else if let Ok(parsed) = Url::parse(url)
        && let Some(host) = parsed.host_str()
    {
        format!("Embedded from {host}")
    } else {
        "Embedded resource".into()
    }
}
fn push_raw_text(node: &Handle, out: &mut String, depth: usize) {
    if depth > 128 || out.len() >= 1_048_576 {
        return;
    }
    match &node.data {
        NodeData::Text(text) => {
            out.push_str(&text[..text.floor_char_boundary(1_048_576 - out.len())]);
        }
        _ if hidden(node) => {}
        _ => {
            for child in &node.children {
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
fn map_script_text(s: &str, superscript: bool) -> Option<String> {
    let mut out = String::with_capacity(s.len() * 3);
    for ch in s.chars() {
        let mapped = if superscript {
            match ch {
                '0' => '⁰',
                '1' => '¹',
                '2' => '²',
                '3' => '³',
                '4' => '⁴',
                '5' => '⁵',
                '6' => '⁶',
                '7' => '⁷',
                '8' => '⁸',
                '9' => '⁹',
                '+' => '⁺',
                '-' | '−' => '⁻',
                '=' => '⁼',
                '(' => '⁽',
                ')' => '⁾',
                'n' => 'ⁿ',
                'i' => 'ⁱ',
                'a' => 'ᵃ',
                'b' => 'ᵇ',
                'c' => 'ᶜ',
                'd' => 'ᵈ',
                'e' => 'ᵉ',
                'f' => 'ᶠ',
                'g' => 'ᵍ',
                'h' => 'ʰ',
                'j' => 'ʲ',
                'k' => 'ᵏ',
                'l' => 'ˡ',
                'm' => 'ᵐ',
                'o' => 'ᵒ',
                'p' => 'ᵖ',
                'r' => 'ʳ',
                's' => 'ˢ',
                't' => 'ᵗ',
                'u' => 'ᵘ',
                'v' => 'ᵛ',
                'w' => 'ʷ',
                'x' => 'ˣ',
                'y' => 'ʸ',
                'z' => 'ᶻ',
                ' ' => ' ',
                _ => return None,
            }
        } else {
            match ch {
                '0' => '₀',
                '1' => '₁',
                '2' => '₂',
                '3' => '₃',
                '4' => '₄',
                '5' => '₅',
                '6' => '₆',
                '7' => '₇',
                '8' => '₈',
                '9' => '₉',
                '+' => '₊',
                '-' | '−' => '₋',
                '=' => '₌',
                '(' => '₍',
                ')' => '₎',
                'a' => 'ₐ',
                'e' => 'ₑ',
                'h' => 'ₕ',
                'i' => 'ᵢ',
                'j' => 'ⱼ',
                'k' => 'ₖ',
                'l' => 'ₗ',
                'm' => 'ₘ',
                'n' => 'ₙ',
                'o' => 'ₒ',
                'p' => 'ₚ',
                'r' => 'ᵣ',
                's' => 'ₛ',
                't' => 'ₜ',
                'u' => 'ᵤ',
                'v' => 'ᵥ',
                'x' => 'ₓ',
                ' ' => ' ',
                _ => return None,
            }
        };
        out.push(mapped);
    }
    Some(out)
}

fn styled(node: &Handle, parent: &InlineStyle, base: &Url, output: &mut RichText, depth: usize) {
    if depth > 128 || hidden(node) {
        return;
    }
    if let NodeData::Text(contents) = &node.data {
        push(contents, parent, output);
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
    let script = match tag(node) {
        "sup" => Some(true),
        "sub" => Some(false),
        "span" => attr(node, "style").and_then(|css| {
            if contains_css_token(&css, b"vertical-align:super") {
                Some(true)
            } else if contains_css_token(&css, b"vertical-align:sub") {
                Some(false)
            } else {
                None
            }
        }),
        _ => None,
    };
    if let Some(raised) = script {
        let raw = raw_text(node);
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let mapped = map_script_text(trimmed, raised).unwrap_or_else(|| {
                let marker = if raised { '^' } else { '_' };
                format!("{marker}({trimmed})")
            });
            push(&mapped, parent, output);
            return;
        }
    }
    let mut style = parent.clone();
    match tag(node) {
        "b" | "strong" | "th" => style.bold = true,
        "i" | "em" => style.italic = true,
        "code" | "kbd" | "samp" => style.code = true,
        "a" => {
            style.link = attr(node, "href")
                .and_then(|s| resolve(base, &s))
                .map(Arc::from)
        }
        _ => {}
    }
    if let NodeData::Element { attrs, .. } = &node.data {
        for (k, css) in attrs {
            if k == "style" {
                style.bold |= contains_css_token(css, b"font-weight:bold")
                    || contains_css_token(css, b"font-weight:700");
                style.italic |= contains_css_token(css, b"font-style:italic");
                break;
            }
        }
    }
    let is_control = matches!(
        tag(node),
        "button" | "label" | "option" | "summary" | "output" | "select" | "badge"
    );
    if is_control && !output.is_empty() {
        push(" ", &style, output);
    }
    for child in &node.children {
        styled(child, &style, base, output, depth + 1);
    }
    if is_control && !output.is_empty() {
        push(" ", &style, output);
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
        let dom = parse_document(html);
        let interactive = detect_interactive(&dom.document);
        let mut document = Self {
            flat: vec![],
            blocks: vec![],
            outline: vec![],
            anchors: HashMap::new(),
            base,
            interactive,
            local_path: None,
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
        if let NodeData::Text(contents) = &node.data {
            push(contents, &InlineStyle::default(), pending);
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
                self.push_embed(node);
            }
            "hr" => {
                self.flush(pending);
                self.blocks.push(Block::Rule);
            }
            "p" | "div" | "section" | "article" | "main" | "body" | "header" | "details"
            | "summary" | "figure" | "figcaption" | "dl" | "dt" | "dd" => {
                if name == "div"
                    && (has_class(node, "courseware-accordion-card-title")
                        || has_class(node, "card-title"))
                {
                    self.flush(pending);
                    let text = rich(node, &self.base);
                    if !text.is_empty() {
                        self.blocks.push(Block::Heading { level: 4, text });
                    }
                    return;
                }
                self.flush(pending);
                for child in &node.children {
                    self.walk(child, pending, depth + 1);
                }
                self.flush(pending);
            }
            "html" | "" => {
                for child in &node.children {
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
        for child in node.children.iter().filter(|n| tag(n) == "li") {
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
            for nested in &child.children {
                if matches!(tag(nested), "ul" | "ol") {
                    self.list(nested, depth + 1);
                } else {
                    self.collect_list_media(nested, 0);
                }
            }
            number = number.saturating_add(1);
        }
    }
    fn push_embed(&mut self, node: &Handle) {
        let source = attr(node, "src")
            .or_else(|| attr(node, "data"))
            .or_else(|| node.children.iter().find_map(|n| attr(n, "src")));
        if let Some(url) = source.and_then(|s| resolve(&self.base, &s)) {
            let title = embed_title(node, &url);
            self.blocks.push(Block::Embed { url, title });
        }
    }
    fn collect_list_media(&mut self, node: &Handle, depth: usize) {
        if depth > 16 || self.blocks.len() >= 10_000 || hidden(node) {
            return;
        }
        match tag(node) {
            "ul" | "ol" => (),
            "img" => {
                if let Some(url) = attr(node, "src").and_then(|s| resolve(&self.base, &s)) {
                    self.blocks.push(Block::Image {
                        url,
                        alt: attr(node, "alt").unwrap_or_default(),
                    });
                }
            }
            "iframe" | "video" | "audio" | "object" | "embed" => {
                self.push_embed(node);
            }
            _ => {
                for child in &node.children {
                    self.collect_list_media(child, depth + 1);
                }
            }
        }
    }
    fn table(&self, node: &Handle, rows: &mut Vec<Vec<Cell>>, depth: usize) {
        if depth > 64 || rows.len() >= 1000 {
            return;
        }
        if tag(node) == "tr" {
            let cells = node
                .children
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
            for child in &node.children {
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

    #[test]
    fn detects_interactive_html_and_spaces_adjacent_controls() {
        let interactive = parse(
            "<html><body><p><button>Swap them</button><button>Leave them</button></p><script>document.getElementById('x').addEventListener('click', () => {});</script></body></html>",
        );
        assert!(interactive.interactive);
        assert_eq!(interactive.flat[0].body, "Swap them Leave them");

        let prose =
            parse("<html><body><h1>Overview</h1><p>Just plain lecture notes.</p></body></html>");
        assert!(!prose.interactive);

        let brightspace = parse(
            "<html><head><script>document.addEventListener('DOMContentLoaded', function() { initBrightspace(); });</script></head><body><h1>Welcome</h1><p>Plain welcome text.</p><p class='sr-only'>Accordion</p><script>window.onscroll = function() { const btn = document.querySelector('[href=\"#top\"]'); };</script></body></html>",
        );
        assert!(!brightspace.interactive);
        assert!(!brightspace.blocks.iter().any(|b| b.plain() == "Accordion"));
    }

    #[test]
    fn malformed_iframe_style_still_produces_a_video_card() {
        let doc = parse(
            r#"<div><iframe src="https://school.panopto.eu/Panopto/Pages/Embed.aspx?pid=123&amp;interactivity=all%22 style=" border:="" 1px="" border-box;"="" allow="autoplay" aria-description="Using LearningZone"></iframe></div><p title = "a > b">Next</p>"#,
        );
        assert!(
            matches!(&doc.blocks[..], [Block::Embed { url, title }, Block::Paragraph(_)]
            if url.ends_with("?pid=123&interactivity=all") && title == "Using LearningZone")
        );
        assert_eq!(doc.blocks[1].plain(), "Next");
    }

    #[test]
    fn extracts_list_iframes_cleans_malformed_src_and_reads_aria_titles() {
        let doc = parse(
            "<ul><li><span>Maps</span><iframe src='/d2l/common/dialogs/quickLink/quickLink.d2l?ou=1&amp;type=lti&amp;rcode=abc'></iframe></li></ul>\
             <iframe src='https://dmureplay.cloud.panopto.eu/Panopto/Pages/Embed.aspx?pid=1234&amp;interactivity=all%22 style=' aria-label='Panopto Embedded Video Player' aria-description='Using LearningZone'></iframe>",
        );
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::Embed { url, title }
                if url.contains("quickLink.d2l") && title == "Embedded Learning Tool"
        )));
        assert!(doc.blocks.iter().any(|b| matches!(
            b,
            Block::Embed { url, title }
                if url == "https://dmureplay.cloud.panopto.eu/Panopto/Pages/Embed.aspx?pid=1234&interactivity=all"
                    && title == "Using LearningZone"
        )));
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

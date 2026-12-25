//! Lightweight HTML5-tolerant DOM parser replacing `html5ever` + `markup5ever_rcdom`.

use std::rc::Rc;

pub type Handle = Rc<Node>;

#[derive(Debug)]
pub struct Dom {
    pub document: Handle,
}

#[derive(Debug)]
pub struct Node {
    pub data: NodeData,
    pub children: Vec<Handle>,
}

#[derive(Debug)]
pub enum NodeData {
    Document,
    Text(String),
    Element {
        name: String,
        attrs: Vec<(String, String)>,
    },
}

struct Frame {
    data: NodeData,
    children: Vec<Handle>,
}

impl Frame {
    fn tag(&self) -> Option<&str> {
        match &self.data {
            NodeData::Element { name, .. } => Some(name.as_str()),
            _ => None,
        }
    }

    fn finish(self) -> Handle {
        Rc::new(Node {
            data: self.data,
            children: self.children,
        })
    }
}

const MAX_BROKEN_TAGS: usize = 64;

pub fn parse_document(html: &str) -> Dom {
    let mut stack = vec![Frame {
        data: NodeData::Document,
        children: Vec::new(),
    }];
    let bytes = html.as_bytes();
    let mut pos = 0usize;
    // Looking for the end of a broken tag reads the rest of the page. Stop doing that when
    // there is no `>` left, or after many broken tags.
    let last_gt = html.rfind('>').unwrap_or(0);
    let mut broken_tags = 0;

    while pos < bytes.len() {
        if bytes[pos] == b'<' {
            let rest = &html[pos + 1..];
            // HTML comment: <!-- ... -->
            if let Some(after) = rest.strip_prefix("!--") {
                if let Some(end) = after.find("-->") {
                    pos += 4 + end + 3;
                } else {
                    break;
                }
                continue;
            }
            // DOCTYPE or other declaration / processing instruction
            if rest.starts_with('!') || rest.starts_with('?') {
                if let Some(end) = rest.find('>') {
                    pos += 1 + end + 1;
                } else {
                    break;
                }
                continue;
            }
            if pos > last_gt || broken_tags >= MAX_BROKEN_TAGS {
                push_text(stack.last_mut().unwrap(), "<");
                pos += 1;
                continue;
            }
            // Closing tag: </name ...>
            if let Some(after_slash) = rest.strip_prefix('/')
                && let Some(gt) = find_tag_end(after_slash)
            {
                let raw = after_slash[..gt].trim();
                let name = raw
                    .split(|c: char| c.is_ascii_whitespace())
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !name.is_empty() {
                    close_tag(&mut stack, &name);
                }
                pos += 2 + gt + 1;
                continue;
            }
            // Opening tag: <name ...>
            if rest.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
                && let Some(gt) = find_tag_end(rest)
            {
                let inside = &rest[..gt];
                let (inside, self_closing) = match inside.trim_end().strip_suffix('/') {
                    Some(trimmed) => (trimmed, true),
                    None => (inside, false),
                };
                let name_end = inside
                    .find(|c: char| c.is_ascii_whitespace())
                    .unwrap_or(inside.len());
                let name = inside[..name_end].to_ascii_lowercase();
                let attrs = parse_attrs(&inside[name_end..]);
                pos += 1 + gt + 1;

                auto_close_for(&mut stack, &name);

                let void = self_closing || is_void(&name);
                if is_raw_text(&name) && !self_closing {
                    let close_pat = format!("</{name}");
                    let content_start = pos;
                    let mut content_end = html.len();
                    if let Some(rel) = find_ascii_case_insensitive(&html[pos..], &close_pat) {
                        content_end = pos + rel;
                        let after = &html[content_end + close_pat.len()..];
                        if let Some(end_gt) = after.find('>') {
                            pos = content_end + close_pat.len() + end_gt + 1;
                        } else {
                            pos = html.len();
                        }
                    } else {
                        pos = html.len();
                    }
                    let raw = &html[content_start..content_end];
                    let children = if raw.is_empty() {
                        Vec::new()
                    } else {
                        let text = if name == "textarea" || name == "title" {
                            decode_entities(raw)
                        } else {
                            raw.to_owned()
                        };
                        vec![Rc::new(Node {
                            data: NodeData::Text(text),
                            children: Vec::new(),
                        })]
                    };
                    let node = Rc::new(Node {
                        data: NodeData::Element { name, attrs },
                        children,
                    });
                    stack.last_mut().unwrap().children.push(node);
                } else if void || stack.len() >= 256 {
                    let node = Rc::new(Node {
                        data: NodeData::Element { name, attrs },
                        children: Vec::new(),
                    });
                    stack.last_mut().unwrap().children.push(node);
                } else {
                    stack.push(Frame {
                        data: NodeData::Element { name, attrs },
                        children: Vec::new(),
                    });
                }
                continue;
            }
            // Stray '<' — treat as literal text
            if rest.starts_with(|c: char| c == '/' || c.is_ascii_alphabetic()) {
                broken_tags += 1;
            }
            push_text(stack.last_mut().unwrap(), "<");
            pos += 1;
        } else {
            let next_lt = html[pos..].find('<').map_or(html.len(), |i| pos + i);
            let raw = &html[pos..next_lt];
            let decoded = decode_entities(raw);
            push_text(stack.last_mut().unwrap(), &decoded);
            pos = next_lt;
        }
    }

    while stack.len() > 1 {
        let finished = stack.pop().unwrap().finish();
        stack.last_mut().unwrap().children.push(finished);
    }
    Dom {
        document: stack.pop().unwrap().finish(),
    }
}

fn push_text(frame: &mut Frame, text: &str) {
    if text.is_empty() {
        return;
    }
    frame.children.push(Rc::new(Node {
        data: NodeData::Text(text.to_owned()),
        children: Vec::new(),
    }));
}

fn pop_frame(stack: &mut Vec<Frame>) {
    if stack.len() > 1 {
        let finished = stack.pop().unwrap().finish();
        stack.last_mut().unwrap().children.push(finished);
    }
}

fn close_tag(stack: &mut Vec<Frame>, name: &str) {
    // Find the nearest matching open tag without crossing unrelated table scopes.
    let mut found = None;
    for i in (1..stack.len()).rev() {
        if stack[i].tag() == Some(name) {
            found = Some(i);
            break;
        }
        if name != "table" && stack[i].tag() == Some("table") {
            break;
        }
    }
    if let Some(idx) = found {
        while stack.len() > idx {
            pop_frame(stack);
        }
    }
}

fn auto_close_for(stack: &mut Vec<Frame>, next: &str) {
    if is_p_closing(next) && stack.last().and_then(Frame::tag) == Some("p") {
        pop_frame(stack);
    }
    match next {
        "li" => {
            if let Some(idx) = find_in_scope(stack, &["li"], &["ul", "ol", "table"]) {
                while stack.len() > idx {
                    pop_frame(stack);
                }
            }
        }
        "dt" | "dd" => {
            if let Some(idx) = find_in_scope(stack, &["dt", "dd"], &["dl", "table"]) {
                while stack.len() > idx {
                    pop_frame(stack);
                }
            }
        }
        "td" | "th" => {
            if let Some(idx) = find_in_scope(stack, &["td", "th"], &["tr", "table"]) {
                while stack.len() > idx {
                    pop_frame(stack);
                }
            }
        }
        "tr" => {
            if let Some(idx) = find_in_scope(stack, &["tr"], &["table", "thead", "tbody", "tfoot"])
            {
                while stack.len() > idx {
                    pop_frame(stack);
                }
            }
        }
        "thead" | "tbody" | "tfoot" => {
            if let Some(idx) = find_in_scope(stack, &["thead", "tbody", "tfoot"], &["table"]) {
                while stack.len() > idx {
                    pop_frame(stack);
                }
            }
        }
        "option" if stack.last().and_then(Frame::tag) == Some("option") => {
            pop_frame(stack);
        }
        _ => {}
    }
}

fn find_in_scope(stack: &[Frame], targets: &[&str], barriers: &[&str]) -> Option<usize> {
    for i in (1..stack.len()).rev() {
        let Some(t) = stack[i].tag() else {
            continue;
        };
        if targets.contains(&t) {
            return Some(i);
        }
        if barriers.contains(&t) {
            return None;
        }
    }
    None
}

fn is_void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "param"
            | "source"
            | "track"
            | "wbr"
    )
}

fn is_raw_text(name: &str) -> bool {
    matches!(name, "script" | "style" | "textarea" | "title")
}

fn is_p_closing(name: &str) -> bool {
    matches!(
        name,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "details"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "form"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "header"
            | "hr"
            | "main"
            | "nav"
            | "ol"
            | "p"
            | "pre"
            | "section"
            | "table"
            | "ul"
    )
}

fn find_tag_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote = 0u8;
    let mut awaiting_value = false;
    for (i, &b) in bytes.iter().enumerate() {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
            continue;
        }
        // Only an attribute value can open a quoted span. Brightspace sometimes
        // leaves stray quotes in attribute names after a broken style attribute.
        if b == b'>' {
            return Some(i);
        }
        if awaiting_value && !b.is_ascii_whitespace() {
            if matches!(b, b'"' | b'\'') {
                quote = b;
            }
            awaiting_value = false;
        } else if b == b'=' {
            awaiting_value = true;
        }
    }
    None
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for i in 0..=h.len() - n.len() {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) {
            return Some(i);
        }
    }
    None
}

fn parse_attrs(input: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let name_start = i;
        while i < bytes.len()
            && !bytes[i].is_ascii_whitespace()
            && bytes[i] != b'='
            && bytes[i] != b'/'
        {
            i += 1;
        }
        if i == name_start {
            i += 1;
            continue;
        }
        let name = input[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let value = if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                i += 1;
                let start = i;
                while i < bytes.len() && bytes[i] != q {
                    i += 1;
                }
                let raw = &input[start..i];
                if i < bytes.len() {
                    i += 1;
                }
                decode_entities(raw)
            } else {
                let start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                decode_entities(&input[start..i])
            }
        } else {
            String::new()
        };
        out.push((name, value));
    }
    out
}

pub fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let Some(semi) = rest.bytes().take(17).position(|b| b == b';') else {
            out.push('&');
            continue;
        };
        if rest[..semi].contains(|c: char| c.is_ascii_whitespace() || c == '&') {
            out.push('&');
            continue;
        }
        let ent = &rest[..semi];
        if let Some(decoded) = decode_named_or_numeric(ent) {
            out.push_str(decoded.as_str());
            rest = &rest[semi + 1..];
        } else {
            out.push('&');
            out.push_str(ent);
            out.push(';');
            rest = &rest[semi + 1..];
        }
    }
    out.push_str(rest);
    out
}

fn decode_named_or_numeric(ent: &str) -> Option<String> {
    if let Some(hex) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
        return u32::from_str_radix(hex, 16)
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string());
    }
    if let Some(dec) = ent.strip_prefix('#') {
        return dec
            .parse::<u32>()
            .ok()
            .and_then(char::from_u32)
            .map(|c| c.to_string());
    }
    let s = match ent {
        "amp" | "AMP" => "&",
        "lt" | "LT" => "<",
        "gt" | "GT" => ">",
        "quot" | "QUOT" => "\"",
        "apos" => "'",
        "nbsp" => "\u{00a0}",
        "ndash" => "\u{2013}",
        "mdash" => "\u{2014}",
        "lsquo" => "\u{2018}",
        "rsquo" => "\u{2019}",
        "ldquo" => "\u{201c}",
        "rdquo" => "\u{201d}",
        "hellip" => "\u{2026}",
        "bull" => "\u{2022}",
        "middot" => "\u{00b7}",
        "copy" => "\u{00a9}",
        "reg" => "\u{00ae}",
        "trade" => "\u{2122}",
        "times" => "\u{00d7}",
        "divide" => "\u{00f7}",
        "plusmn" => "\u{00b1}",
        "deg" => "\u{00b0}",
        "pound" => "\u{00a3}",
        "euro" => "\u{20ac}",
        "yen" => "\u{00a5}",
        "cent" => "\u{00a2}",
        "laquo" => "\u{00ab}",
        "raquo" => "\u{00bb}",
        "larr" => "\u{2190}",
        "rarr" => "\u{2192}",
        "uarr" => "\u{2191}",
        "darr" => "\u{2193}",
        "sect" => "\u{00a7}",
        "para" => "\u{00b6}",
        _ => return None,
    };
    Some(s.to_owned())
}

#[test]
fn broken_markup_takes_no_longer_than_its_length() {
    let start = std::time::Instant::now();
    parse_document(&"<a ".repeat(200_000));
    decode_entities(&"&".repeat(400_000));
    decode_entities(&format!("{};", "&x".repeat(200_000)));
    assert!(start.elapsed() < std::time::Duration::from_secs(5));
    assert_eq!(
        decode_entities("a &amp; b &#233; &nope; &"),
        "a & b é &nope; &"
    );
}

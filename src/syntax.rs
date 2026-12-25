//! Lightweight syntax highlighting and slider widget replacing `rune-kit`.

use crate::theme::palette;
use crate::ui::rgb;
use rune::{Color, Cursor, Drag, El, Phase, Span, Tx, el, row};

#[allow(clippy::too_many_arguments)]
pub fn slider<S: 'static>(
    key: impl Into<String>,
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    knob_color: Color,
    small: bool,
    on_change: impl Fn(&mut S, f32, bool, &mut Tx) + 'static,
) -> El {
    let p = palette();
    let span = (max - min).max(f32::EPSILON);
    let clamped = value.clamp(min, max);
    let frac = ((clamped - min) / span).clamp(0.0, 1.0);
    let track_h = if small { 4.0 } else { 5.0 };
    let knob_sz = if small { 12.0 } else { 14.0 };
    let hit_h = if small { 20.0 } else { 24.0 };

    row()
        .key(key)
        .w_full()
        .h(hit_h)
        .cursor(Cursor::Pointer)
        .items_center()
        .on_drag(move |s: &mut S, drag: &mut Drag, tx: &mut Tx| {
            let w = drag.w.max(1.0);
            let raw = min + (drag.x / w).clamp(0.0, 1.0) * span;
            let snapped = if step > 0.0 {
                ((raw - min) / step).round() * step + min
            } else {
                raw
            }
            .clamp(min, max);
            let done = matches!(drag.phase, Phase::Up);
            on_change(s, snapped, done, tx);
        })
        .child(
            el().grow(frac.max(0.0001))
                .h(track_h)
                .radius(track_h * 0.5)
                .fill(rgb(p.accent)),
        )
        .child(
            el().size(knob_sz, knob_sz)
                .shrink_by(0.0)
                .radius(knob_sz * 0.5)
                .fill(knob_color),
        )
        .child(
            el().grow((1.0 - frac).max(0.0001))
                .h(track_h)
                .radius(track_h * 0.5)
                .fill(rgb(p.border)),
        )
}

pub fn lang_for_path(path: &str) -> Option<&'static str> {
    let ext = path.rsplit('.').next()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "rs" => "rust",
        "java" => "java",
        "py" | "pyw" => "python",
        "js" | "mjs" | "cjs" | "jsx" => "javascript",
        "ts" | "mts" | "cts" | "tsx" => "typescript",
        "c" | "h" => "c",
        "cc" | "cpp" | "cxx" | "hpp" | "hxx" => "cpp",
        "cs" => "csharp",
        "go" => "go",
        "kt" | "kts" => "kotlin",
        "swift" => "swift",
        "rb" => "ruby",
        "php" => "php",
        "sh" | "bash" | "zsh" => "shell",
        "sql" => "sql",
        "json" | "jsonc" => "json",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "html" | "htm" | "xml" | "svg" => "html",
        "css" | "scss" => "css",
        "md" | "markdown" => "markdown",
        _ => return None,
    })
}

/// The colours are for comments, strings, numbers, keywords and types.
pub fn highlight(lang: Option<&str>, code: &str, colors: (u32, u32, u32, u32, u32)) -> Vec<Span> {
    let Some(lang) = lang else {
        return Vec::new();
    };
    let c_comment = rgb(colors.0);
    let c_string = rgb(colors.1);
    let c_number = rgb(colors.2);
    let c_keyword = rgb(colors.3);
    let c_type = rgb(colors.4);

    let hash_comments = matches!(lang, "python" | "ruby" | "shell" | "yaml" | "toml");
    let dash_comments = lang == "sql";
    let slash_comments = !matches!(lang, "python" | "yaml" | "toml" | "html" | "markdown");

    let bytes = code.as_bytes();
    let len = bytes.len();
    let mut i = 0;
    let mut spans = Vec::new();

    let mut push = |start: usize, end: usize, color: Color| {
        if end > start {
            let mut sp = Span::new(start, end);
            sp.color = Some(color);
            spans.push(sp);
        }
    };

    while i < len {
        let b = bytes[i];
        // Line comments
        if (slash_comments && b == b'/' && i + 1 < len && bytes[i + 1] == b'/')
            || (hash_comments && b == b'#')
            || (dash_comments && b == b'-' && i + 1 < len && bytes[i + 1] == b'-')
        {
            let start = i;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            push(start, i, c_comment);
            continue;
        }
        // Block comments /* ... */
        if slash_comments && b == b'/' && i + 1 < len && bytes[i + 1] == b'*' {
            let start = i;
            i += 2;
            while i + 1 < len && !(bytes[i] == b'*' && bytes[i + 1] == b'/') {
                i += 1;
            }
            i = (i + 2).min(len);
            push(start, i, c_comment);
            continue;
        }
        // HTML comments <!-- ... -->
        if lang == "html" && code[i..].starts_with("<!--") {
            let start = i;
            i = code[i + 4..].find("-->").map_or(len, |rel| i + 4 + rel + 3);
            push(start, i, c_comment);
            continue;
        }
        // Quoted strings
        if b == b'"'
            || b == b'\''
            || (b == b'`' && matches!(lang, "javascript" | "typescript" | "go" | "shell"))
        {
            let quote = b;
            let start = i;
            i += 1;
            while i < len {
                if bytes[i] == b'\\' && i + 1 < len {
                    // The escaped character may take several bytes.
                    i += 1 + code[i + 1..].chars().next().map_or(1, char::len_utf8);
                    continue;
                }
                if bytes[i] == quote {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' && quote != b'`' {
                    break;
                }
                i += 1;
            }
            push(start, i, c_string);
            continue;
        }
        // Numbers
        if b.is_ascii_digit() {
            let start = i;
            while i < len
                && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.' || bytes[i] == b'_')
            {
                i += 1;
            }
            push(start, i, c_number);
            continue;
        }
        // Identifiers / keywords / types
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < len && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &code[start..i];
            if is_keyword(lang, word) {
                push(start, i, c_keyword);
            } else if word.as_bytes()[0].is_ascii_uppercase()
                && word.len() > 1
                && word.bytes().any(|c| c.is_ascii_lowercase())
            {
                push(start, i, c_type);
            }
            continue;
        }
        // Advance past non-ASCII char cleanly
        i += code[i..].chars().next().map_or(1, char::len_utf8);
    }
    spans
}

fn is_keyword(lang: &str, word: &str) -> bool {
    match lang {
        "sql" => matches!(
            word.to_ascii_uppercase().as_str(),
            "SELECT"
                | "FROM"
                | "WHERE"
                | "INSERT"
                | "INTO"
                | "VALUES"
                | "UPDATE"
                | "SET"
                | "DELETE"
                | "CREATE"
                | "TABLE"
                | "DROP"
                | "ALTER"
                | "JOIN"
                | "LEFT"
                | "RIGHT"
                | "INNER"
                | "ON"
                | "GROUP"
                | "ORDER"
                | "BY"
                | "AS"
                | "AND"
                | "OR"
                | "NOT"
                | "NULL"
                | "PRIMARY"
                | "KEY"
                | "LIMIT"
        ),
        "json" => matches!(word, "true" | "false" | "null"),
        _ => matches!(
            word,
            "fn" | "let"
                | "mut"
                | "pub"
                | "struct"
                | "enum"
                | "impl"
                | "trait"
                | "for"
                | "while"
                | "loop"
                | "if"
                | "else"
                | "match"
                | "return"
                | "break"
                | "continue"
                | "use"
                | "mod"
                | "const"
                | "static"
                | "type"
                | "where"
                | "async"
                | "await"
                | "move"
                | "self"
                | "Self"
                | "super"
                | "crate"
                | "true"
                | "false"
                | "null"
                | "None"
                | "Some"
                | "Ok"
                | "Err"
                | "class"
                | "interface"
                | "extends"
                | "implements"
                | "public"
                | "private"
                | "protected"
                | "void"
                | "int"
                | "long"
                | "float"
                | "double"
                | "boolean"
                | "bool"
                | "char"
                | "byte"
                | "short"
                | "new"
                | "this"
                | "package"
                | "import"
                | "from"
                | "def"
                | "lambda"
                | "with"
                | "as"
                | "try"
                | "catch"
                | "except"
                | "finally"
                | "throw"
                | "throws"
                | "raise"
                | "yield"
                | "pass"
                | "in"
                | "is"
                | "and"
                | "or"
                | "not"
                | "function"
                | "var"
                | "export"
                | "default"
                | "switch"
                | "case"
                | "final"
                | "abstract"
                | "override"
                | "func"
                | "defer"
                | "go"
                | "chan"
                | "select"
                | "sizeof"
                | "typedef"
                | "namespace"
                | "template"
                | "typename"
                | "auto"
                | "do"
                | "then"
                | "fi"
                | "done"
                | "esac"
        ),
    }
}

#[test]
fn an_escaped_accented_letter_does_not_split_it() {
    let colors = (1, 2, 3, 4, 5);
    for code in ["let a = \"\\é\";", "\"\\λ", "\"\\", "'\\日'"] {
        for span in highlight(Some("rust"), code, colors) {
            assert!(code.get(span.start as usize..span.end as usize).is_some());
        }
    }
}

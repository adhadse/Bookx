//! Splitting a stylesheet or a chapter into top-level pieces (Stage D of the bisection) and locating text.

use std::ops::Range;

/// 1-based line number of byte offset `at`.
pub fn line_of(text: &str, at: usize) -> u32 {
    let at = at.min(text.len());
    1 + text.as_bytes()[..at]
        .iter()
        .filter(|b| **b == b'\n')
        .count() as u32
}

/// The top-level statements of a stylesheet: every rule (`sel { … }`), every at-rule with a block
/// (`@font-face { … }`, `@media { … }`) and every block-less at-rule (`@import …;`). Comments and strings are
/// respected; whitespace between statements belongs to no piece. Unterminated trailing text is one piece.
pub fn split_css(css: &str) -> Vec<Range<usize>> {
    let b = css.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let mut start: Option<usize> = None;
    let mut depth = 0usize;
    while i < b.len() {
        match b[i] {
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let end = css[i + 2..]
                    .find("*/")
                    .map(|p| i + 2 + p + 2)
                    .unwrap_or(b.len());
                if start.is_none() {
                    // a comment between statements is not a piece
                }
                i = end;
                continue;
            }
            b'"' | b'\'' => {
                let q = b[i];
                start.get_or_insert(i);
                i += 1;
                while i < b.len() && b[i] != q {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'{' => {
                start.get_or_insert(i);
                depth += 1;
            }
            b'}' => {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0
                        && let Some(s) = start.take()
                    {
                        out.push(s..i + 1);
                    }
                }
            }
            b';' if depth == 0 => {
                if let Some(s) = start.take() {
                    out.push(s..i + 1);
                }
            }
            c if !c.is_ascii_whitespace() => {
                start.get_or_insert(i);
            }
            _ => {}
        }
        i += 1;
    }
    if let Some(s) = start
        && css[s..].trim().len() > 1
    {
        out.push(s..css.len());
    }
    out
}

/// Byte ranges of the element children of `<body>` of an XHTML chapter (empty when it is not well-formed XML).
pub fn body_children(xhtml: &str) -> Vec<Range<usize>> {
    let Ok(doc) = roxmltree::Document::parse_with_options(
        xhtml,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return Vec::new();
    };
    let Some(body) = doc
        .descendants()
        .find(|n| n.is_element() && n.tag_name().name() == "body")
    else {
        return Vec::new();
    };
    body.children()
        .filter(|c| c.is_element())
        .map(|c| c.range())
        .collect()
}

/// Removes the given non-overlapping ranges from `text`.
pub fn without_ranges(text: &str, drop: &[Range<usize>]) -> String {
    let mut sorted: Vec<&Range<usize>> = drop.iter().collect();
    sorted.sort_by_key(|r| r.start);
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for r in sorted {
        if r.start < at || r.end > text.len() {
            continue;
        }
        out.push_str(&text[at..r.start]);
        at = r.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_statements_are_split() {
        let css = "@charset \"UTF-8\";\n/* c { */\n@font-face { font-family: \"A;{\"; src: url(a.ttf); }\nbody { margin: 0 }\n@media print { p { color: red } }\n@import 'x.css';";
        let parts: Vec<&str> = split_css(css).iter().map(|r| &css[r.clone()]).collect();
        assert_eq!(parts.len(), 5, "{parts:?}");
        assert_eq!(parts[0], "@charset \"UTF-8\";");
        assert!(parts[1].starts_with("@font-face") && parts[1].ends_with('}'));
        assert_eq!(parts[2], "body { margin: 0 }");
        assert!(parts[3].starts_with("@media") && parts[3].ends_with("} }"));
        assert_eq!(parts[4], "@import 'x.css';");
    }

    #[test]
    fn broken_css_does_not_loop_or_panic() {
        for css in [
            "",
            "{",
            "}}}",
            "a { b",
            "'unterminated",
            "/* open",
            "a{b{c{",
        ] {
            let _ = split_css(css);
        }
    }

    #[test]
    fn lines() {
        assert_eq!(line_of("a\nb\nc", 0), 1);
        assert_eq!(line_of("a\nb\nc", 2), 2);
        assert_eq!(line_of("a\nb\nc", 4), 3);
        assert_eq!(line_of("a", 99), 1);
    }

    #[test]
    fn body_children_ranges_and_removal() {
        let x = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title></head><body><p>a</p>text<table><tr><td>b</td></tr></table><p>c</p></body></html>";
        let kids = body_children(x);
        assert_eq!(kids.len(), 3);
        assert_eq!(&x[kids[1].clone()], "<table><tr><td>b</td></tr></table>");
        let cut = without_ranges(x, &[kids[1].clone()]);
        assert!(cut.contains("<p>a</p>text<p>c</p>"));
        assert!(body_children("<html><body><p>").is_empty());
    }
}

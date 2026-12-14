//! Small string/path helpers shared by the whole core.

use roxmltree::{Document, ParsingOptions};

/// Most attributes one element may carry. Real documents have a few dozen; the XML parser checks
/// each new attribute against the earlier ones, so a hostile element with a million of them would
/// take minutes (30 000 take 7 s in a debug build).
pub const MAX_ATTRS_PER_ELEMENT: usize = crate::limits::ATTRS_PER_ELEMENT;

/// Does some start tag in `text` carry more than [`MAX_ATTRS_PER_ELEMENT`] attributes? One linear
/// pass; comments, CDATA, processing instructions and quoted values are skipped.
pub fn has_attribute_flood(text: &str) -> bool {
    let b = text.as_bytes();
    let (mut i, n) = (0, b.len());
    let skip_to = |from: usize, end: &[u8]| -> usize {
        b[from..]
            .windows(end.len())
            .position(|w| w == end)
            .map_or(n, |p| from + p + end.len())
    };
    while i < n {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            i = skip_to(i + 4, b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = skip_to(i + 9, b"]]>");
        } else if rest.starts_with(b"<?") {
            i = skip_to(i + 2, b"?>");
        } else if rest.starts_with(b"<!") {
            i = skip_to(i + 2, b">");
        } else {
            i += 1;
            let (mut quote, mut attrs) = (0u8, 0usize);
            while i < n {
                let c = b[i];
                i += 1;
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = c;
                    attrs += 1;
                    if attrs > MAX_ATTRS_PER_ELEMENT {
                        return true;
                    }
                } else if c == b'>' {
                    break;
                }
            }
        }
    }
    false
}

/// Deepest element nesting accepted in HTML from a book, feed or web page. html5ever and every
/// recursive walk over its tree overflow the stack long before 100 000 levels.
pub const MAX_HTML_DEPTH: usize = crate::limits::HTML_DEPTH;

/// Does `text` nest elements deeper than [`MAX_HTML_DEPTH`]? One linear pass over the tags that
/// stay open; void elements, self-closed tags and elements whose end tag is optional (`p`, `li`,
/// `td`, ...) are not counted, so ordinary tag soup does not trip it.
pub fn has_excessive_nesting(text: &str) -> bool {
    const SKIP: &[&str] = &[
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr", "p", "li", "dt", "dd", "tr", "td", "th", "option", "optgroup",
        "tbody", "thead", "tfoot", "colgroup", "caption", "html", "head", "body", "rb", "rt", "rp",
        "rtc",
    ];
    let b = text.as_bytes();
    let (mut i, mut depth) = (0usize, 0usize);
    while let Some(off) = b[i..].iter().position(|&c| c == b'<') {
        i += off + 1;
        let Some(&c) = b.get(i) else { break };
        if c == b'/' {
            depth = depth.saturating_sub(1);
            continue;
        }
        if !c.is_ascii_alphabetic() {
            continue;
        }
        let end = b[i..]
            .iter()
            .position(|&c| !(c.is_ascii_alphanumeric() || c == b'-' || c == b':'))
            .map_or(b.len(), |p| i + p);
        let name = text[i..end].to_ascii_lowercase();
        if SKIP.contains(&name.as_str()) {
            continue;
        }
        // find the end of the tag, skipping quoted values; `/>` closes it at once
        let (mut j, mut q, mut selfclosed) = (end, 0u8, false);
        while j < b.len() {
            let ch = b[j];
            if q != 0 {
                if ch == q {
                    q = 0;
                }
            } else if ch == b'"' || ch == b'\'' {
                q = ch;
            } else if ch == b'>' {
                selfclosed = j > 0 && b[j - 1] == b'/';
                break;
            }
            j += 1;
        }
        if !selfclosed {
            depth += 1;
            if depth > MAX_HTML_DEPTH {
                return true;
            }
        }
        i = j.max(end);
    }
    false
}

/// Elements that have no content and no end tag in HTML; `<br/>` and friends stay as they are.
const VOID_ELEMENTS: &[&str] = &[
    "area", "base", "basefont", "bgsound", "br", "col", "command", "embed", "frame", "hr", "image",
    "img", "input", "isindex", "keygen", "link", "meta", "param", "source", "track", "wbr",
];

/// Whether `text` is an XHTML document (EPUB content documents are): an XML declaration, or the
/// XHTML namespace on the root element. Plain HTML (a description, a web page) is not.
pub fn looks_like_xhtml(text: &str) -> bool {
    let head = &text.as_bytes()[..text.len().min(4096)];
    let head = String::from_utf8_lossy(head);
    let t = head.trim_start_matches('\u{feff}').trim_start();
    t.starts_with("<?xml") || head.contains("http://www.w3.org/1999/xhtml")
}

/// Turns the empty-element tags of an XHTML document (`<span class="pbm"/>`, `<a id="x"/>`,
/// `<div/>`) into start and end tags, which is what the XML parser an EPUB reader must use makes of
/// them. The HTML parser ignores the slash on a non-void element and would leave it open, so
/// everything after it up to the end of the paragraph (or of the document) became its child.
/// Void elements, comments, CDATA, processing instructions, quoted attribute values and the text
/// of `<script>` and `<style>` are left alone. One linear pass.
pub fn expand_empty_elements(text: &str) -> std::borrow::Cow<'_, str> {
    let b = text.as_bytes();
    if !text.contains("/>") {
        return std::borrow::Cow::Borrowed(text);
    }
    let n = b.len();
    let skip_to = |from: usize, end: &[u8]| -> usize {
        b[from.min(n)..]
            .windows(end.len())
            .position(|w| w == end)
            .map_or(n, |p| from + p + end.len())
    };
    let mut out = String::with_capacity(n + 64);
    let (mut i, mut copied) = (0usize, 0usize);
    while i < n {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &b[i..];
        if rest.starts_with(b"<!--") {
            i = skip_to(i + 4, b"-->");
        } else if rest.starts_with(b"<![CDATA[") {
            i = skip_to(i + 9, b"]]>");
        } else if rest.starts_with(b"<?") {
            i = skip_to(i + 2, b"?>");
        } else if rest.starts_with(b"<!") {
            i = skip_to(i + 2, b">");
        } else if rest.get(1).is_some_and(|c| c.is_ascii_alphabetic()) {
            let name_end = b[i + 1..]
                .iter()
                .position(|&c| {
                    !(c.is_ascii_alphanumeric() || matches!(c, b'-' | b':' | b'_' | b'.'))
                })
                .map_or(n, |p| i + 1 + p);
            let name = text[i + 1..name_end].to_ascii_lowercase();
            let (mut j, mut quote) = (name_end, 0u8);
            while j < n {
                let c = b[j];
                if quote != 0 {
                    if c == quote {
                        quote = 0;
                    }
                } else if c == b'"' || c == b'\'' {
                    quote = c;
                } else if c == b'>' {
                    break;
                }
                j += 1;
            }
            let end = (j + 1).min(n);
            let local = name.rsplit(':').next().unwrap_or(&name);
            if j < n && j > i && b[j - 1] == b'/' && !VOID_ELEMENTS.contains(&local) {
                out.push_str(&text[copied..j - 1]);
                out.push_str("></");
                out.push_str(&text[i + 1..name_end]);
                out.push('>');
                copied = end;
            } else if j < n && b[j - 1] != b'/' && matches!(local, "script" | "style") {
                // raw text: nothing in it is markup
                let close = format!("</{local}");
                let lower = text[end..].to_ascii_lowercase();
                let at = lower.find(&close).map_or(n, |p| end + p);
                i = at;
                continue;
            }
            i = end;
        } else {
            i += 1;
        }
    }
    if copied == 0 {
        return std::borrow::Cow::Borrowed(text);
    }
    out.push_str(&text[copied..]);
    std::borrow::Cow::Owned(out)
}

/// `scraper::Html::parse_document` for text that may be hostile: html5ever compares every new
/// attribute with the earlier ones of its element, so a flood of attributes (see
/// [`has_attribute_flood`]) is parsed as an empty document instead of tying a thread up for minutes.
///
/// A document that is XHTML (see [`looks_like_xhtml`]) has its empty-element tags expanded first
/// ([`expand_empty_elements`]), so that `<span class="pbm"/>` is an empty element as in XML and not
/// an unclosed one as in HTML. Text that is not well formed XML is still read by the (forgiving) HTML parser.
pub fn parse_html_document(text: &str) -> scraper::Html {
    if has_attribute_flood(text) || has_excessive_nesting(text) {
        return scraper::Html::parse_document("");
    }
    if looks_like_xhtml(text) {
        return scraper::Html::parse_document(&expand_empty_elements(text));
    }
    scraper::Html::parse_document(text)
}

/// The fragment version of [`parse_html_document`].
pub fn parse_html_fragment(text: &str) -> scraper::Html {
    if has_attribute_flood(text) || has_excessive_nesting(text) {
        return scraper::Html::parse_fragment("");
    }
    scraper::Html::parse_fragment(text)
}

pub fn parse_xml(text: &str) -> anyhow::Result<Document<'_>> {
    let text = text.trim_start_matches('\u{feff}');
    if has_attribute_flood(text) {
        anyhow::bail!(
            "an element has more than {MAX_ATTRS_PER_ELEMENT} attributes (hostile or corrupt file)"
        );
    }
    let opts = ParsingOptions {
        allow_dtd: true,
        ..Default::default()
    };
    Ok(Document::parse_with_options(text, opts)?)
}

pub fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn percent_encode_path(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Normalises `a/b/../c` style paths (no leading slash in the result).
pub fn normalize_path(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

pub fn parent_dir(path: &str) -> &str {
    match path.rfind('/') {
        Some(i) => &path[..i],
        None => "",
    }
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

pub fn extension(path: &str) -> String {
    file_name(path)
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn join_path(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        normalize_path(name)
    } else {
        normalize_path(&format!("{dir}/{name}"))
    }
}

/// Resolves `href` (possibly with `#fragment`) relative to the directory `base_dir`
/// inside the archive. Returns the archive path and the fragment, if any.
pub fn resolve_href(base_dir: &str, href: &str) -> (String, Option<String>) {
    let (path, frag) = match href.split_once('#') {
        Some((p, f)) => (p, Some(percent_decode(f))),
        None => (href, None),
    };
    let path = path.split('?').next().unwrap_or("");
    let path = percent_decode(path);
    let full = if path.is_empty() {
        String::new()
    } else if let Some(stripped) = path.strip_prefix('/') {
        normalize_path(stripped)
    } else {
        join_path(base_dir, &path)
    };
    (full, frag.filter(|f| !f.is_empty()))
}

/// Does this href point outside the book (a URL, not an archive path)? This is a *classification*
/// for converters and checkers (`data:` images and `ftp:` links are not archive files); it is not
/// permission to open anything. To open a link from a book use [`safe_external_url`].
pub fn is_external(href: &str) -> bool {
    let h = href.trim().to_ascii_lowercase();
    h.starts_with("http://")
        || h.starts_with("https://")
        || h.starts_with("mailto:")
        || h.starts_with("ftp://")
        || h.starts_with("data:")
}

/// The longest link Bookx hands to the desktop.
pub const MAX_LAUNCH_URL: usize = crate::limits::LAUNCH_URL_BYTES;

/// The only gate between a link in a book (or feed, or metadata) and the desktop's URI handler.
/// Returns the URL to open, or `None` when it must not be opened.
///
/// Allowed: `http://host...`, `https://host...` and `mailto:` (without Thunderbird-style `attach`
/// parameters). Everything else is refused: `file:`, `data:`, `javascript:`, `ftp:`, `smb:`, `ssh:`,
/// `x-scheme-handler`, custom `bookx:`-style schemes, relative and protocol-relative links, and any
/// URL with control characters, spaces or backslashes (browsers read `http:\\evil` and
/// `java\tscript:` differently from a parser, so they are refused, not repaired), or with
/// characters that hide the real text (bidi overrides, zero-width, line separators).
/// Leading and trailing ASCII whitespace is trimmed. The scheme must be ASCII.
pub fn safe_external_url(href: &str) -> Option<String> {
    let u = href.trim_matches(|c: char| c.is_ascii_whitespace());
    if u.is_empty() || u.len() > MAX_LAUNCH_URL {
        return None;
    }
    if u.chars().any(|c| {
        c.is_control()
            || c.is_whitespace()
            || c == '\\'
            || matches!(
                c,
                '\u{200B}'..='\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2060}'..='\u{2064}'
                    | '\u{2066}'..='\u{2069}'
                    | '\u{FEFF}'
                    | '\u{FFF9}'..='\u{FFFB}'
            )
    }) {
        return None;
    }
    let (scheme, rest) = u.split_once(':')?;
    if !scheme.is_ascii() {
        return None;
    }
    match scheme.to_ascii_lowercase().as_str() {
        "http" | "https" => {
            let after = rest.strip_prefix("//")?;
            let authority = after.split(['/', '?', '#']).next().unwrap_or("");
            let host = authority.rsplit('@').next().unwrap_or("");
            let host = match host.strip_prefix('[') {
                Some(h) => h.split(']').next().unwrap_or(""),
                None => host.split(':').next().unwrap_or(""),
            };
            if host.is_empty() || host.starts_with('.') {
                return None;
            }
            Some(u.to_string())
        }
        "mailto" => {
            let (addr, query) = rest.split_once('?').unwrap_or((rest, ""));
            if addr.is_empty() && query.is_empty() {
                return None;
            }
            let q = percent_decode(query).to_ascii_lowercase();
            // `attach=` makes some mail clients attach a local file to the message
            if q.split('&').any(|kv| {
                let k = kv.split('=').next().unwrap_or("").trim();
                matches!(k, "attach" | "attachment" | "x-attach")
            }) {
                return None;
            }
            Some(u.to_string())
        }
        _ => None,
    }
}

/// Builds the href that, when written inside the file `from_file`, points at `to`.
pub fn relative_href(from_file: &str, to: &str) -> String {
    let (to_path, frag) = match to.split_once('#') {
        Some((p, f)) => (p, Some(f)),
        None => (to, None),
    };
    let from_dir: Vec<&str> = parent_dir(from_file)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    let to_parts: Vec<&str> = to_path.split('/').filter(|s| !s.is_empty()).collect();
    let mut common = 0;
    while common < from_dir.len()
        && common + 1 < to_parts.len()
        && from_dir[common] == to_parts[common]
    {
        common += 1;
    }
    let mut out = String::new();
    for _ in common..from_dir.len() {
        out.push_str("../");
    }
    out.push_str(&to_parts[common..].join("/"));
    let mut out = percent_encode_path(&out);
    if let Some(f) = frag {
        out.push('#');
        out.push_str(f);
    }
    out
}

pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c if (c as u32) < 0x20 && c != '\n' && c != '\t' && c != '\r' => {}
            c => out.push(c),
        }
    }
    out
}

pub fn media_type_for(path: &str) -> &'static str {
    match extension(path).as_str() {
        "xhtml" | "xht" => "application/xhtml+xml",
        "html" | "htm" => "text/html",
        "css" => "text/css",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "ncx" => "application/x-dtbncx+xml",
        "opf" => "application/oebps-package+xml",
        "js" => "text/javascript",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "xml" => "application/xml",
        "txt" => "text/plain",
        _ => "application/octet-stream",
    }
}

pub fn is_image_path(path: &str) -> bool {
    matches!(
        extension(path).as_str(),
        "jpg" | "jpeg" | "png" | "gif" | "svg" | "webp" | "bmp"
    )
}

pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["B", "KB", "MB", "GB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// "The Rust Book" -> "Rust Book, The"
pub fn title_sort(title: &str) -> String {
    let t = title.trim();
    for art in ["The ", "A ", "An "] {
        if t.len() > art.len()
            && t.get(..art.len())
                .is_some_and(|h| h.eq_ignore_ascii_case(art))
        {
            return format!("{}, {}", &t[art.len()..], &t[..art.len() - 1]);
        }
    }
    t.to_string()
}

/// "Ada Lovelace" -> "Lovelace, Ada"
pub fn author_sort(author: &str) -> String {
    let a = author.trim();
    if a.contains(',') {
        return a.to_string();
    }
    let parts: Vec<&str> = a.split_whitespace().collect();
    match parts.len() {
        0 | 1 => a.to_string(),
        _ => format!(
            "{}, {}",
            parts[parts.len() - 1],
            parts[..parts.len() - 1].join(" ")
        ),
    }
}

pub fn sanitize_filename(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    let mut s: String = cleaned.chars().take(80).collect();
    if s.is_empty() {
        s = "Unknown".into();
    }
    if is_windows_device_name(&s) {
        s.insert(0, '_');
    }
    s
}

/// The `\\?\` form of an absolute Windows path that is too long for the classic API (260 characters), for code that
/// passes the path to a C library which does not add the prefix itself (SQLite). `None` when the path is short enough,
/// relative, or already in that form. `/` becomes `\` (the prefix switches off the translation).
pub fn windows_verbatim(path: &str) -> Option<String> {
    const LIMIT: usize = 240;
    if path.chars().count() < LIMIT || path.starts_with("\\\\?\\") {
        return None;
    }
    let p = path.replace('/', "\\");
    if let Some(unc) = p.strip_prefix("\\\\") {
        return Some(format!("\\\\?\\UNC\\{unc}"));
    }
    let b = p.as_bytes();
    (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\')
        .then(|| format!("\\\\?\\{p}"))
}

/// `windows_verbatim` on a `Path`; on other systems the path is returned unchanged.
pub fn long_path(path: &std::path::Path) -> std::path::PathBuf {
    if cfg!(windows) {
        if let Some(v) = path.to_str().and_then(windows_verbatim) {
            return v.into();
        }
    }
    path.to_path_buf()
}

/// True when Windows treats the name as a device (`CON`, `NUL.epub`, `com1.txt`, `LPT3`): the part before the first
/// dot, without trailing spaces, is a reserved name in any case. A file or folder of that name cannot be created or
/// opened normally there, so the library layout and every exported file name avoid it on all systems (a library is
/// often synced to a Windows machine).
pub fn is_windows_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or("").trim_end_matches(' ');
    let up = stem.to_uppercase();
    matches!(
        up.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((up.starts_with("COM") || up.starts_with("LPT"))
        && up.chars().count() == 4
        && up
            .chars()
            .nth(3)
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³')))
}

/// Whether one file or folder name is plain on Windows: not empty, not a device name (`CON`, `NUL.epub`), no
/// separator, no `:` (drive letters and alternate data streams: `a.epub:x`), no wildcard or other character
/// Windows reserves, no control character, and no trailing dot or space (Windows drops them, so the name
/// that was checked is not the name that is opened).
pub fn windows_component_ok(c: &str) -> bool {
    !c.is_empty()
        && !c.ends_with(['.', ' '])
        && !c.chars().any(|ch| {
            ch.is_control() || matches!(ch, ':' | '*' | '?' | '<' | '>' | '|' | '"' | '/' | '\\')
        })
        && !is_windows_device_name(c)
}

/// Whether a path that comes from untrusted data (a catalogue, a restored backup) names something on a *local
/// drive* on Windows: `C:\dir\file` or its verbatim form `\\?\C:\dir\file` (what [`windows_verbatim`] makes
/// for long paths), with plain components only (see [`windows_component_ok`]) and no `.` or `..`.
///
/// Refused: UNC (`\\host\share`, `\\?\UNC\...`, `//host/share`), device namespace (`\\.\pipe\x`,
/// `\\?\GLOBALROOT\...`, `\\?\Volume{...}`), drive-relative (`C:x`), rooted without a drive (`\x`) and relative
/// paths. Opening a UNC path makes Windows contact that host (SMB or WebDAV) and send the user's NTLM
/// credentials before the file is even looked at. A pure function of the text, so it is tested on every system.
pub fn windows_local_path_ok(path: &str) -> bool {
    let rest = path.strip_prefix(r"\\?\").unwrap_or(path);
    let b = rest.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || !matches!(b[2], b'\\' | b'/') {
        return false;
    }
    rest[3..]
        .split(['\\', '/'])
        .all(|c| c != "." && c != ".." && windows_component_ok(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_paths_that_leave_the_local_drives_are_not_local() {
        for ok in [
            r"C:\Users\me\Books\a.epub",
            "C:/Users/me/Books/a b.epub",
            r"\\?\C:\Users\me\Books\a.epub",
            r"d:\Büchér\日本\x (1).epub",
        ] {
            assert!(windows_local_path_ok(ok), "{ok}");
        }
        for bad in [
            r"\\evil\share\a.epub",
            "//evil/share/a.epub",
            r"\\?\UNC\evil\share\a.epub",
            r"\\?\unc\evil\share\a.epub",
            r"\\.\pipe\a.epub",
            r"\\.\C:\a.epub",
            r"\\?\GLOBALROOT\Device\x\a.epub",
            r"\\?\Volume{01234567-89ab-cdef-0123-456789abcdef}\a.epub",
            r"\\evil@80\x\y.epub",
            r"C:\x\CON.epub",
            r"C:\x\nul",
            r"C:\x\com1.txt.epub",
            r"C:\x\a.epub:stream.epub",
            r"C:\x\a.epub::$DATA",
            r"C:a.epub",
            r"\x\a.epub",
            r"a\b.epub",
            "a.epub",
            "",
            r"C:\",
            r"C:\x\..\a.epub",
            r"C:\x\.\a.epub",
            r"C:\x\\a.epub",
            r"C:\x\a.epub.",
            r"C:\x \a.epub",
            r"C:\x\a*.epub",
            "C:\\x\\a\u{1}.epub",
        ] {
            assert!(!windows_local_path_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn windows_components_are_plain_names() {
        for ok in [
            "Author", "a b", "Book (1)", "日本", "a.b.c", "COM10", "CONSOLE",
        ] {
            assert!(windows_component_ok(ok), "{ok}");
        }
        for bad in [
            "", "CON", "con.txt", "NUL ", "a:b", "x?", "a|b", "a.", "b ", "a\\b", "a/b",
        ] {
            assert!(!windows_component_ok(bad), "{bad:?}");
        }
    }

    #[test]
    fn long_windows_paths_get_the_verbatim_prefix() {
        let long = format!("C:/Users/x/{}/library", "a".repeat(260));
        let v = windows_verbatim(&long).unwrap();
        assert!(
            v.starts_with("\\\\?\\C:\\Users\\x\\aaa")
                && v.ends_with("\\library")
                && !v.contains('/')
        );
        let unc = format!("\\\\srv\\share\\{}", "b".repeat(250));
        assert!(
            windows_verbatim(&unc)
                .unwrap()
                .starts_with("\\\\?\\UNC\\srv\\share\\")
        );
        assert_eq!(windows_verbatim("C:/short/path"), None);
        assert_eq!(
            windows_verbatim(&format!("\\\\?\\C:\\{}", "a".repeat(300))),
            None
        );
        assert_eq!(windows_verbatim(&"rel/".repeat(100)), None);
    }

    #[test]
    fn device_names_get_a_prefix_and_other_names_do_not() {
        for bad in [
            "CON",
            "nul",
            "Aux",
            "PRN",
            "COM1",
            "lpt9",
            "NUL.epub",
            "con.tar.gz",
            "COM³",
            "CON ",
        ] {
            assert!(is_windows_device_name(bad), "{bad}");
            assert!(sanitize_filename(bad).starts_with('_'), "{bad}");
        }
        for ok in [
            "Console", "CONTRACT", "COM10", "COM", "LPT", "Nulla", "The CON", "x.CON",
        ] {
            assert!(!is_windows_device_name(ok), "{ok}");
            assert_eq!(sanitize_filename(ok), ok);
        }
        // trailing dot or space is trimmed first, then the device name is caught
        assert_eq!(sanitize_filename("aux. "), "_aux");
    }

    #[test]
    fn resolves() {
        assert_eq!(
            resolve_href("OEBPS/text", "../images/a%20b.png#x"),
            ("OEBPS/images/a b.png".into(), Some("x".into()))
        );
        assert_eq!(
            resolve_href("OEBPS", "#top"),
            ("".into(), Some("top".into()))
        );
    }

    #[test]
    fn an_attribute_flood_is_refused_in_linear_time() {
        let flood = format!(
            "<r {}/>",
            (0..MAX_ATTRS_PER_ELEMENT + 1)
                .map(|i| format!("a{i}='1'"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let t = std::time::Instant::now();
        assert!(parse_xml(&flood).is_err());
        // a million attributes (about 10 MB) is still answered at once
        let huge = format!("<r {}/>", "a='1' ".repeat(1_000_000));
        assert!(parse_xml(&huge).is_err());
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t.elapsed()
        );
        // html5ever has the same quadratic check; the guarded entry points answer at once
        let html = format!("<p {}>x</p>", "a='1' ".repeat(400_000));
        let t = std::time::Instant::now();
        let doc = parse_html_document(&html);
        let frag = parse_html_fragment(&html);
        assert!(doc.root_element().text().collect::<String>().is_empty());
        assert!(frag.root_element().text().collect::<String>().is_empty());
        assert!(
            t.elapsed() < std::time::Duration::from_secs(5),
            "{:?}",
            t.elapsed()
        );
        assert!(
            parse_html_document("<p class='a'>hi</p>")
                .root_element()
                .text()
                .any(|t| t == "hi")
        );
        // normal documents, odd quoting and `=` in text are fine
        assert!(
            parse_xml("<r a='1' b=\"x>y=z\"><!-- <a b='1' c='2'> --><![CDATA[<x y='1'>]]>k=v</r>")
                .is_ok()
        );
        let many_ok = format!(
            "<r {}/>",
            (0..200)
                .map(|i| format!("a{i}='1'"))
                .collect::<Vec<_>>()
                .join(" ")
        );
        assert!(parse_xml(&many_ok).is_ok());
        // the flood is per element, not per document
        let many_elements = format!("<r>{}</r>", "<e a='1' b='2'/>".repeat(100_000));
        assert!(parse_xml(&many_elements).is_ok());
    }

    #[test]
    fn absurd_html_nesting_is_refused_before_the_parser_can_overflow() {
        let deep = format!("{}x{}", "<div>".repeat(100_000), "</div>".repeat(100_000));
        assert!(has_excessive_nesting(&deep));
        assert!(
            parse_html_document(&deep)
                .root_element()
                .text()
                .next()
                .is_none()
        );
        assert!(has_excessive_nesting(&"<div><p><span><b>".repeat(50_000)));
        assert!(has_excessive_nesting(&format!(
            "{}x",
            "<a href='>'>".repeat(5000)
        )));
        // ordinary documents, tag soup and long flat lists are fine
        assert!(!has_excessive_nesting(
            &"<p>text<br>more<img src=a.png>".repeat(100_000)
        ));
        assert!(!has_excessive_nesting(
            &"<ul><li>a<li>b<li>c</ul>".repeat(50_000)
        ));
        assert!(!has_excessive_nesting(&"<div>x</div>".repeat(100_000)));
        assert!(!has_excessive_nesting(&"<div/>".repeat(100_000)));
        assert!(!has_excessive_nesting(&nested_ok(1500)));
        assert!(
            parse_html_document("<p>hi</p>")
                .root_element()
                .text()
                .any(|t| t == "hi")
        );
    }

    fn nested_ok(n: usize) -> String {
        format!("{}x{}", "<div>".repeat(n), "</div>".repeat(n))
    }

    #[test]
    fn relative() {
        assert_eq!(
            relative_href("OEBPS/toc.ncx", "OEBPS/text/ch1.xhtml#a"),
            "text/ch1.xhtml#a"
        );
        assert_eq!(
            relative_href("OEBPS/text/nav.xhtml", "OEBPS/images/a b.png"),
            "../images/a%20b.png"
        );
    }

    #[test]
    fn only_http_https_and_mailto_are_ever_opened() {
        for ok in [
            "http://example.com",
            "https://example.com/a?b=c#d",
            "  https://example.com/x \n",
            "HTTPS://EXAMPLE.COM/",
            "https://[::1]:8080/x",
            "https://example.com/\u{65e5}\u{672c}",
            "mailto:me@example.com",
            "MAILTO:me@example.com?subject=hi",
        ] {
            assert!(safe_external_url(ok).is_some(), "{ok:?} should open");
        }
        assert_eq!(
            safe_external_url("  https://example.com/x \n").as_deref(),
            Some("https://example.com/x")
        );
        for bad in [
            "",
            "   ",
            "ftp://example.com/x",
            "data:text/html;base64,PHNjcmlwdD4=",
            "DATA:image/png;base64,AAAA",
            "file:///etc/passwd",
            "FILE:///etc/passwd",
            "javascript:alert(1)",
            "JaVaScRiPt:alert(1)",
            "java\tscript:alert(1)",
            "java\nscript:alert(1)",
            "\u{0}javascript:alert(1)",
            "\u{1}https://example.com",
            "https://exa\u{0}mple.com",
            "https://example.com/a\u{7f}",
            "https://example.com/a b",
            "https://example.com/\u{a0}x",
            "https:\\\\example.com",
            "http:/example.com",
            "http:example.com",
            "https://",
            "https:///x",
            "https://@/x",
            "//example.com/x",
            "/etc/passwd",
            "chapter1.xhtml#a",
            "smb://host/share",
            "ssh://host",
            "sftp://host",
            "vbscript:msgbox(1)",
            "x-scheme-handler/https://a",
            "bookx://open?id=1",
            "tel:+123456",
            "intent://x",
            "\u{ff48}ttps://example.com",
            "https\u{ff1a}//example.com",
            "https://example.com/\u{202e}gpj.exe",
            "https://example.com/\u{200b}",
            "https://example.com/\u{2028}",
            "https://example.com/\u{feff}",
            "mailto:",
            "mailto:?attach=/etc/passwd",
            "mailto:me@example.com?subject=x&Attach=/home/u/.ssh/id_rsa",
            "mailto:me@example.com?%61ttach=/etc/passwd",
            "mailto:me@example.com?attachment=/etc/passwd",
        ] {
            assert!(safe_external_url(bad).is_none(), "{bad:?} must not open");
        }
        assert!(safe_external_url(&format!("https://e.com/{}", "a".repeat(9000))).is_none());
    }

    #[test]
    fn is_external_stays_a_classification_not_permission() {
        // converters rely on this to skip inline images and ftp links
        assert!(is_external("data:image/png;base64,AAAA"));
        assert!(safe_external_url("data:image/png;base64,AAAA").is_none());
        assert!(is_external("ftp://example.com/x"));
        assert!(safe_external_url("ftp://example.com/x").is_none());
    }

    #[test]
    fn sorts() {
        assert_eq!(title_sort("The Rust Book"), "Rust Book, The");
        // regression: a multi-byte character straddling the article length used to panic
        assert_eq!(title_sort("Война и мир"), "Война и мир");
        assert_eq!(title_sort("日本語の本"), "日本語の本");
        assert_eq!(title_sort("Ää"), "Ää");
        assert_eq!(title_sort("The Ünïcode"), "Ünïcode, The");
        assert_eq!(author_sort("Ada Lovelace"), "Lovelace, Ada");
        assert_eq!(percent_decode("a%20b%"), "a b%");
    }
}

#[cfg(test)]
mod xhtml_tests {
    use super::*;
    use scraper::Selector;

    const PAGE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body>
<p>one<span aria-hidden="true" class="pbm"/><span class="pnum">12</span> two</p><p id="second">three</p></body></html>"#;

    fn sel(h: &scraper::Html, q: &str) -> usize {
        h.select(&Selector::parse(q).unwrap()).count()
    }

    #[test]
    fn the_html_parser_alone_leaves_a_self_closed_span_open() {
        // the bug of issue 120: what html5ever makes of `<span class="pbm"/>`
        let h = scraper::Html::parse_document(PAGE);
        assert_eq!(sel(&h, "span.pbm span.pnum"), 1, "pnum swallowed by pbm");
        assert_eq!(sel(&h, "body > p#second"), 1);
    }

    #[test]
    fn self_closed_elements_of_an_xhtml_document_are_empty() {
        let h = parse_html_document(PAGE);
        assert_eq!(sel(&h, "span.pbm span.pnum"), 0, "pbm is empty");
        assert_eq!(sel(&h, "p > span.pbm"), 1);
        assert_eq!(sel(&h, "p > span.pnum"), 1);
        let pbm = h
            .select(&Selector::parse("span.pbm").unwrap())
            .next()
            .unwrap();
        assert_eq!(pbm.text().collect::<String>(), "");
        assert_eq!(pbm.value().attr("aria-hidden"), Some("true"));
        let p = h.select(&Selector::parse("p").unwrap()).next().unwrap();
        assert_eq!(p.text().collect::<String>(), "one12 two");
    }

    #[test]
    fn void_elements_comments_quotes_and_raw_text_are_left_alone() {
        let src = r#"<?xml version="1.0"?><html xmlns="http://www.w3.org/1999/xhtml"><head><style>a > b { x: y } p/>q</style><script>if (a<b && c/>d) {}</script></head><body><!-- <span/> --><p>a<br/>b<img src="x.png" alt="a/>b"/><a id="t"/>c</p><div title="x/>y"/>after</body></html>"#;
        let out = expand_empty_elements(src);
        assert!(out.contains("<br/>") && out.contains(r#"<img src="x.png" alt="a/>b"/>"#));
        assert!(out.contains("<!-- <span/> -->"), "comments are not touched");
        assert!(
            out.contains("p/>q</style>") && out.contains("c/>d)"),
            "raw text is not touched"
        );
        assert!(out.contains(r#"<a id="t"></a>"#));
        assert!(out.contains(r#"<div title="x/>y"></div>after"#));
        let h = parse_html_document(src);
        assert_eq!(sel(&h, "a#t"), 1);
        assert_eq!(sel(&h, "div > a"), 0);
        let body = h.select(&Selector::parse("body").unwrap()).next().unwrap();
        assert!(body.text().collect::<String>().ends_with("after"));
    }

    #[test]
    fn plain_html_is_parsed_as_html() {
        // no XML declaration, no XHTML namespace: HTML rules, nothing is rewritten
        assert!(!looks_like_xhtml("<p>a<span/>b</p>"));
        assert!(looks_like_xhtml("\u{feff}  <?xml version='1.0'?><html/>"));
        assert!(looks_like_xhtml(
            r#"<html xmlns="http://www.w3.org/1999/xhtml"></html>"#
        ));
        let h = parse_html_document(r#"<p>a<span class="s"/>b</p>"#);
        let span = h
            .select(&Selector::parse("span.s").unwrap())
            .next()
            .unwrap();
        assert_eq!(
            span.text().collect::<String>(),
            "b",
            "HTML: the slash is ignored"
        );
    }

    #[test]
    fn documents_without_empty_elements_are_not_copied() {
        assert!(matches!(
            expand_empty_elements("<p>no empties</p>"),
            std::borrow::Cow::Borrowed(_)
        ));
        assert!(matches!(
            expand_empty_elements("<p>a<br/></p>"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    #[test]
    fn hostile_input_does_not_panic() {
        for s in [
            "<",
            "<a",
            "<a/",
            "<a/>",
            "</",
            "<!--",
            "<![CDATA[",
            "<?",
            "<span class=\"x/>",
            "<script>",
            "<style/></style>",
            "<é/>",
            "<a é/>",
        ] {
            let _ = expand_empty_elements(s).len();
            let _ = parse_html_document(&format!("<?xml version=\"1.0\"?>{s}"));
        }
    }
}

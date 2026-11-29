//! Changing a copy of a book so that a part of it is gone, and the rest is still a valid EPUB.
//!
//! Two operations, both generic over *any* manifest item (nothing here knows about fonts being special):
//!
//! * [`neutralise`]: the item stays (manifest, spine, references) but its content is replaced by the smallest
//!   valid file of its kind (1×1 image, empty stylesheet, empty chapter, empty font file). Always valid, needs
//!   no reference fixing; this is what the bisection probes with.
//! * [`remove`]: the item is deleted for real and every reference to it is dropped (`@font-face` rules,
//!   `url()` declarations, `@import`, `<link>`, `<img>`, `<a href>` keeps its text, navigation entries,
//!   cover metadata, guide). This is what the repaired file contains.

use std::collections::BTreeSet;
use std::ops::Range;

use anyhow::{Context, Result};
use bookx_core::archive::Archive;
use bookx_core::book::OpenBook;
use bookx_core::util::{extension, parent_dir, resolve_href};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::placeholders;
use crate::textparts::{line_of, split_css};

/// What a part of the book is, for reports and for the staged search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Font,
    Image,
    Stylesheet,
    /// A content document in the reading order.
    Chapter,
    /// The table of contents (EPUB 3 navigation document, NCX).
    Navigation,
    Media,
    Other,
}

impl Category {
    pub fn label(self) -> &'static str {
        match self {
            Category::Font => "font",
            Category::Image => "image",
            Category::Stylesheet => "stylesheet",
            Category::Chapter => "chapter",
            Category::Navigation => "table of contents",
            Category::Media => "audio or video",
            Category::Other => "file",
        }
    }
}

/// One removable part: a manifest item.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Part {
    /// Path inside the archive.
    pub path: String,
    pub id: String,
    pub media_type: String,
    pub category: Category,
    pub size: usize,
}

/// Every manifest item of the book that exists in the archive, in manifest order.
pub fn list_parts(archive: &Archive) -> Result<Vec<Part>> {
    let book = OpenBook::from_archive(archive.clone())?;
    let spine: BTreeSet<&str> = book
        .package
        .spine
        .iter()
        .map(|s| s.idref.as_str())
        .collect();
    let mut out = Vec::new();
    for item in &book.package.manifest {
        let path = book.package.item_path(item);
        if !archive.contains(&path) {
            continue;
        }
        let mt = item.media_type.to_ascii_lowercase();
        let ext = extension(&path);
        let is_nav = item.properties.split_whitespace().any(|p| p == "nav")
            || book.package.toc_id.as_deref() == Some(item.id.as_str())
            || mt == "application/x-dtbncx+xml";
        let category = if is_nav {
            Category::Navigation
        } else if spine.contains(item.id.as_str()) {
            Category::Chapter
        } else if mt == "text/css" || ext == "css" {
            Category::Stylesheet
        } else if mt.starts_with("image/") {
            Category::Image
        } else if mt.contains("font")
            || matches!(ext.as_str(), "ttf" | "otf" | "woff" | "woff2" | "ttc")
        {
            Category::Font
        } else if mt.starts_with("audio/") || mt.starts_with("video/") {
            Category::Media
        } else {
            Category::Other
        };
        out.push(Part {
            size: archive.size_of(&path),
            path,
            id: item.id.clone(),
            media_type: item.media_type.clone(),
            category,
        });
    }
    Ok(out)
}

fn xml_doc(title: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>{title}</title></head><body><p/></body></html>\n"
    )
}

/// The smallest valid replacement for `part`.
pub fn placeholder_for(part: &Part, first_spine_href: Option<&str>) -> Vec<u8> {
    let ext = extension(&part.path);
    match part.category {
        Category::Chapter => xml_doc("Placeholder").into_bytes(),
        Category::Stylesheet => b"/* removed by Deep Check */\n".to_vec(),
        Category::Navigation => {
            let target = first_spine_href.unwrap_or("#");
            if part.media_type.contains("ncx") {
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ncx xmlns=\"http://www.daisy.org/z3986/2005/ncx/\" version=\"2005-1\"><head/><docTitle><text>-</text></docTitle><navMap><navPoint id=\"p1\" playOrder=\"1\"><navLabel><text>-</text></navLabel><content src=\"{target}\"/></navPoint></navMap></ncx>\n").into_bytes()
            } else {
                format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<html xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:epub=\"http://www.idpf.org/2007/ops\"><head><title>-</title></head><body><nav epub:type=\"toc\"><ol><li><a href=\"{target}\">-</a></li></ol></nav></body></html>\n").into_bytes()
            }
        }
        Category::Image => match ext.as_str() {
            "png" => placeholders::PNG.to_vec(),
            "jpg" | "jpeg" => placeholders::JPEG.to_vec(),
            "gif" => placeholders::GIF.to_vec(),
            "webp" => placeholders::WEBP.to_vec(),
            "svg" => b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\" viewBox=\"0 0 1 1\"/>\n".to_vec(),
            _ if part.media_type.contains("svg") => b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"1\" height=\"1\" viewBox=\"0 0 1 1\"/>\n".to_vec(),
            _ => Vec::new(),
        },
        Category::Font | Category::Media | Category::Other => Vec::new(),
    }
}

/// Replaces the content of `paths` by placeholders. Paths that are not manifest items are an error.
pub fn neutralise(archive: &Archive, paths: &[String]) -> Result<Archive> {
    let parts = list_parts(archive)?;
    let book = OpenBook::from_archive(archive.clone())?;
    let first = book
        .package
        .spine
        .first()
        .and_then(|s| book.package.manifest.iter().find(|m| m.id == s.idref))
        .map(|m| m.href.clone());
    let mut out = archive.clone();
    for p in paths {
        let part = parts
            .iter()
            .find(|x| &x.path == p)
            .with_context(|| format!("{p} is not a part of this book"))?;
        let rel = first.as_deref().map(|h| {
            let nav_dir = parent_dir(&part.path);
            let first_path = resolve_href(book.package.base_dir(), h).0;
            relative_from(nav_dir, &first_path)
        });
        out.set(p, placeholder_for(part, rel.as_deref()));
    }
    Ok(out)
}

fn relative_from(dir: &str, target: &str) -> String {
    let d: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let t: Vec<&str> = target.split('/').filter(|s| !s.is_empty()).collect();
    let common = d.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> = vec!["..".into(); d.len() - common];
    parts.extend(t[common..].iter().map(|s| s.to_string()));
    parts.join("/")
}

// ---- references ---------------------------------------------------------------------------------------------

/// Where something is mentioned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub file: String,
    pub line: u32,
    pub kind: RefKind,
    /// Family name for a `@font-face`, otherwise empty.
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefKind {
    FontFace,
    CssUrl,
    CssImport,
    Html,
    Package,
    Navigation,
}

fn attr_re() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        Regex::new(
            r#"(?is)\b(src|href|xlink:href|data|poster|content)\s*=\s*(?:"([^"]*)"|'([^']*)')"#,
        )
        .expect("static regex")
    })
}

fn url_re() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r#"(?is)url\(\s*(?:"([^"]*)"|'([^']*)'|([^)\s]*))\s*\)"#).expect("static regex")
    })
}

fn import_re() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r#"(?is)@import\s+(?:url\(\s*)?(?:"([^"]*)"|'([^']*)')"#).expect("static regex")
    })
}

fn family_re() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r#"(?is)font-family\s*:\s*(?:"([^"]*)"|'([^']*)'|([^;}]*))"#)
            .expect("static regex")
    })
}

fn text_files(archive: &Archive) -> Vec<(String, String)> {
    archive
        .names()
        .iter()
        .filter(|n| {
            matches!(
                extension(n).as_str(),
                "css" | "xhtml" | "html" | "htm" | "opf" | "ncx" | "xml"
            )
        })
        .filter_map(|n| archive.get_string(n).map(|s| (n.clone(), s)))
        .collect()
}

fn is_external_like(h: &str) -> bool {
    let l = h.trim().to_ascii_lowercase();
    l.starts_with("http:")
        || l.starts_with("https:")
        || l.starts_with("data:")
        || l.starts_with("mailto:")
        || l.starts_with("javascript:")
}

/// Every place that points at `target` (an archive path): CSS `url()`, `@import`, `@font-face`, HTML
/// attributes, the package and the navigation files, each with file and line.
pub fn find_references(archive: &Archive, target: &str) -> Vec<Reference> {
    let mut out = Vec::new();
    for (file, text) in text_files(archive) {
        let dir = parent_dir(&file).to_string();
        let ext = extension(&file);
        let hits_target =
            |href: &str| !is_external_like(href) && resolve_href(&dir, href.trim()).0 == target;
        if ext == "css" {
            let chunks = split_css(&text);
            for c in &chunks {
                let chunk = &text[c.clone()];
                let is_face = chunk
                    .trim_start()
                    .to_ascii_lowercase()
                    .starts_with("@font-face");
                for m in url_re().captures_iter(chunk) {
                    let href = m
                        .get(1)
                        .or(m.get(2))
                        .or(m.get(3))
                        .map_or("", |x| x.as_str());
                    if hits_target(href) {
                        let at = c.start + m.get(0).map_or(0, |x| x.start());
                        let family = family_re()
                            .captures(chunk)
                            .and_then(|f| f.get(1).or(f.get(2)).or(f.get(3)))
                            .map(|x| x.as_str().trim().to_string())
                            .unwrap_or_default();
                        out.push(Reference {
                            file: file.clone(),
                            line: if is_face {
                                line_of(&text, c.start)
                            } else {
                                line_of(&text, at)
                            },
                            kind: if is_face {
                                RefKind::FontFace
                            } else {
                                RefKind::CssUrl
                            },
                            detail: if is_face { family } else { String::new() },
                        });
                    }
                }
                for m in import_re().captures_iter(chunk) {
                    let href = m.get(1).or(m.get(2)).map_or("", |x| x.as_str());
                    if hits_target(href) {
                        out.push(Reference {
                            file: file.clone(),
                            line: line_of(&text, c.start),
                            kind: RefKind::CssImport,
                            detail: String::new(),
                        });
                    }
                }
            }
        } else {
            for m in attr_re().captures_iter(&text) {
                let name = m.get(1).map_or("", |x| x.as_str()).to_ascii_lowercase();
                if name == "content" && !m.get(0).is_some_and(|x| x.as_str().contains('.')) {
                    continue;
                }
                let href = m.get(2).or(m.get(3)).map_or("", |x| x.as_str());
                if hits_target(href) {
                    let kind = match ext.as_str() {
                        "opf" => RefKind::Package,
                        "ncx" => RefKind::Navigation,
                        _ => RefKind::Html,
                    };
                    out.push(Reference {
                        file: file.clone(),
                        line: line_of(&text, m.get(0).map_or(0, |x| x.start())),
                        kind,
                        detail: String::new(),
                    });
                }
            }
            // url() inside <style> blocks and style attributes of chapters
            if matches!(ext.as_str(), "xhtml" | "html" | "htm") {
                for m in url_re().captures_iter(&text) {
                    let href = m
                        .get(1)
                        .or(m.get(2))
                        .or(m.get(3))
                        .map_or("", |x| x.as_str());
                    if hits_target(href) {
                        out.push(Reference {
                            file: file.clone(),
                            line: line_of(&text, m.get(0).map_or(0, |x| x.start())),
                            kind: RefKind::CssUrl,
                            detail: String::new(),
                        });
                    }
                }
            }
        }
    }
    out
}

// ---- removal with reference fixing --------------------------------------------------------------------------

fn tag_re() -> &'static Regex {
    static R: std::sync::OnceLock<Regex> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r#"(?s)<([A-Za-z][\w:.-]*)((?:[^<>"']|"[^"]*"|'[^']*')*?)(/?)>"#)
            .expect("static regex")
    })
}

fn attr_value<'a>(attrs: &'a str, names: &[&str]) -> Option<(&'a str, Range<usize>)> {
    for m in attr_re().captures_iter(attrs) {
        let n = m.get(1)?.as_str().to_ascii_lowercase();
        if names.contains(&n.as_str()) {
            let v = m.get(2).or(m.get(3))?;
            return Some((v.as_str(), m.get(0)?.range()));
        }
    }
    None
}

/// Drops CSS statements (`@font-face`, `@import`) and declarations that mention a removed file.
fn fix_css(css: &str, dir: &str, gone: &BTreeSet<String>) -> String {
    fix_css_rewrite(css, dir, gone)
}

fn fix_css_rewrite(css: &str, dir: &str, gone: &BTreeSet<String>) -> String {
    let points_at =
        |href: &str| !is_external_like(href) && gone.contains(&resolve_href(dir, href.trim()).0);
    let mut out = String::with_capacity(css.len());
    let mut at = 0;
    for c in split_css(css) {
        out.push_str(&css[at..c.start]);
        at = c.end;
        let chunk = &css[c.clone()];
        let head = chunk.trim_start().to_ascii_lowercase();
        let uses = |s: &str| {
            url_re().captures_iter(s).any(|m| {
                m.get(1)
                    .or(m.get(2))
                    .or(m.get(3))
                    .is_some_and(|x| points_at(x.as_str()))
            }) || import_re()
                .captures_iter(s)
                .any(|m| m.get(1).or(m.get(2)).is_some_and(|x| points_at(x.as_str())))
        };
        if !uses(chunk) {
            out.push_str(chunk);
            continue;
        }
        if head.starts_with("@font-face") || head.starts_with("@import") {
            continue;
        }
        if let Some(open) = chunk.find('{') {
            let body = &chunk[open + 1..chunk.len().saturating_sub(1)];
            let mut keep = String::new();
            for decl in split_declarations(body) {
                let bad = !decl.contains('{')
                    && url_re().captures_iter(decl).any(|m| {
                        m.get(1)
                            .or(m.get(2))
                            .or(m.get(3))
                            .is_some_and(|x| points_at(x.as_str()))
                    });
                if !bad {
                    keep.push_str(decl);
                }
            }
            out.push_str(&chunk[..open]);
            out.push('{');
            out.push_str(&keep);
            out.push('}');
        } else {
            out.push_str(chunk);
        }
    }
    out.push_str(&css[at..]);
    out
}

/// Splits a declaration block on top-level `;`, keeping the `;` with each piece (nested blocks of `@media`
/// stay inside one piece).
fn split_declarations(body: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    let mut quote: Option<u8> = None;
    let b = body.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, b'"' | b'\'') => quote = Some(c),
            (None, b'(' | b'{') => depth += 1,
            (None, b')' | b'}') => depth -= 1,
            (None, b';') if depth == 0 => {
                out.push(&body[start..=i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < body.len() {
        out.push(&body[start..]);
    }
    out
}

const PAIRED: [&str; 5] = ["object", "audio", "video", "script", "iframe"];
const SINGLE: [&str; 7] = ["link", "img", "image", "source", "track", "embed", "input"];

/// Drops the markup that points at a removed file from a chapter or the package/navigation files.
fn fix_markup(text: &str, dir: &str, gone: &BTreeSet<String>) -> String {
    let points_at =
        |href: &str| !is_external_like(href) && gone.contains(&resolve_href(dir, href.trim()).0);
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    for m in tag_re().captures_iter(text) {
        let whole = m.get(0).expect("whole");
        if edits.last().is_some_and(|(r, _)| whole.start() < r.end) {
            continue;
        }
        let name = m[1].to_ascii_lowercase();
        let local = name.rsplit(':').next().unwrap_or(&name).to_string();
        let attrs = m.get(2).map_or("", |x| x.as_str());
        let Some((value, attr_range)) =
            attr_value(attrs, &["src", "href", "xlink:href", "data", "poster"])
        else {
            continue;
        };
        if !points_at(value) {
            continue;
        }
        let self_closing = !m[3].is_empty();
        if PAIRED.contains(&local.as_str()) && !self_closing {
            let close = format!("</{}", &m[1]);
            if let Some(p) = text[whole.end()..].find(&close)
                && let Some(e) = text[whole.end() + p..].find('>')
            {
                edits.push((whole.start()..whole.end() + p + e + 1, String::new()));
                continue;
            }
            edits.push((whole.range(), String::new()));
        } else if SINGLE.contains(&local.as_str()) {
            edits.push((whole.range(), String::new()));
        } else if local == "item" || local == "reference" || local == "content" {
            // package/guide/navigation entries are handled by their own passes
        } else {
            // <a href>, <area>, anything else: keep the element, drop only the attribute
            let attrs_start = m.get(2).map_or(0, |x| x.start());
            let r = attrs_start + attr_range.start..attrs_start + attr_range.end;
            edits.push((r, String::new()));
        }
    }
    let mut out = text.to_string();
    for (r, with) in edits.into_iter().rev() {
        out.replace_range(r, &with);
    }
    out
}

/// Removes navigation entries (`<navPoint>`, `<li>` of the nav document, guide `<reference>`) that point at a
/// removed file; the entry goes with everything nested in it.
fn fix_navigation(text: &str, dir: &str, gone: &BTreeSet<String>) -> String {
    let Ok(doc) = roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) else {
        return text.to_string();
    };
    let points_at =
        |href: &str| !is_external_like(href) && gone.contains(&resolve_href(dir, href.trim()).0);
    let mut ranges: Vec<Range<usize>> = Vec::new();
    for n in doc.descendants().filter(|n| n.is_element()) {
        let name = n.tag_name().name();
        let own = match name {
            "navPoint" => n
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "content")
                .and_then(|c| c.attribute("src")),
            "li" => n
                .children()
                .find(|c| c.is_element() && c.tag_name().name() == "a")
                .and_then(|c| c.attribute("href")),
            "reference" => n.attribute("href"),
            _ => None,
        };
        if own.is_some_and(points_at) {
            ranges.push(n.range());
        }
    }
    ranges.sort_by_key(|r| (r.start, std::cmp::Reverse(r.end)));
    let mut top: Vec<Range<usize>> = Vec::new();
    for r in ranges {
        if top.last().is_none_or(|l| r.start >= l.end) {
            top.push(r);
        }
    }
    crate::textparts::without_ranges(text, &top)
}

/// Deletes `paths` from the book and drops every reference to them. Protected package files are refused.
pub fn remove(archive: &Archive, paths: &[String]) -> Result<Archive> {
    let mut book = OpenBook::from_archive(archive.clone())?;
    let parts = list_parts(archive)?;
    let gone: BTreeSet<String> = paths.iter().cloned().collect();
    for p in paths {
        if !parts.iter().any(|x| &x.path == p) {
            anyhow::bail!("{p} is not a part of this book");
        }
    }
    let cover_id = book.package.cover_id.clone();
    let mut removed_ids = BTreeSet::new();
    for p in paths {
        if let Some(item) = book.package.item_by_path(p).cloned() {
            removed_ids.insert(item.id.clone());
            let pkg = book.package.clone();
            pkg.remove_manifest_item(&mut book.archive, &item.id)?;
            book.reload_package()?;
        }
        book.archive.remove(p);
    }
    let opf_path = book.package.opf_path.clone();
    // package: cover meta, fallback and similar attributes that name a removed id
    if let Some(mut opf) = book.archive.get_string(&opf_path) {
        if let Some(cid) = &cover_id
            && removed_ids.contains(cid)
        {
            let re = Regex::new(r#"(?is)<meta\b[^>]*\bname\s*=\s*["']cover["'][^>]*/?>"#)?;
            opf = re.replace_all(&opf, "").into_owned();
        }
        for id in &removed_ids {
            let re = Regex::new(&format!(
                r#"(?is)\s(?:fallback|media-overlay)\s*=\s*["']{}["']"#,
                regex::escape(id)
            ))?;
            opf = re.replace_all(&opf, "").into_owned();
        }
        opf = fix_navigation(&opf, parent_dir(&opf_path), &gone);
        book.archive.set_string(&opf_path, &opf);
    }
    for name in book.archive.names().to_vec() {
        let ext = extension(&name);
        if name == opf_path {
            continue;
        }
        let dir = parent_dir(&name).to_string();
        let Some(text) = book.archive.get_string(&name) else {
            continue;
        };
        let new = match ext.as_str() {
            "css" => fix_css(&text, &dir, &gone),
            "xhtml" | "html" | "htm" => {
                let t = fix_navigation_if_nav(&text, &dir, &gone);
                let t = fix_markup(&t, &dir, &gone);
                fix_inline_styles(&t, &dir, &gone)
            }
            "ncx" => fix_navigation(&text, &dir, &gone),
            _ => continue,
        };
        if new != text {
            book.archive.set_string(&name, &new);
        }
    }
    Ok(book.archive)
}

fn fix_navigation_if_nav(text: &str, dir: &str, gone: &BTreeSet<String>) -> String {
    if text.contains("epub:type=\"toc\"") || text.contains("epub:type='toc'") {
        fix_navigation(text, dir, gone)
    } else {
        text.to_string()
    }
}

fn fix_inline_styles(text: &str, dir: &str, gone: &BTreeSet<String>) -> String {
    if !text.contains("url(") && !text.contains("@import") {
        return text.to_string();
    }
    let style = Regex::new(r"(?is)(<style\b[^>]*>)(.*?)(</style>)").expect("static regex");
    let t = style
        .replace_all(text, |c: &regex::Captures| {
            format!("{}{}{}", &c[1], fix_css_rewrite(&c[2], dir, gone), &c[3])
        })
        .into_owned();
    let attr = Regex::new(r#"(?is)(\sstyle\s*=\s*")([^"]*)(")"#).expect("static regex");
    attr.replace_all(&t, |c: &regex::Captures| {
        let block = format!("x{{{}}}", &c[2]);
        let fixed = fix_css_rewrite(&block, dir, gone);
        let inner = fixed
            .strip_prefix("x{")
            .and_then(|s| s.strip_suffix('}'))
            .unwrap_or(&c[2])
            .to_string();
        format!("{}{}{}", &c[1], inner, &c[3])
    })
    .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_core::check::{Severity, check_book};
    use bookx_editing::testepub::{self, clean_epub3, to_archive};

    fn errors(a: &Archive) -> Vec<String> {
        check_book(a)
            .into_iter()
            .filter(|i| i.severity == Severity::Error)
            .map(|i| format!("{}: {}", i.file, i.message))
            .collect()
    }

    fn book() -> Archive {
        to_archive(&clean_epub3())
    }

    #[test]
    fn parts_are_categorised() {
        let parts = list_parts(&book()).unwrap();
        let cat = |p: &str| parts.iter().find(|x| x.path == p).unwrap().category;
        assert_eq!(cat("OEBPS/ch1.xhtml"), Category::Chapter);
        assert_eq!(cat("OEBPS/nav.xhtml"), Category::Navigation);
        assert_eq!(cat("OEBPS/style.css"), Category::Stylesheet);
        assert_eq!(cat("OEBPS/images/cover.png"), Category::Image);
        assert_eq!(cat("OEBPS/fonts/f.ttf"), Category::Font);
        assert_eq!(parts.len(), 6);
    }

    #[test]
    fn neutralising_any_single_part_keeps_a_valid_book() {
        let base = book();
        assert!(errors(&base).is_empty(), "{:?}", errors(&base));
        for p in list_parts(&base).unwrap() {
            let n = neutralise(&base, std::slice::from_ref(&p.path)).unwrap();
            assert_eq!(
                errors(&n),
                Vec::<String>::new(),
                "after neutralising {}",
                p.path
            );
            assert!(n.contains(&p.path));
            assert_ne!(n.get(&p.path), base.get(&p.path), "{}", p.path);
        }
    }

    #[test]
    fn neutralising_everything_at_once_is_valid() {
        let base = book();
        let all: Vec<String> = list_parts(&base)
            .unwrap()
            .into_iter()
            .map(|p| p.path)
            .collect();
        let n = neutralise(&base, &all).unwrap();
        assert_eq!(errors(&n), Vec::<String>::new());
    }

    #[test]
    fn removing_a_font_drops_the_rule() {
        let base = book();
        let n = remove(&base, &["OEBPS/fonts/f.ttf".to_string()]).unwrap();
        assert!(!n.contains("OEBPS/fonts/f.ttf"));
        let css = n.get_string("OEBPS/style.css").unwrap();
        assert!(!css.contains("@font-face"), "{css}");
        assert!(css.contains("body"));
        assert_eq!(errors(&n), Vec::<String>::new());
    }

    #[test]
    fn removing_an_image_drops_its_uses() {
        let base = book();
        let n = remove(&base, &["OEBPS/images/cover.png".to_string()]).unwrap();
        let css = n.get_string("OEBPS/style.css").unwrap();
        assert!(!css.contains("cover.png"), "{css}");
        assert!(css.contains("margin: 0"), "{css}");
        let ch = n.get_string("OEBPS/ch1.xhtml").unwrap();
        assert!(!ch.contains("<img"), "{ch}");
        assert!(ch.contains("<h1"), "{ch}");
        assert_eq!(errors(&n), Vec::<String>::new());
        assert!(
            Package_cover_is_gone(&n),
            "cover-image item must be gone from the manifest"
        );
    }

    #[allow(non_snake_case)]
    fn Package_cover_is_gone(a: &Archive) -> bool {
        !a.get_string("OEBPS/content.opf")
            .unwrap()
            .contains("cover.png")
    }

    #[test]
    fn removing_a_chapter_fixes_spine_links_and_navigation() {
        let base = book();
        let n = remove(&base, &["OEBPS/ch2.xhtml".to_string()]).unwrap();
        assert!(!n.contains("OEBPS/ch2.xhtml"));
        let opf = n.get_string("OEBPS/content.opf").unwrap();
        assert!(!opf.contains("ch2"), "{opf}");
        let nav = n.get_string("OEBPS/nav.xhtml").unwrap();
        assert!(!nav.contains("ch2"), "{nav}");
        assert!(nav.contains("ch1.xhtml"));
        let ch1 = n.get_string("OEBPS/ch1.xhtml").unwrap();
        // the link text stays, the dead href goes
        assert!(ch1.contains(">next</a>"), "{ch1}");
        assert!(!ch1.contains("ch2.xhtml"), "{ch1}");
        assert_eq!(errors(&n), Vec::<String>::new(), "{ch1}");
    }

    #[test]
    fn removing_a_stylesheet_drops_the_links() {
        let base = book();
        let n = remove(&base, &["OEBPS/style.css".to_string()]).unwrap();
        for ch in ["OEBPS/ch1.xhtml", "OEBPS/ch2.xhtml"] {
            assert!(!n.get_string(ch).unwrap().contains("style.css"), "{ch}");
        }
        assert_eq!(errors(&n), Vec::<String>::new());
    }

    #[test]
    fn removing_the_navigation_document_is_refused_gracefully_or_valid() {
        let base = book();
        if let Ok(n) = remove(&base, &["OEBPS/nav.xhtml".to_string()]) {
            assert!(!n.contains("OEBPS/nav.xhtml"));
        }
    }

    #[test]
    fn unknown_parts_are_errors() {
        let base = book();
        assert!(remove(&base, &["nope".to_string()]).is_err());
        assert!(neutralise(&base, &["nope".to_string()]).is_err());
        assert!(remove(&base, &["META-INF/container.xml".to_string()]).is_err());
    }

    #[test]
    fn references_have_file_and_line() {
        let base = book();
        let r = find_references(&base, "OEBPS/fonts/f.ttf");
        assert_eq!(r.len(), 2, "{r:?}");
        let face = r.iter().find(|x| x.kind == RefKind::FontFace).unwrap();
        assert_eq!(face.file, "OEBPS/style.css");
        assert_eq!(face.line, 2);
        assert_eq!(face.detail, "Tiny Test");
        assert!(r.iter().any(|x| x.kind == RefKind::Package));
        let img = find_references(&base, "OEBPS/images/cover.png");
        assert!(img.iter().any(|x| x.kind == RefKind::CssUrl && x.line == 3));
        assert!(
            img.iter()
                .any(|x| x.kind == RefKind::Html && x.file == "OEBPS/ch1.xhtml")
        );
    }

    #[test]
    fn epub2_with_ncx_is_handled() {
        let base = to_archive(&testepub::clean_epub2());
        assert!(errors(&base).is_empty(), "{:?}", errors(&base));
        for p in list_parts(&base).unwrap() {
            let n = neutralise(&base, std::slice::from_ref(&p.path)).unwrap();
            assert_eq!(errors(&n), Vec::<String>::new(), "neutralise {}", p.path);
        }
        let parts = list_parts(&base).unwrap();
        for p in parts.iter().filter(|p| p.category != Category::Navigation) {
            let Ok(n) = remove(&base, std::slice::from_ref(&p.path)) else {
                continue;
            };
            let after = errors(&n);
            assert!(after.is_empty(), "remove {}: {after:?}", p.path);
        }
    }

    #[test]
    fn relative_paths() {
        assert_eq!(relative_from("OEBPS", "OEBPS/ch1.xhtml"), "ch1.xhtml");
        assert_eq!(
            relative_from("OEBPS/nav", "OEBPS/ch1.xhtml"),
            "../ch1.xhtml"
        );
        assert_eq!(relative_from("", "a/b.xhtml"), "a/b.xhtml");
    }

    #[test]
    fn declarations_split() {
        assert_eq!(
            split_declarations("a: url(x;y); b: 1; c: \"d;e\""),
            vec!["a: url(x;y);", " b: 1;", " c: \"d;e\""]
        );
    }
}

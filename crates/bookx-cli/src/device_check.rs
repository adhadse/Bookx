//! `bookx-cli device-check <mount>`: validates the folder layout of a mounted e-reader and the books
//! on it. Pure Rust and strictly read-only: it never writes to the device (the Kobo database is
//! read from a private copy), so it is safe to run on a reader somebody is using. Tested with fake
//! mounts.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use bookx_serve::devices::{DeviceKind, MassStorageDriver, kobo_db_path, layout_hint};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    Warn,
    Fail,
}

impl Level {
    fn label(self) -> &'static str {
        match self {
            Level::Ok => "ok",
            Level::Warn => "warn",
            Level::Fail => "FAIL",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Finding {
    pub level: Level,
    /// Path relative to the mount (or `.` for the mount itself)
    pub path: String,
    pub message: String,
}

#[derive(Debug)]
pub struct Report {
    pub kind: Option<DeviceKind>,
    pub books_checked: usize,
    pub findings: Vec<Finding>,
}

impl Report {
    pub fn count(&self, level: Level) -> usize {
        self.findings.iter().filter(|f| f.level == level).count()
    }
    pub fn passed(&self) -> bool {
        self.count(Level::Fail) == 0
    }
}

const FAT32_MAX: u64 = 4 * 1024 * 1024 * 1024 - 1;
const BOOK_EXTS: &[&str] = &[
    "epub", "kepub", "azw3", "azw", "mobi", "prc", "pdf", "fb2", "txt", "cbz", "djvu", "doc",
    "docx", "rtf",
];

struct Ctx {
    root: PathBuf,
    findings: Vec<Finding>,
}

impl Ctx {
    fn add(&mut self, level: Level, path: &Path, msg: impl Into<String>) {
        let rel = path.strip_prefix(&self.root).unwrap_or(path);
        let rel = rel.to_string_lossy();
        self.findings.push(Finding {
            level,
            path: if rel.is_empty() {
                ".".into()
            } else {
                rel.into_owned()
            },
            message: msg.into(),
        });
    }
}

fn hex(v: u16) -> String {
    format!("{v:04x}")
}

/// Prints the hardware facts (vendor and product id, strings, how it was recognised, additional
/// storage) and returns the kind the hardware (or the user's choice) identifies. Never prints a
/// serial number, a filesystem UUID or a volume label.
fn identity_facts(cx: &mut Ctx, driver: &MassStorageDriver, mount: &Path) -> Option<DeviceKind> {
    let ins = driver.inspect(mount);
    let id = &ins.volume.identity;
    if !id.readable {
        cx.add(
            Level::Warn,
            mount,
            "the hardware behind this mount cannot be read here (no sysfs, a sandbox or another system), so it cannot be identified",
        );
    }
    if let Some(u) = &id.usb {
        let strings: Vec<String> = [&u.manufacturer, &u.product]
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        cx.add(
            Level::Ok,
            mount,
            format!(
                "USB vendor id {}, product id {}{}",
                hex(u.vendor_id),
                hex(u.product_id),
                if strings.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", strings.join(", "))
                }
            ),
        );
    } else if id.readable {
        cx.add(Level::Ok, mount, "not behind a USB device");
    }
    let scsi: Vec<&str> = [&id.scsi_vendor, &id.scsi_model]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect();
    if !scsi.is_empty() {
        cx.add(Level::Ok, mount, format!("disk model: {}", scsi.join(" ")));
    }
    if let Some(hint) = layout_hint(mount) {
        cx.add(
            Level::Ok,
            mount,
            format!(
                "folder layout looks like {} (a hint only: it never decides what a drive is)",
                hint.label()
            ),
        );
    }
    let kind = match &ins.found {
        Some(f) => {
            if let Some(r) = &f.recognised {
                cx.add(
                    Level::Ok,
                    mount,
                    format!("identified by its hardware as {} ({})", r.model, r.how),
                );
            } else {
                cx.add(
                    Level::Ok,
                    mount,
                    "used as an e-reader because you chose that in Bookx (not recognised by its hardware)",
                );
            }
            if f.is_card {
                cx.add(
                    Level::Ok,
                    mount,
                    "this is additional storage (a memory card or second disk) of the device it belongs to",
                );
            }
            driver.kind_of(&f.info)
        }
        None => None,
    };
    for g in ins
        .group
        .iter()
        .filter(|g| g.info.mount != ins.volume.mount)
    {
        cx.add(
            Level::Ok,
            &g.info.mount,
            format!(
                "same USB device: {} ({})",
                g.info.name,
                if g.is_card {
                    "additional storage"
                } else {
                    "main storage"
                }
            ),
        );
    }
    kind
}

/// Checks the device mounted at `mount`. `kind` overrides the identification: a drive that is
/// not an identified e-reader is only checked when the caller names a kind. `only` limits the
/// book check to one file (a path relative to the mount, or a bare file name searched in the books folder).
/// `all` checks every book on the device instead of the folder Bookx sends to.
pub fn check_device_using(
    driver: &MassStorageDriver,
    mount: &Path,
    kind: Option<DeviceKind>,
    only: Option<&str>,
    all: bool,
) -> Result<Report> {
    if !mount.is_dir() {
        bail!("{} is not a directory", mount.display());
    }
    let mut cx = Ctx {
        root: mount.to_path_buf(),
        findings: vec![],
    };
    let detected = identity_facts(&mut cx, driver, mount);
    let Some(kind) = kind.or(detected) else {
        cx.add(
            Level::Fail,
            mount,
            "this drive is not an identified e-reader, so it is not offered as one. Folder names do not count: anyone can create them. Pass --kind to check it anyway, or choose \"Use as an e-reader\" under Other drives in Bookx",
        );
        return Ok(Report {
            kind: None,
            books_checked: 0,
            findings: cx.findings,
        });
    };
    if detected.is_some_and(|d| d != kind) {
        cx.add(
            Level::Warn,
            mount,
            format!(
                "identified as {}, checking as {}",
                detected.map_or("nothing known", |k| k.label()),
                kind.label()
            ),
        );
    } else if detected.is_none() {
        cx.add(
            Level::Warn,
            mount,
            format!(
                "not identified, checking as {} because you asked",
                kind.label()
            ),
        );
    }
    cx.add(Level::Ok, mount, format!("device kind: {}", kind.label()));
    layout(&mut cx, mount, kind);
    if kind == DeviceKind::Kobo {
        kobo_facts(&mut cx, mount);
    }

    let books_dir = bookx_serve::devices::under(mount, &kind.target_subdir(mount));
    let mut files = vec![];
    if let Some(name) = only {
        let direct = mount.join(name);
        let in_dir = books_dir.join(name);
        match [direct, in_dir].into_iter().find(|p| p.is_file()) {
            Some(p) => files.push(p),
            None => cx.add(
                Level::Fail,
                Path::new(name),
                "the sent book is not on the device",
            ),
        }
    } else if all {
        files = bookx_serve::devfs::list_books(mount)
            .into_iter()
            .map(|b| b.path)
            .collect();
        if files.is_empty() {
            cx.add(Level::Warn, mount, "no books on the device");
        }
    } else if books_dir.is_dir() {
        collect_books(&books_dir, 0, &mut files);
        files.sort();
        if files.is_empty() {
            cx.add(Level::Warn, &books_dir, "no books in the books folder yet");
        }
    } else {
        cx.add(
            Level::Warn,
            &books_dir,
            "books folder does not exist yet (created on first send)",
        );
    }
    let mut lower_names = std::collections::HashMap::new();
    for f in &files {
        if let Some(prev) = lower_names.insert(f.to_string_lossy().to_lowercase(), f.clone()) {
            cx.add(
                Level::Fail,
                f,
                format!(
                    "differs from {} only by case (FAT cannot hold both)",
                    prev.display()
                ),
            );
        }
        check_book(&mut cx, f, kind);
    }
    Ok(Report {
        kind: Some(kind),
        books_checked: files.len(),
        findings: cx.findings,
    })
}

/// Model, firmware, free space and what the library database holds. Read-only.
fn kobo_facts(cx: &mut Ctx, mount: &Path) {
    let vfile = mount.join(".kobo/version");
    match std::fs::read_to_string(&vfile)
        .ok()
        .and_then(|t| bookx_serve::kobo::parse_version(&t))
    {
        Some(v) => cx.add(Level::Ok, &vfile, v.describe()),
        None if vfile.is_file() => cx.add(
            Level::Warn,
            &vfile,
            "version file is not in the usual format",
        ),
        None => {}
    }
    if let Some(sp) = bookx_serve::devfs::free_space(mount) {
        cx.add(Level::Ok, mount, sp.describe());
    }
    let Some(db) = kobo_db_path(mount) else {
        return;
    };
    let rel = mount.join(".kobo/KoboReader.sqlite");
    match bookx_serve::kobo::db_info(&db) {
        Ok(i) => {
            cx.add(
                Level::Ok,
                &rel,
                format!(
                    "schema version {}, {} journal, {} book row(s) (+{} files below .adds), {} shelf(ves), {} highlight(s)",
                    i.schema_version
                        .map_or("unknown".to_string(), |v| v.to_string()),
                    if i.wal { "WAL" } else { "rollback" },
                    i.book_rows,
                    i.other_rows,
                    i.shelves,
                    i.highlights
                ),
            );
            let files = bookx_serve::devfs::list_books(mount);
            let known: std::collections::HashSet<_> = bookx_serve::kobo::read_states(&db)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(id, _)| {
                    bookx_serve::kobo::rel_of_content_id(&id).map(|r| mount.join(r))
                })
                .collect();
            let unknown = files.iter().filter(|b| !known.contains(&b.path)).count();
            if unknown > 0 {
                cx.add(
                    Level::Warn,
                    mount,
                    format!(
                        "{unknown} of {} book file(s) are not in the Kobo database (never imported by the firmware); their reading state, if any, is in KOReader sidecars",
                        files.len()
                    ),
                );
            }
        }
        Err(e) => cx.add(
            Level::Warn,
            &rel,
            format!("library database could not be read: {e:#}"),
        ),
    }
}

fn layout(cx: &mut Ctx, mount: &Path, kind: DeviceKind) {
    let need_dir = |cx: &mut Ctx, rel: &str, level: Level| {
        let p = mount.join(rel);
        if p.is_dir() {
            cx.add(Level::Ok, &p, "folder present");
        } else {
            cx.add(level, &p, "folder missing");
        }
    };
    match kind {
        DeviceKind::Kobo => {
            need_dir(cx, ".kobo", Level::Fail);
            if kobo_db_path(mount).is_some() {
                cx.add(
                    Level::Ok,
                    &mount.join(".kobo/KoboReader.sqlite"),
                    "library database present",
                );
            } else {
                cx.add(
                    Level::Warn,
                    &mount.join(".kobo/KoboReader.sqlite"),
                    "no library database: the Kobo has not finished its first import",
                );
            }
            if !mount.join(".kobo/version").is_file() {
                cx.add(
                    Level::Warn,
                    &mount.join(".kobo/version"),
                    "firmware version file missing",
                );
            }
        }
        DeviceKind::Kindle => {
            need_dir(cx, "documents", Level::Fail);
            need_dir(cx, "system", Level::Fail);
        }
        DeviceKind::PocketBook => {
            if mount.join("system/config").exists() {
                cx.add(Level::Ok, &mount.join("system/config"), "present");
            } else {
                cx.add(Level::Fail, &mount.join("system/config"), "missing");
            }
        }
        DeviceKind::Generic => {
            let books = kind.target_subdir(mount);
            if mount.join(&books).is_dir() {
                cx.add(Level::Ok, &mount.join(&books), "folder present");
            } else {
                cx.add(Level::Fail, &mount.join(&books), "Books folder missing");
            }
        }
    }
}

fn collect_books(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let hidden = e.file_name().to_string_lossy().starts_with('.');
        if p.is_dir() {
            if depth < 4 && !hidden {
                collect_books(&p, depth + 1, out);
            }
        } else if !hidden && is_book(&p) {
            out.push(p);
        }
    }
}

fn is_book(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| BOOK_EXTS.contains(&e.to_lowercase().as_str()))
}

/// Characters FAT/exFAT and Windows hosts reject in file names.
fn bad_name_chars(name: &str) -> Vec<char> {
    name.chars()
        .filter(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\\') || c.is_control())
        .collect()
}

fn check_book(cx: &mut Ctx, path: &Path, kind: DeviceKind) {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let lower = name.to_lowercase();
    let ext = lower.rsplit('.').next().unwrap_or("").to_string();
    let bad = bad_name_chars(&name);
    if !bad.is_empty() {
        cx.add(
            Level::Fail,
            path,
            format!("file name has characters FAT cannot store: {bad:?}"),
        );
    }
    if name.len() > 255 {
        cx.add(Level::Fail, path, "file name is longer than 255 bytes");
    }
    if name.ends_with('.') || name.ends_with(' ') {
        cx.add(
            Level::Fail,
            path,
            "file name ends with a dot or space (FAT drops it)",
        );
    }
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size == 0 {
        cx.add(Level::Fail, path, "file is empty (an interrupted copy?)");
        return;
    }
    if size > FAT32_MAX {
        cx.add(
            Level::Fail,
            path,
            "file is 4 GiB or larger and cannot live on FAT32",
        );
    }
    let Ok(mut f) = std::fs::File::open(path) else {
        cx.add(Level::Fail, path, "cannot be read");
        return;
    };
    let mut head = vec![0u8; 4096.min(size as usize)];
    if f.read_exact(&mut head).is_err() {
        cx.add(Level::Fail, path, "cannot be read");
        return;
    }
    let is_kepub = lower.ends_with(".kepub.epub") || ext == "kepub";
    let supported: &[&str] = match kind {
        DeviceKind::Kobo => &["epub", "kepub", "pdf", "mobi", "txt", "cbz", "rtf"],
        DeviceKind::Kindle => &["azw3", "azw", "mobi", "prc", "pdf", "txt", "epub"],
        DeviceKind::PocketBook => &[
            "epub", "pdf", "fb2", "mobi", "txt", "djvu", "doc", "docx", "rtf", "cbz",
        ],
        DeviceKind::Generic => BOOK_EXTS,
    };
    if !supported.contains(&ext.as_str()) {
        cx.add(
            Level::Warn,
            path,
            format!(".{ext} is not a format a {} opens", kind.label()),
        );
    }
    match ext.as_str() {
        "epub" | "kepub" => {
            let epub = check_epub(&head, path);
            match epub {
                Ok(info) => {
                    cx.add(Level::Ok, path, "valid EPUB container");
                    if kind == DeviceKind::Kobo {
                        if info.has_kobo_spans && !is_kepub {
                            cx.add(Level::Warn, path, "contains Kobo spans but is not named .kepub.epub; Kobo will treat it as plain EPUB");
                        } else if is_kepub && !info.has_kobo_spans {
                            cx.add(
                                Level::Fail,
                                path,
                                "named .kepub.epub but has no koboSpan markup: not a real KEPUB",
                            );
                        } else if !is_kepub {
                            cx.add(Level::Warn, path, "plain EPUB works on Kobo, but send KEPUB for reading stats and fonts");
                        } else {
                            cx.add(
                                Level::Ok,
                                path,
                                format!("KEPUB markup present ({} spans)", info.spans),
                            );
                            for m in &info.kepub_fail {
                                cx.add(Level::Fail, path, m.clone());
                            }
                            for m in info.kepub_warn.iter().take(5) {
                                cx.add(Level::Warn, path, m.clone());
                            }
                        }
                    } else if is_kepub {
                        cx.add(
                            Level::Warn,
                            path,
                            "KEPUB is for Kobo only; other readers show it as EPUB",
                        );
                    }
                    if kind == DeviceKind::Kindle {
                        cx.add(Level::Warn, path, "Kindle opens EPUB only on recent firmware or after Send-to-Kindle; AZW3 is safer");
                    }
                }
                Err(e) => cx.add(Level::Fail, path, e),
            }
        }
        "mobi" | "azw" | "azw3" | "prc" => match check_mobi(path, &head) {
            Ok(version) => {
                cx.add(
                    Level::Ok,
                    path,
                    format!("valid PalmDB/MOBI container (MOBI header version {version})"),
                );
                if ext == "azw3" && version != 8 && !contains(path, b"BOUNDARY") {
                    cx.add(
                        Level::Fail,
                        path,
                        "named .azw3 but has no KF8 (version 8) header",
                    );
                }
                if ext == "mobi" && version == 8 {
                    cx.add(Level::Warn, path, "KF8 content in a .mobi file; use .azw3");
                }
            }
            Err(e) => cx.add(Level::Fail, path, e),
        },
        "pdf" => {
            if head.starts_with(b"%PDF-") {
                cx.add(Level::Ok, path, "PDF header present");
            } else {
                cx.add(Level::Fail, path, "does not start with %PDF-");
            }
        }
        "cbz" => {
            if head.starts_with(b"PK") {
                cx.add(Level::Ok, path, "ZIP header present");
            } else {
                cx.add(Level::Fail, path, "not a ZIP file");
            }
        }
        _ => {}
    }
}

fn contains(path: &Path, needle: &[u8]) -> bool {
    std::fs::read(path).is_ok_and(|b| b.windows(needle.len()).any(|w| w == needle))
}

struct EpubInfo {
    has_kobo_spans: bool,
    /// `koboSpan` markup checks: (fail, warn) messages.
    kepub_fail: Vec<String>,
    kepub_warn: Vec<String>,
    spans: usize,
}

/// Structure of the Kobo spans in one document: ids are `kobo.<paragraph>.<sentence>`, unique, the
/// text sits inside the `book-columns`/`book-inner` wrapper, and the document is well-formed XML.
fn kepub_doc_problems(name: &str, text: &str) -> (usize, Vec<String>, Vec<String>) {
    let (mut fail, mut warn) = (Vec::new(), Vec::new());
    let doc = match roxmltree::Document::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: true,
            ..Default::default()
        },
    ) {
        Ok(d) => d,
        Err(e) => {
            fail.push(format!("{name} is not well-formed XML: {e}"));
            return (0, fail, warn);
        }
    };
    let mut seen = std::collections::HashSet::new();
    let mut spans = 0;
    for n in doc.descendants().filter(|n| {
        n.is_element()
            && n.tag_name().name() == "span"
            && n.attribute("class")
                .is_some_and(|c| c.split_whitespace().any(|w| w == "koboSpan"))
    }) {
        spans += 1;
        let id = n.attribute("id").unwrap_or("");
        let ok = id
            .strip_prefix("kobo.")
            .and_then(|r| r.split_once('.'))
            .is_some_and(|(p, s)| {
                !p.is_empty()
                    && !s.is_empty()
                    && p.chars().all(|c| c.is_ascii_digit())
                    && s.chars().all(|c| c.is_ascii_digit())
            });
        if !ok {
            warn.push(format!(
                "{name}: span id {id:?} is not kobo.<paragraph>.<sentence>"
            ));
        }
        if !seen.insert(id.to_string()) {
            fail.push(format!("{name}: span id {id:?} appears twice"));
        }
    }
    if spans > 0 {
        let has = |id: &str| doc.descendants().any(|n| n.attribute("id") == Some(id));
        if !(has("book-columns") && has("book-inner")) {
            warn.push(format!(
                "{name}: no book-columns/book-inner wrapper around the text"
            ));
        }
    }
    (spans, fail, warn)
}

fn check_epub(head: &[u8], path: &Path) -> Result<EpubInfo, String> {
    if !head.starts_with(b"PK\x03\x04") {
        return Err("not a ZIP file (truncated or wrong format)".into());
    }
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut zip =
        zip::ZipArchive::new(file).map_err(|e| format!("broken ZIP (incomplete copy?): {e}"))?;
    {
        let first = zip.by_index(0).map_err(|e| e.to_string())?;
        if first.name().map_or(true, |n| n != "mimetype") {
            return Err("first ZIP entry is not `mimetype`".into());
        }
        if first.compression() != zip::CompressionMethod::Stored {
            return Err("`mimetype` is compressed".into());
        }
    }
    let mut mt = String::new();
    zip.by_name("mimetype")
        .map_err(|e| e.to_string())?
        .read_to_string(&mut mt)
        .map_err(|e| e.to_string())?;
    if mt != "application/epub+zip" {
        return Err(format!("`mimetype` says {mt:?}"));
    }
    let mut container = String::new();
    zip.by_name("META-INF/container.xml")
        .map_err(|_| "META-INF/container.xml missing".to_string())?
        .read_to_string(&mut container)
        .map_err(|e| e.to_string())?;
    let opf = container
        .split("full-path=\"")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .ok_or("container.xml names no package document")?
        .to_string();
    if zip.by_name(&opf).is_err() {
        return Err(format!("package document {opf} missing"));
    }
    let names: Vec<String> = zip
        .file_names()
        .filter_map(|n| n.ok().map(|c| c.into_owned()))
        .collect();
    let mut info = EpubInfo {
        has_kobo_spans: false,
        kepub_fail: Vec::new(),
        kepub_warn: Vec::new(),
        spans: 0,
    };
    for n in names
        .iter()
        .filter(|n| n.ends_with(".xhtml") || n.ends_with(".html"))
    {
        let mut s = String::new();
        if let Ok(mut e) = zip.by_name(n) {
            if e.read_to_string(&mut s).is_ok() && s.contains("koboSpan") {
                info.has_kobo_spans = true;
                let (spans, fail, warn) = kepub_doc_problems(n, &s);
                info.spans += spans;
                info.kepub_fail.extend(fail);
                info.kepub_warn.extend(warn);
            }
        }
    }
    Ok(info)
}

fn check_mobi(path: &Path, head: &[u8]) -> Result<u32, String> {
    if head.len() < 82 || &head[60..68] != b"BOOKMOBI" {
        return Err("PalmDB header does not say BOOKMOBI".into());
    }
    let rec0 = u32::from_be_bytes([head[78], head[79], head[80], head[81]]) as usize;
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    if rec0 + 40 > bytes.len() {
        return Err("first record lies past the end of the file (truncated)".into());
    }
    if &bytes[rec0 + 16..rec0 + 20] != b"MOBI" {
        return Err("no MOBI header in the first record".into());
    }
    let v = u32::from_be_bytes([
        bytes[rec0 + 36],
        bytes[rec0 + 37],
        bytes[rec0 + 38],
        bytes[rec0 + 39],
    ]);
    Ok(v)
}

pub fn write_report(r: &Report, json: bool, out: &mut dyn Write) -> Result<()> {
    if json {
        let list: Vec<_> = r
            .findings
            .iter()
            .map(|f| serde_json::json!({"level": f.level.label(), "path": f.path, "message": f.message}))
            .collect();
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "device": r.kind.map(|k| k.slug()),
                "books_checked": r.books_checked,
                "failures": r.count(Level::Fail),
                "warnings": r.count(Level::Warn),
                "findings": list,
            }))?
        )?;
    } else {
        for f in &r.findings {
            writeln!(out, "{:<5} {}: {}", f.level.label(), f.path, f.message)?;
        }
        writeln!(
            out,
            "{} book(s) checked, {} failure(s), {} warning(s): {}",
            r.books_checked,
            r.count(Level::Fail),
            r.count(Level::Warn),
            if r.passed() { "PASS" } else { "FAIL" }
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_serve::devices::{UserDrive, drive_key};

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            let p = std::env::temp_dir().join(format!("bookx-dc-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn drive(&self, name: &str, json: &str) -> PathBuf {
            let m = self.0.join(name);
            std::fs::create_dir_all(m.join("Books")).unwrap();
            std::fs::write(m.join(".bookx-test-identity"), json).unwrap();
            m
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn text(r: &Report) -> String {
        r.findings
            .iter()
            .map(|f| format!("{:?} {}", f.level, f.message))
            .collect::<Vec<_>>()
            .join("\n")
    }

    const NOOK: &str = r#"{"vendor_id":"2080","product_id":"0003","scsi_vendor":"B&N","scsi_model":"Ebook Disk","manufacturer":"B&N","product":"NOOK","group":"n","lun":0,"uuid":"SECRET-1","label":"SECRET-2","serial":"SECRET-3"}"#;

    #[test]
    fn the_card_of_a_reader_is_reported_with_its_siblings() {
        let t = Tmp::new();
        let main = t.drive("NOOK", NOOK);
        let card = t.drive("SDHC", &NOOK.replace("\"lun\":0", "\"lun\":1"));
        let driver = MassStorageDriver::with_roots(vec![t.0.clone()]);
        let r = check_device_using(&driver, &card, None, None, false).unwrap();
        let s = text(&r);
        assert!(s.contains("additional storage (a memory card"), "{s}");
        assert!(
            s.contains("same USB device: Nook (NOOK) (main storage)"),
            "{s}"
        );
        assert!(s.contains("disk model: B&N Ebook Disk"), "{s}");
        assert!(s.contains("(B&N, NOOK)"), "{s}");
        assert!(!s.contains("SECRET"), "{s}");
        let r = check_device_using(&driver, &main, None, None, false).unwrap();
        assert!(text(&r).contains("(additional storage)"));
    }

    #[test]
    fn unreadable_hardware_and_non_usb_drives_say_so() {
        let t = Tmp::new();
        let a = t.drive("A", r#"{"unreadable":true}"#);
        let b = t.drive("B", r#"{"label":"x"}"#);
        let driver = MassStorageDriver::with_roots(vec![t.0.clone()]);
        let ra = check_device_using(&driver, &a, None, None, false).unwrap();
        assert!(text(&ra).contains("cannot be read here"));
        assert!(!ra.passed() && ra.kind.is_none());
        let rb = check_device_using(&driver, &b, None, None, false).unwrap();
        assert!(text(&rb).contains("not behind a USB device"));
    }

    #[test]
    fn a_chosen_drive_and_a_forced_other_kind_are_named() {
        let t = Tmp::new();
        let m = t.drive(
            "STICK",
            r#"{"vendor_id":"0781","product_id":"5581","uuid":"U1"}"#,
        );
        let plain = MassStorageDriver::with_roots(vec![t.0.clone()]);
        let key = drive_key(&plain.volumes()[0]);
        let driver = plain.with_user_drives(vec![UserDrive {
            key,
            kind: "kindle".into(),
            folder: String::new(),
        }]);
        let r = check_device_using(&driver, &m, None, None, false).unwrap();
        assert!(text(&r).contains("because you chose that"));
        assert_eq!(r.kind, Some(DeviceKind::Kindle));
        let k = t.drive("K", r#"{"vendor_id":"2237","product_id":"4237"}"#);
        let r = check_device_using(&driver, &k, Some(DeviceKind::Generic), None, false).unwrap();
        assert!(
            text(&r).contains("identified as Kobo, checking as E-reader"),
            "{}",
            text(&r)
        );
    }
}

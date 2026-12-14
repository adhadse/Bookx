//! Files as response bodies: opened inside a root, answered with `Range`/conditional semantics,
//! read in bounded chunks by the transport so memory stays flat for any file size.
//!
//! What this module decides (all pure, tested without a socket):
//! * [`open_contained`] opens a file below a root and refuses anything that is not a regular file
//!   inside it: `..`, absolute paths, symlinks leaving the root, FIFOs and devices. It opens first and
//!   checks the *opened* file afterwards (same inode as the path, and on Linux the real path of the
//!   descriptor), so swapping the path between check and open does not help.
//! * [`respond`] turns an opened file and a request into a `200`, `206`, `304` or `416` with
//!   `Content-Length`, `Accept-Ranges`, `ETag` and `Last-Modified`.
//!
//! Range policy (RFC 9110 §14): one range is served (`bytes=a-b`, `a-`, `-n`); a missing, malformed
//! or non-`bytes` header, or a list of ranges, is ignored and the whole file is sent; a well formed
//! range outside the file is `416` with `Content-Range: bytes */len`. `If-Range` is honoured with the
//! strong `ETag` or the exact `Last-Modified` date. `If-None-Match` and `If-Modified-Since` give `304`.
//!
//! The transport (`crate::net`) reads the chunks and enforces the stream caps and the write deadline.

use std::fs::File;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::http::{RangeSpec, Request, Response, parse_range};

/// Bytes read from the file per chunk (and so the memory one stream holds at a time).
pub const CHUNK: usize = 64 * 1024;

/// A byte range of an opened file, cheap to clone.
#[derive(Debug, Clone)]
pub struct FileBody {
    file: Option<Arc<File>>,
    /// A generated body (a zip archive) read front to back instead of a file.
    src: Option<Source>,
    start: u64,
    len: u64,
    /// Dropped when the transfer is over (all clones of the body are gone): lets a caller count open
    /// transfers per account.
    guard: Option<Arc<dyn std::any::Any + Send + Sync>>,
}

/// A body that is generated while it is sent.
#[derive(Clone)]
pub struct Source(pub(crate) Arc<std::sync::Mutex<Box<dyn io::Read + Send>>>);

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Source")
    }
}

impl PartialEq for FileBody {
    fn eq(&self, other: &FileBody) -> bool {
        let same = match (&self.file, &other.file, &self.src, &other.src) {
            (Some(a), Some(b), None, None) => Arc::ptr_eq(a, b),
            (None, None, Some(a), Some(b)) => Arc::ptr_eq(&a.0, &b.0),
            _ => false,
        };
        same && self.start == other.start && self.len == other.len
    }
}
impl Eq for FileBody {}

impl FileBody {
    pub fn new(file: Arc<File>, start: u64, len: u64) -> FileBody {
        FileBody {
            file: Some(file),
            src: None,
            start,
            len,
            guard: None,
        }
    }

    /// A body of exactly `len` bytes that `reader` produces as it is sent.
    pub fn from_reader(len: u64, reader: Box<dyn io::Read + Send>) -> FileBody {
        FileBody {
            file: None,
            src: Some(Source(Arc::new(std::sync::Mutex::new(reader)))),
            start: 0,
            len,
            guard: None,
        }
    }

    /// Keeps `guard` alive for as long as the body is being sent.
    pub fn with_guard(mut self, guard: Arc<dyn std::any::Any + Send + Sync>) -> FileBody {
        self.guard = Some(guard);
        self
    }

    /// Number of bytes this body will send.
    pub fn len(&self) -> u64 {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub(crate) fn guard(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        self.guard.clone()
    }

    pub(crate) fn file(&self) -> Option<Arc<File>> {
        self.file.clone()
    }

    pub(crate) fn source(&self) -> Option<Source> {
        self.src.clone()
    }

    pub(crate) fn start(&self) -> u64 {
        self.start
    }

    /// Reads the body completely (tests and small files only).
    pub fn read_all(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let Some(file) = &self.file else {
            if let Some(src) = &self.src {
                let mut r = src.0.lock().unwrap_or_else(|e| e.into_inner());
                let _ = io::Read::read_to_end(&mut *r, &mut out);
            }
            return out;
        };
        let mut pos = self.start;
        let end = self.start + self.len;
        while pos < end {
            let want = ((end - pos) as usize).min(CHUNK);
            match read_chunk(file, pos, want) {
                Ok(c) => {
                    pos += c.len() as u64;
                    out.extend_from_slice(&c);
                }
                Err(_) => break,
            }
        }
        out
    }
}

/// Reads up to `want` bytes of a generated body; fails when it ends first.
pub(crate) fn read_source(src: &Source, want: usize) -> io::Result<Vec<u8>> {
    let mut r = src.0.lock().unwrap_or_else(|e| e.into_inner());
    let mut buf = vec![0u8; want];
    let mut got = 0;
    while got < want {
        let n = io::Read::read(&mut *r, &mut buf[got..])?;
        if n == 0 {
            break;
        }
        got += n;
    }
    if got == 0 {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the archive ended before its announced length",
        ));
    }
    buf.truncate(got);
    Ok(buf)
}

/// Reads up to `want` bytes at `pos`; fails when the file ends first (it shrank).
pub(crate) fn read_chunk(file: &File, pos: u64, want: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; want];
    let mut got = 0;
    while got < want {
        let n = read_at(file, &mut buf[got..], pos + got as u64)?;
        if n == 0 {
            if got == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "the file became shorter while it was being sent",
                ));
            }
            break;
        }
        got += n;
    }
    buf.truncate(got);
    Ok(buf)
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], pos: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, pos)
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], pos: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, pos)
}

#[cfg(unix)]
fn open_plain(path: &Path) -> io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    // never follow a final symlink; never block on a FIFO swapped in after the check
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(nix::libc::O_NOFOLLOW | nix::libc::O_NONBLOCK)
        .open(path)
}

/// Windows: open the final component itself (`FILE_FLAG_OPEN_REPARSE_POINT`) and refuse a symlink or junction
/// (a reparse point whose tag is a name surrogate: what `FileType::is_symlink` reads from the handle); the path
/// was canonicalised just before, so a link only appears here when it was swapped in after the check, which is
/// the case `O_NOFOLLOW` covers on Unix. Other reparse points are not links: OneDrive and Dropbox "files on
/// demand" placeholders (`IO_REPARSE_TAG_CLOUD_*`) are regular files that Windows fills in on first read, and
/// refusing every reparse point refused the default `Documents` folder of many accounts. No FIFOs exist on Windows.
#[cfg(windows)]
fn open_plain(path: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    if file.metadata()?.file_type().is_symlink() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "a link is not served",
        ));
    }
    Ok(file)
}

#[cfg(not(any(unix, windows)))]
fn open_plain(_path: &Path) -> io::Result<File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "linked files are not served on this platform",
    ))
}

/// Opens `rel` below `root` as a regular file, or `None` when it is missing, outside the root (by
/// `..`, an absolute path or a symlink), or not a regular file.
pub fn open_contained(root: &Path, rel: &str) -> Option<File> {
    let root = std::fs::canonicalize(root).ok()?;
    let path = std::fs::canonicalize(root.join(rel)).ok()?;
    if !path.starts_with(&root) {
        return None;
    }
    let file = open_plain(&path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // the path must still name the file we hold
        let now = std::fs::symlink_metadata(&path).ok()?;
        if now.dev() != meta.dev() || now.ino() != meta.ino() {
            return None;
        }
    }
    #[cfg(target_os = "linux")]
    {
        use std::os::fd::AsRawFd;
        if let Ok(real) = std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())) {
            if !real.starts_with(&root) {
                return None;
            }
        }
    }
    Some(file)
}

/// What a registered file is for: it decides which extensions an absolute (linked) path may have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Registered {
    Book,
    Cover,
}

const BOOK_EXTENSIONS: &[&str] = &[
    "epub", "kepub", "mobi", "azw", "azw3", "pdf", "fb2", "fbz", "cbz", "cbr", "cbt", "djvu",
    "rtf", "docx", "odt", "htmlz", "txtz", "mp3", "m4a", "m4b", "ogg", "opus", "flac", "wav",
];
const COVER_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "gif", "webp", "bmp"];

/// True when `name` is an acceptable linked file name: not a dotfile and with an extension of the
/// kind's list (case-insensitive).
fn linked_name_ok(name: &str, kind: Registered) -> bool {
    if name.starts_with('.') {
        return false;
    }
    let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) else {
        return false;
    };
    let ext = ext.to_ascii_lowercase();
    let list = match kind {
        Registered::Book => BOOK_EXTENSIONS,
        Registered::Cover => COVER_EXTENSIONS,
    };
    list.contains(&ext.as_str())
}

/// Whether an absolute path from the catalogue may be served as a linked file. `windows` selects the rules of
/// that system, so both are tested on any host.
///
/// * Everywhere: no `..`, not a dotfile, an extension of the kind's list.
/// * Windows, in addition: a local drive path only ([`bookx_core::util::windows_local_path_ok`]). A UNC,
///   `\\?\UNC\`, device (`\\.\`) or drive-less path makes Windows connect to a host (SMB, WebDAV: NTLM
///   credentials) or open a device before the file is looked at; reserved device names and `:` (alternate data
///   streams) are refused too. A linked Calibre library on a network share is not served, only shown by the
///   app that the user pointed at it.
///
/// Unix is the rule of before: the path text is not otherwise restricted.
pub fn linked_path_ok(path: &str, kind: Registered, windows: bool) -> bool {
    if windows {
        let name = path.rsplit(['\\', '/']).next().unwrap_or("");
        return bookx_core::util::windows_local_path_ok(path) && linked_name_ok(name, kind);
    }
    let p = Path::new(path);
    !p.components()
        .any(|c| matches!(c, std::path::Component::ParentDir))
        && p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| linked_name_ok(n, kind))
}

/// Opens the file the catalogue registers for a book: a path below `root` (relative, contained
/// as in [`open_contained`]) or the absolute path of a *linked* file (a Calibre library on a USB
/// stick). The catalogue has no "linked" flag, so an absolute path is what marks a link and it
/// is only served when it names a regular file that is not a dotfile and has the extension of a
/// book, audio or comic format (`kind` [`Registered::Book`]) or of an image
/// ([`Registered::Cover`]). The path comes from the catalogue, never from the request.
///
/// The file is opened first (`O_NOFOLLOW`, `O_NONBLOCK`: a final symlink is refused and a FIFO
/// cannot block) and the kind is read from the open descriptor, so nothing can be swapped between a
/// check and the open.
pub fn open_registered(root: &Path, rel: &str, kind: Registered) -> Option<File> {
    if !Path::new(rel).is_absolute() {
        return open_contained(root, rel);
    }
    if !linked_path_ok(rel, kind, cfg!(windows)) {
        return None;
    }
    let file = open_plain(Path::new(rel)).ok()?;
    file.metadata().ok()?.is_file().then_some(file)
}

fn http_date(t: SystemTime) -> String {
    chrono::DateTime::<chrono::Utc>::from(t)
        .format("%a, %d %b %Y %H:%M:%S GMT")
        .to_string()
}

fn parse_http_date(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc2822(s.trim())
        .ok()
        .map(|d| d.timestamp())
}

fn mtime_parts(t: SystemTime) -> (i64, u32) {
    match t.duration_since(UNIX_EPOCH) {
        Ok(d) => (d.as_secs() as i64, d.subsec_nanos()),
        Err(_) => (0, 0),
    }
}

/// A strong validator from size and modification time.
fn etag_of(len: u64, mtime: SystemTime) -> String {
    let (s, ns) = mtime_parts(mtime);
    format!("\"{len:x}-{s:x}.{ns:x}\"")
}

/// `If-None-Match` uses the weak comparison: `W/` prefixes are ignored; `*` matches anything.
fn none_match(header: &str, etag: &str) -> bool {
    header.split(',').any(|t| {
        let t = t.trim();
        t == "*" || t.strip_prefix("W/").unwrap_or(t) == etag
    })
}

/// `If-Range`: the strong entity tag, or the exact `Last-Modified` date.
fn if_range_holds(value: &str, etag: &str, mtime_secs: i64) -> bool {
    let v = value.trim();
    if v.starts_with('"') || v.starts_with("W/") {
        return v == etag;
    }
    parse_http_date(v) == Some(mtime_secs)
}

/// Answers a `GET`/`HEAD` for `file`; see the module notes for the rules.
pub fn respond(req: &Request, file: File, mime: &str, disposition: Option<&str>) -> Response {
    let Ok(meta) = file.metadata() else {
        return Response::text(404, "Not found");
    };
    let file = Arc::new(file);
    let len = meta.len();
    let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
    let (secs, _) = mtime_parts(mtime);
    let etag = etag_of(len, mtime);
    let validators = |r: Response| {
        r.with_header("Accept-Ranges", "bytes")
            .with_header("ETag", &etag)
            .with_header("Last-Modified", &http_date(mtime))
            .with_header("X-Content-Type-Options", "nosniff")
    };

    let not_modified = match req.header("if-none-match") {
        Some(inm) => none_match(inm, &etag),
        None => req
            .header("if-modified-since")
            .and_then(parse_http_date)
            .is_some_and(|since| secs <= since),
    };
    if not_modified {
        return validators(Response::empty(304));
    }

    let range = match req.header("if-range") {
        Some(ir) if !if_range_holds(ir, &etag, secs) => RangeSpec::Full,
        _ => parse_range(req.header("range"), len),
    };
    let finish = |status: u16, start: u64, n: u64| {
        let mut r = Response::new(status, mime, Vec::new());
        r.stream = Some(FileBody::new(file.clone(), start, n));
        if let Some(d) = disposition {
            r = r.with_header("Content-Disposition", d);
        }
        validators(r)
    };
    match range {
        RangeSpec::Full => finish(200, 0, len),
        RangeSpec::Bytes { start, end } => finish(206, start, end - start + 1)
            .with_header("Content-Range", &format!("bytes {start}-{end}/{len}")),
        RangeSpec::Unsatisfiable => Response::text(416, "Range not satisfiable")
            .with_header("Content-Range", &format!("bytes */{len}"))
            .with_header("Accept-Ranges", "bytes"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unc_device_and_stream_paths_are_not_linked_files_on_windows() {
        for p in [
            r"\\evil\share\a.epub",
            r"\\?\UNC\evil\share\a.epub",
            r"\\.\pipe\a.epub",
            r"C:\x\CON.epub",
            r"C:\x\a.epub:stream.epub",
            r"\\?\GLOBALROOT\Device\x\a.epub",
            r"\\evil@80\x\y.epub",
            "//evil/share/a.epub",
            r"C:\x\..\a.epub",
            r"C:\x\.hidden.epub",
            r"C:\x\a.txt",
            r"C:\x\a.epub::$DATA",
            r"C:a.epub",
        ] {
            assert!(!linked_path_ok(p, Registered::Book, true), "{p}");
        }
        for p in [
            r"C:\Users\me\Books\a.epub",
            r"\\?\C:\Users\me\Books\a.EPUB",
            "D:/Calibre/Author/Title (1)/Title - Author.epub",
        ] {
            assert!(linked_path_ok(p, Registered::Book, true), "{p}");
        }
        assert!(linked_path_ok(r"C:\x\cover.jpg", Registered::Cover, true));
        assert!(!linked_path_ok(r"C:\x\cover.epub", Registered::Cover, true));
        assert!(!linked_path_ok(
            r"\\evil\s\cover.jpg",
            Registered::Cover,
            true
        ));
    }

    #[cfg(windows)]
    #[test]
    fn a_plain_file_opens_and_a_symlink_to_it_does_not_on_windows() {
        let d = dir();
        let f = d.join("a.epub");
        std::fs::write(&f, b"x").unwrap();
        assert!(open_contained(&d, "a.epub").is_some());
        let l = d.join("l.epub");
        // creating a symlink needs a privilege or developer mode: without it there is nothing to refuse
        if std::os::windows::fs::symlink_file(&f, &l).is_ok() {
            assert!(open_plain(&l).is_err(), "a symlink is not served");
        }
    }

    #[cfg(windows)]
    #[test]
    fn open_registered_refuses_network_and_device_paths_on_windows() {
        let root = std::env::temp_dir();
        for p in [
            r"\\?\UNC\localhost\c$\Windows\a.epub",
            r"\\localhost\c$\a.epub",
            r"\\.\NUL",
            r"C:\CON.epub",
            r"C:\a.epub:stream",
        ] {
            assert!(open_registered(&root, p, Registered::Book).is_none(), "{p}");
        }
    }

    #[test]
    fn the_unix_rule_is_unchanged() {
        for (p, ok) in [
            ("/home/me/Books/a.epub", true),
            ("/home/me/Books/A.EPUB", true),
            ("/mnt/x/a:b.epub", true),
            ("/mnt/CON/CON.epub", true),
            (r"/mnt/x/\\evil\a.epub", true),
            ("/home/me/../you/a.epub", false),
            ("/home/me/.a.epub", false),
            ("/home/me/a.txt", false),
            ("/home/me/a", false),
            ("/", false),
        ] {
            assert_eq!(linked_path_ok(p, Registered::Book, false), ok, "{p}");
        }
    }

    fn dir() -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("bookx-stream-unit-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn open(d: &Path, bytes: &[u8]) -> File {
        std::fs::write(d.join("f"), bytes).unwrap();
        open_contained(d, "f").unwrap()
    }

    #[test]
    fn full_partial_and_unsatisfiable_answers() {
        let d = dir();
        let get = |range: Option<&str>| {
            let mut req = Request::new("GET", "/");
            if let Some(r) = range {
                req = req.with_header("range", r);
            }
            respond(&req, open(&d, b"0123456789"), "audio/mpeg", Some("inline"))
        };
        let r = get(None);
        assert_eq!((r.status, r.body_bytes()), (200, b"0123456789".to_vec()));
        assert_eq!(r.header("content-disposition"), Some("inline"));
        assert_eq!(r.header("content-type"), Some("audio/mpeg"));
        let r = get(Some("bytes=3-5"));
        assert_eq!((r.status, r.body_bytes()), (206, b"345".to_vec()));
        assert_eq!(r.header("content-range"), Some("bytes 3-5/10"));
        let r = get(Some("bytes=20-"));
        assert_eq!(r.status, 416);
        assert_eq!(r.header("content-range"), Some("bytes */10"));
        assert!(r.stream.is_none());
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn entity_tag_comparison_rules() {
        assert!(none_match("\"a\", \"b\"", "\"b\""));
        assert!(none_match("W/\"b\"", "\"b\""));
        assert!(none_match(" * ", "\"b\""));
        assert!(!none_match("\"a\"", "\"b\""));
        assert!(!none_match("", "\"b\""));
        assert!(if_range_holds("\"b\"", "\"b\"", 0));
        assert!(!if_range_holds("W/\"b\"", "\"b\"", 0));
        assert!(if_range_holds("Thu, 01 Jan 1970 00:00:05 GMT", "\"b\"", 5));
        assert!(!if_range_holds("Thu, 01 Jan 1970 00:00:06 GMT", "\"b\"", 5));
        assert!(!if_range_holds("junk", "\"b\"", 5));
    }

    #[test]
    fn http_dates_round_trip() {
        let t = UNIX_EPOCH + std::time::Duration::from_secs(784_111_777);
        assert_eq!(http_date(t), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(
            parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(parse_http_date("nope"), None);
        // before 1970 is treated as the epoch
        assert_eq!(
            mtime_parts(UNIX_EPOCH - std::time::Duration::from_secs(5)),
            (0, 0)
        );
    }

    #[test]
    fn reading_past_the_end_is_an_error_and_partial_reads_are_kept() {
        let d = dir();
        let f = open(&d, b"abcdef");
        assert_eq!(read_chunk(&f, 2, 100).unwrap(), b"cdef");
        assert_eq!(
            read_chunk(&f, 6, 1).unwrap_err().kind(),
            io::ErrorKind::UnexpectedEof
        );
        let body = FileBody::new(Arc::new(f), 1, 3);
        assert_eq!((body.len(), body.is_empty()), (3, false));
        assert_eq!(body.read_all(), b"bcd");
        assert_eq!(body.clone(), body);
        assert!(FileBody::new(Arc::new(open(&d, b"x")), 0, 0).is_empty());
        // a shrunken file ends the read early instead of looping
        let short = FileBody::new(Arc::new(open(&d, b"ab")), 0, 50);
        assert_eq!(short.read_all(), b"ab");
        std::fs::remove_dir_all(d).ok();
    }

    #[test]
    fn containment_rules() {
        let d = dir();
        std::fs::create_dir(d.join("sub")).unwrap();
        std::fs::write(d.join("sub/f"), b"x").unwrap();
        assert!(open_contained(&d, "sub/f").is_some());
        assert!(
            open_contained(&d, "sub").is_none(),
            "directories are not files"
        );
        assert!(open_contained(&d, "missing").is_none());
        assert!(open_contained(&d, "../").is_none());
        assert!(open_contained(&d.join("nonexistent"), "x").is_none());
        assert!(open_contained(&d.join("sub"), "../sub/f").is_some());
        std::fs::remove_dir_all(d).ok();
    }
}

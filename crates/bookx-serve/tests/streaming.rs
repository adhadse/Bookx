//! Streamed file responses over real sockets: Range, validators, containment, the stream caps, slow
//! and vanishing clients, and files that change while they are sent. Every test has its own
//! directory and server (port 0), so they run in parallel.

mod common;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bookx_core::library::Book;
use bookx_core::opf::Metadata;
use bookx_serve::http::{Request, Response};
use bookx_serve::net::{Limits, Running};
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle, User};
use bookx_serve::stream::{open_contained, respond};
use chrono::Utc;
use common::*;

fn tmp() -> PathBuf {
    let p = std::env::temp_dir().join(format!("bookx-stream-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&p).unwrap();
    p
}

fn book(id: u64, file: &str, cover: Option<&str>) -> Book {
    Book {
        id,
        file: file.into(),
        cover: cover.map(Into::into),
        meta: Metadata {
            title: format!("T{id}"),
            authors: vec!["Ann".into()],
            ..Default::default()
        },
        added: Utc::now(),
        modified: Utc::now(),
        last_read: None,
        size: 0,
        progress: 0.0,
        position: None,
        bookmarks: vec![],
        highlights: vec![],
        formats: vec![],
        resources: vec![],
        drm: String::new(),
        custom: Default::default(),
        marked: false,
        source_ids: Vec::new(),
    }
}

fn library(root: &Path, books: Vec<Book>, tweak: impl FnOnce(&mut Limits)) -> ServerHandle {
    let snap = Arc::new(LibrarySnapshot {
        root: root.to_path_buf(),
        books,
    });
    let mut cfg = ServerConfig::new(Arc::new(move || (*snap).clone()));
    cfg.users = vec![User {
        name: USER.into(),
        password: PASS.into(),
    }];
    cfg.threads = 4;
    cfg.limits.write_timeout = Duration::from_secs(5);
    tweak(&mut cfg.limits);
    Server::start(cfg).expect("server starts")
}

/// A transport serving whatever `make` answers, to test the body without the library routes.
fn raw_server(
    tweak: impl FnOnce(&mut Limits),
    make: impl Fn(&Request) -> Response + Send + Sync + 'static,
) -> Running {
    let mut lim = Limits::default();
    tweak(&mut lim);
    Running::start("127.0.0.1", 0, lim, Arc::new(make)).unwrap()
}

fn file_server(path: PathBuf, tweak: impl FnOnce(&mut Limits)) -> Running {
    raw_server(tweak, move |req| {
        let root = path.parent().unwrap();
        let name = path.file_name().unwrap().to_str().unwrap();
        match open_contained(root, name) {
            Some(f) => respond(req, f, "audio/mpeg", None),
            None => Response::text(404, "Not found"),
        }
    })
}

fn pattern(n: usize) -> Vec<u8> {
    (0..n).map(|i| (i % 251) as u8).collect()
}

fn get(addr: SocketAddr, path: &str, extra: &str) -> Resp {
    let auth = auth_header();
    once(
        addr,
        format!("GET {path} HTTP/1.1\r\nHost: x\r\n{auth}{extra}Connection: close\r\n\r\n")
            .as_bytes(),
    )
    .expect("response")
}

fn sparse(path: &Path, len: u64) {
    std::fs::File::create(path).unwrap().set_len(len).unwrap();
}

/// Sends a request and reads only the head, leaving the body in the socket.
fn open_stream(addr: SocketAddr, path: &str) -> (TcpStream, u16) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(format!("GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap_or(0) == 0 {
            break;
        }
        head.push(b[0]);
    }
    let status = String::from_utf8_lossy(&head)
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);
    (s, status)
}

// ------------------------------------------------------------------------------------- Range

#[test]
fn range_requests_over_http() {
    let root = tmp();
    let data = pattern(100_000);
    std::fs::write(root.join("a.epub"), &data).unwrap();
    let srv = library(&root, vec![book(1, "a.epub", None)], |_| {});
    let a = srv.addr();

    let full = get(a, "/download/1.epub", "");
    assert_eq!(full.status, 200);
    assert_eq!(full.body, data);
    assert_eq!(full.header("accept-ranges"), Some("bytes"));
    assert_eq!(full.header("content-length"), Some("100000"));
    assert_eq!(full.header("x-content-type-options"), Some("nosniff"));
    assert!(full.header("etag").is_some() && full.header("last-modified").is_some());

    let cases: [(&str, u16, std::ops::Range<usize>, Option<&str>); 8] = [
        ("bytes=0-0", 206, 0..1, Some("bytes 0-0/100000")),
        ("bytes=10-19", 206, 10..20, Some("bytes 10-19/100000")),
        (
            "bytes=99990-",
            206,
            99990..100000,
            Some("bytes 99990-99999/100000"),
        ),
        (
            "bytes=-5",
            206,
            99995..100000,
            Some("bytes 99995-99999/100000"),
        ),
        (
            "bytes=0-999999999999",
            206,
            0..100000,
            Some("bytes 0-99999/100000"),
        ),
        // ignored: several ranges, wrong unit, malformed
        ("bytes=0-1,5-6", 200, 0..100000, None),
        ("pages=1-2", 200, 0..100000, None),
        ("bytes=zz", 200, 0..100000, None),
    ];
    for (hdr, status, span, cr) in cases {
        let r = get(a, "/download/1.epub", &format!("Range: {hdr}\r\n"));
        assert_eq!(r.status, status, "{hdr}");
        assert_eq!(r.body, &data[span], "{hdr}");
        assert_eq!(r.header("content-range"), cr, "{hdr}");
    }
    for hdr in [
        "bytes=100000-",
        "bytes=-0",
        "bytes=99999999999999999999999-",
    ] {
        let r = get(a, "/download/1.epub", &format!("Range: {hdr}\r\n"));
        assert_eq!(r.status, 416, "{hdr}");
        assert_eq!(r.header("content-range"), Some("bytes */100000"), "{hdr}");
    }

    // HEAD: same head, no body
    let auth = auth_header();
    let mut c = Client::connect(a);
    c.send(
        format!("HEAD /download/1.epub HTTP/1.1\r\nHost: x\r\n{auth}Range: bytes=5-9\r\n\r\n")
            .as_bytes(),
    )
    .unwrap();
    let h = c.read_response(true).unwrap();
    assert_eq!((h.status, h.header("content-length")), (206, Some("5")));
    assert_eq!(srv.open_streams(), 0);

    // an authenticated range still needs the login before any file is opened
    let r = once(
        a,
        b"GET /download/1.epub HTTP/1.1\r\nHost: x\r\nRange: bytes=0-1\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    assert_eq!(r.status, 401);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn keep_alive_serves_several_ranges_on_one_connection() {
    let root = tmp();
    let data = pattern(300_000);
    std::fs::write(root.join("a.epub"), &data).unwrap();
    let srv = library(&root, vec![book(1, "a.epub", None)], |_| {});
    let auth = auth_header();
    let mut c = Client::connect(srv.addr());
    for (a, b) in [(0usize, 99), (150_000, 249_999), (299_990, 299_999)] {
        let r = c.get(
            "/download/1.epub",
            &format!("{auth}Range: bytes={a}-{b}\r\n"),
        );
        assert_eq!(r.status, 206);
        assert_eq!(r.body, &data[a..=b]);
    }
    let r = c.get("/download/1.epub", &auth);
    assert_eq!((r.status, r.body.len()), (200, data.len()));
    assert!(eventually(Duration::from_secs(2), || srv.open_streams() == 0));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn validators_give_304_and_if_range_decides_between_206_and_200() {
    let root = tmp();
    let data = pattern(5000);
    std::fs::write(root.join("a.epub"), &data).unwrap();
    let srv = library(&root, vec![book(1, "a.epub", None)], |_| {});
    let a = srv.addr();
    let first = get(a, "/download/1.epub", "");
    let etag = first.header("etag").unwrap().to_string();
    let date = first.header("last-modified").unwrap().to_string();

    for h in [
        format!("If-None-Match: {etag}\r\n"),
        format!("If-None-Match: W/{etag}\r\n"),
        format!("If-None-Match: \"nope\", {etag}\r\n"),
        "If-None-Match: *\r\n".to_string(),
        format!("If-Modified-Since: {date}\r\n"),
        "If-Modified-Since: Fri, 01 Jan 2100 00:00:00 GMT\r\n".to_string(),
    ] {
        let r = get(a, "/download/1.epub", &h);
        assert_eq!(r.status, 304, "{h}");
        assert!(r.body.is_empty());
        assert_eq!(r.header("etag"), Some(etag.as_str()));
    }
    for h in [
        "If-None-Match: \"other\"\r\n".to_string(),
        "If-Modified-Since: Thu, 01 Jan 1970 00:00:10 GMT\r\n".to_string(),
        "If-Modified-Since: garbage\r\n".to_string(),
        // If-None-Match wins over If-Modified-Since
        format!("If-None-Match: \"other\"\r\nIf-Modified-Since: {date}\r\n"),
    ] {
        assert_eq!(get(a, "/download/1.epub", &h).status, 200, "{h}");
    }

    let range = "Range: bytes=10-19\r\n";
    let r = get(
        a,
        "/download/1.epub",
        &format!("{range}If-Range: {etag}\r\n"),
    );
    assert_eq!((r.status, r.body.len()), (206, 10));
    let r = get(
        a,
        "/download/1.epub",
        &format!("{range}If-Range: {date}\r\n"),
    );
    assert_eq!(r.status, 206);
    for stale in [
        "If-Range: \"stale\"",
        "If-Range: Thu, 01 Jan 1970 00:00:10 GMT",
        "If-Range: nonsense",
        &format!("If-Range: W/{etag}"),
    ] {
        let r = get(a, "/download/1.epub", &format!("{range}{stale}\r\n"));
        assert_eq!((r.status, r.body.len()), (200, 5000), "{stale}");
    }
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn content_types_by_extension() {
    let root = tmp();
    let mut books = Vec::new();
    for (i, ext) in ["jpg", "png", "webp", "gif", "weird"].iter().enumerate() {
        std::fs::write(root.join(format!("c{i}.{ext}")), b"x").unwrap();
        books.push(book(i as u64 + 1, "x.epub", Some(&format!("c{i}.{ext}"))));
    }
    let srv = library(&root, books, |_| {});
    for (i, want) in [
        "image/jpeg",
        "image/png",
        "image/webp",
        "image/gif",
        "image/jpeg",
    ]
    .iter()
    .enumerate()
    {
        let r = get(srv.addr(), &format!("/cover/{}", i + 1), "");
        assert_eq!(r.header("content-type"), Some(*want));
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    }
    for (ext, want) in [
        ("mp3", "audio/mpeg"),
        ("m4b", "audio/mp4"),
        ("m4a", "audio/mp4"),
        ("ogg", "audio/ogg"),
        ("opus", "audio/opus"),
        ("flac", "audio/flac"),
        ("wav", "audio/wav"),
        ("aac", "audio/aac"),
        ("bin", "application/octet-stream"),
    ] {
        assert_eq!(bookx_serve::http::mime_for_extension(ext), want);
    }
    std::fs::remove_dir_all(root).ok();
}

// --------------------------------------------------------------------------------- containment

#[cfg(unix)]
#[test]
fn symlinks_traversal_and_special_files_are_refused() {
    let root = tmp();
    let outside = tmp();
    std::fs::write(outside.join("secret.epub"), b"secret").unwrap();
    std::fs::write(root.join("ok.epub"), b"fine").unwrap();
    std::os::unix::fs::symlink(outside.join("secret.epub"), root.join("link.epub")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("dirlink")).unwrap();
    std::os::unix::fs::symlink(root.join("ok.epub"), root.join("inside.epub")).unwrap();
    std::fs::create_dir(root.join("sub")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret.epub"), outside.join("abslink.epub")).unwrap();
    nix::unistd::mkfifo(&outside.join("absfifo.epub"), nix::sys::stat::Mode::S_IRWXU).unwrap();
    std::fs::create_dir(outside.join("absdir.epub")).unwrap();
    for n in ["secret.txt", "id_rsa", ".bashrc", ".hidden.epub", "passwd"] {
        std::fs::write(outside.join(n), b"secret").unwrap();
    }
    nix::unistd::mkfifo(&root.join("fifo.epub"), nix::sys::stat::Mode::S_IRWXU).unwrap();

    let name = outside.file_name().unwrap().to_string_lossy().to_string();
    let hostile = [
        "link.epub".to_string(),
        "dirlink/secret.epub".to_string(),
        format!("../{name}/secret.epub"),
        format!("sub/../../{name}/secret.epub"),
        // absolute (linked) paths that are not a plain book file
        outside.join("abslink.epub").to_string_lossy().to_string(),
        outside.join("absfifo.epub").to_string_lossy().to_string(),
        outside.join("absdir.epub").to_string_lossy().to_string(),
        outside.join("missing.epub").to_string_lossy().to_string(),
        outside.join("secret.txt").to_string_lossy().to_string(),
        outside.join("id_rsa").to_string_lossy().to_string(),
        outside.join(".bashrc").to_string_lossy().to_string(),
        outside.join(".hidden.epub").to_string_lossy().to_string(),
        outside.join("passwd").to_string_lossy().to_string(),
        format!("{}/../{name}/secret.epub", outside.display()),
        "fifo.epub".to_string(),
        "sub".to_string(),
        "".to_string(),
        "missing.epub".to_string(),
        "ok.epub\0".to_string(),
    ];
    let mut books = vec![book(1, "ok.epub", None), book(2, "inside.epub", None)];
    // a linked book: the absolute path of a regular book file outside the library folder
    books.push(book(
        3,
        &outside.join("secret.epub").to_string_lossy(),
        None,
    ));
    for (i, h) in hostile.iter().enumerate() {
        assert!(open_contained(&root, h).is_none(), "{h:?}");
        books.push(book(i as u64 + 10, h, None));
    }
    let srv = library(&root, books, |_| {});
    for (i, h) in hostile.iter().enumerate() {
        let r = get(srv.addr(), &format!("/download/{}.epub", i + 10), "");
        assert_eq!(r.status, 404, "{h:?}");
        assert!(!r.text().contains("secret"));
    }
    // a link that stays inside the root is fine
    assert_eq!(get(srv.addr(), "/download/2.epub", "").body, b"fine");
    assert_eq!(get(srv.addr(), "/download/1.epub", "").body, b"fine");
    // a linked regular book file is served, which is the one deliberate exception
    assert_eq!(get(srv.addr(), "/download/3.epub", "").body, b"secret");
    assert_eq!(srv.open_streams(), 0);
    std::fs::remove_dir_all(root).ok();
    std::fs::remove_dir_all(outside).ok();
}

// -------------------------------------------------------------------------------------- caps

#[test]
fn global_stream_cap_answers_503_and_frees_on_disconnect() {
    let root = tmp();
    sparse(&root.join("big.mp3"), 400 * 1024 * 1024);
    let srv = file_server(root.join("big.mp3"), |l| {
        l.max_streams = 2;
        l.max_streams_per_ip = 2;
    });
    let a = srv.addr();
    let (s1, st1) = open_stream(a, "/");
    let (s2, st2) = open_stream(a, "/");
    assert_eq!((st1, st2), (200, 200));
    assert!(eventually(Duration::from_secs(2), || srv.open_streams() == 2));
    let (_s3, st3) = open_stream(a, "/");
    assert_eq!(st3, 503);
    // HEAD and 304 do not need a slot
    let r = once(
        a,
        b"HEAD / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    );
    assert!(r.is_none() || r.is_some_and(|r| r.status == 200));
    drop(s1);
    assert!(eventually(Duration::from_secs(5), || srv.open_streams() == 1));
    let (_s4, st4) = open_stream(a, "/");
    assert_eq!(st4, 200);
    drop(s2);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn small_files_never_take_a_slot_even_from_one_address() {
    let root = tmp();
    std::fs::write(root.join("c.jpg"), pattern(30_000)).unwrap();
    // zero slots: any body that needed one would be refused
    let srv = library(&root, vec![book(1, "c.jpg", Some("c.jpg"))], |l| {
        l.max_streams = 0;
        l.max_streams_per_ip = 0;
        // 40 parallel connections are fine; only the stream caps are under test
        l.max_connections = 128;
        l.max_connections_per_ip = 128;
    });
    let a = srv.addr();
    let bad: Vec<_> = (0..40)
        .map(|_| std::thread::spawn(move || get(a, "/cover/1", "").status))
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap())
        .filter(|s| *s != 200)
        .collect();
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(srv.open_streams(), 0);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn the_slot_threshold_is_exact() {
    let root = tmp();
    std::fs::write(root.join("at.mp3"), pattern(5000)).unwrap();
    std::fs::write(root.join("over.mp3"), pattern(5001)).unwrap();
    let srv = library(
        &root,
        vec![book(1, "at.mp3", None), book(2, "over.mp3", None)],
        |l| {
            l.stream_slot_min_bytes = 5000;
            l.max_streams_per_ip = 0;
        },
    );
    assert_eq!(get(srv.addr(), "/download/1.epub", "").status, 200);
    assert_eq!(get(srv.addr(), "/download/2.epub", "").status, 429);
    // a ranged read of the big file is judged by the bytes it sends
    let r = get(srv.addr(), "/download/2.epub", "Range: bytes=0-99\r\n");
    assert_eq!((r.status, r.body.len()), (206, 100));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn per_client_stream_cap_answers_429() {
    let root = tmp();
    sparse(&root.join("big.mp3"), 400 * 1024 * 1024);
    let srv = file_server(root.join("big.mp3"), |l| {
        l.max_streams = 10;
        l.max_streams_per_ip = 1;
    });
    let (_s1, st1) = open_stream(srv.addr(), "/");
    assert_eq!(st1, 200);
    let (_s2, st2) = open_stream(srv.addr(), "/");
    assert_eq!(st2, 429);
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn client_disconnect_mid_stream_releases_everything() {
    let root = tmp();
    sparse(&root.join("big.mp3"), 400 * 1024 * 1024);
    let srv = file_server(root.join("big.mp3"), |_| {});
    for _ in 0..5 {
        let (mut s, st) = open_stream(srv.addr(), "/");
        assert_eq!(st, 200);
        let mut buf = vec![0u8; 100_000];
        s.read_exact(&mut buf).unwrap();
        drop(s);
    }
    assert!(eventually(Duration::from_secs(5), || {
        srv.open_streams() == 0 && srv.open_connections() == 0
    }));
    // and the server still serves
    let r = once(
        srv.addr(),
        b"GET / HTTP/1.1\r\nHost: x\r\nRange: bytes=0-9\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    assert_eq!((r.status, r.body.len()), (206, 10));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_client_that_stops_reading_is_cut_off_by_the_write_deadline() {
    let root = tmp();
    sparse(&root.join("big.mp3"), 400 * 1024 * 1024);
    let srv = file_server(root.join("big.mp3"), |l| {
        l.write_timeout = Duration::from_millis(400);
        // no credit for bytes the kernel already accepted: the deadline is the 400 ms alone
        // (credit = bytes / min rate would be minutes for a few MB of socket buffer)
        l.write_min_rate = 1_000_000_000;
    });
    let (mut s, st) = open_stream(srv.addr(), "/");
    assert_eq!(st, 200);
    let started = Instant::now();
    // read nothing: the socket buffers fill, the write stalls, the deadline closes the stream
    assert!(eventually(Duration::from_secs(20), || srv.open_streams() == 0));
    assert!(started.elapsed() < Duration::from_secs(20));
    // what arrived is far short of the advertised length, then the connection ends
    let mut total = 0usize;
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => total += n,
        }
    }
    assert!(total < 400 * 1024 * 1024, "{total}");
    std::fs::remove_dir_all(root).ok();
}

// ------------------------------------------------------------------------------ changing files

#[test]
fn a_file_that_shrinks_while_streaming_ends_the_connection_short() {
    let root = tmp();
    let path = root.join("a.mp3");
    std::fs::write(&path, pattern(1_000_000)).unwrap();
    let p2 = path.clone();
    let srv = raw_server(
        |_| {},
        move |req| {
            let f = open_contained(p2.parent().unwrap(), "a.mp3").unwrap();
            let r = respond(req, f, "audio/mpeg", None);
            // the file is cut after the length was fixed and before any byte is read
            std::fs::OpenOptions::new()
                .write(true)
                .open(&p2)
                .unwrap()
                .set_len(100_000)
                .unwrap();
            r
        },
    );
    let (mut s, st) = open_stream(srv.addr(), "/");
    assert_eq!(st, 200);
    let mut got = Vec::new();
    let _ = s.read_to_end(&mut got);
    assert_eq!(got.len(), 100_000, "no padding, no more than exists");
    assert_eq!(got, &pattern(1_000_000)[..100_000]);
    assert!(eventually(Duration::from_secs(5), || srv.open_streams() == 0));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_file_that_grows_while_streaming_never_sends_more_than_advertised() {
    let root = tmp();
    let path = root.join("a.mp3");
    std::fs::write(&path, pattern(200_000)).unwrap();
    let p2 = path.clone();
    let srv = raw_server(
        |_| {},
        move |req| {
            let f = open_contained(p2.parent().unwrap(), "a.mp3").unwrap();
            let r = respond(req, f, "audio/mpeg", None);
            let mut w = std::fs::OpenOptions::new().append(true).open(&p2).unwrap();
            w.write_all(&[7u8; 500_000]).unwrap();
            r
        },
    );
    let r = once(
        srv.addr(),
        b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    assert_eq!(r.header("content-length"), Some("200000"));
    assert_eq!(r.body, pattern(200_000));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn an_empty_file_is_a_200_with_no_body_and_no_range() {
    let root = tmp();
    std::fs::write(root.join("e.mp3"), b"").unwrap();
    let srv = file_server(root.join("e.mp3"), |_| {});
    let r = once(
        srv.addr(),
        b"GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    assert_eq!((r.status, r.body.len()), (200, 0));
    let r = once(
        srv.addr(),
        b"GET / HTTP/1.1\r\nHost: x\r\nRange: bytes=0-0\r\nConnection: close\r\n\r\n",
    )
    .unwrap();
    assert_eq!(r.status, 416);
    assert_eq!(r.header("content-range"), Some("bytes */0"));
    std::fs::remove_dir_all(root).ok();
}

#[test]
fn a_long_download_outlives_the_idle_timeout_and_the_connection_stays_usable() {
    let root = tmp();
    let total = 48 * 1024 * 1024usize;
    sparse(&root.join("a.mp3"), total as u64);
    let srv = file_server(root.join("a.mp3"), |l| {
        l.idle_timeout = Duration::from_millis(300);
        l.header_timeout = Duration::from_millis(300);
    });
    let mut c = Client::connect(srv.addr());
    // The follow-up request is sent with the first one (pipelined) and answered after the download. A kernel with
    // big socket buffers (macOS) lets the server finish writing 48 MB long before this slow reader has taken
    // them, so the server's idle timer would run out before a request sent only after the drain.
    c.send(
        b"GET / HTTP/1.1\r\nHost: x\r\n\r\nGET / HTTP/1.1\r\nHost: x\r\nRange: bytes=0-3\r\n\r\n",
    )
    .unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        c.s.read_exact(&mut b).unwrap();
        head.push(b[0]);
    }
    // drain slowly: the transfer takes much longer than idle_timeout, the server must not give up
    let started = Instant::now();
    let mut got = 0usize;
    let mut buf = vec![0u8; 4 * 1024 * 1024];
    while got < total {
        std::thread::sleep(Duration::from_millis(60));
        // never read into the second answer
        let want = (total - got).min(buf.len());
        let n = c.s.read(&mut buf[..want]).unwrap();
        assert!(n > 0, "closed after {got} bytes");
        got += n;
    }
    assert!(started.elapsed() > Duration::from_millis(400));
    assert_eq!(got, total);
    // keep-alive: the next request on the same connection is answered
    let r = c.read_response(false).expect("the second answer");
    assert_eq!((r.status, r.body.len()), (206, 4));
    std::fs::remove_dir_all(root).ok();
}

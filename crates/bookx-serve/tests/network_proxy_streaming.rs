//! A 200 MB download and range reads through the in-process reverse proxy keep memory flat on both
//! sides and honour `Range`, `If-Range` and `ETag`. Own test binary (own process) so the resident-set
//! numbers are not disturbed by other tests; Linux only (`/proc`).
#![cfg(target_os = "linux")]

mod support;

use std::io::Read;
use std::time::Duration;

use support::client::Target;
use support::proxy::{Proxy, ProxyConfig};
use support::*;

const FILE: u64 = 200 * 1024 * 1024;

fn peak_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = s.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
fn a_200_mb_download_through_a_proxy_keeps_memory_flat_and_ranges_work() {
    let stack = Stack::with_cfg(
        Opts {
            big: FILE,
            trusted_proxies: "127.0.0.1".into(),
            allowed_hosts: vec![PUBLIC_HOST.into()],
            ..Opts::default()
        },
        |cfg| cfg.limits.max_body = 4096,
    );
    let proxy = Proxy::start(ProxyConfig::new(stack.addr()).under("/books"));
    let t = Target::plain(proxy.addr(), PUBLIC_HOST, "/books");
    let auth = basic(USER, PASS);

    let before = peak_kib();
    let mut conn = t.conn();
    conn.send_request("GET", "/download/3.epub", &[("Authorization", &auth)], b"");
    let mut wire = conn.into_wire();
    wire.io.set_timeout(Some(Duration::from_secs(30)));
    let head = wire.read_head().expect("head");
    assert!(head.first.contains("200"), "{}", head.first);
    assert_eq!(head.header("content-length"), Some(&*FILE.to_string()));
    let etag = head.header("etag").map(str::to_string);
    let mut total = wire.buf.len() as u64;
    let mut buf = vec![0u8; 256 * 1024];
    while total < FILE {
        let n = wire.io.read(&mut buf).expect("body");
        assert!(n > 0, "closed after {total} bytes");
        total += n as u64;
    }
    assert_eq!(total, FILE);
    let grew = peak_kib() - before;
    eprintln!("200 MB through the proxy: peak resident memory grew by {grew} KiB");
    // the file is 204800 KiB; the proxy and Bookx each hold a few chunks, the client a 256 KiB buffer
    assert!(grew < 48 * 1024, "peak memory grew by {grew} KiB");
    assert!(
        proxy
            .max_buffered
            .load(std::sync::atomic::Ordering::Relaxed)
            <= 64 * 1024,
        "the proxy held more than one buffer of the body"
    );
    // the proxy counts a chunk just after writing it: the client may be a moment ahead
    assert!(eventually(Duration::from_secs(5), || {
        proxy.relayed.load(std::sync::atomic::Ordering::Relaxed) >= FILE
    }));

    // a range deep in the file, an open-ended range at the end, a suffix range
    let h = [
        ("Authorization", auth.as_str()),
        ("Range", "bytes=150000000-150000099"),
    ];
    let r = t.get("/download/3.epub", &h);
    assert_eq!(r.status, 206);
    assert_eq!(
        r.header("content-range"),
        Some(&*format!("bytes 150000000-150000099/{FILE}"))
    );
    assert_eq!(r.body.len(), 100);
    let h = [("Authorization", auth.as_str()), ("Range", "bytes=-10")];
    let r = t.get("/download/3.epub", &h);
    assert_eq!((r.status, r.body.len()), (206, 10));
    let h = [
        ("Authorization", auth.as_str()),
        ("Range", "bytes=209715190-"),
    ];
    assert_eq!(t.get("/download/3.epub", &h).body.len(), 10);
    // beyond the end
    let h = [
        ("Authorization", auth.as_str()),
        ("Range", "bytes=999999999999-"),
    ];
    let r = t.get("/download/3.epub", &h);
    assert_eq!(r.status, 416, "{:?}", r.headers);
    assert!(
        r.header("content-range")
            .unwrap()
            .ends_with(&format!("/{FILE}"))
    );

    // validators pass through: the same ETag answers 304, If-Range with it gives the range,
    // with another value the whole file's head (200)
    if let Some(e) = etag {
        let h = [
            ("Authorization", auth.as_str()),
            ("If-None-Match", e.as_str()),
        ];
        assert_eq!(t.get("/download/3.epub", &h).status, 304);
        let h = [
            ("Authorization", auth.as_str()),
            ("Range", "bytes=0-9"),
            ("If-Range", e.as_str()),
        ];
        assert_eq!(t.get("/download/3.epub", &h).status, 206);
        let h = [
            ("Authorization", auth.as_str()),
            ("Range", "bytes=0-9"),
            ("If-Range", "\"other\""),
        ];
        let mut c = t.conn();
        c.send_request("GET", "/download/3.epub", &h, b"");
        let mut w = c.into_wire();
        let hd = w.read_head().unwrap();
        assert!(hd.first.contains("200"), "{}", hd.first);
    }

    // a client that walks away mid-download frees its stream slot at the backend
    {
        let mut c = t.conn();
        c.send_request("GET", "/download/3.epub", &[("Authorization", &auth)], b"");
        let mut w = c.into_wire();
        w.read_head().unwrap();
        let mut b = [0u8; 4096];
        w.io.read_exact(&mut b).unwrap();
    }
    assert!(
        eventually(Duration::from_secs(10), || stack.server.open_streams() == 0),
        "stream slot still held: {}",
        stack.server.open_streams()
    );
}

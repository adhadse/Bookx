//! A 200 MB file is served through the library routes with flat memory. Own test binary (own
//! process) so the resident-set numbers are not disturbed by other tests; Linux only (`/proc`).
#![cfg(target_os = "linux")]

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Arc;
use std::time::Duration;

use bookx_core::library::Book;
use bookx_core::opf::Metadata;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, User};
use chrono::Utc;
use common::*;

const FILE: u64 = 200 * 1024 * 1024;

/// Peak resident memory of this process in KiB (`VmHWM`).
fn peak_kib() -> u64 {
    let s = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = s.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

fn book() -> Book {
    Book {
        id: 1,
        file: "big.epub".into(),
        cover: None,
        meta: Metadata {
            title: "Big".into(),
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

#[test]
fn a_200_mb_download_and_range_read_keep_memory_flat() {
    let root = std::env::temp_dir().join(format!("bookx-mem-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::File::create(root.join("big.epub"))
        .unwrap()
        .set_len(FILE)
        .unwrap();
    let snap = Arc::new(LibrarySnapshot {
        root: root.clone(),
        books: vec![book()],
    });
    let mut cfg = ServerConfig::new(Arc::new(move || (*snap).clone()));
    cfg.users = vec![User {
        name: USER.into(),
        password: PASS.into(),
    }];
    // normal request/response bodies stay small; the file is far above this
    cfg.limits.max_body = 4096;
    let srv = Server::start(cfg).unwrap();

    let before = peak_kib();
    let mut s = TcpStream::connect(srv.addr()).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    s.write_all(
        format!(
            "GET /download/1.epub HTTP/1.1\r\nHost: x\r\n{}Connection: close\r\n\r\n",
            auth_header()
        )
        .as_bytes(),
    )
    .unwrap();
    let mut buf = vec![0u8; 256 * 1024];
    let mut total = 0u64;
    let mut head_done = false;
    let mut head = Vec::new();
    loop {
        let n = s.read(&mut buf).unwrap();
        if n == 0 {
            break;
        }
        if head_done {
            total += n as u64;
        } else {
            head.extend_from_slice(&buf[..n]);
            if let Some(i) = head.windows(4).position(|w| w == b"\r\n\r\n") {
                assert!(head.starts_with(b"HTTP/1.1 200"));
                head_done = true;
                total += (head.len() - i - 4) as u64;
            }
        }
    }
    assert_eq!(total, FILE);
    let grew = peak_kib() - before;
    // one 64 KiB chunk per stream plus socket buffers: nowhere near the 204800 KiB of the file
    eprintln!("200 MB download: peak resident memory grew by {grew} KiB");
    assert!(grew < 40 * 1024, "peak memory grew by {grew} KiB");

    // a range deep inside the file
    let r = once(
        srv.addr(),
        format!(
            "GET /download/1.epub HTTP/1.1\r\nHost: x\r\n{}Range: bytes=150000000-150000099\r\nConnection: close\r\n\r\n",
            auth_header()
        )
        .as_bytes(),
    )
    .unwrap();
    assert_eq!((r.status, r.body.len()), (206, 100));
    std::fs::remove_dir_all(root).ok();
}

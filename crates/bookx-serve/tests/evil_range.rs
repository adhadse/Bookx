//! Hostile `Range`, `If-Range` and validator headers against the file responder. Every case is a
//! clean `200`, `206`, `304` or `416` whose body length equals what the headers promise, quickly,
//! never a panic.

use std::time::{Duration, Instant};

use bookx_serve::http::Request;
use bookx_serve::stream::{open_contained, respond};

fn lcg(seed: &mut u64) -> u64 {
    *seed = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    *seed >> 33
}

fn hostile_values() -> Vec<String> {
    let mut v: Vec<String> = [
        "",
        " ",
        "bytes",
        "bytes=",
        "bytes=-",
        "bytes=--",
        "bytes=0--1",
        "bytes=-0",
        "bytes=0-0",
        "bytes=0-",
        "bytes=,",
        "bytes=,,,",
        "bytes=0-1,",
        "bytes=,0-1",
        "bytes=0-1,2-3,4-5",
        "bytes=18446744073709551615-",
        "bytes=18446744073709551616-",
        "bytes=0-18446744073709551616",
        "bytes=-18446744073709551616",
        "bytes=9223372036854775808-",
        "bytes=-9223372036854775809",
        "bytes=1-0",
        "bytes=\u{0}-1",
        "bytes=0-1\u{0}",
        "bytes=0-1\r\nX: y",
        "bytes\t=0-1",
        "bytes =0-1",
        "bytes= 0-1",
        "bytes=0 -1",
        "bytes=0- 1",
        "BYTES=0-1",
        "Bytes=-1",
        "items=0-1",
        "bytes=0x10-0x20",
        "bytes=1e3-2e3",
        "bytes=\u{ff10}-\u{ff11}",
        "bytes=%30-%31",
        "bytes=0-1;q=1",
        "W/\"x\"",
        "\"",
        "\"\"",
        "*",
        "Thu, 99 Foo 2020 99:99:99 GMT",
        "Sun, 06 Nov 1994 08:49:37 GMT",
        "Sun, 06 Nov 1994 08:49:37 +0000",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.push(format!("bytes={}", "9".repeat(10_000)));
    v.push(format!("bytes=0-{}", "9".repeat(10_000)));
    v.push(format!("bytes=-{}", "9".repeat(10_000)));
    v.push(format!("bytes=0-1{}", ",2-3".repeat(10_000)));
    v.push(format!("bytes={}", "0-0,".repeat(100_000)));
    v.push("x".repeat(1 << 20));
    let mut seed = 0x5eed_u64;
    let alphabet = b"bytes=-,0123456789 W/\"*";
    for _ in 0..2000 {
        let n = (lcg(&mut seed) % 40) as usize;
        v.push(
            (0..n)
                .map(|_| alphabet[(lcg(&mut seed) as usize) % alphabet.len()] as char)
                .collect(),
        );
    }
    v
}

#[test]
fn hostile_range_and_validator_headers_never_break_the_responder() {
    let dir = std::env::temp_dir().join(format!("bookx-evil-range-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let data: Vec<u8> = (0..4096u32).map(|i| (i % 253) as u8).collect();
    std::fs::write(dir.join("f.bin"), &data).unwrap();
    let started = Instant::now();
    for h in hostile_values() {
        for name in ["range", "if-range", "if-none-match", "if-modified-since"] {
            let mut req = Request::new("GET", "/");
            req.headers.push((name.into(), h.clone()));
            req.headers.push(("range".into(), "bytes=100-199".into()));
            if name == "range" {
                req.headers.pop();
            }
            let f = open_contained(&dir, "f.bin").unwrap();
            let r = respond(&req, f, "audio/mpeg", None);
            assert!(
                matches!(r.status, 200 | 206 | 304 | 416),
                "{name}: {h:.40?}"
            );
            let body = r.body_bytes();
            match r.status {
                200 => assert_eq!(body, data),
                206 => {
                    let cr = r.header("content-range").expect("Content-Range");
                    let (span, total) = cr.strip_prefix("bytes ").unwrap().split_once('/').unwrap();
                    let (a, b) = span.split_once('-').unwrap();
                    let (a, b): (usize, usize) = (a.parse().unwrap(), b.parse().unwrap());
                    assert_eq!(total, "4096");
                    assert!(a <= b && b < 4096);
                    assert_eq!(body, &data[a..=b]);
                }
                304 => assert!(body.is_empty() && r.stream.is_none()),
                _ => {
                    assert_eq!(r.header("content-range"), Some("bytes */4096"));
                    assert!(r.stream.is_none());
                }
            }
        }
    }
    assert!(started.elapsed() < Duration::from_secs(20));
    std::fs::remove_dir_all(dir).ok();
}

//! The real HTTP client against a tiny server on 127.0.0.1: redirects, limits, a stopped download, a body that ends
//! early. No network is used, so these run everywhere (the live GitHub tests are in `live.rs`).

use bookx_update::UpdateError;
use bookx_update::net::{HttpTransport, Transport};
use std::io::{Read, Write};
use std::net::TcpListener;

fn serve() -> String {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in l.incoming() {
            let Ok(mut c) = conn else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 4096];
                let mut req = Vec::new();
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match c.read(&mut buf) {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&req);
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_string();
                let redirect = |to: &str| {
                    format!(
                        "HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                };
                let ok = |body: &[u8]| {
                    let mut v = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    v.extend_from_slice(body);
                    v
                };
                let out: Vec<u8> = match path.as_str() {
                    "/redir" => redirect("/target").into_bytes(),
                    "/target" => ok(b"hello"),
                    "/loop" => redirect("/loop").into_bytes(),
                    "/offsite" => redirect("https://evil.example/x").into_bytes(),
                    "/norel" => b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    "/latest" => redirect("/adhadse/Bookx/releases/tag/v1.2.3").into_bytes(),
                    "/big" => ok(&vec![7u8; 200_000]),
                    "/short" => b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\nConnection: close\r\n\r\nonly ten b".to_vec(),
                    "/403" => b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                    _ => b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
                };
                let _ = c.write_all(&out);
            });
        }
    });
    format!("http://127.0.0.1:{port}")
}

#[test]
fn a_small_document_is_fetched_through_a_redirect() {
    let base = serve();
    let t = HttpTransport::for_tests();
    assert_eq!(t.get(&format!("{base}/redir"), 1024).unwrap(), b"hello");
    assert_eq!(t.get(&format!("{base}/target"), 1024).unwrap(), b"hello");
}

#[test]
fn errors_are_errors() {
    let base = serve();
    let t = HttpTransport::for_tests();
    for path in ["/403", "/missing", "/loop", "/offsite", "/norel"] {
        let e = t.get(&format!("{base}{path}"), 1024).unwrap_err();
        assert!(matches!(e, UpdateError::Network(_)), "{path}: {e}");
    }
    // too large for the cap
    assert!(t.get(&format!("{base}/big"), 1000).is_err());
    // nothing listens here
    assert!(t.get("http://127.0.0.1:1/x", 10).is_err());
}

#[test]
fn the_latest_page_redirect_is_read_without_following_it() {
    let base = serve();
    let t = HttpTransport::for_tests();
    let loc = t.location(&format!("{base}/latest")).unwrap();
    assert_eq!(loc, format!("{base}/adhadse/Bookx/releases/tag/v1.2.3"));
    // a page that does not redirect, a refusal and a redirect without a target are errors
    for path in ["/target", "/403", "/norel", "/missing"] {
        assert!(t.location(&format!("{base}{path}")).is_err(), "{path}");
    }
}

#[test]
fn a_download_reports_progress_and_respects_the_size_cap() {
    let base = serve();
    let t = HttpTransport::for_tests();
    let mut out = Vec::new();
    let mut last = (0, None);
    t.download(
        &format!("{base}/big"),
        &mut out,
        1_000_000,
        &mut |d, tot| {
            last = (d, tot);
            true
        },
    )
    .unwrap();
    assert_eq!(out.len(), 200_000);
    assert_eq!(last, (200_000, Some(200_000)));
    // a file bigger than the cap is refused (from its announced size, before the body is read)
    let mut out = Vec::new();
    let e = t
        .download(&format!("{base}/big"), &mut out, 1000, &mut |_, _| true)
        .unwrap_err();
    assert!(matches!(e, UpdateError::Network(_)));
    assert!(out.is_empty());
}

#[test]
fn a_download_can_be_stopped_and_a_cut_off_body_is_an_error() {
    let base = serve();
    let t = HttpTransport::for_tests();
    let mut out = Vec::new();
    let e = t
        .download(&format!("{base}/big"), &mut out, 1_000_000, &mut |_, _| {
            false
        })
        .unwrap_err();
    assert_eq!(e, UpdateError::Cancelled);
    let mut out = Vec::new();
    assert!(
        t.download(&format!("{base}/short"), &mut out, 1000, &mut |_, _| true)
            .is_err()
    );
    assert!(
        t.download(
            &format!("{base}/403"),
            &mut Vec::new(),
            1000,
            &mut |_, _| true
        )
        .is_err()
    );
}

#[test]
fn production_refuses_plain_http_even_on_loopback() {
    let base = serve();
    let t = HttpTransport::new();
    assert!(t.get(&format!("{base}/target"), 1024).is_err());
    assert!(t.location(&format!("{base}/latest")).is_err());
}

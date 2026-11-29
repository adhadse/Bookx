//! Hostile input for the Audiobookshelf-compatible routes: JSON bodies, headers, tokens, path
//! segments. Every answer must be a 4xx (or the one valid 200), never a 5xx, never slow, and the
//! server must keep serving afterwards.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::MemoryTokens;
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::{Client, Resp};

fn start() -> ServerHandle {
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![Account::new("ann", "annpw", &[])];
    cfg.abs = Some(Arc::new(AbsConfig::new(
        Arc::new(MemoryTokens::new()),
        b"evil".to_vec(),
    )));
    cfg.limits.auth_max_failures = 0; // this test is about parsing, not the limit
    cfg.threads = 4;
    Server::start(cfg).unwrap()
}

fn no_server_error(r: &Resp, what: &str) {
    assert!(r.status < 500, "{what}: {} {}", r.status, r.text());
}

fn deep(n: usize) -> String {
    format!("{}1{}", "[".repeat(n), "]".repeat(n))
}

#[test]
fn hostile_json_bodies_are_refused_quickly() {
    let s = start();
    let mut bodies: Vec<String> = vec![
        "".into(),
        "\0".into(),
        "{".into(),
        "}{".into(),
        "[[[[".into(),
        "null".into(),
        "true".into(),
        "\"string\"".into(),
        "1e400".into(),
        "-0".into(),
        "NaN".into(),
        r#"{"username":null,"password":null}"#.into(),
        r#"{"username":["ann"],"password":{"a":1}}"#.into(),
        r#"{"username":"ann","password":"annpw","username":"x"}"#.into(),
        r#"{"username":"ann\u0000","password":"annpw"}"#.into(),
        r#"{"username":"\ud800","password":"x"}"#.into(),
        deep(100_000),
        format!("{{\"username\":{}}}", deep(5000)),
        format!(
            r#"{{"username":"ann","password":"{}"}}"#,
            "é".repeat(100_000)
        ),
        format!("{{{}}}", "\"k\":1,".repeat(50_000)),
    ];
    bodies.push(vec!["0"; 900_000].join(""));
    for b in &bodies {
        let t0 = Instant::now();
        let mut c = Client::connect(s.addr());
        for path in ["/login", "/auth/refresh", "/logout", "/api/authorize"] {
            let r = c.post(path, "", b);
            no_server_error(&r, &format!("{path} {}", &b[..b.len().min(30)]));
            assert!(!r.text().contains("accessToken"), "{path}");
        }
        assert!(
            t0.elapsed() < Duration::from_secs(5),
            "slow on {}",
            &b[..b.len().min(30)]
        );
    }
    // a body past the transport limit is refused before it is read
    let mut c = Client::connect(s.addr());
    let r = c.post("/login", "", &"x".repeat(2 * 1024 * 1024));
    assert_eq!(r.status, 413);
    // still alive and correct
    let mut c = Client::connect(s.addr());
    assert_eq!(c.get("/ping", "").status, 200);
}

#[test]
fn hostile_headers_and_tokens_are_refused() {
    let s = start();
    let mut c = Client::connect(s.addr());
    let long = "A".repeat(7000);
    for h in [
        "Authorization: Bearer\r\n".to_string(),
        "Authorization: Bearer Bearer x\r\n".to_string(),
        "Authorization: bearer \t\r\n".to_string(),
        format!("Authorization: Bearer {long}\r\n"),
        "Authorization: Bearer ../../etc/passwd\r\n".to_string(),
        "Authorization: Bearer ' OR 1=1 --\r\n".to_string(),
        "Authorization: Bearer %00%0d%0a\r\n".to_string(),
        "Authorization: Negotiate abc\r\n".to_string(),
        "Authorization: Bearer a\r\nAuthorization: Bearer b\r\n".to_string(),
        "x-refresh-token: ' OR 1=1\r\n".to_string(),
        format!("x-refresh-token: {long}\r\n"),
    ] {
        for (m, p) in [
            ("GET", "/api/me"),
            ("POST", "/auth/refresh"),
            ("POST", "/logout"),
        ] {
            let r = if m == "GET" {
                c.get(p, &h)
            } else {
                c.post(p, &h, "")
            };
            no_server_error(&r, p);
            assert!(
                r.status == 401 || r.status == 200,
                "{p} {h:?} -> {}",
                r.status
            );
            if p == "/api/me" {
                assert_eq!(r.status, 401);
            }
        }
    }
    // tokens in the query string are ignored on routes that do not take them
    for q in [
        "token=x",
        "token=",
        "token[]=a&token=b",
        "TOKEN=x",
        "token=%00",
    ] {
        assert_eq!(c.get(&format!("/api/me?{q}"), "").status, 401, "{q}");
    }
}

#[test]
fn hostile_paths_and_ids_never_reach_anything() {
    let s = start();
    let mut c = Client::connect(s.addr());
    let login = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        r#"{"username":"ann","password":"annpw"}"#,
    );
    let v: serde_json::Value = serde_json::from_slice(&login.body).unwrap();
    let t = v["user"]["accessToken"].as_str().unwrap().to_string();
    let h = format!("Authorization: Bearer {t}\r\n");
    let long = "a".repeat(6000);
    for p in [
        "/api/../api/me".to_string(),
        "/api/%2e%2e/etc/passwd".to_string(),
        "/api/%2E%2E%2f%2E%2E%2fetc".to_string(),
        "/api/items/..%2f..%2f/file/1".to_string(),
        "/api/items/%00/cover".to_string(),
        format!("/api/items/{long}"),
        format!("/api/items/x/file/{long}"),
        "/api/items/\u{202e}x".replace('\u{202e}', "%E2%80%AE"),
        "/api//me".to_string(),
        "/api/me/".to_string(),
        "//api/me".to_string(),
        "/api/me%2f..%2f..".to_string(),
        "/audiobookshelf/../api/me".to_string(),
        "/audiobookshelf/audiobookshelf/api/me".to_string(),
        "/api/\\..\\..\\windows".to_string(),
        "/api/%ff%fe".to_string(),
        "/public/session/../../x".to_string(),
        "/auth/".to_string(),
        "/auth/openid".to_string(),
        "/init".to_string(),
        "/socket.io/?EIO=4&transport=polling".to_string(),
        "/api/libraries/%2e%2e".to_string(),
    ] {
        let r = c.get(&p, &h);
        no_server_error(&r, &p);
        assert!(
            matches!(r.status, 200 | 400 | 401 | 404 | 405 | 414),
            "{p} -> {}",
            r.status
        );
        let body = r.text();
        assert!(!body.contains("root:"), "{p}");
    }
}

#[test]
fn unusual_methods_are_not_routes() {
    let s = start();
    for m in [
        "PUT", "DELETE", "PATCH", "OPTIONS", "TRACE", "CONNECT", "PROPFIND", "BREW",
    ] {
        for p in ["/login", "/api/me", "/status", "/ping", "/auth/refresh"] {
            let raw = format!("{m} {p} HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n");
            if let Some(r) = common::once(s.addr(), raw.as_bytes()) {
                no_server_error(&r, &format!("{m} {p}"));
                assert_ne!(r.status, 200, "{m} {p}");
                assert!(r.header("access-control-allow-origin").is_none());
            }
        }
    }
}

#[test]
fn many_clients_at_once_do_not_break_it() {
    let s = start();
    let addr = s.addr();
    let handles: Vec<_> = (0..16)
        .map(|i| {
            std::thread::spawn(move || {
                let mut c = Client::connect(addr);
                for j in 0..5 {
                    let body = if (i + j) % 2 == 0 {
                        r#"{"username":"ann","password":"annpw"}"#
                    } else {
                        r#"{"username":"ann","password":"no"}"#
                    };
                    let r = c.post("/login", "x-return-tokens: true\r\n", body);
                    assert!(matches!(r.status, 200 | 401), "{}", r.status);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
}

#[test]
fn hostile_queries_ids_and_batches_on_the_catalogue_routes() {
    let dir = common::audio::tmp();
    let cat = common::audio::catalogue(&dir, vec![common::audio::item(1, "Book", &["A"], &[], 2)]);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"evil".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![Account::new("ann", "annpw", &[])];
    cfg.abs = Some(Arc::new(abs));
    cfg.limits.auth_max_failures = 0;
    let s = Server::start(cfg).unwrap();
    let mut c = Client::connect(s.addr());
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        r#"{"username":"ann","password":"annpw"}"#,
    );
    let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
    let t = v["user"]["accessToken"].as_str().unwrap().to_string();
    let h = format!("Authorization: Bearer {t}\r\n");
    let lib = {
        let r = c.get("/api/libraries", &h);
        let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        v["libraries"][0]["id"].as_str().unwrap().to_string()
    };
    let nasty = [
        "limit=-1",
        "limit=1e9",
        "limit=%00",
        "page=18446744073709551615",
        "limit=18446744073709551615&page=2",
        "sort=%27%3B%20DROP%20TABLE",
        "sort=media.metadata.title%00",
        "desc=%FF",
        "filter=authors.",
        "filter=.",
        "filter=authors.%FF%FE",
        &format!("filter=authors.{}", "A".repeat(7000)),
        "include=filterdata,items,progress",
        "q=%00",
        "expanded=1&expanded=0",
        "token=x&token=y",
        "minified=1&minified=0",
    ];
    for q in nasty {
        for p in [
            format!("/api/libraries/{lib}/items?{q}"),
            format!("/api/libraries/{lib}/search?{q}"),
            format!("/api/libraries/{lib}/personalized?{q}"),
            format!("/api/libraries/{lib}?{q}"),
        ] {
            let r = c.get(&p, &h);
            assert!(
                r.status == 200 || r.status == 400 || r.status == 414,
                "{p}: {}",
                r.status
            );
        }
    }
    for id in [
        "%00",
        "%2e%2e",
        "a b",
        "'",
        "\\",
        &"z".repeat(5000),
        "undefined",
        "null",
        "%E2%80%AE",
    ] {
        for p in [
            format!("/api/items/{id}"),
            format!("/api/items/{id}/cover"),
            format!("/api/authors/{id}"),
            format!("/api/libraries/{id}/items"),
        ] {
            let r = Client::connect(s.addr()).get(&p, &h);
            assert!(matches!(r.status, 400 | 404 | 414), "{p}: {}", r.status);
        }
    }
    for body in [
        "{\"libraryItemIds\":[null,[],{},1.5,true,\"\\u0000\"]}",
        "{\"libraryItemIds\":[\"a\"],\"libraryItemIds\":5}",
        "[[[[[[[[[[[[",
    ] {
        let r = c.post("/api/items/batch/get", &h, body);
        assert!(r.status == 200 || r.status == 400, "{body}: {}", r.status);
    }
    std::fs::remove_dir_all(dir).ok();
}

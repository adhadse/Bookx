//! Every service on ONE listener: OPDS, the web page and PWA, downloads, KOSync, the annotation
//! sync and the Audiobookshelf-compatible API. They must not collide on a route, must keep their
//! logins apart, answer errors in their own style, honour `--read-only` and the shared limits, and
//! work interleaved, over one keep-alive connection, over TLS and on IPv4 and IPv6.

mod support;

use std::sync::Arc;
use std::time::Duration;

use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig};
use support::client::Target;
use support::*;

#[test]
fn every_service_answers_on_one_listener() {
    let s = Stack::start();
    let t = s.direct();
    let c = setup(&t);
    let all = exercise(&t, &c, "");
    for name in SERVICES {
        assert!(
            all.iter().any(|(n, _)| *n == name),
            "{name} was not exercised"
        );
    }
}

#[test]
fn services_work_interleaved_from_several_clients() {
    let s = Stack::start();
    let t = s.direct();
    let c = Arc::new(setup(&t));
    let mut threads = Vec::new();
    // one account may hold 4 audio transfers at once, so stay below that
    for _ in 0..3 {
        let (t, c) = (t.clone(), c.clone());
        threads.push(std::thread::spawn(move || {
            for _ in 0..3 {
                exercise(&t, &c, "");
            }
        }));
    }
    for th in threads {
        th.join().expect("a client thread failed");
    }
}

#[test]
fn one_keep_alive_connection_serves_every_service() {
    let s = Stack::start();
    let t = s.direct();
    let c = setup(&t);
    let mut conn = t.conn();
    let bearer = format!("Bearer {}", c.abs_token);
    let ko = [("x-auth-user", KO_USER), ("x-auth-key", KO_KEY)];
    let basic_h = [c.basic_header()];
    let abs_h = [("Authorization", bearer.as_str())];
    type Call<'a> = (&'a str, &'a [(&'a str, &'a str)], u16);
    let calls: Vec<Call> = vec![
        ("/opds", &basic_h, 200),
        ("/api/me", &abs_h, 200),
        ("/bookx/users/auth", &ko, 200),
        ("/download/1.epub", &basic_h, 200),
        ("/status", &[], 200),
        ("/", &basic_h, 200),
        ("/audiobookshelf/ping", &[], 200),
        ("/healthcheck", &[], 200),
        ("/app/", &basic_h, 200),
        ("/api/me", &abs_h, 200),
    ];
    for (path, h, want) in calls {
        let r = conn.request("GET", path, h, b"");
        assert_eq!(r.status, want, "{path}");
    }
    // a 404 and a 401 do not close the connection either
    assert_eq!(conn.request("GET", "/nope", &basic_h, b"").status, 404);
    assert_eq!(conn.request("GET", "/opds", &[], b"").status, 401);
    assert_eq!(conn.request("GET", "/ping", &[], b"").status, 200);
}

/// Each service answers an error in its own style.
#[test]
fn errors_come_in_the_style_of_the_service() {
    let s = Stack::start();
    let t = s.direct();
    let c = setup(&t);
    let bearer = format!("Bearer {}", c.abs_token);
    // OPDS/web: plain text 404 and a Basic challenge
    let r = t.get("/opds/nothing", &[c.basic_header()]);
    assert_eq!(r.status, 404);
    assert!(r.header("content-type").unwrap().starts_with("text/plain"));
    assert!(t.get("/zzz", &[]).header("www-authenticate").is_some());
    // KOSync: JSON message
    let r = t.get(
        "/bookx/users/auth",
        &[("x-auth-user", "x"), ("x-auth-key", "y")],
    );
    assert_eq!(r.status, 401);
    assert!(r.json()["message"].is_string());
    // ABS: no Basic challenge (it would make a browser or app prompt), bearer rules
    let r = t.get("/api/me", &[]);
    assert_eq!(r.status, 401);
    assert!(r.header("www-authenticate").is_none(), "{:?}", r.headers);
    let r = t.get("/api/nothing-here", &[("Authorization", &bearer)]);
    assert_eq!(r.status, 404);
    // an unknown ABS route without a login does not reveal that it is unknown
    assert_eq!(t.get("/api/nothing-here", &[]).status, 401);
}

#[test]
fn the_roots_of_the_services_do_not_collide() {
    let s = Stack::start();
    let t = s.direct();
    let c = setup(&t);
    let basic_h = [c.basic_header()];
    // KOSync's own names are only under /bookx, ABS's login is not KOSync's auth
    assert_eq!(t.get("/users/auth", &basic_h).status, 404);
    assert_eq!(t.get("/syncs/progress", &basic_h).status, 404);
    assert_eq!(t.get("/bookx/login", &basic_h).status, 404);
    // `/api/...` is ABS only, `/opds`, `/download` and `/cover` are not
    assert_eq!(t.get("/api/opds", &basic_h).status, 401);
    assert_eq!(t.get("/opds/api/me", &basic_h).status, 404);
    // `/status` is ABS; the KOSync health check lives under /bookx
    assert_eq!(t.get("/status", &[]).json()["app"], "audiobookshelf");
    assert_eq!(t.get("/bookx/healthcheck", &[]).json()["state"], "OK");
    assert_eq!(t.get("/healthcheck", &[]).json()["state"], "OK");
    // the page at the root is not ABS's: `/` needs Basic
    assert_eq!(t.get("/", &[]).status, 401);
}

#[test]
fn odd_paths_never_reach_the_wrong_service() {
    let s = Stack::start();
    let t = s.direct();
    let c = setup(&t);
    let basic_h = [c.basic_header()];
    let bearer = format!("Bearer {}", c.abs_token);
    let abs_h = [("Authorization", bearer.as_str())];
    // doubled slashes are the same path (a proxy that does not merge them)
    assert_eq!(t.get("//opds", &basic_h).status, 200);
    assert_eq!(t.get("/opds//new", &basic_h).status, 200);
    assert_eq!(t.get("//api//me", &abs_h).status, 200);
    assert_eq!(t.get("//status", &[]).status, 200);
    // a trailing slash
    assert_eq!(t.get("/opds/", &basic_h).status, 200);
    assert_eq!(t.get("/status/", &[]).status, 200);
    assert_eq!(t.get("/app/", &basic_h).status, 200);
    // case matters: nothing answers `/OPDS`, `/Status`, `/API/me`
    assert_eq!(t.get("/OPDS", &basic_h).status, 404);
    assert_eq!(t.get("/Status", &[]).status, 401);
    assert_eq!(t.get("/API/me", &abs_h).status, 401);
    // dot segments and encoded slashes never leave the routes (400 or 404, never a file)
    for p in [
        "/download/../../etc/passwd",
        "/download/%2e%2e%2f%2e%2e%2fetc%2fpasswd",
        "/download/..%2f1.epub",
        "/cover/%2e%2e/1",
        "/api/items/%2e%2e/me",
        "/opds/%2e%2e/%2e%2e/",
        "/bookx/%2e%2e/users/auth",
    ] {
        let r = t.get(p, &[c.basic_header(), ("Authorization", &bearer)][..1]);
        assert!(matches!(r.status, 400 | 401 | 404), "{p}: {}", r.status);
        assert!(!r.text().contains("root:"), "{p}");
    }
    // an encoded letter in a name is read as the letter (RFC 3986), but only by the service whose
    // segment it is: the Audiobookshelf and web client routes need the literal name
    assert_eq!(t.get("/%6fpds", &basic_h).status, 200);
    assert!(matches!(t.get("/%61pi/me", &abs_h).status, 401 | 404));
    assert_eq!(t.get("/%61pp/", &basic_h).status, 404);
    // a method nobody implements
    for m in ["OPTIONS", "TRACE", "DELETE"] {
        let r = t.send(m, "/opds", &basic_h, b"");
        assert!(matches!(r.status, 404 | 405), "{m}: {}", r.status);
    }
    // HEAD on every service has the headers of GET and no body
    for (p, h) in [
        ("/opds", &basic_h[..]),
        ("/download/1.epub", &basic_h[..]),
        ("/api/me", &abs_h[..]),
        ("/status", &[][..]),
        ("/healthcheck", &[][..]),
        ("/app/", &basic_h[..]),
    ] {
        let g = t.get(p, h);
        let hd = t.send("HEAD", p, h, b"");
        assert_eq!(hd.status, g.status, "HEAD {p}");
        assert!(hd.body.is_empty(), "HEAD {p}");
        assert_eq!(
            hd.header("content-type"),
            g.header("content-type"),
            "HEAD {p}"
        );
        assert_eq!(
            hd.header("content-length"),
            g.header("content-length"),
            "HEAD {p}"
        );
    }
}

/// The failed-login limit is one count per address across services, and a failed login counts once.
#[test]
fn failed_logins_are_counted_once_per_address_across_services() {
    let s = Stack::with_cfg(Opts::default(), |cfg| {
        cfg.limits.auth_max_failures = 5;
        cfg.limits.auth_window = Duration::from_secs(60);
        cfg.limits.auth_block = Duration::from_secs(30);
    });
    let t = s.direct();
    let c = setup(&t);
    // 2 wrong ABS logins, 2 wrong KOSync keys: four failures, none of them blocked yet
    for _ in 0..2 {
        let r = t.send(
            "POST",
            "/login",
            &[("Content-Type", "application/json")],
            br#"{"username":"ann","password":"wrong"}"#,
        );
        assert_eq!(r.status, 401);
        let r = t.get(
            "/bookx/users/auth",
            &[("x-auth-user", KO_USER), ("x-auth-key", "bad")],
        );
        assert_eq!(r.status, 401);
    }
    // an anonymous request for a protected page is not a failed login
    for _ in 0..5 {
        assert_eq!(t.get("/opds", &[]).status, 401);
    }
    // a valid login of any service still works with four on the clock
    assert_eq!(t.get("/opds", &[c.basic_header()]).status, 200);
    // the fifth failure (a wrong Basic password) is the last one answered with 401 ...
    let wrong = basic(USER, "nope");
    assert_eq!(t.get("/opds", &[("Authorization", &wrong)]).status, 401);
    // ... and now every service is blocked for this address, valid logins included
    assert_eq!(t.get("/opds", &[c.basic_header()]).status, 429);
    assert_eq!(
        t.get(
            "/api/me",
            &[("Authorization", &format!("Bearer {}", c.abs_token))]
        )
        .status,
        429
    );
}

/// An access token that only ran out is how an app asks for a refresh: it is not a failed login,
/// so it does not block the same address for the other services.
#[test]
fn an_expired_token_of_one_service_does_not_count_against_the_others() {
    let s = Stack::with_cfg(Opts::default(), |cfg| {
        cfg.limits.auth_max_failures = 3;
        cfg.limits.auth_block = Duration::from_secs(30);
    });
    let t = s.direct();
    let c = setup(&t);
    let bearer = format!("Bearer {}", c.abs_token);
    // one hour and a minute later the access token has run out
    s.clock
        .fetch_add(61 * 60 * 1000, std::sync::atomic::Ordering::SeqCst);
    for _ in 0..6 {
        assert_eq!(t.get("/api/me", &[("Authorization", &bearer)]).status, 401);
    }
    // not counted: the Basic login and KOSync still work from this address
    assert_eq!(t.get("/opds", &[c.basic_header()]).status, 200);
    let ko = [("x-auth-user", KO_USER), ("x-auth-key", KO_KEY)];
    assert_eq!(t.get("/bookx/users/auth", &ko).status, 200);
}

#[test]
fn read_only_is_honoured_by_every_service() {
    let s = Stack::with(Opts {
        read_only: true,
        ..Opts::default()
    });
    let t = s.direct();
    let basic_h = [("Authorization", &*basic(USER, PASS))];
    // reading works everywhere
    assert_eq!(t.get("/opds", &basic_h).status, 200);
    assert_eq!(t.get("/status", &[]).status, 200);
    assert_eq!(t.get("/bookx/info", &[]).status, 200);
    // KOSync writes, the annotation sync and the ABS progress routes are refused with 405
    let ko = [
        ("x-auth-user", KO_USER),
        ("x-auth-key", KO_KEY),
        ("Content-Type", "application/json"),
    ];
    assert_eq!(
        t.send("POST", "/bookx/users/create", &ko, b"{}").status,
        405
    );
    assert_eq!(
        t.send("PUT", "/bookx/syncs/progress", &ko, b"{}").status,
        405
    );
    assert_eq!(
        t.send("PUT", &format!("/bookx/annotations/{DOC}"), &ko, b"{}")
            .status,
        405
    );
    let r = t.send(
        "POST",
        "/login",
        &[
            ("Content-Type", "application/json"),
            ("x-return-tokens", "true"),
        ],
        br#"{"username":"ann","password":"annpw"}"#,
    );
    assert_eq!(r.status, 200, "logging in is allowed on a read-only server");
    let tok = r.json()["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    let bearer = format!("Bearer {tok}");
    let h = [
        ("Authorization", &*bearer),
        ("Content-Type", "application/json"),
    ];
    assert_eq!(
        t.send("PATCH", "/api/me/progress/li_x", &h, b"{}").status,
        405
    );
    assert_eq!(t.send("POST", "/api/session/local", &h, b"{}").status, 405);
    assert_eq!(
        t.send("DELETE", "/api/me/progress/li_x", &h, b"").status,
        405
    );
    assert_eq!(t.get("/api/me", &h[..1]).status, 200);
}

#[test]
fn services_share_the_connection_and_stream_limits() {
    let s = Stack::with_cfg(Opts::default(), |cfg| {
        cfg.limits.max_connections = 3;
        cfg.limits.max_connections_per_ip = 3;
    });
    let t = s.direct();
    let mut held: Vec<_> = (0..3).map(|_| t.conn()).collect();
    for c in &mut held {
        assert_eq!(c.request("GET", "/status", &[], b"").status, 200);
    }
    // the fourth connection, whatever it wants, is told to come back later
    let mut extra = t.conn();
    extra.send_request("GET", "/opds", &[], b"");
    // (closed before an answer is also a refusal)
    if let Ok(r) = extra.read_reply(false) {
        assert_eq!(r.status, 503);
    }
    drop(held);
}

#[test]
fn a_body_over_the_limit_is_refused_by_every_service() {
    let s = Stack::start();
    let t = s.direct();
    let big = vec![b'a'; 1024 * 1024 + 1];
    for p in [
        "/bookx/users/create",
        "/login",
        "/api/session/local",
        "/bookx/syncs/progress",
    ] {
        let r = t.send("POST", p, &[], &big);
        assert_eq!(r.status, 413, "{p}");
    }
}

#[test]
fn tls_on_the_same_listener_serves_every_service() {
    let dir = std::env::temp_dir().join(format!("bookx-net-tls-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    std::fs::write(dir.join("c.pem"), cert.cert.pem()).unwrap();
    std::fs::write(dir.join("k.pem"), cert.signing_key.serialize_pem()).unwrap();
    let tls = bookx_serve::net::tls_config(&dir.join("c.pem"), &dir.join("k.pem")).unwrap();
    let s = Stack::with(Opts {
        tls: Some(tls),
        ..Opts::default()
    });
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let client = Arc::new(
        rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth(),
    );
    let t = Target::tls(s.addr(), "localhost", "", client, "localhost");
    let c = setup(&t);
    exercise(&t, &c, "");
    // a plain-HTTP request to the TLS port gets no HTTP answer
    let plain = Target::plain(s.addr(), "localhost", "");
    let mut conn = plain.conn();
    conn.send_request("GET", "/status", &[], b"");
    assert!(conn.read_reply(false).map_or(true, |r| r.status != 200));
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn ipv4_and_ipv6_binds_each_serve_every_service() {
    for bind in ["127.0.0.1", "::1"] {
        if bind == "::1" && !ipv6_works() {
            eprintln!("no IPv6 loopback here, skipped");
            continue;
        }
        let s = Stack::with(Opts {
            bind: Some(bind.into()),
            ..Opts::default()
        });
        let host = if bind == "::1" { "[::1]" } else { "127.0.0.1" };
        let t = Target::plain(s.addr(), host, "");
        let c = setup(&t);
        exercise(&t, &c, "");
    }
}

#[test]
fn two_listeners_on_one_address_use_different_ports() {
    let a = Stack::start();
    let b = Stack::start();
    assert_ne!(a.addr().port(), b.addr().port());
    assert_eq!(a.addr().ip(), b.addr().ip());
    // a third server asking for a port in use fails with a message that names it
    let port = a.addr().port();
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.port = port;
    let err = Server::start(cfg).err().expect("port in use").to_string();
    assert!(err.contains(&port.to_string()), "{err}");
}

#[test]
fn dual_stack_wildcard_serves_both_families() {
    // `::` accepts IPv4 too where the kernel allows it (Linux default); skip where there is no IPv6
    if !ipv6_works() {
        eprintln!("no IPv6 loopback here, skipped");
        return;
    }
    let s = Stack::with(Opts {
        bind: Some("::".into()),
        ..Opts::default()
    });
    let port = s.addr().port();
    let v6 = Target::plain(format!("[::1]:{port}").parse().unwrap(), "[::1]", "");
    let c = setup(&v6);
    exercise(&v6, &c, "");
    let v4 = Target::plain(
        format!("127.0.0.1:{port}").parse().unwrap(),
        "127.0.0.1",
        "",
    );
    if std::net::TcpStream::connect_timeout(&v4.addr, Duration::from_secs(1)).is_ok() {
        assert_eq!(v4.get("/status", &[]).status, 200);
    }
}

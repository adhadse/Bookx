//! Every service behind an in-process reverse proxy (see `tests/support/proxy.rs`): published at the
//! root and under `/bookx`, with the prefix stripped or kept, over HTTP and HTTPS, with one proxy
//! and with two chained. The public name, scheme and prefix may appear in answers only when the
//! proxy is trusted; nothing internal (address, port, folder) may appear ever.

mod support;

use std::sync::Arc;
use std::time::Duration;

use support::client::{Reply, Target};
use support::proxy::{HostMode, Proxy, ProxyConfig};
use support::*;

const MOUNT: &str = "/books";

#[derive(Clone, Copy)]
struct Spec {
    /// Where the (outer) proxy publishes the services: `""` or `/bookx`.
    mount: &'static str,
    /// The proxy removes the mount before forwarding.
    strip: bool,
    /// The proxy says `X-Forwarded-Prefix`.
    xfp: bool,
    /// Bookx is told the prefix (`--public-prefix`).
    static_prefix: bool,
    /// The proxy ends TLS (the backend is plain HTTP and sees `X-Forwarded-Proto: https`).
    tls: bool,
    /// The proxy sends the backend's own `ip:port` as `Host` (nginx default).
    host_upstream: bool,
    /// A second proxy sits between the first and Bookx.
    chain: bool,
    /// Bookx lists the proxy's address as trusted.
    trusted: bool,
}

impl Spec {
    const fn new() -> Spec {
        Spec {
            mount: "",
            strip: false,
            xfp: false,
            static_prefix: false,
            tls: false,
            host_upstream: false,
            chain: false,
            trusted: true,
        }
    }
    const fn mounted(mut self) -> Spec {
        self.mount = MOUNT;
        self.strip = true;
        self
    }
}

struct Topo {
    stack: Stack,
    proxies: Vec<Proxy>,
    client: Target,
    /// The prefix the links in the answers must start with.
    shown: String,
}

fn build(spec: Spec) -> Topo {
    let stack = Stack::with(Opts {
        public_prefix: if spec.static_prefix {
            spec.mount.into()
        } else {
            String::new()
        },
        trusted_proxies: if spec.trusted {
            "127.0.0.1, ::1".into()
        } else {
            String::new()
        },
        allowed_hosts: vec![PUBLIC_HOST.into()],
        ..Opts::default()
    });
    let mut proxies = Vec::new();
    let mut upstream = stack.addr();
    if spec.chain {
        // an internal proxy at the root that passes everything on (and appends to X-Forwarded-For)
        let mut inner = ProxyConfig::new(upstream);
        inner.host = HostMode::Upstream;
        let p = Proxy::start(inner);
        upstream = p.addr();
        proxies.push(p);
    }
    let (server_tls, client_tls) = tls_pair(&[PUBLIC_HOST, "localhost"]);
    let mut cfg = ProxyConfig::new(upstream);
    cfg.mount = spec.mount.into();
    cfg.strip_mount = spec.strip;
    cfg.forwarded_prefix = spec.xfp;
    if spec.host_upstream {
        cfg.host = HostMode::Upstream;
    }
    if spec.tls {
        cfg = cfg.https(server_tls);
    } else {
        cfg.proto = Some("http".into());
    }
    let outer = Proxy::start(cfg);
    let client = if spec.tls {
        Target::tls(
            outer.addr(),
            PUBLIC_HOST,
            spec.mount,
            client_tls,
            PUBLIC_HOST,
        )
    } else {
        Target::plain(outer.addr(), PUBLIC_HOST, spec.mount)
    };
    proxies.push(outer);
    // the prefix Bookx can know: configured, or told by a trusted proxy, or (kept) in the path
    let knows = spec.static_prefix || (spec.xfp && spec.trusted);
    let shown = if knows {
        spec.mount.to_string()
    } else {
        String::new()
    };
    Topo {
        stack,
        proxies,
        client,
        shown,
    }
}

/// Nothing of the inside appears in anything the client sees.
fn assert_no_leaks(topo: &Topo, replies: &[(&str, Reply)]) {
    let mut bad = vec![
        topo.stack.addr().to_string(),
        topo.stack.addr().port().to_string(),
        "bookx-net-".to_string(),
        topo.stack.dir.display().to_string(),
        "127.0.0.1".to_string(),
    ];
    for p in &topo.proxies[..topo.proxies.len() - 1] {
        bad.push(p.addr().to_string());
    }
    for (svc, r) in replies {
        let all = r.everything();
        for b in &bad {
            // the port number alone can appear in unrelated numbers, so only look at addresses
            if b.len() <= 5 {
                continue;
            }
            assert!(!all.contains(b.as_str()), "{svc}: leaks {b:?}\n{all}");
        }
        assert!(r.header("server").is_none_or(|s| !s.contains("127.0.0.1")));
    }
}

fn run(spec: Spec) -> Topo {
    let topo = build(spec);
    let creds = setup(&topo.client);
    let replies = exercise(&topo.client, &creds, &topo.shown);
    assert_no_leaks(&topo, &replies);
    let seen = topo.proxies.last().unwrap().seen();
    assert!(!seen.is_empty());
    // what the proxy told the backend
    let outer = topo.proxies.last().unwrap();
    let inner = &topo.proxies[0];
    for s in inner.seen() {
        if spec.tls {
            assert_eq!(s.header("x-forwarded-proto"), Some("https"), "{}", s.target);
        }
        assert_eq!(
            s.header("x-forwarded-host"),
            Some(PUBLIC_HOST),
            "{}",
            s.target
        );
        assert!(s.header("x-forwarded-for").unwrap().contains("127.0.0.1"));
        if spec.xfp && !spec.mount.is_empty() {
            assert_eq!(s.header("x-forwarded-prefix"), Some(MOUNT));
        }
        if spec.strip {
            assert!(!s.target.starts_with(MOUNT), "{}", s.target);
        }
    }
    let _ = outer;
    topo
}

macro_rules! topology {
    ($name:ident, $spec:expr) => {
        #[test]
        fn $name() {
            run($spec);
        }
    };
}

topology!(at_the_root_over_http, Spec::new());
topology!(
    at_the_root_over_https,
    Spec {
        tls: true,
        ..Spec::new()
    }
);
topology!(
    root_with_the_backend_host_name,
    Spec {
        host_upstream: true,
        ..Spec::new()
    }
);
topology!(
    subpath_stripped_with_forwarded_prefix,
    Spec {
        xfp: true,
        ..Spec::new().mounted()
    }
);
topology!(
    subpath_stripped_with_static_prefix,
    Spec {
        static_prefix: true,
        ..Spec::new().mounted()
    }
);
topology!(
    subpath_kept_with_static_prefix,
    Spec {
        static_prefix: true,
        strip: false,
        ..Spec::new().mounted()
    }
);
topology!(
    subpath_kept_with_forwarded_prefix,
    Spec {
        xfp: true,
        strip: false,
        ..Spec::new().mounted()
    }
);
topology!(
    subpath_over_https_with_forwarded_prefix,
    Spec {
        xfp: true,
        tls: true,
        ..Spec::new().mounted()
    }
);
topology!(
    subpath_over_https_nginx_style_host,
    Spec {
        xfp: true,
        tls: true,
        host_upstream: true,
        ..Spec::new().mounted()
    }
);
topology!(
    two_proxies_at_the_root,
    Spec {
        chain: true,
        tls: true,
        ..Spec::new()
    }
);
topology!(
    two_proxies_under_a_subpath,
    Spec {
        chain: true,
        tls: true,
        xfp: true,
        ..Spec::new().mounted()
    }
);
topology!(
    two_proxies_under_a_subpath_with_static_prefix,
    Spec {
        chain: true,
        static_prefix: true,
        ..Spec::new().mounted()
    }
);

/// A proxy that is not listed as trusted: every service still works, the links are the ones
/// Bookx can know without help (no prefix), and nothing a proxy says is believed.
#[test]
fn an_untrusted_proxy_is_not_believed() {
    let spec = Spec {
        xfp: true,
        trusted: false,
        tls: true,
        ..Spec::new().mounted()
    };
    let topo = build(spec);
    let creds = setup(&topo.client);
    let replies = exercise(&topo.client, &creds, "");
    assert_no_leaks(&topo, &replies);
    // the backend was told the prefix and ignored it
    assert_eq!(
        topo.proxies[0].last().header("x-forwarded-prefix"),
        Some(MOUNT)
    );
}

/// Stripped, no prefix known to Bookx: the page works but its links miss the prefix. That is the
/// "configure `X-Forwarded-Prefix` or `--public-prefix`" row of the troubleshooting table.
#[test]
fn a_stripped_prefix_nobody_told_bookx_gives_root_links() {
    let topo = build(Spec::new().mounted());
    let creds = setup(&topo.client);
    let r = topo.client.get("/", &[creds.basic_header()]);
    assert_eq!(r.status, 200);
    assert!(
        r.text().contains("href=\"/download/1.epub\""),
        "{}",
        r.text()
    );
}

/// Kept prefix and Bookx not told: the path does not exist.
#[test]
fn a_kept_prefix_nobody_told_bookx_is_a_404() {
    let topo = build(Spec {
        strip: false,
        ..Spec::new().mounted()
    });
    let r = topo
        .client
        .get("/opds", &[("Authorization", &basic(USER, PASS))]);
    assert_eq!(r.status, 404);
}

// ------------------------------------------------------------------------ forged headers

/// Whatever a client puts in `X-Forwarded-*` reaches Bookx through a proxy that passes unknown
/// headers (nginx without `proxy_set_header` for them). From an untrusted peer it is dropped.
#[test]
fn forged_forwarding_headers_from_an_untrusted_peer_change_nothing() {
    let topo = build(Spec {
        trusted: false,
        ..Spec::new()
    });
    let creds = setup(&topo.client);
    let forged = [
        ("X-Forwarded-Prefix", "/evil"),
        ("X-Forwarded-Host", "evil.example.net"),
        ("X-Forwarded-Proto", "https"),
        ("Forwarded", "for=6.6.6.6;host=evil.example.net;proto=https"),
        c_basic(&creds),
    ];
    let r = topo.client.get("/", &forged);
    assert_eq!(r.status, 200, "{}", r.text());
    assert!(!r.text().contains("/evil"), "{}", r.text());
    assert!(r.text().contains("href=\"/download/1.epub\""));
    let r = topo.client.get("/opds", &forged);
    assert!(!r.text().contains("/evil"));
    let r = topo.client.get("/app/sw.js", &forged);
    assert_eq!(r.header("service-worker-allowed"), Some("/"));
}

fn c_basic(c: &Creds) -> (&'static str, &'static str) {
    // leaked on purpose for the lifetime of the test process: tiny
    ("Authorization", Box::leak(c.basic.clone().into_boxed_str()))
}

/// Through a trusted proxy the prefix may be chosen by the client only within what is a plain path
/// and not a name a service owns.
#[test]
fn a_forged_prefix_through_a_trusted_proxy_is_only_ever_a_plain_path() {
    let topo = build(Spec::new());
    let creds = setup(&topo.client);
    for bad in [
        "//evil.example.net",
        "/books/",
        "http://evil.example.net",
        "/a b",
        "/x?y=1",
        "/..",
        "/a/../b",
        "/api",
        "/opds",
        "/audiobookshelf",
        "/a\"><script>",
        "/x, /y",
    ] {
        let r = topo
            .client
            .get("/", &[creds.basic_header(), ("X-Forwarded-Prefix", bad)]);
        assert_eq!(r.status, 200, "{bad}");
        let t = r.text();
        assert!(t.contains("href=\"/download/1.epub\""), "{bad}: {t}");
        assert!(!t.contains("evil") && !t.contains("<script>"), "{bad}: {t}");
    }
    // a plain path is used, and escaped where it lands in a page
    let r = topo.client.get(
        "/",
        &[creds.basic_header(), ("X-Forwarded-Prefix", "/books")],
    );
    assert!(r.text().contains("href=\"/books/download/1.epub\""));
}

#[test]
fn a_forged_forwarded_host_through_a_trusted_proxy_is_checked_like_host() {
    // a proxy that does not set X-Forwarded-Host itself passes on what the client sent
    let stack = Stack::with(Opts {
        trusted_proxies: "127.0.0.1".into(),
        allowed_hosts: vec![PUBLIC_HOST.into()],
        ..Opts::default()
    });
    let mut cfg = ProxyConfig::new(stack.addr());
    cfg.forwarded_host = false;
    let p = Proxy::start(cfg);
    let topo = Topo {
        client: Target::plain(p.addr(), PUBLIC_HOST, ""),
        stack,
        proxies: vec![p],
        shown: String::new(),
    };
    let creds = setup(&topo.client);
    let r = topo.client.get(
        "/",
        &[
            creds.basic_header(),
            ("X-Forwarded-Host", "evil.example.net"),
        ],
    );
    assert_eq!(r.status, 403, "{}", r.text());
    let r = topo.client.get(
        "/",
        &[creds.basic_header(), ("X-Forwarded-Host", PUBLIC_HOST)],
    );
    assert_eq!(r.status, 200);
}

// ------------------------------------------------------------------------ host and origin

#[test]
fn allow_host_accepts_the_public_name_and_refuses_others() {
    // Host is passed on as the client sent it
    let stack = Stack::with(Opts {
        allowed_hosts: vec![PUBLIC_HOST.into()],
        ..Opts::default()
    });
    let p = Proxy::start(ProxyConfig::new(stack.addr()));
    let ok = Target::plain(p.addr(), PUBLIC_HOST, "");
    assert_eq!(ok.get("/status", &[]).status, 200);
    let other = Target::plain(p.addr(), "other.example.org", "");
    let r = other.get("/status", &[]);
    assert_eq!(r.status, 403);
    assert!(r.text().contains("Host not allowed"));
    // without --allow-host the public name is refused when the proxy passes it on
    let stack2 = Stack::start();
    let p2 = Proxy::start(ProxyConfig::new(stack2.addr()));
    assert_eq!(
        Target::plain(p2.addr(), PUBLIC_HOST, "")
            .get("/status", &[])
            .status,
        403
    );
    // ... and accepted when the proxy sends the backend's own address (nginx default)
    let mut cfg = ProxyConfig::new(stack2.addr());
    cfg.host = HostMode::Upstream;
    cfg.forwarded_host = false;
    let p3 = Proxy::start(cfg);
    assert_eq!(
        Target::plain(p3.addr(), PUBLIC_HOST, "")
            .get("/status", &[])
            .status,
        200
    );
}

/// A browser's PUT/POST to the web client carries `Origin: https://public-name`; behind a proxy
/// that rewrites `Host`, the trusted `X-Forwarded-Host` is what it is compared with.
#[test]
fn origin_of_the_page_is_compared_with_the_public_host() {
    let origin = ("Origin", "https://bookx.lan");
    for (trusted, want) in [(true, 200u16), (false, 403)] {
        let stack = Stack::with(Opts {
            trusted_proxies: if trusted {
                "127.0.0.1".into()
            } else {
                String::new()
            },
            ..Opts::default()
        });
        let mut cfg = ProxyConfig::new(stack.addr());
        cfg.host = HostMode::Upstream;
        let p = Proxy::start(cfg);
        let t = Target::plain(p.addr(), "bookx.lan", "");
        let r = t.get("/status", &[origin]);
        assert_eq!(r.status, want, "trusted={trusted}: {}", r.text());
    }
    // an Origin that is not the public name is refused either way
    let stack = Stack::with(Opts {
        trusted_proxies: "127.0.0.1".into(),
        ..Opts::default()
    });
    let mut cfg = ProxyConfig::new(stack.addr());
    cfg.host = HostMode::Upstream;
    let p = Proxy::start(cfg);
    let t = Target::plain(p.addr(), "bookx.lan", "");
    assert_eq!(
        t.get("/status", &[("Origin", "https://evil.example.net")])
            .status,
        403
    );
}

// ------------------------------------------------------------------------ paths and escapes

#[test]
fn dot_segments_and_encoded_slashes_cannot_escape_through_the_proxy() {
    let topo = build(Spec {
        xfp: true,
        ..Spec::new().mounted()
    });
    let creds = setup(&topo.client);
    let basic_h = [creds.basic_header()];
    let t = &topo.client;
    // above the mount: the proxy has no such location
    let outside = Target::plain(t.addr, PUBLIC_HOST, "");
    assert_eq!(
        outside.get("/status", &[]).status,
        404,
        "nothing outside the mount"
    );
    assert_eq!(outside.get("/books/../status", &[]).status, 404);
    assert_eq!(outside.get("/books/%2e%2e/status", &[]).status, 404);
    // inside: dots never reach Bookx unresolved, encoded slashes stay encoded and are refused
    for p in [
        "/download/..%2f..%2f..%2fetc%2fpasswd",
        "/download/%2e%2e%2fetc%2fpasswd",
        "/cover/..%5c..%5c1",
        "/api/items/..%2fme",
        "/books/..%2fusers/auth",
    ] {
        let r = t.get(p, &basic_h);
        assert!(matches!(r.status, 400 | 401 | 404), "{p}: {}", r.status);
        assert!(!r.text().contains("root:"));
    }
    for s in topo.proxies.last().unwrap().seen() {
        assert!(
            !s.target.contains("/../") && !s.target.ends_with("/.."),
            "{}",
            s.target
        );
    }
    // `//` in the middle is merged by the proxy and tolerated by Bookx
    assert_eq!(t.get("//opds", &basic_h).status, 200);
    assert_eq!(t.get("/opds//new", &basic_h).status, 200);
}

#[test]
fn credentials_pass_through_and_are_not_logged_in_answers() {
    let topo = build(Spec {
        tls: true,
        xfp: true,
        ..Spec::new().mounted()
    });
    let creds = setup(&topo.client);
    let r = topo.client.get("/opds", &[creds.basic_header()]);
    assert_eq!(r.status, 200);
    let seen = topo.proxies[0].last();
    assert_eq!(seen.header("authorization"), Some(&*creds.basic));
    // no answer echoes the password or the Authorization header it came with
    for (svc, r) in exercise(&topo.client, &creds, &topo.shown) {
        let t = r.everything();
        assert!(
            !t.contains(PASS) && !t.contains(&creds.basic) && !t.contains(KO_KEY),
            "{svc}"
        );
    }
}

// ------------------------------------------------------------------------ behaviour

#[test]
fn one_connection_through_the_proxy_serves_every_service() {
    let topo = build(Spec {
        xfp: true,
        tls: true,
        ..Spec::new().mounted()
    });
    let c = setup(&topo.client);
    let bearer = format!("Bearer {}", c.abs_token);
    let ko = [("x-auth-user", KO_USER), ("x-auth-key", KO_KEY)];
    let mut conn = topo.client.conn();
    for round in 0..3 {
        assert_eq!(
            conn.request("GET", "/opds", &[c.basic_header()], b"")
                .status,
            200,
            "{round}"
        );
        assert_eq!(
            conn.request("GET", "/api/me", &[("Authorization", &bearer)], b"")
                .status,
            200
        );
        assert_eq!(
            conn.request("GET", "/bookx/users/auth", &ko, b"").status,
            200
        );
        assert_eq!(
            conn.request("GET", "/download/1.epub", &[c.basic_header()], b"")
                .body
                .len(),
            EPUB_BYTES
        );
        assert_eq!(conn.request("GET", "/status", &[], b"").status, 200);
    }
}

#[test]
fn services_work_interleaved_through_the_proxy() {
    let topo = build(Spec {
        xfp: true,
        ..Spec::new().mounted()
    });
    let c = Arc::new(setup(&topo.client));
    let mut threads = Vec::new();
    for _ in 0..3 {
        let (t, c, shown) = (topo.client.clone(), c.clone(), topo.shown.clone());
        threads.push(std::thread::spawn(move || {
            for _ in 0..3 {
                exercise(&t, &c, &shown);
            }
        }));
    }
    for th in threads {
        th.join().expect("a client thread failed");
    }
}

#[test]
fn read_only_and_limits_hold_behind_the_proxy() {
    let stack = Stack::with(Opts {
        read_only: true,
        trusted_proxies: "127.0.0.1".into(),
        allowed_hosts: vec![PUBLIC_HOST.into()],
        ..Opts::default()
    });
    let p = Proxy::start(ProxyConfig::new(stack.addr()).under(MOUNT));
    let t = Target::plain(p.addr(), PUBLIC_HOST, MOUNT);
    let ko = [("x-auth-user", KO_USER), ("x-auth-key", KO_KEY)];
    assert_eq!(
        t.send("PUT", "/bookx/syncs/progress", &ko, b"{}").status,
        405
    );
    assert_eq!(
        t.send(
            "POST",
            "/login",
            &[],
            br#"{"username":"ann","password":"annpw"}"#
        )
        .status,
        200
    );
    // Bookx's own body limit (1 MiB) answers 413 through the proxy
    let big = vec![b'a'; 1024 * 1024 + 1];
    assert_eq!(t.send("POST", "/bookx/users/create", &[], &big).status, 413);
}

/// The failed-login throttle counts the client behind a trusted proxy, not the proxy: one person's
/// wrong passwords do not block the others. Behind an untrusted proxy everybody is the proxy.
#[test]
fn the_throttle_counts_the_client_behind_a_trusted_proxy() {
    for (trusted, other_gets) in [(true, 200u16), (false, 429)] {
        let stack = Stack::with_cfg(
            Opts {
                trusted_proxies: if trusted {
                    "127.0.0.1".into()
                } else {
                    String::new()
                },
                allowed_hosts: vec![PUBLIC_HOST.into()],
                ..Opts::default()
            },
            |cfg| {
                cfg.limits.auth_max_failures = 3;
                cfg.limits.auth_block = Duration::from_secs(30);
            },
        );
        let p = Proxy::start(ProxyConfig::new(stack.addr()));
        let t = Target::plain(p.addr(), PUBLIC_HOST, "");
        let wrong = basic(USER, "wrong");
        let right = basic(USER, PASS);
        // the first proxy of a chain sees the real client and puts its address into the header
        let attacker = [
            ("Authorization", wrong.as_str()),
            ("X-Forwarded-For", "203.0.113.9"),
        ];
        for _ in 0..3 {
            assert_eq!(t.get("/opds", &attacker).status, 401);
        }
        assert_eq!(t.get("/opds", &attacker).status, 429, "trusted={trusted}");
        let other = [
            ("Authorization", right.as_str()),
            ("X-Forwarded-For", "203.0.113.10"),
        ];
        assert_eq!(
            t.get("/opds", &other).status,
            other_gets,
            "trusted={trusted}"
        );
    }
}

/// Everybody behind a proxy has the proxy's address: the per-address connection limit would be
/// the limit of the whole public. A trusted proxy is bounded by the total only.
#[test]
fn a_trusted_proxy_is_not_held_to_the_per_address_connection_limit() {
    for (trusted, want_last) in [(true, 200u16), (false, 503)] {
        let stack = Stack::with_cfg(
            Opts {
                trusted_proxies: if trusted {
                    "127.0.0.1".into()
                } else {
                    String::new()
                },
                ..Opts::default()
            },
            |cfg| {
                cfg.limits.max_connections = 128;
                cfg.limits.max_connections_per_ip = 8;
            },
        );
        let p = Proxy::start(ProxyConfig::new(stack.addr()));
        let t = Target::plain(p.addr(), PUBLIC_HOST, "");
        // twelve clients holding a connection open each (the proxy opens one to Bookx per client)
        let mut held = Vec::new();
        let mut last = 0;
        for _ in 0..12 {
            let mut c = t.conn();
            c.send_request("GET", "/status", &[("Host", "localhost")], b"");
            last = c.read_reply(false).map_or(0, |r| r.status);
            held.push(c);
        }
        assert_eq!(last, want_last, "trusted={trusted}");
    }
}

// ------------------------------------------------------------------------ the proxy harness

/// Upgrade (WebSocket) pass-through of the harness itself, against a tiny echo server.
#[test]
fn the_proxy_relays_an_upgraded_connection_both_ways() {
    let addr = echo_upgrade_server();
    let p = Proxy::start(ProxyConfig::new(addr).under(MOUNT));
    let t = Target::plain(p.addr(), PUBLIC_HOST, MOUNT);
    assert_eq!(
        upgrade_echo(&t, "/socket.io/?EIO=4&transport=websocket"),
        "hello through the proxy"
    );
    assert_eq!(p.last().target, "/socket.io/?EIO=4&transport=websocket");
}

/// The Audiobookshelf Socket.IO endpoint of the library server through a proxy: the upgrade must
/// reach Bookx unchanged and be answered `101` with the accept key.
fn upgrade_status(topo: &Topo, path: &str) -> (u16, Option<String>) {
    let mut c = topo.client.conn();
    c.send_request(
        "GET",
        path,
        &[
            ("Connection", "Upgrade"),
            ("Upgrade", "websocket"),
            ("Sec-WebSocket-Version", "13"),
            ("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ=="),
        ],
        b"",
    );
    let r = c.read_reply(true).expect("an answer");
    (r.status, r.header("sec-websocket-accept").map(String::from))
}

/// The Audiobookshelf Socket.IO endpoint of the library server through a proxy: the upgrade must
/// reach Bookx unchanged and be answered `101` with the accept key, whichever way the prefix is
/// told (the proxy strips it and says so, the proxy keeps it and Bookx is told) and with TLS ended
/// at the proxy.
#[test]
fn the_socketio_endpoint_upgrades_through_a_proxy() {
    let cases = [
        (
            "stripped, X-Forwarded-Prefix",
            Spec {
                xfp: true,
                ..Spec::new().mounted()
            },
        ),
        (
            "kept in the path, --public-prefix",
            Spec {
                mount: MOUNT,
                static_prefix: true,
                ..Spec::new()
            },
        ),
        ("no prefix at all", Spec::new()),
        (
            "TLS ended at the proxy",
            Spec {
                tls: true,
                xfp: true,
                ..Spec::new().mounted()
            },
        ),
        (
            "two proxies",
            Spec {
                chain: true,
                xfp: true,
                ..Spec::new().mounted()
            },
        ),
    ];
    for (what, spec) in cases {
        let topo = build(spec);
        let (st, accept) = upgrade_status(&topo, "/socket.io/?EIO=4&transport=websocket");
        assert_eq!(st, 101, "{what}");
        assert_eq!(
            accept.as_deref(),
            Some("s3pPLMBiTxaQ9kYGzzhZRbK+xOo="),
            "{what}"
        );
    }
}

/// The long-polling transport (the Python client starts with it) through the same proxies: the open
/// packet comes back and a request of another kind of path is not taken for the socket.
#[test]
fn the_socketio_polling_transport_works_through_a_proxy_and_other_paths_are_not_the_socket() {
    for (what, spec) in [
        (
            "stripped",
            Spec {
                xfp: true,
                ..Spec::new().mounted()
            },
        ),
        (
            "kept, --public-prefix",
            Spec {
                mount: MOUNT,
                static_prefix: true,
                ..Spec::new()
            },
        ),
        (
            "TLS at the proxy",
            Spec {
                tls: true,
                xfp: true,
                ..Spec::new().mounted()
            },
        ),
    ] {
        let topo = build(spec);
        let r = topo.client.get("/socket.io/?EIO=4&transport=polling", &[]);
        assert_eq!(r.status, 200, "{what}");
        assert!(String::from_utf8_lossy(&r.body).starts_with("0{"), "{what}");
        // another path with the upgrade headers is a plain 404 of the library server, not a socket
        let (st, _) = upgrade_status(&topo, "/not-the-socket?EIO=4&transport=websocket");
        assert_eq!(st, 404, "{what}");
    }
}

#[test]
fn the_proxy_times_out_a_silent_backend_and_limits_bodies() {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        // accept and say nothing
        let _held: Vec<_> = l.incoming().take(2).flatten().collect();
        std::thread::sleep(Duration::from_secs(3));
    });
    let mut cfg = ProxyConfig::new(addr);
    cfg.upstream_timeout = Duration::from_millis(300);
    cfg.max_body = Some(10);
    let p = Proxy::start(cfg);
    let t = Target::plain(p.addr(), PUBLIC_HOST, "");
    assert_eq!(t.get("/status", &[]).status, 504);
    assert_eq!(t.send("POST", "/login", &[], &[b'a'; 11]).status, 413);
}

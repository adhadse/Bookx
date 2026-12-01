//! Shared pieces of the network tests: a server with every service switched on, an in-process
//! reverse proxy, a small client, and one function that drives every service and checks what it
//! answers (so the same assertions run directly, behind a proxy, under a prefix, over TLS).
#![allow(dead_code, clippy::type_complexity)]

pub mod client;
pub mod proxy;

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use base64::Engine;
use bookx_core::contracts::AudioCatalogue;
use bookx_core::library::Book;
use bookx_core::opf::Metadata;
use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::annotation_sync::AnnotationSync;
use bookx_serve::kosync::{KoSync, MemoryStore};
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle, User};
use chrono::Utc;
use client::{Reply, Target};

#[path = "../common/audio.rs"]
pub mod audio;

pub const USER: &str = "reader";
pub const PASS: &str = "s3cret";
pub const ABS_USER: &str = "ann";
pub const ABS_PASS: &str = "annpw";
pub const KO_USER: &str = "kouser";
pub const KO_KEY: &str = "0123456789abcdef0123456789abcdef";
pub const DOC: &str = "fedcba9876543210fedcba9876543210";
pub const EPUB_BYTES: usize = 5000;
pub const PUBLIC_HOST: &str = "books.example.com";

pub fn basic(u: &str, p: &str) -> String {
    format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode(format!("{u}:{p}"))
    )
}

pub fn book(id: u64, title: &str, file: &str, cover: Option<&str>) -> Book {
    Book {
        id,
        file: file.into(),
        cover: cover.map(Into::into),
        meta: Metadata {
            title: title.into(),
            authors: vec!["Ann Author".into()],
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

pub fn epub_byte(k: usize) -> u8 {
    (k % 251) as u8
}

/// Options of a [`Stack`].
#[derive(Default)]
pub struct Opts {
    pub public_prefix: String,
    pub trusted_proxies: String,
    pub allowed_hosts: Vec<String>,
    pub read_only: bool,
    pub no_abs: bool,
    pub tls: Option<Arc<rustls::ServerConfig>>,
    pub bind: Option<String>,
    /// Size of the extra sparse book `3.epub` (0 = none).
    pub big: u64,
}

/// A server with OPDS, web, the PWA, KOSync, annotations and the Audiobookshelf API all on.
pub struct Stack {
    pub server: ServerHandle,
    pub dir: PathBuf,
    pub clock: Arc<AtomicI64>,
}

impl Stack {
    pub fn start() -> Stack {
        Stack::with(Opts::default())
    }

    pub fn with(o: Opts) -> Stack {
        Stack::with_cfg(o, |_| {})
    }

    pub fn with_cfg(o: Opts, tweak: impl FnOnce(&mut ServerConfig)) -> Stack {
        let tmp = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let dir = tmp.join(format!("bookx-net-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let epub: Vec<u8> = (0..EPUB_BYTES).map(epub_byte).collect();
        std::fs::write(dir.join("1.epub"), &epub).unwrap();
        std::fs::write(dir.join("1.png"), audio::PNG).unwrap();
        std::fs::write(dir.join("2.epub"), b"second").unwrap();
        let mut books = vec![
            book(1, "Dune", "1.epub", Some("1.png")),
            book(2, "Emma", "2.epub", None),
        ];
        if o.big > 0 {
            std::fs::File::create(dir.join("3.epub"))
                .unwrap()
                .set_len(o.big)
                .unwrap();
            books.push(book(3, "Big", "3.epub", None));
        }
        let snap = LibrarySnapshot {
            root: dir.clone(),
            books,
        };
        let audio_item = audio::real_item(&dir, 10, "Alpha Audio", &["Audiobook"], &[3000, 4000]);
        let cat: Arc<AudioCatalogue> = audio::catalogue(&dir, vec![audio_item]);
        let clock = Arc::new(AtomicI64::new(1_800_000_000_000));
        let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"net-secret".to_vec());
        abs.audio = Some(Arc::new(move || cat.clone()));
        abs.listen = Some(Arc::new(MemoryListen::new()));
        let c = clock.clone();
        abs.clock = Arc::new(move || c.load(Ordering::SeqCst));
        let mut cfg = ServerConfig::new(Arc::new(move || snap.clone()));
        if let Some(b) = &o.bind {
            cfg.bind = b.clone();
        }
        cfg.users = vec![User {
            name: USER.into(),
            password: PASS.into(),
        }];
        cfg.accounts = vec![Account::new(ABS_USER, ABS_PASS, &[])];
        cfg.kosync = Some(Arc::new(KoSync::new(Box::new(MemoryStore::new()), true)));
        cfg.annotations = Some(Arc::new(AnnotationSync::memory()));
        if !o.no_abs {
            cfg.abs = Some(Arc::new(abs));
        }
        cfg.threads = 6;
        cfg.read_only = o.read_only;
        cfg.public_prefix = o.public_prefix.clone();
        cfg.allowed_hosts.extend(o.allowed_hosts.iter().cloned());
        cfg.limits.trusted_proxies =
            bookx_serve::net::parse_proxy_list(&o.trusted_proxies).expect("proxy list");
        cfg.limits.auth_max_failures = 0;
        cfg.tls = o.tls.clone();
        tweak(&mut cfg);
        Stack {
            server: Server::start(cfg).expect("server starts"),
            dir,
            clock,
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.server.addr()
    }

    pub fn direct(&self) -> Target {
        Target::plain(self.addr(), "localhost", "")
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

/// Self-signed certificate for `names`: the proxy's server config and a client trusting it.
pub fn tls_pair(names: &[&str]) -> (Arc<rustls::ServerConfig>, Arc<rustls::ClientConfig>) {
    let cert = rcgen::generate_simple_self_signed(
        names.iter().map(|s| s.to_string()).collect::<Vec<String>>(),
    )
    .unwrap();
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let key = rustls::pki_types::PrivateKeyDer::try_from(cert.signing_key.serialize_der()).unwrap();
    let mut server = rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![cert.cert.der().clone()], key)
        .unwrap();
    server.alpn_protocols = vec![b"http/1.1".to_vec()];
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.cert.der().clone()).unwrap();
    let client = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    (Arc::new(server), Arc::new(client))
}

/// Logins of every service, made once per server.
pub struct Creds {
    pub basic: String,
    pub abs_token: String,
}

impl Creds {
    pub fn basic_header(&self) -> (&str, &str) {
        ("Authorization", &self.basic)
    }
}

/// Creates the KOSync account and logs in to the Audiobookshelf API through `t`.
pub fn setup(t: &Target) -> Creds {
    let r = t.send(
        "POST",
        "/bookx/users/create",
        &[("Content-Type", "application/json")],
        serde_json::json!({"username": KO_USER, "password": KO_KEY})
            .to_string()
            .as_bytes(),
    );
    assert!(
        r.status == 201 || r.status == 402,
        "kosync create: {}",
        r.status
    );
    let r = t.send(
        "POST",
        "/login",
        &[
            ("Content-Type", "application/json"),
            ("x-return-tokens", "true"),
        ],
        serde_json::json!({"username": ABS_USER, "password": ABS_PASS})
            .to_string()
            .as_bytes(),
    );
    assert_eq!(r.status, 200, "abs login: {}", r.text());
    let tok = r.json()["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    Creds {
        basic: basic(USER, PASS),
        abs_token: tok,
    }
}

fn ko_headers() -> [(&'static str, &'static str); 3] {
    [
        ("x-auth-user", KO_USER),
        ("x-auth-key", KO_KEY),
        ("Content-Type", "application/json"),
    ]
}

/// The names of the checks [`exercise`] runs, in order.
pub const SERVICES: [&str; 9] = [
    "health",
    "opds",
    "web",
    "download",
    "pwa",
    "kosync",
    "annotations",
    "abs",
    "abs-base",
];

/// Drives every service once through `t` and checks the answers. `shown` is the public prefix the
/// links in the answers must start with (`""` or `/bookx`). Returns each answer with its service
/// name, so callers can grep them.
pub fn exercise(t: &Target, c: &Creds, shown: &str) -> Vec<(&'static str, Reply)> {
    let mut all: Vec<(&'static str, Reply)> = Vec::new();
    let basic_h = [c.basic_header()];

    // health: no login
    let r = t.get("/healthcheck", &[]);
    assert_eq!(r.status, 200, "healthcheck: {}", r.text());
    assert_eq!(r.json()["state"], "OK");
    all.push(("health", r));

    // OPDS: Basic, Atom, links below the shown prefix
    let r = t.get("/opds", &[]);
    assert_eq!(r.status, 401, "opds without login");
    assert!(r.header("www-authenticate").unwrap().starts_with("Basic"));
    let r = t.get("/opds", &basic_h);
    assert_eq!(r.status, 200, "opds: {}", r.text());
    assert!(
        r.header("content-type").unwrap().contains("atom+xml"),
        "{:?}",
        r.headers
    );
    let body = r.text();
    assert!(
        body.contains(&format!("href=\"{shown}/opds/new")),
        "opds links start with {shown:?}: {body}"
    );
    all.push(("opds", r));
    let r = t.get("/opds/opensearch.xml", &basic_h);
    assert_eq!(r.status, 200);
    assert!(
        r.text()
            .contains(&format!("template=\"{shown}/opds/search?q={{searchTerms}}")),
        "search template: {}",
        r.text()
    );
    all.push(("opds", r));
    let r = t.get("/opds/search?q=dune", &basic_h);
    assert_eq!(r.status, 200);
    assert!(r.text().contains("Dune") && !r.text().contains("Emma"));
    assert!(
        r.text()
            .contains(&format!("href=\"{shown}/download/1.epub\"")),
        "{}",
        r.text()
    );
    all.push(("opds", r));

    // the web page
    let r = t.get("/", &basic_h);
    assert_eq!(r.status, 200);
    assert!(r.header("content-type").unwrap().starts_with("text/html"));
    assert!(
        r.text()
            .contains(&format!("href=\"{shown}/download/1.epub\"")),
        "{}",
        r.text()
    );
    assert!(
        r.text()
            .contains(&format!("src=\"{shown}/cover/1/thumbnail\"")),
        "{}",
        r.text()
    );
    all.push(("web", r));

    // downloads: whole, Range, If-Range-less conditional, covers
    let r = t.get("/download/1.epub", &basic_h);
    assert_eq!(r.status, 200);
    assert_eq!(r.body.len(), EPUB_BYTES);
    assert!(r.body.iter().enumerate().all(|(k, b)| *b == epub_byte(k)));
    assert!(
        r.header("content-disposition")
            .unwrap()
            .starts_with("attachment;")
    );
    let etag = r.header("etag").map(str::to_string);
    all.push(("download", r));
    let mut h = vec![c.basic_header(), ("Range", "bytes=100-199")];
    let r = t.get("/download/1.epub", &h);
    assert_eq!(r.status, 206, "{:?}", r.headers);
    assert_eq!(
        r.header("content-range"),
        Some(&*format!("bytes 100-199/{EPUB_BYTES}"))
    );
    assert_eq!(r.body.len(), 100);
    assert_eq!(r.body[0], epub_byte(100));
    all.push(("download", r));
    if let Some(e) = &etag {
        h = vec![c.basic_header(), ("If-None-Match", e)];
        let r = t.get("/download/1.epub", &h);
        assert_eq!(r.status, 304, "etag {e}: {:?}", r.headers);
        all.push(("download", r));
    }
    let r = t.get("/cover/1", &basic_h);
    assert_eq!(r.status, 200);
    assert!(r.header("content-type").unwrap().starts_with("image/"));
    all.push(("download", r));
    assert_eq!(t.get("/download/999.epub", &basic_h).status, 404);

    // the installable web client
    let r = t.get("/app/", &basic_h);
    assert_eq!(r.status, 200);
    assert!(r.text().contains("manifest.webmanifest"));
    all.push(("pwa", r));
    let r = t.get("/app", &basic_h);
    assert_eq!(r.status, 308, "/app redirects to /app/");
    assert_eq!(r.header("location"), Some("app/"));
    let r = t.get("/app/manifest.webmanifest", &[]);
    assert_eq!(r.status, 200, "manifest is public");
    all.push(("pwa", r));
    let r = t.get("/app/sw.js", &[]);
    assert_eq!(r.status, 200);
    assert_eq!(
        r.header("service-worker-allowed"),
        Some(&*format!("{shown}/")),
        "service worker scope"
    );
    all.push(("pwa", r));

    // KOSync: its own headers, no Basic
    let r = t.get("/bookx/users/auth", &ko_headers());
    assert_eq!(r.status, 200, "kosync auth: {}", r.text());
    assert_eq!(r.json()["authorized"], "OK");
    all.push(("kosync", r));
    let body = serde_json::json!({
        "document": DOC, "progress": "7", "percentage": 0.25, "device": "Kobo", "device_id": "k1"
    })
    .to_string();
    let r = t.send(
        "PUT",
        "/bookx/syncs/progress",
        &ko_headers(),
        body.as_bytes(),
    );
    assert_eq!(r.status, 200, "kosync put: {}", r.text());
    all.push(("kosync", r));
    let r = t.get(&format!("/bookx/syncs/progress/{DOC}"), &ko_headers());
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["percentage"], 0.25);
    all.push(("kosync", r));
    let r = t.get("/bookx/info", &[]);
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["name"], "bookx");
    all.push(("kosync", r));
    // a Basic login is not a KOSync login and the reverse
    assert_eq!(t.get("/bookx/users/auth", &basic_h).status, 401);

    // annotation sync
    let ann = serde_json::json!({"device": "Mock", "title": "Dune", "annotations": [
        {"id": "a1", "kind": "highlight", "text": "Fear is the mind-killer.",
         "updated": chrono::Utc::now().timestamp() - 5, "created": chrono::Utc::now().timestamp() - 5}
    ]})
    .to_string();
    let r = t.send(
        "PUT",
        &format!("/bookx/annotations/{DOC}"),
        &ko_headers(),
        ann.as_bytes(),
    );
    assert_eq!(r.status, 200, "annotations put: {}", r.text());
    all.push(("annotations", r));
    let r = t.get(&format!("/bookx/annotations/{DOC}"), &ko_headers());
    assert_eq!(r.status, 200);
    assert_eq!(
        r.json()["annotations"][0]["text"],
        "Fear is the mind-killer."
    );
    all.push(("annotations", r));

    // Audiobookshelf-compatible API
    let bearer = format!("Bearer {}", c.abs_token);
    let abs_h = [("Authorization", bearer.as_str())];
    let r = t.get("/ping", &[]);
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["success"], true);
    all.push(("abs", r));
    let r = t.get("/status", &[]);
    assert_eq!(r.status, 200);
    assert_eq!(r.json()["app"], "audiobookshelf");
    all.push(("abs", r));
    let r = t.get("/api/me", &abs_h);
    assert_eq!(r.status, 200, "{}", r.text());
    assert_eq!(r.json()["username"], ABS_USER);
    all.push(("abs", r));
    // a Basic login is not an ABS login
    assert_eq!(t.get("/api/me", &basic_h).status, 401);
    let r = t.get("/api/libraries", &abs_h);
    assert_eq!(r.status, 200);
    let lib = r.json()["libraries"][0]["id"].as_str().unwrap().to_string();
    all.push(("abs", r));
    let r = t.get(&format!("/api/libraries/{lib}/items?minified=1"), &abs_h);
    assert_eq!(r.status, 200);
    let item = r.json()["results"][0]["id"].as_str().unwrap().to_string();
    all.push(("abs", r));
    let r = t.get(&format!("/api/items/{item}?expanded=1"), &abs_h);
    assert_eq!(r.status, 200);
    let content = r.json()["media"]["tracks"][0]["contentUrl"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(content.starts_with("/api/items/"), "{content}");
    all.push(("abs", r));
    let mut h = vec![("Authorization", bearer.as_str()), ("Range", "bytes=10-19")];
    let r = t.get(&content, &h);
    assert_eq!(r.status, 206, "{:?}", r.headers);
    assert_eq!(r.body.len(), 10);
    all.push(("abs", r));
    h.pop();
    let r = t.get(&format!("/api/items/{item}/cover"), &h);
    assert!(matches!(r.status, 200 | 404), "cover {}", r.status); // this item has no cover
    all.push(("abs", r));
    // the unknown ABS route: JSON-less "Not Found" for ABS
    let r = t.get("/api/nothing-here", &abs_h);
    assert_eq!(r.status, 404);
    all.push(("abs", r));
    // the `/audiobookshelf` base path some apps are given
    let r = t.get("/audiobookshelf/status", &[]);
    assert_eq!(r.status, 200, "{:?} {}", r.headers, r.text());
    assert_eq!(r.json()["app"], "audiobookshelf");
    all.push(("abs-base", r));
    let r = t.get("/audiobookshelf/api/me", &abs_h);
    assert_eq!(r.status, 200);
    all.push(("abs-base", r));
    all
}

/// Can this machine connect to its own `::1`? (Some containers and hosts switch IPv6 off.)
pub fn ipv6_works() -> bool {
    let Ok(l) = std::net::TcpListener::bind("[::1]:0") else {
        return false;
    };
    let addr = l.local_addr().unwrap();
    std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(500)).is_ok()
}

/// Polls `cond` for up to `max`.
pub fn eventually(max: std::time::Duration, mut cond: impl FnMut() -> bool) -> bool {
    let end = std::time::Instant::now() + max;
    while std::time::Instant::now() < end {
        if cond() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    cond()
}

/// A server that accepts one `Upgrade: websocket` request, answers 101 and then echoes every byte
/// (what a WebSocket endpoint looks like to a proxy). Returns its address.
pub fn echo_upgrade_server() -> SocketAddr {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = l.local_addr().unwrap();
    std::thread::spawn(move || {
        for s in l.incoming().flatten() {
            std::thread::spawn(move || {
                let mut s = s;
                let mut head = Vec::new();
                let mut b = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if s.read_exact(&mut b).is_err() {
                        return;
                    }
                    head.push(b[0]);
                }
                let h = String::from_utf8_lossy(&head).to_lowercase();
                if !(h.contains("upgrade: websocket") && h.contains("upgrade")) {
                    let _ = s.write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    return;
                }
                let key = head_text(&head, "sec-websocket-key");
                let accept = base64::engine::general_purpose::STANDARD.encode(sha1(
                    format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
                ));
                let _ = s.write_all(
                    format!("HTTP/1.1 101 Switching Protocols\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")
                        .as_bytes(),
                );
                let mut buf = [0u8; 64];
                loop {
                    let n = s.read(&mut buf).unwrap_or(0);
                    if n == 0 || s.write_all(&buf[..n]).is_err() {
                        return;
                    }
                }
            });
        }
    });
    addr
}

/// Opens a WebSocket-style upgrade at `path` through `t`, sends a text and returns what comes back
/// (the echo server sends it back unchanged).
pub fn upgrade_echo(t: &Target, path: &str) -> String {
    use std::io::{Read, Write};
    let mut c = t.conn();
    c.send_request(
        "GET",
        path,
        &[
            ("Connection", "Upgrade"),
            ("Upgrade", "websocket"),
            ("Sec-WebSocket-Version", "13"),
            ("Sec-WebSocket-Key", "x3JJHMbDL1EzLkh9GBhXDw=="),
        ],
        b"",
    );
    let r = c.read_reply(true).expect("an answer to the upgrade");
    assert_eq!(r.status, 101, "{:?}", r.headers);
    let mut wire = c.into_wire();
    let msg = b"hello through the proxy";
    wire.io.write_all(msg).unwrap();
    wire.io.flush().ok();
    wire.io.set_timeout(Some(std::time::Duration::from_secs(5)));
    let mut got = std::mem::take(&mut wire.buf);
    let mut b = [0u8; 64];
    while got.len() < msg.len() {
        let n = wire.io.read(&mut b).expect("echo");
        assert!(n > 0, "closed before the echo");
        got.extend_from_slice(&b[..n]);
    }
    String::from_utf8_lossy(&got).into_owned()
}

fn head_text(head: &[u8], name: &str) -> String {
    String::from_utf8_lossy(head)
        .lines()
        .find_map(|l| {
            let (k, v) = l.split_once(':')?;
            k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
        })
        .unwrap_or_default()
}

/// SHA-1 (only for the WebSocket handshake of the echo server; not for anything secret).
pub fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h = [
            h[0].wrapping_add(a),
            h[1].wrapping_add(b),
            h[2].wrapping_add(c),
            h[3].wrapping_add(d),
            h[4].wrapping_add(e),
        ];
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

#[test]
fn sha1_matches_the_websocket_example() {
    // RFC 6455 section 1.3
    let accept = base64::engine::general_purpose::STANDARD.encode(sha1(
        b"dGhlIHNhbXBsZSBub25jZQ==258EAFA5-E914-47DA-95CA-C5AB0DC85B11",
    ));
    assert_eq!(accept, "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=");
}

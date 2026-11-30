//! An in-process reverse proxy that behaves like nginx or Caddy as far as Bookx can tell: it maps a
//! public path prefix to the backend (keeping or stripping it), sets `X-Forwarded-*` and
//! `Forwarded`, streams bodies in 16 KiB steps (nothing is buffered), passes `Range`, `If-Range`,
//! `ETag` and `304` through, relays `Upgrade` (WebSocket) connections, times out a silent backend
//! (504), limits request bodies (413), optionally ends TLS itself, and can rewrite `Host`.
//!
//! Plain blocking sockets and one thread per client connection: the tests need a faithful
//! intermediary, not a fast one. Proxies chain: the `upstream` of one may be the address of another.
#![allow(dead_code)]

use std::io::{ErrorKind, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Any connection the proxy or a test client talks over.
pub trait Io: Read + Write + Send {
    fn set_timeout(&self, d: Option<Duration>);
    fn shutdown_write(&mut self);
}

impl Io for TcpStream {
    fn set_timeout(&self, d: Option<Duration>) {
        self.set_read_timeout(d).ok();
    }
    fn shutdown_write(&mut self) {
        self.shutdown(Shutdown::Write).ok();
    }
}

impl Io for rustls::StreamOwned<rustls::ServerConnection, TcpStream> {
    fn set_timeout(&self, d: Option<Duration>) {
        self.sock.set_read_timeout(d).ok();
    }
    fn shutdown_write(&mut self) {
        self.conn.send_close_notify();
        self.flush().ok();
        self.sock.shutdown(Shutdown::Write).ok();
    }
}

impl Io for rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    fn set_timeout(&self, d: Option<Duration>) {
        self.sock.set_read_timeout(d).ok();
    }
    fn shutdown_write(&mut self) {
        self.conn.send_close_notify();
        self.flush().ok();
        self.sock.shutdown(Shutdown::Write).ok();
    }
}

/// What the proxy puts in `Host` for the backend.
#[derive(Clone, Debug)]
pub enum HostMode {
    /// The client's `Host` (nginx `proxy_set_header Host $http_host`, Caddy's default).
    Keep,
    /// The backend's own `ip:port` (nginx's default when `proxy_set_header Host` is not set).
    Upstream,
    Fixed(String),
}

#[derive(Clone)]
pub struct ProxyConfig {
    pub upstream: SocketAddr,
    /// The location the proxy publishes: `""` for everything, or `/bookx`.
    pub mount: String,
    /// Remove `mount` from the path before forwarding (nginx `proxy_pass http://up/;`).
    pub strip_mount: bool,
    pub host: HostMode,
    /// `X-Forwarded-Proto` (`https` when the proxy ends TLS).
    pub proto: Option<String>,
    pub xff: bool,
    pub forwarded_host: bool,
    pub forwarded_prefix: bool,
    pub rfc_forwarded: bool,
    /// Pass the client's own `X-Forwarded-*` and `Forwarded` on unless this proxy sets that header
    /// itself (nginx does; Caddy does not by default). `false` drops them (a hardened proxy).
    pub keep_client_forwarded: bool,
    pub tls: Option<Arc<rustls::ServerConfig>>,
    /// How long a silent backend may take for the head of the answer (then 504).
    pub upstream_timeout: Duration,
    /// How long an idle client connection may wait for its next request.
    pub client_idle: Duration,
    pub merge_slashes: bool,
    /// Largest request body (`client_max_body_size`), else 413.
    pub max_body: Option<u64>,
}

impl ProxyConfig {
    pub fn new(upstream: SocketAddr) -> ProxyConfig {
        ProxyConfig {
            upstream,
            mount: String::new(),
            strip_mount: false,
            host: HostMode::Keep,
            proto: None,
            xff: true,
            forwarded_host: true,
            forwarded_prefix: false,
            rfc_forwarded: false,
            keep_client_forwarded: true,
            tls: None,
            upstream_timeout: Duration::from_secs(10),
            client_idle: Duration::from_secs(10),
            merge_slashes: true,
            max_body: None,
        }
    }

    /// Published under `mount` and stripping it, like `location /bookx/ { proxy_pass http://up/; }`
    /// with `X-Forwarded-Prefix` set.
    pub fn under(mut self, mount: &str) -> ProxyConfig {
        self.mount = mount.to_string();
        self.strip_mount = true;
        self.forwarded_prefix = true;
        self
    }

    pub fn https(mut self, tls: Arc<rustls::ServerConfig>) -> ProxyConfig {
        self.tls = Some(tls);
        self.proto = Some("https".into());
        self
    }
}

/// One request as the backend received it.
#[derive(Clone, Debug)]
pub struct Seen {
    pub method: String,
    /// Path and query exactly as forwarded.
    pub target: String,
    /// Header names lower case.
    pub headers: Vec<(String, String)>,
    pub body_len: u64,
}

impl Seen {
    pub fn header(&self, n: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.as_str())
    }
}

pub struct Proxy {
    addr: SocketAddr,
    stop: Arc<AtomicBool>,
    pub seen: Arc<Mutex<Vec<Seen>>>,
    /// Bytes of response bodies relayed.
    pub relayed: Arc<AtomicU64>,
    /// Largest number of body bytes held at once by any relay (always one buffer's worth).
    pub max_buffered: Arc<AtomicU64>,
    tls: bool,
}

impl Proxy {
    pub fn start(cfg: ProxyConfig) -> Proxy {
        Proxy::start_on("127.0.0.1", cfg)
    }

    pub fn start_on(bind: &str, cfg: ProxyConfig) -> Proxy {
        let l = TcpListener::bind((bind, 0)).expect("proxy binds");
        l.set_nonblocking(true).unwrap();
        let addr = l.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let relayed = Arc::new(AtomicU64::new(0));
        let max_buffered = Arc::new(AtomicU64::new(0));
        let tls = cfg.tls.is_some();
        let (s2, seen2, rel2, mb2) = (
            stop.clone(),
            seen.clone(),
            relayed.clone(),
            max_buffered.clone(),
        );
        let cfg = Arc::new(cfg);
        std::thread::spawn(move || {
            while !s2.load(Ordering::SeqCst) {
                match l.accept() {
                    Ok((sock, peer)) => {
                        sock.set_nonblocking(false).ok();
                        let (cfg, seen, rel, mb, stop) = (
                            cfg.clone(),
                            seen2.clone(),
                            rel2.clone(),
                            mb2.clone(),
                            s2.clone(),
                        );
                        std::thread::spawn(move || {
                            serve_conn(sock, peer, &cfg, &seen, &rel, &mb, &stop);
                        });
                    }
                    Err(e) if e.kind() == ErrorKind::WouldBlock => {
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    Err(_) => break,
                }
            }
        });
        Proxy {
            addr,
            stop,
            seen,
            relayed,
            max_buffered,
            tls,
        }
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    pub fn is_tls(&self) -> bool {
        self.tls
    }

    /// What the backend has been sent so far.
    pub fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// The last request the backend received.
    pub fn last(&self) -> Seen {
        self.seen().pop().expect("the backend saw a request")
    }

    pub fn clear(&self) {
        self.seen.lock().unwrap().clear();
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
    }
}

// ----------------------------------------------------------------------------- wire helpers

/// A buffered reader over an [`Io`] that keeps what it read beyond the head.
pub struct Wire {
    pub io: Box<dyn Io>,
    pub buf: Vec<u8>,
}

#[derive(Debug)]
pub struct Head {
    pub first: String,
    pub headers: Vec<(String, String)>,
}

impl Head {
    pub fn header(&self, n: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(n))
            .map(|(_, v)| v.as_str())
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Read1 {
    Eof,
    Timeout,
    Bad,
}

impl Wire {
    pub fn new(io: Box<dyn Io>) -> Wire {
        Wire {
            io,
            buf: Vec::new(),
        }
    }

    fn more(&mut self) -> Result<usize, Read1> {
        let mut chunk = [0u8; 16384];
        match self.io.read(&mut chunk) {
            Ok(0) => Err(Read1::Eof),
            Ok(n) => {
                self.buf.extend_from_slice(&chunk[..n]);
                Ok(n)
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                Err(Read1::Timeout)
            }
            Err(_) => Err(Read1::Eof),
        }
    }

    pub fn read_head(&mut self) -> Result<Head, Read1> {
        let end = loop {
            if let Some(i) = self.buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i;
            }
            if self.buf.len() > 64 * 1024 {
                return Err(Read1::Bad);
            }
            self.more()?;
        };
        let text = String::from_utf8_lossy(&self.buf[..end]).into_owned();
        self.buf.drain(..end + 4);
        let mut lines = text.split("\r\n");
        let first = lines.next().ok_or(Read1::Bad)?.to_string();
        let mut headers = Vec::new();
        for l in lines {
            let (k, v) = l.split_once(':').ok_or(Read1::Bad)?;
            headers.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
        }
        Ok(Head { first, headers })
    }

    /// Copies exactly `n` bytes to `out` through a 16 KiB buffer.
    pub fn copy_exact(
        &mut self,
        n: u64,
        out: &mut dyn Write,
        relayed: &AtomicU64,
        max_buf: &AtomicU64,
    ) -> Result<(), Read1> {
        let mut left = n;
        while left > 0 {
            if self.buf.is_empty() {
                self.more()?;
            }
            let take = (self.buf.len() as u64).min(left) as usize;
            max_buf.fetch_max(self.buf.len() as u64, Ordering::Relaxed);
            out.write_all(&self.buf[..take]).map_err(|_| Read1::Eof)?;
            self.buf.drain(..take);
            relayed.fetch_add(take as u64, Ordering::Relaxed);
            left -= take as u64;
        }
        Ok(())
    }

    /// Relays a chunked body verbatim, chunk framing included.
    pub fn copy_chunked(
        &mut self,
        out: &mut dyn Write,
        relayed: &AtomicU64,
        max_buf: &AtomicU64,
    ) -> Result<(), Read1> {
        loop {
            let line_end = loop {
                if let Some(i) = self.buf.windows(2).position(|w| w == b"\r\n") {
                    break i;
                }
                self.more()?;
            };
            let size_txt = String::from_utf8_lossy(&self.buf[..line_end]).into_owned();
            let size = u64::from_str_radix(size_txt.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| Read1::Bad)?;
            out.write_all(&self.buf[..line_end + 2])
                .map_err(|_| Read1::Eof)?;
            self.buf.drain(..line_end + 2);
            if size == 0 {
                // trailer section ends with an empty line
                loop {
                    let e = loop {
                        if let Some(i) = self.buf.windows(2).position(|w| w == b"\r\n") {
                            break i;
                        }
                        self.more()?;
                    };
                    out.write_all(&self.buf[..e + 2]).map_err(|_| Read1::Eof)?;
                    self.buf.drain(..e + 2);
                    if e == 0 {
                        return Ok(());
                    }
                }
            }
            self.copy_exact(size + 2, out, relayed, max_buf)?;
        }
    }

    /// Copies until the peer closes.
    pub fn copy_to_eof(
        &mut self,
        out: &mut dyn Write,
        relayed: &AtomicU64,
        max_buf: &AtomicU64,
    ) -> Result<(), Read1> {
        loop {
            if !self.buf.is_empty() {
                max_buf.fetch_max(self.buf.len() as u64, Ordering::Relaxed);
                out.write_all(&self.buf).map_err(|_| Read1::Eof)?;
                relayed.fetch_add(self.buf.len() as u64, Ordering::Relaxed);
                self.buf.clear();
            }
            match self.more() {
                Ok(_) => {}
                Err(Read1::Eof) => return Ok(()),
                Err(e) => return Err(e),
            }
        }
    }
}

fn is_hop_by_hop(n: &str) -> bool {
    matches!(
        n,
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "proxy-connection"
    )
}

fn is_forwarding(n: &str) -> bool {
    n == "forwarded" || n.starts_with("x-forwarded-")
}

/// nginx-style location normalisation: `.` and `..` segments (also written `%2e`) are resolved,
/// repeated slashes merged. `%2f` stays as it is.
pub fn normalize_path(path: &str, merge: bool) -> String {
    let mut out: Vec<String> = Vec::new();
    let trailing = path.ends_with('/') && path.len() > 1;
    for seg in path.split('/') {
        let dec = seg.replace("%2e", ".").replace("%2E", ".");
        match dec.as_str() {
            "" if merge => {}
            "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(seg.to_string()),
        }
    }
    let mut s: String = out
        .iter()
        .filter(|x| !x.is_empty() || !merge)
        .map(|x| format!("/{x}"))
        .collect();
    if s.is_empty() || trailing {
        s.push('/');
    }
    s
}

fn reply(wire: &mut Wire, status: u16, reason: &str, body: &str, close: bool) {
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nServer: testproxy\r\n{}\r\n",
        body.len(),
        if close { "Connection: close\r\n" } else { "" }
    );
    wire.io.write_all(head.as_bytes()).ok();
    wire.io.write_all(body.as_bytes()).ok();
    wire.io.flush().ok();
}

fn serve_conn(
    sock: TcpStream,
    peer: SocketAddr,
    cfg: &ProxyConfig,
    seen: &Mutex<Vec<Seen>>,
    relayed: &AtomicU64,
    max_buf: &AtomicU64,
    stop: &AtomicBool,
) {
    sock.set_nodelay(true).ok();
    let io: Box<dyn Io> = match &cfg.tls {
        Some(t) => {
            let conn = rustls::ServerConnection::new(t.clone()).expect("tls session");
            Box::new(rustls::StreamOwned::new(conn, sock))
        }
        None => Box::new(sock),
    };
    let mut client = Wire::new(io);
    let mut up: Option<Wire> = None;
    while !stop.load(Ordering::SeqCst) {
        client.io.set_timeout(Some(cfg.client_idle));
        let head = match client.read_head() {
            Ok(h) => h,
            Err(_) => return,
        };
        let close = !forward_one(
            &mut client,
            head,
            peer.ip(),
            cfg,
            &mut up,
            seen,
            relayed,
            max_buf,
        );
        if close {
            return;
        }
    }
}

/// Handles one request; false when the client connection must be closed afterwards.
#[allow(clippy::too_many_arguments)]
fn forward_one(
    client: &mut Wire,
    head: Head,
    peer: IpAddr,
    cfg: &ProxyConfig,
    up: &mut Option<Wire>,
    seen: &Mutex<Vec<Seen>>,
    relayed: &AtomicU64,
    max_buf: &AtomicU64,
) -> bool {
    let mut parts = head.first.split(' ');
    let (method, target) = (
        parts.next().unwrap_or("").to_string(),
        parts.next().unwrap_or("").to_string(),
    );
    let client_wants_close = head
        .header("connection")
        .is_some_and(|c| c.to_ascii_lowercase().contains("close"));
    let (raw_path, query) = match target.split_once('?') {
        Some((p, q)) => (p.to_string(), Some(q.to_string())),
        None => (target.clone(), None),
    };
    let path = normalize_path(&raw_path, cfg.merge_slashes);
    // location matching
    let rest = if cfg.mount.is_empty() {
        Some(path.clone())
    } else if path == cfg.mount {
        Some("/".to_string())
    } else {
        path.strip_prefix(&cfg.mount)
            .filter(|r| r.starts_with('/'))
            .map(str::to_string)
    };
    let Some(rest) = rest else {
        // drain the body so the connection stays usable
        reply(client, 404, "Not Found", "proxy: no such location", false);
        return !client_wants_close;
    };
    let fwd_path = if cfg.strip_mount || cfg.mount.is_empty() {
        rest
    } else {
        path
    };
    let fwd_target = match &query {
        Some(q) => format!("{fwd_path}?{q}"),
        None => fwd_path,
    };
    let client_host = head.header("host").unwrap_or("").to_string();
    let upgrade = head
        .header("upgrade")
        .filter(|_| {
            head.header("connection")
                .is_some_and(|c| c.to_ascii_lowercase().contains("upgrade"))
        })
        .map(str::to_string);
    let body_len: u64 = head
        .header("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    if let Some(max) = cfg.max_body {
        if body_len > max {
            reply(
                client,
                413,
                "Payload Too Large",
                "proxy: body too large",
                true,
            );
            return false;
        }
    }

    // the request head for the backend
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in &head.headers {
        if k == "host" || is_hop_by_hop(k) || (is_forwarding(k) && !cfg.keep_client_forwarded) {
            continue;
        }
        out.push((k.clone(), v.clone()));
    }
    let host = match &cfg.host {
        HostMode::Keep => client_host.clone(),
        HostMode::Upstream => cfg.upstream.to_string(),
        HostMode::Fixed(h) => h.clone(),
    };
    out.push(("host".into(), host));
    if cfg.xff {
        let prior = if cfg.keep_client_forwarded {
            head.header("x-forwarded-for").map(str::to_string)
        } else {
            None
        };
        let v = match prior {
            Some(p) => format!("{p}, {peer}"),
            None => peer.to_string(),
        };
        out.retain(|(k, _)| k != "x-forwarded-for");
        out.push(("x-forwarded-for".into(), v));
    } else if !cfg.keep_client_forwarded {
        // nothing
    }
    if let Some(p) = &cfg.proto {
        out.retain(|(k, _)| k != "x-forwarded-proto");
        out.push(("x-forwarded-proto".into(), p.clone()));
    }
    if cfg.forwarded_host {
        out.retain(|(k, _)| k != "x-forwarded-host");
        out.push(("x-forwarded-host".into(), client_host.clone()));
    }
    if cfg.forwarded_prefix && !cfg.mount.is_empty() {
        out.retain(|(k, _)| k != "x-forwarded-prefix");
        out.push(("x-forwarded-prefix".into(), cfg.mount.clone()));
    }
    if cfg.rfc_forwarded {
        out.retain(|(k, _)| k != "forwarded");
        out.push((
            "forwarded".into(),
            format!(
                "for={peer};proto={};host={client_host}",
                cfg.proto.as_deref().unwrap_or("http")
            ),
        ));
    }
    if let Some(u) = &upgrade {
        out.push(("connection".into(), "upgrade".into()));
        out.push(("upgrade".into(), u.clone()));
    } else if client_wants_close {
        out.push(("connection".into(), "close".into()));
    }
    seen.lock().unwrap().push(Seen {
        method: method.clone(),
        target: fwd_target.clone(),
        headers: out.clone(),
        body_len,
    });
    let mut raw = format!("{method} {fwd_target} HTTP/1.1\r\n");
    for (k, v) in &out {
        raw.push_str(&format!("{k}: {v}\r\n"));
    }
    raw.push_str("\r\n");

    // connect (or reuse) and send; retry once on a stale reused connection
    let mut attempt = 0;
    let (resp_head, mut upstream) = loop {
        attempt += 1;
        let reused = up.is_some();
        let mut w = match up.take() {
            Some(w) => w,
            None => match TcpStream::connect_timeout(&cfg.upstream, Duration::from_secs(5)) {
                Ok(s) => {
                    s.set_nodelay(true).ok();
                    Wire::new(Box::new(s))
                }
                Err(_) => {
                    reply(client, 502, "Bad Gateway", "proxy: backend down", true);
                    return false;
                }
            },
        };
        if w.io.write_all(raw.as_bytes()).is_err() {
            if reused && attempt == 1 {
                continue;
            }
            reply(
                client,
                502,
                "Bad Gateway",
                "proxy: backend write failed",
                true,
            );
            return false;
        }
        // stream the request body (never buffered beyond one step)
        if body_len > 0 {
            let mut left = body_len;
            let mut chunk = [0u8; 16384];
            while left > 0 {
                let take = (chunk.len() as u64).min(left) as usize;
                let n = if !client.buf.is_empty() {
                    let k = client.buf.len().min(take);
                    chunk[..k].copy_from_slice(&client.buf[..k]);
                    client.buf.drain(..k);
                    k
                } else {
                    match client.io.read(&mut chunk[..take]) {
                        Ok(0) | Err(_) => return false,
                        Ok(n) => n,
                    }
                };
                if w.io.write_all(&chunk[..n]).is_err() {
                    reply(
                        client,
                        502,
                        "Bad Gateway",
                        "proxy: backend write failed",
                        true,
                    );
                    return false;
                }
                left -= n as u64;
            }
        }
        w.io.set_timeout(Some(cfg.upstream_timeout));
        let got = loop {
            match w.read_head() {
                Ok(h) => {
                    let st: u16 = h
                        .first
                        .split(' ')
                        .nth(1)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(502);
                    if st == 100 {
                        continue;
                    }
                    break Ok(h);
                }
                Err(e) => break Err(e),
            }
        };
        match got {
            Ok(h) => break (h, w),
            Err(Read1::Timeout) => {
                reply(
                    client,
                    504,
                    "Gateway Timeout",
                    "proxy: backend timed out",
                    true,
                );
                return false;
            }
            // a kept-alive backend connection the backend had closed: try once more on a new one
            Err(_) if reused && attempt == 1 && body_len == 0 => continue,
            Err(_) => {
                reply(
                    client,
                    502,
                    "Bad Gateway",
                    "proxy: bad backend answer",
                    true,
                );
                return false;
            }
        }
    };
    let status: u16 = resp_head
        .first
        .split(' ')
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(502);
    let mut resp = format!("{}\r\n", resp_head.first);
    for (k, v) in &resp_head.headers {
        if is_hop_by_hop(k) && !(status == 101 && (k == "connection" || k == "upgrade")) {
            continue;
        }
        resp.push_str(&format!("{k}: {v}\r\n"));
    }
    resp.push_str("Via: 1.1 testproxy\r\n");
    let chunked = resp_head
        .header("transfer-encoding")
        .is_some_and(|t| t.to_ascii_lowercase().contains("chunked"));
    if chunked {
        resp.push_str("Transfer-Encoding: chunked\r\n");
    }
    let upstream_close = resp_head
        .header("connection")
        .is_some_and(|c| c.to_ascii_lowercase().contains("close"));
    let cl: Option<u64> = resp_head
        .header("content-length")
        .and_then(|v| v.parse().ok());
    let bodyless = method == "HEAD" || matches!(status, 100..=199 | 204 | 304);
    let delimited_by_close = !bodyless && cl.is_none() && !chunked;
    if upstream_close || delimited_by_close || client_wants_close {
        resp.push_str("Connection: close\r\n");
    }
    resp.push_str("\r\n");
    if client.io.write_all(resp.as_bytes()).is_err() {
        return false;
    }
    if status == 101 {
        client.io.flush().ok();
        pump(client, &mut upstream);
        return false;
    }
    let mut ok = true;
    if !bodyless {
        let r = if chunked {
            upstream.copy_chunked(&mut *client.io, relayed, max_buf)
        } else if let Some(n) = cl {
            upstream.copy_exact(n, &mut *client.io, relayed, max_buf)
        } else {
            upstream.copy_to_eof(&mut *client.io, relayed, max_buf)
        };
        ok = r.is_ok();
    }
    client.io.flush().ok();
    if ok && !upstream_close && !delimited_by_close {
        *up = Some(upstream);
    }
    ok && !upstream_close && !delimited_by_close && !client_wants_close
}

/// Copies bytes both ways until either side closes (an upgraded connection).
fn pump(client: &mut Wire, upstream: &mut Wire) {
    let poll = Some(Duration::from_millis(15));
    // what was read past the head belongs to the other side already
    if !upstream.buf.is_empty() {
        let b = std::mem::take(&mut upstream.buf);
        if client.io.write_all(&b).is_err() {
            return;
        }
    }
    if !client.buf.is_empty() {
        let b = std::mem::take(&mut client.buf);
        if upstream.io.write_all(&b).is_err() {
            return;
        }
    }
    let mut chunk = [0u8; 16384];
    loop {
        client.io.set_timeout(poll);
        match client.io.read(&mut chunk) {
            Ok(0) => {
                upstream.io.shutdown_write();
                return;
            }
            Ok(n) => {
                if upstream.io.write_all(&chunk[..n]).is_err() {
                    return;
                }
                upstream.io.flush().ok();
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
        upstream.io.set_timeout(poll);
        match upstream.io.read(&mut chunk) {
            Ok(0) => {
                client.io.shutdown_write();
                return;
            }
            Ok(n) => {
                if client.io.write_all(&chunk[..n]).is_err() {
                    return;
                }
                client.io.flush().ok();
            }
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

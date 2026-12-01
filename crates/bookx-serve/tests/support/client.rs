//! A small HTTP/1.1 client for the network tests: plain or TLS, keep-alive, any method and header.
#![allow(dead_code)]

use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use super::proxy::{Io, Read1, Wire};

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {}", self.text()))
    }

    /// Everything a response shows a client: status line values, headers and body, for the
    /// "nothing internal leaks" greps.
    pub fn everything(&self) -> String {
        let mut s = String::new();
        for (k, v) in &self.headers {
            s.push_str(&format!("{k}: {v}\n"));
        }
        s.push_str(&self.text());
        s
    }
}

/// How the client reaches the server.
#[derive(Clone)]
pub struct Target {
    pub addr: SocketAddr,
    /// `Host` header value the client sends.
    pub host: String,
    /// Prefix every path starts with (`""` or `/bookx`).
    pub prefix: String,
    pub tls: Option<Arc<rustls::ClientConfig>>,
    /// Name checked against the certificate.
    pub tls_name: String,
}

impl Target {
    pub fn plain(addr: SocketAddr, host: &str, prefix: &str) -> Target {
        Target {
            addr,
            host: host.into(),
            prefix: prefix.into(),
            tls: None,
            tls_name: "localhost".into(),
        }
    }

    pub fn tls(
        addr: SocketAddr,
        host: &str,
        prefix: &str,
        cfg: Arc<rustls::ClientConfig>,
        name: &str,
    ) -> Target {
        Target {
            addr,
            host: host.into(),
            prefix: prefix.into(),
            tls: Some(cfg),
            tls_name: name.into(),
        }
    }

    pub fn scheme(&self) -> &'static str {
        if self.tls.is_some() { "https" } else { "http" }
    }

    pub fn conn(&self) -> Conn {
        Conn::open(self)
    }

    /// One request on a fresh connection.
    pub fn send(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &[u8]) -> Reply {
        self.conn().request(method, path, headers, body)
    }

    pub fn get(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        self.send("GET", path, headers, b"")
    }
}

pub struct Conn {
    wire: Wire,
    host: String,
    prefix: String,
}

impl Conn {
    pub fn open(t: &Target) -> Conn {
        let tcp = TcpStream::connect_timeout(&t.addr, Duration::from_secs(5)).expect("connect");
        tcp.set_nodelay(true).ok();
        let io: Box<dyn Io> = match &t.tls {
            Some(cfg) => {
                let conn = rustls::ClientConnection::new(
                    cfg.clone(),
                    rustls::pki_types::ServerName::try_from(t.tls_name.clone()).unwrap(),
                )
                .unwrap();
                Box::new(rustls::StreamOwned::new(conn, tcp))
            }
            None => Box::new(tcp),
        };
        io.set_timeout(Some(Duration::from_secs(15)));
        Conn {
            wire: Wire::new(io),
            host: t.host.clone(),
            prefix: t.prefix.clone(),
        }
    }

    /// Sends `method prefix+path` with the given headers (a `Host` of our own unless one is given).
    pub fn request(
        &mut self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Reply {
        self.send_request(method, path, headers, body);
        self.read_reply(method == "HEAD")
            .unwrap_or_else(|e| panic!("no answer to {method} {path}: {e:?}"))
    }

    pub fn send_request(
        &mut self,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) {
        let mut raw = format!("{method} {}{path} HTTP/1.1\r\n", self.prefix);
        if !headers.iter().any(|(k, _)| k.eq_ignore_ascii_case("host")) {
            raw.push_str(&format!("Host: {}\r\n", self.host));
        }
        for (k, v) in headers {
            raw.push_str(&format!("{k}: {v}\r\n"));
        }
        if !body.is_empty() || matches!(method, "POST" | "PUT" | "PATCH") {
            raw.push_str(&format!("Content-Length: {}\r\n", body.len()));
        }
        raw.push_str("\r\n");
        self.wire.io.write_all(raw.as_bytes()).expect("write head");
        self.wire.io.write_all(body).expect("write body");
        self.wire.io.flush().ok();
    }

    /// Writes bytes as they are (a hand-made, possibly malformed request).
    pub fn send_raw(&mut self, bytes: &[u8]) {
        self.wire.io.write_all(bytes).expect("write raw");
        self.wire.io.flush().ok();
    }

    pub fn read_reply(&mut self, head_only: bool) -> Result<Reply, Read1> {
        let head = loop {
            let h = self.wire.read_head()?;
            let st: u16 = h
                .first
                .split(' ')
                .nth(1)
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            if st != 100 {
                break h;
            }
        };
        let status: u16 = head
            .first
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .ok_or(Read1::Bad)?;
        let mut body = Vec::new();
        let bodyless = head_only || matches!(status, 101 | 204 | 304);
        if !bodyless {
            if head
                .header("transfer-encoding")
                .is_some_and(|t| t.to_ascii_lowercase().contains("chunked"))
            {
                let mut raw = Vec::new();
                let (r, m) = (
                    std::sync::atomic::AtomicU64::new(0),
                    std::sync::atomic::AtomicU64::new(0),
                );
                self.wire.copy_chunked(&mut raw, &r, &m)?;
                body = dechunk(&raw);
            } else if let Some(n) = head
                .header("content-length")
                .and_then(|v| v.parse::<u64>().ok())
            {
                let (r, m) = (
                    std::sync::atomic::AtomicU64::new(0),
                    std::sync::atomic::AtomicU64::new(0),
                );
                self.wire.copy_exact(n, &mut body, &r, &m)?;
            } else {
                let (r, m) = (
                    std::sync::atomic::AtomicU64::new(0),
                    std::sync::atomic::AtomicU64::new(0),
                );
                self.wire.copy_to_eof(&mut body, &r, &m)?;
            }
        }
        Ok(Reply {
            status,
            headers: head.headers,
            body,
        })
    }

    /// Reads a response head only and hands back the raw connection (an `Upgrade`).
    pub fn into_wire(self) -> Wire {
        self.wire
    }

    /// True when the server closed the connection.
    pub fn is_closed(&mut self, within: Duration) -> bool {
        self.wire.io.set_timeout(Some(within));
        matches!(self.wire.read_head(), Err(Read1::Eof))
    }
}

fn dechunk(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < raw.len() {
        let Some(e) = raw[i..].windows(2).position(|w| w == b"\r\n") else {
            break;
        };
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&raw[i..i + e])
                .split(';')
                .next()
                .unwrap_or("0")
                .trim(),
            16,
        )
        .unwrap_or(0);
        i += e + 2;
        if size == 0 {
            break;
        }
        out.extend_from_slice(&raw[i..i + size]);
        i += size + 2;
    }
    out
}

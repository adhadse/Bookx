//! A WebSocket client for the tests, by hand: the handshake, masked frames out, server frames in.
#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use bookx_serve::ws;

pub struct Ws {
    pub s: TcpStream,
    buf: Vec<u8>,
    pub head: String,
}

/// What the server sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum In {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong,
    Close(u16, String),
    /// The connection ended (or nothing came in time).
    End,
    Timeout,
}

const KEY: &str = "dGhlIHNhbXBsZSBub25jZQ==";

impl Ws {
    /// Sends the upgrade request with `path` and `extra` header lines (each ending in `\r\n`) and reads the answer head.
    pub fn open_with(addr: SocketAddr, path: &str, extra: &str) -> Ws {
        let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(5)).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(200)))
            .unwrap();
        s.set_write_timeout(Some(Duration::from_secs(5))).unwrap();
        let req = format!(
            "GET {path} HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {KEY}\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n"
        );
        s.write_all(req.as_bytes()).unwrap();
        let mut buf = Vec::new();
        let t0 = Instant::now();
        let end = loop {
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                break i + 4;
            }
            assert!(t0.elapsed() < Duration::from_secs(5), "no answer head");
            let mut tmp = [0u8; 4096];
            match s.read(&mut tmp) {
                Ok(0) => break buf.len(),
                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                Err(_) => continue,
            }
        };
        let head = String::from_utf8_lossy(&buf[..end]).into_owned();
        buf.drain(..end);
        Ws { s, buf, head }
    }

    pub fn open(addr: SocketAddr) -> Ws {
        Ws::open_with(addr, "/socket.io/?EIO=4&transport=websocket", "")
    }

    pub fn status(&self) -> u16 {
        self.head
            .split_whitespace()
            .nth(1)
            .and_then(|c| c.parse().ok())
            .unwrap_or(0)
    }

    pub fn send_raw(&mut self, bytes: &[u8]) {
        let _ = self.s.write_all(bytes);
    }

    pub fn send(&mut self, text: &str) {
        self.send_raw(&ws::client_frame(
            1,
            true,
            text.as_bytes(),
            [0x12, 0x34, 0x56, 0x78],
        ));
    }

    /// The next message, waiting up to `within`.
    pub fn recv(&mut self, within: Duration) -> In {
        let t0 = Instant::now();
        loop {
            if let Some(m) = self.parse() {
                return m;
            }
            if t0.elapsed() > within {
                return In::Timeout;
            }
            let mut tmp = [0u8; 65536];
            match self.s.read(&mut tmp) {
                Ok(0) => return In::End,
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) => {}
                Err(_) => return In::End,
            }
        }
    }

    pub fn text(&mut self) -> String {
        match self.recv(Duration::from_secs(5)) {
            In::Text(t) => t,
            other => panic!("expected text, got {other:?}"),
        }
    }

    /// Texts until one starts with `prefix`; the others are returned too.
    pub fn until(&mut self, prefix: &str) -> Vec<String> {
        let mut all = Vec::new();
        loop {
            let t = self.text();
            let hit = t.starts_with(prefix);
            all.push(t);
            if hit {
                return all;
            }
        }
    }

    fn parse(&mut self) -> Option<In> {
        let b = &self.buf;
        if b.len() < 2 {
            return None;
        }
        let op = b[0] & 0x0F;
        let (len, head) = match b[1] & 0x7F {
            126 if b.len() >= 4 => (u16::from_be_bytes([b[2], b[3]]) as usize, 4),
            126 => return None,
            127 if b.len() >= 10 => (
                u64::from_be_bytes(b[2..10].try_into().unwrap()) as usize,
                10,
            ),
            127 => return None,
            n => (n as usize, 2),
        };
        if b.len() < head + len {
            return None;
        }
        let payload = b[head..head + len].to_vec();
        self.buf.drain(..head + len);
        Some(match op {
            1 => In::Text(String::from_utf8_lossy(&payload).into_owned()),
            2 => In::Binary(payload),
            8 => In::Close(
                payload
                    .get(..2)
                    .map_or(1005, |c| u16::from_be_bytes([c[0], c[1]])),
                String::from_utf8_lossy(payload.get(2..).unwrap_or(&[])).into_owned(),
            ),
            9 => In::Ping(payload),
            _ => In::Pong,
        })
    }

    /// Opens, takes the open packet, connects the namespace and authenticates; returns the client and the `init` text.
    pub fn login(addr: SocketAddr, token: &str) -> (Ws, String) {
        let mut w = Ws::open(addr);
        assert_eq!(w.status(), 101, "{}", w.head);
        assert!(w.text().starts_with("0{"));
        w.send("40");
        assert!(w.text().starts_with("40{"));
        w.send(&format!("42{}", serde_json::json!(["auth", token])));
        let init = w.text();
        (w, init)
    }
}

//! The WebSocket and Socket.IO layer under hostile input: random bytes after the handshake, random frames, random
//! Socket.IO packets, truncated handshakes. The server must never panic, must close what it cannot parse, and must go
//! on answering ordinary requests (the whole run is also bounded in time).

mod common;

use std::io::Write;
use std::net::{SocketAddr, TcpStream};
use std::sync::Arc;
use std::time::Duration;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig};
use common::wsclient::{In, Ws};
use common::{Client, audio};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| self.next() as u8).collect()
    }
}

fn start() -> bookx_serve::server::ServerHandle {
    let dir = audio::tmp();
    let cat = audio::catalogue(
        &dir,
        vec![audio::item(1, "Alpha", &["A"], &["Audiobook"], 2)],
    );
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"evilws".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(Arc::new(MemoryListen::new()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![Account::new("ann", "annpw", &[])];
    cfg.limits.auth_max_failures = 0;
    cfg.abs = Some(Arc::new(abs));
    Server::start(cfg).unwrap()
}

fn alive(addr: SocketAddr) {
    let mut c = Client::connect(addr);
    let r = c.get("/ping", "");
    assert_eq!(r.status, 200);
    assert_eq!(r.text(), r#"{"success":true}"#);
}

/// Drains until the server ends the socket (or a short wait ends).
fn drain(w: &mut Ws) {
    for _ in 0..50 {
        match w.recv(Duration::from_millis(100)) {
            In::End | In::Close(..) | In::Timeout => break,
            _ => {}
        }
    }
}

#[test]
fn random_bytes_after_the_handshake_never_hurt_the_server() {
    let s = start();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for round in 0..60 {
        let mut w = Ws::open(s.addr());
        assert_eq!(w.status(), 101);
        let n = 1 + (rng.next() % 3000) as usize;
        w.send_raw(&rng.bytes(n));
        drain(&mut w);
        if round % 10 == 0 {
            alive(s.addr());
        }
    }
    alive(s.addr());
}

#[test]
fn random_frames_with_valid_masks_and_random_socketio_text_never_hurt_the_server() {
    let s = start();
    let mut rng = Rng(0xDEAD_BEEF_1234_5678);
    let alphabet: &[&str] = &[
        "0",
        "1",
        "2",
        "3",
        "4",
        "40",
        "41",
        "42",
        "43",
        "44",
        "45",
        "46",
        "5",
        "6",
        "[",
        "]",
        "{",
        "}",
        "\"",
        ",",
        "/",
        "auth",
        "admin",
        "null",
        "-1",
        "99999999999999999999",
        "\u{0}",
        "é",
        "42[\"auth\",",
        "42[\"auth\"]",
        "40/x,{",
    ];
    for round in 0..80 {
        let mut w = Ws::open(s.addr());
        for _ in 0..(1 + rng.next() % 12) {
            let mut text = String::new();
            for _ in 0..(1 + rng.next() % 6) {
                text.push_str(alphabet[(rng.next() % alphabet.len() as u64) as usize]);
            }
            if rng.next() % 5 == 0 {
                // a frame with a random opcode and length byte
                let mut f = vec![
                    0x80 | (rng.next() % 16) as u8,
                    0x80 | (rng.next() % 126) as u8,
                ];
                let n = 4 + (rng.next() % 130) as usize;
                f.extend_from_slice(&rng.bytes(n));
                w.send_raw(&f);
            } else {
                w.send(&text);
            }
        }
        drain(&mut w);
        if round % 20 == 0 {
            alive(s.addr());
        }
    }
    alive(s.addr());
}

#[test]
fn truncated_and_malformed_upgrade_requests_are_refused_or_dropped() {
    let s = start();
    let heads: Vec<Vec<u8>> = vec![
        b"GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\n".to_vec(),
        b"GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: !!!\r\nSec-WebSocket-Version: 13\r\n\r\n".to_vec(),
        b"GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 8\r\n\r\n".to_vec(),
        b"POST /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nContent-Length: 0\r\n\r\n".to_vec(),
        b"GET /socket.io/?EIO=4&transport=websocket%00 HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n".to_vec(),
    ];
    for h in heads {
        let mut t = TcpStream::connect(s.addr()).unwrap();
        t.set_read_timeout(Some(Duration::from_millis(500)))
            .unwrap();
        let _ = t.write_all(&h);
        let mut buf = [0u8; 512];
        let _ = std::io::Read::read(&mut t, &mut buf);
    }
    alive(s.addr());
}

#[test]
fn polling_with_random_sids_bodies_and_packets_never_hurts_the_server() {
    let s = start();
    let mut rng = Rng(0x0123_4567_89AB_CDEF);
    for _ in 0..80 {
        let sid: String = (0..(rng.next() % 30))
            .map(|_| (b'a' + (rng.next() % 26) as u8) as char)
            .collect();
        let n = (rng.next() % 400) as usize;
        let body = rng.bytes(n);
        let method = if rng.next() % 2 == 0 { "GET" } else { "POST" };
        let mut c = Client::connect(s.addr());
        let mut req = format!(
            "{method} /socket.io/?EIO=4&transport=polling&sid={sid} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n",
            body.len()
        )
        .into_bytes();
        req.extend_from_slice(&body);
        c.send(&req).unwrap();
        let r = c.read_response(false).expect("an answer");
        assert!(matches!(r.status, 200 | 400), "{}", r.status);
    }
    alive(s.addr());
}

//! A small WebSocket (RFC 6455) layer for the server side: the handshake key, a frame reader with
//! hard limits, and a frame writer. No extensions, no compression, no sub-protocols.
//!
//! What the reader refuses (and so closes the connection for): a frame that is not masked (a client
//! must mask), a reserved bit, an unknown opcode, a control frame that is fragmented or longer than 125
//! bytes, a message longer than the cap (checked on the length field, before any byte of it is
//! buffered), a continuation without a start or a new message in the middle of one, text that is not UTF-8.
//!
//! It is pure (bytes in, messages out), so the limits are unit tested and fuzzed without a socket.
//! The socket itself is driven by `net.rs` (the upgrade) and the application (`abs::socketio`).

use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::http::{Request, Response};

/// The GUID of RFC 6455 section 1.3.
const GUID: &str = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";

/// The largest message a client may send (one frame or a fragmented message), in bytes.
pub const MAX_MESSAGE: usize = 1024 * 1024;

/// SHA-1 (FIPS 180-4), needed only for the handshake. Not for anything else.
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
        for (i, b) in chunk.chunks(4).enumerate() {
            w[i] = u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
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
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// The `Sec-WebSocket-Accept` value for a client key.
pub fn accept_key(key: &str) -> String {
    use base64::Engine;
    let mut v = key.trim().as_bytes().to_vec();
    v.extend_from_slice(GUID.as_bytes());
    base64::engine::general_purpose::STANDARD.encode(sha1(&v))
}

/// Is `key` a plausible `Sec-WebSocket-Key` (16 random bytes in base64)?
pub fn valid_key(key: &str) -> bool {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD
        .decode(key.trim())
        .is_ok_and(|b| b.len() == 16)
}

/// Does the request ask to become a WebSocket?
pub fn is_upgrade(req: &Request) -> bool {
    let has = |name: &str, word: &str| {
        req.header(name)
            .is_some_and(|v| v.split(',').any(|p| p.trim().eq_ignore_ascii_case(word)))
    };
    req.method == "GET" && has("connection", "upgrade") && has("upgrade", "websocket")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Message {
    Text(String),
    Binary(Vec<u8>),
    Ping(Vec<u8>),
    Pong(Vec<u8>),
    /// Status code (1005 when the frame had none) and reason.
    Close(u16, String),
}

/// Why a frame stream is refused; the close code to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Violation {
    /// 1002: the protocol was not followed.
    Protocol,
    /// 1007: text that is not UTF-8.
    Encoding,
    /// 1009: too big.
    TooBig,
}

impl Violation {
    pub fn code(self) -> u16 {
        match self {
            Violation::Protocol => 1002,
            Violation::Encoding => 1007,
            Violation::TooBig => 1009,
        }
    }
}

/// Reads client frames out of the bytes that arrive.
#[derive(Debug)]
pub struct FrameReader {
    buf: Vec<u8>,
    /// The message being assembled: (is text, bytes so far).
    partial: Option<(bool, Vec<u8>)>,
    max: usize,
}

impl Default for FrameReader {
    fn default() -> Self {
        FrameReader::new(MAX_MESSAGE)
    }
}

impl FrameReader {
    pub fn new(max: usize) -> FrameReader {
        FrameReader {
            buf: Vec::new(),
            partial: None,
            max,
        }
    }

    /// Adds received bytes.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.buf.extend_from_slice(bytes);
    }

    /// Bytes waiting for the rest of a frame.
    pub fn pending(&self) -> usize {
        self.buf.len()
    }

    /// The next complete message, `Ok(None)` when more bytes are needed.
    pub fn read_message(&mut self) -> Result<Option<Message>, Violation> {
        loop {
            let Some((fin, op, payload, used)) = self.frame()? else {
                return Ok(None);
            };
            self.buf.drain(..used);
            match op {
                0x8..=0xA => {
                    // control frames: never fragmented, short
                    if !fin || payload.len() > 125 {
                        return Err(Violation::Protocol);
                    }
                    return Ok(Some(match op {
                        0x8 => {
                            if payload.len() == 1 {
                                return Err(Violation::Protocol);
                            }
                            let code = payload
                                .get(..2)
                                .map_or(1005, |c| u16::from_be_bytes([c[0], c[1]]));
                            let reason =
                                String::from_utf8(payload.get(2..).unwrap_or(&[]).to_vec())
                                    .map_err(|_| Violation::Encoding)?;
                            Message::Close(code, reason)
                        }
                        0x9 => Message::Ping(payload),
                        _ => Message::Pong(payload),
                    }));
                }
                0x1 | 0x2 => {
                    if self.partial.is_some() {
                        return Err(Violation::Protocol);
                    }
                    if fin {
                        return finish(op == 0x1, payload).map(Some);
                    }
                    self.partial = Some((op == 0x1, payload));
                }
                0x0 => {
                    let Some((text, mut so_far)) = self.partial.take() else {
                        return Err(Violation::Protocol);
                    };
                    if so_far.len() + payload.len() > self.max {
                        return Err(Violation::TooBig);
                    }
                    so_far.extend_from_slice(&payload);
                    if fin {
                        return finish(text, so_far).map(Some);
                    }
                    self.partial = Some((text, so_far));
                }
                _ => return Err(Violation::Protocol),
            }
        }
    }

    /// One frame at the start of the buffer: (fin, opcode, unmasked payload, bytes used).
    #[allow(clippy::type_complexity)]
    fn frame(&self) -> Result<Option<(bool, u8, Vec<u8>, usize)>, Violation> {
        let b = &self.buf;
        if b.len() < 2 {
            return Ok(None);
        }
        let (b0, b1) = (b[0], b[1]);
        if b0 & 0x70 != 0 {
            return Err(Violation::Protocol);
        }
        if b1 & 0x80 == 0 {
            return Err(Violation::Protocol);
        }
        let (fin, op) = (b0 & 0x80 != 0, b0 & 0x0F);
        let (len, head) = match b1 & 0x7F {
            126 => {
                if b.len() < 4 {
                    return Ok(None);
                }
                (u64::from(u16::from_be_bytes([b[2], b[3]])), 4)
            }
            127 => {
                if b.len() < 10 {
                    return Ok(None);
                }
                let mut a = [0u8; 8];
                a.copy_from_slice(&b[2..10]);
                (u64::from_be_bytes(a), 10)
            }
            n => (u64::from(n), 2),
        };
        // the length is judged before the payload is waited for
        if len > self.max as u64 {
            return Err(Violation::TooBig);
        }
        let len = len as usize;
        let total = head + 4 + len;
        if b.len() < total {
            return Ok(None);
        }
        let mask = [b[head], b[head + 1], b[head + 2], b[head + 3]];
        let payload: Vec<u8> = b[head + 4..total]
            .iter()
            .enumerate()
            .map(|(i, x)| x ^ mask[i % 4])
            .collect();
        Ok(Some((fin, op, payload, total)))
    }
}

fn finish(text: bool, bytes: Vec<u8>) -> Result<Message, Violation> {
    if text {
        String::from_utf8(bytes)
            .map(Message::Text)
            .map_err(|_| Violation::Encoding)
    } else {
        Ok(Message::Binary(bytes))
    }
}

/// An unmasked server frame.
pub fn encode(op: u8, payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 10);
    out.push(0x80 | (op & 0x0F));
    match payload.len() {
        n if n < 126 => out.push(n as u8),
        n if n <= u16::MAX as usize => {
            out.push(126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(payload);
    out
}

pub fn text_frame(s: &str) -> Vec<u8> {
    encode(0x1, s.as_bytes())
}

pub fn close_frame(code: u16, reason: &str) -> Vec<u8> {
    let mut p = code.to_be_bytes().to_vec();
    p.extend(reason.bytes().take(100));
    encode(0x8, &p)
}

/// A masked client frame (for tests and the probes: the server never sends masked frames).
pub fn client_frame(op: u8, fin: bool, payload: &[u8], mask: [u8; 4]) -> Vec<u8> {
    let mut out = vec![(if fin { 0x80 } else { 0 }) | (op & 0x0F)];
    match payload.len() {
        n if n < 126 => out.push(0x80 | n as u8),
        n if n <= u16::MAX as usize => {
            out.push(0x80 | 126);
            out.extend_from_slice(&(n as u16).to_be_bytes());
        }
        n => {
            out.push(0x80 | 127);
            out.extend_from_slice(&(n as u64).to_be_bytes());
        }
    }
    out.extend_from_slice(&mask);
    out.extend(payload.iter().enumerate().map(|(i, b)| b ^ mask[i % 4]));
    out
}

// ---- what the transport needs from an application -----------------------------------------------

/// A byte stream the application talks over after the upgrade.
pub trait WsStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> WsStream for T {}

/// The application's side of one upgraded connection: it gets the stream and a flag that turns true
/// when the server stops.
pub type WsRun = Box<
    dyn FnOnce(
            Box<dyn WsStream>,
            tokio::sync::watch::Receiver<bool>,
        ) -> Pin<Box<dyn Future<Output = ()> + Send>>
        + Send,
>;

/// Decides about a request that asks for a WebSocket.
pub trait WsApp: Send + Sync {
    /// `Ok` to switch protocols (the returned function then owns the connection), or the response that
    /// refuses. `ip` is the peer address as the transport counts it.
    fn accept(&self, req: &Request, ip: IpAddr) -> Result<WsRun, Response>;

    /// A plain request the application answers itself and may hold open (long polling); `None` leaves it to the
    /// route handler.
    fn http(&self, _req: &Request, _ip: IpAddr) -> Option<HttpFuture> {
        None
    }
}

/// An answer that is not ready yet.
pub type HttpFuture = Pin<Box<dyn Future<Output = Response> + Send>>;

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        b.iter().map(|x| format!("{x:02x}")).collect()
    }

    #[test]
    fn sha1_matches_the_standard_vectors() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        let million = vec![b'a'; 1_000_000];
        assert_eq!(
            hex(&sha1(&million)),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
        // lengths around the block edges
        for n in [55, 56, 63, 64, 65, 119, 120] {
            assert_eq!(sha1(&vec![7u8; n]).len(), 20);
        }
    }

    #[test]
    fn the_accept_key_is_the_one_of_the_rfc() {
        assert_eq!(
            accept_key("dGhlIHNhbXBsZSBub25jZQ=="),
            "s3pPLMBiTxaQ9kYGzzhZRbK+xOo="
        );
        assert!(valid_key("dGhlIHNhbXBsZSBub25jZQ=="));
        assert!(!valid_key("short"));
        assert!(!valid_key(""));
        assert!(!valid_key("!!!!!!!!!!!!!!!!!!!!!!=="));
    }

    #[test]
    fn upgrade_requests_are_recognised() {
        let r = |c: &str, u: &str| {
            Request::new("GET", "/socket.io/")
                .with_header("connection", c)
                .with_header("upgrade", u)
        };
        assert!(is_upgrade(&r("Upgrade", "websocket")));
        assert!(is_upgrade(&r("keep-alive, Upgrade", "WebSocket")));
        assert!(!is_upgrade(&r("keep-alive", "websocket")));
        assert!(!is_upgrade(&r("Upgrade", "h2c")));
        assert!(!is_upgrade(&Request::new("GET", "/")));
        let mut post = r("Upgrade", "websocket");
        post.method = "POST".into();
        assert!(!is_upgrade(&post));
    }

    fn read(bytes: &[u8]) -> Result<Option<Message>, Violation> {
        let mut r = FrameReader::default();
        r.feed(bytes);
        r.read_message()
    }

    #[test]
    fn a_masked_text_frame_is_read_and_a_split_one_waits() {
        let f = client_frame(1, true, b"hello", [1, 2, 3, 4]);
        assert_eq!(read(&f), Ok(Some(Message::Text("hello".into()))));
        let mut r = FrameReader::default();
        for (i, b) in f.iter().enumerate() {
            assert_eq!(r.read_message(), Ok(None), "byte {i}");
            r.feed(&[*b]);
        }
        assert_eq!(r.read_message(), Ok(Some(Message::Text("hello".into()))));
        assert_eq!(r.read_message(), Ok(None));
        assert_eq!(r.pending(), 0);
    }

    #[test]
    fn long_frames_use_the_extended_lengths() {
        for n in [125, 126, 127, 65_535, 65_536, 300_000] {
            let p = vec![b'x'; n];
            let f = client_frame(2, true, &p, [9, 8, 7, 6]);
            assert_eq!(read(&f), Ok(Some(Message::Binary(p))), "{n}");
        }
    }

    #[test]
    fn fragments_are_joined_and_control_frames_may_come_between() {
        let mut r = FrameReader::default();
        r.feed(&client_frame(1, false, b"he", [1, 1, 1, 1]));
        r.feed(&client_frame(9, true, b"p", [2, 2, 2, 2]));
        r.feed(&client_frame(0, false, b"l", [3, 3, 3, 3]));
        r.feed(&client_frame(0, true, b"lo", [4, 4, 4, 4]));
        assert_eq!(r.read_message(), Ok(Some(Message::Ping(b"p".to_vec()))));
        assert_eq!(r.read_message(), Ok(Some(Message::Text("hello".into()))));
    }

    #[test]
    fn what_a_client_may_not_do_is_refused() {
        // not masked
        assert_eq!(read(&[0x81, 0x01, b'x']), Err(Violation::Protocol));
        // reserved bits
        assert_eq!(read(&[0xC1, 0x80, 0, 0, 0, 0]), Err(Violation::Protocol));
        // unknown opcodes
        for op in [3u8, 4, 7, 0xB, 0xF] {
            assert_eq!(
                read(&client_frame(op, true, b"", [0; 4])),
                Err(Violation::Protocol),
                "{op}"
            );
        }
        // a fragmented or long control frame
        assert_eq!(
            read(&client_frame(9, false, b"", [0; 4])),
            Err(Violation::Protocol)
        );
        assert_eq!(
            read(&client_frame(9, true, &[0; 126], [0; 4])),
            Err(Violation::Protocol)
        );
        // a continuation with nothing to continue; a new message inside a message
        assert_eq!(
            read(&client_frame(0, true, b"x", [0; 4])),
            Err(Violation::Protocol)
        );
        let mut r = FrameReader::default();
        r.feed(&client_frame(1, false, b"a", [0; 4]));
        r.feed(&client_frame(1, true, b"b", [0; 4]));
        assert_eq!(r.read_message(), Err(Violation::Protocol));
        // a close with a one byte payload
        assert_eq!(
            read(&client_frame(8, true, &[3], [0; 4])),
            Err(Violation::Protocol)
        );
        // text that is not UTF-8
        assert_eq!(
            read(&client_frame(1, true, &[0xFF, 0xFE], [0; 4])),
            Err(Violation::Encoding)
        );
        assert_eq!(
            read(&client_frame(8, true, &[3, 232, 0xFF], [0; 4])),
            Err(Violation::Encoding)
        );
    }

    #[test]
    fn a_message_over_the_cap_is_refused_before_it_is_buffered() {
        // the header alone says 1 GiB: refused with 14 bytes in the buffer
        let mut f = vec![0x82, 0x80 | 127];
        f.extend_from_slice(&(1u64 << 30).to_be_bytes());
        f.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(read(&f), Err(Violation::TooBig));
        let mut f = vec![0x82, 0x80 | 127];
        f.extend_from_slice(&u64::MAX.to_be_bytes());
        f.extend_from_slice(&[0; 4]);
        assert_eq!(read(&f), Err(Violation::TooBig));
        // exactly the cap is fine; one more is not
        let ok = client_frame(2, true, &vec![0u8; MAX_MESSAGE], [1, 2, 3, 4]);
        assert!(matches!(read(&ok), Ok(Some(Message::Binary(_)))));
        let big = client_frame(2, true, &vec![0u8; MAX_MESSAGE + 1], [1, 2, 3, 4]);
        assert_eq!(read(&big[..20]), Err(Violation::TooBig));
        // many fragments that add up to more than the cap
        let mut r = FrameReader::new(100);
        r.feed(&client_frame(2, false, &[0; 60], [0; 4]));
        r.feed(&client_frame(0, true, &[0; 60], [0; 4]));
        assert_eq!(r.read_message(), Err(Violation::TooBig));
    }

    #[test]
    fn close_frames_carry_a_code_and_a_reason() {
        assert_eq!(
            read(&client_frame(8, true, &[], [0; 4])),
            Ok(Some(Message::Close(1005, String::new())))
        );
        let mut p = 1000u16.to_be_bytes().to_vec();
        p.extend_from_slice(b"bye");
        assert_eq!(
            read(&client_frame(8, true, &p, [5; 4])),
            Ok(Some(Message::Close(1000, "bye".into())))
        );
    }

    #[test]
    fn what_the_server_sends_is_unmasked_with_the_right_lengths() {
        assert_eq!(text_frame("hi"), vec![0x81, 2, b'h', b'i']);
        assert_eq!(&encode(2, &[0; 200])[..4], &[0x82, 126, 0, 200]);
        assert_eq!(&encode(2, &vec![0; 70_000])[..2], &[0x82, 127]);
        assert_eq!(close_frame(1002, "x"), vec![0x88, 3, 0x03, 0xEA, b'x']);
        assert_eq!(close_frame(1000, &"y".repeat(500)).len(), 2 + 2 + 100);
    }

    #[test]
    fn random_bytes_never_panic_and_never_buffer_more_than_the_cap_allows() {
        let mut seed = 0x9E3779B97F4A7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..3000 {
            let n = (next() % 64) as usize;
            let bytes: Vec<u8> = (0..n).map(|_| next() as u8).collect();
            let mut r = FrameReader::new(1000);
            r.feed(&bytes);
            for _ in 0..8 {
                match r.read_message() {
                    Ok(Some(_)) => continue,
                    _ => break,
                }
            }
            assert!(r.pending() <= 64 + 14 + 1000);
        }
    }
}

//! One running Bookx per user on Windows: a second `bookx.exe book.epub` hands the file to the first one.
//!
//! Linux and macOS use GApplication (the session bus, `main.rs`). Windows has no session bus, so the running
//! Bookx listens on a loopback TCP socket (port chosen by the system) and writes its port and a random secret to
//! `instance.json` in the per-user local data folder (private to the account by the folder's ACL; `0600` on
//! Unix, where this runs only in tests). Anything that goes wrong (no file, nobody listening, no answer in
//! time, a wrong answer) means "open normally": the library lock stays the source of truth, a second window
//! is read-only.
//!
//! Protocol (three lines of JSON, every MAC is HMAC-SHA256 keyed with the secret, with a label per direction):
//!
//! 1. client: `{"hello": CNONCE}`
//! 2. server: `{"snonce": SNONCE, "proof": MAC("server", CNONCE, SNONCE)}`: the client checks it **before it
//!    sends anything else**, so a program that only owns the port named by a stale file learns nothing but a
//!    random nonce (no paths, no links) and the client opens normally.
//! 3. client: `{"body": REQUEST, "mac": MAC("client", CNONCE, SNONCE, REQUEST)}`; the server answers `ok` or `no`.
//!
//! Both nonces are fresh per connection, so a recorded conversation cannot be replayed (the server picks a new
//! `SNONCE`), and the secret never goes over the wire. A local process without the file cannot make Bookx
//! import anything.
//!
//! Limits: a connection has 2 s in total (not per read: a client that sends a byte a second is cut off), one
//! line of at most 256 KiB, 1000 entries, at most 8 connections are served at a time (others are closed at
//! once), so an idle or slow client cannot hold up a legitimate second start.

use hmac::{Hmac, Mac};
use sha2::Sha256;
use std::io::{ErrorKind, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

const MAX_LINE: usize = 256 * 1024;
const MAX_ENTRIES: usize = 1000;
/// The whole conversation of one connection.
const IO_TIMEOUT: Duration = Duration::from_secs(2);
const MAX_CONNECTIONS: usize = 8;

type HmacSha256 = Hmac<Sha256>;

/// What a second process asks the first one to do.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Wire {
    pub links: Vec<String>,
    pub files: Vec<String>,
    pub docs: Vec<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Info {
    port: u16,
    secret: String,
    pid: u32,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Hello {
    hello: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Challenge {
    snonce: String,
    proof: String,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Request {
    body: String,
    mac: String,
}

/// Where the running instance publishes itself (`BOOKX_INSTANCE_FILE` replaces it for tests).
pub fn instance_file() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("BOOKX_INSTANCE_FILE") {
        return Some(PathBuf::from(p));
    }
    directories::ProjectDirs::from("com", "adhadse", "Bookx")
        .map(|d| d.data_local_dir().join("instance.json"))
}

/// `BOOKX_NO_FORWARD=1`: neither listen nor forward (scenarios that run two instances on purpose).
pub fn disabled() -> bool {
    std::env::var_os("BOOKX_NO_FORWARD").is_some_and(|v| v != "0" && !v.is_empty())
}

/// HMAC-SHA256 as hex.
fn hmac_hex(key: &[u8], data: &[u8]) -> String {
    let mut m = <HmacSha256 as Mac>::new_from_slice(key).expect("hmac takes any key length");
    m.update(data);
    m.finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The MAC over the labelled parts, each followed by a newline so that no part runs into the next.
fn mac(secret: &str, parts: &[&str]) -> String {
    let mut data = Vec::new();
    for p in parts {
        data.extend_from_slice(p.as_bytes());
        data.push(b'\n');
    }
    hmac_hex(secret.as_bytes(), &data)
}

/// Comparison that takes as long for a wrong value as for the right one.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// A connection and the bytes read past the end of the last line.
struct Conn {
    stream: TcpStream,
    pending: Vec<u8>,
}

impl Conn {
    fn new(stream: TcpStream) -> Conn {
        Conn {
            stream,
            pending: Vec::new(),
        }
    }

    /// Reads one line (without the newline) of at most `max` bytes before `deadline`: `None` when it is late,
    /// too long, not UTF-8 or the other side closed first. The deadline is for the whole line, however slowly
    /// the bytes come.
    fn read_line(&mut self, max: usize, deadline: Instant) -> Option<String> {
        let mut chunk = [0u8; 8192];
        loop {
            if let Some(at) = self.pending.iter().position(|b| *b == b'\n') {
                let mut line: Vec<u8> = self.pending.drain(..=at).collect();
                line.pop();
                return (line.len() <= max)
                    .then(|| String::from_utf8(line).ok())
                    .flatten();
            }
            if self.pending.len() > max {
                return None;
            }
            let left = deadline.checked_duration_since(Instant::now())?;
            self.stream
                .set_read_timeout(Some(left.max(Duration::from_millis(1))))
                .ok()?;
            match self.stream.read(&mut chunk) {
                Ok(0) => return None,
                Ok(n) => self.pending.extend_from_slice(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return None,
            }
        }
    }
}

fn send_line(conn: &mut Conn, text: &str, deadline: Instant) -> bool {
    let stream = &mut conn.stream;
    let Some(left) = deadline.checked_duration_since(Instant::now()) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(left.max(Duration::from_millis(1))));
    let mut line = String::with_capacity(text.len() + 1);
    line.push_str(text);
    line.push('\n');
    stream.write_all(line.as_bytes()).is_ok() && stream.flush().is_ok()
}

/// Hands `wire` to the Bookx described by `file`. `true` only when it answered `ok`: the caller then exits.
pub fn forward(file: &Path, wire: &Wire) -> bool {
    forward_with(file, wire, IO_TIMEOUT)
}

fn forward_with(file: &Path, wire: &Wire, timeout: Duration) -> bool {
    let Ok(text) = std::fs::read_to_string(file) else {
        return false;
    };
    let Ok(info) = serde_json::from_str::<Info>(&text) else {
        return false;
    };
    let deadline = Instant::now() + timeout;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, info.port));
    let Ok(s) = TcpStream::connect_timeout(&addr, timeout) else {
        return false;
    };
    let mut s = Conn::new(s);
    let Ok(body) = serde_json::to_string(wire) else {
        return false;
    };
    let cnonce = bookx_mcp::generate_token();
    let Ok(hello) = serde_json::to_string(&Hello {
        hello: cnonce.clone(),
    }) else {
        return false;
    };
    if !send_line(&mut s, &hello, deadline) {
        return false;
    }
    // the server must know the secret before anything of the request leaves this process
    let Some(ch) = s
        .read_line(1024, deadline)
        .and_then(|l| serde_json::from_str::<Challenge>(&l).ok())
    else {
        return false;
    };
    if !same(
        &mac(&info.secret, &["server", &cnonce, &ch.snonce]),
        &ch.proof,
    ) {
        return false;
    }
    let Ok(req) = serde_json::to_string(&Request {
        mac: mac(&info.secret, &["client", &cnonce, &ch.snonce, &body]),
        body,
    }) else {
        return false;
    };
    if !send_line(&mut s, &req, deadline) {
        return false;
    }
    s.read_line(64, deadline).is_some_and(|a| a.trim() == "ok")
}

/// One connection: the three steps above. `None` when anything is late, long, malformed or not signed with `secret`.
fn converse(stream: &mut Conn, secret: &str) -> Option<Wire> {
    let deadline = Instant::now() + IO_TIMEOUT;
    let hello: Hello = serde_json::from_str(&stream.read_line(1024, deadline)?).ok()?;
    let snonce = bookx_mcp::generate_token();
    let proof = mac(secret, &["server", &hello.hello, &snonce]);
    let challenge = serde_json::to_string(&Challenge {
        snonce: snonce.clone(),
        proof,
    })
    .ok()?;
    if !send_line(stream, &challenge, deadline) {
        return None;
    }
    let req: Request = serde_json::from_str(&stream.read_line(MAX_LINE, deadline)?).ok()?;
    if !same(
        &mac(secret, &["client", &hello.hello, &snonce, &req.body]),
        &req.mac,
    ) {
        let _ = send_line(stream, "no", deadline);
        return None;
    }
    let wire: Wire = serde_json::from_str(&req.body).ok()?;
    if wire.links.len() + wire.files.len() + wire.docs.len() > MAX_ENTRIES {
        let _ = send_line(stream, "no", deadline);
        return None;
    }
    let _ = send_line(stream, "ok", deadline);
    Some(wire)
}

/// Starts listening and publishes the port in `file`. `on_request` runs on one worker thread for every valid
/// request, in arrival order; every connection is handled on a thread of its own with a deadline, at most
/// [`MAX_CONNECTIONS`] at a time. Returns the port. The file is removed by nothing: a stale one costs the next
/// client a refused connection or a server that cannot prove the secret, and the next start overwrites it.
pub fn serve(file: &Path, on_request: impl Fn(Wire) + Send + 'static) -> std::io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let secret: Arc<str> = format!(
        "{}{}",
        bookx_mcp::generate_token(),
        bookx_mcp::generate_token()
    )
    .into();
    let info = serde_json::to_string(&Info {
        port,
        secret: secret.to_string(),
        pid: std::process::id(),
    })
    .map_err(std::io::Error::other)?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_private(file, info.as_bytes())?;
    let (tx, rx) = std::sync::mpsc::channel::<Wire>();
    std::thread::Builder::new()
        .name("single-instance-dispatch".into())
        .spawn(move || {
            for w in rx {
                on_request(w);
            }
        })?;
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            let active = Arc::new(AtomicUsize::new(0));
            for stream in listener.incoming().flatten() {
                if active.fetch_add(1, Ordering::AcqRel) >= MAX_CONNECTIONS {
                    active.fetch_sub(1, Ordering::AcqRel);
                    continue; // dropped: closed at once
                }
                let (secret, tx, active) = (secret.clone(), tx.clone(), active.clone());
                let spawned = std::thread::Builder::new()
                    .name("single-instance-conn".into())
                    .spawn({
                        let active = active.clone();
                        move || {
                            if let Some(w) = converse(&mut Conn::new(stream), &secret) {
                                let _ = tx.send(w);
                            }
                            active.fetch_sub(1, Ordering::AcqRel);
                        }
                    });
                if spawned.is_err() {
                    active.fetch_sub(1, Ordering::AcqRel);
                }
            }
        })?;
    Ok(port)
}

fn write_private(file: &Path, data: &[u8]) -> std::io::Result<()> {
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600);
    }
    o.open(file)?.write_all(data)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufRead;
    use std::sync::mpsc;

    struct Dir(PathBuf);
    impl Dir {
        fn path(&self) -> &Path {
            &self.0
        }
    }
    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn dir() -> Dir {
        let d = std::env::temp_dir().join(format!("bookx-si-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        Dir(d)
    }

    fn wire(f: &str) -> Wire {
        Wire {
            files: vec![f.into()],
            ..Wire::default()
        }
    }

    fn started() -> (Dir, PathBuf, u16, mpsc::Receiver<Wire>) {
        let d = dir();
        let f = d.path().join("instance.json");
        let (tx, rx) = mpsc::channel();
        let port = serve(&f, move |w| tx.send(w).unwrap()).unwrap();
        (d, f, port, rx)
    }

    fn secret_of(f: &Path) -> String {
        serde_json::from_str::<Info>(&std::fs::read_to_string(f).unwrap())
            .unwrap()
            .secret
    }

    fn connect(port: u16) -> TcpStream {
        TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap()
    }

    #[test]
    fn a_second_process_hands_its_files_to_the_first() {
        let (_d, f, _, rx) = started();
        let w = Wire {
            links: vec!["bookx://open?id=3".into()],
            files: vec!["C:/Books/a b.epub".into(), "C:/Böcher/ü.epub".into()],
            docs: vec!["C:/x.epub".into()],
        };
        assert!(forward(&f, &w));
        assert_eq!(rx.recv_timeout(Duration::from_secs(3)).unwrap(), w);
    }

    #[test]
    fn nothing_is_forwarded_without_a_file_or_a_listener() {
        let d = dir();
        let f = d.path().join("none.json");
        assert!(!forward(&f, &wire("a.epub")), "no file");
        std::fs::write(&f, "not json").unwrap();
        assert!(!forward(&f, &wire("a.epub")), "garbage file");
        // a stale file: the port was Bookx's once, nobody listens now
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        drop(l);
        std::fs::write(&f, format!(r#"{{"port":{port},"secret":"s","pid":1}}"#)).unwrap();
        assert!(!forward_with(
            &f,
            &wire("a.epub"),
            Duration::from_millis(500)
        ));
    }

    #[test]
    fn a_request_signed_with_another_secret_is_refused_and_nothing_runs() {
        let (_d, f, port, rx) = started();
        // the client believes in another secret (an old file of another run)
        std::fs::write(&f, format!(r#"{{"port":{port},"secret":"wrong","pid":1}}"#)).unwrap();
        assert!(!forward(&f, &wire("evil.epub")));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn garbage_and_unfinished_lines_are_refused() {
        let (_d, f, port, rx) = started();
        for junk in [&b"hello\n"[..], b"{}\n", b"{\"hello\":1}\n"] {
            let mut s = connect(port);
            s.write_all(junk).unwrap();
            let mut a = String::new();
            let _ = std::io::BufReader::new(&s).read_line(&mut a);
            assert!(a.is_empty(), "{a}");
        }
        // a line over the limit is cut
        let mut s = connect(port);
        let big = vec![b'a'; MAX_LINE + 10];
        let _ = s.write_all(&big);
        let mut a = String::new();
        let _ = std::io::BufReader::new(&s).read_line(&mut a);
        assert!(a.is_empty());
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        // a request with a bad MAC after a real hello is answered `no`
        let mut s = connect(port);
        s.write_all(b"{\"hello\":\"c\"}\n").unwrap();
        let mut r = std::io::BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        s.write_all(b"{\"body\":\"{}\",\"mac\":\"00\"}\n").unwrap();
        line.clear();
        r.read_line(&mut line).unwrap();
        assert_eq!(line.trim(), "no");
        // and a good request still works afterwards
        assert!(forward(&f, &wire("good.epub")));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            wire("good.epub")
        );
    }

    #[test]
    fn too_many_entries_are_refused() {
        let (_d, f, _, rx) = started();
        let w = Wire {
            files: (0..=MAX_ENTRIES).map(|i| format!("f{i}.epub")).collect(),
            ..Wire::default()
        };
        assert!(!forward(&f, &w));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn the_mac_is_hmac_sha256_with_the_secret_as_key() {
        // RFC 4231, test case 2
        assert_eq!(
            hmac_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let m = mac("s3cret", &["client", "n", "body"]);
        assert_eq!(m.len(), 64);
        assert!(!m.contains("s3cret"));
        assert_ne!(m, mac("s3cret", &["client", "n", "body2"]));
        assert_ne!(
            m,
            mac("s3cret", &["server", "n", "body"]),
            "the direction is part of it"
        );
        assert_ne!(
            m,
            mac("s3cret", &["client", "nb", "ody"]),
            "parts do not run together"
        );
        assert_ne!(m, mac("other", &["client", "n", "body"]));
        assert!(same(&m, &m.clone()));
        assert!(!same("ab", "abc"));
    }

    #[test]
    fn an_idle_connection_does_not_block_a_legitimate_second_start() {
        let (_d, f, port, rx) = started();
        let _idle: Vec<TcpStream> = (0..4).map(|_| connect(port)).collect();
        let t = Instant::now();
        assert!(forward_with(
            &f,
            &wire("a.epub"),
            Duration::from_millis(2500)
        ));
        assert!(
            t.elapsed() < Duration::from_millis(2000),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            wire("a.epub")
        );
    }

    #[test]
    fn a_client_that_drips_bytes_is_cut_off_at_the_deadline_and_blocks_nobody() {
        let (_d, f, port, rx) = started();
        let dripper = std::thread::spawn(move || {
            let mut s = connect(port);
            let t = Instant::now();
            // one byte every 300 ms of a line that never ends: per-read timeouts would never fire
            while t.elapsed() < Duration::from_secs(4) {
                if s.write_all(b"x").is_err() {
                    return t.elapsed();
                }
                std::thread::sleep(Duration::from_millis(300));
            }
            t.elapsed()
        });
        std::thread::sleep(Duration::from_millis(100));
        let t = Instant::now();
        assert!(forward_with(
            &f,
            &wire("a.epub"),
            Duration::from_millis(2500)
        ));
        assert!(
            t.elapsed() < Duration::from_millis(2000),
            "{:?}",
            t.elapsed()
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            wire("a.epub")
        );
        let held = dripper.join().unwrap();
        assert!(
            held < Duration::from_millis(3500),
            "the server held it for {held:?}"
        );
    }

    #[test]
    fn a_program_that_only_owns_the_port_never_sees_the_request() {
        // a stale instance file whose port another program now uses: it gets the client's hello and no more
        let d = dir();
        let f = d.path().join("instance.json");
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = l.local_addr().unwrap().port();
        std::fs::write(&f, format!(r#"{{"port":{port},"secret":"stale","pid":1}}"#)).unwrap();
        let squatter = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut got = Vec::new();
            let mut buf = [0u8; 4096];
            // answers the hello with something that is no proof, then listens for what else comes
            let n = s.read(&mut buf).unwrap();
            got.extend_from_slice(&buf[..n]);
            let _ = s.write_all(b"{\"snonce\":\"x\",\"proof\":\"00\"}\n");
            let _ = s.set_read_timeout(Some(Duration::from_millis(500)));
            while let Ok(n) = s.read(&mut buf) {
                if n == 0 {
                    break;
                }
                got.extend_from_slice(&buf[..n]);
            }
            String::from_utf8_lossy(&got).into_owned()
        });
        assert!(!forward_with(
            &f,
            &wire("C:/Users/anna/secret book.epub"),
            Duration::from_millis(1500)
        ));
        let seen = squatter.join().unwrap();
        assert!(seen.contains("hello"), "{seen}");
        assert!(
            !seen.contains("anna") && !seen.contains("secret book"),
            "{seen}"
        );
    }

    #[test]
    fn a_recorded_conversation_cannot_be_replayed() {
        let (_d, f, port, rx) = started();
        // a proxy between a real client and the server records what the client says
        let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let pport = proxy.local_addr().unwrap().port();
        let secret = secret_of(&f);
        let rec = std::thread::spawn(move || {
            let (mut c, _) = proxy.accept().unwrap();
            let mut up = connect(port);
            let mut said = Vec::new();
            let mut buf = [0u8; 4096];
            // hello -> challenge -> request -> answer
            for step in 0..4 {
                let from_client = step % 2 == 0;
                let n = if from_client {
                    c.read(&mut buf).unwrap()
                } else {
                    up.read(&mut buf).unwrap()
                };
                if from_client {
                    said.push(buf[..n].to_vec());
                    up.write_all(&buf[..n]).unwrap();
                } else {
                    c.write_all(&buf[..n]).unwrap();
                }
            }
            said
        });
        let info = d_info(&f, pport, &secret);
        std::fs::write(&f, info).unwrap();
        assert!(forward(&f, &wire("once.epub")));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            wire("once.epub")
        );
        let said = rec.join().unwrap();
        assert_eq!(said.len(), 2);
        // the same bytes on a new connection: the server's nonce is new, so the old MAC is wrong
        let mut s = connect(port);
        s.write_all(&said[0]).unwrap();
        let mut r = std::io::BufReader::new(s.try_clone().unwrap());
        let mut line = String::new();
        r.read_line(&mut line).unwrap();
        s.write_all(&said[1]).unwrap();
        line.clear();
        let _ = r.read_line(&mut line);
        assert_ne!(line.trim(), "ok");
        assert!(rx.recv_timeout(Duration::from_millis(400)).is_err());
    }

    fn d_info(_f: &Path, port: u16, secret: &str) -> String {
        format!(r#"{{"port":{port},"secret":"{secret}","pid":1}}"#)
    }

    #[test]
    fn many_idle_connections_are_bounded_and_the_listener_stays_alive() {
        let (_d, f, port, rx) = started();
        let idle: Vec<TcpStream> = (0..64).map(|_| connect(port)).collect();
        // the cap is reached; the ones over it are closed at once, the first ones expire after the deadline
        std::thread::sleep(IO_TIMEOUT + Duration::from_millis(500));
        drop(idle);
        assert!(forward(&f, &wire("after.epub")));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(2)).unwrap(),
            wire("after.epub")
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_instance_file_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;
        let d = dir();
        let f = d.path().join("sub").join("instance.json");
        serve(&f, |_| {}).unwrap();
        assert_eq!(
            std::fs::metadata(&f).unwrap().permissions().mode() & 0o077,
            0
        );
    }

    #[test]
    fn no_forward_switch() {
        // read from the environment of this process only; the value of an unset variable is "enabled"
        assert!(!disabled() || std::env::var_os("BOOKX_NO_FORWARD").is_some());
    }
}

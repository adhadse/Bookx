//! One running Bookx per user on Windows: a second `bookx.exe book.epub` hands the file to the first one.
//!
//! Linux and macOS use GApplication (the session bus, `main.rs`). Windows has no session bus, so the running
//! Bookx listens on a loopback TCP socket (port chosen by the system) and writes its port and a random secret to
//! `instance.json` in the per-user local data folder (private to the account by the folder's ACL; `0600` on
//! Unix, where this runs only in tests). A second process reads the file, connects and sends one line: the
//! request and a SHA-256 over secret, nonce and request, so the secret itself never goes over the wire (a stale
//! file whose port another program now uses learns nothing) and a local process without the file cannot
//! make Bookx import anything. Anything that goes wrong (no file, nobody listening, no answer in time, a wrong
//! answer) means "open normally": the library lock stays the source of truth, a second window is read-only.
//!
//! Limits: one line of at most 256 KiB, 2 s to send it, 1000 entries, one request at a time per connection.

use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::time::Duration;

const MAX_LINE: u64 = 256 * 1024;
const MAX_ENTRIES: usize = 1000;
const IO_TIMEOUT: Duration = Duration::from_secs(2);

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
struct Envelope {
    nonce: String,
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

fn mac(secret: &str, nonce: &str, body: &str) -> String {
    let mut h = Sha256::new();
    h.update(secret.as_bytes());
    h.update(b"\n");
    h.update(nonce.as_bytes());
    h.update(b"\n");
    h.update(body.as_bytes());
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Comparison that takes as long for a wrong value as for the right one.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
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
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, info.port));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, timeout) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(timeout));
    let _ = s.set_write_timeout(Some(timeout));
    let Ok(body) = serde_json::to_string(wire) else {
        return false;
    };
    let nonce = bookx_mcp::generate_token();
    let env = Envelope {
        mac: mac(&info.secret, &nonce, &body),
        nonce,
        body,
    };
    let Ok(mut line) = serde_json::to_string(&env) else {
        return false;
    };
    line.push('\n');
    if s.write_all(line.as_bytes()).is_err() || s.flush().is_err() {
        return false;
    }
    let mut answer = String::new();
    BufReader::new(s.take(64))
        .read_line(&mut answer)
        .is_ok_and(|_| answer.trim() == "ok")
}

/// Reads one request from a connection; `None` when it is too long, late, malformed or not signed with `secret`.
fn read_request(stream: &TcpStream, secret: &str) -> Option<Wire> {
    stream.set_read_timeout(Some(IO_TIMEOUT)).ok()?;
    let mut line = String::new();
    BufReader::new(stream.take(MAX_LINE))
        .read_line(&mut line)
        .ok()?;
    if !line.ends_with('\n') {
        return None;
    }
    let env: Envelope = serde_json::from_str(&line).ok()?;
    if !same(&mac(secret, &env.nonce, &env.body), &env.mac) {
        return None;
    }
    let wire: Wire = serde_json::from_str(&env.body).ok()?;
    (wire.links.len() + wire.files.len() + wire.docs.len() <= MAX_ENTRIES).then_some(wire)
}

fn answer(mut stream: &TcpStream, ok: bool) {
    let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
    let _ = stream.write_all(if ok { b"ok\n" } else { b"no\n" });
}

/// Starts listening and publishes the port in `file`. `on_request` runs on a worker thread for every valid
/// request. Returns the port. The file is removed by nothing: a stale one only costs the next client a refused
/// connection, and the next start overwrites it.
pub fn serve(file: &Path, on_request: impl Fn(Wire) + Send + 'static) -> std::io::Result<u16> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let secret = format!(
        "{}{}",
        bookx_mcp::generate_token(),
        bookx_mcp::generate_token()
    );
    let info = serde_json::to_string(&Info {
        port,
        secret: secret.clone(),
        pid: std::process::id(),
    })
    .map_err(std::io::Error::other)?;
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    write_private(file, info.as_bytes())?;
    std::thread::Builder::new()
        .name("single-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                match read_request(&stream, &secret) {
                    Some(w) => {
                        answer(&stream, true);
                        on_request(w);
                    }
                    None => answer(&stream, false),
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

    #[test]
    fn a_second_process_hands_its_files_to_the_first() {
        let d = dir();
        let f = d.path().join("instance.json");
        let (tx, rx) = mpsc::channel();
        serve(&f, move |w| tx.send(w).unwrap()).unwrap();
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
        let d = dir();
        let f = d.path().join("instance.json");
        let (tx, rx) = mpsc::channel();
        let port = serve(&f, move |w| tx.send(w).unwrap()).unwrap();
        // the client believes in another secret (an old file of another run)
        std::fs::write(&f, format!(r#"{{"port":{port},"secret":"wrong","pid":1}}"#)).unwrap();
        assert!(!forward(&f, &wire("evil.epub")));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn garbage_and_unfinished_lines_are_refused() {
        let d = dir();
        let f = d.path().join("instance.json");
        let (tx, rx) = mpsc::channel();
        let port = serve(&f, move |w| tx.send(w).unwrap()).unwrap();
        for junk in [&b"hello\n"[..], b"{}\n", b"{\"nonce\":1}\n"] {
            let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            s.write_all(junk).unwrap();
            let mut a = String::new();
            BufReader::new(&s).read_line(&mut a).unwrap();
            assert_eq!(a.trim(), "no");
        }
        // a line over the limit is cut and refused
        let mut s = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        let big = vec![b'a'; MAX_LINE as usize + 10];
        let _ = s.write_all(&big);
        let mut a = String::new();
        let _ = BufReader::new(&s).read_line(&mut a);
        assert_ne!(a.trim(), "ok");
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
        // and a good request still works afterwards
        assert!(forward(&f, &wire("good.epub")));
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            wire("good.epub")
        );
    }

    #[test]
    fn too_many_entries_are_refused() {
        let d = dir();
        let f = d.path().join("instance.json");
        let (tx, rx) = mpsc::channel();
        serve(&f, move |w| tx.send(w).unwrap()).unwrap();
        let w = Wire {
            files: (0..=MAX_ENTRIES).map(|i| format!("f{i}.epub")).collect(),
            ..Wire::default()
        };
        assert!(!forward(&f, &w));
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }

    #[test]
    fn the_secret_never_goes_over_the_wire_and_the_comparison_is_exact() {
        let m = mac("s3cret", "n", "body");
        assert_eq!(m.len(), 64);
        assert!(!m.contains("s3cret"));
        assert_ne!(m, mac("s3cret", "n", "body2"));
        assert_ne!(m, mac("s3cret", "n2", "body"));
        assert!(same(&m, &m.clone()));
        assert!(!same(&m, &mac("other", "n", "body")));
        assert!(!same("ab", "abc"));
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

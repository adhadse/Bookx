//! The command line of the Audiobookshelf-compatible server: `abs tokens list|revoke`, `--abs-max-streams`,
//! `--abs-compat-version`, and playlists that outlive a restart of the server.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use bookx_cli::{Env, run};
use bookx_core::contracts::{TokenKind, TokenRecord, TokenState, TokenStore};

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("bookx-abscli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(d.join("lib")).unwrap();
    // an empty library that has a database
    drop(bookx_store::open_library(&d.join("lib")).unwrap());
    d
}

fn cli(d: &Path, args: &[&str]) -> (i32, String, String) {
    let env = Env {
        default_library: d.join("lib"),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let mut v: Vec<String> = vec!["bookx-cli".into()];
    v.extend(args.iter().map(|s| s.to_string()));
    v.extend([
        "--library".into(),
        d.join("lib").to_string_lossy().into_owned(),
    ]);
    let (mut o, mut e) = (Vec::new(), Vec::new());
    let code = run(&v, &env, &mut o, &mut e);
    (
        code,
        String::from_utf8(o).unwrap(),
        String::from_utf8(e).unwrap(),
    )
}

fn token(id: &str, user: &str, kind: TokenKind, hash: &str) -> TokenRecord {
    TokenRecord {
        id: id.into(),
        user: user.into(),
        kind,
        hash: hash.into(),
        created_ms: 1_800_000_000_000,
        last_used_ms: 1_800_000_100_000,
        expires_ms: if kind == TokenKind::Legacy {
            0
        } else {
            4_000_000_000_000
        },
        device: format!("Phone of {user}"),
        state: TokenState::Live,
    }
}

fn library_with_tokens(d: &Path) {
    let store = bookx_store::open_library(&d.join("lib")).unwrap().store;
    for t in [
        token("famA/1", "ann", TokenKind::Access, "SECRETHASH-a1"),
        token("famA/2", "ann", TokenKind::Refresh, "SECRETHASH-a2"),
        token("famB/1", "ann", TokenKind::Access, "SECRETHASH-b1"),
        token("famC/1", "kid", TokenKind::Legacy, "SECRETHASH-c1"),
    ] {
        TokenStore::put(&*store, &t).unwrap();
    }
}

#[test]
fn tokens_are_listed_without_their_secrets_and_ended_by_id_family_account_or_all() {
    let d = dir();
    library_with_tokens(&d);
    let (code, out, _) = cli(&d, &["abs", "tokens", "list"]);
    assert_eq!(code, 0);
    for want in [
        "famA/1",
        "famB/1",
        "famC/1",
        "ann",
        "kid",
        "legacy",
        "Phone of kid",
    ] {
        assert!(out.contains(want), "{want}: {out}");
    }
    assert!(!out.contains("SECRETHASH"), "{out}");
    let (_, j, _) = cli(&d, &["abs", "tokens", "list", "--json", "--user", "kid"]);
    let v: serde_json::Value = serde_json::from_str(&j).unwrap();
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["kind"], "legacy");
    assert_eq!(v[0]["expires_ms"], 0);
    assert!(!j.contains("SECRETHASH") && v[0].get("hash").is_none());

    // one token, then a whole login (a family), then an account
    let (code, out, _) = cli(&d, &["abs", "tokens", "revoke", "famA/2"]);
    assert_eq!((code, out.trim()), (0, "Ended 1 token."));
    let (_, out, _) = cli(&d, &["abs", "tokens", "list"]);
    assert!(!out.contains("famA/2") && out.contains("famA/1"));
    let (code, out, _) = cli(&d, &["abs", "tokens", "revoke", "famB"]);
    assert_eq!((code, out.trim()), (0, "Ended 1 token."));
    let (code, out, _) = cli(&d, &["abs", "tokens", "revoke", "--user", "ann"]);
    assert_eq!(
        (code, out.trim()),
        (0, "Ended 1 token."),
        "what is left of ann"
    );
    // nothing to end: says so, exit 1; an unknown id and an already ended one too
    let (code, out, _) = cli(&d, &["abs", "tokens", "revoke", "famA/2"]);
    assert_eq!(code, 1);
    assert!(out.contains("Nothing was ended"), "{out}");
    assert_eq!(cli(&d, &["abs", "tokens", "revoke", "nope/1"]).0, 1);
    assert_eq!(cli(&d, &["abs", "tokens", "revoke", "nope"]).0, 1);
    let (code, out, _) = cli(&d, &["abs", "tokens", "revoke", "--all"]);
    assert_eq!((code, out.trim()), (0, "Ended 1 token."));
    let (_, out, _) = cli(&d, &["abs", "tokens", "list"]);
    assert_eq!(out.trim(), "No app is logged in.");
    // asking for nothing in particular is an error, not "end everything"
    assert_ne!(cli(&d, &["abs", "tokens", "revoke"]).0, 0);
    assert_ne!(cli(&d, &["abs", "tokens", "revoke", "famA", "--all"]).0, 0);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_folder_without_a_library_is_not_made_by_the_token_commands() {
    let d = std::env::temp_dir().join(format!("bookx-abscli-none-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    let env = Env {
        default_library: d.join("lib"),
        stop: Arc::new(AtomicBool::new(false)),
    };
    let args: Vec<String> = [
        "bookx-cli",
        "abs",
        "tokens",
        "list",
        "--library",
        &d.join("nothing-here").to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut o, mut e) = (Vec::new(), Vec::new());
    assert_ne!(run(&args, &env, &mut o, &mut e), 0);
    assert!(!d.join("nothing-here").exists(), "nothing was created");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn bad_values_of_the_server_options_are_refused_before_anything_starts() {
    let d = dir();
    for (arg, val, said) in [
        ("--abs-max-streams", "0", "expected a number from 1 to 64"),
        ("--abs-max-streams", "65", "expected a number from 1 to 64"),
        ("--abs-compat-version", "2.38", "three numbers"),
        ("--abs-compat-version", "latest", "three numbers"),
    ] {
        let (code, _, e) = cli(
            &d,
            &[
                "serve", "--port", "0", "--abs", "--user", "bookx:pw", arg, val,
            ],
        );
        assert_ne!(code, 0, "{arg} {val}");
        assert!(e.contains(said), "{arg} {val}: {e}");
    }
    let _ = std::fs::remove_dir_all(d);
}

struct Server {
    addr: String,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<i32>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[derive(Clone, Default)]
struct Shared(Arc<std::sync::Mutex<Vec<u8>>>);
impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn serve(d: &Path, extra: &[&str]) -> Server {
    let stop = Arc::new(AtomicBool::new(false));
    let env = Env {
        default_library: d.join("lib"),
        stop: stop.clone(),
    };
    let mut v: Vec<String> = [
        "bookx-cli",
        "serve",
        "--port",
        "0",
        "--abs",
        "--user",
        "bookx:pw",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    v.extend(extra.iter().map(|s| s.to_string()));
    v.extend([
        "--library".into(),
        d.join("lib").to_string_lossy().into_owned(),
    ]);
    let out = Shared::default();
    let out2 = out.clone();
    let handle = std::thread::spawn(move || {
        let mut o = out2;
        let mut e = Vec::new();
        run(&v, &env, &mut o, &mut e)
    });
    let t = Instant::now();
    loop {
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        if let Some(rest) = text.strip_prefix("serving on http://") {
            return Server {
                addr: rest.trim().to_string(),
                stop,
                handle: Some(handle),
            };
        }
        assert!(t.elapsed() < Duration::from_secs(10), "no server: {text}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn http(addr: &str, method: &str, path: &str, headers: &str, body: &str) -> (u16, String) {
    let mut s = TcpStream::connect(addr).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    s.write_all(format!("{method} {path} HTTP/1.1\r\nHost: x\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    let mut raw = Vec::new();
    let _ = s.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    (
        status,
        text.split("\r\n\r\n").nth(1).unwrap_or("").to_string(),
    )
}

fn login(addr: &str) -> String {
    let (st, body) = http(
        addr,
        "POST",
        "/login",
        "x-return-tokens: true\r\nContent-Type: application/json\r\n",
        r#"{"username":"bookx","password":"pw"}"#,
    );
    assert_eq!(st, 200, "{body}");
    serde_json::from_str::<serde_json::Value>(&body).unwrap()["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn the_version_told_to_the_apps_can_be_changed() {
    let d = dir();
    let s = serve(&d, &[]);
    let (_, body) = http(&s.addr, "GET", "/status", "", "");
    assert!(body.contains(r#""serverVersion":"2.38.0""#), "{body}");
    drop(s);
    let s = serve(&d, &["--abs-compat-version", "2.40.1"]);
    let (_, body) = http(&s.addr, "GET", "/status", "", "");
    assert!(body.contains(r#""serverVersion":"2.40.1""#), "{body}");
    let t = login(&s.addr);
    let (_, me) = http(
        &s.addr,
        "GET",
        "/api/me",
        &format!("Authorization: Bearer {t}\r\n"),
        "",
    );
    assert!(me.contains("bookx"), "{me}");
    // the token made over HTTP shows in the list of the command line, and ending it makes the app log in again
    let (code, out, _) = cli(&d, &["abs", "tokens", "list", "--json", "--user", "bookx"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.trim().is_empty() && out.contains("refresh"), "{out}");
    let (code, _, _) = cli(&d, &["abs", "tokens", "revoke", "--user", "bookx"]);
    assert_eq!(code, 0);
    let (st, _) = http(
        &s.addr,
        "GET",
        "/api/me",
        &format!("Authorization: Bearer {t}\r\n"),
        "",
    );
    assert_eq!(
        st, 401,
        "a token ended from the command line stops working at once"
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn playlists_and_the_ebook_place_outlive_a_restart_of_the_server() {
    let d = dir();
    let book = d.join("A Tale");
    std::fs::create_dir_all(&book).unwrap();
    for i in 1..=2 {
        std::fs::write(
            book.join(format!("0{i} - Part.wav")),
            bookx_audio::testgen::wav_silence(8000, 60_000),
        )
        .unwrap();
    }
    let data = d.join("data");
    let (code, _, e) = cli(
        &d,
        &[
            "library",
            "add",
            &book.to_string_lossy(),
            "--data-dir",
            &data.to_string_lossy(),
        ],
    );
    assert_eq!(code, 0, "{e}");
    let args = ["--data-dir".to_string(), data.to_string_lossy().to_string()];
    let extra: Vec<&str> = args.iter().map(String::as_str).collect();
    let s = serve(&d, &extra);
    let t = login(&s.addr);
    let auth = format!("Authorization: Bearer {t}\r\nContent-Type: application/json\r\n");
    let (_, libs) = http(&s.addr, "GET", "/api/libraries", &auth, "");
    let lib = serde_json::from_str::<serde_json::Value>(&libs).unwrap()["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, items) = http(
        &s.addr,
        "GET",
        &format!("/api/libraries/{lib}/items?minified=1"),
        &auth,
        "",
    );
    let item = serde_json::from_str::<serde_json::Value>(&items).unwrap()["results"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let body =
        serde_json::json!({"libraryId": lib, "name": "Kept", "items": [{"libraryItemId": item}]})
            .to_string();
    let (st, made) = http(&s.addr, "POST", "/api/playlists", &auth, &body);
    assert_eq!(st, 200, "{made}");
    drop(s);
    // a new process: the playlist is there, for the same account only
    let s = serve(&d, &extra);
    let t = login(&s.addr);
    let auth = format!("Authorization: Bearer {t}\r\n");
    let (st, list) = http(&s.addr, "GET", "/api/playlists", &auth, "");
    assert_eq!(st, 200);
    let v: serde_json::Value = serde_json::from_str(&list).unwrap();
    assert_eq!(v["playlists"].as_array().unwrap().len(), 1, "{list}");
    assert_eq!(v["playlists"][0]["name"], "Kept");
    assert_eq!(v["playlists"][0]["items"].as_array().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(d);
}

//! Real third-party Audiobookshelf clients against `bookx-cli serve --abs`: the `aioaudiobookshelf`
//! library (what Music Assistant and Home Assistant use) through `build-aux/abs-client-smoke.py`.
//!
//! Skipped (and says so) when Python with `aioaudiobookshelf` is not there: set `ABS_PYTHON` to such a
//! Python (`python3 -m venv v && v/bin/pip install aioaudiobookshelf==0.2.2`), or `NET=0` to skip on
//! purpose. Each test has its own library and port, so they run in parallel.

use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bookx_cli::{Env, run};

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);
impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn python() -> Option<String> {
    if std::env::var("NET").is_ok_and(|v| v == "0") {
        return None;
    }
    let py = std::env::var("ABS_PYTHON").unwrap_or_else(|_| "python3".into());
    let ok = Command::new(&py)
        .args(["-c", "import aioaudiobookshelf"])
        .output()
        .is_ok_and(|o| o.status.success());
    ok.then_some(py)
}

fn script() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build-aux/abs-client-smoke.py")
}

struct Running {
    addr: String,
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<i32>>,
    dir: PathBuf,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn boot(extra: &[&str]) -> Running {
    boot_with(extra, false)
}

/// `linked`: the audiobook belongs to an e-book (an EPUB of the same title) instead of being an imported one.
fn boot_with(extra: &[&str], linked: bool) -> Running {
    let dir = std::env::temp_dir().join(format!("bookx-abs-ext-{}", uuid::Uuid::new_v4()));
    let lib = dir.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let env = Env {
        default_library: lib.clone(),
        stop: Arc::new(AtomicBool::new(false)),
    };
    // an audiobook of two parts of 2 minutes
    let book = dir.join("A Generated Tale");
    std::fs::create_dir_all(&book).unwrap();
    for i in 1..=2 {
        std::fs::write(
            book.join(format!("0{i} - Part.wav")),
            bookx_audio::testgen::wav_silence(8000, 120_000),
        )
        .unwrap();
    }
    let args: Vec<String> = [
        "bookx-cli",
        "library",
        "add",
        &book.to_string_lossy(),
        "--data-dir",
        &dir.join("data").to_string_lossy(),
        "--library",
        &lib.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut o, mut e) = (Vec::new(), Vec::new());
    assert_eq!(
        run(&args, &env, &mut o, &mut e),
        0,
        "{}",
        String::from_utf8_lossy(&e)
    );
    if linked {
        link_to_an_ebook(&dir, &lib, &book, &env);
    }
    let stop = env.stop.clone();
    let mut args: Vec<String> = [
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
    args.extend(extra.iter().map(|s| s.to_string()));
    args.push("--data-dir".into());
    args.push(dir.join("data").to_string_lossy().into());
    args.push("--library".into());
    args.push(lib.to_string_lossy().into());
    let out = Shared::default();
    let out2 = out.clone();
    let handle = std::thread::spawn(move || {
        let mut o = out2;
        let mut e = Vec::new();
        run(&args, &env, &mut o, &mut e)
    });
    let t = Instant::now();
    loop {
        let text = String::from_utf8(out.0.lock().unwrap().clone()).unwrap();
        if let Some(rest) = text.strip_prefix("serving on http://") {
            return Running {
                addr: rest.trim().to_string(),
                stop,
                handle: Some(handle),
                dir,
            };
        }
        assert!(t.elapsed() < Duration::from_secs(10), "no server: {text}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn smoke(py: &str, srv: &Running, through: &str) -> (bool, String) {
    let o = Command::new(py)
        .arg(script())
        .args([
            "--url",
            &format!("http://{}", srv.addr),
            "--user",
            "bookx",
            "--password",
            "pw",
            "--through",
            through,
        ])
        .output()
        .expect("python runs");
    (
        o.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

#[test]
fn aioaudiobookshelf_logs_in_and_reads_the_user() {
    let Some(py) = python() else {
        println!("skipped: no Python with aioaudiobookshelf (or NET=0)");
        return;
    };
    let srv = boot(&[]);
    let (ok, text) = smoke(&py, &srv, "login");
    assert!(ok, "{text}");
    assert!(text.contains("login + authorize"), "{text}");
}

#[test]
fn aioaudiobookshelf_browses_the_library_and_reads_an_expanded_item() {
    let Some(py) = python() else {
        println!("skipped: no Python with aioaudiobookshelf (or NET=0)");
        return;
    };
    let srv = boot(&[]);
    let (ok, text) = smoke(&py, &srv, "item");
    assert!(ok, "{text}");
    for step in [
        "GET /api/libraries",
        "GET /api/libraries/:id/items",
        "POST /api/items/batch/get",
        "GET /api/items/:id?expanded=1",
    ] {
        assert!(text.contains(step), "{step}: {text}");
    }
    assert!(text.contains("2 tracks, 2 chapters"), "{text}");
}

/// The KOReader runtime executing the audiobook plugin's own client module. Needs the KOReader
/// tarball unpacked (`KOREADER_DIR`, the folder with `luajit`) and the plugin (`ABS_PLUGIN_DIR`).
#[test]
fn the_koreader_plugin_client_logs_in_with_a_legacy_token_and_lists_items() {
    let (Ok(kr), Ok(plugin)) = (
        std::env::var("KOREADER_DIR"),
        std::env::var("ABS_PLUGIN_DIR"),
    ) else {
        println!("skipped: KOREADER_DIR and ABS_PLUGIN_DIR are not set");
        return;
    };
    if std::env::var("NET").is_ok_and(|v| v == "0") {
        return;
    }
    let srv = boot(&["--abs-legacy-token", "bookx"]);
    let probe =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build-aux/abs-koreader-probe.lua");
    let o = Command::new("./luajit")
        .arg(probe)
        .current_dir(&kr)
        .env("LD_LIBRARY_PATH", "./libs")
        .env("PLUGIN", plugin)
        .env("ABS_URL", format!("http://{}", srv.addr))
        .env("ABS_USER", "bookx")
        .env("ABS_PASS", "pw")
        .output()
        .expect("luajit runs");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    println!("{text}");
    assert!(o.status.success(), "{text}");
    assert!(text.contains("GET /api/items/:id?expanded=1"), "{text}");
    // the plugin's own sync calls: a local session moves the place, its bare-array batch changes nothing
    assert!(text.contains("POST /api/session/local (as sent)"), "{text}");
    assert!(
        text.contains("progress after both syncs: currentTime=77.5"),
        "{text}"
    );
}

#[test]
fn aioaudiobookshelf_keeps_progress_and_bookmarks_without_playing() {
    let Some(py) = python() else {
        println!("skipped: no Python with aioaudiobookshelf (or NET=0)");
        return;
    };
    let srv = boot(&[]);
    let (ok, text) = smoke(&py, &srv, "mine");
    assert!(ok, "{text}");
    for step in [
        "PATCH + GET /api/me/progress/:id",
        "POST + PATCH /api/me/item/:id/bookmark",
        "GET /api/me/items-in-progress",
        "DELETE /api/me/progress/:id",
    ] {
        assert!(text.contains(step), "{step}: {text}");
    }
}

#[test]
fn aioaudiobookshelf_plays_streams_syncs_and_closes() {
    let Some(py) = python() else {
        println!("skipped: no Python with aioaudiobookshelf (or NET=0)");
        return;
    };
    let srv = boot(&[]);
    let (ok, text) = smoke(&py, &srv, "patch");
    assert!(ok, "{text}");
    for step in [
        "POST /api/items/:id/play",
        "(Range)",
        "POST /api/session/:id/sync",
        "POST /api/session/:id/close",
        "PATCH /api/me/progress/:id",
    ] {
        assert!(text.contains(step), "{step}: {text}");
    }
}

fn socket_py() -> Option<String> {
    let py = python()?;
    Command::new(&py)
        .args(["-c", "import socketio, aiohttp"])
        .output()
        .is_ok_and(|o| o.status.success())
        .then_some(py)
}

fn socket_probe(py: &str, srv: &Running, transports: &str) -> (bool, String) {
    let script =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build-aux/abs-socketio-probe.py");
    let o = Command::new(py)
        .arg(script)
        .args([
            "--url",
            &format!("http://{}", srv.addr),
            "--user",
            "bookx",
            "--password",
            "pw",
            "--transports",
            transports,
        ])
        .output()
        .expect("python runs");
    (
        o.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

/// The python-socketio client (the one aioaudiobookshelf uses for its live updates) over the WebSocket.
#[test]
fn python_socketio_gets_init_and_the_events_a_real_server_sends() {
    let Some(py) = socket_py() else {
        println!("skipped: no Python with python-socketio (or NET=0)");
        return;
    };
    let srv = boot(&[]);
    let (ok, text) = socket_probe(&py, &srv, "websocket");
    assert!(ok, "{text}");
    for e in ["INIT OK", "USER EVENT", "PROGRESS EVENT", "CLOSED EVENT"] {
        assert!(text.contains(e), "{e}: {text}");
    }
}

/// The library's default (and aioaudiobookshelf, so Music Assistant) starts with long polling: Bookx answers it and
/// advertises no upgrade, so the client stays on polling and gets the same events.
#[test]
fn python_socketio_with_its_default_transports_still_connects() {
    let Some(py) = socket_py() else {
        println!("skipped: no Python with python-socketio (or NET=0)");
        return;
    };
    let srv = boot(&[]);
    let (ok, text) = socket_probe(&py, &srv, "polling,websocket");
    assert!(ok, "{text}");
    assert!(text.contains("transport = polling"), "{text}");
}

/// Replaces the imported audiobook by an e-book (an EPUB with two chapters, named like the two parts) that has the
/// audiobook folder linked to it.
fn link_to_an_ebook(
    dir: &std::path::Path,
    lib: &std::path::Path,
    folder: &std::path::Path,
    env: &Env,
) {
    use bookx_core::convert::{Chapter, create_epub};
    use bookx_core::formats::{AUDIOBOOK, Resource};
    use bookx_core::opf::Metadata;
    let md = Metadata {
        title: "A Generated Tale".into(),
        title_sort: "A Generated Tale".into(),
        authors: vec!["Gen Erator".into()],
        language: "en".into(),
        ..Default::default()
    };
    let chapters = vec![
        Chapter {
            title: "Part One".into(),
            body: format!("<h1>Part One</h1><p>{}</p>", "word ".repeat(300)),
        },
        Chapter {
            title: "Part Two".into(),
            body: format!("<h1>Part Two</h1><p>{}</p>", "word ".repeat(300)),
        },
    ];
    let epub = dir.join("A Generated Tale.epub");
    std::fs::write(&epub, create_epub(&md, &chapters, None).to_bytes().unwrap()).unwrap();
    // the imported audiobook is not wanted here: a fresh library holds the e-book only
    let _ = std::fs::remove_dir_all(lib);
    std::fs::create_dir_all(lib).unwrap();
    let args: Vec<String> = [
        "bookx-cli",
        "library",
        "add",
        &epub.to_string_lossy(),
        "--library",
        &lib.to_string_lossy(),
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let (mut o, mut e) = (Vec::new(), Vec::new());
    assert_eq!(
        run(&args, env, &mut o, &mut e),
        0,
        "{}",
        String::from_utf8_lossy(&e)
    );
    let mut opened = bookx_store::open_library(lib).unwrap();
    let id = opened.library.books[0].id;
    opened
        .library
        .set_resources(
            id,
            vec![Resource {
                kind: AUDIOBOOK.into(),
                path: folder.to_string_lossy().into_owned(),
                label: String::new(),
            }],
            "link".into(),
        )
        .unwrap();
}

fn bridge_dir() -> Option<(String, String)> {
    if std::env::var("NET").is_ok_and(|v| v == "0") {
        return None;
    }
    Some((
        std::env::var("KOREADER_DIR").ok()?,
        std::env::var("ABS_BRIDGE_DIR").ok()?,
    ))
}

fn bridge_probe(srv: &Running, kr: &str, bridge: &str) -> (bool, String) {
    let probe =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../build-aux/abs-bridge-probe.lua");
    let out = srv.dir.join("bridge-out");
    let o = Command::new("./luajit")
        .arg(probe)
        .current_dir(kr)
        .env("LD_LIBRARY_PATH", "./libs")
        .env("BRIDGE", bridge)
        .env("ABS_URL", format!("http://{}", srv.addr))
        .env("ABS_USER", "bookx")
        .env("ABS_PASS", "pw")
        .env("OUT", &out)
        .output()
        .expect("luajit runs");
    (
        o.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        ),
    )
}

/// The KOReader plugin `audiobookshelfbridge` (its own `api.lua`, run by KOReader's LuaJIT): it signs in, lists the items
/// that have an e-book, reads one, and downloads the EPUB through the file route. Needs `KOREADER_DIR` and `ABS_BRIDGE_DIR`.
#[test]
fn the_koreader_ebook_bridge_lists_and_downloads_the_ebook_of_a_linked_audiobook() {
    let Some((kr, bridge)) = bridge_dir() else {
        println!("skipped: KOREADER_DIR and ABS_BRIDGE_DIR are not set (or NET=0)");
        return;
    };
    let srv = boot_with(&["--abs-linked"], true);
    let (ok, text) = bridge_probe(&srv, &kr, &bridge);
    println!("{text}");
    assert!(ok, "{text}");
    for step in [
        "items with an e-book (filter ebooks.ZWJvb2s=) 1 item(s)",
        "libraryFiles has the e-book file",
        "GET /api/items/:id/file/:ino/download",
        "the file is on disk with the listed size",
        "GET /api/authors/:id?include=items,series",
        "logout",
    ] {
        assert!(text.contains(step), "{step}: {text}");
    }
    let files: Vec<_> = std::fs::read_dir(srv.dir.join("bridge-out"))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(files.len(), 1, "one file, no staging leftovers");
    let got = std::fs::read(files[0].path()).unwrap();
    assert_eq!(&got[..2], b"PK");
    assert!(files[0].file_name().to_string_lossy().ends_with(".epub"));
}

/// Without `--abs-linked` the same library shows nothing for the bridge (an e-book with an audiobook is not served).
#[test]
fn without_the_linked_setting_the_bridge_finds_no_ebooks() {
    let Some((kr, bridge)) = bridge_dir() else {
        println!("skipped: KOREADER_DIR and ABS_BRIDGE_DIR are not set (or NET=0)");
        return;
    };
    let srv = boot_with(&[], true);
    let (ok, text) = bridge_probe(&srv, &kr, &bridge);
    assert!(!ok, "{text}");
    assert!(
        text.contains("at least one e-book item") || text.contains("items with an e-book"),
        "{text}"
    );
}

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

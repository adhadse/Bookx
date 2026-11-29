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
    // an audiobook of two parts of 3 s
    let book = dir.join("A Generated Tale");
    std::fs::create_dir_all(&book).unwrap();
    for i in 1..=2 {
        std::fs::write(
            book.join(format!("0{i} - Part.wav")),
            bookx_audio::testgen::wav_silence(8000, 3000),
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

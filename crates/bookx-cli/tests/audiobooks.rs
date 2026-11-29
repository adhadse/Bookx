//! `bookx-cli audiobooks list|progress` on a library with an audiobook and saved places. Each test has its own sandbox.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bookx_cli::{Env, run};
use bookx_core::contracts::{ListenBookmark, ListenState, ListenStore};

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let dir = std::env::temp_dir().join(format!("bookx-cli-ab-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox { dir }
    }
    fn lib(&self) -> PathBuf {
        self.dir.join("lib")
    }
    fn data(&self) -> String {
        self.dir.join("data").to_string_lossy().into_owned()
    }
    fn cli(&self, args: &[&str]) -> (i32, String, String) {
        let mut v = vec!["bookx-cli".to_string()];
        v.extend(args.iter().map(|s| s.to_string()));
        v.push("--library".into());
        v.push(self.lib().to_string_lossy().into_owned());
        let env = Env {
            default_library: self.lib(),
            stop: Arc::new(AtomicBool::new(false)),
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(&v, &env, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }
    /// A library with one audiobook (two parts of 10 s) and, when `listened`, a saved place for "" and "ann".
    fn seeded(&self, listened: bool) -> (u64, PathBuf) {
        let audio = self.dir.join("A Tale");
        std::fs::create_dir_all(&audio).unwrap();
        for i in 1..=2 {
            std::fs::write(
                audio.join(format!("0{i}.wav")),
                bookx_audio::testgen::wav_silence(8000, 10_000),
            )
            .unwrap();
        }
        let mut o = bookx_store::open_library(&self.lib()).unwrap();
        let id =
            bookx_audiobooks::import_now(&mut o.library, &audio, &self.dir.join("data")).unwrap();
        if listened {
            let st = |pos| ListenState {
                position_ms: pos,
                speed: 1.5,
                finished: false,
                updated_ms: 1_700_000_000_000,
                device: String::new(),
            };
            o.store.put_state("", id, &st(15_000)).unwrap();
            o.store.put_state("ann", id, &st(5_000)).unwrap();
            o.store
                .put_bookmark(
                    "",
                    id,
                    &ListenBookmark {
                        id: "b1".into(),
                        position_ms: 7000,
                        note: "good".into(),
                        created_ms: 1,
                    },
                )
                .unwrap();
        }
        (id, audio)
    }
}

fn json(s: &str) -> serde_json::Value {
    serde_json::from_str(s).unwrap()
}

#[test]
fn list_shows_the_audiobook_with_its_length_and_place() {
    let sb = Sandbox::new();
    let (id, _) = sb.seeded(true);
    let (code, out, _) = sb.cli(&["audiobooks", "list", "--data-dir", &sb.data()]);
    assert_eq!(code, 0);
    assert!(out.contains("A Tale") && out.contains("[0:00:20]"), "{out}");
    assert!(out.contains("at 0:00:15 (75 %)"), "{out}");
    let (_, out, _) = sb.cli(&["audiobooks", "list", "--json", "--data-dir", &sb.data()]);
    let v = json(&out);
    assert_eq!(v[0]["id"], id);
    assert_eq!(v[0]["duration_ms"], 20_000);
    assert_eq!(v[0]["position_ms"], 15_000);
    assert_eq!(v[0]["speed"], 1.5);
    assert_eq!(v[0]["chapters"], 2);
    assert_eq!(v[0]["available"], true);
    assert!(
        v[0].get("bookmarks").is_none(),
        "list does not carry bookmarks"
    );
}

#[test]
fn progress_reports_one_book_a_user_and_the_bookmarks() {
    let sb = Sandbox::new();
    let (id, _) = sb.seeded(true);
    let id_s = id.to_string();
    let (code, out, _) = sb.cli(&[
        "audiobooks",
        "progress",
        &id_s,
        "--json",
        "--data-dir",
        &sb.data(),
    ]);
    assert_eq!(code, 0);
    let v = json(&out);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert_eq!(v[0]["progress"], 0.75);
    assert_eq!(v[0]["bookmarks"][0]["note"], "good");
    let (_, out, _) = sb.cli(&[
        "audiobooks",
        "progress",
        "--user",
        "ann",
        "--json",
        "--data-dir",
        &sb.data(),
    ]);
    let v = json(&out);
    assert_eq!(v[0]["position_ms"], 5000);
    assert_eq!(v[0]["bookmarks"].as_array().unwrap().len(), 0);
    let (_, out, _) = sb.cli(&["audiobooks", "progress", "--data-dir", &sb.data()]);
    assert!(out.contains("(75 %)"), "{out}");
}

#[test]
fn nothing_listened_and_unknown_books_say_so() {
    let sb = Sandbox::new();
    let (id, _) = sb.seeded(false);
    let (code, out, _) = sb.cli(&["audiobooks", "progress", "--data-dir", &sb.data()]);
    assert_eq!((code, out.trim()), (0, "Nothing listened to yet."));
    let (code, out, _) = sb.cli(&[
        "audiobooks",
        "progress",
        &id.to_string(),
        "--data-dir",
        &sb.data(),
    ]);
    assert_eq!(code, 0);
    assert!(!out.contains(" at "), "no place yet: {out}");
    let (code, _, err) = sb.cli(&["audiobooks", "progress", "999", "--data-dir", &sb.data()]);
    assert_eq!(code, 2);
    assert!(err.contains("book 999 has no audiobook"), "{err}");
}

#[test]
fn a_library_without_audiobooks_or_without_a_catalogue() {
    let sb = Sandbox::new();
    let (code, _, err) = sb.cli(&["audiobooks", "list"]);
    assert_eq!(code, 2);
    assert!(err.contains("no library"), "{err}");
    drop(bookx_store::open_library(&sb.lib()).unwrap());
    let (code, out, _) = sb.cli(&["audiobooks", "list", "--data-dir", &sb.data()]);
    assert_eq!((code, out.trim()), (0, "No audiobooks."));
}

#[test]
fn missing_audio_is_listed_and_the_place_is_kept() {
    let sb = Sandbox::new();
    let (_, audio) = sb.seeded(true);
    std::fs::remove_dir_all(audio).unwrap();
    let (code, out, _) = sb.cli(&["audiobooks", "list", "--data-dir", &sb.data()]);
    assert_eq!(code, 0);
    assert!(
        out.contains("[audio missing]") && out.contains("at 0:00:15"),
        "{out}"
    );
}

#[test]
fn the_commands_change_nothing() {
    let sb = Sandbox::new();
    let (id, _) = sb.seeded(true);
    let before = {
        let o = bookx_store::open_library(&sb.lib()).unwrap();
        (
            o.store.state("", id),
            o.store.bookmarks("", id),
            o.library.books.len(),
        )
    };
    sb.cli(&["audiobooks", "list", "--data-dir", &sb.data()]);
    sb.cli(&["audiobooks", "progress", "--data-dir", &sb.data()]);
    let o = bookx_store::open_library(&sb.lib()).unwrap();
    assert_eq!(
        (
            o.store.state("", id),
            o.store.bookmarks("", id),
            o.library.books.len()
        ),
        before
    );
}

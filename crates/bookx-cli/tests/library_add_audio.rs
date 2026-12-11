//! `bookx-cli library add` with audio: folders, files, zips, mixed folders, duplicates, damaged audio, Opus, `--json`, and the
//! same catalogue entry as the app's import. Each test has its own sandbox, so they run in parallel.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bookx_audio::testgen::wav_silence;
use bookx_cli::{Env, run};
use bookx_core::convert::{Chapter, create_epub};
use bookx_core::opf::Metadata;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../bookx-audio/tests/fixtures");

struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new() -> Sandbox {
        let dir = std::env::temp_dir().join(format!("bookx-cli-add-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox { dir }
    }
    fn path(&self, p: &str) -> PathBuf {
        self.dir.join(p)
    }
    fn lib(&self) -> PathBuf {
        self.path("lib")
    }
    fn data(&self) -> String {
        self.path("data").to_string_lossy().into_owned()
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
    /// `library add` with the sandbox's data folder.
    fn add(&self, paths: &[&Path], extra: &[&str]) -> (i32, String, String) {
        let data = self.data();
        let ps: Vec<String> = paths
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect();
        let mut a: Vec<&str> = vec!["library", "add"];
        a.extend(ps.iter().map(|s| s.as_str()));
        a.extend(["--data-dir", &data]);
        a.extend(extra);
        self.cli(&a)
    }
    fn list(&self) -> serde_json::Value {
        let (code, out, _) =
            self.cli(&["audiobooks", "list", "--json", "--data-dir", &self.data()]);
        assert_eq!(code, 0);
        serde_json::from_str(&out).unwrap()
    }
    /// A folder of `n` chapters of 2 s, optionally spread over CD1/CD2.
    fn chapters(&self, name: &str, n: usize, cds: bool) -> PathBuf {
        let d = self.path(name);
        for i in 0..n {
            let sub = if cds {
                format!("CD{}", i % 2 + 1)
            } else {
                String::new()
            };
            let dir = d.join(sub);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join(format!("{:02} - Part.wav", i + 1)),
                wav_silence(8000, 2000),
            )
            .unwrap();
        }
        d
    }
    fn epub(&self, rel: &str, title: &str) -> PathBuf {
        let md = Metadata {
            title: title.into(),
            title_sort: title.into(),
            authors: vec!["Ann".into()],
            language: "en".into(),
            ..Default::default()
        };
        let ch = vec![Chapter {
            title: "One".into(),
            body: "<h1>One</h1><p>Text.</p>".into(),
        }];
        let p = self.path(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, create_epub(&md, &ch, None).to_bytes().unwrap()).unwrap();
        p
    }
    fn zip(&self, name: &str, entries: &[(&str, Vec<u8>)]) -> PathBuf {
        let p = self.path(name);
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            for (n, b) in entries {
                w.start_file(*n, o).unwrap();
                w.write_all(b).unwrap();
            }
            w.finish().unwrap();
        }
        std::fs::write(&p, buf.into_inner()).unwrap();
        p
    }
    fn books(&self) -> usize {
        let (_, out, _) = self.cli(&["library", "list", "--json"]);
        serde_json::from_str::<serde_json::Value>(&out).map_or(0, |v| v.as_array().unwrap().len())
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(FIXTURES).join(name)
}

#[test]
fn a_folder_of_chapters_with_cd_folders_is_one_audiobook() {
    let sb = Sandbox::new();
    let d = sb.chapters("My Tale", 4, true);
    let (code, out, _) = sb.add(&[&d], &[]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("added #1:") && out.contains("1 added, 0 duplicate(s), 0 failed"),
        "{out}"
    );
    let l = sb.list();
    assert_eq!(l.as_array().unwrap().len(), 1);
    assert_eq!(
        (
            l[0]["title"].as_str(),
            l[0]["parts"].as_u64(),
            l[0]["own"].as_bool()
        ),
        (Some("My Tale"), Some(4), Some(true))
    );
    assert_eq!(l[0]["duration_ms"], 8000);
    let (_, info, _) = sb.cli(&["library", "info", "1", "--json"]);
    assert!(info.contains("Audiobook"), "tagged as an audiobook: {info}");
}

#[test]
fn a_single_file_of_each_kind_is_an_audiobook() {
    let sb = Sandbox::new();
    std::fs::create_dir_all(sb.path("in")).unwrap();
    let wav = sb.path("in/Solo.wav");
    std::fs::write(&wav, wav_silence(8000, 1000)).unwrap();
    let m4b = sb.path("in/Big Book.m4b");
    std::fs::copy(fixture("tiny.m4b"), &m4b).unwrap();
    let mp3 = sb.path("in/Tune.mp3");
    std::fs::copy(fixture("tiny_notag.mp3"), &mp3).unwrap();
    let (code, out, err) = sb.add(&[&wav, &m4b, &mp3], &[]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("3 added"), "{out}");
    let l = sb.list();
    let titles: Vec<&str> = l
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["title"].as_str().unwrap())
        .collect();
    assert!(
        titles.contains(&"Solo") && titles.contains(&"Tiny Tale") && titles.contains(&"Tune"),
        "{titles:?}"
    );
    let m = l
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["title"] == "Tiny Tale")
        .unwrap();
    assert_eq!(m["authors"][0], "Ann Author", "the tags give the author");
}

#[test]
fn a_zip_of_chapters_is_unpacked_into_the_data_folder_and_a_second_add_leaves_nothing_behind() {
    let sb = Sandbox::new();
    let z = sb.zip(
        "Zipped Tale.zip",
        &[
            ("a/01.wav", wav_silence(8000, 1000)),
            ("a/02.wav", wav_silence(8000, 1000)),
        ],
    );
    let (code, out, _) = sb.add(&[&z], &[]);
    assert_eq!(code, 0, "{out}");
    let l = sb.list();
    let src = l[0]["source"].as_str().unwrap().to_string();
    assert!(
        Path::new(&src).starts_with(Path::new(&sb.data()).join("unpacked")),
        "{src}"
    );
    assert_eq!(l[0]["parts"], 2);
    let unpacked = || std::fs::read_dir(sb.path("data/unpacked")).unwrap().count();
    assert_eq!(unpacked(), 1);
    let (code, out, _) = sb.add(&[&z], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("duplicate of #1"), "{out}");
    assert_eq!(unpacked(), 1, "the duplicate's unpacking was removed again");
    let (_, out, _) = sb.add(&[&z], &["--allow-duplicates"]);
    assert!(out.contains("added #2"), "{out}");
}

#[test]
fn a_zip_with_a_path_that_climbs_out_is_refused_or_its_entry_skipped() {
    let sb = Sandbox::new();
    // only an escaping entry: no audiobook, so it is tried as a book and fails; nothing is written anywhere
    let evil = sb.zip("evil.zip", &[("../outside.wav", wav_silence(8000, 1000))]);
    let (code, _, err) = sb.add(&[&evil], &[]);
    assert_eq!(code, 1);
    assert!(err.contains("failed:") && err.contains("evil.zip"), "{err}");
    assert!(!sb.path("outside.wav").exists() && !sb.path("data/outside.wav").exists());
    assert_eq!(sb.books(), 0);
    // a good entry next to an escaping one: the escaping one is skipped, the book is made
    let mixed = sb.zip(
        "mixed.zip",
        &[
            ("../outside.wav", wav_silence(8000, 1000)),
            ("ok/01.wav", wav_silence(8000, 1000)),
        ],
    );
    let (code, out, _) = sb.add(&[&mixed], &[]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(sb.list()[0]["parts"], 1);
    assert!(!sb.path("outside.wav").exists() && !sb.path("data/outside.wav").exists());
    assert!(!sb.path("data/unpacked/outside.wav").exists());
}

#[test]
fn a_mixed_folder_imports_the_ebooks_as_books_and_the_chapter_folder_as_one_audiobook() {
    let sb = Sandbox::new();
    sb.epub("shelf/Dune.epub", "Dune");
    sb.epub("shelf/more/Emma.epub", "Emma");
    sb.chapters("shelf/Narrated Tale", 3, true);
    let (code, out, err) = sb.add(&[&sb.path("shelf")], &["-r"]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("3 added"), "{out}");
    assert_eq!(sb.books(), 3);
    let l = sb.list();
    assert_eq!(
        l.as_array().unwrap().len(),
        1,
        "only the chapter folder is an audiobook"
    );
    assert_eq!(
        (l[0]["title"].as_str(), l[0]["parts"].as_u64()),
        (Some("Narrated Tale"), Some(3))
    );
    // without -r only what lies directly in the folder is looked at
    let sb2 = Sandbox::new();
    sb2.epub("shelf/Dune.epub", "Dune");
    sb2.epub("shelf/more/Emma.epub", "Emma");
    sb2.chapters("shelf/Narrated Tale", 3, false);
    let (_, out, _) = sb2.add(&[&sb2.path("shelf")], &[]);
    assert!(out.contains("1 added"), "{out}");
}

#[test]
fn loose_audio_next_to_ebooks_is_not_added_and_the_note_says_so() {
    let sb = Sandbox::new();
    sb.epub("shelf/Dune.epub", "Dune");
    std::fs::write(sb.path("shelf/01.mp3"), b"x").unwrap();
    std::fs::write(sb.path("shelf/02.mp3"), b"x").unwrap();
    let (code, out, err) = sb.add(&[&sb.path("shelf")], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("1 added"), "{out}");
    assert!(err.contains("2 audio file(s) lie next to e-books"), "{err}");
    assert_eq!(sb.list().as_array().unwrap().len(), 0);
}

#[test]
fn duplicates_are_refused_and_allowed_on_request() {
    let sb = Sandbox::new();
    let d = sb.chapters("Dup Tale", 2, false);
    assert_eq!(sb.add(&[&d], &[]).0, 0);
    let (code, out, _) = sb.add(&[&d], &[]);
    assert_eq!(code, 0);
    assert!(
        out.contains("duplicate of #1") && out.contains("0 added, 1 duplicate(s)"),
        "{out}"
    );
    assert_eq!(sb.list().as_array().unwrap().len(), 1);
    let (_, out, _) = sb.add(&[&d], &["--allow-duplicates"]);
    assert!(out.contains("added #2"), "{out}");
    assert_eq!(sb.list().as_array().unwrap().len(), 2);
}

#[test]
fn damaged_audio_fails_with_its_reason_and_changes_nothing() {
    let sb = Sandbox::new();
    let good = sb.chapters("Good Tale", 1, false);
    assert_eq!(sb.add(&[&good], &[]).0, 0);
    let bad = sb.path("junk.mp3");
    std::fs::write(&bad, b"this is not audio").unwrap();
    let before = sb.cli(&["library", "dump"]).1;
    let (code, out, err) = sb.add(&[&bad], &[]);
    assert_eq!(code, 1);
    assert!(
        err.starts_with("failed: ") && err.contains("junk.mp3: "),
        "{err}"
    );
    assert!(
        err.trim().len() > "failed: junk.mp3: ".len() + 10,
        "a real reason, not just a count: {err}"
    );
    assert!(out.contains("0 added, 0 duplicate(s), 1 failed"), "{out}");
    assert_eq!(
        sb.cli(&["library", "dump"]).1,
        before,
        "the library is as it was"
    );
    // a failure does not stop the others
    let (code, out, _) = sb.add(&[&bad, &sb.chapters("Next Tale", 1, false)], &[]);
    assert_eq!(code, 1);
    assert!(out.contains("1 added, 0 duplicate(s), 1 failed"), "{out}");
}

#[test]
fn opus_is_added_and_listed_with_a_note_that_it_cannot_be_played() {
    let sb = Sandbox::new();
    std::fs::create_dir_all(sb.path("Opus Tale")).unwrap();
    std::fs::copy(fixture("tiny.opus"), sb.path("Opus Tale/01.opus")).unwrap();
    let (code, out, err) = sb.add(&[&sb.path("Opus Tale")], &[]);
    assert_eq!(code, 0, "{out}{err}");
    assert!(
        err.contains("1 Opus file(s) are listed but Bookx cannot play them yet"),
        "{err}"
    );
    assert_eq!(sb.list()[0]["parts"], 1);
}

#[test]
fn json_has_one_row_per_path() {
    let sb = Sandbox::new();
    let d = sb.chapters("Json Tale", 1, false);
    let e = sb.epub("Dune.epub", "Dune");
    let bad = sb.path("bad.mp3");
    std::fs::write(&bad, b"nope").unwrap();
    let (code, out, _) = sb.add(&[&d, &e, &bad, &d], &["--json"]);
    assert_eq!(code, 1);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    let rows = v.as_array().unwrap();
    assert_eq!(rows.len(), 4);
    let key = |i: usize, k: &str| rows[i][k].clone();
    assert_eq!(
        (key(0, "kind"), key(0, "status"), key(0, "id")),
        ("audiobook".into(), "added".into(), 1.into())
    );
    assert_eq!(
        (key(1, "kind"), key(1, "status")),
        ("book".into(), "added".into())
    );
    assert_eq!(
        (key(2, "kind"), key(2, "status")),
        ("audiobook".into(), "failed".into())
    );
    assert!(rows[2]["error"].as_str().unwrap().len() > 5 && rows[2]["id"].is_null());
    assert_eq!(
        (key(3, "status"), key(3, "id")),
        ("duplicate".into(), 1.into())
    );
    assert!(rows[0]["notes"].as_array().unwrap().is_empty() && rows[0]["error"].is_null());
    assert!(rows[0]["path"].as_str().unwrap().ends_with("Json Tale"));
}

#[test]
fn json_carries_the_opus_note_on_stderr_and_in_the_row() {
    let sb = Sandbox::new();
    std::fs::create_dir_all(sb.path("O")).unwrap();
    std::fs::copy(fixture("tiny.opus"), sb.path("O/01.opus")).unwrap();
    let (code, out, err) = sb.add(&[&sb.path("O")], &["--json"]);
    assert_eq!(code, 0);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert!(v[0]["notes"][0].as_str().unwrap().contains("Opus"));
    assert!(err.contains("Opus"), "{err}");
}

#[test]
fn the_cli_makes_the_same_catalogue_entry_as_the_apps_import() {
    let cli = Sandbox::new();
    let d = cli.chapters("Same Tale", 3, true);
    assert_eq!(cli.add(&[&d], &[]).0, 0);
    // the app's path: the shared importer on a second library, same audio, same data folder
    let app = Sandbox::new();
    {
        let mut o = bookx_store::open_library(&app.lib()).unwrap();
        bookx_audiobooks::import_now(&mut o.library, &d, &app.path("data")).unwrap();
    }
    let (a, b) = (cli.list(), {
        let (_, out, _) = app.cli(&["audiobooks", "list", "--json", "--data-dir", &app.data()]);
        serde_json::from_str::<serde_json::Value>(&out).unwrap()
    });
    assert_eq!(a, b);
    let rows = |sb: &Sandbox| {
        let o = bookx_store::open_library(&sb.lib()).unwrap();
        let book = o.library.get(1).unwrap().clone();
        (book.meta, book.resources, book.formats, book.file)
    };
    assert_eq!(rows(&cli), rows(&app));
}

#[test]
fn bad_arguments_are_clear() {
    let sb = Sandbox::new();
    let (code, _, err) = sb.cli(&["library", "add"]);
    assert_eq!(code, 2);
    assert!(err.contains("give at least one file or folder"), "{err}");
    let (code, _, err) = sb.add(&[&sb.path("nothing-here")], &[]);
    assert_eq!(code, 2);
    assert!(err.contains("does not exist"), "{err}");
    // a folder with nothing to add, and a zip with no audio
    std::fs::create_dir_all(sb.path("empty")).unwrap();
    let (code, out, _) = sb.add(&[&sb.path("empty")], &[]);
    assert_eq!(code, 0);
    assert!(out.contains("0 added"), "{out}");
    let z = sb.zip("text.zip", &[("a.txt", b"x".to_vec())]);
    let (code, _, err) = sb.add(&[&z], &[]);
    assert_eq!(code, 1);
    assert!(err.contains("failed:"), "{err}");
}

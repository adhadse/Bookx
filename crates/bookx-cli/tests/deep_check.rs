//! `bookx-cli check --deep` with the deterministic test engine (`--engine mock`): the whole command, no KOReader
//! needed. The real engine is covered in `crates/bookx-probe/tests/koreader_e2e.rs`. Every test has its own cache
//! folder (the variable is overridden for the test's own thread), so they run in parallel.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use bookx_cli::{Env, override_var, run};
use bookx_editing::testepub::{self, clean_epub3, to_bytes};

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "bookx-deepcheck-{tag}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(cache: &Path, args: &[&str]) -> (i32, String, String) {
    override_var("BOOKX_PROBE_CACHE", Some(cache.to_str().unwrap()));
    override_var("BOOKX_KOREADER_DIR", None);
    let mut v = vec!["bookx-cli".to_string(), "check".to_string()];
    v.extend(args.iter().map(|s| s.to_string()));
    let env = Env {
        default_library: std::env::temp_dir().join("bookx-deepcheck-unused-lib"),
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

fn good_book(d: &Path) -> PathBuf {
    let p = d.join("good.epub");
    std::fs::write(&p, to_bytes(&clean_epub3())).unwrap();
    p
}

fn bad_font_book(d: &Path, name: &str) -> PathBuf {
    let mut f = clean_epub3();
    testepub::set(
        &mut f,
        "OEBPS/fonts/f.ttf",
        b"\0\x01\0\0 BOOKX-PROBE-HANG".to_vec(),
    );
    let p = d.join(name);
    std::fs::write(&p, to_bytes(&f)).unwrap();
    p
}

#[test]
fn a_good_book_passes_deep_check() {
    let d = dir("good");
    let book = good_book(&d);
    let (code, out, _) = cli(&d, &["--deep", "--engine", "mock", book.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("0 error(s)"), "{out}");
    assert!(out.contains("Opens fine in the test engine"), "{out}");
}

#[test]
fn a_bad_font_is_reported_in_plain_words_and_exits_1() {
    let d = dir("bad");
    let book = bad_font_book(&d, "bad.epub");
    let (code, out, _) = cli(&d, &["--deep", "--engine", "mock", book.to_str().unwrap()]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("Hangs the test engine"), "{out}");
    assert!(
        out.contains(
            "Removing the font OEBPS/fonts/f.ttf fixes it, referenced from OEBPS/style.css line 2"
        ),
        "{out}"
    );
    assert!(out.contains("Fix: remove the @font-face rule"), "{out}");
}

#[test]
fn json_output_has_the_structural_check_and_the_deep_report() {
    let d = dir("json");
    let book = bad_font_book(&d, "bad.epub");
    let (code, out, _) = cli(
        &d,
        &[
            "--deep",
            "--engine",
            "mock",
            "--json",
            book.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 1);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["errors"], 0);
    assert_eq!(v["deep"]["verdict"], "problem");
    assert_eq!(v["deep"]["outcome"]["kind"], "timeout");
    assert_eq!(
        v["deep"]["culprits"][0]["part"]["path"],
        "OEBPS/fonts/f.ttf"
    );
    assert_eq!(v["deep"]["fixes"][0]["action"], "remove_font_face");
    assert!(
        v["deep"]["text"]
            .as_str()
            .unwrap()
            .contains("Removing the font")
    );
    assert_eq!(v["deep"]["cached"], false);
}

#[test]
fn fix_writes_a_repaired_copy_that_passes_a_normal_check_and_a_deep_check() {
    let d = dir("fix");
    let book = bad_font_book(&d, "bad.epub");
    let out_path = d.join("repaired.epub");
    let (code, out, _) = cli(
        &d,
        &[
            "--deep",
            "--engine",
            "mock",
            "--fix",
            out_path.to_str().unwrap(),
            book.to_str().unwrap(),
        ],
    );
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("tested again and opens fine"), "{out}");
    assert!(out.contains("Repaired copy written to"), "{out}");
    assert!(out_path.is_file());
    // the original is untouched
    assert!(std::fs::read(&book).unwrap().len() > 100);
    let (code, out, _) = cli(&d, &[out_path.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("0 error(s)"), "{out}");
    let (code, out, _) = cli(
        &d,
        &["--deep", "--engine", "mock", out_path.to_str().unwrap()],
    );
    assert_eq!(code, 0, "{out}");
}

#[test]
fn results_are_remembered_by_file_hash_and_can_be_bypassed() {
    let d = dir("cache");
    let book = bad_font_book(&d, "bad.epub");
    let args = ["--deep", "--engine", "mock", book.to_str().unwrap()];
    let (_, first, _) = cli(&d, &args);
    assert!(!first.contains("remembered"), "{first}");
    let (code, second, _) = cli(&d, &args);
    assert_eq!(code, 1);
    assert!(second.contains("(remembered result)"), "{second}");
    // the same bytes under another name hit the cache too
    let copy = d.join("copy.epub");
    std::fs::copy(&book, &copy).unwrap();
    let (_, third, _) = cli(&d, &["--deep", "--engine", "mock", copy.to_str().unwrap()]);
    assert!(third.contains("(remembered result)"), "{third}");
    let (_, fresh, _) = cli(
        &d,
        &[
            "--deep",
            "--engine",
            "mock",
            "--no-cache",
            book.to_str().unwrap(),
        ],
    );
    assert!(!fresh.contains("remembered"), "{fresh}");
}

#[test]
fn a_finding_becomes_an_instant_warning_in_the_plain_check() {
    let d = dir("sig");
    let book = bad_font_book(&d, "bad.epub");
    // nothing known yet
    let (_, before, _) = cli(&d, &[book.to_str().unwrap()]);
    assert!(!before.contains("Deep Check"), "{before}");
    let (code, _, _) = cli(&d, &["--deep", "--engine", "mock", book.to_str().unwrap()]);
    assert_eq!(code, 1);
    // the same font in another book is flagged without running any engine
    let other = bad_font_book(&d, "other.epub");
    let (code, out, _) = cli(&d, &[other.to_str().unwrap()]);
    assert_eq!(code, 0, "a warning, not an error: {out}");
    assert!(out.contains("warning: OEBPS/fonts/f.ttf"), "{out}");
    assert!(out.contains("found earlier by Deep Check"), "{out}");
}

// Deep Check runs KOReader's Linux build: elsewhere it reports that it is unavailable instead
#[cfg(unix)]
#[test]
fn missing_engine_with_no_download_is_a_clear_message_and_exit_2() {
    let d = dir("nodl");
    let book = good_book(&d);
    let (code, out, _) = cli(&d, &["--deep", "--no-download", book.to_str().unwrap()]);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("KOReader is not installed"), "{out}");
    assert!(out.contains("--no-download"), "{out}");
    let (code, out, _) = cli(
        &d,
        &["--deep", "--no-download", "--json", book.to_str().unwrap()],
    );
    assert_eq!(code, 2);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(v["deep"]["verdict"], "unavailable");
}

#[test]
fn deep_options_need_deep_and_unknown_engines_are_refused() {
    let d = dir("args");
    let book = good_book(&d);
    let (code, _, err) = cli(&d, &["--fix", "x.epub", book.to_str().unwrap()]);
    assert_eq!(code, 2);
    assert!(err.contains("--deep"), "{err}");
    let (code, _, err) = cli(
        &d,
        &["--deep", "--engine", "nickel", book.to_str().unwrap()],
    );
    assert_eq!(code, 2);
    assert!(err.contains("nickel"), "{err}");
}

#[test]
fn a_broken_file_is_an_error_not_a_hang() {
    let d = dir("broken");
    let p = d.join("not.epub");
    std::fs::write(&p, b"definitely not a zip").unwrap();
    let (code, _, err) = cli(&d, &["--deep", "--engine", "mock", p.to_str().unwrap()]);
    assert_ne!(code, 0);
    assert!(err.contains("error"), "{err}");
}

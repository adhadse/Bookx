//! End-to-end proof with the real KOReader. Skipped (returns at once) unless an engine is installed:
//! set `BOOKX_KOREADER_DIR` to an unpacked `lib/koreader`, or install it once with
//! `bookx-cli check --deep` (which downloads it into the cache folder, see `docs/deep-check-design.md`).
//! `NET=0` never downloads; nothing here touches the network.

use std::path::PathBuf;
use std::time::Duration;

use bookx_core::archive::Archive;
use bookx_editing::testepub::{clean_epub3, to_bytes};
use bookx_probe::cancel::Cancel;
use bookx_probe::diagnose::{Options, diagnose};
use bookx_probe::engine::Engine;
use bookx_probe::install::{Install, find_installed};
use bookx_probe::koreader::KoreaderEngine;
use bookx_probe::outcome::{Limits, Outcome};
use bookx_probe::report::{FixAction, Role, Verdict, render_text};
use bookx_probe::runner::Isolation;
use bookx_probe::testgen::bomb_font_book;

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("bookx-probe-e2e-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cache_dir() -> PathBuf {
    std::env::var_os("BOOKX_PROBE_CACHE")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache/bookx/deep-check"))
        })
        .unwrap_or_default()
}

/// The scratch folder of an engine made by [`engine`]: its name is on the command line of every process it starts.
fn scratch_of(e: &KoreaderEngine) -> String {
    e.scratch().to_string_lossy().into_owned()
}

fn engine(name: &str) -> Option<KoreaderEngine> {
    let install = match std::env::var_os("BOOKX_KOREADER_DIR") {
        Some(d) => Install::from_dir(&PathBuf::from(d)).ok()?,
        None => find_installed(&cache_dir())?,
    };
    Some(KoreaderEngine::new(install, scratch(name)))
}

fn limits(secs: u64) -> Limits {
    Limits {
        timeout: Duration::from_secs(secs),
        ..Limits::default()
    }
}

fn stray_processes(marker: &str) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Ok(cmd) = std::fs::read(e.path().join("cmdline")) {
                let cmd = String::from_utf8_lossy(&cmd).replace('\0', " ");
                if cmd.contains(marker) {
                    let alive = std::fs::read_to_string(e.path().join("stat"))
                        .map(|s| {
                            !s.rsplit(')')
                                .next()
                                .unwrap_or("")
                                .trim_start()
                                .starts_with('Z')
                        })
                        .unwrap_or(false);
                    if alive {
                        out.push(format!("{name}: {cmd}"));
                    }
                }
            }
        }
    }
    out
}

#[test]
fn a_healthy_book_opens_and_reports_pages() {
    let Some(e) = engine("healthy") else { return };
    let dir = scratch("healthy-book");
    let p = dir.join("b.epub");
    std::fs::write(&p, to_bytes(&clean_epub3())).unwrap();
    match e.probe(&p, &limits(20), &Cancel::new()) {
        Outcome::Ok { pages, ms } => assert!(pages >= 1 && ms < 20_000, "{pages} {ms}"),
        o => panic!("{o:?}"),
    }
}

#[test]
fn the_bomb_font_hangs_the_real_renderer_and_nothing_survives() {
    let Some(e) = engine("hang") else { return };
    let dir = scratch("hang-book");
    let p = dir.join("hang-marker-book.epub");
    std::fs::write(&p, bomb_font_book(8, 9, 1)).unwrap();
    let t = std::time::Instant::now();
    let o = e.probe(&p, &limits(4), &Cancel::new());
    assert!(matches!(o, Outcome::Timeout { .. }), "{o:?}");
    assert!(t.elapsed() < Duration::from_secs(10));
    // no luajit of this probe is left (the work folder name contains our pid)
    let marker = scratch_of(&e);
    std::thread::sleep(Duration::from_millis(100));
    assert!(
        stray_processes(&marker).is_empty(),
        "{:?}",
        stray_processes(&marker)
    );
}

#[test]
fn the_whole_chain_finds_the_font_and_the_repaired_book_passes() {
    let Some(e) = engine("chain") else { return };
    let mut o = Options::new(scratch("chain-work"));
    o.timeout = Duration::from_secs(5);
    o.step_timeout = Duration::from_secs(5);
    o.jobs = 3;
    let bytes = bomb_font_book(8, 9, 3);
    let d = diagnose(&bytes, &e, &o, &Cancel::new(), &|_| {}).unwrap();
    let r = &d.report;
    assert_eq!(r.verdict, Verdict::Problem, "{}", render_text(r));
    assert!(matches!(r.outcome, Outcome::Timeout { .. }));
    let primary: Vec<_> = r
        .culprits
        .iter()
        .filter(|c| c.role == Role::Primary)
        .collect();
    assert_eq!(primary.len(), 1, "{}", render_text(r));
    assert_eq!(primary[0].part.path, "OEBPS/fonts/f.otf");
    // the stylesheet that loads the font is an alternative fix, not the cause
    assert!(
        r.culprits
            .iter()
            .any(|c| c.role == Role::Alternative && c.part.path == "OEBPS/style.css")
    );
    assert!(
        matches!(r.fixes[0], FixAction::RemoveFontFace { line: 1, .. }),
        "{:?}",
        r.fixes
    );
    assert!(
        matches!(r.fix_outcome, Some(Outcome::Ok { .. })),
        "{:?}",
        r.fix_outcome
    );
    assert!(!r.flaky);
    let text = render_text(r);
    assert!(
        text.contains("Hangs KOReader") && text.contains("OEBPS/style.css line 1"),
        "{text}"
    );
    // the repaired file passes on its own, too
    let fixed = d.repaired.unwrap();
    let p = scratch("chain-fixed").join("fixed.epub");
    std::fs::write(&p, fixed.to_bytes().unwrap()).unwrap();
    assert!(e.probe(&p, &limits(20), &Cancel::new()).is_ok());
    assert!(Archive::from_bytes(std::fs::read(&p).unwrap()).is_ok());
    assert!(stray_processes(&scratch_of(&e)).is_empty());
}

#[test]
fn a_cheaper_bomb_is_slow_not_hung() {
    let Some(e) = engine("slow") else { return };
    // 5^9 calls per glyph: finishes, but visibly slower than the same book without the font
    let dir = scratch("slow-book");
    let slow = dir.join("slow.epub");
    let quick = dir.join("quick.epub");
    std::fs::write(&slow, bomb_font_book(5, 9, 1)).unwrap();
    std::fs::write(&quick, bomb_font_book(1, 1, 1)).unwrap();
    let (Outcome::Ok { ms: s, .. }, Outcome::Ok { ms: q, .. }) = (
        e.probe(&slow, &limits(30), &Cancel::new()),
        e.probe(&quick, &limits(30), &Cancel::new()),
    ) else {
        panic!("both books must open");
    };
    assert!(s > q, "{s} ms vs {q} ms");
}

#[test]
fn many_probes_leave_no_processes_and_no_folders() {
    let Some(e) = engine("many") else { return };
    let dir = scratch("many-book");
    let p = dir.join("b.epub");
    std::fs::write(&p, bomb_font_book(8, 9, 1)).unwrap();
    let scratch_dir = scratch("many-scratch");
    let e = KoreaderEngine::new(e.install().clone(), scratch_dir.clone());
    let runs = if std::env::var_os("BOOKX_PROBE_LONG").is_some() {
        100
    } else {
        6
    };
    for i in 0..runs {
        let o = e.probe(&p, &limits(1), &Cancel::new());
        assert!(matches!(o, Outcome::Timeout { .. }), "run {i}: {o:?}");
    }
    assert!(stray_processes(&scratch_dir.to_string_lossy()).is_empty());
    assert_eq!(
        std::fs::read_dir(scratch_dir).unwrap().count(),
        0,
        "work folders must be removed"
    );
}

#[test]
fn without_namespaces_the_process_group_alone_still_leaves_nothing() {
    let Some(e) = engine("nons") else { return };
    let dir = scratch("nons-book");
    let p = dir.join("b.epub");
    std::fs::write(&p, bomb_font_book(8, 9, 1)).unwrap();
    let scratch_dir = scratch("nons-scratch");
    let e = KoreaderEngine::new(e.install().clone(), scratch_dir.clone())
        .with_isolation(Isolation::Off);
    for i in 0..8 {
        let o = e.probe(&p, &limits(1), &Cancel::new());
        assert!(matches!(o, Outcome::Timeout { .. }), "run {i}: {o:?}");
    }
    assert!(stray_processes(&scratch_dir.to_string_lossy()).is_empty());
    assert_eq!(std::fs::read_dir(scratch_dir).unwrap().count(), 0);
}

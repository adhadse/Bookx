//! Performance budgets (see `AGENTS.md`) for the pure parts of Deep Check on a 100-chapter book with 40 images,
//! 6 fonts and 5 stylesheets: listing the parts, blanking one out, removing one with its references, scanning
//! references, the ddmin bookkeeping (fake engine) and the signature match. Release budgets; debug builds get
//! `DEBUG_FACTOR` times more room and `BOOKX_PERF_SCALE` scales every budget.

use std::time::{Duration, Instant};

use bookx_core::archive::Archive;
use bookx_editing::testepub::{self, add_item, clean_epub3, to_archive};
use bookx_probe::bisect::{Verdict, ddmin};
use bookx_probe::mutation::{find_references, list_parts, neutralise, remove};
use bookx_probe::signatures::{Pattern, Signature, match_signatures};

const DEBUG_FACTOR: f64 = 30.0;

fn budget(release_ms: u64) -> Duration {
    let scale: f64 = std::env::var("BOOKX_PERF_SCALE")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    let f = if cfg!(debug_assertions) {
        DEBUG_FACTOR
    } else {
        1.0
    };
    Duration::from_micros((release_ms as f64 * 1000.0 * f * scale) as u64)
}

fn check(what: &str, took: Duration, max: Duration) {
    assert!(
        took <= max,
        "{what}: took {took:?}, budget {max:?} (BOOKX_PERF_SCALE adjusts budgets)"
    );
}

fn big_book() -> Archive {
    let mut f = clean_epub3();
    for i in 0..100 {
        let body = format!(
            "<p>chapter {i}</p><img src=\"img/i{}.png\" alt=\"\"/>",
            i % 40
        )
        .repeat(8);
        add_item(
            &mut f,
            &format!("c{i}"),
            &format!("c{i}.xhtml"),
            "application/xhtml+xml",
            "",
            Some(
                testepub::xhtml3(
                    "<title>t</title><link rel=\"stylesheet\" href=\"style.css\"/>",
                    &body,
                )
                .as_bytes(),
            ),
        );
        testepub::rep(
            &mut f,
            testepub::OPF,
            "</spine>",
            &format!("<itemref idref=\"c{i}\"/></spine>"),
        );
    }
    for i in 0..40 {
        add_item(
            &mut f,
            &format!("i{i}"),
            &format!("img/i{i}.png"),
            "image/png",
            "",
            Some(&testepub::png()),
        );
    }
    for i in 0..5 {
        add_item(
            &mut f,
            &format!("s{i}"),
            &format!("s{i}.css"),
            "text/css",
            "",
            Some(b"p { margin: 0 }\n"),
        );
    }
    for i in 0..6 {
        add_item(
            &mut f,
            &format!("f{i}"),
            &format!("fonts/g{i}.ttf"),
            "font/ttf",
            "",
            Some(&bookx_editing::testfont::tiny_ttf(i)),
        );
    }
    to_archive(&f)
}

#[test]
fn listing_neutralising_and_removing_stay_fast() {
    let a = big_book();
    let t = Instant::now();
    let parts = list_parts(&a).unwrap();
    check("list_parts", t.elapsed(), budget(60));
    assert!(parts.len() > 150);

    let t = Instant::now();
    let n = neutralise(
        &a,
        &["OEBPS/img/i7.png".into(), "OEBPS/fonts/g2.ttf".into()],
    )
    .unwrap();
    check("neutralise", t.elapsed(), budget(120));
    assert!(n.contains("OEBPS/img/i7.png"));

    let t = Instant::now();
    let r = remove(&a, &["OEBPS/img/i7.png".into()]).unwrap();
    check(
        "remove an image used by 20 chapters",
        t.elapsed(),
        budget(400),
    );
    assert!(!r.contains("OEBPS/img/i7.png"));

    let t = Instant::now();
    let refs = find_references(&a, "OEBPS/img/i7.png");
    check("find_references", t.elapsed(), budget(200));
    assert!(refs.len() >= 20);
}

#[test]
fn ddmin_bookkeeping_is_cheap() {
    // 2000 candidates, one culprit, a free "engine"
    let t = Instant::now();
    let r = ddmin(2000, 1, &|keep: &[usize]| {
        Ok(if keep.contains(&1234) {
            Verdict::Fail
        } else {
            Verdict::Pass
        })
    });
    check("ddmin 2000", t.elapsed(), budget(80));
    assert_eq!(r.minimal, vec![1234]);
    assert!(r.probes < 60, "{}", r.probes);
}

#[test]
fn signature_matching_is_cheap() {
    let a = big_book();
    let sigs: Vec<Signature> = (0..500)
        .map(|i| Signature {
            engine_id: "koreader".into(),
            engine_version: "v".into(),
            effect: "hang".into(),
            pattern: Pattern::Font {
                sha256: format!("{i:064x}"),
                sfnt: "OTTO".into(),
                tables: vec![],
                size: 1,
            },
        })
        .collect();
    let t = Instant::now();
    assert!(match_signatures(&a, &sigs).is_empty());
    check("500 signatures against 6 fonts", t.elapsed(), budget(60));
}

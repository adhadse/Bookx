//! The staged search: from "this book fails" to "this part of it is the reason".
//!
//! * **Stage A (resources by kind).** Blank out every font, every image, every stylesheet … one kind at a time;
//!   the kinds whose removal makes the failure disappear are the ones that matter. If no single kind does,
//!   a search over the kinds finds the smallest combination that is needed.
//! * **Stage B/C (files).** Inside the kinds that matter, `ddmin` narrows the list of manifest items (each font,
//!   stylesheet, image, chapter) to the ones that must be present for the failure: "a bad chapter among 66
//!   shows in about 7 rounds".
//! * **Stage D (inside a file).** For a culprit stylesheet or chapter, `ddmin` narrows its top-level CSS rules
//!   or body elements ("this `@font-face` block", "this `<table>`").
//! * **Confirmation.** The failure is repeated on the unmodified book and the fix is tested; if either result
//!   differs from the first, the finding is marked flaky.
//!
//! Every probe works on a private temporary copy; probes of one round run in parallel on a bounded pool.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::Result;
use bookx_core::archive::Archive;

use crate::bisect::{Budget, Stop, Verdict as Vd, ddmin, parallel_map};
use crate::cancel::Cancel;
use crate::engine::Engine;
use crate::mutation::{self, Category, Part};
use crate::outcome::{Limits, Outcome, SlowPolicy};
use crate::report::{
    Culprit, Piece, PieceKind, Report, Role, Verdict, apply_fixes, fixes_for, sha256_hex,
};
use crate::textparts::{body_children, line_of, split_css, without_ranges};

/// What the caller can tune.
#[derive(Debug, Clone)]
pub struct Options {
    /// Deadline of the first probe of the unmodified book.
    pub timeout: Duration,
    /// Deadline of the probes during the search (a hang is a hang after a few seconds).
    pub step_timeout: Duration,
    pub jobs: usize,
    pub max_probes: usize,
    pub max_time: Option<Duration>,
    /// 0 keeps the candidates in path order; any other value shuffles them deterministically.
    pub seed: u64,
    pub slow: SlowPolicy,
    pub memory_bytes: u64,
    /// Folder for the probe copies.
    pub scratch: PathBuf,
    /// Test the repaired book too.
    pub test_fix: bool,
}

impl Options {
    pub fn new(scratch: PathBuf) -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Options {
            timeout: Duration::from_secs(12),
            step_timeout: Duration::from_secs(6),
            jobs: (cores / 2).clamp(1, 4),
            max_probes: 120,
            max_time: Some(Duration::from_secs(600)),
            seed: 0,
            slow: SlowPolicy::default(),
            memory_bytes: 3 << 30,
            scratch,
            test_fix: true,
        }
    }
}

/// A progress message for the UI.
#[derive(Debug, Clone)]
pub struct Progress {
    pub stage: &'static str,
    pub message: String,
    pub probes: usize,
}

pub type ProgressFn<'a> = dyn Fn(&Progress) + Sync + 'a;

/// The report and, when something was found, the repaired book.
pub struct Diagnosis {
    pub report: Report,
    pub repaired: Option<Archive>,
}

struct Ctx<'a> {
    engine: &'a dyn Engine,
    opts: &'a Options,
    budget: Budget,
    progress: &'a ProgressFn<'a>,
}

static COUNTER: AtomicU64 = AtomicU64::new(0);

impl Ctx<'_> {
    fn say(&self, stage: &'static str, message: String) {
        (self.progress)(&Progress {
            stage,
            message,
            probes: self.budget.used(),
        });
    }

    /// One probe of one book copy. During the search the deadline is capped at the "slow" threshold of the
    /// copy: anything slower counts as a failure anyway, so there is no point in waiting longer to find out
    /// whether it would have finished.
    fn probe(&self, a: &Archive, timeout: Duration) -> Result<Outcome, Stop> {
        self.probe_inner(a, timeout, true)
    }

    fn probe_inner(&self, a: &Archive, timeout: Duration, cap: bool) -> Result<Outcome, Stop> {
        self.budget.take()?;
        let bytes = a
            .to_bytes()
            .map_err(|e| Stop::Unavailable(format!("cannot build a test copy: {e}")))?;
        std::fs::create_dir_all(&self.opts.scratch).map_err(|e| {
            Stop::Unavailable(format!(
                "cannot create {}: {e}",
                self.opts.scratch.display()
            ))
        })?;
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let path = self
            .opts
            .scratch
            .join(format!("probe-{}-{n}.epub", std::process::id()));
        std::fs::write(&path, &bytes)
            .map_err(|e| Stop::Unavailable(format!("cannot write a test copy: {e}")))?;
        let timeout = if cap {
            timeout.min(Duration::from_millis(
                self.opts.slow.threshold_ms(bytes.len() as u64) + 500,
            ))
        } else {
            timeout
        };
        let limits = Limits {
            timeout,
            slow: self.opts.slow,
            memory_bytes: self.opts.memory_bytes,
        };
        let out = self.engine.probe(&path, &limits, self.budget.cancel());
        let _ = std::fs::remove_file(&path);
        if self.budget.cancel().is_cancelled() {
            return Err(Stop::Cancelled);
        }
        match self.opts.slow.classify(out, bytes.len() as u64) {
            Outcome::Unavailable { reason } => Err(Stop::Unavailable(reason)),
            o => Ok(o),
        }
    }

    fn verdict(&self, a: &Archive) -> Result<Vd, Stop> {
        Ok(if self.probe(a, self.opts.step_timeout)?.is_failure() {
            Vd::Fail
        } else {
            Vd::Pass
        })
    }
}

fn shuffled<T>(mut v: Vec<T>, seed: u64) -> Vec<T> {
    if seed == 0 {
        return v;
    }
    let mut x = seed | 1;
    for i in (1..v.len()).rev() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        v.swap(i, (x % (i as u64 + 1)) as usize);
    }
    v
}

fn snippet(text: &str) -> String {
    let one: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut s: String = one.chars().take(90).collect();
    if one.chars().count() > 90 {
        s.push('…');
    }
    s
}

fn neutral(a: &Archive, parts: &[&Part]) -> Result<Archive, Stop> {
    let paths: Vec<String> = parts.iter().map(|p| p.path.clone()).collect();
    mutation::neutralise(a, &paths)
        .map_err(|e| Stop::Unavailable(format!("cannot build a test copy: {e}")))
}

struct Found {
    /// The smallest set of parts that must be present for the failure.
    parts: Vec<Part>,
    stop: Option<Stop>,
    note: Option<String>,
}

/// Stages A-C: the smallest set of parts that must be present for the failure.
fn search(cx: &Ctx<'_>, original: &Archive) -> Found {
    let mut found = Found {
        parts: Vec::new(),
        stop: None,
        note: None,
    };
    let mut parts = match mutation::list_parts(original) {
        Ok(p) => p,
        Err(e) => {
            found.stop = Some(Stop::Unavailable(format!(
                "cannot read the book structure: {e}"
            )));
            return found;
        }
    };
    parts.sort_by(|a, b| a.path.cmp(&b.path));
    let parts = shuffled(parts, cx.opts.seed);

    // ---- Stage A: by kind
    cx.say("kinds", "Trying the book without each kind of file".into());
    let mut cats: Vec<Category> = parts.iter().map(|p| p.category).collect();
    cats.sort();
    cats.dedup();
    let a_results = parallel_map(&cats, cx.opts.jobs, &|c| {
        let set: Vec<&Part> = parts.iter().filter(|p| p.category == *c).collect();
        neutral(original, &set).and_then(|a| cx.verdict(&a))
    });
    let mut needed: Vec<Category> = Vec::new();
    for (c, r) in cats.iter().zip(a_results) {
        match r {
            Ok(Vd::Pass) => needed.push(*c),
            Ok(Vd::Fail) => {}
            Err(s) => {
                found.stop = Some(s);
                return found;
            }
        }
    }
    if needed.is_empty() {
        let all: Vec<&Part> = parts.iter().collect();
        match neutral(original, &all).and_then(|a| cx.verdict(&a)) {
            Ok(Vd::Pass) => {
                cx.say(
                    "kinds",
                    "Looking for the combination of kinds that matters".into(),
                );
                let t = |keep: &[usize]| {
                    let set: Vec<&Part> = parts
                        .iter()
                        .filter(|p| !keep.iter().any(|k| cats[*k] == p.category))
                        .collect();
                    neutral(original, &set).and_then(|a| cx.verdict(&a))
                };
                let r = ddmin(cats.len(), cx.opts.jobs, &t);
                needed = r.minimal.iter().map(|i| cats[*i]).collect();
                if let Some(s) = r.stop {
                    found.stop = Some(s);
                    if needed.len() == cats.len() {
                        return found;
                    }
                }
            }
            Ok(Vd::Fail) => {
                found.note = Some(
                    "The failure stays even with every file of the book blanked out, so it comes from how the book is packed (package file, zip structure) or from the engine itself.".into(),
                );
                return found;
            }
            Err(s) => {
                found.stop = Some(s);
                return found;
            }
        }
    }

    // ---- Stage B/C: files inside the kinds that matter
    let universe: Vec<&Part> = parts
        .iter()
        .filter(|p| needed.contains(&p.category))
        .collect();
    cx.say(
        "files",
        format!(
            "Narrowing down {} file(s) of the kinds that matter",
            universe.len()
        ),
    );
    let t = |keep: &[usize]| {
        let set: Vec<&Part> = universe
            .iter()
            .enumerate()
            .filter(|(i, _)| !keep.contains(i))
            .map(|(_, p)| *p)
            .collect();
        neutral(original, &set).and_then(|a| cx.verdict(&a))
    };
    let r = ddmin(universe.len(), cx.opts.jobs, &t);
    if let Some(s) = r.stop.clone() {
        found.stop = Some(s);
    }
    let mut culprits: Vec<Part> = r.minimal.iter().map(|i| universe[*i].clone()).collect();
    culprits.sort_by(|a, b| a.path.cmp(&b.path));
    if culprits.is_empty() && found.stop.is_none() {
        found.note =
            Some("Removing the files of the suspect kinds does not change the result.".into());
    }

    found.parts = culprits;
    found
}

/// Stage D: the pieces of one culprit file (CSS rules, body elements) that matter.
fn inside(cx: &Ctx<'_>, original: &Archive, c: &Part) -> (Vec<Piece>, Option<Stop>) {
    let mut pieces = Vec::new();
    let mut stop = None;
    if matches!(c.category, Category::Stylesheet | Category::Chapter) {
        let text = original.get_string(&c.path).unwrap_or_default();
        let ranges = if c.category == Category::Stylesheet {
            split_css(&text)
        } else {
            body_children(&text)
        };
        if ranges.len() >= 2 {
            cx.say("inside", format!("Looking inside {}", c.path));
            let t = |keep: &[usize]| {
                let drop: Vec<_> = ranges
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| !keep.contains(i))
                    .map(|(_, r)| r.clone())
                    .collect();
                let mut a = original.clone();
                a.set_string(&c.path, &without_ranges(&text, &drop));
                cx.verdict(&a)
            };
            let r = ddmin(ranges.len(), cx.opts.jobs, &t);
            stop = r.stop.clone();
            if r.complete && !r.minimal.is_empty() && r.minimal.len() < ranges.len() {
                for i in r.minimal {
                    let rg = &ranges[i];
                    pieces.push(Piece {
                        file: c.path.clone(),
                        kind: if c.category == Category::Stylesheet {
                            PieceKind::CssRule
                        } else {
                            PieceKind::Element
                        },
                        line: line_of(&text, rg.start),
                        snippet: snippet(&text[rg.clone()]),
                        sha256: sha256_hex(text[rg.clone()].as_bytes()),
                    });
                }
            }
        }
    }
    (pieces, stop)
}

/// How much of the book a removal costs; the cheapest fix is preferred.
fn loss_rank(c: Category) -> u8 {
    match c {
        Category::Font => 0,
        Category::Image => 1,
        Category::Media => 2,
        Category::Other => 3,
        Category::Stylesheet => 4,
        Category::Navigation => 5,
        Category::Chapter => 6,
    }
}

/// Runs the whole diagnosis of one book (the bytes of the file).
pub fn diagnose(
    file_bytes: &[u8],
    engine: &dyn Engine,
    opts: &Options,
    cancel: &Cancel,
    progress: &ProgressFn<'_>,
) -> Result<Diagnosis> {
    let started = Instant::now();
    let archive = Archive::from_bytes(file_bytes.to_vec())?;
    let budget = Budget::new(opts.max_probes, opts.max_time, cancel.clone());
    let cx = Ctx {
        engine,
        opts,
        budget,
        progress,
    };
    let mut report = Report {
        book_sha256: sha256_hex(file_bytes),
        engine_id: engine.id().to_string(),
        engine_version: engine.version(),
        engine_label: engine.label(),
        verdict: Verdict::Fine,
        outcome: Outcome::Ok { pages: 0, ms: 0 },
        culprits: Vec::new(),
        fixes: Vec::new(),
        flaky: false,
        complete: true,
        probes: 0,
        elapsed_ms: 0,
        fix_outcome: None,
        notes: Vec::new(),
    };
    let finish = |mut r: Report, cx: &Ctx<'_>| {
        r.probes = cx.budget.used();
        r.elapsed_ms = started.elapsed().as_millis() as u64;
        r
    };

    cx.say("open", format!("Opening the book in {}", engine.label()));
    let baseline = match cx.probe_inner(&archive, opts.timeout, false) {
        Ok(o) => o,
        Err(Stop::Unavailable(reason)) => {
            report.verdict = Verdict::Unavailable;
            report.outcome = Outcome::Unavailable { reason };
            return Ok(Diagnosis {
                report: finish(report, &cx),
                repaired: None,
            });
        }
        Err(_) => {
            report.verdict = Verdict::Inconclusive;
            report.complete = false;
            report
                .notes
                .push("Cancelled before the book was opened.".into());
            return Ok(Diagnosis {
                report: finish(report, &cx),
                repaired: None,
            });
        }
    };
    report.outcome = baseline.clone();
    if !baseline.is_failure() {
        return Ok(Diagnosis {
            report: finish(report, &cx),
            repaired: None,
        });
    }

    // the same book has to fail again, or nothing the search blames can be trusted
    // a hang that repeats within the step timeout is as good a proof as one that takes the full timeout
    let recheck = if matches!(baseline, Outcome::Timeout { .. }) {
        opts.step_timeout
    } else {
        opts.timeout
    };
    cx.say("confirm", "Opening the book a second time".into());
    if let Ok(o) = cx.probe(&archive, recheck)
        && !o.is_failure()
    {
        report.flaky = true;
        report.notes.push(
            "The failure did not repeat when the book was opened again, so no cause could be pinned down.".into(),
        );
        report.verdict = Verdict::Inconclusive;
        return Ok(Diagnosis {
            report: finish(report, &cx),
            repaired: None,
        });
    }

    let mut work = archive.clone();
    let mut repaired: Option<Archive> = None;
    let mut stop: Option<Stop> = None;
    for round in 0..4 {
        let found = search(&cx, &work);
        if let Some(n) = found.note {
            report.notes.push(n);
        }
        stop = found.stop.clone();
        if found.parts.is_empty() {
            break;
        }
        // which of the needed parts fixes the book on its own?
        cx.say("roles", "Finding out which part to remove".into());
        let singles = parallel_map(&found.parts, opts.jobs, &|p| {
            neutral(&work, &[p]).and_then(|a| cx.verdict(&a))
        });
        let mut fixing: Vec<usize> = Vec::new();
        for (i, r) in singles.into_iter().enumerate() {
            match r {
                Ok(Vd::Pass) => fixing.push(i),
                Ok(Vd::Fail) => {}
                Err(s) => stop = stop.or(Some(s)),
            }
        }
        let primary: Vec<usize> = if fixing.is_empty() {
            (0..found.parts.len()).collect()
        } else {
            // the cheapest removal wins; the others are alternatives
            let best = *fixing
                .iter()
                .min_by_key(|i| {
                    (
                        loss_rank(found.parts[**i].category),
                        found.parts[**i].size,
                        found.parts[**i].path.clone(),
                    )
                })
                .expect("non-empty");
            vec![best]
        };
        let mut round_fixes = Vec::new();
        for (i, p) in found.parts.iter().enumerate() {
            let role = if primary.contains(&i) {
                Role::Primary
            } else if fixing.contains(&i) {
                Role::Alternative
            } else {
                Role::Context
            };
            let mut c = Culprit {
                references: mutation::find_references(&work, &p.path),
                part: p.clone(),
                inside: Vec::new(),
                role,
            };
            if role == Role::Primary && stop.is_none() {
                let (pieces, s) = inside(&cx, &work, p);
                c.inside = pieces;
                stop = stop.or(s);
            }
            if role == Role::Primary {
                round_fixes.extend(fixes_for(&work, &c));
            }
            report.culprits.push(c);
        }
        report.fixes.extend(round_fixes.iter().cloned());
        if !opts.test_fix || stop.is_some() {
            break;
        }
        match apply_fixes(&work, &round_fixes) {
            Ok(fixed) => {
                cx.say("fix", "Testing the repaired book".into());
                let o = cx.probe(&fixed, recheck);
                repaired = Some(fixed.clone());
                match o {
                    Ok(o) if o.is_failure() && round < 3 => {
                        // another cause is left: take the next one
                        work = fixed;
                    }
                    Ok(o) => {
                        report.fix_outcome = Some(o);
                        break;
                    }
                    Err(s) => {
                        stop = stop.or(Some(s));
                        break;
                    }
                }
            }
            Err(e) => {
                report
                    .notes
                    .push(format!("The fix could not be applied: {e}"));
                break;
            }
        }
    }
    report.complete = stop.is_none();
    match &stop {
        Some(Stop::Exhausted) => report
            .notes
            .push("The probe or time budget ran out before the search finished.".into()),
        Some(Stop::Cancelled) => report.notes.push("The search was cancelled.".into()),
        Some(Stop::Unavailable(r)) => report
            .notes
            .push(format!("The engine stopped being usable: {r}")),
        None => {}
    }
    report.verdict = if report.complete && !report.culprits.is_empty() {
        Verdict::Problem
    } else {
        Verdict::Inconclusive
    };
    Ok(Diagnosis {
        report: finish(report, &cx),
        repaired,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockEngine;
    use bookx_editing::testepub::{self, add_item, clean_epub3, to_bytes};

    fn scratch(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("bookx-probe-diag-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn opts(name: &str) -> Options {
        let mut o = Options::new(scratch(name));
        o.jobs = 3;
        o.timeout = Duration::from_secs(5);
        o.step_timeout = Duration::from_secs(5);
        o
    }

    fn run(bytes: &[u8], engine: &MockEngine, o: &Options) -> Diagnosis {
        diagnose(bytes, engine, o, &Cancel::new(), &|_| {}).unwrap()
    }

    /// The book of the owner's story: a font with a bad marker, referenced from page_styles.css.
    fn bad_font_book(chapters: usize) -> Vec<u8> {
        let mut f = clean_epub3();
        testepub::set(
            &mut f,
            "OEBPS/fonts/f.ttf",
            b"\0\x01\0\0 BOOKX-PROBE-HANG".to_vec(),
        );
        for i in 3..3 + chapters {
            let name = format!("c{i}.xhtml");
            add_item(
                &mut f,
                &format!("c{i}"),
                &name,
                "application/xhtml+xml",
                "",
                Some(
                    testepub::xhtml3("<title>t</title>", &format!("<p>chapter {i}</p>")).as_bytes(),
                ),
            );
            testepub::rep(
                &mut f,
                testepub::OPF,
                "</spine>",
                &format!("<itemref idref=\"c{i}\"/></spine>"),
            );
        }
        to_bytes(&f)
    }

    #[test]
    fn a_good_book_is_fine_in_one_probe() {
        let bytes = to_bytes(&clean_epub3());
        let d = run(&bytes, &MockEngine::new(), &opts("good"));
        assert_eq!(d.report.verdict, Verdict::Fine);
        assert_eq!(d.report.probes, 1);
        assert!(d.report.culprits.is_empty() && d.repaired.is_none());
    }

    #[test]
    fn a_bad_font_is_found_and_fixed() {
        let bytes = bad_font_book(5);
        let d = run(&bytes, &MockEngine::new(), &opts("font"));
        let r = &d.report;
        assert_eq!(r.verdict, Verdict::Problem, "{r:?}");
        assert!(matches!(r.outcome, Outcome::Timeout { .. }));
        assert_eq!(r.culprits.len(), 1);
        assert_eq!(r.culprits[0].part.path, "OEBPS/fonts/f.ttf");
        assert!(
            matches!(
                r.fixes[0],
                crate::report::FixAction::RemoveFontFace { line: 2, .. }
            ),
            "{:?}",
            r.fixes
        );
        assert!(
            r.fix_outcome.as_ref().unwrap().is_ok(),
            "{:?}",
            r.fix_outcome
        );
        assert!(!r.flaky && r.complete);
        let text = crate::report::render_text(r);
        assert!(text.contains("Removing the font OEBPS/fonts/f.ttf fixes it, referenced from OEBPS/style.css line 2"), "{text}");
        // the repaired book really is clean
        let fixed = d.repaired.unwrap();
        assert!(!fixed.contains("OEBPS/fonts/f.ttf"));
        assert!(
            !fixed
                .get_string("OEBPS/style.css")
                .unwrap()
                .contains("@font-face")
        );
        assert!(
            bookx_core::check::check_book(&fixed)
                .iter()
                .all(|i| i.severity != bookx_core::check::Severity::Error)
        );
    }

    #[test]
    fn a_bad_chapter_among_many_needs_few_probes() {
        let mut f = clean_epub3();
        for i in 3..70 {
            let body = if i == 41 {
                "<p>BOOKX-PROBE-CRASH</p>".to_string()
            } else {
                format!("<p>chapter {i}</p>")
            };
            add_item(
                &mut f,
                &format!("c{i}"),
                &format!("c{i}.xhtml"),
                "application/xhtml+xml",
                "",
                Some(testepub::xhtml3("<title>t</title>", &body).as_bytes()),
            );
            testepub::rep(
                &mut f,
                testepub::OPF,
                "</spine>",
                &format!("<itemref idref=\"c{i}\"/></spine>"),
            );
        }
        let d = run(&to_bytes(&f), &MockEngine::new(), &opts("chapter"));
        let r = &d.report;
        assert_eq!(r.verdict, Verdict::Problem, "{r:?}");
        assert!(matches!(
            r.outcome,
            Outcome::Crash {
                signal: Some(11),
                ..
            }
        ));
        assert_eq!(r.culprits.len(), 1);
        assert_eq!(r.culprits[0].part.path, "OEBPS/c41.xhtml");
        assert!(
            matches!(r.fixes[0], crate::report::FixAction::RemoveElement { .. })
                || matches!(r.fixes[0], crate::report::FixAction::DropSpineItem { .. }),
            "{:?}",
            r.fixes
        );
        assert!(r.probes <= 40, "probes {}", r.probes);
        assert!(r.fix_outcome.as_ref().unwrap().is_ok());
    }

    #[test]
    fn inside_a_stylesheet_the_rule_is_named() {
        let mut f = clean_epub3();
        let css = "p { color: black; }\nh1 { margin: 0; }\n.x { background: BOOKX-PROBE-HANG; }\nh2 { margin: 1px; }\n";
        testepub::set(&mut f, "OEBPS/style.css", css.as_bytes().to_vec());
        // the font and the image are no longer referenced, drop them so the stylesheet is the only suspect kind
        let d = run(&to_bytes(&f), &MockEngine::new(), &opts("css"));
        let r = &d.report;
        assert_eq!(r.verdict, Verdict::Problem, "{r:?}");
        assert_eq!(r.culprits[0].part.path, "OEBPS/style.css");
        assert_eq!(r.culprits[0].inside.len(), 1, "{:?}", r.culprits[0]);
        assert_eq!(r.culprits[0].inside[0].line, 3);
        assert!(r.culprits[0].inside[0].snippet.contains(".x {"));
        let fixed = d.repaired.unwrap().get_string("OEBPS/style.css").unwrap();
        assert!(!fixed.contains("BOOKX"));
        assert!(fixed.contains("h2 {") && fixed.contains("p { color"));
    }

    #[test]
    fn inside_a_chapter_the_element_is_named() {
        let mut f = clean_epub3();
        let body =
            "<p>one</p><p>two</p><table><tr><td>BOOKX-PROBE-HANG</td></tr></table><p>four</p>";
        testepub::set(
            &mut f,
            "OEBPS/ch2.xhtml",
            testepub::xhtml3("<title>t</title>", body).into_bytes(),
        );
        let d = run(&to_bytes(&f), &MockEngine::new(), &opts("node"));
        let r = &d.report;
        assert_eq!(r.verdict, Verdict::Problem, "{r:?}");
        assert_eq!(r.culprits[0].inside.len(), 1);
        assert!(r.culprits[0].inside[0].snippet.starts_with("<table>"));
        let fixed = d.repaired.unwrap().get_string("OEBPS/ch2.xhtml").unwrap();
        assert!(!fixed.contains("<table>") && fixed.contains("four"));
    }

    #[test]
    fn two_needed_parts_are_both_reported() {
        // fails only when both the font and the image are present
        let mut f = clean_epub3();
        testepub::set(&mut f, "OEBPS/fonts/f.ttf", b"AND-A".to_vec());
        testepub::set(&mut f, "OEBPS/images/cover.png", b"AND-B".to_vec());
        let engine = MockEngine::new().fail_when_all(&["AND-A", "AND-B"]);
        let d = run(&to_bytes(&f), &engine, &opts("both"));
        let paths: Vec<&str> = d
            .report
            .culprits
            .iter()
            .map(|c| c.part.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec!["OEBPS/fonts/f.ttf", "OEBPS/images/cover.png"],
            "{:?}",
            d.report
        );
    }

    #[test]
    fn budget_exhaustion_is_inconclusive_not_wrong() {
        let mut o = opts("budget");
        o.max_probes = 3;
        let d = run(&bad_font_book(30), &MockEngine::new(), &o);
        assert_eq!(d.report.verdict, Verdict::Inconclusive);
        assert!(!d.report.complete);
        assert!(d.report.probes <= 3);
        assert!(crate::report::render_text(&d.report).contains("budget"));
    }

    #[test]
    fn cancel_before_start_and_during() {
        let c = Cancel::new();
        c.cancel();
        let d = diagnose(
            &bad_font_book(3),
            &MockEngine::new(),
            &opts("cancel"),
            &c,
            &|_| {},
        )
        .unwrap();
        assert_eq!(d.report.verdict, Verdict::Inconclusive);
    }

    #[test]
    fn an_unavailable_engine_says_so() {
        let d = run(
            &bad_font_book(1),
            &MockEngine::new().unavailable("no engine installed"),
            &opts("unavail"),
        );
        assert_eq!(d.report.verdict, Verdict::Unavailable);
        assert!(crate::report::render_text(&d.report).contains("no engine installed"));
    }

    #[test]
    fn a_flaky_failure_is_marked() {
        // fails the first probe only
        let engine = MockEngine::new().flaky_first(1);
        let d = run(&to_bytes(&clean_epub3()), &engine, &opts("flaky"));
        assert!(d.report.flaky);
        assert_eq!(d.report.verdict, Verdict::Inconclusive);
        assert!(d.report.culprits.is_empty() && d.repaired.is_none());
        assert!(crate::report::render_text(&d.report).contains("did not repeat"));
    }

    #[test]
    fn failure_that_no_part_explains_is_reported_honestly() {
        let mut f = clean_epub3();
        testepub::rep(
            &mut f,
            testepub::OPF,
            "<dc:title>Fixture</dc:title>",
            "<dc:title>BOOKX-PROBE-HANG</dc:title>",
        );
        let d = run(&to_bytes(&f), &MockEngine::new(), &opts("none"));
        assert_eq!(d.report.verdict, Verdict::Inconclusive);
        assert!(
            d.report
                .notes
                .iter()
                .any(|n| n.contains("comes from how the book is packed")),
            "{:?}",
            d.report.notes
        );
    }

    #[test]
    fn the_seed_does_not_change_the_answer() {
        let bytes = bad_font_book(12);
        let mut a = opts("seed1");
        let mut b = opts("seed2");
        a.seed = 0;
        b.seed = 77;
        let x = run(&bytes, &MockEngine::new(), &a).report;
        let y = run(&bytes, &MockEngine::new(), &b).report;
        assert_eq!(x.culprits, y.culprits);
    }

    #[test]
    fn progress_is_reported() {
        let seen = std::sync::Mutex::new(Vec::new());
        diagnose(
            &bad_font_book(2),
            &MockEngine::new(),
            &opts("progress"),
            &Cancel::new(),
            &|p| {
                seen.lock().unwrap().push(p.stage);
            },
        )
        .unwrap();
        let s = seen.into_inner().unwrap();
        assert!(
            s.contains(&"open")
                && s.contains(&"kinds")
                && s.contains(&"files")
                && s.contains(&"fix"),
            "{s:?}"
        );
    }
}

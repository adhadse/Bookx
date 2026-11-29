//! `bookx-cli check --deep`: open the book in a real reader engine, find by bisection what makes it hang or
//! crash, and optionally write a repaired copy. See `docs/deep-check-design.md` and the wiki page "Deep Check".

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use bookx_core::archive::Archive;
use bookx_probe::cache::{CacheKey, JsonFileStore, ResultStore};
use bookx_probe::cancel::Cancel;
use bookx_probe::diagnose::{Options, diagnose};
use bookx_probe::engine::Engine;
use bookx_probe::fetch::{Fetcher, HttpFetcher};
use bookx_probe::install::{Install, find_installed, install, pinned_release};
#[cfg(unix)]
use bookx_probe::koreader::KoreaderEngine;
use bookx_probe::mock::MockEngine;
use bookx_probe::outcome::Outcome;
use bookx_probe::report::{Report, Verdict, render_text, sha256_hex};
use bookx_probe::signatures::{
    JsonFileSignatures, SignatureStore, match_signatures, signatures_from_report,
};

use crate::var;

/// The options of `check --deep`.
#[derive(Debug, Clone)]
pub struct DeepArgs {
    pub engine: String,
    pub timeout: u64,
    pub max_probes: usize,
    pub jobs: Option<usize>,
    pub fix: Option<PathBuf>,
    pub no_download: bool,
    pub no_cache: bool,
}

/// Where downloaded engines, results and signatures live.
pub fn cache_root() -> PathBuf {
    if let Some(d) = var("BOOKX_PROBE_CACHE") {
        return PathBuf::from(d);
    }
    directories::ProjectDirs::from("com", "adhadse", "Bookx")
        .map(|d| d.cache_dir().join("deep-check"))
        .unwrap_or_else(|| PathBuf::from("deep-check"))
}

pub fn signatures_path() -> PathBuf {
    cache_root().join("signatures.json")
}

/// Warnings for fonts and CSS rules that Deep Check found harmful earlier (instant, no engine). Used by `check`.
pub fn known_problems(archive: &Archive) -> Vec<(String, Option<u32>, String)> {
    let path = signatures_path();
    if !path.is_file() {
        return Vec::new();
    }
    let sigs = JsonFileSignatures::new(path).list();
    match_signatures(archive, &sigs)
        .into_iter()
        .map(|h| {
            (
                h.file,
                h.line,
                format!(
                    "{} found earlier by Deep Check: it made {} {} ({})",
                    h.signature.describe(),
                    h.signature.engine_id,
                    h.signature.effect,
                    h.signature.engine_version
                ),
            )
        })
        .collect()
}

fn make_engine(
    args: &DeepArgs,
    fetcher: &dyn Fetcher,
    scratch: &Path,
    err: &mut dyn Write,
) -> Result<Result<Box<dyn Engine>, String>> {
    match args.engine.as_str() {
        "mock" => Ok(Ok(Box::new(MockEngine::new()))),
        "koreader" => {
            if cfg!(not(unix)) {
                return Ok(Err(
                    "Deep Check runs KOReader's Linux build and is not available on this system."
                        .into(),
                ));
            }
            let root = cache_root();
            let existing = match var("BOOKX_KOREADER_DIR") {
                Some(d) => Some(Install::from_dir(Path::new(&d))?),
                None => find_installed(&root),
            };
            let inst = match existing {
                Some(i) => i,
                None if args.no_download => {
                    return Ok(Err(
                        "KOReader is not installed and --no-download was given. Run once without --no-download to fetch it (about 30 MB, from github.com), or set BOOKX_KOREADER_DIR."
                            .into(),
                    ));
                }
                None => {
                    let Some(release) = pinned_release() else {
                        return Ok(Err(format!(
                            "KOReader has no desktop build for this processor ({}).",
                            std::env::consts::ARCH
                        )));
                    };
                    writeln!(
                        err,
                        "Downloading KOReader {} (about {} MB) into {} …",
                        release.version,
                        release.size >> 20,
                        root.display()
                    )?;
                    let mut last = 0u64;
                    let r = install(
                        &root,
                        &release,
                        fetcher,
                        &mut |what, done, total| {
                            let step = 5 << 20;
                            if done / step != last / step
                                || (done == 0 && what.starts_with("Unpack"))
                            {
                                let _ = writeln!(
                                    err,
                                    "  {what}: {} MB{}",
                                    done >> 20,
                                    total
                                        .map(|t| format!(" of {}", t >> 20))
                                        .unwrap_or_default()
                                );
                            }
                            last = done;
                        },
                        &Cancel::new(),
                    );
                    match r {
                        Ok(i) => i,
                        Err(e) => return Ok(Err(format!("{e:#}"))),
                    }
                }
            };
            #[cfg(unix)]
            {
                Ok(Ok(Box::new(KoreaderEngine::new(
                    inst,
                    scratch.to_path_buf(),
                ))))
            }
            #[cfg(not(unix))]
            {
                let _ = (inst, scratch);
                Ok(Err(
                    "Deep Check runs KOReader's Linux build and is not available on this system."
                        .into(),
                ))
            }
        }
        other => bail!("unknown engine `{other}` (koreader)"),
    }
}

fn scratch_dir() -> Result<PathBuf> {
    let d = cache_root()
        .join("work")
        .join(format!("p{}", std::process::id()));
    std::fs::create_dir_all(&d).with_context(|| format!("creating {}", d.display()))?;
    Ok(d)
}

/// What `check --deep` does for one file. Returns the exit code (0 fine, 1 a problem was found, 2 the engine
/// could not run).
pub fn run_deep(
    file: &Path,
    bytes: &[u8],
    args: &DeepArgs,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32> {
    run_deep_with(file, bytes, args, json, out, err, &HttpFetcher::default())
}

pub fn run_deep_with(
    file: &Path,
    bytes: &[u8],
    args: &DeepArgs,
    json: bool,
    out: &mut dyn Write,
    err: &mut dyn Write,
    fetcher: &dyn Fetcher,
) -> Result<i32> {
    let scratch = scratch_dir()?;
    let result = (|| -> Result<i32> {
        let engine = match make_engine(args, fetcher, &scratch, err)? {
            Ok(e) => e,
            Err(reason) => {
                return emit_unavailable(&reason, json, out);
            }
        };
        let mut opts = Options::new(scratch.clone());
        opts.timeout = Duration::from_secs(args.timeout.max(1));
        opts.step_timeout = Duration::from_secs((args.timeout / 2).clamp(1, args.timeout.max(1)));
        opts.max_probes = args.max_probes.max(1);
        if let Some(j) = args.jobs {
            opts.jobs = j.max(1);
        }
        let store = JsonFileStore::new(cache_root().join("results.json"));
        let key = CacheKey::new(&sha256_hex(bytes), engine.id(), &engine.version(), &opts);
        let cached = if args.no_cache || args.fix.is_some() {
            None
        } else {
            store.get(&key)
        };
        let (report, repaired, from_cache) = match cached {
            Some(r) => (r, None, true),
            None => {
                let cancel = Cancel::new();
                // progress goes to the real stderr (the search runs on several threads), and only to a terminal
                let tty = std::io::IsTerminal::is_terminal(&std::io::stderr());
                let d = diagnose(bytes, engine.as_ref(), &opts, &cancel, &|p| {
                    if tty {
                        let _ = writeln!(std::io::stderr(), "[{} probes] {}", p.probes, p.message);
                    }
                })?;
                (d.report, d.repaired, false)
            }
        };
        if !from_cache {
            let _ = store.put(&key, &report);
            if report.verdict == Verdict::Problem
                && let Ok(archive) = Archive::from_bytes(bytes.to_vec())
            {
                let sigs = JsonFileSignatures::new(signatures_path());
                for s in signatures_from_report(&archive, &report) {
                    let _ = sigs.add(s);
                }
            }
        }
        let mut fix_written = None;
        if let Some(path) = &args.fix {
            match &repaired {
                Some(a) => {
                    crate::write_atomic(path, &a.to_bytes()?)?;
                    fix_written = Some(path.clone());
                }
                None if report.verdict == Verdict::Fine => {
                    writeln!(err, "nothing to fix: the book opens fine")?;
                }
                None => writeln!(err, "no repaired copy was written: no fix was found")?,
            }
        }
        emit(file, &report, from_cache, fix_written.as_deref(), json, out)?;
        Ok(match report.verdict {
            Verdict::Fine => 0,
            Verdict::Unavailable => 2,
            Verdict::Problem | Verdict::Inconclusive => 1,
        })
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn emit_unavailable(reason: &str, json: bool, out: &mut dyn Write) -> Result<i32> {
    if json {
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({
                "deep": { "verdict": "unavailable", "reason": reason }
            }))?
        )?;
    } else {
        writeln!(out, "Deep Check could not run: {reason}")?;
    }
    Ok(2)
}

fn emit(
    file: &Path,
    report: &Report,
    from_cache: bool,
    fix_written: Option<&Path>,
    json: bool,
    out: &mut dyn Write,
) -> Result<()> {
    if json {
        let mut v = serde_json::to_value(report)?;
        v["cached"] = from_cache.into();
        v["text"] = render_text(report).into();
        if let Some(p) = fix_written {
            v["fix_written"] = p.display().to_string().into();
        }
        writeln!(
            out,
            "{}",
            serde_json::to_string_pretty(&serde_json::json!({ "deep": v }))?
        )?;
        return Ok(());
    }
    writeln!(
        out,
        "Deep Check of {}{}",
        file.display(),
        if from_cache {
            " (remembered result)"
        } else {
            ""
        }
    )?;
    write!(out, "{}", render_text(report))?;
    if matches!(report.outcome, Outcome::Ok { .. }) && report.verdict == Verdict::Fine {
        // the text already says it
    }
    if let Some(p) = fix_written {
        writeln!(out, "Repaired copy written to {}", p.display())?;
    }
    writeln!(
        out,
        "({} probe(s), {:.1} s)",
        report.probes,
        report.elapsed_ms as f64 / 1000.0
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_probe::fetch::CannedFetcher;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "bookx-deepcli-{tag}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn args(engine: &str, no_download: bool) -> DeepArgs {
        DeepArgs {
            engine: engine.into(),
            timeout: 5,
            max_probes: 10,
            jobs: None,
            fix: None,
            no_download,
            no_cache: false,
        }
    }

    #[test]
    fn engines_and_their_failures() {
        let d = tmp("engines");
        crate::override_var("BOOKX_PROBE_CACHE", Some(d.to_str().unwrap()));
        crate::override_var("BOOKX_KOREADER_DIR", None);
        let mut err = Vec::new();
        let off = CannedFetcher {
            offline: true,
            ..Default::default()
        };
        assert!(
            make_engine(&args("mock", false), &off, &d, &mut err)
                .unwrap()
                .is_ok()
        );
        assert!(make_engine(&args("nickel", false), &off, &d, &mut err).is_err());
        // not installed, downloads forbidden
        let m = make_engine(&args("koreader", true), &off, &d, &mut err)
            .unwrap()
            .err()
            .unwrap();
        assert!(m.contains("not installed"), "{m}");
        // not installed, offline: the fetcher's message comes through and is not a crash
        let m = make_engine(&args("koreader", false), &off, &d, &mut err)
            .unwrap()
            .err()
            .unwrap();
        assert!(m.contains("offline"), "{m}");
        assert!(String::from_utf8_lossy(&err).contains("Downloading KOReader"));
        // a hand-unpacked folder is used without any download
        let ko = d.join("ko").join("lib").join("koreader");
        std::fs::create_dir_all(&ko).unwrap();
        std::fs::write(ko.join("luajit"), "#!/bin/sh\n").unwrap();
        std::fs::write(ko.join("reader.lua"), "").unwrap();
        crate::override_var("BOOKX_KOREADER_DIR", Some(ko.to_str().unwrap()));
        let e = make_engine(&args("koreader", true), &off, &d, &mut err)
            .unwrap()
            .ok()
            .unwrap();
        assert_eq!(e.id(), "koreader");
        // a folder that is not KOReader is an error, not a silent fallback
        crate::override_var("BOOKX_KOREADER_DIR", Some(d.to_str().unwrap()));
        assert!(make_engine(&args("koreader", true), &off, &d, &mut err).is_err());
        crate::override_var("BOOKX_KOREADER_DIR", None);
    }

    #[test]
    fn known_problems_need_a_signature_file() {
        let d = tmp("known");
        crate::override_var("BOOKX_PROBE_CACHE", Some(d.to_str().unwrap()));
        let a = bookx_editing::testepub::to_archive(&bookx_editing::testepub::clean_epub3());
        assert!(known_problems(&a).is_empty());
        assert_eq!(signatures_path(), d.join("signatures.json"));
        assert_eq!(cache_root(), d);
    }
}

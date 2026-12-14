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
use bookx_probe::install::{
    Install, Release, find_installed, install, installed_size, pinned_release, uninstall,
};
#[cfg(unix)]
use bookx_probe::koreader::KoreaderEngine;
use bookx_probe::mock::MockEngine;
use bookx_probe::outcome::Outcome;
use bookx_probe::report::{Report, Verdict, render_text, sha256_hex};
use bookx_probe::signatures::{
    JsonFileSignatures, SignatureStore, match_signatures, signatures_from_report,
};

use crate::var;
use clap::Subcommand;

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
                    let release = match pinned_here() {
                        Ok(r) => r,
                        Err(m) => return Ok(Err(m)),
                    };
                    writeln!(
                        err,
                        "Downloading KOReader {} (about {} MB) into {} …",
                        release.version,
                        release.size / 1_000_000,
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
    fn the_message_for_a_system_without_a_build_names_it() {
        assert_eq!(
            no_build_message("macos", "aarch64"),
            "KOReader has no desktop build for this system (macos, aarch64)."
        );
    }

    #[cfg(not(unix))]
    #[test]
    fn deep_check_says_it_is_unavailable_without_unix() {
        let d = tmp("unavailable");
        let mut err = Vec::new();
        let off = CannedFetcher {
            offline: true,
            ..Default::default()
        };
        let m = make_engine(&args("koreader", false), &off, &d, &mut err)
            .unwrap()
            .err()
            .unwrap();
        assert!(m.contains("not available on this system"), "{m}");
    }

    // Deep Check needs KOReader's Linux build and Unix process groups: on Windows it says it is unavailable
    #[cfg(unix)]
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
        if cfg!(target_os = "linux") {
            assert!(m.contains("offline"), "{m}");
            assert!(String::from_utf8_lossy(&err).contains("Downloading KOReader"));
        } else {
            // KOReader's only build is for Linux: elsewhere there is nothing to download
            assert!(m.contains("no desktop build"), "{m}");
            assert!(!String::from_utf8_lossy(&err).contains("Downloading KOReader"));
        }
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
    fn the_engine_commands_report_install_and_remove() {
        let d = tmp("enginecmd");
        crate::override_var("BOOKX_PROBE_CACHE", Some(d.to_str().unwrap()));
        crate::override_var("BOOKX_KOREADER_DIR", None);
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let run = |c: EngineCmd, f: &dyn Fetcher| {
            let (mut o, mut e) = (Vec::new(), Vec::new());
            let r = engine_cmd_with(c, &stop, &mut o, &mut e, f);
            (
                r,
                String::from_utf8(o).unwrap(),
                String::from_utf8(e).unwrap(),
            )
        };
        let off = CannedFetcher {
            offline: true,
            ..Default::default()
        };
        let (r, out, _) = run(EngineCmd::Status { json: false }, &off);
        assert_eq!(r.unwrap(), 0);
        assert!(
            out.contains("not installed") && out.contains("install-engine"),
            "{out}"
        );
        let (_, json, _) = run(EngineCmd::Status { json: true }, &off);
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["installed"], false);
        // KOReader's only build is for Linux; elsewhere the install says so at once
        #[cfg(not(target_os = "linux"))]
        {
            let (r, _, err) = run(EngineCmd::InstallEngine { json: false }, &off);
            assert!(
                r.is_err_and(|e| e.to_string().contains("no desktop build")),
                "install-engine on a system without a build"
            );
            assert!(!err.contains("Downloading KOReader"), "{err}");
        }
        #[cfg(target_os = "linux")]
        {
            // the download is a step of its own and says what went wrong when offline
            let (r, _, err) = run(EngineCmd::InstallEngine { json: false }, &off);
            assert!(r.is_err_and(|e| e.to_string().contains("offline")));
            assert!(err.contains("Downloading KOReader"), "{err}");
            // a cancelled download stops at once and leaves nothing
            stop.store(true, std::sync::atomic::Ordering::SeqCst);
            let some = CannedFetcher {
                bytes: vec![1; 100_000],
                ..Default::default()
            };
            assert!(
                run(EngineCmd::InstallEngine { json: false }, &some)
                    .0
                    .is_err()
            );
            assert_eq!(bookx_probe::install::installed_size(&d), 0);
        }
        // uninstall of nothing is fine
        let (r, out, _) = run(EngineCmd::Uninstall, &off);
        assert_eq!(r.unwrap(), 0);
        assert!(out.contains("Removed"), "{out}");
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

/// `bookx-cli deep-check …`: the engine as a separate, visible step.
#[derive(Subcommand, Debug)]
pub enum EngineCmd {
    /// Download KOReader now (about 28 MB, from github.com), verify it and keep it in the cache folder
    InstallEngine {
        #[arg(long)]
        json: bool,
    },
    /// Is the engine installed, which version, where, how big; is isolation available
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Delete the downloaded engine (and nothing else)
    Uninstall,
}

fn mb(bytes: u64) -> String {
    format!("{:.1} MB", bytes as f64 / 1_000_000.0)
}

pub fn engine_cmd(
    cmd: EngineCmd,
    stop: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32> {
    engine_cmd_with(cmd, stop, out, err, &HttpFetcher::default())
}

/// What is said where KOReader has no build to run (`install::pinned_release_for`): macOS, Windows, other processors.
fn no_build_message(os: &str, arch: &str) -> String {
    format!("KOReader has no desktop build for this system ({os}, {arch}).")
}

fn pinned_here() -> Result<Release, String> {
    pinned_release().ok_or_else(|| no_build_message(std::env::consts::OS, std::env::consts::ARCH))
}

/// Whether bubblewrap and prlimit are available (the engine runs only on Unix; elsewhere neither is).
#[cfg(unix)]
fn engine_isolation() -> (bool, bool) {
    let tools = bookx_probe::runner::Tools::detect();
    (tools.bwrap.is_some(), tools.prlimit.is_some())
}

#[cfg(not(unix))]
fn engine_isolation() -> (bool, bool) {
    (false, false)
}

pub fn engine_cmd_with(
    cmd: EngineCmd,
    stop: &std::sync::Arc<std::sync::atomic::AtomicBool>,
    out: &mut dyn Write,
    err: &mut dyn Write,
    fetcher: &dyn Fetcher,
) -> Result<i32> {
    let root = cache_root();
    match cmd {
        EngineCmd::Status { json } => {
            let found = find_installed(&root);
            let (has_bwrap, has_prlimit) = engine_isolation();
            let release: Option<Release> = pinned_release();
            if json {
                writeln!(
                    out,
                    "{}",
                    serde_json::to_string_pretty(&serde_json::json!({
                        "installed": found.is_some(),
                        "version": found.as_ref().map(|i| i.version.clone()),
                        "path": found.as_ref().map(|i| i.root.display().to_string()),
                        "bytes": installed_size(&root),
                        "pinned_version": release.as_ref().map(|r| r.version.clone()),
                        "download_bytes": release.as_ref().map(|r| r.size),
                        "namespace_isolation": has_bwrap,
                        "resource_limits": has_prlimit,
                        "cache_folder": root.display().to_string(),
                    }))?
                )?;
            } else {
                match &found {
                    Some(i) => writeln!(
                        out,
                        "KOReader {} is installed in {} ({}).",
                        i.version,
                        i.root.display(),
                        mb(installed_size(&root))
                    )?,
                    None => writeln!(
                        out,
                        "KOReader is not installed. `bookx-cli deep-check install-engine` downloads it{}; `bookx-cli check --deep` does it by itself when needed.",
                        release
                            .as_ref()
                            .map(|r| format!(" (about {}, from github.com)", mb(r.size)))
                            .unwrap_or_default()
                    )?,
                }
                writeln!(
                    out,
                    "Isolation: {}; limits: {}.",
                    if has_bwrap {
                        "own namespaces (bubblewrap)"
                    } else {
                        "process group only (bubblewrap not available)"
                    },
                    if has_prlimit {
                        "memory, time, files (prlimit)"
                    } else {
                        "time only"
                    }
                )?;
            }
            Ok(0)
        }
        EngineCmd::Uninstall => {
            let size = installed_size(&root);
            uninstall(&root)?;
            writeln!(out, "Removed the downloaded KOReader ({} freed).", mb(size))?;
            Ok(0)
        }
        EngineCmd::InstallEngine { json } => {
            let release = pinned_here().map_err(|m| anyhow::anyhow!(m))?;
            if let Some(i) = find_installed(&root).filter(|i| i.version == release.version) {
                writeln!(
                    out,
                    "KOReader {} is already installed in {}.",
                    i.version,
                    i.root.display()
                )?;
                return Ok(0);
            }
            writeln!(
                err,
                "Downloading KOReader {} (about {}) into {} …",
                release.version,
                mb(release.size),
                root.display()
            )?;
            let cancel = Cancel::from_flag(stop.clone());
            let mut last = 0u64;
            let i = install(
                &root,
                &release,
                fetcher,
                &mut |what, done, total| {
                    let step = 5 << 20;
                    if done / step != last / step || (done == 0 && what.starts_with("Unpack")) {
                        let _ = writeln!(
                            err,
                            "  {what}: {}{}",
                            mb(done),
                            total.map(|t| format!(" of {}", mb(t))).unwrap_or_default()
                        );
                    }
                    last = done;
                },
                &cancel,
            )?;
            if json {
                writeln!(
                    out,
                    "{}",
                    serde_json::json!({"installed": true, "version": i.version, "path": i.root.display().to_string()})
                )?;
            } else {
                writeln!(
                    out,
                    "Installed KOReader {} in {} (checksum verified).",
                    i.version,
                    i.root.display()
                )?;
            }
            Ok(0)
        }
    }
}

//! The KOReader engine: KOReader's own LuaJIT and `frontend` modules open the book with crengine, without a
//! user interface (SDL `dummy` video), paginate it and draw the first pages and a spread over the rest.
//!
//! Why not the full `reader.lua` UI? Measured in `docs/deep-check-design.md` §3: the line "Restoring user input
//! handling" is logged *before* the first page is painted, so it appears even for a book whose pages hang the
//! renderer. Drawing the pages ourselves gives a deterministic verdict, a page count and a render time.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::cancel::Cancel;
use crate::engine::Engine;
use crate::install::Install;
use crate::outcome::{Limits, Outcome};
use crate::runner::{Isolation, ResourceLimits, RunResult, RunSpec, RunStatus, Tools, run};

const PROBE_LUA: &str = include_str!("probe.lua");
const SIGXCPU: i32 = 24;

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct KoreaderEngine {
    install: Install,
    scratch: PathBuf,
    isolation: Isolation,
    tools: Tools,
}

impl KoreaderEngine {
    /// `scratch` is a folder the engine may create per-probe subfolders in.
    pub fn new(install: Install, scratch: PathBuf) -> Self {
        KoreaderEngine {
            install,
            scratch,
            isolation: Isolation::Auto,
            tools: Tools::detect(),
        }
    }

    pub fn with_isolation(mut self, isolation: Isolation) -> Self {
        self.isolation = isolation;
        self
    }

    pub fn with_tools(mut self, tools: Tools) -> Self {
        self.tools = tools;
        self
    }

    pub fn scratch(&self) -> &Path {
        &self.scratch
    }

    pub fn install(&self) -> &Install {
        &self.install
    }

    /// What protects the machine from the engine on this system, for reports.
    pub fn isolation_note(&self) -> Option<String> {
        let ns = self.isolation != Isolation::Off && self.tools.bwrap.is_some();
        match (ns, self.tools.prlimit.is_some()) {
            (true, true) => None,
            (true, false) => Some("The engine runs in its own namespaces but without memory and CPU limits (prlimit is not installed).".into()),
            (false, _) => Some("Namespace isolation (bubblewrap) is not available here: the engine runs in its own process group with a hard timeout, but is not cut off from the network or the file system.".into()),
        }
    }

    fn spec(&self, work: &Path, book: &Path, limits: &Limits) -> RunSpec {
        let mut s = RunSpec::new(self.install.luajit(), limits.timeout);
        s.args = vec![
            work.join("probe.lua").into_os_string(),
            book.as_os_str().to_owned(),
        ];
        s.cwd = Some(self.install.root.clone());
        let home = work.join("home");
        let env = |k: &str, v: &str| (OsString::from(k), OsString::from(v));
        s.env = vec![
            env("HOME", &home.to_string_lossy()),
            env("KO_MULTIUSER", "1"),
            env("LC_ALL", "C.UTF-8"),
            env("SDL_VIDEODRIVER", "dummy"),
            env("SDL_AUDIODRIVER", "dummy"),
            env("PATH", "/usr/bin:/bin"),
        ];
        s.limits = ResourceLimits {
            address_space: Some(limits.memory_bytes),
            ..ResourceLimits::default()
        };
        s.isolation = self.isolation;
        s.read_only = vec![self.install.root.clone()];
        s.read_write = vec![work.to_path_buf()];
        s
    }
}

/// Turns what the process did into an [`Outcome`]. Pure.
pub fn interpret(r: &RunResult) -> Outcome {
    let ms = r.elapsed.as_millis() as u64;
    let stdout = String::from_utf8_lossy(&r.stdout);
    // bubblewrap reports a program killed by a signal as exit code 128 + signal; the probe itself only exits 0, 3, 4
    let status = match r.status {
        RunStatus::Exited(c) if r.isolated && (129..=159).contains(&c) => {
            RunStatus::Signaled(c - 128)
        }
        other => other,
    };
    match status {
        RunStatus::TimedOut => Outcome::Timeout { ms },
        RunStatus::Cancelled => Outcome::Unavailable {
            reason: "cancelled".into(),
        },
        // the CPU-time limit is a hang that did not need the wall clock
        RunStatus::Signaled(SIGXCPU) => Outcome::Timeout { ms },
        RunStatus::Signaled(s) => Outcome::Crash {
            signal: Some(s),
            code: None,
            detail: last_line(&stdout, &r.stderr),
        },
        RunStatus::Exited(0) => {
            let ok = stdout
                .lines()
                .rev()
                .find_map(|l| l.strip_prefix("PROBE ok pages="));
            match ok.and_then(|rest| rest.split_whitespace().next()?.parse::<u32>().ok()) {
                Some(pages) => Outcome::Ok { pages, ms },
                None => Outcome::Crash {
                    signal: None,
                    code: Some(0),
                    detail: "the engine ended without reporting a result".into(),
                },
            }
        }
        RunStatus::Exited(code) => Outcome::Crash {
            signal: None,
            code: Some(code),
            detail: last_line(&stdout, &r.stderr),
        },
    }
}

fn last_line(stdout: &str, stderr: &[u8]) -> String {
    let from_out = stdout
        .lines()
        .rev()
        .find(|l| l.starts_with("PROBE "))
        .map(|l| l.trim_start_matches("PROBE ").to_string());
    let line = from_out.or_else(|| {
        String::from_utf8_lossy(stderr)
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .map(|l| l.to_string())
    });
    line.unwrap_or_default().chars().take(200).collect()
}

impl Engine for KoreaderEngine {
    fn id(&self) -> &str {
        "koreader"
    }

    fn version(&self) -> String {
        self.install.version.clone()
    }

    fn label(&self) -> String {
        format!(
            "KOReader {} (crengine)",
            self.install.version.trim_start_matches('v')
        )
    }

    fn probe(&self, epub: &Path, limits: &Limits, cancel: &Cancel) -> Outcome {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let work = self.scratch.join(format!("ko-{}-{n}", std::process::id()));
        let unavailable = |why: String| Outcome::Unavailable { reason: why };
        if let Err(e) = std::fs::create_dir_all(work.join("home")) {
            return unavailable(format!("cannot create {}: {e}", work.display()));
        }
        let book = work.join("book.epub");
        if !self.install.luajit().is_file() {
            let _ = std::fs::remove_dir_all(&work);
            return unavailable(format!(
                "the KOReader installation is damaged ({} is missing)",
                self.install.luajit().display()
            ));
        }
        let result = (|| -> Result<RunResult, String> {
            std::fs::copy(epub, &book).map_err(|e| format!("cannot copy the book: {e}"))?;
            std::fs::write(work.join("probe.lua"), PROBE_LUA).map_err(|e| e.to_string())?;
            let spec = self.spec(&work, &book, limits);
            run(&spec, cancel, &self.tools).map_err(|e| e.to_string())
        })();
        let _ = std::fs::remove_dir_all(&work);
        match result {
            Ok(r) => interpret(&r),
            Err(e) => unavailable(e),
        }
    }
}

/// How long a probe of an ordinary book takes on this machine; used to size timeouts in tests.
pub const TYPICAL_PROBE: Duration = Duration::from_millis(500);

#[cfg(test)]
mod tests {
    use super::*;

    fn res(status: RunStatus, out: &str) -> RunResult {
        RunResult {
            status,
            stdout: out.as_bytes().to_vec(),
            stderr: b"line1\nboom: it broke\n".to_vec(),
            elapsed: Duration::from_millis(321),
            truncated: false,
            isolated: true,
            limited: true,
        }
    }

    #[test]
    fn interpretation_of_every_ending() {
        assert_eq!(
            interpret(&res(
                RunStatus::Exited(0),
                "PROBE opened\nPROBE rendered pages=9\nPROBE ok pages=9 drawn=9\n"
            )),
            Outcome::Ok { pages: 9, ms: 321 }
        );
        assert_eq!(
            interpret(&res(RunStatus::TimedOut, "PROBE opened\n")),
            Outcome::Timeout { ms: 321 }
        );
        assert_eq!(
            interpret(&res(RunStatus::Signaled(SIGXCPU), "")),
            Outcome::Timeout { ms: 321 }
        );
        match interpret(&res(RunStatus::Signaled(11), "PROBE opened\n")) {
            Outcome::Crash {
                signal: Some(11),
                detail,
                ..
            } => assert_eq!(detail, "opened"),
            o => panic!("{o:?}"),
        }
        match interpret(&res(
            RunStatus::Exited(4),
            "PROBE error attempt to index nil\n",
        )) {
            Outcome::Crash {
                code: Some(4),
                detail,
                ..
            } => assert_eq!(detail, "error attempt to index nil"),
            o => panic!("{o:?}"),
        }
        match interpret(&res(RunStatus::Exited(1), "")) {
            Outcome::Crash {
                code: Some(1),
                detail,
                ..
            } => assert_eq!(detail, "boom: it broke"),
            o => panic!("{o:?}"),
        }
        // exit 0 without the final line is not a success
        assert!(interpret(&res(RunStatus::Exited(0), "PROBE opened\n")).is_failure());
        assert!(interpret(&res(RunStatus::Cancelled, "")).is_unavailable());
    }

    #[test]
    fn isolated_signal_exits_are_signals() {
        let mut r = res(RunStatus::Exited(139), "PROBE opened\n");
        r.isolated = false;
        assert!(matches!(
            interpret(&r),
            Outcome::Crash {
                code: Some(139),
                ..
            }
        ));
        r.isolated = true;
        assert!(matches!(
            interpret(&r),
            Outcome::Crash {
                signal: Some(11),
                code: None,
                ..
            }
        ));
        let mut r = res(RunStatus::Exited(152), "");
        r.isolated = true;
        assert_eq!(
            interpret(&r),
            Outcome::Timeout { ms: 321 },
            "128 + SIGXCPU is the CPU limit"
        );
    }

    #[test]
    fn labels_and_notes() {
        let e = KoreaderEngine::new(
            Install {
                root: "/x".into(),
                version: "v2026.07.1".into(),
            },
            "/tmp".into(),
        )
        .with_tools(Tools::default());
        assert_eq!(e.label(), "KOReader 2026.07.1 (crengine)");
        assert_eq!(e.id(), "koreader");
        assert!(e.isolation_note().unwrap().contains("not available"));
        let full = e.with_tools(Tools {
            bwrap: Some("/usr/bin/bwrap".into()),
            prlimit: Some("/usr/bin/prlimit".into()),
        });
        assert!(full.isolation_note().is_none());
    }

    #[test]
    fn the_command_is_confined() {
        let e = KoreaderEngine::new(
            Install {
                root: "/opt/ko/lib/koreader".into(),
                version: "v1".into(),
            },
            "/tmp".into(),
        );
        let s = e.spec(
            Path::new("/w"),
            Path::new("/w/book.epub"),
            &Limits::default(),
        );
        assert_eq!(s.program, PathBuf::from("/opt/ko/lib/koreader/luajit"));
        assert_eq!(s.read_only, vec![PathBuf::from("/opt/ko/lib/koreader")]);
        assert_eq!(s.read_write, vec![PathBuf::from("/w")]);
        assert!(
            s.env
                .iter()
                .any(|(k, v)| k == "SDL_VIDEODRIVER" && v == "dummy")
        );
        assert!(s.env.iter().any(|(k, v)| k == "HOME" && v == "/w/home"));
        assert!(
            !s.env
                .iter()
                .any(|(k, _)| k == "LD_PRELOAD" || k == "DISPLAY")
        );
    }

    // ---- the whole engine against a fake KOReader (a shell script as `luajit`), no real engine needed

    use std::os::unix::fs::PermissionsExt;

    fn fake_install(name: &str, script: &str) -> (Install, PathBuf) {
        let base =
            std::env::temp_dir().join(format!("bookx-probe-fake-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root = base.join("lib").join("koreader");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("luajit"), format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(root.join("luajit"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        std::fs::write(root.join("reader.lua"), "").unwrap();
        std::fs::write(root.join("git-rev"), "vfake\n").unwrap();
        let scratch = base.join("scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        (Install::from_dir(&root).unwrap(), scratch)
    }

    fn book(dir: &Path, size: usize) -> PathBuf {
        let p = dir.join("in.epub");
        std::fs::write(&p, vec![b'x'; size]).unwrap();
        p
    }

    fn limits(ms: u64) -> Limits {
        Limits {
            timeout: Duration::from_millis(ms),
            ..Limits::default()
        }
    }

    /// `$1` is probe.lua, `$2` the book copy.
    const FAKE: &str = r#"
test -f "$1" || { echo "no probe.lua"; exit 9; }
size=$(wc -c < "$2")
if [ "$size" -gt 5000 ]; then sleep 300; fi
if [ "$size" -eq 4242 ]; then kill -SEGV $$; fi
if [ "$size" -eq 4343 ]; then echo "PROBE error boom"; exit 4; fi
echo "PROBE opened"
echo "PROBE ok pages=7 drawn=7"
"#;

    #[test]
    fn the_engine_runs_the_program_and_reads_the_verdict() {
        for iso in [Isolation::Off, Isolation::Auto] {
            let (inst, scratch) = fake_install("verdict", FAKE);
            let e = KoreaderEngine::new(inst, scratch.clone()).with_isolation(iso);
            let ok = e.probe(&book(&scratch, 100), &limits(10_000), &Cancel::new());
            assert!(
                matches!(ok, Outcome::Ok { pages: 7, .. }),
                "{iso:?}: {ok:?}"
            );
            assert!(matches!(
                e.probe(&book(&scratch, 4242), &limits(10_000), &Cancel::new()),
                Outcome::Crash {
                    signal: Some(11),
                    ..
                }
            ));
            match e.probe(&book(&scratch, 4343), &limits(10_000), &Cancel::new()) {
                Outcome::Crash {
                    code: Some(4),
                    detail,
                    ..
                } => assert_eq!(detail, "error boom"),
                o => panic!("{o:?}"),
            }
            let hang = e.probe(&book(&scratch, 9000), &limits(500), &Cancel::new());
            assert!(matches!(hang, Outcome::Timeout { .. }), "{hang:?}");
            // every probe cleans its work folder up
            let left: Vec<_> = std::fs::read_dir(&scratch)
                .unwrap()
                .flatten()
                .map(|e| e.file_name())
                .collect();
            assert_eq!(left.len(), 1, "{left:?}");
        }
    }

    #[test]
    fn a_missing_program_is_unavailable_not_a_crash() {
        let (inst, scratch) = fake_install("gone", FAKE);
        std::fs::remove_file(inst.luajit()).unwrap();
        let e = KoreaderEngine::new(inst, scratch.clone()).with_isolation(Isolation::Off);
        let o = e.probe(&book(&scratch, 10), &limits(2000), &Cancel::new());
        assert!(o.is_unavailable(), "{o:?}");
    }

    #[test]
    fn a_missing_book_is_unavailable() {
        let (inst, scratch) = fake_install("nobook", FAKE);
        let e = KoreaderEngine::new(inst, scratch.clone());
        assert!(
            e.probe(&scratch.join("none.epub"), &limits(2000), &Cancel::new())
                .is_unavailable()
        );
    }
}

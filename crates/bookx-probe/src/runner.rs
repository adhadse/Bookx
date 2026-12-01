//! The watchdog: runs one program with a hard deadline and guarantees nothing of it survives.
//!
//! Guarantees (see `docs/deep-check-design.md` §5):
//! * the program starts in its own process group; when the deadline passes, the caller cancels, or the program
//!   exits, the **whole group** gets SIGKILL and is reaped (a stray `luajit` or a forked helper cannot outlive
//!   the probe);
//! * with bubblewrap available the program also runs in its own PID, network and mount namespace
//!   (`--unshare-all --die-with-parent`): killing `bwrap` takes every process in the namespace with it, even
//!   one that left the process group with `setsid`, and the program cannot reach the network, the home folder
//!   or write anywhere but the working folder;
//! * `prlimit` (util-linux) adds address-space, CPU-time, open-file and file-size limits;
//! * output is read through bounded buffers: more than `max_output` bytes are discarded, never stored;
//! * no shell is involved, the program path must be absolute, and the environment is built from scratch.

use std::ffi::OsString;
use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions};

use crate::cancel::Cancel;

/// How strictly the program is isolated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Isolation {
    /// Use bubblewrap when it works, otherwise fall back to process-group containment only.
    #[default]
    Auto,
    /// Fail rather than run without namespaces.
    Required,
    /// Process group and limits only (tests, and systems without bubblewrap).
    Off,
}

/// Resource limits applied with `prlimit` (when it is installed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceLimits {
    pub address_space: Option<u64>,
    pub cpu_seconds: Option<u64>,
    pub open_files: Option<u64>,
    pub file_size: Option<u64>,
}

impl Default for ResourceLimits {
    fn default() -> Self {
        ResourceLimits {
            address_space: Some(3 << 30),
            cpu_seconds: Some(60),
            open_files: Some(512),
            file_size: Some(64 << 20),
        }
    }
}

/// One program to run.
#[derive(Debug, Clone)]
pub struct RunSpec {
    /// Absolute path of the program.
    pub program: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    /// The complete environment: nothing is inherited.
    pub env: Vec<(OsString, OsString)>,
    pub timeout: Duration,
    /// Bytes kept of each of stdout and stderr; the rest is discarded.
    pub max_output: usize,
    pub limits: ResourceLimits,
    pub isolation: Isolation,
    /// Folders the program may read (everything outside `/usr`, `/lib`... is hidden under `/home` and `/root`).
    pub read_only: Vec<PathBuf>,
    /// Folders the program may write.
    pub read_write: Vec<PathBuf>,
}

impl RunSpec {
    pub fn new(program: impl Into<PathBuf>, timeout: Duration) -> Self {
        RunSpec {
            program: program.into(),
            args: Vec::new(),
            cwd: None,
            env: Vec::new(),
            timeout,
            max_output: 64 << 10,
            limits: ResourceLimits::default(),
            isolation: Isolation::Auto,
            read_only: Vec::new(),
            read_write: Vec::new(),
        }
    }
}

/// How the program ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunStatus {
    Exited(i32),
    Signaled(i32),
    TimedOut,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct RunResult {
    pub status: RunStatus,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub elapsed: Duration,
    /// Output beyond `max_output` was discarded.
    pub truncated: bool,
    /// The program really ran inside namespaces.
    pub isolated: bool,
    /// `prlimit` limits were applied.
    pub limited: bool,
}

/// Helper programs found at fixed absolute locations (never through `PATH`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tools {
    pub bwrap: Option<PathBuf>,
    pub prlimit: Option<PathBuf>,
}

const TOOL_DIRS: [&str; 3] = ["/usr/bin", "/bin", "/usr/local/bin"];

fn find_tool(name: &str) -> Option<PathBuf> {
    TOOL_DIRS
        .iter()
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

impl Tools {
    /// The tools of this machine; bubblewrap only when it can really create the namespaces (checked once).
    pub fn detect() -> Tools {
        static TOOLS: OnceLock<Tools> = OnceLock::new();
        TOOLS
            .get_or_init(|| {
                let bwrap = find_tool("bwrap").filter(|b| bwrap_works(b));
                Tools {
                    bwrap,
                    prlimit: find_tool("prlimit"),
                }
            })
            .clone()
    }
}

/// Runs a trivial program through the very command line `run` builds (same mounts, `--proc`, `--new-session`),
/// so a container that allows `--unshare-all` but not mounting `/proc` or a tmpfs is detected too.
fn bwrap_works(bwrap: &Path) -> bool {
    let mut spec = RunSpec::new("/usr/bin/true", Duration::from_secs(10));
    spec.isolation = Isolation::Required;
    let tools = Tools {
        bwrap: Some(bwrap.to_path_buf()),
        prlimit: None,
    };
    let Ok((prog, args, _, _)) = build_command(&spec, &tools) else {
        return false;
    };
    Command::new(prog)
        .args(args)
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// The command line that will really run: `[bwrap …] [prlimit …] program args`. Pure, so it is unit tested.
pub fn build_command(
    spec: &RunSpec,
    tools: &Tools,
) -> Result<(PathBuf, Vec<OsString>, bool, bool)> {
    if !spec.program.is_absolute() {
        bail!(
            "the program path must be absolute: {}",
            spec.program.display()
        );
    }
    let mut inner: Vec<OsString> = Vec::new();
    let mut limited = false;
    let mut inner_program = spec.program.clone();
    if let Some(prlimit) = &tools.prlimit {
        let l = &spec.limits;
        let mut a: Vec<OsString> = Vec::new();
        for (flag, v) in [
            ("--as", l.address_space),
            ("--cpu", l.cpu_seconds),
            ("--nofile", l.open_files),
            ("--fsize", l.file_size),
        ] {
            if let Some(v) = v {
                a.push(format!("{flag}={v}").into());
            }
        }
        a.push("--core=0".into());
        limited = true;
        a.push(spec.program.clone().into_os_string());
        a.extend(spec.args.iter().cloned());
        inner = a;
        inner_program = prlimit.clone();
    } else {
        inner.extend(spec.args.iter().cloned());
    }

    let use_bwrap = match spec.isolation {
        Isolation::Off => false,
        Isolation::Auto => tools.bwrap.is_some(),
        Isolation::Required => {
            if tools.bwrap.is_none() {
                bail!("namespace isolation (bubblewrap) is required but not available");
            }
            true
        }
    };
    if !use_bwrap {
        return Ok((inner_program, inner, false, limited));
    }
    let bwrap = tools.bwrap.clone().expect("checked above");
    let mut a: Vec<OsString> = Vec::new();
    for s in [
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--ro-bind",
        "/",
        "/",
        "--tmpfs",
        "/home",
        "--tmpfs",
        "/root",
        "--tmpfs",
        "/tmp",
        "--tmpfs",
        "/run",
        "--proc",
        "/proc",
        "--dev",
        "/dev",
    ] {
        a.push(s.into());
    }
    for p in &spec.read_only {
        a.extend(["--ro-bind".into(), p.clone().into(), p.clone().into()]);
    }
    for p in &spec.read_write {
        a.extend(["--bind".into(), p.clone().into(), p.clone().into()]);
    }
    if let Some(c) = &spec.cwd {
        a.extend(["--chdir".into(), c.clone().into()]);
    }
    for (k, v) in &spec.env {
        a.extend(["--setenv".into(), k.clone(), v.clone()]);
    }
    a.push("--".into());
    a.push(inner_program.into_os_string());
    a.extend(inner);
    Ok((bwrap, a, true, limited))
}

fn read_capped<R: Read + Send + 'static>(mut r: R, cap: usize) -> mpsc::Receiver<(Vec<u8>, bool)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut truncated = false;
        let mut buf = [0u8; 8192];
        loop {
            match r.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let room = cap.saturating_sub(kept.len());
                    if n > room {
                        truncated = true;
                    }
                    kept.extend_from_slice(&buf[..n.min(room)]);
                }
            }
        }
        let _ = tx.send((kept, truncated));
    });
    rx
}

fn kill_group(pid: u32) {
    if let Some(p) = Pid::from_raw(pid as i32) {
        let _ = rustix::process::kill_process_group(p, Signal::KILL);
    }
}

/// Waits until `pid` has exited **without reaping it**, so the process group id cannot be reused before the
/// group is killed. `None` while it still runs.
fn exited_unreaped(pid: u32) -> bool {
    let Some(p) = Pid::from_raw(pid as i32) else {
        return true;
    };
    matches!(
        rustix::process::waitid(
            WaitId::Pid(p),
            WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT
        ),
        Ok(Some(_)) | Err(_)
    )
}

/// Runs the program under the watchdog.
pub fn run(spec: &RunSpec, cancel: &Cancel, tools: &Tools) -> Result<RunResult> {
    let (prog, args, isolated, limited) = build_command(spec, tools)?;
    let mut cmd = Command::new(&prog);
    cmd.args(&args)
        .env_clear()
        .envs(spec.env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0);
    if !isolated && let Some(c) = &spec.cwd {
        cmd.current_dir(c);
    }
    let started = Instant::now();
    let mut child = cmd
        .spawn()
        .map_err(|e| anyhow::anyhow!("cannot start {}: {e}", spec.program.display()))?;
    let pid = child.id();
    let out_rx = read_capped(child.stdout.take().expect("piped"), spec.max_output);
    let err_rx = read_capped(child.stderr.take().expect("piped"), spec.max_output);

    let deadline = started + spec.timeout;
    let mut forced = None;
    loop {
        if exited_unreaped(pid) {
            break;
        }
        if cancel.is_cancelled() {
            forced = Some(RunStatus::Cancelled);
            break;
        }
        if Instant::now() >= deadline {
            forced = Some(RunStatus::TimedOut);
            break;
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    // the group dies in every case: stragglers of a program that exited are killed too
    kill_group(pid);
    let status = child.wait()?;
    let elapsed = started.elapsed();
    let status = forced.unwrap_or_else(|| match (status.code(), status.signal()) {
        (Some(c), _) => RunStatus::Exited(c),
        (None, Some(s)) => RunStatus::Signaled(s),
        _ => RunStatus::Exited(-1),
    });
    let wait = Duration::from_millis(500);
    let (stdout, t1) = out_rx.recv_timeout(wait).unwrap_or_default();
    let (stderr, t2) = err_rx.recv_timeout(wait).unwrap_or_default();
    Ok(RunResult {
        status,
        stdout,
        stderr,
        elapsed,
        truncated: t1 || t2,
        isolated,
        limited,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str, timeout_ms: u64) -> RunSpec {
        let mut s = RunSpec::new("/bin/sh", Duration::from_millis(timeout_ms));
        s.args = vec!["-c".into(), script.into()];
        s.isolation = Isolation::Off;
        s
    }

    fn no_tools() -> Tools {
        Tools::default()
    }

    fn alive(pid: i32) -> bool {
        // a zombie is dead for our purposes; /proc/<pid>/stat has the state in field 3
        std::fs::read_to_string(format!("/proc/{pid}/stat"))
            .map(|s| {
                !s.rsplit(')')
                    .next()
                    .unwrap_or("")
                    .trim_start()
                    .starts_with('Z')
            })
            .unwrap_or(false)
    }

    /// SIGKILL is delivered asynchronously: poll (bounded, generous) instead of assuming it already happened.
    fn wait_dead(pid: i32) -> bool {
        let end = Instant::now() + Duration::from_secs(30);
        while alive(pid) {
            if Instant::now() >= end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        true
    }

    fn read_pids(file: &Path) -> Vec<i32> {
        std::fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.trim().parse().ok())
            .collect()
    }

    #[test]
    fn exit_code_and_output() {
        let r = run(
            &sh("echo hi; echo err >&2; exit 3", 60_000),
            &Cancel::new(),
            &no_tools(),
        )
        .unwrap();
        assert_eq!(r.status, RunStatus::Exited(3));
        assert_eq!(r.stdout, b"hi\n");
        assert_eq!(r.stderr, b"err\n");
    }

    #[test]
    fn a_signal_is_reported() {
        let r = run(&sh("kill -SEGV $$", 60_000), &Cancel::new(), &no_tools()).unwrap();
        assert_eq!(r.status, RunStatus::Signaled(11));
    }

    #[test]
    fn timeout_reports_timed_out() {
        let t = Instant::now();
        let r = run(&sh("sleep 300", 300), &Cancel::new(), &no_tools()).unwrap();
        assert_eq!(r.status, RunStatus::TimedOut);
        assert!(r.elapsed >= Duration::from_millis(300));
        assert!(t.elapsed() < Duration::from_secs(60));
    }

    /// The kill path is the same for a timeout and a cancel; the cancel is raised only once the program has
    /// recorded every pid (no timing guess about how fast a loaded machine starts a shell tree).
    #[test]
    fn deadline_kills_the_whole_tree() {
        let dir = std::env::temp_dir().join(format!("bookx-probe-tree-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pids = dir.join("pids");
        let script = format!(
            "sleep 300 & echo $! >> {p}; (sleep 300 & echo $! >> {p}; sleep 300) & echo $! >> {p}; echo $$ >> {p}; sleep 300",
            p = pids.display()
        );
        let cancel = Cancel::new();
        let (c2, p2) = (cancel.clone(), pids.clone());
        let watcher = std::thread::spawn(move || {
            let end = Instant::now() + Duration::from_secs(60);
            while read_pids(&p2).len() < 4 && Instant::now() < end {
                std::thread::sleep(Duration::from_millis(5));
            }
            c2.cancel();
        });
        let r = run(&sh(&script, 120_000), &cancel, &no_tools()).unwrap();
        watcher.join().unwrap();
        assert_eq!(r.status, RunStatus::Cancelled);
        let list = read_pids(&pids);
        assert!(list.len() >= 4, "{list:?}");
        for p in list {
            assert!(wait_dead(p), "process {p} survived");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stragglers_of_a_program_that_exited_are_killed() {
        let dir = std::env::temp_dir().join(format!("bookx-probe-strag-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pids = dir.join("pids");
        let script = format!(
            "sleep 300 > /dev/null 2>&1 & echo $! > {}; exit 0",
            pids.display()
        );
        let r = run(&sh(&script, 60_000), &Cancel::new(), &no_tools()).unwrap();
        assert_eq!(r.status, RunStatus::Exited(0));
        let pid = read_pids(&pids)[0];
        assert!(wait_dead(pid), "process {pid} survived");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn cancel_stops_it_quickly() {
        let c = Cancel::new();
        let c2 = c.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(100));
            c2.cancel();
        });
        let r = run(&sh("sleep 300", 120_000), &c, &no_tools()).unwrap();
        assert_eq!(r.status, RunStatus::Cancelled);
        assert!(r.elapsed < Duration::from_secs(60));
    }

    #[test]
    fn output_is_capped() {
        let mut s = sh("head -c 5000000 /dev/zero | tr '\\0' x", 60_000);
        s.max_output = 1000;
        let r = run(&s, &Cancel::new(), &no_tools()).unwrap();
        assert_eq!(r.stdout.len(), 1000);
        assert!(r.truncated);
        assert_eq!(r.status, RunStatus::Exited(0));
    }

    #[test]
    fn the_environment_is_scrubbed() {
        let mut s = sh("echo \"[$HOME][$BOOKX_FOO]\"", 60_000);
        s.env = vec![("BOOKX_FOO".into(), "1".into())];
        // SAFETY-free: the parent environment is not modified; HOME of the test process must not leak
        let r = run(&s, &Cancel::new(), &no_tools()).unwrap();
        assert_eq!(String::from_utf8_lossy(&r.stdout).trim(), "[][1]");
    }

    #[test]
    fn relative_program_paths_are_refused() {
        let s = RunSpec::new("sh", Duration::from_secs(1));
        assert!(run(&s, &Cancel::new(), &no_tools()).is_err());
    }

    #[test]
    fn command_line_with_and_without_helpers() {
        let mut s = RunSpec::new("/opt/x/luajit", Duration::from_secs(1));
        s.args = vec!["a.lua".into()];
        s.read_only = vec!["/opt/x".into()];
        s.read_write = vec!["/work".into()];
        s.cwd = Some("/opt/x".into());
        s.env = vec![("K".into(), "V".into())];
        let t = Tools {
            bwrap: Some("/usr/bin/bwrap".into()),
            prlimit: Some("/usr/bin/prlimit".into()),
        };
        let (p, a, iso, lim) = build_command(&s, &t).unwrap();
        assert_eq!(p, PathBuf::from("/usr/bin/bwrap"));
        assert!(iso && lim);
        let a: Vec<String> = a.iter().map(|x| x.to_string_lossy().into_owned()).collect();
        let joined = a.join(" ");
        assert!(joined.contains("--unshare-all --die-with-parent --new-session"));
        assert!(joined.contains("--ro-bind /opt/x /opt/x"));
        assert!(joined.contains("--bind /work /work"));
        assert!(joined.contains("--chdir /opt/x"));
        assert!(joined.contains("--setenv K V"));
        assert!(joined.contains("/usr/bin/prlimit --as="));
        assert!(joined.ends_with("/opt/x/luajit a.lua"));

        let (p, a, iso, lim) = build_command(&s, &Tools::default()).unwrap();
        assert_eq!(p, PathBuf::from("/opt/x/luajit"));
        assert_eq!(a, vec![OsString::from("a.lua")]);
        assert!(!iso && !lim);

        s.isolation = Isolation::Required;
        assert!(build_command(&s, &Tools::default()).is_err());
        s.isolation = Isolation::Off;
        let (p, _, iso, _) = build_command(&s, &t).unwrap();
        assert_eq!(p, PathBuf::from("/usr/bin/prlimit"));
        assert!(!iso);
    }

    #[test]
    fn bubblewrap_hides_home_and_kills_escapees() {
        let t = Tools::detect();
        if t.bwrap.is_none() {
            eprintln!(
                "skipped: bubblewrap cannot create its namespaces here (container or sandbox)"
            );
            return;
        }
        let dir = std::env::temp_dir().join(format!("bookx-probe-bw-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // a file next to the writable folder: the program must not see it (the folder may itself live under
        // /home, so counting /home entries would depend on where the tests run)
        let secret = dir.with_extension("secret");
        std::fs::write(&secret, "s").unwrap();
        let mut s = RunSpec::new("/bin/sh", Duration::from_secs(60));
        s.args = vec![
            "-c".into(),
            format!(
                "test -e {sec} && echo LEAK; echo ok > {d}/w; echo x > /usr/nope 2>/dev/null && echo WROTE; \
                 (setsid sleep 300 &) ; echo done",
                sec = secret.display(),
                d = dir.display()
            )
            .into(),
        ];
        s.read_write = vec![dir.clone()];
        let r = run(&s, &Cancel::new(), &t).unwrap();
        assert!(r.isolated);
        let out = String::from_utf8_lossy(&r.stdout).into_owned();
        // the escapee inherited stdout: output only arrives if the namespace was killed with bwrap
        assert_eq!(out, "done\n", "{out}");
        assert!(dir.join("w").exists());
        let _ = std::fs::remove_file(secret);
        let _ = std::fs::remove_dir_all(dir);
    }
}

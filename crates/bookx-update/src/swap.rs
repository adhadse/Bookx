//! Replacing the installed folder with the staged one, after Bookx has closed.
//!
//! Run by the *new* program (`bookx --apply-update ...`, started from the staging folder), because
//! the old program's files are in use while it runs. The order keeps the old install safe:
//!
//! 1. wait for the old process to exit;
//! 2. move the install folder aside (`<name>.bookx-old`); on Windows this is retried, a virus
//!    scanner or an indexer may hold a file for a moment;
//! 3. copy the staged folder into place (a copy, not a rename: the helper itself runs from the
//!    staged folder, and Windows will not move a folder with a running program in it);
//! 4. check the new executable is there; if anything failed, put the old folder back;
//! 5. delete the old folder, start the new program, write the result to a log the next start reads.

use crate::UpdateError;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// The first argument of the helper invocation.
pub const HELPER_FLAG: &str = "--apply-update";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    /// The process to wait for (the old Bookx).
    pub pid: u32,
    /// The install folder to replace (`Bookx`, `Bookx.app`, ...).
    pub root: PathBuf,
    /// The unpacked new folder.
    pub staged: PathBuf,
    /// The executable inside both, relative to the folder.
    pub exe_rel: PathBuf,
    /// Where to write the outcome.
    pub log: PathBuf,
}

impl Job {
    /// The command line for the helper, after the program name.
    pub fn to_args(&self) -> Vec<String> {
        let s = |p: &Path| p.to_string_lossy().into_owned();
        vec![
            HELPER_FLAG.into(),
            "--pid".into(),
            self.pid.to_string(),
            "--root".into(),
            s(&self.root),
            "--staged".into(),
            s(&self.staged),
            "--exe".into(),
            s(&self.exe_rel),
            "--log".into(),
            s(&self.log),
        ]
    }

    /// Reads the helper's command line (everything after the program name). `None` when it is not
    /// a helper invocation.
    pub fn from_args(args: &[String]) -> Option<Job> {
        if args.first().map(String::as_str) != Some(HELPER_FLAG) {
            return None;
        }
        let get = |k: &str| -> Option<&String> {
            args.iter()
                .position(|a| a == k)
                .and_then(|i| args.get(i + 1))
        };
        Some(Job {
            pid: get("--pid")?.parse().ok()?,
            root: PathBuf::from(get("--root")?),
            staged: PathBuf::from(get("--staged")?),
            exe_rel: PathBuf::from(get("--exe")?),
            log: PathBuf::from(get("--log")?),
        })
    }
}

/// The folder an install is moved to while its replacement is copied in.
pub fn old_path(root: &Path) -> PathBuf {
    let mut name = root
        .file_name()
        .map(|n| n.to_os_string())
        .unwrap_or_default();
    name.push(".bookx-old");
    root.with_file_name(name)
}

/// Can Bookx replace this folder? It needs to create and rename entries next to it.
pub fn can_replace(root: &Path) -> bool {
    let Some(parent) = root.parent() else {
        return false;
    };
    let probe = parent.join(format!(".bookx-write-test-{}", std::process::id()));
    let ok = fs::create_dir(&probe).is_ok();
    let _ = fs::remove_dir(&probe);
    ok && crate::stage::is_plain_dir(root)
}

#[cfg(target_os = "linux")]
pub fn pid_alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[cfg(target_os = "macos")]
pub fn pid_alive(pid: u32) -> bool {
    Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(windows)]
pub fn pid_alive(pid: u32) -> bool {
    let sys = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let tasklist = Path::new(&sys).join("System32").join("tasklist.exe");
    Command::new(tasklist)
        .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
        .stderr(Stdio::null())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(&format!("\"{pid}\"")))
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
pub fn pid_alive(_: u32) -> bool {
    false
}

pub fn wait_for_exit(pid: u32, limit: Duration) -> bool {
    let start = Instant::now();
    while pid_alive(pid) {
        if start.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

#[cfg(unix)]
fn copy_one(from: &Path, to: &Path, meta: &fs::Metadata) -> std::io::Result<()> {
    if meta.file_type().is_symlink() {
        let target = fs::read_link(from)?;
        std::os::unix::fs::symlink(target, to)
    } else {
        fs::copy(from, to).map(|_| ())
    }
}
#[cfg(not(unix))]
fn copy_one(from: &Path, to: &Path, meta: &fs::Metadata) -> std::io::Result<()> {
    if meta.file_type().is_symlink() {
        Err(std::io::Error::other("links are not supported here"))
    } else {
        fs::copy(from, to).map(|_| ())
    }
}

/// Copies a folder tree, keeping modes and symlinks.
pub fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    fs::create_dir(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let (src, dst) = (e.path(), to.join(e.file_name()));
        let meta = fs::symlink_metadata(&src)?;
        if meta.is_dir() {
            copy_tree(&src, &dst)?;
        } else {
            copy_one(&src, &dst, &meta)?;
        }
    }
    fs::set_permissions(to, fs::metadata(from)?.permissions())?;
    Ok(())
}

fn rename_with_retry(from: &Path, to: &Path, limit: Duration) -> std::io::Result<()> {
    let start = Instant::now();
    loop {
        match fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if start.elapsed() < limit => {
                let _ = e;
                std::thread::sleep(Duration::from_millis(300));
            }
            Err(e) => return Err(e),
        }
    }
}

/// Steps 2 to 4 and the first half of 5. The old process must be gone.
pub fn swap(job: &Job, retry: Duration) -> Result<(), UpdateError> {
    let Job {
        root,
        staged,
        exe_rel,
        ..
    } = job;
    if !crate::stage::is_plain_dir(root) || !crate::stage::is_plain_dir(staged) {
        return Err(UpdateError::Io(
            "the install or staging folder is missing".into(),
        ));
    }
    if crate::stage::has_parent_dir(exe_rel) || exe_rel.is_absolute() {
        return Err(UpdateError::Archive(
            "the program path is not relative".into(),
        ));
    }
    if !staged.join(exe_rel).is_file() {
        return Err(UpdateError::Archive("the new program is missing".into()));
    }
    if root == staged || staged.starts_with(root) || root.starts_with(staged) {
        return Err(UpdateError::Io(
            "the install and staging folders overlap".into(),
        ));
    }
    let old = old_path(root);
    if old.exists() {
        fs::remove_dir_all(&old)?;
    }
    rename_with_retry(root, &old, retry)
        .map_err(|e| UpdateError::Io(format!("cannot move the old version aside: {e}")))?;
    let put_in = copy_tree(staged, root).and_then(|()| {
        if root.join(exe_rel).is_file() {
            Ok(())
        } else {
            Err(std::io::Error::other("the new program did not arrive"))
        }
    });
    if let Err(e) = put_in {
        let _ = fs::remove_dir_all(root);
        return match fs::rename(&old, root) {
            Ok(()) => Err(UpdateError::Io(format!(
                "the update failed and the old version was kept: {e}"
            ))),
            Err(e2) => Err(UpdateError::Io(format!(
                "the update failed ({e}) and the old version could not be put back ({e2}); it is in {}",
                old.display()
            ))),
        };
    }
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

/// The variables a relaunch through Launch Services must carry over, as the `NAME=VALUE` arguments of
/// `open --env`: `open` starts the app from `launchd`, which has none of this process's environment. The
/// user's own settings (`BOOKX_*`, `XDG_*`, GTK, GSK and GDK switches, `HOME`, `TMPDIR`) are the ones
/// that decide where the new instance keeps its data and how it draws. (`--env NAME` without a value
/// does NOT copy the current value on macOS: it sets the variable empty, and an empty `HOME` crashes
/// the app. Found on a real Mac.)
pub fn forwarded_env_args<I: IntoIterator<Item = (String, String)>>(vars: I) -> Vec<String> {
    let mut v: Vec<String> = vars
        .into_iter()
        .filter(|(n, val)| {
            !n.is_empty()
                && !n.contains('=')
                && !val.is_empty()
                && (n == "HOME"
                    || n == "TMPDIR"
                    || ["BOOKX_", "XDG_", "GTK_", "GSK_", "GDK_"]
                        .iter()
                        .any(|p| n.starts_with(p)))
        })
        .map(|(n, val)| format!("{n}={val}"))
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Starts the program in `root` (a new process, not tied to this one).
pub fn relaunch(root: &Path, exe_rel: &Path) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = exe_rel;
        let mut c = Command::new("/usr/bin/open");
        c.arg("-n");
        let vars = std::env::vars_os()
            .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?)));
        for a in forwarded_env_args(vars) {
            c.arg("--env").arg(a);
        }
        c.arg(root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }
    #[cfg(not(target_os = "macos"))]
    {
        relaunch_exe(&root.join(exe_rel))
    }
}

/// Starts the helper (the new program, from its staging folder), detached from this process.
pub fn spawn_helper(job: &Job) -> std::io::Result<()> {
    let exe = job.staged.join(&job.exe_rel);
    let mut c = Command::new(exe);
    c.args(job.to_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut c);
    c.spawn().map(|_| ())
}

/// The argument of the restart helper: `bookx --relaunch-after <pid>` waits for that process to exit,
/// then starts Bookx again (a second instance started at once would hand its work to the first).
pub const RELAUNCH_FLAG: &str = "--relaunch-after";

/// The pid in a restart helper's command line (everything after the program name).
pub fn relaunch_pid(args: &[String]) -> Option<u32> {
    if args.first().map(String::as_str) != Some(RELAUNCH_FLAG) {
        return None;
    }
    args.get(1)?.parse().ok()
}

/// Waits for `pid`, then starts `exe` with no arguments. The exit code is the process's.
pub fn run_relaunch(pid: u32, exe: &Path) -> i32 {
    if !wait_for_exit(pid, Duration::from_secs(120)) {
        return 2;
    }
    match relaunch_exe(exe) {
        Ok(()) => 0,
        Err(_) => 1,
    }
}

fn relaunch_exe(exe: &Path) -> std::io::Result<()> {
    let mut c = Command::new(exe);
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut c);
    c.spawn().map(|_| ())
}

fn detach(c: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        c.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        c.process_group(0);
    }
    let _ = c;
}

/// Starts `exe --relaunch-after <pid>`, detached.
pub fn spawn_relaunch(exe: &Path, pid: u32) -> std::io::Result<()> {
    let mut c = Command::new(exe);
    c.arg(RELAUNCH_FLAG)
        .arg(pid.to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    detach(&mut c);
    c.spawn().map(|_| ())
}

/// What the helper recorded, read by the next start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Updated,
    Failed(String),
}

pub fn write_outcome(log: &Path, o: &Outcome) {
    let text = match o {
        Outcome::Updated => "ok\n".to_string(),
        Outcome::Failed(m) => format!("failed\n{}\n", m.replace('\n', " ")),
    };
    if let Some(p) = log.parent() {
        let _ = fs::create_dir_all(p);
    }
    let _ = fs::write(log, text);
}

/// Reads and removes the helper's log.
pub fn take_outcome(log: &Path) -> Option<Outcome> {
    let text = fs::read_to_string(log).ok()?;
    let _ = fs::remove_file(log);
    let mut lines = text.lines();
    match lines.next()? {
        "ok" => Some(Outcome::Updated),
        "failed" => Some(Outcome::Failed(lines.next().unwrap_or("").to_string())),
        _ => None,
    }
}

/// The whole helper: wait, swap, start the new program, record the result. The exit code is the
/// process's.
pub fn run_helper(job: &Job) -> i32 {
    if !wait_for_exit(job.pid, Duration::from_secs(120)) {
        write_outcome(&job.log, &Outcome::Failed("Bookx did not close".into()));
        return 2;
    }
    match swap(job, Duration::from_secs(60)) {
        Ok(()) => {
            write_outcome(&job.log, &Outcome::Updated);
            let _ = relaunch(&job.root, &job.exe_rel);
            0
        }
        Err(e) => {
            write_outcome(&job.log, &Outcome::Failed(e.to_string()));
            // the old version is back: start it so the user is not left with nothing
            let _ = relaunch(&job.root, &job.exe_rel);
            1
        }
    }
}

/// Removes what an update leaves behind: staging folders and a moved-aside old install. Called at
/// start-up, when no helper can still be running.
pub fn clean_leftovers(updates_dir: &Path, install_root: Option<&Path>) {
    if let Ok(rd) = fs::read_dir(updates_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                let _ = fs::remove_dir_all(&p);
            }
        }
    }
    if let Some(root) = install_root {
        let old = old_path(root);
        if old.is_dir() {
            let _ = fs::remove_dir_all(old);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-swap-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn tree(root: &Path, version: &str, extra: &[(&str, &str)]) {
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(root.join("bin/bookx"), format!("program {version}")).unwrap();
        fs::write(root.join("VERSION"), version).unwrap();
        for (n, c) in extra {
            let p = root.join(n);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, c).unwrap();
        }
    }

    fn job(d: &Path) -> Job {
        Job {
            pid: 1,
            root: d.join("Bookx"),
            staged: d.join("stage/Bookx"),
            exe_rel: PathBuf::from("bin/bookx"),
            log: d.join("log"),
        }
    }

    #[test]
    fn the_command_line_round_trips() {
        let j = Job {
            pid: 4242,
            root: "/opt/my apps/Bookx".into(),
            staged: "/home/a/.cache/bookx/updates/stage/Bookx".into(),
            exe_rel: "bin/bookx.exe".into(),
            log: "/home/a/.cache/bookx/updates/apply.log".into(),
        };
        assert_eq!(Job::from_args(&j.to_args()), Some(j));
        assert_eq!(Job::from_args(&[]), None);
        assert_eq!(Job::from_args(&["--version".into()]), None);
        assert_eq!(
            Job::from_args(&[HELPER_FLAG.into(), "--pid".into(), "x".into()]),
            None
        );
    }

    #[test]
    fn the_new_version_replaces_the_old_and_the_old_folder_is_gone() {
        let d = tmp("ok");
        let j = job(&d);
        tree(
            &j.root,
            "1",
            &[("user-file.txt", "keep me out: not part of the app")],
        );
        tree(&j.staged, "2", &[("new-file.txt", "new")]);
        swap(&j, Duration::from_millis(10)).unwrap();
        assert_eq!(fs::read_to_string(j.root.join("VERSION")).unwrap(), "2");
        assert_eq!(
            fs::read_to_string(j.root.join("new-file.txt")).unwrap(),
            "new"
        );
        assert!(
            !j.root.join("user-file.txt").exists(),
            "the folder is replaced, not merged"
        );
        assert!(!old_path(&j.root).exists());
        assert!(
            j.staged.exists(),
            "the staged folder is left for the cleaner (the helper runs from it)"
        );
    }

    #[cfg(unix)]
    #[test]
    fn modes_and_links_survive_the_copy() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("modes");
        let j = job(&d);
        tree(&j.root, "1", &[]);
        tree(&j.staged, "2", &[]);
        fs::set_permissions(
            j.staged.join("bin/bookx"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        std::os::unix::fs::symlink("bookx", j.staged.join("bin/alias")).unwrap();
        swap(&j, Duration::from_millis(10)).unwrap();
        let m = fs::metadata(j.root.join("bin/bookx"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(m & 0o777, 0o755);
        assert_eq!(
            fs::read_link(j.root.join("bin/alias")).unwrap(),
            PathBuf::from("bookx")
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_failed_copy_puts_the_old_version_back() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("rollback");
        let j = job(&d);
        tree(&j.root, "1", &[]);
        tree(&j.staged, "2", &[]);
        // an unreadable file in the staged tree makes the copy fail halfway
        fs::create_dir_all(j.staged.join("zz")).unwrap();
        fs::write(j.staged.join("zz/file"), "x").unwrap();
        fs::write(j.staged.join("zz/secret"), "x").unwrap();
        fs::set_permissions(
            j.staged.join("zz/secret"),
            fs::Permissions::from_mode(0o000),
        )
        .unwrap();
        if fs::read(j.staged.join("zz/secret")).is_ok() {
            // running as root: permissions do not stop the copy, nothing to test here
            return;
        }
        let e = swap(&j, Duration::from_millis(10)).unwrap_err();
        assert!(e.to_string().contains("old version was kept"), "{e}");
        assert_eq!(fs::read_to_string(j.root.join("VERSION")).unwrap(), "1");
        assert!(!old_path(&j.root).exists());
        assert!(!j.root.join("zz").exists());
        fs::set_permissions(
            j.staged.join("zz/secret"),
            fs::Permissions::from_mode(0o644),
        )
        .unwrap();
    }

    #[test]
    fn a_staged_folder_without_the_program_is_refused_and_nothing_changes() {
        let d = tmp("noexe");
        let j = job(&d);
        tree(&j.root, "1", &[]);
        fs::create_dir_all(&j.staged).unwrap();
        fs::write(j.staged.join("VERSION"), "2").unwrap();
        assert!(swap(&j, Duration::from_millis(10)).is_err());
        assert_eq!(fs::read_to_string(j.root.join("VERSION")).unwrap(), "1");
    }

    #[test]
    fn dangerous_jobs_are_refused() {
        let d = tmp("danger");
        let mut j = job(&d);
        tree(&j.root, "1", &[]);
        tree(&j.staged, "2", &[]);
        j.exe_rel = "../outside".into();
        assert!(swap(&j, Duration::from_millis(10)).is_err());
        let mut j = job(&d);
        j.staged = j.root.clone();
        assert!(swap(&j, Duration::from_millis(10)).is_err(), "same folder");
        let mut j = job(&d);
        j.staged = j.root.join("bin");
        assert!(
            swap(&j, Duration::from_millis(10)).is_err(),
            "staged inside the install"
        );
        let mut j = job(&d);
        j.root = d.join("missing");
        assert!(swap(&j, Duration::from_millis(10)).is_err());
        assert_eq!(
            fs::read_to_string(job(&d).root.join("VERSION")).unwrap(),
            "1"
        );
    }

    #[test]
    fn a_stale_old_folder_does_not_block_the_swap() {
        let d = tmp("stale");
        let j = job(&d);
        tree(&j.root, "1", &[]);
        tree(&j.staged, "2", &[]);
        tree(&old_path(&j.root), "0", &[]);
        swap(&j, Duration::from_millis(10)).unwrap();
        assert_eq!(fs::read_to_string(j.root.join("VERSION")).unwrap(), "2");
    }

    #[test]
    fn a_mac_relaunch_carries_the_users_settings_with_their_values_and_nothing_else() {
        let vars = [
            ("PATH", "/usr/bin"),
            ("HOME", "/Users/a"),
            ("TMPDIR", "/var/folders/x/"),
            ("BOOKX_LIBRARY", "/Users/a/My Books"),
            ("BOOKX_UPDATE_CURRENT", "0.0.1"),
            ("XDG_CONFIG_HOME", "/c"),
            ("GSK_RENDERER", "cairo"),
            ("GTK_THEME", "Adwaita"),
            ("SSH_AUTH_SOCK", "/tmp/agent"),
            ("AWS_SECRET_ACCESS_KEY", "hunter2"),
            ("bookx_lower", "x"),
            ("HOME", "/Users/a"),
            ("XDG_CACHE_HOME", "/cache"),
            ("BOOKX_EMPTY", ""),
        ];
        let got = forwarded_env_args(vars.iter().map(|(a, b)| (a.to_string(), b.to_string())));
        assert_eq!(
            got,
            [
                "BOOKX_LIBRARY=/Users/a/My Books",
                "BOOKX_UPDATE_CURRENT=0.0.1",
                "GSK_RENDERER=cairo",
                "GTK_THEME=Adwaita",
                "HOME=/Users/a",
                "TMPDIR=/var/folders/x/",
                "XDG_CACHE_HOME=/cache",
                "XDG_CONFIG_HOME=/c",
            ]
        );
        // never a bare NAME: `open --env NAME` makes the variable empty
        assert!(got.iter().all(|a| a.contains('=')));
        assert!(forwarded_env_args(Vec::<(String, String)>::new()).is_empty());
    }

    #[test]
    fn the_restart_helper_line_round_trips() {
        assert_eq!(relaunch_pid(&[RELAUNCH_FLAG.into(), "42".into()]), Some(42));
        assert_eq!(relaunch_pid(&[]), None);
        assert_eq!(relaunch_pid(&[RELAUNCH_FLAG.into()]), None);
        assert_eq!(relaunch_pid(&[RELAUNCH_FLAG.into(), "x".into()]), None);
        assert_eq!(relaunch_pid(&["--version".into(), "42".into()]), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_restart_helper_starts_the_program_after_the_pid_is_gone() {
        use std::os::unix::fs::PermissionsExt;
        let d = tmp("relaunch");
        let marker = d.join("started");
        let script = d.join("prog.sh");
        fs::write(
            &script,
            format!("#!/bin/sh\necho up > {}\n", marker.display()),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(run_relaunch(4_000_000, &script), 0);
        for _ in 0..50 {
            if marker.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(marker.exists(), "the program was started");
        assert_eq!(run_relaunch(4_000_000, &d.join("missing")), 1);
    }

    #[cfg(unix)]
    fn script(path: &Path, body: &str) {
        use std::os::unix::fs::PermissionsExt;
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn wait_for(p: &Path) -> bool {
        for _ in 0..100 {
            if p.exists() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        false
    }

    // macOS restarts through `open` on an app bundle, so a script in a plain folder is not started there (see
    // `relaunch`); the real macOS restart is covered by build-aux/update-tests/macos.sh.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn the_helper_swaps_starts_the_new_program_and_records_ok() {
        let d = tmp("helper-ok");
        let mut j = job(&d);
        j.pid = 4_000_000; // no such process: nothing to wait for
        script(
            &j.root.join("bin/bookx"),
            "echo old > \"$(dirname \"$0\")/../started-old\"",
        );
        script(
            &j.staged.join("bin/bookx"),
            "echo new > \"$(dirname \"$0\")/../started\"",
        );
        assert_eq!(run_helper(&j), 0);
        assert_eq!(take_outcome(&j.log), Some(Outcome::Updated));
        assert!(
            wait_for(&j.root.join("started")),
            "the new program was started from the install folder"
        );
        assert!(!j.root.join("started-old").exists());
    }

    // macOS restarts through `open` on an app bundle, so a script in a plain folder is not started there (see
    // `relaunch`); the real macOS restart is covered by build-aux/update-tests/macos.sh.
    #[cfg(all(unix, not(target_os = "macos")))]
    #[test]
    fn a_failed_swap_starts_the_old_program_again_and_says_why() {
        let d = tmp("helper-fail");
        let mut j = job(&d);
        j.pid = 4_000_000;
        script(
            &j.root.join("bin/bookx"),
            "echo old > \"$(dirname \"$0\")/../started\"",
        );
        fs::create_dir_all(&j.staged).unwrap(); // no program inside: the swap is refused
        assert_eq!(run_helper(&j), 1);
        let Some(Outcome::Failed(m)) = take_outcome(&j.log) else {
            panic!("no failure recorded")
        };
        assert!(m.contains("missing"), "{m}");
        assert!(
            wait_for(&j.root.join("started")),
            "the old version is started so the user is not left with nothing"
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_helper_is_started_from_the_staging_folder_with_its_job() {
        let d = tmp("spawn");
        let j = job(&d);
        let out = d.join("args.txt");
        script(
            &j.staged.join("bin/bookx"),
            &format!("echo \"$@\" > {}", out.display()),
        );
        spawn_helper(&j).unwrap();
        assert!(wait_for(&out));
        let text = fs::read_to_string(&out).unwrap();
        assert!(text.starts_with("--apply-update --pid 1 --root "), "{text}");
        assert!(text.contains("--exe bin/bookx"), "{text}");
        assert!(
            spawn_helper(&Job {
                staged: d.join("nowhere"),
                ..j
            })
            .is_err()
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_restart_helper_is_started_with_the_pid_to_wait_for() {
        let d = tmp("spawn-relaunch");
        let out = d.join("args.txt");
        let exe = d.join("bookx");
        script(&exe, &format!("echo \"$@\" > {}", out.display()));
        spawn_relaunch(&exe, 4242).unwrap();
        assert!(wait_for(&out));
        assert_eq!(
            fs::read_to_string(&out).unwrap().trim(),
            "--relaunch-after 4242"
        );
    }

    #[test]
    fn a_helper_that_waits_for_nothing_gives_up_on_a_live_process() {
        // the live-process branch of `wait_for_exit` with a short limit (the helper itself waits up to two minutes)
        assert!(!wait_for_exit(
            std::process::id(),
            Duration::from_millis(250)
        ));
    }

    #[test]
    fn the_outcome_is_written_and_read_once() {
        let d = tmp("outcome");
        let log = d.join("sub/apply.log");
        write_outcome(&log, &Outcome::Updated);
        assert_eq!(take_outcome(&log), Some(Outcome::Updated));
        assert_eq!(take_outcome(&log), None, "read once");
        write_outcome(&log, &Outcome::Failed("two\nlines".into()));
        assert_eq!(
            take_outcome(&log),
            Some(Outcome::Failed("two lines".into()))
        );
        fs::write(&log, "garbage").unwrap();
        assert_eq!(take_outcome(&log), None);
    }

    #[test]
    fn replacing_needs_a_writable_parent() {
        let d = tmp("can");
        fs::create_dir_all(d.join("Bookx")).unwrap();
        assert!(can_replace(&d.join("Bookx")));
        assert!(!can_replace(&d.join("missing")));
        assert!(!can_replace(Path::new("/")));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let ro = d.join("ro");
            fs::create_dir_all(ro.join("Bookx")).unwrap();
            fs::set_permissions(&ro, fs::Permissions::from_mode(0o555)).unwrap();
            let root_user = fs::create_dir(ro.join("probe")).is_ok();
            if !root_user {
                assert!(!can_replace(&ro.join("Bookx")));
            }
            fs::set_permissions(&ro, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }

    #[test]
    fn leftovers_are_cleaned_but_not_the_running_install() {
        let d = tmp("clean");
        let updates = d.join("updates");
        fs::create_dir_all(updates.join("stage-1")).unwrap();
        fs::write(updates.join("apply.log"), "ok\n").unwrap();
        let root = d.join("Bookx");
        tree(&root, "2", &[]);
        tree(&old_path(&root), "1", &[]);
        clean_leftovers(&updates, Some(&root));
        assert!(!updates.join("stage-1").exists());
        assert!(
            updates.join("apply.log").exists(),
            "files (the log) are kept for the next read"
        );
        assert!(!old_path(&root).exists());
        assert!(root.join("VERSION").exists());
    }

    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    #[test]
    fn a_running_process_is_seen_and_a_missing_one_is_not() {
        assert!(pid_alive(std::process::id()));
        assert!(!pid_alive(4_000_000));
        assert!(wait_for_exit(4_000_000, Duration::from_millis(100)));
        assert!(!wait_for_exit(
            std::process::id(),
            Duration::from_millis(300)
        ));
    }
}

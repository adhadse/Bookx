//! Protecting a library from the two ways SQLite libraries get hurt: two writers at once, and a
//! folder on a network or synced file system (roadmap PP-C-3, PP-G-13).
//!
//! * [`acquire`] takes a lock on the file `<library>/.bookx-lock`, which also names the process
//!   that uses the library. **The lock is the kernel's file lock** (`flock`): it goes away by itself
//!   when its process ends, however it ends (a crash, a kill, an update that stops the app), and it
//!   means the same in every process on the machine. The process id in the file is only for the
//!   message: inside a Flatpak every Bookx is process 2 of its own sandbox, so a process id says
//!   nothing about who is alive (issue found while testing an audiobook: after an update killed the
//!   old Bookx, every new one found "process 2" in the file, believed it was itself another Bookx
//!   and opened the library read-only for good).
//!   A second Bookx gets [`Lock::Busy`] with a message it can show and opens the library read-only.
//! * [`fs_warnings`] reports a library on NFS/SMB/sshfs-like mounts or inside a Dropbox, Syncthing,
//!   Nextcloud … folder.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The lock file inside a library folder.
pub const LOCK_FILE: &str = ".bookx-lock";

/// Who holds a library.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockHolder {
    pub pid: u32,
    pub host: String,
    /// Unix seconds.
    pub since: i64,
    pub app: String,
    /// Written by a Bookx that holds the kernel's file lock on the file: whether the holder is
    /// alive is then decided by that lock, not by `pid`. Absent in files of older versions.
    #[serde(default)]
    pub flock: bool,
    /// Start time of the holder process (Unix seconds), `0` when unknown (Linux, older files). With the
    /// pid it tells a live holder from an unrelated process that was given the same pid later.
    #[serde(default)]
    pub start: u64,
}

impl LockHolder {
    /// A sentence for the user.
    pub fn describe(&self) -> String {
        if self.pid == 0 {
            return format!(
                "This library is already open in another {}. Close it there first, or open this \
                 library read-only.",
                self.app
            );
        }
        let when = chrono::DateTime::from_timestamp(self.since, 0)
            .map(|d| d.format("%Y-%m-%d %H:%M UTC").to_string())
            .unwrap_or_default();
        format!(
            "This library is already open in {} (process {} on {}, since {when}). \
             Close it there first, or open this library read-only. If that program is gone, \
             delete the file {LOCK_FILE} in the library folder.",
            self.app, self.pid, self.host
        )
    }
}

/// The result of asking for the lock.
#[derive(Debug)]
pub enum Lock {
    /// This process owns the library until the guard is dropped.
    Acquired(LibraryLock),
    /// Another live process owns it.
    Busy(LockHolder),
}

/// Holds the lock of a library; releases it (and removes the file) when dropped.
#[derive(Debug)]
pub struct LibraryLock {
    path: PathBuf,
    /// The open file that carries the kernel's lock, `None` on a file system that has no such lock
    /// (then the process id in the file decides, as it used to).
    file: Option<std::fs::File>,
    pid: u32,
}

impl Drop for LibraryLock {
    fn drop(&mut self) {
        let ours = match &self.file {
            Some(f) => same_file(f, &self.path),
            None => read_holder(&self.path).is_some_and(|h| h.pid == self.pid),
        };
        if ours {
            let _ = std::fs::remove_file(&self.path);
        }
        // the kernel's lock goes with `file`
    }
}

fn read_holder(path: &Path) -> Option<LockHolder> {
    serde_json::from_slice(&std::fs::read(path).ok()?).ok()
}

enum TryLock {
    Locked,
    /// Another open file description (this or another process) holds it.
    Busy,
    /// This file system or platform has no such lock.
    Unsupported,
}

/// The kernel's exclusive lock on `f` without waiting (`flock`, released when `f` is closed).
#[cfg(unix)]
fn try_lock(f: &std::fs::File) -> TryLock {
    use rustix::fs::{FlockOperation, flock};
    match flock(f, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => TryLock::Locked,
        Err(e) if e == rustix::io::Errno::WOULDBLOCK => TryLock::Busy,
        Err(_) => TryLock::Unsupported,
    }
}

#[cfg(not(unix))]
fn try_lock(_f: &std::fs::File) -> TryLock {
    TryLock::Unsupported
}

/// Whether `path` is still the file `f` was opened from (it may have been deleted or replaced).
#[cfg(unix)]
fn same_file(f: &std::fs::File, path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (f.metadata(), std::fs::metadata(path)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn same_file(_f: &std::fs::File, path: &Path) -> bool {
    path.exists()
}

/// The name of this machine.
pub fn host_name() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "this computer".into())
}

/// Whether this process runs inside a Flatpak sandbox, where process ids belong to the sandbox.
pub fn in_sandbox() -> bool {
    Path::new("/.flatpak-info").exists() || std::env::var_os("FLATPAK_ID").is_some()
}

/// What can be learned about a process id on this machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProcessProbe {
    /// No such process.
    Missing,
    /// There is one; `started` is its start time in Unix seconds when the system tells.
    Running { started: Option<u64> },
    /// The system cannot be asked.
    Unknown,
}

/// Asks the system about a process id: `/proc` on Linux, `sysinfo` (process table APIs of Windows and macOS)
/// elsewhere. No `unsafe` here: `sysinfo` wraps the system calls.
pub fn probe_process(pid: u32) -> ProcessProbe {
    #[cfg(target_os = "linux")]
    {
        if Path::new(&format!("/proc/{pid}")).exists() {
            ProcessProbe::Running { started: None }
        } else {
            ProcessProbe::Missing
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};
        if !sysinfo::IS_SUPPORTED_SYSTEM {
            return ProcessProbe::Unknown;
        }
        let mut sys = System::new();
        let p = Pid::from_u32(pid);
        sys.refresh_processes_specifics(
            ProcessesToUpdate::Some(&[p]),
            true,
            ProcessRefreshKind::nothing(),
        );
        match sys.process(p) {
            None => ProcessProbe::Missing,
            Some(proc_) => ProcessProbe::Running {
                started: Some(proc_.start_time()).filter(|t| *t > 0),
            },
        }
    }
}

/// Whether the process the lock file names (`recorded` start time, `0` = unknown) is still that process.
/// Fail safe: when it cannot be decided the holder counts as alive, so a live holder is never robbed.
pub fn same_process_alive(probe: ProcessProbe, recorded: u64) -> bool {
    match probe {
        ProcessProbe::Missing => false,
        ProcessProbe::Unknown => true,
        ProcessProbe::Running { started: None } => true,
        // clocks of the process table have one second of granularity, allow a little slack
        ProcessProbe::Running { started: Some(t) } => recorded == 0 || t.abs_diff(recorded) <= 2,
    }
}

/// Whether the process that wrote this lock is still running (see [`same_process_alive`]).
pub fn holder_alive(h: &LockHolder) -> bool {
    same_process_alive(probe_process(h.pid), h.start)
}

/// Whether a process with this id exists on this machine; undecidable counts as alive. Not meaningful for an
/// id read from a file written by another sandbox: see [`in_sandbox`].
pub fn pid_alive(pid: u32) -> bool {
    same_process_alive(probe_process(pid), 0)
}

fn own_start(pid: u32) -> u64 {
    match probe_process(pid) {
        ProcessProbe::Running { started: Some(t) } => t,
        _ => 0,
    }
}

/// Takes the lock of the library in `root` for the current process.
pub fn acquire(root: &Path, app: &str) -> Result<Lock> {
    acquire_with(
        root,
        app,
        std::process::id(),
        &host_name(),
        // a process id read from a file means nothing across sandboxes
        &|h| !in_sandbox() && holder_alive(h),
    )
}

/// [`acquire`] with the process id, host name and liveness check given (tests). `alive` is only
/// asked about a lock file written by an older Bookx, which did not use the kernel's file lock.
pub fn acquire_with(
    root: &Path,
    app: &str,
    pid: u32,
    host: &str,
    alive: &dyn Fn(&LockHolder) -> bool,
) -> Result<Lock> {
    std::fs::create_dir_all(root)
        .with_context(|| format!("cannot create the library folder {}", root.display()))?;
    let path = root.join(LOCK_FILE);
    let mine = LockHolder {
        pid,
        host: host.to_string(),
        since: chrono::Utc::now().timestamp(),
        app: app.to_string(),
        flock: true,
        start: own_start(pid),
    };
    for _ in 0..5 {
        let mut file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)
            .with_context(|| {
                format!(
                    "cannot take the lock {} (is the folder read-only?)",
                    path.display()
                )
            })?;
        match try_lock(&file) {
            TryLock::Locked => {}
            TryLock::Busy => {
                // somebody alive has it
                return Ok(Lock::Busy(read_holder(&path).unwrap_or(LockHolder {
                    pid: 0,
                    host: host.to_string(),
                    since: 0,
                    app: "Bookx".into(),
                    flock: true,
                    start: 0,
                })));
            }
            TryLock::Unsupported => {
                // no kernel lock here (some network file systems): the process id decides
                return acquire_by_pid(&path, &mine, alive);
            }
        }
        if !same_file(&file, &path) {
            continue; // the file was removed between opening and locking: start again
        }
        match read_holder(&path) {
            // an older Bookx on this machine that is really running (it holds no kernel lock)
            Some(h) if !h.flock && h.host == host && h.pid != pid && alive(&h) => {
                return Ok(Lock::Busy(h));
            }
            // a lock another computer wrote: it cannot be checked from here
            Some(h) if h.host != host => return Ok(Lock::Busy(h)),
            // ours to take: nobody holds the kernel's lock, so whatever is written is left over
            _ => {}
        }
        file.set_len(0)
            .and_then(|_| file.write_all(&serde_json::to_vec(&mine).unwrap_or_default()))
            .with_context(|| format!("cannot write {}", path.display()))?;
        return Ok(Lock::Acquired(LibraryLock {
            path,
            file: Some(file),
            pid,
        }));
    }
    match read_holder(&path) {
        Some(h) => Ok(Lock::Busy(h)),
        None => anyhow::bail!("cannot take the lock {}", path.display()),
    }
}

/// The lock by process id, for a file system that cannot lock files.
fn acquire_by_pid(
    path: &Path,
    mine: &LockHolder,
    alive: &dyn Fn(&LockHolder) -> bool,
) -> Result<Lock> {
    for _ in 0..3 {
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
        {
            Ok(mut f) => {
                f.write_all(&serde_json::to_vec(mine)?)
                    .with_context(|| format!("cannot write {}", path.display()))?;
                return Ok(Lock::Acquired(LibraryLock {
                    path: path.to_path_buf(),
                    file: None,
                    pid: mine.pid,
                }));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                match read_holder(path) {
                    // a lock of a dead process on this machine, or an unreadable one, is stale
                    Some(h) if h.host == mine.host && h.pid != mine.pid && !alive(&h) => {
                        let _ = std::fs::remove_file(path);
                    }
                    None => {
                        let _ = std::fs::remove_file(path);
                    }
                    Some(h) => return Ok(Lock::Busy(h)),
                }
            }
            Err(e) => {
                return Err(e).with_context(|| {
                    format!(
                        "cannot take the lock {} (is the folder read-only?)",
                        path.display()
                    )
                });
            }
        }
    }
    match read_holder(path) {
        Some(h) => Ok(Lock::Busy(h)),
        None => anyhow::bail!("cannot take the lock {}", path.display()),
    }
}

// -- opening a library with the guards ------------------------------------------------------------

/// A library opened with the lock taken and the folder checked.
pub struct GuardedLibrary {
    pub opened: crate::OpenedLibrary,
    /// Held while this value lives; `None` when the library is read-only.
    pub lock: Option<LibraryLock>,
    /// Who else has the library open, when someone does.
    pub busy: Option<LockHolder>,
    pub warnings: Vec<FsWarning>,
}

impl GuardedLibrary {
    /// Whether changes are refused (somebody else has the library, or it was asked for).
    pub fn read_only(&self) -> bool {
        self.opened.library.is_read_only()
    }
}

/// Opens the library in `root`. If another live process holds it, or `read_only` is asked for,
/// the library is opened read-only (nothing is written, `busy` says who has it).
pub fn open_library_guarded(root: &Path, app: &str, read_only: bool) -> Result<GuardedLibrary> {
    let (lock, busy) = if read_only {
        (None, None)
    } else {
        match acquire(root, app)? {
            Lock::Acquired(l) => (Some(l), None),
            Lock::Busy(h) => (None, Some(h)),
        }
    };
    let mut opened = crate::open_library(root)?;
    if lock.is_none() {
        opened.library.set_read_only(true);
    }
    Ok(GuardedLibrary {
        opened,
        lock,
        busy,
        warnings: fs_warnings(root),
    })
}

// -- file system warnings ----------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FsWarningKind {
    /// A network or FUSE-network file system.
    Network,
    /// A folder managed by a sync client.
    Sync,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FsWarning {
    pub kind: FsWarningKind,
    pub message: String,
}

fn is_network_fs(fstype: &str) -> bool {
    let t = fstype.to_ascii_lowercase();
    t.starts_with("nfs")
        || matches!(
            t.as_str(),
            "cifs"
                | "smb3"
                | "smbfs"
                | "afs"
                | "ceph"
                | "glusterfs"
                | "9p"
                | "ncpfs"
                | "davfs"
                | "lustre"
                | "fuse.sshfs"
                | "fuse.rclone"
                | "fuse.gvfsd-fuse"
                | "fuse.s3fs"
                | "fuse.davfs2"
                | "fuse.curlftpfs"
                | "fuse.smbnetfs"
        )
}

fn unescape_mount(s: &str) -> String {
    // /proc escapes space, tab, newline and backslash as \040-style octal
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 3 < b.len() && b[i + 1..i + 4].iter().all(u8::is_ascii_digit) {
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 4], 8) {
                out.push(v);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The file system type that holds `path`, from the text of `/proc/self/mountinfo`
/// (the mount with the longest mount point that contains the path wins).
pub fn fs_type_for(mountinfo: &str, path: &Path) -> Option<String> {
    let mut best: Option<(usize, String)> = None;
    for line in mountinfo.lines() {
        let Some((left, right)) = line.split_once(" - ") else {
            continue;
        };
        let mount_point = unescape_mount(left.split(' ').nth(4)?);
        let fstype = right.split(' ').next()?.to_string();
        if path.starts_with(&mount_point)
            && best
                .as_ref()
                .is_none_or(|(len, _)| mount_point.len() >= *len)
        {
            best = Some((mount_point.len(), fstype));
        }
    }
    best.map(|(_, t)| t)
}

/// The network file system type holding `path`, when it is one.
pub fn network_fs_type(mountinfo: &str, path: &Path) -> Option<String> {
    fs_type_for(mountinfo, path).filter(|t| is_network_fs(t))
}

/// The sync client that manages `root` or one of its parents: by marker files (`.dropbox`,
/// `.stfolder`, …) or by a typical folder name in the path.
pub fn sync_client(root: &Path, exists: &dyn Fn(&Path) -> bool) -> Option<&'static str> {
    const MARKERS: &[(&str, &str)] = &[
        (".dropbox", "Dropbox"),
        (".dropbox.cache", "Dropbox"),
        (".stfolder", "Syncthing"),
        (".stignore", "Syncthing"),
        (".sync", "Resilio Sync"),
        (".owncloudsync.log", "ownCloud/Nextcloud"),
        (".csync_journal.db", "ownCloud/Nextcloud"),
        (".nextcloudsync.log", "Nextcloud"),
    ];
    const NAMES: &[(&str, &str)] = &[
        ("dropbox", "Dropbox"),
        ("onedrive", "OneDrive"),
        ("google drive", "Google Drive"),
        ("googledrive", "Google Drive"),
        ("nextcloud", "Nextcloud"),
        ("owncloud", "ownCloud"),
        ("icloud drive", "iCloud Drive"),
        ("syncthing", "Syncthing"),
        ("resilio sync", "Resilio Sync"),
    ];
    for dir in root.ancestors().take(5) {
        for (marker, client) in MARKERS {
            if exists(&dir.join(marker)) {
                return Some(client);
            }
        }
    }
    for comp in root.components() {
        let c = comp.as_os_str().to_string_lossy().to_ascii_lowercase();
        for (name, client) in NAMES {
            if c == *name {
                return Some(client);
            }
        }
    }
    None
}

/// Everything worth warning about for the library folder `root`.
pub fn fs_warnings(root: &Path) -> Vec<FsWarning> {
    let path = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut out = Vec::new();
    if let Ok(info) = std::fs::read_to_string("/proc/self/mountinfo") {
        if let Some(t) = network_fs_type(&info, &path) {
            out.push(warning_network(&t));
        }
    }
    if let Some(c) = sync_client(&path, &|p| p.exists()) {
        out.push(warning_sync(c));
    }
    out
}

pub fn warning_network(fstype: &str) -> FsWarning {
    FsWarning {
        kind: FsWarningKind::Network,
        message: format!(
            "This library is on a network file system ({fstype}). SQLite can corrupt its database \
             there when two computers or a sleeping connection are involved. Keep the library on a \
             local disk and share it with “Share Library”, or make sure only one Bookx uses it."
        ),
    }
}

pub fn warning_sync(client: &str) -> FsWarning {
    FsWarning {
        kind: FsWarningKind::Sync,
        message: format!(
            "This library is inside a folder synced by {client}. Sync clients can copy the \
             database while it is being written and create conflicting copies. Exclude \
             bookx-library.db* from the sync, or keep the library outside it and use backups."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-guard-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn the_first_process_gets_the_lock_and_the_second_is_told_who_has_it() {
        let d = tmp();
        let a = acquire_with(&d, "Bookx", 100, "box", &|_| true).unwrap();
        assert!(matches!(a, Lock::Acquired(_)));
        let Lock::Busy(h) = acquire_with(&d, "Bookx CLI", 200, "box", &|_| true).unwrap() else {
            panic!("expected busy")
        };
        assert_eq!(
            (h.pid, h.host.as_str(), h.app.as_str()),
            (100, "box", "Bookx")
        );
        let text = h.describe();
        assert!(
            text.contains("process 100") && text.contains("read-only") && text.contains(LOCK_FILE),
            "{text}"
        );
        drop(a);
        assert!(
            !d.join(LOCK_FILE).exists(),
            "the lock goes away with its owner"
        );
        assert!(matches!(
            acquire_with(&d, "Bookx", 200, "box", &|_| true).unwrap(),
            Lock::Acquired(_)
        ));
        let _ = std::fs::remove_dir_all(d);
    }

    /// What a killed Bookx leaves behind: the file, with nobody holding the kernel's lock on it.
    fn leftover(d: &Path, pid: u32, host: &str, flock: bool) {
        let h = LockHolder {
            pid,
            host: host.into(),
            since: 1_795_851_701,
            app: "Bookx".into(),
            flock,
            start: 0,
        };
        std::fs::write(d.join(LOCK_FILE), serde_json::to_vec(&h).unwrap()).unwrap();
    }

    // The two tests below describe the kernel lock (`flock`): a leftover file is taken over whatever it says, and
    // a garbled file under a held lock is still busy. Windows decides by pid and start time instead (tests above).
    #[cfg(unix)]
    #[test]
    fn a_lock_left_by_a_killed_bookx_is_taken_over_whatever_its_pid() {
        // issue found with a Flatpak: every Bookx is process 2 of its own sandbox, so a file left
        // by a killed one named the pid of the new one (or of anything else) and the new Bookx
        // took itself for "another Bookx" and opened the library read-only for good
        for (pid, flock) in [(2, true), (2, false), (1, true), (4242, true)] {
            let d = tmp();
            leftover(&d, pid, "box", flock);
            let r = acquire_with(&d, "Bookx", 2, "box", &|_| true).unwrap();
            assert!(matches!(r, Lock::Acquired(_)), "pid {pid} flock {flock}");
            let _ = std::fs::remove_dir_all(d);
        }
    }

    #[test]
    fn a_running_bookx_is_busy_even_if_it_has_the_same_pid() {
        // two sandboxes, both process 2: only the kernel's lock tells them apart
        let d = tmp();
        let a = acquire_with(&d, "Bookx", 2, "box", &|_| false).unwrap();
        let Lock::Busy(h) = acquire_with(&d, "Bookx", 2, "box", &|_| false).unwrap() else {
            panic!("the second one must be told")
        };
        assert_eq!(h.pid, 2);
        drop(a);
        assert!(matches!(
            acquire_with(&d, "Bookx", 2, "box", &|_| false).unwrap(),
            Lock::Acquired(_)
        ));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_lock_of_an_older_bookx_still_counts_while_that_process_lives() {
        let d = tmp();
        leftover(&d, 100, "box", false);
        assert!(matches!(
            acquire_with(&d, "Bookx", 200, "box", &|h| h.pid == 100).unwrap(),
            Lock::Busy(h) if h.pid == 100
        ));
        assert!(matches!(
            acquire_with(&d, "Bookx", 200, "box", &|_| false).unwrap(),
            Lock::Acquired(_)
        ));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_lock_from_another_computer_is_never_taken_over() {
        let d = tmp();
        leftover(&d, 100, "laptop", true);
        let r = acquire_with(&d, "Bookx", 200, "desktop", &|_| false).unwrap();
        assert!(matches!(r, Lock::Busy(h) if h.host == "laptop"));
        let _ = std::fs::remove_dir_all(d);
    }

    #[cfg(unix)]
    #[test]
    fn the_lock_file_names_the_holder_for_the_message() {
        let d = tmp();
        let a = acquire_with(&d, "Bookx", 7, "box", &|_| true).unwrap();
        let h = read_holder(&d.join(LOCK_FILE)).unwrap();
        assert_eq!((h.pid, h.flock), (7, true));
        // an unreadable holder is still reported, without a made-up process id
        std::fs::write(d.join(LOCK_FILE), "").unwrap();
        let Lock::Busy(h) = acquire_with(&d, "Bookx", 8, "box", &|_| true).unwrap() else {
            panic!()
        };
        assert!(h.describe().contains("already open in another Bookx"));
        drop(a);
        let _ = std::fs::remove_dir_all(d);
    }

    fn holder(pid: u32, host: &str) -> LockHolder {
        LockHolder {
            pid,
            host: host.into(),
            since: 1_795_851_701,
            app: "Bookx".into(),
            flock: false,
            start: 0,
        }
    }

    #[test]
    fn without_kernel_locks_the_process_id_decides_as_before() {
        // a file system that cannot lock files (some network mounts) falls back to the pid
        let d = tmp();
        let path = d.join(LOCK_FILE);
        let mine = holder(200, "box");
        let a = acquire_by_pid(&path, &mine, &|_| true).unwrap();
        let Lock::Acquired(a) = a else { panic!() };
        assert!(a.file.is_none());
        // a second one meets a live holder
        let other = holder(300, "box");
        assert!(matches!(
            acquire_by_pid(&path, &other, &|_| true).unwrap(),
            Lock::Busy(h) if h.pid == 200
        ));
        // the same on another computer is never taken over
        let far = holder(300, "elsewhere");
        assert!(matches!(
            acquire_by_pid(&path, &far, &|_| false).unwrap(),
            Lock::Busy(_)
        ));
        // a dead holder's file is replaced
        let b = acquire_by_pid(&path, &other, &|h| h.pid != 200).unwrap();
        assert!(matches!(b, Lock::Acquired(_)));
        // dropping removes the file only while it still names this process
        drop(a);
        assert!(path.exists(), "the file now names the other process");
        drop(b);
        assert!(!path.exists());
        std::fs::write(&path, "garbage").unwrap();
        assert!(matches!(
            acquire_by_pid(&path, &mine, &|_| true).unwrap(),
            Lock::Acquired(l) if l.pid == 200
        ));
        let _ = std::fs::remove_dir_all(d);
    }

    // -- liveness of the holder (the pid fallback, used where there is no kernel lock: Windows, some mounts)

    #[test]
    fn a_holder_is_judged_by_pid_and_start_time_and_fails_safe() {
        use ProcessProbe::*;
        assert!(!same_process_alive(Missing, 0));
        assert!(!same_process_alive(Missing, 100));
        // cannot ask the system: treated as held, never robbed
        assert!(same_process_alive(Unknown, 100));
        assert!(same_process_alive(Running { started: None }, 100));
        // the pid is running but the start time is not the recorded one: pid reuse, the holder is gone
        assert!(!same_process_alive(
            Running {
                started: Some(5000)
            },
            100
        ));
        assert!(same_process_alive(Running { started: Some(100) }, 100));
        assert!(same_process_alive(Running { started: Some(102) }, 100));
        assert!(!same_process_alive(Running { started: Some(103) }, 100));
        // an older file without a start time: the pid alone decides
        assert!(same_process_alive(
            Running {
                started: Some(5000)
            },
            0
        ));
    }

    fn long_lived_child() -> std::process::Child {
        #[cfg(windows)]
        let mut c = std::process::Command::new("ping");
        #[cfg(windows)]
        c.args(["-n", "60", "127.0.0.1"]);
        #[cfg(not(windows))]
        let mut c = std::process::Command::new("sleep");
        #[cfg(not(windows))]
        c.arg("60");
        c.stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("spawn a child")
    }

    fn wait_gone(pid: u32) {
        for _ in 0..100 {
            if probe_process(pid) == ProcessProbe::Missing {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("process {pid} still listed");
    }

    #[test]
    fn a_pid_lock_of_a_real_process_is_kept_while_it_lives_and_taken_over_after_it_is_killed() {
        let d = tmp();
        let path = d.join(LOCK_FILE);
        let mut child = long_lived_child();
        let started = own_start(child.id());
        let theirs = LockHolder {
            pid: child.id(),
            host: "box".into(),
            since: 1_795_851_701,
            app: "Bookx".into(),
            flock: false,
            start: started,
        };
        std::fs::write(&path, serde_json::to_vec(&theirs).unwrap()).unwrap();
        let mine = holder(std::process::id(), "box");
        assert!(holder_alive(&theirs));
        assert!(matches!(
            acquire_by_pid(&path, &mine, &holder_alive).unwrap(),
            Lock::Busy(h) if h.pid == child.id()
        ));
        child.kill().unwrap();
        child.wait().unwrap();
        wait_gone(theirs.pid);
        assert!(!holder_alive(&theirs));
        assert!(matches!(
            acquire_by_pid(&path, &mine, &holder_alive).unwrap(),
            Lock::Acquired(_)
        ));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_lock_of_a_dead_process_is_taken_over_through_acquire_on_every_system() {
        // the whole path (kernel lock where there is one, pid and start time where not): whatever the file says,
        // when its writer is gone the library is ours; a live writer on this machine is kept where only the pid decides
        let d = tmp();
        leftover(&d, u32::MAX - 1, "box", false);
        let r = acquire_with(&d, "Bookx", std::process::id(), "box", &holder_alive).unwrap();
        assert!(matches!(r, Lock::Acquired(_)));
        let _ = std::fs::remove_dir_all(d);
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn a_reused_pid_with_another_start_time_is_not_the_holder() {
        let d = tmp();
        let path = d.join(LOCK_FILE);
        let mut child = long_lived_child();
        let started = own_start(child.id());
        assert!(started > 0, "the system tells the start time here");
        let reused = LockHolder {
            start: started - 10_000,
            ..holder(child.id(), "box")
        };
        std::fs::write(&path, serde_json::to_vec(&reused).unwrap()).unwrap();
        assert!(!holder_alive(&reused), "alive pid, other start: reused");
        assert!(matches!(
            acquire_by_pid(&path, &holder(std::process::id(), "box"), &holder_alive).unwrap(),
            Lock::Acquired(_)
        ));
        child.kill().unwrap();
        child.wait().unwrap();
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn this_process_is_alive_and_records_a_start_time_where_the_system_tells() {
        assert!(pid_alive(std::process::id()));
        let me = holder(std::process::id(), "box");
        let me = LockHolder {
            start: own_start(me.pid),
            ..me
        };
        assert!(holder_alive(&me));
        #[cfg(not(target_os = "linux"))]
        assert!(me.start > 0);
    }

    #[test]
    fn dropping_a_pid_lock_removes_its_own_file() {
        let d = tmp();
        let path = d.join(LOCK_FILE);
        let Lock::Acquired(a) = acquire_by_pid(&path, &holder(5, "box"), &|_| true).unwrap() else {
            panic!()
        };
        assert!(path.exists());
        drop(a);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_real_acquire_and_the_machine_facts_work() {
        let d = tmp();
        let Lock::Acquired(l) = acquire(&d, "Bookx").unwrap() else {
            panic!("a fresh folder is free")
        };
        let h = read_holder(&d.join(LOCK_FILE)).unwrap();
        assert_eq!((h.pid, h.flock), (std::process::id(), true));
        assert!(!host_name().is_empty());
        assert!(pid_alive(std::process::id()));
        let _ = in_sandbox();
        drop(l);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_folder_that_cannot_hold_the_lock_is_an_error_not_a_panic() {
        let d = tmp();
        // a file where the library folder should be
        let f = d.join("not-a-folder");
        std::fs::write(&f, "x").unwrap();
        assert!(acquire(&f, "Bookx").is_err());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_damaged_lock_file_is_replaced() {
        let d = tmp();
        std::fs::write(d.join(LOCK_FILE), "garbage").unwrap();
        assert!(matches!(
            acquire_with(&d, "Bookx", 1, "box", &|_| true).unwrap(),
            Lock::Acquired(_)
        ));
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn dropping_a_stale_guard_does_not_remove_somebody_elses_lock() {
        let d = tmp();
        let Lock::Acquired(a) = acquire_with(&d, "Bookx", 100, "box", &|_| true).unwrap() else {
            panic!()
        };
        std::fs::remove_file(d.join(LOCK_FILE)).unwrap();
        let b = acquire_with(&d, "Bookx", 200, "box", &|_| true).unwrap();
        drop(a);
        assert!(d.join(LOCK_FILE).exists());
        drop(b);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_busy_library_opens_read_only_with_the_holder_named() {
        let d = tmp();
        let root = d.join("lib");
        let first = open_library_guarded(&root, "Bookx", false).unwrap();
        assert!(!first.read_only() && first.lock.is_some() && first.busy.is_none());
        let second = open_library_guarded(&root, "Bookx CLI", false).unwrap();
        assert!(second.read_only());
        assert_eq!(
            second.busy.as_ref().map(|h| h.pid),
            Some(std::process::id())
        );
        // asked-for read-only does not touch the lock
        let third = open_library_guarded(&root, "Viewer", true).unwrap();
        assert!(third.read_only() && third.busy.is_none());
        drop(first);
        let again = open_library_guarded(&root, "Bookx", false).unwrap();
        assert!(!again.read_only());
        let _ = std::fs::remove_dir_all(d);
    }

    const MOUNTINFO: &str = "\
22 1 8:2 / / rw,relatime shared:1 - ext4 /dev/sda2 rw
40 22 0:35 / /mnt/nas rw,relatime shared:60 - nfs4 server:/export rw,vers=4.2
41 22 0:36 / /mnt/my\\040share rw,relatime - cifs //srv/share rw
42 22 0:37 / /home/me/fuse rw,nosuid - fuse.sshfs me@host: rw
43 40 0:38 / /mnt/nas/local rw - ext4 /dev/sdb1 rw
";

    #[test]
    fn network_mounts_are_recognised_by_the_longest_mount_point() {
        let t = |p: &str| network_fs_type(MOUNTINFO, Path::new(p));
        assert_eq!(t("/mnt/nas/books").as_deref(), Some("nfs4"));
        assert_eq!(t("/mnt/my share/lib").as_deref(), Some("cifs"));
        assert_eq!(t("/home/me/fuse/lib").as_deref(), Some("fuse.sshfs"));
        assert_eq!(t("/home/me/lib"), None);
        assert_eq!(
            t("/mnt/nas/local/lib"),
            None,
            "a local disk mounted below a network mount"
        );
        assert_eq!(
            fs_type_for(MOUNTINFO, Path::new("/home/me")).as_deref(),
            Some("ext4")
        );
        assert_eq!(network_fs_type("", Path::new("/x")), None);
        assert_eq!(network_fs_type("garbage line", Path::new("/x")), None);
    }

    #[test]
    fn sync_folders_are_found_by_marker_or_name() {
        let none = |_: &Path| false;
        assert_eq!(
            sync_client(Path::new("/home/me/Documents/Bookx"), &none),
            None
        );
        assert_eq!(
            sync_client(Path::new("/home/me/Dropbox/Books"), &none),
            Some("Dropbox")
        );
        let marker = |p: &Path| p == Path::new("/data/sync/.stfolder");
        assert_eq!(
            sync_client(Path::new("/data/sync/books/lib"), &marker),
            Some("Syncthing")
        );
        assert_eq!(
            sync_client(Path::new("/home/me/Nextcloud"), &none),
            Some("Nextcloud")
        );
    }

    #[test]
    fn warnings_explain_the_risk_and_the_way_out() {
        let n = warning_network("nfs4");
        assert_eq!(n.kind, FsWarningKind::Network);
        assert!(n.message.contains("Share Library"));
        let s = warning_sync("Dropbox");
        assert!(s.message.contains("Dropbox") && s.message.contains("bookx-library.db"));
        // a plain temp dir is neither
        let d = tmp();
        let w = fs_warnings(&d);
        assert!(w.iter().all(|w| w.kind != FsWarningKind::Sync));
        let _ = std::fs::remove_dir_all(d);
    }
}

//! USB mass-storage e-readers (Kobo, Kindle, PocketBook, Boox/generic).
//!
//! Detection scans a configurable list of mount roots (and `/proc/mounts` for removable file
//! systems), recognises the device by its directory layout, and copies books into the right folder
//! without ever overwriting an existing file. The Kobo database is only *detected*, not written.

use std::collections::BTreeMap;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, bail};
use bookx_core::contracts::{DeviceDriver, DeviceInfo};

use crate::identity::{
    Identity, IdentitySource, NoIdentity, Recognised, SysfsIdentity, TestIdentity, recognise,
    stable_key,
};

/// The kinds of reader this driver understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeviceKind {
    Kobo,
    Kindle,
    PocketBook,
    /// Boox and anything else that mounts as a disk with a `Books` folder.
    Generic,
}

impl DeviceKind {
    pub fn slug(&self) -> &'static str {
        match self {
            DeviceKind::Kobo => "kobo",
            DeviceKind::Kindle => "kindle",
            DeviceKind::PocketBook => "pocketbook",
            DeviceKind::Generic => "generic",
        }
    }

    pub fn from_slug(s: &str) -> Option<DeviceKind> {
        Some(match s {
            "kobo" => DeviceKind::Kobo,
            "kindle" => DeviceKind::Kindle,
            "pocketbook" => DeviceKind::PocketBook,
            "generic" => DeviceKind::Generic,
            _ => return None,
        })
    }

    pub fn label(&self) -> &'static str {
        match self {
            DeviceKind::Kobo => "Kobo",
            DeviceKind::Kindle => "Kindle",
            DeviceKind::PocketBook => "PocketBook",
            DeviceKind::Generic => "E-reader",
        }
    }

    /// Formats the device opens, best first.
    pub fn preferred_formats(&self) -> &'static [&'static str] {
        match self {
            DeviceKind::Kobo => &["kepub.epub", "epub"],
            DeviceKind::Kindle => &["azw3", "mobi", "epub"],
            DeviceKind::PocketBook => &["epub", "pdf", "fb2"],
            DeviceKind::Generic => &["epub"],
        }
    }

    /// Folder (relative to the mount) books are copied into; empty is the top level of the device.
    /// A Kobo takes books at the top level (its own help says to drag them onto the drive; calibre's
    /// driver sends there too), so they show up in My Books and in KOReader's home folder without a
    /// folder in between. The Generic kind reuses an existing `Books` / `books` folder, keeping its
    /// case. Why each default is what it is: `docs/device-default-folders.md`.
    pub fn target_subdir(&self, mount: &Path) -> PathBuf {
        match self {
            DeviceKind::Kobo => PathBuf::new(),
            DeviceKind::Kindle => PathBuf::from("documents"),
            DeviceKind::PocketBook => PathBuf::from("Books"),
            DeviceKind::Generic => {
                if mount.join("books").is_dir() && !mount.join("Books").is_dir() {
                    PathBuf::from("books")
                } else {
                    PathBuf::from("Books")
                }
            }
        }
    }
}

/// First entry of the kind's preference list that is in `available` (case-insensitive).
pub fn choose_format<'a>(kind: DeviceKind, available: &[&'a str]) -> Option<&'a str> {
    kind.preferred_formats().iter().find_map(|want| {
        available
            .iter()
            .copied()
            .find(|have| have.eq_ignore_ascii_case(want))
    })
}

/// What the directory layout of a drive looks like. This is **only a hint** about a drive that is
/// already known to be an e-reader (the MTP storage of a device, `bookx-cli device-check`'s
/// "layout agrees" line); anyone can create these folders on a flash drive, so it is never used to
/// decide whether something is a device (issues #57 and #58). See [`crate::identity`].
pub fn layout_hint(root: &Path) -> Option<DeviceKind> {
    if root.join(".kobo").is_dir() {
        Some(DeviceKind::Kobo)
    } else if root.join("documents").is_dir() && root.join("system").is_dir() {
        Some(DeviceKind::Kindle)
    } else if root.join("system").join("config").exists() {
        Some(DeviceKind::PocketBook)
    } else if root.join("Books").is_dir() || root.join("books").is_dir() {
        Some(DeviceKind::Generic)
    } else {
        None
    }
}

/// Path of the Kobo library database if present (read-only knowledge: it is never written).
pub fn kobo_db_path(mount: &Path) -> Option<PathBuf> {
    let p = mount.join(".kobo").join("KoboReader.sqlite");
    p.is_file().then_some(p)
}

/// One line of `/proc/mounts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    pub source: String,
    pub mount_point: PathBuf,
    pub fstype: String,
    pub options: String,
}

fn unescape_mount_field(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\'
            && i + 4 <= b.len()
            && b[i + 1..i + 4].iter().all(|c| (b'0'..=b'7').contains(c))
        {
            let v = (b[i + 1] - b'0') as u32 * 64
                + (b[i + 2] - b'0') as u32 * 8
                + (b[i + 3] - b'0') as u32;
            if v <= 255 {
                out.push(v as u8);
                i += 4;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Parses the text of `/proc/mounts`; malformed lines are skipped.
pub fn parse_proc_mounts(text: &str) -> Vec<MountEntry> {
    text.lines()
        .filter_map(|line| {
            let mut f = line.split_whitespace();
            let source = f.next()?;
            let mp = f.next()?;
            let fstype = f.next()?;
            let options = f.next().unwrap_or("");
            Some(MountEntry {
                source: unescape_mount_field(source),
                mount_point: PathBuf::from(unescape_mount_field(mp)),
                fstype: fstype.to_string(),
                options: options.to_string(),
            })
        })
        .collect()
}

/// File systems e-readers use when they appear as a USB disk.
pub fn is_removable_fstype(fstype: &str) -> bool {
    matches!(
        fstype,
        "vfat" | "exfat" | "ntfs" | "ntfs3" | "fuseblk" | "msdos" | "udf" | "hfsplus" | "iso9660"
    )
}

/// Mount points of removable-looking file systems, excluding the boot partition.
pub fn removable_mounts(entries: &[MountEntry]) -> Vec<PathBuf> {
    entries
        .iter()
        .filter(|e| is_removable_fstype(&e.fstype))
        .filter(|e| !e.mount_point.starts_with("/boot") && !e.mount_point.starts_with("/efi"))
        .map(|e| e.mount_point.clone())
        .collect()
}

/// `/run/media/$USER`, `/media/$USER`, `/mnt` (the user part is skipped when unknown).
pub fn default_roots_for(user: Option<&str>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(u) = user.filter(|u| !u.is_empty() && !u.contains('/')) {
        roots.push(PathBuf::from("/run/media").join(u));
        roots.push(PathBuf::from("/media").join(u));
    } else {
        roots.push(PathBuf::from("/run/media"));
        roots.push(PathBuf::from("/media"));
    }
    roots.push(PathBuf::from("/mnt"));
    roots
}

/// macOS mounts every volume under `/Volumes/<name>`: the entries of that directory, without the
/// boot volume (a symlink to `/` named like `Macintosh HD`, which the caller filters out by passing
/// only real directories) and hidden entries. Pure: the caller lists the directory.
pub fn macos_volume_roots(volume_names: &[String]) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = volume_names
        .iter()
        .filter(|n| !n.is_empty() && !n.starts_with('.') && !n.contains('/') && *n != "..")
        .filter(|n| {
            !n.starts_with("Macintosh HD")
                && !matches!(n.as_str(), "Recovery" | "Preboot" | "VM" | "Update")
        })
        .map(|n| PathBuf::from("/Volumes").join(n))
        .collect();
    v.sort();
    v
}

/// Windows exposes removable drives as `E:\`, `F:\`...: the drive letters D to Z that
/// `is_present` reports (C is the system drive, A and B are legacy floppies). Pure: the caller
/// supplies the existence check.
pub fn windows_drive_roots(is_present: impl Fn(char) -> bool) -> Vec<PathBuf> {
    ('D'..='Z')
        .filter(|c| is_present(*c))
        .map(|c| PathBuf::from(format!("{c}:\\")))
        .collect()
}

/// Where to look for mounted readers on this operating system: `(roots, mounts)`. A *root* is a
/// directory whose sub-directories are the mounts (Linux: `/run/media/$USER`, `/media/$USER`,
/// `/mnt`); a *mount* is a mount point itself (macOS: each entry of `/Volumes`; Windows: each present
/// drive letter D to Z).
pub fn platform_scan(user: Option<&str>) -> (Vec<PathBuf>, Vec<PathBuf>) {
    if cfg!(target_os = "macos") {
        let names: Vec<String> = std::fs::read_dir("/Volumes")
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| e.path().is_dir() && !e.path().is_symlink())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        (Vec::new(), macos_volume_roots(&names))
    } else if cfg!(windows) {
        (
            Vec::new(),
            windows_drive_roots(|c| Path::new(&format!("{c}:\\")).exists()),
        )
    } else {
        (default_roots_for(user), Vec::new())
    }
}

const MAX_NAME_BYTES: usize = 200;

/// Makes a name safe on FAT/exFAT/ext4 (no separators, reserved characters, control characters,
/// leading dots or spaces, trailing dots) and bounded in length, keeping the extension.
pub fn sanitize_file_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned
        .trim_matches(|c: char| c.is_whitespace() || c == '.')
        .to_string();
    // keep the extension when shortening
    let ext_len = ext_of(&cleaned).map(|e| e.len() + 1).unwrap_or(0).min(20);
    let mut out = cleaned;
    if out.len() > MAX_NAME_BYTES {
        let keep_ext = out[out.len() - ext_len..].to_string();
        let mut cut = MAX_NAME_BYTES - ext_len;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
        out = format!("{}{}", out.trim_end(), keep_ext);
    }
    if out.is_empty() {
        return "book".to_string();
    }
    out
}

fn ext_of(name: &str) -> Option<&str> {
    if name.to_ascii_lowercase().ends_with(".kepub.epub") {
        return Some(&name[name.len() - "kepub.epub".len()..]);
    }
    let (stem, ext) = name.rsplit_once('.')?;
    (!stem.is_empty() && !ext.is_empty()).then_some(ext)
}

fn split_ext(name: &str) -> (&str, &str) {
    match ext_of(name) {
        Some(e) => (
            &name[..name.len() - e.len() - 1],
            &name[name.len() - e.len() - 1..],
        ),
        None => (name, ""),
    }
}

/// `name`, or `stem (1).ext`, `stem (2).ext`, ... the first one not present in `dir`.
pub fn unique_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_string();
    }
    let (stem, ext) = split_ext(name);
    for n in 1..10_000 {
        let cand = format!("{stem} ({n}){ext}");
        if !dir.join(&cand).exists() {
            return cand;
        }
    }
    format!("{stem} ({}){ext}", uuid::Uuid::new_v4())
}

/// `mount` joined with a folder below it; an empty `sub` is the top level, without a stray `/`.
pub fn under(mount: &Path, sub: &Path) -> PathBuf {
    if sub.as_os_str().is_empty() {
        mount.to_path_buf()
    } else {
        mount.join(sub)
    }
}

/// True when `folder` names the top level of the device: `/`, `.` or `./`. It is how a person says
/// "no folder" for a kind whose usual folder is another one (a Kindle's `documents`).
pub fn is_top_level(folder: &str) -> bool {
    let f = folder.trim();
    f == "." || f == "./" || (!f.is_empty() && f.chars().all(|c| c == '/'))
}

/// The folder as it is stored: empty stays empty (the kind's usual folder), the top-level spellings
/// become [`TOP_LEVEL`], anything else loses its surrounding spaces and slashes.
pub fn normalize_folder(typed: &str) -> String {
    if is_top_level(typed) {
        TOP_LEVEL.to_string()
    } else {
        typed.trim().trim_matches('/').to_string()
    }
}

/// How the top level of the device is written in the settings.
pub const TOP_LEVEL: &str = "/";

/// `folder` (a path written with `/`, relative to the device) below `mount`, each part checked and
/// made safe for FAT. Used for the folder the user chose to send books to; `/` is the top level.
pub fn resolve_folder(mount: &Path, folder: &str) -> Result<PathBuf> {
    if is_top_level(folder) {
        return Ok(mount.to_path_buf());
    }
    if let Some(p) = folder_problem(folder) {
        bail!("{}", p.message());
    }
    let mut dir = mount.to_path_buf();
    for part in folder.split('/').map(str::trim).filter(|p| !p.is_empty()) {
        dir.push(sanitize_file_name(part));
    }
    Ok(dir)
}

/// Why a folder cannot be used as the folder books are sent to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderProblem {
    /// Absolute, a backslash or a control character: it must be written like `koreader/books`.
    NotRelative,
    /// `..`, `.` or a drive letter: it would not stay on the device.
    LeavesDevice,
}

impl FolderProblem {
    pub fn message(self) -> &'static str {
        match self {
            FolderProblem::NotRelative => {
                "Use a folder below the device, written like koreader/books"
            }
            FolderProblem::LeavesDevice => {
                "The folder must stay on the device: no .. and no drive letter"
            }
        }
    }
}

/// Why `folder` cannot be a folder on the device, or `None`: it must be relative and stay inside
/// the device (no `..`, no drive letter, no backslash).
pub fn folder_problem(folder: &str) -> Option<FolderProblem> {
    if is_top_level(folder) {
        return None;
    }
    let f = folder.trim();
    if f.starts_with('/') || f.contains('\\') || f.contains('\0') {
        return Some(FolderProblem::NotRelative);
    }
    let mut parts = f.split('/').map(str::trim).filter(|p| !p.is_empty());
    if parts.any(|p| p == ".." || p == "." || p.contains(':')) {
        return Some(FolderProblem::LeavesDevice);
    }
    None
}

/// Rejects names that try to leave the target folder.
fn check_requested_name(file_name: &str) -> Result<()> {
    if file_name.trim().is_empty() {
        bail!("empty file name");
    }
    if file_name.contains('/') || file_name.contains('\\') || file_name.contains('\0') {
        bail!("refusing file name with a path separator: {file_name:?}");
    }
    if matches!(
        Path::new(file_name).components().next(),
        Some(Component::ParentDir)
    ) || file_name == "."
        || file_name == ".."
    {
        bail!("refusing path traversal: {file_name:?}");
    }
    Ok(())
}

pub(crate) const BOOK_EXTENSIONS: &[&str] = &[
    "epub", "kepub", "mobi", "azw", "azw3", "pdf", "fb2", "txt", "cbz", "djvu",
];

/// The most directory entries one listing looks at: the top level of a device can hold a whole library.
const MAX_ENTRIES: usize = 200_000;

fn collect_books(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let mut seen = 0;
    collect_books_bounded(dir, depth, out, &mut seen);
}

fn collect_books_bounded(dir: &Path, depth: usize, out: &mut Vec<PathBuf>, seen: &mut usize) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        *seen += 1;
        if *seen > MAX_ENTRIES {
            return;
        }
        let name = e.file_name().to_string_lossy().to_ascii_lowercase();
        if name.starts_with('.') {
            continue;
        }
        let p = e.path();
        if p.is_dir() {
            // KOReader keeps a `<book>.sdr` folder of notes next to every book it opened: no books in there
            if depth > 0 && !name.ends_with(".sdr") {
                collect_books_bounded(&p, depth - 1, out, seen);
            }
        } else if p
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| BOOK_EXTENSIONS.contains(&x.to_ascii_lowercase().as_str()))
        {
            out.push(p);
        }
    }
}

/// A mounted volume and what is known about the hardware behind it.
#[derive(Debug, Clone)]
pub struct Volume {
    pub mount: PathBuf,
    pub identity: Identity,
}

/// A drive the user said is an e-reader, remembered by its stable key
/// ([`crate::identity::stable_key`]), never by a serial number.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct UserDrive {
    pub key: String,
    /// A [`DeviceKind`] slug.
    pub kind: String,
    /// Folder on the drive books go into; empty means the kind's usual folder.
    pub folder: String,
}

/// Why a drive is not offered as an e-reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotIdentified {
    /// The hardware facts were read and are not a known e-reader.
    Unknown,
    /// The hardware facts could not be read here (no sysfs, a sandbox, another platform).
    Unreadable,
}

/// A removable drive that is not an e-reader we recognise: listed only under "Other drives".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherDrive {
    pub mount: PathBuf,
    /// Shown to the person at the keyboard (volume label, else the mount folder's name).
    pub name: String,
    pub key: String,
    pub size_bytes: Option<u64>,
    /// USB vendor and product id (public, not personal), when known.
    pub usb_ids: Option<(u16, u16)>,
    pub why: NotIdentified,
}

/// A drive offered as an e-reader, or as extra storage of one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub info: DeviceInfo,
    /// Set for devices recognised by their hardware.
    pub recognised: Option<Recognised>,
    pub user_chosen: bool,
    /// An SD card or second disk of another device (see `info.parent`).
    pub is_card: bool,
    /// USB device path that groups the volumes of one device.
    pub group: Option<String>,
    /// The key a user's choice for this drive is remembered by ([`drive_key`]).
    pub key: String,
}

/// The outcome of looking at the mounted drives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Analysis {
    pub found: Vec<Found>,
    pub others: Vec<OtherDrive>,
}

fn dir_name(mount: &Path) -> String {
    mount
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| mount.display().to_string())
}

/// The key a drive is remembered by: [`stable_key`], else a hash of the mount folder's name.
pub fn drive_key(v: &Volume) -> String {
    stable_key(&v.identity).unwrap_or_else(|| {
        stable_key(&Identity {
            label: Some(dir_name(&v.mount)),
            size_bytes: v.identity.size_bytes.or(Some(0)),
            ..Default::default()
        })
        .unwrap_or_default()
    })
}

const USER_PREFIX: &str = "user-";

/// Splits `device.id` into (is user chosen, kind).
fn id_kind(id: &str) -> Option<(bool, DeviceKind)> {
    let (slug, _) = id.split_once(':')?;
    let (user, slug) = match slug.strip_prefix(USER_PREFIX) {
        Some(s) => (true, s),
        None => (false, slug),
    };
    DeviceKind::from_slug(slug).map(|k| (user, k))
}

/// Decides which volumes are e-readers: by hardware identity (or the user's say-so), never by
/// folder names. Volumes of one recognised USB device are grouped: the first (lowest LUN, then
/// partition) is the device, the others are additional storage under it. Pure.
pub fn analyse(volumes: &[Volume], user: &[UserDrive]) -> Analysis {
    use std::collections::HashMap;
    let mut recognised: HashMap<&str, Recognised> = HashMap::new();
    for v in volumes {
        if let Some(u) = &v.identity.usb {
            if !recognised.contains_key(u.path.as_str()) {
                if let Some(r) = recognise(&v.identity) {
                    recognised.insert(&u.path, r);
                }
            }
        }
    }
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, v) in volumes.iter().enumerate() {
        if let Some(u) = &v.identity.usb {
            if recognised.contains_key(u.path.as_str()) {
                groups.entry(&u.path).or_default().push(i);
            }
        }
    }
    let mut found: Vec<(usize, Found)> = Vec::new();
    for (path, mut idx) in groups {
        let r = &recognised[path];
        idx.sort_by_key(|&i| {
            let id = &volumes[i].identity;
            (id.lun.unwrap_or(0), id.partition, volumes[i].mount.clone())
        });
        let main_id = format!("{}:{}", r.kind.slug(), volumes[idx[0]].mount.display());
        for (n, &i) in idx.iter().enumerate() {
            let mount = volumes[i].mount.clone();
            let dir = dir_name(&mount);
            let is_card = n > 0;
            found.push((
                i,
                Found {
                    info: DeviceInfo {
                        id: format!("{}:{}", r.kind.slug(), mount.display()),
                        name: if is_card {
                            format!("{}, memory card ({dir})", r.model)
                        } else {
                            format!("{} ({dir})", r.model)
                        },
                        mount,
                        parent: is_card.then(|| main_id.clone()),
                    },
                    recognised: Some(r.clone()),
                    user_chosen: false,
                    is_card,
                    group: Some(path.to_string()),
                    key: drive_key(&volumes[i]),
                },
            ));
        }
    }
    let grouped: std::collections::HashSet<usize> = found.iter().map(|(i, _)| *i).collect();
    let mut others = Vec::new();
    for (i, v) in volumes.iter().enumerate() {
        if grouped.contains(&i) {
            continue;
        }
        let key = drive_key(v);
        let chosen = user
            .iter()
            .find(|u| u.key == key)
            .and_then(|u| DeviceKind::from_slug(&u.kind));
        if let Some(kind) = chosen {
            found.push((
                i,
                Found {
                    info: DeviceInfo {
                        id: format!("{USER_PREFIX}{}:{}", kind.slug(), v.mount.display()),
                        name: format!("{} ({})", kind.label(), dir_name(&v.mount)),
                        mount: v.mount.clone(),
                        parent: None,
                    },
                    recognised: None,
                    user_chosen: true,
                    is_card: false,
                    group: None,
                    key: key.clone(),
                },
            ));
            continue;
        }
        others.push(OtherDrive {
            mount: v.mount.clone(),
            name: v
                .identity
                .label
                .clone()
                .filter(|l| !l.trim().is_empty())
                .unwrap_or_else(|| dir_name(&v.mount)),
            key,
            size_bytes: v.identity.size_bytes,
            usb_ids: v.identity.usb.as_ref().map(|u| (u.vendor_id, u.product_id)),
            why: if v.identity.readable {
                NotIdentified::Unknown
            } else {
                NotIdentified::Unreadable
            },
        });
    }
    found.sort_by_key(|(i, _)| *i);
    Analysis {
        found: found.into_iter().map(|(_, f)| f).collect(),
        others,
    }
}

/// Runs `f` on its own thread and gives up after `timeout`: a dead mount can block a `stat`
/// forever, and nothing that reads a drive may freeze the caller. The stuck thread is left behind.
pub fn bounded<T: Send + 'static>(
    timeout: std::time::Duration,
    f: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    rx.recv_timeout(timeout).ok()
}

/// What `bookx-cli device-check` and the app's report want to know about one mount.
#[derive(Debug, Clone)]
pub struct Inspection {
    pub volume: Volume,
    pub found: Option<Found>,
    pub other: Option<OtherDrive>,
    /// Everything recognised as part of the same USB device (the device and its cards).
    pub group: Vec<Found>,
}

/// The USB mass-storage driver.
#[derive(Debug, Clone)]
pub struct MassStorageDriver {
    /// Fixture mode: directories below these are mounts. Real mode: where the desktop mounts
    /// removable media, used when sysfs cannot be read.
    roots: Vec<PathBuf>,
    /// Mount points taken as they are (macOS volumes, Windows drives).
    mounts: Vec<PathBuf>,
    proc_mounts: Option<PathBuf>,
    identity: std::sync::Arc<dyn IdentitySource>,
    fixture: bool,
    user_drives: Vec<UserDrive>,
    /// The folder books go to, by kind slug (`kindle`, `kobo`…); a kind without one uses its default.
    send_folders: BTreeMap<String, String>,
}

impl Default for MassStorageDriver {
    fn default() -> Self {
        MassStorageDriver::new()
    }
}

impl MassStorageDriver {
    /// The real machine: `/proc/mounts` and sysfs on Linux; on other systems the volumes are listed
    /// but nothing can be identified, so they are only offered under "Other drives".
    pub fn new() -> MassStorageDriver {
        let user = std::env::var("USER").ok();
        let (roots, mounts) = platform_scan(user.as_deref());
        let linux = cfg!(target_os = "linux");
        MassStorageDriver {
            roots,
            mounts,
            proc_mounts: linux.then(|| PathBuf::from("/proc/mounts")),
            identity: if linux {
                std::sync::Arc::new(SysfsIdentity::default())
            } else {
                std::sync::Arc::new(NoIdentity)
            },
            fixture: false,
            user_drives: Vec::new(),
            send_folders: BTreeMap::new(),
        }
    }

    /// Test fixtures: every directory below the roots is a mounted drive, and its identity comes
    /// from `<mount>/.bookx-test-identity` (see [`TestIdentity`]). Only this constructor honours that file.
    pub fn with_roots(roots: Vec<PathBuf>) -> MassStorageDriver {
        MassStorageDriver {
            roots,
            mounts: Vec::new(),
            proc_mounts: None,
            identity: std::sync::Arc::new(TestIdentity),
            fixture: true,
            user_drives: Vec::new(),
            send_folders: BTreeMap::new(),
        }
    }

    /// File to read mount information from instead of `/proc/mounts`; `None` disables it.
    pub fn with_proc_mounts(mut self, path: Option<PathBuf>) -> MassStorageDriver {
        self.proc_mounts = path;
        self
    }

    /// Where identity facts come from (tests build fake sysfs trees).
    pub fn with_identity(
        mut self,
        source: std::sync::Arc<dyn IdentitySource>,
    ) -> MassStorageDriver {
        self.identity = source;
        self
    }

    /// Drives the user chose to treat as e-readers.
    pub fn with_user_drives(mut self, drives: Vec<UserDrive>) -> MassStorageDriver {
        self.user_drives = drives;
        self
    }

    /// The folder books are sent to per kind of device (`kindle` → `koreader/books`), relative to
    /// the device. An empty or unusable entry is ignored and the kind's default is used.
    pub fn with_send_folders(mut self, folders: BTreeMap<String, String>) -> MassStorageDriver {
        self.send_folders = folders;
        self
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    fn proc_entries(&self) -> Vec<MountEntry> {
        self.proc_mounts
            .as_ref()
            .and_then(|pm| std::fs::read_to_string(pm).ok())
            .map(|t| parse_proc_mounts(&t))
            .unwrap_or_default()
    }

    fn keep(&self, id: &Identity, mount: &Path) -> bool {
        id.usb.is_some()
            || id.removable == Some(true)
            || (!id.readable && self.roots.iter().any(|r| mount.starts_with(r)))
    }

    /// The mounted removable drives. Reads `/proc/mounts` and sysfs only; it never looks inside a
    /// drive, so a dead mount cannot block it.
    pub fn volumes(&self) -> Vec<Volume> {
        let mut out: Vec<Volume> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut push = |out: &mut Vec<Volume>, mount: PathBuf, identity: Identity| {
            if seen.insert(mount.clone()) {
                out.push(Volume { mount, identity });
            }
        };
        if self.fixture {
            for root in &self.roots {
                let Ok(rd) = std::fs::read_dir(root) else {
                    continue;
                };
                let mut dirs: Vec<PathBuf> = rd
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_dir())
                    .collect();
                dirs.sort();
                for d in dirs {
                    let identity = self.identity.identify(&d, "");
                    push(&mut out, d, identity);
                }
            }
        }
        for e in self.proc_entries() {
            if !is_removable_fstype(&e.fstype)
                || e.mount_point.starts_with("/boot")
                || e.mount_point.starts_with("/efi")
            {
                continue;
            }
            let identity = self.identity.identify(&e.mount_point, &e.source);
            if self.keep(&identity, &e.mount_point) {
                push(&mut out, e.mount_point, identity);
            }
        }
        for m in &self.mounts {
            let identity = self.identity.identify(m, "");
            push(&mut out, m.clone(), identity);
        }
        out
    }

    /// Decides which mounted drives are e-readers and which are other drives.
    pub fn scan(&self) -> Analysis {
        analyse(&self.volumes(), &self.user_drives)
    }

    fn volume_for(&self, mount: &Path) -> Volume {
        let source = self
            .proc_entries()
            .into_iter()
            .find(|e| e.mount_point == mount)
            .map(|e| e.source)
            .unwrap_or_default();
        Volume {
            mount: mount.to_path_buf(),
            identity: self.identity.identify(mount, &source),
        }
    }

    /// Everything known about one mount, for `bookx-cli device-check`.
    pub fn inspect(&self, mount: &Path) -> Inspection {
        let canon = std::fs::canonicalize(mount).unwrap_or_else(|_| mount.to_path_buf());
        let mut vols = self.volumes();
        let pos = vols
            .iter()
            .position(|v| v.mount == canon || v.mount == mount);
        let volume = match pos {
            Some(p) => vols[p].clone(),
            None => {
                let v = self.volume_for(&canon);
                vols.push(v.clone());
                v
            }
        };
        let a = analyse(&vols, &self.user_drives);
        let found = a
            .found
            .iter()
            .find(|f| f.info.mount == volume.mount)
            .cloned();
        let other = a.others.iter().find(|o| o.mount == volume.mount).cloned();
        let group = match volume.identity.usb.as_ref() {
            Some(u) => a
                .found
                .iter()
                .filter(|f| f.group.as_deref() == Some(u.path.as_str()))
                .cloned()
                .collect(),
            None => Vec::new(),
        };
        Inspection {
            volume,
            found,
            other,
            group,
        }
    }

    /// The remembered choice for a user-chosen drive.
    fn user_drive_for(&self, mount: &Path) -> Option<&UserDrive> {
        let key = drive_key(&self.volume_for(mount));
        self.user_drives.iter().find(|u| u.key == key)
    }

    /// The kind of a device returned by [`DeviceDriver::detect`] (from its id).
    pub fn kind_of(&self, device: &DeviceInfo) -> Option<DeviceKind> {
        id_kind(&device.id).map(|(_, k)| k)
    }

    /// Whether the user said this drive is an e-reader (as opposed to Bookx recognising it).
    pub fn is_user_chosen(device: &DeviceInfo) -> bool {
        id_kind(&device.id).is_some_and(|(user, _)| user)
    }

    /// Formats this particular device opens, best first.
    pub fn formats_for(&self, device: &DeviceInfo) -> &'static [&'static str] {
        self.kind_of(device)
            .map(|k| k.preferred_formats())
            .unwrap_or(&["epub"])
    }

    /// Folder on the device books are sent to.
    pub fn target_dir(&self, device: &DeviceInfo) -> Result<PathBuf> {
        let kind = self.kind_of(device).context("not a recognised e-reader")?;
        if Self::is_user_chosen(device) {
            if let Some(u) = self.user_drive_for(&device.mount) {
                if is_top_level(&u.folder) {
                    return Ok(device.mount.clone());
                }
                let f = u.folder.trim().trim_matches('/');
                if !f.is_empty() {
                    let mut dir = device.mount.clone();
                    for part in f.split('/') {
                        check_requested_name(part)?;
                        dir.push(sanitize_file_name(part));
                    }
                    return Ok(dir);
                }
            }
        }
        if let Some(f) = self.send_folders.get(kind.slug()) {
            if !f.trim().is_empty() {
                return resolve_folder(&device.mount, f);
            }
        }
        Ok(under(&device.mount, &kind.target_subdir(&device.mount)))
    }
    /// Like [`DeviceDriver::send`], but into folders below the target folder (a save-path
    /// template, see [`crate::devfs::render_template`]). Every folder name is sanitised again here.
    pub fn send_in(
        &self,
        device: &DeviceInfo,
        subdirs: &[String],
        file_name: &str,
        bytes: &[u8],
    ) -> Result<PathBuf> {
        check_requested_name(file_name)?;
        if !device.mount.is_dir() {
            bail!("device is not mounted: {}", device.mount.display());
        }
        let mut dir = self.target_dir(device)?;
        for d in subdirs {
            check_requested_name(d)?;
            dir.push(sanitize_file_name(d));
        }
        write_new_file(&device.mount, &dir, file_name, bytes)
    }
}

impl DeviceDriver for MassStorageDriver {
    fn id(&self) -> &'static str {
        "usb-mass-storage"
    }

    fn detect(&self) -> Vec<DeviceInfo> {
        self.scan().found.into_iter().map(|f| f.info).collect()
    }

    /// Driver-wide default; use [`MassStorageDriver::formats_for`] for a specific device.
    fn preferred_formats(&self) -> &'static [&'static str] {
        &["epub"]
    }

    fn send(&self, device: &DeviceInfo, file_name: &str, bytes: &[u8]) -> Result<PathBuf> {
        self.send_in(device, &[], file_name, bytes)
    }

    fn list(&self, device: &DeviceInfo) -> Result<Vec<PathBuf>> {
        let dir = self.target_dir(device)?;
        let mut out = Vec::new();
        collect_books(&dir, 4, &mut out);
        out.sort();
        Ok(out)
    }
}

/// Creates `dir` (inside `mount`) and writes `bytes` as a new file named after `file_name`, never
/// overwriting: a taken name gets ` (1)`, ` (2)`…
pub(crate) fn write_new_file(
    mount: &Path,
    dir: &Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let real_dir = std::fs::canonicalize(dir)?;
    let real_mount = std::fs::canonicalize(mount)?;
    if !real_dir.starts_with(&real_mount) {
        bail!("target folder escapes the device");
    }
    // the path handed back is spelled like the mount the caller gave (not the canonical `/private/var/...`
    // or `\\?\C:\...` form), so it compares with what `list` and the user's own paths say
    let shown_dir = real_dir
        .strip_prefix(&real_mount)
        .map(|rel| mount.join(rel))
        .unwrap_or_else(|_| real_dir.clone());
    let name = sanitize_file_name(file_name);
    let mut candidate = unique_name(&real_dir, &name);
    let mut tries = 0;
    loop {
        let path = real_dir.join(&candidate);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(bytes).and_then(|_| f.sync_all()) {
                    drop(f);
                    let _ = std::fs::remove_file(&path);
                    return Err(e).with_context(|| format!("writing {}", path.display()));
                }
                return Ok(shown_dir.join(&candidate));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists && tries < 100 => {
                tries += 1;
                let (stem, ext) = split_ext(&name);
                candidate = format!("{stem} ({}){ext}", tries + 1000);
            }
            Err(e) => {
                return Err(e).with_context(|| format!("creating {}", path.display()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new() -> Tmp {
            let p = std::env::temp_dir().join(format!("bookx-dev-{}", uuid::Uuid::new_v4()));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
        fn dir(&self, rel: &str) -> PathBuf {
            let p = self.0.join(rel);
            std::fs::create_dir_all(&p).unwrap();
            p
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).ok();
        }
    }

    fn id_file(m: &Path, json: &str) {
        std::fs::write(m.join(crate::identity::TEST_IDENTITY_FILE), json).unwrap();
    }

    const KOBO_ID: &str = r#"{"vendor_id":"2237","product_id":"4237"}"#;
    const KINDLE_ID: &str = r#"{"vendor_id":"1949","product_id":"0004"}"#;
    const BOOX_ID: &str = r#"{"vendor_id":"2207","product_id":"0001","manufacturer":"Onyx"}"#;
    const POCKET_ID: &str = r#"{"vendor_id":"fffe","product_id":"0001","manufacturer":"Obreey"}"#;

    fn kobo(t: &Tmp, name: &str) -> PathBuf {
        let m = t.dir(&format!("media/{name}"));
        std::fs::create_dir_all(m.join(".kobo")).unwrap();
        id_file(&m, KOBO_ID);
        m
    }

    fn driver(t: &Tmp) -> MassStorageDriver {
        MassStorageDriver::with_roots(vec![t.0.join("media")])
    }

    #[test]
    fn slugs_roundtrip() {
        for k in [
            DeviceKind::Kobo,
            DeviceKind::Kindle,
            DeviceKind::PocketBook,
            DeviceKind::Generic,
        ] {
            assert_eq!(DeviceKind::from_slug(k.slug()), Some(k));
            assert!(!k.label().is_empty());
        }
        assert_eq!(DeviceKind::from_slug("nope"), None);
    }

    #[test]
    fn preferred_formats_per_kind() {
        assert_eq!(
            DeviceKind::Kobo.preferred_formats(),
            &["kepub.epub", "epub"]
        );
        assert_eq!(
            DeviceKind::Kindle.preferred_formats(),
            &["azw3", "mobi", "epub"]
        );
        assert_eq!(DeviceKind::Generic.preferred_formats(), &["epub"]);
        assert_eq!(DeviceKind::PocketBook.preferred_formats()[0], "epub");
    }

    #[test]
    fn choose_format_follows_preference_order() {
        assert_eq!(
            choose_format(DeviceKind::Kobo, &["epub", "kepub.epub"]),
            Some("kepub.epub")
        );
        assert_eq!(choose_format(DeviceKind::Kobo, &["epub"]), Some("epub"));
        assert_eq!(
            choose_format(DeviceKind::Kindle, &["epub", "MOBI"]),
            Some("MOBI")
        );
        assert_eq!(choose_format(DeviceKind::Kindle, &["pdf"]), None);
        assert_eq!(choose_format(DeviceKind::Generic, &[]), None);
    }

    #[test]
    fn classify_each_kind_and_unknown() {
        let t = Tmp::new();
        let kobo = t.dir("a");
        std::fs::create_dir_all(kobo.join(".kobo")).unwrap();
        assert_eq!(layout_hint(&kobo), Some(DeviceKind::Kobo));

        let kindle = t.dir("b");
        std::fs::create_dir_all(kindle.join("documents")).unwrap();
        assert_eq!(layout_hint(&kindle), None); // documents alone is not enough
        std::fs::create_dir_all(kindle.join("system")).unwrap();
        assert_eq!(layout_hint(&kindle), Some(DeviceKind::Kindle));

        let pb = t.dir("c");
        std::fs::create_dir_all(pb.join("system/config")).unwrap();
        assert_eq!(layout_hint(&pb), Some(DeviceKind::PocketBook));

        let generic = t.dir("d");
        std::fs::create_dir_all(generic.join("books")).unwrap();
        assert_eq!(layout_hint(&generic), Some(DeviceKind::Generic));
        let generic2 = t.dir("e");
        std::fs::create_dir_all(generic2.join("Books")).unwrap();
        assert_eq!(layout_hint(&generic2), Some(DeviceKind::Generic));

        assert_eq!(layout_hint(&t.dir("empty")), None);
        assert_eq!(layout_hint(&t.0.join("missing")), None);
    }

    #[test]
    fn kobo_wins_over_other_markers() {
        let t = Tmp::new();
        let m = t.dir("m");
        std::fs::create_dir_all(m.join(".kobo")).unwrap();
        std::fs::create_dir_all(m.join("Books")).unwrap();
        assert_eq!(layout_hint(&m), Some(DeviceKind::Kobo));
    }

    #[test]
    fn kobo_db_detected_by_presence_only() {
        let t = Tmp::new();
        let m = kobo(&t, "KOBOeReader");
        assert_eq!(kobo_db_path(&m), None);
        std::fs::write(m.join(".kobo/KoboReader.sqlite"), b"SQLite format 3\0").unwrap();
        assert_eq!(kobo_db_path(&m), Some(m.join(".kobo/KoboReader.sqlite")));
        // detection never modifies it
        assert_eq!(
            std::fs::read(m.join(".kobo/KoboReader.sqlite")).unwrap(),
            b"SQLite format 3\0"
        );
    }

    #[test]
    fn target_dirs() {
        let t = Tmp::new();
        let m = t.dir("g");
        // a Kobo takes books at the top level: its help says to drag them onto the drive
        assert_eq!(DeviceKind::Kobo.target_subdir(&m), PathBuf::new());
        assert_eq!(under(&m, &PathBuf::new()), m);
        assert_eq!(under(&m, Path::new("documents")), m.join("documents"));
        assert_eq!(
            DeviceKind::Kindle.target_subdir(&m),
            PathBuf::from("documents")
        );
        assert_eq!(
            DeviceKind::PocketBook.target_subdir(&m),
            PathBuf::from("Books")
        );
        assert_eq!(
            DeviceKind::Generic.target_subdir(&m),
            PathBuf::from("Books")
        );
        std::fs::create_dir_all(m.join("books")).unwrap();
        let sub = DeviceKind::Generic.target_subdir(&m);
        // a case-insensitive volume (macOS, Windows) cannot tell the two spellings apart: `Books` is
        // then the existing folder, so either name has to resolve to it
        assert!(sub.to_string_lossy().eq_ignore_ascii_case("books"));
        assert!(m.join(&sub).is_dir());
        if !m.join("BOOKS").is_dir() {
            assert_eq!(sub, PathBuf::from("books"));
        }
    }

    #[test]
    fn parses_proc_mounts() {
        let text = "\
sysfs /sys sysfs rw,nosuid 0 0
/dev/sda1 /run/media/me/KOBOeReader vfat rw,nosuid,nodev 0 0
/dev/sdb1 /run/media/me/My\\040Kindle exfat rw 0 0
/dev/nvme0n1p1 /boot/efi vfat rw 0 0
/dev/nvme0n1p2 / ext4 rw 0 0
garbage
";
        let e = parse_proc_mounts(text);
        assert_eq!(e.len(), 5);
        assert_eq!(e[1].source, "/dev/sda1");
        assert_eq!(e[1].fstype, "vfat");
        assert_eq!(e[1].mount_point, PathBuf::from("/run/media/me/KOBOeReader"));
        assert_eq!(e[2].mount_point, PathBuf::from("/run/media/me/My Kindle"));
        assert_eq!(e[1].options, "rw,nosuid,nodev");
        let removable = removable_mounts(&e);
        assert_eq!(
            removable,
            vec![
                PathBuf::from("/run/media/me/KOBOeReader"),
                PathBuf::from("/run/media/me/My Kindle")
            ]
        );
    }

    #[test]
    fn proc_mounts_edge_cases() {
        assert!(parse_proc_mounts("").is_empty());
        assert!(parse_proc_mounts("\n\n  \n").is_empty());
        assert_eq!(unescape_mount_field("a\\040b\\011c\\134d"), "a b\tc\\d");
        // incomplete / non-octal escapes stay as they are
        assert_eq!(unescape_mount_field("a\\04"), "a\\04");
        assert_eq!(unescape_mount_field("a\\089"), "a\\089");
        assert_eq!(unescape_mount_field("trail\\"), "trail\\");
        // out of byte range
        assert_eq!(unescape_mount_field("\\777"), "\\777");
        // unicode passes through
        assert_eq!(unescape_mount_field("日本"), "日本");
        let one = parse_proc_mounts("/dev/x /mnt/x ntfs3");
        assert_eq!(one[0].options, "");
    }

    #[test]
    fn removable_fs_types() {
        for t in ["vfat", "exfat", "ntfs", "ntfs3", "fuseblk", "udf"] {
            assert!(is_removable_fstype(t), "{t}");
        }
        for t in ["ext4", "btrfs", "tmpfs", "proc", "xfs"] {
            assert!(!is_removable_fstype(t), "{t}");
        }
    }

    #[test]
    fn macos_volumes_skip_boot_and_hidden_entries() {
        let names: Vec<String> = [
            "KOBOeReader",
            "Macintosh HD",
            "Macintosh HD - Data",
            ".timemachine",
            "Kindle",
            "Recovery",
            "a/b",
            "",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        assert_eq!(
            macos_volume_roots(&names),
            vec![
                PathBuf::from("/Volumes/KOBOeReader"),
                PathBuf::from("/Volumes/Kindle")
            ]
        );
        assert!(macos_volume_roots(&[]).is_empty());
    }

    #[test]
    fn windows_drives_are_d_to_z_and_present() {
        let roots = windows_drive_roots(|c| matches!(c, 'C' | 'E' | 'G' | 'a'));
        assert_eq!(roots, vec![PathBuf::from("E:\\"), PathBuf::from("G:\\")]);
        assert!(windows_drive_roots(|_| false).is_empty());
        assert_eq!(windows_drive_roots(|_| true).len(), 23);
    }

    #[test]
    fn platform_scan_on_linux_is_the_media_directories() {
        if cfg!(target_os = "linux") {
            assert_eq!(
                platform_scan(Some("anna")),
                (default_roots_for(Some("anna")), Vec::new())
            );
        }
    }

    #[test]
    fn default_roots() {
        assert_eq!(
            default_roots_for(Some("anna")),
            vec![
                PathBuf::from("/run/media/anna"),
                PathBuf::from("/media/anna"),
                PathBuf::from("/mnt")
            ]
        );
        assert_eq!(
            default_roots_for(None),
            vec![
                PathBuf::from("/run/media"),
                PathBuf::from("/media"),
                PathBuf::from("/mnt")
            ]
        );
        // a hostile user name cannot add path segments
        assert_eq!(default_roots_for(Some("../x")), default_roots_for(None));
        assert_eq!(default_roots_for(Some("")), default_roots_for(None));
        // only Linux has the media directories; other systems scan volumes or drive letters at runtime
        if cfg!(target_os = "linux") {
            assert!(!MassStorageDriver::new().roots().is_empty());
        }
    }

    #[test]
    fn sanitizer() {
        assert_eq!(
            sanitize_file_name("Dune: Part 1?.epub"),
            "Dune_ Part 1_.epub"
        );
        assert_eq!(sanitize_file_name("a/b\\c.epub"), "a_b_c.epub");
        assert_eq!(sanitize_file_name("  ..hidden.epub  "), "hidden.epub");
        assert_eq!(sanitize_file_name("tab\there\n.epub"), "tab_here_.epub");
        assert_eq!(sanitize_file_name(""), "book");
        assert_eq!(sanitize_file_name("..."), "book");
        assert_eq!(sanitize_file_name("日本語の本.epub"), "日本語の本.epub");
        assert_eq!(sanitize_file_name("x.kepub.epub"), "x.kepub.epub");
        assert_eq!(sanitize_file_name("a|b*c\"d<e>f"), "a_b_c_d_e_f");
    }

    #[test]
    fn sanitizer_limits_length_and_keeps_extension() {
        let long = format!("{}.epub", "é".repeat(300));
        let s = sanitize_file_name(&long);
        assert!(s.len() <= MAX_NAME_BYTES, "{}", s.len());
        assert!(s.ends_with(".epub"));
        assert!(s.is_char_boundary(s.len()));
        let long_kepub = format!("{}.kepub.epub", "x".repeat(400));
        let s = sanitize_file_name(&long_kepub);
        assert!(s.ends_with(".kepub.epub"));
        assert!(s.len() <= MAX_NAME_BYTES);
    }

    #[test]
    fn unique_names_get_suffixes() {
        let t = Tmp::new();
        let d = t.dir("u");
        assert_eq!(unique_name(&d, "a.epub"), "a.epub");
        std::fs::write(d.join("a.epub"), b"1").unwrap();
        assert_eq!(unique_name(&d, "a.epub"), "a (1).epub");
        std::fs::write(d.join("a (1).epub"), b"1").unwrap();
        assert_eq!(unique_name(&d, "a.epub"), "a (2).epub");
        std::fs::write(d.join("k.kepub.epub"), b"1").unwrap();
        assert_eq!(unique_name(&d, "k.kepub.epub"), "k (1).kepub.epub");
        std::fs::write(d.join("noext"), b"1").unwrap();
        assert_eq!(unique_name(&d, "noext"), "noext (1)");
    }

    #[test]
    fn detect_finds_devices_in_all_roots_and_ignores_others() {
        let t = Tmp::new();
        kobo(&t, "KOBOeReader");
        let kindle = t.dir("media/Kindle");
        std::fs::create_dir_all(kindle.join("documents")).unwrap();
        std::fs::create_dir_all(kindle.join("system")).unwrap();
        id_file(&kindle, KINDLE_ID);
        let stick = t.dir("media/USBSTICK");
        std::fs::create_dir_all(stick.join("Books")).unwrap();
        std::fs::write(t.0.join("media/loosefile"), b"x").unwrap();
        let d = driver(&t);
        let found = d.detect();
        assert_eq!(found.len(), 2);
        let kobo = found.iter().find(|f| f.id.starts_with("kobo:")).unwrap();
        assert_eq!(kobo.mount, t.0.join("media/KOBOeReader"));
        assert_eq!(kobo.name, "Kobo (KOBOeReader)");
        assert!(found.iter().any(|f| f.id.starts_with("kindle:")));
        assert_eq!(d.id(), "usb-mass-storage");
        // the stick with a Books folder is not a device; it is an "other drive"
        let others = d.scan().others;
        assert_eq!(others.len(), 1);
        assert_eq!(others[0].name, "USBSTICK");
    }

    #[test]
    fn detect_scans_direct_mounts_like_macos_volumes_and_windows_drives() {
        let t = Tmp::new();
        let kobo_mount = t.dir("Volumes/KOBOeReader");
        std::fs::create_dir_all(kobo_mount.join(".kobo")).unwrap();
        id_file(&kobo_mount, KOBO_ID);
        let other = t.dir("Volumes/Backup");
        let mut d = MassStorageDriver::with_roots(vec![]);
        d.mounts = vec![kobo_mount.clone(), other, t.0.join("Volumes/Missing")];
        let found = d.detect();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].mount, kobo_mount);
        assert!(found[0].id.starts_with("kobo:"));
    }

    #[test]
    fn detect_with_missing_root_is_empty() {
        let d = MassStorageDriver::with_roots(vec![PathBuf::from("/definitely/not/here")]);
        assert!(d.detect().is_empty());
        assert!(MassStorageDriver::with_roots(vec![]).detect().is_empty());
    }

    #[test]
    fn detect_uses_proc_mounts_and_dedups() {
        let t = Tmp::new();
        let m = kobo(&t, "KOBO");
        let pocket = t.dir("elsewhere/PB");
        std::fs::create_dir_all(pocket.join("system/config")).unwrap();
        id_file(&pocket, POCKET_ID);
        let ext4 = t.dir("elsewhere/internal");
        std::fs::create_dir_all(ext4.join("Books")).unwrap();
        let mounts = t.0.join("mounts");
        std::fs::write(
            &mounts,
            format!(
                "/dev/sda1 {} vfat rw 0 0\n/dev/sdb1 {} exfat rw 0 0\n/dev/sdc1 {} ext4 rw 0 0\n",
                m.display(),
                pocket.display(),
                ext4.display()
            ),
        )
        .unwrap();
        let d = driver(&t).with_proc_mounts(Some(mounts));
        let found = d.detect();
        // KOBO appears under the root and in /proc/mounts: reported once. ext4 is not removable.
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found.iter().any(|f| f.id.starts_with("pocketbook:")));
        assert_eq!(
            found.iter().filter(|f| f.id.starts_with("kobo:")).count(),
            1
        );
    }

    #[test]
    fn detect_ignores_unreadable_proc_mounts() {
        let t = Tmp::new();
        kobo(&t, "K");
        let d = driver(&t).with_proc_mounts(Some(t.0.join("no-such-file")));
        assert_eq!(d.detect().len(), 1);
    }

    #[test]
    fn send_to_kobo_goes_to_the_top_level() {
        let t = Tmp::new();
        let m = kobo(&t, "KOBO");
        let d = driver(&t);
        let dev = d.detect().remove(0);
        let p = d.send(&dev, "Dune.kepub.epub", b"DATA").unwrap();
        // directly in the drive, so it is in My Books and in KOReader's home folder without a folder between
        assert_eq!(
            p.parent().unwrap(),
            std::fs::canonicalize(&m).unwrap(),
            "{}",
            p.display()
        );
        assert!(!m.join("Bookx").exists(), "no Bookx folder is made");
        assert_eq!(std::fs::read(&p).unwrap(), b"DATA");
        assert_eq!(d.formats_for(&dev), &["kepub.epub", "epub"]);
        // the Kobo's shelf entry is built from the real path below the drive
        let rel = p
            .strip_prefix(std::fs::canonicalize(&m).unwrap())
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            crate::kobo::content_id(&rel),
            "file:///mnt/onboard/Dune.kepub.epub"
        );
        // never over an existing file
        let again = d.send(&dev, "Dune.kepub.epub", b"OTHER").unwrap();
        assert_ne!(again, p);
        assert_eq!(std::fs::read(&p).unwrap(), b"DATA");
        // the folder that older versions used is still a choice, and a Kobo's own folders are left alone
        let d = driver(&t).with_send_folders(folders(&[("kobo", "Bookx")]));
        let q = d.send(&dev, "Old.epub", b"1").unwrap();
        assert!(q.ends_with("KOBO/Bookx/Old.epub"), "{}", q.display());
    }

    #[test]
    fn the_top_level_is_a_choice_for_any_kind() {
        let t = Tmp::new();
        let k = t.dir("media/Kindle");
        std::fs::create_dir_all(k.join("documents")).unwrap();
        std::fs::create_dir_all(k.join("system")).unwrap();
        id_file(&k, KINDLE_ID);
        let dev = driver(&t).detect().remove(0);
        for spelling in ["/", ".", "./"] {
            let d = driver(&t).with_send_folders(folders(&[("kindle", spelling)]));
            assert_eq!(d.target_dir(&dev).unwrap(), dev.mount, "{spelling}");
        }
        let p = driver(&t)
            .with_send_folders(folders(&[("kindle", "/")]))
            .send(&dev, "a.azw3", b"x")
            .unwrap();
        assert_eq!(p.parent().unwrap(), std::fs::canonicalize(&k).unwrap());
        assert!(is_top_level("/") && is_top_level(" . ") && is_top_level("//"));
        assert!(
            !is_top_level("") && !is_top_level("a") && !is_top_level("/a") && !is_top_level("..")
        );
        assert_eq!(normalize_folder(" /a/b/ "), "a/b");
        assert_eq!(normalize_folder("."), "/");
        assert_eq!(normalize_folder(""), "");
    }

    #[cfg(unix)]
    #[test]
    fn the_path_a_send_returns_is_spelled_like_the_mount_even_when_that_is_a_symlink() {
        let t = Tmp::new();
        let k = t.dir("media/Kindle");
        std::fs::create_dir_all(k.join("documents")).unwrap();
        std::fs::create_dir_all(k.join("system")).unwrap();
        id_file(&k, KINDLE_ID);
        let link = t.0.join("via-link");
        std::os::unix::fs::symlink(&k, &link).unwrap();
        let p = write_new_file(&link, &link.join("documents"), "b.azw3", b"x").unwrap();
        assert_eq!(p, link.join("documents").join("b.azw3"));
        assert!(k.join("documents").join("b.azw3").is_file());
    }

    #[test]
    fn send_to_kindle_goes_to_documents() {
        let t = Tmp::new();
        let k = t.dir("media/Kindle");
        std::fs::create_dir_all(k.join("documents")).unwrap();
        std::fs::create_dir_all(k.join("system")).unwrap();
        id_file(&k, KINDLE_ID);
        let d = driver(&t);
        let dev = d.detect().remove(0);
        let p = d.send(&dev, "b.azw3", b"x").unwrap();
        assert!(p.ends_with(Path::new("documents").join("b.azw3")));
        assert_eq!(d.formats_for(&dev), &["azw3", "mobi", "epub"]);
    }

    #[test]
    fn send_to_generic_reuses_existing_lowercase_books() {
        let t = Tmp::new();
        let g = t.dir("media/BOOX");
        std::fs::create_dir_all(g.join("books")).unwrap();
        id_file(&g, BOOX_ID);
        let d = driver(&t);
        let dev = d.detect().remove(0);
        let p = d.send(&dev, "x.epub", b"1").unwrap();
        assert!(
            p.ends_with(Path::new("books").join("x.epub"))
                || p.ends_with(Path::new("Books").join("x.epub")),
            "{}",
            p.display()
        );
        assert_eq!(d.formats_for(&dev), &["epub"]);
        assert_eq!(d.preferred_formats(), &["epub"]);
    }

    #[test]
    fn send_never_overwrites() {
        let t = Tmp::new();
        kobo(&t, "KOBO");
        let d = driver(&t);
        let dev = d.detect().remove(0);
        let a = d.send(&dev, "same.epub", b"first").unwrap();
        let b = d.send(&dev, "same.epub", b"second").unwrap();
        let c = d.send(&dev, "same.epub", b"third").unwrap();
        assert_ne!(a, b);
        assert_ne!(b, c);
        assert_eq!(std::fs::read(&a).unwrap(), b"first");
        assert_eq!(std::fs::read(&b).unwrap(), b"second");
        assert_eq!(std::fs::read(&c).unwrap(), b"third");
        assert!(b.to_string_lossy().ends_with("same (1).epub"));
    }

    #[test]
    fn send_refuses_path_traversal() {
        let t = Tmp::new();
        kobo(&t, "KOBO");
        let d = driver(&t);
        let dev = d.detect().remove(0);
        for bad in [
            "../evil.epub",
            "..",
            ".",
            "a/b.epub",
            "a\\b.epub",
            "",
            "  ",
            "x\0.epub",
            "/etc/passwd",
        ] {
            let err = d.send(&dev, bad, b"x").unwrap_err();
            assert!(!format!("{err}").is_empty(), "{bad:?}");
        }
        let err = d.send(&dev, "../evil.epub", b"x").unwrap_err();
        assert!(format!("{err}").contains("path separator"));
        assert!(!t.0.join("media/evil.epub").exists());
        assert!(!t.0.join("media/KOBO/evil.epub").exists());
        assert!(d.list(&dev).unwrap().is_empty());
    }

    #[test]
    fn send_sanitises_unsafe_characters() {
        let t = Tmp::new();
        kobo(&t, "KOBO");
        let d = driver(&t);
        let dev = d.detect().remove(0);
        let p = d.send(&dev, "What? A *Book*: \"Yes\".epub", b"x").unwrap();
        assert!(p.file_name().unwrap().to_string_lossy() == "What_ A _Book__ _Yes_.epub");
    }

    #[test]
    fn send_to_unmounted_device_fails() {
        let t = Tmp::new();
        let d = driver(&t);
        let dev = DeviceInfo {
            id: "kobo:/gone".into(),
            name: "gone".into(),
            mount: t.0.join("gone"),
            parent: None,
        };
        let err = d.send(&dev, "a.epub", b"x").unwrap_err();
        assert!(format!("{err}").contains("not mounted"));
    }

    #[test]
    fn send_to_unrecognised_mount_fails() {
        let t = Tmp::new();
        let m = t.dir("media/plain");
        let d = driver(&t);
        let dev = DeviceInfo {
            id: "weird".into(),
            name: "x".into(),
            mount: m,
            parent: None,
        };
        let err = d.send(&dev, "a.epub", b"x").unwrap_err();
        assert!(format!("{err}").contains("not a recognised"));
        assert_eq!(d.formats_for(&dev), &["epub"]);
    }

    #[cfg(unix)]
    #[test]
    fn send_refuses_symlink_escape() {
        let t = Tmp::new();
        let m = kobo(&t, "KOBO");
        let outside = t.dir("outside");
        std::os::unix::fs::symlink(&outside, m.join("Bookx")).unwrap();
        // the folder the person chose is a link that leaves the device
        let d = driver(&t).with_send_folders(folders(&[("kobo", "Bookx")]));
        let dev = d.detect().remove(0);
        let err = d.send(&dev, "a.epub", b"x").unwrap_err();
        assert!(format!("{err}").contains("escapes"));
        assert!(std::fs::read_dir(&outside).unwrap().next().is_none());
    }

    #[test]
    fn list_returns_books_recursively_and_skips_hidden() {
        let t = Tmp::new();
        kobo(&t, "KOBO");
        let d = driver(&t);
        let dev = d.detect().remove(0);
        assert!(d.list(&dev).unwrap().is_empty()); // folder does not exist yet
        d.send(&dev, "b.epub", b"1").unwrap();
        d.send(&dev, "a.kepub.epub", b"1").unwrap();
        let dir = d.target_dir(&dev).unwrap();
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/c.PDF"), b"1").unwrap();
        std::fs::write(dir.join("notes.docx"), b"1").unwrap();
        std::fs::create_dir_all(dir.join(".hidden")).unwrap();
        std::fs::write(dir.join(".hidden/h.epub"), b"1").unwrap();
        let names: Vec<String> = d
            .list(&dev)
            .unwrap()
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["a.kepub.epub", "b.epub", "c.PDF"]);
    }

    #[test]
    fn kind_of_comes_from_the_id_only_never_from_the_layout() {
        let t = Tmp::new();
        let m = t.dir("media/K");
        std::fs::create_dir_all(m.join(".kobo")).unwrap();
        let d = driver(&t);
        let dev = DeviceInfo {
            id: "no-colon".into(),
            name: "n".into(),
            mount: m.clone(),
            parent: None,
        };
        assert_eq!(d.kind_of(&dev), None);
        let dev2 = DeviceInfo {
            id: "bogus:/x".into(),
            name: "n".into(),
            mount: t.0.clone(),
            parent: None,
        };
        assert_eq!(d.kind_of(&dev2), None);
        let user = DeviceInfo {
            id: "user-kindle:/x".into(),
            name: "n".into(),
            mount: m,
            parent: None,
        };
        assert_eq!(d.kind_of(&user), Some(DeviceKind::Kindle));
        assert!(MassStorageDriver::is_user_chosen(&user));
    }

    fn vol(
        mount: &str,
        group: Option<(u16, u16, &str)>,
        lun: u32,
        label: &str,
        size: u64,
    ) -> Volume {
        Volume {
            mount: PathBuf::from(mount),
            identity: Identity {
                usb: group.map(|(v, p, path)| crate::identity::UsbFacts {
                    vendor_id: v,
                    product_id: p,
                    manufacturer: Some("x".into()),
                    product: None,
                    private_id: None,
                    path: path.into(),
                }),
                lun: Some(lun),
                partition: 1,
                removable: Some(true),
                label: Some(label.into()),
                uuid: Some(format!("U-{label}")),
                size_bytes: Some(size),
                readable: true,
                ..Default::default()
            },
        }
    }

    #[test]
    fn a_nook_card_is_additional_storage_under_the_nook() {
        // issue #57: internal memory and SD card are two LUNs of one USB device
        let vols = vec![
            vol(
                "/run/media/u/SDHC",
                Some((0x2080, 3, "usb/1-4")),
                1,
                "SDHC",
                8_000_000_000,
            ),
            vol(
                "/run/media/u/NOOK",
                Some((0x2080, 3, "usb/1-4")),
                0,
                "NOOK",
                220_000_000,
            ),
        ];
        let a = analyse(&vols, &[]);
        assert!(a.others.is_empty());
        assert_eq!(a.found.len(), 2);
        let main = a.found.iter().find(|f| !f.is_card).unwrap();
        let card = a.found.iter().find(|f| f.is_card).unwrap();
        assert_eq!(main.info.name, "Nook (NOOK)");
        assert_eq!(main.info.parent, None);
        assert_eq!(card.info.name, "Nook, memory card (SDHC)");
        assert_eq!(card.info.parent.as_deref(), Some(main.info.id.as_str()));
        assert_eq!(card.info.mount, PathBuf::from("/run/media/u/SDHC"));
    }

    #[test]
    fn a_card_in_a_separate_card_reader_is_not_a_device() {
        let vols = vec![
            vol(
                "/run/media/u/NOOK",
                Some((0x2080, 3, "usb/1-4")),
                0,
                "NOOK",
                220_000_000,
            ),
            vol(
                "/run/media/u/SDHC",
                Some((0x058f, 0x6366, "usb/1-5")),
                0,
                "SDHC",
                8_000_000_000,
            ),
        ];
        let a = analyse(&vols, &[]);
        assert_eq!(a.found.len(), 1);
        assert_eq!(a.others.len(), 1);
        assert_eq!(a.others[0].usb_ids, Some((0x058f, 0x6366)));
    }

    #[test]
    fn two_readers_on_a_hub_stay_two_devices() {
        let vols = vec![
            vol("/m/A", Some((0x2237, 0x4163, "usb/1-1.1")), 0, "A", 1 << 30),
            vol("/m/B", Some((0x2237, 0x4163, "usb/1-1.2")), 0, "B", 1 << 30),
        ];
        let a = analyse(&vols, &[]);
        assert_eq!(a.found.len(), 2);
        assert!(
            a.found
                .iter()
                .all(|f| !f.is_card && f.info.parent.is_none())
        );
    }

    #[test]
    fn a_kobo_look_alike_stick_is_not_a_device() {
        // issue #58: label and folders are not identity
        let t = Tmp::new();
        let m = t.dir("media/KOBOeReader");
        std::fs::create_dir_all(m.join(".kobo")).unwrap();
        std::fs::create_dir_all(m.join("Books")).unwrap();
        id_file(
            &m,
            r#"{"vendor_id":"0781","product_id":"5581","manufacturer":"SanDisk","label":"KOBOeReader"}"#,
        );
        let calibre = t.dir("media/CALIBRE");
        std::fs::create_dir_all(calibre.join("Books")).unwrap();
        std::fs::write(calibre.join("metadata.db"), b"x").unwrap();
        let d = driver(&t);
        assert!(d.detect().is_empty());
        let a = d.scan();
        assert_eq!(a.others.len(), 2);
        assert!(a.others.iter().all(|o| o.why == NotIdentified::Unknown));
    }

    #[test]
    fn unreadable_identity_degrades_to_not_identified_never_to_folders() {
        let mut v = vol("/run/media/u/KOBO", None, 0, "KOBO", 1 << 30);
        v.identity.readable = false;
        let a = analyse(&[v], &[]);
        assert!(a.found.is_empty());
        assert_eq!(a.others[0].why, NotIdentified::Unreadable);
    }

    #[test]
    fn a_user_chosen_drive_is_a_device_and_marked_as_such() {
        let v = vol(
            "/run/media/u/STICK",
            Some((0x0781, 0x5581, "usb/2-1")),
            0,
            "STICK",
            8 << 30,
        );
        let key = drive_key(&v);
        let other = analyse(std::slice::from_ref(&v), &[]);
        assert_eq!(other.others[0].key, key);
        let user = [UserDrive {
            key: key.clone(),
            kind: "kindle".into(),
            folder: "Docs/Books".into(),
        }];
        let a = analyse(std::slice::from_ref(&v), &user);
        assert!(a.others.is_empty());
        let f = &a.found[0];
        assert!(f.user_chosen && f.recognised.is_none());
        assert_eq!(f.info.id, "user-kindle:/run/media/u/STICK");
        // a different drive with the same label is not it
        let mut w = v.clone();
        w.identity.uuid = Some("OTHER".into());
        assert!(analyse(&[w], &user).found.is_empty());
    }

    fn kindle(t: &Tmp) -> PathBuf {
        let m = t.dir("media/Kindle");
        std::fs::create_dir_all(m.join("documents")).unwrap();
        id_file(&m, KINDLE_ID);
        m
    }

    fn folders(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn a_kindle_sends_to_the_folder_the_user_chose_and_lists_it() {
        // issue 60: KOReader's home on a Kindle is not documents, so books never showed up there
        let t = Tmp::new();
        let m = kindle(&t);
        let plain = driver(&t);
        let dev = plain.detect().remove(0);
        assert_eq!(plain.target_dir(&dev).unwrap(), m.join("documents"));

        let d = driver(&t).with_send_folders(folders(&[("kindle", "koreader/books")]));
        assert_eq!(
            d.target_dir(&dev).unwrap(),
            m.join("koreader").join("books")
        );
        let p = d.send(&dev, "a.epub", b"x").unwrap();
        assert!(p.ends_with("koreader/books/a.epub"), "{}", p.display());
        assert!(!m.join("documents").join("a.epub").exists());
        assert_eq!(d.list(&dev).unwrap(), vec![p]);
        // an entry for another kind, or an empty one, changes nothing
        let d = driver(&t).with_send_folders(folders(&[("kobo", "x"), ("kindle", "  ")]));
        assert_eq!(d.target_dir(&dev).unwrap(), m.join("documents"));
    }

    #[test]
    fn the_folder_stays_on_the_device() {
        for bad in [
            "../x",
            "/etc",
            "a/../../b",
            "C:/x",
            "a\\b",
            "./a",
            "..",
            "a/./b",
        ] {
            assert!(folder_problem(bad).is_some(), "{bad}");
            assert!(resolve_folder(Path::new("/m"), bad).is_err(), "{bad}");
        }
        for good in ["koreader/books", " books ", "a/b/c", "My Books/"] {
            assert!(folder_problem(good).is_none(), "{good}");
        }
        assert!(
            resolve_folder(Path::new("/m"), "a//b:c/").is_err(),
            "a colon cannot be in a folder name on FAT"
        );
        let t = Tmp::new();
        kindle(&t);
        let d = driver(&t).with_send_folders(folders(&[("kindle", "../outside")]));
        let dev = d.detect().remove(0);
        assert!(d.target_dir(&dev).is_err(), "never sent anywhere else");
        assert!(d.send(&dev, "a.epub", b"x").is_err());
    }

    #[test]
    fn the_user_folder_is_used_and_cannot_escape_the_drive() {
        let t = Tmp::new();
        let m = t.dir("media/STICK");
        id_file(&m, r#"{"uuid":"U1"}"#);
        let key = drive_key(&Volume {
            mount: m.clone(),
            identity: crate::identity::IdentitySource::identify(&TestIdentity, &m, ""),
        });
        let mk = |folder: &str| {
            let d = driver(&t).with_user_drives(vec![UserDrive {
                key: key.clone(),
                kind: "generic".into(),
                folder: folder.into(),
            }]);
            let dev = d.detect().remove(0);
            (d, dev)
        };
        let (d, dev) = mk("My Books");
        assert_eq!(d.target_dir(&dev).unwrap(), m.join("My Books"));
        let p = d.send(&dev, "a.epub", b"x").unwrap();
        assert!(p.ends_with("My Books/a.epub"));
        let (d, dev) = mk("../escape");
        assert!(d.target_dir(&dev).is_err());
        let (d, dev) = mk("");
        assert_eq!(d.target_dir(&dev).unwrap(), m.join("Books"));
        // the top level of the drive is a choice too
        let (d, dev) = mk("/");
        assert_eq!(d.target_dir(&dev).unwrap(), m);
    }

    #[test]
    fn listing_the_top_level_of_a_kobo_finds_old_and_new_books_and_nothing_hidden() {
        let t = Tmp::new();
        let m = kobo(&t, "KOBO");
        let w = |rel: &str| {
            let p = m.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"1").unwrap();
        };
        w("New.epub");
        w("Bookx/Old.kepub.epub"); // what versions before this one sent
        w("Author/Series/Deep.epub");
        w(".kobo/kepub/Purchased.epub");
        w(".adds/koreader/Plugin.epub");
        w("New.sdr/metadata.epub.lua"); // KOReader's notes folder of a book
        w("Other.sdr/Inside.epub");
        w("a/b/c/d/e/TooDeep.epub");
        let d = driver(&t);
        let dev = d.detect().remove(0);
        let names: Vec<String> = d
            .list(&dev)
            .unwrap()
            .iter()
            .map(|p| {
                p.strip_prefix(&m)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        assert_eq!(
            names,
            vec![
                "Author/Series/Deep.epub",
                "Bookx/Old.kepub.epub",
                "New.epub"
            ]
        );
    }

    #[test]
    fn a_listing_looks_at_a_bounded_number_of_entries() {
        let t = Tmp::new();
        let dir = t.dir("big");
        for i in 0..20 {
            std::fs::write(dir.join(format!("{i}.epub")), b"1").unwrap();
        }
        let mut out = Vec::new();
        let mut seen = MAX_ENTRIES - 5;
        collect_books_bounded(&dir, 4, &mut out, &mut seen);
        assert!(out.len() <= 5, "stops at the cap, found {}", out.len());
        let mut all = Vec::new();
        collect_books(&dir, 4, &mut all);
        assert_eq!(all.len(), 20);
    }

    #[test]
    fn the_test_identity_file_is_ignored_on_the_real_path() {
        // a stick that carries the file must not become a Kobo through /proc/mounts
        let t = Tmp::new();
        let m = t.dir("media/EVIL");
        id_file(&m, KOBO_ID);
        let mounts = t.0.join("mounts");
        std::fs::write(&mounts, format!("/dev/sdq1 {} vfat rw 0 0\n", m.display())).unwrap();
        let sys = t.dir("sys");
        let d = MassStorageDriver::new()
            .with_proc_mounts(Some(mounts))
            .with_identity(std::sync::Arc::new(SysfsIdentity::with_roots(
                sys,
                t.dir("dev"),
            )));
        assert!(d.detect().is_empty());
        assert!(d.scan().others.is_empty() || d.scan().others[0].why == NotIdentified::Unreadable);
    }

    #[cfg(unix)]
    #[test]
    fn real_mode_only_lists_removable_mounts_and_never_reads_inside_them() {
        let t = Tmp::new();
        let internal = t.dir("mnt/win");
        let mounts = t.0.join("mounts");
        std::fs::write(
            &mounts,
            format!("/dev/sda3 {} ntfs3 rw 0 0\n", internal.display()),
        )
        .unwrap();
        // sysfs readable, not removable, no USB: not offered anywhere
        let sys = t.dir("sys");
        let blk = t.dir("sys/devices/pci0/ata1/block/sda/sda3");
        std::fs::write(blk.join("partition"), "3").unwrap();
        std::fs::write(blk.parent().unwrap().join("removable"), "0").unwrap();
        std::fs::create_dir_all(sys.join("class/block")).unwrap();
        std::os::unix::fs::symlink(&blk, sys.join("class/block/sda3")).unwrap();
        let d = MassStorageDriver::new()
            .with_proc_mounts(Some(mounts))
            .with_identity(std::sync::Arc::new(SysfsIdentity::with_roots(
                sys,
                t.dir("dev"),
            )));
        assert!(d.volumes().is_empty());
    }

    #[test]
    fn bounded_gives_up_on_a_stuck_call() {
        let r = bounded(std::time::Duration::from_millis(50), || {
            std::thread::sleep(std::time::Duration::from_millis(600));
            1
        });
        assert_eq!(r, None);
        assert_eq!(bounded(std::time::Duration::from_secs(2), || 7), Some(7));
    }
}

//! How this copy of Bookx was installed, and so how it can be updated.
//!
//! The detection is a pure function of a [`Probe`] (what the program can see about itself) so every
//! packaging format is tested without running on it. [`Probe::from_system`] fills the probe in.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Windows,
    Mac,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(windows) {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// What the running program can see about its own installation.
#[derive(Debug, Clone)]
pub struct Probe {
    pub os: Os,
    /// `std::env::consts::ARCH`
    pub arch: String,
    pub exe: PathBuf,
    /// Running inside a Flatpak sandbox.
    pub flatpak: bool,
    /// Contents of `/etc/os-release` (empty elsewhere).
    pub os_release: String,
    /// The folder two levels above `usr/bin/bookx` holds the release tarball's `LICENSE`.
    pub tarball_markers: bool,
}

impl Probe {
    pub fn from_system() -> Probe {
        let exe = std::env::current_exe().unwrap_or_default();
        let flatpak =
            std::env::var_os("FLATPAK_ID").is_some() || Path::new("/.flatpak-info").exists();
        let os_release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
        let tarball_markers = portable_root_linux(&exe)
            .map(|r| r.join("LICENSE").is_file() && r.join("usr/bin/bookx").is_file())
            .unwrap_or(false);
        Probe {
            os: Os::current(),
            arch: std::env::consts::ARCH.to_string(),
            exe,
            flatpak,
            os_release,
            tarball_markers,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// The `.flatpak` bundle.
    Flatpak,
    /// `/usr/bin/bookx` from the `.deb`.
    Deb,
    /// `/usr/bin/bookx` from the `.rpm`.
    Rpm,
    /// A distribution that updates it itself (Arch's AUR).
    Pacman,
    /// The unpacked tarball.
    LinuxPortable { root: PathBuf },
    /// The unpacked zip (`Bookx\bin\bookx.exe`).
    WindowsPortable { root: PathBuf },
    /// `Bookx.app`.
    MacApp { root: PathBuf },
    /// Built from source, run from `target/`, or installed to a prefix by hand.
    Source,
}

/// What "Update" does for a [`Kind`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Hand the verified package to PackageKit (the system asks for the password).
    PackageKit,
    /// Open the verified bundle with the system's installer (GNOME Software for a `.flatpak`).
    OpenBundle,
    /// Unpack, close Bookx, swap the folder, start the new version.
    SwapFolder,
    /// Nothing to do automatically; show the release page (the reason says why).
    Manual(&'static str),
}

/// The root of an unpacked tarball for a given executable (`<root>/usr/bin/bookx`).
pub fn portable_root_linux(exe: &Path) -> Option<PathBuf> {
    let bin = exe.parent()?;
    let usr = bin.parent()?;
    let root = usr.parent()?;
    let ok = exe.file_name()? == "bookx"
        && bin.file_name()? == "bin"
        && usr.file_name()? == "usr"
        && root.parent().is_some();
    ok.then(|| root.to_path_buf())
}

/// The root of the Windows folder for an executable (`<root>\bin\bookx.exe`).
pub fn portable_root_windows(exe: &Path) -> Option<PathBuf> {
    let name = exe.file_name()?.to_string_lossy().to_ascii_lowercase();
    let bin = exe.parent()?;
    let root = bin.parent()?;
    let ok = name == "bookx.exe"
        && bin
            .file_name()?
            .to_string_lossy()
            .eq_ignore_ascii_case("bin")
        && root.parent().is_some();
    ok.then(|| root.to_path_buf())
}

/// `Bookx.app` for an executable inside it (`Contents/MacOS/...`).
pub fn app_root_mac(exe: &Path) -> Option<PathBuf> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let app = contents.parent()?;
    let ok = macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && app.extension().is_some_and(|e| e == "app");
    ok.then(|| app.to_path_buf())
}

fn release_family(os_release: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in os_release.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k == "ID" || k == "ID_LIKE" {
            let v = v.trim().trim_matches('"').trim_matches('\'');
            out.extend(v.split_whitespace().map(|s| s.to_ascii_lowercase()));
        }
    }
    out
}

pub fn detect(p: &Probe) -> Kind {
    match p.os {
        Os::Windows => match portable_root_windows(&p.exe) {
            Some(root) if !path_has_component(&p.exe, "target") => Kind::WindowsPortable { root },
            _ => Kind::Source,
        },
        Os::Mac => match app_root_mac(&p.exe) {
            Some(root) => Kind::MacApp { root },
            None => Kind::Source,
        },
        Os::Linux => {
            if p.flatpak {
                return Kind::Flatpak;
            }
            if p.exe.starts_with("/usr/bin") || p.exe.starts_with("/usr/lib/bookx") {
                let fam = release_family(&p.os_release);
                let has = |names: &[&str]| fam.iter().any(|f| names.contains(&f.as_str()));
                return if has(&["debian", "ubuntu"]) {
                    Kind::Deb
                } else if has(&[
                    "fedora",
                    "rhel",
                    "centos",
                    "suse",
                    "opensuse",
                    "opensuse-leap",
                ]) {
                    Kind::Rpm
                } else if has(&["arch", "manjaro", "endeavouros"]) {
                    Kind::Pacman
                } else {
                    Kind::Source
                };
            }
            match portable_root_linux(&p.exe) {
                Some(root) if p.tarball_markers => Kind::LinuxPortable { root },
                _ => Kind::Source,
            }
        }
    }
}

fn path_has_component(p: &Path, name: &str) -> bool {
    p.components().any(|c| c.as_os_str() == name)
}

pub fn action(kind: &Kind, arch: &str) -> Action {
    let x64 = arch == "x86_64";
    match kind {
        Kind::Deb | Kind::Rpm if x64 => Action::PackageKit,
        Kind::Flatpak if x64 => Action::OpenBundle,
        Kind::LinuxPortable { .. } if x64 => Action::SwapFolder,
        Kind::WindowsPortable { .. } if x64 => Action::SwapFolder,
        Kind::MacApp { .. } if arch == "aarch64" => Action::SwapFolder,
        Kind::Deb
        | Kind::Rpm
        | Kind::Flatpak
        | Kind::LinuxPortable { .. }
        | Kind::WindowsPortable { .. } => {
            Action::Manual("There is no download for this processor yet.")
        }
        Kind::MacApp { .. } => Action::Manual("There is no download for Intel Macs yet."),
        Kind::Pacman => Action::Manual("Your distribution updates Bookx; use its package manager."),
        Kind::Source => Action::Manual("This copy was not installed from a release download."),
    }
}

/// The release file that updates this kind, for version `v` (no leading `v`).
pub fn asset_name(kind: &Kind, v: &str) -> Option<String> {
    Some(match kind {
        Kind::Deb => format!("bookx_{v}_amd64.deb"),
        Kind::Rpm => format!("bookx-{v}.x86_64.rpm"),
        Kind::Flatpak => format!("bookx-{v}-x86_64.flatpak"),
        Kind::LinuxPortable { .. } => format!("bookx-{v}-linux-x86_64.tar.gz"),
        Kind::WindowsPortable { .. } => format!("bookx-{v}-windows-x64.zip"),
        Kind::MacApp { .. } => format!("bookx-{v}-macos-arm64.zip"),
        Kind::Pacman | Kind::Source => return None,
    })
}

/// Where a swapped install lives and where the new executable sits relative to it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapTarget {
    pub root: PathBuf,
    /// The running executable, relative to `root` (the new copy has the same path).
    pub exe_rel: PathBuf,
}

pub fn swap_target(kind: &Kind, exe: &Path) -> Option<SwapTarget> {
    let root = match kind {
        Kind::LinuxPortable { root } | Kind::WindowsPortable { root } | Kind::MacApp { root } => {
            root
        }
        _ => return None,
    };
    let exe_rel = exe.strip_prefix(root).ok()?.to_path_buf();
    Some(SwapTarget {
        root: root.clone(),
        exe_rel,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn probe(os: Os, exe: &str) -> Probe {
        Probe {
            os,
            arch: "x86_64".into(),
            exe: PathBuf::from(exe),
            flatpak: false,
            os_release: String::new(),
            tarball_markers: false,
        }
    }
    fn linux(exe: &str, rel: &str) -> Probe {
        Probe {
            os_release: rel.into(),
            ..probe(Os::Linux, exe)
        }
    }

    #[test]
    fn the_probe_of_this_machine_is_filled_in_and_detects_a_build_tree() {
        let p = Probe::from_system();
        assert_eq!(p.os, Os::current());
        assert!(!p.arch.is_empty());
        assert!(!p.exe.as_os_str().is_empty());
        // the test binary runs from a cargo `target/` folder: never a release install
        assert!(matches!(detect(&p), Kind::Source | Kind::Flatpak));
    }

    #[test]
    fn flatpak_wins_over_everything() {
        let mut p = linux("/app/bin/bookx", "ID=fedora\n");
        p.flatpak = true;
        assert_eq!(detect(&p), Kind::Flatpak);
        assert_eq!(action(&Kind::Flatpak, "x86_64"), Action::OpenBundle);
    }

    #[test]
    fn distro_packages_follow_the_distribution_family() {
        let cases = [
            ("ID=ubuntu\nID_LIKE=debian\n", Kind::Deb),
            ("ID=debian\n", Kind::Deb),
            ("ID=linuxmint\nID_LIKE=\"ubuntu debian\"\n", Kind::Deb),
            ("ID=fedora\n", Kind::Rpm),
            (
                "ID=\"opensuse-tumbleweed\"\nID_LIKE=\"opensuse suse\"\n",
                Kind::Rpm,
            ),
            ("ID=rocky\nID_LIKE=\"rhel centos fedora\"\n", Kind::Rpm),
            ("ID=arch\n", Kind::Pacman),
            ("ID=endeavouros\nID_LIKE=arch\n", Kind::Pacman),
            ("ID=nixos\n", Kind::Source),
            ("", Kind::Source),
        ];
        for (rel, want) in cases {
            assert_eq!(detect(&linux("/usr/bin/bookx", rel)), want, "{rel:?}");
        }
    }

    #[test]
    fn deb_and_rpm_use_packagekit_and_arch_is_manual() {
        assert_eq!(action(&Kind::Deb, "x86_64"), Action::PackageKit);
        assert_eq!(action(&Kind::Rpm, "x86_64"), Action::PackageKit);
        assert!(matches!(action(&Kind::Pacman, "x86_64"), Action::Manual(_)));
        assert!(matches!(action(&Kind::Deb, "aarch64"), Action::Manual(_)));
    }

    #[test]
    fn an_unpacked_tarball_needs_its_marker_files() {
        let exe = "/home/a/apps/bookx-0.14.0-linux-x86_64/usr/bin/bookx";
        let mut p = linux(exe, "ID=fedora\n");
        assert_eq!(detect(&p), Kind::Source);
        p.tarball_markers = true;
        assert_eq!(
            detect(&p),
            Kind::LinuxPortable {
                root: PathBuf::from("/home/a/apps/bookx-0.14.0-linux-x86_64")
            }
        );
        assert_eq!(action(&detect(&p), "x86_64"), Action::SwapFolder);
    }

    #[test]
    fn a_hand_made_prefix_or_a_build_tree_is_never_swapped() {
        let mut p = linux("/usr/local/bin/bookx", "ID=fedora\n");
        p.tarball_markers = true;
        // /usr/local/bin/bookx has no `usr` folder above `bin`
        assert_eq!(detect(&p), Kind::Source);
        let p = linux("/home/a/.local/bin/bookx", "ID=fedora\n");
        assert_eq!(detect(&p), Kind::Source);
        let p = linux("/home/a/Bookx/target/release/bookx", "");
        assert_eq!(detect(&p), Kind::Source);
        // a root of "/" would swap the whole system
        assert_eq!(portable_root_linux(Path::new("/usr/bin/bookx")), None);
    }

    #[test]
    fn windows_folder_and_mac_bundle() {
        let p = probe(Os::Windows, r"C:\Users\a\Apps\Bookx\bin\bookx.exe");
        if cfg!(windows) {
            assert!(matches!(detect(&p), Kind::WindowsPortable { .. }));
        }
        let p = probe(Os::Windows, "/c/Apps/Bookx/bin/bookx.exe");
        assert_eq!(
            detect(&p),
            Kind::WindowsPortable {
                root: PathBuf::from("/c/Apps/Bookx")
            }
        );
        let p = probe(Os::Windows, "/c/src/Bookx/target/release/bookx.exe");
        assert_eq!(detect(&p), Kind::Source);
        let mut p = probe(Os::Mac, "/Applications/Bookx.app/Contents/MacOS/bookx-bin");
        p.arch = "aarch64".into();
        let k = detect(&p);
        assert_eq!(
            k,
            Kind::MacApp {
                root: PathBuf::from("/Applications/Bookx.app")
            }
        );
        assert_eq!(action(&k, "aarch64"), Action::SwapFolder);
        assert!(matches!(action(&k, "x86_64"), Action::Manual(_)));
        assert_eq!(
            detect(&probe(Os::Mac, "/usr/local/bin/bookx")),
            Kind::Source
        );
    }

    #[test]
    fn asset_names_match_the_release_files() {
        let v = "0.14.0";
        let r = |k: Kind| asset_name(&k, v).unwrap();
        assert_eq!(r(Kind::Deb), "bookx_0.14.0_amd64.deb");
        assert_eq!(r(Kind::Rpm), "bookx-0.14.0.x86_64.rpm");
        assert_eq!(r(Kind::Flatpak), "bookx-0.14.0-x86_64.flatpak");
        assert_eq!(
            r(Kind::LinuxPortable { root: "/x".into() }),
            "bookx-0.14.0-linux-x86_64.tar.gz"
        );
        assert_eq!(
            r(Kind::WindowsPortable { root: "/x".into() }),
            "bookx-0.14.0-windows-x64.zip"
        );
        assert_eq!(
            r(Kind::MacApp { root: "/x".into() }),
            "bookx-0.14.0-macos-arm64.zip"
        );
        assert_eq!(asset_name(&Kind::Source, v), None);
        assert_eq!(asset_name(&Kind::Pacman, v), None);
    }

    #[test]
    fn swap_target_keeps_the_exe_path_inside_the_root() {
        let k = Kind::WindowsPortable {
            root: "/c/Apps/Bookx".into(),
        };
        let t = swap_target(&k, Path::new("/c/Apps/Bookx/bin/bookx.exe")).unwrap();
        assert_eq!(t.exe_rel, PathBuf::from("bin/bookx.exe"));
        assert!(swap_target(&Kind::Deb, Path::new("/usr/bin/bookx")).is_none());
        // an executable outside the root (a bad probe) is refused
        assert!(swap_target(&k, Path::new("/elsewhere/bookx.exe")).is_none());
    }
}

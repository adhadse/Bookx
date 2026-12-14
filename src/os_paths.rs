//! Where other programs keep what Bookx reads, per operating system (docs/port-os-integration.md).
//!
//! Bookx's own config, data and cache folders come from `directories` everywhere (`~/.config/Bookx`,
//! `~/Library/Application Support/com.adhadse.Bookx`, `%APPDATA%\adhadse\Bookx`); the lists here are for foreign
//! places: Hunspell dictionaries and Calibre libraries. The lists are pure functions of the OS and an [`Env`], so
//! the tests check all three systems on any machine.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Linux,
    Mac,
    Windows,
}

impl Os {
    pub fn current() -> Os {
        if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        }
    }
}

/// What the lists depend on, read once from the system ([`Env::from_system`]) or made up in a test.
#[derive(Debug, Clone, Default)]
pub struct Env {
    pub home: Option<PathBuf>,
    pub documents: Option<PathBuf>,
    /// `%APPDATA%` on Windows.
    pub appdata: Option<PathBuf>,
    /// The folder of the running executable: `Bookx/bin` (Windows bundle), `Bookx.app/Contents/MacOS`.
    pub exe_dir: Option<PathBuf>,
    /// `$XDG_CONFIG_HOME` (Linux Calibre configuration).
    pub xdg_config: Option<PathBuf>,
    /// `$CALIBRE_CONFIG_DIRECTORY`, Calibre's own override.
    pub calibre_config_dir: Option<PathBuf>,
}

impl Env {
    pub fn from_system() -> Env {
        let var = |k: &str| {
            std::env::var_os(k)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        Env {
            home: directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf()),
            documents: directories::UserDirs::new()
                .and_then(|d| d.document_dir().map(Path::to_path_buf)),
            appdata: var("APPDATA"),
            exe_dir: std::env::current_exe()
                .ok()
                .and_then(|e| e.parent().map(Path::to_path_buf)),
            xdg_config: var("XDG_CONFIG_HOME"),
            calibre_config_dir: var("CALIBRE_CONFIG_DIRECTORY"),
        }
    }
}

/// Folders searched for Hunspell dictionaries (`xx_YY.aff` and `.dic`), most specific first. Linux keeps the
/// folders it always had.
pub fn hunspell_dirs(os: Os, env: &Env) -> Vec<PathBuf> {
    let home = |rel: &str| env.home.as_ref().map(|h| h.join(rel));
    let exe = |rel: &str| env.exe_dir.as_ref().map(|e| e.join(rel));
    let mut v: Vec<PathBuf> = Vec::new();
    match os {
        Os::Linux => {
            v.extend(
                [
                    "/usr/share/hunspell",
                    "/usr/share/myspell",
                    "/usr/share/myspell/dicts",
                ]
                .map(PathBuf::from),
            );
            v.extend(home(".local/share/hunspell"));
        }
        Os::Mac => {
            // dictionaries shipped inside Bookx.app, then Homebrew (Apple silicon, Intel), then the system and
            // the user's Spelling folders (where LibreOffice/Mozilla dictionaries and `.dic` drops live)
            v.extend(exe("../Resources/share/hunspell"));
            v.extend(
                [
                    "/opt/homebrew/share/hunspell",
                    "/usr/local/share/hunspell",
                    "/Library/Spelling",
                ]
                .map(PathBuf::from),
            );
            v.extend(home("Library/Spelling"));
        }
        Os::Windows => {
            // the bundle (`Bookx/share/hunspell`, a folder the user can drop dictionaries into), the MSYS2 share
            // folder of an unbundled run, and a per-user folder
            v.extend(exe("../share/hunspell"));
            v.extend(exe("share/hunspell"));
            v.extend(env.appdata.as_ref().map(|a| a.join("hunspell")));
        }
    }
    v
}

/// Where Calibre keeps the file that names the library it used last (`global.py.json`, key `library_path`).
pub fn calibre_config_file(os: Os, env: &Env) -> Option<PathBuf> {
    let dir = if let Some(d) = &env.calibre_config_dir {
        d.clone()
    } else {
        match os {
            Os::Linux => env
                .xdg_config
                .clone()
                .or_else(|| env.home.as_ref().map(|h| h.join(".config")))?
                .join("calibre"),
            Os::Mac => env.home.as_ref()?.join("Library/Preferences/calibre"),
            Os::Windows => env.appdata.as_ref()?.join("calibre"),
        }
    };
    Some(dir.join("global.py.json"))
}

/// The library folder named by the text of `global.py.json`.
pub fn calibre_library_from_config(json: &str) -> Option<PathBuf> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let p = v.get("library_path")?.as_str()?.trim();
    (!p.is_empty()).then(|| PathBuf::from(p))
}

/// Places a Calibre library usually is, in the order to try: the one Calibre's own configuration names, then the
/// default folder names in Documents and the home folder. `config_json` is the text of [`calibre_config_file`].
pub fn calibre_candidates(os: Os, env: &Env, config_json: Option<&str>) -> Vec<PathBuf> {
    const NAMES: [&str; 3] = ["Calibre Library", "Calibre-Bibliothek", "calibre"];
    let mut v: Vec<PathBuf> = Vec::new();
    v.extend(config_json.and_then(calibre_library_from_config));
    for base in [&env.documents, &env.home].into_iter().flatten() {
        for n in NAMES {
            v.push(base.join(n));
        }
    }
    if os == Os::Windows {
        // `C:\Users\me\Documents` may be redirected (OneDrive): the plain home folder is a second chance, and the
        // default of Calibre's installer on Windows is `Documents\Calibre Library`
        if let Some(h) = &env.home {
            v.push(h.join("Documents").join("Calibre Library"));
        }
    }
    let mut seen: Vec<String> = Vec::new();
    v.retain(|p| {
        let key = p.to_string_lossy().replace('\\', "/");
        let new = !seen.contains(&key);
        seen.push(key);
        new
    });
    v
}

/// The first candidate that holds a `metadata.db`.
pub fn calibre_library(os: Os, env: &Env) -> Option<PathBuf> {
    let json = calibre_config_file(os, env).and_then(|f| std::fs::read_to_string(f).ok());
    calibre_candidates(os, env, json.as_deref())
        .into_iter()
        .find(|p| p.join("metadata.db").is_file())
}

/// Folders of translations next to the program: `Bookx/share/locale` (Windows bundle) and
/// `Bookx.app/Contents/Resources/share/locale` (macOS). Empty on Linux (the system folders are searched there).
pub fn bundled_locale_dirs(os: Os, env: &Env) -> Vec<PathBuf> {
    let Some(exe) = &env.exe_dir else {
        return vec![];
    };
    match os {
        Os::Linux => vec![],
        Os::Mac => vec![exe.join("../Resources/share/locale")],
        Os::Windows => vec![exe.join("../share/locale")],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(os: Os) -> Env {
        match os {
            Os::Linux => Env {
                home: Some("/home/me".into()),
                documents: Some("/home/me/Documents".into()),
                exe_dir: Some("/usr/bin".into()),
                ..Env::default()
            },
            Os::Mac => Env {
                home: Some("/Users/me".into()),
                documents: Some("/Users/me/Documents".into()),
                exe_dir: Some("/Applications/Bookx.app/Contents/MacOS".into()),
                ..Env::default()
            },
            Os::Windows => Env {
                home: Some(r"C:\Users\me".into()),
                documents: Some(r"C:\Users\me\Documents".into()),
                appdata: Some(r"C:\Users\me\AppData\Roaming".into()),
                exe_dir: Some(r"C:\Bookx\bin".into()),
                ..Env::default()
            },
        }
    }

    fn strs(v: Vec<PathBuf>) -> Vec<String> {
        v.iter()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn linux_keeps_its_hunspell_folders_exactly() {
        assert_eq!(
            strs(hunspell_dirs(Os::Linux, &env(Os::Linux))),
            [
                "/usr/share/hunspell",
                "/usr/share/myspell",
                "/usr/share/myspell/dicts",
                "/home/me/.local/share/hunspell"
            ]
        );
        let no_home = Env::default();
        assert_eq!(hunspell_dirs(Os::Linux, &no_home).len(), 3);
    }

    #[test]
    fn macos_looks_in_the_app_homebrew_and_the_spelling_folders() {
        let d = strs(hunspell_dirs(Os::Mac, &env(Os::Mac)));
        assert_eq!(
            d[0],
            "/Applications/Bookx.app/Contents/MacOS/../Resources/share/hunspell"
        );
        for want in [
            "/opt/homebrew/share/hunspell",
            "/usr/local/share/hunspell",
            "/Library/Spelling",
            "/Users/me/Library/Spelling",
        ] {
            assert!(d.iter().any(|x| x == want), "{want} in {d:?}");
        }
        assert!(!d.iter().any(|x| x.starts_with("/usr/share")));
    }

    #[test]
    fn windows_looks_next_to_the_program_and_in_appdata() {
        let d = strs(hunspell_dirs(Os::Windows, &env(Os::Windows)));
        assert_eq!(
            d,
            [
                "C:/Bookx/bin/../share/hunspell",
                "C:/Bookx/bin/share/hunspell",
                "C:/Users/me/AppData/Roaming/hunspell"
            ]
        );
        assert!(hunspell_dirs(Os::Windows, &Env::default()).is_empty());
    }

    #[test]
    fn calibre_config_files_per_system() {
        let f = |os| strs(calibre_config_file(os, &env(os)).into_iter().collect());
        assert_eq!(f(Os::Linux), ["/home/me/.config/calibre/global.py.json"]);
        assert_eq!(
            f(Os::Mac),
            ["/Users/me/Library/Preferences/calibre/global.py.json"]
        );
        assert_eq!(
            f(Os::Windows),
            ["C:/Users/me/AppData/Roaming/calibre/global.py.json"]
        );
        let mut e = env(Os::Linux);
        e.xdg_config = Some("/x/cfg".into());
        assert_eq!(
            strs(calibre_config_file(Os::Linux, &e).into_iter().collect()),
            ["/x/cfg/calibre/global.py.json"]
        );
        e.calibre_config_dir = Some("/c".into());
        assert_eq!(
            strs(calibre_config_file(Os::Linux, &e).into_iter().collect()),
            ["/c/global.py.json"]
        );
        assert_eq!(calibre_config_file(Os::Windows, &Env::default()), None);
    }

    #[test]
    fn the_library_calibre_names_comes_first() {
        assert_eq!(
            calibre_library_from_config(
                r#"{"library_path": "/mnt/books/Calibre Library", "x": 1}"#
            ),
            Some(PathBuf::from("/mnt/books/Calibre Library"))
        );
        for bad in [
            "",
            "{",
            "{}",
            r#"{"library_path": ""}"#,
            r#"{"library_path": 3}"#,
        ] {
            assert_eq!(calibre_library_from_config(bad), None, "{bad}");
        }
        let c = calibre_candidates(
            Os::Mac,
            &env(Os::Mac),
            Some(r#"{"library_path": "/Volumes/NAS/Calibre"}"#),
        );
        assert_eq!(c[0], PathBuf::from("/Volumes/NAS/Calibre"));
        let s = strs(c);
        assert!(s.contains(&"/Users/me/Documents/Calibre Library".to_string()));
        assert!(s.contains(&"/Users/me/Calibre Library".to_string()));
    }

    #[test]
    fn calibre_candidates_have_no_duplicates() {
        for os in [Os::Linux, Os::Mac, Os::Windows] {
            let c = calibre_candidates(os, &env(os), None);
            let mut u = c.clone();
            u.dedup();
            assert_eq!(c.len(), u.len());
            assert!(c.iter().any(|p| p.ends_with("Calibre Library")));
        }
        let w = strs(calibre_candidates(Os::Windows, &env(Os::Windows), None));
        assert!(w.contains(&"C:/Users/me/Documents/Calibre Library".to_string()));
        assert_eq!(
            w.iter()
                .filter(|p| *p == "C:/Users/me/Documents/Calibre Library")
                .count(),
            1
        );
    }

    #[test]
    fn a_real_library_is_found_through_the_config_pointer() {
        let d = std::env::temp_dir().join(format!("bookx-calibre-{}", uuid::Uuid::new_v4()));
        let lib = d.join("somewhere/My Library");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join("metadata.db"), "x").unwrap();
        let cfg = d.join("cfg");
        std::fs::create_dir_all(cfg.join("calibre")).unwrap();
        std::fs::write(
            cfg.join("calibre/global.py.json"),
            format!(r#"{{"library_path": {:?}}}"#, lib.to_string_lossy()),
        )
        .unwrap();
        let e = Env {
            home: Some(d.join("nohome")),
            xdg_config: Some(cfg),
            ..Env::default()
        };
        assert_eq!(calibre_library(Os::Linux, &e), Some(lib));
        let none = Env {
            home: Some(d.join("nohome")),
            ..Env::default()
        };
        assert_eq!(calibre_library(Os::Linux, &none), None);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn bundled_translations_are_next_to_the_program() {
        assert!(bundled_locale_dirs(Os::Linux, &env(Os::Linux)).is_empty());
        assert_eq!(
            strs(bundled_locale_dirs(Os::Mac, &env(Os::Mac))),
            ["/Applications/Bookx.app/Contents/MacOS/../Resources/share/locale"]
        );
        assert_eq!(
            strs(bundled_locale_dirs(Os::Windows, &env(Os::Windows))),
            ["C:/Bookx/bin/../share/locale"]
        );
        assert!(bundled_locale_dirs(Os::Windows, &Env::default()).is_empty());
        let _ = Os::current();
        let _ = Env::from_system();
    }
}

//! `bookx-cli integrate`: what the portable Windows and macOS builds cannot register by themselves.
//!
//! * `windows-reg` prints (or writes, UTF-16 as `reg import` wants) a `.reg` file that offers Bookx in "Open
//!   with" for its file types and as a protocol handler for `bookx://`, for the current user only
//!   (`HKEY_CURRENT_USER\Software\Classes`, no administrator). `--unregister` prints the file that removes it
//!   again. The bundle's `Register-FileTypes.cmd` / `Unregister-FileTypes.cmd` call it and run `reg import`.
//! * `macos-plist` prints the `CFBundleDocumentTypes` and `UTImportedTypeDeclarations` keys that
//!   `build-aux/macos-bundle.sh` puts into `Info.plist`.
//!
//! Both come from one table ([`FILE_TYPES`]) that a test keeps equal to the desktop file's `MimeType` on Linux
//! (docs/port-os-integration.md). The text builders are pure so the tests check them on any system.

use std::io::Write;
use std::path::PathBuf;

use anyhow::{Result, bail};

/// One file type Bookx opens: extensions, media type (as in `data/com.adhadse.Bookx.desktop`), the macOS uniform
/// type identifier, whether the system already declares that identifier, and the name shown to the user.
pub struct FileType {
    pub exts: &'static [&'static str],
    pub mime: &'static str,
    pub uti: &'static str,
    /// `true`: Apple (or the document format's owner) declares `uti`; `false`: Bookx imports a declaration.
    pub system: bool,
    pub name: &'static str,
}

const fn ft(
    exts: &'static [&'static str],
    mime: &'static str,
    uti: &'static str,
    system: bool,
    name: &'static str,
) -> FileType {
    FileType {
        exts,
        mime,
        uti,
        system,
        name,
    }
}

/// Same media types as the `MimeType=` line of the desktop file (a test checks it).
pub const FILE_TYPES: &[FileType] = &[
    ft(
        &["epub"],
        "application/epub+zip",
        "org.idpf.epub-container",
        true,
        "EPUB e-book",
    ),
    ft(
        &["kepub"],
        "application/x-kobo-epub+zip",
        "com.adhadse.bookx.kepub",
        false,
        "Kobo EPUB",
    ),
    ft(
        &["mobi", "prc"],
        "application/x-mobipocket-ebook",
        "com.adhadse.bookx.mobi",
        false,
        "Mobipocket e-book",
    ),
    ft(
        &["azw"],
        "application/vnd.amazon.ebook",
        "com.adhadse.bookx.azw",
        false,
        "Kindle e-book",
    ),
    ft(
        &["azw3"],
        "application/vnd.amazon.mobi8-ebook",
        "com.adhadse.bookx.azw3",
        false,
        "Kindle KF8 e-book",
    ),
    ft(
        &["fb2"],
        "application/x-fictionbook+xml",
        "com.adhadse.bookx.fb2",
        false,
        "FictionBook e-book",
    ),
    ft(
        &["fbz"],
        "application/x-zip-compressed-fb2",
        "com.adhadse.bookx.fbz",
        false,
        "Zipped FictionBook e-book",
    ),
    ft(
        &["cbz"],
        "application/vnd.comicbook+zip",
        "com.adhadse.bookx.cbz",
        false,
        "Comic book archive (ZIP)",
    ),
    ft(
        &["cbr"],
        "application/vnd.comicbook-rar",
        "com.adhadse.bookx.cbr",
        false,
        "Comic book archive (RAR)",
    ),
    ft(
        &["cbt"],
        "application/x-cbt",
        "com.adhadse.bookx.cbt",
        false,
        "Comic book archive (TAR)",
    ),
    ft(
        &["djvu", "djv"],
        "image/vnd.djvu",
        "com.adhadse.bookx.djvu",
        false,
        "DjVu document",
    ),
    ft(
        &["pdf"],
        "application/pdf",
        "com.adobe.pdf",
        true,
        "PDF document",
    ),
    ft(
        &["rtf"],
        "application/rtf",
        "public.rtf",
        true,
        "RTF document",
    ),
    ft(
        &["odt"],
        "application/vnd.oasis.opendocument.text",
        "org.oasis-open.opendocument.text",
        true,
        "OpenDocument text",
    ),
    ft(
        &["docx"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "org.openxmlformats.wordprocessingml.document",
        true,
        "Word document",
    ),
    ft(
        &["lrf"],
        "application/x-sony-bbeb",
        "com.adhadse.bookx.lrf",
        false,
        "Sony BBeB e-book",
    ),
    ft(
        &["chm"],
        "application/vnd.ms-htmlhelp",
        "com.adhadse.bookx.chm",
        false,
        "Compiled HTML help",
    ),
];

/// The ProgID that carries the "open" command of every file type.
pub const PROG_ID: &str = "Bookx.Book";
const CAPS_KEY: &str = r"Software\Bookx\Capabilities";
const CLASSES: &str = r"HKEY_CURRENT_USER\Software\Classes";

fn reg_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// The value `"exe",0` for an icon.
fn icon_value(exe: &str) -> String {
    format!("\"{}\",0", exe)
}

fn command_value(exe: &str) -> String {
    format!("\"{exe}\" \"%1\"")
}

/// The command of the `bookx://` protocol: `--link` takes exactly the one argument that follows, so text that a
/// link smuggles into the command line (`x" --doc "\\host\share\a.epub`) is never read as options or files.
fn link_command_value(exe: &str) -> String {
    format!("\"{exe}\" --link \"%1\"")
}

fn exe_name(exe: &str) -> &str {
    exe.rsplit(['\\', '/']).next().unwrap_or(exe)
}

/// What is wrong with an executable path that goes into the registry text, if anything.
pub fn check_exe(exe: &str) -> Result<String> {
    let exe = exe.strip_prefix(r"\\?\").unwrap_or(exe);
    if exe.is_empty() || exe.chars().any(|c| c.is_control() || c == '"') {
        bail!("the program path is empty or has control characters or quotes: {exe:?}");
    }
    if !exe.to_ascii_lowercase().ends_with(".exe") {
        bail!("the program path must end in .exe: {exe}");
    }
    let b = exe.as_bytes();
    let drive = b.len() > 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b[2] == b'\\' || b[2] == b'/');
    if !(drive || exe.starts_with(r"\\")) {
        bail!("the program path must be absolute (C:\\... or \\\\server\\...): {exe}");
    }
    Ok(exe.to_string())
}

/// The `.reg` text (LF line ends, no BOM) that registers (`register`) or removes Bookx for the current user.
/// `exe` is the full path of `bookx.exe`.
pub fn windows_reg(exe: &str, register: bool) -> String {
    let mut s = String::from("Windows Registry Editor Version 5.00\n");
    let key = |s: &mut String, path: &str| s.push_str(&format!("\n[{path}]\n"));
    let exts: Vec<String> = FILE_TYPES
        .iter()
        .flat_map(|t| t.exts.iter().map(|e| format!(".{e}")))
        .collect();
    let exe_key = format!(r"{CLASSES}\Applications\{}", exe_name(exe));
    if register {
        key(&mut s, &format!(r"{CLASSES}\{PROG_ID}"));
        s.push_str("@=\"E-book\"\n\"FriendlyTypeName\"=\"E-book (Bookx)\"\n");
        key(&mut s, &format!(r"{CLASSES}\{PROG_ID}\DefaultIcon"));
        s.push_str(&format!("@=\"{}\"\n", reg_str(&icon_value(exe))));
        key(&mut s, &format!(r"{CLASSES}\{PROG_ID}\shell\open"));
        s.push_str(&format!(
            "@=\"Open with Bookx\"\n\"Icon\"=\"{}\"\n",
            reg_str(&icon_value(exe))
        ));
        key(&mut s, &format!(r"{CLASSES}\{PROG_ID}\shell\open\command"));
        s.push_str(&format!("@=\"{}\"\n", reg_str(&command_value(exe))));
        // "Open with" for every extension, without taking the default away from another program
        for ext in &exts {
            key(&mut s, &format!(r"{CLASSES}\{ext}\OpenWithProgids"));
            s.push_str(&format!("\"{PROG_ID}\"=hex(0):\n"));
        }
        // the program itself, so Explorer lists it under its own name
        key(&mut s, &exe_key);
        s.push_str("\"FriendlyAppName\"=\"Bookx\"\n");
        key(&mut s, &format!(r"{exe_key}\shell\open\command"));
        s.push_str(&format!("@=\"{}\"\n", reg_str(&command_value(exe))));
        key(&mut s, &format!(r"{exe_key}\SupportedTypes"));
        for ext in &exts {
            s.push_str(&format!("\"{ext}\"=\"\"\n"));
        }
        // Settings > Default apps
        key(&mut s, &format!(r"HKEY_CURRENT_USER\{CAPS_KEY}"));
        s.push_str(
            "\"ApplicationName\"=\"Bookx\"\n\"ApplicationDescription\"=\"Manage, read and edit your e-books\"\n",
        );
        key(
            &mut s,
            &format!(r"HKEY_CURRENT_USER\{CAPS_KEY}\FileAssociations"),
        );
        for ext in &exts {
            s.push_str(&format!("\"{ext}\"=\"{PROG_ID}\"\n"));
        }
        key(&mut s, r"HKEY_CURRENT_USER\Software\RegisteredApplications");
        s.push_str(&format!("\"Bookx\"=\"{}\"\n", reg_str(CAPS_KEY)));
        // bookx:// links
        key(&mut s, &format!(r"{CLASSES}\bookx"));
        s.push_str("@=\"URL:Bookx link\"\n\"URL Protocol\"=\"\"\n");
        key(&mut s, &format!(r"{CLASSES}\bookx\DefaultIcon"));
        s.push_str(&format!("@=\"{}\"\n", reg_str(&icon_value(exe))));
        key(&mut s, &format!(r"{CLASSES}\bookx\shell\open\command"));
        s.push_str(&format!("@=\"{}\"\n", reg_str(&link_command_value(exe))));
    } else {
        for ext in &exts {
            key(&mut s, &format!(r"{CLASSES}\{ext}\OpenWithProgids"));
            s.push_str(&format!("\"{PROG_ID}\"=-\n"));
        }
        key(&mut s, r"HKEY_CURRENT_USER\Software\RegisteredApplications");
        s.push_str("\"Bookx\"=-\n");
        for k in [
            format!(r"{CLASSES}\{PROG_ID}"),
            exe_key,
            format!(r"{CLASSES}\bookx"),
            r"HKEY_CURRENT_USER\Software\Bookx".to_string(),
        ] {
            s.push_str(&format!("\n[-{k}]\n"));
        }
    }
    s
}

/// A `.reg` file as `reg import` reads it for text that is not ASCII: UTF-16 little endian with a byte order
/// mark and CRLF line ends.
pub fn reg_file_bytes(text: &str) -> Vec<u8> {
    let mut out = vec![0xFF, 0xFE];
    for u in text.replace('\n', "\r\n").encode_utf16() {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// The `CFBundleDocumentTypes` and `UTImportedTypeDeclarations` entries of `Info.plist` (plist XML, ready to be
/// put inside the top `<dict>`). Bookx is an alternate handler: it never takes the default from Preview or Books.
pub fn macos_plist() -> String {
    let mut s = String::from("  <key>CFBundleDocumentTypes</key><array>\n");
    for t in FILE_TYPES {
        s.push_str(&format!(
            "    <dict>\n      <key>CFBundleTypeName</key><string>{}</string>\n      <key>CFBundleTypeRole</key><string>Viewer</string>\n      <key>LSHandlerRank</key><string>Alternate</string>\n      <key>LSItemContentTypes</key><array><string>{}</string></array>\n    </dict>\n",
            xml(t.name),
            xml(t.uti)
        ));
    }
    s.push_str("  </array>\n  <key>UTImportedTypeDeclarations</key><array>\n");
    for t in FILE_TYPES.iter().filter(|t| !t.system) {
        let exts: String = t
            .exts
            .iter()
            .map(|e| format!("<string>{e}</string>"))
            .collect();
        // a zip or tar based format is also an archive; the others are plain data
        let parent = if matches!(t.exts[0], "kepub" | "fbz" | "cbz") {
            "public.zip-archive"
        } else if t.exts[0] == "cbt" {
            "public.tar-archive"
        } else {
            "public.data"
        };
        s.push_str(&format!(
            "    <dict>\n      <key>UTTypeIdentifier</key><string>{}</string>\n      <key>UTTypeDescription</key><string>{}</string>\n      <key>UTTypeConformsTo</key><array><string>{parent}</string><string>public.content</string></array>\n      <key>UTTypeTagSpecification</key><dict>\n        <key>public.filename-extension</key><array>{exts}</array>\n        <key>public.mime-type</key><array><string>{}</string></array>\n      </dict>\n    </dict>\n",
            xml(t.uti),
            xml(t.name),
            xml(t.mime)
        ));
    }
    s.push_str("  </array>\n");
    s
}

#[derive(clap::Subcommand, Debug)]
pub enum IntegrateCmd {
    /// Print (or write with --out) the registry file that adds Bookx to "Open with" for the current user
    WindowsReg {
        /// Full path of bookx.exe
        #[arg(long)]
        exe: String,
        /// Print the file that removes the registration instead
        #[arg(long)]
        unregister: bool,
        /// Write the file (UTF-16, for `reg import`) here instead of printing text
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Print the document type entries for Info.plist of Bookx.app
    MacosPlist,
}

pub fn run(cmd: IntegrateCmd, out: &mut dyn Write) -> Result<i32> {
    match cmd {
        IntegrateCmd::WindowsReg {
            exe,
            unregister,
            out: file,
        } => {
            let exe = check_exe(&exe)?;
            let text = windows_reg(&exe, !unregister);
            match file {
                Some(p) => std::fs::write(&p, reg_file_bytes(&text))?,
                None => out.write_all(text.as_bytes())?,
            }
        }
        IntegrateCmd::MacosPlist => out.write_all(macos_plist().as_bytes())?,
    }
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    const EXE: &str = r"C:\Users\Anna Müller\Bookx\bin\bookx.exe";

    fn desktop_mimes() -> BTreeSet<String> {
        let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../data/com.adhadse.Bookx.desktop");
        std::fs::read_to_string(p)
            .unwrap()
            .lines()
            .find_map(|l| l.strip_prefix("MimeType="))
            .unwrap()
            .split(';')
            .filter(|s| !s.is_empty() && !s.starts_with("x-scheme-handler/"))
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn the_table_matches_the_desktop_file_and_is_consistent() {
        let t: BTreeSet<String> = FILE_TYPES.iter().map(|t| t.mime.to_string()).collect();
        assert_eq!(t, desktop_mimes());
        let mut exts: BTreeSet<&str> = BTreeSet::new();
        let mut utis = BTreeSet::new();
        for f in FILE_TYPES {
            assert!(utis.insert(f.uti), "uti {} twice", f.uti);
            for e in f.exts {
                assert!(exts.insert(*e), "extension {e} twice");
                assert!(
                    e.chars()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                );
            }
            assert!(!f.system || !f.uti.starts_with("com.adhadse"), "{}", f.uti);
        }
    }

    #[test]
    fn the_registration_has_every_extension_the_command_and_no_machine_wide_key() {
        let r = windows_reg(EXE, true);
        assert!(r.starts_with("Windows Registry Editor Version 5.00\n"));
        for ext in [
            ".epub", ".mobi", ".prc", ".azw3", ".fb2", ".cbz", ".pdf", ".djv",
        ] {
            assert!(
                r.contains(&format!("[HKEY_CURRENT_USER\\Software\\Classes\\{ext}\\OpenWithProgids]\n\"Bookx.Book\"=hex(0):\n")),
                "{ext}"
            );
            assert!(
                r.contains(&format!("\"{ext}\"=\"Bookx.Book\"")),
                "{ext} capability"
            );
        }
        let cmd = r#"@="\"C:\\Users\\Anna Müller\\Bookx\\bin\\bookx.exe\" \"%1\"""#;
        assert!(r.contains(cmd), "{r}");
        assert!(r.contains(
            r"[HKEY_CURRENT_USER\Software\Classes\Applications\bookx.exe\shell\open\command]"
        ));
        assert!(r.contains("\"URL Protocol\"=\"\""));
        // the link handler takes one argument after --link; the file handlers take the plain path
        let link = r#"[HKEY_CURRENT_USER\Software\Classes\bookx\shell\open\command]
@="\"C:\\Users\\Anna Müller\\Bookx\\bin\\bookx.exe\" --link \"%1\"""#;
        assert!(r.contains(link), "{r}");
        assert_eq!(r.matches("--link").count(), 1, "only the protocol");
        assert!(r.contains(r#""Bookx"="Software\\Bookx\\Capabilities""#));
        // per user only, and nothing is made the default
        assert!(!r.contains("HKEY_LOCAL_MACHINE") && !r.contains("HKEY_CLASSES_ROOT"));
        assert!(!r.contains("[-"), "registering deletes nothing");
        assert!(!r.lines().any(|l| l.starts_with("@=\"Bookx.Book\"")));
    }

    #[test]
    fn the_removal_undoes_exactly_what_the_registration_added() {
        let reg = windows_reg(EXE, true);
        let un = windows_reg(EXE, false);
        for k in [
            r"[-HKEY_CURRENT_USER\Software\Classes\Bookx.Book]",
            r"[-HKEY_CURRENT_USER\Software\Classes\Applications\bookx.exe]",
            r"[-HKEY_CURRENT_USER\Software\Classes\bookx]",
            r"[-HKEY_CURRENT_USER\Software\Bookx]",
        ] {
            assert!(un.contains(k), "{k}");
        }
        assert!(un.contains(
            "[HKEY_CURRENT_USER\\Software\\Classes\\.epub\\OpenWithProgids]\n\"Bookx.Book\"=-\n"
        ));
        assert!(
            un.contains("[HKEY_CURRENT_USER\\Software\\RegisteredApplications]\n\"Bookx\"=-\n")
        );
        // every key the registration writes is under a key the removal deletes or is a value it removes
        let top = [
            r"HKEY_CURRENT_USER\Software\Classes\Bookx.Book",
            r"HKEY_CURRENT_USER\Software\Classes\Applications\bookx.exe",
            r"HKEY_CURRENT_USER\Software\Classes\bookx",
            r"HKEY_CURRENT_USER\Software\Bookx",
        ];
        for line in reg.lines().filter(|l| l.starts_with('[')) {
            let k = line.trim_matches(['[', ']']);
            let covered = top
                .iter()
                .any(|t| k == *t || k.starts_with(&format!("{t}\\")))
                || k.ends_with(r"\OpenWithProgids")
                || k.ends_with(r"\RegisteredApplications");
            assert!(covered, "{k} is not undone");
        }
        assert!(
            !un.contains("shell\\open\\command"),
            "no command text in the removal"
        );
    }

    #[test]
    fn strings_are_escaped_for_the_registry_format() {
        assert_eq!(reg_str(r#"a\b"c"#), r#"a\\b\"c"#);
        let r = windows_reg(r"\\nas\share\Bookx\bin\bookx.exe", true);
        assert!(
            r.contains(r#"@="\"\\\\nas\\share\\Bookx\\bin\\bookx.exe\" \"%1\"""#),
            "{r}"
        );
    }

    #[test]
    fn the_program_path_is_checked_before_it_goes_into_the_registry() {
        assert_eq!(check_exe(r"\\?\C:\B\bookx.exe").unwrap(), r"C:\B\bookx.exe");
        assert!(check_exe(r"C:/B/bookx.exe").is_ok());
        assert!(check_exe(r"\\nas\s\bookx.exe").is_ok());
        for bad in [
            "",
            "bookx.exe",
            r"C:\B\bookx",
            "C:\\B\\a\"b.exe",
            "C:\\B\\a\nb.exe",
            r"\B\bookx.exe",
        ] {
            assert!(check_exe(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_reg_file_is_utf16_with_a_bom_and_crlf() {
        let b = reg_file_bytes("a\nü\n");
        assert_eq!(&b[..2], &[0xFF, 0xFE]);
        let units: Vec<u16> = b[2..]
            .chunks(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(String::from_utf16(&units).unwrap(), "a\r\nü\r\n");
    }

    #[test]
    fn the_plist_declares_every_type_and_imports_what_the_system_lacks() {
        let p = macos_plist();
        let doc = format!("<plist><dict>{p}</dict></plist>");
        let d = roxmltree::Document::parse(&doc).expect("well-formed plist XML");
        let strings = |after: &str| -> Vec<String> {
            let key = d
                .descendants()
                .find(|n| n.has_tag_name("key") && n.text() == Some(after))
                .unwrap();
            let arr = key
                .next_siblings()
                .find(|n| n.has_tag_name("array"))
                .unwrap();
            arr.descendants()
                .filter(|n| n.has_tag_name("key") && n.text() == Some("LSItemContentTypes"))
                .flat_map(|k| {
                    k.next_siblings()
                        .find(|n| n.has_tag_name("array"))
                        .unwrap()
                        .children()
                        .filter_map(|c| c.text().map(str::to_string))
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let declared: BTreeSet<String> = strings("CFBundleDocumentTypes").into_iter().collect();
        let all: BTreeSet<String> = FILE_TYPES.iter().map(|t| t.uti.to_string()).collect();
        assert_eq!(declared, all);
        let imported: BTreeSet<String> = d
            .descendants()
            .filter(|n| n.has_tag_name("key") && n.text() == Some("UTTypeIdentifier"))
            .filter_map(|k| k.next_siblings().find(|n| n.has_tag_name("string")))
            .filter_map(|s| s.text().map(str::to_string))
            .collect();
        let want: BTreeSet<String> = FILE_TYPES
            .iter()
            .filter(|t| !t.system)
            .map(|t| t.uti.to_string())
            .collect();
        assert_eq!(imported, want);
        assert!(p.contains("<string>azw3</string>") && p.contains("<string>prc</string>"));
        assert!(p.contains("LSHandlerRank</key><string>Alternate"));
        assert!(!p.contains("Owner"), "never the default handler");
    }

    #[test]
    fn the_command_writes_text_or_a_utf16_file_and_refuses_a_bad_path() {
        let mut out = Vec::new();
        run(
            IntegrateCmd::WindowsReg {
                exe: EXE.into(),
                unregister: true,
                out: None,
            },
            &mut out,
        )
        .unwrap();
        assert!(
            String::from_utf8(out)
                .unwrap()
                .contains("[-HKEY_CURRENT_USER")
        );
        let f = std::env::temp_dir().join(format!("bookx-reg-{}.reg", uuid::Uuid::new_v4()));
        run(
            IntegrateCmd::WindowsReg {
                exe: EXE.into(),
                unregister: false,
                out: Some(f.clone()),
            },
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(&std::fs::read(&f).unwrap()[..2], &[0xFF, 0xFE]);
        let _ = std::fs::remove_file(f);
        let mut out = Vec::new();
        assert_eq!(run(IntegrateCmd::MacosPlist, &mut out).unwrap(), 0);
        assert!(!out.is_empty());
        assert!(
            run(
                IntegrateCmd::WindowsReg {
                    exe: "bookx".into(),
                    unregister: false,
                    out: None
                },
                &mut Vec::new()
            )
            .is_err()
        );
    }
}

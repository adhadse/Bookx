//! What the command line asks Bookx to do (X20), without GTK: `bookx FILE…` (Open With: import), `bookx
//! --doc FILE` (import if needed, then open in the reader), `bookx bookx://…` links, `--edit` (handled by
//! `editor_state`) and `--safe-mode`.
//!
//! A second `bookx` process hands links, files and documents to the running one through application
//! actions (`app.open-uri`, `app.open-files`, `app.open-doc`) and exits; relative paths are made absolute
//! first, because the running process has another working directory.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Request {
    /// `bookx://…` links.
    pub links: Vec<String>,
    /// Files to import (Open With, `bookx a.epub b.epub`).
    pub files: Vec<PathBuf>,
    /// `--doc FILE`: open in the reader.
    pub docs: Vec<PathBuf>,
    /// `--edit` is present: the editor request handles the arguments.
    pub edit: bool,
    pub safe_mode: bool,
}

impl Request {
    /// Whether there is anything to hand to a running instance.
    pub fn is_forwardable(&self) -> bool {
        !(self.edit || (self.links.is_empty() && self.files.is_empty() && self.docs.is_empty()))
    }
}

/// `file:///a%20b.epub` or a plain path as an absolute path (relative to `cwd`).
pub fn path_of(arg: &str, cwd: &Path) -> Option<PathBuf> {
    let p = if let Some(rest) = arg.strip_prefix("file://") {
        // file://host/path is not local: only an empty host or localhost
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        if !rest.starts_with('/') {
            return None;
        }
        PathBuf::from(file_uri_path(&percent_decode(rest)?, cfg!(windows)))
    } else if arg.contains("://") {
        return None;
    } else {
        PathBuf::from(arg)
    };
    Some(if p.is_absolute() { p } else { cwd.join(p) })
}

/// The path part of a `file://` URI as a path of this platform: `/C:/Users/me/a.epub` is `C:/Users/me/a.epub` on
/// Windows (the slash before a drive letter is part of the URI syntax, not of the path).
pub fn file_uri_path(decoded: &str, windows: bool) -> String {
    let b = decoded.as_bytes();
    if windows
        && b.len() >= 3
        && b[0] == b'/'
        && b[1].is_ascii_alphabetic()
        && b[2] == b':'
        && b.get(3).is_none_or(|c| *c == b'/')
    {
        return decoded[1..].to_string();
    }
    decoded.to_string()
}

/// Absolute paths for the `file://` URIs (and plain paths) the system hands to a running Bookx ("open document"
/// on macOS, Open With); anything that is not a local file is dropped.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub fn paths_of_uris(uris: &[String], cwd: &Path) -> Vec<PathBuf> {
    uris.iter().filter_map(|u| path_of(u, cwd)).collect()
}

fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(s.get(i + 1..i + 3)?, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Reads the arguments (without the program name). `exists` tells whether a plain argument names a file
/// (kept out of the pure part so tests need no files).
pub fn parse_with(args: &[String], cwd: &Path, exists: &dyn Fn(&Path) -> bool) -> Request {
    let args = &effective_args(args);
    let mut r = Request::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--safe-mode" {
            r.safe_mode = true;
        } else if a == "--edit" {
            r.edit = true;
            break; // everything after it belongs to the editor request
        } else if a == "--doc" {
            if let Some(p) = args.get(i + 1).and_then(|v| path_of(v, cwd)) {
                r.docs.push(p);
            }
            i += 1;
        } else if let Some(v) = a.strip_prefix("--doc=") {
            if let Some(p) = path_of(v, cwd) {
                r.docs.push(p);
            }
        } else if a.starts_with("--") {
            // not ours (GTK or desktop options)
        } else if crate::links::is_link(a) {
            r.links.push(a.clone());
        } else if let Some(p) = path_of(a, cwd).filter(|p| exists(p)) {
            r.files.push(p);
        }
        i += 1;
    }
    r
}

/// The arguments that count. A start that carries a `bookx://` link is a link and nothing else: the text of a
/// link is chosen by whoever made it, and Windows puts it into the command line unescaped (`bookx://x" --doc
/// "\\host\share\a.epub`), so everything around it is dropped (`--doc`, `--edit`, `--safe-mode`, files).
/// The registered protocol command is `bookx.exe --link "%1"`: `--link` takes exactly the next argument, and it
/// is used only when it is a link.
pub fn effective_args(args: &[String]) -> Vec<String> {
    let Some(i) = args
        .iter()
        .position(|a| a == "--link" || crate::links::is_link(a))
    else {
        return args.to_vec();
    };
    let link = if args[i] == "--link" {
        args.get(i + 1)
    } else {
        args.get(i)
    };
    link.filter(|l| crate::links::is_link(l))
        .cloned()
        .into_iter()
        .collect()
}

/// The command line of this process (without the program name) after [`effective_args`]: what every part of
/// the start-up (requests, editor, safe mode, forwarding) reads instead of `std::env::args`.
pub fn command_line() -> Vec<String> {
    effective_args(&std::env::args().skip(1).collect::<Vec<_>>())
}

/// [`parse_with`] for this process.
pub fn parse(args: &[String]) -> Request {
    let cwd = std::env::current_dir().unwrap_or_default();
    parse_with(args, &cwd, &|p| p.exists())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn all(_: &Path) -> bool {
        true
    }
    const CWD: &str = "/work";

    fn p(v: &[&str]) -> Request {
        parse_with(&a(v), Path::new(CWD), &all)
    }

    #[test]
    fn plain_files_links_and_docs_are_told_apart() {
        let r = p(&["a.epub", "/abs/b.epub", "--doc", "c.epub"]);
        assert_eq!(
            r.files,
            vec![PathBuf::from("/work/a.epub"), PathBuf::from("/abs/b.epub")]
        );
        assert!(r.links.is_empty());
        assert_eq!(r.docs, vec![PathBuf::from("/work/c.epub")]);
        assert!(r.is_forwardable() && !r.edit && !r.safe_mode);
        // a link is a request of its own: nothing else on the command line is read with it
        let r = p(&["bookx://open?id=3"]);
        assert_eq!(r.links, vec!["bookx://open?id=3"]);
        assert!(r.is_forwardable() && r.files.is_empty() && r.docs.is_empty());
    }

    #[test]
    fn a_link_with_smuggled_arguments_is_only_a_link() {
        let unc = r"\\evil\share\a.epub";
        for argv in [
            vec!["bookx://x", "--doc", unc, "--safe-mode"],
            vec!["--link", "bookx://x", "--doc", unc, "--safe-mode"],
            vec!["bookx://x", "--edit", unc],
            vec!["bookx://x", "C:\\Users\\me\\a.epub", "--doc=/etc/x.epub"],
            vec!["bookx://x", "bookx://y"],
        ] {
            let r = p(&argv);
            assert_eq!(r.links, ["bookx://x"], "{argv:?}");
            assert!(
                r.files.is_empty() && r.docs.is_empty() && !r.safe_mode && !r.edit,
                "{argv:?}"
            );
            assert_eq!(effective_args(&a(&argv)), ["bookx://x"], "{argv:?}");
        }
    }

    #[test]
    fn the_link_option_takes_one_link_or_nothing() {
        let unc = r"\\evil\share\a.epub";
        for argv in [
            vec!["--link", unc],
            vec!["--link", "--doc", unc],
            vec!["--link"],
            vec!["--link", "https://example.org/x.epub", "--doc", unc],
            vec!["--link", "--link", "bookx://x"],
        ] {
            let r = p(&argv);
            assert!(!r.is_forwardable() && !r.edit && !r.safe_mode, "{argv:?}");
            assert!(effective_args(&a(&argv)).len() <= 1);
        }
    }

    #[test]
    fn crafted_urls_split_by_the_shell_stay_one_link() {
        // what CommandLineToArgvW makes of: bookx.exe --link "bookx://x" --doc "C:\a b\c.epub" "<rest>"
        for url in [
            r#"bookx://x" --doc "\\evil\share\a.epub"#,
            "bookx://open?id=1 --doc \\\\evil\\s\\a.epub",
            "bookx://open?id=1\" --edit \"x.epub",
        ] {
            let argv = a(&["--link", url, "--doc", "x.epub"]);
            let eff = effective_args(&argv);
            assert_eq!(eff, [url], "{url}");
            let r = parse_with(&argv, Path::new(CWD), &all);
            assert!(r.files.is_empty() && r.docs.is_empty() && !r.edit);
        }
        assert_eq!(
            effective_args(&a(&["--doc", "x.epub"])),
            ["--doc", "x.epub"]
        );
        assert!(effective_args(&[]).is_empty());
    }

    #[test]
    fn the_doc_file_is_not_also_imported() {
        let r = p(&["--doc", "c.epub"]);
        assert!(r.files.is_empty());
        let r = p(&["--doc=c.epub", "d.epub"]);
        assert_eq!(r.docs, vec![PathBuf::from("/work/c.epub")]);
        assert_eq!(r.files, vec![PathBuf::from("/work/d.epub")]);
    }

    #[test]
    fn file_uris_are_decoded_and_remote_ones_refused() {
        let r = p(&["file:///home/me/My%20Book.epub", "file://localhost/x.epub"]);
        assert_eq!(
            r.files,
            vec![
                PathBuf::from("/home/me/My Book.epub"),
                PathBuf::from("/x.epub")
            ]
        );
        assert!(
            p(&[
                "file://otherhost/x.epub",
                "https://x/y.epub",
                "file:///a%zz.epub"
            ])
            .files
            .is_empty()
        );
    }

    #[test]
    fn a_windows_drive_letter_in_a_file_uri_loses_the_uri_slash() {
        assert_eq!(
            file_uri_path("/C:/Users/Me/My Books/a.epub", true),
            "C:/Users/Me/My Books/a.epub"
        );
        assert_eq!(file_uri_path("/home/me/a.epub", true), "/home/me/a.epub");
        assert_eq!(file_uri_path("/c:x/y", true), "/c:x/y");
        assert_eq!(file_uri_path("/C:/a.epub", false), "/C:/a.epub");
        assert_eq!(file_uri_path("/", true), "/");
    }

    #[test]
    fn open_document_uris_become_absolute_paths() {
        let uris = a(&[
            "file:///Users/me/Books/My%20Book.epub",
            "https://x/y.epub",
            "file://otherhost/x.epub",
        ]);
        assert_eq!(
            paths_of_uris(&uris, Path::new(CWD)),
            vec![PathBuf::from("/Users/me/Books/My Book.epub")]
        );
    }

    #[cfg(unix)]
    #[test]
    fn paths_with_spaces_stay_one_argument() {
        let r = p(&["/Users/me/My Books/a book.epub"]);
        assert_eq!(
            r.files,
            vec![PathBuf::from("/Users/me/My Books/a book.epub")]
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_with_drive_letters_spaces_and_uris_work() {
        let r = parse_with(
            &a(&[
                r"C:\Users\Me Too\My Books\a book.epub",
                "file:///D:/Books/b%20book.epub",
            ]),
            Path::new(r"C:\work"),
            &all,
        );
        assert_eq!(
            r.files,
            vec![
                PathBuf::from(r"C:\Users\Me Too\My Books\a book.epub"),
                PathBuf::from("D:/Books/b book.epub")
            ]
        );
        assert!(r.files.iter().all(|f| f.is_absolute()));
    }

    #[test]
    fn missing_files_and_unknown_options_are_ignored() {
        let none = |_: &Path| false;
        let r = parse_with(
            &a(&["ghost.epub", "--gapplication-service"]),
            Path::new(CWD),
            &none,
        );
        assert_eq!(r, Request::default());
        assert!(!r.is_forwardable());
    }

    #[test]
    fn edit_and_safe_mode_are_recognised_and_edit_is_not_forwarded() {
        let r = p(&["--safe-mode", "--edit", "book.epub", "OEBPS/a.xhtml"]);
        assert!(r.safe_mode && r.edit);
        assert!(
            r.files.is_empty(),
            "the editor request owns what follows --edit"
        );
        assert!(!r.is_forwardable());
    }

    #[test]
    fn a_dangling_doc_option_is_harmless() {
        assert_eq!(p(&["--doc"]), Request::default());
    }
}

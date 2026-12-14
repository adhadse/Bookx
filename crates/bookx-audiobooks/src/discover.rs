//! Which paths of a folder become books and which become audiobooks, for `bookx-cli library add`
//! (the same rules as dropping a folder on the app, plus mixed folders).
//!
//! * A folder with audio below it and **no e-book file anywhere below it** is ONE audiobook: its
//!   sub-folders (`CD1`, `CD2`) are part of it and are never looked at one by one.
//! * Any other folder is *plain*: its e-books are books (also in sub-folders when `recursive`), and
//!   every sub-folder that is an audiobook by the rule above is one audiobook. This is how a folder
//!   of e-books next to a folder of chapters imports both.
//! * Audio files that lie loose next to e-books in a plain folder are not an audiobook (the importer
//!   takes a folder, a file or a zip, not a few files of a folder): they are reported in
//!   [`Discovery::loose_audio`] so the caller can say so.
//! * Hidden entries and symbolic links are skipped, depth is limited.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bookx_audio::format::has_audio_extension;

/// How deep folders are looked at.
const MAX_DEPTH: usize = 8;

/// What to import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Item {
    /// An e-book file (anything `is_book` accepted).
    Book(PathBuf),
    /// A folder to import as one audiobook.
    Audiobook(PathBuf),
}

/// The result of [`discover`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Discovery {
    pub items: Vec<Item>,
    /// Plain folders that have audio files lying next to e-books: (folder, how many).
    pub loose_audio: Vec<(PathBuf, usize)>,
}

#[derive(Clone, Copy, Default)]
struct Below {
    audio: bool,
    books: bool,
}

fn hidden(p: &Path) -> bool {
    p.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with('.'))
}

/// Sorted, visible, non-link entries of `dir`: (path, is_dir).
fn entries(dir: &Path) -> Vec<(PathBuf, bool)> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut v: Vec<(PathBuf, bool)> = rd
        .flatten()
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            let p = e.path();
            (!ft.is_symlink() && !hidden(&p)).then_some((p, ft.is_dir()))
        })
        .collect();
    v.sort();
    v
}

fn survey(
    dir: &Path,
    depth: usize,
    is_book: &dyn Fn(&Path) -> bool,
    memo: &mut HashMap<PathBuf, Below>,
) -> Below {
    if let Some(b) = memo.get(dir) {
        return *b;
    }
    let mut b = Below::default();
    if depth <= MAX_DEPTH {
        for (p, is_dir) in entries(dir) {
            if is_dir {
                let c = survey(&p, depth + 1, is_book, memo);
                b.audio |= c.audio;
                b.books |= c.books;
            } else if is_book(&p) {
                b.books = true;
            } else if has_audio_extension(&p) {
                b.audio = true;
            }
        }
    }
    memo.insert(dir.to_path_buf(), b);
    b
}

fn walk(
    dir: &Path,
    depth: usize,
    recursive: bool,
    is_book: &dyn Fn(&Path) -> bool,
    memo: &mut HashMap<PathBuf, Below>,
    out: &mut Discovery,
) {
    let below = survey(dir, depth, is_book, memo);
    if below.audio && !below.books {
        out.items.push(Item::Audiobook(dir.to_path_buf()));
        return;
    }
    let mut loose = 0;
    for (p, is_dir) in entries(dir) {
        if is_dir {
            if recursive && depth < MAX_DEPTH {
                walk(&p, depth + 1, recursive, is_book, memo, out);
            }
        } else if is_book(&p) {
            out.items.push(Item::Book(p));
        } else if has_audio_extension(&p) {
            loose += 1;
        }
    }
    if loose > 0 {
        out.loose_audio.push((dir.to_path_buf(), loose));
    }
}

/// What importing the folder `dir` adds. Without `recursive` only the files directly in a plain
/// folder count (a folder that is an audiobook is one book either way).
pub fn discover(dir: &Path, recursive: bool, is_book: &dyn Fn(&Path) -> bool) -> Discovery {
    let mut out = Discovery::default();
    walk(dir, 0, recursive, is_book, &mut HashMap::new(), &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-discover-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn touch(d: &Path, rel: &str) {
        let p = d.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, b"x").unwrap();
    }

    fn book(p: &Path) -> bool {
        p.extension().is_some_and(|e| e == "epub")
    }

    /// The path below `d` with `/` on every OS, so expectations do not depend on the separator.
    fn below(d: &Path, p: &Path) -> String {
        p.strip_prefix(d)
            .unwrap()
            .components()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    }

    fn rel(d: &Path, r: &Discovery) -> Vec<String> {
        r.items
            .iter()
            .map(|i| match i {
                Item::Book(p) => format!("book {}", below(d, p)),
                Item::Audiobook(p) => format!("audio {}", below(d, p)),
            })
            .collect()
    }

    #[test]
    fn a_folder_of_chapters_with_cd_folders_is_one_audiobook() {
        let d = tmp();
        touch(&d, "Tale/CD1/01.mp3");
        touch(&d, "Tale/CD2/01.mp3");
        touch(&d, "Tale/cover.jpg");
        let r = discover(&d.join("Tale"), false, &book);
        assert_eq!(rel(&d, &r), ["audio Tale"]);
        // a folder of audiobooks that has no e-books is one book as well (what dropping it on the app does)
        let r = discover(&d, true, &book);
        assert_eq!(rel(&d, &r), ["audio "]);
    }

    #[test]
    fn a_mixed_folder_imports_the_books_as_books_and_the_chapter_folder_as_one_audiobook() {
        let d = tmp();
        touch(&d, "b.epub");
        touch(&d, "a.epub");
        touch(&d, "sub/c.epub");
        touch(&d, "Tale/CD1/01.mp3");
        touch(&d, "Tale/CD2/01.mp3");
        let r = discover(&d, true, &book);
        assert_eq!(
            rel(&d, &r),
            [
                "audio Tale",
                "book a.epub",
                "book b.epub",
                "book sub/c.epub"
            ]
        );
        assert!(r.loose_audio.is_empty());
        // not recursive: only what lies directly in the folder
        let r = discover(&d, false, &book);
        assert_eq!(rel(&d, &r), ["book a.epub", "book b.epub"]);
    }

    #[test]
    fn loose_audio_next_to_books_is_reported_not_imported() {
        let d = tmp();
        touch(&d, "a.epub");
        touch(&d, "01.mp3");
        touch(&d, "02.mp3");
        let r = discover(&d, false, &book);
        assert_eq!(rel(&d, &r), ["book a.epub"]);
        assert_eq!(r.loose_audio, vec![(d.clone(), 2)]);
    }

    #[test]
    fn hidden_entries_links_and_an_empty_folder_are_skipped() {
        let d = tmp();
        touch(&d, ".hidden/01.mp3");
        touch(&d, ".a.epub");
        assert!(discover(&d, true, &book).items.is_empty());
        #[cfg(unix)]
        {
            let t = tmp();
            touch(&t, "real/01.mp3");
            std::os::unix::fs::symlink(t.join("real"), d.join("link")).unwrap();
            assert!(discover(&d, true, &book).items.is_empty());
        }
        assert!(discover(&d.join("missing"), true, &book).items.is_empty());
    }

    #[test]
    fn very_deep_folders_are_not_followed_forever() {
        let d = tmp();
        let deep = (0..12)
            .map(|i| format!("d{i}"))
            .collect::<Vec<_>>()
            .join("/");
        touch(&d, &format!("{deep}/a.epub"));
        touch(&d, "top.epub");
        assert_eq!(rel(&d, &discover(&d, true, &book)), ["book top.epub"]);
    }
}

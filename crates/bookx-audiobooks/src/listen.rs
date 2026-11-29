//! The saved place of a listener (position, speed, finished, bookmarks) lives **only** in the
//! catalogue's listening tables ([`ListenStore`]). The per-book JSON state files of older versions
//! are read once by [`import_json_states`] and renamed to `<name>.state.json.migrated` (nothing is
//! deleted; the files can be removed by hand).
//!
//! Rules:
//! * a write whose position, speed and finished flag equal what the store has keeps the stored
//!   `updated_ms` (a read or an identical write never bumps it: two devices cannot ping-pong);
//! * nothing here removes a position; only bookmarks the state no longer lists are removed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use bookx_audio::state::{Bookmark, State};
use bookx_core::contracts::{ListenBookmark, ListenState, ListenStore};
use bookx_core::library::Library;

use crate::catalogue::audio_path;
use crate::import::state_file;

/// The listener at this computer.
pub const USER: &str = "";

/// The end of the name a state file gets when it has been imported.
pub const MIGRATED_SUFFIX: &str = ".migrated";

/// Nothing saved: no position, no change time, no bookmark.
pub fn is_blank(s: &State) -> bool {
    s.updated == 0 && s.position_ms == 0 && s.bookmarks.is_empty() && !s.finished
}

fn same_place(a: &State, b: &ListenState) -> bool {
    a.position_ms == b.position_ms && a.speed == b.speed && a.finished == b.finished
}

/// A state as store rows.
pub fn to_rows(s: &State) -> (ListenState, Vec<ListenBookmark>) {
    (
        ListenState {
            position_ms: s.position_ms,
            speed: s.speed,
            finished: s.finished,
            updated_ms: s.updated.saturating_mul(1000),
            device: String::new(),
        },
        s.bookmarks
            .iter()
            .map(|b| ListenBookmark {
                id: b.id.clone(),
                position_ms: b.position_ms,
                note: b.note.clone(),
                created_ms: b.created.saturating_mul(1000),
            })
            .collect(),
    )
}

/// Store rows as the state the player works with.
pub fn from_rows(s: &ListenState, bookmarks: &[ListenBookmark]) -> State {
    State {
        position_ms: s.position_ms,
        speed: bookx_audio::stretch::clamp_speed(s.speed),
        bookmarks: bookmarks
            .iter()
            .map(|b| Bookmark {
                id: b.id.clone(),
                position_ms: b.position_ms,
                note: b.note.clone(),
                created: b.created_ms / 1000,
            })
            .collect(),
        updated: s.updated_ms / 1000,
        finished: s.finished,
    }
}

/// The saved state of `book` for the listener at this computer; the default when there is none.
pub fn load_state(store: &dyn ListenStore, book: u64) -> State {
    match store.state(USER, book) {
        Some(row) => from_rows(&row, &store.bookmarks(USER, book)),
        None => State::default(),
    }
}

/// Writes `state` as the place of the listener at this computer in `book`. An unchanged place keeps
/// its `updated_ms`. Bookmarks the store has and `state` has not are removed.
pub fn save_state(store: &dyn ListenStore, book: u64, state: &State) -> Result<()> {
    let (mut row, bookmarks) = to_rows(state);
    if let Some(old) = store.state(USER, book) {
        if same_place(state, &old) {
            row.updated_ms = old.updated_ms;
            row.device = old.device;
        }
    }
    store.put_state(USER, book, &row)?;
    for old in store.bookmarks(USER, book) {
        if !bookmarks.iter().any(|b| b.id == old.id) {
            store.remove_bookmark(USER, book, &old.id)?;
        }
    }
    for b in &bookmarks {
        store.put_bookmark(USER, book, b)?;
    }
    Ok(())
}

/// The audiobooks of the library: the book and where its audio is.
pub fn audio_sources(lib: &Library) -> Vec<(u64, PathBuf)> {
    lib.books
        .iter()
        .filter_map(|b| audio_path(&lib.root, b).map(|p| (b.id, p)))
        .collect()
}

/// The result of [`import_json_states`].
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// Books whose place was written into the tables.
    pub imported: usize,
    /// State files renamed (imported now, or already imported by an earlier run that did not get to rename).
    pub renamed: usize,
    /// Files that could not be read (damaged, too big): left where they are.
    pub unreadable: Vec<PathBuf>,
    /// Files that could not be renamed or books that could not be written: tried again next time.
    pub failed: Vec<PathBuf>,
    /// `.state.json` files in the folder that no book of the library claims: left where they are.
    pub orphans: Vec<PathBuf>,
}

/// Where `file` goes when it has been imported: `<file>.migrated`, or `.migrated.2`, `.3`… when that name
/// is taken (a file is never overwritten).
fn migrated_name(file: &Path) -> Option<PathBuf> {
    let base = file.as_os_str().to_string_lossy().into_owned();
    let first = PathBuf::from(format!("{base}{MIGRATED_SUFFIX}"));
    if !first.exists() {
        return Some(first);
    }
    (2..100)
        .map(|n| PathBuf::from(format!("{base}{MIGRATED_SUFFIX}.{n}")))
        .find(|p| !p.exists())
}

/// Imports the state file of one source into every book of `ids` that has no row yet. Returns whether
/// the file may be renamed now. Never overwrites a row.
fn import_file(
    store: &dyn ListenStore,
    ids: &[u64],
    file: &Path,
    report: &mut ImportReport,
) -> bool {
    let missing: Vec<u64> = ids
        .iter()
        .copied()
        .filter(|id| store.state(USER, *id).is_none())
        .collect();
    if missing.is_empty() {
        return true;
    }
    let state = match State::load_strict(file) {
        Ok(s) => s,
        Err(_) => {
            report.unreadable.push(file.to_path_buf());
            return false;
        }
    };
    if is_blank(&state) {
        return true;
    }
    let mut all = true;
    for id in missing {
        match save_state(store, id, &state) {
            Ok(()) => report.imported += 1,
            Err(_) => {
                report.failed.push(file.to_path_buf());
                all = false;
            }
        }
    }
    all
}

/// At start-up: every `<key>.state.json` of an audiobook of `books` that has no row in the tables is
/// written into them, and the file is then renamed to `<key>.state.json.migrated` (import first,
/// rename after, so a crash in between only means the rename is done on the next start). A row that
/// exists is never overwritten. Files that are damaged, or that no book claims, are left alone and
/// listed in the report. Safe to run on every start.
pub fn import_json_states(
    store: &dyn ListenStore,
    books: &[(u64, PathBuf)],
    data: &Path,
) -> ImportReport {
    let mut report = ImportReport::default();
    let mut by_file: BTreeMap<PathBuf, Vec<u64>> = BTreeMap::new();
    for (id, source) in books {
        by_file
            .entry(state_file(data, source))
            .or_default()
            .push(*id);
    }
    for (file, ids) in &by_file {
        if !file.is_file() {
            continue;
        }
        if import_file(store, ids, file, &mut report) {
            match migrated_name(file).map(|to| std::fs::rename(file, to)) {
                Some(Ok(())) => report.renamed += 1,
                _ => report.failed.push(file.clone()),
            }
        }
    }
    report.orphans = orphans(data, by_file.keys());
    report
}

/// `.state.json` files in `data` that are not in `claimed`.
fn orphans<'a>(data: &Path, claimed: impl Iterator<Item = &'a PathBuf>) -> Vec<PathBuf> {
    let claimed: Vec<&PathBuf> = claimed.collect();
    let Ok(rd) = std::fs::read_dir(data) else {
        return Vec::new();
    };
    let mut v: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".state.json"))
                && !claimed.contains(&p)
        })
        .collect();
    v.sort();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_store::SqliteStore;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-listen-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn state(pos: u64, at: i64) -> State {
        State {
            position_ms: pos,
            speed: 1.5,
            bookmarks: vec![Bookmark {
                id: "b1".into(),
                position_ms: 5,
                note: "n".into(),
                created: 7,
            }],
            updated: at,
            finished: false,
        }
    }

    #[test]
    fn the_rows_and_the_state_convert_both_ways() {
        let s = state(1234, 100);
        let (row, bms) = to_rows(&s);
        assert_eq!((row.updated_ms, row.position_ms), (100_000, 1234));
        assert_eq!(bms[0].created_ms, 7000);
        assert_eq!(from_rows(&row, &bms), s);
        let mut wild = row.clone();
        wild.speed = 40.0;
        assert!(from_rows(&wild, &bms).speed <= 3.0);
        assert!(is_blank(&State::default()));
        assert!(!is_blank(&s));
    }

    #[test]
    fn a_write_is_read_back_and_bookmarks_follow_the_state() {
        let store = SqliteStore::open_in_memory().unwrap();
        assert_eq!(load_state(&store, 3), State::default());
        save_state(&store, 3, &state(1000, 10)).unwrap();
        assert_eq!(load_state(&store, 3), state(1000, 10));
        let mut next = state(2000, 20);
        next.bookmarks.clear();
        save_state(&store, 3, &next).unwrap();
        assert!(store.bookmarks(USER, 3).is_empty());
        assert_eq!(store.state(USER, 3).unwrap().position_ms, 2000);
    }

    #[test]
    fn an_identical_place_does_not_bump_the_change_time() {
        let store = SqliteStore::open_in_memory().unwrap();
        save_state(&store, 1, &state(1000, 10)).unwrap();
        save_state(&store, 1, &state(1000, 99)).unwrap();
        assert_eq!(store.state(USER, 1).unwrap().updated_ms, 10_000);
        save_state(&store, 1, &state(1001, 99)).unwrap();
        assert_eq!(store.state(USER, 1).unwrap().updated_ms, 99_000);
    }

    /// Books 1..=n with sources `data/bookN`, each with a state file.
    fn library_with_files(n: u64) -> (PathBuf, Vec<(u64, PathBuf)>) {
        let data = tmp();
        let books: Vec<(u64, PathBuf)> = (1..=n)
            .map(|i| (i, data.join(format!("book{i}"))))
            .collect();
        for (i, p) in &books {
            state(i * 1000, 100 + *i as i64)
                .save(&state_file(&data, p))
                .unwrap();
        }
        (data, books)
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn the_import_writes_the_rows_then_renames_the_files_and_a_second_run_does_nothing() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (data, books) = library_with_files(3);
        let before: Vec<Vec<u8>> = books
            .iter()
            .map(|(_, p)| std::fs::read(state_file(&data, p)).unwrap())
            .collect();
        let r = import_json_states(&store, &books, &data);
        assert_eq!((r.imported, r.renamed), (3, 3));
        assert!(r.unreadable.is_empty() && r.failed.is_empty() && r.orphans.is_empty());
        assert_eq!(store.state(USER, 2).unwrap().position_ms, 2000);
        assert_eq!(store.bookmarks(USER, 1).len(), 1);
        for ((_, p), bytes) in books.iter().zip(&before) {
            let f = state_file(&data, p);
            assert!(!f.exists());
            let m = PathBuf::from(format!("{}{MIGRATED_SUFFIX}", f.display()));
            assert_eq!(
                &std::fs::read(m).unwrap(),
                bytes,
                "the content is kept as it was"
            );
        }
        assert!(names(&data).iter().all(|n| n.ends_with(".migrated")));
        let again = import_json_states(&store, &books, &data);
        assert_eq!(again, ImportReport::default());
    }

    #[test]
    fn a_crash_between_the_import_and_the_rename_is_finished_by_the_next_run() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (data, books) = library_with_files(1);
        // the rows were written, the process died before the rename
        let file = state_file(&data, &books[0].1);
        save_state(&store, 1, &State::load(&file)).unwrap();
        assert!(file.exists());
        let r = import_json_states(&store, &books, &data);
        assert_eq!((r.imported, r.renamed), (0, 1));
        assert!(!file.exists());
        assert_eq!(store.state(USER, 1).unwrap().position_ms, 1000);
    }

    #[test]
    fn an_existing_row_is_never_overwritten() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (data, books) = library_with_files(1);
        save_state(&store, 1, &state(99_000, 5000)).unwrap();
        let r = import_json_states(&store, &books, &data);
        assert_eq!((r.imported, r.renamed), (0, 1));
        assert_eq!(store.state(USER, 1).unwrap().position_ms, 99_000);
    }

    #[test]
    fn a_damaged_file_a_blank_file_and_an_unclaimed_file_are_handled_without_loss() {
        let store = SqliteStore::open_in_memory().unwrap();
        let data = tmp();
        let books: Vec<(u64, PathBuf)> = (1..=3).map(|i| (i, data.join(format!("b{i}")))).collect();
        std::fs::write(state_file(&data, &books[0].1), b"{broken").unwrap();
        State::default()
            .save(&state_file(&data, &books[1].1))
            .unwrap();
        // book 3 has no file; this one belongs to no book
        let stray = state_file(&data, &data.join("gone"));
        state(5, 5).save(&stray).unwrap();
        let r = import_json_states(&store, &books, &data);
        assert_eq!(r.unreadable, vec![state_file(&data, &books[0].1)]);
        assert!(
            state_file(&data, &books[0].1).exists(),
            "a damaged file stays"
        );
        assert_eq!(
            r.renamed, 1,
            "the blank one is renamed, there is nothing to import"
        );
        assert!(store.all_states(USER).is_empty());
        assert_eq!(r.orphans, vec![stray.clone()]);
        assert!(stray.exists(), "a file no book claims is left alone");
    }

    #[test]
    fn a_taken_migrated_name_is_not_overwritten_and_a_failed_rename_is_reported() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (data, books) = library_with_files(1);
        let f = state_file(&data, &books[0].1);
        let taken = PathBuf::from(format!("{}{MIGRATED_SUFFIX}", f.display()));
        std::fs::write(&taken, b"older").unwrap();
        let r = import_json_states(&store, &books, &data);
        assert_eq!(r.renamed, 1);
        assert_eq!(std::fs::read(&taken).unwrap(), b"older");
        assert!(PathBuf::from(format!("{}{MIGRATED_SUFFIX}.2", f.display())).exists());
        // every name taken: the file stays, the report says so, nothing is lost
        let (data, books) = library_with_files(1);
        let f = state_file(&data, &books[0].1);
        std::fs::write(format!("{}{MIGRATED_SUFFIX}", f.display()), b"x").unwrap();
        for n in 2..100 {
            std::fs::write(format!("{}{MIGRATED_SUFFIX}.{n}", f.display()), b"x").unwrap();
        }
        let store = SqliteStore::open_in_memory().unwrap();
        let r = import_json_states(&store, &books, &data);
        assert_eq!(
            (r.imported, r.renamed, r.failed.clone()),
            (1, 0, vec![f.clone()])
        );
        assert!(f.exists());
    }

    #[test]
    fn two_books_with_the_same_audio_share_one_file_and_both_get_the_place() {
        let store = SqliteStore::open_in_memory().unwrap();
        let data = tmp();
        let src = data.join("shared");
        state(4000, 50).save(&state_file(&data, &src)).unwrap();
        let books = vec![(1, src.clone()), (2, src)];
        let r = import_json_states(&store, &books, &data);
        assert_eq!((r.imported, r.renamed), (2, 1));
        assert_eq!(store.state(USER, 1).unwrap().position_ms, 4000);
        assert_eq!(store.state(USER, 2).unwrap().position_ms, 4000);
    }

    #[test]
    fn a_failing_store_keeps_the_file_for_the_next_start() {
        struct Broken;
        impl ListenStore for Broken {
            fn state(&self, _: &str, _: u64) -> Option<ListenState> {
                None
            }
            fn put_state(&self, _: &str, _: u64, _: &ListenState) -> Result<()> {
                anyhow::bail!("disk full")
            }
            fn all_states(&self, _: &str) -> Vec<(u64, ListenState)> {
                Vec::new()
            }
            fn bookmarks(&self, _: &str, _: u64) -> Vec<ListenBookmark> {
                Vec::new()
            }
            fn put_bookmark(&self, _: &str, _: u64, _: &ListenBookmark) -> Result<()> {
                Ok(())
            }
            fn remove_bookmark(&self, _: &str, _: u64, _: &str) -> Result<bool> {
                Ok(false)
            }
            fn put_session(&self, _: &str, _: &bookx_core::contracts::ListenSession) -> Result<()> {
                Ok(())
            }
            fn session(&self, _: &str, _: &str) -> Option<bookx_core::contracts::ListenSession> {
                None
            }
        }
        let (data, books) = library_with_files(1);
        let r = import_json_states(&Broken, &books, &data);
        assert_eq!((r.imported, r.renamed, r.failed.len()), (0, 0, 1));
        assert!(state_file(&data, &books[0].1).exists());
    }

    #[test]
    fn the_audiobooks_of_a_library_are_listed_with_their_audio() {
        let root = tmp().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        let mut lib = Library::in_memory(&root).unwrap();
        assert!(audio_sources(&lib).is_empty());
        let dir = tmp().join("A Tale");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("01.wav"),
            bookx_audio::testgen::wav_silence(8000, 1000),
        )
        .unwrap();
        let id = crate::import_now(&mut lib, &dir, &tmp()).unwrap();
        let list = audio_sources(&lib);
        assert_eq!((list.len(), list[0].0), (1, id));
    }

    #[test]
    fn continuing_in_the_audiobook_writes_the_store() {
        let store = SqliteStore::open_in_memory().unwrap();
        let root = tmp().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        let mut l = Library::in_memory(&root).unwrap();
        let data = tmp();
        let dir = tmp().join("A Tale");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 1..=2 {
            std::fs::write(
                dir.join(format!("0{i}.wav")),
                bookx_audio::testgen::wav_silence(8000, 10_000),
            )
            .unwrap();
        }
        let id = crate::import_now(&mut l, &dir, &data).unwrap();
        l.set_progress(
            id,
            bookx_core::library::ReadPos {
                spine: 0,
                frac: 0.5,
            },
            0.1,
        );
        let ms = crate::continue_in_audiobook(&l, id, &data, &store).unwrap();
        assert_eq!(store.state(USER, id).unwrap().position_ms, ms);
        let back = crate::continue_reading(&mut l, id, &data, &store).unwrap();
        assert_eq!(l.get(id).unwrap().position, Some(back));
        assert!(
            names(&data).iter().all(|n| !n.ends_with(".state.json")),
            "no state file is written any more"
        );
    }
}

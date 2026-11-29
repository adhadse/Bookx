//! The saved place of a listener (position, speed, finished, bookmarks) in the catalogue's listening
//! tables ([`ListenStore`]) next to the old per-book JSON state file, which is still written for one
//! release so a downgrade finds its files.
//!
//! Rules:
//! * the store is read first; the JSON file wins only when it is newer **and** says something else
//!   (a downgraded Bookx listened in between), and is then copied into the store;
//! * a write whose position, speed and finished flag equal what the store has keeps the stored
//!   `updated_ms` (a read or an identical write never bumps it: two devices cannot ping-pong);
//! * nothing here removes a position; only bookmarks the state no longer lists are removed.

use std::path::{Path, PathBuf};

use anyhow::Result;
use bookx_audio::state::{Bookmark, State};
use bookx_core::contracts::{ListenBookmark, ListenState, ListenStore};
use bookx_core::library::Library;

use crate::catalogue::audio_path;
use crate::import::state_file;

/// The listener at this computer.
pub const USER: &str = "";

/// Nothing saved: no position, no change time, no bookmark.
pub fn is_blank(s: &State) -> bool {
    s.updated == 0 && s.position_ms == 0 && s.bookmarks.is_empty() && !s.finished
}

fn same_place(a: &State, b: &ListenState) -> bool {
    a.position_ms == b.position_ms && a.speed == b.speed && a.finished == b.finished
}

/// The state file's data as store rows.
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

/// Store rows as the state the player uses.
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

/// Writes `state` as the place of the desktop listener in `book`. An unchanged place keeps its
/// `updated_ms`. Bookmarks the store has and `state` has not are removed.
pub fn write_state(store: &dyn ListenStore, book: u64, state: &State) -> Result<()> {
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

/// What [`reconcile`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The file said nothing and the store had nothing.
    Nothing,
    /// The store had nothing: the file was copied in.
    Imported,
    /// The file was newer and different (a downgraded Bookx listened): copied in.
    FileNewer,
    /// The store was used as it is.
    StoreKept,
}

/// The saved state of `book` from the store and the JSON file `json` (already loaded), and the store
/// brought up to date with it.
pub fn reconcile(store: &dyn ListenStore, book: u64, json: &State) -> (State, Outcome) {
    let Some(row) = store.state(USER, book) else {
        if is_blank(json) {
            return (State::default(), Outcome::Nothing);
        }
        let _ = write_state(store, book, json);
        return (json.clone(), Outcome::Imported);
    };
    let from_store = from_rows(&row, &store.bookmarks(USER, book));
    if !is_blank(json)
        && json.updated.saturating_mul(1000) > row.updated_ms
        && !same_place(json, &row)
    {
        let _ = write_state(store, book, json);
        return (json.clone(), Outcome::FileNewer);
    }
    (from_store, Outcome::StoreKept)
}

/// The saved state of `book` whose audio is `source`: the store plus the file (see [`reconcile`]); with
/// no store, the file.
pub fn load_state(store: Option<(&dyn ListenStore, u64)>, data: &Path, source: &Path) -> State {
    let json = State::load(&state_file(data, source));
    match store {
        Some((s, book)) => reconcile(s, book, &json).0,
        None => json,
    }
}

/// Saves `state` to the file (what an older Bookx reads) and to the store.
pub fn save_state(
    store: Option<(&dyn ListenStore, u64)>,
    data: &Path,
    source: &Path,
    state: &State,
) -> Result<()> {
    let file = state.save(&state_file(data, source));
    if let Some((s, book)) = store {
        write_state(s, book, state)?;
    }
    file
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
    pub imported: usize,
    pub file_newer: usize,
    pub kept: usize,
    pub nothing: usize,
}

/// At start-up: every state file of an audiobook of `books` is brought into the store (copied, never
/// moved or changed). Safe to run on every start: a store that is as new is left alone.
pub fn import_json_states(
    store: &dyn ListenStore,
    books: &[(u64, PathBuf)],
    data: &Path,
) -> ImportReport {
    let mut r = ImportReport::default();
    for (id, source) in books {
        let json = State::load(&state_file(data, source));
        match reconcile(store, *id, &json).1 {
            Outcome::Nothing => r.nothing += 1,
            Outcome::Imported => r.imported += 1,
            Outcome::FileNewer => r.file_newer += 1,
            Outcome::StoreKept => r.kept += 1,
        }
    }
    r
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
        // a stored speed outside the player's range is brought back into it
        let mut wild = row.clone();
        wild.speed = 40.0;
        assert!(from_rows(&wild, &bms).speed <= 3.0);
        assert!(is_blank(&State::default()));
        assert!(!is_blank(&s));
    }

    #[test]
    fn a_write_is_read_back_and_bookmarks_follow_the_state() {
        let store = SqliteStore::open_in_memory().unwrap();
        write_state(&store, 3, &state(1000, 10)).unwrap();
        let (back, out) = reconcile(&store, 3, &State::default());
        assert_eq!(out, Outcome::StoreKept);
        assert_eq!(back, state(1000, 10));
        let mut next = state(2000, 20);
        next.bookmarks.clear();
        write_state(&store, 3, &next).unwrap();
        assert!(
            store.bookmarks(USER, 3).is_empty(),
            "a removed bookmark is removed"
        );
        assert_eq!(store.state(USER, 3).unwrap().position_ms, 2000);
    }

    #[test]
    fn an_identical_place_does_not_bump_the_change_time() {
        let store = SqliteStore::open_in_memory().unwrap();
        write_state(&store, 1, &state(1000, 10)).unwrap();
        write_state(&store, 1, &state(1000, 99)).unwrap();
        assert_eq!(store.state(USER, 1).unwrap().updated_ms, 10_000);
        write_state(&store, 1, &state(1001, 99)).unwrap();
        assert_eq!(store.state(USER, 1).unwrap().updated_ms, 99_000);
    }

    #[test]
    fn the_file_wins_only_when_it_is_newer_and_different() {
        let store = SqliteStore::open_in_memory().unwrap();
        assert_eq!(reconcile(&store, 1, &State::default()).1, Outcome::Nothing);
        assert!(store.state(USER, 1).is_none());
        assert_eq!(reconcile(&store, 1, &state(1000, 10)).1, Outcome::Imported);
        // the same file again, an older file, a newer file with the same place: the store stays
        assert_eq!(reconcile(&store, 1, &state(1000, 10)).1, Outcome::StoreKept);
        assert_eq!(reconcile(&store, 1, &state(5, 5)).1, Outcome::StoreKept);
        assert_eq!(reconcile(&store, 1, &state(1000, 50)).1, Outcome::StoreKept);
        assert_eq!(store.state(USER, 1).unwrap().updated_ms, 10_000);
        // a downgraded Bookx listened on: newer and different, copied into the store
        let (got, out) = reconcile(&store, 1, &state(7000, 60));
        assert_eq!((out, got.position_ms), (Outcome::FileNewer, 7000));
        assert_eq!(store.state(USER, 1).unwrap().position_ms, 7000);
    }

    #[test]
    fn saving_writes_the_file_and_the_store_and_they_agree() {
        let store = SqliteStore::open_in_memory().unwrap();
        let data = tmp();
        let src = data.join("book");
        let s = state(4242, 1_700_000_000);
        save_state(Some((&store, 9)), &data, &src, &s).unwrap();
        let file = State::load(&state_file(&data, &src));
        assert_eq!(file, s);
        assert_eq!(load_state(Some((&store, 9)), &data, &src), file);
        let (row, bms) = (store.state(USER, 9).unwrap(), store.bookmarks(USER, 9));
        assert_eq!(
            from_rows(&row, &bms),
            file,
            "the table and the file say the same"
        );
        // without a store only the file is used
        let other = data.join("other");
        save_state(None, &data, &other, &s).unwrap();
        assert_eq!(load_state(None, &data, &other), s);
    }

    #[test]
    fn the_start_up_import_copies_the_files_and_leaves_them_alone() {
        let store = SqliteStore::open_in_memory().unwrap();
        let data = tmp();
        let books: Vec<(u64, PathBuf)> = (1..=4)
            .map(|i| (i, data.join(format!("book{i}"))))
            .collect();
        // book 1 and 2 have files, 3 has none, 4 has a blank file
        let mut bytes = Vec::new();
        for (i, p) in books.iter().take(2) {
            let s = state(i * 1000, 100 + *i as i64);
            s.save(&state_file(&data, p)).unwrap();
            bytes.push(std::fs::read(state_file(&data, p)).unwrap());
        }
        State::default()
            .save(&state_file(&data, &books[3].1))
            .unwrap();
        let r = import_json_states(&store, &books, &data);
        assert_eq!(
            r,
            ImportReport {
                imported: 2,
                file_newer: 0,
                kept: 0,
                nothing: 2
            }
        );
        assert_eq!(store.state(USER, 2).unwrap().position_ms, 2000);
        assert_eq!(store.bookmarks(USER, 1).len(), 1);
        assert!(store.state(USER, 3).is_none() && store.state(USER, 4).is_none());
        for ((i, p), b) in books.iter().zip(&bytes) {
            assert_eq!(&std::fs::read(state_file(&data, p)).unwrap(), b, "book {i}");
        }
        // a second run changes nothing
        let again = import_json_states(&store, &books, &data);
        assert_eq!(
            again,
            ImportReport {
                imported: 0,
                file_newer: 0,
                kept: 2,
                nothing: 2
            }
        );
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
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, id);
    }

    #[test]
    fn continuing_in_the_audiobook_writes_the_store_too() {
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
        let ms = crate::continue_in_audiobook(&l, id, &data, Some(&store)).unwrap();
        assert_eq!(store.state(USER, id).unwrap().position_ms, ms);
        let back = crate::continue_reading(&mut l, id, &data, Some(&store)).unwrap();
        assert_eq!(l.get(id).unwrap().position, Some(back));
    }
}

//! The audiobooks of a library as plain data: what `bookx-cli audiobooks` prints and what a server
//! will list. Reads only: nothing here writes to the library, the store or the state files.

use std::path::{Path, PathBuf};

use bookx_core::contracts::{ListenBookmark, ListenState, ListenStore};
use bookx_core::library::Library;

use crate::catalogue::{audio_path, is_own};
use crate::import::load;

/// One audiobook of the catalogue.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub title: String,
    pub authors: Vec<String>,
    pub narrator: String,
    pub series: String,
    /// Made by an import (not an e-book that has an audiobook linked to it).
    pub own: bool,
    /// Where the audio is.
    pub source: PathBuf,
    /// The audio could be read (it is there and has parts).
    pub available: bool,
    pub duration_ms: Option<u64>,
    pub parts: usize,
    pub chapters: usize,
    /// Where the listener stopped (the listener `user`), if they ever listened.
    pub state: Option<ListenState>,
    /// 0..=1, a finished book is 1; `None` when the length is not known.
    pub progress: Option<f64>,
    /// The title of the chapter at the saved position.
    pub chapter: Option<String>,
}

/// The audiobooks of `lib` (ordered by id) with the place of `user`. `data` is the folder of the
/// scan cache. A book whose audio is gone is listed as not available.
pub fn entries(lib: &Library, store: &dyn ListenStore, data: &Path, user: &str) -> Vec<Entry> {
    lib.books
        .iter()
        .filter_map(|b| {
            let source = audio_path(&lib.root, b)?;
            let state = store.state(user, b.id);
            let loaded = if source.exists() {
                load(&lib.root, b, data).ok()
            } else {
                None
            };
            let (duration_ms, parts, chapters, progress, chapter) = match &loaded {
                Some(l) => {
                    let pos = state.as_ref().map_or(0, |s| s.position_ms);
                    let progress = match &state {
                        Some(s) if s.finished => 1.0,
                        _ => l.book.progress(pos),
                    };
                    (
                        Some(l.book.total_ms),
                        l.book.parts.len(),
                        l.book.chapters.len(),
                        Some(progress),
                        l.book.chapter_at(pos).map(|c| c.title.clone()),
                    )
                }
                None => (None, 0, 0, None, None),
            };
            Some(Entry {
                id: b.id,
                title: b.meta.title.clone(),
                authors: b.meta.authors.clone(),
                narrator: loaded
                    .as_ref()
                    .map(|l| l.book.narrator.clone())
                    .unwrap_or_default(),
                series: b.meta.series.clone(),
                own: is_own(b),
                source,
                available: loaded.is_some(),
                duration_ms,
                parts,
                chapters,
                state,
                progress,
                chapter,
            })
        })
        .collect()
}

/// The bookmarks of `user` in one book.
pub fn bookmarks(store: &dyn ListenStore, user: &str, id: u64) -> Vec<ListenBookmark> {
    store.bookmarks(user, id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_audio::testgen::wav_silence;
    use bookx_store::SqliteStore;

    fn setup() -> (Library, PathBuf, u64) {
        let base = std::env::temp_dir().join(format!("bookx-listing-{}", uuid::Uuid::new_v4()));
        let root = base.join("lib");
        std::fs::create_dir_all(&root).unwrap();
        let mut lib = Library::in_memory(&root).unwrap();
        let dir = base.join("A Tale");
        std::fs::create_dir_all(&dir).unwrap();
        for i in 1..=2 {
            std::fs::write(dir.join(format!("0{i}.wav")), wav_silence(8000, 10_000)).unwrap();
        }
        let data = base.join("data");
        let id = crate::import_now(&mut lib, &dir, &data).unwrap();
        (lib, data, id)
    }

    fn state(pos: u64, finished: bool) -> ListenState {
        ListenState {
            position_ms: pos,
            speed: 1.25,
            finished,
            updated_ms: 5,
            device: String::new(),
        }
    }

    #[test]
    fn an_audiobook_is_listed_with_its_length_and_the_place_of_the_listener() {
        let (lib, data, id) = setup();
        let store = SqliteStore::open_in_memory().unwrap();
        let e = &entries(&lib, &store, &data, "")[0];
        assert_eq!((e.id, e.title.as_str()), (id, "A Tale"));
        assert!(e.own && e.available);
        assert_eq!((e.duration_ms, e.parts, e.chapters), (Some(20_000), 2, 2));
        assert!(e.state.is_none());
        assert_eq!(e.progress, Some(0.0));

        store.put_state("", id, &state(15_000, false)).unwrap();
        store.put_state("other", id, &state(1_000, false)).unwrap();
        let e = &entries(&lib, &store, &data, "")[0];
        assert_eq!(e.progress, Some(0.75));
        assert_eq!(e.chapter.as_deref(), Some("02"));
        assert_eq!(
            entries(&lib, &store, &data, "other")[0].progress,
            Some(0.05)
        );
        assert!(entries(&lib, &store, &data, "nobody")[0].state.is_none());
    }

    #[test]
    fn a_finished_book_is_whole_and_missing_audio_is_not_available() {
        let (lib, data, id) = setup();
        let store = SqliteStore::open_in_memory().unwrap();
        store.put_state("", id, &state(0, true)).unwrap();
        assert_eq!(entries(&lib, &store, &data, "")[0].progress, Some(1.0));
        let src = entries(&lib, &store, &data, "")[0].source.clone();
        std::fs::remove_dir_all(&src).unwrap();
        let e = &entries(&lib, &store, &data, "")[0];
        assert!(!e.available);
        assert_eq!(
            (e.duration_ms, e.progress, e.chapter.clone()),
            (None, None, None)
        );
        assert!(e.state.is_some(), "the saved place is still reported");
    }

    #[test]
    fn books_without_audio_are_not_listed_and_bookmarks_are_read() {
        let (mut lib, data, id) = setup();
        let p = lib.root.parent().unwrap().join("x.md");
        std::fs::write(&p, "---\ntitle: \"Plain\"\n---\n# One\n\nText.\n").unwrap();
        lib.add_path(&p, false).unwrap();
        assert_eq!(lib.books.len(), 2);
        let store = SqliteStore::open_in_memory().unwrap();
        assert_eq!(entries(&lib, &store, &data, "").len(), 1);
        store
            .put_bookmark(
                "",
                id,
                &ListenBookmark {
                    id: "b".into(),
                    position_ms: 1,
                    note: "n".into(),
                    created_ms: 1,
                },
            )
            .unwrap();
        assert_eq!(bookmarks(&store, "", id).len(), 1);
    }
}

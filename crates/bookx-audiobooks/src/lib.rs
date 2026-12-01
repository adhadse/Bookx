#![forbid(unsafe_code)]
//! Audiobooks in the catalogue (roadmap PP-G-25, Audiobookshelf work phase 0). GTK-free: the
//! app and `bookx-cli` share it.
//!
//! * [`abs_model`]: the audiobooks as plain data for the Audiobookshelf-compatible server
//! * [`catalogue`]: what makes a book an audiobook, its metadata, the stable key of a source
//! * [`discover`]: which paths of a folder are books and which are audiobooks
//! * [`import`]: a folder, zip or file into the library, and loading it for playback
//! * [`link`]: the place in the audio and the place in the e-book of the same title
//! * [`listing`]: the audiobooks of a library as plain data (`bookx-cli audiobooks`, the server)
//! * [`listen`]: the saved place in the catalogue's listening tables, next to the old JSON file
//! * [`progress`]: what the catalogue shows after the listener moved
//!
//! The playing session (`Listening`) and the player page stay in the app.

pub mod abs_model;
pub mod catalogue;
pub mod discover;
pub mod import;
pub mod link;
pub mod listen;
pub mod listing;
pub mod progress;
pub mod stats;

pub use catalogue::{
    MARKER, audio_path, is_audio_source, is_audiobook, is_own, key_of, metadata_of,
};
pub use import::{
    Loaded, after_import, import_now, import_with, load, load_book_at, prepare, state_file,
    unplayable_parts,
};
pub use link::{
    audio_to_ebook, continue_in_audiobook, continue_reading, ebook_to_audio_ms, text_chapters,
};
pub use progress::Progress;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::cache_file;
    use crate::{
        after_import, continue_in_audiobook, continue_reading, load, load_book_at, prepare,
    };
    use bookx_audio::testgen::*;
    use bookx_core::formats::{AUDIOBOOK, Resource};
    use bookx_core::library::{Library, ReadPos};
    use bookx_core::opf::Metadata;
    use chrono::Utc;
    use std::path::{Path, PathBuf};

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-audiobook-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn folder(secs: &[u64]) -> PathBuf {
        let d = tmp().join("My Audio Tale");
        std::fs::create_dir_all(&d).unwrap();
        for (i, s) in secs.iter().enumerate() {
            std::fs::write(
                d.join(format!("{:02} - Part {}.wav", i + 1, i + 1)),
                wav_silence(8000, s * 1000),
            )
            .unwrap();
        }
        d
    }

    fn lib() -> (Library, PathBuf) {
        let root = tmp().join("lib");
        std::fs::create_dir_all(&root).unwrap();
        (Library::in_memory(&root).unwrap(), root)
    }

    #[test]
    fn a_folder_becomes_a_catalogue_entry_with_audio_and_a_format() {
        let (mut l, _) = lib();
        let data = tmp();
        let src = folder(&[2, 3]);
        let p = prepare(&src, &data).unwrap();
        assert_eq!(p.meta.title, "My Audio Tale");
        assert_eq!(p.meta.tags, vec!["Audiobook"]);
        assert!(p.bytes.len() > 100);
        let source = p.source_file.clone().unwrap();
        let id = match l.commit_import(p, false).unwrap() {
            bookx_core::library::AddOutcome::Added(id) => id,
            _ => panic!("duplicate"),
        };
        after_import(&mut l, id, &source, &data).unwrap();
        let b = l.get(id).unwrap();
        assert!(is_audiobook(b) && is_own(b));
        assert!(b.all_formats().iter().any(|f| f.format == "wav"));
        assert!(bookx_core::query::Query::parse("format:wav").matches(b));
        assert!(bookx_core::query::Query::parse("audiobook:yes").matches(b));
        // the generated page opens as a book (everything that expects an EPUB keeps working)
        assert!(l.open_book(id).is_ok());
        let loaded = load(&l.root, b, &data).unwrap();
        assert_eq!(loaded.book.total_ms, 5000);
        assert_eq!(loaded.book.chapters.len(), 2);
    }

    #[test]
    fn the_reading_place_and_the_listening_place_follow_each_other() {
        let (mut l, _) = lib();
        let data = tmp();
        let src = folder(&[10, 30]);
        let p = prepare(&src, &data).unwrap();
        let source = p.source_file.clone().unwrap();
        let aid = match l.commit_import(p, false).unwrap() {
            bookx_core::library::AddOutcome::Added(id) => id,
            _ => panic!("duplicate"),
        };
        after_import(&mut l, aid, &source, &data).unwrap();
        let loaded = load(&l.root, l.get(aid).unwrap(), &data).unwrap();
        let titles: Vec<String> = loaded
            .book
            .chapters
            .iter()
            .map(|c| c.title.clone())
            .collect();
        // an e-book whose chapters carry the same titles
        let chapters: Vec<bookx_core::convert::Chapter> = titles
            .iter()
            .map(|t| bookx_core::convert::Chapter {
                title: t.clone(),
                body: format!("<p>{}</p>", "word ".repeat(100)),
            })
            .collect();
        let md = Metadata {
            title: "Tale".into(),
            ..Default::default()
        };
        let ebook = bookx_core::book::OpenBook::from_archive(bookx_core::convert::create_epub(
            &md, &chapters, None,
        ))
        .unwrap();
        let tc = text_chapters(&ebook);
        assert_eq!(tc.len(), 2);
        assert_eq!(tc[1].title, titles[1]);
        // halfway through the second chapter of the text is halfway through the second chapter of the audio
        let ms = ebook_to_audio_ms(
            &ebook,
            ReadPos {
                spine: 1,
                frac: 0.5,
            },
            &loaded.book,
        );
        assert_eq!(ms, 10_000 + 15_000);
        let back = audio_to_ebook(&ebook, &loaded.book, ms);
        assert_eq!(back.spine, 1);
        assert!((back.frac - 0.5).abs() < 0.01);
    }

    #[test]
    fn continuing_in_the_audiobook_writes_the_state_the_player_opens_with() {
        let store = bookx_store::SqliteStore::open_in_memory().unwrap();
        let (mut l, _) = lib();
        let data = tmp();
        let src = folder(&[10, 30]);
        let p = prepare(&src, &data).unwrap();
        let source = p.source_file.clone().unwrap();
        let aid = match l.commit_import(p, false).unwrap() {
            bookx_core::library::AddOutcome::Added(id) => id,
            _ => panic!("duplicate"),
        };
        after_import(&mut l, aid, &source, &data).unwrap();
        // no reading place yet: an error that says so, nothing written
        l.get_mut(aid).unwrap().position = None;
        assert!(continue_in_audiobook(&l, aid, &data, &store).is_err());
        l.set_progress(
            aid,
            ReadPos {
                spine: 0,
                frac: 0.5,
            },
            0.1,
        );
        let ms = continue_in_audiobook(&l, aid, &data, &store).unwrap();
        assert!(ms > 0);
        let st = crate::listen::load_state(&store, aid);
        assert_eq!(st.position_ms, ms);
        // and back: the reading place follows the listening place
        let pos = continue_reading(&mut l, aid, &data, &store).unwrap();
        assert_eq!(l.get(aid).unwrap().position, Some(pos));
    }

    #[test]
    fn an_ebook_with_a_linked_audiobook_is_not_own() {
        let mut b = bookx_core::library::Book {
            id: 1,
            file: "a.epub".into(),
            cover: None,
            meta: Metadata::default(),
            added: Utc::now(),
            modified: Utc::now(),
            last_read: None,
            size: 1,
            progress: 0.0,
            position: None,
            bookmarks: vec![],
            highlights: vec![],
            formats: vec![],
            resources: vec![Resource {
                kind: AUDIOBOOK.into(),
                path: "/x/y.m4b".into(),
                label: String::new(),
            }],
            drm: String::new(),
            custom: Default::default(),
            marked: false,
            source_ids: Vec::new(),
        };
        assert!(is_audiobook(&b) && !is_own(&b));
        assert_eq!(
            audio_path(Path::new("/lib"), &b),
            Some(PathBuf::from("/x/y.m4b"))
        );
        b.resources[0].path = "rel/dir".into();
        assert_eq!(
            audio_path(Path::new("/lib"), &b),
            Some(PathBuf::from("/lib/rel/dir"))
        );
        b.resources.clear();
        assert!(audio_path(Path::new("/lib"), &b).is_none());
    }

    #[test]
    fn a_zip_is_unpacked_into_the_data_folder() {
        let data = tmp();
        let z = tmp().join("book.zip");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("a/01.wav", o).unwrap();
            w.write_all(&wav_silence(8000, 1000)).unwrap();
            w.start_file("a/02.wav", o).unwrap();
            w.write_all(&wav_silence(8000, 1000)).unwrap();
            w.finish().unwrap();
        }
        std::fs::write(&z, buf.into_inner()).unwrap();
        assert!(is_audio_source(&z));
        let p = prepare(&z, &data).unwrap();
        let src = p.source_file.unwrap();
        assert!(src.starts_with(data.join("unpacked")), "{src:?}");
        assert_eq!(p.meta.title, "book");
    }

    #[test]
    fn a_missing_or_empty_source_is_an_error_not_a_panic() {
        let data = tmp();
        assert!(prepare(&tmp().join("none"), &data).is_err());
        assert!(prepare(&tmp(), &data).is_err());
        assert!(!is_audio_source(&tmp()));
    }

    #[test]
    fn the_scan_is_cached_and_a_missing_part_triggers_a_rescan() {
        let data = tmp();
        let src = folder(&[1, 1]);
        prepare(&src, &data).unwrap();
        let (b1, root) = load_book_at(&src, &data).unwrap();
        assert_eq!(b1.parts.len(), 2);
        assert!(cache_file(&data, &src.canonicalize().unwrap()).exists());
        std::fs::remove_file(root.join(&b1.parts[1].path)).unwrap();
        let (b2, _) = load_book_at(&src, &data).unwrap();
        assert_eq!(b2.parts.len(), 1, "the cache did not hide the missing part");
    }
    #[test]
    fn duplicates_are_refused_unless_allowed_and_a_duplicate_zip_leaves_nothing_unpacked() {
        use bookx_core::library::AddOutcome;
        let (mut l, _) = lib();
        let data = tmp();
        let src = folder(&[2, 3]);
        let first = match import_with(&mut l, &src, &data, false).unwrap() {
            AddOutcome::Added(id) => id,
            _ => panic!("duplicate"),
        };
        assert!(matches!(
            import_with(&mut l, &src, &data, false).unwrap(),
            AddOutcome::Duplicate(d) if d == first
        ));
        assert_eq!(l.books.len(), 1);
        assert!(matches!(
            import_with(&mut l, &src, &data, true).unwrap(),
            AddOutcome::Added(_)
        ));
        assert_eq!(l.books.len(), 2);
        // the same book as a zip: a duplicate, and what was unpacked for it is removed again
        let z = tmp().join("Zipped Tale.zip");
        let mut buf = std::io::Cursor::new(Vec::new());
        {
            use std::io::Write;
            let mut w = zip::ZipWriter::new(&mut buf);
            let o = zip::write::SimpleFileOptions::default();
            w.start_file("01.wav", o).unwrap();
            w.write_all(&wav_silence(8000, 2000)).unwrap();
            w.finish().unwrap();
        }
        std::fs::write(&z, buf.into_inner()).unwrap();
        let id = match import_with(&mut l, &z, &data, false).unwrap() {
            AddOutcome::Added(id) => id,
            _ => panic!("duplicate"),
        };
        let unpacked = || std::fs::read_dir(data.join("unpacked")).unwrap().count();
        assert_eq!(unpacked(), 1);
        assert!(matches!(
            import_with(&mut l, &z, &data, false).unwrap(),
            AddOutcome::Duplicate(d) if d == id
        ));
        assert_eq!(unpacked(), 1, "the second unpacking was removed");
        assert_eq!(import_now(&mut l, &z, &data).unwrap(), id);
    }

    #[test]
    fn a_failed_import_changes_nothing_and_opus_parts_are_counted() {
        let (mut l, _) = lib();
        let data = tmp();
        let bad = tmp().join("junk.mp3");
        std::fs::write(&bad, b"not audio at all").unwrap();
        assert!(import_with(&mut l, &bad, &data, false).is_err());
        assert!(l.books.is_empty());
        let b = bookx_audio::AudioBook {
            parts: vec![
                bookx_audio::Part {
                    path: "a.opus".into(),
                    title: "a".into(),
                    duration_ms: 1,
                    format: bookx_audio::Format::Opus,
                },
                bookx_audio::Part {
                    path: "b.mp3".into(),
                    title: "b".into(),
                    duration_ms: 1,
                    format: bookx_audio::Format::Mp3,
                },
            ],
            ..Default::default()
        };
        assert_eq!(unplayable_parts(&b), 1);
    }
}

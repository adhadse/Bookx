//! Schema v11 (listening tables for the Audiobookshelf work) on a real v10 library: the update keeps a copy first, loses
//! no book, no search index and no audiobook state file, runs in one transaction (a failure leaves the v10 library as it
//! was), and a second open does nothing. Pattern of `annotation_history_migration.rs`.

mod common;

use std::path::{Path, PathBuf};

use bookx_core::contracts::{ListenBookmark, ListenState, ListenStore, Store};
use bookx_core::formats::{AUDIOBOOK, Resource};
use bookx_store::{SCHEMA_VERSION, SqliteStore};
use common::book;

const TABLES: [&str; 6] = [
    "audio_state",
    "audio_bookmark",
    "audio_session",
    "audio_part",
    "audio_chapter",
    "abs_token",
];

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("bookx-listenmig-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn copies(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.to_string_lossy();
            n.contains(".pre-v") && !n.ends_with("-wal") && !n.ends_with("-shm")
        })
        .collect();
    v.sort();
    v
}

fn has_table(c: &rusqlite::Connection, name: &str) -> bool {
    c.query_row(
        "SELECT 1 FROM sqlite_master WHERE name = ?1",
        [name],
        |_| Ok(()),
    )
    .is_ok()
}

/// 20 books (5 of them audiobooks), indexed text, as the previous release left them: no listening tables, version 10.
fn v10_library(db: &Path) {
    {
        let s = SqliteStore::open(db).unwrap();
        let books: Vec<_> = (1..=20u64)
            .map(|i| {
                let mut b = book(i, &format!("Title {i}"), "An Author");
                if i % 4 == 0 {
                    b.resources.push(Resource {
                        kind: AUDIOBOOK.into(),
                        path: format!("/audio/book {i}"),
                        label: String::new(),
                    });
                }
                b
            })
            .collect();
        s.put_many(&books).unwrap();
        for i in 1..=20u64 {
            s.index_book_text(i, &format!("chapter text with the word pelican{i}"))
                .unwrap();
        }
    }
    let c = rusqlite::Connection::open(db).unwrap();
    for t in TABLES {
        c.execute_batch(&format!("DROP TABLE {t};")).unwrap();
    }
    c.execute_batch("PRAGMA user_version = 10;").unwrap();
}

/// What the app keeps in `<config>/audiobooks`: nothing in the library folder, so the update cannot touch it.
fn state_files(d: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let a = d.join("config").join("audiobooks");
    std::fs::create_dir_all(&a).unwrap();
    (0..5)
        .map(|i| {
            let p = a.join(format!("{i:016x}.state.json"));
            let body = format!(
                r#"{{"position_ms": {}, "speed": 1.5, "bookmarks": [{{"id":"b1","position_ms":42,"note":"n","created":1}}], "updated": 1700000000, "finished": false}}"#,
                i * 1000
            );
            std::fs::write(&p, &body).unwrap();
            (p, body.into_bytes())
        })
        .collect()
}

#[test]
fn opening_a_v10_library_adds_empty_listening_tables_and_loses_nothing() {
    let d = dir();
    let db = d.join("lib.db");
    v10_library(&db);
    let files = state_files(&d);
    let old = rusqlite::Connection::open(&db).unwrap();
    assert!(TABLES.iter().all(|t| !has_table(&old, t)));
    drop(old);

    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(s.schema_version(), SCHEMA_VERSION);
    assert_eq!(s.len(), 20);
    assert_eq!(s.all_books().unwrap().len(), 20);
    assert_eq!(
        s.all_books()
            .unwrap()
            .iter()
            .filter(|b| b.resources.iter().any(|r| r.kind == AUDIOBOOK))
            .count(),
        5
    );
    // the search indexes answer as before
    assert_eq!(s.indexed_text_count(), 20);
    assert_eq!(s.search_text("pelican7", 10).unwrap().len(), 1);
    // the new tables exist and are empty
    let c = rusqlite::Connection::open(&db).unwrap();
    for t in TABLES {
        assert!(has_table(&c, t), "{t}");
        let n: i64 = c
            .query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0, "{t}");
    }
    // the audiobook state files are exactly as they were
    for (p, body) in &files {
        assert_eq!(&std::fs::read(p).unwrap(), body);
    }
    // a copy of the v10 library was kept first
    let cp = copies(&d);
    assert_eq!(cp.len(), 1, "{cp:?}");
    assert!(cp[0].to_string_lossy().contains(".pre-v10-"), "{cp:?}");
    let o = rusqlite::Connection::open(&cp[0]).unwrap();
    assert_eq!(
        o.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        10
    );
    assert!(!has_table(&o, "audio_state"));
    drop(s);

    // the tables work, and a second open does nothing and keeps what was written
    let s = SqliteStore::open(&db).unwrap();
    s.put_state(
        "",
        4,
        &ListenState {
            position_ms: 9000,
            speed: 1.5,
            finished: false,
            updated_ms: 1,
            device: String::new(),
        },
    )
    .unwrap();
    s.put_bookmark(
        "",
        4,
        &ListenBookmark {
            id: "b1".into(),
            position_ms: 42,
            note: "n".into(),
            created_ms: 1,
        },
    )
    .unwrap();
    drop(s);
    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(copies(&d), cp, "no second copy");
    assert_eq!(s.state("", 4).unwrap().position_ms, 9000);
    assert_eq!(s.bookmarks("", 4).len(), 1);
    assert_eq!(s.len(), 20);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_failing_update_changes_nothing_and_says_where_the_copy_is() {
    let d = dir();
    let db = d.join("lib.db");
    v10_library(&db);
    // `abs_token` is created last: an object of that name makes the update fail after the other tables were created
    {
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch("CREATE VIEW abs_token AS SELECT 1 AS id;")
            .unwrap();
    }
    let err = match SqliteStore::open(&db) {
        Ok(_) => panic!("the update should have failed"),
        Err(e) => format!("{e:#}"),
    };
    assert!(err.contains(".pre-v10-"), "{err}");
    let c = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        10
    );
    for t in &TABLES[..5] {
        assert!(!has_table(&c, t), "{t} was rolled back");
    }
    let n: i64 = c
        .query_row("SELECT count(*) FROM books", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 20);
    assert_eq!(copies(&d).len(), 1);
    // once the obstacle is gone the update goes through
    c.execute_batch("DROP VIEW abs_token;").unwrap();
    drop(c);
    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(s.schema_version(), SCHEMA_VERSION);
    assert_eq!(s.ids().len(), 20);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_library_from_a_newer_bookx_is_still_refused() {
    let d = dir();
    let db = d.join("lib.db");
    drop(SqliteStore::open(&db).unwrap());
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch(&format!("PRAGMA user_version = {};", SCHEMA_VERSION + 1))
        .unwrap();
    assert!(SqliteStore::open(&db).is_err());
    let _ = std::fs::remove_dir_all(d);
}

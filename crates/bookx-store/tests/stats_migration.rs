//! Schema v13 (statistics of listening in the database) on a real v12 library that already holds books with text,
//! listening places, bookmarks, playlists and an e-book place: the update keeps a copy first, loses nothing, runs in one
//! transaction and a second open does nothing. Then the rows behave: a session is replaced by its newer self, never
//! duplicated, and the import of a whole file is all or nothing.

mod common;

use std::path::{Path, PathBuf};

use bookx_core::contracts::{
    EbookPlaceStore, ListenBookmark, ListenState, ListenStatsStore, ListenStore, Playlist,
    PlaylistStore, StatsFinishedRow, StatsSessionRow,
};
use bookx_store::{SCHEMA_VERSION, SqliteStore};
use common::book;

const NEW_TABLES: [&str; 3] = ["stats_session", "stats_finished", "stats_setting"];
const OLD_TABLES: [&str; 9] = [
    "audio_state",
    "audio_bookmark",
    "audio_session",
    "audio_part",
    "audio_chapter",
    "abs_token",
    "abs_playlist",
    "abs_playlist_book",
    "audio_ebook_place",
];

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("bookx-statsmig-{}", uuid::Uuid::new_v4()));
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

fn count(c: &rusqlite::Connection, t: &str) -> i64 {
    c.query_row(&format!("SELECT count(*) FROM {t}"), [], |r| r.get(0))
        .unwrap()
}

fn v12_library(db: &Path) -> Vec<(String, i64)> {
    {
        let s = SqliteStore::open(db).unwrap();
        let books: Vec<_> = (1..=20u64)
            .map(|i| book(i, &format!("Title {i}"), "An Author"))
            .collect();
        s.put_many(&books).unwrap();
        for i in 1..=20u64 {
            s.index_book_text(i, &format!("chapter text with the word pelican{i}"))
                .unwrap();
        }
        for i in 1..=4u64 {
            s.put_state(
                "ann",
                i,
                &ListenState {
                    position_ms: i * 1000,
                    speed: 1.0,
                    finished: false,
                    updated_ms: 5,
                    device: String::new(),
                },
            )
            .unwrap();
            s.put_bookmark(
                "ann",
                i,
                &ListenBookmark {
                    id: "b".into(),
                    position_ms: 1,
                    note: String::new(),
                    created_ms: 1,
                },
            )
            .unwrap();
        }
        s.put_playlist(&Playlist {
            id: "p".into(),
            user: "ann".into(),
            name: "L".into(),
            description: String::new(),
            created_ms: 1,
            updated_ms: 1,
            books: vec![1, 2, 3],
        })
        .unwrap();
        s.put_ebook_place("ann", 2, "cfi", 0.3, 1).unwrap();
    }
    let c = rusqlite::Connection::open(db).unwrap();
    for t in NEW_TABLES {
        c.execute_batch(&format!("DROP TABLE {t};")).unwrap();
    }
    c.execute_batch("PRAGMA user_version = 12;").unwrap();
    OLD_TABLES
        .iter()
        .map(|t| (t.to_string(), count(&c, t)))
        .collect()
}

#[test]
fn opening_a_v12_library_adds_empty_statistics_tables_and_loses_nothing() {
    let d = dir();
    let db = d.join("lib.db");
    let before = v12_library(&db);
    assert_eq!(
        before
            .iter()
            .find(|(t, _)| t == "abs_playlist_book")
            .unwrap()
            .1,
        3
    );
    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(s.schema_version(), SCHEMA_VERSION);
    assert_eq!(s.len(), 20);
    assert_eq!(s.search_text("pelican7", 10).unwrap().len(), 1);
    assert_eq!(s.playlist("ann", "p").unwrap().books, [1, 2, 3]);
    assert_eq!(s.ebook_place("ann", 2).unwrap().0, "cfi");
    assert_eq!(s.state("ann", 4).unwrap().position_ms, 4000);
    let c = rusqlite::Connection::open(&db).unwrap();
    for (t, n) in &before {
        assert_eq!(count(&c, t), *n, "{t}");
    }
    for t in NEW_TABLES {
        assert!(has_table(&c, t), "{t}");
        assert_eq!(count(&c, t), 0, "{t}");
    }
    let cp = copies(&d);
    assert_eq!(cp.len(), 1, "{cp:?}");
    assert!(cp[0].to_string_lossy().contains(".pre-v12-"), "{cp:?}");
    let o = rusqlite::Connection::open(&cp[0]).unwrap();
    assert_eq!(
        o.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        12
    );
    assert!(!has_table(&o, "stats_session") && count(&o, "abs_playlist_book") == 3);
    drop(s);
    drop(SqliteStore::open(&db).unwrap());
    assert_eq!(copies(&d), cp, "no second copy");
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_failing_update_changes_nothing() {
    let d = dir();
    let db = d.join("lib.db");
    v12_library(&db);
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE VIEW stats_session_time AS SELECT 1 AS scope;")
        .unwrap();
    let err = match SqliteStore::open(&db) {
        Ok(_) => panic!("the update should have failed"),
        Err(e) => format!("{e:#}"),
    };
    assert!(err.contains(".pre-v12-"), "{err}");
    let c = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        12
    );
    assert!(!has_table(&c, "stats_session"), "rolled back");
    assert_eq!(count(&c, "books"), 20);
    assert_eq!(count(&c, "abs_playlist_book"), 3);
    c.execute_batch("DROP VIEW stats_session_time;").unwrap();
    drop(c);
    assert_eq!(
        SqliteStore::open(&db).unwrap().schema_version(),
        SCHEMA_VERSION
    );
    let _ = std::fs::remove_dir_all(d);
}

fn row(book: &str, start: i64, end: i64) -> StatsSessionRow {
    StatsSessionRow {
        book: book.into(),
        start_ms: start,
        end_ms: end,
        pages: 0,
        words: 0,
        characters: 0,
        start_pos: 0.1,
        end_pos: 0.2,
    }
}

#[test]
fn a_session_is_replaced_by_its_newer_self_and_survives_a_restart() {
    let d = dir();
    let db = d.join("lib.db");
    let s = SqliteStore::open(&db).unwrap();
    s.put_stats_session("audio", &row("7", 1000, 2000)).unwrap();
    s.put_stats_session("audio", &row("7", 1000, 9000)).unwrap();
    s.put_stats_session("audio", &row("8", 1000, 2000)).unwrap();
    s.put_stats_session("reading", &row("7", 1000, 5000))
        .unwrap();
    s.put_stats_finished(
        "audio",
        &StatsFinishedRow {
            book: "7".into(),
            date: "2026-11-30".into(),
        },
    )
    .unwrap();
    s.put_stats_settings("audio", r#"{"goals":{}}"#).unwrap();
    drop(s);
    let s = SqliteStore::open(&db).unwrap();
    let rows = s.stats_sessions("audio");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows.iter().find(|r| r.book == "7").unwrap().end_ms, 9000);
    assert_eq!(s.stats_sessions("reading").len(), 1, "scopes are apart");
    assert_eq!(s.stats_finished("audio")[0].date, "2026-11-30");
    assert!(s.stats_settings("audio").is_some() && s.stats_settings("reading").is_none());
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn nonsense_is_refused_and_a_whole_import_is_all_or_nothing() {
    let d = dir();
    let s = SqliteStore::open(&d.join("lib.db")).unwrap();
    assert!(
        s.put_stats_session("audio", &row("7", 5000, 1000)).is_err(),
        "ends before it starts"
    );
    let mut nan = row("7", 1, 2);
    nan.end_pos = f64::NAN;
    assert!(s.put_stats_session("audio", &nan).is_err());
    assert!(s.put_stats_session("", &row("7", 1, 2)).is_err());
    assert!(s.put_stats_session("audio", &row("", 1, 2)).is_err());
    assert!(
        s.put_stats_session("audio", &row(&"b".repeat(500), 1, 2))
            .is_err()
    );
    assert!(
        s.put_stats_finished(
            "audio",
            &StatsFinishedRow {
                book: "7".into(),
                date: "yesterday".into()
            }
        )
        .is_err()
    );
    assert!(s.put_stats_settings("audio", &"x".repeat(5000)).is_err());
    let good = vec![row("1", 1, 2), row("2", 3, 4)];
    let bad = vec![row("1", 1, 2), row("2", 9, 4)];
    assert!(s.put_stats_all("audio", &bad, &[], Some("{}")).is_err());
    assert!(
        s.stats_sessions("audio").is_empty() && s.stats_settings("audio").is_none(),
        "nothing of it was written"
    );
    s.put_stats_all(
        "audio",
        &good,
        &[StatsFinishedRow {
            book: "1".into(),
            date: "2026-01-02".into(),
        }],
        Some("{}"),
    )
    .unwrap();
    assert_eq!(
        (
            s.stats_sessions("audio").len(),
            s.stats_finished("audio").len()
        ),
        (2, 1)
    );
    let _ = std::fs::remove_dir_all(d);
}

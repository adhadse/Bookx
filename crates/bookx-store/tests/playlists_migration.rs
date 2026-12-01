//! Schema v12 (playlists and e-book places for the Audiobookshelf work) on a real v11 library that already holds
//! listening places, bookmarks, sessions and tokens: the update keeps a copy first, loses no book, no search index and no
//! row of any older table, runs in one transaction (a failure leaves the v11 library as it was) and a second open does
//! nothing. The playlists then work, survive a restart, and cannot cross accounts.

mod common;

use std::path::{Path, PathBuf};

use bookx_core::contracts::{
    EbookPlaceStore, ListenBookmark, ListenSession, ListenState, ListenStore, PLAYLIST_MAX,
    PLAYLIST_MAX_BOOKS, Playlist, PlaylistStore, Store, TokenKind, TokenRecord, TokenState,
    TokenStore,
};
use bookx_store::{SCHEMA_VERSION, SqliteStore};
use common::book;

const NEW_TABLES: [&str; 3] = ["abs_playlist", "abs_playlist_book", "audio_ebook_place"];
const OLD_TABLES: [&str; 6] = [
    "audio_state",
    "audio_bookmark",
    "audio_session",
    "audio_part",
    "audio_chapter",
    "abs_token",
];

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join(format!("bookx-plmig-{}", uuid::Uuid::new_v4()));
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

fn state(pos: u64) -> ListenState {
    ListenState {
        position_ms: pos,
        speed: 1.25,
        finished: false,
        updated_ms: 7,
        device: "phone".into(),
    }
}

/// 20 books with text, and what a listener of the previous release has: places, bookmarks, a session, a token.
fn v11_library(db: &Path) -> Vec<(String, i64)> {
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
        for i in 1..=5u64 {
            s.put_state("ann", i, &state(i * 1000)).unwrap();
            s.put_bookmark(
                "ann",
                i,
                &ListenBookmark {
                    id: format!("b{i}"),
                    position_ms: 5,
                    note: "n".into(),
                    created_ms: 1,
                },
            )
            .unwrap();
            s.put_session(
                "ann",
                &ListenSession {
                    id: format!("s{i}"),
                    book_id: i,
                    started_ms: 1,
                    updated_ms: 2,
                    listened_ms: 3,
                    start_pos_ms: 0,
                    end_pos_ms: 9,
                    device: "d".into(),
                    source: "play".into(),
                },
            )
            .unwrap();
        }
        TokenStore::put(
            &s,
            &TokenRecord {
                id: "fam/1".into(),
                user: "ann".into(),
                kind: TokenKind::Refresh,
                hash: "h".into(),
                created_ms: 1,
                last_used_ms: 1,
                expires_ms: i64::MAX,
                device: "d".into(),
                state: TokenState::Live,
            },
        )
        .unwrap();
    }
    let c = rusqlite::Connection::open(db).unwrap();
    for t in NEW_TABLES {
        c.execute_batch(&format!("DROP TABLE {t};")).unwrap();
    }
    c.execute_batch("PRAGMA user_version = 11;").unwrap();
    OLD_TABLES
        .iter()
        .map(|t| (t.to_string(), count(&c, t)))
        .collect()
}

#[test]
fn opening_a_v11_library_adds_empty_playlist_tables_and_loses_nothing() {
    let d = dir();
    let db = d.join("lib.db");
    let before = v11_library(&db);
    assert_eq!(
        before.iter().find(|(t, _)| t == "audio_state").unwrap().1,
        5
    );
    let old = rusqlite::Connection::open(&db).unwrap();
    assert!(NEW_TABLES.iter().all(|t| !has_table(&old, t)));
    drop(old);

    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(s.schema_version(), SCHEMA_VERSION);
    assert_eq!(s.len(), 20);
    assert_eq!(s.indexed_text_count(), 20);
    assert_eq!(s.search_text("pelican7", 10).unwrap().len(), 1);
    // the places, bookmarks, sessions and tokens of the listener are all there, row for row
    assert_eq!(s.state("ann", 3).unwrap().position_ms, 3000);
    assert_eq!(s.bookmarks("ann", 3).len(), 1);
    assert_eq!(s.session("ann", "s3").unwrap().book_id, 3);
    assert_eq!(s.list(Some("ann")).len(), 1);
    let c = rusqlite::Connection::open(&db).unwrap();
    for (t, n) in &before {
        assert_eq!(count(&c, t), *n, "{t}");
    }
    for t in NEW_TABLES {
        assert!(has_table(&c, t), "{t}");
        assert_eq!(count(&c, t), 0, "{t}");
    }
    // a copy of the v11 library was kept first, and it is the old one
    let cp = copies(&d);
    assert_eq!(cp.len(), 1, "{cp:?}");
    assert!(cp[0].to_string_lossy().contains(".pre-v11-"), "{cp:?}");
    let o = rusqlite::Connection::open(&cp[0]).unwrap();
    assert_eq!(
        o.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        11
    );
    assert!(!has_table(&o, "abs_playlist"));
    assert_eq!(count(&o, "audio_state"), 5);
    drop(s);
    // a second open does nothing: no second copy, nothing lost
    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(copies(&d), cp);
    assert_eq!(s.len(), 20);
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn a_failing_update_changes_nothing_and_says_where_the_copy_is() {
    let d = dir();
    let db = d.join("lib.db");
    v11_library(&db);
    // the index of `audio_ebook_place` is created last: an object of its name makes the update fail after the other tables were created
    rusqlite::Connection::open(&db)
        .unwrap()
        .execute_batch("CREATE VIEW audio_ebook_place_updated AS SELECT 1 AS user;")
        .unwrap();
    let err = match SqliteStore::open(&db) {
        Ok(_) => panic!("the update should have failed"),
        Err(e) => format!("{e:#}"),
    };
    assert!(err.contains(".pre-v11-"), "{err}");
    let c = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        c.query_row("PRAGMA user_version", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        11
    );
    assert!(
        !has_table(&c, "abs_playlist") && !has_table(&c, "abs_playlist_book"),
        "rolled back"
    );
    assert_eq!(count(&c, "books"), 20);
    assert_eq!(count(&c, "audio_state"), 5);
    c.execute_batch("DROP VIEW audio_ebook_place_updated;")
        .unwrap();
    drop(c);
    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(s.schema_version(), SCHEMA_VERSION);
    assert_eq!(s.state("ann", 5).unwrap().position_ms, 5000);
    let _ = std::fs::remove_dir_all(d);
}

fn playlist(id: &str, user: &str, books: &[u64]) -> Playlist {
    Playlist {
        id: id.into(),
        user: user.into(),
        name: format!("List {id}"),
        description: "d".into(),
        created_ms: 10,
        updated_ms: 10,
        books: books.to_vec(),
    }
}

#[test]
fn playlists_keep_their_order_survive_a_restart_and_stay_with_their_account() {
    let d = dir();
    let db = d.join("lib.db");
    let s = SqliteStore::open(&db).unwrap();
    s.put_playlist(&playlist("p1", "ann", &[3, 1, 2, 1]))
        .unwrap();
    s.put_playlist(&playlist("p2", "bob", &[9])).unwrap();
    assert_eq!(
        s.playlist("ann", "p1").unwrap().books,
        [3, 1, 2, 1],
        "the order, and a book twice"
    );
    assert!(
        s.playlist("bob", "p1").is_none(),
        "another account does not see it"
    );
    assert_eq!(s.playlists("ann").len(), 1);
    // another account cannot replace or delete it
    assert!(s.put_playlist(&playlist("p1", "bob", &[1])).is_err());
    assert!(!s.delete_playlist("bob", "p1").unwrap());
    assert_eq!(s.playlist("ann", "p1").unwrap().books.len(), 4);
    // replacing rewrites the books in one step
    let mut p = s.playlist("ann", "p1").unwrap();
    p.books = vec![2];
    p.name = "Renamed".into();
    p.updated_ms = 11;
    s.put_playlist(&p).unwrap();
    drop(s);
    let s = SqliteStore::open(&db).unwrap();
    let p = s.playlist("ann", "p1").unwrap();
    assert_eq!(
        (p.name.as_str(), p.books.clone(), p.created_ms, p.updated_ms),
        ("Renamed", vec![2], 10, 11)
    );
    // books are not a foreign key: removing a book does not touch the list
    s.remove(2).ok();
    assert_eq!(s.playlist("ann", "p1").unwrap().books, [2]);
    assert!(s.delete_playlist("ann", "p1").unwrap());
    assert!(s.playlists("ann").is_empty());
    let c = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(
        count(&c, "abs_playlist_book"),
        1,
        "only bob's book is left: the books of a deleted list go with it"
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn playlists_are_bounded_and_refuse_nonsense() {
    let d = dir();
    let s = SqliteStore::open(&d.join("lib.db")).unwrap();
    let mut p = playlist("big", "ann", &[]);
    p.books = (0..PLAYLIST_MAX_BOOKS as u64 + 1).collect();
    assert!(s.put_playlist(&p).is_err());
    p.books = (0..PLAYLIST_MAX_BOOKS as u64).collect();
    s.put_playlist(&p).unwrap();
    for (name, id, user) in [("", "x", "ann"), ("n", "", "ann"), ("n", "x", "")] {
        let mut q = playlist("q", "ann", &[1]);
        (q.name, q.id, q.user) = (name.into(), id.into(), user.into());
        assert!(s.put_playlist(&q).is_err(), "{name:?} {id:?} {user:?}");
    }
    let mut q = playlist("long", "ann", &[1]);
    q.name = "n".repeat(300);
    assert!(s.put_playlist(&q).is_err());
    for i in 0..PLAYLIST_MAX - 1 {
        s.put_playlist(&playlist(&format!("m{i}"), "ann", &[1]))
            .unwrap();
    }
    assert!(
        s.put_playlist(&playlist("one-too-many", "ann", &[1]))
            .is_err(),
        "an account holds {PLAYLIST_MAX} lists"
    );
    s.put_playlist(&playlist("m0", "ann", &[2])).unwrap();
    assert!(
        s.put_playlist(&playlist("other", "bob", &[1])).is_ok(),
        "another account is not held up"
    );
    let _ = std::fs::remove_dir_all(d);
}

#[test]
fn the_ebook_place_is_kept_per_account_bounded_and_forgotten_on_request() {
    let d = dir();
    let db = d.join("lib.db");
    let s = SqliteStore::open(&db).unwrap();
    s.put_ebook_place("ann", 1, "epubcfi(/6/2)", 0.4, 5)
        .unwrap();
    assert_eq!(
        s.ebook_place("ann", 1),
        Some(("epubcfi(/6/2)".to_string(), 0.4))
    );
    assert_eq!(s.ebook_place("bob", 1), None);
    s.put_ebook_place("ann", 1, "epubcfi(/6/4)", 0.5, 6)
        .unwrap();
    drop(s);
    let s = SqliteStore::open(&db).unwrap();
    assert_eq!(
        s.ebook_place("ann", 1).unwrap().0,
        "epubcfi(/6/4)",
        "kept across a restart"
    );
    s.put_ebook_place("ann", 1, "", 0.5, 7).unwrap();
    assert_eq!(s.ebook_place("ann", 1), None, "an empty location forgets");
    s.put_ebook_place("ann", 2, &"x".repeat(5000), 0.5, 8)
        .unwrap();
    assert_eq!(
        s.ebook_place("ann", 2),
        None,
        "an over-long one is not kept"
    );
    s.put_ebook_place("ann", 3, "c", f64::NAN, 9).unwrap();
    assert_eq!(s.ebook_place("ann", 3), None);
    for i in 0..5100u64 {
        s.put_ebook_place("ann", 100 + i, "c", 0.1, i as i64)
            .unwrap();
    }
    let c = rusqlite::Connection::open(&db).unwrap();
    assert_eq!(count(&c, "audio_ebook_place"), 5000, "the oldest go first");
    assert!(s.ebook_place("ann", 100).is_none() && s.ebook_place("ann", 5199).is_some());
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

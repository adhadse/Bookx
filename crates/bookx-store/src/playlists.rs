//! Playlists of the Audiobookshelf-compatible server and the place of an e-book reader (schema v12), per account.
//!
//! Like the listening tables (`listen.rs`) these carry no foreign key to `books`: removing or rewriting a book never takes a
//! playlist or a reader's place with it. A playlist is written whole inside one transaction (its row and all its books), so
//! a crash cannot leave half a list.

use anyhow::{Result, bail};
use bookx_core::contracts::{
    EbookPlaceStore, LISTEN_MAX_KEY, PLAYLIST_MAX, PLAYLIST_MAX_BOOKS, PLAYLIST_MAX_DESCRIPTION,
    PLAYLIST_MAX_NAME, Playlist, PlaylistStore,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::store::SqliteStore;

/// The longest `ebookLocation` kept (bytes).
pub const EBOOK_LOCATION_MAX: usize = 2000;
/// Places kept per account; the oldest go first.
const EBOOK_PLACES_PER_USER: i64 = 5000;

pub(crate) fn migrate_v12(tx: &Connection) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS abs_playlist(
             id TEXT PRIMARY KEY,
             user TEXT NOT NULL,
             name TEXT NOT NULL,
             description TEXT NOT NULL DEFAULT '',
             created_ms INTEGER NOT NULL,
             updated_ms INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS abs_playlist_user ON abs_playlist(user, created_ms);
         CREATE TABLE IF NOT EXISTS abs_playlist_book(
             playlist TEXT NOT NULL REFERENCES abs_playlist(id) ON DELETE CASCADE,
             position INTEGER NOT NULL,
             book_id INTEGER NOT NULL,
             PRIMARY KEY (playlist, position)
         );
         CREATE TABLE IF NOT EXISTS audio_ebook_place(
             user TEXT NOT NULL,
             book_id INTEGER NOT NULL,
             location TEXT NOT NULL,
             share REAL NOT NULL,
             updated_ms INTEGER NOT NULL,
             PRIMARY KEY (user, book_id)
         );
         DROP INDEX IF EXISTS audio_ebook_place_updated;
         CREATE INDEX audio_ebook_place_updated ON audio_ebook_place(user, updated_ms);",
    )?;
    Ok(())
}

fn check(p: &Playlist) -> Result<()> {
    for (what, v, max) in [
        ("id", &p.id, LISTEN_MAX_KEY),
        ("user", &p.user, LISTEN_MAX_KEY),
        ("name", &p.name, PLAYLIST_MAX_NAME),
        ("description", &p.description, PLAYLIST_MAX_DESCRIPTION),
    ] {
        if v.len() > max {
            bail!("the playlist {what} is longer than {max} bytes");
        }
    }
    if p.id.is_empty() || p.user.is_empty() || p.name.trim().is_empty() {
        bail!("a playlist needs an id, an account and a name");
    }
    if p.books.len() > PLAYLIST_MAX_BOOKS {
        bail!("a playlist holds at most {PLAYLIST_MAX_BOOKS} books");
    }
    Ok(())
}

fn books_of(conn: &Connection, id: &str) -> rusqlite::Result<Vec<u64>> {
    let mut st = conn
        .prepare("SELECT book_id FROM abs_playlist_book WHERE playlist = ?1 ORDER BY position")?;
    let rows = st.query_map([id], |r| r.get::<_, i64>(0))?;
    Ok(rows
        .flatten()
        .filter_map(|b| u64::try_from(b).ok())
        .collect())
}

fn row(conn: &Connection, r: &rusqlite::Row<'_>) -> rusqlite::Result<Playlist> {
    let id: String = r.get(0)?;
    Ok(Playlist {
        books: books_of(conn, &id)?,
        id,
        user: r.get(1)?,
        name: r.get(2)?,
        description: r.get(3)?,
        created_ms: r.get(4)?,
        updated_ms: r.get(5)?,
    })
}

impl PlaylistStore for SqliteStore {
    fn playlists(&self, user: &str) -> Vec<Playlist> {
        let conn = self.lock();
        let Ok(mut st) = conn.prepare(
            "SELECT id, user, name, description, created_ms, updated_ms FROM abs_playlist
             WHERE user = ?1 ORDER BY created_ms, id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map([user], |r| row(&conn, r)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    fn playlist(&self, user: &str, id: &str) -> Option<Playlist> {
        let conn = self.lock();
        conn.query_row(
            "SELECT id, user, name, description, created_ms, updated_ms FROM abs_playlist
             WHERE user = ?1 AND id = ?2",
            params![user, id],
            |r| row(&conn, r),
        )
        .optional()
        .ok()
        .flatten()
    }

    fn put_playlist(&self, p: &Playlist) -> Result<()> {
        check(p)?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let owner: Option<String> = tx
            .query_row(
                "SELECT user FROM abs_playlist WHERE id = ?1",
                [&p.id],
                |r| r.get(0),
            )
            .optional()?;
        match owner {
            Some(o) if o != p.user => bail!("the playlist belongs to another account"),
            Some(_) => {}
            None => {
                let n: i64 = tx.query_row(
                    "SELECT count(*) FROM abs_playlist WHERE user = ?1",
                    [&p.user],
                    |r| r.get(0),
                )?;
                if n >= PLAYLIST_MAX as i64 {
                    bail!("an account may have at most {PLAYLIST_MAX} playlists");
                }
            }
        }
        tx.execute(
            "INSERT INTO abs_playlist(id, user, name, description, created_ms, updated_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, description = excluded.description,
                 updated_ms = excluded.updated_ms",
            params![
                p.id,
                p.user,
                p.name,
                p.description,
                p.created_ms,
                p.updated_ms
            ],
        )?;
        tx.execute("DELETE FROM abs_playlist_book WHERE playlist = ?1", [&p.id])?;
        {
            let mut ins = tx.prepare(
                "INSERT INTO abs_playlist_book(playlist, position, book_id) VALUES(?1, ?2, ?3)",
            )?;
            for (i, b) in p.books.iter().enumerate() {
                ins.execute(params![
                    p.id,
                    i as i64,
                    i64::try_from(*b).unwrap_or(i64::MAX)
                ])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    fn delete_playlist(&self, user: &str, id: &str) -> Result<bool> {
        let n = self.lock().execute(
            "DELETE FROM abs_playlist WHERE user = ?1 AND id = ?2",
            params![user, id],
        )?;
        Ok(n > 0)
    }
}

impl EbookPlaceStore for SqliteStore {
    fn ebook_place(&self, user: &str, book: u64) -> Option<(String, f64)> {
        self.lock()
            .query_row(
                "SELECT location, share FROM audio_ebook_place WHERE user = ?1 AND book_id = ?2",
                params![user, i64::try_from(book).ok()?],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn put_ebook_place(
        &self,
        user: &str,
        book: u64,
        location: &str,
        share: f64,
        now_ms: i64,
    ) -> Result<()> {
        if user.len() > LISTEN_MAX_KEY {
            bail!("the account name is too long");
        }
        let book = i64::try_from(book)?;
        let conn = self.lock();
        if location.is_empty() || location.len() > EBOOK_LOCATION_MAX || !share.is_finite() {
            conn.execute(
                "DELETE FROM audio_ebook_place WHERE user = ?1 AND book_id = ?2",
                params![user, book],
            )?;
            return Ok(());
        }
        conn.execute(
            "INSERT INTO audio_ebook_place(user, book_id, location, share, updated_ms) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(user, book_id) DO UPDATE SET location = excluded.location, share = excluded.share,
                 updated_ms = excluded.updated_ms",
            params![user, book, location, share, now_ms],
        )?;
        conn.execute(
            "DELETE FROM audio_ebook_place WHERE user = ?1 AND book_id IN
                 (SELECT book_id FROM audio_ebook_place WHERE user = ?1 ORDER BY updated_ms DESC LIMIT -1 OFFSET ?2)",
            params![user, EBOOK_PLACES_PER_USER],
        )?;
        Ok(())
    }
}

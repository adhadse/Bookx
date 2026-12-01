//! Listening positions, bookmarks and sessions of audiobooks (schema v11), per user.
//!
//! The tables carry no foreign key to `books`: a book row can be rewritten or removed without taking a
//! listener's place or log with it, and nothing here ever deletes a position. `audio_part`,
//! `audio_chapter` and `abs_token` are created now (one schema bump for the Audiobookshelf work) and get
//! their code with the steps that use them.

use anyhow::{Result, bail};
use bookx_core::contracts::{
    LISTEN_MAX_BOOKMARKS, LISTEN_MAX_KEY, LISTEN_MAX_NOTE, ListenBookmark, ListenSession,
    ListenState, ListenStore,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::store::SqliteStore;

pub(crate) fn migrate_v11(tx: &Connection) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS audio_state(
             user TEXT NOT NULL,
             book_id INTEGER NOT NULL,
             position_ms INTEGER NOT NULL,
             speed REAL NOT NULL DEFAULT 1.0,
             finished INTEGER NOT NULL DEFAULT 0,
             updated_ms INTEGER NOT NULL,
             device TEXT NOT NULL DEFAULT '',
             PRIMARY KEY (user, book_id)
         );
         CREATE TABLE IF NOT EXISTS audio_bookmark(
             user TEXT NOT NULL,
             book_id INTEGER NOT NULL,
             id TEXT NOT NULL,
             position_ms INTEGER NOT NULL,
             note TEXT NOT NULL DEFAULT '',
             created_ms INTEGER NOT NULL,
             PRIMARY KEY (user, book_id, id)
         );
         CREATE TABLE IF NOT EXISTS audio_session(
             user TEXT NOT NULL,
             id TEXT NOT NULL,
             book_id INTEGER NOT NULL,
             started_ms INTEGER NOT NULL,
             updated_ms INTEGER NOT NULL,
             listened_ms INTEGER NOT NULL,
             start_pos_ms INTEGER NOT NULL,
             end_pos_ms INTEGER NOT NULL,
             device TEXT NOT NULL DEFAULT '',
             source TEXT NOT NULL DEFAULT '',
             PRIMARY KEY (user, id)
         );
         CREATE INDEX IF NOT EXISTS audio_session_book ON audio_session(user, book_id, updated_ms);
         CREATE TABLE IF NOT EXISTS audio_part(
             book_id INTEGER NOT NULL,
             idx INTEGER NOT NULL,
             rel_path TEXT NOT NULL,
             size INTEGER NOT NULL,
             mtime_ms INTEGER NOT NULL,
             duration_ms INTEGER NOT NULL,
             mime TEXT NOT NULL,
             file_id TEXT NOT NULL,
             PRIMARY KEY (book_id, idx)
         );
         CREATE TABLE IF NOT EXISTS audio_chapter(
             book_id INTEGER NOT NULL,
             idx INTEGER NOT NULL,
             title TEXT NOT NULL,
             start_ms INTEGER NOT NULL,
             end_ms INTEGER NOT NULL,
             PRIMARY KEY (book_id, idx)
         );
         CREATE TABLE IF NOT EXISTS abs_token(
             id TEXT PRIMARY KEY,
             user TEXT NOT NULL,
             kind TEXT NOT NULL,
             hash TEXT NOT NULL,
             created_ms INTEGER NOT NULL,
             last_used_ms INTEGER NOT NULL DEFAULT 0,
             expires_ms INTEGER NOT NULL DEFAULT 0,
             device TEXT NOT NULL DEFAULT '',
             revoked INTEGER NOT NULL DEFAULT 0
         );
         CREATE INDEX IF NOT EXISTS abs_token_hash ON abs_token(hash);",
    )?;
    Ok(())
}

fn key(what: &str, v: &str, allow_empty: bool) -> Result<()> {
    if v.len() > LISTEN_MAX_KEY {
        bail!("the {what} is longer than {LISTEN_MAX_KEY} bytes");
    }
    if v.is_empty() && !allow_empty {
        bail!("the {what} is empty");
    }
    Ok(())
}

fn ms(v: u64) -> i64 {
    i64::try_from(v).unwrap_or(i64::MAX)
}

fn speed(v: f32) -> f64 {
    if v.is_finite() && v > 0.0 {
        f64::from(v)
    } else {
        1.0
    }
}

impl ListenStore for SqliteStore {
    fn state(&self, user: &str, book: u64) -> Option<ListenState> {
        self.lock()
            .query_row(
                "SELECT position_ms, speed, finished, updated_ms, device FROM audio_state
                 WHERE user = ?1 AND book_id = ?2",
                params![user, ms(book)],
                state_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    fn put_state(&self, user: &str, book: u64, s: &ListenState) -> Result<()> {
        key("user", user, true)?;
        key("device", &s.device, true)?;
        self.lock().execute(
            "INSERT INTO audio_state(user, book_id, position_ms, speed, finished, updated_ms, device)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(user, book_id) DO UPDATE SET position_ms = excluded.position_ms,
                 speed = excluded.speed, finished = excluded.finished,
                 updated_ms = excluded.updated_ms, device = excluded.device",
            params![
                user,
                ms(book),
                ms(s.position_ms),
                speed(s.speed),
                s.finished,
                s.updated_ms,
                s.device
            ],
        )?;
        Ok(())
    }

    fn all_states(&self, user: &str) -> Vec<(u64, ListenState)> {
        let conn = self.lock();
        let Ok(mut st) = conn.prepare(
            "SELECT position_ms, speed, finished, updated_ms, device, book_id FROM audio_state
             WHERE user = ?1 ORDER BY book_id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map(params![user], |r| Ok((r.get::<_, i64>(5)?, state_row(r)?)))
        else {
            return Vec::new();
        };
        rows.flatten().map(|(id, s)| (id as u64, s)).collect()
    }

    fn bookmarks(&self, user: &str, book: u64) -> Vec<ListenBookmark> {
        let conn = self.lock();
        let Ok(mut st) = conn.prepare(
            "SELECT id, position_ms, note, created_ms FROM audio_bookmark
             WHERE user = ?1 AND book_id = ?2 ORDER BY position_ms, id",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map(params![user, ms(book)], |r| {
            Ok(ListenBookmark {
                id: r.get(0)?,
                position_ms: r.get::<_, i64>(1)?.max(0) as u64,
                note: r.get(2)?,
                created_ms: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    fn put_bookmark(&self, user: &str, book: u64, b: &ListenBookmark) -> Result<()> {
        key("user", user, true)?;
        key("bookmark id", &b.id, false)?;
        let note: String = b.note.chars().take(LISTEN_MAX_NOTE).collect();
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let known: bool = tx
            .query_row(
                "SELECT 1 FROM audio_bookmark WHERE user = ?1 AND book_id = ?2 AND id = ?3",
                params![user, ms(book), b.id],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if !known {
            let n: i64 = tx.query_row(
                "SELECT count(*) FROM audio_bookmark WHERE user = ?1 AND book_id = ?2",
                params![user, ms(book)],
                |r| r.get(0),
            )?;
            if n as usize >= LISTEN_MAX_BOOKMARKS {
                bail!("a book keeps at most {LISTEN_MAX_BOOKMARKS} bookmarks");
            }
        }
        tx.execute(
            "INSERT INTO audio_bookmark(user, book_id, id, position_ms, note, created_ms)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(user, book_id, id) DO UPDATE SET position_ms = excluded.position_ms,
                 note = excluded.note, created_ms = excluded.created_ms",
            params![user, ms(book), b.id, ms(b.position_ms), note, b.created_ms],
        )?;
        tx.commit()?;
        Ok(())
    }

    fn remove_bookmark(&self, user: &str, book: u64, id: &str) -> Result<bool> {
        let n = self.lock().execute(
            "DELETE FROM audio_bookmark WHERE user = ?1 AND book_id = ?2 AND id = ?3",
            params![user, ms(book), id],
        )?;
        Ok(n > 0)
    }

    fn put_session(&self, user: &str, s: &ListenSession) -> Result<()> {
        key("user", user, true)?;
        key("session id", &s.id, false)?;
        key("device", &s.device, true)?;
        key("source", &s.source, true)?;
        self.lock().execute(
            "INSERT INTO audio_session(user, id, book_id, started_ms, updated_ms, listened_ms,
                 start_pos_ms, end_pos_ms, device, source)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(user, id) DO UPDATE SET book_id = excluded.book_id,
                 started_ms = excluded.started_ms, updated_ms = excluded.updated_ms,
                 listened_ms = excluded.listened_ms, start_pos_ms = excluded.start_pos_ms,
                 end_pos_ms = excluded.end_pos_ms, device = excluded.device, source = excluded.source",
            params![
                user,
                s.id,
                ms(s.book_id),
                s.started_ms,
                s.updated_ms,
                ms(s.listened_ms),
                ms(s.start_pos_ms),
                ms(s.end_pos_ms),
                s.device,
                s.source
            ],
        )?;
        Ok(())
    }

    fn sessions(&self, user: &str, limit: usize, offset: usize) -> (Vec<ListenSession>, usize) {
        let conn = self.lock();
        let total: i64 = conn
            .query_row(
                "SELECT count(*) FROM audio_session WHERE user = ?1",
                [user],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let Ok(mut st) = conn.prepare(
            "SELECT id, book_id, started_ms, updated_ms, listened_ms, start_pos_ms, end_pos_ms, device, source
             FROM audio_session WHERE user = ?1 ORDER BY updated_ms DESC, id LIMIT ?2 OFFSET ?3",
        ) else {
            return (Vec::new(), 0);
        };
        let rows = st.query_map(
            params![
                user,
                i64::try_from(limit).unwrap_or(i64::MAX),
                i64::try_from(offset).unwrap_or(i64::MAX)
            ],
            |r| {
                Ok(ListenSession {
                    id: r.get(0)?,
                    book_id: r.get::<_, i64>(1)?.max(0) as u64,
                    started_ms: r.get(2)?,
                    updated_ms: r.get(3)?,
                    listened_ms: r.get::<_, i64>(4)?.max(0) as u64,
                    start_pos_ms: r.get::<_, i64>(5)?.max(0) as u64,
                    end_pos_ms: r.get::<_, i64>(6)?.max(0) as u64,
                    device: r.get(7)?,
                    source: r.get(8)?,
                })
            },
        );
        match rows {
            Ok(r) => (r.flatten().collect(), usize::try_from(total).unwrap_or(0)),
            Err(_) => (Vec::new(), 0),
        }
    }

    fn session(&self, user: &str, id: &str) -> Option<ListenSession> {
        self.lock()
            .query_row(
                "SELECT id, book_id, started_ms, updated_ms, listened_ms, start_pos_ms, end_pos_ms,
                        device, source FROM audio_session WHERE user = ?1 AND id = ?2",
                params![user, id],
                |r| {
                    Ok(ListenSession {
                        id: r.get(0)?,
                        book_id: r.get::<_, i64>(1)?.max(0) as u64,
                        started_ms: r.get(2)?,
                        updated_ms: r.get(3)?,
                        listened_ms: r.get::<_, i64>(4)?.max(0) as u64,
                        start_pos_ms: r.get::<_, i64>(5)?.max(0) as u64,
                        end_pos_ms: r.get::<_, i64>(6)?.max(0) as u64,
                        device: r.get(7)?,
                        source: r.get(8)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }
}

fn state_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<ListenState> {
    Ok(ListenState {
        position_ms: r.get::<_, i64>(0)?.max(0) as u64,
        speed: r.get::<_, f64>(1)? as f32,
        finished: r.get::<_, i64>(2)? != 0,
        updated_ms: r.get(3)?,
        device: r.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(pos: u64, at: i64) -> ListenState {
        ListenState {
            position_ms: pos,
            speed: 1.25,
            finished: false,
            updated_ms: at,
            device: "phone".into(),
        }
    }

    fn bm(id: &str, pos: u64) -> ListenBookmark {
        ListenBookmark {
            id: id.into(),
            position_ms: pos,
            note: format!("note {id}"),
            created_ms: 5,
        }
    }

    fn sess(id: &str, book: u64, listened: u64) -> ListenSession {
        ListenSession {
            id: id.into(),
            book_id: book,
            started_ms: 10,
            updated_ms: 20,
            listened_ms: listened,
            start_pos_ms: 100,
            end_pos_ms: 200,
            device: "d".into(),
            source: "abs".into(),
        }
    }

    #[test]
    fn a_state_is_kept_per_user_and_book_and_replaced_by_the_next_write() {
        let s = SqliteStore::open_in_memory().unwrap();
        assert!(s.state("", 1).is_none());
        s.put_state("", 1, &st(1000, 1)).unwrap();
        s.put_state("bookx", 1, &st(5000, 2)).unwrap();
        s.put_state("", 2, &st(7, 3)).unwrap();
        assert_eq!(s.state("", 1).unwrap(), st(1000, 1));
        assert_eq!(s.state("bookx", 1).unwrap().position_ms, 5000);
        let mut next = st(2000, 9);
        next.finished = true;
        s.put_state("", 1, &next).unwrap();
        assert_eq!(s.state("", 1).unwrap(), next);
        let all = s.all_states("");
        assert_eq!(all.iter().map(|(i, _)| *i).collect::<Vec<_>>(), [1, 2]);
        assert!(s.all_states("nobody").is_empty());
    }

    #[test]
    fn a_nonsense_speed_is_stored_as_normal_speed_and_huge_numbers_do_not_wrap() {
        let s = SqliteStore::open_in_memory().unwrap();
        for bad in [f32::NAN, 0.0, -2.0, f32::INFINITY] {
            let mut x = st(u64::MAX, 1);
            x.speed = bad;
            s.put_state("", 1, &x).unwrap();
            let got = s.state("", 1).unwrap();
            assert_eq!(got.speed, 1.0);
            assert_eq!(got.position_ms, i64::MAX as u64);
        }
    }

    #[test]
    fn keys_that_are_too_long_or_empty_are_refused() {
        let s = SqliteStore::open_in_memory().unwrap();
        let long = "x".repeat(LISTEN_MAX_KEY + 1);
        assert!(s.put_state(&long, 1, &st(1, 1)).is_err());
        let mut d = st(1, 1);
        d.device = long.clone();
        assert!(s.put_state("", 1, &d).is_err());
        assert!(s.put_bookmark("", 1, &bm("", 1)).is_err());
        assert!(s.put_bookmark("", 1, &bm(&long, 1)).is_err());
        assert!(s.put_session("", &sess("", 1, 1)).is_err());
        let mut x = sess("a", 1, 1);
        x.source = long;
        assert!(s.put_session("", &x).is_err());
        assert!(s.all_states("").is_empty());
    }

    #[test]
    fn bookmarks_are_sorted_replaced_by_id_capped_and_removed() {
        let s = SqliteStore::open_in_memory().unwrap();
        s.put_bookmark("", 1, &bm("b", 900)).unwrap();
        s.put_bookmark("", 1, &bm("a", 100)).unwrap();
        s.put_bookmark("u", 1, &bm("a", 5)).unwrap();
        let l = s.bookmarks("", 1);
        assert_eq!(
            l.iter().map(|b| b.id.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        let mut again = bm("a", 300);
        again.note = "n".repeat(LISTEN_MAX_NOTE + 50);
        s.put_bookmark("", 1, &again).unwrap();
        let l = s.bookmarks("", 1);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].position_ms, 300);
        assert_eq!(l[0].note.chars().count(), LISTEN_MAX_NOTE);
        assert!(s.remove_bookmark("", 1, "a").unwrap());
        assert!(!s.remove_bookmark("", 1, "a").unwrap());
        assert_eq!(
            s.bookmarks("u", 1).len(),
            1,
            "another user's list is untouched"
        );
        for i in 0..LISTEN_MAX_BOOKMARKS {
            s.put_bookmark("full", 2, &bm(&format!("m{i}"), i as u64))
                .unwrap();
        }
        assert!(s.put_bookmark("full", 2, &bm("one-more", 1)).is_err());
        s.put_bookmark("full", 2, &bm("m0", 77)).unwrap();
        assert_eq!(s.bookmarks("full", 2).len(), LISTEN_MAX_BOOKMARKS);
    }

    #[test]
    fn a_session_id_is_updated_not_duplicated_and_belongs_to_its_user() {
        let s = SqliteStore::open_in_memory().unwrap();
        assert!(s.session("", "s1").is_none());
        s.put_session("", &sess("s1", 1, 1000)).unwrap();
        s.put_session("", &sess("s1", 1, 5000)).unwrap();
        s.put_session("other", &sess("s1", 2, 9)).unwrap();
        assert_eq!(s.session("", "s1").unwrap().listened_ms, 5000);
        assert_eq!(s.session("other", "s1").unwrap().book_id, 2);
        let n: i64 = s
            .lock()
            .query_row("SELECT count(*) FROM audio_session", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 2);
    }
}

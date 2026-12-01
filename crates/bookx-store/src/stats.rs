//! Statistics of listening in the database (schema v13): the sessions, the books finished and the settings and goals of a
//! scope (`audio`), replacing `listening.json`. No foreign key to `books`: a book that is removed keeps its history.
//!
//! A session row is identified by (scope, book, start); the player writes only the session it just changed (a new one, or
//! the one a short pause was merged into), never the whole history.

use anyhow::{Result, bail};
use bookx_core::contracts::{LISTEN_MAX_KEY, ListenStatsStore, StatsFinishedRow, StatsSessionRow};
use rusqlite::{Connection, OptionalExtension, params};

use crate::store::SqliteStore;

/// The longest settings text kept (bytes).
const SETTINGS_MAX: usize = 4096;

pub(crate) fn migrate_v13(tx: &Connection) -> Result<()> {
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS stats_session(
             scope TEXT NOT NULL,
             book TEXT NOT NULL,
             start_ms INTEGER NOT NULL,
             end_ms INTEGER NOT NULL,
             pages INTEGER NOT NULL,
             words INTEGER NOT NULL,
             characters INTEGER NOT NULL,
             start_pos REAL NOT NULL,
             end_pos REAL NOT NULL,
             PRIMARY KEY (scope, book, start_ms)
         );
         CREATE TABLE IF NOT EXISTS stats_finished(
             scope TEXT NOT NULL,
             book TEXT NOT NULL,
             date TEXT NOT NULL,
             PRIMARY KEY (scope, book)
         );
         CREATE TABLE IF NOT EXISTS stats_setting(
             scope TEXT PRIMARY KEY,
             json TEXT NOT NULL
         );
         DROP INDEX IF EXISTS stats_session_time;
         CREATE INDEX stats_session_time ON stats_session(scope, start_ms);",
    )?;
    Ok(())
}

fn check(scope: &str, book: &str) -> Result<()> {
    if scope.is_empty()
        || scope.len() > LISTEN_MAX_KEY
        || book.is_empty()
        || book.len() > LISTEN_MAX_KEY
    {
        bail!("a statistics row needs a scope and a book of at most {LISTEN_MAX_KEY} bytes");
    }
    Ok(())
}

fn put_session(conn: &Connection, scope: &str, r: &StatsSessionRow) -> Result<()> {
    check(scope, &r.book)?;
    if r.end_ms < r.start_ms || !r.start_pos.is_finite() || !r.end_pos.is_finite() {
        bail!("not a valid session");
    }
    conn.execute(
        "INSERT INTO stats_session(scope, book, start_ms, end_ms, pages, words, characters, start_pos, end_pos)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(scope, book, start_ms) DO UPDATE SET end_ms = excluded.end_ms, pages = excluded.pages,
             words = excluded.words, characters = excluded.characters, start_pos = excluded.start_pos,
             end_pos = excluded.end_pos",
        params![
            scope,
            r.book,
            r.start_ms,
            r.end_ms,
            r.pages,
            i64::try_from(r.words).unwrap_or(i64::MAX),
            i64::try_from(r.characters).unwrap_or(i64::MAX),
            r.start_pos,
            r.end_pos
        ],
    )?;
    Ok(())
}

fn put_finished(conn: &Connection, scope: &str, r: &StatsFinishedRow) -> Result<()> {
    check(scope, &r.book)?;
    if r.date.len() != 10 {
        bail!("a date is written YYYY-MM-DD");
    }
    conn.execute(
        "INSERT INTO stats_finished(scope, book, date) VALUES(?1, ?2, ?3)
         ON CONFLICT(scope, book) DO UPDATE SET date = excluded.date",
        params![scope, r.book, r.date],
    )?;
    Ok(())
}

fn put_settings(conn: &Connection, scope: &str, json: &str) -> Result<()> {
    if scope.is_empty() || scope.len() > LISTEN_MAX_KEY || json.len() > SETTINGS_MAX {
        bail!("the statistics settings are too long");
    }
    conn.execute(
        "INSERT INTO stats_setting(scope, json) VALUES(?1, ?2) ON CONFLICT(scope) DO UPDATE SET json = excluded.json",
        params![scope, json],
    )?;
    Ok(())
}

impl ListenStatsStore for SqliteStore {
    fn stats_sessions(&self, scope: &str) -> Vec<StatsSessionRow> {
        let conn = self.lock();
        let Ok(mut st) = conn.prepare(
            "SELECT book, start_ms, end_ms, pages, words, characters, start_pos, end_pos FROM stats_session
             WHERE scope = ?1 ORDER BY start_ms, book",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map([scope], |r| {
            Ok(StatsSessionRow {
                book: r.get(0)?,
                start_ms: r.get(1)?,
                end_ms: r.get(2)?,
                pages: r.get(3)?,
                words: u64::try_from(r.get::<_, i64>(4)?).unwrap_or(0),
                characters: u64::try_from(r.get::<_, i64>(5)?).unwrap_or(0),
                start_pos: r.get(6)?,
                end_pos: r.get(7)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    fn stats_finished(&self, scope: &str) -> Vec<StatsFinishedRow> {
        let conn = self.lock();
        let Ok(mut st) = conn
            .prepare("SELECT book, date FROM stats_finished WHERE scope = ?1 ORDER BY date, book")
        else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map([scope], |r| {
            Ok(StatsFinishedRow {
                book: r.get(0)?,
                date: r.get(1)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    fn stats_settings(&self, scope: &str) -> Option<String> {
        self.lock()
            .query_row(
                "SELECT json FROM stats_setting WHERE scope = ?1",
                [scope],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    fn put_stats_session(&self, scope: &str, row: &StatsSessionRow) -> Result<()> {
        put_session(&self.lock(), scope, row)
    }

    fn put_stats_finished(&self, scope: &str, row: &StatsFinishedRow) -> Result<()> {
        put_finished(&self.lock(), scope, row)
    }

    fn put_stats_settings(&self, scope: &str, json: &str) -> Result<()> {
        put_settings(&self.lock(), scope, json)
    }

    fn put_stats_all(
        &self,
        scope: &str,
        sessions: &[StatsSessionRow],
        finished: &[StatsFinishedRow],
        settings: Option<&str>,
    ) -> Result<()> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for s in sessions {
            put_session(&tx, scope, s)?;
        }
        for f in finished {
            put_finished(&tx, scope, f)?;
        }
        if let Some(j) = settings {
            put_settings(&tx, scope, j)?;
        }
        tx.commit()?;
        Ok(())
    }
}

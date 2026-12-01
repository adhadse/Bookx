//! The statistics of listening in the catalogue's database ([`ListenStatsStore`], scope [`SCOPE`]), replacing
//! `listening.json`. The player keeps a [`StatsStore`] in memory (the arithmetic of sessions, merging and days is the one
//! of the reading statistics) and writes **only the row it changed** to the database; there is no second copy to keep in
//! step. An old `listening.json` is read once by [`import_json`], written to the database in one transaction, checked, and
//! renamed to `listening.json.migrated` (nothing is deleted).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use bookx_core::contracts::{ListenStatsStore, StatsFinishedRow, StatsSessionRow};
use bookx_lookup::stats::{FinishedBook, Goals, RecordOutcome, Session, StatsConfig, StatsStore};
use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use serde::{Deserialize, Serialize};

/// The scope of the listening of the player at this computer.
pub const SCOPE: &str = "audio";

#[derive(Serialize, Deserialize, Default)]
struct Settings {
    config: Option<StatsConfig>,
    goals: Option<Goals>,
}

fn ms(t: DateTime<Utc>) -> i64 {
    t.timestamp_millis()
}

fn time(ms: i64) -> DateTime<Utc> {
    Utc.timestamp_millis_opt(ms).single().unwrap_or_default()
}

fn to_row(s: &Session) -> StatsSessionRow {
    StatsSessionRow {
        book: s.book_id.clone(),
        start_ms: ms(s.start),
        end_ms: ms(s.end),
        pages: s.pages,
        words: s.words,
        characters: s.characters,
        start_pos: s.start_pos,
        end_pos: s.end_pos,
    }
}

fn to_session(r: StatsSessionRow) -> Session {
    Session {
        book_id: r.book,
        start: time(r.start_ms),
        end: time(r.end_ms),
        pages: r.pages,
        words: r.words,
        characters: r.characters,
        start_pos: r.start_pos,
        end_pos: r.end_pos,
    }
}

fn settings_json(s: &StatsStore) -> Result<String> {
    Ok(serde_json::to_string(&Settings {
        config: Some(s.config.clone()),
        goals: Some(s.goals),
    })?)
}

/// What the database holds; an empty database gives an empty store with the default settings. A damaged settings text
/// is ignored (the defaults are used), never fatal.
pub fn load(store: &dyn ListenStatsStore) -> StatsStore {
    let settings: Settings = store
        .stats_settings(SCOPE)
        .and_then(|j| serde_json::from_str(&j).ok())
        .unwrap_or_default();
    let config = settings
        .config
        .filter(|c| c.validate().is_ok())
        .unwrap_or_default();
    let finished = store
        .stats_finished(SCOPE)
        .into_iter()
        .filter_map(|f| {
            Some(FinishedBook {
                book_id: f.book,
                date: NaiveDate::parse_from_str(&f.date, "%Y-%m-%d").ok()?,
            })
        })
        .collect();
    let sessions = store
        .stats_sessions(SCOPE)
        .into_iter()
        .map(to_session)
        .collect();
    StatsStore::from_parts(
        config.clone(),
        settings.goals.unwrap_or_default(),
        sessions,
        finished,
    )
    .or_else(|_| StatsStore::new(StatsConfig::default()))
    .unwrap_or_default()
}

/// Records a session in memory and writes the row it changed (a new one, or the one it was merged into).
pub fn record(
    db: &dyn ListenStatsStore,
    stats: &mut StatsStore,
    s: Session,
) -> Result<RecordOutcome> {
    let (book, start) = (s.book_id.clone(), s.start);
    let outcome = stats.record(s)?;
    let changed = match outcome {
        RecordOutcome::Ignored => None,
        RecordOutcome::Recorded => stats
            .sessions()
            .iter()
            .find(|p| p.book_id == book && p.start == start),
        RecordOutcome::Merged => stats
            .sessions()
            .iter()
            .filter(|p| p.book_id == book)
            .max_by_key(|p| p.start),
    };
    if let Some(p) = changed {
        db.put_stats_session(SCOPE, &to_row(p))?;
    }
    Ok(outcome)
}

/// Marks a book finished on a day, in memory and in the database.
pub fn mark_finished(
    db: &dyn ListenStatsStore,
    stats: &mut StatsStore,
    book_id: &str,
    date: NaiveDate,
) -> Result<()> {
    stats.mark_finished(book_id, date);
    db.put_stats_finished(
        SCOPE,
        &StatsFinishedRow {
            book: book_id.to_string(),
            date: date.format("%Y-%m-%d").to_string(),
        },
    )
}

/// Saves the settings and goals.
pub fn save_settings(db: &dyn ListenStatsStore, stats: &StatsStore) -> Result<()> {
    db.put_stats_settings(SCOPE, &settings_json(stats)?)
}

/// What [`import_json`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
    /// There is no old file.
    NoFile,
    /// The file could not be read: it was renamed to `.corrupt` and nothing was written.
    Unreadable(PathBuf),
    /// Written to the database and renamed to the given path.
    Done {
        sessions: usize,
        finished: usize,
        kept_as: PathBuf,
    },
}

fn aside(path: &Path, suffix: &str) -> PathBuf {
    let base = path.with_file_name(format!(
        "{}{suffix}",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default()
    ));
    if !base.exists() {
        return base;
    }
    (1..)
        .map(|n| {
            path.with_file_name(format!(
                "{}{suffix}.{n}",
                path.file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default()
            ))
        })
        .find(|p| !p.exists())
        .unwrap_or(base)
}

/// Imports the old `listening.json` once. Rows already in the database stay (a session is replaced by the same session of
/// the file, nothing is removed); the settings of the database win when it has some. The file is renamed only after the
/// database was written and counted, and a failure leaves it where it is.
pub fn import_json(db: &dyn ListenStatsStore, path: &Path) -> Result<Imported> {
    if !path.is_file() {
        return Ok(Imported::NoFile);
    }
    let old = match StatsStore::load(path) {
        Ok(s) => s,
        Err(_) => {
            let to = aside(path, ".corrupt");
            std::fs::rename(path, &to)
                .with_context(|| format!("cannot move {} aside", path.display()))?;
            return Ok(Imported::Unreadable(to));
        }
    };
    let sessions: Vec<StatsSessionRow> = old.sessions().iter().map(to_row).collect();
    let finished: Vec<StatsFinishedRow> = old
        .finished()
        .iter()
        .map(|f| StatsFinishedRow {
            book: f.book_id.clone(),
            date: f.date.format("%Y-%m-%d").to_string(),
        })
        .collect();
    let settings = if db.stats_settings(SCOPE).is_none() {
        Some(settings_json(&old)?)
    } else {
        None
    };
    db.put_stats_all(SCOPE, &sessions, &finished, settings.as_deref())?;
    // every session and finished book of the file must be in the database now
    let have = db.stats_sessions(SCOPE);
    let missing = sessions
        .iter()
        .filter(|r| {
            !have
                .iter()
                .any(|h| h.book == r.book && h.start_ms == r.start_ms)
        })
        .count();
    let have_f = db.stats_finished(SCOPE);
    let missing_f = finished
        .iter()
        .filter(|r| !have_f.iter().any(|h| h.book == r.book))
        .count();
    if missing + missing_f > 0 {
        bail!(
            "the import of {} is incomplete ({missing} sessions, {missing_f} books missing): the file was kept",
            path.display()
        );
    }
    let kept_as = aside(path, ".migrated");
    std::fs::rename(path, &kept_as).with_context(|| format!("cannot rename {}", path.display()))?;
    Ok(Imported::Done {
        sessions: sessions.len(),
        finished: finished.len(),
        kept_as,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_store::SqliteStore;
    use chrono::Duration;

    fn db() -> (SqliteStore, PathBuf) {
        let d = std::env::temp_dir().join(format!("bookx-lstats-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        (SqliteStore::open(&d.join("lib.db")).unwrap(), d)
    }

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 11, 20, 8, 0, 0).unwrap()
    }

    fn session(book: &str, start: DateTime<Utc>, secs: i64) -> Session {
        Session {
            book_id: book.into(),
            start,
            end: start + Duration::seconds(secs),
            pages: 0,
            words: 0,
            characters: 0,
            start_pos: 0.1,
            end_pos: 0.2,
        }
    }

    #[test]
    fn a_session_is_one_row_and_a_merged_one_replaces_its_row() {
        let (s, d) = db();
        let mut st = load(&s);
        assert!(st.sessions().is_empty());
        assert_eq!(
            record(&s, &mut st, session("7", t0(), 600)).unwrap(),
            RecordOutcome::Recorded
        );
        assert_eq!(s.stats_sessions(SCOPE).len(), 1);
        // a pause of ten seconds: merged into the first, the row grows, no second row
        assert_eq!(
            record(
                &s,
                &mut st,
                session("7", t0() + Duration::seconds(610), 300)
            )
            .unwrap(),
            RecordOutcome::Merged
        );
        let rows = s.stats_sessions(SCOPE);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].end_ms - rows[0].start_ms, 910_000);
        // too short: nothing is written; another book: its own row
        assert_eq!(
            record(&s, &mut st, session("7", t0() + Duration::hours(3), 2)).unwrap(),
            RecordOutcome::Ignored
        );
        record(&s, &mut st, session("9", t0() + Duration::hours(4), 120)).unwrap();
        assert_eq!(s.stats_sessions(SCOPE).len(), 2);
        // what comes back is what was in memory
        let again = load(&s);
        assert_eq!(again.sessions(), st.sessions());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn finished_books_and_the_settings_are_kept() {
        let (s, d) = db();
        let mut st = load(&s);
        mark_finished(
            &s,
            &mut st,
            "7",
            NaiveDate::from_ymd_opt(2026, 11, 21).unwrap(),
        )
        .unwrap();
        mark_finished(
            &s,
            &mut st,
            "7",
            NaiveDate::from_ymd_opt(2026, 11, 22).unwrap(),
        )
        .unwrap();
        st.config.min_session_secs = 9;
        st.goals.daily_minutes = Some(30);
        save_settings(&s, &st).unwrap();
        let back = load(&s);
        assert_eq!(
            back.finished().len(),
            1,
            "one entry per book, the later date"
        );
        assert_eq!(
            back.finished()[0].date,
            NaiveDate::from_ymd_opt(2026, 11, 22).unwrap()
        );
        assert_eq!(
            (back.config.min_session_secs, back.goals.daily_minutes),
            (9, Some(30))
        );
        // damaged or invalid settings give the defaults, not a failure
        s.put_stats_settings(SCOPE, "{not json").unwrap();
        assert_eq!(load(&s).config, StatsConfig::default());
        s.put_stats_settings(
            SCOPE,
            r#"{"config":{"min_session_secs":-5,"merge_gap_secs":1,"day_start_minutes":0}}"#,
        )
        .unwrap();
        assert_eq!(load(&s).config, StatsConfig::default());
        let _ = std::fs::remove_dir_all(d);
    }

    fn old_file(d: &Path) -> (PathBuf, StatsStore) {
        let mut st = StatsStore::new(StatsConfig {
            min_session_secs: 7,
            merge_gap_secs: 30,
            day_start_minutes: 120,
        })
        .unwrap();
        st.goals.yearly_books = Some(12);
        for i in 0..40 {
            st.record(session(
                &format!("{}", i % 5),
                t0() + Duration::hours(i * 2),
                300 + i,
            ))
            .unwrap();
        }
        st.mark_finished("3", NaiveDate::from_ymd_opt(2026, 10, 1).unwrap());
        let p = d.join("listening.json");
        st.save(&p).unwrap();
        (p, st)
    }

    #[test]
    fn the_old_file_is_imported_once_loses_nothing_and_is_kept_renamed() {
        let (s, d) = db();
        let (p, old) = old_file(&d);
        let before = std::fs::read(&p).unwrap();
        let out = import_json(&s, &p).unwrap();
        let Imported::Done {
            sessions,
            finished,
            kept_as,
        } = out
        else {
            panic!("{out:?}")
        };
        assert_eq!((sessions, finished), (old.sessions().len(), 1));
        assert!(!p.exists());
        assert!(
            kept_as
                .to_string_lossy()
                .ends_with("listening.json.migrated")
        );
        assert_eq!(
            std::fs::read(&kept_as).unwrap(),
            before,
            "the file is only renamed"
        );
        let now = load(&s);
        assert_eq!(now.sessions(), old.sessions());
        assert_eq!(now.finished(), old.finished());
        assert_eq!(
            (now.config.clone(), now.goals),
            (old.config.clone(), old.goals)
        );
        // the same numbers come out of the statistics arithmetic
        assert_eq!(now.daily(&Utc), old.daily(&Utc));
        // once: nothing happens again, and a file that appears later is imported without duplicates and with a fresh name
        assert_eq!(import_json(&s, &p).unwrap(), Imported::NoFile);
        old.save(&p).unwrap();
        let Imported::Done {
            kept_as: second, ..
        } = import_json(&s, &p).unwrap()
        else {
            panic!()
        };
        assert!(
            second.to_string_lossy().ends_with(".migrated.1"),
            "{second:?}"
        );
        assert!(kept_as.exists());
        assert_eq!(
            s.stats_sessions(SCOPE).len(),
            old.sessions().len(),
            "no duplicates"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn what_the_database_has_is_kept_and_its_settings_win() {
        let (s, d) = db();
        let mut mine = StatsStore::new(StatsConfig {
            min_session_secs: 3,
            ..StatsConfig::default()
        })
        .unwrap();
        record(
            &s,
            &mut mine,
            session("new", t0() + Duration::days(30), 500),
        )
        .unwrap();
        save_settings(&s, &mine).unwrap();
        let (p, old) = old_file(&d);
        import_json(&s, &p).unwrap();
        let now = load(&s);
        assert_eq!(now.sessions().len(), old.sessions().len() + 1);
        assert!(now.sessions().iter().any(|x| x.book_id == "new"));
        assert_eq!(
            now.config.min_session_secs, 3,
            "the settings of the database stay"
        );
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside_and_one_with_a_bad_row_changes_nothing() {
        let (s, d) = db();
        let p = d.join("listening.json");
        std::fs::write(&p, "{this is not json").unwrap();
        let Imported::Unreadable(to) = import_json(&s, &p).unwrap() else {
            panic!()
        };
        assert!(
            to.to_string_lossy().ends_with("listening.json.corrupt") && to.exists() && !p.exists()
        );
        assert!(s.stats_sessions(SCOPE).is_empty());
        // one session ends before it starts: the import fails as a whole, the file stays, the database is untouched
        let (p, _) = old_file(&d);
        let text = std::fs::read_to_string(&p).unwrap();
        let broken = text.replacen("\"end\": \"2026-11-20T08:", "\"end\": \"2026-11-19T08:", 1);
        assert_ne!(broken, text);
        std::fs::write(&p, broken).unwrap();
        assert!(import_json(&s, &p).is_err());
        assert!(p.exists(), "kept where it was");
        assert!(
            s.stats_sessions(SCOPE).is_empty() && s.stats_finished(SCOPE).is_empty(),
            "all or nothing"
        );
        let _ = std::fs::remove_dir_all(d);
    }
}

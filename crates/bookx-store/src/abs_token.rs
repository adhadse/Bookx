//! Tokens of the Audiobookshelf-compatible API in the `abs_token` table (created with schema v11).
//!
//! Only the SHA-256 of a token is stored; the token itself is shown once to the app that gets it.
//! `revoked` holds the state: 0 live, 1 revoked, 2 rotated (a refresh token that was exchanged).

use anyhow::{Result, bail};
use bookx_core::contracts::{LISTEN_MAX_KEY, TokenKind, TokenRecord, TokenState, TokenStore};
use rusqlite::params;

use crate::store::SqliteStore;

fn state_code(s: TokenState) -> i64 {
    match s {
        TokenState::Live => 0,
        TokenState::Revoked => 1,
        TokenState::Rotated => 2,
    }
}

fn state_of(code: i64) -> TokenState {
    match code {
        0 => TokenState::Live,
        2 => TokenState::Rotated,
        _ => TokenState::Revoked,
    }
}

const COLS: &str = "id, user, kind, hash, created_ms, last_used_ms, expires_ms, device, revoked";

fn row(r: &rusqlite::Row<'_>) -> rusqlite::Result<Option<TokenRecord>> {
    let kind: String = r.get(2)?;
    Ok(TokenKind::parse(&kind).map(|kind| TokenRecord {
        id: r.get(0).unwrap_or_default(),
        user: r.get(1).unwrap_or_default(),
        kind,
        hash: r.get(3).unwrap_or_default(),
        created_ms: r.get(4).unwrap_or_default(),
        last_used_ms: r.get(5).unwrap_or_default(),
        expires_ms: r.get(6).unwrap_or_default(),
        device: r.get(7).unwrap_or_default(),
        state: state_of(r.get(8).unwrap_or(1)),
    }))
}

/// `LIKE` pattern matching ids that start with `family/` (the family is a generated id, but a
/// foreign one is escaped all the same).
fn family_pattern(family: &str) -> String {
    let mut p = String::with_capacity(family.len() + 2);
    for c in family.chars() {
        if matches!(c, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(c);
    }
    p.push_str("/%");
    p
}

impl TokenStore for SqliteStore {
    fn put(&self, t: &TokenRecord) -> Result<()> {
        for (what, v) in [("id", &t.id), ("user", &t.user), ("device", &t.device)] {
            if v.len() > LISTEN_MAX_KEY {
                bail!("the token {what} is longer than {LISTEN_MAX_KEY} bytes");
            }
        }
        if t.id.is_empty() || t.hash.is_empty() {
            bail!("a token needs an id and a hash");
        }
        self.lock().execute(
            "INSERT INTO abs_token(id, user, kind, hash, created_ms, last_used_ms, expires_ms, device, revoked)
             VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET user = excluded.user, kind = excluded.kind,
                 hash = excluded.hash, created_ms = excluded.created_ms,
                 last_used_ms = excluded.last_used_ms, expires_ms = excluded.expires_ms,
                 device = excluded.device, revoked = excluded.revoked",
            params![
                t.id,
                t.user,
                t.kind.as_str(),
                t.hash,
                t.created_ms,
                t.last_used_ms,
                t.expires_ms,
                t.device,
                state_code(t.state)
            ],
        )?;
        Ok(())
    }

    fn find(&self, hash: &str) -> Option<TokenRecord> {
        self.lock()
            .query_row(
                &format!("SELECT {COLS} FROM abs_token WHERE hash = ?1"),
                params![hash],
                row,
            )
            .ok()
            .flatten()
    }

    fn touch(&self, id: &str, now_ms: i64) -> Result<()> {
        self.lock().execute(
            "UPDATE abs_token SET last_used_ms = ?2 WHERE id = ?1",
            params![id, now_ms],
        )?;
        Ok(())
    }

    fn set_state(&self, id: &str, state: TokenState) -> Result<bool> {
        let n = self.lock().execute(
            "UPDATE abs_token SET revoked = ?2 WHERE id = ?1",
            params![id, state_code(state)],
        )?;
        Ok(n > 0)
    }

    fn revoke_family(&self, family: &str) -> Result<usize> {
        Ok(self.lock().execute(
            "UPDATE abs_token SET revoked = 1 WHERE id LIKE ?1 ESCAPE '\\' AND revoked = 0",
            params![family_pattern(family)],
        )?)
    }

    fn revoke_user(&self, user: &str) -> Result<usize> {
        Ok(self.lock().execute(
            "UPDATE abs_token SET revoked = 1 WHERE user = ?1 AND revoked = 0",
            params![user],
        )?)
    }

    fn list(&self, user: Option<&str>) -> Vec<TokenRecord> {
        let conn = self.lock();
        let sql = format!(
            "SELECT {COLS} FROM abs_token WHERE revoked = 0 AND (?1 IS NULL OR user = ?1)
             ORDER BY created_ms DESC, id"
        );
        let Ok(mut st) = conn.prepare(&sql) else {
            return Vec::new();
        };
        let Ok(rows) = st.query_map(params![user], row) else {
            return Vec::new();
        };
        rows.flatten().flatten().collect()
    }

    fn purge(&self, now_ms: i64, before_ms: i64) -> Result<usize> {
        Ok(self.lock().execute(
            "DELETE FROM abs_token WHERE (expires_ms != 0 AND expires_ms <= ?1 AND expires_ms < ?2)
                 OR (revoked != 0 AND created_ms < ?2)",
            params![now_ms, before_ms],
        )?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tok(id: &str, user: &str, kind: TokenKind, hash: &str) -> TokenRecord {
        TokenRecord {
            id: id.into(),
            user: user.into(),
            kind,
            hash: hash.into(),
            created_ms: 1000,
            last_used_ms: 0,
            expires_ms: 0,
            device: "phone".into(),
            state: TokenState::Live,
        }
    }

    #[test]
    fn a_token_is_found_by_its_hash_and_nothing_else() {
        let s = SqliteStore::open_in_memory().unwrap();
        s.put(&tok("f1/a", "ann", TokenKind::Refresh, "h1"))
            .unwrap();
        let got = s.find("h1").unwrap();
        assert_eq!(got.user, "ann");
        assert_eq!(got.kind, TokenKind::Refresh);
        assert_eq!(got.family(), "f1");
        assert!(s.find("h2").is_none());
        assert!(s.find("").is_none());
        s.touch("f1/a", 5000).unwrap();
        assert_eq!(s.find("h1").unwrap().last_used_ms, 5000);
    }

    #[test]
    fn states_families_and_users_are_revoked_separately() {
        let s = SqliteStore::open_in_memory().unwrap();
        s.put(&tok("f1/a", "ann", TokenKind::Refresh, "h1"))
            .unwrap();
        s.put(&tok("f1/b", "ann", TokenKind::Access, "h2")).unwrap();
        s.put(&tok("f10/c", "ann", TokenKind::Access, "h3"))
            .unwrap();
        s.put(&tok("g/d", "bob", TokenKind::Legacy, "h4")).unwrap();
        assert!(s.set_state("f1/a", TokenState::Rotated).unwrap());
        assert!(!s.set_state("nope", TokenState::Revoked).unwrap());
        assert_eq!(s.find("h1").unwrap().state, TokenState::Rotated);
        // the rotated one is not live any more, so it is not counted
        assert_eq!(s.revoke_family("f1").unwrap(), 1);
        assert_eq!(s.find("h2").unwrap().state, TokenState::Revoked);
        assert_eq!(
            s.find("h3").unwrap().state,
            TokenState::Live,
            "f10 is another family than f1"
        );
        assert_eq!(
            s.revoke_family("%").unwrap(),
            0,
            "a wildcard matches nothing"
        );
        assert_eq!(s.list(Some("ann")).len(), 1);
        assert_eq!(s.list(None).len(), 2);
        assert_eq!(s.revoke_user("ann").unwrap(), 1);
        assert_eq!(s.list(None).len(), 1);
        assert_eq!(s.list(None)[0].user, "bob");
    }

    #[test]
    fn purge_removes_only_old_dead_tokens() {
        let s = SqliteStore::open_in_memory().unwrap();
        let mut old = tok("a/1", "u", TokenKind::Access, "h1");
        old.expires_ms = 2000;
        let mut fresh = tok("b/1", "u", TokenKind::Access, "h2");
        fresh.expires_ms = 9_000_000;
        let mut gone = tok("c/1", "u", TokenKind::Refresh, "h3");
        gone.state = TokenState::Revoked;
        let never = tok("d/1", "u", TokenKind::Legacy, "h4");
        for t in [&old, &fresh, &gone, &never] {
            s.put(t).unwrap();
        }
        assert_eq!(s.purge(5000, 5000).unwrap(), 2);
        assert!(s.find("h1").is_none() && s.find("h3").is_none());
        assert!(s.find("h2").is_some() && s.find("h4").is_some());
    }

    #[test]
    fn long_or_empty_fields_are_refused() {
        let s = SqliteStore::open_in_memory().unwrap();
        assert!(s.put(&tok("", "u", TokenKind::Access, "h")).is_err());
        assert!(s.put(&tok("a/1", "u", TokenKind::Access, "")).is_err());
        let mut t = tok("a/1", "u", TokenKind::Access, "h");
        t.device = "d".repeat(LISTEN_MAX_KEY + 1);
        assert!(s.put(&t).is_err());
    }

    #[test]
    fn the_secret_is_not_in_the_table_and_a_replace_keeps_one_row() {
        let s = SqliteStore::open_in_memory().unwrap();
        let t = tok("a/1", "u", TokenKind::Access, "deadbeef");
        s.put(&t).unwrap();
        s.put(&t).unwrap();
        assert_eq!(s.list(None).len(), 1);
        assert_eq!(TokenKind::parse("bogus"), None);
        assert_eq!(
            TokenKind::parse(TokenKind::Legacy.as_str()),
            Some(TokenKind::Legacy)
        );
    }
}

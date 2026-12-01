//! A [`TokenStore`] in memory: for tests and for a server that does not keep logins across restarts.

use std::sync::Mutex;

use anyhow::Result;
use bookx_core::contracts::{
    ListenBookmark, ListenSession, ListenState, ListenStore, Playlist, PlaylistStore, TokenRecord,
    TokenState, TokenStore,
};

#[derive(Default)]
pub struct MemoryTokens(Mutex<Vec<TokenRecord>>);

impl MemoryTokens {
    pub fn new() -> MemoryTokens {
        MemoryTokens::default()
    }

    fn rows(&self) -> std::sync::MutexGuard<'_, Vec<TokenRecord>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Everything held, live or not (tests look for secrets in it).
    pub fn dump(&self) -> Vec<TokenRecord> {
        self.rows().clone()
    }
}

impl TokenStore for MemoryTokens {
    fn put(&self, t: &TokenRecord) -> Result<()> {
        let mut r = self.rows();
        match r.iter_mut().find(|x| x.id == t.id) {
            Some(x) => *x = t.clone(),
            None => r.push(t.clone()),
        }
        Ok(())
    }

    fn find(&self, hash: &str) -> Option<TokenRecord> {
        self.rows().iter().find(|t| t.hash == hash).cloned()
    }

    fn touch(&self, id: &str, now_ms: i64) -> Result<()> {
        if let Some(t) = self.rows().iter_mut().find(|t| t.id == id) {
            t.last_used_ms = now_ms;
        }
        Ok(())
    }

    fn set_state(&self, id: &str, state: TokenState) -> Result<bool> {
        Ok(self
            .rows()
            .iter_mut()
            .find(|t| t.id == id)
            .map(|t| t.state = state)
            .is_some())
    }

    fn revoke_family(&self, family: &str) -> Result<usize> {
        let mut n = 0;
        for t in self.rows().iter_mut() {
            if t.family() == family && t.state == TokenState::Live {
                t.state = TokenState::Revoked;
                n += 1;
            }
        }
        Ok(n)
    }

    fn revoke_user(&self, user: &str) -> Result<usize> {
        let mut n = 0;
        for t in self.rows().iter_mut() {
            if t.user == user && t.state == TokenState::Live {
                t.state = TokenState::Revoked;
                n += 1;
            }
        }
        Ok(n)
    }

    fn list(&self, user: Option<&str>) -> Vec<TokenRecord> {
        let mut v: Vec<TokenRecord> = self
            .rows()
            .iter()
            .filter(|t| t.state == TokenState::Live && user.is_none_or(|u| t.user == u))
            .cloned()
            .collect();
        v.sort_by_key(|t| std::cmp::Reverse(t.created_ms));
        v
    }

    fn purge(&self, now_ms: i64, before_ms: i64) -> Result<usize> {
        let mut r = self.rows();
        let n = r.len();
        r.retain(|t| {
            let dead_expired =
                t.expires_ms != 0 && t.expires_ms <= now_ms && t.expires_ms < before_ms;
            let dead_revoked = t.state != TokenState::Live && t.created_ms < before_ms;
            !(dead_expired || dead_revoked)
        });
        Ok(n - r.len())
    }
}

/// A [`ListenStore`] in memory, for tests.
#[derive(Default)]
pub struct MemoryListen {
    states: Mutex<std::collections::BTreeMap<(String, u64), ListenState>>,
    marks: Mutex<Vec<(String, u64, ListenBookmark)>>,
    sessions: Mutex<Vec<(String, ListenSession)>>,
}

impl MemoryListen {
    pub fn new() -> MemoryListen {
        MemoryListen::default()
    }

    /// Every session kept, with its user.
    pub fn sessions(&self) -> Vec<(String, ListenSession)> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }
}

impl ListenStore for MemoryListen {
    fn state(&self, user: &str, book: u64) -> Option<ListenState> {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(user.to_string(), book))
            .cloned()
    }

    fn put_state(&self, user: &str, book: u64, s: &ListenState) -> Result<()> {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert((user.to_string(), book), s.clone());
        Ok(())
    }

    fn all_states(&self, user: &str) -> Vec<(u64, ListenState)> {
        self.states
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|((u, _), _)| u == user)
            .map(|((_, b), s)| (*b, s.clone()))
            .collect()
    }

    fn bookmarks(&self, user: &str, book: u64) -> Vec<ListenBookmark> {
        let mut v: Vec<ListenBookmark> = self
            .marks
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(u, b, _)| u == user && *b == book)
            .map(|(_, _, m)| m.clone())
            .collect();
        v.sort_by_key(|m| m.position_ms);
        v
    }

    fn put_bookmark(&self, user: &str, book: u64, b: &ListenBookmark) -> Result<()> {
        let mut m = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        match m
            .iter_mut()
            .find(|(u, bk, x)| u == user && *bk == book && x.id == b.id)
        {
            Some(e) => e.2 = b.clone(),
            None => m.push((user.to_string(), book, b.clone())),
        }
        Ok(())
    }

    fn remove_bookmark(&self, user: &str, book: u64, id: &str) -> Result<bool> {
        let mut m = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.len();
        m.retain(|(u, bk, x)| !(u == user && *bk == book && x.id == id));
        Ok(m.len() != n)
    }

    fn put_session(&self, user: &str, s: &ListenSession) -> Result<()> {
        let mut v = self.sessions.lock().unwrap_or_else(|e| e.into_inner());
        match v.iter_mut().find(|(u, x)| u == user && x.id == s.id) {
            Some(e) => e.1 = s.clone(),
            None => v.push((user.to_string(), s.clone())),
        }
        Ok(())
    }

    fn sessions(&self, user: &str, limit: usize, offset: usize) -> (Vec<ListenSession>, usize) {
        let mut all: Vec<ListenSession> = self
            .sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(u, _)| u == user)
            .map(|(_, s)| s.clone())
            .collect();
        all.sort_by(|a, b| (b.updated_ms, &a.id).cmp(&(a.updated_ms, &b.id)));
        let total = all.len();
        (all.into_iter().skip(offset).take(limit).collect(), total)
    }

    fn session(&self, user: &str, id: &str) -> Option<ListenSession> {
        self.sessions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(u, x)| u == user && x.id == id)
            .map(|(_, s)| s.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_core::contracts::TokenKind;

    fn t(id: &str, user: &str) -> TokenRecord {
        TokenRecord {
            id: id.into(),
            user: user.into(),
            kind: TokenKind::Access,
            hash: format!("h-{id}"),
            created_ms: 10,
            last_used_ms: 0,
            expires_ms: 0,
            device: String::new(),
            state: TokenState::Live,
        }
    }

    #[test]
    fn it_keeps_replaces_revokes_and_purges() {
        let m = MemoryTokens::new();
        m.put(&t("f/1", "a")).unwrap();
        m.put(&t("f/2", "a")).unwrap();
        m.put(&t("g/1", "b")).unwrap();
        m.put(&t("g/1", "b")).unwrap();
        assert_eq!(m.dump().len(), 3);
        m.touch("g/1", 99).unwrap();
        assert_eq!(m.find("h-g/1").unwrap().last_used_ms, 99);
        assert!(m.set_state("g/1", TokenState::Rotated).unwrap());
        assert!(!m.set_state("zz", TokenState::Rotated).unwrap());
        assert_eq!(m.revoke_family("f").unwrap(), 2);
        assert_eq!(m.revoke_user("b").unwrap(), 0, "rotated is not live");
        assert!(m.list(None).is_empty());
        assert_eq!(m.purge(1000, 1000).unwrap(), 3);
        m.put(&t("h/1", "c")).unwrap();
        assert_eq!(m.list(Some("c")).len(), 1);
        assert_eq!(m.revoke_user("c").unwrap(), 1);
    }
}

/// A [`PlaylistStore`] in memory, for tests.
#[derive(Default)]
pub struct MemoryPlaylists(Mutex<Vec<Playlist>>);

impl MemoryPlaylists {
    pub fn new() -> MemoryPlaylists {
        MemoryPlaylists::default()
    }
}

impl PlaylistStore for MemoryPlaylists {
    fn playlists(&self, user: &str) -> Vec<Playlist> {
        let mut v: Vec<Playlist> = self
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|p| p.user == user)
            .cloned()
            .collect();
        v.sort_by(|a, b| (a.created_ms, &a.id).cmp(&(b.created_ms, &b.id)));
        v
    }

    fn playlist(&self, user: &str, id: &str) -> Option<Playlist> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|p| p.user == user && p.id == id)
            .cloned()
    }

    fn put_playlist(&self, p: &Playlist) -> Result<()> {
        if p.name.trim().is_empty() || p.books.len() > bookx_core::contracts::PLAYLIST_MAX_BOOKS {
            anyhow::bail!("not a valid playlist");
        }
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        match all.iter_mut().find(|x| x.id == p.id) {
            Some(x) if x.user != p.user => anyhow::bail!("the playlist belongs to another account"),
            Some(x) => *x = p.clone(),
            None => {
                if all.iter().filter(|x| x.user == p.user).count()
                    >= bookx_core::contracts::PLAYLIST_MAX
                {
                    anyhow::bail!("too many playlists");
                }
                all.push(p.clone());
            }
        }
        Ok(())
    }

    fn delete_playlist(&self, user: &str, id: &str) -> Result<bool> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = all.len();
        all.retain(|p| !(p.user == user && p.id == id));
        Ok(all.len() != n)
    }
}

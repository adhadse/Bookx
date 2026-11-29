//! Remembering results: a deep check of the same file on the same engine version is answered from memory.
//!
//! The key is the SHA-256 of the book file, the engine id and version and the options that change the verdict.
//! Only finished answers are kept (the book is fine, or the cause was found); budget-limited and
//! engine-unavailable results are never cached. The store is a trait: the library catalogue gets a SQLite table
//! in a later phase (schema v12); until then [`JsonFileStore`] (one file in the cache folder) and
//! [`MemoryStore`] implement it.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::diagnose::Options;
use crate::report::{Report, Verdict};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CacheKey {
    pub book_sha256: String,
    pub engine_id: String,
    pub engine_version: String,
    /// Options that change what a verdict means.
    pub options: String,
}

impl CacheKey {
    pub fn new(book_sha256: &str, engine_id: &str, engine_version: &str, opts: &Options) -> Self {
        CacheKey {
            book_sha256: book_sha256.to_string(),
            engine_id: engine_id.to_string(),
            engine_version: engine_version.to_string(),
            options: options_fingerprint(opts),
        }
    }

    pub fn id(&self) -> String {
        format!(
            "{}|{}|{}|{}",
            self.book_sha256, self.engine_id, self.engine_version, self.options
        )
    }
}

/// The options that matter for a verdict (the budget and the number of workers do not).
pub fn options_fingerprint(o: &Options) -> String {
    format!(
        "t{}-s{}-f{}",
        o.timeout.as_secs(),
        o.slow.factor,
        o.slow.floor_ms
    )
}

/// Only finished answers are worth keeping.
pub fn is_cacheable(r: &Report) -> bool {
    matches!(r.verdict, Verdict::Fine | Verdict::Problem) && r.complete && !r.flaky
}

pub trait ResultStore: Send + Sync {
    fn get(&self, key: &CacheKey) -> Option<Report>;
    fn put(&self, key: &CacheKey, report: &Report) -> Result<()>;
    fn forget(&self, key: &CacheKey) -> Result<()>;
}

#[derive(Debug, Default)]
pub struct MemoryStore {
    map: Mutex<BTreeMap<String, Report>>,
}

impl MemoryStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.map.lock().expect("store").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ResultStore for MemoryStore {
    fn get(&self, key: &CacheKey) -> Option<Report> {
        self.map.lock().expect("store").get(&key.id()).cloned()
    }

    fn put(&self, key: &CacheKey, report: &Report) -> Result<()> {
        if is_cacheable(report) {
            self.map
                .lock()
                .expect("store")
                .insert(key.id(), report.clone());
        }
        Ok(())
    }

    fn forget(&self, key: &CacheKey) -> Result<()> {
        self.map.lock().expect("store").remove(&key.id());
        Ok(())
    }
}

/// One JSON file; written atomically (temp file + rename). At most [`JsonFileStore::MAX_ENTRIES`] results.
#[derive(Debug)]
pub struct JsonFileStore {
    path: PathBuf,
    lock: Mutex<()>,
    max: usize,
}

#[derive(Default, Serialize, Deserialize)]
struct FileData {
    /// Insertion counter, so the oldest entries go first when the file is full.
    next: u64,
    entries: BTreeMap<String, (u64, Report)>,
}

impl JsonFileStore {
    pub const MAX_ENTRIES: usize = 2000;
    const MAX_FILE: u64 = 64 << 20;

    pub fn new(path: PathBuf) -> Self {
        JsonFileStore {
            path,
            lock: Mutex::new(()),
            max: Self::MAX_ENTRIES,
        }
    }

    /// A store that keeps fewer results (tests).
    pub fn with_max_entries(mut self, max: usize) -> Self {
        self.max = max.max(1);
        self
    }

    fn load(&self) -> FileData {
        let Ok(meta) = std::fs::metadata(&self.path) else {
            return FileData::default();
        };
        if meta.len() > Self::MAX_FILE {
            return FileData::default();
        }
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, data: &FileData) -> Result<()> {
        if let Some(dir) = self.path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = self
            .path
            .with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec(data)?).context("writing the result cache")?;
        std::fs::rename(&tmp, &self.path).context("replacing the result cache")?;
        Ok(())
    }
}

impl ResultStore for JsonFileStore {
    fn get(&self, key: &CacheKey) -> Option<Report> {
        let _g = self.lock.lock().expect("store");
        self.load().entries.get(&key.id()).map(|(_, r)| r.clone())
    }

    fn put(&self, key: &CacheKey, report: &Report) -> Result<()> {
        if !is_cacheable(report) {
            return Ok(());
        }
        let _g = self.lock.lock().expect("store");
        let mut d = self.load();
        d.next += 1;
        let n = d.next;
        d.entries.insert(key.id(), (n, report.clone()));
        while d.entries.len() > self.max {
            let oldest = d
                .entries
                .iter()
                .min_by_key(|(_, (n, _))| *n)
                .map(|(k, _)| k.clone());
            match oldest {
                Some(k) => {
                    d.entries.remove(&k);
                }
                None => break,
            }
        }
        self.save(&d)
    }

    fn forget(&self, key: &CacheKey) -> Result<()> {
        let _g = self.lock.lock().expect("store");
        let mut d = self.load();
        if d.entries.remove(&key.id()).is_some() {
            self.save(&d)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outcome::Outcome;

    fn report(verdict: Verdict, complete: bool) -> Report {
        Report {
            book_sha256: "a".into(),
            engine_id: "koreader".into(),
            engine_version: "v1".into(),
            engine_label: "K".into(),
            verdict,
            outcome: Outcome::Ok { pages: 1, ms: 1 },
            culprits: vec![],
            fixes: vec![],
            flaky: false,
            complete,
            probes: 1,
            elapsed_ms: 1,
            fix_outcome: None,
            notes: vec![],
        }
    }

    fn key(sha: &str, ver: &str) -> CacheKey {
        CacheKey::new(sha, "koreader", ver, &Options::new(std::env::temp_dir()))
    }

    #[test]
    fn key_changes_with_book_engine_version_and_options() {
        let a = key("s1", "v1");
        assert_ne!(a.id(), key("s2", "v1").id());
        assert_ne!(a.id(), key("s1", "v2").id());
        let mut o = Options::new(std::env::temp_dir());
        o.timeout = std::time::Duration::from_secs(30);
        assert_ne!(a.id(), CacheKey::new("s1", "koreader", "v1", &o).id());
        // the budget and the worker count do not matter
        let mut o = Options::new(std::env::temp_dir());
        o.max_probes = 7;
        o.jobs = 9;
        assert_eq!(a.id(), CacheKey::new("s1", "koreader", "v1", &o).id());
    }

    #[test]
    fn only_finished_answers_are_cached() {
        let s = MemoryStore::new();
        let k = key("s", "v");
        s.put(&k, &report(Verdict::Inconclusive, false)).unwrap();
        s.put(&k, &report(Verdict::Unavailable, true)).unwrap();
        let mut flaky = report(Verdict::Problem, true);
        flaky.flaky = true;
        s.put(&k, &flaky).unwrap();
        assert!(s.is_empty());
        s.put(&k, &report(Verdict::Fine, true)).unwrap();
        assert_eq!(s.get(&k).unwrap().verdict, Verdict::Fine);
        assert!(s.get(&key("s", "other")).is_none());
        s.forget(&k).unwrap();
        assert!(s.get(&k).is_none());
    }

    #[test]
    fn json_file_survives_restart_and_garbage() {
        let dir = std::env::temp_dir().join(format!("bookx-probe-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("deep-check.json");
        let k = key("s", "v");
        {
            let s = JsonFileStore::new(path.clone());
            assert!(s.get(&k).is_none());
            s.put(&k, &report(Verdict::Fine, true)).unwrap();
        }
        let s = JsonFileStore::new(path.clone());
        assert!(s.get(&k).is_some());
        std::fs::write(&path, b"not json {{{").unwrap();
        assert!(s.get(&k).is_none());
        s.put(&k, &report(Verdict::Fine, true)).unwrap();
        assert!(s.get(&k).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_file_is_bounded() {
        let dir = std::env::temp_dir().join(format!("bookx-probe-cachemax-{}", std::process::id()));
        let s = JsonFileStore::new(dir.join("c.json")).with_max_entries(20);
        for i in 0..25 {
            s.put(&key(&format!("s{i}"), "v"), &report(Verdict::Fine, true))
                .unwrap();
        }
        assert!(s.get(&key("s0", "v")).is_none(), "the oldest goes first");
        assert!(s.get(&key(&format!("s{}", 24), "v")).is_some());
        let _ = std::fs::remove_dir_all(dir);
    }
}

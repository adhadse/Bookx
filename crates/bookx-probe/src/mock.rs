//! A deterministic fake engine for tests, demos and the UI scenarios (`--engine mock`, `BOOKX_PROBE_ENGINE=mock`).
//!
//! It reads the book and decides from the text it finds: `BOOKX-PROBE-HANG` anywhere in any file is a hang,
//! `BOOKX-PROBE-CRASH` a crash (signal 11), `BOOKX-PROBE-SLOW` a very slow but successful open. No process is
//! started.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use bookx_core::archive::Archive;

use crate::cancel::Cancel;
use crate::engine::Engine;
use crate::outcome::{Limits, Outcome};

#[derive(Debug, Default)]
pub struct MockEngine {
    all_of: Vec<String>,
    unavailable: Option<String>,
    flaky_first: usize,
    calls: AtomicUsize,
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && hay.windows(needle.len()).any(|w| w == needle)
}

impl MockEngine {
    pub fn new() -> Self {
        Self::default()
    }

    /// Hangs only when every one of `markers` is present somewhere in the book.
    pub fn fail_when_all(mut self, markers: &[&str]) -> Self {
        self.all_of = markers.iter().map(|m| m.to_string()).collect();
        self
    }

    pub fn unavailable(mut self, reason: &str) -> Self {
        self.unavailable = Some(reason.to_string());
        self
    }

    /// The first `n` probes hang whatever the book contains.
    pub fn flaky_first(mut self, n: usize) -> Self {
        self.flaky_first = n;
        self
    }
}

impl Engine for MockEngine {
    fn id(&self) -> &str {
        "mock"
    }

    fn version(&self) -> String {
        "1".into()
    }

    fn label(&self) -> String {
        "the test engine".into()
    }

    fn probe(&self, epub: &Path, limits: &Limits, cancel: &Cancel) -> Outcome {
        let n = self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(r) = &self.unavailable {
            return Outcome::Unavailable { reason: r.clone() };
        }
        if cancel.is_cancelled() {
            return Outcome::Unavailable {
                reason: "cancelled".into(),
            };
        }
        let ms = limits.timeout.as_millis() as u64;
        if n < self.flaky_first {
            return Outcome::Timeout { ms };
        }
        let Ok(a) = Archive::open(epub) else {
            return Outcome::Crash {
                signal: None,
                code: Some(3),
                detail: "not a readable book".into(),
            };
        };
        let mut text: Vec<u8> = Vec::new();
        let mut size = 0usize;
        for name in a.names() {
            let d = a.get(name).unwrap_or_default();
            size += d.len();
            text.extend_from_slice(d);
            text.push(0);
        }
        if !self.all_of.is_empty() {
            return if self.all_of.iter().all(|m| contains(&text, m.as_bytes())) {
                Outcome::Timeout { ms }
            } else {
                Outcome::Ok {
                    pages: 1 + (size / 2000) as u32,
                    ms: 5,
                }
            };
        }
        if contains(&text, b"BOOKX-PROBE-HANG") {
            Outcome::Timeout { ms }
        } else if contains(&text, b"BOOKX-PROBE-CRASH") {
            Outcome::Crash {
                signal: Some(11),
                code: None,
                detail: String::new(),
            }
        } else if contains(&text, b"BOOKX-PROBE-SLOW") {
            Outcome::Ok {
                pages: 1,
                ms: 60_000,
            }
        } else {
            Outcome::Ok {
                pages: 1 + (size / 2000) as u32,
                ms: 5,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_editing::testepub::{self, clean_epub3, to_bytes};
    use std::time::Duration;

    fn probe(e: &MockEngine, marker: Option<&str>) -> Outcome {
        let mut f = clean_epub3();
        if let Some(m) = marker {
            testepub::set(&mut f, "OEBPS/ch1.xhtml", m.as_bytes().to_vec());
        }
        // unique per call: tests run in parallel threads of one process and share the pid
        static SEQ: AtomicUsize = AtomicUsize::new(0);
        let p = std::env::temp_dir().join(format!(
            "bookx-mock-{}-{}.epub",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::SeqCst)
        ));
        std::fs::write(&p, to_bytes(&f)).unwrap();
        let o = e.probe(
            &p,
            &Limits {
                timeout: Duration::from_secs(3),
                ..Limits::default()
            },
            &Cancel::new(),
        );
        let _ = std::fs::remove_file(p);
        o
    }

    #[test]
    fn markers_decide() {
        let e = MockEngine::new();
        assert!(probe(&e, None).is_ok());
        assert!(matches!(
            probe(&e, Some("BOOKX-PROBE-HANG")),
            Outcome::Timeout { ms: 3000 }
        ));
        assert!(matches!(
            probe(&e, Some("BOOKX-PROBE-CRASH")),
            Outcome::Crash {
                signal: Some(11),
                ..
            }
        ));
        assert!(matches!(
            probe(&e, Some("BOOKX-PROBE-SLOW")),
            Outcome::Ok { ms: 60_000, .. }
        ));
        assert_eq!((e.id(), e.version().as_str()), ("mock", "1"));
    }

    #[test]
    fn builders() {
        assert!(probe(&MockEngine::new().unavailable("x"), None).is_unavailable());
        assert!(probe(&MockEngine::new().flaky_first(1), None).is_failure());
        let all = MockEngine::new().fail_when_all(&["A-MARK", "B-MARK"]);
        assert!(probe(&all, Some("A-MARK")).is_ok());
        let p = std::env::temp_dir().join(format!("bookx-mock-notzip-{}", std::process::id()));
        std::fs::write(&p, b"nope").unwrap();
        assert!(matches!(
            MockEngine::new().probe(&p, &Limits::default(), &Cancel::new()),
            Outcome::Crash { code: Some(3), .. }
        ));
        let c = Cancel::new();
        c.cancel();
        assert!(
            MockEngine::new()
                .probe(&p, &Limits::default(), &c)
                .is_unavailable()
        );
        let _ = std::fs::remove_file(p);
    }
}

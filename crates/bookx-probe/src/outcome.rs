//! What one probe of one book on one engine can come to.

use std::time::Duration;

use serde::{Deserialize, Serialize};

/// The verdict of a single probe.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Outcome {
    /// The book opened, paginated and its pages were drawn.
    Ok { pages: u32, ms: u64 },
    /// The engine did not answer in time: a hang (or an endless loop).
    Timeout { ms: u64 },
    /// The engine died from a signal or exited with an error.
    Crash {
        signal: Option<i32>,
        code: Option<i32>,
        detail: String,
    },
    /// It finished, but far slower than a book of this size should take.
    Slow { ms: u64, baseline_ms: u64 },
    /// The engine cannot run (not installed, offline, unsupported machine); says nothing about the book.
    Unavailable { reason: String },
}

impl Outcome {
    /// The book is the problem (hang, crash or slow). `Unavailable` is not a book problem.
    pub fn is_failure(&self) -> bool {
        matches!(
            self,
            Outcome::Timeout { .. } | Outcome::Crash { .. } | Outcome::Slow { .. }
        )
    }

    pub fn is_ok(&self) -> bool {
        matches!(self, Outcome::Ok { .. })
    }

    pub fn is_unavailable(&self) -> bool {
        matches!(self, Outcome::Unavailable { .. })
    }

    /// Short stable name used in JSON, caches and signatures.
    pub fn kind(&self) -> &'static str {
        match self {
            Outcome::Ok { .. } => "ok",
            Outcome::Timeout { .. } => "hang",
            Outcome::Crash { .. } => "crash",
            Outcome::Slow { .. } => "slow",
            Outcome::Unavailable { .. } => "unavailable",
        }
    }
}

/// When a successful probe counts as "slow": `expected(size) = base_ms + per_mb_ms * megabytes`, slow beyond
/// `max(floor_ms, factor * expected)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlowPolicy {
    pub factor: f64,
    pub base_ms: u64,
    pub per_mb_ms: u64,
    pub floor_ms: u64,
}

impl Default for SlowPolicy {
    fn default() -> Self {
        // measured with KOReader 2026.07.1 on a desktop CPU: 0.1 s for a 0.2 MB book (docs/deep-check-design.md §6)
        SlowPolicy {
            factor: 5.0,
            base_ms: 150,
            per_mb_ms: 400,
            floor_ms: 2500,
        }
    }
}

impl SlowPolicy {
    pub fn baseline_ms(&self, size_bytes: u64) -> u64 {
        self.base_ms + self.per_mb_ms * size_bytes / (1 << 20)
    }

    pub fn threshold_ms(&self, size_bytes: u64) -> u64 {
        ((self.baseline_ms(size_bytes) as f64 * self.factor) as u64).max(self.floor_ms)
    }

    /// Turns a plain `Ok` into `Slow` when it took too long for the size of the book.
    pub fn classify(&self, outcome: Outcome, size_bytes: u64) -> Outcome {
        match outcome {
            Outcome::Ok { ms, .. } if ms > self.threshold_ms(size_bytes) => Outcome::Slow {
                ms,
                baseline_ms: self.baseline_ms(size_bytes),
            },
            o => o,
        }
    }
}

/// Limits of one probe.
#[derive(Debug, Clone, PartialEq)]
pub struct Limits {
    /// Hard deadline of the engine process.
    pub timeout: Duration,
    pub slow: SlowPolicyCfg,
    /// Address-space limit (bytes) of the engine process.
    pub memory_bytes: u64,
}

/// `SlowPolicy` with `Eq`-friendly equality for [`Limits`].
pub type SlowPolicyCfg = SlowPolicy;

impl Default for Limits {
    fn default() -> Self {
        Limits {
            timeout: Duration::from_secs(12),
            slow: SlowPolicy::default(),
            memory_bytes: 3 << 30,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_and_kinds() {
        let ok = Outcome::Ok { pages: 3, ms: 10 };
        assert!(ok.is_ok() && !ok.is_failure());
        assert!(Outcome::Timeout { ms: 1 }.is_failure());
        assert!(
            Outcome::Crash {
                signal: Some(11),
                code: None,
                detail: String::new()
            }
            .is_failure()
        );
        assert!(!Outcome::Unavailable { reason: "x".into() }.is_failure());
        assert_eq!(Outcome::Timeout { ms: 1 }.kind(), "hang");
        assert_eq!(
            Outcome::Slow {
                ms: 1,
                baseline_ms: 1
            }
            .kind(),
            "slow"
        );
    }

    #[test]
    fn slow_is_relative_to_size_with_a_floor() {
        let p = SlowPolicy::default();
        // a 0.2 MB book: baseline 150+80, threshold = max(2500, 5*230)
        assert_eq!(p.threshold_ms(200_000), 2500);
        // a 50 MB book: baseline 150+20000, threshold 5x that
        assert_eq!(p.threshold_ms(50 << 20), (20_150f64 * 5.0) as u64);
        assert!(matches!(
            p.classify(Outcome::Ok { pages: 1, ms: 2600 }, 200_000),
            Outcome::Slow { .. }
        ));
        assert!(
            p.classify(Outcome::Ok { pages: 1, ms: 2400 }, 200_000)
                .is_ok()
        );
        // failures are never rewritten
        assert!(matches!(
            p.classify(Outcome::Timeout { ms: 5 }, 1),
            Outcome::Timeout { .. }
        ));
    }
}

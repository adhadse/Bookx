//! The engine abstraction: something that can open an EPUB and say what happened.

use std::path::Path;

use crate::cancel::Cancel;
use crate::outcome::{Limits, Outcome};

/// A real reader engine (or a fake in tests). Implementations must be safe to call from several threads at
/// once: every call works on its own copy of the book in its own folder.
pub trait Engine: Send + Sync {
    /// Stable identifier ("koreader").
    fn id(&self) -> &str;
    /// Version string of the engine ("v2026.07.1"); part of the cache key.
    fn version(&self) -> String;
    /// Human name for reports ("KOReader 2026.07.1 (crengine)").
    fn label(&self) -> String;
    /// Opens `epub` (never modified) and reports. `Outcome::Slow` is decided by the caller from the time.
    fn probe(&self, epub: &Path, limits: &Limits, cancel: &Cancel) -> Outcome;
}

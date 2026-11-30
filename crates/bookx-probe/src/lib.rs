//! Deep Check: will this book open on my e-reader?
//!
//! The book is opened in a real reader engine (KOReader's crengine) in a subprocess under a watchdog. When that
//! hangs, crashes or crawls, the book is shrunk by delta debugging until the failure disappears, and the part
//! that matters is reported in plain words together with a fix that is tested again. See
//! `docs/deep-check-design.md`.
#![forbid(unsafe_code)]

pub mod bisect;
pub mod cache;
pub mod cancel;
pub mod diagnose;
pub mod engine;
pub mod fetch;
pub mod install;
#[cfg(unix)]
pub mod koreader;
pub mod mock;
pub mod mutation;
pub mod outcome;
mod placeholders;
pub mod report;
#[cfg(unix)]
pub mod runner;
pub mod signatures;
#[doc(hidden)]
pub mod testgen;
pub mod textparts;

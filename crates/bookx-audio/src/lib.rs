#![forbid(unsafe_code)]
//! Audiobooks for Bookx (roadmap PP-G-25). GTK-free.
//!
//! * [`format`]: what a file is (by its first bytes, never by its name alone)
//! * [`id3`], [`mp4`], [`vorbis`], [`ogg`]: tag, chapter and cover readers with hard limits (the
//!   files come from anywhere, so nothing in them decides how much memory is used)
//! * [`probe`]: duration and tags of one file; [`scan`]: a folder or a zip of parts into an
//!   [`model::AudioBook`]
//! * [`model`]: parts, chapters and the position arithmetic (chapter math, resume, time left)
//! * [`decode`], [`stretch`], [`player`]: decoding with Symphonia, pitch preserving speed change,
//!   and the playback engine that writes to a [`sink::AudioSink`]
//! * **audio output, for the whole workspace** (read aloud in `bookx-tts` plays through it too): [`sink`] (the
//!   sink trait, the command line player sink, the choice by platform and environment), [`output`] (format
//!   conversion and buffering in front of a device), [`resample`], [`buffer`] (the bounded ring between the
//!   writer and the device callback), [`native`] (cpal: WASAPI, CoreAudio, ALSA) and [`device`] (virtual and
//!   no-device outputs for tests)
//! * [`testgen`]: tiny silent files for tests

pub mod buffer;
pub mod command;
pub mod decode;
pub mod device;
pub mod format;
pub mod id3;
pub mod limits;
pub mod link;
pub mod model;
pub mod mp4;
pub mod native;
pub mod ogg;
pub mod output;
pub mod player;
pub mod probe;
pub mod resample;
pub mod scan;
pub mod sink;
pub mod state;
pub mod stretch;
pub mod testgen;
pub mod text;
pub mod vorbis;

pub use format::Format;
pub use model::{AudioBook, Chapter, Part};
pub use probe::{FileInfo, probe_file};

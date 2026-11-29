//! What makes a catalogue book an audiobook: the marker, the audio path, the catalogue metadata
//! of a scanned book and the stable key of a source.

use std::path::{Path, PathBuf};

use bookx_audio::model::AudioBook;
use bookx_audio::scan;
use bookx_core::formats::AUDIOBOOK;
use bookx_core::library::Book;
use bookx_core::opf::{Identifier, Metadata};
use sha2::{Digest, Sha256};

/// The identifier scheme that marks an audiobook made by an import (its file is the generated page).
pub const MARKER: &str = "bookx-audiobook";
/// A short stable name for a path (cache and state file names).
pub fn key_of(path: &Path) -> String {
    let h = Sha256::digest(path.to_string_lossy().as_bytes());
    h.iter().take(8).map(|b| format!("{b:02x}")).collect()
}

/// Can this path be imported as an audiobook: an audio file, a zip with audio, a folder with audio?
pub fn is_audio_source(p: &Path) -> bool {
    scan::looks_like_audiobook(p)
}

pub fn is_audiobook(b: &Book) -> bool {
    b.resources.iter().any(|r| r.kind == AUDIOBOOK)
}
/// Made by an import (as opposed to an e-book that has an audiobook linked to it).
pub fn is_own(b: &Book) -> bool {
    b.meta.identifier(MARKER).is_some()
}

/// The audio of a book, as a path.
pub fn audio_path(lib_root: &Path, b: &Book) -> Option<PathBuf> {
    let r = b.resources.iter().find(|r| r.kind == AUDIOBOOK)?;
    let p = Path::new(&r.path);
    Some(if p.is_absolute() {
        p.to_path_buf()
    } else {
        lib_root.join(p)
    })
}
/// The catalogue metadata of a scanned audiobook.
pub fn metadata_of(a: &AudioBook) -> Metadata {
    let authors = if a.authors.is_empty() {
        vec!["Unknown".to_string()]
    } else {
        a.authors.clone()
    };
    let mut m = Metadata {
        title: a.title.clone(),
        authors: authors.clone(),
        author_sort: authors.join(" & "),
        language: a.language.clone(),
        description: a.narrator_line(),
        tags: vec!["Audiobook".into()],
        series: a.series.clone(),
        series_index: a.series_index.unwrap_or(0.0),
        ..Default::default()
    };
    m.identifiers.push(Identifier {
        scheme: MARKER.into(),
        value: "1".into(),
        xml_id: None,
    });
    m
}

trait NarratorLine {
    fn narrator_line(&self) -> String;
}

impl NarratorLine for AudioBook {
    /// The description the catalogue shows: the comment of the tags, else the narrator.
    fn narrator_line(&self) -> String {
        if !self.description.trim().is_empty() {
            self.description.trim().to_string()
        } else if !self.narrator.is_empty() {
            format!("Narrated by {}", self.narrator)
        } else {
            String::new()
        }
    }
}

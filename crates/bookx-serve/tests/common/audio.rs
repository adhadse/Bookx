//! Generated audiobooks (plain data, and real files where a test needs bytes) for the
//! Audiobookshelf-compatible routes.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bookx_core::contracts::{AudioCatalogue, AudioChapter, AudioItem, AudioTrack};

pub fn tmp() -> PathBuf {
    let d = std::env::temp_dir().join(format!("bookx-abs-test-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A book of `n` tracks of 100 s each (no files behind it).
pub fn item(id: u64, title: &str, authors: &[&str], tags: &[&str], n: usize) -> AudioItem {
    let tracks: Vec<AudioTrack> = (0..n)
        .map(|i| AudioTrack {
            rel_path: format!("{:02} - Part {}.mp3", i + 1, i + 1),
            title: format!("{:02} - Part {}.mp3", i + 1, i + 1),
            duration_ms: 100_000,
            size: 1_600_000 + i as u64,
            mtime_ms: 1_700_000_000_000 + i as i64,
            mime: "audio/mpeg".into(),
            ext: ".mp3".into(),
            start_ms: i as u64 * 100_000,
        })
        .collect();
    AudioItem {
        book_id: id,
        title: title.into(),
        authors: authors.iter().map(|s| s.to_string()).collect(),
        narrator: "Nora Narrator".into(),
        tags: tags.iter().map(|s| s.to_string()).collect(),
        language: "en".into(),
        added_ms: 1_700_000_000_000 + id as i64 * 1000,
        updated_ms: 1_700_000_000_500 + id as i64 * 1000,
        duration_ms: n as u64 * 100_000,
        size: tracks.iter().map(|t| t.size).sum(),
        root: PathBuf::from("/definitely/not/here"),
        chapters: tracks
            .iter()
            .enumerate()
            .map(|(i, t)| AudioChapter {
                title: format!("Chapter {}", i + 1),
                start_ms: t.start_ms,
                end_ms: t.start_ms + t.duration_ms,
            })
            .collect(),
        tracks,
        ..Default::default()
    }
}

pub fn catalogue(root: &Path, items: Vec<AudioItem>) -> Arc<AudioCatalogue> {
    Arc::new(AudioCatalogue {
        library_root: root.to_path_buf(),
        items,
    })
}

/// A tiny but valid PNG.
pub const PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

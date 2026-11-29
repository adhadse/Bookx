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

/// A book whose tracks are real files below `dir/<name>/`, with the sizes and times the catalogue
/// records. Track `i` holds `sizes[i]` bytes where byte `k` is `(k + i) % 251`.
pub fn real_item(dir: &Path, id: u64, name: &str, tags: &[&str], sizes: &[usize]) -> AudioItem {
    let root = dir.join(name);
    std::fs::create_dir_all(&root).unwrap();
    let mut it = item(id, name, &["Author"], tags, sizes.len());
    it.root = root.clone();
    let mut start = 0;
    for (i, n) in sizes.iter().enumerate() {
        let bytes: Vec<u8> = (0..*n).map(|k| ((k + i) % 251) as u8).collect();
        let rel = it.tracks[i].rel_path.clone();
        std::fs::write(root.join(&rel), &bytes).unwrap();
        stat_into(&root, &mut it.tracks[i]);
        it.tracks[i].start_ms = start;
        start += it.tracks[i].duration_ms;
    }
    it.size = it.tracks.iter().map(|t| t.size).sum();
    it
}

/// Records the real size and modification time of the file of `t`.
pub fn stat_into(root: &Path, t: &mut AudioTrack) {
    let m = std::fs::metadata(root.join(&t.rel_path)).unwrap();
    t.size = m.len();
    t.mtime_ms = m
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
}

/// The byte `k` of track `i` of a [`real_item`].
pub fn byte(i: usize, k: usize) -> u8 {
    ((k + i) % 251) as u8
}

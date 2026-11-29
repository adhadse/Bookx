//! The audiobooks of a library as plain data for the Audiobookshelf-compatible server
//! (`bookx_core::contracts::AudioCatalogue`), and a small cache so a request does not scan.
//!
//! Reads only: it opens the scan cache (or scans, as playback does) and looks at the size and the
//! modification time of each audio file; it writes nothing and never opens an audio file for content.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bookx_audio::format::Format;
use bookx_core::contracts::{AudioCatalogue, AudioChapter, AudioItem, AudioTrack};
use bookx_core::library::{Book, Library};

use crate::catalogue::{audio_path, is_own};
use crate::import::load;

/// The media type a client is told for a part.
pub fn mime_of(f: Format) -> &'static str {
    match f {
        Format::Mp3 => "audio/mpeg",
        Format::M4a | Format::M4b => "audio/mp4",
        Format::Ogg => "audio/ogg",
        Format::Opus => "audio/ogg; codecs=opus",
        Format::Flac => "audio/flac",
        Format::Wav => "audio/wav",
    }
}

fn ms(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
}

fn year_of(published: &str) -> Option<i32> {
    let y: String = published
        .trim()
        .chars()
        .take_while(char::is_ascii_digit)
        .collect();
    y.parse().ok().filter(|y| (1..=9999).contains(y))
}

/// One book as an item; `None` when it is not an audiobook. A book whose audio is gone is listed
/// with `missing` set and no tracks.
pub fn item_of(lib_root: &Path, b: &Book, data: &Path) -> Option<AudioItem> {
    let source = audio_path(lib_root, b)?;
    let mut item = AudioItem {
        book_id: b.id,
        title: b.meta.title.clone(),
        authors: b.meta.authors.clone(),
        series: b.meta.series.clone(),
        series_index: (b.meta.series_index > 0.0).then_some(b.meta.series_index),
        tags: b.meta.tags.clone(),
        language: b.meta.language.clone(),
        description: b.meta.description.clone(),
        publisher: b.meta.publisher.clone(),
        published_year: year_of(&b.meta.published),
        isbn: b.meta.identifier("isbn").unwrap_or_default().to_string(),
        added_ms: b.added.timestamp_millis(),
        updated_ms: b.modified.timestamp_millis(),
        cover: b.cover.clone(),
        missing: true,
        ..Default::default()
    };
    if !source.exists() {
        return Some(item);
    }
    let Ok(loaded) = load(lib_root, b, data) else {
        return Some(item);
    };
    let book = &loaded.book;
    if !book.narrator.is_empty() {
        item.narrator = book.narrator.clone();
    }
    if item.language.is_empty() {
        item.language = book.language.clone();
    }
    item.root = loaded.root.clone();
    let mut start = 0u64;
    let mut all_there = !book.parts.is_empty();
    for p in &book.parts {
        let path = loaded.root.join(&p.path);
        let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file());
        if meta.is_none() {
            all_there = false;
        }
        let ext = Path::new(&p.path)
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| format!(".{}", e.to_ascii_lowercase()))
            .unwrap_or_default();
        let title = Path::new(&p.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.title.clone());
        item.tracks.push(AudioTrack {
            rel_path: p.path.clone(),
            title,
            duration_ms: p.duration_ms,
            size: meta.as_ref().map_or(0, |m| m.len()),
            mtime_ms: meta.as_ref().and_then(|m| m.modified().ok()).map_or(0, ms),
            mime: mime_of(p.format).to_string(),
            ext,
            start_ms: start,
        });
        start += p.duration_ms;
    }
    item.size = item.tracks.iter().map(|t| t.size).sum();
    item.duration_ms = book.total_ms;
    item.chapters = book
        .chapters
        .iter()
        .map(|c| AudioChapter {
            title: c.title.clone(),
            start_ms: c.start_ms,
            end_ms: c.end_ms,
        })
        .collect();
    item.missing = !all_there;
    Some(item)
}

/// The audiobooks of `lib`. `own_only` leaves out e-books that merely have an audiobook linked to
/// them (the first release serves imported audiobooks). Ordered by book id.
pub fn catalogue(lib: &Library, data: &Path, own_only: bool) -> AudioCatalogue {
    catalogue_of(&lib.root, &lib.books, data, own_only)
}

pub fn catalogue_of(root: &Path, books: &[Book], data: &Path, own_only: bool) -> AudioCatalogue {
    let mut items: Vec<AudioItem> = books
        .iter()
        .filter(|b| !own_only || is_own(b))
        .filter_map(|b| item_of(root, b, data))
        .collect();
    items.sort_by_key(|i| i.book_id);
    AudioCatalogue {
        library_root: root.to_path_buf(),
        items,
    }
}

type Build = Box<dyn Fn() -> AudioCatalogue + Send + Sync>;
/// (library version, when it was built, the catalogue)
type Built = (Option<i64>, Instant, Arc<AudioCatalogue>);
type Version = Box<dyn Fn() -> Option<i64> + Send + Sync>;

/// Builds the catalogue again only when the library changed (`version` differs) or after `max_age`
/// (a folder that moved shows up as missing).
pub struct CatalogueCache {
    build: Build,
    version: Version,
    max_age: Duration,
    state: Mutex<Option<Built>>,
}

impl CatalogueCache {
    pub fn new(build: Build, version: Version, max_age: Duration) -> CatalogueCache {
        CatalogueCache {
            build,
            version,
            max_age,
            state: Mutex::new(None),
        }
    }

    pub fn get(&self) -> Arc<AudioCatalogue> {
        let v = (self.version)();
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((cv, at, c)) = st.as_ref() {
            if *cv == v && at.elapsed() < self.max_age {
                return c.clone();
            }
        }
        let c = Arc::new((self.build)());
        *st = Some((v, Instant::now(), c.clone()));
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_audio::testgen::wav_silence;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn setup(secs: &[u64]) -> (Library, std::path::PathBuf, u64, std::path::PathBuf) {
        let base = std::env::temp_dir().join(format!("bookx-absmodel-{}", uuid::Uuid::new_v4()));
        let root = base.join("lib");
        std::fs::create_dir_all(&root).unwrap();
        let mut lib = Library::in_memory(&root).unwrap();
        let dir = base.join("A Tale");
        std::fs::create_dir_all(&dir).unwrap();
        for (i, s) in secs.iter().enumerate() {
            std::fs::write(
                dir.join(format!("0{}.wav", i + 1)),
                wav_silence(8000, s * 1000),
            )
            .unwrap();
        }
        let data = base.join("data");
        let id = crate::import_now(&mut lib, &dir, &data).unwrap();
        (lib, data, id, dir)
    }

    #[test]
    fn an_audiobook_becomes_an_item_with_tracks_chapters_and_sizes() {
        let (lib, data, id, _) = setup(&[2, 3]);
        let c = catalogue(&lib, &data, true);
        assert_eq!(c.items.len(), 1);
        let i = &c.items[0];
        assert_eq!((i.book_id, i.title.as_str()), (id, "A Tale"));
        assert_eq!(i.duration_ms, 5000);
        assert_eq!(i.tracks.len(), 2);
        assert_eq!(i.tracks[1].start_ms, 2000);
        assert_eq!(i.tracks[0].mime, "audio/wav");
        assert_eq!(i.tracks[0].ext, ".wav");
        assert!(i.tracks[0].size > 100 && i.tracks[0].mtime_ms > 0);
        assert_eq!(i.size, i.tracks.iter().map(|t| t.size).sum::<u64>());
        assert_eq!(i.chapters.len(), 2);
        assert!(!i.missing);
        assert!(
            i.tracks
                .iter()
                .all(|t| !t.rel_path.starts_with('/') && !t.rel_path.contains(".."))
        );
        assert!(i.root.is_absolute());
    }

    #[test]
    fn a_book_that_is_not_audio_is_left_out_and_missing_audio_is_marked() {
        let (mut lib, data, id, dir) = setup(&[2]);
        assert!(item_of(&lib.root, &lib.books[0], &data).is_some());
        std::fs::remove_dir_all(&dir).ok();
        let c = catalogue(&lib, &data, true);
        assert_eq!(c.items.len(), 1, "still listed");
        assert!(c.items[0].missing && c.items[0].tracks.is_empty());
        lib.books[0].resources.clear();
        assert!(catalogue(&lib, &data, true).items.is_empty());
        let _ = id;
    }

    #[test]
    fn a_part_that_vanished_is_rescanned_not_served() {
        let (lib, data, _, dir) = setup(&[2, 2]);
        std::fs::remove_file(dir.join("02.wav")).unwrap();
        let c = catalogue(&lib, &data, true);
        // the stale scan is not trusted: the folder is scanned again and only what is there is listed
        assert_eq!(c.items[0].tracks.len(), 1);
        assert!(!c.items[0].missing);
    }

    #[test]
    fn the_year_comes_from_the_start_of_the_date() {
        assert_eq!(year_of("2019-05-01"), Some(2019));
        assert_eq!(year_of(" 1999 "), Some(1999));
        assert_eq!(year_of(""), None);
        assert_eq!(year_of("n/a"), None);
        assert_eq!(year_of("0000"), None);
    }

    #[test]
    fn every_format_has_a_media_type() {
        for f in [
            Format::Mp3,
            Format::M4a,
            Format::M4b,
            Format::Ogg,
            Format::Opus,
            Format::Flac,
            Format::Wav,
        ] {
            assert!(mime_of(f).starts_with("audio/"));
        }
    }

    #[test]
    fn the_cache_builds_again_only_when_the_version_or_the_age_says_so() {
        let builds = Arc::new(AtomicUsize::new(0));
        let ver = Arc::new(AtomicUsize::new(1));
        let (b, v) = (builds.clone(), ver.clone());
        let cache = CatalogueCache::new(
            Box::new(move || {
                b.fetch_add(1, Ordering::SeqCst);
                AudioCatalogue::default()
            }),
            Box::new(move || Some(v.load(Ordering::SeqCst) as i64)),
            Duration::from_millis(80),
        );
        let a = cache.get();
        assert!(Arc::ptr_eq(&a, &cache.get()));
        assert_eq!(builds.load(Ordering::SeqCst), 1);
        ver.store(2, Ordering::SeqCst);
        cache.get();
        assert_eq!(builds.load(Ordering::SeqCst), 2);
        std::thread::sleep(Duration::from_millis(100));
        cache.get();
        assert_eq!(builds.load(Ordering::SeqCst), 3);
    }
}

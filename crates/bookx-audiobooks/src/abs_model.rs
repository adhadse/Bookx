//! The audiobooks of a library as plain data for the Audiobookshelf-compatible server
//! (`bookx_core::contracts::AudioCatalogue`), and a small cache so a request does not scan.
//!
//! Reads only: it opens the scan cache (or scans, as playback does) and looks at the size and the
//! modification time of each audio file; it writes nothing and never opens an audio file for content.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bookx_audio::format::Format;
use bookx_core::contracts::{AudioCatalogue, AudioChapter, AudioItem, AudioTrack, EbookLink};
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

/// The mime type and the format name an e-book is served as; `None` for a file the apps cannot open.
fn ebook_kind(ext: &str) -> Option<(&'static str, &'static str)> {
    Some(match ext {
        ".epub" => ("application/epub+zip", "epub"),
        ".pdf" => ("application/pdf", "pdf"),
        ".mobi" => ("application/x-mobipocket-ebook", "mobi"),
        ".azw3" => ("application/vnd.amazon.ebook", "azw3"),
        ".cbz" => ("application/vnd.comicbook+zip", "cbz"),
        ".cbr" => ("application/vnd.comicbook-rar", "cbr"),
        _ => return None,
    })
}

/// The e-book of a book that has an audiobook linked: the file, and the points where text and audio match (from the
/// chapter titles, as the player's *continue in audiobook* does; a plain share of the book when the e-book cannot be
/// opened or has no matching titles).
fn ebook_link(
    lib_root: &Path,
    b: &Book,
    audio: &bookx_audio::model::AudioBook,
) -> Option<EbookLink> {
    let rel = b.file_for(bookx_core::formats::Target::Generic).to_string();
    let path = lib_root.join(&rel);
    let ext = Path::new(&rel)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_ascii_lowercase()))?;
    let (mime, _) = ebook_kind(&ext)?;
    let meta = std::fs::metadata(&path).ok().filter(|m| m.is_file())?;
    let reader = lib_root.join(b.file_for(bookx_core::formats::Target::Reader));
    let anchors = bookx_core::book::OpenBook::open(&reader)
        .ok()
        .map(|ebook| bookx_audio::link::anchor_points(&crate::link::text_chapters(&ebook), audio))
        .filter(|a| a.len() >= 2)
        .unwrap_or_else(|| vec![(0.0, 0), (1.0, audio.total_ms)]);
    Some(EbookLink {
        rel_path: rel,
        size: meta.len(),
        mtime_ms: meta.modified().ok().map_or(0, ms),
        mime: mime.to_string(),
        ext,
        anchors,
    })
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
    if !is_own(b) {
        item.ebook = ebook_link(lib_root, b, book);
    }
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

    /// A real EPUB of two chapters whose titles are the ones of the audiobook's chapters.
    fn write_epub(path: &Path, titles: &[&str]) {
        use std::io::Write;
        let f = std::fs::File::create(path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        w.start_file("mimetype", stored).unwrap();
        w.write_all(b"application/epub+zip").unwrap();
        w.start_file("META-INF/container.xml", stored).unwrap();
        w.write_all(br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#).unwrap();
        let items: String = (0..titles.len())
            .map(|i| {
                format!(r#"<item id="c{i}" href="c{i}.xhtml" media-type="application/xhtml+xml"/>"#)
            })
            .collect();
        let spine: String = (0..titles.len())
            .map(|i| format!(r#"<itemref idref="c{i}"/>"#))
            .collect();
        w.start_file("OEBPS/content.opf", stored).unwrap();
        w.write_all(format!(r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">urn:uuid:1</dc:identifier><dc:title>A Tale</dc:title><dc:language>en</dc:language></metadata><manifest>{items}<item id="nav" href="nav.xhtml" media-type="application/xhtml+xml" properties="nav"/></manifest><spine>{spine}</spine></package>"#).as_bytes()).unwrap();
        let toc: String = titles
            .iter()
            .enumerate()
            .map(|(i, t)| format!(r#"<li><a href="c{i}.xhtml">{t}</a></li>"#))
            .collect();
        w.start_file("OEBPS/nav.xhtml", stored).unwrap();
        w.write_all(format!(r#"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body><nav epub:type="toc"><ol>{toc}</ol></nav></body></html>"#).as_bytes()).unwrap();
        for i in 0..titles.len() {
            w.start_file(format!("OEBPS/c{i}.xhtml"), stored).unwrap();
            w.write_all(
                format!(
                    "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body><p>{}</p></body></html>",
                    "word ".repeat(100)
                )
                .as_bytes(),
            )
            .unwrap();
        }
        w.finish().unwrap();
    }

    #[test]
    fn an_ebook_with_a_linked_audiobook_gets_its_file_and_anchor_points() {
        let (mut lib, data, id, dir) = setup(&[2, 3]);
        // the audiobook becomes a linked one: an e-book that points to the folder
        let epub = lib.root.join("a-tale.epub");
        write_epub(&epub, &["Part 1", "Part 2"]);
        let b = lib.books.iter_mut().find(|b| b.id == id).unwrap();
        b.meta
            .identifiers
            .retain(|i| !i.scheme.eq_ignore_ascii_case(crate::catalogue::MARKER));
        b.file = "a-tale.epub".into();
        b.resources[0].path = dir.to_string_lossy().into_owned();
        let own = catalogue(&lib, &data, true);
        assert!(
            own.items.is_empty(),
            "an e-book with a linked audiobook is not served unless asked"
        );
        let c = catalogue(&lib, &data, false);
        let item = &c.items[0];
        let e = item.ebook.as_ref().expect("the e-book");
        assert_eq!(
            (e.rel_path.as_str(), e.ext.as_str(), e.mime.as_str()),
            ("a-tale.epub", ".epub", "application/epub+zip")
        );
        assert_eq!(e.size, std::fs::metadata(&epub).unwrap().len());
        let a = &e.anchors;
        assert!(
            a.len() >= 2 && a[0].0 == 0.0 && a.last().unwrap().0 == 1.0,
            "{a:?}"
        );
        assert_eq!(a.last().unwrap().1, item.duration_ms);
        assert!(
            a.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1),
            "increasing: {a:?}"
        );
        // an e-book the apps cannot open is not offered, an unreadable one gets a plain share of the book
        std::fs::write(lib.root.join("a-tale.txt"), "x").unwrap();
        lib.books.iter_mut().find(|b| b.id == id).unwrap().file = "a-tale.txt".into();
        assert!(catalogue(&lib, &data, false).items[0].ebook.is_none());
        std::fs::write(lib.root.join("broken.epub"), "not a zip").unwrap();
        lib.books.iter_mut().find(|b| b.id == id).unwrap().file = "broken.epub".into();
        let e = catalogue(&lib, &data, false).items[0]
            .ebook
            .clone()
            .unwrap();
        assert_eq!(e.anchors, vec![(0.0, 0), (1.0, item.duration_ms)]);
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

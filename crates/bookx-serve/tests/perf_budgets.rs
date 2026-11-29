//! Performance budgets for OPDS feed generation. Budgets are for release builds; debug builds get 30x room and
//! `BOOKX_PERF_SCALE` scales every budget (like `bookx-core/tests/perf_budgets.rs`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use bookx_core::library::Book;
use bookx_core::opf::Metadata;
use bookx_serve::opds::{OpdsConfig, route};
use chrono::Utc;

fn budget(ms: u64) -> Duration {
    let debug = if cfg!(debug_assertions) { 30.0 } else { 1.0 };
    let scale: f64 = std::env::var("BOOKX_PERF_SCALE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1.0);
    Duration::from_secs_f64(ms as f64 / 1000.0 * debug * scale)
}

fn timed<T>(name: &str, ms: u64, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let out = f();
    let took = t.elapsed();
    assert!(
        took <= budget(ms),
        "{name} took {took:?}, budget {:?}",
        budget(ms)
    );
    out
}

fn synthetic_book(i: u64) -> Book {
    let meta = Metadata {
        title: format!("Book number {i}"),
        title_sort: format!("book number {i}"),
        authors: vec![format!("Author {}", i % 500)],
        author_sort: format!("author {}", i % 500),
        tags: vec![format!("tag{}", i % 40), "fiction".into()],
        series: format!("Series {}", i % 300),
        series_index: (i % 12) as f64,
        language: "en".into(),
        description: "A description of the book. ".repeat(8),
        ..Default::default()
    };
    Book {
        id: i + 1,
        file: format!("a/b/{i}.epub"),
        cover: None,
        meta,
        added: Utc::now(),
        modified: Utc::now(),
        last_read: None,
        size: 1000 + i,
        progress: 0.0,
        position: None,
        bookmarks: vec![],
        highlights: vec![],
        formats: vec![],
        resources: vec![],
        drm: String::new(),
        custom: Default::default(),
        marked: false,
        source_ids: Vec::new(),
    }
}

fn segs(s: &[&str]) -> Vec<String> {
    s.iter().map(|s| s.to_string()).collect()
}

#[test]
fn opds_feeds_of_a_10k_library() {
    let books: Vec<Book> = (0..10_000).map(synthetic_book).collect();
    let cfg = OpdsConfig::default();
    let none = HashMap::new();

    let doc = timed("root feed", 100, || route(&cfg, &books, &[], &none)).unwrap();
    assert!(doc.body.contains("<feed"));
    let doc = timed("all, first page", 150, || {
        route(&cfg, &books, &segs(&["all"]), &none)
    })
    .unwrap();
    assert_eq!(doc.body.matches("<entry>").count(), cfg.page_size);
    let mut last = HashMap::new();
    last.insert("page".to_string(), "200".to_string());
    timed("all, last page", 150, || {
        route(&cfg, &books, &segs(&["all"]), &last)
    })
    .unwrap();
    timed("new", 150, || route(&cfg, &books, &segs(&["new"]), &none)).unwrap();
    timed("authors navigation", 150, || {
        route(&cfg, &books, &segs(&["authors"]), &none)
    })
    .unwrap();
    timed("series navigation", 150, || {
        route(&cfg, &books, &segs(&["series"]), &none)
    })
    .unwrap();
    let mut q = HashMap::new();
    q.insert(
        "q".to_string(),
        "author:\"Author 7\" tag:fiction".to_string(),
    );
    let doc = timed("search", 150, || {
        route(&cfg, &books, &segs(&["search"]), &q)
    })
    .unwrap();
    assert!(doc.body.contains("Author 7"));
}

#[test]
fn streamed_file_answers_are_cheap() {
    use bookx_serve::http::{Request, parse_range};
    use bookx_serve::stream::{open_contained, respond};
    let dir = std::env::temp_dir().join(format!("bookx-perf-stream-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("f.mp3"), vec![7u8; 8 * 1024 * 1024]).unwrap();
    // opening, validating and answering 2000 range requests (no body read)
    timed("2000 file range answers", 400, || {
        for i in 0..2000u64 {
            let f = open_contained(&dir, "f.mp3").unwrap();
            let req = Request::new("GET", "/")
                .with_header("range", &format!("bytes={}-{}", i * 100, i * 100 + 4095));
            assert_eq!(respond(&req, f, "audio/mpeg", None).status, 206);
        }
    });
    // reading a whole 8 MiB response through the chunked reader
    let f = open_contained(&dir, "f.mp3").unwrap();
    let r = respond(&Request::new("GET", "/"), f, "audio/mpeg", None);
    let n = timed("read 8 MiB in chunks", 150, || r.body_bytes().len());
    assert_eq!(n, 8 * 1024 * 1024);
    timed("100000 Range parses", 150, || {
        for i in 0..100_000u64 {
            let h = format!("bytes={i}-{}", i + 10);
            assert!(matches!(
                parse_range(Some(&h), u64::MAX),
                bookx_serve::http::RangeSpec::Bytes { .. }
            ));
        }
    });
    std::fs::remove_dir_all(dir).ok();
}

/// A Kobo's top level is the folder Bookx sends to: listing it must stay quick with a big library,
/// KOReader's `.sdr` folders next to the books and the hidden system folders.
#[test]
fn listing_the_top_level_of_a_big_kobo_is_quick() {
    let root = std::env::temp_dir().join(format!("bookx-perf-kobo-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(root.join(".kobo/kepub")).unwrap();
    for a in 0..100 {
        let dir = root.join(format!("Author {a}"));
        std::fs::create_dir_all(&dir).unwrap();
        for b in 0..30 {
            std::fs::write(dir.join(format!("Book {b}.epub")), b"x").unwrap();
            let sdr = dir.join(format!("Book {b}.sdr"));
            std::fs::create_dir_all(&sdr).unwrap();
            std::fs::write(sdr.join("metadata.epub.lua"), b"x").unwrap();
        }
    }
    for i in 0..2000 {
        std::fs::write(root.join(format!(".kobo/kepub/{i}")), b"x").unwrap();
    }
    let books = timed(
        "listing 3000 books below the top level of a Kobo",
        400,
        || bookx_serve::devfs::list_books(&root),
    );
    assert_eq!(books.len(), 3000);
    std::fs::remove_dir_all(&root).ok();
}

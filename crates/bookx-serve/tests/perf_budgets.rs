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

#[test]
fn abs_item_listing_of_a_10k_library() {
    use bookx_core::contracts::{AudioCatalogue, AudioChapter, AudioItem, AudioTrack};
    use bookx_serve::abs::AbsConfig;
    use bookx_serve::abs::memory::MemoryTokens;
    use bookx_serve::accounts::Account;
    use bookx_serve::http::Request;
    use bookx_serve::server::{LibrarySnapshot, ServerConfig, handle};

    let items: Vec<AudioItem> = (0..10_000u64)
        .map(|i| AudioItem {
            book_id: i + 1,
            title: format!("Audiobook number {i}"),
            authors: vec![format!("Author {}", i % 500)],
            narrator: format!("Narrator {}", i % 90),
            tags: vec!["Audiobook".into(), format!("tag{}", i % 20)],
            series: format!("Series {}", i % 300),
            description: "A description. ".repeat(10),
            added_ms: 1_700_000_000_000 + i as i64,
            updated_ms: 1_700_000_000_000 + i as i64,
            duration_ms: 36_000_000,
            size: 400_000_000,
            root: "/x".into(),
            tracks: (0..12)
                .map(|k| AudioTrack {
                    rel_path: format!("{k:02}.mp3"),
                    title: format!("{k:02}.mp3"),
                    duration_ms: 3_000_000,
                    size: 30_000_000,
                    mtime_ms: 1_700_000_000_000,
                    mime: "audio/mpeg".into(),
                    ext: ".mp3".into(),
                    start_ms: k * 3_000_000,
                })
                .collect(),
            chapters: (0..12)
                .map(|k| AudioChapter {
                    title: format!("Chapter {k}"),
                    start_ms: k * 3_000_000,
                    end_ms: (k + 1) * 3_000_000,
                })
                .collect(),
            ..Default::default()
        })
        .collect();
    let cat = std::sync::Arc::new(AudioCatalogue {
        library_root: "/x".into(),
        items,
    });
    let mut abs = AbsConfig::new(std::sync::Arc::new(MemoryTokens::new()), b"perf".to_vec());
    abs.audio = Some(std::sync::Arc::new(move || cat.clone()));
    let mut cfg = ServerConfig::new(std::sync::Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "pw", &[]),
        Account::new("kid", "pw", &["tag3".into()]),
    ];
    cfg.abs = Some(std::sync::Arc::new(abs));
    let login = |u: &str| {
        let r = handle(
            &cfg,
            &Request::new("POST", "/login")
                .with_header("x-return-tokens", "true")
                .with_body(format!(r#"{{"username":"{u}","password":"pw"}}"#).as_bytes()),
        );
        let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        v["user"]["accessToken"].as_str().unwrap().to_string()
    };
    let (ann, kid) = (login("ann"), login("kid"));
    let get = |tok: &str, path: &str| {
        handle(
            &cfg,
            &Request::new("GET", path).with_header("authorization", &format!("Bearer {tok}")),
        )
    };
    let lib = {
        let r = get(&ann, "/api/libraries");
        let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        v["libraries"][0]["id"].as_str().unwrap().to_string()
    };
    let base = format!("/api/libraries/{lib}/items");
    // the first request builds the index of the whole catalogue
    let r = timed("first page of a 10k library (index built)", 1500, || {
        get(
            &ann,
            &format!("{base}?limit=40&page=0&minified=1&sort=media.metadata.title"),
        )
    });
    assert_eq!(r.status, 200);
    timed("a later page", 80, || {
        assert_eq!(
            get(&ann, &format!("{base}?limit=40&page=100&minified=1")).status,
            200
        )
    });
    timed("a page sorted by author, descending", 120, || {
        get(
            &ann,
            &format!("{base}?limit=40&page=3&minified=1&sort=media.metadata.authorName&desc=1"),
        )
    });
    timed("a page of an account limited to a collection", 150, || {
        let r = get(&kid, &format!("{base}?limit=40&minified=1"));
        let v: serde_json::Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(v["total"], 500);
    });
    timed("the home screen shelves", 150, || {
        get(&ann, &format!("/api/libraries/{lib}/personalized"))
    });
    timed("all 10 000 items minified in one answer", 3000, || {
        let r = get(&ann, &format!("{base}?limit=0&minified=1"));
        assert!(r.body.len() > 1_000_000);
    });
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

//! Libraries, items, covers, authors and the shelves of the home screen, in the JSON shapes of
//! Audiobookshelf 2.38.0 (checked against `docs/audiobookshelf-captures/`).
//!
//! * One library, `Audiobooks`; its items are the audiobooks of the catalogue
//!   ([`bookx_core::contracts::AudioCatalogue`]). Ids are derived ([`super::ids`]), never a catalogue
//!   id or a path. `path` and `relPath` are synthetic: no filesystem path ever leaves the server.
//! * Every route filters by the account's collections; an item the account may not see answers
//!   `404`, like one that does not exist.
//! * Nothing here writes. Series, collections and playlists are empty lists, as on a fresh server.
//! * Pages are built from an in-memory index (rebuilt only when the catalogue changes), so a page of
//!   a large library costs the page, not the library.

use std::collections::HashMap;
use std::sync::Arc;

use base64::Engine;
use bookx_core::contracts::{AudioCatalogue, AudioItem};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{AbsConfig, AbsUser, ids, json_response, not_found};
use crate::accounts::Access;
use crate::http::{Request, Response};

/// The most items one page may hold (a client asking for more gets this many and the real `limit`).
pub const MAX_PAGE: usize = 5000;
/// Ids a `batch/get` may ask for.
pub const MAX_BATCH: usize = 1000;
/// Items in a shelf of the home screen.
const SHELF: usize = 10;
/// Hits of a search per kind.
const SEARCH_DEFAULT: usize = 12;

/// Where the host gets the audiobooks from; cheap to call (a cache sits behind it).
pub type AudioProvider = Arc<dyn Fn() -> Arc<AudioCatalogue> + Send + Sync>;

/// The ids of one item.
#[derive(Debug, Clone)]
pub struct ItemIds {
    pub item: String,
    pub media: String,
    pub ino: String,
    /// One per track, in order.
    pub tracks: Vec<String>,
    /// One per author name, in order.
    pub authors: Vec<String>,
    pub series: Option<String>,
}

/// The catalogue with everything derived once: ids and sort keys.
pub struct Index {
    pub cat: Arc<AudioCatalogue>,
    pub ids: Vec<ItemIds>,
    by_id: HashMap<String, usize>,
    by_book: HashMap<u64, usize>,
    title_key: Vec<String>,
    author_key: Vec<String>,
}

/// A number that fits a double exactly, from a hash (what Audiobookshelf calls an inode).
fn ino_of(secret: &[u8], parts: &[&str]) -> String {
    let mut h = Sha256::new();
    h.update(secret);
    for p in parts {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
    }
    let d = h.finalize();
    let n = u64::from_be_bytes(d[..8].try_into().unwrap_or([0; 8])) & ((1u64 << 52) - 1);
    (n | 1).to_string()
}

pub fn author_id(secret: &[u8], name: &str) -> String {
    ids::derive(secret, "author", &name.trim().to_lowercase())
}

pub fn series_id(secret: &[u8], name: &str) -> String {
    ids::derive(secret, "series", &name.trim().to_lowercase())
}

impl Index {
    pub fn build(cat: Arc<AudioCatalogue>, secret: &[u8]) -> Index {
        let mut ids_v = Vec::with_capacity(cat.items.len());
        let mut by_id = HashMap::with_capacity(cat.items.len());
        let mut by_book = HashMap::with_capacity(cat.items.len());
        let mut title_key = Vec::with_capacity(cat.items.len());
        let mut author_key = Vec::with_capacity(cat.items.len());
        for (n, it) in cat.items.iter().enumerate() {
            let bid = it.book_id.to_string();
            let item = ids::derive(secret, "item", &bid);
            let tracks = it
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| {
                    ino_of(
                        secret,
                        &[
                            "file",
                            &bid,
                            &i.to_string(),
                            &t.size.to_string(),
                            &t.mtime_ms.to_string(),
                        ],
                    )
                })
                .collect();
            ids_v.push(ItemIds {
                media: ids::derive(secret, "media", &bid),
                ino: ino_of(secret, &["dir", &bid]),
                authors: it.authors.iter().map(|a| author_id(secret, a)).collect(),
                series: (!it.series.trim().is_empty()).then(|| series_id(secret, &it.series)),
                tracks,
                item: item.clone(),
            });
            by_book.insert(it.book_id, n);
            by_id.insert(item, n);
            title_key.push(strip_prefix_title(&it.title).to_lowercase());
            author_key.push(last_first(&it.authors).to_lowercase());
        }
        Index {
            cat,
            ids: ids_v,
            by_id,
            by_book,
            title_key,
            author_key,
        }
    }

    pub fn find(&self, id: &str) -> Option<usize> {
        self.by_id.get(id).copied()
    }

    /// The position of the book with this book id.
    pub fn find_book(&self, book: u64) -> Option<usize> {
        self.by_book.get(&book).copied()
    }

    pub fn item(&self, n: usize) -> &AudioItem {
        &self.cat.items[n]
    }

    /// The position of the track with this file id in the item, if it is one of its files.
    pub fn track_of(&self, n: usize, ino: &str) -> Option<usize> {
        self.ids[n].tracks.iter().position(|t| t == ino)
    }

    /// The items an account may see, as positions.
    pub fn visible(&self, access: &Access) -> Vec<usize> {
        (0..self.cat.items.len())
            .filter(|&n| access.allows_tags(&self.cat.items[n].tags))
            .collect()
    }
}

impl AbsConfig {
    /// The index of the current catalogue (rebuilt when the provider hands out a new one).
    pub fn index(&self) -> Option<Arc<Index>> {
        let provider = self.audio.as_ref()?;
        let cat = provider();
        let mut cached = self.index_cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(i) = cached.as_ref() {
            if Arc::ptr_eq(&i.cat, &cat) {
                return Some(i.clone());
            }
        }
        let built = Arc::new(Index::build(cat, &self.secret));
        *cached = Some(built.clone());
        Some(built)
    }

    pub fn library_id(&self) -> String {
        ids::library_id(&self.secret)
    }

    fn folder_id(&self) -> String {
        ids::derive(&self.secret, "folder", "")
    }
}

/// "The Hobbit" sorts as "Hobbit".
/// The title the way Audiobookshelf sorts it: a leading "The" or "A" moves to the end ("Hobbit, The"); "An" and a
/// prefix without anything after it stay (recorded from 2.38.0).
pub fn title_ignore_prefix(t: &str) -> String {
    let t = t.trim();
    for p in ["the ", "a "] {
        if t.len() > p.len() && t.is_char_boundary(p.len()) && t[..p.len()].eq_ignore_ascii_case(p)
        {
            let word = if p == "a " { "A" } else { "The" };
            return format!("{}, {word}", t[p.len()..].trim_start());
        }
    }
    t.to_string()
}

fn strip_prefix_title(t: &str) -> &str {
    let t = t.trim();
    for p in ["the ", "a "] {
        if t.len() > p.len() && t[..p.len()].eq_ignore_ascii_case(p) && t.is_char_boundary(p.len())
        {
            return &t[p.len()..];
        }
    }
    t
}

/// "Jane Q. Doe" becomes "Doe, Jane Q."; several authors are joined with ", ".
fn last_first(authors: &[String]) -> String {
    authors
        .iter()
        .map(|a| match a.trim().rsplit_once(' ') {
            Some((first, last)) => format!("{last}, {first}"),
            None => a.trim().to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn secs(ms: u64) -> f64 {
    ms as f64 / 1000.0
}

fn opt(s: &str) -> Value {
    if s.trim().is_empty() {
        Value::Null
    } else {
        json!(s)
    }
}

fn series_name(it: &AudioItem) -> String {
    match (it.series.trim(), it.series_index) {
        ("", _) => String::new(),
        (s, Some(i)) => format!("{s} #{}", seq(i)),
        (s, None) => s.to_string(),
    }
}

fn seq(i: f64) -> String {
    if i.fract() == 0.0 {
        format!("{}", i as i64)
    } else {
        format!("{i}")
    }
}

fn cover_path(it: &AudioItem, ids: &ItemIds) -> Value {
    if it.cover.is_some() {
        json!(format!("/items/{}/cover", ids.item))
    } else {
        Value::Null
    }
}

fn media_metadata_min(it: &AudioItem) -> Value {
    json!({
        "title": it.title,
        "titleIgnorePrefix": title_ignore_prefix(&it.title),
        "subtitle": null,
        "authorName": it.authors.join(", "),
        "authorNameLF": last_first(&it.authors),
        "narratorName": it.narrator,
        "seriesName": series_name(it),
        "genres": [],
        "publishedYear": it.published_year.map(|y| y.to_string()),
        "publishedDate": null,
        "publisher": opt(&it.publisher),
        "description": opt(&it.description),
        "isbn": opt(&it.isbn),
        "asin": null,
        "language": opt(&it.language),
        "explicit": false,
        "abridged": false
    })
}

fn media_metadata_full(it: &AudioItem, ids: &ItemIds) -> Value {
    let mut m = media_metadata_min(it);
    let authors: Vec<Value> = it
        .authors
        .iter()
        .zip(&ids.authors)
        .map(|(n, id)| json!({"id": id, "name": n}))
        .collect();
    let series: Vec<Value> = match &ids.series {
        Some(id) => vec![json!({
            "id": id,
            "name": it.series,
            "sequence": it.series_index.map(seq),
        })],
        None => vec![],
    };
    let narrators: Vec<&str> = if it.narrator.is_empty() {
        vec![]
    } else {
        vec![it.narrator.as_str()]
    };
    let o = m.as_object_mut().expect("object");
    o.insert("authors".into(), json!(authors));
    o.insert("narrators".into(), json!(narrators));
    o.insert("series".into(), json!(series));
    o.insert("descriptionPlain".into(), opt(&it.description));
    m
}

/// The fields every item shape shares.
fn item_head(abs: &AbsConfig, it: &AudioItem, ids: &ItemIds) -> serde_json::Map<String, Value> {
    let v = json!({
        "id": ids.item,
        "ino": ids.ino,
        "oldLibraryItemId": null,
        "libraryId": abs.library_id(),
        "folderId": abs.folder_id(),
        "path": format!("/audiobooks/{}", ids.item),
        "relPath": ids.item,
        "isFile": false,
        "mtimeMs": it.updated_ms,
        "ctimeMs": it.updated_ms,
        "birthtimeMs": it.added_ms,
        "addedAt": it.added_ms,
        "updatedAt": it.updated_ms,
        "isMissing": it.missing,
        "isInvalid": false,
        "mediaType": "book",
    });
    match v {
        Value::Object(o) => o,
        _ => Default::default(),
    }
}

/// The item in a list (`minified=1`): what Voice and the apps' shelves read.
pub fn item_min(abs: &AbsConfig, it: &AudioItem, ids: &ItemIds) -> Value {
    let mut o = item_head(abs, it, ids);
    o.insert(
        "media".into(),
        json!({
            "id": ids.media,
            "metadata": media_metadata_min(it),
            "coverPath": cover_path(it, ids),
            "tags": it.tags,
            "numTracks": it.tracks.len(),
            "numAudioFiles": it.tracks.len(),
            "numChapters": it.chapters.len(),
            "duration": secs(it.duration_ms),
            "size": it.size,
        }),
    );
    if let Some(e) = &it.ebook {
        if let Some(m) = o.get_mut("media") {
            m["ebookFormat"] = json!(e.ext.trim_start_matches('.'));
        }
    }
    o.insert("numFiles".into(), json!(it.tracks.len()));
    o.insert("size".into(), json!(it.size));
    Value::Object(o)
}

/// The e-book of a linked audiobook as a file of the item (`ino` from the item and the file).
fn ebook_file(abs: &AbsConfig, it: &AudioItem, ids: &ItemIds) -> Option<Value> {
    let e = it.ebook.as_ref()?;
    let name = e.rel_path.rsplit('/').next().unwrap_or(&e.rel_path);
    Some(json!({
        "ino": ebook_ino(&abs.secret, ids, e),
        "metadata": {
            "filename": name, "ext": e.ext,
            "path": format!("/audiobooks/{}/{}", ids.item, name), "relPath": name,
            "size": e.size, "mtimeMs": e.mtime_ms, "ctimeMs": e.mtime_ms, "birthtimeMs": e.mtime_ms
        },
        "isSupplementary": true,
        "addedAt": it.added_ms, "updatedAt": it.updated_ms,
        "fileType": "ebook",
        "ebookFormat": e.ext.trim_start_matches('.')
    }))
}

/// The id of the e-book file of an item; it changes with the file.
pub fn ebook_ino(secret: &[u8], ids: &ItemIds, e: &bookx_core::contracts::EbookLink) -> String {
    ino_of(
        secret,
        &[
            &ids.item,
            "ebook",
            &e.rel_path,
            &e.size.to_string(),
            &e.mtime_ms.to_string(),
        ],
    )
}

fn audio_file(it: &AudioItem, ids: &ItemIds, i: usize) -> Value {
    let t = &it.tracks[i];
    let name = t.rel_path.rsplit('/').next().unwrap_or(&t.rel_path);
    let secs_len = secs(t.duration_ms).max(0.001);
    json!({
        "index": i + 1,
        "ino": ids.tracks[i],
        "metadata": {
            "filename": name,
            "ext": t.ext,
            "path": format!("/audiobooks/{}/{}", ids.item, name),
            "relPath": name,
            "size": t.size,
            "mtimeMs": t.mtime_ms,
            "ctimeMs": t.mtime_ms,
            "birthtimeMs": t.mtime_ms
        },
        "addedAt": it.added_ms,
        "updatedAt": it.updated_ms,
        "trackNumFromMeta": null,
        "discNumFromMeta": null,
        "trackNumFromFilename": null,
        "discNumFromFilename": null,
        "manuallyVerified": false,
        "exclude": false,
        "error": null,
        "format": t.ext.trim_start_matches('.').to_uppercase(),
        "duration": secs(t.duration_ms),
        "bitRate": (t.size as f64 * 8.0 / secs_len) as u64,
        "language": null,
        "codec": t.ext.trim_start_matches('.'),
        "timeBase": "1/1000",
        "channels": 2,
        "channelLayout": "stereo",
        "chapters": [],
        "embeddedCoverArt": null,
        "metaTags": {},
        "mimeType": t.mime
    })
}

fn chapters_json(it: &AudioItem) -> Value {
    Value::Array(
        it.chapters
            .iter()
            .enumerate()
            .map(|(i, c)| {
                json!({"id": i, "start": secs(c.start_ms), "end": secs(c.end_ms), "title": c.title})
            })
            .collect(),
    )
}

/// The item of `GET /api/items/:id`: `expanded` adds the tracks (with `contentUrl`) and the derived fields.
pub fn item_full(abs: &AbsConfig, it: &AudioItem, ids: &ItemIds, expanded: bool) -> Value {
    let mut o = item_head(abs, it, ids);
    let audio_files: Vec<Value> = (0..it.tracks.len())
        .map(|i| audio_file(it, ids, i))
        .collect();
    let mut media = json!({
        "id": ids.media,
        "libraryItemId": ids.item,
        "metadata": media_metadata_full(it, ids),
        "coverPath": cover_path(it, ids),
        "tags": it.tags,
        "audioFiles": audio_files,
        "chapters": chapters_json(it),
        "ebookFile": ebook_file(abs, it, ids),
    });
    if let Some(e) = &it.ebook {
        media["ebookFormat"] = json!(e.ext.trim_start_matches('.'));
    }
    if expanded {
        let tracks: Vec<Value> = (0..it.tracks.len())
            .map(|i| {
                let mut f = audio_file(it, ids, i);
                if let Some(m) = f.as_object_mut() {
                    m.insert("title".into(), json!(it.tracks[i].title));
                    m.insert("startOffset".into(), json!(secs(it.tracks[i].start_ms)));
                    m.insert(
                        "contentUrl".into(),
                        json!(format!("/api/items/{}/file/{}", ids.item, ids.tracks[i])),
                    );
                }
                f
            })
            .collect();
        let m = media.as_object_mut().expect("object");
        m.insert("numTracks".into(), json!(it.tracks.len()));
        m.insert("numAudioFiles".into(), json!(it.tracks.len()));
        m.insert("numChapters".into(), json!(it.chapters.len()));
        m.insert("duration".into(), json!(secs(it.duration_ms)));
        m.insert("size".into(), json!(it.size));
        m.insert("tracks".into(), json!(tracks));
    }
    o.insert("media".into(), media);
    o.insert("numFiles".into(), json!(it.tracks.len()));
    o.insert("size".into(), json!(it.size));
    o.insert("lastScan".into(), json!(it.updated_ms));
    o.insert("scanVersion".into(), json!(abs.compat_version));
    let files: Vec<Value> = (0..it.tracks.len())
        .map(|i| {
            let a = audio_file(it, ids, i);
            json!({
                "ino": a["ino"],
                "metadata": a["metadata"],
                "isSupplementary": null,
                "addedAt": it.added_ms,
                "updatedAt": it.updated_ms,
                "fileType": "audio"
            })
        })
        .collect();
    let mut files = files;
    if let Some(mut f) = ebook_file(abs, it, ids) {
        f["isSupplementary"] = json!(false);
        if let Some(m) = f.as_object_mut() {
            m.remove("ebookFormat");
        }
        files.push(f);
    }
    o.insert("libraryFiles".into(), json!(files));
    Value::Object(o)
}

fn library_json(abs: &AbsConfig, idx: &Index) -> Value {
    let updated = idx
        .cat
        .items
        .iter()
        .map(|i| i.updated_ms)
        .max()
        .unwrap_or(0);
    json!({
        "id": abs.library_id(),
        "name": "Audiobooks",
        "folders": [{
            "id": abs.folder_id(),
            "fullPath": "/audiobooks",
            "libraryId": abs.library_id(),
            "addedAt": abs.created_ms
        }],
        "displayOrder": 1,
        "icon": "database",
        "mediaType": "book",
        "provider": "audible",
        "settings": {
            "coverAspectRatio": 1,
            "disableWatcher": true,
            "autoScanCronExpression": null,
            "skipMatchingMediaWithAsin": false,
            "skipMatchingMediaWithIsbn": false,
            "audiobooksOnly": true,
            "epubsAllowScriptedContent": false,
            "hideSingleBookSeries": false,
            "onlyShowLaterBooksInContinueSeries": false,
            "metadataPrecedence": ["folderStructure", "audioMetatags", "nfoFile", "txtFiles", "opfFile", "absMetadata"],
            "markAsFinishedPercentComplete": null,
            "markAsFinishedTimeRemaining": 10
        },
        "lastScan": updated,
        "lastScanVersion": abs.compat_version,
        "createdAt": abs.created_ms,
        "lastUpdate": updated
    })
}

/// The authors of the visible items with how many books each has, by name.
fn authors_of(abs: &AbsConfig, idx: &Index, vis: &[usize]) -> Vec<Value> {
    let mut map: Vec<(String, String, u64, i64)> = Vec::new(); // id, name, books, added
    let mut at: HashMap<String, usize> = HashMap::new();
    for &n in vis {
        let it = idx.item(n);
        for (name, id) in it.authors.iter().zip(&idx.ids[n].authors) {
            match at.get(id) {
                Some(&k) => {
                    map[k].2 += 1;
                    map[k].3 = map[k].3.max(it.added_ms);
                }
                None => {
                    at.insert(id.clone(), map.len());
                    map.push((id.clone(), name.clone(), 1, it.added_ms));
                }
            }
        }
    }
    map.sort_by_key(|a| a.1.to_lowercase());
    map.into_iter()
        .map(|(id, name, books, added)| {
            json!({
                "id": id, "asin": null, "name": name, "description": null, "imagePath": null,
                "libraryId": abs.library_id(), "addedAt": added, "updatedAt": added,
                "numBooks": books, "lastFirst": last_first(std::slice::from_ref(&name))
            })
        })
        .collect()
}

fn narrators_of(idx: &Index, vis: &[usize]) -> Vec<Value> {
    let mut counts: std::collections::BTreeMap<String, u64> = Default::default();
    for &n in vis {
        let nar = idx.item(n).narrator.trim();
        if !nar.is_empty() {
            *counts.entry(nar.to_string()).or_default() += 1;
        }
    }
    counts
        .into_iter()
        .map(|(name, n)| {
            json!({"id": base64::engine::general_purpose::STANDARD.encode(&name), "name": name, "numBooks": n})
        })
        .collect()
}

fn param_usize(q: &HashMap<String, String>, key: &str, default: usize) -> usize {
    q.get(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

fn flag(q: &HashMap<String, String>, key: &str) -> bool {
    q.get(key)
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// What `filter=group.base64(value)` selects, decoded.
#[derive(Debug, PartialEq)]
enum Filter {
    None,
    Author(String),
    Series(String),
    Narrator(String),
    Tag(String),
    Language(String),
    /// `finished`, `not-finished`, `in-progress` or `not-started` of the asking account.
    Progress(String),
    /// `ebooks.<base64 of ebook | supplementary | no-ebook>`: with or without an e-book (a linked audiobook has one).
    Ebook(bool),
    /// A group that exists in Audiobookshelf but not here (genres, progress, ...): selects nothing,
    /// so a screen for it is empty rather than wrong.
    Nothing,
}

fn parse_filter(raw: Option<&String>) -> Filter {
    let Some(raw) = raw else {
        return Filter::None;
    };
    let Some((group, value)) = raw.split_once('.') else {
        return Filter::None;
    };
    let decode = |v: &str| -> Option<String> {
        let v = v.trim();
        let b = base64::engine::general_purpose::STANDARD
            .decode(v)
            .or_else(|_| base64::engine::general_purpose::URL_SAFE.decode(v))
            .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(v))
            .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(v))
            .ok()?;
        String::from_utf8(b).ok()
    };
    match group {
        "authors" | "series" | "narrators" | "tags" | "languages" | "genres" => {
            let Some(v) = decode(value) else {
                return Filter::Nothing;
            };
            match group {
                "authors" => Filter::Author(v),
                "series" => Filter::Series(v),
                "narrators" => Filter::Narrator(v),
                "tags" => Filter::Tag(v),
                "languages" => Filter::Language(v),
                _ => Filter::Nothing,
            }
        }
        "progress" => match decode(value) {
            Some(v)
                if matches!(
                    v.as_str(),
                    "finished" | "not-finished" | "in-progress" | "not-started"
                ) =>
            {
                Filter::Progress(v)
            }
            _ => Filter::Nothing,
        },
        "ebooks" => match decode(value).as_deref() {
            Some("ebook" | "supplementary") => Filter::Ebook(true),
            Some("no-ebook") => Filter::Ebook(false),
            _ => Filter::Nothing,
        },
        "issues" | "missing" | "invalid" | "publishers" | "publishedDecades" => Filter::Nothing,
        _ => Filter::None,
    }
}

fn filter_matches(
    f: &Filter,
    idx: &Index,
    n: usize,
    states: &HashMap<usize, bookx_core::contracts::ListenState>,
) -> bool {
    let it = idx.item(n);
    match f {
        Filter::None => true,
        Filter::Nothing => false,
        Filter::Author(id) => idx.ids[n].authors.iter().any(|a| a == id),
        Filter::Series(id) => idx.ids[n].series.as_deref() == Some(id.as_str()),
        Filter::Narrator(name) => it.narrator.eq_ignore_ascii_case(name),
        Filter::Tag(name) => it.tags.iter().any(|t| t.eq_ignore_ascii_case(name)),
        Filter::Language(l) => it.language.eq_ignore_ascii_case(l),
        Filter::Ebook(want) => it.ebook.is_some() == *want,
        Filter::Progress(kind) => {
            let s = states.get(&n);
            match kind.as_str() {
                "finished" => s.is_some_and(|s| s.finished),
                "not-finished" => !s.is_some_and(|s| s.finished),
                "in-progress" => s.is_some_and(|s| !s.finished && s.position_ms > 0),
                _ => !s.is_some_and(|s| s.finished || s.position_ms > 0),
            }
        }
    }
}

/// `GET /api/libraries`.
pub fn libraries(abs: &AbsConfig) -> Response {
    match abs.index() {
        Some(idx) => json_response(200, &json!({"libraries": [library_json(abs, &idx)]})),
        None => json_response(200, &json!({"libraries": []})),
    }
}

fn library_of(abs: &AbsConfig, id: &str) -> Option<Arc<Index>> {
    (id == abs.library_id()).then(|| abs.index()).flatten()
}

/// `GET /api/libraries/:id`.
pub fn library(abs: &AbsConfig, who: &AbsUser, id: &str, req: &Request) -> Response {
    let Some(idx) = library_of(abs, id) else {
        return not_found();
    };
    let lib = library_json(abs, &idx);
    if req
        .query_params()
        .get("include")
        .is_some_and(|i| i.split(',').any(|p| p == "filterdata"))
    {
        let vis = idx.visible(&who.access);
        return json_response(
            200,
            &json!({
                "filterdata": filterdata(abs, &idx, &vis),
                "issues": 0,
                "numUserPlaylists": 0,
                "library": lib
            }),
        );
    }
    json_response(200, &lib)
}

fn filterdata(abs: &AbsConfig, idx: &Index, vis: &[usize]) -> Value {
    let authors = authors_of(abs, idx, vis);
    let series = super::shelves::all_series(idx, vis);
    let langs: std::collections::BTreeSet<&str> = vis
        .iter()
        .map(|&n| idx.item(n).language.as_str())
        .filter(|l| !l.is_empty())
        .collect();
    let narrators: Vec<Value> = narrators_of(idx, vis)
        .into_iter()
        .map(|n| n["name"].clone())
        .collect();
    json!({
        "authors": authors.iter().map(|a| json!({"id": a["id"], "name": a["name"]})).collect::<Vec<_>>(),
        "genres": [],
        "tags": vis.iter().flat_map(|&n| idx.item(n).tags.iter().cloned()).collect::<std::collections::BTreeSet<_>>(),
        "series": series.iter().map(|s| json!({"id": s.id, "name": s.name})).collect::<Vec<_>>(),
        "narrators": narrators,
        "languages": langs,
        "publishers": [],
        "publishedDecades": [],
        "bookCount": vis.len(),
        "authorCount": authors.len(),
        "seriesCount": series.len(),
        "podcastCount": 0,
        "numIssues": 0,
        "loadedAt": abs.now()
    })
}

/// `GET /api/libraries/:id/items`.
pub fn library_items(abs: &AbsConfig, who: &AbsUser, id: &str, req: &Request) -> Response {
    let Some(idx) = library_of(abs, id) else {
        return not_found();
    };
    let q = req.query_params();
    let limit = param_usize(&q, "limit", 0);
    let page = param_usize(&q, "page", 0);
    let sort = q.get("sort").cloned().unwrap_or_default();
    let desc = flag(&q, "desc");
    let minified = flag(&q, "minified");
    let filter = parse_filter(q.get("filter"));
    let states: HashMap<usize, bookx_core::contracts::ListenState> =
        if matches!(filter, Filter::Progress(_)) {
            super::progress::states_of(abs, who, &idx)
                .into_iter()
                .collect()
        } else {
            HashMap::new()
        };
    let mut vis: Vec<usize> = idx
        .visible(&who.access)
        .into_iter()
        .filter(|&n| filter_matches(&filter, &idx, n, &states))
        .collect();
    sort_items(&idx, &mut vis, &sort, desc);
    let total = vis.len();
    let eff = if limit == 0 { total.max(1) } else { limit }.min(MAX_PAGE);
    let start = page.saturating_mul(eff).min(total);
    let end = (start + eff).min(total);
    let results: Vec<Value> = vis[start..end]
        .iter()
        .map(|&n| {
            if minified {
                item_min(abs, idx.item(n), &idx.ids[n])
            } else {
                item_full(abs, idx.item(n), &idx.ids[n], false)
            }
        })
        .collect();
    let mut body = json!({
        "results": results,
        "total": total,
        "limit": if limit == 0 { 0 } else { eff },
        "page": page,
        "sortDesc": desc,
        "mediaType": "book",
        "minified": minified,
        "collapseseries": false,
        "include": q.get("include").cloned().unwrap_or_default(),
        "offset": start,
    });
    if !sort.is_empty() {
        body["sortBy"] = json!(sort);
    }
    json_response(200, &body)
}

fn sort_items(idx: &Index, vis: &mut [usize], sort: &str, desc: bool) {
    let it = |n: usize| idx.item(n);
    match sort {
        "addedAt" => vis.sort_by_key(|&n| (it(n).added_ms, n)),
        "updatedAt" | "birthtime" | "mtime" => vis.sort_by_key(|&n| (it(n).updated_ms, n)),
        "media.duration" => vis.sort_by_key(|&n| (it(n).duration_ms, n)),
        "size" => vis.sort_by_key(|&n| (it(n).size, n)),
        "media.metadata.authorName" | "media.metadata.authorNameLF" => vis.sort_by(|&a, &b| {
            (&idx.author_key[a], &idx.title_key[a]).cmp(&(&idx.author_key[b], &idx.title_key[b]))
        }),
        "media.metadata.publishedYear" => vis.sort_by_key(|&n| (it(n).published_year, n)),
        _ => vis.sort_by(|&a, &b| idx.title_key[a].cmp(&idx.title_key[b]).then(a.cmp(&b))),
    }
    if desc {
        vis.reverse();
    }
}

/// `POST /api/items/batch/get`.
pub fn batch_get(abs: &AbsConfig, who: &AbsUser, req: &Request) -> Response {
    let Some(idx) = abs.index() else {
        return json_response(200, &json!({"libraryItems": []}));
    };
    let Ok(v) = serde_json::from_slice::<Value>(&req.body) else {
        return super::bad_request();
    };
    let Some(list) = v.get("libraryItemIds").and_then(Value::as_array) else {
        return super::bad_request();
    };
    if list.len() > MAX_BATCH {
        return super::bad_request();
    }
    let items: Vec<Value> = list
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|id| idx.find(id))
        .filter(|&n| who.access.allows_tags(&idx.item(n).tags))
        .map(|n| item_full(abs, idx.item(n), &idx.ids[n], true))
        .collect();
    json_response(200, &json!({"libraryItems": items}))
}

/// The item `id` if the account may see it.
pub fn visible_item(abs: &AbsConfig, who: &AbsUser, id: &str) -> Option<(Arc<Index>, usize)> {
    let idx = abs.index()?;
    let n = idx.find(id)?;
    who.access
        .allows_tags(&idx.item(n).tags)
        .then_some((idx, n))
}

/// `GET /api/items/:id`.
pub fn item(abs: &AbsConfig, who: &AbsUser, id: &str, req: &Request) -> Response {
    let Some((idx, n)) = visible_item(abs, who, id) else {
        return not_found();
    };
    let q = req.query_params();
    let mut v = item_full(abs, idx.item(n), &idx.ids[n], flag(&q, "expanded"));
    if q.get("include")
        .is_some_and(|i| i.split(',').any(|p| p == "progress"))
    {
        let state = abs
            .listen
            .as_ref()
            .and_then(|l| l.state(&who.listen_user, idx.item(n).book_id));
        if let Some(st) = state {
            v["userMediaProgress"] = super::progress::progress_json(abs, who, &idx, n, &st);
        }
    }
    json_response(200, &v)
}

/// What the first bytes say the image is.
fn sniff_image(head: &[u8]) -> Option<&'static str> {
    if head.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if head.starts_with(b"GIF8") {
        Some("image/gif")
    } else if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// `GET /api/items/:id/cover`: the original image (no resizing; `width`, `height`, `format` are ignored).
///
/// **No login**: Audiobookshelf serves covers to anybody who has the id since 2.17, the official app (which then sends no
/// token), Voice (whose image loader has none) and others rely on it, and a cover that needs a login is a missing cover in
/// them (recorded from 2.38.0: `GET /api/items/:id/cover?raw=1` without any token is `200 image/jpeg`). The id is an opaque
/// value derived from the library's secret, so it has to be known; an unknown id is 404 like an item without a cover.
pub fn cover(abs: &AbsConfig, id: &str, req: &Request) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let Some(n) = idx.find(id) else {
        return not_found();
    };
    let Some(rel) = idx.item(n).cover.as_deref() else {
        return not_found();
    };
    let Some(file) = crate::stream::open_contained(&idx.cat.library_root, rel) else {
        return not_found();
    };
    let Ok(head) = crate::stream::read_chunk(&file, 0, 16) else {
        return not_found();
    };
    let Some(mime) = sniff_image(&head) else {
        return not_found();
    };
    crate::stream::respond(req, file, mime, None).with_header("Cache-Control", "private, max-age=0")
}

/// `GET /api/libraries/:id/<sub>` for the screens of the apps.
pub fn library_sub(abs: &AbsConfig, who: &AbsUser, id: &str, sub: &str, req: &Request) -> Response {
    let Some(idx) = library_of(abs, id) else {
        return not_found();
    };
    let q = req.query_params();
    let vis = idx.visible(&who.access);
    match sub {
        "personalized" => json_response(200, &personalized(abs, who, &idx, &vis)),
        "series" => super::shelves::series_list(abs, who, &idx, &vis, &q),
        "collections" => super::shelves::collections_list(abs, &idx, &vis, &q),
        "playlists" => super::playlists::library_list(abs, who, &q),
        "authors" => json_response(200, &json!({"authors": authors_of(abs, &idx, &vis)})),
        "narrators" => json_response(200, &json!({"narrators": narrators_of(&idx, &vis)})),
        "filterdata" => json_response(200, &filterdata(abs, &idx, &vis)),
        "stats" => json_response(200, &stats(&idx, &vis, abs)),
        "search" => search(abs, &idx, &vis, &q),
        _ => not_found(),
    }
}

fn shelf(
    id: &str,
    label: &str,
    key: &str,
    kind: &str,
    entities: Vec<Value>,
    total: usize,
) -> Value {
    json!({"id": id, "label": label, "labelStringKey": key, "type": kind, "entities": entities, "total": total})
}

/// The shelves of the home screen of a library that has items; an empty library has none.
fn personalized(abs: &AbsConfig, who: &AbsUser, idx: &Index, vis: &[usize]) -> Value {
    if vis.is_empty() {
        return json!([]);
    }
    let mut states = super::progress::states_of(abs, who, idx);
    states.sort_by_key(|(n, s)| std::cmp::Reverse((s.updated_ms, *n)));
    let with_progress = |n: usize, _at: i64| item_min(abs, idx.item(n), &idx.ids[n]);
    let going: Vec<Value> = states
        .iter()
        .filter(|(_, s)| !s.finished && s.position_ms > 0)
        .take(SHELF)
        .map(|(n, s)| with_progress(*n, s.updated_ms))
        .collect();
    let again: Vec<Value> = states
        .iter()
        .filter(|(_, s)| s.finished)
        .take(SHELF)
        .map(|(n, s)| with_progress(*n, s.updated_ms))
        .collect();
    let mut shelves: Vec<Value> = Vec::new();
    if !going.is_empty() {
        let total = going.len();
        shelves.push(shelf(
            "continue-listening",
            "Continue Listening",
            "LabelContinueListening",
            "book",
            going,
            total,
        ));
    }
    let cont: Vec<Value> = super::shelves::continue_series(idx, vis, &states)
        .into_iter()
        .take(SHELF)
        .map(|(n, _)| {
            let mut v = item_min(abs, idx.item(n), &idx.ids[n]);
            // this shelf names the series and the number of the book (recorded from 2.38.0)
            let it = idx.item(n);
            if let Some(id) = &idx.ids[n].series {
                v["media"]["metadata"]["series"] = json!({
                    "id": id, "name": it.series.trim(), "sequence": it.series_index.map(seq)
                });
            }
            v
        })
        .collect();
    if !cont.is_empty() {
        let total = cont.len();
        shelves.push(shelf(
            "continue-series",
            "Continue Series",
            "LabelContinueSeries",
            "book",
            cont,
            total,
        ));
    }
    let book = |n: usize| item_min(abs, idx.item(n), &idx.ids[n]);
    let mut recent = vis.to_vec();
    recent.sort_by_key(|&n| std::cmp::Reverse((idx.item(n).added_ms, n)));
    let recent: Vec<Value> = recent.iter().take(SHELF).map(|&n| book(n)).collect();
    // "discover": a stable shuffle, so the shelf does not jump on every request
    let mut disc = vis.to_vec();
    disc.sort_by_key(|&n| ids_hash(&idx.ids[n].item));
    let disc: Vec<Value> = disc.iter().take(SHELF).map(|&n| book(n)).collect();
    let authors = authors_of(abs, idx, vis);
    let total_authors = authors.len();
    let mut newest = authors;
    for a in &mut newest {
        if let Some(o) = a.as_object_mut() {
            o.remove("lastFirst");
        }
    }
    newest.sort_by_key(|a| std::cmp::Reverse(a["addedAt"].as_i64().unwrap_or(0)));
    newest.truncate(SHELF);
    let n_recent = vis.len().min(SHELF);
    shelves.push(shelf(
        "recently-added",
        "Recently Added",
        "LabelRecentlyAdded",
        "book",
        recent,
        n_recent,
    ));
    let series: Vec<Value> = super::shelves::recent_series(idx, vis)
        .iter()
        .take(SHELF)
        .map(|s| super::shelves::series_json(abs, idx, s, true))
        .collect();
    if !series.is_empty() {
        let total = series.len();
        shelves.push(shelf(
            "recent-series",
            "Recent Series",
            "LabelRecentSeries",
            "series",
            series,
            total,
        ));
    }
    shelves.push(shelf(
        "discover",
        "Discover",
        "LabelDiscover",
        "book",
        disc,
        n_recent,
    ));
    if !again.is_empty() {
        let total = again.len();
        shelves.push(shelf(
            "listen-again",
            "Listen Again",
            "LabelListenAgain",
            "book",
            again,
            total,
        ));
    }
    shelves.push(shelf(
        "newest-authors",
        "Newest Authors",
        "LabelNewestAuthors",
        "authors",
        newest,
        total_authors.min(SHELF),
    ));
    Value::Array(shelves)
}

fn ids_hash(id: &str) -> u64 {
    let d = Sha256::digest(id.as_bytes());
    u64::from_be_bytes(d[..8].try_into().unwrap_or([0; 8]))
}

fn stats(idx: &Index, vis: &[usize], abs: &AbsConfig) -> Value {
    let dur: u64 = vis.iter().map(|&n| idx.item(n).duration_ms).sum();
    let size: u64 = vis.iter().map(|&n| idx.item(n).size).sum();
    let tracks: usize = vis.iter().map(|&n| idx.item(n).tracks.len()).sum();
    let authors = authors_of(abs, idx, vis);
    let mut by_len = vis.to_vec();
    by_len.sort_by_key(|&n| std::cmp::Reverse((idx.item(n).duration_ms, n)));
    let longest: Vec<Value> = by_len
        .iter()
        .take(SHELF)
        .map(|&n| json!({"id": idx.ids[n].item, "title": idx.item(n).title, "duration": secs(idx.item(n).duration_ms)}))
        .collect();
    let mut by_size = vis.to_vec();
    by_size.sort_by_key(|&n| std::cmp::Reverse((idx.item(n).size, n)));
    let largest: Vec<Value> = by_size
        .iter()
        .take(SHELF)
        .map(|&n| json!({"id": idx.ids[n].item, "title": idx.item(n).title, "size": idx.item(n).size}))
        .collect();
    let mut counted: Vec<&Value> = authors.iter().collect();
    counted.sort_by_key(|a| std::cmp::Reverse(a["numBooks"].as_u64().unwrap_or(0)));
    let top_authors: Vec<Value> = counted
        .iter()
        .take(SHELF)
        .map(|a| json!({"id": a["id"], "name": a["name"], "count": a["numBooks"]}))
        .collect();
    json!({
        "totalItems": vis.len(), "totalAuthors": authors.len(), "totalGenres": 0,
        "totalDuration": secs(dur), "longestItems": longest, "numAudioTracks": tracks,
        "totalSize": size, "largestItems": largest, "authorsWithCount": top_authors, "genresWithCount": []
    })
}

fn search(abs: &AbsConfig, idx: &Index, vis: &[usize], q: &HashMap<String, String>) -> Response {
    let needle = q
        .get("q")
        .map(|s| s.trim().to_lowercase())
        .unwrap_or_default();
    let limit = param_usize(q, "limit", SEARCH_DEFAULT).min(100);
    let mut books = Vec::new();
    if !needle.is_empty() {
        for &n in vis {
            let it = idx.item(n);
            let hit = if it.title.to_lowercase().contains(&needle) {
                Some(("title", it.title.clone()))
            } else if it.authors.join(", ").to_lowercase().contains(&needle) {
                Some(("authors", it.authors.join(", ")))
            } else if it.narrator.to_lowercase().contains(&needle) {
                Some(("narrators", it.narrator.clone()))
            } else {
                None
            };
            if let Some((key, text)) = hit {
                books.push(json!({
                    "libraryItem": item_min(abs, it, &idx.ids[n]),
                    "matchKey": key, "matchText": text
                }));
                if books.len() >= limit {
                    break;
                }
            }
        }
    }
    let (mut authors, mut narrators, mut series, mut tags) =
        (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    if !needle.is_empty() {
        let has = |t: &str| t.to_lowercase().contains(&needle);
        authors = authors_of(abs, idx, vis)
            .into_iter()
            .filter(|a| a["name"].as_str().is_some_and(has))
            .take(limit)
            .map(|mut a| {
                if let Some(o) = a.as_object_mut() {
                    o.remove("lastFirst");
                }
                a
            })
            .collect();
        narrators = narrators_of(idx, vis)
            .into_iter()
            .filter(|a| a["name"].as_str().is_some_and(has))
            .take(limit)
            .collect();
        series = super::shelves::all_series(idx, vis)
            .iter()
            .filter(|s| has(&s.name))
            .take(limit)
            .map(|s| super::shelves::series_search_json(abs, idx, s))
            .collect();
        let mut count: std::collections::BTreeMap<String, u64> = Default::default();
        for &n in vis {
            for t in &idx.item(n).tags {
                if has(t) && !t.eq_ignore_ascii_case(super::shelves::KIND_TAG) {
                    *count.entry(t.clone()).or_default() += 1;
                }
            }
        }
        tags = count
            .into_iter()
            .take(limit)
            .map(|(name, n)| json!({"name": name, "numItems": n}))
            .collect();
    }
    json_response(
        200,
        &json!({"book": books, "narrators": narrators, "tags": tags, "genres": [], "series": series, "authors": authors}),
    )
}

/// `GET /api/collections` and `/api/playlists`.
pub fn empty_named(name: &str) -> Response {
    json_response(200, &json!({ name: [] }))
}

/// `GET /api/authors/:id` (`include=items` the books, `include=series` the author's series with their books).
pub fn author(abs: &AbsConfig, who: &AbsUser, id: &str, req: &Request) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let vis = idx.visible(&who.access);
    let Some(a) = authors_of(abs, &idx, &vis)
        .into_iter()
        .find(|a| a["id"] == id)
    else {
        return not_found();
    };
    let mut a = a;
    if let Some(o) = a.as_object_mut() {
        o.remove("numBooks");
        o.remove("lastFirst");
    }
    let q = req.query_params();
    let include = |what: &str| {
        q.get("include")
            .is_some_and(|i| i.split(',').any(|p| p == what))
    };
    let books: Vec<usize> = vis
        .iter()
        .copied()
        .filter(|&n| idx.ids[n].authors.iter().any(|x| x == id))
        .collect();
    if include("items") {
        let items: Vec<Value> = books
            .iter()
            .map(|&n| item_min(abs, idx.item(n), &idx.ids[n]))
            .collect();
        a["libraryItems"] = json!(items);
    }
    if include("series") {
        let series: Vec<Value> = super::shelves::all_series(&idx, &books)
            .iter()
            .map(|s| {
                let items: Vec<Value> = s
                    .books
                    .iter()
                    .map(|&n| {
                        let mut v = item_min(abs, idx.item(n), &idx.ids[n]);
                        let it = idx.item(n);
                        v["media"]["metadata"]["series"] = json!({
                            "id": s.id, "name": s.name, "nameIgnorePrefix": title_ignore_prefix(&s.name),
                            "sequence": it.series_index.map(seq)
                        });
                        v
                    })
                    .collect();
                json!({"id": s.id, "name": s.name, "items": items})
            })
            .collect();
        a["series"] = json!(series);
    }
    json_response(200, &a)
}

/// `POST /api/libraries/:id/scan` and `POST /api/items/:id/scan`: Bookx keeps the files and the catalogue itself, so a
/// scan has nothing to do. An account that may see the library or item gets the answer a finished scan gives; no
/// account here is an administrator, which is the account the real server asks for, so nothing else changes.
pub fn scan(abs: &AbsConfig, who: &AbsUser, id: &str, item: bool) -> Response {
    if item {
        if visible_item(abs, who, id).is_none() {
            return not_found();
        }
        return json_response(200, &json!({"result": "UPTODATE"}));
    }
    if library_of(abs, id).is_none() {
        return not_found();
    }
    Response::new(200, "text/plain; charset=utf-8", b"OK".to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_authors_are_prepared_the_way_the_apps_sort_them() {
        assert_eq!(title_ignore_prefix("The Hobbit"), "Hobbit, The");
        assert_eq!(title_ignore_prefix("a tale"), "tale, A");
        assert_eq!(title_ignore_prefix("An Apple"), "An Apple");
        assert_eq!(title_ignore_prefix("Theory"), "Theory");
        assert_eq!(title_ignore_prefix("The"), "The");
        assert_eq!(title_ignore_prefix("The A Mix"), "A Mix, The");
        assert_eq!(strip_prefix_title("The Hobbit"), "Hobbit");
        assert_eq!(strip_prefix_title("A Tale"), "Tale");
        assert_eq!(strip_prefix_title("Theodore"), "Theodore");
        assert_eq!(strip_prefix_title("The "), "The");
        assert_eq!(
            last_first(&["Jane Q. Doe".into(), "Plato".into()]),
            "Doe, Jane Q., Plato"
        );
        assert_eq!(seq(2.0), "2");
        assert_eq!(seq(2.5), "2.5");
    }

    #[test]
    fn filters_are_decoded_and_unknown_groups_are_harmless() {
        let b = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
        let f = |s: String| parse_filter(Some(&s));
        assert_eq!(f(format!("authors.{}", b("x"))), Filter::Author("x".into()));
        assert_eq!(
            f(format!("narrators.{}", b("Ann"))),
            Filter::Narrator("Ann".into())
        );
        assert_eq!(f(format!("tags.{}", b("kids"))), Filter::Tag("kids".into()));
        assert_eq!(f("authors.!!!notbase64".into()), Filter::Nothing);
        assert_eq!(f("progress.abc".into()), Filter::Nothing);
        assert_eq!(f(format!("ebooks.{}", b("ebook"))), Filter::Ebook(true));
        assert_eq!(
            f("ebooks.ZWJvb2s=".into()),
            Filter::Ebook(true),
            "what the KOReader bridge sends"
        );
        assert_eq!(f(format!("ebooks.{}", b("no-ebook"))), Filter::Ebook(false));
        assert_eq!(f(format!("ebooks.{}", b("nonsense"))), Filter::Nothing);
        assert_eq!(f("whatever.abc".into()), Filter::None);
        assert_eq!(f("nodot".into()), Filter::None);
        assert_eq!(parse_filter(None), Filter::None);
    }

    #[test]
    fn images_are_told_by_their_first_bytes() {
        assert_eq!(sniff_image(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(sniff_image(b"\x89PNG\r\n\x1a\n...."), Some("image/png"));
        assert_eq!(sniff_image(b"GIF89a"), Some("image/gif"));
        assert_eq!(sniff_image(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(sniff_image(b"<svg><script>"), None);
        assert_eq!(sniff_image(b"<html>"), None);
        assert_eq!(sniff_image(b""), None);
    }

    #[test]
    fn inos_fit_a_double_are_odd_and_depend_on_the_inputs() {
        let a = ino_of(b"s", &["file", "1", "0", "10", "5"]);
        assert_eq!(a, ino_of(b"s", &["file", "1", "0", "10", "5"]));
        assert_ne!(a, ino_of(b"s", &["file", "1", "0", "11", "5"]));
        assert_ne!(a, ino_of(b"t", &["file", "1", "0", "10", "5"]));
        let n: u64 = a.parse().unwrap();
        assert!(n < 1 << 53 && n % 2 == 1);
    }
}

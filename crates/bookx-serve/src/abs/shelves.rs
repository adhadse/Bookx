//! Series and collections for the screens of the apps. Both are derived from the catalogue, read-only:
//!
//! * a **series** is the set of visible books that share a series name (the order is the series number, then the
//!   title); its id is the one the catalogue already derives from the name;
//! * a **collection** is a tag of the books (the same tags that limit an account), except the tag `Audiobook` that only
//!   says what kind of book it is. A collection an account has no book of does not exist for it.
//!
//! Playlists are not here: they belong to the account and live in the database (`playlists`).

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use super::catalogue::{Index, item_full, item_min, title_ignore_prefix};
use super::{AbsConfig, AbsUser, ids, json_response, not_found};
use crate::http::Response;

pub const KIND_TAG: &str = "audiobook";

pub struct Series {
    pub id: String,
    pub name: String,
    /// Positions in the catalogue, in series order.
    pub books: Vec<usize>,
    pub added_ms: i64,
    pub duration_ms: u64,
}

fn num(idx: &Index, n: usize) -> f64 {
    idx.item(n).series_index.unwrap_or(f64::MAX)
}

/// The series of the visible books, by name.
pub fn all_series(idx: &Index, vis: &[usize]) -> Vec<Series> {
    let mut map: BTreeMap<String, Series> = BTreeMap::new();
    for &n in vis {
        let (Some(id), it) = (&idx.ids[n].series, idx.item(n)) else {
            continue;
        };
        let s = map.entry(id.clone()).or_insert_with(|| Series {
            id: id.clone(),
            name: it.series.trim().to_string(),
            books: Vec::new(),
            added_ms: 0,
            duration_ms: 0,
        });
        s.books.push(n);
        s.added_ms = s.added_ms.max(it.added_ms);
        s.duration_ms += it.duration_ms;
    }
    let mut out: Vec<Series> = map.into_values().collect();
    for s in &mut out {
        s.books.sort_by(|&a, &b| {
            num(idx, a)
                .total_cmp(&num(idx, b))
                .then_with(|| idx.item(a).title.cmp(&idx.item(b).title))
                .then(a.cmp(&b))
        });
    }
    out.sort_by_key(|s| (s.name.to_lowercase(), s.id.clone()));
    out
}

/// A series as the apps read it (recorded from Audiobookshelf 2.38.0): no sequence field (the number is in the
/// `seriesName` of each book), the name with its prefix at the end, and `books` only where the route sends them.
pub fn series_json(abs: &AbsConfig, idx: &Index, s: &Series, with_books: bool) -> Value {
    let mut v = json!({
        "id": s.id, "name": s.name, "nameIgnorePrefix": title_ignore_prefix(&s.name),
        "description": null, "addedAt": s.added_ms, "updatedAt": s.added_ms, "libraryId": abs.library_id()
    });
    if with_books {
        let books: Vec<Value> = s
            .books
            .iter()
            .map(|&n| item_min(abs, idx.item(n), &idx.ids[n]))
            .collect();
        v["books"] = json!(books);
    }
    v
}

/// One hit of a search: the series without its books, and its books as full items.
pub fn series_search_json(abs: &AbsConfig, idx: &Index, s: &Series) -> Value {
    let books: Vec<Value> = s
        .books
        .iter()
        .map(|&n| item_full(abs, idx.item(n), &idx.ids[n], true))
        .collect();
    json!({"series": series_json(abs, idx, s, false), "books": books})
}

fn page_of<T: Clone>(list: &[T], limit: usize, page: usize) -> Vec<T> {
    if limit == 0 {
        return list.to_vec();
    }
    list.iter()
        .skip(page.saturating_mul(limit))
        .take(limit)
        .cloned()
        .collect()
}

fn param(q: &HashMap<String, String>, key: &str, default: usize) -> usize {
    q.get(key)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

fn on(q: &HashMap<String, String>, key: &str) -> bool {
    q.get(key)
        .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

fn listing(results: Vec<Value>, total: usize, q: &HashMap<String, String>) -> Response {
    let mut v = json!({
        "results": results, "total": total, "limit": param(q, "limit", 0), "page": param(q, "page", 0),
        "sortDesc": on(q, "desc"), "minified": on(q, "minified"),
        "include": q.get("include").cloned().unwrap_or_default()
    });
    // like the recorded server: only what the request asked for is echoed
    if let Some(sort) = q.get("sort") {
        v["sortBy"] = json!(sort);
    }
    if let Some(f) = q.get("filter") {
        v["filterBy"] = json!(f);
    }
    json_response(200, &v)
}

/// Does the series pass `progress.<kind>`? (`finished`: every book finished; `not-finished`: not every one; `in-progress`:
/// something started and not finished; `not-started`: nothing.)
fn progress_filter(
    kind: &str,
    s: &Series,
    by: &HashMap<usize, bookx_core::contracts::ListenState>,
) -> bool {
    let finished = s
        .books
        .iter()
        .filter(|n| by.get(n).is_some_and(|st| st.finished))
        .count();
    let started = s
        .books
        .iter()
        .filter(|n| {
            by.get(n)
                .is_some_and(|st| st.finished || st.position_ms > 0)
        })
        .count();
    match kind {
        "finished" => finished == s.books.len(),
        "not-finished" => finished != s.books.len(),
        "in-progress" => started > 0 && finished != s.books.len(),
        "not-started" => started == 0,
        _ => true,
    }
}

fn decode_progress(raw: &str) -> Option<String> {
    use base64::Engine;
    let (group, value) = raw.split_once('.')?;
    if group != "progress" {
        return None;
    }
    let b = base64::engine::general_purpose::STANDARD
        .decode(value)
        .or_else(|_| base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(value))
        .or_else(|_| base64::engine::general_purpose::STANDARD_NO_PAD.decode(value))
        .ok()?;
    String::from_utf8(b).ok()
}

/// `GET /api/libraries/:id/series`. Like the recorded server, a request without `limit` gets an empty page (and the total).
pub fn series_list(
    abs: &AbsConfig,
    who: &AbsUser,
    idx: &Index,
    vis: &[usize],
    q: &HashMap<String, String>,
) -> Response {
    let mut all = all_series(idx, vis);
    if let Some(kind) = q.get("filter").and_then(|f| decode_progress(f)) {
        let by: HashMap<usize, bookx_core::contracts::ListenState> =
            super::progress::states_of(abs, who, idx)
                .into_iter()
                .collect();
        all.retain(|s| progress_filter(&kind, s, &by));
    }
    match q.get("sort").map_or("name", String::as_str) {
        "numBooks" => all.sort_by_key(|s| s.books.len()),
        "totalDuration" => all.sort_by_key(|s| s.duration_ms),
        "addedAt" | "lastBookAdded" | "lastBookUpdated" => all.sort_by_key(|s| s.added_ms),
        _ => {}
    }
    if on(q, "desc") {
        all.reverse();
    }
    let total = all.len();
    let limit = param(q, "limit", 0);
    let slice = if limit == 0 {
        Vec::new()
    } else {
        page_of(&all.iter().collect::<Vec<_>>(), limit, param(q, "page", 0))
    };
    let results: Vec<Value> = slice
        .iter()
        .map(|s| series_json(abs, idx, s, true))
        .collect();
    listing(results, total, q)
}

/// `GET /api/series/:id` (`include=progress` adds the account's progress through it).
pub fn series(abs: &AbsConfig, who: &AbsUser, id: &str, q: &HashMap<String, String>) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let vis = idx.visible(&who.access);
    let Some(s) = all_series(&idx, &vis).into_iter().find(|s| s.id == id) else {
        return not_found();
    };
    let mut v = series_json(abs, &idx, &s, false);
    if q.get("include")
        .is_some_and(|i| i.split(',').any(|p| p == "progress"))
    {
        let by: HashMap<usize, bookx_core::contracts::ListenState> =
            super::progress::states_of(abs, who, &idx)
                .into_iter()
                .collect();
        let finished: Vec<&String> = s
            .books
            .iter()
            .filter(|n| by.get(n).is_some_and(|st| st.finished))
            .map(|&n| &idx.ids[n].item)
            .collect();
        v["progress"] = json!({
            "libraryItemIds": s.books.iter().map(|&n| &idx.ids[n].item).collect::<Vec<_>>(),
            "libraryItemIdsFinished": finished,
            "isFinished": finished.len() == s.books.len()
        });
    }
    json_response(200, &v)
}

// ---- collections ------------------------------------------------------------------------------------

pub struct Collection {
    pub id: String,
    pub name: String,
    pub books: Vec<usize>,
    pub updated_ms: i64,
}

pub fn collection_id(abs: &AbsConfig, name: &str) -> String {
    ids::derive(&abs.secret, "collection", &name.trim().to_lowercase())
}

/// The collections of the visible books, by name.
pub fn all_collections(abs: &AbsConfig, idx: &Index, vis: &[usize]) -> Vec<Collection> {
    let mut map: BTreeMap<String, Collection> = BTreeMap::new();
    for &n in vis {
        let it = idx.item(n);
        for t in &it.tags {
            let key = t.trim().to_lowercase();
            if key.is_empty() || key == KIND_TAG {
                continue;
            }
            let c = map.entry(key).or_insert_with(|| Collection {
                id: collection_id(abs, t),
                name: t.trim().to_string(),
                books: Vec::new(),
                updated_ms: 0,
            });
            c.books.push(n);
            c.updated_ms = c.updated_ms.max(it.added_ms);
        }
    }
    let mut out: Vec<Collection> = map.into_values().collect();
    for c in &mut out {
        c.books.sort_by(|&a, &b| {
            idx.item(a)
                .title
                .to_lowercase()
                .cmp(&idx.item(b).title.to_lowercase())
                .then(a.cmp(&b))
        });
    }
    out
}

pub fn collection_json(abs: &AbsConfig, idx: &Index, c: &Collection) -> Value {
    let books: Vec<Value> = c
        .books
        .iter()
        .map(|&n| item_full(abs, idx.item(n), &idx.ids[n], true))
        .collect();
    json!({
        "id": c.id, "libraryId": abs.library_id(), "name": c.name, "description": null,
        "lastUpdate": c.updated_ms, "createdAt": c.updated_ms, "books": books
    })
}

/// `GET /api/libraries/:id/collections`.
pub fn collections_list(
    abs: &AbsConfig,
    idx: &Index,
    vis: &[usize],
    q: &HashMap<String, String>,
) -> Response {
    let mut all = all_collections(abs, idx, vis);
    if on(q, "desc") {
        all.reverse();
    }
    let total = all.len();
    let slice = page_of(
        &all.iter().collect::<Vec<_>>(),
        param(q, "limit", 0),
        param(q, "page", 0),
    );
    let results: Vec<Value> = slice.iter().map(|c| collection_json(abs, idx, c)).collect();
    let mut q = q.clone();
    q.remove("sort");
    listing(results, total, &q)
}

/// `GET /api/collections`.
pub fn collections(abs: &AbsConfig, who: &AbsUser) -> Response {
    let Some(idx) = abs.index() else {
        return json_response(200, &json!({"collections": []}));
    };
    let vis = idx.visible(&who.access);
    let list: Vec<Value> = all_collections(abs, &idx, &vis)
        .iter()
        .map(|c| collection_json(abs, &idx, c))
        .collect();
    json_response(200, &json!({"collections": list}))
}

/// `GET /api/collections/:id`.
pub fn collection(abs: &AbsConfig, who: &AbsUser, id: &str) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let vis = idx.visible(&who.access);
    match all_collections(abs, &idx, &vis).iter().find(|c| c.id == id) {
        Some(c) => json_response(200, &collection_json(abs, &idx, c)),
        None => not_found(),
    }
}

// ---- shelves of the home screen ----------------------------------------------------------------------

/// "Continue Series": the next book of a series whose earlier book the account finished and that it has not started.
/// Newest finished first. Returns (book, when the earlier book was finished).
pub fn continue_series(
    idx: &Index,
    vis: &[usize],
    states: &[(usize, bookx_core::contracts::ListenState)],
) -> Vec<(usize, i64)> {
    let by: HashMap<usize, &bookx_core::contracts::ListenState> =
        states.iter().map(|(n, s)| (*n, s)).collect();
    let mut out = Vec::new();
    for s in all_series(idx, vis) {
        let mut last_finished: Option<(usize, i64)> = None;
        for (pos, &n) in s.books.iter().enumerate() {
            if by.get(&n).is_some_and(|st| st.finished) {
                last_finished = Some((pos, by[&n].updated_ms));
            }
        }
        let Some((pos, at)) = last_finished else {
            continue;
        };
        let next = s.books[pos + 1..]
            .iter()
            .find(|&&n| !by.get(&n).is_some_and(|st| st.finished));
        if let Some(&n) = next {
            if by.get(&n).is_none_or(|st| st.position_ms == 0) {
                out.push((n, at));
            }
        }
    }
    out.sort_by_key(|(n, at)| std::cmp::Reverse((*at, *n)));
    out
}

/// "Recent Series": the series with the newest book first.
pub fn recent_series(idx: &Index, vis: &[usize]) -> Vec<Series> {
    let mut all = all_series(idx, vis);
    all.sort_by_key(|s| std::cmp::Reverse(s.added_ms));
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paging_cuts_the_list_and_zero_means_all() {
        let v: Vec<u32> = (0..10).collect();
        assert_eq!(page_of(&v, 0, 5).len(), 10);
        assert_eq!(page_of(&v, 4, 1), vec![4, 5, 6, 7]);
        assert!(page_of(&v, 4, 9).is_empty());
        assert!(page_of(&v, 4, usize::MAX).is_empty());
    }
}

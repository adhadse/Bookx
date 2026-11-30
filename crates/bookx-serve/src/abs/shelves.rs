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

use super::catalogue::{Index, item_min};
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

fn seq_text(idx: &Index, n: usize) -> Value {
    match idx.item(n).series_index {
        Some(i) if i.fract() == 0.0 => json!((i as i64).to_string()),
        Some(i) => json!(i.to_string()),
        None => Value::Null,
    }
}

fn ignore_prefix(name: &str) -> String {
    let lower = name.trim();
    for p in ["the ", "a ", "an "] {
        if lower.len() > p.len() && lower[..p.len()].eq_ignore_ascii_case(p) {
            return lower[p.len()..].to_string();
        }
    }
    lower.to_string()
}

pub fn series_json(abs: &AbsConfig, idx: &Index, s: &Series) -> Value {
    let books: Vec<Value> = s
        .books
        .iter()
        .map(|&n| {
            let mut b = item_min(abs, idx.item(n), &idx.ids[n]);
            b["seriesSequence"] = seq_text(idx, n);
            b
        })
        .collect();
    json!({
        "id": s.id, "name": s.name, "nameIgnorePrefix": ignore_prefix(&s.name),
        "nameIgnorePrefixSort": ignore_prefix(&s.name).to_lowercase(), "type": "series",
        "books": books, "addedAt": s.added_ms, "totalDuration": s.duration_ms as f64 / 1000.0
    })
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

fn listing(results: Vec<Value>, total: usize, q: &HashMap<String, String>, sort: &str) -> Response {
    json_response(
        200,
        &json!({
            "results": results, "total": total,
            "limit": param(q, "limit", 0), "page": param(q, "page", 0),
            "sortBy": sort, "sortDesc": on(q, "desc"), "filterBy": "all",
            "minified": on(q, "minified"), "include": q.get("include").cloned().unwrap_or_default()
        }),
    )
}

/// `GET /api/libraries/:id/series`.
pub fn series_list(
    abs: &AbsConfig,
    idx: &Index,
    vis: &[usize],
    q: &HashMap<String, String>,
) -> Response {
    let mut all = all_series(idx, vis);
    let sort = q.get("sort").map_or("name", String::as_str);
    match sort {
        "numBooks" => all.sort_by_key(|s| s.books.len()),
        "totalDuration" => all.sort_by_key(|s| s.duration_ms),
        "addedAt" | "lastBookAdded" | "lastBookUpdated" => all.sort_by_key(|s| s.added_ms),
        _ => {}
    }
    if on(q, "desc") {
        all.reverse();
    }
    let total = all.len();
    let slice = page_of(
        &all.iter().collect::<Vec<_>>(),
        param(q, "limit", 0),
        param(q, "page", 0),
    );
    let results: Vec<Value> = slice.iter().map(|s| series_json(abs, idx, s)).collect();
    listing(results, total, q, sort)
}

/// `GET /api/series/:id`.
pub fn series(abs: &AbsConfig, who: &AbsUser, id: &str) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let vis = idx.visible(&who.access);
    match all_series(&idx, &vis).iter().find(|s| s.id == id) {
        Some(s) => json_response(200, &series_json(abs, &idx, s)),
        None => not_found(),
    }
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
        .map(|&n| item_min(abs, idx.item(n), &idx.ids[n]))
        .collect();
    let total: u64 = c.books.iter().map(|&n| idx.item(n).duration_ms).sum();
    json!({
        "id": c.id, "libraryId": abs.library_id(), "userId": null, "name": c.name, "description": null,
        "books": books, "lastUpdate": c.updated_ms, "createdAt": c.updated_ms,
        "totalDuration": total as f64 / 1000.0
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
    listing(results, total, q, "name")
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
    fn the_prefix_of_a_name_is_ignored_for_sorting() {
        assert_eq!(ignore_prefix("The Expanse"), "Expanse");
        assert_eq!(ignore_prefix("A Song"), "Song");
        assert_eq!(ignore_prefix("Theory"), "Theory");
        assert_eq!(ignore_prefix("The "), "The");
    }

    #[test]
    fn paging_cuts_the_list_and_zero_means_all() {
        let v: Vec<u32> = (0..10).collect();
        assert_eq!(page_of(&v, 0, 5).len(), 10);
        assert_eq!(page_of(&v, 4, 1), vec![4, 5, 6, 7]);
        assert!(page_of(&v, 4, 9).is_empty());
        assert!(page_of(&v, 4, usize::MAX).is_empty());
    }
}

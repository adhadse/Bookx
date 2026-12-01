//! Playlists of the Audiobookshelf-compatible API: a list of audiobooks of one account, made by its apps. Shapes, errors and
//! the odd rules were recorded from Audiobookshelf 2.38.0 (`docs/audiobookshelf-captures/60` to `66`):
//!
//! * the answer is the playlist `{id, name, libraryId, userId, description, lastUpdate, createdAt, items}`, each item
//!   `{libraryItemId, libraryItem}` with the item as the expanded item;
//! * a book already in the list is `400 Item already in playlist`, an unknown or invisible one `400 Library item not found`
//!   (not 404), a list without a name `400 Invalid playlist data`, removing the last book removes the playlist,
//!   `PATCH` with `items` must be the same length (it only reorders), an empty `name` is ignored;
//! * the list of an account holds its own playlists only; another account's id is `404 Playlist not found`.
//!
//! The store is `PlaylistStore` (the library's database); without one the lists are empty and nothing can be made.

use std::collections::HashMap;

use bookx_core::contracts::{
    PLAYLIST_MAX, PLAYLIST_MAX_BOOKS, PLAYLIST_MAX_DESCRIPTION, PLAYLIST_MAX_NAME, Playlist,
};
use serde_json::{Value, json};

use super::catalogue::{Index, item_full, visible_item};
use super::socketio::Push;
use super::{AbsConfig, AbsUser, bad_request, json_response, not_found};
use crate::http::{Request, Response};

fn text(status: u16, msg: &str) -> Response {
    Response::text(status, msg)
}

fn playlist_not_found() -> Response {
    text(404, "Playlist not found")
}

/// A playlist as the apps read it; books that are gone or that the account may not see are left out.
pub fn playlist_json(abs: &AbsConfig, u: &AbsUser, idx: &Index, p: &Playlist) -> Value {
    let items: Vec<Value> = p
        .books
        .iter()
        .filter_map(|&b| idx.find_book(b))
        .filter(|&n| u.access.allows_tags(&idx.item(n).tags))
        .map(|n| json!({"libraryItemId": idx.ids[n].item, "libraryItem": item_full(abs, idx.item(n), &idx.ids[n], true)}))
        .collect();
    json!({
        "id": p.id, "name": p.name, "libraryId": abs.library_id(), "userId": u.id(abs),
        "description": if p.description.is_empty() { Value::Null } else { json!(p.description) },
        "lastUpdate": p.updated_ms, "createdAt": p.created_ms, "items": items
    })
}

fn publish(abs: &AbsConfig, u: &AbsUser, event: &'static str, payload: Value) {
    abs.events
        .publish(&u.name, Push::Playlist { event, payload });
}

/// `GET /api/playlists`.
pub fn list(abs: &AbsConfig, u: &AbsUser) -> Response {
    json_response(200, &json!({"playlists": all(abs, u)}))
}

fn all(abs: &AbsConfig, u: &AbsUser) -> Vec<Value> {
    let (Some(store), Some(idx)) = (abs.playlists.as_ref(), abs.index()) else {
        return Vec::new();
    };
    store
        .playlists(&u.name)
        .iter()
        .map(|p| playlist_json(abs, u, &idx, p))
        .collect()
}

/// `GET /api/libraries/:id/playlists`.
pub fn library_list(abs: &AbsConfig, u: &AbsUser, q: &HashMap<String, String>) -> Response {
    let all = all(abs, u);
    json_response(
        200,
        &json!({
            "results": all, "total": all.len(),
            "limit": q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0),
            "page": q.get("page").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0)
        }),
    )
}

fn found(abs: &AbsConfig, u: &AbsUser, id: &str) -> Option<Playlist> {
    abs.playlists.as_ref()?.playlist(&u.name, id)
}

/// `GET /api/playlists/:id`.
pub fn one(abs: &AbsConfig, u: &AbsUser, id: &str) -> Response {
    let (Some(p), Some(idx)) = (found(abs, u, id), abs.index()) else {
        return playlist_not_found();
    };
    json_response(200, &playlist_json(abs, u, &idx, &p))
}

fn item_ids(v: &Value) -> Option<Vec<String>> {
    v.as_array()?
        .iter()
        .map(|i| {
            i.get("libraryItemId")
                .and_then(Value::as_str)
                .map(String::from)
        })
        .collect()
}

/// The book ids of the items the account may see; `None` when one is unknown.
fn books_of(abs: &AbsConfig, u: &AbsUser, ids: &[String]) -> Option<Vec<u64>> {
    ids.iter()
        .map(|id| visible_item(abs, u, id).map(|(idx, n)| idx.item(n).book_id))
        .collect()
}

fn clean(s: &str, max: usize) -> String {
    let t = s.trim();
    let mut end = t.len().min(max);
    while !t.is_char_boundary(end) {
        end -= 1;
    }
    t[..end].to_string()
}

fn save(abs: &AbsConfig, p: &Playlist) -> bool {
    abs.playlists
        .as_ref()
        .is_some_and(|s| s.put_playlist(p).is_ok())
}

fn reply(abs: &AbsConfig, u: &AbsUser, p: &Playlist, event: &'static str) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let v = playlist_json(abs, u, &idx, p);
    publish(abs, u, event, v.clone());
    json_response(200, &v)
}

fn new_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// `POST /api/playlists`: `{libraryId, name, description?, items?}`.
pub fn create(abs: &AbsConfig, u: &AbsUser, req: &Request) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    let name = body
        .get("name")
        .and_then(Value::as_str)
        .map(|n| clean(n, PLAYLIST_MAX_NAME))
        .unwrap_or_default();
    let lib = body.get("libraryId").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() || lib.is_empty() {
        return text(400, "Invalid playlist data");
    }
    if lib != abs.library_id() || abs.playlists.is_none() {
        return text(500, "Failed to create playlist");
    }
    let ids = match body.get("items") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => match item_ids(v) {
            Some(i) if i.len() <= PLAYLIST_MAX_BOOKS => i,
            _ => return text(400, "Invalid playlist items"),
        },
    };
    let Some(books) = books_of(abs, u, &ids) else {
        return text(400, "Library item not found");
    };
    let now = abs.now();
    let p = Playlist {
        id: new_id(),
        user: u.name.clone(),
        name,
        description: body
            .get("description")
            .and_then(Value::as_str)
            .map(|d| clean(d, PLAYLIST_MAX_DESCRIPTION))
            .unwrap_or_default(),
        created_ms: now,
        updated_ms: now,
        books,
    };
    if !save(abs, &p) {
        return text(500, "Failed to create playlist");
    }
    reply(abs, u, &p, "playlist_added")
}

/// `POST /api/playlists/collection/:id`: a playlist of the books of a collection, named like it.
pub fn from_collection(abs: &AbsConfig, u: &AbsUser, id: &str) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let vis = idx.visible(&u.access);
    let Some(c) = super::shelves::all_collections(abs, &idx, &vis)
        .into_iter()
        .find(|c| c.id == id)
    else {
        return text(404, "Collection not found");
    };
    let now = abs.now();
    let p = Playlist {
        id: new_id(),
        user: u.name.clone(),
        name: clean(&c.name, PLAYLIST_MAX_NAME),
        description: String::new(),
        created_ms: now,
        updated_ms: now,
        books: c
            .books
            .iter()
            .take(PLAYLIST_MAX_BOOKS)
            .map(|&n| idx.item(n).book_id)
            .collect(),
    };
    if !save(abs, &p) {
        return text(500, "Failed to create playlist");
    }
    reply(abs, u, &p, "playlist_added")
}

/// `PATCH /api/playlists/:id`: `name`, `description`, and `items` only to reorder (the same books).
pub fn update(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    let Some(mut p) = found(abs, u, id) else {
        return playlist_not_found();
    };
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    if !body.is_object() {
        return bad_request();
    }
    if let Some(items) = body.get("items") {
        let Some(ids) = item_ids(items) else {
            return text(400, "Invalid playlist items");
        };
        if ids.len() != p.books.len() {
            return text(400, "Invalid playlist items. Length mismatch");
        }
        let Some(books) = books_of(abs, u, &ids) else {
            return text(400, "Invalid playlist items");
        };
        p.books = books;
    }
    if let Some(n) = body
        .get("name")
        .and_then(Value::as_str)
        .map(|n| clean(n, PLAYLIST_MAX_NAME))
        .filter(|n| !n.is_empty())
    {
        p.name = n;
    }
    if let Some(d) = body.get("description") {
        p.description = d
            .as_str()
            .map(|d| clean(d, PLAYLIST_MAX_DESCRIPTION))
            .unwrap_or_default();
    }
    p.updated_ms = abs.now();
    if !save(abs, &p) {
        return text(500, "Failed to update playlist");
    }
    reply(abs, u, &p, "playlist_updated")
}

/// `DELETE /api/playlists/:id`.
pub fn delete(abs: &AbsConfig, u: &AbsUser, id: &str) -> Response {
    let Some(p) = found(abs, u, id) else {
        return playlist_not_found();
    };
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let v = playlist_json(abs, u, &idx, &p);
    if !abs
        .playlists
        .as_ref()
        .is_some_and(|s| s.delete_playlist(&u.name, id).unwrap_or(false))
    {
        return text(500, "Failed to delete playlist");
    }
    publish(abs, u, "playlist_removed", v);
    Response::new(200, "text/plain; charset=utf-8", b"OK".to_vec())
}

/// Adds the books, refusing one that is already there or unknown.
fn add(abs: &AbsConfig, u: &AbsUser, id: &str, ids: &[String]) -> Response {
    let Some(mut p) = found(abs, u, id) else {
        return playlist_not_found();
    };
    let Some(books) = books_of(abs, u, ids) else {
        return text(400, "Library item not found");
    };
    if books.iter().any(|b| p.books.contains(b)) {
        return text(400, "Item already in playlist");
    }
    if p.books.len() + books.len() > PLAYLIST_MAX_BOOKS {
        return text(400, "Invalid request body items");
    }
    p.books.extend(books);
    p.updated_ms = abs.now();
    if !save(abs, &p) {
        return text(500, "Failed to update playlist");
    }
    reply(abs, u, &p, "playlist_updated")
}

/// `POST /api/playlists/:id/item`: `{libraryItemId}`.
pub fn add_item(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    let Some(item) = body.get("libraryItemId").and_then(Value::as_str) else {
        return text(400, "Invalid request body");
    };
    add(abs, u, id, &[item.to_string()])
}

/// `POST /api/playlists/:id/batch/add`: `{items: [{libraryItemId}]}`.
pub fn batch_add(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    let ids = serde_json::from_slice::<Value>(&req.body)
        .ok()
        .and_then(|b| item_ids(b.get("items")?));
    match ids {
        Some(ids) if !ids.is_empty() && ids.len() <= PLAYLIST_MAX_BOOKS => add(abs, u, id, &ids),
        _ => text(400, "Invalid request body items"),
    }
}

/// Removes the books; a playlist without books is removed (as Audiobookshelf does).
fn remove(abs: &AbsConfig, u: &AbsUser, id: &str, ids: &[String]) -> Response {
    let Some(mut p) = found(abs, u, id) else {
        return playlist_not_found();
    };
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let gone: Vec<u64> = ids
        .iter()
        .filter_map(|i| idx.find(i))
        .map(|n| idx.item(n).book_id)
        .collect();
    p.books.retain(|b| !gone.contains(b));
    p.updated_ms = abs.now();
    if p.books.is_empty() {
        let v = playlist_json(abs, u, &idx, &p);
        if let Some(s) = abs.playlists.as_ref() {
            let _ = s.delete_playlist(&u.name, id);
        }
        publish(abs, u, "playlist_removed", v.clone());
        return json_response(200, &v);
    }
    if !save(abs, &p) {
        return text(500, "Failed to update playlist");
    }
    reply(abs, u, &p, "playlist_updated")
}

/// `DELETE /api/playlists/:id/item/:itemId`.
pub fn remove_item(abs: &AbsConfig, u: &AbsUser, id: &str, item: &str) -> Response {
    let Some(p) = found(abs, u, id) else {
        return playlist_not_found();
    };
    let in_list = abs
        .index()
        .and_then(|i| i.find(item).map(|n| i.item(n).book_id))
        .is_some_and(|b| p.books.contains(&b));
    if !in_list {
        return text(404, "Media item not found in playlist");
    }
    remove(abs, u, id, &[item.to_string()])
}

/// `POST /api/playlists/:id/batch/remove`: `{items: [{libraryItemId}]}`; an item that is not there is ignored.
pub fn batch_remove(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    let ids = serde_json::from_slice::<Value>(&req.body)
        .ok()
        .and_then(|b| item_ids(b.get("items")?));
    match ids {
        Some(ids) if ids.len() <= PLAYLIST_MAX_BOOKS => remove(abs, u, id, &ids),
        _ => text(400, "Invalid request body items"),
    }
}

/// How many playlists an account may have (for the docs and the tests).
pub const MAX: usize = PLAYLIST_MAX;

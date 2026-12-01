//! Listening progress, bookmarks and the local-session uploads of the apps.
//!
//! A place is one row of the listening tables per account and book ([`ListenStore`]); the account `bookx`
//! is the row of the desktop player (`listen_user ""`), so the phone and the player share one place.
//!
//! The merge rules mirror the real server's, because the apps depend on them (research section 8.3):
//! * `session/:id/sync`, `session/:id/close` and `PATCH me/progress` write unconditionally and stamp
//!   the row with the time of the write (or the app's `lastUpdate`, if it is not in the future);
//! * `session/local` and `local-all` write only when the session is not older than the stored row;
//! * a write of the place that is already stored changes nothing, so `lastUpdate` stays and two
//!   devices do not pass the place back and forth;
//! * a place is never moved by a read; a finished book stays finished until a later write puts the
//!   position away from the end (or says it is not finished); a position is clamped to the book.

use std::collections::HashMap;

use bookx_core::contracts::{ListenBookmark, ListenSession, ListenState, ListenStore};
use serde_json::{Value, json};

use super::catalogue::{self, Index, visible_item};
use super::{AbsConfig, AbsUser, bad_request, ids, json_response, not_found};
use crate::http::{Request, Response};

/// A book counts as finished when this little is left (Audiobookshelf's `markAsFinishedTimeRemaining`).
pub const FINISH_WITHIN_MS: u64 = 10_000;
/// A client's own `lastUpdate` may be this far ahead of the server's clock.
pub const FUTURE_SLACK_MS: i64 = 60_000;
/// Sessions one `local-all` may carry.
pub const MAX_LOCAL_SESSIONS: usize = 500;
/// Entries one `batch/update` may carry.
pub const MAX_BATCH_UPDATES: usize = 500;
const MAX_TITLE: usize = 2000;

/// What a write says about the place; absent fields leave the stored value.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Update {
    pub position_ms: Option<u64>,
    /// `isFinished` when the app said it.
    pub finished: Option<bool>,
    /// The app's own time of the update, when it gave one.
    pub stamp_ms: Option<i64>,
    pub device: String,
}

/// How strong a write is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The app's say wins (sync, close, PATCH).
    Always,
    /// Only if the stored row is not newer than the write (local sessions).
    IfNotOlder,
}

/// The row to write after `up`, or `None` when nothing changes. Pure.
pub fn merge(
    old: Option<&ListenState>,
    total_ms: u64,
    up: &Update,
    mode: Mode,
    now_ms: i64,
) -> Option<ListenState> {
    let stamp = up
        .stamp_ms
        .map_or(now_ms, |s| s.min(now_ms.saturating_add(FUTURE_SLACK_MS)));
    if let (Mode::IfNotOlder, Some(o)) = (mode, old) {
        if o.updated_ms > stamp {
            return None;
        }
    }
    let clamp = |p: u64| if total_ms > 0 { p.min(total_ms) } else { p };
    let old_pos = old.map_or(0, |o| o.position_ms);
    let old_fin = old.is_some_and(|o| o.finished);
    let mut pos = up.position_ms.map_or(old_pos, clamp);
    let finished = match up.finished {
        Some(true) => true,
        Some(false) => {
            // "mark as not finished" on a finished book starts it again, unless a position came with it
            if old_fin && up.position_ms.is_none() {
                pos = 0;
            }
            false
        }
        None => match up.position_ms {
            Some(p) => {
                total_ms > 0 && p > 0 && total_ms.saturating_sub(clamp(p)) < FINISH_WITHIN_MS
            }
            None => old_fin,
        },
    };
    if let Some(o) = old {
        if o.position_ms == pos && o.finished == finished {
            return None;
        }
    }
    Some(ListenState {
        position_ms: pos,
        speed: old.map_or(1.0, |o| o.speed),
        finished,
        updated_ms: stamp,
        device: up.device.clone(),
    })
}

pub fn ms_of_secs(s: f64) -> Option<u64> {
    (s.is_finite() && s < 1e12).then(|| (s.max(0.0) * 1000.0).round() as u64)
}

fn num(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn boolean(v: &Value) -> Option<bool> {
    match v {
        Value::Bool(b) => Some(*b),
        Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "true" | "1" => Some(true),
            "false" | "0" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

/// A body field that should have been a number or a flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadNumber;

/// The update an app's progress or sync body describes. `Err` for a number that is not a number.
pub fn update_from(body: &Value, device: &str) -> Result<Update, BadNumber> {
    let mut up = Update {
        device: device.chars().take(100).collect(),
        ..Update::default()
    };
    if let Some(v) = body.get("currentTime").filter(|v| !v.is_null()) {
        up.position_ms = Some(ms_of_secs(num(v).ok_or(BadNumber)?).ok_or(BadNumber)?);
    }
    if let Some(v) = body.get("isFinished").filter(|v| !v.is_null()) {
        up.finished = Some(boolean(v).ok_or(BadNumber)?);
    }
    if let Some(v) = body.get("lastUpdate").filter(|v| !v.is_null()) {
        let t = num(v).ok_or(BadNumber)?;
        if t.is_finite() && t > 0.0 && t < 1e15 {
            up.stamp_ms = Some(t as i64);
        }
    }
    Ok(up)
}

/// The position a body gives as a fraction of the book (`progress` 0..1), only used when there is
/// no `currentTime`.
fn fraction_of(body: &Value, total_ms: u64) -> Option<u64> {
    let p = num(body.get("progress")?)?;
    (p.is_finite() && (0.0..=1.0).contains(&p) && total_ms > 0)
        .then(|| (p * total_ms as f64).round() as u64)
}

pub fn progress_id(abs: &AbsConfig, u: &AbsUser, item_id: &str) -> String {
    ids::derive(&abs.secret, "progress", &format!("{}\0{item_id}", u.name))
}

/// The media progress object of Audiobookshelf for one book.
pub fn progress_json(
    abs: &AbsConfig,
    u: &AbsUser,
    idx: &Index,
    n: usize,
    s: &ListenState,
) -> Value {
    let total = idx.item(n).duration_ms;
    let ids = &idx.ids[n];
    let progress = if s.finished {
        1.0
    } else if total == 0 {
        0.0
    } else {
        (s.position_ms as f64 / total as f64).min(1.0)
    };
    let (location, ebook_progress) = match idx.item(n).ebook.as_ref() {
        Some(e) => {
            let share = super::ebook::progress_of(e, s.position_ms, s.finished);
            let loc = super::ebook::location_for(
                abs.ebook_places.as_ref(),
                &u.listen_user,
                idx.item(n).book_id,
                share,
            );
            (loc.map_or(Value::Null, Value::from), json!(share))
        }
        None => (Value::Null, json!(0)),
    };
    json!({
        "id": progress_id(abs, u, &ids.item),
        "userId": u.id(abs),
        "libraryItemId": ids.item,
        "episodeId": null,
        "mediaItemId": ids.media,
        "mediaItemType": "book",
        "duration": total as f64 / 1000.0,
        "progress": progress,
        "currentTime": s.position_ms as f64 / 1000.0,
        "isFinished": s.finished,
        "hideFromContinueListening": false,
        "ebookLocation": location,
        "ebookProgress": ebook_progress,
        "lastUpdate": s.updated_ms,
        "startedAt": s.updated_ms,
        "finishedAt": if s.finished { json!(s.updated_ms) } else { Value::Null }
    })
}

/// Bookmarks as the apps see them: keyed by the second.
fn bookmark_json(item_id: &str, b: &ListenBookmark) -> Value {
    json!({
        "libraryItemId": item_id,
        "time": b.position_ms as f64 / 1000.0,
        "title": b.note,
        "createdAt": b.created_ms
    })
}

fn bookmark_key(position_ms: u64) -> String {
    format!("t{}", (position_ms as f64 / 1000.0).round() as u64)
}

/// The places of an account in the items it may see: (position in the catalogue, row).
pub fn states_of(abs: &AbsConfig, u: &AbsUser, idx: &Index) -> Vec<(usize, ListenState)> {
    let Some(store) = abs.listen.as_ref() else {
        return Vec::new();
    };
    let by_book: HashMap<u64, usize> = idx
        .cat
        .items
        .iter()
        .enumerate()
        .map(|(n, it)| (it.book_id, n))
        .collect();
    store
        .all_states(&u.listen_user)
        .into_iter()
        .filter_map(|(book, s)| by_book.get(&book).map(|&n| (n, s)))
        .filter(|(n, _)| u.access.allows_tags(&idx.item(*n).tags))
        .collect()
}

/// `mediaProgress` and `bookmarks` of the login payload and `GET /api/me`.
pub fn user_extras(abs: &AbsConfig, u: &AbsUser) -> (Vec<Value>, Vec<Value>) {
    let (Some(idx), Some(store)) = (abs.index(), abs.listen.as_ref()) else {
        return (Vec::new(), Vec::new());
    };
    let progress = states_of(abs, u, &idx)
        .iter()
        .map(|(n, s)| progress_json(abs, u, &idx, *n, s))
        .collect();
    let mut marks = Vec::new();
    for (n, it) in idx.cat.items.iter().enumerate() {
        if !u.access.allows_tags(&it.tags) {
            continue;
        }
        for b in store.bookmarks(&u.listen_user, it.book_id) {
            marks.push(bookmark_json(&idx.ids[n].item, &b));
        }
    }
    (progress, marks)
}

/// Tells the open sockets of the account that a place moved.
pub fn publish_progress(
    abs: &AbsConfig,
    u: &AbsUser,
    idx: &Index,
    n: usize,
    session_id: &str,
    device: &str,
) {
    if abs.events.listeners() == 0 {
        return;
    }
    let Some(state) = abs
        .listen
        .as_ref()
        .and_then(|l| l.state(&u.listen_user, idx.item(n).book_id))
    else {
        return;
    };
    let data = progress_json(abs, u, idx, n, &state);
    abs.events.publish(
        &u.name,
        super::socketio::Push::ItemProgress {
            progress_id: progress_id(abs, u, &idx.ids[n].item),
            session_id: session_id.to_string(),
            device: device.to_string(),
            data,
        },
    );
}

/// Tells the open sockets of the account that its user object changed (progress, bookmarks).
pub fn publish_user(abs: &AbsConfig, u: &AbsUser) {
    abs.events
        .publish(&u.name, super::socketio::Push::UserUpdated);
}

fn writable(abs: &AbsConfig) -> Option<&dyn ListenStore> {
    abs.listen.as_deref()
}

/// The listening tables are not there or refused the write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreError;

/// Applies `up` to the place of `u` in item `n`; true when a row was written.
pub fn apply(
    abs: &AbsConfig,
    u: &AbsUser,
    idx: &Index,
    n: usize,
    up: &Update,
    mode: Mode,
) -> Result<bool, StoreError> {
    let store = writable(abs).ok_or(StoreError)?;
    let it = idx.item(n);
    let old = store.state(&u.listen_user, it.book_id);
    match merge(old.as_ref(), it.duration_ms, up, mode, abs.now()) {
        Some(row) => {
            store
                .put_state(&u.listen_user, it.book_id, &row)
                .map_err(|_| StoreError)?;
            Ok(true)
        }
        None => Ok(false),
    }
}

fn ok() -> Response {
    Response::new(200, "text/plain; charset=utf-8", b"OK".to_vec())
}

fn server_error() -> Response {
    Response::text(500, "Internal error")
}

/// `GET /api/me/progress/:id`.
pub fn get(abs: &AbsConfig, u: &AbsUser, id: &str) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let state = abs
        .listen
        .as_ref()
        .and_then(|s| s.state(&u.listen_user, idx.item(n).book_id));
    match state {
        Some(s) => json_response(200, &progress_json(abs, u, &idx, n, &s)),
        None => not_found(),
    }
}

/// `GET /api/me/progress`.
pub fn all(abs: &AbsConfig, u: &AbsUser) -> Response {
    let (progress, _) = user_extras(abs, u);
    json_response(200, &json!({"mediaProgress": progress}))
}

fn patch_one(
    abs: &AbsConfig,
    u: &AbsUser,
    id: &str,
    body: &Value,
    device: &str,
) -> Result<(), Response> {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return Err(not_found());
    };
    let mut up = update_from(body, device).map_err(|_| bad_request())?;
    if up.position_ms.is_none() {
        up.position_ms = fraction_of(body, idx.item(n).duration_ms);
    }
    // a linked e-book: where the reader is moves the listening place when the app said nothing about the audio
    let ebook = idx.item(n).ebook.as_ref();
    let said_progress = body
        .get("ebookProgress")
        .and_then(Value::as_f64)
        .filter(|p| p.is_finite() && (0.0..=1.0).contains(p));
    if let (Some(e), Some(p)) = (ebook, said_progress) {
        if up.position_ms.is_none() && up.finished.is_none() {
            up.position_ms = Some(super::ebook::ms_at(&e.anchors, p));
        }
    }
    apply(abs, u, &idx, n, &up, Mode::Always).map_err(|_| not_found())?;
    if let (Some(_), Some(p), Some(loc)) = (
        ebook,
        said_progress,
        body.get("ebookLocation").and_then(Value::as_str),
    ) {
        super::ebook::remember(
            abs.ebook_places.as_ref(),
            &u.listen_user,
            idx.item(n).book_id,
            loc,
            p,
            abs.now(),
        );
    }
    Ok(())
}

/// `PATCH /api/me/progress/:id`.
pub fn patch(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    if !body.is_object() {
        return bad_request();
    }
    match patch_one(abs, u, id, &body, &device_of(req)) {
        Ok(()) => {
            publish_user(abs, u);
            ok()
        }
        Err(r) => r,
    }
}

/// `PATCH /api/me/progress/batch/update`.
pub fn patch_batch(abs: &AbsConfig, u: &AbsUser, req: &Request) -> Response {
    let Ok(Value::Array(list)) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    if list.len() > MAX_BATCH_UPDATES {
        return bad_request();
    }
    let device = device_of(req);
    // check the whole list before writing any of it
    for e in &list {
        let Some(id) = e.get("libraryItemId").and_then(Value::as_str) else {
            return bad_request();
        };
        if visible_item(abs, u, id).is_none() {
            return not_found();
        }
        if update_from(e, &device).is_err() {
            return bad_request();
        }
    }
    for e in &list {
        let id = e.get("libraryItemId").and_then(Value::as_str).unwrap_or("");
        if let Err(r) = patch_one(abs, u, id, e, &device) {
            return r;
        }
    }
    publish_user(abs, u);
    ok()
}

/// `DELETE /api/me/progress/:progressId`: the book is not started any more (the row stays, at the start,
/// so the other devices learn of it; nothing else is lost).
pub fn delete(abs: &AbsConfig, u: &AbsUser, progress_id_: &str) -> Response {
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let Some((n, _)) = states_of(abs, u, &idx)
        .into_iter()
        .find(|(n, _)| progress_id(abs, u, &idx.ids[*n].item) == progress_id_)
    else {
        return not_found();
    };
    let up = Update {
        position_ms: Some(0),
        finished: Some(false),
        device: "app".into(),
        ..Update::default()
    };
    match apply(abs, u, &idx, n, &up, Mode::Always) {
        Ok(_) => {
            publish_user(abs, u);
            ok()
        }
        Err(_) => server_error(),
    }
}

/// `GET /api/me/items-in-progress`.
pub fn in_progress(abs: &AbsConfig, u: &AbsUser, req: &Request) -> Response {
    let Some(idx) = abs.index() else {
        return json_response(200, &json!({"libraryItems": []}));
    };
    let limit = req
        .query_params()
        .get("limit")
        .and_then(|l| l.parse::<usize>().ok())
        .filter(|l| *l > 0)
        .unwrap_or(25)
        .min(200);
    let mut rows: Vec<(usize, ListenState)> = states_of(abs, u, &idx)
        .into_iter()
        .filter(|(_, s)| !s.finished && s.position_ms > 0)
        .collect();
    rows.sort_by_key(|(n, s)| std::cmp::Reverse((s.updated_ms, *n)));
    let items: Vec<Value> = rows
        .iter()
        .take(limit)
        .map(|(n, s)| {
            let mut v = catalogue::item_min(abs, idx.item(*n), &idx.ids[*n]);
            v["progressLastUpdate"] = json!(s.updated_ms);
            v
        })
        .collect();
    json_response(200, &json!({"libraryItems": items}))
}

/// `GET /api/me/bookmarks`.
pub fn bookmarks(abs: &AbsConfig, u: &AbsUser) -> Response {
    let (_, marks) = user_extras(abs, u);
    json_response(200, &json!({"bookmarks": marks}))
}

/// `POST|PATCH /api/me/item/:id/bookmark`.
pub fn put_bookmark(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let Some(store) = writable(abs) else {
        return not_found();
    };
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    let (Some(time), Some(title)) = (
        body.get("time").and_then(num).and_then(ms_of_secs),
        body.get("title").and_then(Value::as_str),
    ) else {
        return bad_request();
    };
    let it = idx.item(n);
    let time = if it.duration_ms > 0 {
        time.min(it.duration_ms)
    } else {
        time
    };
    let key = bookmark_key(time);
    let existing = store
        .bookmarks(&u.listen_user, it.book_id)
        .into_iter()
        .find(|b| bookmark_key(b.position_ms) == key);
    let b = ListenBookmark {
        id: existing.as_ref().map_or(key, |e| e.id.clone()),
        position_ms: existing.as_ref().map_or(time, |e| e.position_ms),
        note: title.chars().take(MAX_TITLE).collect(),
        created_ms: existing
            .as_ref()
            .map_or_else(|| abs.now(), |e| e.created_ms),
    };
    if req.method == "PATCH" && existing.is_none() {
        return not_found();
    }
    match store.put_bookmark(&u.listen_user, it.book_id, &b) {
        Ok(()) => {
            publish_user(abs, u);
            json_response(200, &bookmark_json(&idx.ids[n].item, &b))
        }
        Err(_) => bad_request(),
    }
}

/// `DELETE /api/me/item/:id/bookmark/:time`.
pub fn delete_bookmark(abs: &AbsConfig, u: &AbsUser, id: &str, time: &str) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let Some(store) = writable(abs) else {
        return not_found();
    };
    let Some(ms) = time.trim().parse::<f64>().ok().and_then(ms_of_secs) else {
        return bad_request();
    };
    let key = bookmark_key(ms);
    let book = idx.item(n).book_id;
    match store
        .bookmarks(&u.listen_user, book)
        .into_iter()
        .find(|b| bookmark_key(b.position_ms) == key)
    {
        Some(b) => match store.remove_bookmark(&u.listen_user, book, &b.id) {
            Ok(_) => {
                publish_user(abs, u);
                ok()
            }
            Err(_) => server_error(),
        },
        None => not_found(),
    }
}

fn device_of(req: &Request) -> String {
    super::auth::device_label(req)
}

/// One local session of an app (the body of `session/local` or an element of `local-all`).
/// `Ok(true)` when the place was moved, `Ok(false)` when the stored one was newer.
fn local_session(
    abs: &AbsConfig,
    u: &AbsUser,
    s: &Value,
    default_device: &str,
) -> Result<bool, LocalError> {
    let Some(item_id) = s.get("libraryItemId").and_then(Value::as_str) else {
        return Err(LocalError::NotFound);
    };
    let Some((idx, n)) = visible_item(abs, u, item_id) else {
        return Err(LocalError::NotFound);
    };
    let it = idx.item(n);
    let secs = |k: &str| {
        s.get(k)
            .filter(|v| !v.is_null())
            .map(|v| num(v).and_then(ms_of_secs).ok_or(LocalError::Bad))
            .transpose()
    };
    let stamp = |k: &str| -> Result<Option<i64>, LocalError> {
        s.get(k)
            .filter(|v| !v.is_null())
            .map(|v| {
                let t = num(v).ok_or(LocalError::Bad)?;
                if t.is_finite() && t > 0.0 && t < 1e15 {
                    Ok(t as i64)
                } else {
                    Err(LocalError::Bad)
                }
            })
            .transpose()
    };
    let position = secs("currentTime")?;
    let listened = secs("timeListening")?
        .or(secs("timeListened")?)
        .unwrap_or(0);
    let start_pos = secs("startTime")?.unwrap_or(0);
    let started = stamp("startedAt")?;
    let updated = stamp("updatedAt")?;
    let device = s
        .get("deviceInfo")
        .and_then(|d| d.get("clientName").or_else(|| d.get("deviceId")))
        .and_then(Value::as_str)
        .map(|d| d.chars().take(100).collect::<String>())
        .unwrap_or_else(|| default_device.to_string());
    let id = match s.get("id").and_then(Value::as_str) {
        Some(i) if !i.is_empty() && i.len() <= bookx_core::contracts::LISTEN_MAX_KEY => {
            i.to_string()
        }
        Some(_) => return Err(LocalError::Bad),
        None => ids::derive(
            &abs.secret,
            "local-session",
            &format!("{}\0{item_id}\0{}", u.name, abs.now()),
        ),
    };
    let store = writable(abs).ok_or(LocalError::NotFound)?;
    let now = abs.now();
    let stamp_ms = updated.map_or(now, |t| t.min(now.saturating_add(FUTURE_SLACK_MS)));
    let session_id = id.clone();
    let device_text = device.clone();
    let _ = store.put_session(
        &u.listen_user,
        &ListenSession {
            id,
            book_id: it.book_id,
            started_ms: started.unwrap_or(stamp_ms),
            updated_ms: stamp_ms,
            listened_ms: listened,
            start_pos_ms: start_pos.min(it.duration_ms.max(start_pos)),
            end_pos_ms: position.unwrap_or(0),
            device: device.clone(),
            source: "local".into(),
        },
    );
    let mut up = Update {
        position_ms: position,
        finished: s.get("isFinished").and_then(boolean),
        stamp_ms: updated,
        device,
    };
    if up.position_ms.is_none() {
        up.finished = up.finished.filter(|f| *f);
    }
    if up.position_ms.is_none() && up.finished.is_none() {
        return Ok(false);
    }
    let moved = apply(abs, u, &idx, n, &up, Mode::IfNotOlder).map_err(|_| LocalError::NotFound)?;
    if moved {
        publish_progress(abs, u, &idx, n, &session_id, &device_text);
    }
    Ok(moved)
}

enum LocalError {
    NotFound,
    Bad,
}

/// `POST /api/session/local`.
pub fn session_local(abs: &AbsConfig, u: &AbsUser, req: &Request) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    if !body.is_object() {
        return bad_request();
    }
    match local_session(abs, u, &body, &device_of(req)) {
        Ok(_) => ok(),
        Err(LocalError::NotFound) => not_found(),
        Err(LocalError::Bad) => bad_request(),
    }
}

/// `POST /api/session/local-all`. A body that is not `{"sessions": [...]}` (the KOReader plugin sends a
/// bare array) changes nothing and answers an empty result, as the real server does.
pub fn session_local_all(abs: &AbsConfig, u: &AbsUser, req: &Request) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    let Some(list) = body.get("sessions").and_then(Value::as_array) else {
        return json_response(200, &json!({"results": []}));
    };
    if list.len() > MAX_LOCAL_SESSIONS {
        return bad_request();
    }
    let device = body
        .get("deviceInfo")
        .and_then(|d| d.get("clientName").or_else(|| d.get("deviceId")))
        .and_then(Value::as_str)
        .map(|d| d.chars().take(100).collect())
        .unwrap_or_else(|| device_of(req));
    let results: Vec<Value> = list
        .iter()
        .map(|s| {
            let id = s.get("id").cloned().unwrap_or(Value::Null);
            match local_session(abs, u, s, &device) {
                Ok(synced) => json!({"id": id, "success": true, "progressSynced": synced}),
                Err(LocalError::NotFound) => {
                    json!({"id": id, "success": false, "error": "Media item not found"})
                }
                Err(LocalError::Bad) => {
                    json!({"id": id, "success": false, "error": "Invalid session"})
                }
            }
        })
        .collect();
    json_response(200, &json!({"results": results}))
}

/// The sessions the stats are made of: the newest this many (a long history is cut, not refused).
const STATS_SESSIONS: usize = 5000;

fn weekday_name(d: chrono::Weekday) -> &'static str {
    match d {
        chrono::Weekday::Mon => "Monday",
        chrono::Weekday::Tue => "Tuesday",
        chrono::Weekday::Wed => "Wednesday",
        chrono::Weekday::Thu => "Thursday",
        chrono::Weekday::Fri => "Friday",
        chrono::Weekday::Sat => "Saturday",
        chrono::Weekday::Sun => "Sunday",
    }
}

fn day_of(ms: i64) -> chrono::DateTime<chrono::Utc> {
    use chrono::TimeZone;
    chrono::Utc
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_default()
}

/// A stored session as the apps read it. The record keeps what Bookx knows (the app's name, the times, the places); the rest
/// of the device record is empty.
fn session_view(abs: &AbsConfig, u: &AbsUser, idx: &Index, s: &ListenSession) -> Option<Value> {
    use chrono::Datelike;
    let n = idx
        .find_book(s.book_id)
        .filter(|&n| u.access.allows_tags(&idx.item(n).tags))?;
    let (it, ids) = (idx.item(n), &idx.ids[n]);
    let full = super::catalogue::item_full(abs, it, ids, false);
    let when = day_of(s.started_ms);
    let name = |v: &str| json!(v);
    Some(json!({
        "id": s.id, "userId": u.id(abs), "libraryId": abs.library_id(), "libraryItemId": ids.item,
        "bookId": ids.media, "episodeId": null, "mediaType": "book",
        "mediaMetadata": full["media"]["metadata"], "chapters": full["media"]["chapters"],
        "displayTitle": it.title, "displayAuthor": it.authors.join(", "), "coverPath": full["media"]["coverPath"],
        "duration": it.duration_ms as f64 / 1000.0, "playMethod": 0, "mediaPlayer": "unknown",
        "deviceInfo": {
            "id": super::ids::derive(&abs.secret, "device", &format!("{}\0{}", u.name, s.device)), "userId": u.id(abs),
            "deviceId": s.device, "ipAddress": "", "clientVersion": "", "manufacturer": "", "model": "",
            "sdkVersion": "", "clientName": name(&s.device), "deviceName": name(&s.device)
        },
        "serverVersion": abs.compat_version,
        "date": when.format("%Y-%m-%d").to_string(), "dayOfWeek": weekday_name(when.weekday()),
        "timeListening": s.listened_ms / 1000, "startTime": s.start_pos_ms as f64 / 1000.0,
        "currentTime": s.end_pos_ms as f64 / 1000.0, "startedAt": s.started_ms, "updatedAt": s.updated_ms
    }))
}

/// `GET /api/me/listening-stats`: what the account's sessions add up to (the newest 5000), per book, per day and per weekday.
pub fn listening_stats(abs: &AbsConfig, u: &AbsUser) -> Response {
    use chrono::Datelike;
    let (Some(store), Some(idx)) = (abs.listen.as_ref(), abs.index()) else {
        return empty_stats();
    };
    let (all, _) = store.sessions(&u.listen_user, STATS_SESSIONS, 0);
    let today = day_of(abs.now()).format("%Y-%m-%d").to_string();
    let (mut total, mut items, mut days, mut dow) = (
        0u64,
        serde_json::Map::new(),
        std::collections::BTreeMap::<String, u64>::new(),
        std::collections::BTreeMap::<String, u64>::new(),
    );
    let mut recent = Vec::new();
    for s in &all {
        let Some(n) = idx
            .find_book(s.book_id)
            .filter(|&n| u.access.allows_tags(&idx.item(n).tags))
        else {
            continue;
        };
        let secs = s.listened_ms / 1000;
        total += secs;
        let when = day_of(s.started_ms);
        *days.entry(when.format("%Y-%m-%d").to_string()).or_default() += secs;
        *dow.entry(weekday_name(when.weekday()).to_string())
            .or_default() += secs;
        let ids = &idx.ids[n];
        let e = items.entry(ids.item.clone()).or_insert_with(|| {
            let full = super::catalogue::item_full(abs, idx.item(n), ids, false);
            json!({"id": ids.item, "timeListening": 0, "mediaMetadata": full["media"]["metadata"]})
        });
        e["timeListening"] = json!(e["timeListening"].as_u64().unwrap_or(0) + secs);
        if recent.len() < 10 {
            recent.extend(session_view(abs, u, &idx, s));
        }
    }
    json_response(
        200,
        &json!({
            "totalTime": total, "items": items, "days": days, "dayOfWeek": dow,
            "today": days.get(&today).copied().unwrap_or(0), "recentSessions": recent
        }),
    )
}

fn empty_stats() -> Response {
    json_response(
        200,
        &json!({"totalTime": 0, "items": {}, "days": {}, "dayOfWeek": {}, "today": 0, "recentSessions": []}),
    )
}

/// `GET /api/me/listening-sessions?itemsPerPage=&page=`: the account's sessions, newest first.
pub fn listening_sessions(abs: &AbsConfig, u: &AbsUser, req: &Request) -> Response {
    let q = req.query_params();
    let per = q
        .get("itemsPerPage")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(10)
        .min(100);
    let page = q
        .get("page")
        .and_then(|v| v.trim().parse::<usize>().ok())
        .unwrap_or(0)
        .min(1_000_000);
    let (Some(store), Some(idx)) = (abs.listen.as_ref(), abs.index()) else {
        return json_response(
            200,
            &json!({"sessions": [], "total": 0, "numPages": 0, "page": page, "itemsPerPage": per}),
        );
    };
    let (rows, total) = store.sessions(&u.listen_user, per, page.saturating_mul(per));
    let sessions: Vec<Value> = rows
        .iter()
        .filter_map(|s| session_view(abs, u, &idx, s))
        .collect();
    json_response(
        200,
        &json!({"sessions": sessions, "total": total, "numPages": total.div_ceil(per), "page": page, "itemsPerPage": per}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(pos: u64, fin: bool, at: i64) -> ListenState {
        ListenState {
            position_ms: pos,
            speed: 1.5,
            finished: fin,
            updated_ms: at,
            device: "d".into(),
        }
    }
    fn at(pos: u64) -> Update {
        Update {
            position_ms: Some(pos),
            device: "phone".into(),
            ..Update::default()
        }
    }
    const TOTAL: u64 = 600_000;

    #[test]
    fn a_first_write_creates_the_row_with_the_time_of_the_write() {
        let r = merge(None, TOTAL, &at(30_000), Mode::Always, 1000).unwrap();
        assert_eq!(
            (r.position_ms, r.finished, r.updated_ms, r.speed),
            (30_000, false, 1000, 1.0)
        );
        assert_eq!(r.device, "phone");
    }

    #[test]
    fn the_same_place_again_changes_nothing_so_lastupdate_stays() {
        let old = st(30_000, false, 500);
        assert_eq!(
            merge(Some(&old), TOTAL, &at(30_000), Mode::Always, 9000),
            None
        );
        let moved = merge(Some(&old), TOTAL, &at(31_000), Mode::Always, 9000).unwrap();
        assert_eq!(
            (moved.updated_ms, moved.speed),
            (9000, 1.5),
            "the speed is kept"
        );
    }

    #[test]
    fn a_position_is_clamped_to_the_book() {
        let r = merge(None, TOTAL, &at(u64::MAX), Mode::Always, 1).unwrap();
        assert_eq!(r.position_ms, TOTAL);
        assert!(r.finished, "at the end");
        let r = merge(None, 0, &at(5000), Mode::Always, 1).unwrap();
        assert_eq!(
            (r.position_ms, r.finished),
            (5000, false),
            "an unknown length is not clamped or finished"
        );
    }

    #[test]
    fn a_book_with_less_than_ten_seconds_left_is_finished_and_going_back_unfinishes_it() {
        let r = merge(None, TOTAL, &at(TOTAL - 9_999), Mode::Always, 1).unwrap();
        assert!(r.finished);
        let r = merge(None, TOTAL, &at(TOTAL - 10_000), Mode::Always, 1).unwrap();
        assert!(!r.finished);
        let fin = st(TOTAL, true, 5);
        let back = merge(Some(&fin), TOTAL, &at(1_000), Mode::Always, 9).unwrap();
        assert!((back.position_ms, back.finished) == (1_000, false));
        // position 0 is never "finished", whatever the length
        assert!(!merge(None, 5_000, &at(0), Mode::Always, 1).is_some_and(|r| r.finished));
    }

    #[test]
    fn marking_finished_keeps_the_place_and_marking_not_finished_starts_over() {
        let old = st(100_000, false, 5);
        let up = Update {
            finished: Some(true),
            ..Update::default()
        };
        let r = merge(Some(&old), TOTAL, &up, Mode::Always, 9).unwrap();
        assert_eq!(
            (r.position_ms, r.finished),
            (100_000, true),
            "the place is not lost"
        );
        let up = Update {
            finished: Some(false),
            ..Update::default()
        };
        let r2 = merge(Some(&r), TOTAL, &up, Mode::Always, 10).unwrap();
        assert_eq!((r2.position_ms, r2.finished), (0, false));
        // with a position in the same write, that position stands
        let up = Update {
            finished: Some(false),
            position_ms: Some(42_000),
            ..Update::default()
        };
        assert_eq!(
            merge(Some(&r), TOTAL, &up, Mode::Always, 10)
                .unwrap()
                .position_ms,
            42_000
        );
        // not finished and told so: nothing to do
        let up = Update {
            finished: Some(false),
            ..Update::default()
        };
        assert_eq!(merge(Some(&old), TOTAL, &up, Mode::Always, 10), None);
    }

    #[test]
    fn a_local_session_older_than_the_stored_place_does_not_move_it() {
        let old = st(50_000, false, 2000);
        let older = Update {
            stamp_ms: Some(1999),
            ..at(10_000)
        };
        assert_eq!(
            merge(Some(&old), TOTAL, &older, Mode::IfNotOlder, 5000),
            None
        );
        // the same write with the strong rule is applied
        assert!(merge(Some(&old), TOTAL, &older, Mode::Always, 5000).is_some());
        let newer = Update {
            stamp_ms: Some(2000),
            ..at(10_000)
        };
        let r = merge(Some(&old), TOTAL, &newer, Mode::IfNotOlder, 5000).unwrap();
        assert_eq!(
            (r.position_ms, r.updated_ms),
            (10_000, 2000),
            "the app's own time is kept"
        );
    }

    #[test]
    fn an_apps_time_in_the_future_is_cut_back() {
        let up = Update {
            stamp_ms: Some(i64::MAX),
            ..at(1000)
        };
        let r = merge(None, TOTAL, &up, Mode::Always, 100_000).unwrap();
        assert_eq!(r.updated_ms, 100_000 + FUTURE_SLACK_MS);
    }

    #[test]
    fn bodies_are_read_leniently_and_rejected_when_the_numbers_are_not() {
        let up = update_from(
            &json!({"currentTime": "12.5", "isFinished": "true", "lastUpdate": 1700000000000i64}),
            "x",
        )
        .unwrap();
        assert_eq!(
            (up.position_ms, up.finished, up.stamp_ms),
            (Some(12_500), Some(true), Some(1_700_000_000_000))
        );
        let none = update_from(&json!({"currentTime": null, "other": 1}), "x").unwrap();
        assert_eq!(none.position_ms, None);
        for bad in [
            json!({"currentTime": "abc"}),
            json!({"currentTime": [1]}),
            json!({"currentTime": 1e300}),
            json!({"isFinished": "maybe"}),
            json!({"lastUpdate": "x"}),
        ] {
            assert!(update_from(&bad, "x").is_err(), "{bad}");
        }
        assert_eq!(
            update_from(&json!({"currentTime": -5}), "x")
                .unwrap()
                .position_ms,
            Some(0)
        );
        assert_eq!(ms_of_secs(f64::NAN), None);
        assert_eq!(ms_of_secs(f64::INFINITY), None);
        assert_eq!(fraction_of(&json!({"progress": 0.5}), 1000), Some(500));
        assert_eq!(fraction_of(&json!({"progress": 2}), 1000), None);
        assert_eq!(fraction_of(&json!({"progress": 0.5}), 0), None);
    }

    #[test]
    fn bookmarks_are_keyed_by_the_rounded_second() {
        assert_eq!(bookmark_key(12_400), "t12");
        assert_eq!(bookmark_key(12_600), "t13");
        assert_eq!(bookmark_key(0), "t0");
    }
}

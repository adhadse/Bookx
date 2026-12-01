//! Playback: sessions (`play`, `sync`, `close`) and the audio files themselves.
//!
//! * Always **direct play** (`playMethod 0`): Bookx has no transcoder. A client that asks for a
//!   transcode (`forceTranscode`, or a list of media types the file is not in) still gets the original
//!   files; the apps play them (Voice and the official app force direct play anyway). There is no HLS.
//! * A session is a small record in memory (bounded, 24 h idle limit) and a row of `audio_session`;
//!   its `sync` and `close` move the listening place with the same rules as `PATCH me/progress`.
//! * `GET /api/items/:id/file/:ino` never takes a path from the request: the id picks a track of an item
//!   the account may see; its file is opened **inside** the audiobook's own folder, by handle, and must
//!   still have the size and modification time the catalogue recorded, else `404` (moved, replaced
//!   or deleted). Bodies are streamed with `Range`, `ETag` and the transport's stream caps; one account may
//!   hold [`MAX_STREAMS_PER_ACCOUNT`] transfers at a time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use bookx_core::contracts::{ListenSession, ListenStore};
use serde_json::{Value, json};

use super::catalogue::{Index, item_full, visible_item};
use super::progress::{self, Mode, Update, ms_of_secs};
use super::{AbsConfig, AbsUser, COMPAT_VERSION, bad_request, ids, json_response, not_found};
use crate::http::{Request, Response};

/// Open sessions kept in all.
pub const MAX_OPEN: usize = 1000;
/// Open sessions of one account.
pub const MAX_OPEN_PER_USER: usize = 50;
/// A session nobody syncs for this long is forgotten.
pub const IDLE_MS: i64 = 24 * 60 * 60 * 1000;
/// Audio transfers one account may have at the same time.
pub const MAX_STREAMS_PER_ACCOUNT: usize = 4;
const MAX_TEXT: usize = 100;

/// A session that is open (the app is playing, or paused and may come back).
#[derive(Debug, Clone)]
pub struct OpenSession {
    pub id: String,
    pub user: String,
    pub book_id: u64,
    pub item_id: String,
    pub device_id: String,
    pub device: Value,
    pub media_player: String,
    pub started_ms: i64,
    pub updated_ms: i64,
    pub start_ms: u64,
    pub current_ms: u64,
    pub listened_ms: u64,
}

/// The open sessions.
#[derive(Default)]
pub struct Sessions(Mutex<HashMap<String, OpenSession>>);

impl Sessions {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<String, OpenSession>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn len(&self) -> usize {
        self.map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.map().is_empty()
    }

    /// Adds a session: first closes the account's open session on the same device, drops idle ones and
    /// keeps the numbers within the caps (the oldest go first).
    fn open(&self, s: OpenSession, now: i64) -> Vec<OpenSession> {
        let mut m = self.map();
        let mut closed = Vec::new();
        m.retain(|_, o| {
            let drop =
                (o.user == s.user && o.device_id == s.device_id) || now - o.updated_ms > IDLE_MS;
            if drop {
                closed.push(o.clone());
            }
            !drop
        });
        for (user_cap, same_user) in [(MAX_OPEN_PER_USER, true), (MAX_OPEN, false)] {
            loop {
                let n = m
                    .values()
                    .filter(|o| !same_user || o.user == s.user)
                    .count();
                if n < user_cap {
                    break;
                }
                let oldest = m
                    .values()
                    .filter(|o| !same_user || o.user == s.user)
                    .min_by_key(|o| o.updated_ms)
                    .map(|o| o.id.clone());
                match oldest.and_then(|id| m.remove(&id)) {
                    Some(o) => closed.push(o),
                    None => break,
                }
            }
        }
        m.insert(s.id.clone(), s);
        closed
    }

    /// An open session by its id alone (the id is the credential of the public track route).
    pub(crate) fn find(&self, id: &str) -> Option<OpenSession> {
        self.map().get(id).cloned()
    }

    /// The session of this account, if it is open.
    fn get(&self, user: &str, id: &str) -> Option<OpenSession> {
        self.map().get(id).filter(|s| s.user == user).cloned()
    }

    fn update(
        &self,
        user: &str,
        id: &str,
        f: impl FnOnce(&mut OpenSession),
    ) -> Option<OpenSession> {
        let mut m = self.map();
        let s = m.get_mut(id).filter(|s| s.user == user)?;
        f(s);
        Some(s.clone())
    }

    fn close(&self, user: &str, id: &str) -> Option<OpenSession> {
        let mut m = self.map();
        if m.get(id).is_some_and(|s| s.user == user) {
            m.remove(id)
        } else {
            None
        }
    }
}

/// Counts the audio transfers of each account.
#[derive(Default)]
pub struct StreamCounter(Mutex<HashMap<String, usize>>);

/// Held while a file is being sent; dropping it frees the place.
pub struct StreamGuard {
    counter: Arc<StreamCounter>,
    user: String,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        let mut m = self.counter.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(n) = m.get_mut(&self.user) {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(&self.user);
            }
        }
    }
}

impl StreamCounter {
    /// A place for one more transfer of `user`, or `None` when `max` are going on.
    pub fn take(self: &Arc<Self>, user: &str, max: usize) -> Option<StreamGuard> {
        let mut m = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let n = m.entry(user.to_string()).or_default();
        if *n >= max {
            return None;
        }
        *n += 1;
        Some(StreamGuard {
            counter: self.clone(),
            user: user.to_string(),
        })
    }

    pub fn active(&self, user: &str) -> usize {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(user)
            .copied()
            .unwrap_or(0)
    }
}

fn clean(v: &Value, max: usize) -> String {
    v.as_str()
        .map(|s| s.chars().filter(|c| !c.is_control()).take(max).collect())
        .unwrap_or_default()
}

fn weekday(ms: i64) -> (&'static str, String) {
    use chrono::{Datelike, TimeZone};
    let dt = chrono::Utc
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_default();
    let name = match dt.weekday() {
        chrono::Weekday::Mon => "Monday",
        chrono::Weekday::Tue => "Tuesday",
        chrono::Weekday::Wed => "Wednesday",
        chrono::Weekday::Thu => "Thursday",
        chrono::Weekday::Fri => "Friday",
        chrono::Weekday::Sat => "Saturday",
        chrono::Weekday::Sun => "Sunday",
    };
    (name, dt.format("%Y-%m-%d").to_string())
}

/// The device record of a session: only the fields Audiobookshelf has, short and without control characters.
fn device_json(abs: &AbsConfig, u: &AbsUser, body: &Value) -> (String, Value) {
    let d = body.get("deviceInfo").cloned().unwrap_or(Value::Null);
    let field = |k: &str| clean(d.get(k).unwrap_or(&Value::Null), MAX_TEXT);
    let device_id = {
        let id = field("deviceId");
        if id.is_empty() {
            "unknown".to_string()
        } else {
            id
        }
    };
    let v = json!({
        "id": ids::derive(&abs.secret, "device", &format!("{}\0{device_id}", u.name)),
        "userId": u.id(abs),
        "deviceId": device_id,
        "ipAddress": "",
        "clientVersion": field("clientVersion"),
        "manufacturer": field("manufacturer"),
        "model": field("model"),
        "sdkVersion": field("sdkVersion"),
        "clientName": field("clientName"),
        "deviceName": field("deviceName"),
    });
    (device_id, v)
}

fn session_row(s: &OpenSession) -> ListenSession {
    ListenSession {
        id: s.id.clone(),
        book_id: s.book_id,
        started_ms: s.started_ms,
        updated_ms: s.updated_ms,
        listened_ms: s.listened_ms,
        start_pos_ms: s.start_ms,
        end_pos_ms: s.current_ms,
        device: s
            .device
            .get("clientName")
            .and_then(Value::as_str)
            .filter(|n| !n.is_empty())
            .unwrap_or("app")
            .to_string(),
        source: "play".into(),
    }
}

fn persist(abs: &AbsConfig, user: &str, s: &OpenSession) {
    if let Some(store) = abs.listen.as_deref() {
        let _ = ListenStore::put_session(store, user, &session_row(s));
    }
}

fn session_json(abs: &AbsConfig, u: &AbsUser, idx: &Index, n: usize, s: &OpenSession) -> Value {
    let it = idx.item(n);
    let ids_ = &idx.ids[n];
    let item = item_full(abs, it, ids_, true);
    let (dow, date) = weekday(s.started_ms);
    json!({
        "id": s.id,
        "userId": u.id(abs),
        "libraryId": abs.library_id(),
        "libraryItemId": ids_.item,
        "bookId": ids_.media,
        "episodeId": null,
        "mediaType": "book",
        "mediaMetadata": item["media"]["metadata"],
        "chapters": item["media"]["chapters"],
        "displayTitle": it.title,
        "displayAuthor": it.authors.join(", "),
        "coverPath": item["media"]["coverPath"],
        "duration": it.duration_ms as f64 / 1000.0,
        "playMethod": 0,
        "mediaPlayer": s.media_player,
        "deviceInfo": s.device,
        "serverVersion": COMPAT_VERSION,
        "date": date,
        "dayOfWeek": dow,
        "timeListening": s.listened_ms as f64 / 1000.0,
        "startTime": s.start_ms as f64 / 1000.0,
        "currentTime": s.current_ms as f64 / 1000.0,
        "startedAt": s.started_ms,
        "updatedAt": s.updated_ms,
        "audioTracks": item["media"]["tracks"],
        "libraryItem": item,
    })
}

/// `POST /api/items/:id/play`.
pub fn play(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request, read_only: bool) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let body: Value = if req.body.is_empty() {
        json!({})
    } else {
        match serde_json::from_slice(&req.body) {
            Ok(v @ Value::Object(_)) => v,
            _ => return bad_request(),
        }
    };
    let it = idx.item(n);
    if it.missing || it.tracks.is_empty() {
        return not_found();
    }
    let (device_id, device) = device_json(abs, u, &body);
    let now = abs.now();
    // a finished book starts at the beginning, as on the real server
    let start = abs
        .listen
        .as_ref()
        .and_then(|l| l.state(&u.listen_user, it.book_id))
        .filter(|s| !s.finished)
        .map_or(0, |s| s.position_ms.min(it.duration_ms));
    let session = OpenSession {
        id: uuid::Uuid::new_v4().to_string(),
        user: u.name.clone(),
        book_id: it.book_id,
        item_id: idx.ids[n].item.clone(),
        device_id,
        device,
        media_player: clean(body.get("mediaPlayer").unwrap_or(&Value::Null), MAX_TEXT),
        started_ms: now,
        updated_ms: now,
        start_ms: start,
        current_ms: start,
        listened_ms: 0,
    };
    for closed in abs.sessions.open(session.clone(), now) {
        if !read_only {
            persist(abs, &closed.user, &closed);
        }
    }
    if !read_only {
        persist(abs, &u.listen_user, &session);
    }
    json_response(200, &session_json(abs, u, &idx, n, &session))
}

/// `GET /api/session/:id`.
pub fn get(abs: &AbsConfig, u: &AbsUser, id: &str) -> Response {
    let Some(s) = abs.sessions.get(&u.name, id) else {
        return not_found();
    };
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let Some(n) = idx
        .find(&s.item_id)
        .filter(|&n| u.access.allows_tags(&idx.item(n).tags))
    else {
        return not_found();
    };
    json_response(200, &session_json(abs, u, &idx, n, &s))
}

fn numbers(body: &Value) -> Option<(Option<u64>, u64)> {
    let secs = |k: &str| {
        body.get(k)
            .filter(|v| !v.is_null())
            .map(|v| {
                match v {
                    Value::Number(x) => x.as_f64(),
                    Value::String(s) => s.trim().parse().ok(),
                    _ => None,
                }
                .and_then(ms_of_secs)
            })
            .map(|r| r.ok_or(()))
            .transpose()
    };
    let current = secs("currentTime").ok()?;
    let listened = secs("timeListened").ok()?.unwrap_or(0);
    Some((current, listened))
}

/// The place and the listened time of a sync or close body; the body may be empty or `{}`.
fn read_body(req: &Request) -> Option<Value> {
    if req.body.iter().all(u8::is_ascii_whitespace) {
        return Some(json!({}));
    }
    match serde_json::from_slice::<Value>(&req.body) {
        Ok(v @ Value::Object(_)) => Some(v),
        _ => None,
    }
}

/// The part both `sync` and `close` do with a body. `None` when the body is not usable.
fn apply_sync(
    abs: &AbsConfig,
    u: &AbsUser,
    id: &str,
    req: &Request,
) -> Option<Option<OpenSession>> {
    let body = read_body(req)?;
    let (current, listened) = numbers(&body)?;
    let now = abs.now();
    let Some(open) = abs.sessions.get(&u.name, id) else {
        return Some(None);
    };
    let updated = abs.sessions.update(&u.name, id, |s| {
        s.updated_ms = now;
        s.listened_ms = s.listened_ms.saturating_add(listened.min(24 * 3600 * 1000));
        if let Some(c) = current {
            s.current_ms = c;
        }
    })?;
    if let Some(c) = current {
        let idx = abs.index();
        if let Some((idx, n)) = idx.as_ref().and_then(|i| {
            i.find(&open.item_id)
                .filter(|&n| u.access.allows_tags(&i.item(n).tags))
                .map(|n| (i, n))
        }) {
            let up = Update {
                position_ms: Some(c),
                device: updated
                    .device
                    .get("clientName")
                    .and_then(Value::as_str)
                    .unwrap_or("app")
                    .to_string(),
                ..Update::default()
            };
            let _ = progress::apply(abs, u, idx, n, &up, Mode::Always);
            progress::publish_progress(abs, u, idx, n, id, &device_description(&updated.device));
        }
    }
    persist(abs, &u.listen_user, &updated);
    Some(Some(updated))
}

/// "model manufacturer / app" as Audiobookshelf describes a device in progress events.
fn device_description(device: &Value) -> String {
    let f = |k: &str| device.get(k).and_then(Value::as_str).unwrap_or("");
    let hw = format!("{} {}", f("manufacturer"), f("model"))
        .trim()
        .to_string();
    match (hw.is_empty(), f("clientName").is_empty()) {
        (true, true) => String::new(),
        (true, false) => f("clientName").to_string(),
        (false, true) => hw,
        (false, false) => format!("{hw} / {}", f("clientName")),
    }
}

fn ok() -> Response {
    Response::new(200, "text/plain; charset=utf-8", b"OK".to_vec())
}

/// `POST /api/session/:id/sync`.
pub fn sync(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    match apply_sync(abs, u, id, req) {
        None => bad_request(),
        Some(None) => not_found(),
        Some(Some(_)) => ok(),
    }
}

/// `POST /api/session/:id/close`: with a body one last sync, without one only the end of the session.
pub fn close(abs: &AbsConfig, u: &AbsUser, id: &str, req: &Request) -> Response {
    match apply_sync(abs, u, id, req) {
        None => bad_request(),
        Some(None) => not_found(),
        Some(Some(_)) => {
            if let Some(s) = abs.sessions.close(&u.name, id) {
                persist(abs, &u.listen_user, &s);
                abs.events
                    .publish(&u.name, super::socketio::Push::SessionClosed(s.id.clone()));
            }
            ok()
        }
    }
}

/// `GET /api/items/:id/file/:ino` and `.../download`.
pub fn file(
    abs: &AbsConfig,
    u: &AbsUser,
    id: &str,
    ino: &str,
    req: &Request,
    download: bool,
) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let Some(t) = idx.track_of(n, ino) else {
        // the e-book of a linked audiobook is a file of the item as well (the KOReader bridge downloads it this way)
        if idx
            .item(n)
            .ebook
            .as_ref()
            .is_some_and(|e| super::catalogue::ebook_ino(&abs.secret, &idx.ids[n], e) == ino)
        {
            return ebook(abs, u, id, Some(ino), req);
        }
        return not_found();
    };
    send_track(abs, &u.name, &idx, n, t, req, download)
}

/// One audio file of an item, with ranges, counted against the account's open transfers.
fn send_track(
    abs: &AbsConfig,
    account: &str,
    idx: &Index,
    n: usize,
    t: usize,
    req: &Request,
    download: bool,
) -> Response {
    let it = idx.item(n);
    let track = &it.tracks[t];
    let Some(guard) = abs.streams.take(account, abs.max_streams_per_account) else {
        return Response::text(429, "Too many open files for this account")
            .with_header("Retry-After", "2");
    };
    let Some(file) = open_track(&it.root, track) else {
        return not_found();
    };
    let name = track.rel_path.rsplit('/').next().unwrap_or("audio");
    let disposition = download.then(|| crate::server::content_disposition(name));
    crate::stream::respond(req, file, &track.mime, disposition.as_deref())
        .with_header("Cache-Control", "private, max-age=0")
        .with_stream_guard(Arc::new(guard))
}

/// Opens a track, and only when it is still the file the catalogue described.
fn open_track(
    root: &std::path::Path,
    track: &bookx_core::contracts::AudioTrack,
) -> Option<std::fs::File> {
    let file = crate::stream::open_contained(root, &track.rel_path)?;
    let meta = file.metadata().ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    (meta.len() == track.size && mtime == track.mtime_ms).then_some(file)
}

/// `GET /api/items/:id/ebook[/:fileid]`: the e-book of a linked audiobook, with ranges. The file id, when given,
/// must be the one the item lists.
pub fn ebook(
    abs: &AbsConfig,
    u: &AbsUser,
    id: &str,
    file: Option<&str>,
    req: &Request,
) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let Some(e) = idx.item(n).ebook.as_ref() else {
        return not_found();
    };
    if file.is_some_and(|f| f != super::catalogue::ebook_ino(&abs.secret, &idx.ids[n], e)) {
        return not_found();
    }
    let Some(guard) = abs.streams.take(&u.name, abs.max_streams_per_account) else {
        return Response::text(429, "Too many open files for this account")
            .with_header("Retry-After", "2");
    };
    let Some(f) = crate::stream::open_contained(&idx.cat.library_root, &e.rel_path) else {
        return not_found();
    };
    let Ok(meta) = f.metadata() else {
        return not_found();
    };
    let mtime = meta
        .modified()
        .ok()
        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
    if meta.len() != e.size || mtime != e.mtime_ms {
        return not_found();
    }
    let name = e.rel_path.rsplit('/').next().unwrap_or("book");
    crate::stream::respond(
        req,
        f,
        &e.mime,
        Some(&crate::server::content_disposition(name)),
    )
    .with_header("Cache-Control", "private, max-age=0")
    .with_stream_guard(Arc::new(guard))
}

/// `GET /api/items/:id/download`: the audio files of the item as one stored zip archive, streamed.
pub fn item_download(abs: &AbsConfig, u: &AbsUser, id: &str) -> Response {
    let Some((idx, n)) = visible_item(abs, u, id) else {
        return not_found();
    };
    let it = idx.item(n);
    let Some(guard) = abs.streams.take(&u.name, abs.max_streams_per_account) else {
        return Response::text(429, "Too many open files for this account")
            .with_header("Retry-After", "2");
    };
    let mut entries = Vec::new();
    for track in &it.tracks {
        let Some(file) = open_track(&it.root, track) else {
            return not_found();
        };
        entries.push(crate::zipstream::Entry {
            name: track.rel_path.clone(),
            file,
            size: track.size,
        });
    }
    match crate::zipstream::plan(entries) {
        Ok((len, reader)) => {
            let mut r = Response::new(200, "application/zip", Vec::new());
            r.stream = Some(crate::stream::FileBody::from_reader(len, reader));
            let base = if it.title.trim().is_empty() {
                "audiobook"
            } else {
                it.title.trim()
            };
            r.with_header(
                "Content-Disposition",
                &crate::server::content_disposition(&format!("{base}.zip")),
            )
            .with_header("Cache-Control", "private, max-age=0")
            .with_stream_guard(Arc::new(guard))
        }
        Err(crate::zipstream::PlanError::TooBig) => Response::text(
            413,
            "This book is too big for one archive: download its files one by one",
        ),
        Err(_) => Response::text(422, "This book cannot be archived"),
    }
}

/// `GET /public/session/:id/track/:index`: a track of an open session, no login. The session id (a random
/// UUID the player got from `play`) is the credential, like the signed URL of a cast device; the track counts
/// against the session owner's open transfers and the session must still be open.
pub fn public_track(abs: &AbsConfig, session: &str, index: &str, req: &Request) -> Response {
    let Some(s) = abs.sessions.find(session) else {
        return not_found();
    };
    let Ok(i) = index.parse::<usize>() else {
        return not_found();
    };
    let Some(idx) = abs.index() else {
        return not_found();
    };
    let Some(n) = idx.find(&s.item_id) else {
        return not_found();
    };
    if i == 0 || i > idx.item(n).tracks.len() {
        return not_found();
    }
    send_track(abs, &s.user, &idx, n, i - 1, req, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: &str, user: &str, dev: &str, at: i64) -> OpenSession {
        OpenSession {
            id: id.into(),
            user: user.into(),
            book_id: 1,
            item_id: "i".into(),
            device_id: dev.into(),
            device: json!({}),
            media_player: String::new(),
            started_ms: at,
            updated_ms: at,
            start_ms: 0,
            current_ms: 0,
            listened_ms: 0,
        }
    }

    #[test]
    fn a_new_session_on_the_same_device_closes_the_old_one() {
        let m = Sessions::default();
        assert!(m.open(s("a", "ann", "phone", 1), 1).is_empty());
        assert!(m.open(s("b", "ann", "tablet", 2), 2).is_empty());
        let closed = m.open(s("c", "ann", "phone", 3), 3);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].id, "a");
        assert!(m.get("ann", "a").is_none() && m.get("ann", "c").is_some());
        // the same device id of another account is another device
        assert!(m.open(s("d", "bob", "phone", 4), 4).is_empty());
        assert_eq!(m.len(), 3);
    }

    #[test]
    fn sessions_belong_to_their_account() {
        let m = Sessions::default();
        m.open(s("a", "ann", "p", 1), 1);
        assert!(m.get("bob", "a").is_none());
        assert!(m.update("bob", "a", |x| x.current_ms = 5).is_none());
        assert!(m.close("bob", "a").is_none());
        assert_eq!(
            m.update("ann", "a", |x| x.current_ms = 5)
                .unwrap()
                .current_ms,
            5
        );
        assert!(m.close("ann", "a").is_some());
        assert!(m.is_empty());
    }

    #[test]
    fn the_number_of_sessions_is_bounded_and_idle_ones_are_dropped() {
        let m = Sessions::default();
        for i in 0..(MAX_OPEN_PER_USER + 10) {
            m.open(
                s(&format!("s{i}"), "ann", &format!("d{i}"), i as i64),
                i as i64,
            );
        }
        assert_eq!(m.len(), MAX_OPEN_PER_USER);
        assert!(m.get("ann", "s0").is_none(), "the oldest went");
        assert!(
            m.get("ann", &format!("s{}", MAX_OPEN_PER_USER + 9))
                .is_some()
        );
        let m = Sessions::default();
        m.open(s("old", "ann", "p", 0), 0);
        m.open(s("new", "bob", "q", IDLE_MS + 1), IDLE_MS + 1);
        assert!(m.get("ann", "old").is_none());
        let m = Sessions::default();
        for i in 0..(MAX_OPEN + 20) {
            m.open(
                s(&format!("s{i}"), &format!("u{i}"), "d", i as i64),
                i as i64,
            );
        }
        assert_eq!(m.len(), MAX_OPEN);
    }

    #[test]
    fn the_stream_counter_gives_places_and_takes_them_back() {
        let c = Arc::new(StreamCounter::default());
        let a = c.take("ann", 2).unwrap();
        let _b = c.take("ann", 2).unwrap();
        assert!(c.take("ann", 2).is_none());
        assert!(
            c.take("bob", 2).is_some(),
            "another account has its own places"
        );
        assert_eq!(c.active("ann"), 2);
        drop(a);
        assert_eq!(c.active("ann"), 1);
        assert!(c.take("ann", 2).is_some());
    }

    #[test]
    fn bodies_of_sync_and_close_may_be_empty_but_not_nonsense() {
        let req = |b: &str| Request::new("POST", "/x").with_body(b.as_bytes());
        assert_eq!(read_body(&req("")), Some(json!({})));
        assert_eq!(read_body(&req("  \n")), Some(json!({})));
        assert_eq!(
            read_body(&req("{\"currentTime\": 5}")).unwrap()["currentTime"],
            5
        );
        for bad in ["[]", "null", "{", "5", "\"x\""] {
            assert_eq!(read_body(&req(bad)), None, "{bad}");
        }
        assert_eq!(
            numbers(&json!({"currentTime": 1.5, "timeListened": 2})),
            Some((Some(1500), 2000))
        );
        assert_eq!(numbers(&json!({})), Some((None, 0)));
        assert_eq!(numbers(&json!({"currentTime": "x"})), None);
        assert_eq!(numbers(&json!({"timeListened": 1e300})), None);
    }

    #[test]
    fn the_device_is_cleaned() {
        let abs = AbsConfig::new(
            Arc::new(super::super::memory::MemoryTokens::new()),
            b"s".to_vec(),
        );
        let u = AbsUser {
            name: "ann".into(),
            listen_user: "ann".into(),
            access: crate::accounts::Access::All,
        };
        let (id, v) = device_json(
            &abs,
            &u,
            &json!({"deviceInfo": {"deviceId": "d\u{7}1", "clientName": "x".repeat(500)}}),
        );
        assert_eq!(id, "d1");
        assert_eq!(v["clientName"].as_str().unwrap().len(), MAX_TEXT);
        let (id, _) = device_json(&abs, &u, &json!({}));
        assert_eq!(id, "unknown");
        assert_eq!(weekday(0).0, "Thursday");
        assert_eq!(weekday(0).1, "1970-01-01");
    }
}

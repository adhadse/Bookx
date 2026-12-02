//! An Audiobookshelf-compatible API on the same listener as OPDS and KOSync.
//!
//! "Compatible" means: apps written for Audiobookshelf (Voice, the official app, Lissen, KOReader
//! plugins, Home Assistant and Music Assistant through `aioaudiobookshelf`) can log in, browse, play and
//! sync their place. It is not Audiobookshelf: no web client, no admin routes, nothing that changes
//! a book or a file, no Socket.IO, no transcoding. The protocol and its quirks are described in
//! `docs/audiobookshelf-research.md`, what has been checked against which client in
//! `docs/audiobookshelf-compat.md`.
//!
//! * Off unless [`ServerConfig::abs`](crate::server::ServerConfig) is set; routes that are not on
//!   the closed list in [`route`] answer `404`.
//! * Accounts are the ones of the server (`users`, `accounts`), including their collections.
//! * Tokens are random, stored hashed ([`auth`]), and sent as `Authorization: Bearer`; the query
//!   string is accepted for the two kinds of URL a media player cannot add headers to (cover, audio).
//! * No cookies, no CORS headers.

pub mod auth;
pub mod catalogue;
pub mod ebook;
pub mod ids;
pub mod memory;
pub mod play;
pub mod playlists;
pub mod progress;
pub mod shelves;
pub mod socketio;
pub mod user;

use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::accounts::Access;
use crate::http::{Request, Response};
use crate::server::ServerConfig;
use bookx_core::contracts::TokenStore;

/// The Audiobookshelf version this implements and reports as `serverVersion`. Clients decide what
/// to do from it: Voice needs at least 2.26.0 (the access and refresh token scheme), the official
/// app uses the same threshold. 2.38.0 is the release the recorded conformance fixtures come from.
pub const COMPAT_VERSION: &str = "2.38.0";

/// The most open audio transfers one account may have (`--abs-max-streams`).
pub const MAX_STREAMS_LIMIT: usize = 64;

/// `x.y.z` of digits, each part at most 4 digits: what an app compares with its own minimum.
pub fn valid_version(v: &str) -> bool {
    let parts: Vec<&str> = v.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 4 && p.bytes().all(|b| b.is_ascii_digit()))
}

/// The account of the person at this computer: its listening place is the one of the desktop player.
pub const OWNER_NAME: &str = "bookx";

/// A clock in Unix milliseconds (replaced in tests).
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

pub fn system_clock() -> Clock {
    Arc::new(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    })
}

/// See [`AbsConfig::on_request`].
/// Called with the class of the route, the status and, when the host should know why, a fixed word (`""` otherwise).
pub type RequestHook = Arc<dyn Fn(&'static str, u16, &'static str) + Send + Sync>;

/// What the Audiobookshelf-compatible routes need from the host.
pub struct AbsConfig {
    pub tokens: Arc<dyn TokenStore>,
    /// Per-library secret the ids are derived from (see [`ids`]).
    pub secret: Vec<u8>,
    /// Accounts that may get a token which never expires (for apps that cannot refresh).
    pub legacy_accounts: Vec<String>,
    pub clock: Clock,
    /// When this library was first shared; shown as the creation time of the users.
    pub created_ms: i64,
    /// Serialises refresh-token rotation so one token cannot be exchanged twice at once.
    pub(crate) rotate: Mutex<()>,
    /// How long a refresh token that was just exchanged may be presented again and get the same answer
    /// (a client that lost the response retries). Zero switches it off.
    pub grace_ms: i64,
    /// The answers of the last exchanges, in memory only, newest last (see [`auth::Grace`]).
    pub(crate) grace: Mutex<auth::Grace>,
    /// Where the audiobooks come from; without it the library is empty.
    pub audio: Option<catalogue::AudioProvider>,
    /// Where listening places, bookmarks and sessions are kept; without it progress is not kept.
    pub listen: Option<Arc<dyn bookx_core::contracts::ListenStore>>,
    /// Open playback sessions (memory only).
    pub sessions: play::Sessions,
    /// Audio transfers going on, per account.
    pub streams: Arc<play::StreamCounter>,
    /// Audio transfers one account may have at once.
    pub max_streams_per_account: usize,
    /// Told after every request of this API: a coarse class of the route (see [`Route::class`]) and the status.
    /// Never gets an id, a token, a title or a path. The app uses it for its diagnostic recorder.
    pub on_request: Option<RequestHook>,
    /// What the routes tell the open sockets.
    pub events: socketio::Events,
    pub socket: socketio::SocketConfig,
    pub(crate) sockets: socketio::Sockets,
    pub(crate) polls: socketio::Polls,
    /// The e-book places the apps sent (see `ebook`).
    pub ebook_places: Arc<dyn bookx_core::contracts::EbookPlaceStore>,
    /// The accounts' playlists (none: playlists are empty and cannot be made).
    pub playlists: Option<Arc<dyn bookx_core::contracts::PlaylistStore>>,
    /// The version told to apps (`serverVersion`), `2.38.0` unless changed.
    pub compat_version: String,
    /// Open sockets per account.
    pub(crate) sockets_per_account: Arc<play::StreamCounter>,
    pub(crate) index_cache: Mutex<Option<Arc<catalogue::Index>>>,
}

impl AbsConfig {
    pub fn new(tokens: Arc<dyn TokenStore>, secret: Vec<u8>) -> AbsConfig {
        let clock = system_clock();
        AbsConfig {
            tokens,
            secret,
            legacy_accounts: Vec::new(),
            created_ms: clock(),
            clock,
            rotate: Mutex::new(()),
            grace_ms: auth::GRACE_MS,
            grace: Mutex::new(auth::Grace::default()),
            audio: None,
            listen: None,
            sessions: play::Sessions::default(),
            streams: Arc::new(play::StreamCounter::default()),
            max_streams_per_account: play::MAX_STREAMS_PER_ACCOUNT,
            on_request: None,
            events: socketio::Events::default(),
            socket: socketio::SocketConfig::default(),
            sockets: socketio::Sockets::default(),
            polls: socketio::Polls::default(),
            ebook_places: Arc::new(ebook::Places::default()),
            playlists: None,
            compat_version: COMPAT_VERSION.to_string(),
            sockets_per_account: Arc::new(play::StreamCounter::default()),
            index_cache: Mutex::new(None),
        }
    }

    pub fn now(&self) -> i64 {
        (self.clock)()
    }
}

/// Who is asking, resolved from the server's accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbsUser {
    /// The login name.
    pub name: String,
    /// The user of the listening tables: `""` for the owner account `bookx` (the desktop player's
    /// place), the login name for everybody else.
    pub listen_user: String,
    pub access: Access,
}

impl AbsUser {
    pub fn id(&self, abs: &AbsConfig) -> String {
        ids::user_id(&abs.secret, &self.name)
    }
}

/// The first path segment names of the routes this module answers; anything else is not ours.
const OWNED: [&str; 7] = ["ping", "status", "login", "logout", "auth", "api", "public"];

/// The path below the optional `/audiobookshelf` base path (Audiobookshelf's `ROUTER_BASE_PATH`
/// default in its container image, which some users type into their app).
fn below_base(path: &str) -> &str {
    match path.strip_prefix("/audiobookshelf") {
        Some("") => "/",
        Some(rest) if rest.starts_with('/') => rest,
        _ => path,
    }
}

/// Is this path one of the routes of this module (so the other servers leave it alone)?
pub fn owns(path: &str) -> bool {
    let p = below_base(path);
    let first = p.trim_start_matches('/').split('/').next().unwrap_or("");
    OWNED.contains(&first)
}

pub(crate) fn json_response(status: u16, v: &Value) -> Response {
    Response::new(
        status,
        "application/json; charset=utf-8",
        serde_json::to_vec(v).unwrap_or_default(),
    )
}

pub(crate) fn not_found() -> Response {
    Response::text(404, "Not Found")
}

pub(crate) fn bad_request() -> Response {
    Response::text(400, "Bad Request")
}

/// A route of this module, after the method and path have been matched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    Ping,
    Status,
    Login,
    Refresh,
    Logout,
    Authorize,
    Me,
    Libraries,
    Library(String),
    LibraryItems(String),
    /// `personalized`, `series`, `authors`, ... of a library.
    LibrarySub(String, String),
    Collections,
    Playlists,
    PlaylistCreate,
    PlaylistOne(String),
    PlaylistFromCollection(String),
    PlaylistItemAdd(String),
    PlaylistItemRemove(String, String),
    PlaylistBatchAdd(String),
    PlaylistBatchRemove(String),
    BatchGet,
    Item(String),
    Cover(String),
    Author(String),
    AuthorImage,
    MeProgress,
    ProgressGet(String),
    ProgressPatch(String),
    ProgressBatch,
    ProgressDelete(String),
    ItemsInProgress,
    MeBookmarks,
    /// `POST` (add) and `PATCH` (change) of a bookmark of an item.
    BookmarkPut(String),
    BookmarkDelete(String, String),
    ListeningStats,
    ListeningSessions,
    SessionLocal,
    SessionLocalAll,
    Play(String),
    SessionGet(String),
    SessionSync(String),
    SessionClose(String),
    File(String, String),
    FileDownload(String, String),
    /// `GET /api/items/:id/ebook[/:fileid]`: the e-book of a linked audiobook.
    Ebook(String, Option<String>),
    Series(String),
    Collection(String),
    /// `GET /api/items/:id/download`: the audio files as one zip.
    ItemDownload(String),
    /// `GET /public/session/:id/track/:index`: no login, the session id is the credential.
    PublicTrack(String, String),
    /// `POST /api/libraries/:id/scan` and `POST /api/items/:id/scan`: Bookx owns the files, so there is nothing to scan.
    Scan(String, bool),
}

impl Route {
    /// A coarse name of the kind of request, for counters and the diagnostic recorder (never an id).
    pub fn class(&self) -> &'static str {
        match self {
            Route::Ping | Route::Status => "status",
            Route::Login => "login",
            Route::Refresh => "refresh",
            Route::Logout => "logout",
            Route::Authorize | Route::Me => "me",
            Route::Libraries
            | Route::Library(_)
            | Route::LibraryItems(_)
            | Route::LibrarySub(..)
            | Route::Collections
            | Route::Playlists
            | Route::PlaylistCreate
            | Route::PlaylistOne(_)
            | Route::PlaylistFromCollection(_)
            | Route::PlaylistItemAdd(_)
            | Route::PlaylistItemRemove(..)
            | Route::PlaylistBatchAdd(_)
            | Route::PlaylistBatchRemove(_)
            | Route::BatchGet
            | Route::Item(_)
            | Route::Author(_)
            | Route::Series(_)
            | Route::Collection(_)
            | Route::AuthorImage => "catalogue",
            Route::Cover(_) => "cover",
            Route::MeProgress
            | Route::ProgressGet(_)
            | Route::ProgressPatch(_)
            | Route::ProgressBatch
            | Route::ProgressDelete(_)
            | Route::ItemsInProgress
            | Route::ListeningStats
            | Route::ListeningSessions
            | Route::SessionLocal
            | Route::SessionLocalAll => "progress",
            Route::MeBookmarks | Route::BookmarkPut(_) | Route::BookmarkDelete(..) => "bookmark",
            Route::Play(_)
            | Route::SessionGet(_)
            | Route::SessionSync(_)
            | Route::SessionClose(_) => "session",
            Route::File(..) => "file",
            Route::FileDownload(..) | Route::ItemDownload(_) | Route::Ebook(..) => "download",
            Route::PublicTrack(..) => "file",
            Route::Scan(..) => "scan",
        }
    }

    /// Does this route change a listening place, bookmark or session (so a read-only server refuses it)?
    pub fn writes_progress(&self) -> bool {
        matches!(
            self,
            Route::ProgressPatch(_)
                | Route::ProgressBatch
                | Route::ProgressDelete(_)
                | Route::BookmarkPut(_)
                | Route::BookmarkDelete(..)
                | Route::SessionLocal
                | Route::SessionLocalAll
                | Route::SessionSync(_)
                | Route::SessionClose(_)
                | Route::PlaylistCreate
                | Route::PlaylistFromCollection(_)
                | Route::PlaylistItemAdd(_)
                | Route::PlaylistItemRemove(..)
                | Route::PlaylistBatchAdd(_)
                | Route::PlaylistBatchRemove(_)
        )
    }
}

/// Screens of a library the apps open (each answers a valid list, possibly empty).
const LIBRARY_SUBS: [&str; 9] = [
    "personalized",
    "series",
    "collections",
    "playlists",
    "authors",
    "narrators",
    "filterdata",
    "stats",
    "search",
];

/// The closed list of routes: method and path segments (below the base path) to a [`Route`]. Anything
/// not here is not implemented (admin, editing and deleting routes included, on purpose).
pub fn route(method: &str, segs: &[&str]) -> Option<Route> {
    let get = matches!(method, "GET" | "HEAD");
    match (method, segs) {
        (_, ["ping"]) if get => Some(Route::Ping),
        (_, ["status"]) if get => Some(Route::Status),
        ("POST", ["login"]) => Some(Route::Login),
        ("POST", ["auth", "refresh"]) => Some(Route::Refresh),
        ("POST", ["logout"]) => Some(Route::Logout),
        ("GET" | "POST", ["api", "authorize"]) => Some(Route::Authorize),
        (_, ["api", "me"]) if get => Some(Route::Me),
        (_, ["api", "libraries"]) if get => Some(Route::Libraries),
        (_, ["api", "libraries", id]) if get => Some(Route::Library((*id).into())),
        (_, ["api", "libraries", id, "items"]) if get => Some(Route::LibraryItems((*id).into())),
        (_, ["api", "libraries", id, sub]) if get && LIBRARY_SUBS.contains(sub) => {
            Some(Route::LibrarySub((*id).into(), (*sub).into()))
        }
        (_, ["api", "collections"]) if get => Some(Route::Collections),
        (_, ["api", "playlists"]) if get => Some(Route::Playlists),
        ("POST", ["api", "playlists"]) => Some(Route::PlaylistCreate),
        (_, ["api", "playlists", id]) if get => Some(Route::PlaylistOne((*id).into())),
        ("PATCH" | "DELETE", ["api", "playlists", id]) => Some(Route::PlaylistOne((*id).into())),
        ("POST", ["api", "playlists", "collection", id]) => {
            Some(Route::PlaylistFromCollection((*id).into()))
        }
        ("POST", ["api", "playlists", id, "item"]) => Some(Route::PlaylistItemAdd((*id).into())),
        ("DELETE", ["api", "playlists", id, "item", item]) => {
            Some(Route::PlaylistItemRemove((*id).into(), (*item).into()))
        }
        ("POST", ["api", "playlists", id, "batch", "add"]) => {
            Some(Route::PlaylistBatchAdd((*id).into()))
        }
        ("POST", ["api", "playlists", id, "batch", "remove"]) => {
            Some(Route::PlaylistBatchRemove((*id).into()))
        }
        (_, ["api", "collections", id]) if get => Some(Route::Collection((*id).into())),
        (_, ["api", "series", id]) if get => Some(Route::Series((*id).into())),
        ("POST", ["api", "items", "batch", "get"]) => Some(Route::BatchGet),
        (_, ["api", "items", id]) if get => Some(Route::Item((*id).into())),
        (_, ["api", "items", id, "cover"]) if get => Some(Route::Cover((*id).into())),
        (_, ["api", "authors", id]) if get => Some(Route::Author((*id).into())),
        (_, ["api", "authors", _, "image"]) if get => Some(Route::AuthorImage),
        (_, ["api", "me", "progress"]) if get => Some(Route::MeProgress),
        ("PATCH", ["api", "me", "progress", "batch", "update"]) => Some(Route::ProgressBatch),
        (_, ["api", "me", "progress", id]) if get => Some(Route::ProgressGet((*id).into())),
        ("PATCH", ["api", "me", "progress", id]) => Some(Route::ProgressPatch((*id).into())),
        ("DELETE", ["api", "me", "progress", id]) => Some(Route::ProgressDelete((*id).into())),
        (_, ["api", "me", "items-in-progress"]) if get => Some(Route::ItemsInProgress),
        (_, ["api", "me", "bookmarks"]) if get => Some(Route::MeBookmarks),
        ("POST" | "PATCH", ["api", "me", "item", id, "bookmark"]) => {
            Some(Route::BookmarkPut((*id).into()))
        }
        ("DELETE", ["api", "me", "item", id, "bookmark", time]) => {
            Some(Route::BookmarkDelete((*id).into(), (*time).into()))
        }
        (_, ["api", "me", "listening-stats"]) if get => Some(Route::ListeningStats),
        (_, ["api", "me", "listening-sessions"]) if get => Some(Route::ListeningSessions),
        ("POST", ["api", "session", "local"]) => Some(Route::SessionLocal),
        ("POST", ["api", "session", "local-all"]) => Some(Route::SessionLocalAll),
        ("POST", ["api", "items", id, "play"]) => Some(Route::Play((*id).into())),
        (_, ["api", "session", id]) if get => Some(Route::SessionGet((*id).into())),
        ("POST", ["api", "session", id, "sync"]) => Some(Route::SessionSync((*id).into())),
        ("POST", ["api", "session", id, "close"]) => Some(Route::SessionClose((*id).into())),
        (_, ["api", "items", id, "file", ino]) if get => {
            Some(Route::File((*id).into(), (*ino).into()))
        }
        (_, ["api", "items", id, "file", ino, "download"]) if get => {
            Some(Route::FileDownload((*id).into(), (*ino).into()))
        }
        (_, ["api", "items", id, "ebook"]) if get => Some(Route::Ebook((*id).into(), None)),
        (_, ["api", "items", id, "ebook", file]) if get => {
            Some(Route::Ebook((*id).into(), Some((*file).into())))
        }
        (_, ["api", "items", id, "download"]) if get => Some(Route::ItemDownload((*id).into())),
        (_, ["public", "session", id, "track", index]) if get => {
            Some(Route::PublicTrack((*id).into(), (*index).into()))
        }
        ("POST", ["api", "libraries", id, "scan"]) => Some(Route::Scan((*id).into(), false)),
        ("POST", ["api", "items", id, "scan"]) => Some(Route::Scan((*id).into(), true)),
        _ => None,
    }
}

/// Routes whose URL a media player fetches without being able to set a header: only these accept
/// `?token=`. Everything that changes something needs the header.
pub fn accepts_query_token(method: &str, segs: &[&str]) -> bool {
    matches!(
        (method, segs),
        ("GET" | "HEAD", ["api", "items", _, "file", _])
            | ("GET" | "HEAD", ["api", "items", _, "file", _, "download"])
            | ("GET" | "HEAD", ["api", "items", _, "download"])
            | ("GET" | "HEAD", ["api", "items", _, "ebook"])
            | ("GET" | "HEAD", ["api", "items", _, "ebook", _])
    )
}

/// The words a refusal can carry (anything else is dropped before it reaches the diagnostics).
pub const WHYS: [&str; 18] = [
    "no-token",
    "invalid-token",
    "expired-token",
    "unknown-token",
    "ended-login",
    "wrong-kind-of-token",
    "permanent-token-not-allowed",
    "no-such-account",
    "bad-login",
    "refresh-no-token",
    "refresh-unknown-token",
    "refresh-wrong-kind-of-token",
    "refresh-repeated-within-grace",
    "refresh-token-used-twice-login-ended",
    "refresh-login-ended",
    "refresh-token-expired",
    "refresh-no-such-account",
    "",
];

/// Handles a request for which [`owns`] is true.
pub fn handle(cfg: &ServerConfig, abs: &AbsConfig, req: &Request) -> Response {
    let (class, mut resp) = handle_classified(cfg, abs, req);
    // the reason travels in a header of the answer, the client never sees it
    let why = match resp
        .headers
        .iter()
        .position(|(k, _)| k.eq_ignore_ascii_case(auth::WHY))
    {
        Some(i) => {
            let (_, v) = resp.headers.remove(i);
            WHYS.iter().copied().find(|w| *w == v).unwrap_or("")
        }
        None => "",
    };
    if let Some(hook) = &abs.on_request {
        hook(class, resp.status, why);
    }
    resp
}

fn handle_classified(
    cfg: &ServerConfig,
    abs: &AbsConfig,
    req: &Request,
) -> (&'static str, Response) {
    let mut inner = req.clone();
    inner.path = below_base(&req.path).to_string();
    let Some(segs) = inner.segments() else {
        return ("unknown", bad_request());
    };
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    let Some(route) = route(&req.method, &segs) else {
        // an unknown route still needs a login first, like the real server, so a peer learns nothing
        // about it without one
        if segs.first() == Some(&"api") {
            if let Err(d) =
                auth::authenticate(cfg, abs, &inner, accepts_query_token(&req.method, &segs))
            {
                return ("unknown", d.response());
            }
        }
        return ("unknown", not_found());
    };
    let class = route.class();
    let resp = match route {
        Route::Ping => json_response(200, &json!({"success": true})),
        Route::Status => status(abs),
        Route::Login => auth::login(cfg, abs, &inner),
        Route::Refresh => auth::refresh(cfg, abs, &inner),
        Route::Logout => auth::logout(cfg, abs, &inner),
        Route::PublicTrack(session, index) => play::public_track(abs, &session, &index, &inner),
        // covers need no login in Audiobookshelf (since 2.17) and its apps ask for them without a token
        Route::Cover(id) => catalogue::cover(abs, &id, &inner),
        other => {
            let writes = other.writes_progress()
                || (matches!(other, Route::PlaylistOne(_))
                    && !matches!(req.method.as_str(), "GET" | "HEAD"));
            if cfg.read_only && writes {
                return (
                    class,
                    Response::text(405, "Server is read-only").with_header("Allow", "GET, HEAD"),
                );
            }
            let query_ok = accepts_query_token(&req.method, &segs);
            match auth::authenticate(cfg, abs, &inner, query_ok) {
                Ok(who) => authed(abs, &who, other, &inner, cfg.read_only),
                Err(d) => d.response(),
            }
        }
    };
    // a HEAD keeps the body here: the transport sends none but reports its `Content-Length`
    (class, resp)
}

fn authed(
    abs: &AbsConfig,
    who: &auth::Who,
    route: Route,
    req: &Request,
    read_only: bool,
) -> Response {
    let u = &who.user;
    match route {
        Route::Authorize => user::me(abs, who, true),
        Route::Me => user::me(abs, who, false),
        Route::Libraries => catalogue::libraries(abs),
        Route::Library(id) => catalogue::library(abs, u, &id, req),
        Route::LibraryItems(id) => catalogue::library_items(abs, u, &id, req),
        Route::LibrarySub(id, sub) => catalogue::library_sub(abs, u, &id, &sub, req),
        Route::Collections => shelves::collections(abs, u),
        Route::Series(id) => shelves::series(abs, u, &id, &req.query_params()),
        Route::Collection(id) => shelves::collection(abs, u, &id),
        Route::Playlists => playlists::list(abs, u),
        Route::PlaylistCreate => playlists::create(abs, u, req),
        Route::PlaylistOne(id) => match req.method.as_str() {
            "PATCH" => playlists::update(abs, u, &id, req),
            "DELETE" => playlists::delete(abs, u, &id),
            _ => playlists::one(abs, u, &id),
        },
        Route::PlaylistFromCollection(id) => playlists::from_collection(abs, u, &id),
        Route::PlaylistItemAdd(id) => playlists::add_item(abs, u, &id, req),
        Route::PlaylistItemRemove(id, item) => playlists::remove_item(abs, u, &id, &item),
        Route::PlaylistBatchAdd(id) => playlists::batch_add(abs, u, &id, req),
        Route::PlaylistBatchRemove(id) => playlists::batch_remove(abs, u, &id, req),
        Route::BatchGet => catalogue::batch_get(abs, u, req),
        Route::Item(id) => catalogue::item(abs, u, &id, req),
        Route::Author(id) => catalogue::author(abs, u, &id, req),
        Route::AuthorImage => not_found(),
        Route::MeProgress => progress::all(abs, u),
        Route::ProgressGet(id) => progress::get(abs, u, &id),
        Route::ProgressPatch(id) => progress::patch(abs, u, &id, req),
        Route::ProgressBatch => progress::patch_batch(abs, u, req),
        Route::ProgressDelete(id) => progress::delete(abs, u, &id),
        Route::ItemsInProgress => progress::in_progress(abs, u, req),
        Route::MeBookmarks => progress::bookmarks(abs, u),
        Route::BookmarkPut(id) => progress::put_bookmark(abs, u, &id, req),
        Route::BookmarkDelete(id, time) => progress::delete_bookmark(abs, u, &id, &time),
        Route::ListeningStats => progress::listening_stats(abs, u),
        Route::ListeningSessions => progress::listening_sessions(abs, u, req),
        Route::SessionLocal => progress::session_local(abs, u, req),
        Route::SessionLocalAll => progress::session_local_all(abs, u, req),
        Route::Play(id) => play::play(abs, u, &id, req, read_only),
        Route::SessionGet(id) => play::get(abs, u, &id),
        Route::SessionSync(id) => play::sync(abs, u, &id, req),
        Route::SessionClose(id) => play::close(abs, u, &id, req),
        Route::File(id, ino) => play::file(abs, u, &id, &ino, req, false),
        Route::FileDownload(id, ino) => play::file(abs, u, &id, &ino, req, true),
        Route::ItemDownload(id) => play::item_download(abs, u, &id),
        Route::Ebook(id, file) => play::ebook(abs, u, &id, file.as_deref(), req),
        Route::Scan(id, item) => catalogue::scan(abs, u, &id, item),
        Route::Ping
        | Route::Status
        | Route::Login
        | Route::Refresh
        | Route::Logout
        | Route::PublicTrack(..)
        | Route::Cover(_) => not_found(),
    }
}

fn status(abs: &AbsConfig) -> Response {
    json_response(
        200,
        &json!({
            "app": "audiobookshelf",
            "serverVersion": abs.compat_version,
            "isInit": true,
            "language": "en-us",
            "authMethods": ["local"],
            "authFormData": {"authLoginCustomMessage": ""},
            "implementation": "bookx",
        }),
    )
}

#[cfg(test)]
mod version_tests {
    use super::valid_version;

    #[test]
    fn a_version_is_three_numbers() {
        for ok in ["2.38.0", "0.0.0", "10.20.3000"] {
            assert!(valid_version(ok), "{ok}");
        }
        for bad in [
            "",
            "2",
            "2.38",
            "2.38.0.1",
            "2.38.x",
            "v2.38.0",
            "2..0",
            "2.38.00000",
            " 2.38.0",
            "2.38.0\n",
            "-1.0.0",
        ] {
            assert!(!valid_version(bad), "{bad:?}");
        }
    }
}

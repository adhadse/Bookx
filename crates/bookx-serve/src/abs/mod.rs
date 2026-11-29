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
pub mod ids;
pub mod memory;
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
}

/// The closed list of routes: method and path segments (below the base path) to a [`Route`]. Anything
/// not here is not implemented (admin, editing and deleting routes included, on purpose).
pub fn route(method: &str, segs: &[&str]) -> Option<Route> {
    match (method, segs) {
        ("GET" | "HEAD", ["ping"]) => Some(Route::Ping),
        ("GET" | "HEAD", ["status"]) => Some(Route::Status),
        ("POST", ["login"]) => Some(Route::Login),
        ("POST", ["auth", "refresh"]) => Some(Route::Refresh),
        ("POST", ["logout"]) => Some(Route::Logout),
        ("GET" | "POST", ["api", "authorize"]) => Some(Route::Authorize),
        ("GET" | "HEAD", ["api", "me"]) => Some(Route::Me),
        _ => None,
    }
}

/// Routes whose URL a media player fetches without being able to set a header: only these accept
/// `?token=`. Everything that changes something needs the header.
pub fn accepts_query_token(method: &str, segs: &[&str]) -> bool {
    matches!(
        (method, segs),
        ("GET" | "HEAD", ["api", "items", _, "cover"])
            | ("GET" | "HEAD", ["api", "items", _, "file", _])
    )
}

/// Handles a request for which [`owns`] is true.
pub fn handle(cfg: &ServerConfig, abs: &AbsConfig, req: &Request) -> Response {
    let mut inner = req.clone();
    inner.path = below_base(&req.path).to_string();
    let Some(segs) = inner.segments() else {
        return bad_request();
    };
    let segs: Vec<&str> = segs.iter().map(String::as_str).collect();
    let Some(route) = route(&req.method, &segs) else {
        // an unknown route still needs a login first, like the real server, so a peer learns nothing
        // about it without one
        if segs.first() == Some(&"api") {
            if let Err(d) =
                auth::authenticate(cfg, abs, &inner, accepts_query_token(&req.method, &segs))
            {
                return d.response();
            }
        }
        return not_found();
    };
    let mut resp = match route {
        Route::Ping => json_response(200, &json!({"success": true})),
        Route::Status => status(),
        Route::Login => auth::login(cfg, abs, &inner),
        Route::Refresh => auth::refresh(cfg, abs, &inner),
        Route::Logout => auth::logout(cfg, abs, &inner),
        Route::Authorize | Route::Me => match auth::authenticate(cfg, abs, &inner, false) {
            Ok(who) => user::me(abs, &who, route == Route::Authorize),
            Err(d) => d.response(),
        },
    };
    if req.method == "HEAD" {
        resp.body.clear();
    }
    resp
}

fn status() -> Response {
    json_response(
        200,
        &json!({
            "app": "audiobookshelf",
            "serverVersion": COMPAT_VERSION,
            "isInit": true,
            "language": "en-us",
            "authMethods": ["local"],
            "authFormData": {"authLoginCustomMessage": ""},
            "implementation": "bookx",
        }),
    )
}

//! Logging in, tokens, refresh and logout.
//!
//! * `POST /login` checks a server account (Argon2id for `accounts`, constant-time compare for the
//!   shared `users`) and answers like Audiobookshelf 2.26 and later: a short-lived access token and a
//!   30-day refresh token. An account that the owner switched to "older apps" and a client that does not
//!   ask for tokens (`x-return-tokens`) gets a token that never expires in `user.token` as well.
//! * Tokens are 256 bits from the operating system, shown once, and only their SHA-256 is stored.
//! * A refresh token is used once: the answer carries a new one. Presenting an old one again means
//!   it was copied, so everything of that login is revoked.
//! * A wrong password, an unknown name, a bad token and a bad refresh token all answer `401` with the
//!   same short text; the transport counts them in the failed-login limit of the other servers.

use base64::Engine;
use bookx_core::contracts::{TokenKind, TokenRecord, TokenState};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use super::{AbsConfig, AbsUser, bad_request, json_response, user};
use crate::accounts::Access;
use crate::http::{Request, Response, constant_time_eq};
use crate::keyhash;
use crate::server::ServerConfig;

pub const ACCESS_TTL_MS: i64 = 60 * 60 * 1000;
pub const REFRESH_TTL_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Logins (refresh families) one account keeps; the oldest are revoked beyond it.
pub const MAX_FAMILIES: usize = 50;
/// Never-expiring tokens one account keeps.
pub const MAX_LEGACY: usize = 10;
/// Longest token accepted at all (a longer string cannot be one of ours).
const MAX_TOKEN: usize = 256;
const MAX_NAME: usize = 256;
const MAX_PASSWORD: usize = 1024;
/// How often a token's "last used" is written.
const TOUCH_EVERY_MS: i64 = 60_000;
/// Dead tokens are forgotten after this long.
const KEEP_DEAD_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// A refresh token that was exchanged may be presented again for this long and gets the same answer.
pub const GRACE_MS: i64 = 60_000;
/// Answers kept for that; the oldest go first.
pub const GRACE_MAX: usize = 256;

/// The answers of recent refresh exchanges, kept in memory only (they hold working tokens, which are
/// never stored in clear), bounded in number and in time. A restart empties it: then a repeat is a reuse.
#[derive(Default)]
pub struct Grace {
    /// (hash of the exchanged refresh token, when, the JSON answer)
    entries: std::collections::VecDeque<(String, i64, Vec<u8>)>,
}

impl Grace {
    fn prune(&mut self, now: i64, window: i64) {
        self.entries
            .retain(|(_, at, _)| now - at < window && now >= *at);
        while self.entries.len() > GRACE_MAX {
            self.entries.pop_front();
        }
    }

    fn remember(&mut self, hash: String, now: i64, window: i64, body: Vec<u8>) {
        self.prune(now, window);
        self.entries.push_back((hash, now, body));
        while self.entries.len() > GRACE_MAX {
            self.entries.pop_front();
        }
    }

    fn recall(&mut self, hash: &str, now: i64, window: i64) -> Option<Vec<u8>> {
        self.prune(now, window);
        self.entries
            .iter()
            .find(|(h, _, _)| h == hash)
            .map(|(_, _, b)| b.clone())
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// A token that never expires for `user`, made on request of the owner (the settings page): shown once
/// by the caller, stored only as a hash. `None` unless the account is allowed legacy tokens (or the
/// store refuses it).
pub fn mint_legacy(abs: &AbsConfig, user: &str, label: &str) -> Option<String> {
    if !abs.legacy_accounts.iter().any(|a| a == user) {
        return None;
    }
    let label: String = label.chars().filter(|c| !c.is_control()).take(80).collect();
    let l = issue(abs, user, TokenKind::Legacy, &new_family(), &label);
    let ok = put(abs, &l);
    housekeeping(abs, user);
    ok.then_some(l.raw)
}

/// Header an answer carries so the transport does not count it as a failed login (an access token
/// that merely ran out is the normal case, not a guess). The transport removes it.
pub const NO_THROTTLE: &str = "X-Bookx-No-Throttle";

/// Why a request is not logged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denied {
    /// No token was sent.
    Missing,
    Invalid,
    /// A genuine token whose time ran out: the app refreshes.
    Expired,
    /// The token (or the password of a login) is not one this server knows.
    Unknown,
    /// A token of a login that was ended (logged out, revoked, a refresh token that was used twice).
    Revoked,
    /// A refresh token where an access token belongs, or the other way round.
    WrongKind,
    /// A never-expiring token of an account that is no longer allowed one.
    LegacyOff,
    /// The account of the token is gone.
    NoAccount,
}

/// Header an answer carries so the host can say why a request was refused (a fixed word, never a token or a name). The
/// request hook takes it off.
pub const WHY: &str = "X-Bookx-Why";

impl Denied {
    /// The fixed word the diagnostics keep for this refusal.
    pub fn why(self) -> &'static str {
        match self {
            Denied::Missing => "no-token",
            Denied::Invalid => "invalid-token",
            Denied::Expired => "expired-token",
            Denied::Unknown => "unknown-token",
            Denied::Revoked => "ended-login",
            Denied::WrongKind => "wrong-kind-of-token",
            Denied::LegacyOff => "permanent-token-not-allowed",
            Denied::NoAccount => "no-such-account",
        }
    }

    pub fn response(self) -> Response {
        let r = Response::text(401, "Unauthorized").with_header(WHY, self.why());
        match self {
            Denied::Expired => r.with_header(NO_THROTTLE, "1"),
            _ => r,
        }
    }
}

/// A logged-in request: who, and with which token.
#[derive(Debug, Clone)]
pub struct Who {
    pub user: AbsUser,
    pub token: TokenRecord,
    /// The token string as the client sent it (echoed in the user object, as Audiobookshelf does).
    pub raw: String,
}

pub(crate) fn hash_token(raw: &str) -> String {
    Sha256::digest(raw.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn random_part() -> String {
    let mut b = [0u8; 32];
    let _ = getrandom::getrandom(&mut b);
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b)
}

fn prefix(kind: TokenKind) -> &'static str {
    match kind {
        TokenKind::Access => "bxa_",
        TokenKind::Refresh => "bxr_",
        TokenKind::Legacy => "bxl_",
    }
}

/// Looks an account up by name (no password check).
pub fn find_user(cfg: &ServerConfig, abs: &AbsConfig, name: &str) -> Option<AbsUser> {
    let _ = abs;
    let owner = |n: &str| {
        if n == super::OWNER_NAME {
            String::new()
        } else {
            n.to_string()
        }
    };
    if cfg.users.iter().any(|u| u.name == name) {
        return Some(AbsUser {
            name: name.to_string(),
            listen_user: owner(name),
            access: Access::All,
        });
    }
    cfg.accounts
        .iter()
        .find(|a| a.name == name)
        .map(|a| AbsUser {
            name: a.name.clone(),
            listen_user: owner(&a.name),
            access: Access::of_collections(&a.collections),
        })
}

/// The account with this name and password. The time spent does not tell whether the name exists.
fn check_password(cfg: &ServerConfig, abs: &AbsConfig, name: &str, pw: &str) -> Option<AbsUser> {
    if let Some(u) = cfg.users.iter().find(|u| u.name == name) {
        return constant_time_eq(u.password.as_bytes(), pw.as_bytes())
            .then(|| find_user(cfg, abs, name))
            .flatten();
    }
    match cfg.accounts.iter().find(|a| a.name == name) {
        Some(a) => keyhash::verify(&a.name, &a.hash, pw)
            .then(|| find_user(cfg, abs, name))
            .flatten(),
        None => {
            keyhash::dummy_verify(pw);
            None
        }
    }
}

fn bearer(req: &Request) -> Option<&str> {
    let h = req.header("authorization")?.trim();
    let (scheme, rest) = h.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| rest.trim())
        .filter(|t| !t.is_empty())
}

/// Who the request is, from `Authorization: Bearer` (or `?token=` when `allow_query`).
pub fn authenticate(
    cfg: &ServerConfig,
    abs: &AbsConfig,
    req: &Request,
    allow_query: bool,
) -> Result<Who, Denied> {
    let raw = match bearer(req) {
        Some(t) => t.to_string(),
        None if allow_query => req
            .query_params()
            .remove("token")
            .filter(|t| !t.is_empty())
            .ok_or(Denied::Missing)?,
        None => return Err(Denied::Missing),
    };
    authenticate_token(cfg, abs, raw)
}

/// Who a token string is (the socket sends it in a message, not in a header).
pub fn authenticate_token(cfg: &ServerConfig, abs: &AbsConfig, raw: String) -> Result<Who, Denied> {
    if raw.len() > MAX_TOKEN {
        return Err(Denied::Invalid);
    }
    let rec = abs.tokens.find(&hash_token(&raw)).ok_or(Denied::Unknown)?;
    if !matches!(rec.kind, TokenKind::Access | TokenKind::Legacy) {
        return Err(Denied::WrongKind);
    }
    if rec.state != TokenState::Live {
        return Err(Denied::Revoked);
    }
    let now = abs.now();
    if rec.expired(now) {
        return Err(Denied::Expired);
    }
    let user = find_user(cfg, abs, &rec.user).ok_or(Denied::NoAccount)?;
    if rec.kind == TokenKind::Legacy && !abs.legacy_accounts.contains(&rec.user) {
        return Err(Denied::LegacyOff);
    }
    if now - rec.last_used_ms >= TOUCH_EVERY_MS {
        let _ = abs.tokens.touch(&rec.id, now);
    }
    Ok(Who {
        user,
        token: rec,
        raw,
    })
}

/// What the app calls itself (its `User-Agent`, cleaned and shortened), for lists of logins and sessions.
pub fn device_label(req: &Request) -> String {
    device_of(req)
}

fn device_of(req: &Request) -> String {
    let ua = req.header("user-agent").unwrap_or("");
    let clean: String = ua.chars().filter(|c| !c.is_control()).take(80).collect();
    if clean.trim().is_empty() {
        "app".to_string()
    } else {
        clean.trim().to_string()
    }
}

struct Issued {
    raw: String,
    rec: TokenRecord,
}

fn issue(abs: &AbsConfig, user: &str, kind: TokenKind, family: &str, device: &str) -> Issued {
    let raw = format!("{}{}", prefix(kind), random_part());
    let now = abs.now();
    let ttl = match kind {
        TokenKind::Access => ACCESS_TTL_MS,
        TokenKind::Refresh => REFRESH_TTL_MS,
        TokenKind::Legacy => 0,
    };
    let rec = TokenRecord {
        id: format!("{family}/{}", &random_part()[..12]),
        user: user.to_string(),
        kind,
        hash: hash_token(&raw),
        created_ms: now,
        last_used_ms: 0,
        expires_ms: if ttl == 0 { 0 } else { now + ttl },
        device: device.to_string(),
        state: TokenState::Live,
    };
    Issued { raw, rec }
}

fn put(abs: &AbsConfig, i: &Issued) -> bool {
    abs.tokens.put(&i.rec).is_ok()
}

fn new_family() -> String {
    random_part()[..16].to_string()
}

/// Revokes the oldest logins and legacy tokens of an account beyond the caps, and forgets old dead rows.
fn housekeeping(abs: &AbsConfig, user: &str) {
    let now = abs.now();
    let _ = abs.tokens.purge(now, now - KEEP_DEAD_MS);
    let mine = abs.tokens.list(Some(user));
    let mut families: Vec<&TokenRecord> = mine
        .iter()
        .filter(|t| t.kind == TokenKind::Refresh)
        .collect();
    // newest first
    if families.len() > MAX_FAMILIES {
        families.sort_by_key(|t| std::cmp::Reverse(t.created_ms));
        for old in &families[MAX_FAMILIES..] {
            let _ = abs.tokens.revoke_family(old.family());
        }
    }
    let mut legacy: Vec<&TokenRecord> = mine
        .iter()
        .filter(|t| t.kind == TokenKind::Legacy)
        .collect();
    if legacy.len() > MAX_LEGACY {
        legacy.sort_by_key(|t| std::cmp::Reverse(t.created_ms));
        for old in &legacy[MAX_LEGACY..] {
            let _ = abs.tokens.set_state(&old.id, TokenState::Revoked);
        }
    }
}

fn session_payload(
    abs: &AbsConfig,
    u: &AbsUser,
    access: &str,
    refresh: Option<&str>,
    token: &str,
) -> Response {
    let mut payload = user::login_payload(abs, u, token);
    if let Some(o) = payload["user"].as_object_mut() {
        if let Some(r) = refresh {
            o.insert("refreshToken".into(), json!(r));
        }
        o.insert("accessToken".into(), json!(access));
    }
    json_response(200, &payload)
}

fn string_field(v: &Value, key: &str, max: usize) -> Option<String> {
    let s = v.get(key)?.as_str()?;
    (s.len() <= max).then(|| s.to_string())
}

pub fn login(cfg: &ServerConfig, abs: &AbsConfig, req: &Request) -> Response {
    let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
        return bad_request();
    };
    let (Some(name), Some(pw)) = (
        string_field(&body, "username", MAX_NAME),
        string_field(&body, "password", MAX_PASSWORD),
    ) else {
        return bad_request();
    };
    let Some(u) = check_password(cfg, abs, &name, &pw) else {
        return Response::text(401, "Unauthorized").with_header(WHY, "bad-login");
    };
    let device = device_of(req);
    let family = new_family();
    let wants_tokens = req
        .header("x-return-tokens")
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"));
    let access = issue(abs, &u.name, TokenKind::Access, &family, &device);
    let refresh = issue(abs, &u.name, TokenKind::Refresh, &family, &device);
    if !put(abs, &access) || !put(abs, &refresh) {
        return Response::text(500, "Internal error");
    }
    // an app that cannot refresh gets a token without an end, if the owner allowed it for the account
    let legacy = if !wants_tokens && abs.legacy_accounts.contains(&u.name) {
        let l = issue(abs, &u.name, TokenKind::Legacy, &new_family(), &device);
        put(abs, &l).then_some(l)
    } else {
        None
    };
    housekeeping(abs, &u.name);
    // an app that asked for tokens knows `accessToken`, and `token` must differ from it (see `user::shown_token`); one that
    // did not ask only knows `token`, so that is the access token (or the permanent one it was allowed)
    let token = match (&legacy, wants_tokens) {
        (Some(l), _) => l.raw.as_str(),
        (None, true) => user::NO_PERMANENT_TOKEN,
        (None, false) => access.raw.as_str(),
    };
    session_payload(abs, &u, &access.raw, Some(&refresh.raw), token)
}

fn refresh_token_of(req: &Request) -> Option<String> {
    if let Some(h) = req.header("x-refresh-token") {
        return Some(h.trim().to_string()).filter(|t| !t.is_empty());
    }
    let v: Value = serde_json::from_slice(&req.body).ok()?;
    string_field(&v, "refreshToken", MAX_TOKEN).filter(|t| !t.is_empty())
}

fn invalid_refresh(why: &'static str) -> Response {
    json_response(401, &json!({"error": "Invalid refresh token"})).with_header(WHY, why)
}

pub fn refresh(cfg: &ServerConfig, abs: &AbsConfig, req: &Request) -> Response {
    let Some(raw) = refresh_token_of(req) else {
        return invalid_refresh("refresh-no-token");
    };
    if raw.len() > MAX_TOKEN {
        return invalid_refresh("refresh-unknown-token");
    }
    let _one_at_a_time = abs.rotate.lock().unwrap_or_else(|e| e.into_inner());
    let Some(rec) = abs.tokens.find(&hash_token(&raw)) else {
        return invalid_refresh("refresh-unknown-token");
    };
    if rec.kind != TokenKind::Refresh {
        return invalid_refresh("refresh-wrong-kind-of-token");
    }
    match rec.state {
        TokenState::Live => {}
        TokenState::Rotated => {
            // a repeat right after the exchange is a client that lost the answer: same answer again
            let now = abs.now();
            let mut grace = abs.grace.lock().unwrap_or_else(|e| e.into_inner());
            if abs.grace_ms > 0 {
                if let Some(body) = grace.recall(&rec.hash, now, abs.grace_ms) {
                    return Response::new(200, "application/json; charset=utf-8", body)
                        .with_header(WHY, "refresh-repeated-within-grace");
                }
            }
            // later (or after a restart): somebody has a copy, so the whole login ends
            let _ = abs.tokens.revoke_family(rec.family());
            return invalid_refresh("refresh-token-used-twice-login-ended");
        }
        TokenState::Revoked => return invalid_refresh("refresh-login-ended"),
    }
    if rec.expired(abs.now()) {
        return invalid_refresh("refresh-token-expired");
    }
    let Some(u) = find_user(cfg, abs, &rec.user) else {
        return invalid_refresh("refresh-no-such-account");
    };
    let access = issue(abs, &u.name, TokenKind::Access, rec.family(), &rec.device);
    let next = issue(abs, &u.name, TokenKind::Refresh, rec.family(), &rec.device);
    if !put(abs, &access)
        || !put(abs, &next)
        || abs.tokens.set_state(&rec.id, TokenState::Rotated).is_err()
    {
        return Response::text(500, "Internal error");
    }
    let resp = session_payload(
        abs,
        &u,
        &access.raw,
        Some(&next.raw),
        user::NO_PERMANENT_TOKEN,
    );
    if abs.grace_ms > 0 {
        let now = abs.now();
        abs.grace
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remember(rec.hash.clone(), now, abs.grace_ms, resp.body.clone());
    }
    resp
}

pub fn logout(cfg: &ServerConfig, abs: &AbsConfig, req: &Request) -> Response {
    if let Some(raw) = refresh_token_of(req) {
        if let Some(rec) = abs.tokens.find(&hash_token(&raw)) {
            if rec.kind == TokenKind::Refresh {
                let _ = abs.tokens.revoke_family(rec.family());
            }
        }
    }
    if let Ok(who) = authenticate(cfg, abs, req, false) {
        let _ = match who.token.kind {
            TokenKind::Legacy => abs
                .tokens
                .set_state(&who.token.id, TokenState::Revoked)
                .map(|_| 0),
            _ => abs.tokens.revoke_family(who.token.family()),
        };
    }
    json_response(200, &json!({"redirect_url": null}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_grace_memory_is_bounded_and_forgets() {
        let mut g = Grace::default();
        for i in 0..(GRACE_MAX + 50) {
            g.remember(format!("h{i}"), 1000, 60_000, vec![1]);
        }
        assert_eq!(g.len(), GRACE_MAX, "the oldest are dropped");
        assert!(g.recall("h0", 1001, 60_000).is_none());
        assert!(
            g.recall(&format!("h{}", GRACE_MAX + 49), 1001, 60_000)
                .is_some()
        );
        assert!(
            g.recall(&format!("h{}", GRACE_MAX + 49), 61_000, 60_000)
                .is_none()
        );
        assert!(g.is_empty(), "everything expired and was pruned");
        // a clock that went backwards does not keep an entry alive
        g.remember("x".into(), 5000, 60_000, vec![]);
        assert!(g.recall("x", 4000, 60_000).is_none());
    }

    #[test]
    fn a_token_hash_is_hex_sha256_and_tokens_differ() {
        assert_eq!(
            hash_token("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_ne!(random_part(), random_part());
        assert!(random_part().len() >= 43);
    }

    #[test]
    fn only_a_bearer_header_is_a_bearer() {
        let r = |v: &str| Request::new("GET", "/").with_header("authorization", v);
        assert_eq!(bearer(&r("Bearer abc")), Some("abc"));
        assert_eq!(bearer(&r("bearer  abc ")), Some("abc"));
        assert_eq!(bearer(&r("Basic abc")), None);
        assert_eq!(bearer(&r("Bearer ")), None);
        assert_eq!(bearer(&Request::new("GET", "/")), None);
    }

    #[test]
    fn the_device_name_is_short_and_clean() {
        let r = Request::new("POST", "/login").with_header("user-agent", "Voice/1.2\u{7}\n x");
        assert_eq!(device_of(&r), "Voice/1.2 x");
        assert_eq!(device_of(&Request::new("POST", "/login")), "app");
        let long = Request::new("POST", "/login").with_header("user-agent", &"a".repeat(500));
        assert_eq!(device_of(&long).len(), 80);
    }

    #[test]
    fn denied_answers_are_plain_and_only_an_expired_token_is_not_counted() {
        for d in [Denied::Missing, Denied::Invalid] {
            let r = d.response();
            assert_eq!((r.status, r.body_str().as_str()), (401, "Unauthorized"));
            assert!(r.header(NO_THROTTLE).is_none());
        }
        assert!(Denied::Expired.response().header(NO_THROTTLE).is_some());
    }

    #[test]
    fn the_secret_ids_are_used_for_the_user() {
        assert_eq!(crate::abs::ids::user_id(b"s", "ann").len(), 36);
    }
}

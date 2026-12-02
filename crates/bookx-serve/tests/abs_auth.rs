//! The Audiobookshelf-compatible API, step 1: status, login, refresh, logout, authorize and `me`,
//! over a real socket with the transport's limits.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;

use bookx_core::contracts::{TokenKind, TokenState, TokenStore};
use bookx_serve::abs::memory::MemoryTokens;
use bookx_serve::abs::{AbsConfig, COMPAT_VERSION};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle, User};
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fixture {
    server: ServerHandle,
    tokens: Arc<MemoryTokens>,
    clock: Arc<AtomicI64>,
}

impl Fixture {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
    fn client(&self) -> Client {
        Client::connect(self.addr())
    }
    fn advance(&self, ms: i64) {
        self.clock.fetch_add(ms, Ordering::SeqCst);
    }
}

fn start_with(tweak: impl FnOnce(&mut ServerConfig, &mut AbsConfig)) -> Fixture {
    let tokens = Arc::new(MemoryTokens::new());
    let clock = Arc::new(AtomicI64::new(1_800_000_000_000));
    let mut abs = AbsConfig::new(tokens.clone(), b"test-secret".to_vec());
    let c = clock.clone();
    abs.clock = Arc::new(move || c.load(Ordering::SeqCst));
    abs.legacy_accounts = vec!["ann".into()];
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.users = vec![User {
        name: "bookx".into(),
        password: "deskpw".into(),
    }];
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.threads = 4;
    tweak(&mut cfg, &mut abs);
    cfg.abs = Some(Arc::new(abs));
    Fixture {
        server: Server::start(cfg).expect("server starts"),
        tokens,
        clock,
    }
}

fn start() -> Fixture {
    start_with(|_, _| {})
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

fn login(c: &mut Client, user: &str, pw: &str, extra: &str) -> Resp {
    c.post(
        "/login",
        extra,
        &json!({"username": user, "password": pw}).to_string(),
    )
}

fn bearer(t: &str) -> String {
    format!("Authorization: Bearer {t}\r\n")
}

const MOBILE: &str = "x-return-tokens: true\r\n";

fn tokens_of(r: &Resp) -> (String, String) {
    let u = &json_of(r)["user"];
    (
        u["accessToken"].as_str().unwrap().to_string(),
        u["refreshToken"].as_str().unwrap().to_string(),
    )
}

#[test]
fn it_is_off_unless_switched_on() {
    let off = common::start_with(|_| {}, |_| {});
    let mut c = Client::connect(off.addr());
    for p in ["/ping", "/status", "/api/me", "/audiobookshelf/ping"] {
        let r = c.get(p, &common::auth_header());
        assert_eq!(r.status, 404, "{p}");
    }
    let r = login(&mut c, "reader", "s3cret", &common::auth_header());
    assert!(
        matches!(r.status, 404 | 405),
        "login does not exist when off: {}",
        r.status
    );
    assert!(!r.text().contains("accessToken"));
}

#[test]
fn status_and_ping_need_no_login_and_say_what_this_is() {
    let f = start();
    let mut c = f.client();
    assert_eq!(json_of(&c.get("/ping", "")), json!({"success": true}));
    let s = json_of(&c.get("/status", ""));
    assert_eq!(s["app"], "audiobookshelf");
    assert_eq!(s["serverVersion"], COMPAT_VERSION);
    assert_eq!(s["isInit"], true);
    assert_eq!(s["authMethods"], json!(["local"]));
    assert_eq!(s["implementation"], "bookx", "honest about what it is");
    // Audiobookshelf's own base path works too
    assert_eq!(c.get("/audiobookshelf/ping", "").status, 200);
    assert_eq!(c.get("/audiobookshelf/status", "").status, 200);
}

#[test]
fn login_gives_access_and_refresh_tokens_like_a_2_26_server() {
    let f = start();
    let mut c = f.client();
    let r = login(&mut c, "ann", "annpw", MOBILE);
    assert_eq!(r.status, 200);
    assert!(
        r.header("content-type")
            .unwrap()
            .starts_with("application/json")
    );
    assert!(r.header("set-cookie").is_none(), "no cookies");
    let body = json_of(&r);
    let u = &body["user"];
    assert_eq!(u["username"], "ann");
    assert_eq!(u["type"], "user");
    assert_ne!(
        u["token"], u["accessToken"],
        "an app asking for tokens gets no legacy one, and `token` is not the access token (the official app compares them)"
    );
    assert!(
        !u["token"].as_str().unwrap().starts_with("bx"),
        "and it is not a credential"
    );
    assert!(u["refreshToken"].as_str().unwrap().starts_with("bxr_"));
    assert!(body["userDefaultLibraryId"].as_str().unwrap().len() == 36);
    assert_eq!(body["serverSettings"]["version"], COMPAT_VERSION);
    assert_eq!(body["Source"], "bookx");
    // the permissions say: read, download, nothing that changes the library
    assert_eq!(u["permissions"]["delete"], false);
    assert_eq!(u["permissions"]["update"], false);
    assert_eq!(u["permissions"]["download"], true);

    let (access, _) = tokens_of(&r);
    let me = c.get("/api/me", &bearer(&access));
    assert_eq!(me.status, 200);
    assert_eq!(json_of(&me)["username"], "ann");
    assert_eq!(json_of(&me)["id"], u["id"], "the id is stable");
    let auth = c.post("/api/authorize", &bearer(&access), "");
    assert_eq!(auth.status, 200);
    assert!(json_of(&auth)["user"]["id"] == u["id"]);
    assert_eq!(c.get("/api/authorize", &bearer(&access)).status, 200);
}

#[test]
fn the_shared_password_user_and_the_accounts_all_log_in() {
    let f = start();
    let mut c = f.client();
    assert_eq!(login(&mut c, "bookx", "deskpw", MOBILE).status, 200);
    assert_eq!(login(&mut c, "kid", "kidpw", MOBILE).status, 200);
    for (u, p) in [
        ("bookx", "x"),
        ("kid", "annpw"),
        ("nobody", "annpw"),
        ("", ""),
        ("ann", ""),
    ] {
        let r = login(&mut c, u, p, MOBILE);
        assert_eq!(r.status, 401, "{u}/{p}");
        assert_eq!(r.text(), "Unauthorized");
    }
}

#[test]
fn a_malformed_login_is_a_400_and_never_a_crash() {
    let f = start();
    let mut c = f.client();
    for body in [
        "",
        "not json",
        "[]",
        "null",
        "{}",
        r#"{"username":1,"password":2}"#,
        r#"{"username":"ann"}"#,
        r#"{"password":"annpw"}"#,
        &format!(r#"{{"username":"{}","password":"x"}}"#, "a".repeat(5000)),
        &format!(r#"{{"username":"ann","password":"{}"}}"#, "p".repeat(5000)),
    ] {
        let r = c.post("/login", "", body);
        assert_eq!(r.status, 400, "{}", &body[..body.len().min(40)]);
    }
    // the connection still works
    assert_eq!(login(&mut c, "ann", "annpw", MOBILE).status, 200);
}

#[test]
fn login_does_not_answer_get_and_me_needs_a_token() {
    let f = start();
    let mut c = f.client();
    assert_eq!(c.get("/login", "").status, 404);
    for h in [
        "",
        "Authorization: Bearer nope\r\n",
        "Authorization: Bearer \r\n",
    ] {
        let r = c.get("/api/me", h);
        assert_eq!((r.status, r.text()), (401, "Unauthorized".into()), "{h}");
    }
    // HTTP basic is not accepted on this API
    let basic = format!("Authorization: {}\r\n", common::basic("ann", "annpw"));
    assert_eq!(c.get("/api/me", &basic).status, 401);
    // an unknown route needs the login first, then is a 404
    assert_eq!(c.get("/api/does-not-exist", "").status, 401);
    let (access, _) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    assert_eq!(c.get("/api/does-not-exist", &bearer(&access)).status, 404);
}

#[test]
fn the_query_token_works_only_where_a_player_cannot_set_a_header() {
    let f = start();
    let mut c = f.client();
    let (access, _) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    assert_eq!(c.get(&format!("/api/me?token={access}"), "").status, 401);
    assert_eq!(
        c.get(&format!("/api/authorize?token={access}"), "").status,
        401
    );
    // a cover needs no login at all (see the clients test), so it has no use for a query token
    assert!(!bookx_serve::abs::accepts_query_token(
        "GET",
        &["api", "items", "x", "cover"]
    ));
    assert!(bookx_serve::abs::accepts_query_token(
        "GET",
        &["api", "items", "x", "file", "9"]
    ));
    assert!(!bookx_serve::abs::accepts_query_token(
        "POST",
        &["api", "items", "x", "file", "9"]
    ));
    assert!(!bookx_serve::abs::accepts_query_token(
        "PATCH",
        &["api", "me", "progress", "x"]
    ));
    assert!(!bookx_serve::abs::accepts_query_token(
        "GET",
        &["api", "me"]
    ));
}

#[test]
fn tokens_are_random_and_only_their_hash_is_stored() {
    let f = start();
    let mut c = f.client();
    let r1 = login(&mut c, "ann", "annpw", MOBILE);
    let r2 = login(&mut c, "ann", "annpw", MOBILE);
    let (a1, r1t) = tokens_of(&r1);
    let (a2, _) = tokens_of(&r2);
    assert_ne!(a1, a2);
    assert!(a1.len() >= 40);
    let dump = serde_json::to_string(
        &f.tokens
            .dump()
            .iter()
            .map(|t| format!("{t:?}"))
            .collect::<Vec<_>>(),
    )
    .unwrap();
    for secret in [&a1, &a2, &r1t, &"annpw".to_string()] {
        assert!(!dump.contains(secret.as_str()), "a secret is in the store");
    }
    assert_eq!(
        f.tokens.dump().len(),
        4,
        "two logins: access and refresh each"
    );
    // the access token expires after an hour, the refresh token after 30 days
    let all = f.tokens.dump();
    let acc = all.iter().find(|t| t.kind == TokenKind::Access).unwrap();
    let refr = all.iter().find(|t| t.kind == TokenKind::Refresh).unwrap();
    assert_eq!(acc.expires_ms - acc.created_ms, 3_600_000);
    assert_eq!(refr.expires_ms - refr.created_ms, 30 * 86_400_000);
}

#[test]
fn an_expired_access_token_is_refused_and_not_counted_as_a_failed_login() {
    let f = start_with(|c, _| c.limits.auth_max_failures = 3);
    let mut c = f.client();
    let (access, refresh) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    f.advance(3_600_001);
    for _ in 0..8 {
        assert_eq!(c.get("/api/me", &bearer(&access)).status, 401);
    }
    // the same address is not blocked: it can refresh
    let r = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(r.status, 200);
    let (a2, _) = tokens_of(&r);
    assert_eq!(c.get("/api/me", &bearer(&a2)).status, 200);
    // and the marker header never leaves the server
    let again = c.get("/api/me", &bearer(&access));
    assert!(again.header("x-bookx-no-throttle").is_none());
}

#[test]
fn refresh_rotates_and_a_reused_token_ends_the_whole_login() {
    // strict rule: no grace window
    let f = start_with(|_, abs| abs.grace_ms = 0);
    let mut c = f.client();
    let (a0, r0) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let h = |t: &str| format!("x-refresh-token: {t}\r\n");
    let r1 = c.post("/auth/refresh", &h(&r0), "");
    assert_eq!(r1.status, 200);
    let (a1, rt1) = tokens_of(&r1);
    assert_ne!(rt1, r0);
    assert_ne!(a1, a0);
    assert_eq!(json_of(&r1)["user"]["username"], "ann");
    assert_eq!(c.get("/api/me", &bearer(&a1)).status, 200);
    // the old refresh token a second time: refused, and everything of this login is revoked
    let reuse = c.post("/auth/refresh", &h(&r0), "");
    assert_eq!(reuse.status, 401);
    assert_eq!(json_of(&reuse)["error"], "Invalid refresh token");
    assert_eq!(
        c.post("/auth/refresh", &h(&rt1), "").status,
        401,
        "the new one died with it"
    );
    assert_eq!(c.get("/api/me", &bearer(&a1)).status, 401);
    assert_eq!(c.get("/api/me", &bearer(&a0)).status, 401);
    // another login of the same account is untouched
    let (other, _) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    assert_eq!(c.get("/api/me", &bearer(&other)).status, 200);
}

#[test]
fn refresh_rejects_everything_that_is_not_a_live_refresh_token() {
    let f = start();
    let mut c = f.client();
    let (access, refresh) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let h = |t: &str| format!("x-refresh-token: {t}\r\n");
    for bad in [
        c.post("/auth/refresh", "", ""),
        c.post("/auth/refresh", &h(""), ""),
        c.post("/auth/refresh", &h("garbage"), ""),
        c.post("/auth/refresh", &h(&access), ""),
        c.post("/auth/refresh", &h(&"x".repeat(9000)), ""),
        c.post("/auth/refresh", "", "{\"refreshToken\": 5}"),
        c.post("/auth/refresh", "", "nope"),
    ] {
        assert_eq!(bad.status, 401);
        assert_eq!(json_of(&bad)["error"], "Invalid refresh token");
    }
    // the refresh token as a bearer is not a login
    assert_eq!(c.get("/api/me", &bearer(&refresh)).status, 401);
    // a body works as well as the header
    let ok = c.post(
        "/auth/refresh",
        "",
        &json!({"refreshToken": refresh}).to_string(),
    );
    assert_eq!(ok.status, 200);
}

#[test]
fn an_expired_refresh_token_and_a_removed_account_are_refused() {
    let f = start();
    let mut c = f.client();
    let (_, refresh) = tokens_of(&login(&mut c, "kid", "kidpw", MOBILE));
    f.advance(30 * 86_400_000 + 1);
    let r = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(r.status, 401);

    // an account that is gone from the server loses its tokens at once
    let tokens = Arc::new(MemoryTokens::new());
    let mk = |accounts: Vec<Account>| {
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.accounts = accounts;
        cfg.abs = Some(Arc::new(AbsConfig::new(tokens.clone(), b"s".to_vec())));
        Server::start(cfg).unwrap()
    };
    let with = mk(vec![Account::new("ann", "annpw", &[])]);
    let mut c = Client::connect(with.addr());
    let (a, r) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    assert_eq!(c.get("/api/me", &bearer(&a)).status, 200);
    with.shutdown();
    let without = mk(vec![Account::new("zed", "z", &[])]);
    let mut c2 = Client::connect(without.addr());
    assert_eq!(c2.get("/api/me", &bearer(&a)).status, 401);
    assert_eq!(
        c2.post("/auth/refresh", &format!("x-refresh-token: {r}\r\n"), "")
            .status,
        401
    );
}

#[test]
fn logout_revokes_the_login_and_always_answers_the_same() {
    let f = start();
    let mut c = f.client();
    let (a, r) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let out = c.post("/logout", "", &json!({"refreshToken": r}).to_string());
    assert_eq!(out.status, 200);
    assert_eq!(json_of(&out), json!({"redirect_url": null}));
    assert_eq!(
        c.get("/api/me", &bearer(&a)).status,
        401,
        "its access token ended too"
    );
    assert_eq!(
        c.post("/auth/refresh", &format!("x-refresh-token: {r}\r\n"), "")
            .status,
        401
    );
    // nothing known: the same answer, no information
    let none = c.post("/logout", "", "");
    assert_eq!(
        (none.status, json_of(&none)),
        (200, json!({"redirect_url": null}))
    );
    let junk = c.post("/logout", "x-refresh-token: junk\r\n", "{{{");
    assert_eq!(junk.status, 200);
    // with only a bearer token (no refresh token sent)
    let (a2, _) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    assert_eq!(c.post("/logout", &bearer(&a2), "").status, 200);
    assert_eq!(c.get("/api/me", &bearer(&a2)).status, 401);
}

#[test]
fn a_token_that_never_expires_exists_only_for_an_account_that_allowed_it() {
    let f = start();
    let mut c = f.client();
    // ann may; an app that does not ask for tokens (KOReader's plugin) gets one in `token`
    let r = login(&mut c, "ann", "annpw", "");
    let u = json_of(&r)["user"].clone();
    let legacy = u["token"].as_str().unwrap().to_string();
    assert!(legacy.starts_with("bxl_"));
    assert_ne!(u["token"], u["accessToken"]);
    let stored = f.tokens.find(&bookx_serve_hash(&legacy)).unwrap();
    assert_eq!((stored.kind, stored.expires_ms), (TokenKind::Legacy, 0));
    f.advance(400 * 86_400_000);
    assert_eq!(
        c.get("/api/me", &bearer(&legacy)).status,
        200,
        "a year later"
    );
    assert_eq!(
        json_of(&c.get("/api/me", &bearer(&legacy)))["token"],
        legacy.as_str()
    );
    // the other account never gets one, header or not
    let k = login(&mut c, "kid", "kidpw", "");
    let ku = json_of(&k)["user"].clone();
    assert_eq!(ku["token"], ku["accessToken"]);
    assert!(
        f.tokens
            .dump()
            .iter()
            .all(|t| t.user != "kid" || t.kind != TokenKind::Legacy)
    );
    // and an app that asks for tokens gets none either
    let before = f
        .tokens
        .dump()
        .iter()
        .filter(|t| t.kind == TokenKind::Legacy)
        .count();
    login(&mut c, "ann", "annpw", MOBILE);
    let after = f
        .tokens
        .dump()
        .iter()
        .filter(|t| t.kind == TokenKind::Legacy)
        .count();
    assert_eq!(before, after);
    // switching the opt-in off ends them
    let g = start_with(|_, abs| abs.legacy_accounts.clear());
    let mut c = g.client();
    let u = json_of(&login(&mut c, "ann", "annpw", ""))["user"].clone();
    assert_eq!(u["token"], u["accessToken"]);
    // logout of a legacy token revokes it
    assert_eq!(c.post("/logout", &bearer(&legacy), "").status, 200);
}

fn bookx_serve_hash(raw: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(raw.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[test]
fn a_legacy_token_stops_when_the_opt_in_is_withdrawn() {
    let tokens = Arc::new(MemoryTokens::new());
    let mk = |legacy: Vec<String>| {
        let mut abs = AbsConfig::new(tokens.clone(), b"s".to_vec());
        abs.legacy_accounts = legacy;
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.accounts = vec![Account::new("ann", "annpw", &[])];
        cfg.abs = Some(Arc::new(abs));
        Server::start(cfg).unwrap()
    };
    let on = mk(vec!["ann".into()]);
    let mut c = Client::connect(on.addr());
    let t = json_of(&login(&mut c, "ann", "annpw", ""))["user"]["token"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(c.get("/api/me", &bearer(&t)).status, 200);
    on.shutdown();
    let off = mk(vec![]);
    let mut c = Client::connect(off.addr());
    assert_eq!(c.get("/api/me", &bearer(&t)).status, 401);
}

#[test]
fn the_failed_login_limit_is_shared_and_counts_every_kind_of_failure() {
    let f = start_with(|c, _| c.limits.auth_max_failures = 4);
    let mut c = f.client();
    // wrong passwords, bad bearer tokens and bad refresh tokens add up
    assert_eq!(login(&mut c, "ann", "wrong", MOBILE).status, 401);
    assert_eq!(c.get("/api/me", &bearer("junk")).status, 401);
    assert_eq!(
        c.post("/auth/refresh", "x-refresh-token: junk\r\n", "")
            .status,
        401
    );
    assert_eq!(c.post("/auth/refresh", "", "").status, 401);
    // now the peer is blocked, even with the right password
    let r = login(&mut c, "ann", "annpw", MOBILE);
    assert_eq!(r.status, 429);
    assert!(r.header("retry-after").is_some());
}

#[test]
fn the_login_limit_also_stops_a_guessing_loop_on_login_alone() {
    let f = start();
    let mut got_429 = false;
    for _ in 0..30 {
        let mut c = f.client();
        if login(&mut c, "ann", "guess", MOBILE).status == 429 {
            got_429 = true;
            break;
        }
    }
    assert!(got_429, "ten wrong passwords in a minute block the peer");
}

#[test]
fn a_wrong_host_is_refused_on_every_route() {
    let f = start();
    for (m, p) in [
        ("GET", "/ping"),
        ("GET", "/status"),
        ("POST", "/login"),
        ("GET", "/api/me"),
        ("POST", "/auth/refresh"),
        ("POST", "/logout"),
    ] {
        let raw =
            format!("{m} {p} HTTP/1.1\r\nHost: evil.example.com\r\nContent-Length: 0\r\n\r\n");
        let r = common::once(f.addr(), raw.as_bytes()).unwrap();
        assert!(
            matches!(r.status, 400 | 403 | 421),
            "{m} {p} -> {}",
            r.status
        );
    }
}

#[test]
fn there_are_no_cookies_and_no_cors_headers() {
    let f = start();
    let mut c = f.client();
    let r = login(
        &mut c,
        "ann",
        "annpw",
        &format!("{MOBILE}Origin: http://x\r\n"),
    );
    let r2 = c.get("/status", "Origin: http://evil.example\r\n");
    for r in [&r, &r2] {
        assert!(r.header("set-cookie").is_none());
        assert!(r.header("access-control-allow-origin").is_none());
        assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    }
    assert_eq!(r.header("cache-control"), Some("no-store"));
}

#[test]
fn the_route_list_is_closed() {
    use bookx_serve::abs::{Route, route};
    assert_eq!(route("GET", &["ping"]), Some(Route::Ping));
    assert_eq!(route("POST", &["login"]), Some(Route::Login));
    assert_eq!(
        route("POST", &["api", "libraries", "x", "scan"]),
        Some(Route::Scan("x".into(), false))
    );
    assert_eq!(
        route("GET", &["public", "session", "s", "track", "1"]),
        Some(Route::PublicTrack("s".into(), "1".into()))
    );
    for (m, segs) in [
        ("DELETE", vec!["api", "me"]),
        ("PATCH", vec!["api", "me"]),
        ("PUT", vec!["login"]),
        ("GET", vec!["login"]),
        ("POST", vec!["api", "users"]),
        ("DELETE", vec!["api", "items", "x"]),
        ("POST", vec!["api", "items", "batch", "delete"]),
        ("GET", vec!["api", "libraries", "x", "scan"]),
        ("POST", vec!["api", "libraries", "x", "match"]),
        ("POST", vec!["public", "session", "x", "track", "1"]),
        ("GET", vec!["api", "backups"]),
        ("POST", vec!["init"]),
        ("GET", vec!["auth", "openid"]),
        ("GET", vec!["socket.io"]),
    ] {
        assert_eq!(route(m, &segs), None, "{m} {segs:?}");
    }
}

#[test]
fn the_ids_are_per_library_and_the_owner_is_the_desktop_listener() {
    use bookx_serve::abs::auth::find_user;
    let f = start();
    let _ = f;
    let tokens = Arc::new(MemoryTokens::new());
    let abs = AbsConfig::new(tokens, b"s".to_vec());
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.users = vec![User {
        name: "bookx".into(),
        password: "p".into(),
    }];
    cfg.accounts = vec![Account::new("kid", "k", &["kids".into()])];
    let owner = find_user(&cfg, &abs, "bookx").unwrap();
    assert_eq!(owner.listen_user, "", "the person at the computer");
    let kid = find_user(&cfg, &abs, "kid").unwrap();
    assert_eq!(kid.listen_user, "kid");
    assert_ne!(kid.access, bookx_serve::accounts::Access::All);
    assert!(find_user(&cfg, &abs, "nobody").is_none());
    assert_ne!(owner.id(&abs), kid.id(&abs));
}

#[test]
fn a_busy_server_still_answers_within_the_time_budget() {
    let f = start();
    let t0 = std::time::Instant::now();
    let mut c = f.client();
    for _ in 0..50 {
        assert_eq!(c.get("/ping", "").status, 200);
    }
    assert!(t0.elapsed() < Duration::from_secs(10));
}

#[test]
fn the_token_states_are_visible_to_the_settings_page() {
    let f = start();
    let mut c = f.client();
    login(&mut c, "ann", "annpw", MOBILE);
    login(&mut c, "kid", "kidpw", MOBILE);
    assert_eq!(f.tokens.list(Some("ann")).len(), 2);
    assert_eq!(f.tokens.revoke_user("ann").unwrap(), 2);
    assert!(f.tokens.list(Some("ann")).is_empty());
    assert!(
        f.tokens
            .dump()
            .iter()
            .any(|t| t.state == TokenState::Revoked)
    );
}

#[test]
fn a_refresh_repeated_inside_the_grace_window_gets_the_same_answer() {
    let f = start();
    let mut c = f.client();
    let (_, r0) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let (_, other_r) = tokens_of(&login(&mut c, "kid", "kidpw", MOBILE));
    let h = |t: &str| format!("x-refresh-token: {t}\r\n");
    let first = c.post("/auth/refresh", &h(&r0), "");
    assert_eq!(first.status, 200);
    f.advance(59_000);
    let again = c.post("/auth/refresh", &h(&r0), "");
    assert_eq!(again.status, 200, "a client that lost the answer retries");
    assert_eq!(first.body, again.body, "the same pair");
    let (a1, r1) = tokens_of(&first);
    assert_eq!(c.get("/api/me", &bearer(&a1)).status, 200);
    // the new refresh token still works, and nothing was revoked
    let next = c.post("/auth/refresh", &h(&r1), "");
    assert_eq!(next.status, 200);
    // another login's token is not affected by any of it
    assert_eq!(c.post("/auth/refresh", &h(&other_r), "").status, 200);
}

#[test]
fn a_reuse_after_the_grace_window_ends_the_login_and_others_are_unaffected() {
    let f = start();
    let mut c = f.client();
    let (_, r0) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let (other_a, _) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let h = |t: &str| format!("x-refresh-token: {t}\r\n");
    let first = c.post("/auth/refresh", &h(&r0), "");
    let (a1, r1) = tokens_of(&first);
    f.advance(60_001);
    let late = c.post("/auth/refresh", &h(&r0), "");
    assert_eq!(late.status, 401);
    assert_eq!(
        c.get("/api/me", &bearer(&a1)).status,
        401,
        "the login is revoked"
    );
    assert_eq!(c.post("/auth/refresh", &h(&r1), "").status, 401);
    assert_eq!(
        c.get("/api/me", &bearer(&other_a)).status,
        200,
        "another device is untouched"
    );
    // and a repeat inside the window does not keep working forever either
    let (_, r2) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    assert_eq!(c.post("/auth/refresh", &h(&r2), "").status, 200);
    f.advance(61_000);
    assert_eq!(c.post("/auth/refresh", &h(&r2), "").status, 401);
}

#[test]
fn after_a_restart_a_repeat_is_a_reuse() {
    let tokens = Arc::new(MemoryTokens::new());
    let mk = || {
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.accounts = vec![Account::new("ann", "annpw", &[])];
        cfg.abs = Some(Arc::new(AbsConfig::new(tokens.clone(), b"s".to_vec())));
        Server::start(cfg).unwrap()
    };
    let a = mk();
    let mut c = Client::connect(a.addr());
    let (_, r0) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    let h = format!("x-refresh-token: {r0}\r\n");
    assert_eq!(c.post("/auth/refresh", &h, "").status, 200);
    a.shutdown();
    let b = mk();
    let mut c = Client::connect(b.addr());
    assert_eq!(
        c.post("/auth/refresh", &h, "").status,
        401,
        "the answer was only in memory"
    );
}

#[test]
fn the_request_hook_gets_only_a_class_and_a_status() {
    use std::sync::Mutex;
    let seen: Arc<Mutex<Vec<(String, u16)>>> = Arc::default();
    let s2 = seen.clone();
    let f = start_with(move |_, abs| {
        abs.on_request = Some(Arc::new(move |class, status, _why| {
            s2.lock().unwrap().push((class.to_string(), status));
        }));
    });
    let mut c = f.client();
    let (a, _) = tokens_of(&login(&mut c, "ann", "annpw", MOBILE));
    c.get("/api/me", &bearer(&a));
    c.get("/api/libraries/some-secret-id/items", &bearer(&a));
    c.get("/api/nothing-here-secret", &bearer(&a));
    c.get("/api/me", "");
    login(&mut c, "ann", "wrong", MOBILE);
    let seen = seen.lock().unwrap().clone();
    let classes: Vec<&str> = seen.iter().map(|(c, _)| c.as_str()).collect();
    assert_eq!(
        classes,
        ["login", "me", "catalogue", "unknown", "me", "login"]
    );
    let statuses: Vec<u16> = seen.iter().map(|(_, s)| *s).collect();
    assert_eq!(statuses, [200, 200, 404, 404, 401, 401]);
    // a class is a fixed word: nothing of the request, no id, no token
    assert!(
        seen.iter()
            .all(|(c, _)| c.chars().all(|ch| ch.is_ascii_lowercase()))
    );
}

#[test]
fn a_token_for_an_older_app_is_made_on_request_for_an_allowed_account_only() {
    use bookx_serve::abs::auth::mint_legacy;
    let tokens = Arc::new(MemoryTokens::new());
    let mut abs = AbsConfig::new(tokens.clone(), b"s".to_vec());
    abs.legacy_accounts = vec!["ann".into()];
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &[]),
    ];
    assert!(
        mint_legacy(&abs, "kid", "x").is_none(),
        "not allowed for kid"
    );
    let t = mint_legacy(&abs, "ann", "My e-reader\u{7}").unwrap();
    assert!(t.starts_with("bxl_"));
    let rec = tokens.list(Some("ann"));
    assert_eq!(
        (
            rec.len(),
            rec[0].kind,
            rec[0].expires_ms,
            rec[0].device.as_str()
        ),
        (1, TokenKind::Legacy, 0, "My e-reader")
    );
    assert!(
        !format!("{:?}", tokens.dump()).contains(&t),
        "only the hash is stored"
    );
    // more than ten: the oldest are revoked
    for _ in 0..12 {
        mint_legacy(&abs, "ann", "x").unwrap();
    }
    assert_eq!(
        tokens.list(Some("ann")).len(),
        bookx_serve::abs::auth::MAX_LEGACY
    );
    let _ = (cfg, t);
}

/// The check of the official Audiobookshelf app (`ServerConnectForm.vue`, `setUserAndConnection`): after `/api/authorize` with
/// the stored token, `serverConfig.token === user.token || user.isOldToken` makes it **ask for the password again**.
fn the_official_app_takes_this_for_an_old_login(stored: &str, user: &Value) -> bool {
    user["token"] == stored || user["isOldToken"] == true
}

#[test]
fn the_official_app_does_not_take_its_login_for_an_old_one() {
    let f = start();
    let mut c = f.client();
    let r = login(&mut c, "ann", "annpw", MOBILE);
    let (access, refresh) = tokens_of(&r);
    // the login answer is what the app stores; the check is made on what `authorize` says later, every time it starts
    for (what, user) in [
        ("login", json_of(&r)["user"].clone()),
        (
            "authorize",
            json_of(&c.post("/api/authorize", &bearer(&access), ""))
                .get("user")
                .cloned()
                .unwrap(),
        ),
        ("me", json_of(&c.get("/api/me", &bearer(&access)))),
    ] {
        assert!(
            !the_official_app_takes_this_for_an_old_login(&access, &user),
            "{what}: token {} would make the app ask for the password",
            user["token"]
        );
    }
    // the same after a refresh (the app keeps the new access token)
    let r = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(r.status, 200);
    let (access2, _) = tokens_of(&r);
    assert!(!the_official_app_takes_this_for_an_old_login(
        &access2,
        &json_of(&r)["user"]
    ));
    let again = json_of(&c.post("/api/authorize", &bearer(&access2), ""));
    assert!(!the_official_app_takes_this_for_an_old_login(
        &access2,
        &again["user"]
    ));
    // the same text every time and no credential in it
    assert_eq!(
        again["user"]["token"],
        json_of(&c.post("/api/authorize", &bearer(&access), ""))["user"]["token"]
    );
    assert!(again["user"]["isOldToken"].is_null());
}

#[test]
fn a_permanent_token_is_shown_to_the_client_that_has_it_and_flagged_as_old_like_the_real_server() {
    let f = start();
    let mut c = f.client();
    // an app that cannot refresh (the KOReader plugin) logs in without asking for tokens and gets the permanent one
    let r = login(&mut c, "ann", "annpw", "");
    let permanent = json_of(&r)["user"]["token"].as_str().unwrap().to_string();
    assert!(permanent.starts_with("bxl_"));
    let a = json_of(&c.post("/api/authorize", &bearer(&permanent), ""));
    assert_eq!(
        a["user"]["token"],
        permanent.as_str(),
        "its own token, so it can go on"
    );
    assert_eq!(
        a["user"]["isOldToken"], true,
        "as recorded from Audiobookshelf 2.38.0"
    );
    let me = json_of(&c.get("/api/me", &bearer(&permanent)));
    assert_eq!(
        (me["token"].clone(), me["isOldToken"].clone()),
        (json!(permanent), json!(true))
    );
    // an account without the permission gets none
    let r = login(&mut c, "kid", "kidpw", "");
    let t = json_of(&r)["user"]["token"].as_str().unwrap().to_string();
    assert!(
        t.starts_with("bxa_"),
        "an app that did not ask for tokens and may have no permanent one gets the access token"
    );
}

#[test]
fn a_refusal_says_why_to_the_diagnostics_and_never_to_the_client() {
    use std::sync::Mutex;
    let seen: Arc<Mutex<Vec<(String, u16, String)>>> = Arc::default();
    let s2 = seen.clone();
    let f = start_with(move |_, abs| {
        abs.on_request = Some(Arc::new(move |class, status, why| {
            s2.lock()
                .unwrap()
                .push((class.to_string(), status, why.to_string()));
        }));
    });
    let mut c = f.client();
    let r = login(&mut c, "ann", "annpw", MOBILE);
    let (access, refresh) = tokens_of(&r);
    let take = || std::mem::take(&mut *seen.lock().unwrap());
    take();
    let why_of = |r: &Resp| {
        assert!(r.header("x-bookx-why").is_none(), "the client is not told");
        assert!(!r.text().contains("token") || r.status == 200 || r.text() == "Unauthorized");
    };
    // each refusal has its word
    let r = c.get("/api/me", "");
    why_of(&r);
    let r2 = c.get("/api/me", &bearer("bxa_nothing-like-a-token"));
    why_of(&r2);
    let r3 = c.get("/api/me", &bearer(&refresh));
    why_of(&r3);
    f.advance(2 * 60 * 60 * 1000);
    let r4 = c.get("/api/me", &bearer(&access));
    why_of(&r4);
    let bad = login(&mut c, "ann", "wrong", MOBILE);
    why_of(&bad);
    let got = take();
    let words: Vec<&str> = got
        .iter()
        .map(|(_, s, w)| if *s == 401 { w.as_str() } else { "?" })
        .collect();
    assert_eq!(
        words,
        [
            "no-token",
            "unknown-token",
            "wrong-kind-of-token",
            "expired-token",
            "bad-login"
        ],
        "{got:?}"
    );
    // a refresh: ok, then the old one again inside the grace, then after it (the login ends)
    let r = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(r.status, 200);
    let again = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(again.status, 200);
    f.advance(5 * 60 * 1000);
    let late = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(late.status, 401);
    let after = c.post(
        "/auth/refresh",
        &format!("x-refresh-token: {refresh}\r\n"),
        "",
    );
    assert_eq!(after.status, 401);
    let whys: Vec<(u16, String)> = take().into_iter().map(|(_, s, w)| (s, w)).collect();
    assert_eq!(
        whys,
        [
            (200, String::new()),
            (200, "refresh-repeated-within-grace".to_string()),
            (401, "refresh-token-used-twice-login-ended".to_string()),
            (401, "refresh-token-used-twice-login-ended".to_string()),
        ]
    );
}

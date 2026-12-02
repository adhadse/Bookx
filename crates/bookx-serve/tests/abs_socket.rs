//! Socket.IO of the Audiobookshelf-compatible server over a real WebSocket: the handshake as recorded from
//! Audiobookshelf 2.38.0 (`docs/audiobookshelf-captures/socketio.md`), the pushed events, and the limits.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio;
use common::wsclient::{In, Ws};
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fx {
    server: ServerHandle,
}

impl Fx {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
}

fn start_with(tweak: impl FnOnce(&mut AbsConfig, &mut ServerConfig)) -> Fx {
    let dir = audio::tmp();
    let cat = audio::catalogue(
        &dir,
        vec![
            audio::item(1, "Alpha", &["A"], &["Audiobook", "Kids"], 3),
            audio::item(2, "Beta", &["B"], &["Audiobook"], 2),
        ],
    );
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"sock".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(Arc::new(MemoryListen::new()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.limits.auth_max_failures = 0;
    tweak(&mut abs, &mut cfg);
    cfg.abs = Some(Arc::new(abs));
    Fx {
        server: Server::start(cfg).unwrap(),
    }
}

fn start() -> Fx {
    start_with(|_, _| {})
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

fn token(addr: SocketAddr, user: &str, pw: &str) -> String {
    let mut c = Client::connect(addr);
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        &json!({"username": user, "password": pw}).to_string(),
    );
    json_of(&r)["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string()
}

fn item_id(addr: SocketAddr, tok: &str, title: &str) -> String {
    let mut c = Client::connect(addr);
    let h = format!("Authorization: Bearer {tok}\r\n");
    let lib = json_of(&c.get("/api/libraries", &h))["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let l = json_of(&c.get(&format!("/api/libraries/{lib}/items?minified=1"), &h));
    l["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["media"]["metadata"]["title"] == title)
        .map(|i| i["id"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

fn http(addr: SocketAddr, method: &str, tok: &str, path: &str, body: &str) -> Resp {
    let mut c = Client::connect(addr);
    c.send(
        format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {tok}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
    .unwrap();
    c.read_response(false).unwrap()
}

fn event(t: &str) -> (String, Value) {
    assert!(t.starts_with("42"), "{t}");
    let v: Value = serde_json::from_str(&t[2..]).unwrap();
    (
        v[0].as_str().unwrap().to_string(),
        v.get(1).cloned().unwrap_or(Value::Null),
    )
}

#[test]
fn the_handshake_is_the_one_audiobookshelf_does() {
    let f = start();
    let tok = token(f.addr(), "ann", "annpw");
    let mut w = Ws::open(f.addr());
    assert_eq!(w.status(), 101, "{}", w.head);
    let lower = w.head.to_lowercase();
    assert!(
        lower.contains("upgrade: websocket")
            && lower.contains("sec-websocket-accept: s3pplmbitxaq9kygzzhzrbk+xoo="),
        "{}",
        w.head
    );
    let open = w.text();
    assert!(open.starts_with("0{"));
    let o: Value = serde_json::from_str(&open[1..]).unwrap();
    assert_eq!(
        (
            o["pingInterval"].as_u64(),
            o["pingTimeout"].as_u64(),
            o["maxPayload"].as_u64()
        ),
        (Some(25_000), Some(20_000), Some(1_048_576))
    );
    assert_eq!(o["upgrades"], json!([]));
    assert!(o["sid"].as_str().unwrap().len() >= 10);
    w.send("40");
    let c = w.text();
    assert!(c.starts_with("40{\"sid\":\""), "{c}");
    w.send(&format!("42{}", json!(["auth", tok])));
    let (name, init) = event(&w.text());
    assert_eq!(name, "init");
    assert_eq!(init["username"], "ann");
    assert_eq!(init["userId"].as_str().unwrap().len(), 36);
    assert!(init.get("usersOnline").is_none(), "nobody is an admin here");
}

#[test]
fn a_wrong_token_is_told_so_and_the_socket_stays_for_another_try() {
    let f = start();
    let tok = token(f.addr(), "ann", "annpw");
    let mut w = Ws::open(f.addr());
    w.text();
    w.send("40");
    w.text();
    for bad in [
        json!(["auth", "bad-token"]),
        json!(["auth", 5]),
        json!(["auth"]),
        json!(["auth", tok.clone() + "x"]),
    ] {
        w.send(&format!("42{bad}"));
        assert_eq!(
            w.text(),
            r#"42["auth_failed",{"message":"Invalid token"}]"#,
            "{bad}"
        );
    }
    w.send(&format!("42{}", json!(["auth", tok])));
    assert_eq!(event(&w.text()).0, "init");
    // the refresh token is not an access token
    let mut c = Client::connect(f.addr());
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        r#"{"username":"ann","password":"annpw"}"#,
    );
    let refresh = json_of(&r)["user"]["refreshToken"]
        .as_str()
        .unwrap()
        .to_string();
    let mut w2 = Ws::open(f.addr());
    w2.text();
    w2.send("40");
    w2.text();
    w2.send(&format!("42{}", json!(["auth", refresh])));
    assert!(w2.text().contains("auth_failed"));
}

#[test]
fn the_other_namespaces_acks_and_unknown_events_are_handled() {
    let f = start();
    let tok = token(f.addr(), "ann", "annpw");
    let mut w = Ws::open(f.addr());
    w.text();
    w.send("40/admin,");
    assert_eq!(w.text(), r#"44/admin,{"message":"Invalid namespace"}"#);
    w.send("40");
    w.text();
    w.send(r#"42["cancel_scan","x"]"#);
    w.send(&format!("427{}", json!(["auth", tok])));
    let first = w.text();
    let second = w.text();
    let got = [first, second];
    assert!(got.iter().any(|t| t == "437[]"), "{got:?}");
    assert!(got.iter().any(|t| t.starts_with(r#"42["init""#)), "{got:?}");
    // engine.io ping from the client is answered
    w.send("2");
    assert_eq!(w.text(), "3");
}

#[test]
fn a_change_of_progress_reaches_the_open_sockets_of_that_account_only() {
    let f = start();
    let (ann, kid) = (
        token(f.addr(), "ann", "annpw"),
        token(f.addr(), "kid", "kidpw"),
    );
    let alpha = item_id(f.addr(), &ann, "Alpha");
    let (mut a1, _) = Ws::login(f.addr(), &ann);
    let (mut a2, _) = Ws::login(f.addr(), &ann);
    let (mut k, _) = Ws::login(f.addr(), &kid);
    // PATCH progress: user_updated with the user object, token of the socket, and the progress inside
    let r = http(
        f.addr(),
        "PATCH",
        &ann,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":42.5}"#,
    );
    assert_eq!(r.status, 200);
    for w in [&mut a1, &mut a2] {
        let (name, u) = event(&w.text());
        assert_eq!(name, "user_updated");
        assert_eq!(u["username"], "ann");
        assert_ne!(
            u["token"],
            ann.as_str(),
            "not the access token: apps compare them"
        );
        assert!(
            u["token"]
                .as_str()
                .is_some_and(|t| !t.is_empty() && !t.starts_with("bx")),
            "and no credential"
        );
        assert_eq!(u["mediaProgress"][0]["currentTime"], 42.5);
    }
    assert_eq!(
        k.recv(Duration::from_millis(400)),
        In::Timeout,
        "another account hears nothing"
    );
    // a bookmark, and its removal
    http(
        f.addr(),
        "POST",
        &ann,
        &format!("/api/me/item/{alpha}/bookmark"),
        r#"{"time":5,"title":"b"}"#,
    );
    assert_eq!(event(&a1.text()).0, "user_updated");
    http(
        f.addr(),
        "DELETE",
        &ann,
        &format!("/api/me/item/{alpha}/bookmark/5"),
        "",
    );
    assert_eq!(event(&a1.text()).0, "user_updated");
    a2.text();
    a2.text();
    // a local session that moves the place: user_item_progress_updated
    let body = json!({"id": "ls1", "libraryItemId": alpha, "currentTime": 60.0, "duration": 300.0, "updatedAt": 4_000_000_000_000i64, "startedAt": 3_999_999_000_000i64, "timeListening": 5, "deviceInfo": {"deviceId": "d9"}});
    http(
        f.addr(),
        "POST",
        &ann,
        "/api/session/local",
        &body.to_string(),
    );
    let (name, p) = event(&a1.text());
    assert_eq!(name, "user_item_progress_updated");
    assert_eq!(p["sessionId"], "ls1");
    assert_eq!(p["data"]["currentTime"], 60.0);
    assert_eq!(p["data"]["libraryItemId"], alpha.as_str());
    assert!(p["id"].is_string() && p["deviceDescription"].is_string());
    assert_eq!(k.recv(Duration::from_millis(300)), In::Timeout);
}

#[test]
fn a_session_sync_and_close_are_pushed_to_the_listener() {
    let f = start();
    let ann = token(f.addr(), "ann", "annpw");
    let alpha = item_id(f.addr(), &ann, "Alpha");
    let (mut w, _) = Ws::login(f.addr(), &ann);
    let s = json_of(&http(
        f.addr(),
        "POST",
        &ann,
        &format!("/api/items/{alpha}/play"),
        r#"{"deviceInfo":{"deviceId":"d","clientName":"Voice","model":"Pixel","manufacturer":"Google"}}"#,
    ));
    let sid = s["id"].as_str().unwrap().to_string();
    http(
        f.addr(),
        "POST",
        &ann,
        &format!("/api/session/{sid}/sync"),
        r#"{"currentTime":12,"timeListened":12}"#,
    );
    let (name, p) = event(&w.text());
    assert_eq!(name, "user_item_progress_updated");
    assert_eq!(
        (p["sessionId"].as_str(), p["deviceDescription"].as_str()),
        (Some(sid.as_str()), Some("Google Pixel / Voice"))
    );
    assert_eq!(p["data"]["currentTime"], 12.0);
    http(
        f.addr(),
        "POST",
        &ann,
        &format!("/api/session/{sid}/close"),
        "{}",
    );
    let t = w.text();
    assert_eq!(t, format!(r#"42["user_session_closed","{sid}"]"#));
}

#[test]
fn an_account_may_hold_four_sockets_and_gets_a_place_back_when_one_ends() {
    let f = start();
    let ann = token(f.addr(), "ann", "annpw");
    let mut held: Vec<Ws> = (0..4).map(|_| Ws::login(f.addr(), &ann).0).collect();
    let (w5, init5) = Ws::login(f.addr(), &ann);
    assert_eq!(
        init5,
        r#"42["auth_failed",{"message":"Too many connections"}]"#
    );
    drop(w5);
    // another account is not held up
    let kid = token(f.addr(), "kid", "kidpw");
    assert_eq!(event(&Ws::login(f.addr(), &kid).1).0, "init");
    held.pop();
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        event(&Ws::login(f.addr(), &ann).1).0,
        "init",
        "a place came back"
    );
}

#[test]
fn a_socket_that_does_not_authenticate_in_time_is_closed() {
    let f = start_with(|a, _| a.socket.auth_timeout = Duration::from_millis(400));
    let mut w = Ws::open(f.addr());
    w.text();
    w.send("40");
    w.text();
    match w.recv(Duration::from_secs(3)) {
        In::Close(code, _) => assert_eq!(code, 1008),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_server_pings_and_a_silent_client_is_dropped() {
    let f = start_with(|a, _| {
        a.socket.ping_interval = Duration::from_millis(300);
        a.socket.ping_timeout = Duration::from_millis(400);
    });
    let tok = token(f.addr(), "ann", "annpw");
    let (mut w, _) = Ws::login(f.addr(), &tok);
    assert_eq!(w.text(), "2", "the server pings");
    w.send("3");
    assert_eq!(w.text(), "2", "and again");
    // no answer to this one: more pings may still arrive, then the socket is closed for the timeout
    loop {
        match w.recv(Duration::from_secs(3)) {
            In::Text(t) if t == "2" => continue,
            In::Close(code, _) => {
                assert_eq!(code, 1001);
                break;
            }
            other => panic!("{other:?}"),
        }
    }
}

#[test]
fn what_a_client_may_not_send_closes_the_socket_with_the_right_code() {
    let f = start();
    // a frame that is not masked
    let mut w = Ws::open(f.addr());
    w.text();
    w.send_raw(&[0x81, 0x02, b'4', b'0']);
    assert!(matches!(w.recv(Duration::from_secs(3)), In::Close(1002, _)));
    // text that is not UTF-8
    let mut w = Ws::open(f.addr());
    w.text();
    w.send_raw(&bookx_serve::ws::client_frame(
        1,
        true,
        &[0xFF, 0xFE],
        [1, 2, 3, 4],
    ));
    assert!(matches!(w.recv(Duration::from_secs(3)), In::Close(1007, _)));
    // a binary message
    let mut w = Ws::open(f.addr());
    w.text();
    w.send_raw(&bookx_serve::ws::client_frame(2, true, b"x", [1, 2, 3, 4]));
    assert!(matches!(w.recv(Duration::from_secs(3)), In::Close(1003, _)));
    // a message over the cap: announced, never sent
    let mut w = Ws::open(f.addr());
    w.text();
    let mut big = vec![0x81, 0x80 | 127];
    big.extend_from_slice(&(2u64 * 1024 * 1024).to_be_bytes());
    big.extend_from_slice(&[0, 0, 0, 0]);
    w.send_raw(&big);
    assert!(matches!(w.recv(Duration::from_secs(3)), In::Close(1009, _)));
    // a flood
    let mut w = Ws::open(f.addr());
    w.text();
    for _ in 0..260 {
        w.send("2");
    }
    let mut closed = false;
    for _ in 0..300 {
        match w.recv(Duration::from_secs(2)) {
            In::Close(1008, _) | In::End => {
                closed = true;
                break;
            }
            In::Timeout => break,
            _ => {}
        }
    }
    assert!(closed, "more than 200 messages in 10 s end the socket");
    // a close from the client is answered
    let mut w = Ws::open(f.addr());
    w.text();
    w.send_raw(&bookx_serve::ws::client_frame(
        8,
        true,
        &1000u16.to_be_bytes(),
        [9, 9, 9, 9],
    ));
    assert!(matches!(w.recv(Duration::from_secs(3)), In::Close(1000, _)));
}

#[test]
fn only_the_websocket_transport_at_the_right_path_with_a_known_host_is_accepted() {
    let f = start();
    let w = Ws::open_with(f.addr(), "/socket.io/?EIO=3&transport=websocket", "");
    assert_eq!(w.status(), 400);
    let w = Ws::open_with(f.addr(), "/socket.io/?EIO=4&transport=polling", "");
    assert_eq!(w.status(), 400);
    let w = Ws::open_with(f.addr(), "/socket.io/", "");
    assert_eq!(w.status(), 400);
    let w = Ws::open_with(f.addr(), "/other?EIO=4&transport=websocket", "");
    assert_eq!(w.status(), 404);
    let w = Ws::open_with(f.addr(), "/api/me", "");
    assert_eq!(w.status(), 404);
    // a missing or wrong key
    let mut s = std::net::TcpStream::connect(f.addr()).unwrap();
    use std::io::{Read, Write};
    s.write_all(b"GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: x\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    let mut buf = [0u8; 200];
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    let n = s.read(&mut buf).unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 400"));
    // a host the server does not know, and a page of another origin
    let w = Ws::open_with(f.addr(), "/socket.io/?EIO=4&transport=websocket", "");
    assert_eq!(w.status(), 101);
    let mut s = std::net::TcpStream::connect(f.addr()).unwrap();
    s.write_all(b"GET /socket.io/?EIO=4&transport=websocket HTTP/1.1\r\nHost: evil.example.com\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nSec-WebSocket-Version: 13\r\n\r\n").unwrap();
    let n = s.read(&mut buf).unwrap();
    assert!(
        String::from_utf8_lossy(&buf[..n]).starts_with("HTTP/1.1 403"),
        "{}",
        String::from_utf8_lossy(&buf[..n])
    );
    let w = Ws::open_with(
        f.addr(),
        "/socket.io/?EIO=4&transport=websocket",
        "Origin: http://evil.example.com\r\n",
    );
    assert_eq!(
        w.status(),
        403,
        "a page of another site cannot open the socket"
    );
}

#[test]
fn the_socket_is_not_there_when_the_api_is_off_and_ends_when_the_server_stops() {
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![Account::new("ann", "annpw", &[])];
    let off = Server::start(cfg).unwrap();
    let w = Ws::open(off.addr());
    assert_ne!(w.status(), 101);
    let f = start();
    let tok = token(f.addr(), "ann", "annpw");
    let (mut w, _) = Ws::login(f.addr(), &tok);
    let t0 = std::time::Instant::now();
    f.server.shutdown();
    assert!(
        t0.elapsed() < Duration::from_secs(10),
        "shutdown does not wait for sockets"
    );
    assert!(matches!(
        w.recv(Duration::from_secs(3)),
        In::Close(1001, _) | In::End
    ));
}

#[test]
fn too_many_sockets_that_never_authenticate_are_refused() {
    let f = start();
    let held: Vec<Ws> = (0..16).map(|_| Ws::open(f.addr())).collect();
    assert!(held.iter().all(|w| w.status() == 101));
    let extra = Ws::open(f.addr());
    assert_eq!(extra.status(), 503);
    drop(held);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(Ws::open(f.addr()).status(), 101, "the places came back");
}

fn poll(addr: SocketAddr, method: &str, query: &str, body: &str) -> Resp {
    let mut c = Client::connect(addr);
    c.send(
        format!(
            "{method} /socket.io/?EIO=4&transport=polling{query} HTTP/1.1\r\nHost: x\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .as_bytes(),
    )
    .unwrap();
    c.read_response(false).unwrap()
}

fn open_poll(addr: SocketAddr) -> String {
    let r = poll(addr, "GET", "", "");
    assert_eq!(r.status, 200, "{}", r.text());
    let t = r.text();
    assert!(t.starts_with("0{"), "{t}");
    let o: Value = serde_json::from_str(&t[1..]).unwrap();
    assert_eq!(o["upgrades"], json!([]));
    format!("&sid={}", o["sid"].as_str().unwrap())
}

#[test]
fn long_polling_does_the_same_handshake_and_gets_the_events() {
    let f = start();
    let ann = token(f.addr(), "ann", "annpw");
    let alpha = item_id(f.addr(), &ann, "Alpha");
    let sid = open_poll(f.addr());
    assert_eq!(poll(f.addr(), "POST", &sid, "40").text(), "ok");
    assert!(poll(f.addr(), "GET", &sid, "").text().starts_with("40{"));
    assert_eq!(
        poll(
            f.addr(),
            "POST",
            &sid,
            &format!("42{}", json!(["auth", ann]))
        )
        .text(),
        "ok"
    );
    assert_eq!(event(&poll(f.addr(), "GET", &sid, "").text()).0, "init");
    http(
        f.addr(),
        "PATCH",
        &ann,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":7}"#,
    );
    let t = poll(f.addr(), "GET", &sid, "").text();
    assert_eq!(event(&t).0, "user_updated", "{t}");
}

#[test]
fn long_polling_refuses_what_it_does_not_know() {
    let f = start();
    assert_eq!(poll(f.addr(), "GET", "&sid=nope", "").status, 400);
    assert_eq!(poll(f.addr(), "POST", "&sid=nope", "40").status, 400);
    let mut c = Client::connect(f.addr());
    c.send(b"GET /socket.io/?EIO=3&transport=polling HTTP/1.1\r\nHost: x\r\n\r\n")
        .unwrap();
    assert_eq!(c.read_response(false).unwrap().status, 400);
    let sid = open_poll(f.addr());
    assert_eq!(poll(f.addr(), "POST", &sid, "\u{ff}").status, 200);
    // a wrong token is told so here as well
    poll(f.addr(), "POST", &sid, "40");
    poll(f.addr(), "GET", &sid, "");
    poll(f.addr(), "POST", &sid, r#"42["auth","bad"]"#);
    assert!(
        poll(f.addr(), "GET", &sid, "")
            .text()
            .contains("auth_failed")
    );
}

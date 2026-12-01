//! `listening-stats` and `listening-sessions` of the Audiobookshelf-compatible API, made of the sessions the account's apps
//! have played (`audio_session`). The shapes are those recorded from Audiobookshelf 2.38.0 (captures 66 and 67).

mod common;

use std::sync::Arc;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio;
use common::conformance::{capture, superset};
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fx {
    server: ServerHandle,
}

fn start() -> Fx {
    let dir = audio::tmp();
    let mut items = vec![
        audio::item(1, "Alpha", &["Ann"], &["Audiobook", "Kids"], 2),
        audio::item(2, "Beta", &["Bob"], &["Audiobook", "Kids"], 1),
        audio::item(3, "Gamma", &["Cy"], &["Audiobook", "Grown"], 1),
    ];
    items[0].series = "Saga".into();
    items[0].series_index = Some(2.0);
    let cat = audio::catalogue(&dir, items);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"stats".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(Arc::new(MemoryListen::new()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.limits.auth_max_failures = 0;
    cfg.abs = Some(Arc::new(abs));
    Fx {
        server: Server::start(cfg).unwrap(),
    }
}

struct S {
    c: Client,
    t: String,
    lib: String,
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

fn login(f: &Fx, user: &str, pw: &str) -> S {
    let mut c = Client::connect(f.server.addr());
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        &json!({"username": user, "password": pw}).to_string(),
    );
    let t = json_of(&r)["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    let lib =
        json_of(&c.get("/api/libraries", &format!("Authorization: Bearer {t}\r\n")))["libraries"]
            [0]["id"]
            .as_str()
            .unwrap()
            .to_string();
    S { c, t, lib }
}

impl S {
    fn call(&mut self, method: &str, path: &str, body: &str) -> Resp {
        self.c
            .send(format!("{method} {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", self.t, body.len()).as_bytes())
            .unwrap();
        self.c.read_response(false).unwrap()
    }
    fn ok(&mut self, method: &str, path: &str, body: &str) -> Value {
        let r = self.call(method, path, body);
        assert_eq!(r.status, 200, "{method} {path}: {}", r.text());
        json_of(&r)
    }
    fn id(&mut self, title: &str) -> String {
        let p = format!("/api/libraries/{}/items?minified=1", self.lib);
        let l = self.ok("GET", &p, "");
        l["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["media"]["metadata"]["title"] == title)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }
    /// Plays an item as an app does: play, sync after `listened` seconds, close.
    fn listen(&mut self, item: &str, device: &str, listened: u64) {
        let body = json!({"deviceInfo": {"deviceId": device, "clientName": device}, "forceDirectPlay": true});
        let s = self.ok(
            "POST",
            &format!("/api/items/{item}/play"),
            &body.to_string(),
        );
        let sid = s["id"].as_str().unwrap().to_string();
        let r = self.call(
            "POST",
            &format!("/api/session/{sid}/sync"),
            &json!({"currentTime": listened, "timeListened": listened}).to_string(),
        );
        assert_eq!(r.status, 200);
        assert_eq!(
            self.call("POST", &format!("/api/session/{sid}/close"), "{}")
                .status,
            200
        );
    }
}

fn extras(e: &Value, a: &Value, path: &str, out: &mut Vec<String>) {
    if path.ends_with(".mediaMetadata") || path.ends_with(".chapters") {
        return;
    }
    match (e, a) {
        (Value::Object(eo), Value::Object(ao)) => {
            for (k, av) in ao {
                match eo.get(k) {
                    Some(ev) => extras(ev, av, &format!("{path}.{k}"), out),
                    None if path.ends_with(".items")
                        || path.ends_with(".days")
                        || path.ends_with(".dayOfWeek") => {}
                    None => out.push(format!("extra field {path}.{k}")),
                }
            }
        }
        (Value::Array(ea), Value::Array(aa)) => {
            if let Some(first) = ea.first() {
                for av in aa {
                    extras(first, av, &format!("{path}[]"), out);
                }
            }
        }
        _ => {}
    }
}

const SKIP: &[&str] = &[
    // maps keyed by id, date or weekday: only their members are compared below
    "items",
    "days",
    "dayOfWeek",
    "recentSessions[].deviceInfo.ipAddress",
];

fn same(n: &str, got: &Value) {
    let c = capture(n);
    let mut p = superset(&c.body, got, SKIP);
    extras(&c.body, got, "", &mut p);
    assert!(p.is_empty(), "{}: {p:#?}", c.file);
}

#[test]
fn what_was_listened_to_adds_up_and_has_the_shape_of_a_real_server() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (a, b) = (s.id("Alpha"), s.id("Beta"));
    s.listen(&a, "Voice", 30);
    s.listen(&b, "Lissen", 20);
    s.listen(&a, "Voice", 10);
    let st = s.ok("GET", "/api/me/listening-stats", "");
    assert_eq!(st["totalTime"], 60);
    assert_eq!(st["items"][&a]["timeListening"], 40);
    assert_eq!(st["items"][&b]["timeListening"], 20);
    assert_eq!(
        st["items"][&a]["mediaMetadata"]["series"][0]["name"],
        "Saga"
    );
    assert_eq!(st["recentSessions"].as_array().unwrap().len(), 3);
    let today = st["days"].as_object().unwrap().iter().next().unwrap();
    assert_eq!(
        (today.1.clone(), st["today"].clone()),
        (json!(60), json!(60))
    );
    assert_eq!(
        st["dayOfWeek"]
            .as_object()
            .unwrap()
            .values()
            .map(|v| v.as_u64().unwrap())
            .sum::<u64>(),
        60
    );
    same("66", &st);
    // an item of the map has the recorded keys
    let c = capture("66");
    let one = c.body["items"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert!(superset(one, &st["items"][&a], &[]).is_empty());

    let list = s.ok(
        "GET",
        "/api/me/listening-sessions?itemsPerPage=2&page=0",
        "",
    );
    assert_eq!(
        (
            list["total"].clone(),
            list["numPages"].clone(),
            list["itemsPerPage"].clone(),
            list["sessions"].as_array().unwrap().len()
        ),
        (json!(3), json!(2), json!(2), 2)
    );
    let second = s.ok(
        "GET",
        "/api/me/listening-sessions?itemsPerPage=2&page=1",
        "",
    );
    assert_eq!(second["sessions"].as_array().unwrap().len(), 1);
    let all = s.ok("GET", "/api/me/listening-sessions", "");
    assert_eq!(all["itemsPerPage"], 10);
    same("67", &all);
    let first = &all["sessions"][0];
    assert_eq!(
        (
            first["timeListening"].clone(),
            first["deviceInfo"]["clientName"].clone(),
            first["displayTitle"].clone()
        ),
        (json!(10), json!("Voice"), json!("Alpha"))
    );
}

#[test]
fn an_account_counts_only_its_own_sessions_and_the_books_it_may_see() {
    let f = start();
    let mut ann = login(&f, "ann", "annpw");
    let mut kid = login(&f, "kid", "kidpw");
    let (a, g) = (ann.id("Alpha"), ann.id("Gamma"));
    ann.listen(&a, "Voice", 30);
    ann.listen(&g, "Voice", 50);
    assert_eq!(kid.ok("GET", "/api/me/listening-stats", "")["totalTime"], 0);
    assert_eq!(kid.ok("GET", "/api/me/listening-sessions", "")["total"], 0);
    kid.listen(&a, "Kid phone", 7);
    assert_eq!(kid.ok("GET", "/api/me/listening-stats", "")["totalTime"], 7);
    assert_eq!(
        ann.ok("GET", "/api/me/listening-stats", "")["totalTime"],
        80,
        "the kid's session is not ann's"
    );
}

#[test]
fn hostile_paging_is_bounded_and_an_empty_account_has_empty_answers() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let e = s.ok("GET", "/api/me/listening-sessions", "");
    assert_eq!(
        (
            e["sessions"].clone(),
            e["total"].clone(),
            e["numPages"].clone()
        ),
        (json!([]), json!(0), json!(0))
    );
    let st = s.ok("GET", "/api/me/listening-stats", "");
    assert_eq!(
        (
            st["totalTime"].clone(),
            st["items"].clone(),
            st["recentSessions"].clone()
        ),
        (json!(0), json!({}), json!([]))
    );
    let a = s.id("Alpha");
    s.listen(&a, "Voice", 5);
    for q in [
        "itemsPerPage=0",
        "itemsPerPage=-1",
        "itemsPerPage=99999999999999999999",
        "itemsPerPage=x&page=y",
        "page=18446744073709551615",
        "page=-3",
        "itemsPerPage=1000000",
    ] {
        let r = s.call("GET", &format!("/api/me/listening-sessions?{q}"), "");
        assert_eq!(r.status, 200, "{q}");
        let v = json_of(&r);
        assert!(v["itemsPerPage"].as_u64().unwrap() <= 100, "{q}");
    }
}

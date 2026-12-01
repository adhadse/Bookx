//! Playlists of the Audiobookshelf-compatible API (`abs/playlists.rs`). The shapes, the error texts and the odd rules are
//! those recorded from Audiobookshelf 2.38.0 (`docs/audiobookshelf-captures/60` to `65`).

mod common;

use std::sync::Arc;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryPlaylists, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio;
use common::conformance::{capture, superset};
use common::wsclient::Ws;
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fx {
    server: ServerHandle,
}

fn start_with(read_only: bool, store: bool) -> Fx {
    let dir = audio::tmp();
    let items = vec![
        audio::item(1, "Alpha", &["Ann"], &["Audiobook", "Kids"], 2),
        audio::item(2, "Beta", &["Bob"], &["Audiobook", "Kids"], 1),
        audio::item(3, "Gamma", &["Cy"], &["Audiobook", "Grown"], 1),
    ];
    let cat = audio::catalogue(&dir, items);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"playlists".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(Arc::new(MemoryListen::new()));
    if store {
        abs.playlists = Some(Arc::new(MemoryPlaylists::new()));
    }
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.read_only = read_only;
    cfg.limits.auth_max_failures = 0;
    cfg.abs = Some(Arc::new(abs));
    Fx {
        server: Server::start(cfg).unwrap(),
    }
}

fn start() -> Fx {
    start_with(false, true)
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
    let r = c.get("/api/libraries", &format!("Authorization: Bearer {t}\r\n"));
    let lib = json_of(&r)["libraries"][0]["id"]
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
    fn make(&mut self, name: &str, items: &[&str]) -> Value {
        let list: Vec<Value> = items.iter().map(|i| json!({"libraryItemId": i})).collect();
        let body = json!({"libraryId": self.lib, "name": name, "description": "d", "items": list});
        self.ok("POST", "/api/playlists", &body.to_string())
    }
}

fn ids_of(p: &Value) -> Vec<String> {
    p["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["libraryItemId"].as_str().unwrap().to_string())
        .collect()
}

/// What the recorded server keeps for an item and Bookx does not: the folder's file list details.
const SKIP: &[&str] = &[
    "items[].libraryItem.media.audioFiles[].trackNumFromFilename",
    "items[].libraryItem.media.tracks[].trackNumFromFilename",
    "items[].libraryItem.media.audioFiles[].metaTags",
    "items[].libraryItem.media.tracks[].metaTags",
    "playlists[].items[].libraryItem.media.audioFiles[].trackNumFromFilename",
    "playlists[].items[].libraryItem.media.tracks[].trackNumFromFilename",
    "playlists[].items[].libraryItem.media.audioFiles[].metaTags",
    "playlists[].items[].libraryItem.media.tracks[].metaTags",
    "results[].items[].libraryItem.media.audioFiles[].trackNumFromFilename",
    "results[].items[].libraryItem.media.tracks[].trackNumFromFilename",
    "results[].items[].libraryItem.media.audioFiles[].metaTags",
    "results[].items[].libraryItem.media.tracks[].metaTags",
];

fn extras(expected: &Value, actual: &Value, path: &str, out: &mut Vec<String>) {
    if path.ends_with(".libraryItem") {
        return;
    }
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            for (k, av) in a {
                match e.get(k) {
                    Some(ev) => extras(ev, av, &format!("{path}.{k}"), out),
                    None => out.push(format!("extra field {path}.{k}")),
                }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            if let Some(first) = e.first() {
                for av in a {
                    extras(first, av, &format!("{path}[]"), out);
                }
            }
        }
        _ => {}
    }
}

fn same(n: &str, got: &Value) {
    let c = capture(n);
    let mut p = superset(&c.body, got, SKIP);
    extras(&c.body, got, "", &mut p);
    assert!(p.is_empty(), "{}: {p:#?}", c.file);
}

#[test]
fn the_shapes_are_those_of_a_real_server() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (a, b) = (s.id("Alpha"), s.id("Beta"));
    let made = s.make("Evening", &[&a, &b]);
    same("60", &made);
    assert_eq!(
        (made["name"].clone(), made["description"].clone()),
        (json!("Evening"), json!("d"))
    );
    let id = made["id"].as_str().unwrap().to_string();
    same("61", &s.ok("GET", &format!("/api/playlists/{id}"), ""));
    same("62", &s.ok("GET", "/api/playlists", ""));
    same(
        "63",
        &s.ok("GET", &format!("/api/libraries/{}/playlists", s.lib), ""),
    );
    let removed = s.ok(
        "POST",
        &format!("/api/playlists/{id}/batch/remove"),
        &json!({"items": [{"libraryItemId": a}]}).to_string(),
    );
    same("64", &removed);
    let last = s.ok("DELETE", &format!("/api/playlists/{id}/item/{b}"), "");
    same("65", &last);
    // the last book took the playlist with it
    assert_eq!(
        s.call("GET", &format!("/api/playlists/{id}"), "").status,
        404
    );
    assert_eq!(s.ok("GET", "/api/playlists", "")["playlists"], json!([]));
}

#[test]
fn the_rules_and_the_error_texts_are_the_recorded_ones() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (a, b, g) = (s.id("Alpha"), s.id("Beta"), s.id("Gamma"));
    let p = s.make("Rules", &[&a]);
    let id = p["id"].as_str().unwrap().to_string();
    let item = format!("/api/playlists/{id}/item");
    let dup = s.call("POST", &item, &json!({"libraryItemId": a}).to_string());
    assert_eq!(
        (dup.status, dup.text().as_str()),
        (400, "Item already in playlist")
    );
    let nope = s.call("POST", &item, r#"{"libraryItemId":"nope"}"#);
    assert_eq!(
        (nope.status, nope.text().as_str()),
        (400, "Library item not found")
    );
    let added = s.ok("POST", &item, &json!({"libraryItemId": b}).to_string());
    assert_eq!(ids_of(&added), [a.clone(), b.clone()]);
    let batch = s.ok(
        "POST",
        &format!("/api/playlists/{id}/batch/add"),
        &json!({"items": [{"libraryItemId": g}]}).to_string(),
    );
    assert_eq!(ids_of(&batch), [a.clone(), b.clone(), g.clone()]);
    assert_eq!(
        s.call(
            "POST",
            &format!("/api/playlists/{id}/batch/add"),
            r#"{"items":[]}"#
        )
        .status,
        400
    );
    assert_eq!(
        s.call(
            "POST",
            &format!("/api/playlists/{id}/batch/add"),
            r#"{"items":"x"}"#
        )
        .status,
        400
    );
    // patch: a name, a description, an empty name is ignored, items only reorder
    let u = s.ok(
        "PATCH",
        &format!("/api/playlists/{id}"),
        r#"{"name":"Night","description":"x"}"#,
    );
    assert_eq!(
        (u["name"].clone(), u["description"].clone()),
        (json!("Night"), json!("x"))
    );
    let u = s.ok("PATCH", &format!("/api/playlists/{id}"), r#"{"name":""}"#);
    assert_eq!(u["name"], "Night");
    let order =
        json!({"items": [{"libraryItemId": g}, {"libraryItemId": a}, {"libraryItemId": b}]});
    assert_eq!(
        ids_of(&s.ok("PATCH", &format!("/api/playlists/{id}"), &order.to_string())),
        [g.clone(), a.clone(), b.clone()]
    );
    let short = s.call(
        "PATCH",
        &format!("/api/playlists/{id}"),
        &json!({"items": [{"libraryItemId": a}]}).to_string(),
    );
    assert_eq!(
        (short.status, short.text().as_str()),
        (400, "Invalid playlist items. Length mismatch")
    );
    assert_eq!(
        s.call("PATCH", &format!("/api/playlists/{id}"), r#"{"items":"x"}"#)
            .status,
        400
    );
    assert_eq!(
        s.call("PATCH", &format!("/api/playlists/{id}"), "[1]")
            .status,
        400
    );
    // removing a book that is not there, and one that is
    let r = s.call(
        "DELETE",
        &format!("/api/playlists/{id}/item/{}", "nope"),
        "",
    );
    assert_eq!(
        (r.status, r.text().as_str()),
        (404, "Media item not found in playlist")
    );
    assert_eq!(
        ids_of(&s.ok(
            "POST",
            &format!("/api/playlists/{id}/batch/remove"),
            r#"{"items":[{"libraryItemId":"nope"}]}"#
        ))
        .len(),
        3
    );
    // create: no name, wrong library, hostile bodies
    let r = s.call(
        "POST",
        "/api/playlists",
        &json!({"libraryId": s.lib}).to_string(),
    );
    assert_eq!(
        (r.status, r.text().as_str()),
        (400, "Invalid playlist data")
    );
    let r = s.call("POST", "/api/playlists", r#"{"libraryId":"x","name":"x"}"#);
    assert_eq!(
        (r.status, r.text().as_str()),
        (500, "Failed to create playlist")
    );
    for bad in ["", "null", "[]", "{", r#"{"libraryId":5,"name":[]}"#] {
        let st = s.call("POST", "/api/playlists", bad).status;
        assert!(matches!(st, 400), "{bad}: {st}");
    }
    let r = s.call(
        "POST",
        "/api/playlists",
        &json!({"libraryId": s.lib, "name": "n", "items": [{"libraryItemId": "nope"}]}).to_string(),
    );
    assert_eq!(
        (r.status, r.text().as_str()),
        (400, "Library item not found")
    );
    // a long name is cut, never refused
    let long = "n".repeat(500);
    assert_eq!(s.make(&long, &[&a])["name"].as_str().unwrap().len(), 200);
    // deleting
    let r = s.call("DELETE", &format!("/api/playlists/{id}"), "");
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    assert_eq!(
        s.call("DELETE", &format!("/api/playlists/{id}"), "").status,
        404
    );
    assert_eq!(
        s.call("GET", "/api/playlists/nope", "").text(),
        "Playlist not found"
    );
}

#[test]
fn a_playlist_belongs_to_its_account_and_shows_only_the_books_that_account_may_see() {
    let f = start();
    let mut ann = login(&f, "ann", "annpw");
    let mut kid = login(&f, "kid", "kidpw");
    let (a, g) = (ann.id("Alpha"), ann.id("Gamma"));
    let p = ann.make("Mine", &[&a, &g]);
    let id = p["id"].as_str().unwrap().to_string();
    // the kid sees none of it, and cannot change or delete it
    assert_eq!(kid.ok("GET", "/api/playlists", "")["playlists"], json!([]));
    for (m, path, body) in [
        ("GET", format!("/api/playlists/{id}"), ""),
        ("PATCH", format!("/api/playlists/{id}"), r#"{"name":"x"}"#),
        ("DELETE", format!("/api/playlists/{id}"), ""),
        (
            "POST",
            format!("/api/playlists/{id}/item"),
            r#"{"libraryItemId":"x"}"#,
        ),
        ("DELETE", format!("/api/playlists/{id}/item/{a}"), ""),
        (
            "POST",
            format!("/api/playlists/{id}/batch/remove"),
            r#"{"items":[]}"#,
        ),
    ] {
        assert_eq!(kid.call(m, &path, body).status, 404, "{m} {path}");
    }
    assert_eq!(
        ann.ok("GET", &format!("/api/playlists/{id}"), "")["name"],
        "Mine"
    );
    // the kid cannot put a book it may not see in its own list
    let g_kid = ann.id("Gamma");
    let r = kid.call(
        "POST",
        "/api/playlists",
        &json!({"libraryId": kid.lib, "name": "k", "items": [{"libraryItemId": g_kid}]})
            .to_string(),
    );
    assert_eq!(
        (r.status, r.text().as_str()),
        (400, "Library item not found")
    );
    // a book the account lost sight of is left out of its list, the list stays
    let kp = kid.make("Kids", &[&a]);
    assert_eq!(ids_of(&kp).len(), 1);
}

#[test]
fn a_collection_becomes_a_playlist_and_a_read_only_server_refuses_to_change_lists() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let cols = s.ok("GET", "/api/collections", "");
    let kids = cols["collections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Kids")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let p = s.ok("POST", &format!("/api/playlists/collection/{kids}"), "{}");
    assert_eq!((p["name"].clone(), ids_of(&p).len()), (json!("Kids"), 2));
    assert_eq!(
        s.call("POST", "/api/playlists/collection/nope", "{}")
            .status,
        404
    );
    let ro = start_with(true, true);
    let mut r = login(&ro, "ann", "annpw");
    let lib = r.lib.clone();
    let c = r.call(
        "POST",
        "/api/playlists",
        &json!({"libraryId": lib, "name": "x"}).to_string(),
    );
    assert_eq!(c.status, 405);
    assert_eq!(
        r.call("GET", "/api/playlists", "").status,
        200,
        "reading is fine"
    );
}

#[test]
fn without_a_store_the_lists_are_empty_and_nothing_can_be_made() {
    let f = start_with(false, false);
    let mut s = login(&f, "ann", "annpw");
    assert_eq!(s.ok("GET", "/api/playlists", "")["playlists"], json!([]));
    let lib = s.lib.clone();
    assert_eq!(
        s.call(
            "POST",
            "/api/playlists",
            &json!({"libraryId": lib, "name": "x"}).to_string()
        )
        .status,
        500
    );
}

#[test]
fn the_sockets_of_the_account_hear_about_its_playlists_and_nobody_else() {
    let f = start();
    let mut ann = login(&f, "ann", "annpw");
    let kid = login(&f, "kid", "kidpw");
    let (mut w, _) = Ws::login(f.server.addr(), &ann.t);
    let (mut k, _) = Ws::login(f.server.addr(), &kid.t);
    let a = ann.id("Alpha");
    let p = ann.make("Heard", &[&a]);
    let id = p["id"].as_str().unwrap().to_string();
    let ev = |t: String| -> (String, Value) {
        let v: Value = serde_json::from_str(&t[2..]).unwrap();
        (v[0].as_str().unwrap().to_string(), v[1].clone())
    };
    let (name, pl) = ev(w.text());
    assert_eq!(
        (name.as_str(), pl["id"].as_str()),
        ("playlist_added", Some(id.as_str()))
    );
    ann.ok(
        "PATCH",
        &format!("/api/playlists/{id}"),
        r#"{"name":"Heard again"}"#,
    );
    assert_eq!(ev(w.text()).0, "playlist_updated");
    ann.call("DELETE", &format!("/api/playlists/{id}"), "");
    assert_eq!(ev(w.text()).0, "playlist_removed");
    assert_eq!(
        k.recv(std::time::Duration::from_millis(300)),
        common::wsclient::In::Timeout
    );
}

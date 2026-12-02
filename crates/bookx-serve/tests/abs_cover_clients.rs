//! Covers as the real apps ask for them (first report from phones, issue #64: Lissen showed covers, the official app, Voice and
//! Storii did not). The request shapes are those of the clients' sources:
//!
//! * **official app** (`store/globals.js`): `GET /api/items/ID/cover?ts=...` with **no token** because its server version is
//!   2.17 or newer (`getDoesServerImagesRequireToken`);
//! * **Voice** (`ServerCovers.kt`): `?width=800&format=jpeg` through an image loader that has **no** `Authorization`;
//! * **Lissen**: `?raw=1` (or `?width=N`) **with** `Authorization: Bearer`.
//!
//! Audiobookshelf 2.38.0 answers all of them `200 image/jpeg` with no token (recorded). Bookx answered 401 to the first two.

mod common;

use std::sync::Arc;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio::{self, PNG};
use common::{Client, Resp};
use serde_json::{Value, json};

const JPEG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10, b'J', b'F', b'I', b'F', 0, 1, 1, 0, 0, 1, 0, 1, 0, 0, 0xFF,
    0xD9,
];

struct Fx {
    server: ServerHandle,
}

fn start() -> Fx {
    let dir = audio::tmp();
    std::fs::create_dir_all(dir.join("covers")).unwrap();
    std::fs::write(dir.join("covers/a.png"), PNG).unwrap();
    std::fs::write(dir.join("covers/b.jpg"), JPEG).unwrap();
    let mut items = vec![
        audio::item(1, "With png", &["A"], &["Audiobook", "Kids"], 1),
        audio::item(2, "With jpeg", &["B"], &["Audiobook", "Grown"], 1),
        audio::item(3, "Without", &["C"], &["Audiobook"], 1),
    ];
    items[0].cover = Some("covers/a.png".into());
    items[1].cover = Some("covers/b.jpg".into());
    let cat = audio::catalogue(&dir, items);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"covers".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(Arc::new(MemoryListen::new()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.abs = Some(Arc::new(abs));
    Fx {
        server: Server::start(cfg).unwrap(),
    }
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

fn login(c: &mut Client, user: &str, pw: &str) -> (String, String) {
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        &json!({"username": user, "password": pw}).to_string(),
    );
    let u = json_of(&r)["user"].clone();
    (
        u["accessToken"].as_str().unwrap().to_string(),
        u["refreshToken"].as_str().unwrap().to_string(),
    )
}

fn ids(c: &mut Client, t: &str) -> std::collections::HashMap<String, String> {
    let h = format!("Authorization: Bearer {t}\r\n");
    let lib = json_of(&c.get("/api/libraries", &h))["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let l = json_of(&c.get(&format!("/api/libraries/{lib}/items?minified=1"), &h));
    l["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            (
                i["media"]["metadata"]["title"]
                    .as_str()
                    .unwrap()
                    .to_string(),
                i["id"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

#[test]
fn every_app_gets_the_cover_whatever_it_sends() {
    let f = start();
    let mut c = Client::connect(f.server.addr());
    let (t, _) = login(&mut c, "ann", "annpw");
    let id = ids(&mut c, &t)["With png"].clone();
    let auth = format!("Authorization: Bearer {t}\r\n");
    let shapes: [(&str, String, &str); 9] = [
        (
            "official app (server >= 2.17: no token)",
            format!("/api/items/{id}/cover?ts=1700000000000"),
            "",
        ),
        (
            "official app asked for a raw one",
            format!("/api/items/{id}/cover?ts=1&raw=1"),
            "",
        ),
        (
            "official app of a server before 2.17",
            format!("/api/items/{id}/cover?ts=1&token={t}"),
            "",
        ),
        (
            "Voice, its image loader has no token",
            format!("/api/items/{id}/cover?width=800&format=jpeg"),
            "",
        ),
        (
            "Voice, the login preview",
            format!("/api/items/{id}/cover?width=400&format=jpeg"),
            &auth,
        ),
        ("Lissen", format!("/api/items/{id}/cover?raw=1"), &auth),
        (
            "Lissen with a width",
            format!("/api/items/{id}/cover?width=300"),
            &auth,
        ),
        (
            "an image view with an old token",
            format!("/api/items/{id}/cover?token=bxa_expired-or-wrong"),
            "",
        ),
        ("a bare request", format!("/api/items/{id}/cover"), ""),
    ];
    for (who, path, h) in shapes {
        let r = c.get(&path, h);
        assert_eq!(r.status, 200, "{who}: {path}");
        assert_eq!(r.header("content-type"), Some("image/png"), "{who}");
        assert_eq!(r.body, PNG, "{who}");
        assert_eq!(
            r.header("content-length").map(str::to_string),
            Some(PNG.len().to_string()),
            "{who}"
        );
    }
    // the same through the base path Audiobookshelf's container has
    assert_eq!(
        c.get(&format!("/audiobookshelf/api/items/{id}/cover"), "")
            .status,
        200
    );
}

#[test]
fn a_jpeg_is_told_as_a_jpeg_and_the_conditional_and_range_requests_work_without_a_login() {
    let f = start();
    let mut c = Client::connect(f.server.addr());
    let (t, _) = login(&mut c, "ann", "annpw");
    let id = ids(&mut c, &t)["With jpeg"].clone();
    let path = format!("/api/items/{id}/cover?width=800&format=jpeg");
    let r = c.get(&path, "");
    assert_eq!(
        (r.status, r.header("content-type")),
        (200, Some("image/jpeg"))
    );
    let etag = r.header("etag").unwrap().to_string();
    assert_eq!(
        c.get(&path, &format!("If-None-Match: {etag}\r\n")).status,
        304
    );
    let part = c.get(&path, "Range: bytes=0-3\r\n");
    assert_eq!((part.status, part.body.clone()), (206, JPEG[..4].to_vec()));
    // HEAD: the headers, no body
    c.send(format!("HEAD {path} HTTP/1.1\r\nHost: x\r\n\r\n").as_bytes())
        .unwrap();
    let h = c.read_response(true).unwrap();
    assert_eq!(
        (h.status, h.header("content-type")),
        (200, Some("image/jpeg"))
    );
    assert!(h.body.is_empty());
}

#[test]
fn an_item_without_a_cover_or_an_unknown_id_is_not_found_and_an_id_is_still_needed() {
    let f = start();
    let mut c = Client::connect(f.server.addr());
    let (t, _) = login(&mut c, "ann", "annpw");
    let map = ids(&mut c, &t);
    assert_eq!(
        c.get(&format!("/api/items/{}/cover", map["Without"]), "")
            .status,
        404
    );
    for bad in [
        "nope",
        "0",
        "..%2f..%2fetc%2fpasswd",
        &"x".repeat(300),
        "%00",
    ] {
        let r = c.get(&format!("/api/items/{bad}/cover"), "");
        assert!(matches!(r.status, 400 | 404), "{bad}: {}", r.status);
        assert!(
            r.text().len() < 40,
            "a short plain answer, nothing about the library"
        );
    }
    // the cover is the one route that needs no login; its neighbours still do
    for p in [
        format!("/api/items/{}", map["With png"]),
        format!("/api/items/{}/file/1", map["With png"]),
        "/api/libraries".to_string(),
    ] {
        assert_eq!(c.get(&p, "").status, 401, "{p}");
    }
}

#[test]
fn asking_for_covers_without_a_token_never_counts_as_guessing_a_password() {
    let f = start();
    let mut c = Client::connect(f.server.addr());
    let (t, _) = login(&mut c, "ann", "annpw");
    let id = ids(&mut c, &t)["With png"].clone();
    // a home screen of 60 covers, all without a token, from one address
    for _ in 0..60 {
        assert_eq!(c.get(&format!("/api/items/{id}/cover"), "").status, 200);
    }
    // and the login of the same address still works
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        &json!({"username": "kid", "password": "kidpw"}).to_string(),
    );
    assert_eq!(r.status, 200);
}

#[test]
fn the_cover_of_a_book_an_account_may_not_see_is_public_like_in_audiobookshelf_and_nothing_else_of_it_is()
 {
    let f = start();
    let mut c = Client::connect(f.server.addr());
    let (ann, _) = login(&mut c, "ann", "annpw");
    let (kid, _) = login(&mut c, "kid", "kidpw");
    let jpeg = ids(&mut c, &ann)["With jpeg"].clone();
    // the kid's list does not have the book, and cannot ask for anything but the picture
    assert!(!ids(&mut c, &kid).contains_key("With jpeg"));
    let h = format!("Authorization: Bearer {kid}\r\n");
    assert_eq!(c.get(&format!("/api/items/{jpeg}"), &h).status, 404);
    assert_eq!(c.get(&format!("/api/items/{jpeg}/file/1"), &h).status, 404);
    assert_eq!(
        c.get(&format!("/api/items/{jpeg}/cover"), &h).status,
        200,
        "the id is the key: it is not guessable"
    );
}

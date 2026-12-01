//! The e-book side of the Audiobookshelf-compatible API: an audiobook linked to an e-book lists the e-book, serves it,
//! and its e-book place and listening place are one place (`abs/ebook.rs`). The shape of the item is compared with
//! what Audiobookshelf 2.38.0 answered for an audiobook with an e-book in its folder (captures 58 and 59).

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use bookx_core::contracts::EbookLink;
use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio;
use common::conformance::{capture, superset};
use common::{Client, Resp};
use serde_json::{Value, json};

const EPUB: &[u8] = b"PK-not-really-an-epub-but-bytes-0123456789abcdef";

struct Fx {
    server: ServerHandle,
    dir: std::path::PathBuf,
}

impl Drop for Fx {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn start() -> Fx {
    let dir = audio::tmp();
    let mut linked = audio::item(1, "Linked", &["Ann"], &["Audiobook", "Grown"], 2);
    std::fs::write(dir.join("linked.epub"), EPUB).unwrap();
    let m = std::fs::metadata(dir.join("linked.epub")).unwrap();
    linked.ebook = Some(EbookLink {
        rel_path: "linked.epub".into(),
        size: m.len(),
        mtime_ms: m
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
        mime: "application/epub+zip".into(),
        ext: ".epub".into(),
        // the first half of the text is the first 150 s of audio
        anchors: vec![(0.0, 0), (0.5, 150_000), (1.0, 200_000)],
    });
    let plain = audio::item(2, "Plain", &["Bob"], &["Audiobook"], 1);
    let cat = audio::catalogue(&dir, vec![linked, plain]);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"ebook".to_vec());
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
        dir,
    }
}

impl Fx {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

struct Sess {
    c: Client,
    t: String,
    lib: String,
}

fn login(f: &Fx, user: &str, pw: &str) -> Sess {
    let mut c = Client::connect(f.addr());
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
    Sess { c, t, lib }
}

impl Sess {
    fn h(&self) -> String {
        format!("Authorization: Bearer {}\r\n", self.t)
    }
    fn get(&mut self, path: &str) -> Resp {
        let h = self.h();
        self.c.get(path, &h)
    }
    fn json(&mut self, path: &str) -> Value {
        let r = self.get(path);
        assert_eq!(r.status, 200, "{path}: {}", r.text());
        json_of(&r)
    }
    fn patch(&mut self, path: &str, body: &str) -> u16 {
        self.c
            .send(format!("PATCH {path} HTTP/1.1\r\nHost: x\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", self.h(), body.len()).as_bytes())
            .unwrap();
        self.c.read_response(false).unwrap().status
    }
    fn id(&mut self, title: &str) -> String {
        let l = self.json(&format!("/api/libraries/{}/items?minified=1", self.lib));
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
}

#[test]
fn a_linked_audiobook_lists_its_ebook_like_a_real_server_and_a_plain_one_does_not() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (linked, plain) = (s.id("Linked"), s.id("Plain"));
    let full = s.json(&format!("/api/items/{linked}?expanded=1"));
    let c = capture("58");
    let p = superset(
        &c.body,
        &full,
        &[
            "media.audioFiles[].trackNumFromFilename",
            "media.tracks[].trackNumFromFilename",
            "media.audioFiles[].metaTags",
            "media.tracks[].metaTags",
        ],
    );
    // numbers and paths of another library differ, the fields must not
    assert!(
        p.iter()
            .all(|m| !m.contains("ebook") && !m.contains("libraryFiles")),
        "{p:#?}"
    );
    assert_eq!(full["media"]["ebookFormat"], "epub");
    let e = &full["media"]["ebookFile"];
    assert_eq!(
        (
            e["metadata"]["filename"].clone(),
            e["fileType"].clone(),
            e["isSupplementary"].clone()
        ),
        (json!("linked.epub"), json!("ebook"), json!(true))
    );
    assert_eq!(e["metadata"]["size"], EPUB.len());
    let files = full["libraryFiles"].as_array().unwrap();
    assert_eq!(files.last().unwrap()["fileType"], "ebook");
    assert_eq!(files.last().unwrap()["isSupplementary"], false);
    // the list
    let l = s.json(&format!("/api/libraries/{}/items?minified=1", s.lib));
    let by = |t: &str| {
        l["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["media"]["metadata"]["title"] == t)
            .unwrap()
            .clone()
    };
    assert_eq!(by("Linked")["media"]["ebookFormat"], "epub");
    assert!(by("Plain")["media"].get("ebookFormat").is_none());
    let p = s.json(&format!("/api/items/{plain}?expanded=1"));
    assert_eq!(p["media"]["ebookFile"], Value::Null);
    assert!(p["media"].get("ebookFormat").is_none());
}

#[test]
fn the_ebook_is_served_with_ranges_to_the_accounts_that_may_see_the_book() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (linked, plain) = (s.id("Linked"), s.id("Plain"));
    let ino = s.json(&format!("/api/items/{linked}?expanded=1"))["media"]["ebookFile"]["ino"]
        .as_str()
        .unwrap()
        .to_string();
    for path in [
        format!("/api/items/{linked}/ebook"),
        format!("/api/items/{linked}/ebook/{ino}"),
    ] {
        let r = s.get(&path);
        assert_eq!(r.status, 200, "{path}");
        assert_eq!(r.header("content-type"), Some("application/epub+zip"));
        assert_eq!(r.body, EPUB);
        assert!(
            r.header("content-disposition")
                .unwrap()
                .contains("linked.epub")
        );
    }
    let h = s.h();
    let r = s.c.get(
        &format!("/api/items/{linked}/ebook"),
        &format!("{h}Range: bytes=3-8\r\n"),
    );
    assert_eq!((r.status, r.body.clone()), (206, EPUB[3..9].to_vec()));
    assert_eq!(
        s.get(&format!("/api/items/{linked}/ebook/12345")).status,
        404,
        "another file id"
    );
    assert_eq!(
        s.get(&format!("/api/items/{plain}/ebook")).status,
        404,
        "no e-book"
    );
    assert_eq!(s.get("/api/items/nope/ebook").status, 404);
    // a token in the URL (an app hands it to a reader), but nothing without one
    let t = s.t.clone();
    assert_eq!(
        s.c.get(&format!("/api/items/{linked}/ebook?token={t}"), "")
            .status,
        200
    );
    assert_eq!(
        s.c.get(&format!("/api/items/{linked}/ebook"), "").status,
        401
    );
    // the kid may only see "kids" books: neither of these
    let mut k = login(&f, "kid", "kidpw");
    assert_eq!(k.get(&format!("/api/items/{linked}/ebook")).status, 404);
    // a file that is not the one that was scanned is not served
    std::fs::write(f.dir.join("linked.epub"), b"changed after the scan, longer").unwrap();
    assert_eq!(s.get(&format!("/api/items/{linked}/ebook")).status, 404);
}

#[test]
fn the_ebook_place_and_the_listening_place_are_one_place() {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (linked, plain) = (s.id("Linked"), s.id("Plain"));
    // a reader at a quarter of the text moves the audio to 75 s and gets its own location back
    assert_eq!(
        s.patch(
            &format!("/api/me/progress/{linked}"),
            r#"{"ebookLocation":"epubcfi(/6/8!/4/2:0)","ebookProgress":0.25}"#
        ),
        200
    );
    let p = s.json(&format!("/api/me/progress/{linked}"));
    assert_eq!(p["currentTime"], 75.0);
    assert!((p["ebookProgress"].as_f64().unwrap() - 0.25).abs() < 0.001);
    assert_eq!(p["ebookLocation"], "epubcfi(/6/8!/4/2:0)");
    // the shape of the recorded progress object
    let c = capture("59");
    assert!(
        superset(&c.body, &p, &[]).is_empty(),
        "{:?}",
        superset(&c.body, &p, &[])
    );
    // the listener moves on: the location no longer describes the place
    assert_eq!(
        s.patch(
            &format!("/api/me/progress/{linked}"),
            r#"{"currentTime":150}"#
        ),
        200
    );
    let p = s.json(&format!("/api/me/progress/{linked}"));
    assert!((p["ebookProgress"].as_f64().unwrap() - 0.5).abs() < 0.001);
    assert_eq!(p["ebookLocation"], Value::Null);
    // both given: the audio wins
    assert_eq!(
        s.patch(
            &format!("/api/me/progress/{linked}"),
            r#"{"currentTime":20,"ebookProgress":0.9}"#
        ),
        200
    );
    assert_eq!(
        s.json(&format!("/api/me/progress/{linked}"))["currentTime"],
        20.0
    );
    // the end of the text is the end of the audio
    s.patch(
        &format!("/api/me/progress/{linked}"),
        r#"{"ebookProgress":1}"#,
    );
    assert_eq!(
        s.json(&format!("/api/me/progress/{linked}"))["currentTime"],
        200.0
    );
    // nonsense changes nothing
    for bad in [
        r#"{"ebookProgress":-1}"#,
        r#"{"ebookProgress":7}"#,
        r#"{"ebookProgress":"x"}"#,
        r#"{"ebookProgress":null}"#,
    ] {
        s.patch(
            &format!("/api/me/progress/{linked}"),
            r#"{"currentTime":33}"#,
        );
        s.patch(&format!("/api/me/progress/{linked}"), bad);
        assert_eq!(
            s.json(&format!("/api/me/progress/{linked}"))["currentTime"],
            33.0,
            "{bad}"
        );
    }
    // an over-long location is not remembered
    let long = format!(
        r#"{{"ebookProgress":0.5,"ebookLocation":"{}"}}"#,
        "c".repeat(5000)
    );
    s.patch(&format!("/api/me/progress/{linked}"), &long);
    assert_eq!(
        s.json(&format!("/api/me/progress/{linked}"))["ebookLocation"],
        Value::Null
    );
    // a book without an e-book ignores the e-book fields
    assert_eq!(
        s.patch(
            &format!("/api/me/progress/{plain}"),
            r#"{"currentTime":10}"#
        ),
        200
    );
    s.patch(
        &format!("/api/me/progress/{plain}"),
        r#"{"ebookProgress":0.9,"ebookLocation":"x"}"#,
    );
    let q = s.json(&format!("/api/me/progress/{plain}"));
    assert_eq!(
        (
            q["currentTime"].clone(),
            q["ebookProgress"].clone(),
            q["ebookLocation"].clone()
        ),
        (json!(10.0), json!(0), Value::Null)
    );
}

#[test]
fn another_account_has_its_own_ebook_place() {
    let f = start();
    let mut a = login(&f, "ann", "annpw");
    let linked = a.id("Linked");
    a.patch(
        &format!("/api/me/progress/{linked}"),
        r#"{"ebookProgress":0.25,"ebookLocation":"mine"}"#,
    );
    // the kid cannot see this book, so there is nothing to read; a second full account would not see ann's location
    let mut k = login(&f, "kid", "kidpw");
    assert_eq!(
        k.patch(
            &format!("/api/me/progress/{linked}"),
            r#"{"ebookProgress":0.5}"#
        ),
        404
    );
    assert_eq!(
        a.json(&format!("/api/me/progress/{linked}"))["ebookLocation"],
        "mine"
    );
}

#[test]
fn the_ebook_is_a_file_of_the_item_and_the_list_can_be_filtered_by_it_like_the_koreader_bridge_does()
 {
    let f = start();
    let mut s = login(&f, "ann", "annpw");
    let (linked, plain) = (s.id("Linked"), s.id("Plain"));
    let ino = s.json(&format!("/api/items/{linked}?expanded=1"))["media"]["ebookFile"]["ino"]
        .as_str()
        .unwrap()
        .to_string();
    // the bridge builds this URL from the `ino` of the libraryFiles entry with fileType "ebook"
    let r = s.get(&format!("/api/items/{linked}/file/{ino}/download"));
    assert_eq!(r.status, 200);
    assert_eq!(r.body, EPUB);
    assert!(
        r.header("content-disposition")
            .unwrap()
            .contains("attachment")
    );
    assert_eq!(
        s.get(&format!("/api/items/{plain}/file/{ino}/download"))
            .status,
        404,
        "an id of another item's file"
    );
    let titles = |v: &Value| -> Vec<String> {
        v["results"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                i["media"]["metadata"]["title"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect()
    };
    let lib = s.lib.clone();
    // "ebook" in base64, percent-encoded as the bridge sends it
    let with = s.json(&format!(
        "/api/libraries/{lib}/items?filter=ebooks.ZWJvb2s%3D&sort=media.metadata.title"
    ));
    assert_eq!(titles(&with), ["Linked"]);
    let without = s.json(&format!(
        "/api/libraries/{lib}/items?filter=ebooks.bm8tZWJvb2s%3D"
    ));
    assert_eq!(titles(&without), ["Plain"]);
    assert_eq!(
        titles(&s.json(&format!(
            "/api/libraries/{lib}/items?filter=ebooks.bm9uc2Vuc2U%3D"
        ))),
        Vec::<String>::new()
    );
}

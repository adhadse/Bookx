//! Series, collections, shelves, search and numbers against what Audiobookshelf 2.38.0 answered for the same kind of
//! library (`docs/audiobookshelf-captures/44-57`): a library with a series of three books (book one finished), a
//! collection of two, one author. Bookx's answers must have every recorded field with the same type, and no
//! field the recorded server does not send (outside the items, which `abs_conformance.rs` covers).

mod common;

use std::net::SocketAddr;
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
    c: Client,
    t: String,
    lib: String,
}

fn start() -> Fx {
    let dir = audio::tmp();
    let mut items = vec![
        audio::item(
            1,
            "Librivox Weekly Poetry",
            &["John Greenleaf Whittier"],
            &["Audiobook", "Poetry"],
            1,
        ),
        audio::item(
            2,
            "Librivox Weekly Poetry",
            &["John Greenleaf Whittier"],
            &["Audiobook", "Poetry"],
            2,
        ),
        audio::item(
            3,
            "Librivox Weekly Poetry",
            &["John Greenleaf Whittier"],
            &["Audiobook"],
            1,
        ),
        audio::item(
            4,
            "Standalone",
            &["John Greenleaf Whittier"],
            &["Audiobook"],
            3,
        ),
    ];
    for (i, n) in [(0, 1.0), (1, 2.0), (2, 3.0)] {
        items[i].series = "The Saga".into();
        items[i].series_index = Some(n);
    }
    let cat = audio::catalogue(&dir, items);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"shape".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(Arc::new(MemoryListen::new()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![Account::new("ann", "annpw", &[])];
    cfg.limits.auth_max_failures = 0;
    cfg.abs = Some(Arc::new(abs));
    let server = Server::start(cfg).unwrap();
    let mut c = Client::connect(server.addr());
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        r#"{"username":"ann","password":"annpw"}"#,
    );
    let t = json_of(&r)["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string();
    let mut f = Fx {
        server,
        c,
        t,
        lib: String::new(),
    };
    f.lib = f.get("/api/libraries")["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let l = f.get(&format!("/api/libraries/{}/items?minified=1", f.lib));
    let id = |title: &str, n: usize| -> String {
        l["results"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|i| i["media"]["metadata"]["title"] == title)
            .nth(n)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    // the first saga book finished, the standalone one under way
    let one = l["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| {
            i["media"]["metadata"]["seriesName"]
                .as_str()
                .is_some_and(|s| s.ends_with("#1"))
        })
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    f.patch(&format!("/api/me/progress/{one}"), r#"{"isFinished":true}"#);
    f.patch(
        &format!("/api/me/progress/{}", id("Standalone", 0)),
        r#"{"currentTime":30}"#,
    );
    f
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

impl Fx {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
    fn get(&mut self, path: &str) -> Value {
        let r = self
            .c
            .get(path, &format!("Authorization: Bearer {}\r\n", self.t));
        assert_eq!(r.status, 200, "{path}: {}", r.text());
        json_of(&r)
    }
    fn patch(&mut self, path: &str, body: &str) {
        let _ = self.addr();
        self.c
            .send(format!("PATCH {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", self.t, body.len()).as_bytes())
            .unwrap();
        assert_eq!(self.c.read_response(false).unwrap().status, 200);
    }
}

/// Keys that `actual` has and `expected` does not, below the paths in `leave` (items are not looked into).
fn extras(expected: &Value, actual: &Value, path: &str, leave: &[&str], out: &mut Vec<String>) {
    if leave.iter().any(|l| path.ends_with(l)) {
        return;
    }
    match (expected, actual) {
        (Value::Object(e), Value::Object(a)) => {
            for (k, av) in a {
                match e.get(k) {
                    Some(ev) => extras(ev, av, &format!("{path}.{k}"), leave, out),
                    None => out.push(format!("extra field {path}.{k}")),
                }
            }
        }
        (Value::Array(e), Value::Array(a)) => {
            if let Some(first) = e.first() {
                for av in a {
                    extras(first, av, &format!("{path}[]"), leave, out);
                }
            }
        }
        _ => {}
    }
}

const ITEMS: &[&str] = &[
    ".books[]",
    ".libraryItems[]",
    ".entities[]",
    ".items[]",
    ".book[]",
];

fn same(prefix: &str, got: &Value, skip: &[&str], leave: &[&str]) {
    let c = capture(prefix);
    let mut p = superset(&c.body, got, skip);
    extras(&c.body, got, "", leave, &mut p);
    assert!(p.is_empty(), "{}: {p:#?}", c.file);
}

#[test]
fn series_collections_authors_and_numbers_have_the_shape_of_a_real_server() {
    let mut f = start();
    let lib = f.lib.clone();
    let list = f.get(&format!("/api/libraries/{lib}/series?limit=10&page=0"));
    same("44", &list, &[], ITEMS);
    assert_eq!(list["results"][0]["nameIgnorePrefix"], "Saga, The");
    same(
        "45",
        &f.get(&format!(
            "/api/libraries/{lib}/series?limit=1&page=0&sort=numBooks&desc=1&minified=1"
        )),
        &[],
        ITEMS,
    );
    let sid = list["results"][0]["id"].as_str().unwrap().to_string();
    same("46", &f.get(&format!("/api/series/{sid}")), &[], ITEMS);
    let p = f.get(&format!("/api/series/{sid}?include=progress"));
    same("47", &p, &[], ITEMS);
    assert_eq!(
        p["progress"]["libraryItemIdsFinished"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(p["progress"]["isFinished"], false);
    let cols = f.get(&format!("/api/libraries/{lib}/collections"));
    same("48", &cols, SKIP_FILES, ITEMS);
    let all = f.get("/api/collections");
    same("49", &all, SKIP_FILES, ITEMS);
    let cid = all["collections"][0]["id"].as_str().unwrap().to_string();
    same(
        "50",
        &f.get(&format!("/api/collections/{cid}")),
        SKIP_FILES,
        ITEMS,
    );
    same(
        "53",
        &f.get(&format!("/api/libraries/{lib}/search?q=whittier")),
        &[],
        ITEMS,
    );
    let s = f.get(&format!("/api/libraries/{lib}/search?q=saga"));
    same("52", &s, SKIP_FILES, ITEMS);
    same(
        "54",
        &f.get(&format!("/api/libraries/{lib}/filterdata")),
        &[],
        ITEMS,
    );
    same(
        "55",
        &f.get(&format!("/api/libraries/{lib}/stats")),
        &[],
        ITEMS,
    );
    same(
        "57",
        &f.get(&format!("/api/libraries/{lib}/authors")),
        &[],
        ITEMS,
    );
    let aid = f.get(&format!("/api/libraries/{lib}/authors"))["authors"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    same(
        "56",
        &f.get(&format!("/api/authors/{aid}?include=items,series")),
        &[],
        ITEMS,
    );
}

/// What the recorded server keeps for an item and Bookx has no value for: the scanned file list of the folder.
const SKIP_FILES: &[&str] = &[
    "results[].books[].media.audioFiles[].trackNumFromFilename",
    "results[].books[].media.tracks[].trackNumFromFilename",
    "collections[].books[].media.audioFiles[].trackNumFromFilename",
    "collections[].books[].media.tracks[].trackNumFromFilename",
    "books[].media.audioFiles[].trackNumFromFilename",
    "books[].media.tracks[].trackNumFromFilename",
    "series[].books[].media.audioFiles[].trackNumFromFilename",
    "series[].books[].media.tracks[].trackNumFromFilename",
    "results[].books[].media.audioFiles[].metaTags",
    "results[].books[].media.tracks[].metaTags",
    "collections[].books[].media.audioFiles[].metaTags",
    "collections[].books[].media.tracks[].metaTags",
    "books[].media.audioFiles[].metaTags",
    "books[].media.tracks[].metaTags",
    "series[].books[].media.audioFiles[].metaTags",
    "series[].books[].media.tracks[].metaTags",
    "books[].libraryFiles",
    "results[].books[].libraryFiles",
    "collections[].books[].libraryFiles",
    "book[].libraryItem.libraryFiles",
    "series[].books[].libraryFiles",
];

#[test]
fn the_home_screen_has_the_recorded_shelves_in_the_recorded_order() {
    let mut f = start();
    let lib = f.lib.clone();
    let got = f.get(&format!("/api/libraries/{lib}/personalized"));
    let c = capture("51");
    let want: Vec<&str> = c
        .body
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    let have: Vec<&str> = got
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    // the recorded library had one more finished and one more started book, so only these may differ
    for w in &want {
        assert!(have.contains(w), "shelf {w} missing in {have:?}");
    }
    assert_eq!(have, want, "same shelves, same order");
    for (e, a) in c
        .body
        .as_array()
        .unwrap()
        .iter()
        .zip(got.as_array().unwrap())
    {
        let mut p = superset(e, a, &[]);
        extras(
            e,
            a,
            "",
            &[".entities[].media", ".entities[].books[]"],
            &mut p,
        );
        // an item inside a book shelf: compare its own top-level keys
        assert!(p.is_empty(), "{}: {p:#?}", e["id"]);
    }
}

#[test]
fn a_request_without_a_limit_gets_the_total_and_an_empty_page_like_the_recorded_server() {
    let mut f = start();
    let lib = f.lib.clone();
    let l = f.get(&format!("/api/libraries/{lib}/series"));
    assert_eq!(
        (l["total"].clone(), l["results"].clone()),
        (json!(1), json!([]))
    );
    assert!(l.get("sortBy").is_none());
    let cols = f.get(&format!("/api/libraries/{lib}/collections"));
    assert_eq!(
        cols["results"].as_array().unwrap().len(),
        1,
        "collections are not paged without a limit"
    );
    let _ = &mut f;
}

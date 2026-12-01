//! The Audiobookshelf-compatible API, step 7: series, collections, the shelves of the home screen, search and the
//! numbers of the library screens. Everything is derived from the catalogue and the account's own places.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio;
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fx {
    server: ServerHandle,
}

fn start() -> Fx {
    let dir = audio::tmp();
    let mut items = vec![
        audio::item(
            1,
            "The Saga Two",
            &["Ann Author"],
            &["Audiobook", "Fantasy"],
            2,
        ),
        audio::item(
            2,
            "The Saga One",
            &["Ann Author"],
            &["Audiobook", "Fantasy", "Kids"],
            1,
        ),
        audio::item(
            3,
            "The Saga Three",
            &["Ann Author"],
            &["Audiobook", "Fantasy"],
            1,
        ),
        audio::item(4, "Lone Book", &["Bob Writer"], &["Audiobook", "Kids"], 1),
        audio::item(5, "Other Two", &["Bob Writer"], &["Audiobook", "Kids"], 1),
        audio::item(6, "Other One", &["Bob Writer"], &["Audiobook", "Kids"], 1),
    ];
    for (i, (name, n)) in [
        (0, ("The Saga", 2.0)),
        (1, ("The Saga", 1.0)),
        (2, ("The Saga", 3.0)),
        (4, ("Other", 2.5)),
        (5, ("Other", 1.0)),
    ] {
        items[i].series = name.into();
        items[i].series_index = Some(n);
    }
    let cat = audio::catalogue(&dir, items);
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"shelves".to_vec());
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

impl Fx {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

fn login(c: &mut Client, user: &str, pw: &str) -> String {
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

fn get(c: &mut Client, t: &str, path: &str) -> Value {
    let r = c.get(path, &format!("Authorization: Bearer {t}\r\n"));
    assert_eq!(r.status, 200, "{path}: {}", r.text());
    json_of(&r)
}

fn status(c: &mut Client, t: &str, path: &str) -> u16 {
    c.get(path, &format!("Authorization: Bearer {t}\r\n"))
        .status
}

fn names(list: &Value, key: &str) -> Vec<String> {
    list.as_array()
        .unwrap()
        .iter()
        .map(|v| v[key].as_str().unwrap_or("").to_string())
        .collect()
}

fn titles(books: &Value) -> Vec<String> {
    books
        .as_array()
        .unwrap()
        .iter()
        .map(|b| {
            b["media"]["metadata"]["title"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect()
}

fn item_id(c: &mut Client, t: &str, lib: &str, title: &str) -> String {
    let l = get(c, t, &format!("/api/libraries/{lib}/items?minified=1"));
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

fn lib(c: &mut Client, t: &str) -> String {
    get(c, t, "/api/libraries")["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn patch(c: &mut Client, t: &str, path: &str, body: &str) {
    c.send(format!("PATCH {path} HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer {t}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()).as_bytes()).unwrap();
    assert_eq!(c.read_response(false).unwrap().status, 200);
}

#[test]
fn series_list_their_books_in_order_with_the_sequence() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let l = lib(&mut c, &t);
    let s = get(&mut c, &t, &format!("/api/libraries/{l}/series?limit=50"));
    assert_eq!(s["total"], 2);
    assert_eq!(names(&s["results"], "name"), ["Other", "The Saga"]);
    let saga = &s["results"][1];
    assert_eq!(saga["nameIgnorePrefix"], "Saga, The");
    assert_eq!(
        titles(&saga["books"]),
        ["The Saga One", "The Saga Two", "The Saga Three"]
    );
    // the number is in the series name of each book, as the recorded server has it
    let seq: Vec<&str> = saga["books"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["media"]["metadata"]["seriesName"].as_str().unwrap())
        .collect();
    assert_eq!(seq, ["The Saga #1", "The Saga #2", "The Saga #3"]);
    assert_eq!(
        s["results"][0]["books"][1]["media"]["metadata"]["seriesName"],
        "Other #2.5"
    );
    // the series of the id, sorted and paged
    let by = get(
        &mut c,
        &t,
        &format!("/api/libraries/{l}/series?sort=numBooks&desc=1&limit=1&page=0"),
    );
    assert_eq!(
        (
            by["results"].as_array().unwrap().len(),
            by["total"].clone(),
            by["sortBy"].clone()
        ),
        (1, json!(2), json!("numBooks"))
    );
    assert_eq!(by["results"][0]["name"], "The Saga");
    assert!(
        get(
            &mut c,
            &t,
            &format!("/api/libraries/{l}/series?limit=1&page=9")
        )["results"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let one = get(
        &mut c,
        &t,
        &format!("/api/series/{}", saga["id"].as_str().unwrap()),
    );
    assert_eq!(one["name"], "The Saga");
    assert_eq!(status(&mut c, &t, "/api/series/nope"), 404);
}

#[test]
fn an_account_sees_only_the_series_and_collections_of_its_books() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let (ann, kid) = (login(&mut c, "ann", "annpw"), login(&mut c, "kid", "kidpw"));
    let l = lib(&mut c, &ann);
    let saga =
        get(&mut c, &ann, &format!("/api/libraries/{l}/series?limit=50"))["results"][1]["id"]
            .as_str()
            .unwrap()
            .to_string();
    let k = get(&mut c, &kid, &format!("/api/libraries/{l}/series?limit=50"));
    let saga_k = k["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "The Saga")
        .unwrap();
    assert_eq!(
        titles(&saga_k["books"]),
        ["The Saga One"],
        "only the book of the collection"
    );
    let fantasy = get(&mut c, &ann, "/api/collections")["collections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["name"] == "Fantasy")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    // the kid has one Fantasy book, so it sees that collection with that book only
    assert_eq!(
        titles(&get(&mut c, &kid, &format!("/api/collections/{fantasy}"))["books"]),
        ["The Saga One"]
    );
    // the series one account sees by id is the same id for the other
    let p = get(
        &mut c,
        &kid,
        &format!("/api/series/{saga}?include=progress"),
    );
    assert_eq!(p["progress"]["libraryItemIds"].as_array().unwrap().len(), 1);
}

#[test]
fn tags_are_collections_except_the_kind_tag() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let l = lib(&mut c, &t);
    let all = get(&mut c, &t, "/api/collections");
    assert_eq!(names(&all["collections"], "name"), ["Fantasy", "Kids"]);
    let kids = &all["collections"][1];
    assert_eq!(kids["books"].as_array().unwrap().len(), 4);
    assert_eq!(kids["libraryId"].as_str().unwrap(), l);
    let list = get(
        &mut c,
        &t,
        &format!("/api/libraries/{l}/collections?limit=1"),
    );
    assert_eq!(
        (
            list["total"].clone(),
            list["results"].as_array().unwrap().len()
        ),
        (json!(2), 1)
    );
    assert_eq!(
        get(
            &mut c,
            &t,
            &format!("/api/collections/{}", kids["id"].as_str().unwrap())
        )["name"],
        "Kids"
    );
    assert_eq!(status(&mut c, &t, "/api/collections/nope"), 404);
    // playlists are still empty lists
    assert_eq!(get(&mut c, &t, "/api/playlists")["playlists"], json!([]));
}

#[test]
fn the_home_screen_has_series_shelves_and_continue_series_follows_what_was_finished() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let l = lib(&mut c, &t);
    let shelves = |c: &mut Client| get(c, &t, &format!("/api/libraries/{l}/personalized"));
    let ids = |s: &Value| names(s, "id");
    let first = shelves(&mut c);
    assert!(ids(&first).contains(&"recent-series".to_string()));
    assert!(
        !ids(&first).contains(&"continue-series".to_string()),
        "nothing finished yet"
    );
    let recent = first
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "recent-series")
        .unwrap();
    assert_eq!(recent["type"], "series");
    assert_eq!(recent["entities"][0]["name"], "Other");
    // finish book one of the saga: book two is next
    let one = item_id(&mut c, &t, &l, "The Saga One");
    patch(
        &mut c,
        &t,
        &format!("/api/me/progress/{one}"),
        r#"{"isFinished":true}"#,
    );
    let s = shelves(&mut c);
    let cont = s
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == "continue-series")
        .expect("a shelf");
    assert_eq!(titles(&cont["entities"]), ["The Saga Two"]);
    assert_eq!(
        cont["entities"][0]["media"]["metadata"]["series"]["sequence"],
        "2"
    );
    // start book two: it is the one in progress, so the series is not offered again
    let two = item_id(&mut c, &t, &l, "The Saga Two");
    patch(
        &mut c,
        &t,
        &format!("/api/me/progress/{two}"),
        r#"{"currentTime":30}"#,
    );
    assert!(!ids(&shelves(&mut c)).contains(&"continue-series".to_string()));
}

#[test]
fn search_finds_authors_narrators_series_and_tags() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let l = lib(&mut c, &t);
    let q = |c: &mut Client, text: &str| get(c, &t, &format!("/api/libraries/{l}/search?q={text}"));
    let r = q(&mut c, "saga");
    assert_eq!(
        names(
            &r["series"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s["series"].clone())
                .collect::<Vec<_>>()
                .into(),
            "name"
        ),
        ["The Saga"]
    );
    assert_eq!(r["series"][0]["books"].as_array().unwrap().len(), 3);
    assert_eq!(r["book"].as_array().unwrap().len(), 3);
    assert_eq!(
        names(&q(&mut c, "writer")["authors"], "name"),
        ["Bob Writer"]
    );
    assert_eq!(
        names(&q(&mut c, "nora")["narrators"], "name"),
        ["Nora Narrator"]
    );
    let tags = q(&mut c, "fant");
    assert_eq!(
        (
            tags["tags"][0]["name"].clone(),
            tags["tags"][0]["numItems"].clone()
        ),
        (json!("Fantasy"), json!(3))
    );
    assert_eq!(
        q(&mut c, "audiobook")["tags"],
        json!([]),
        "the kind tag is not a collection"
    );
    assert_eq!(q(&mut c, "")["series"], json!([]));
    assert_eq!(q(&mut c, "zzzz")["book"], json!([]));
}

#[test]
fn the_library_screens_know_the_series_and_the_numbers() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let l = lib(&mut c, &t);
    let fd = get(&mut c, &t, &format!("/api/libraries/{l}/filterdata"));
    assert_eq!(names(&fd["series"], "name"), ["Other", "The Saga"]);
    assert_eq!(fd["seriesCount"], 2);
    let st = get(&mut c, &t, &format!("/api/libraries/{l}/stats"));
    assert_eq!(st["totalItems"], 6);
    assert_eq!(st["longestItems"][0]["title"], "The Saga Two");
    assert_eq!(st["longestItems"][0]["duration"], 200.0);
    assert_eq!(st["authorsWithCount"][0]["count"], 3);
    // a filter by series id gives the books of that series
    let id = fd["series"][1]["id"].as_str().unwrap();
    let b64 = base64_of(id);
    let items = get(
        &mut c,
        &t,
        &format!("/api/libraries/{l}/items?filter=series.{b64}"),
    );
    assert_eq!(items["total"], 3);
}

fn base64_of(s: &str) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = s.as_bytes();
    let mut out = String::new();
    for ch in b.chunks(3) {
        let n = (u32::from(ch[0]) << 16)
            | (u32::from(*ch.get(1).unwrap_or(&0)) << 8)
            | u32::from(*ch.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= ch.len() {
                out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

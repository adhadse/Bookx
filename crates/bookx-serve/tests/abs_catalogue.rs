//! The Audiobookshelf-compatible API, step 2: libraries, items, covers, shelves, per-account filtering.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use bookx_core::contracts::AudioCatalogue;
use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::MemoryTokens;
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio::{self, PNG};
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fx {
    server: ServerHandle,
    dir: std::path::PathBuf,
}

impl Fx {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
}

impl Drop for Fx {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.dir).ok();
    }
}

fn start(make: impl FnOnce(&std::path::Path) -> Vec<bookx_core::contracts::AudioItem>) -> Fx {
    let dir = audio::tmp();
    let cat: Arc<AudioCatalogue> = audio::catalogue(&dir, make(&dir));
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"cat-secret".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.abs = Some(Arc::new(abs));
    cfg.threads = 4;
    Fx {
        server: Server::start(cfg).unwrap(),
        dir,
    }
}

fn books() -> Vec<bookx_core::contracts::AudioItem> {
    let mut b = vec![
        audio::item(
            1,
            "The Hobbit",
            &["J R R Tolkien"],
            &["Audiobook", "Fantasy"],
            3,
        ),
        audio::item(2, "Emma", &["Jane Austen"], &["Audiobook", "Kids"], 2),
        audio::item(
            3,
            "Alice in Wonderland",
            &["Lewis Carroll"],
            &["Audiobook", "Kids"],
            1,
        ),
        audio::item(4, "Zeno", &["Jane Austen"], &["Audiobook"], 1),
    ];
    b[0].series = "Middle-earth".into();
    b[0].series_index = Some(1.0);
    b
}

fn login(c: &mut Client, user: &str, pw: &str) -> String {
    let r = c.post(
        "/login",
        "x-return-tokens: true\r\n",
        &json!({"username": user, "password": pw}).to_string(),
    );
    assert_eq!(r.status, 200);
    json_of(&r)["user"]["accessToken"]
        .as_str()
        .unwrap()
        .to_string()
}

fn json_of(r: &Resp) -> Value {
    serde_json::from_slice(&r.body).unwrap_or_else(|_| panic!("not json: {}", r.text()))
}

fn get(c: &mut Client, tok: &str, path: &str) -> Resp {
    c.get(path, &format!("Authorization: Bearer {tok}\r\n"))
}

fn lib_id(c: &mut Client, tok: &str) -> String {
    json_of(&get(c, tok, "/api/libraries"))["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string()
}

fn titles(v: &Value) -> Vec<String> {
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
}

#[test]
fn the_library_is_one_and_its_id_is_the_default_library() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let l = json_of(&get(&mut c, &t, "/api/libraries"));
    assert_eq!(l["libraries"].as_array().unwrap().len(), 1);
    let lib = &l["libraries"][0];
    assert_eq!(lib["name"], "Audiobooks");
    assert_eq!(lib["mediaType"], "book");
    let id = lib["id"].as_str().unwrap();
    let again = json_of(&get(&mut c, &t, &format!("/api/libraries/{id}")));
    assert_eq!(&again, lib);
    let fd = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}?include=filterdata"),
    ));
    assert_eq!(fd["filterdata"]["bookCount"], 4);
    assert_eq!(fd["library"]["id"], id);
    assert_eq!(get(&mut c, &t, "/api/libraries/nope").status, 404);
    assert_eq!(get(&mut c, &t, "/api/libraries/nope/items").status, 404);
    // the id the login handed out is the same
    let r = c.post(
        "/api/authorize",
        &format!("Authorization: Bearer {t}\r\n"),
        "",
    );
    assert_eq!(json_of(&r)["userDefaultLibraryId"], id);
}

#[test]
fn the_list_pages_sorts_and_filters() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let base = format!("/api/libraries/{id}/items");
    // default order: by title without "The "
    let all = json_of(&get(&mut c, &t, &format!("{base}?minified=1")));
    assert_eq!(
        titles(&all),
        ["Alice in Wonderland", "Emma", "The Hobbit", "Zeno"]
    );
    assert_eq!(
        (all["total"].as_u64(), all["minified"].as_bool()),
        (Some(4), Some(true))
    );
    let desc = json_of(&get(
        &mut c,
        &t,
        &format!("{base}?sort=media.metadata.title&desc=1"),
    ));
    assert_eq!(titles(&desc)[0], "Zeno");
    assert_eq!(desc["sortDesc"], true);
    let p0 = json_of(&get(
        &mut c,
        &t,
        &format!("{base}?limit=3&page=0&minified=1"),
    ));
    let p1 = json_of(&get(
        &mut c,
        &t,
        &format!("{base}?limit=3&page=1&minified=1"),
    ));
    assert_eq!((titles(&p0).len(), titles(&p1).len()), (3, 1));
    assert_eq!(
        (
            p1["offset"].as_u64(),
            p1["limit"].as_u64(),
            p1["page"].as_u64()
        ),
        (Some(3), Some(3), Some(1))
    );
    assert_eq!(titles(&p1), ["Zeno"]);
    let past = json_of(&get(&mut c, &t, &format!("{base}?limit=3&page=9")));
    assert!(titles(&past).is_empty() && past["total"] == 4);
    let by_added = json_of(&get(&mut c, &t, &format!("{base}?sort=addedAt&desc=1")));
    assert_eq!(titles(&by_added)[0], "Zeno");
    let by_author = json_of(&get(
        &mut c,
        &t,
        &format!("{base}?sort=media.metadata.authorName"),
    ));
    assert_eq!(titles(&by_author)[0], "Emma");
    let by_dur = json_of(&get(
        &mut c,
        &t,
        &format!("{base}?sort=media.duration&desc=true"),
    ));
    assert_eq!(titles(&by_dur)[0], "The Hobbit");
    // filters: author by id, narrator, tag
    let authors = json_of(&get(&mut c, &t, &format!("/api/libraries/{id}/authors")));
    let jane = authors["authors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "Jane Austen")
        .unwrap();
    assert_eq!(jane["numBooks"], 2);
    use base64::Engine;
    let b64 = |s: &str| base64::engine::general_purpose::STANDARD.encode(s);
    let enc = |s: &str| {
        s.replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D")
    };
    let q = format!(
        "{base}?filter=authors.{}",
        enc(&b64(jane["id"].as_str().unwrap()))
    );
    assert_eq!(titles(&json_of(&get(&mut c, &t, &q))), ["Emma", "Zeno"]);
    let q = format!("{base}?filter=tags.{}", enc(&b64("fantasy")));
    assert_eq!(titles(&json_of(&get(&mut c, &t, &q))), ["The Hobbit"]);
    let q = format!("{base}?filter=narrators.{}", enc(&b64("Nora Narrator")));
    assert_eq!(json_of(&get(&mut c, &t, &q))["total"], 4);
    let q = format!("{base}?filter=progress.{}", enc(&b64("finished")));
    assert_eq!(json_of(&get(&mut c, &t, &q))["total"], 0);
    // hostile numbers do not panic
    for q in [
        "limit=-1",
        "limit=abc",
        "page=-5",
        "limit=99999999999999999999&page=99999999999999999999",
        "sort=%00",
        "filter=%00",
        "desc=maybe",
    ] {
        assert_eq!(get(&mut c, &t, &format!("{base}?{q}")).status, 200, "{q}");
    }
}

#[test]
fn a_big_page_is_capped_and_says_so() {
    let f = start(|_| {
        (0..30u64)
            .map(|i| audio::item(i + 1, &format!("B{i:03}"), &["A"], &[], 1))
            .collect()
    });
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let v = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/items?limit=0"),
    ));
    assert_eq!(
        v["results"].as_array().unwrap().len(),
        30,
        "limit=0 is all of them"
    );
    let v = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/items?limit=1000000"),
    ));
    assert_eq!(v["results"].as_array().unwrap().len(), 30);
    assert_eq!(
        v["limit"].as_u64(),
        Some(5000),
        "the limit that was applied"
    );
}

#[test]
fn an_item_is_expanded_with_tracks_chapters_and_no_path() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let list = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/items?minified=1"),
    ));
    let hobbit = list["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["media"]["metadata"]["title"] == "The Hobbit")
        .unwrap()
        .clone();
    let iid = hobbit["id"].as_str().unwrap();
    assert_eq!(hobbit["media"]["metadata"]["seriesName"], "Middle-earth #1");
    assert_eq!(
        hobbit["media"]["metadata"]["authorNameLF"],
        "Tolkien, J R R"
    );
    assert_eq!(hobbit["media"]["numTracks"], 3);
    assert_eq!(hobbit["media"]["duration"], 300.0);
    let full = get(&mut c, &t, &format!("/api/items/{iid}?expanded=1"));
    assert_eq!(full.status, 200);
    let v = json_of(&full);
    let tracks = v["media"]["tracks"].as_array().unwrap();
    assert_eq!(tracks.len(), 3);
    let inos: std::collections::HashSet<&str> =
        tracks.iter().map(|t| t["ino"].as_str().unwrap()).collect();
    assert_eq!(inos.len(), 3, "a file id per track");
    assert_eq!(tracks[1]["startOffset"], 100.0);
    assert_eq!(tracks[1]["index"], 2);
    assert_eq!(tracks[1]["mimeType"], "audio/mpeg");
    assert_eq!(
        tracks[1]["contentUrl"],
        format!(
            "/api/items/{iid}/file/{}",
            tracks[1]["ino"].as_str().unwrap()
        )
    );
    assert_eq!(v["media"]["chapters"][2]["start"], 200.0);
    assert_eq!(v["media"]["chapters"][2]["end"], 300.0);
    assert_eq!(v["media"]["metadata"]["series"][0]["sequence"], "1");
    assert_eq!(
        v["media"]["metadata"]["authors"][0]["name"],
        "J R R Tolkien"
    );
    // not expanded: no tracks
    let plain = json_of(&get(&mut c, &t, &format!("/api/items/{iid}")));
    assert!(
        plain["media"].get("tracks").is_none()
            && plain["media"]["audioFiles"].as_array().unwrap().len() == 3
    );
    // nothing of the file system leaks: not the root, not a catalogue id
    let text = full.text();
    assert!(!text.contains("/definitely"), "{text}");
    assert!(!text.contains(&f.dir.to_string_lossy().to_string()));
    // a different server secret gives different ids
    let g = {
        let dir = audio::tmp();
        let cat = audio::catalogue(&dir, books());
        let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"another".to_vec());
        abs.audio = Some(Arc::new(move || cat.clone()));
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.accounts = vec![Account::new("ann", "annpw", &[])];
        cfg.abs = Some(Arc::new(abs));
        Server::start(cfg).unwrap()
    };
    let mut c2 = Client::connect(g.addr());
    let t2 = login(&mut c2, "ann", "annpw");
    let id2 = lib_id(&mut c2, &t2);
    assert_ne!(id, id2);
}

#[test]
fn batch_get_returns_what_may_be_seen_and_refuses_abuse() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let list = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/items?minified=1"),
    ));
    let ids: Vec<&str> = list["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    let h = format!("Authorization: Bearer {t}\r\n");
    let r = c.post(
        "/api/items/batch/get",
        &h,
        &json!({"libraryItemIds": [ids[0], ids[1], "nope", 5]}).to_string(),
    );
    assert_eq!(r.status, 200);
    let v = json_of(&r);
    assert_eq!(
        v["libraryItems"].as_array().unwrap().len(),
        2,
        "unknown ids are skipped"
    );
    assert!(
        v["libraryItems"][0]["media"]["tracks"].is_array(),
        "expanded"
    );
    for bad in [
        "",
        "{}",
        "[]",
        "null",
        r#"{"libraryItemIds":"x"}"#,
        r#"{"libraryItemIds":{"a":1}}"#,
    ] {
        assert_eq!(c.post("/api/items/batch/get", &h, bad).status, 400, "{bad}");
    }
    let many: Vec<String> = (0..1001).map(|i| format!("x{i}")).collect();
    assert_eq!(
        c.post(
            "/api/items/batch/get",
            &h,
            &json!({"libraryItemIds": many}).to_string()
        )
        .status,
        400
    );
    assert_eq!(c.post("/api/items/batch/get", "", "{}").status, 401);
}

#[test]
fn an_account_never_sees_what_its_collections_do_not_allow() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let ann = login(&mut c, "ann", "annpw");
    let kid = login(&mut c, "kid", "kidpw");
    let id = lib_id(&mut c, &ann);
    let all = json_of(&get(
        &mut c,
        &ann,
        &format!("/api/libraries/{id}/items?minified=1"),
    ));
    let hobbit = all["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["media"]["metadata"]["title"] == "The Hobbit")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let emma = all["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["media"]["metadata"]["title"] == "Emma")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let k = json_of(&get(
        &mut c,
        &kid,
        &format!("/api/libraries/{id}/items?minified=1"),
    ));
    assert_eq!(titles(&k), ["Alice in Wonderland", "Emma"]);
    assert_eq!(k["total"], 2);
    // every route answers 404 for the book outside the collection, as for one that does not exist
    for p in [
        format!("/api/items/{hobbit}"),
        format!("/api/items/{hobbit}?expanded=1"),
        format!("/api/items/{hobbit}/cover"),
        format!("/api/items/{}", "0".repeat(36)),
    ] {
        assert_eq!(get(&mut c, &kid, &p).status, 404, "{p}");
    }
    assert_eq!(get(&mut c, &kid, &format!("/api/items/{emma}")).status, 200);
    let h = format!("Authorization: Bearer {kid}\r\n");
    let b = json_of(&c.post(
        "/api/items/batch/get",
        &h,
        &json!({"libraryItemIds": [hobbit, emma]}).to_string(),
    ));
    assert_eq!(b["libraryItems"].as_array().unwrap().len(), 1);
    // authors, narrators, shelves, search, stats and filter data count only what is visible
    let a = json_of(&get(&mut c, &kid, &format!("/api/libraries/{id}/authors")));
    let names: Vec<&str> = a["authors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Jane Austen", "Lewis Carroll"]);
    assert_eq!(a["authors"][0]["numBooks"], 1, "Zeno is not the kid's");
    let s = json_of(&get(
        &mut c,
        &kid,
        &format!("/api/libraries/{id}/search?q=hobbit"),
    ));
    assert!(s["book"].as_array().unwrap().is_empty());
    let st = json_of(&get(&mut c, &kid, &format!("/api/libraries/{id}/stats")));
    assert_eq!(st["totalItems"], 2);
    let p = json_of(&get(
        &mut c,
        &kid,
        &format!("/api/libraries/{id}/personalized"),
    ));
    assert!(!p.to_string().contains("The Hobbit") && !p.to_string().contains("Tolkien"));
    let fd = json_of(&get(
        &mut c,
        &kid,
        &format!("/api/libraries/{id}/filterdata"),
    ));
    assert_eq!(fd["bookCount"], 2);
    // an author only the other account's books have
    let ann_authors = json_of(&get(&mut c, &ann, &format!("/api/libraries/{id}/authors")));
    let tolkien = ann_authors["authors"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["name"] == "J R R Tolkien")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        get(&mut c, &kid, &format!("/api/authors/{tolkien}")).status,
        404
    );
    assert_eq!(
        get(
            &mut c,
            &ann,
            &format!("/api/authors/{tolkien}?include=items")
        )
        .status,
        200
    );
}

#[test]
fn covers_are_the_original_image_and_only_images() {
    let f = start(|dir| {
        std::fs::create_dir_all(dir.join("covers")).unwrap();
        std::fs::write(dir.join("covers/a.png"), PNG).unwrap();
        std::fs::write(
            dir.join("covers/page.html"),
            b"<html><script>alert(1)</script>",
        )
        .unwrap();
        std::fs::write(dir.join("secret.txt"), b"secret").unwrap();
        let mut b = books();
        b[0].cover = Some("covers/a.png".into());
        b[1].cover = Some("covers/page.html".into());
        b[2].cover = Some("../outside.png".into());
        b[3].cover = Some("secret.txt".into());
        b
    });
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let list = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/items?minified=1"),
    ));
    let by = |title: &str| {
        list["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["media"]["metadata"]["title"] == title)
            .unwrap()
            .clone()
    };
    let hobbit = by("The Hobbit");
    assert!(
        hobbit["media"]["coverPath"].is_string(),
        "says there is a cover"
    );
    assert!(by("Emma")["media"]["coverPath"].is_string());
    let hid = hobbit["id"].as_str().unwrap();
    let r = get(
        &mut c,
        &t,
        &format!("/api/items/{hid}/cover?width=400&format=jpeg"),
    );
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("image/png"));
    assert_eq!(r.body, PNG, "no resizing: the original bytes");
    assert_eq!(r.header("x-content-type-options"), Some("nosniff"));
    // a cover needs no login, as in Audiobookshelf: the official app and Voice ask for it without a token; a token in the
    // query, a wrong one and none give the same answer
    let r = c.get(&format!("/api/items/{hid}/cover?token={t}"), "");
    assert_eq!(r.status, 200);
    assert_eq!(c.get(&format!("/api/items/{hid}/cover"), "").status, 200);
    assert_eq!(
        c.get(&format!("/api/items/{hid}/cover?token=bad"), "")
            .status,
        200
    );
    // a range of the cover
    let r = c.get(
        &format!("/api/items/{hid}/cover"),
        &format!("Authorization: Bearer {t}\r\nRange: bytes=0-7\r\n"),
    );
    assert_eq!(r.status, 206);
    // not an image, outside the library, wrong file: all 404, nothing served
    for title in ["Emma", "Alice in Wonderland", "Zeno"] {
        let i = by(title)["id"].as_str().unwrap().to_string();
        let r = get(&mut c, &t, &format!("/api/items/{i}/cover"));
        assert_eq!(r.status, 404, "{title}");
        assert!(!r.text().contains("secret") && !r.text().contains("script"));
    }
}

#[test]
fn an_item_without_a_cover_has_none() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let list = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/items?minified=1"),
    ));
    let i = list["results"][0]["id"].as_str().unwrap();
    assert!(list["results"][0]["media"]["coverPath"].is_null());
    assert_eq!(
        get(&mut c, &t, &format!("/api/items/{i}/cover")).status,
        404
    );
}

#[test]
fn the_home_screen_has_the_shelves_of_a_real_server_and_an_empty_library_has_none() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let p = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/personalized"),
    ));
    let ids: Vec<&str> = p
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "recently-added",
            "recent-series",
            "discover",
            "newest-authors"
        ]
    );
    assert_eq!(
        p[0]["entities"][0]["media"]["metadata"]["title"], "Zeno",
        "newest first"
    );
    assert_eq!(p[3]["type"], "authors");
    assert_eq!(p[1]["type"], "series");
    let e = start(|_| vec![]);
    let mut c = Client::connect(e.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    assert_eq!(
        json_of(&get(
            &mut c,
            &t,
            &format!("/api/libraries/{id}/personalized")
        )),
        json!([])
    );
    assert_eq!(
        json_of(&get(&mut c, &t, &format!("/api/libraries/{id}/items")))["total"],
        0
    );
}

#[test]
fn playlists_are_valid_and_empty_and_search_finds_books() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let v = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/playlists?limit=10"),
    ));
    assert_eq!(v["results"], json!([]));
    assert_eq!(v["total"], 0);
    let col = json_of(&get(&mut c, &t, "/api/collections"));
    assert_eq!(col["collections"].as_array().unwrap().len(), 2);
    assert_eq!(
        json_of(&get(&mut c, &t, "/api/playlists")),
        json!({"playlists": []})
    );
    let n = json_of(&get(&mut c, &t, &format!("/api/libraries/{id}/narrators")));
    assert_eq!(n["narrators"][0]["numBooks"], 4);
    let s = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/search?q=hobb"),
    ));
    assert_eq!(s["book"].as_array().unwrap().len(), 1);
    assert_eq!(s["book"][0]["matchKey"], "title");
    let s = json_of(&get(
        &mut c,
        &t,
        &format!("/api/libraries/{id}/search?q=austen"),
    ));
    assert_eq!(s["book"].as_array().unwrap().len(), 2);
    assert_eq!(
        json_of(&get(&mut c, &t, &format!("/api/libraries/{id}/search")))["book"],
        json!([])
    );
    assert_eq!(
        get(&mut c, &t, &format!("/api/libraries/{id}/unknown")).status,
        404
    );
}

#[test]
fn nothing_is_served_without_a_login_or_without_a_catalogue() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    for p in [
        "/api/libraries",
        "/api/libraries/x",
        "/api/libraries/x/items",
        "/api/items/x",
        "/api/collections",
        "/api/authors/x",
    ] {
        assert_eq!(c.get(p, "").status, 401, "{p}");
    }
    // no provider: an empty list of libraries
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"s".to_vec());
    abs.audio = None;
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![Account::new("ann", "annpw", &[])];
    cfg.abs = Some(Arc::new(abs));
    let s = Server::start(cfg).unwrap();
    let mut c = Client::connect(s.addr());
    let t = login(&mut c, "ann", "annpw");
    assert_eq!(
        json_of(&get(&mut c, &t, "/api/libraries")),
        json!({"libraries": []})
    );
    assert_eq!(get(&mut c, &t, "/api/items/x").status, 404);
}

#[test]
fn mutating_routes_do_not_exist() {
    let f = start(|_| books());
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = lib_id(&mut c, &t);
    let h = format!("Authorization: Bearer {t}\r\n");
    for (m, p) in [
        ("DELETE", format!("/api/libraries/{id}")),
        ("POST", format!("/api/libraries/{id}/match")),
        ("PATCH", "/api/items/x/media".to_string()),
        ("DELETE", "/api/items/x".to_string()),
        ("POST", "/api/items/batch/delete".to_string()),
        ("POST", "/api/upload".to_string()),
        ("POST", format!("/api/libraries/{id}/items")),
    ] {
        let raw = format!("{m} {p} HTTP/1.1\r\nHost: x\r\n{h}Content-Length: 2\r\n\r\n{{}}");
        let r = common::once(f.addr(), raw.as_bytes()).unwrap();
        assert_eq!(r.status, 404, "{m} {p}");
    }
}

//! Layer A of the Audiobookshelf test plan: the recorded exchanges of a real server (2.38.0) against
//! Bookx. Step 1 covers `ping`, `status`, `login`, `authorize`, `refresh`, `me` and `logout`.

mod common;

use std::sync::Arc;

use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::MemoryTokens;
use bookx_serve::accounts::Account;
use bookx_serve::http::{Request, Response};
use bookx_serve::server::{LibrarySnapshot, ServerConfig, handle};
use common::conformance::{Capture, capture, superset};
use serde_json::Value;

fn common_listen() -> bookx_serve::abs::memory::MemoryListen {
    bookx_serve::abs::memory::MemoryListen::new()
}

struct Bench {
    cfg: ServerConfig,
}

impl Bench {
    fn new() -> Bench {
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.accounts = vec![Account::new("root", "pw-for-test", &[])];
        let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"conformance".to_vec());
        let dir = common::audio::tmp();
        std::fs::write(dir.join("cover.png"), common::audio::PNG).unwrap();
        let mut it = common::audio::real_item(&dir, 7, "LibriVox Weekly Poetry", &[], &[3000; 4]);
        it.authors = vec!["John Greenleaf Whittier".into()];
        it.narrator = String::new();
        it.cover = None;
        let cat = common::audio::catalogue(&dir, vec![it]);
        abs.audio = Some(Arc::new(move || cat.clone()));
        abs.listen = Some(Arc::new(common_listen()));
        cfg.abs = Some(Arc::new(abs));
        Bench { cfg }
    }

    fn token(&self) -> String {
        let login = self.replay(&capture("03"), None, None);
        let body: Value = serde_json::from_slice(&login.body).unwrap();
        body["user"]["accessToken"].as_str().unwrap().to_string()
    }

    /// `<idN>` placeholders of the recorded request become the ids Bookx made.
    fn replay_ids(&self, c: &Capture, token: &str, ids: &[(&str, &str)]) -> Response {
        let mut c = c.clone();
        for (k, v) in ids {
            c.path = c.path.replace(k, v);
            if !c.request_body.is_null() {
                c.request_body =
                    serde_json::from_str(&c.request_body.to_string().replace(k, v)).unwrap();
            }
        }
        self.replay(&c, Some(token), None)
    }

    fn ids(&self, token: &str) -> (String, String) {
        let get = |p: &str| {
            let r = handle(
                &self.cfg,
                &Request::new("GET", p).with_header("authorization", &format!("Bearer {token}")),
            );
            serde_json::from_slice::<Value>(&r.body).unwrap()
        };
        let lib = get("/api/libraries")["libraries"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let item = get(&format!("/api/libraries/{lib}/items"))["results"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        (lib, item)
    }

    /// Sends what the capture sent (secrets filled in) and returns the answer.
    fn replay(&self, c: &Capture, token: Option<&str>, refresh: Option<&str>) -> Response {
        let mut req = Request::new(&c.method, &c.path);
        for (k, v) in &c.request_headers {
            let v = if v == "<JWT>" {
                refresh.unwrap_or("")
            } else {
                v
            };
            req = req.with_header(k, v);
        }
        if let Some(t) = token {
            req = req.with_header("authorization", &format!("Bearer {t}"));
        }
        if !c.request_body.is_null() {
            let mut b = c.request_body.to_string();
            b = b.replace("<PASSWORD>", "pw-for-test");
            if let Some(r) = refresh {
                b = b.replace("<JWT>", r);
            }
            req = req.with_body(b.as_bytes());
        }
        handle(&self.cfg, &req)
    }
}

fn check(c: &Capture, r: &Response, skip: &[&str]) {
    assert_eq!(r.status, c.status, "{}: status", c.file);
    let main = |s: &str| s.split(';').next().unwrap_or("").trim().to_string();
    assert_eq!(
        main(r.header("content-type").unwrap_or("")),
        main(&c.content_type),
        "{}: content type",
        c.file
    );
    if c.body.is_object() {
        let got: Value = serde_json::from_slice(&r.body).expect("json");
        let problems = superset(&c.body, &got, skip);
        assert!(problems.is_empty(), "{}: {problems:?}", c.file);
    }
}

#[test]
fn ping_status_login_authorize_refresh_me_and_logout_match_a_real_server() {
    let b = Bench::new();
    check(&capture("01"), &b.replay(&capture("01"), None, None), &[]);
    check(&capture("02"), &b.replay(&capture("02"), None, None), &[]);

    let login = b.replay(&capture("03"), None, None);
    // the recorded user is the `root` user of a real server: its `type` is a string in both
    check(&capture("03"), &login, &[]);
    let body: Value = serde_json::from_slice(&login.body).unwrap();
    let access = body["user"]["accessToken"].as_str().unwrap().to_string();
    let refresh = body["user"]["refreshToken"].as_str().unwrap().to_string();

    // Bookx's own tokens are not the legacy kind, so the "old token" flag stays out
    check(
        &capture("04"),
        &b.replay(&capture("04"), Some(&access), None),
        &["user.isOldToken"],
    );
    check(
        &capture("17"),
        &b.replay(&capture("17"), Some(&access), None),
        &[],
    );
    check(
        &capture("06"),
        &b.replay(&capture("06"), None, Some(&refresh)),
        &[],
    );
    check(
        &capture("43"),
        &b.replay(&capture("43"), Some(&access), Some(&refresh)),
        &[],
    );
}

#[test]
fn the_user_object_has_every_field_clients_read() {
    // Voice and the official app read these from the login payload; a strict client (aioaudiobookshelf)
    // requires the permission flags too
    let b = Bench::new();
    let r = b.replay(&capture("03"), None, None);
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    for f in [
        "id",
        "username",
        "type",
        "token",
        "mediaProgress",
        "bookmarks",
        "isActive",
        "isLocked",
        "createdAt",
        "permissions",
        "librariesAccessible",
        "itemTagsSelected",
        "hasOpenIDLink",
        "seriesHideFromContinueListening",
        "accessToken",
        "refreshToken",
    ] {
        assert!(v["user"].get(f).is_some(), "user.{f}");
    }
    for f in [
        "download",
        "update",
        "delete",
        "upload",
        "accessAllLibraries",
        "accessAllTags",
    ] {
        assert!(v["user"]["permissions"][f].is_boolean(), "permissions.{f}");
    }
}

#[test]
fn the_comparison_itself_works() {
    use serde_json::json;
    let rec = json!({"a": 1, "b": {"c": "x", "d": null}, "l": [{"k": true}]});
    assert!(
        common::conformance::superset(
            &rec,
            &json!({"a": 2.5, "b": {"c": "y", "d": 5, "z": 1}, "l": [], "extra": 1}),
            &[]
        )
        .is_empty()
    );
    assert!(
        common::conformance::superset(
            &rec,
            &json!({"a": 2, "b": {"c": "y", "d": null}, "l": [{"k": false, "m": 1}]}),
            &[]
        )
        .is_empty()
    );
    let bad =
        common::conformance::superset(&rec, &json!({"a": "1", "b": {}, "l": [{"k": 1}]}), &[]);
    assert_eq!(
        bad,
        vec![
            "a: expected number, got string",
            "missing field b.c",
            "missing field b.d",
            "l[].k: expected bool, got number"
        ]
    );
    assert!(
        common::conformance::superset(
            &rec,
            &json!({"a": 1, "b": {"c": "x", "d": 1}, "l": [{}]}),
            &["l[].k"]
        )
        .is_empty()
    );
}

/// Fields of the recorded real server that Bookx does not have a value for (each with the reason).
const SKIP_ITEM: &[&str] = &[
    // the real server numbers files from their names; Bookx has no such number
    "media.audioFiles[].trackNumFromFilename",
    "media.tracks[].trackNumFromFilename",
    "media.audioFiles[].metaTags.tagAlbum",
    "media.audioFiles[].metaTags.tagArtist",
    "media.audioFiles[].metaTags.tagTitle",
    "media.audioFiles[].metaTags.tagEncoder",
    "media.tracks[].metaTags.tagAlbum",
    "media.tracks[].metaTags.tagArtist",
    "media.tracks[].metaTags.tagTitle",
    "media.tracks[].metaTags.tagEncoder",
];

#[test]
fn libraries_items_shelves_and_empty_lists_match_a_real_server() {
    let b = Bench::new();
    let t = b.token();
    let (lib, item) = b.ids(&t);
    let ids = [("<id5>", lib.as_str()), ("<id3>", item.as_str())];
    for n in ["07", "08", "09", "10", "12", "13", "15", "16", "21", "22"] {
        let c = capture(n);
        let r = b.replay_ids(&c, &t, &ids);
        check(&c, &r, SKIP_ITEM);
    }
    // personalized: the real answer is an array of shelves
    let c = capture("11");
    let r = b.replay_ids(&c, &t, &ids);
    assert_eq!(r.status, 200);
    let got: Value = serde_json::from_slice(&r.body).unwrap();
    for (e, a) in c
        .body
        .as_array()
        .unwrap()
        .iter()
        .zip(got.as_array().unwrap())
    {
        let p = superset(e, a, SKIP_ITEM);
        assert!(p.is_empty(), "{p:?}");
    }
    // authors
    let c = capture("14");
    let r = b.replay_ids(&c, &t, &ids);
    check(&c, &r, &[]);
    // a book without a cover: 404 with a plain text body, like the real server
    let c = capture("24");
    let r = b.replay_ids(&c, &t, &ids);
    check(&c, &r, &[]);
}

#[test]
fn the_expanded_item_has_every_field_aioaudiobookshelf_requires() {
    let b = Bench::new();
    let t = b.token();
    let (lib, item) = b.ids(&t);
    let c = capture("22");
    let r = b.replay_ids(&c, &t, &[("<id5>", &lib), ("<id3>", &item)]);
    let v: Value = serde_json::from_slice(&r.body).unwrap();
    let track = &v["media"]["tracks"][0];
    for f in [
        "index",
        "ino",
        "metadata",
        "duration",
        "mimeType",
        "title",
        "startOffset",
        "contentUrl",
        "codec",
        "bitRate",
        "channels",
        "format",
    ] {
        assert!(!track[f].is_null(), "tracks[0].{f}");
    }
    assert!(track["duration"].is_f64() || track["duration"].is_number());
    assert!(v["media"]["chapters"][0]["id"].is_number());
}

/// The progress, session and bookmark exchanges, in the order they were recorded.
#[test]
fn progress_sessions_and_bookmarks_match_a_real_server() {
    let b = Bench::new();
    let t = b.token();
    let (lib, item) = b.ids(&t);
    let ids = [("<id5>", lib.as_str()), ("<id3>", item.as_str())];
    let run = |n: &str, skip: &[&str]| {
        let c = capture(n);
        let r = b.replay_ids(&c, &t, &ids);
        check(&c, &r, skip);
        r
    };
    run("18", &[]); // nothing in progress yet
    assert_eq!(
        b.replay_ids(&capture("30"), &t, &ids).status,
        404,
        "no place yet is a 404 as on a real server"
    );
    // set a place, then read it back in every shape the real server answered
    run("34", &[]); // PATCH progress: 200 with the text OK
    run("30", &[]);
    run("33", &[]);
    run("19", &[]);
    run("17", &[]);
    run("35", &[]); // mark finished
    run("32", &[]);
    run("36", &[]); // batch update
    run("37", &[]); // a local session
    run("38", &[]); // local-all with no sessions
    run("39", &[]); // a bookmark
    run("40", &[]);
    run("41", &[]);
    run("42", &[]); // DELETE of an unknown progress id: 404 plain text
}

/// Playing: the session, the ranged file reads, sync and close, as recorded.
#[test]
fn play_sessions_and_file_ranges_match_a_real_server() {
    let b = Bench::new();
    let t = b.token();
    let (lib, item) = b.ids(&t);
    let tracks = {
        let r = handle(
            &b.cfg,
            &Request::new("GET", &format!("/api/items/{item}?expanded=1"))
                .with_header("authorization", &format!("Bearer {t}")),
        );
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        v["media"]["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["ino"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let base = [
        ("<id5>", lib.as_str()),
        ("<id3>", item.as_str()),
        ("117827246", tracks[0].as_str()),
    ];
    let c = capture("25");
    let r = b.replay_ids(&c, &t, &base);
    check(
        &c,
        &r,
        &[
            "libraryItem.media.audioFiles[].trackNumFromFilename",
            "libraryItem.media.audioFiles[].metaTags.tagAlbum",
            "libraryItem.media.audioFiles[].metaTags.tagArtist",
            "libraryItem.media.audioFiles[].metaTags.tagTitle",
            "libraryItem.media.audioFiles[].metaTags.tagEncoder",
            "libraryItem.media.tracks[].trackNumFromFilename",
            "libraryItem.media.tracks[].metaTags.tagAlbum",
            "libraryItem.media.tracks[].metaTags.tagArtist",
            "libraryItem.media.tracks[].metaTags.tagTitle",
            "libraryItem.media.tracks[].metaTags.tagEncoder",
            "audioTracks[].trackNumFromFilename",
            "audioTracks[].metaTags.tagAlbum",
            "audioTracks[].metaTags.tagArtist",
            "audioTracks[].metaTags.tagTitle",
            "audioTracks[].metaTags.tagEncoder",
            "deviceInfo.ipAddress",
        ],
    );
    let sid = serde_json::from_slice::<Value>(&r.body).unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let with_session = [base[0], base[1], base[2], ("<id8>", sid.as_str())];
    for n in ["27", "28"] {
        let c = capture(n);
        let r = b.replay_ids(&c, &t, &with_session);
        assert_eq!(r.status, 206, "{}", c.file);
        assert_eq!(r.header("content-type"), Some("audio/mpeg"));
        assert_eq!(r.header("accept-ranges"), Some("bytes"));
        assert!(r.header("content-range").is_some());
    }
    for n in ["29", "31"] {
        let c = capture(n);
        check(&c, &b.replay_ids(&c, &t, &with_session), &[]);
    }
}

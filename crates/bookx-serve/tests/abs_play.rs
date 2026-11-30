//! The Audiobookshelf-compatible API, step 4: playback sessions and the audio files. Includes the
//! containment tests (a request never reaches a file outside the book) and the per-account IDOR checks.

mod common;

use std::io::{Read, Write};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bookx_core::contracts::{AudioCatalogue, ListenStore};
use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle};
use common::audio::{self, byte};
use common::{Client, Resp};
use serde_json::{Value, json};

const T0: i64 = 1_800_000_000_000;
const SIZES: [usize; 3] = [300_000, 200_000, 50_000];

struct Fx {
    server: ServerHandle,
    listen: Arc<MemoryListen>,
    abs: Arc<AbsConfig>,
    dir: std::path::PathBuf,
    clock: Arc<AtomicI64>,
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

fn start_with(
    read_only: bool,
    tweak: impl FnOnce(&std::path::Path, &mut Vec<bookx_core::contracts::AudioItem>),
) -> Fx {
    let dir = audio::tmp();
    let mut items = vec![
        audio::real_item(&dir, 1, "Alpha", &["Audiobook", "Kids"], &SIZES),
        audio::real_item(&dir, 2, "Beta", &["Audiobook"], &[1000, 2000]),
    ];
    tweak(&dir, &mut items);
    let cat: Arc<AudioCatalogue> = audio::catalogue(&dir, items);
    let listen = Arc::new(MemoryListen::new());
    let clock = Arc::new(AtomicI64::new(T0));
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"play".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(listen.clone());
    let c = clock.clone();
    abs.clock = Arc::new(move || c.load(Ordering::SeqCst));
    let abs = Arc::new(abs);
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.read_only = read_only;
    cfg.abs = Some(abs.clone());
    cfg.limits.auth_max_failures = 0;
    Fx {
        server: Server::start(cfg).unwrap(),
        listen,
        abs,
        dir,
        clock,
    }
}

fn start() -> Fx {
    start_with(false, |_, _| {})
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

fn auth(t: &str) -> String {
    format!("Authorization: Bearer {t}\r\n")
}

fn send(c: &mut Client, method: &str, t: &str, path: &str, body: &str) -> Resp {
    c.send(
        format!(
            "{method} {path} HTTP/1.1\r\nHost: x\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            auth(t),
            body.len()
        )
        .as_bytes(),
    )
    .unwrap();
    c.read_response(false).expect("response")
}

fn item_ids(c: &mut Client, t: &str, title: &str) -> String {
    let lib = json_of(&c.get("/api/libraries", &auth(t)))["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let l = json_of(&c.get(&format!("/api/libraries/{lib}/items?minified=1"), &auth(t)));
    l["results"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["media"]["metadata"]["title"] == title)
        .map(|i| i["id"].as_str().unwrap().to_string())
        .unwrap_or_default()
}

/// The `contentUrl` paths of an item's tracks.
fn urls(c: &mut Client, t: &str, id: &str) -> Vec<String> {
    json_of(&c.get(&format!("/api/items/{id}?expanded=1"), &auth(t)))["media"]["tracks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["contentUrl"].as_str().unwrap().to_string())
        .collect()
}

fn play(c: &mut Client, t: &str, id: &str, device: &str) -> Value {
    let body = json!({"deviceInfo": {"deviceId": device, "clientName": "Test App", "clientVersion": "1.0"}, "forceDirectPlay": true, "forceTranscode": false, "supportedMimeTypes": ["audio/mpeg"], "mediaPlayer": "exo-player"});
    let r = send(
        c,
        "POST",
        t,
        &format!("/api/items/{id}/play"),
        &body.to_string(),
    );
    assert_eq!(r.status, 200, "{}", r.text());
    json_of(&r)
}

#[test]
fn a_play_session_has_the_shape_of_a_real_one_and_always_direct_plays() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let s = play(&mut c, &t, &id, "dev-1");
    assert_eq!(
        (
            s["playMethod"].as_i64(),
            s["mediaType"].as_str(),
            s["libraryItemId"].as_str()
        ),
        (Some(0), Some("book"), Some(id.as_str()))
    );
    assert_eq!(s["audioTracks"].as_array().unwrap().len(), 3);
    assert_eq!(
        s["audioTracks"][0]["contentUrl"],
        urls(&mut c, &t, &id)[0].as_str()
    );
    assert_eq!(s["libraryItem"]["id"], id.as_str());
    assert_eq!(
        (
            s["currentTime"].as_f64(),
            s["startTime"].as_f64(),
            s["timeListening"].as_f64()
        ),
        (Some(0.0), Some(0.0), Some(0.0))
    );
    assert_eq!(s["deviceInfo"]["clientName"], "Test App");
    assert_eq!(s["deviceInfo"]["deviceId"], "dev-1");
    assert_eq!(s["mediaPlayer"], "exo-player");
    assert_eq!(s["displayTitle"], "Alpha");
    assert_eq!(s["serverVersion"], "2.38.0");
    assert_eq!(
        s["dayOfWeek"],
        "Sunday".replace("Sunday", s["dayOfWeek"].as_str().unwrap())
    );
    assert!(s["date"].as_str().unwrap().len() == 10);
    // a transcode request is answered with the original files, there is no HLS
    let body = json!({"deviceInfo": {"deviceId": "d2"}, "forceTranscode": true, "supportedMimeTypes": ["audio/flac"]});
    let r = json_of(&send(
        &mut c,
        "POST",
        &t,
        &format!("/api/items/{id}/play"),
        &body.to_string(),
    ));
    assert_eq!(r["playMethod"], 0);
    assert!(!r.to_string().contains("/hls/"));
    for p in [
        "/hls/x/output.m3u8",
        "/public/session/x/track/1",
        &format!("/api/items/{id}/play"),
    ] {
        let r = c.get(p, &auth(&t));
        assert!(matches!(r.status, 404 | 401), "{p}: {}", r.status);
    }
    // an empty body is fine, nonsense is not
    assert_eq!(
        send(&mut c, "POST", &t, &format!("/api/items/{id}/play"), "").status,
        200
    );
    for bad in ["[]", "null", "{", "5"] {
        assert_eq!(
            send(&mut c, "POST", &t, &format!("/api/items/{id}/play"), bad).status,
            400,
            "{bad}"
        );
    }
    assert_eq!(
        send(&mut c, "POST", &t, "/api/items/nope/play", "{}").status,
        404
    );
}

#[test]
fn sync_and_close_move_the_place_and_keep_the_session_log() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let s = play(&mut c, &t, &id, "dev-1");
    let sid = s["id"].as_str().unwrap().to_string();
    f.clock.store(T0 + 30_000, Ordering::SeqCst);
    let r = send(
        &mut c,
        "POST",
        &t,
        &format!("/api/session/{sid}/sync"),
        r#"{"currentTime":30.5,"timeListened":30,"duration":300}"#,
    );
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    let p = json_of(&c.get(&format!("/api/me/progress/{id}"), &auth(&t)));
    assert_eq!(
        (p["currentTime"].as_f64(), p["lastUpdate"].as_i64()),
        (Some(30.5), Some(T0 + 30_000))
    );
    let g = json_of(&c.get(&format!("/api/session/{sid}"), &auth(&t)));
    assert_eq!(
        (g["currentTime"].as_f64(), g["timeListening"].as_f64()),
        (Some(30.5), Some(30.0))
    );
    // a sync without numbers (Voice's heartbeat can be empty) is fine and changes no place
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/session/{sid}/sync"),
            "{}"
        )
        .status,
        200
    );
    assert_eq!(
        json_of(&c.get(&format!("/api/me/progress/{id}"), &auth(&t)))["currentTime"],
        30.5
    );
    // the log row is the listening session
    let row = f.listen.session("ann", &sid).unwrap();
    assert_eq!(
        (
            row.listened_ms,
            row.end_pos_ms,
            row.start_pos_ms,
            row.source.as_str(),
            row.device.as_str()
        ),
        (30_000, 30_500, 0, "play", "Test App")
    );
    // close with a last position
    f.clock.store(T0 + 61_000, Ordering::SeqCst);
    let r = send(
        &mut c,
        "POST",
        &t,
        &format!("/api/session/{sid}/close"),
        r#"{"currentTime":61,"timeListened":31,"duration":300}"#,
    );
    assert_eq!(r.status, 200);
    assert_eq!(f.listen.state("ann", 1).unwrap().position_ms, 61_000);
    assert_eq!(f.listen.session("ann", &sid).unwrap().listened_ms, 61_000);
    assert_eq!(
        c.get(&format!("/api/session/{sid}"), &auth(&t)).status,
        404,
        "closed"
    );
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/session/{sid}/close"),
            "{}"
        )
        .status,
        404
    );
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/session/{sid}/sync"),
            "{}"
        )
        .status,
        404
    );
    // the next play resumes there
    let s2 = play(&mut c, &t, &id, "dev-1");
    assert_eq!(
        (s2["startTime"].as_f64(), s2["currentTime"].as_f64()),
        (Some(61.0), Some(61.0))
    );
    // Voice closes with an empty body: only the end of the session
    let sid2 = s2["id"].as_str().unwrap();
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/session/{sid2}/close"),
            "{}"
        )
        .status,
        200
    );
    assert_eq!(f.listen.state("ann", 1).unwrap().position_ms, 61_000);
    // a finished book starts again at the beginning
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{id}"),
        r#"{"isFinished":true}"#,
    );
    let s3 = play(&mut c, &t, &id, "dev-1");
    assert_eq!(s3["startTime"], 0.0);
}

#[test]
fn a_new_session_on_a_device_ends_the_old_one_and_nonsense_is_refused() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let a = play(&mut c, &t, &id, "phone")["id"]
        .as_str()
        .unwrap()
        .to_string();
    let b = play(&mut c, &t, &id, "phone")["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(a, b);
    assert_eq!(
        send(&mut c, "POST", &t, &format!("/api/session/{a}/sync"), "{}").status,
        404
    );
    assert_eq!(
        send(&mut c, "POST", &t, &format!("/api/session/{b}/sync"), "{}").status,
        200
    );
    for bad in [
        "[]",
        "{\"currentTime\":\"x\"}",
        "{\"timeListened\":1e300}",
        "{",
    ] {
        assert_eq!(
            send(&mut c, "POST", &t, &format!("/api/session/{b}/sync"), bad).status,
            400,
            "{bad}"
        );
    }
    // a hostile position is clamped to the book, not stored
    send(
        &mut c,
        "POST",
        &t,
        &format!("/api/session/{b}/sync"),
        r#"{"currentTime":99999999,"timeListened":99999999}"#,
    );
    let st = f.listen.state("ann", 1).unwrap();
    assert!(st.position_ms <= 300_000 + 100_000, "{}", st.position_ms);
    assert!(f.listen.session("ann", &b).unwrap().listened_ms <= 24 * 3600 * 1000);
    assert!(!f.abs.sessions.is_empty());
}

#[test]
fn another_account_cannot_use_a_session_or_an_item_it_may_not_see() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let ann = login(&mut c, "ann", "annpw");
    let kid = login(&mut c, "kid", "kidpw");
    let alpha = item_ids(&mut c, &ann, "Alpha");
    let beta = item_ids(&mut c, &ann, "Beta");
    let sid = play(&mut c, &ann, &beta, "d")["id"]
        .as_str()
        .unwrap()
        .to_string();
    // the kid may not see Beta: not play it, not read, sync, close or stream it
    assert_eq!(
        send(
            &mut c,
            "POST",
            &kid,
            &format!("/api/items/{beta}/play"),
            "{}"
        )
        .status,
        404
    );
    assert_eq!(
        c.get(&format!("/api/session/{sid}"), &auth(&kid)).status,
        404
    );
    assert_eq!(
        send(
            &mut c,
            "POST",
            &kid,
            &format!("/api/session/{sid}/sync"),
            r#"{"currentTime":5}"#
        )
        .status,
        404
    );
    assert_eq!(
        send(
            &mut c,
            "POST",
            &kid,
            &format!("/api/session/{sid}/close"),
            "{}"
        )
        .status,
        404
    );
    assert!(f.listen.state("kid", 2).is_none());
    let beta_urls = urls(&mut c, &ann, &beta);
    assert_eq!(c.get(&beta_urls[0], &auth(&kid)).status, 404);
    assert_eq!(
        c.get(&format!("{}/download", beta_urls[0]), &auth(&kid))
            .status,
        404
    );
    // ... and the session of ann is still open for ann
    assert_eq!(
        send(
            &mut c,
            "POST",
            &ann,
            &format!("/api/session/{sid}/sync"),
            "{}"
        )
        .status,
        200
    );
    // the kid's own book works for the kid, and the kid cannot stream Alpha's file with Beta's id
    let alpha_urls = urls(&mut c, &kid, &alpha);
    assert_eq!(c.get(&alpha_urls[0], &auth(&kid)).status, 200);
    let ino = alpha_urls[0].rsplit('/').next().unwrap();
    assert_eq!(
        c.get(&format!("/api/items/{beta}/file/{ino}"), &auth(&ann))
            .status,
        404,
        "an ino belongs to its item"
    );
}

#[test]
fn files_are_streamed_with_ranges_validators_and_the_original_bytes() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let u = urls(&mut c, &t, &id);
    let r = c.get(&u[0], &auth(&t));
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("audio/mpeg"));
    assert_eq!(r.header("accept-ranges"), Some("bytes"));
    assert_eq!(r.body.len(), SIZES[0]);
    assert!(r.body.iter().enumerate().all(|(k, b)| *b == byte(0, k)));
    let etag = r.header("etag").unwrap().to_string();
    // a range, as ExoPlayer asks for it
    let r = c.get(&u[1], &format!("{}Range: bytes=1000-1999\r\n", auth(&t)));
    assert_eq!(
        (r.status, r.header("content-range")),
        (206, Some("bytes 1000-1999/200000"))
    );
    assert_eq!(r.body.len(), 1000);
    assert_eq!(r.body[0], byte(1, 1000));
    let r = c.get(&u[1], &format!("{}Range: bytes=199990-\r\n", auth(&t)));
    assert_eq!((r.status, r.body.len()), (206, 10));
    let r = c.get(&u[2], &format!("{}Range: bytes=-5\r\n", auth(&t)));
    assert_eq!(
        (r.status, r.body.len(), r.body[4]),
        (206, 5, byte(2, 49_999))
    );
    let r = c.get(&u[2], &format!("{}Range: bytes=60000-\r\n", auth(&t)));
    assert_eq!(r.status, 416);
    assert_eq!(r.header("content-range"), Some("bytes */50000"));
    let r = c.get(&u[0], &format!("{}If-None-Match: {etag}\r\n", auth(&t)));
    assert_eq!(r.status, 304);
    // HEAD
    c.send(format!("HEAD {} HTTP/1.1\r\nHost: x\r\n{}\r\n", u[0], auth(&t)).as_bytes())
        .unwrap();
    let h = c.read_response(true).unwrap();
    assert_eq!(
        (h.status, h.header("content-length")),
        (200, Some("300000"))
    );
    // the token in the URL is what a player without headers uses
    let r = c.get(&format!("{}?token={t}", u[2]), "Range: bytes=0-9\r\n");
    assert_eq!(r.status, 206);
    assert_eq!(c.get(&u[2], "").status, 401);
    assert_eq!(c.get(&format!("{}?token=nope", u[2]), "").status, 401);
    // downloads carry a file name
    let r = c.get(&format!("{}/download", u[2]), &auth(&t));
    assert_eq!(r.status, 200);
    assert!(
        r.header("content-disposition")
            .unwrap()
            .starts_with("attachment; filename=\"03 - Part 3.mp3\"")
    );
    // a POST to a file is not a route
    assert_eq!(send(&mut c, "POST", &t, &u[0], "{}").status, 404);
}

#[test]
fn nothing_outside_the_book_can_be_reached_and_a_changed_file_is_not_served() {
    let f = start_with(false, |dir, items| {
        // secrets next to and above the book
        std::fs::write(dir.join("outside.mp3"), b"OUTSIDE SECRET").unwrap();
        std::fs::write(
            dir.join("Gamma").parent().unwrap().join("secrets.vault"),
            b"VAULT",
        )
        .unwrap();
        let mut g = audio::real_item(
            dir,
            3,
            "Gamma",
            &["Audiobook"],
            &[5000, 5000, 5000, 5000, 5000],
        );
        std::fs::write(g.root.join("config.json"), b"CONFIG SECRET").unwrap();
        // the catalogue (hostile or damaged) names paths that leave the folder
        g.tracks[1].rel_path = "../outside.mp3".into();
        g.tracks[2].rel_path = "config.json".into();
        g.tracks[2].size = 13;
        g.tracks[3].rel_path = "/etc/passwd".into();
        g.tracks[4].rel_path = "Gamma".into();
        items.push(g);
    });
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Gamma");
    let u = urls(&mut c, &t, &id);
    // the honest track works; the ones whose recorded path leaves the folder or is not a track do not
    assert_eq!(c.get(&u[0], &auth(&t)).status, 200);
    for (i, what) in [(1, "dot dot"), (3, "absolute"), (4, "a folder")] {
        let r = c.get(&u[i], &auth(&t));
        assert_eq!(r.status, 404, "{what}");
        assert!(!r.text().contains("SECRET") && !r.text().contains("root:"));
    }
    // a file inside the folder that is not in the catalogue as a track cannot be asked for by name
    for ino in [
        "config.json",
        "..%2fconfig.json",
        "%2e%2e",
        "../outside.mp3",
        "..",
        "0",
        "-1",
        "1e3",
        "",
    ] {
        let r = c.get(&format!("/api/items/{id}/file/{ino}"), &auth(&t));
        assert!(matches!(r.status, 400 | 404), "{ino}: {}", r.status);
        assert!(!r.text().contains("SECRET"));
    }
}

#[cfg(unix)]
#[test]
fn a_file_swapped_for_a_link_or_changed_after_the_scan_is_not_served() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let u = urls(&mut c, &t, &id);
    let root = f.dir.join("Alpha");
    std::fs::write(f.dir.join("elsewhere.bin"), vec![7u8; SIZES[0]]).unwrap();
    // 1: replaced by a symlink to a file outside, same size
    std::fs::remove_file(root.join("01 - Part 1.mp3")).unwrap();
    std::os::unix::fs::symlink(f.dir.join("elsewhere.bin"), root.join("01 - Part 1.mp3")).unwrap();
    assert_eq!(
        c.get(&u[0], &auth(&t)).status,
        404,
        "a link is not followed"
    );
    // 2: replaced by a longer file
    std::fs::write(root.join("02 - Part 2.mp3"), vec![1u8; SIZES[1] + 1]).unwrap();
    assert_eq!(c.get(&u[1], &auth(&t)).status, 404, "the size changed");
    // 3: same size, other time
    let p = root.join("03 - Part 3.mp3");
    let f3 = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
    f3.set_modified(std::time::SystemTime::now() + std::time::Duration::from_secs(1000))
        .unwrap();
    assert_eq!(c.get(&u[2], &auth(&t)).status, 404, "the time changed");
    // 4: deleted, and the whole folder gone
    std::fs::remove_file(&p).unwrap();
    assert_eq!(c.get(&u[2], &auth(&t)).status, 404);
    std::fs::remove_dir_all(&root).unwrap();
    for x in &u {
        assert_eq!(c.get(x, &auth(&t)).status, 404);
    }
    // the listing still works (the item is shown), and nothing crashed
    assert_eq!(c.get(&format!("/api/items/{id}"), &auth(&t)).status, 200);
}

#[test]
fn an_account_may_hold_only_a_few_transfers_and_gets_them_back() {
    let f = start_with(false, |dir, items| {
        items.push(audio::real_item(
            dir,
            4,
            "Big",
            &["Audiobook"],
            &[24_000_000],
        ));
    });
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Big");
    let url = urls(&mut c, &t, &id)[0].clone();
    // four readers that do not read
    let mut held = Vec::new();
    for _ in 0..4 {
        let mut s = std::net::TcpStream::connect(f.addr()).unwrap();
        s.write_all(format!("GET {url} HTTP/1.1\r\nHost: x\r\n{}\r\n", auth(&t)).as_bytes())
            .unwrap();
        held.push(s);
    }
    assert!(common::eventually(
        std::time::Duration::from_secs(5),
        || f.abs.streams.active("ann") == 4
    ));
    let r = c.get(&url, &auth(&t));
    assert_eq!(r.status, 429, "the fifth transfer of the same account");
    assert!(r.header("retry-after").is_some());
    // another account is not held up
    let mut c = Client::connect(f.addr());
    let kid_t = login(&mut c, "kid", "kidpw");
    assert_eq!(c.get("/api/me", &auth(&kid_t)).status, 200);
    // a read that gets an answer without a stream (not found) does not take a place
    assert_eq!(
        c.get(&format!("/api/items/{id}/file/0"), &auth(&t)).status,
        404
    );
    // when the readers go away the places come back
    drop(held);
    assert!(common::eventually(
        std::time::Duration::from_secs(10),
        || f.abs.streams.active("ann") == 0
    ));
    assert_eq!(
        c.get(&url, &format!("{}Range: bytes=0-9\r\n", auth(&t)))
            .status,
        206
    );
}

#[test]
fn a_huge_file_is_read_in_ranges_without_loading_it() {
    // a sparse 3 GiB file: only the ranges asked for are ever read
    let f = start_with(false, |dir, items| {
        let it = audio::real_item(dir, 5, "Huge", &["Audiobook"], &[10]);
        let p = it.root.join(&it.tracks[0].rel_path);
        let file = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        file.set_len(3 << 30).unwrap();
        let mut it = it;
        audio::stat_into(&it.root.clone(), &mut it.tracks[0]);
        items.push(it);
    });
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Huge");
    let url = urls(&mut c, &t, &id)[0].clone();
    let t0 = std::time::Instant::now();
    for k in 0..100u64 {
        let start = (k * 31_337_001) % (3 << 30);
        let r = c.get(
            &url,
            &format!("{}Range: bytes={start}-{}\r\n", auth(&t), start + 4095),
        );
        assert_eq!((r.status, r.body.len()), (206, 4096));
    }
    assert!(t0.elapsed() < std::time::Duration::from_secs(20));
    let r = c.get(&url, &format!("{}Range: bytes=3221225472-\r\n", auth(&t)));
    assert_eq!(r.status, 416);
}

#[test]
fn a_read_only_server_plays_but_does_not_record() {
    let f = start_with(true, |_, _| {});
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let s = play(&mut c, &t, &id, "d");
    let sid = s["id"].as_str().unwrap();
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/session/{sid}/sync"),
            r#"{"currentTime":5}"#
        )
        .status,
        405
    );
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/session/{sid}/close"),
            "{}"
        )
        .status,
        405
    );
    assert!(f.listen.session("ann", sid).is_none());
    assert!(f.listen.all_states("ann").is_empty());
    let first = urls(&mut c, &t, &id)[0].clone();
    assert_eq!(c.get(&first, &auth(&t)).status, 200);
}

#[test]
fn hostile_ids_bodies_and_ranges_on_the_playback_routes() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let u = urls(&mut c, &t, &id)[0].clone();
    for range in [
        "bytes=0-0,5-9",
        "bytes=a-b",
        "bytes=9999999999999999999999-",
        "bytes=-0",
        "bytes=5-1",
        "items=0-5",
        &format!("bytes={}", "0-1,".repeat(500)),
        "bytes=-99999999999999999999",
    ] {
        let r = c.get(&u, &format!("{}Range: {range}\r\n", auth(&t)));
        assert!(matches!(r.status, 200 | 206 | 416), "{range}: {}", r.status);
    }
    for sid in ["%00", "..%2f", &"s".repeat(3000), "a b", "%E2%80%AE"] {
        for (m, p) in [
            ("POST", format!("/api/session/{sid}/sync")),
            ("POST", format!("/api/session/{sid}/close")),
            ("GET", format!("/api/session/{sid}")),
        ] {
            let r = send(&mut Client::connect(f.addr()), m, &t, &p, "{}");
            assert!(matches!(r.status, 400 | 404 | 414), "{p}: {}", r.status);
        }
    }
    // too many sessions from one account: the oldest are closed, memory stays bounded
    for i in 0..80 {
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/items/{id}/play"),
            &json!({"deviceInfo": {"deviceId": format!("d{i}")}}).to_string(),
        );
    }
    assert!(f.abs.sessions.len() <= 50);
    let mut raw = std::net::TcpStream::connect(f.addr()).unwrap();
    raw.set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    raw.write_all(
        format!(
            "GET {u} HTTP/1.1\r\nHost: x\r\n{}Range: bytes=0-3\r\nConnection: close\r\n\r\n",
            auth(&t)
        )
        .as_bytes(),
    )
    .unwrap();
    let mut buf = Vec::new();
    let _ = raw.read_to_end(&mut buf);
    assert!(String::from_utf8_lossy(&buf).starts_with("HTTP/1.1 206"));
}

fn le32(b: &[u8], i: usize) -> usize {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]]) as usize
}

/// The files of a stored zip, read through its central directory: (name, bytes, crc matches).
fn unzip(z: &[u8]) -> Vec<(String, Vec<u8>)> {
    let end = z.len() - 22;
    assert_eq!(le32(z, end), 0x0605_4b50);
    let n = u16::from_le_bytes([z[end + 10], z[end + 11]]) as usize;
    let mut at = le32(z, end + 16);
    let mut out = Vec::new();
    for _ in 0..n {
        let size = le32(z, at + 24);
        let nl = u16::from_le_bytes([z[at + 28], z[at + 29]]) as usize;
        let off = le32(z, at + 42);
        let lnl = u16::from_le_bytes([z[off + 26], z[off + 27]]) as usize;
        let data = z[off + 30 + lnl..off + 30 + lnl + size].to_vec();
        assert_eq!(
            bookx_serve::zipstream::crc32(0, &data) as usize,
            le32(z, at + 16)
        );
        out.push((
            String::from_utf8(z[at + 46..at + 46 + nl].to_vec()).unwrap(),
            data,
        ));
        at += 46 + nl;
    }
    out
}

#[test]
fn an_item_downloads_as_one_zip_with_its_audio_files() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let r = c.get(&format!("/api/items/{id}/download"), &auth(&t));
    assert_eq!(r.status, 200);
    assert_eq!(r.header("content-type"), Some("application/zip"));
    assert!(
        r.header("content-disposition")
            .unwrap()
            .contains("Alpha.zip")
    );
    let files = unzip(&r.body);
    assert_eq!(files.len(), 3);
    for (i, (_, data)) in files.iter().enumerate() {
        assert_eq!(data.len(), SIZES[i]);
        assert_eq!(data[100], byte(i, 100));
    }
    // the URL player way: the token in the query
    let r = c.get(&format!("/api/items/{id}/download?token={t}"), "");
    assert_eq!(r.status, 200);
    // no login, a book of another collection, an unknown book
    assert_eq!(c.get(&format!("/api/items/{id}/download"), "").status, 401);
    let k = login(&mut c, "kid", "kidpw");
    let beta = item_ids(&mut c, &t, "Beta");
    assert_eq!(
        c.get(&format!("/api/items/{beta}/download"), &auth(&k))
            .status,
        404
    );
    assert_eq!(c.get("/api/items/nope/download", &auth(&t)).status, 404);
}

#[test]
fn a_changed_file_stops_the_zip_from_being_made() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    std::fs::write(
        f.dir.join("Alpha").join("02 - Part 2.mp3"),
        vec![1u8; SIZES[1] + 1],
    )
    .unwrap();
    assert_eq!(
        c.get(&format!("/api/items/{id}/download"), &auth(&t))
            .status,
        404
    );
}

#[test]
fn the_public_track_route_serves_an_open_session_without_a_login() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let s = play(&mut c, &t, &id, "d1");
    let sid = s["id"].as_str().unwrap().to_string();
    let mut anon = Client::connect(f.addr());
    let r = anon.get(
        &format!("/public/session/{sid}/track/2"),
        "Range: bytes=10-19\r\n",
    );
    assert_eq!(r.status, 206);
    assert_eq!(r.body.len(), 10);
    assert_eq!(r.body[0], byte(1, 10));
    // nothing else of the API opens that way
    assert_eq!(anon.get(&format!("/api/items/{id}"), "").status, 401);
    for bad in ["0", "4", "x", "-1", "99999999999999999999", ""] {
        assert_eq!(
            anon.get(&format!("/public/session/{sid}/track/{bad}"), "")
                .status,
            404,
            "{bad}"
        );
    }
    assert_eq!(
        anon.get("/public/session/not-a-session/track/1", "").status,
        404
    );
    // closed: gone
    send(
        &mut c,
        "POST",
        &t,
        &format!("/api/session/{sid}/close"),
        "{}",
    );
    assert_eq!(
        anon.get(&format!("/public/session/{sid}/track/1"), "")
            .status,
        404
    );
}

#[test]
fn a_scan_has_nothing_to_do_but_answers_like_a_finished_one() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let id = item_ids(&mut c, &t, "Alpha");
    let lib = json_of(&c.get("/api/libraries", &auth(&t)))["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let r = send(&mut c, "POST", &t, &format!("/api/items/{id}/scan"), "");
    assert_eq!(
        (r.status, json_of(&r)["result"].as_str()),
        (200, Some("UPTODATE"))
    );
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            &format!("/api/libraries/{lib}/scan"),
            ""
        )
        .status,
        200
    );
    assert_eq!(
        send(&mut c, "POST", &t, "/api/items/nope/scan", "").status,
        404
    );
    assert_eq!(
        send(&mut c, "POST", &t, "/api/libraries/nope/scan", "").status,
        404
    );
    let k = login(&mut c, "kid", "kidpw");
    let beta = item_ids(&mut c, &t, "Beta");
    assert_eq!(
        send(&mut c, "POST", &k, &format!("/api/items/{beta}/scan"), "").status,
        404
    );
    c.send(b"POST /api/items/x/scan HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    assert_eq!(c.read_response(false).unwrap().status, 401);
}

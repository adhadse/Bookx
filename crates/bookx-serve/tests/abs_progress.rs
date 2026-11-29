//! The Audiobookshelf-compatible API, step 3: progress, bookmarks and local sessions. Includes the flows
//! of the real clients (Voice, the official app, Lissen, the KOReader plugin) and two devices.

mod common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use bookx_core::contracts::{ListenState, ListenStore};
use bookx_serve::abs::AbsConfig;
use bookx_serve::abs::memory::{MemoryListen, MemoryTokens};
use bookx_serve::accounts::Account;
use bookx_serve::server::{LibrarySnapshot, Server, ServerConfig, ServerHandle, User};
use common::audio;
use common::{Client, Resp};
use serde_json::{Value, json};

struct Fx {
    server: ServerHandle,
    listen: Arc<MemoryListen>,
    clock: Arc<AtomicI64>,
}

impl Fx {
    fn addr(&self) -> SocketAddr {
        self.server.addr()
    }
    fn set_time(&self, ms: i64) {
        self.clock.store(ms, Ordering::SeqCst);
    }
}

const T0: i64 = 1_800_000_000_000;

fn start_with(read_only: bool) -> Fx {
    let dir = audio::tmp();
    let cat = audio::catalogue(
        &dir,
        vec![
            audio::item(1, "Alpha", &["A"], &["Audiobook", "Kids"], 3),
            audio::item(2, "Beta", &["B"], &["Audiobook"], 2),
        ],
    );
    let listen = Arc::new(MemoryListen::new());
    let clock = Arc::new(AtomicI64::new(T0));
    let mut abs = AbsConfig::new(Arc::new(MemoryTokens::new()), b"progress".to_vec());
    abs.audio = Some(Arc::new(move || cat.clone()));
    abs.listen = Some(listen.clone());
    let c = clock.clone();
    abs.clock = Arc::new(move || c.load(Ordering::SeqCst));
    let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
    cfg.users = vec![User {
        name: "bookx".into(),
        password: "deskpw".into(),
    }];
    cfg.accounts = vec![
        Account::new("ann", "annpw", &[]),
        Account::new("kid", "kidpw", &["kids".into()]),
    ];
    cfg.read_only = read_only;
    cfg.abs = Some(Arc::new(abs));
    cfg.limits.auth_max_failures = 0;
    Fx {
        server: Server::start(cfg).unwrap(),
        listen,
        clock,
    }
}

fn start() -> Fx {
    start_with(false)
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
    assert_eq!(r.status, 200, "{}", r.text());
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

/// (library id, ids of "Alpha" and "Beta")
fn ids(c: &mut Client, t: &str) -> (String, String, String) {
    let lib = json_of(&c.get("/api/libraries", &auth(t)))["libraries"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let l = json_of(&c.get(&format!("/api/libraries/{lib}/items?minified=1"), &auth(t)));
    let id = |title: &str| {
        l["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["media"]["metadata"]["title"] == title)
            .map(|i| i["id"].as_str().unwrap().to_string())
            .unwrap_or_default()
    };
    (lib, id("Alpha"), id("Beta"))
}

fn progress(c: &mut Client, t: &str, id: &str) -> Value {
    let r = c.get(&format!("/api/me/progress/{id}"), &auth(t));
    assert_eq!(r.status, 200, "{}", r.text());
    json_of(&r)
}

#[test]
fn the_voice_flow_sets_reads_and_keeps_a_place() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    assert_eq!(
        c.get(&format!("/api/me/progress/{alpha}"), &auth(&t))
            .status,
        404,
        "no place yet"
    );
    assert_eq!(
        json_of(&c.get("/api/me", &auth(&t)))["mediaProgress"],
        json!([])
    );
    f.set_time(T0 + 5_000);
    let r = send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":120.5,"duration":300,"progress":0.4,"isFinished":false}"#,
    );
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    let p = progress(&mut c, &t, &alpha);
    assert_eq!(p["currentTime"], 120.5);
    assert_eq!(p["duration"], 300.0);
    assert_eq!(p["isFinished"], false);
    assert_eq!(p["lastUpdate"], T0 + 5_000);
    assert!((p["progress"].as_f64().unwrap() - 120.5 / 300.0).abs() < 1e-9);
    // reads never move the place; the same place again does not bump lastUpdate
    f.set_time(T0 + 99_000);
    assert_eq!(progress(&mut c, &t, &alpha)["lastUpdate"], T0 + 5_000);
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":120.5}"#,
    );
    assert_eq!(
        progress(&mut c, &t, &alpha)["lastUpdate"],
        T0 + 5_000,
        "an identical place is not a change"
    );
    // the login payload and /api/me carry it, which is how the apps do their first sync
    let me = json_of(&c.get("/api/me", &auth(&t)));
    assert_eq!(me["mediaProgress"].as_array().unwrap().len(), 1);
    assert_eq!(me["mediaProgress"][0]["libraryItemId"], alpha.as_str());
    let all = json_of(&c.get("/api/me/progress", &auth(&t)));
    assert_eq!(all["mediaProgress"][0]["currentTime"], 120.5);
    // the item with its own progress, as the official app asks for it
    let it = json_of(&c.get(
        &format!("/api/items/{alpha}?expanded=1&include=progress"),
        &auth(&t),
    ));
    assert_eq!(it["userMediaProgress"]["currentTime"], 120.5);
    // the place is in the store, under the account
    assert_eq!(f.listen.state("ann", 1).unwrap().position_ms, 120_500);
    assert!(f.listen.state("", 1).is_none());
}

#[test]
fn the_desktop_player_and_the_phone_share_one_place_through_the_bookx_account() {
    let f = start();
    // the desktop player writes the place of the person at the computer
    f.listen
        .put_state(
            "",
            1,
            &ListenState {
                position_ms: 61_000,
                speed: 1.2,
                finished: false,
                updated_ms: T0 - 1000,
                device: String::new(),
            },
        )
        .unwrap();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "bookx", "deskpw");
    let (_, alpha, _) = ids(&mut c, &t);
    assert_eq!(
        progress(&mut c, &t, &alpha)["currentTime"],
        61.0,
        "the phone sees where the desktop stopped"
    );
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":90}"#,
    );
    let s = f.listen.state("", 1).unwrap();
    assert_eq!(
        s.position_ms, 90_000,
        "the desktop sees where the phone stopped"
    );
    assert_eq!(s.speed, 1.2, "the playback speed of the player is kept");
    // another account has its own place
    let a = login(&mut c, "ann", "annpw");
    assert_eq!(
        c.get(&format!("/api/me/progress/{alpha}"), &auth(&a))
            .status,
        404
    );
}

#[test]
fn finishing_sticks_until_the_place_moves_away_from_the_end() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    let path = format!("/api/me/progress/{alpha}");
    send(&mut c, "PATCH", &t, &path, r#"{"currentTime":100}"#);
    f.set_time(T0 + 1000);
    send(&mut c, "PATCH", &t, &path, r#"{"isFinished":true}"#);
    let p = progress(&mut c, &t, &alpha);
    assert_eq!(
        (
            p["isFinished"].as_bool(),
            p["currentTime"].as_f64(),
            p["progress"].as_f64()
        ),
        (Some(true), Some(100.0), Some(1.0)),
        "the place is not lost"
    );
    assert!(p["finishedAt"].is_number());
    // an older local session does not undo it
    let old = json!({"id":"s1","libraryItemId":alpha,"currentTime":10,"duration":300,"updatedAt":T0,"startedAt":T0-5000,"timeListening":5});
    send(&mut c, "POST", &t, "/api/session/local", &old.to_string());
    assert_eq!(progress(&mut c, &t, &alpha)["isFinished"], true);
    // a newer write at the start is a new listen
    f.set_time(T0 + 5000);
    send(&mut c, "PATCH", &t, &path, r#"{"currentTime":3}"#);
    let p = progress(&mut c, &t, &alpha);
    assert_eq!(
        (p["isFinished"].as_bool(), p["currentTime"].as_f64()),
        (Some(false), Some(3.0))
    );
    // near the end counts as finished by itself
    send(&mut c, "PATCH", &t, &path, r#"{"currentTime":295}"#);
    assert_eq!(progress(&mut c, &t, &alpha)["isFinished"], true);
    // "mark as not finished" starts over
    send(&mut c, "PATCH", &t, &path, r#"{"isFinished":false}"#);
    let p = progress(&mut c, &t, &alpha);
    assert_eq!(
        (p["isFinished"].as_bool(), p["currentTime"].as_f64()),
        (Some(false), Some(0.0))
    );
}

#[test]
fn two_devices_the_newer_write_wins_and_local_sessions_never_override_a_newer_place() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    let path = format!("/api/me/progress/{alpha}");
    f.set_time(T0 + 10_000);
    send(&mut c, "PATCH", &t, &path, r#"{"currentTime":200}"#); // device A, now
    // device B listened offline earlier, uploads later
    let early = json!({"id":"b1","libraryItemId":alpha,"currentTime":50,"duration":300,"updatedAt":T0+2_000,"startedAt":T0,"timeListening":40,"startTime":10,"deviceInfo":{"clientName":"Phone B"}});
    assert_eq!(
        send(&mut c, "POST", &t, "/api/session/local", &early.to_string()).status,
        200
    );
    assert_eq!(
        progress(&mut c, &t, &alpha)["currentTime"],
        200.0,
        "A is newer"
    );
    // ... but the session itself is kept
    let sess = f.listen.session("ann", "b1").unwrap();
    assert_eq!(
        (
            sess.listened_ms,
            sess.start_pos_ms,
            sess.end_pos_ms,
            sess.source.as_str(),
            sess.device.as_str()
        ),
        (40_000, 10_000, 50_000, "local", "Phone B")
    );
    // the same session again is not a second row
    send(&mut c, "POST", &t, "/api/session/local", &early.to_string());
    assert_eq!(
        f.listen
            .sessions()
            .iter()
            .filter(|(_, s)| s.id == "b1")
            .count(),
        1
    );
    // a later offline session of B moves the place
    let late = json!({"id":"b2","libraryItemId":alpha,"currentTime":250,"duration":300,"updatedAt":T0+20_000,"startedAt":T0+15_000,"timeListening":30});
    send(&mut c, "POST", &t, "/api/session/local", &late.to_string());
    let p = progress(&mut c, &t, &alpha);
    assert_eq!(
        (p["currentTime"].as_f64(), p["lastUpdate"].as_i64()),
        (Some(250.0), Some(T0 + 20_000))
    );
    // PATCH has no timestamp rule: it overwrites, with the app's own lastUpdate if it gave one
    send(
        &mut c,
        "PATCH",
        &t,
        &path,
        &json!({"currentTime": 20, "lastUpdate": T0 + 1}).to_string(),
    );
    assert_eq!(progress(&mut c, &t, &alpha)["currentTime"], 20.0);
}

#[test]
fn the_koreader_plugin_and_lissen_shapes_are_accepted() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, beta) = ids(&mut c, &t);
    // KOReader: no id, no updatedAt
    let r = send(&mut c, "POST", &t, "/api/session/local", &json!({"libraryItemId": alpha, "currentTime": 77.5, "duration": 300, "isFinished": false, "timeListened": 0}).to_string());
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    assert_eq!(progress(&mut c, &t, &alpha)["currentTime"], 77.5);
    // KOReader's batch call sends a bare array: nothing happens, like on the real server
    let r = send(
        &mut c,
        "POST",
        &t,
        "/api/session/local-all",
        &json!([{"libraryItemId": alpha, "currentTime": 88.5}]).to_string(),
    );
    assert_eq!((r.status, json_of(&r)), (200, json!({"results": []})));
    assert_eq!(progress(&mut c, &t, &alpha)["currentTime"], 77.5);
    // Lissen / the official app: the proper batch
    f.set_time(T0 + 3000);
    let batch = json!({"sessions": [
        {"id":"x1","libraryItemId":alpha,"currentTime":10,"updatedAt":T0-1,"timeListening":3},
        {"id":"x2","libraryItemId":beta,"currentTime":20,"updatedAt":T0+2999,"timeListening":3},
        {"id":"x3","libraryItemId":"nope","currentTime":20},
        {"id":"x4","libraryItemId":beta,"currentTime":"abc"}
    ], "deviceInfo": {"deviceId": "d1", "clientName": "Lissen"}});
    let r = send(
        &mut c,
        "POST",
        &t,
        "/api/session/local-all",
        &batch.to_string(),
    );
    let v = json_of(&r);
    let res = v["results"].as_array().unwrap();
    assert_eq!(res.len(), 4);
    assert_eq!(
        (
            res[0]["success"].as_bool(),
            res[0]["progressSynced"].as_bool()
        ),
        (Some(true), Some(false)),
        "older than the stored place"
    );
    assert_eq!(
        (
            res[1]["success"].as_bool(),
            res[1]["progressSynced"].as_bool()
        ),
        (Some(true), Some(true))
    );
    assert_eq!(
        (res[2]["success"].as_bool(), res[2]["error"].as_str()),
        (Some(false), Some("Media item not found"))
    );
    assert_eq!(res[3]["success"], false);
    assert_eq!(progress(&mut c, &t, &beta)["currentTime"], 20.0);
    assert_eq!(f.listen.session("ann", "x2").unwrap().device, "Lissen");
    // too many sessions in one call
    let many: Vec<Value> = (0..501)
        .map(|i| json!({"id": format!("m{i}"), "libraryItemId": alpha}))
        .collect();
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            "/api/session/local-all",
            &json!({"sessions": many}).to_string()
        )
        .status,
        400
    );
    // an unknown item in a single local session is a 404
    assert_eq!(
        send(
            &mut c,
            "POST",
            &t,
            "/api/session/local",
            r#"{"libraryItemId":"nope"}"#
        )
        .status,
        404
    );
    assert_eq!(
        send(&mut c, "POST", &t, "/api/session/local", "[]").status,
        400
    );
}

#[test]
fn bookmarks_are_added_changed_listed_and_deleted_by_time() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    let p = format!("/api/me/item/{alpha}/bookmark");
    let r = send(&mut c, "POST", &t, &p, r#"{"time":42,"title":"first"}"#);
    assert_eq!(r.status, 200);
    let b = json_of(&r);
    assert_eq!(
        (
            b["time"].as_f64(),
            b["title"].as_str(),
            b["libraryItemId"].as_str()
        ),
        (Some(42.0), Some("first"), Some(alpha.as_str()))
    );
    assert!(b["createdAt"].is_number());
    send(&mut c, "POST", &t, &p, r#"{"time":100.4,"title":"second"}"#);
    let r = send(&mut c, "PATCH", &t, &p, r#"{"time":42,"title":"renamed"}"#);
    assert_eq!(json_of(&r)["title"], "renamed");
    assert_eq!(
        send(
            &mut c,
            "PATCH",
            &t,
            &p,
            r#"{"time":7,"title":"nothing there"}"#
        )
        .status,
        404
    );
    let all = json_of(&c.get("/api/me/bookmarks", &auth(&t)));
    assert_eq!(all["bookmarks"].as_array().unwrap().len(), 2);
    assert_eq!(all["bookmarks"][0]["title"], "renamed");
    assert_eq!(
        json_of(&c.get("/api/me", &auth(&t)))["bookmarks"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    for bad in [
        "{}",
        r#"{"time":"x","title":"t"}"#,
        r#"{"time":1}"#,
        r#"{"time":1e300,"title":"t"}"#,
        "[]",
    ] {
        assert_eq!(send(&mut c, "POST", &t, &p, bad).status, 400, "{bad}");
    }
    let r = send(&mut c, "DELETE", &t, &format!("{p}/42"), "");
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    assert_eq!(
        send(&mut c, "DELETE", &t, &format!("{p}/42"), "").status,
        404
    );
    assert_eq!(
        send(&mut c, "DELETE", &t, &format!("{p}/abc"), "").status,
        400
    );
    assert_eq!(
        json_of(&c.get("/api/me/bookmarks", &auth(&t)))["bookmarks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    // a bookmark of the desktop player (made in the app) is seen and can be removed by its time
    f.listen
        .put_bookmark(
            "ann",
            1,
            &bookx_core::contracts::ListenBookmark {
                id: "app-1".into(),
                position_ms: 5_000,
                note: "from the app".into(),
                created_ms: 1,
            },
        )
        .unwrap();
    let all = json_of(&c.get("/api/me/bookmarks", &auth(&t)));
    assert_eq!(all["bookmarks"][0]["title"], "from the app");
    assert_eq!(
        send(&mut c, "DELETE", &t, &format!("{p}/5"), "").status,
        200
    );
    assert!(f.listen.bookmarks("ann", 1).iter().all(|b| b.id != "app-1"));
}

#[test]
fn one_account_never_reads_or_writes_anothers_places_or_items_it_may_not_see() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let ann = login(&mut c, "ann", "annpw");
    let kid = login(&mut c, "kid", "kidpw");
    let (_, alpha, beta) = ids(&mut c, &ann);
    send(
        &mut c,
        "PATCH",
        &ann,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":100}"#,
    );
    send(
        &mut c,
        "PATCH",
        &ann,
        &format!("/api/me/progress/{beta}"),
        r#"{"currentTime":50}"#,
    );
    send(
        &mut c,
        "POST",
        &ann,
        &format!("/api/me/item/{beta}/bookmark"),
        r#"{"time":9,"title":"ann only"}"#,
    );
    // the kid sees none of it: not by id, not in lists, not in the login payload
    assert_eq!(
        c.get(&format!("/api/me/progress/{alpha}"), &auth(&kid))
            .status,
        404
    );
    assert_eq!(
        json_of(&c.get("/api/me/progress", &auth(&kid)))["mediaProgress"],
        json!([])
    );
    assert_eq!(
        json_of(&c.get("/api/me/items-in-progress", &auth(&kid)))["libraryItems"],
        json!([])
    );
    assert_eq!(
        json_of(&c.get("/api/me", &auth(&kid)))["bookmarks"],
        json!([])
    );
    // ... and cannot write where it may not look
    for (m, p, b) in [
        (
            "PATCH",
            format!("/api/me/progress/{beta}"),
            r#"{"currentTime":1}"#.to_string(),
        ),
        (
            "POST",
            format!("/api/me/item/{beta}/bookmark"),
            r#"{"time":1,"title":"x"}"#.to_string(),
        ),
        (
            "DELETE",
            format!("/api/me/item/{beta}/bookmark/9"),
            String::new(),
        ),
        (
            "POST",
            "/api/session/local".to_string(),
            json!({"id":"k1","libraryItemId":beta,"currentTime":1}).to_string(),
        ),
    ] {
        assert_eq!(send(&mut c, m, &kid, &p, &b).status, 404, "{m} {p}");
    }
    let r = send(
        &mut c,
        "POST",
        &kid,
        "/api/session/local-all",
        &json!({"sessions":[{"id":"k2","libraryItemId":beta,"currentTime":1}]}).to_string(),
    );
    assert_eq!(json_of(&r)["results"][0]["success"], false);
    assert!(f.listen.state("kid", 2).is_none());
    assert_eq!(f.listen.state("ann", 2).unwrap().position_ms, 50_000);
    // the kid's own writes work and are the kid's
    send(
        &mut c,
        "PATCH",
        &kid,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":7}"#,
    );
    assert_eq!(f.listen.state("kid", 1).unwrap().position_ms, 7_000);
    assert_eq!(f.listen.state("ann", 1).unwrap().position_ms, 100_000);
    // progress ids of one account do not work for another
    let pid = progress(&mut c, &ann, &alpha)["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        send(
            &mut c,
            "DELETE",
            &kid,
            &format!("/api/me/progress/{pid}"),
            ""
        )
        .status,
        404
    );
    assert_eq!(f.listen.state("ann", 1).unwrap().position_ms, 100_000);
    let kid_pid = progress(&mut c, &kid, &alpha)["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_ne!(pid, kid_pid);
}

#[test]
fn deleting_progress_starts_the_book_over_and_keeps_the_row() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":100}"#,
    );
    let pid = progress(&mut c, &t, &alpha)["id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        send(&mut c, "DELETE", &t, "/api/me/progress/does-not-exist", "").status,
        404
    );
    let r = send(&mut c, "DELETE", &t, &format!("/api/me/progress/{pid}"), "");
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    let p = progress(&mut c, &t, &alpha);
    assert_eq!(
        (p["currentTime"].as_f64(), p["isFinished"].as_bool()),
        (Some(0.0), Some(false))
    );
    assert_eq!(
        json_of(&c.get("/api/me/items-in-progress", &auth(&t)))["libraryItems"],
        json!([]),
        "at the start is not in progress"
    );
}

#[test]
fn a_batch_update_is_all_or_nothing() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, beta) = ids(&mut c, &t);
    let r = send(&mut c, "PATCH", &t, "/api/me/progress/batch/update", &json!([{"libraryItemId": alpha, "currentTime": 10}, {"libraryItemId": beta, "currentTime": 20}]).to_string());
    assert_eq!((r.status, r.text().as_str()), (200, "OK"));
    assert_eq!(f.listen.state("ann", 2).unwrap().position_ms, 20_000);
    let bad = json!([{"libraryItemId": alpha, "currentTime": 99}, {"libraryItemId": "nope", "currentTime": 1}]);
    assert_eq!(
        send(
            &mut c,
            "PATCH",
            &t,
            "/api/me/progress/batch/update",
            &bad.to_string()
        )
        .status,
        404
    );
    assert_eq!(
        f.listen.state("ann", 1).unwrap().position_ms,
        10_000,
        "the first entry was not applied"
    );
    let bad = json!([{"libraryItemId": alpha, "currentTime": "x"}]);
    assert_eq!(
        send(
            &mut c,
            "PATCH",
            &t,
            "/api/me/progress/batch/update",
            &bad.to_string()
        )
        .status,
        400
    );
    for body in ["{}", "5", "[1]", "[{}]"] {
        assert_eq!(
            send(&mut c, "PATCH", &t, "/api/me/progress/batch/update", body).status,
            400,
            "{body}"
        );
    }
    let many: Vec<Value> = (0..501).map(|_| json!({"libraryItemId": alpha})).collect();
    assert_eq!(
        send(
            &mut c,
            "PATCH",
            &t,
            "/api/me/progress/batch/update",
            &json!(many).to_string()
        )
        .status,
        400
    );
}

#[test]
fn the_home_screen_and_the_in_progress_list_follow_the_listener() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (lib, alpha, beta) = ids(&mut c, &t);
    f.set_time(T0 + 1000);
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":100}"#,
    );
    f.set_time(T0 + 2000);
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{beta}"),
        r#"{"currentTime":50}"#,
    );
    let ip = json_of(&c.get("/api/me/items-in-progress", &auth(&t)));
    let l = ip["libraryItems"].as_array().unwrap();
    assert_eq!(l.len(), 2);
    assert_eq!(l[0]["id"], beta.as_str(), "the latest first");
    assert_eq!(l[0]["progressLastUpdate"], T0 + 2000);
    assert_eq!(
        json_of(&c.get("/api/me/items-in-progress?limit=1", &auth(&t)))["libraryItems"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{beta}"),
        r#"{"isFinished":true}"#,
    );
    let p = json_of(&c.get(&format!("/api/libraries/{lib}/personalized"), &auth(&t)));
    let ids_: Vec<&str> = p
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids_,
        [
            "continue-listening",
            "recently-added",
            "discover",
            "listen-again",
            "newest-authors"
        ]
    );
    assert_eq!(p[0]["entities"][0]["id"], alpha.as_str());
    assert_eq!(p[3]["entities"][0]["id"], beta.as_str());
    use base64::Engine;
    let enc = |s: &str| {
        base64::engine::general_purpose::STANDARD
            .encode(s)
            .replace('+', "%2B")
            .replace('/', "%2F")
            .replace('=', "%3D")
    };
    for (kind, want) in [
        ("finished", 1),
        ("in-progress", 1),
        ("not-started", 0),
        ("not-finished", 1),
        ("bogus", 0),
    ] {
        let v = json_of(&c.get(
            &format!("/api/libraries/{lib}/items?filter=progress.{}", enc(kind)),
            &auth(&t),
        ));
        assert_eq!(v["total"], want, "{kind}");
    }
    // a place of the other account does not show on this one's shelves
    let k = login(&mut c, "kid", "kidpw");
    let kp = json_of(&c.get(&format!("/api/libraries/{lib}/personalized"), &auth(&k)));
    assert_eq!(kp[0]["id"], "recently-added");
}

#[test]
fn a_read_only_server_refuses_writes_but_still_lets_apps_log_in_and_read() {
    let f = start_with(true);
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    for (m, p, b) in [
        (
            "PATCH",
            format!("/api/me/progress/{alpha}"),
            r#"{"currentTime":1}"#,
        ),
        (
            "POST",
            "/api/session/local".to_string(),
            r#"{"libraryItemId":"x"}"#,
        ),
        (
            "POST",
            "/api/session/local-all".to_string(),
            r#"{"sessions":[]}"#,
        ),
        (
            "POST",
            format!("/api/me/item/{alpha}/bookmark"),
            r#"{"time":1,"title":"t"}"#,
        ),
        ("DELETE", "/api/me/progress/x".to_string(), ""),
    ] {
        assert_eq!(send(&mut c, m, &t, &p, b).status, 405, "{m} {p}");
    }
    assert_eq!(c.get("/api/me/progress", &auth(&t)).status, 200);
    assert!(f.listen.all_states("ann").is_empty());
}

#[test]
fn hostile_progress_bodies_are_refused_without_a_crash_or_a_change() {
    let f = start();
    let mut c = Client::connect(f.addr());
    let t = login(&mut c, "ann", "annpw");
    let (_, alpha, _) = ids(&mut c, &t);
    send(
        &mut c,
        "PATCH",
        &t,
        &format!("/api/me/progress/{alpha}"),
        r#"{"currentTime":30}"#,
    );
    let deep = format!("{}1{}", "[".repeat(5000), "]".repeat(5000));
    for body in [
        "".to_string(),
        "null".into(),
        "[]".into(),
        "\"x\"".into(),
        "{".into(),
        deep,
        r#"{"currentTime":"NaN"}"#.into(),
        r#"{"currentTime":1e999}"#.into(),
        r#"{"currentTime":-1e18}"#.into(),
        r#"{"currentTime":{"a":1}}"#.into(),
        r#"{"isFinished":"perhaps"}"#.into(),
        r#"{"lastUpdate":[]}"#.into(),
        r#"{"currentTime":99999999999999999999999}"#.into(),
    ] {
        for p in [
            format!("/api/me/progress/{alpha}"),
            "/api/session/local".to_string(),
            "/api/session/local-all".to_string(),
        ] {
            let m = if p.contains("progress") {
                "PATCH"
            } else {
                "POST"
            };
            let r = send(&mut c, m, &t, &p, &body);
            assert!(
                r.status == 400 || r.status == 200 || r.status == 404,
                "{m} {p} {} -> {}",
                &body[..body.len().min(30)],
                r.status
            );
        }
    }
    // the place survived (negative and huge values are clamped, not stored raw)
    let ms = f.listen.state("ann", 1).unwrap().position_ms;
    assert!(ms <= 300_000, "{ms}");
    // ids of every shape
    for id in ["%00", "..%2f", "a b", &"x".repeat(5000)] {
        let r = send(
            &mut Client::connect(f.addr()),
            "PATCH",
            &t,
            &format!("/api/me/progress/{id}"),
            "{}",
        );
        assert!(matches!(r.status, 400 | 404 | 414), "{id}: {}", r.status);
    }
    // session ids that are too long are refused, not stored
    let long = json!({"id": "s".repeat(300), "libraryItemId": alpha, "currentTime": 1}).to_string();
    assert_eq!(
        send(&mut c, "POST", &t, "/api/session/local", &long).status,
        400
    );
}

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

struct Bench {
    cfg: ServerConfig,
}

impl Bench {
    fn new() -> Bench {
        let mut cfg = ServerConfig::new(Arc::new(LibrarySnapshot::default));
        cfg.accounts = vec![Account::new("root", "pw-for-test", &[])];
        cfg.abs = Some(Arc::new(AbsConfig::new(
            Arc::new(MemoryTokens::new()),
            b"conformance".to_vec(),
        )));
        Bench { cfg }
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

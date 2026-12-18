//! Talks to GitHub: the real feed, the real redirect chain, the real signature. Skipped with
//! `NET=0` (see AGENTS.md: tests that touch the network must be skippable).

use bookx_update::feed::{self, LATEST_URL};
use bookx_update::fetch::{self, Check};
use bookx_update::net::{HttpTransport, Transport};
use bookx_update::verify::{self, TrustRoot};

fn offline() -> bool {
    std::env::var("NET").is_ok_and(|v| v == "0")
}

#[test]
fn the_live_feed_names_a_release_whose_signature_verifies() {
    if offline() {
        return;
    }
    let t = HttpTransport::new();
    // an old version asks for the newest release
    let check = fetch::check_latest(&t, LATEST_URL, &feed::Origin::Github, "0.0.1", None)
        .expect("the feed answers");
    let Check::Available { release, .. } = check else {
        panic!("0.0.1 must be older than the latest release");
    };
    assert!(release.asset(feed::SUMS_NAME).is_some());
    assert!(release.asset(feed::SUMS_BUNDLE_NAME).is_some());

    // the newest release's signed checksums verify with the pinned trust anchors: this is the real
    // chain (GitHub -> objects.githubusercontent.com redirect, Sigstore bundle, Rekor, Fulcio)
    let sums = t
        .get(
            &release.asset(feed::SUMS_NAME).unwrap().url,
            256 * 1024,
            None,
        )
        .expect("SHA256SUMS downloads (through a redirect)");
    let bundle = t
        .get(
            &release.asset(feed::SUMS_BUNDLE_NAME).unwrap().url,
            256 * 1024,
            None,
        )
        .expect("the bundle downloads");
    verify::verify_bundle(
        &bundle.body,
        &sums.body,
        &release.tag,
        &TrustRoot::production(),
    )
    .expect("the live signature verifies");
    let listed = verify::parse_sums(&String::from_utf8_lossy(&sums.body));
    assert!(listed.keys().any(|k| k.ends_with("linux-x86_64.tar.gz")));
}

#[test]
fn an_etag_makes_the_second_ask_free() {
    if offline() {
        return;
    }
    let t = HttpTransport::new();
    let first = t.get(LATEST_URL, 2 << 20, None).expect("first ask");
    let Some(etag) = first.etag else { return };
    let second = t.get(LATEST_URL, 2 << 20, Some(&etag)).expect("second ask");
    assert_eq!(second.status, 304);
}

#[test]
fn a_foreign_address_is_never_fetched() {
    let t = HttpTransport::new();
    assert!(t.get("https://example.com/", 1024, None).is_err());
    assert!(t.get("http://github.com/", 1024, None).is_err());
}

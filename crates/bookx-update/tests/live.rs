//! Talks to GitHub: the real "latest release" page, the real redirect chain, the real signature.
//! Skipped with `NET=0` (see AGENTS.md: tests that touch the network must be skippable).

use bookx_update::feed::{self, LATEST_URL};
use bookx_update::fetch::{self, Check};
use bookx_update::net::{HttpTransport, Transport};
use bookx_update::verify::{self, TrustRoot};

fn offline() -> bool {
    std::env::var("NET").is_ok_and(|v| v == "0")
}

#[test]
fn the_live_latest_page_names_a_release_whose_signature_verifies() {
    if offline() {
        return;
    }
    let t = HttpTransport::new();
    // an old version asks for the newest release
    let check = fetch::check_latest(&t, LATEST_URL, &feed::Origin::Github, "0.0.1")
        .expect("the latest page redirects to the newest release");
    let Check::Available { release } = check else {
        panic!("0.0.1 must be older than the latest release");
    };

    // the newest release's signed checksums verify with the pinned trust anchors: this is the real
    // chain (github.com -> objects.githubusercontent.com redirect, Sigstore bundle, Rekor, Fulcio)
    let sums = t
        .get(&release.asset(feed::SUMS_NAME).unwrap().url, 256 * 1024)
        .expect("SHA256SUMS downloads (through a redirect)");
    let bundle = t
        .get(
            &release.asset(feed::SUMS_BUNDLE_NAME).unwrap().url,
            256 * 1024,
        )
        .expect("the bundle downloads");
    verify::verify_bundle(&bundle, &sums, &release.tag, &TrustRoot::production())
        .expect("the live signature verifies");
    let listed = verify::parse_sums(&String::from_utf8_lossy(&sums));
    assert!(listed.keys().any(|k| k.ends_with("linux-x86_64.tar.gz")));
    // the signed list is what says which files exist: every name the updater asks for is in it
    for a in &release.assets {
        if a.name.starts_with("bookx") {
            assert!(
                listed.contains_key(&a.name),
                "{} is not in the signed list",
                a.name
            );
        }
    }
}

#[test]
fn a_foreign_address_is_never_fetched() {
    let t = HttpTransport::new();
    assert!(t.get("https://example.com/", 1024).is_err());
    assert!(t.get("http://github.com/", 1024).is_err());
    assert!(t.location("https://example.com/").is_err());
}

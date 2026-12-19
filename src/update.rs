//! Updates: tell the user when a newer release exists, download it as a background job, and ask
//! before closing Bookx to install it.
//!
//! The engine is `bookx-update` (feed, install kind, Sigstore-verified download, unpack, swap).
//! This module is the glue: the state the banner and dialogs show, the schedule, the job and the
//! hand-over to the installer. The decisions are pure functions with unit tests; the threads only
//! do the slow parts. Offline mode and the Preferences switch stop every request.
//!
//! What "install" means depends on how Bookx was installed (`bookx_update::kind`):
//! a folder swap by the new program after this one closes (tarball, Windows zip, macOS app), a
//! package handed to PackageKit (`.deb`, `.rpm`: the system asks for the password), or a bundle
//! opened with the system's installer (Flatpak). Anything else shows the release page.

use crate::i18n::{tr, trf};
use bookx_update::feed::{self, Release};
use bookx_update::fetch::{Check, Phase};
use bookx_update::kind::{self, Action, Kind, Probe};
use bookx_update::net::{HttpTransport, Transport};
use bookx_update::swap;
use bookx_update::verify::TrustRoot;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// How often the start-up check may ask GitHub.
pub const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
/// How long after asking to close Bookx the swap stays armed (a save prompt may take a while).
pub const ARM_SECS: u64 = 300;

/// What the app remembers between runs (not exported with the settings).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memo {
    /// Unix seconds of the last answer from the feed.
    pub last_check: i64,
    /// A version the user chose to skip.
    pub skipped: String,
}

/// The first version whose program can act as the swap helper (`bookx --apply-update`): the helper is the NEW
/// program started from the staging folder, so a release older than this would just start as a normal app.
pub const SWAP_HELPER_SINCE: &str = "0.14.0";

/// A release that can replace this copy, and how.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub release: Release,
    pub kind: Kind,
    pub action: Action,
    /// The release file for this install, when there is one.
    pub asset: Option<String>,
}

impl Offer {
    pub fn version(&self) -> String {
        self.release.version.to_string()
    }
}

/// A verified download waiting for the user's go-ahead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub offer: Offer,
    /// The verified package or bundle (PackageKit, Flatpak).
    pub file: PathBuf,
    /// The unpacked program folder and what to swap (tarball, Windows, macOS).
    pub swap: Option<swap::Job>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    Idle,
    Checking {
        manual: bool,
    },
    Available(Offer),
    Downloading {
        offer: Offer,
        job: u64,
    },
    Ready(Ready),
    /// Waiting for Bookx to close; the helper takes over then.
    Closing(Ready),
    Installing(Offer),
    /// Installed by the package service; a restart starts the new version.
    Installed(Offer),
    Failed {
        offer: Option<Offer>,
        message: String,
    },
}

// ----- decisions -----

/// Is it time for the start-up check?
pub fn due(enabled: bool, offline: bool, now: i64, last: i64) -> bool {
    enabled && !offline && (last <= 0 || now - last >= CHECK_INTERVAL_SECS || last > now + 86_400)
}

/// What can be done with `release` on an install of this `kind`.
pub fn offer_for(release: &Release, kind: &Kind, arch: &str) -> Offer {
    let mut action = kind::action(kind, arch);
    let asset =
        kind::asset_name(kind, &release.version.to_string()).filter(|n| release.asset(n).is_some());
    if !matches!(action, Action::Manual(_)) && asset.is_none() {
        action = Action::Manual("This release has no download for this kind of install.");
    }
    let has_helper = bookx_update::version::Version::parse(SWAP_HELPER_SINCE)
        .is_some_and(|min| release.version >= min);
    if action == Action::SwapFolder && !has_helper {
        action = Action::Manual(
            "This version cannot install itself; download it from the release page.",
        );
    }
    if !matches!(action, Action::Manual(_))
        && (release.asset(feed::SUMS_NAME).is_none()
            || release.asset(feed::SUMS_BUNDLE_NAME).is_none())
    {
        action = Action::Manual("This release has no signed checksums.");
    }
    Offer {
        release: release.clone(),
        kind: kind.clone(),
        action,
        asset,
    }
}

/// The text and button of the banner for a state, or `None` when no banner is shown.
pub fn banner_for(s: &State) -> Option<(String, Option<String>)> {
    let v = |o: &Offer| o.version();
    Some(match s {
        State::Idle | State::Checking { .. } => return None,
        State::Available(o) => (
            trf("Bookx {} is available", &[&v(o)]),
            Some(match o.action {
                Action::Manual(_) => tr("Download Page"),
                _ => tr("Update"),
            }),
        ),
        State::Downloading { offer, .. } => (trf("Downloading Bookx {}", &[&v(offer)]), None),
        State::Ready(r) => match r.offer.action {
            Action::SwapFolder => (
                trf("Bookx {} is ready", &[&v(&r.offer)]),
                Some(tr("Restart and Update")),
            ),
            Action::PackageKit => (
                trf("Bookx {} is ready to install", &[&v(&r.offer)]),
                Some(tr("Install")),
            ),
            _ => (
                trf("Bookx {} is downloaded", &[&v(&r.offer)]),
                Some(tr("Open Installer")),
            ),
        },
        State::Closing(r) => (trf("Closing Bookx to install {}", &[&v(&r.offer)]), None),
        State::Installing(o) => (trf("Installing Bookx {}", &[&v(o)]), None),
        State::Installed(o) => (trf("Bookx {} is installed", &[&v(o)]), Some(tr("Restart"))),
        State::Failed { offer, message } => (
            trf("The update failed: {}", &[message]),
            offer.as_ref().map(|_| tr("Download Page")),
        ),
    })
}

/// "Downloading 12 of 80 MB".
pub fn progress_line(phase: Phase, done: u64, total: Option<u64>) -> String {
    let mb = |b: u64| (b as f64 / 1_048_576.0).round() as u64;
    match phase {
        Phase::Signature => tr("Checking the signature"),
        Phase::Download => match total {
            Some(t) if t > 0 => trf("Downloading {} of {} MB", &[&mb(done), &mb(t)]),
            _ => trf("Downloading {} MB", &[&mb(done)]),
        },
        Phase::Check => tr("Checking the download"),
    }
}

/// Fraction of the job for the three phases: the download is most of it.
pub fn progress_fraction(phase: Phase, done: u64, total: Option<u64>) -> f64 {
    match phase {
        Phase::Signature => 0.02,
        Phase::Download => match total {
            Some(t) if t > 0 => 0.02 + 0.9 * (done as f64 / t as f64).clamp(0.0, 1.0),
            _ => 0.5,
        },
        Phase::Check => 0.95,
    }
}

// ----- test hooks -----

/// Where the feed is read from (`BOOKX_UPDATE_FEED` for the UI tests).
pub fn feed_url() -> (String, bool) {
    match std::env::var("BOOKX_UPDATE_FEED") {
        Ok(u) if !u.is_empty() => (u, true),
        _ => (feed::LATEST_URL.to_string(), false),
    }
}

/// The running version, or the one a test pretends to be (`BOOKX_UPDATE_CURRENT`).
pub fn current_version() -> String {
    match std::env::var("BOOKX_UPDATE_CURRENT") {
        Ok(v) if bookx_update::version::Version::parse(&v).is_some() => v,
        _ => env!("CARGO_PKG_VERSION").to_string(),
    }
}

/// How this copy was installed, or what a test says (`BOOKX_UPDATE_KIND`, with
/// `BOOKX_UPDATE_ROOT` for the folder kinds).
pub fn install_kind() -> Kind {
    if let Ok(k) = std::env::var("BOOKX_UPDATE_KIND") {
        let root = PathBuf::from(std::env::var("BOOKX_UPDATE_ROOT").unwrap_or_default());
        return match k.as_str() {
            "deb" => Kind::Deb,
            "rpm" => Kind::Rpm,
            "flatpak" => Kind::Flatpak,
            "pacman" => Kind::Pacman,
            "tarball" => Kind::LinuxPortable { root },
            "windows" => Kind::WindowsPortable { root },
            "mac" => Kind::MacApp { root },
            _ => Kind::Source,
        };
    }
    kind::detect(&Probe::from_system())
}

/// Where the files of a release come from: GitHub, or the test server's own address.
pub fn feed_origin() -> feed::Origin {
    let (url, test) = feed_url();
    if !test {
        return feed::Origin::Github;
    }
    match url::Url::parse(&url) {
        Ok(u) => feed::Origin::Test(u.origin().ascii_serialization()),
        Err(_) => feed::Origin::Github,
    }
}

pub fn arch() -> String {
    std::env::var("BOOKX_UPDATE_ARCH").unwrap_or_else(|_| std::env::consts::ARCH.to_string())
}

pub fn updates_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "adhadse", "Bookx")
        .map(|d| d.cache_dir().join("updates"))
        .unwrap_or_else(|| std::env::temp_dir().join("bookx-updates"))
}

pub fn outcome_log() -> PathBuf {
    updates_dir().join("apply.log")
}

pub fn transport() -> Box<dyn Transport + Send> {
    if feed_url().1 {
        Box::new(HttpTransport::for_tests())
    } else {
        Box::new(HttpTransport::new())
    }
}

/// The signature check: always Sigstore, except that a debug build or a build with the `update-test` feature
/// may skip it under test (`BOOKX_UPDATE_NO_SIGNATURE=1`); a release build cannot.
pub fn sums_check()
-> Box<dyn Fn(&[u8], &[u8], &str) -> Result<(), bookx_update::UpdateError> + Send> {
    #[cfg(any(debug_assertions, feature = "update-test"))]
    if std::env::var_os("BOOKX_UPDATE_NO_SIGNATURE").is_some() {
        return Box::new(|_, _, _| Ok(()));
    }
    let trust = TrustRoot::production();
    Box::new(move |b, s, t| bookx_update::verify::verify_bundle(b, s, t, &trust).map(|_| ()))
}

/// The harnesses set `BOOKX_UPDATE_AUTO=off` so no test run asks GitHub by itself.
pub fn auto_allowed() -> bool {
    std::env::var("BOOKX_UPDATE_AUTO").map_or(true, |v| v != "off")
}

/// Seconds between the window opening and the start-up check (`BOOKX_UPDATE_DELAY` for tests).
pub fn start_delay() -> u64 {
    std::env::var("BOOKX_UPDATE_DELAY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8)
}

/// Under test the folder kinds name a root that does not hold the running binary: the executable
/// is taken to be at the usual place inside that root.
pub fn override_exe(exe: &std::path::Path, kind: &Kind) -> PathBuf {
    if std::env::var_os("BOOKX_UPDATE_KIND").is_none() {
        return exe.to_path_buf();
    }
    match kind {
        Kind::LinuxPortable { root } => root.join("usr/bin/bookx"),
        Kind::WindowsPortable { root } => root.join("bin/bookx.exe"),
        Kind::MacApp { root } => root.join("Contents/MacOS/bookx-bin"),
        _ => exe.to_path_buf(),
    }
}

/// What a finished check changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckOutcome {
    /// The state to show next.
    pub state: State,
    /// A short message for the user (a toast), if one is due.
    pub say: Option<String>,
    /// The check got an answer from the feed: remember the time.
    pub record_time: bool,
}

/// The state and the message after a check, from what the check answered. `manual` = the user asked;
/// `skipped` = the version the user chose to skip; `prev` = the state before the check.
pub fn after_check(
    r: &Result<Check, bookx_update::UpdateError>,
    prev: &State,
    manual: bool,
    kind: &Kind,
    arch: &str,
    skipped: &str,
    current: &str,
) -> CheckOutcome {
    match r {
        Ok(Check::UpToDate) => CheckOutcome {
            state: State::Idle,
            say: manual.then(|| trf("Bookx {} is the latest version", &[&current])),
            record_time: true,
        },
        Ok(Check::Available { release }) => {
            let offer = offer_for(release, kind, arch);
            let hide = !manual && skipped == offer.release.tag;
            CheckOutcome {
                state: if hide {
                    State::Idle
                } else {
                    State::Available(offer)
                },
                say: None,
                record_time: true,
            }
        }
        Err(e) => CheckOutcome {
            // a failed check never takes away an offer the user already has
            state: match prev {
                State::Available(_) => prev.clone(),
                _ => State::Idle,
            },
            say: manual.then(|| trf("Could not check for updates: {}", &[&e.to_string()])),
            record_time: false,
        },
    }
}

/// What the helper's log says to the user at the next start.
pub fn outcome_message(o: &swap::Outcome, current: &str) -> String {
    match o {
        swap::Outcome::Updated => trf("Bookx was updated to {}", &[&current]),
        swap::Outcome::Failed(m) => trf("The update could not be installed: {}", &[m]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_update::feed::Asset;
    use bookx_update::version::Version;

    fn release(tag: &str, names: &[&str]) -> Release {
        Release {
            tag: tag.into(),
            version: Version::parse(tag).unwrap(),
            page_url: format!("https://github.com/adhadse/Bookx/releases/tag/{tag}"),
            assets: names
                .iter()
                .map(|n| Asset {
                    name: n.to_string(),
                    url: format!("https://github.com/adhadse/Bookx/releases/download/{tag}/{n}"),
                    size: 1,
                })
                .collect(),
        }
    }

    fn full(tag: &str) -> Release {
        let v = tag.trim_start_matches('v');
        release(
            tag,
            &[
                "SHA256SUMS",
                "SHA256SUMS.sigstore.json",
                &format!("bookx_{v}_amd64.deb"),
                &format!("bookx-{v}.x86_64.rpm"),
                &format!("bookx-{v}-x86_64.flatpak"),
                &format!("bookx-{v}-linux-x86_64.tar.gz"),
                &format!("bookx-{v}-windows-x64.zip"),
                &format!("bookx-{v}-macos-arm64.zip"),
            ],
        )
    }

    #[test]
    fn the_start_up_check_is_daily_and_never_when_off_or_offline() {
        let now = 1_800_000_000;
        assert!(due(true, false, now, 0), "never asked");
        assert!(due(true, false, now, now - CHECK_INTERVAL_SECS));
        assert!(!due(true, false, now, now - CHECK_INTERVAL_SECS + 60));
        assert!(!due(false, false, now, 0), "switched off");
        assert!(!due(true, true, now, 0), "offline mode");
        assert!(due(true, false, now, now + 10 * 86_400), "a clock set back");
    }

    #[test]
    fn every_install_kind_picks_its_own_file_and_way() {
        let r = full("v0.14.0");
        let cases = [
            (Kind::Deb, "bookx_0.14.0_amd64.deb", Action::PackageKit),
            (Kind::Rpm, "bookx-0.14.0.x86_64.rpm", Action::PackageKit),
            (
                Kind::Flatpak,
                "bookx-0.14.0-x86_64.flatpak",
                Action::OpenBundle,
            ),
            (
                Kind::LinuxPortable { root: "/x".into() },
                "bookx-0.14.0-linux-x86_64.tar.gz",
                Action::SwapFolder,
            ),
            (
                Kind::WindowsPortable { root: "/x".into() },
                "bookx-0.14.0-windows-x64.zip",
                Action::SwapFolder,
            ),
        ];
        for (k, asset, action) in cases {
            let o = offer_for(&r, &k, "x86_64");
            assert_eq!(o.asset.as_deref(), Some(asset), "{k:?}");
            assert_eq!(o.action, action, "{k:?}");
        }
        let o = offer_for(&r, &Kind::MacApp { root: "/x".into() }, "aarch64");
        assert_eq!(o.asset.as_deref(), Some("bookx-0.14.0-macos-arm64.zip"));
        assert_eq!(o.action, Action::SwapFolder);
    }

    #[test]
    fn what_cannot_be_updated_shows_the_page_instead() {
        let r = full("v0.14.0");
        for k in [Kind::Source, Kind::Pacman] {
            assert!(
                matches!(offer_for(&r, &k, "x86_64").action, Action::Manual(_)),
                "{k:?}"
            );
        }
        // an Intel Mac and an ARM Linux have no download yet
        assert!(matches!(
            offer_for(&r, &Kind::MacApp { root: "/x".into() }, "x86_64").action,
            Action::Manual(_)
        ));
        assert!(matches!(
            offer_for(&r, &Kind::Deb, "aarch64").action,
            Action::Manual(_)
        ));
        // a release without the file for this install, or without signed checksums
        let no_deb = release("v0.14.0", &["SHA256SUMS", "SHA256SUMS.sigstore.json"]);
        assert!(matches!(
            offer_for(&no_deb, &Kind::Deb, "x86_64").action,
            Action::Manual(_)
        ));
        let unsigned = release("v0.14.0", &["bookx_0.14.0_amd64.deb"]);
        assert!(matches!(
            offer_for(&unsigned, &Kind::Deb, "x86_64").action,
            Action::Manual(_)
        ));
    }

    #[test]
    fn a_release_without_the_swap_helper_is_not_installed_over_a_folder() {
        let k = Kind::LinuxPortable { root: "/x".into() };
        // 0.13.1 and older cannot act as the helper: show the page
        let old = offer_for(&full("v0.13.1"), &k, "x86_64");
        assert!(matches!(old.action, Action::Manual(_)));
        // the first release with the helper and everything after it can
        for t in ["v0.14.0", "v0.14.1", "v1.0.0", "v99.0.0"] {
            assert_eq!(
                offer_for(&full(t), &k, "x86_64").action,
                Action::SwapFolder,
                "{t}"
            );
        }
        // a package install does not use the helper to install, so it is not held back
        assert_eq!(
            offer_for(&full("v0.13.1"), &Kind::Deb, "x86_64").action,
            Action::PackageKit
        );
    }

    fn offer(action: Action) -> Offer {
        Offer {
            release: full("v0.14.0"),
            kind: Kind::Deb,
            action,
            asset: Some("x".into()),
        }
    }

    #[test]
    fn the_banner_says_what_is_going_on_and_offers_the_next_step() {
        assert_eq!(banner_for(&State::Idle), None);
        assert_eq!(banner_for(&State::Checking { manual: true }), None);
        let (t, b) = banner_for(&State::Available(offer(Action::PackageKit))).unwrap();
        assert_eq!(
            (t.as_str(), b.as_deref()),
            ("Bookx 0.14.0 is available", Some("Update"))
        );
        let (_, b) = banner_for(&State::Available(offer(Action::Manual("x")))).unwrap();
        assert_eq!(b.as_deref(), Some("Download Page"));
        let (t, b) = banner_for(&State::Downloading {
            offer: offer(Action::SwapFolder),
            job: 1,
        })
        .unwrap();
        assert_eq!((t.as_str(), b), ("Downloading Bookx 0.14.0", None));
        let ready = |a| {
            State::Ready(Ready {
                offer: offer(a),
                file: "/f".into(),
                swap: None,
            })
        };
        assert_eq!(
            banner_for(&ready(Action::SwapFolder)).unwrap().1.as_deref(),
            Some("Restart and Update")
        );
        assert_eq!(
            banner_for(&ready(Action::PackageKit)).unwrap().1.as_deref(),
            Some("Install")
        );
        assert_eq!(
            banner_for(&ready(Action::OpenBundle)).unwrap().1.as_deref(),
            Some("Open Installer")
        );
        assert_eq!(
            banner_for(&State::Installed(offer(Action::PackageKit)))
                .unwrap()
                .1
                .as_deref(),
            Some("Restart")
        );
        let (t, _) = banner_for(&State::Failed {
            offer: None,
            message: "boom".into(),
        })
        .unwrap();
        assert_eq!(t, "The update failed: boom");
        // no label ends in an ellipsis
        for s in [
            State::Available(offer(Action::SwapFolder)),
            State::Downloading {
                offer: offer(Action::SwapFolder),
                job: 1,
            },
            State::Installing(offer(Action::PackageKit)),
            State::Closing(Ready {
                offer: offer(Action::SwapFolder),
                file: "/f".into(),
                swap: None,
            }),
        ] {
            let (t, b) = banner_for(&s).unwrap();
            assert!(!t.ends_with('…') && !t.ends_with("..."), "{t}");
            assert!(b.is_none_or(|b| !b.ends_with('…')));
        }
    }

    fn available(tag: &str) -> Result<Check, bookx_update::UpdateError> {
        Ok(Check::Available {
            release: Box::new(full(tag)),
        })
    }

    #[test]
    fn a_check_with_nothing_new_says_so_only_when_asked() {
        let kind = Kind::Deb;
        let up = Ok(Check::UpToDate);
        let o = after_check(&up, &State::Idle, true, &kind, "x86_64", "", "0.14.0");
        assert_eq!(o.state, State::Idle);
        assert_eq!(o.say.as_deref(), Some("Bookx 0.14.0 is the latest version"));
        assert!(o.record_time);
        let o = after_check(&up, &State::Idle, false, &kind, "x86_64", "", "0.14.0");
        assert_eq!(o.say, None, "the start-up check is silent");
    }

    #[test]
    fn a_newer_release_becomes_an_offer_unless_it_was_skipped() {
        let kind = Kind::Deb;
        let o = after_check(
            &available("v0.15.0"),
            &State::Idle,
            false,
            &kind,
            "x86_64",
            "",
            "0.14.0",
        );
        let State::Available(offer) = &o.state else {
            panic!("{:?}", o.state)
        };
        assert_eq!(offer.version(), "0.15.0");
        assert_eq!(offer.action, Action::PackageKit);
        assert!(o.record_time && o.say.is_none());
        // skipped: the automatic check stays quiet, the user asking still gets it
        let o = after_check(
            &available("v0.15.0"),
            &State::Idle,
            false,
            &kind,
            "x86_64",
            "v0.15.0",
            "0.14.0",
        );
        assert_eq!(o.state, State::Idle);
        let o = after_check(
            &available("v0.15.0"),
            &State::Idle,
            true,
            &kind,
            "x86_64",
            "v0.15.0",
            "0.14.0",
        );
        assert!(matches!(o.state, State::Available(_)));
        // a newer release than the skipped one is offered again
        let o = after_check(
            &available("v0.16.0"),
            &State::Idle,
            false,
            &kind,
            "x86_64",
            "v0.15.0",
            "0.14.0",
        );
        assert!(matches!(o.state, State::Available(_)));
    }

    #[test]
    fn a_failed_check_keeps_an_offer_and_speaks_only_when_asked() {
        let err = Err(bookx_update::UpdateError::Network(
            "the server answered 403".into(),
        ));
        let held = State::Available(offer(Action::PackageKit));
        let o = after_check(&err, &held, false, &Kind::Deb, "x86_64", "", "0.14.0");
        assert_eq!(o.state, held, "an offer already shown stays");
        assert_eq!(o.say, None);
        assert!(
            !o.record_time,
            "a failure is not an answer: ask again next start"
        );
        let o = after_check(&err, &State::Idle, true, &Kind::Deb, "x86_64", "", "0.14.0");
        assert_eq!(o.state, State::Idle);
        assert_eq!(
            o.say.as_deref(),
            Some("Could not check for updates: the server answered 403")
        );
        let o = after_check(
            &err,
            &State::Checking { manual: true },
            true,
            &Kind::Deb,
            "x86_64",
            "",
            "0.14.0",
        );
        assert_eq!(o.state, State::Idle);
    }

    #[test]
    fn what_the_helper_left_is_told_at_the_next_start() {
        assert_eq!(
            outcome_message(&swap::Outcome::Updated, "0.14.0"),
            "Bookx was updated to 0.14.0"
        );
        assert_eq!(
            outcome_message(&swap::Outcome::Failed("no permission".into()), "0.14.0"),
            "The update could not be installed: no permission"
        );
    }

    #[test]
    fn progress_text_and_fraction_follow_the_phase() {
        assert_eq!(
            progress_line(Phase::Download, 12 << 20, Some(80 << 20)),
            "Downloading 12 of 80 MB"
        );
        assert_eq!(
            progress_line(Phase::Download, 5 << 20, None),
            "Downloading 5 MB"
        );
        assert_eq!(
            progress_line(Phase::Signature, 0, None),
            "Checking the signature"
        );
        assert_eq!(
            progress_line(Phase::Check, 0, None),
            "Checking the download"
        );
        let a = progress_fraction(Phase::Signature, 0, None);
        let b = progress_fraction(Phase::Download, 40, Some(80));
        let c = progress_fraction(Phase::Download, 80, Some(80));
        let d = progress_fraction(Phase::Check, 0, None);
        assert!(a < b && b < c && c < d && d < 1.0);
        assert!(progress_fraction(Phase::Download, 999, Some(80)) <= 0.95);
    }

    #[test]
    fn the_memo_survives_a_round_trip_and_older_files_load() {
        let m = Memo {
            last_check: 5,
            skipped: "v0.14.0".into(),
        };
        let s = serde_json::to_string(&m).unwrap();
        assert_eq!(serde_json::from_str::<Memo>(&s).unwrap(), m);
        assert_eq!(serde_json::from_str::<Memo>("{}").unwrap(), Memo::default());
    }

    #[test]
    fn a_bad_current_version_in_the_environment_is_ignored() {
        // only the parse rule is tested: the environment is shared between tests
        assert!(bookx_update::version::Version::parse("not-a-version").is_none());
        assert_eq!(env!("CARGO_PKG_VERSION").split('.').count(), 3);
    }
}

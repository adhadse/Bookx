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
use crate::jobs;
use bookx_update::feed::{self, Release};
use bookx_update::fetch::{self, Check, Phase};
use bookx_update::kind::{self, Action, Kind, Probe};
use bookx_update::net::{HttpTransport, Transport};
use bookx_update::swap;
use bookx_update::verify::TrustRoot;
use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};
use serde::{Deserialize, Serialize};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often the start-up check may ask GitHub.
pub const CHECK_INTERVAL_SECS: i64 = 24 * 60 * 60;
/// How long after asking to close Bookx the swap stays armed (a save prompt may take a while).
const ARM_SECS: u64 = 300;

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
fn feed_origin() -> feed::Origin {
    let (url, test) = feed_url();
    if !test {
        return feed::Origin::Github;
    }
    match url::Url::parse(&url) {
        Ok(u) => feed::Origin::Test(u.origin().ascii_serialization()),
        Err(_) => feed::Origin::Github,
    }
}

fn arch() -> String {
    std::env::var("BOOKX_UPDATE_ARCH").unwrap_or_else(|_| std::env::consts::ARCH.to_string())
}

fn updates_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "adhadse", "Bookx")
        .map(|d| d.cache_dir().join("updates"))
        .unwrap_or_else(|| std::env::temp_dir().join("bookx-updates"))
}

fn outcome_log() -> PathBuf {
    updates_dir().join("apply.log")
}

fn transport() -> Box<dyn Transport + Send> {
    if feed_url().1 {
        Box::new(HttpTransport::for_tests())
    } else {
        Box::new(HttpTransport::new())
    }
}

/// The signature check: always Sigstore, except that a debug build or a build with the `update-test` feature
/// may skip it under test (`BOOKX_UPDATE_NO_SIGNATURE=1`); a release build cannot.
fn sums_check() -> Box<dyn Fn(&[u8], &[u8], &str) -> Result<(), bookx_update::UpdateError> + Send> {
    #[cfg(any(debug_assertions, feature = "update-test"))]
    if std::env::var_os("BOOKX_UPDATE_NO_SIGNATURE").is_some() {
        return Box::new(|_, _, _| Ok(()));
    }
    let trust = TrustRoot::production();
    Box::new(move |b, s, t| bookx_update::verify::verify_bundle(b, s, t, &trust).map(|_| ()))
}

// ----- the state -----

thread_local! {
    static STATE: RefCell<State> = const { RefCell::new(State::Idle) };
    static SHARED: RefCell<Option<crate::ui::SharedRef>> = const { RefCell::new(None) };
    static LISTENERS: RefCell<Vec<Rc<dyn Fn()>>> = const { RefCell::new(Vec::new()) };
    static NOTIFY: RefCell<Option<Rc<dyn Fn(String)>>> = const { RefCell::new(None) };
    static ARMED: RefCell<Option<(swap::Job, Instant)>> = const { RefCell::new(None) };
    static RESTART: RefCell<Option<(PathBuf, Instant)>> = const { RefCell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

pub fn state() -> State {
    STATE.with(|s| s.borrow().clone())
}

fn set_state(s: State) {
    STATE.with(|c| *c.borrow_mut() = s);
    let ls: Vec<_> = LISTENERS.with(|l| l.borrow().clone());
    for l in ls {
        l();
    }
}

/// Called after every change of the state (the banner and the Preferences row follow it).
pub fn subscribe(f: Rc<dyn Fn()>) {
    LISTENERS.with(|l| l.borrow_mut().push(f));
}

/// Where short messages go (a toast).
pub fn set_notifier(f: Rc<dyn Fn(String)>) {
    NOTIFY.with(|n| *n.borrow_mut() = Some(f));
}

fn say(msg: String) {
    if let Some(f) = NOTIFY.with(|n| n.borrow().clone()) {
        f(msg);
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn with_cfg<R>(f: impl FnOnce(&mut crate::config::Config) -> R) -> Option<R> {
    SHARED.with(|s| s.borrow().as_ref().map(|sh| f(&mut sh.cfg.borrow_mut())))
}

fn offline() -> bool {
    crate::privacy::is_offline() || with_cfg(|c| c.offline).unwrap_or(false)
}

fn enabled() -> bool {
    auto_allowed() && with_cfg(|c| c.update_check).unwrap_or(true)
}

/// The harnesses set `BOOKX_UPDATE_AUTO=off` so no test run asks GitHub by itself.
fn auto_allowed() -> bool {
    std::env::var("BOOKX_UPDATE_AUTO").map_or(true, |v| v != "off")
}

/// Seconds between the window opening and the start-up check (`BOOKX_UPDATE_DELAY` for tests).
fn start_delay() -> u64 {
    std::env::var("BOOKX_UPDATE_DELAY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(8)
}

/// Called once when the main window exists: remembers the app state, reports what a previous
/// update did, clears leftovers and starts the daily check.
pub fn start(shared: &crate::ui::SharedRef) {
    SHARED.with(|s| *s.borrow_mut() = Some(shared.clone()));
    let kind = install_kind();
    let root = match &kind {
        Kind::LinuxPortable { root } | Kind::WindowsPortable { root } | Kind::MacApp { root } => {
            Some(root.clone())
        }
        _ => None,
    };
    match swap::take_outcome(&outcome_log()) {
        Some(swap::Outcome::Updated) => {
            let v = current_version();
            glib::timeout_add_local_once(Duration::from_millis(2500), move || {
                say(trf("Bookx was updated to {}", &[&v]));
            });
        }
        Some(swap::Outcome::Failed(m)) => {
            glib::timeout_add_local_once(Duration::from_millis(2500), move || {
                say(trf("The update could not be installed: {}", &[&m]));
            });
        }
        None => {}
    }
    swap::clean_leftovers(&updates_dir(), root.as_deref());
    let (now, last) = with_cfg(|c| (now_secs(), c.update_memo.last_check)).unwrap_or((0, 0));
    if due(enabled(), offline(), now, last) {
        glib::timeout_add_local_once(Duration::from_secs(start_delay()), || check(false));
    }
}

/// Asks the feed. `manual` = the user asked: say the result even when there is nothing new.
pub fn check(manual: bool) {
    if BUSY.get() {
        return;
    }
    if offline() {
        if manual {
            say(tr("Offline mode is on (Preferences → Privacy)"));
        }
        return;
    }
    if !manual && !enabled() {
        return;
    }
    if !matches!(
        state(),
        State::Idle | State::Available(_) | State::Failed { .. }
    ) {
        return;
    }
    BUSY.set(true);
    let prev = state();
    set_state(State::Checking { manual });
    let (url, _) = feed_url();
    let origin = feed_origin();
    let current = current_version();
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || {
            let t = transport();
            fetch::check_latest(&*t, &url, &origin, &current)
        })
        .await;
        BUSY.set(false);
        let r = match r {
            Ok(r) => r,
            Err(_) => {
                set_state(prev);
                return;
            }
        };
        finish_check(manual, prev, r);
    });
}

fn finish_check(manual: bool, prev: State, r: Result<Check, bookx_update::UpdateError>) {
    match r {
        Ok(Check::UpToDate) => {
            with_cfg(|c| {
                c.update_memo.last_check = now_secs();
                c.save();
            });
            set_state(State::Idle);
            if manual {
                say(trf("Bookx {} is the latest version", &[&current_version()]));
            }
        }
        Ok(Check::Available { release }) => {
            let offer = offer_for(&release, &install_kind(), &arch());
            let skipped = with_cfg(|c| {
                c.update_memo.last_check = now_secs();
                c.save();
                c.update_memo.skipped.clone()
            })
            .unwrap_or_default();
            if !manual && skipped == offer.release.tag {
                set_state(State::Idle);
            } else {
                set_state(State::Available(offer));
            }
        }
        Err(e) => {
            set_state(match prev {
                State::Available(_) => prev,
                _ => State::Idle,
            });
            if manual {
                say(trf("Could not check for updates: {}", &[&e.to_string()]));
            }
        }
    }
}

/// "Not this version": no banner until a newer one.
pub fn skip() {
    if let State::Available(o) = state() {
        with_cfg(|c| {
            c.update_memo.skipped = o.release.tag.clone();
            c.save();
        });
        set_state(State::Idle);
    }
}

/// The banner's button.
pub fn act() {
    match state() {
        State::Available(o) => match o.action {
            Action::Manual(_) => open_page(&o.release.page_url),
            _ => download(o),
        },
        State::Ready(r) => confirm_apply(r),
        State::Installed(_) => restart_now(),
        State::Failed { offer: Some(o), .. } => open_page(&o.release.page_url),
        _ => {}
    }
}

pub fn open_page(url: &str) {
    if url.starts_with("https://github.com/") {
        let _ = gio::AppInfo::launch_default_for_uri(url, None::<&gio::AppLaunchContext>);
    }
}

// ----- download -----

#[derive(Default)]
struct Shared {
    line: Mutex<Option<(Phase, u64, Option<u64>)>>,
    unpacking: AtomicBool,
}

fn download(offer: Offer) {
    let Some(asset) = offer.asset.clone() else {
        return;
    };
    let title = trf("Update to Bookx {}", &[&offer.version()]);
    let (job, token) = jobs::start(jobs::Kind::Update, &title, true);
    jobs::log(job, &format!("Downloading {asset}"));
    set_state(State::Downloading {
        offer: offer.clone(),
        job,
    });
    let stop = Arc::new(AtomicBool::new(false));
    let shared = Arc::new(Shared::default());
    let done = Rc::new(Cell::new(false));
    {
        // mirrors the progress into the job panel and the Cancel button into the worker
        let (stop, shared, done, token) =
            (stop.clone(), shared.clone(), done.clone(), token.clone());
        glib::timeout_add_local(Duration::from_millis(200), move || {
            if done.get() {
                return glib::ControlFlow::Break;
            }
            if token.is_cancelled() {
                stop.store(true, Ordering::Relaxed);
            }
            if shared.unpacking.load(Ordering::Relaxed) {
                jobs::progress(job, Some(0.97), &tr("Unpacking"));
            } else if let Some((p, d, t)) = *shared.line.lock().unwrap_or_else(|e| e.into_inner()) {
                jobs::progress(
                    job,
                    Some(progress_fraction(p, d, t)),
                    &progress_line(p, d, t),
                );
            }
            glib::ControlFlow::Continue
        });
    }
    let dir = updates_dir().join(offer.version());
    let o2 = offer.clone();
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || run_download(&o2, &asset, &dir, &stop, &shared)).await;
        done.set(true);
        let r = r.unwrap_or_else(|_| {
            Err(bookx_update::UpdateError::Io(
                "the download stopped unexpectedly".into(),
            ))
        });
        match r {
            Ok(ready) => {
                jobs::finish(job, Ok(()));
                set_state(State::Ready(ready.clone()));
                // "then ask": the go-ahead is the next step, no second click on the banner needed
                confirm_apply(ready);
            }
            Err(bookx_update::UpdateError::Cancelled) => {
                jobs::finish(job, Err("Cancelled".into()));
                set_state(State::Available(offer));
            }
            Err(e) => {
                let msg = e.to_string();
                jobs::finish(job, Err(msg.clone()));
                set_state(State::Failed {
                    offer: Some(offer),
                    message: msg,
                });
            }
        }
    });
}

fn run_download(
    offer: &Offer,
    asset: &str,
    dir: &std::path::Path,
    stop: &AtomicBool,
    shared: &Shared,
) -> Result<Ready, bookx_update::UpdateError> {
    use bookx_update::{UpdateError, stage};
    let t = transport();
    let check = sums_check();
    let file = fetch::download_verified(
        &*t,
        &*check,
        &offer.release,
        asset,
        dir,
        stop,
        &mut |p, d, tot| {
            *shared.line.lock().unwrap_or_else(|e| e.into_inner()) = Some((p, d, tot));
        },
    )?;
    let mut ready = Ready {
        offer: offer.clone(),
        file: file.clone(),
        swap: None,
    };
    if offer.action == Action::SwapFolder {
        shared.unpacking.store(true, Ordering::Relaxed);
        let exe = std::env::current_exe().map_err(UpdateError::from)?;
        let target =
            kind::swap_target(&offer.kind, &override_exe(&exe, &offer.kind)).ok_or_else(|| {
                UpdateError::Archive("cannot tell where the program is installed".into())
            })?;
        if !swap::can_replace(&target.root) {
            return Err(UpdateError::Io(format!(
                "Bookx cannot replace {} (no permission); the download is in {}",
                target.root.display(),
                dir.display()
            )));
        }
        let out = dir.join("stage");
        let _ = std::fs::remove_dir_all(&out);
        if asset.ends_with(".zip") {
            stage::extract_zip(&file, &out)?;
        } else {
            stage::extract_tar_gz(&file, &out)?;
        }
        let top = stage::top_folder(&out, &target.exe_rel)?;
        ready.swap = Some(swap::Job {
            pid: std::process::id(),
            root: target.root,
            staged: top,
            exe_rel: target.exe_rel,
            log: outcome_log(),
        });
    }
    Ok(ready)
}

/// Under test the folder kinds name a root that does not hold the running binary: the executable
/// is taken to be at the usual place inside that root.
fn override_exe(exe: &std::path::Path, kind: &Kind) -> PathBuf {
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

// ----- the go-ahead and the install -----

fn confirm_apply(r: Ready) {
    let go = r.clone();
    crate::ui::update::confirm(&r, move || apply(go.clone()));
}

fn apply(r: Ready) {
    match r.offer.action {
        Action::SwapFolder => {
            let Some(job) = r.swap.clone() else { return };
            ARMED.with(|a| *a.borrow_mut() = Some((job, Instant::now())));
            set_state(State::Closing(r.clone()));
            glib::timeout_add_local_once(Duration::from_millis(100), close_all_windows);
            glib::timeout_add_local_once(Duration::from_secs(ARM_SECS), move || {
                // the user kept working (a save prompt was refused): the update waits
                if ARMED.with(|a| a.borrow().is_some()) {
                    ARMED.with(|a| *a.borrow_mut() = None);
                    if matches!(state(), State::Closing(_)) {
                        set_state(State::Ready(r));
                    }
                }
            });
        }
        Action::PackageKit => {
            set_state(State::Installing(r.offer.clone()));
            let offer = r.offer.clone();
            let file = r.file.clone();
            crate::package_kit::install_file(&file, move |res| match res {
                Ok(()) => set_state(State::Installed(offer)),
                Err(crate::package_kit::Failure::Unavailable) => {
                    // no package service on this system: hand the file to the system's installer
                    open_with_system(&r.file);
                    set_state(State::Ready(r));
                    say(tr("Opened the package with your system's installer"));
                }
                Err(crate::package_kit::Failure::Failed(m)) => set_state(State::Failed {
                    offer: Some(offer),
                    message: m,
                }),
            });
        }
        Action::OpenBundle => {
            open_with_system(&r.file);
            set_state(State::Idle);
            say(tr("Opened the update with your system's installer"));
        }
        Action::Manual(_) => {}
    }
}

fn open_with_system(file: &std::path::Path) {
    let f = gio::File::for_path(file);
    let launcher = relm4::gtk::FileLauncher::new(Some(&f));
    let win = relm4::main_adw_application().active_window();
    launcher.launch(win.as_ref(), None::<&gio::Cancellable>, |_| {});
}

fn close_all_windows() {
    let app = relm4::main_adw_application();
    for w in app.windows() {
        w.close();
    }
    if app.windows().is_empty() {
        app.quit();
    }
}

/// The restart after a package install: start the new program once this one has exited.
fn restart_now() {
    let exe = match install_kind() {
        Kind::Deb | Kind::Rpm => PathBuf::from("/usr/bin/bookx"),
        _ => std::env::current_exe().unwrap_or_default(),
    };
    RESTART.with(|r| *r.borrow_mut() = Some((exe, Instant::now())));
    close_all_windows();
}

/// Called when the application shuts down: starts the swap helper or the restart, if one was asked
/// for in the last few minutes.
pub fn on_shutdown() {
    if let Some((job, at)) = ARMED.with(|a| a.borrow_mut().take())
        && at.elapsed() < Duration::from_secs(ARM_SECS)
    {
        if let Err(e) = swap::spawn_helper(&swap::Job {
            pid: std::process::id(),
            ..job
        }) {
            tracing::error!("could not start the update helper: {e}");
        }
        return;
    }
    if let Some((exe, at)) = RESTART.with(|r| r.borrow_mut().take())
        && at.elapsed() < Duration::from_secs(ARM_SECS)
        && let Err(e) = swap::spawn_relaunch(&exe, std::process::id())
    {
        tracing::error!("could not restart Bookx: {e}");
    }
}

// ----- dev hooks -----

/// `update:` dev commands: `check`, `start`, `state`, `confirm`, `skip`. `state` prints
/// `update: state=… version=… action=… kind=…`.
pub fn dev(arg: &str) {
    match arg {
        "check" => check(true),
        "check-auto" => check(false),
        "start" | "act" => act(),
        "skip" => skip(),
        "setting=on" | "setting=off" => {
            with_cfg(|c| {
                c.update_check = arg.ends_with("on");
                c.save();
            });
        }
        "state" => {
            let s = state();
            let (name, o) = match &s {
                State::Idle => ("idle", None),
                State::Checking { .. } => ("checking", None),
                State::Available(o) => ("available", Some(o)),
                State::Downloading { offer, .. } => ("downloading", Some(offer)),
                State::Ready(r) => ("ready", Some(&r.offer)),
                State::Closing(r) => ("closing", Some(&r.offer)),
                State::Installing(o) => ("installing", Some(o)),
                State::Installed(o) => ("installed", Some(o)),
                State::Failed { offer, .. } => ("failed", offer.as_ref()),
            };
            let action = o.map_or("-", |o| match o.action {
                Action::PackageKit => "packagekit",
                Action::OpenBundle => "bundle",
                Action::SwapFolder => "swap",
                Action::Manual(_) => "manual",
            });
            let extra = match &s {
                State::Failed { message, .. } => format!(" message={message:?}"),
                State::Ready(r) => format!(" file={}", r.file.display()),
                _ => String::new(),
            };
            eprintln!(
                "update: state={name} version={} action={action}{extra}",
                o.map_or("-".to_string(), Offer::version)
            );
        }
        _ => {}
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

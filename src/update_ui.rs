//! The update flow: the state the banner shows, the check, the background download, the questions and
//! the hand-over to the installer. The decisions are in `crate::update` (pure, unit tested); this file is
//! the GTK/glib side (threads, jobs, dialogs, windows) and is measured by the Broadway scenarios
//! (`build-aux/ui-tests-update.sh`) and the real-system tests (`build-aux/update-tests/`).

use crate::i18n::{tr, trf};
use crate::jobs;
use crate::update::*;
use bookx_update::fetch::{self, Check, Phase};
use bookx_update::kind::{self, Action, Kind};
use bookx_update::swap;
use relm4::gtk::prelude::*;
use relm4::gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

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
    if let Some(o) = swap::take_outcome(&outcome_log()) {
        let msg = outcome_message(&o, &current_version());
        glib::timeout_add_local_once(Duration::from_millis(2500), move || say(msg));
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
    let skipped = with_cfg(|c| c.update_memo.skipped.clone()).unwrap_or_default();
    let out = after_check(
        &r,
        &prev,
        manual,
        &install_kind(),
        &arch(),
        &skipped,
        &current_version(),
    );
    if out.record_time {
        with_cfg(|c| {
            c.update_memo.last_check = now_secs();
            c.save();
        });
    }
    set_state(out.state);
    if let Some(m) = out.say {
        say(m);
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
            crate::ui::package_kit::install_file(&file, move |res| match res {
                Ok(()) => set_state(State::Installed(offer)),
                Err(crate::ui::package_kit::Failure::Unavailable) => {
                    // no package service on this system: hand the file to the system's installer
                    open_with_system(&r.file);
                    set_state(State::Ready(r));
                    say(tr("Opened the package with your system's installer"));
                }
                Err(crate::ui::package_kit::Failure::Failed(m)) => set_state(State::Failed {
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

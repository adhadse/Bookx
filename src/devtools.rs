//! Developer helpers, enabled only by environment variables:
//!
//! `BOOKX_DEV_SCRIPT="wait:1500,shot:/tmp/a.png,read:1,wait:2000,shot:/tmp/b.png,quit"`
//!
//! `until:<name>[:<ms>]` waits (at most `<ms>`, default 15000) until the named probe holds instead of
//! sleeping a fixed time (`until:!name` waits for it to stop holding, e.g. `until:!reader` after `close:`); it prints `until: <name> ok|timeout` and goes on either way.
//!
//! Used to take screenshots of the real UI for documentation and to smoke-test layouts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use relm4::gtk::{self, glib, prelude::*};

type Probe = Rc<dyn Fn() -> bool>;

thread_local! {
    static PROBES: RefCell<HashMap<String, Probe>> = RefCell::new(HashMap::new());
    static COUNTERS: RefCell<HashMap<String, u64>> = RefCell::new(HashMap::new());
}

/// Counts something the app did (a repaint, an event heard). A dev script waits for it with `until:<name>>=<n>`
/// instead of sleeping a fixed time and hoping the app was quick enough.
pub fn bump(name: &str) {
    COUNTERS.with(|c| *c.borrow_mut().entry(name.to_string()).or_insert(0) += 1);
}

/// Registers a condition that `until:<name>[:<timeout ms>]` in a dev script waits for (the newest
/// registration of a name wins, so a reader opened later replaces the one that was left).
pub fn probe(name: &str, f: impl Fn() -> bool + 'static) {
    PROBES.with(|p| p.borrow_mut().insert(name.to_string(), Rc::new(f)));
}

fn probe_holds(name: &str) -> bool {
    // `!name` holds while the probe does not (an unknown probe does not hold)
    if let Some(rest) = name.strip_prefix('!') {
        return !probe_holds(rest);
    }
    if name == "dev-idle" {
        return dev_idle();
    }
    // `name>=n` holds once the counter `name` (see `bump`) has reached n
    if let Some((counter, n)) = name.split_once(">=") {
        let n: u64 = n.parse().unwrap_or(u64::MAX);
        return COUNTERS.with(|c| c.borrow().get(counter).copied().unwrap_or(0) >= n);
    }
    let f = PROBES.with(|p| p.borrow().get(name).cloned());
    f.is_some_and(|f| f())
}

/// A dev command is about to be queued to a reader component (`counted` marks it). The reader acknowledges it
/// with `take_counted` when it starts to handle it. `quit` (see `quit_when_idle`) waits for `dev-idle` (every
/// command sent has been acknowledged), so the application never exits while `reader:columns` or
/// `reader:ui-shot:` is still in a component's input queue. The marker travels inside the command itself: an extra
/// message would change the order in which the queue is served.
pub fn sent_dev() {
    bump("dev-sent");
}

const COUNTED: char = '\u{1}';

/// The text of a command to queue to a reader, marked as one that was `sent_dev`.
pub fn counted(cmd: &str) -> String {
    format!("{COUNTED}{cmd}")
}

/// What a reader calls first on a dev command: strips the mark of `counted` and, when there was one, acknowledges.
pub fn take_counted(cmd: &str) -> &str {
    match cmd.strip_prefix(COUNTED) {
        Some(rest) => {
            bump("dev-acked");
            rest
        }
        None => cmd,
    }
}

/// Every dev command queued to a component has been handled.
pub fn dev_idle() -> bool {
    COUNTERS.with(|c| {
        let c = c.borrow();
        c.get("dev-sent").copied().unwrap_or(0) <= c.get("dev-acked").copied().unwrap_or(0)
    })
}

/// What one command of a dev script asks of the runner.
#[derive(Debug, PartialEq)]
pub enum Step<'a> {
    /// `wait:<ms>`: sleep.
    Wait(u64),
    /// `until:<probe>[:<ms>]`: wait for a condition, at most `ms`.
    Until(&'a str, u64),
    /// Anything else goes to the application.
    Run(&'a str),
}

impl<'a> Step<'a> {
    pub fn parse(c: &'a str) -> Step<'a> {
        if let Some(ms) = c.strip_prefix("wait:") {
            return Step::Wait(ms.parse().unwrap_or(500));
        }
        if let Some(spec) = c.strip_prefix("until:") {
            return match spec.split_once(':') {
                Some((n, ms)) => Step::Until(n, ms.parse().unwrap_or(15_000)),
                None => Step::Until(spec, 15_000),
            };
        }
        Step::Run(c)
    }
}

/// The `quit` dev command: quits once every command sent to a reader has been handled, or after `limit_ms`.
/// The first check is one tick later, so the components get to run what the application queued for them.
pub fn quit_when_idle(limit_ms: u64, quit: impl Fn() + 'static) {
    let start = std::time::Instant::now();
    glib::timeout_add_local(std::time::Duration::from_millis(20), move || {
        let timed_out = start.elapsed().as_millis() as u64 >= limit_ms;
        // a reader that was closed drops what was queued for it: nothing is left to wait for
        let open = probe_holds("reader") || probe_holds("comic");
        if dev_idle() || !open || timed_out {
            if timed_out {
                eprintln!("quit: gave up waiting for the reader after {limit_ms} ms");
            }
            quit();
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

pub fn script() -> Vec<String> {
    std::env::var("BOOKX_DEV_SCRIPT")
        .map(|s| {
            s.split(',')
                .map(|c| c.trim().to_string())
                .filter(|c| !c.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

thread_local! {
    static STALL_LABEL: RefCell<String> = const { RefCell::new(String::new()) };
}

/// `BOOKX_STALL_WATCH=MS`: reports every stretch longer than MS (default 100) in which the main loop did not
/// run, with the dev command that was last started (`stall: 340 ms after library:sort=title`). Started by
/// `run_script`; the numbers are of the build that runs (debug builds are several times slower than release).
fn watch_stalls() {
    let Some(limit) = std::env::var("BOOKX_STALL_WATCH")
        .ok()
        .map(|v| v.parse::<u128>().unwrap_or(100))
    else {
        return;
    };
    let last = std::rc::Rc::new(std::cell::Cell::new(std::time::Instant::now()));
    glib::timeout_add_local(std::time::Duration::from_millis(10), move || {
        let late = last.get().elapsed().as_millis().saturating_sub(10);
        last.set(std::time::Instant::now());
        if late >= limit {
            let what = STALL_LABEL.with(|l| l.borrow().clone());
            eprintln!("stall: {late} ms after {what}");
        }
        glib::ControlFlow::Continue
    });
}

/// Calls `run` for each command, honouring `wait:<ms>` between them.
pub fn run_script(cmds: Vec<String>, run: impl Fn(&str) + 'static) {
    watch_stalls();
    fn step(mut cmds: std::collections::VecDeque<String>, run: std::rc::Rc<dyn Fn(&str)>) {
        while let Some(c) = cmds.pop_front() {
            match Step::parse(&c) {
                Step::Wait(ms) => {
                    glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
                        step(cmds, run)
                    });
                    return;
                }
                Step::Until(name, ms) => {
                    poll_until(name.to_string(), ms, std::time::Instant::now(), cmds, run);
                    return;
                }
                Step::Run(c) => {
                    STALL_LABEL.with(|l| *l.borrow_mut() = c.to_string());
                    run(c);
                }
            }
        }
    }
    fn poll_until(
        name: String,
        ms: u64,
        start: std::time::Instant,
        cmds: std::collections::VecDeque<String>,
        run: std::rc::Rc<dyn Fn(&str)>,
    ) {
        let ok = probe_holds(&name);
        if ok || start.elapsed().as_millis() as u64 >= ms {
            eprintln!("until: {name} {}", if ok { "ok" } else { "timeout" });
            eprintln!("until_ms: {name} {}", start.elapsed().as_millis());
            step(cmds, run);
            return;
        }
        glib::timeout_add_local_once(std::time::Duration::from_millis(100), move || {
            poll_until(name, ms, start, cmds, run)
        });
    }
    step(cmds.into(), std::rc::Rc::new(run));
}

/// The scale a screenshot is painted at: the window's own scale factor (2 on a Retina display, so the picture has the
/// pixels the screen has), or `BOOKX_SHOT_SCALE` (1 to 4) when set.
pub fn shot_scale(scale_factor: i32, env: Option<&str>) -> f32 {
    env.and_then(|v| v.trim().parse::<f32>().ok())
        .filter(|v| (1.0..=4.0).contains(v))
        .unwrap_or_else(|| scale_factor.clamp(1, 4) as f32)
}

pub fn screenshot(path: &str, which: usize) {
    let wins: Vec<gtk::Window> = gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|w| w.downcast::<gtk::Window>().ok())
        .filter(|w| w.is_visible())
        .collect();
    let win = wins.get(which).or_else(|| wins.first());
    let Some(win) = win else {
        eprintln!("screenshot: no visible window");
        return;
    };
    let (w, h) = (win.width(), win.height());
    eprintln!(
        "screenshot: {} windows, using {} {}x{}",
        wins.len(),
        win.type_().name(),
        w,
        h
    );
    eprintln!(
        "screenshot: mapped={} realized={} visible={} child_visible={}",
        win.is_mapped(),
        win.is_realized(),
        win.is_visible(),
        win.is_child_visible()
    );
    let paintable = gtk::WidgetPaintable::new(Some(win));
    eprintln!(
        "screenshot: paintable {}x{}",
        paintable.intrinsic_width(),
        paintable.intrinsic_height()
    );
    let snapshot = gtk::Snapshot::new();
    // a window can still say 1 on macOS while the monitor (and the report's "display scale") says 2
    let monitor_scale = gtk::gdk::Display::default()
        .and_then(|d| d.monitors().item(0))
        .and_then(|m| m.downcast::<gtk::gdk::Monitor>().ok())
        .map_or(1, |m| m.scale_factor());
    let scale = shot_scale(
        win.scale_factor().max(monitor_scale),
        std::env::var("BOOKX_SHOT_SCALE").ok().as_deref(),
    );
    if scale > 1.0 {
        snapshot.scale(scale, scale);
    }
    paintable.snapshot(&snapshot, w as f64, h as f64);
    let Some(node) = snapshot.to_node() else {
        eprintln!("screenshot: empty node");
        return;
    };
    let Some(renderer) = win.native().and_then(|n| n.renderer()) else {
        eprintln!("screenshot: no renderer");
        return;
    };
    let texture = renderer.render_texture(&node, None);
    if let Err(e) = texture.save_to_png(path) {
        eprintln!("screenshot failed: {e}");
    } else {
        eprintln!("screenshot saved: {path} ({w}x{h}, scale {scale})");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_screenshot_has_the_pixels_of_the_screen() {
        assert_eq!(super::shot_scale(1, None), 1.0);
        assert_eq!(super::shot_scale(2, None), 2.0);
        assert_eq!(super::shot_scale(0, None), 1.0, "a nonsense factor is one");
        assert_eq!(super::shot_scale(9, None), 4.0, "and a huge one is capped");
        assert_eq!(super::shot_scale(1, Some("2")), 2.0, "the variable wins");
        assert_eq!(super::shot_scale(2, Some("1")), 1.0);
        assert_eq!(
            super::shot_scale(2, Some("nope")),
            2.0,
            "an unreadable variable is ignored"
        );
        assert_eq!(
            super::shot_scale(1, Some("40")),
            1.0,
            "so is one out of range"
        );
    }

    #[test]
    fn a_counter_probe_holds_once_the_count_is_reached() {
        assert!(!super::probe_holds("t-count>=2"));
        super::bump("t-count");
        assert!(!super::probe_holds("t-count>=2"));
        super::bump("t-count");
        assert!(super::probe_holds("t-count>=2"));
        assert!(!super::probe_holds("!t-count>=2"));
        assert!(
            !super::probe_holds("t-count>=x"),
            "an unreadable number never holds"
        );
    }

    #[test]
    fn script_commands_are_told_apart() {
        use super::Step;
        assert_eq!(Step::parse("wait:2000"), Step::Wait(2000));
        assert_eq!(Step::parse("wait:x"), Step::Wait(500));
        assert_eq!(
            Step::parse("until:page-ready"),
            Step::Until("page-ready", 15_000)
        );
        assert_eq!(
            Step::parse("until:page-ready:60000"),
            Step::Until("page-ready", 60_000)
        );
        assert_eq!(
            Step::parse("until:!reader:x"),
            Step::Until("!reader", 15_000)
        );
        assert_eq!(Step::parse("quit"), Step::Run("quit"));
        assert_eq!(Step::parse("read:1"), Step::Run("read:1"));
    }

    #[test]
    fn quit_waits_until_every_queued_reader_command_is_acknowledged() {
        assert!(
            super::probe_holds("dev-idle"),
            "nothing sent, nothing to wait for"
        );
        super::sent_dev();
        super::sent_dev();
        assert!(!super::probe_holds("dev-idle"));
        assert!(super::probe_holds("!dev-idle"));
        let marked = super::counted("columns");
        assert_eq!(super::take_counted(&marked), "columns");
        assert!(!super::dev_idle(), "one command is still queued");
        assert_eq!(super::take_counted(&marked), "columns");
        assert!(super::dev_idle());
        assert_eq!(super::take_counted("restyle"), "restyle");
        assert!(
            super::dev_idle(),
            "a command of the app itself is not counted"
        );
    }
}

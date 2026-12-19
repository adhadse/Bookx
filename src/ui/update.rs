//! The update banner above the library, the consent dialogs and the Preferences → General →
//! Updates group. The state and the work are in `crate::update`; this file only shows them.

use std::cell::RefCell;
use std::rc::Rc;

use relm4::adw::{self, prelude::*};
use relm4::gtk::{self, glib};

use super::preferences::{PrefCtx, register_group};
use crate::i18n::{tr, trf};
use crate::update::{self, State};
use crate::update_ui;
use bookx_update::kind::Action;

thread_local! {
    static BANNER: RefCell<Option<(glib::WeakRef<adw::Banner>, glib::WeakRef<gtk::Button>)>> = const { RefCell::new(None) };
    static DIALOG: RefCell<Option<glib::WeakRef<adw::AlertDialog>>> = const { RefCell::new(None) };
    static STATUS: RefCell<Option<glib::WeakRef<adw::ActionRow>>> = const { RefCell::new(None) };
    static SWITCH: RefCell<Option<glib::WeakRef<adw::SwitchRow>>> = const { RefCell::new(None) };
}

pub fn register() {
    register_group("general", 40, group);
}

/// The banner (a revealer with a close button over an `AdwBanner`) for the top of the library.
pub fn banner() -> gtk::Widget {
    let banner = adw::Banner::builder().revealed(false).build();
    banner.connect_button_clicked(|_| update_ui::act());
    let close = gtk::Button::from_icon_name("window-close-symbolic");
    close.add_css_class("flat");
    close.add_css_class("circular");
    close.set_valign(gtk::Align::Center);
    close.set_margin_start(4);
    close.set_margin_end(8);
    close.set_tooltip_text(Some(&tr("Not now")));
    super::audit::label(&close, &tr("Dismiss the update notice"));
    close.connect_clicked(|_| update_ui::skip());
    close.set_visible(false);
    // side by side, never one over the other: in a narrow window an overlaid close button landed on the Update button
    banner.set_hexpand(true);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    row.append(&banner);
    row.append(&close);
    row.set_widget_name("update-banner");
    BANNER.with(|b| *b.borrow_mut() = Some((banner.downgrade(), close.downgrade())));
    update_ui::subscribe(Rc::new(refresh));
    refresh();
    row.upcast()
}

fn refresh() {
    let s = update_ui::state();
    BANNER.with(|b| {
        let Some((banner, close)) = b.borrow().as_ref().map(|(a, c)| (a.upgrade(), c.upgrade()))
        else {
            return;
        };
        if let Some(banner) = banner {
            match update::banner_for(&s) {
                Some((title, button)) => {
                    banner.set_title(&glib::markup_escape_text(&title));
                    banner.set_button_label(button.as_deref());
                    banner.set_revealed(true);
                }
                None => banner.set_revealed(false),
            }
        }
        if let Some(close) = close {
            close.set_visible(matches!(s, State::Available(_)));
        }
    });
    STATUS.with(|r| {
        if let Some(r) = r.borrow().as_ref().and_then(|w| w.upgrade()) {
            r.set_subtitle(&status_text(&s));
        }
    });
}

fn status_text(s: &State) -> String {
    let current = update::current_version();
    match s {
        State::Checking { .. } => tr("Checking"),
        State::Available(o) => trf(
            "Bookx {} is available (you have {})",
            &[&o.version(), &current],
        ),
        State::Downloading { offer, .. } => trf("Downloading Bookx {}", &[&offer.version()]),
        State::Ready(r) | State::Closing(r) => {
            trf("Bookx {} is ready to install", &[&r.offer.version()])
        }
        State::Installing(o) => trf("Installing Bookx {}", &[&o.version()]),
        State::Installed(o) => trf("Bookx {} is installed; restart to use it", &[&o.version()]),
        State::Failed { message, .. } => trf("The update failed: {}", &[message]),
        State::Idle => trf("You have Bookx {}", &[&current]),
    }
}

fn group(ctx: &PrefCtx) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::new();
    g.set_title(&tr("Updates"));
    let sw = adw::SwitchRow::new();
    sw.set_title(&tr("Check for updates"));
    sw.set_subtitle(&tr(
        "Looks for a new Bookx release on GitHub when Bookx starts, at most once a day. Nothing about you or your books is sent. Offline mode stops it.",
    ));
    sw.set_active(ctx.shared.cfg.borrow().update_check);
    {
        let shared = ctx.shared.clone();
        sw.connect_active_notify(move |r| {
            let mut c = shared.cfg.borrow_mut();
            c.update_check = r.is_active();
            c.save();
            drop(c);
            crate::settings_bus::sync().notify();
        });
    }
    g.add(&sw);
    SWITCH.with(|s| *s.borrow_mut() = Some(sw.downgrade()));
    let row = adw::ActionRow::new();
    row.set_title(&tr("Bookx updates"));
    row.set_subtitle_lines(0);
    let check = gtk::Button::with_label(&tr("Check Now"));
    check.set_valign(gtk::Align::Center);
    check.connect_clicked(|_| update_ui::check(true));
    row.add_suffix(&check);
    row.set_activatable_widget(Some(&check));
    row.set_subtitle(&status_text(&update_ui::state()));
    STATUS.with(|r| *r.borrow_mut() = Some(row.downgrade()));
    g.add(&row);
    g
}

/// What the confirmation says for each way of installing.
pub fn confirm_texts(action: &Action, version: &str) -> (String, String, String) {
    match action {
        Action::SwapFolder => (
            trf("Update Bookx to {}?", &[&version]),
            tr(
                "Bookx will close, install the new version and open again. If a book editor has unsaved changes, Bookx asks about them first.",
            ),
            tr("Close and Update"),
        ),
        Action::PackageKit => (
            trf("Install Bookx {}?", &[&version]),
            tr(
                "Your system will ask for your password to install the update. Bookx keeps running; restart it afterwards to use the new version.",
            ),
            tr("Install"),
        ),
        _ => (
            trf("Open the Bookx {} installer?", &[&version]),
            tr("The update is downloaded. Your system's installer opens to install it."),
            tr("Open Installer"),
        ),
    }
}

/// Asks before the install; `go` runs on the primary answer. Nothing happens without a window, and a
/// second question is not stacked on the first.
pub fn confirm(r: &update::Ready, go: impl Fn() + 'static) {
    if DIALOG.with(|d| d.borrow().as_ref().and_then(|w| w.upgrade()).is_some()) {
        return;
    }
    let Some(win) = relm4::main_adw_application().active_window() else {
        return;
    };
    let (heading, body, button) = confirm_texts(&r.offer.action, &r.offer.version());
    let d = adw::AlertDialog::new(Some(&heading), Some(&body));
    d.add_response("later", &tr("Not Now"));
    d.add_response("go", &button);
    d.set_response_appearance("go", adw::ResponseAppearance::Suggested);
    d.set_default_response(Some("go"));
    d.set_close_response("later");
    d.connect_response(None, move |_, id| {
        if id == "go" {
            go();
        }
    });
    DIALOG.with(|c| *c.borrow_mut() = Some(d.downgrade()));
    // once it is closed there is nothing to answer or to stack a second question on
    d.connect_closed(|_| DIALOG.with(|c| *c.borrow_mut() = None));
    d.present(Some(&win));
}

/// The button inside the banner (the banner has no accessor for it).
fn find_button(w: &gtk::Widget) -> Option<gtk::Button> {
    if let Some(b) = w.downcast_ref::<gtk::Button>() {
        return Some(b.clone());
    }
    let mut c = w.first_child();
    while let Some(ch) = c {
        if let Some(b) = find_button(&ch) {
            return Some(b);
        }
        c = ch.next_sibling();
    }
    None
}

/// Do two visible widgets cover the same pixels?
fn overlaps(a: Option<&gtk::Button>, b: Option<&gtk::Button>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    if !a.is_mapped() || !b.is_mapped() {
        return false;
    }
    let Some(root) = a.root() else { return false };
    let rect = |w: &gtk::Button| w.compute_bounds(root.upcast_ref::<gtk::Widget>());
    match (rect(a), rect(b)) {
        (Some(x), Some(y)) => x
            .intersection(&y)
            .is_some_and(|i| i.width() > 1.0 && i.height() > 1.0),
        _ => false,
    }
}

/// `update:ui` prints `update_ui: banner=… title=… button=… close=… overlap=… dialog=…`; `update:answer=go|later`
/// answers the open question.
pub fn dev(arg: &str) {
    if arg == "prefs" || arg.starts_with("prefs-switch=") {
        let sw = SWITCH.with(|s| s.borrow().as_ref().and_then(|w| w.upgrade()));
        if let (Some(sw), Some(v)) = (&sw, arg.strip_prefix("prefs-switch=")) {
            sw.set_active(v != "off");
        }
        let row = STATUS.with(|r| r.borrow().as_ref().and_then(|w| w.upgrade()));
        eprintln!(
            "update_prefs: switch={} status={:?}",
            match &sw {
                Some(s) if s.is_active() => "on",
                Some(_) => "off",
                None => "missing",
            },
            row.and_then(|r| r.subtitle())
                .map(|s| s.to_string())
                .unwrap_or_default()
        );
        return;
    }
    if let Some(a) = arg.strip_prefix("answer=") {
        if let Some(d) = DIALOG.with(|d| d.borrow().as_ref().and_then(|w| w.upgrade())) {
            d.emit_by_name::<()>("response", &[&a]);
            d.force_close();
        }
        return;
    }
    let (banner, close) = BANNER.with(|b| {
        b.borrow()
            .as_ref()
            .map(|(a, c)| (a.upgrade(), c.upgrade()))
            .unwrap_or((None, None))
    });
    let dialog = DIALOG.with(|d| d.borrow().as_ref().and_then(|w| w.upgrade()));
    let banner_button = banner.as_ref().and_then(|b| find_button(b.upcast_ref()));
    let (title, button, shown) = banner.map_or((String::new(), String::new(), false), |b| {
        (
            b.title().to_string(),
            b.button_label().map(|s| s.to_string()).unwrap_or_default(),
            b.is_revealed(),
        )
    });
    eprintln!(
        "update_ui: banner={} title={:?} button={:?} close={} overlap={} dialog={:?}",
        if shown { "shown" } else { "hidden" },
        title,
        button,
        close.as_ref().is_some_and(|c| c.is_visible()),
        overlaps(banner_button.as_ref(), close.as_ref()),
        dialog.map(|d| d.heading().map(|h| h.to_string()).unwrap_or_default())
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_way_of_installing_asks_in_its_own_words() {
        let (h, b, go) = confirm_texts(&Action::SwapFolder, "0.14.0");
        assert_eq!(h, "Update Bookx to 0.14.0?");
        assert!(b.contains("close") && b.contains("unsaved"));
        assert_eq!(go, "Close and Update");
        let (h, b, go) = confirm_texts(&Action::PackageKit, "0.14.0");
        assert_eq!(h, "Install Bookx 0.14.0?");
        assert!(b.contains("password"));
        assert_eq!(go, "Install");
        let (h, _, go) = confirm_texts(&Action::OpenBundle, "0.14.0");
        assert_eq!(h, "Open the Bookx 0.14.0 installer?");
        assert_eq!(go, "Open Installer");
    }

    #[test]
    fn the_status_line_follows_the_state() {
        assert!(status_text(&State::Idle).starts_with("You have Bookx "));
        assert_eq!(status_text(&State::Checking { manual: true }), "Checking");
        let f = State::Failed {
            offer: None,
            message: "boom".into(),
        };
        assert_eq!(status_text(&f), "The update failed: boom");
        assert!(!status_text(&State::Checking { manual: false }).ends_with('…'));
    }
}

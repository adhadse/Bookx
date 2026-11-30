//! Preferences → Sync → *Audiobookshelf-compatible server*: the switch, the address (with a QR
//! code), and a window for the accounts apps log in with, the apps that are logged in, and tokens for
//! older apps. The server itself is `bookx_serve::abs`; the settings and the token calls are in
//! `crate::sharing`. Nothing here shows a token again after it was made: a token for an older app is
//! shown once, in a dialog, and only its hash is kept.

use crate::i18n::{tr, trf};
use relm4::adw::{self, prelude::*};
use relm4::gtk;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use super::SharedRef;
use super::share::{error_label, follow, reapply, set_server};

thread_local! {
    static SW: RefCell<Option<adw::SwitchRow>> = const { RefCell::new(None) };
    static ADDR: RefCell<Option<adw::ActionRow>> = const { RefCell::new(None) };
    static NOTE: RefCell<Option<gtk::Label>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Rc<Manage>>> = const { RefCell::new(None) };
    static LAST_TOKEN: RefCell<String> = const { RefCell::new(String::new()) };
}

/// Switches the Audiobookshelf-compatible server on: the library server must run, be open to the
/// network and have a password, so the same steps as the Bookx sync switch; then it starts again with
/// the API on.
pub fn enable(shared: &SharedRef) -> Result<Vec<String>, String> {
    {
        let mut c = shared.cfg.borrow_mut();
        c.share.abs = true;
        c.share.lan = true;
        if c.share.password.chars().count() < crate::sharing::MIN_PASSWORD {
            c.share.password = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
        }
        c.save();
    }
    set_server(shared, true)
}

/// Switches the API off; the library server keeps running if it was.
pub fn disable(shared: &SharedRef) {
    {
        let mut c = shared.cfg.borrow_mut();
        c.share.abs = false;
        c.save();
    }
    if reapply(shared).is_none() {
        crate::settings_bus::sync().notify();
    }
}

fn is_on(shared: &SharedRef) -> bool {
    shared.sharing.borrow().running() && shared.cfg.borrow().share.abs
}

/// The address to type into the app (empty when it is off).
fn address(shared: &SharedRef) -> Option<String> {
    if !is_on(shared) {
        return None;
    }
    crate::sharing::abs_url(&shared.sharing.borrow().urls())
}

/// What the cleartext note says, or nothing: the Android apps accept plain http on a home network, but
/// anybody on that network can read what is sent.
pub fn cleartext_note(shared: &SharedRef) -> Option<String> {
    let s = shared.cfg.borrow().share.clone();
    (is_on(shared) && s.lan && !s.https).then(|| {
        tr("The apps connect without encryption on your network: the password and the audio can be read by others on it. Use it on a network you trust, or turn on HTTPS under Advanced if your app accepts the certificate.")
    })
}

/// The rows of the group.
pub fn rows(parent: &gtk::Widget, shared: &SharedRef) -> Vec<gtk::Widget> {
    let sw = adw::SwitchRow::builder()
        .title(tr("Audiobookshelf-compatible server"))
        .subtitle(tr(
            "Lets Audiobookshelf apps (Voice, Audiobookshelf, Lissen, KOReader plugins, Home Assistant) play your imported audiobooks and keep your place. Off until you switch it on.",
        ))
        .build();
    let addr = adw::ActionRow::builder()
        .title(tr("Address for the app"))
        .build();
    addr.set_subtitle_lines(0);
    addr.set_subtitle_selectable(true);
    addr.add_css_class("monospace-subtitle");
    let copy = gtk::Button::from_icon_name("edit-copy-symbolic");
    copy.set_valign(gtk::Align::Center);
    copy.add_css_class("flat");
    copy.set_tooltip_text(Some(&tr("Copy address")));
    super::audit::label(&copy, &tr("Copy address"));
    addr.add_suffix(&copy);
    addr.add_suffix(&super::qr_dialog::button(tr("Address for the app"), {
        let shared = shared.clone();
        move || address(&shared)
    }));
    let note = gtk::Label::new(None);
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    note.set_visible(false);
    let manage = adw::ActionRow::builder()
        .title(tr("Accounts and apps"))
        .subtitle(tr(
            "Who may log in, which apps are logged in, and tokens for older apps.",
        ))
        .activatable(true)
        .build();
    manage.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));

    let quiet = Rc::new(Cell::new(false));
    let view = {
        let (shared, sw, addr, copy, note, manage, quiet) = (
            shared.clone(),
            sw.clone(),
            addr.clone(),
            copy.clone(),
            note.clone(),
            manage.clone(),
            quiet.clone(),
        );
        Rc::new(move || {
            quiet.set(true);
            let on = is_on(&shared);
            if sw.is_active() != on {
                sw.set_active(on);
            }
            match address(&shared) {
                Some(u) => {
                    addr.set_subtitle(&gtk::glib::markup_escape_text(&u));
                    copy.set_sensitive(true);
                }
                None => {
                    addr.set_subtitle(&tr("Appears here when the server is on."));
                    copy.set_sensitive(false);
                }
            }
            match cleartext_note(&shared) {
                Some(t) => {
                    note.set_label(&t);
                    note.set_visible(true);
                }
                None => note.set_visible(false),
            }
            manage.set_sensitive(on);
            quiet.set(false);
        })
    };
    view();
    follow(&sw, {
        let v = view.clone();
        move || v()
    });
    {
        let (shared1, quiet) = (shared.clone(), quiet.clone());
        sw.connect_active_notify(move |s| {
            if quiet.get() || s.is_active() == is_on(&shared1) {
                return;
            }
            if s.is_active() {
                let _ = enable(&shared1);
            } else {
                disable(&shared1);
            }
        });
        let shared2 = shared.clone();
        copy.connect_clicked(move |b| {
            if let Some(u) = address(&shared2) {
                b.clipboard().set_text(&u);
            }
        });
        let (shared3, parent) = (shared.clone(), parent.clone());
        manage.connect_activated(move |_| open_manage(&parent, &shared3));
    }
    SW.with(|s| *s.borrow_mut() = Some(sw.clone()));
    ADDR.with(|s| *s.borrow_mut() = Some(addr.clone()));
    NOTE.with(|s| *s.borrow_mut() = Some(note.clone()));
    vec![
        sw.upcast(),
        addr.upcast(),
        note.upcast(),
        manage.upcast(),
        error_label().upcast(),
    ]
}

// ---- the window of accounts and apps ---------------------------------------------------------------

struct Manage {
    dialog: adw::Dialog,
    toasts: adw::ToastOverlay,
    accounts: adw::PreferencesGroup,
    apps: adw::PreferencesGroup,
    rows: RefCell<Vec<(adw::PreferencesGroup, gtk::Widget)>>,
    shared: SharedRef,
}

/// One line of the list of apps: a login, which may be many tokens of one family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppLogin {
    pub user: String,
    pub device: String,
    pub legacy: bool,
    pub last_used_ms: i64,
    pub token: bookx_core::contracts::TokenRecord,
}

/// The apps that are logged in: one line per login (a refresh token with the access tokens made from it,
/// the newest use among them) and one per token for older apps. Newest login first.
pub fn app_logins(tokens: &[bookx_core::contracts::TokenRecord]) -> Vec<AppLogin> {
    use bookx_core::contracts::TokenKind;
    let mut out: Vec<AppLogin> = Vec::new();
    for t in tokens
        .iter()
        .filter(|t| matches!(t.kind, TokenKind::Refresh | TokenKind::Legacy))
    {
        let last = tokens
            .iter()
            .filter(|o| o.family() == t.family())
            .map(|o| o.last_used_ms)
            .max()
            .unwrap_or(0);
        out.push(AppLogin {
            user: t.user.clone(),
            device: t.device.clone(),
            legacy: t.kind == TokenKind::Legacy,
            last_used_ms: last,
            token: t.clone(),
        });
    }
    out.sort_by_key(|l| std::cmp::Reverse(l.token.created_ms));
    out
}

fn when(ms: i64) -> String {
    use chrono::TimeZone;
    if ms <= 0 {
        return tr("never used");
    }
    chrono::Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

fn open_manage(parent: &gtk::Widget, shared: &SharedRef) {
    let page = adw::PreferencesPage::new();
    let accounts = adw::PreferencesGroup::new();
    accounts.set_title(&tr("Accounts"));
    accounts.set_description(Some(&tr(
        "Apps log in with the user name bookx and the library password, or with an account made under Advanced. “Older apps” may get a login that never expires, for apps that cannot renew one (such as the KOReader audiobook plugin).",
    )));
    let apps = adw::PreferencesGroup::new();
    apps.set_title(&tr("Apps that are logged in"));
    let refresh = gtk::Button::from_icon_name("view-refresh-symbolic");
    refresh.set_valign(gtk::Align::Center);
    refresh.add_css_class("flat");
    refresh.set_tooltip_text(Some(&tr("Refresh the list")));
    super::audit::label(&refresh, &tr("Refresh the list"));
    apps.set_header_suffix(Some(&refresh));
    page.add(&accounts);
    page.add(&apps);

    let dialog = super::dialog_toast::new_dialog();
    dialog.set_title(&tr("Audiobookshelf-compatible server: accounts and apps"));
    dialog.set_content_width(560);
    dialog.set_content_height(600);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&page));
    let toasts = super::dialog_toast::overlay(&view);
    dialog.set_child(Some(&toasts));
    let m = Rc::new(Manage {
        dialog: dialog.clone(),
        toasts,
        accounts,
        apps,
        rows: RefCell::new(Vec::new()),
        shared: shared.clone(),
    });
    fill(&m);
    {
        let m = m.clone();
        refresh.connect_clicked(move |_| fill(&m));
    }
    {
        let m = m.clone();
        follow(&page, move || fill(&m));
    }
    WINDOW.with(|w| *w.borrow_mut() = Some(m));
    dialog.connect_closed(|_| WINDOW.with(|w| *w.borrow_mut() = None));
    dialog.present(Some(parent));
}

fn clear(m: &Manage) {
    for (g, r) in m.rows.borrow_mut().drain(..) {
        g.remove(&r);
    }
}

fn add(m: &Manage, g: &adw::PreferencesGroup, w: &impl IsA<gtk::Widget>) {
    g.add(w);
    m.rows.borrow_mut().push((g.clone(), w.clone().upcast()));
}

fn toast(m: &Manage, text: &str) {
    m.toasts.add_toast(adw::Toast::new(text));
}

fn fill(m: &Rc<Manage>) {
    clear(m);
    let shared = &m.shared;
    let settings = shared.cfg.borrow().share.clone();
    let tokens = shared.sharing.borrow().abs_tokens();
    for name in settings.abs_account_names() {
        let n_live = tokens.iter().filter(|t| t.user == name).count();
        let row = adw::SwitchRow::builder().title(&name).build();
        row.set_subtitle(&tr("Allow older apps (a login that never expires)"));
        row.set_active(settings.abs_legacy_allowed(&name));
        row.set_widget_name(&format!("abs-legacy-{name}"));
        let token_btn = gtk::Button::with_label(&tr("Make token"));
        token_btn.set_valign(gtk::Align::Center);
        token_btn.set_sensitive(settings.abs_legacy_allowed(&name));
        token_btn.set_tooltip_text(Some(&tr(
            "Make a login that never expires for an older app; it is shown once",
        )));
        super::audit::label(&token_btn, &trf("Make a token for {}", &[&name]));
        let out_btn = gtk::Button::with_label(&tr("Log out everywhere"));
        out_btn.set_valign(gtk::Align::Center);
        out_btn.set_sensitive(n_live > 0);
        out_btn.set_tooltip_text(Some(&tr("End every login of this account on every app")));
        super::audit::label(&out_btn, &trf("Log {} out of every app", &[&name]));
        row.add_suffix(&token_btn);
        row.add_suffix(&out_btn);
        {
            let (m2, name2) = (m.clone(), name.clone());
            row.connect_active_notify(move |r| {
                let changed = {
                    let mut c = m2.shared.cfg.borrow_mut();
                    let ch = c.share.set_abs_legacy(&name2, r.is_active());
                    if ch {
                        c.save();
                    }
                    ch
                };
                if changed {
                    // the running server reads the list at start
                    let _ = reapply(&m2.shared);
                    fill(&m2);
                }
            });
            let (m2, name2) = (m.clone(), name.clone());
            token_btn.connect_clicked(move |_| make_token(&m2, &name2));
            let (m2, name2) = (m.clone(), name.clone());
            out_btn.connect_clicked(move |_| {
                let n = m2.shared.sharing.borrow().abs_revoke_user(&name2);
                toast(&m2, &trf("{} logins ended.", &[&n]));
                fill(&m2);
            });
        }
        add(m, &m.accounts, &row);
    }
    let logins = app_logins(&tokens);
    if logins.is_empty() {
        let r = adw::ActionRow::builder()
            .title(tr("No app is logged in."))
            .build();
        add(m, &m.apps, &r);
    }
    for l in logins {
        let r = adw::ActionRow::builder()
            .title(if l.device.is_empty() {
                tr("App")
            } else {
                l.device.clone()
            })
            .build();
        r.set_title_lines(0);
        r.set_subtitle(&trf(
            "{} · {} · last used {}",
            &[
                &l.user,
                &if l.legacy {
                    tr("never expires")
                } else {
                    tr("logged in")
                },
                &when(l.last_used_ms),
            ],
        ));
        r.set_subtitle_lines(0);
        let b = gtk::Button::with_label(&tr("Log out"));
        b.set_valign(gtk::Align::Center);
        b.add_css_class("destructive-action");
        super::audit::label(&b, &trf("Log out {}", &[&l.device]));
        let (m2, tok) = (m.clone(), l.token.clone());
        b.connect_clicked(move |_| {
            m2.shared.sharing.borrow().abs_revoke(&tok);
            fill(&m2);
        });
        r.add_suffix(&b);
        add(m, &m.apps, &r);
    }
}

fn make_token(m: &Rc<Manage>, user: &str) {
    let Some(token) = m
        .shared
        .sharing
        .borrow()
        .abs_mint(user, &tr("Older app (made in Bookx)"))
    else {
        toast(
            m,
            &tr("The server is off or older apps are not allowed for this account."),
        );
        return;
    };
    LAST_TOKEN.with(|t| *t.borrow_mut() = token.clone());
    let d = adw::AlertDialog::new(
        Some(&tr("Token for an older app")),
        Some(&trf(
            "This login for {} never expires. Copy it now: it is shown only once and Bookx keeps only a fingerprint. End it from the list of apps.",
            &[&user],
        )),
    );
    let entry = gtk::Label::new(Some(&token));
    entry.set_selectable(true);
    entry.set_wrap(true);
    entry.set_wrap_mode(gtk::pango::WrapMode::Char);
    entry.add_css_class("monospace");
    d.set_extra_child(Some(&entry));
    d.add_response("copy", &tr("Copy"));
    d.add_response("close", &tr("Close"));
    d.set_default_response(Some("close"));
    d.set_close_response("close");
    let t2 = token.clone();
    d.connect_response(None, move |dlg, id| {
        if id == "copy" {
            dlg.clipboard().set_text(&t2);
        }
        if id == "close" {
            LAST_TOKEN.with(|t| t.borrow_mut().clear());
        }
    });
    d.present(Some(&m.dialog));
    fill(m);
}

// ---- test hooks ------------------------------------------------------------------------------------

/// Dev hook `prefs:abs=on|off` (the switch), `prefs:abs-legacy=NAME;on|off`, `prefs:abs-qr` (the QR code of the address), `prefs:abs-manage` (opens the
/// window over `parent`), `prefs:abs-mint=NAME` (makes a token and prints that one was made, never the token),
/// `prefs:abs-logout=NAME`, `prefs:abs-dump`.
pub fn dev(cmd: &str, shared: &SharedRef) {
    let parent: Option<gtk::Widget> = SW.with(|s| s.borrow().as_ref().map(|s| s.clone().upcast()));
    if let Some(v) = cmd.strip_prefix('=') {
        SW.with(|s| s.borrow().as_ref().map(|s| s.set_active(v != "off")));
    } else if let Some(v) = cmd.strip_prefix("-legacy=") {
        let (name, on) = v.split_once(';').unwrap_or((v, "on"));
        let changed = {
            let mut c = shared.cfg.borrow_mut();
            let ch = c.share.set_abs_legacy(name, on != "off");
            if ch {
                c.save();
            }
            ch
        };
        if changed {
            let _ = reapply(shared);
        }
        if let Some(m) = WINDOW.with(|w| w.borrow().clone()) {
            fill(&m);
        }
    } else if cmd == "-qr" {
        match (parent, address(shared)) {
            (Some(p), Some(a)) => super::qr_dialog::show(&p, &tr("Address for the app"), &a),
            _ => eprintln!("prefs_abs: no address"),
        }
    } else if cmd == "-manage" {
        match parent {
            Some(p) => open_manage(&p, shared),
            None => eprintln!("prefs_abs: no page"),
        }
    } else if let Some(name) = cmd.strip_prefix("-mint=") {
        let t = shared.sharing.borrow().abs_mint(name, "scenario");
        eprintln!(
            "prefs_abs_mint: made={} prefix={} length_ok={}",
            t.is_some(),
            t.as_deref().map_or("", |t| &t[..t.len().min(4)]),
            t.as_deref().is_some_and(|t| t.len() > 40)
        );
        if let Some(m) = WINDOW.with(|w| w.borrow().clone()) {
            fill(&m);
        }
    } else if let Some(name) = cmd.strip_prefix("-logout=") {
        let n = shared.sharing.borrow().abs_revoke_user(name);
        eprintln!("prefs_abs_logout: ended={n}");
        if let Some(m) = WINDOW.with(|w| w.borrow().clone()) {
            fill(&m);
        }
    } else if cmd == "-dump" {
        let s = shared.cfg.borrow().share.clone();
        let tokens = shared.sharing.borrow().abs_tokens();
        let logins = app_logins(&tokens);
        let addr = ADDR.with(|a| {
            a.borrow()
                .as_ref()
                .and_then(|a| a.subtitle())
                .unwrap_or_default()
        });
        let on = SW.with(|s| s.borrow().as_ref().map(|s| s.is_active()));
        let note = NOTE.with(|n| n.borrow().as_ref().is_some_and(|n| n.is_visible()));
        let win = WINDOW.with(|w| w.borrow().as_ref().map(|m| m.rows.borrow().len()));
        eprintln!(
            "prefs_abs: switch={} running={} setting={} address={} cleartext_note={} accounts={} legacy={} logins={} legacy_logins={} window_rows={}",
            on.map_or("none".to_string(), |b| b.to_string()),
            shared.sharing.borrow().abs().is_some(),
            s.abs,
            addr,
            note,
            s.abs_account_names().join(","),
            s.abs_legacy.join(","),
            logins.len(),
            logins.iter().filter(|l| l.legacy).count(),
            win.map_or("none".to_string(), |n| n.to_string()),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_core::contracts::{TokenKind, TokenRecord, TokenState};

    fn t(
        id: &str,
        kind: TokenKind,
        user: &str,
        device: &str,
        created: i64,
        used: i64,
    ) -> TokenRecord {
        TokenRecord {
            id: id.into(),
            user: user.into(),
            kind,
            hash: id.into(),
            created_ms: created,
            last_used_ms: used,
            expires_ms: 0,
            device: device.into(),
            state: TokenState::Live,
        }
    }

    #[test]
    fn a_login_is_one_line_with_the_newest_use_of_its_tokens() {
        let tokens = vec![
            t("f1/r", TokenKind::Refresh, "bookx", "Voice", 10, 0),
            t("f1/a", TokenKind::Access, "bookx", "Voice", 11, 500),
            t("f1/b", TokenKind::Access, "bookx", "Voice", 12, 900),
            t("f2/r", TokenKind::Refresh, "kid", "Lissen", 20, 0),
            t("g/l", TokenKind::Legacy, "bookx", "e-reader", 30, 40),
        ];
        let l = app_logins(&tokens);
        assert_eq!(l.len(), 3);
        assert_eq!(
            (l[0].device.as_str(), l[0].legacy, l[0].last_used_ms),
            ("e-reader", true, 40)
        );
        assert_eq!((l[1].device.as_str(), l[1].last_used_ms), ("Lissen", 0));
        assert_eq!((l[2].device.as_str(), l[2].last_used_ms), ("Voice", 900));
        assert!(app_logins(&[]).is_empty());
        // access tokens alone (a refresh token that was revoked) are not an app
        assert!(app_logins(&[t("x/a", TokenKind::Access, "u", "d", 1, 1)]).is_empty());
    }

    #[test]
    fn a_time_is_shown_or_says_never() {
        assert_eq!(when(0), tr("never used"));
        assert_eq!(when(-5), tr("never used"));
        assert!(when(1_800_000_000_000).starts_with("2027-"));
    }
}

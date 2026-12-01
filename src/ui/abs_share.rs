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
    static LINKED: RefCell<Option<adw::SwitchRow>> = const { RefCell::new(None) };
    static WINDOW: RefCell<Option<Rc<Manage>>> = const { RefCell::new(None) };
    static LAST_TOKEN: RefCell<String> = const { RefCell::new(String::new()) };
    static CHECK: RefCell<Option<adw::ActionRow>> = const { RefCell::new(None) };
    static USER: RefCell<Option<adw::ActionRow>> = const { RefCell::new(None) };
    static PW: RefCell<Option<adw::ActionRow>> = const { RefCell::new(None) };
    static OTHERS: RefCell<Option<adw::ActionRow>> = const { RefCell::new(None) };
    /// The addresses already checked (a check per address, then only on request).
    static CHECKED: RefCell<std::collections::HashSet<String>> = RefCell::new(Default::default());
    /// What the firewall question answered, per port (`None`: nothing to say or not asked yet).
    static FIREWALL: RefCell<std::collections::HashMap<u16, Option<String>>> = RefCell::new(Default::default());
    /// What the last Copy button copied: (what, characters). The test hook reads it; the text is not kept.
    static COPIED: RefCell<Option<(&'static str, usize)>> = const { RefCell::new(None) };
    /// The length of the password while the Show dialog is open.
    static SHOWN: RefCell<Option<usize>> = const { RefCell::new(None) };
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

/// What an app needs besides the address (also shown in the QR dialog).
fn apps_need() -> String {
    tr("Apps need the address, the user name and the password: type them in the app.")
}

fn copy_text(w: &impl IsA<gtk::Widget>, what: &'static str, text: &str) {
    w.clipboard().set_text(text);
    COPIED.with(|c| *c.borrow_mut() = Some((what, text.chars().count())));
}

fn small_button(label: &str, tip: &str, name: &str) -> gtk::Button {
    let b = gtk::Button::with_label(label);
    b.set_valign(gtk::Align::Center);
    b.add_css_class("flat");
    b.set_tooltip_text(Some(tip));
    super::audit::label(&b, name);
    b
}

/// The library password in a small dialog that is closed again with the button: it is read from the
/// settings at the moment, never kept, never logged.
pub fn show_password(parent: &gtk::Widget, shared: &SharedRef) {
    let pw = shared.cfg.borrow().share.password.clone();
    if pw.is_empty() {
        return;
    }
    SHOWN.with(|s| *s.borrow_mut() = Some(pw.chars().count()));
    let d = adw::AlertDialog::new(
        Some(&tr("Library password")),
        Some(&trf(
            "Type it in the app together with the user name {}.",
            &[&crate::sharing::USER],
        )),
    );
    let l = gtk::Label::new(Some(&pw));
    l.set_selectable(true);
    l.set_wrap(true);
    l.set_wrap_mode(gtk::pango::WrapMode::Char);
    l.add_css_class("monospace");
    l.add_css_class("title-3");
    l.set_widget_name("abs-password-text");
    super::audit::label(&l, &tr("Library password"));
    d.set_extra_child(Some(&l));
    d.add_response("copy", &tr("Copy"));
    d.add_response("close", &tr("Close"));
    d.set_default_response(Some("close"));
    d.set_close_response("close");
    let pw2 = pw.clone();
    d.connect_response(None, move |dlg, id| {
        if id == "copy" {
            copy_text(dlg, "password", &pw2);
        }
        SHOWN.with(|s| *s.borrow_mut() = None);
    });
    d.present(Some(parent));
}

/// The three rows an app login needs: address, user name, password. Used on the page and at the top of
/// the accounts window. Returns the rows and a function that brings them up to date.
fn login_rows(
    parent: &gtk::Widget,
    shared: &SharedRef,
    with_address: bool,
    register: bool,
) -> (Vec<gtk::Widget>, Rc<dyn Fn()>) {
    let addr = adw::ActionRow::builder()
        .title(tr("Address for the app"))
        .build();
    addr.set_subtitle_lines(0);
    addr.set_subtitle_selectable(true);
    addr.add_css_class("monospace-subtitle");
    let copy_addr = small_button(&tr("Copy"), &tr("Copy address"), &tr("Copy address"));
    addr.add_suffix(&copy_addr);
    addr.add_suffix(&super::qr_dialog::button_with(
        tr("Address for the app"),
        Some(apps_need()),
        {
            let shared = shared.clone();
            move || address(&shared)
        },
    ));

    let user = adw::ActionRow::builder().title(tr("User name")).build();
    user.set_subtitle_lines(0);
    user.set_subtitle_selectable(true);
    user.add_css_class("monospace-subtitle");
    user.set_widget_name("abs-user");
    let copy_user = small_button(
        &tr("Copy"),
        &tr("Copy the user name"),
        &tr("Copy the user name"),
    );
    user.add_suffix(&copy_user);

    let pw = adw::ActionRow::builder().title(tr("Password")).build();
    pw.set_subtitle_lines(0);
    pw.set_widget_name("abs-password");
    let show = small_button(
        &tr("Show"),
        &tr("Show the library password"),
        &tr("Show the library password"),
    );
    let copy_pw = small_button(
        &tr("Copy"),
        &tr("Copy the library password"),
        &tr("Copy the library password"),
    );
    let change = small_button(
        &tr("Change"),
        &tr("Change the library password under Advanced"),
        &tr("Change the library password"),
    );
    pw.add_suffix(&show);
    pw.add_suffix(&copy_pw);
    pw.add_suffix(&change);

    let others = adw::ActionRow::builder().title(tr("Other logins")).build();
    others.set_subtitle_lines(0);
    others.set_widget_name("abs-others");

    let view: Rc<dyn Fn()> = {
        let (shared, addr, user, pw, show, copy_pw, copy_user, copy_addr, others) = (
            shared.clone(),
            addr.clone(),
            user.clone(),
            pw.clone(),
            show.clone(),
            copy_pw.clone(),
            copy_user.clone(),
            copy_addr.clone(),
            others.clone(),
        );
        Rc::new(move || {
            let s = shared.cfg.borrow().share.clone();
            match address(&shared) {
                Some(u) => {
                    addr.set_subtitle(&gtk::glib::markup_escape_text(&u));
                    copy_addr.set_sensitive(true);
                }
                None => {
                    addr.set_subtitle(&tr("Appears here when the server is on."));
                    copy_addr.set_sensitive(false);
                }
            }
            let (main, rest) = crate::sharing::login_names(&s);
            match &main {
                Some(n) => user.set_subtitle(&gtk::glib::markup_escape_text(n)),
                None => user.set_subtitle(&tr(
                    "Appears when the server is on and a library password is set.",
                )),
            }
            copy_user.set_sensitive(main.is_some());
            let row = crate::sharing::password_row(&s, is_on(&shared));
            pw.set_subtitle(&gtk::glib::markup_escape_text(&row.subtitle));
            show.set_sensitive(row.has_password);
            copy_pw.set_sensitive(row.has_password);
            others.set_visible(!rest.is_empty());
            others.set_subtitle(&gtk::glib::markup_escape_text(&rest.join(", ")));
        })
    };
    view();
    {
        let (shared_show, parent) = (shared.clone(), parent.clone());
        show.connect_clicked(move |_| show_password(&parent, &shared_show));
        let shared_pw = shared.clone();
        copy_pw.connect_clicked(move |b| {
            let pw = shared_pw.cfg.borrow().share.password.clone();
            if !pw.is_empty() {
                copy_text(b, "password", &pw);
            }
        });
        let user_name = crate::sharing::USER;
        copy_user.connect_clicked(move |b| copy_text(b, "user", user_name));
        let shared_addr = shared.clone();
        copy_addr.connect_clicked(move |b| {
            if let Some(a) = address(&shared_addr) {
                copy_text(b, "address", &a);
            }
        });
        change.connect_clicked(|_| {
            super::share::focus_password();
        });
    }
    if register {
        ADDR.with(|a| *a.borrow_mut() = Some(addr.clone()));
        USER.with(|a| *a.borrow_mut() = Some(user.clone()));
        PW.with(|a| *a.borrow_mut() = Some(pw.clone()));
        OTHERS.with(|a| *a.borrow_mut() = Some(others.clone()));
    }
    let mut v: Vec<gtk::Widget> = Vec::new();
    if with_address {
        v.push(addr.upcast());
    }
    v.push(user.upcast());
    v.push(pw.upcast());
    v.push(others.upcast());
    (v, view)
}

/// The rows of the group.
pub fn rows(parent: &gtk::Widget, shared: &SharedRef) -> Vec<gtk::Widget> {
    let sw = adw::SwitchRow::builder()
        .title(tr("Audiobookshelf-compatible server"))
        .subtitle(tr(
            "Lets Audiobookshelf apps (Voice, Audiobookshelf, Lissen, KOReader plugins, Home Assistant) play your imported audiobooks and keep your place. Off until you switch it on.",
        ))
        .build();
    let linked = adw::SwitchRow::builder()
        .title(tr("Audiobooks linked to e-books"))
        .subtitle(tr(
            "Also show audiobooks that are linked to an e-book, with the e-book. Where you read and where you listen follow each other.",
        ))
        .build();
    linked.set_widget_name("abs-linked");
    LINKED.with(|l| *l.borrow_mut() = Some(linked.clone()));
    {
        let shared = shared.clone();
        linked.set_active(shared.cfg.borrow().share.abs_linked);
        linked.connect_active_notify(move |r| set_linked(&shared, r.is_active()));
    }
    let (login, login_view) = login_rows(parent, shared, true, true);
    let hint = gtk::Label::new(Some(&apps_need()));
    hint.set_wrap(true);
    hint.set_xalign(0.0);
    hint.add_css_class("dim-label");
    hint.set_widget_name("abs-hint");
    let note = gtk::Label::new(None);
    note.set_wrap(true);
    note.set_xalign(0.0);
    note.add_css_class("dim-label");
    note.set_visible(false);
    let fw = gtk::Label::new(None);
    fw.set_wrap(true);
    fw.set_xalign(0.0);
    fw.add_css_class("warning");
    fw.set_visible(false);
    fw.set_widget_name("abs-firewall");
    let check = adw::ActionRow::builder()
        .title(tr("Connection check"))
        .subtitle(tr("Not checked yet."))
        .build();
    check.set_subtitle_lines(0);
    check.set_widget_name("abs-check");
    let check_btn = small_button(
        &tr("Check now"),
        &tr("Ask the server for its own address"),
        &tr("Check the connection now"),
    );
    check.add_suffix(&check_btn);
    let last = adw::ActionRow::builder()
        .title(tr("Last app login"))
        .build();
    last.set_subtitle_lines(0);
    last.set_widget_name("abs-lastlogin");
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
        let (shared, sw, note, manage, fw, check, check_btn, last, quiet) = (
            shared.clone(),
            sw.clone(),
            note.clone(),
            manage.clone(),
            fw.clone(),
            check.clone(),
            check_btn.clone(),
            last.clone(),
            quiet.clone(),
        );
        Rc::new(move || {
            quiet.set(true);
            let on = is_on(&shared);
            if sw.is_active() != on {
                sw.set_active(on);
            }
            login_view();
            match cleartext_note(&shared) {
                Some(t) => {
                    note.set_label(&t);
                    note.set_visible(true);
                }
                None => note.set_visible(false),
            }
            manage.set_sensitive(on);
            check_btn.set_sensitive(on);
            last.set_visible(on);
            last.set_subtitle(&gtk::glib::markup_escape_text(
                &crate::sharing::last_login_text(crate::sharing::last_login()),
            ));
            match (
                on,
                // the check and the firewall note are about the port of this computer, not the public address
                {
                    let public = shared
                        .cfg
                        .borrow()
                        .share
                        .public_base()
                        .map(|b| format!("{b}/"));
                    shared
                        .sharing
                        .borrow()
                        .urls()
                        .into_iter()
                        .rev()
                        .find(|u| Some(u) != public.as_ref())
                        .map(|u| u.trim_end_matches('/').to_string())
                },
            ) {
                (true, Some(u)) => {
                    let port = u
                        .rsplit(':')
                        .next()
                        .and_then(|p| p.trim_end_matches('/').parse::<u16>().ok());
                    // the question is cheap but runs a program: once per address, off the main thread
                    if let Some(port) = port {
                        ask_firewall(&fw, port);
                    }
                    run_check_once(&check, &u);
                }
                _ => {
                    fw.set_visible(false);
                    check.set_subtitle(&tr("Not checked yet."));
                    CHECKED.with(|c| c.borrow_mut().clear());
                }
            }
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
        let (shared3, parent) = (shared.clone(), parent.clone());
        manage.connect_activated(move |_| open_manage(&parent, &shared3));
        let (shared4, check2) = (shared.clone(), check.clone());
        check_btn.connect_clicked(move |_| {
            if let Some(u) = address(&shared4) {
                run_check(&check2, &u);
            }
        });
    }
    SW.with(|s| *s.borrow_mut() = Some(sw.clone()));
    NOTE.with(|s| *s.borrow_mut() = Some(note.clone()));
    CHECK.with(|c| *c.borrow_mut() = Some(check.clone()));
    let mut v: Vec<gtk::Widget> = vec![sw.upcast(), linked.upcast()];
    v.extend(login);
    v.extend([
        hint.upcast(),
        note.upcast(),
        fw.upcast(),
        check.upcast(),
        last.upcast(),
        manage.upcast(),
        error_label().upcast(),
    ]);
    v
}

/// Saves the choice and, when the server runs, starts it again with it (the catalogue is built at start).
fn set_linked(shared: &SharedRef, on: bool) {
    let changed = {
        let mut c = shared.cfg.borrow_mut();
        let ch = c.share.abs_linked != on;
        c.share.abs_linked = on;
        if ch {
            c.save();
        }
        ch
    };
    if changed {
        let _ = reapply(shared);
    }
}

/// Asks the server for its own `/ping` through the address shown, without blocking the window.
fn run_check(row: &adw::ActionRow, base: &str) {
    row.set_subtitle(&tr("Checking"));
    CHECKED.with(|c| c.borrow_mut().insert(base.to_string()));
    let (row, base) = (row.downgrade(), base.to_string());
    gtk::glib::spawn_future_local(async move {
        let b2 = base.clone();
        let res = gtk::gio::spawn_blocking(move || {
            crate::sharing::ping_check(&b2, std::time::Duration::from_secs(3))
        })
        .await;
        if let (Some(r), Ok(c)) = (row.upgrade(), res) {
            r.set_subtitle(&gtk::glib::markup_escape_text(&crate::sharing::ping_text(
                &c, &base,
            )));
        }
    });
}

fn run_check_once(row: &adw::ActionRow, base: &str) {
    if !CHECKED.with(|c| c.borrow().contains(base)) {
        run_check(row, base);
    }
}

/// Shows the firewall note when firewalld is on and does not list the port (asked once per port).
fn ask_firewall(label: &gtk::Label, port: u16) {
    if FIREWALL
        .with(|f| f.borrow().get(&port).cloned())
        .is_some_and(|m| {
            label.set_visible(m.is_some());
            if let Some(t) = &m {
                label.set_label(t);
            }
            true
        })
    {
        return;
    }
    FIREWALL.with(|f| f.borrow_mut().insert(port, None));
    let label = label.downgrade();
    gtk::glib::spawn_future_local(async move {
        let msg = gtk::gio::spawn_blocking(move || crate::sharing::firewall_hint(port))
            .await
            .ok()
            .flatten();
        FIREWALL.with(|f| f.borrow_mut().insert(port, msg.clone()));
        if let Some(l) = label.upgrade() {
            l.set_visible(msg.is_some());
            if let Some(t) = msg {
                l.set_label(&t);
            }
        }
    });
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
    let how = adw::PreferencesGroup::new();
    how.set_title(&tr("How to log in"));
    how.set_description(Some(&apps_need()));
    let (login, login_view) = login_rows(parent, shared, true, false);
    for w in &login {
        how.add(w);
    }
    page.add(&how);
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
        follow(&page, move || {
            login_view();
            fill(&m);
        });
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
    } else if let Some(v) = cmd.strip_prefix("-linked=") {
        LINKED.with(|l| l.borrow().as_ref().map(|r| r.set_active(v != "off")));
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
    } else if let Some(what) = cmd.strip_prefix("-password=") {
        match what {
            "show" => match parent {
                Some(p) => show_password(&p, shared),
                None => eprintln!("prefs_abs: no page"),
            },
            "copy" => {
                let pw = shared.cfg.borrow().share.password.clone();
                match parent {
                    Some(p) if !pw.is_empty() => copy_text(&p, "password", &pw),
                    _ => eprintln!("prefs_abs: nothing to copy"),
                }
            }
            "change" => eprintln!(
                "prefs_abs_password: focus={}",
                super::share::focus_password()
            ),
            _ => {}
        }
    } else if let Some(what) = cmd.strip_prefix("-copy=") {
        let text = match what {
            "user" => Some(crate::sharing::USER.to_string()),
            "address" => address(shared),
            _ => None,
        };
        match (parent, text) {
            (Some(p), Some(t)) => {
                copy_text(&p, if what == "user" { "user" } else { "address" }, &t)
            }
            _ => eprintln!("prefs_abs: nothing to copy"),
        }
    } else if cmd == "-check" {
        match (CHECK.with(|c| c.borrow().clone()), address(shared)) {
            (Some(row), Some(a)) => run_check(&row, &a),
            _ => eprintln!("prefs_abs: no address to check"),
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
        let sub = |w: &RefCell<Option<adw::ActionRow>>| {
            w.borrow()
                .as_ref()
                .map(|r| (r.subtitle().unwrap_or_default().to_string(), r.is_visible()))
        };
        let (user_t, _) = USER.with(|w| sub(w)).unwrap_or_default();
        let (pw_t, _) = PW.with(|w| sub(w)).unwrap_or_default();
        let (oth_t, oth_v) = OTHERS.with(|w| sub(w)).unwrap_or_default();
        let (chk_t, _) = CHECK.with(|w| sub(w)).unwrap_or_default();
        let copied = COPIED.with(|c| c.borrow().map(|(w, n)| format!("{w}:{n}")));
        let shown = SHOWN.with(|s| *s.borrow());
        eprintln!(
            "prefs_abs_login: user=\"{user_t}\" password=\"{pw_t}\" others=\"{}\" check=\"{chk_t}\" copied={} shown={} hint={}",
            if oth_v { oth_t } else { String::new() },
            copied.unwrap_or_else(|| "none".into()),
            shown.map_or("none".to_string(), |n| n.to_string()),
            !apps_need().is_empty(),
        );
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
            "prefs_abs: switch={} linked={} running={} setting={} address={} cleartext_note={} accounts={} legacy={} logins={} legacy_logins={} window_rows={}",
            on.map_or("none".to_string(), |b| b.to_string()),
            s.abs_linked,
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

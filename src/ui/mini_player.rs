//! The mini player (issue #63): a small bar docked at the bottom of a window while an audiobook is
//! minimised. It takes its own row under the content (the content shrinks, nothing is covered), shows
//! the cover, the title and the chapter, the transport, a thin progress line along its top edge, the
//! speed and volume, *Open full player* and *Close*. It is a second view of the one listening session
//! (`audiobook_player::Session`); every window that calls [`dock`] gets a bar: the main window and the
//! editor windows. The rules (when it shows, what it drops at a narrow width) are in
//! `crate::mini_player`; this file is the widgets and the registry of the windows.
//!
//! Dev hooks: `audio:mini` (minimise), `audio:expand`, `audio:mini-close`, `audio:mini-state`,
//! `audio:mini-press=NAME` (see `state_lines` and `press`).

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use relm4::RelmWidgetExt;
use relm4::adw::{self, prelude::*};
use relm4::gtk::{self, glib};

use super::audiobook_player::{PRESETS, Session, speed_text};
use super::{audit, covers};
use crate::i18n::{tr, trf};
use crate::mini_player::{self as rules, ALL_PARTS, Host, MIN_WIDTH, MiniState, Part};

/// What the bar and the full player ask the application to do.
#[derive(Clone, Debug)]
pub enum Action {
    /// The full player closes into the bar; playback goes on.
    Minimise,
    /// Open the full player on the session of the bar.
    Expand,
    /// Stop playing, save the place and remove the bar.
    Close,
    /// The audio is gone (book removed, files missing): close with this message.
    Gone(String),
}

struct HostEntry {
    host: Host,
    dock: glib::WeakRef<gtk::Box>,
    content: glib::WeakRef<gtk::Widget>,
    slot: glib::WeakRef<gtk::Box>,
    bar: Option<Rc<Bar>>,
}

#[derive(Default)]
struct Registry {
    hosts: Vec<HostEntry>,
    session: Option<Session>,
    full_open: bool,
    actions: Option<Rc<dyn Fn(Action)>>,
}

thread_local! {
    static REG: RefCell<Registry> = RefCell::new(Registry::default());
}

/// Where `Action`s go (set once by the application).
pub fn set_actions(f: Rc<dyn Fn(Action)>) {
    REG.with(|r| r.borrow_mut().actions = Some(f));
}

pub fn act(a: Action) {
    let f = REG.with(|r| r.borrow().actions.clone());
    if let Some(f) = f {
        f(a);
    }
}

/// Puts `content` above a row for the bar and returns the box to use as the window's content. The row
/// is empty and hidden until a session is minimised.
pub fn dock(content: &impl IsA<gtk::Widget>, host: Host) -> gtk::Box {
    let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
    let content = content.as_ref();
    content.set_vexpand(true);
    outer.append(content);
    let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
    slot.set_visible(false);
    outer.append(&slot);
    REG.with(|r| {
        r.borrow_mut().hosts.push(HostEntry {
            host,
            dock: outer.downgrade(),
            content: content.downgrade(),
            slot: slot.downgrade(),
            bar: None,
        })
    });
    sync();
    outer
}

/// The session the bars show (`None`: no bar anywhere).
pub fn set_session(s: Option<Session>) {
    REG.with(|r| {
        let mut r = r.borrow_mut();
        r.session = s;
        for h in r.hosts.iter_mut() {
            if let (Some(b), Some(slot)) = (h.bar.take(), h.slot.upgrade()) {
                slot.remove(&b.root);
            }
        }
    });
    sync();
}

pub fn session() -> Option<Session> {
    REG.with(|r| r.borrow().session.clone())
}

/// The full player is open in the main window (its bar gives way).
pub fn set_full_open(open: bool) {
    REG.with(|r| r.borrow_mut().full_open = open);
    sync();
}

fn sync() {
    REG.with(|r| {
        let mut r = r.borrow_mut();
        r.hosts.retain(|h| h.slot.upgrade().is_some());
        let (session, full) = (r.session.clone(), r.full_open);
        for h in r.hosts.iter_mut() {
            let Some(slot) = h.slot.upgrade() else {
                continue;
            };
            match &session {
                Some(s) if rules::bar_visible(h.host, true, full) => {
                    if h.bar.is_none() {
                        let b = Bar::new(s);
                        slot.append(&b.root);
                        h.bar = Some(b);
                    }
                    slot.set_visible(true);
                }
                _ => slot.set_visible(false),
            }
        }
    });
}

fn icon_button(icon: &str, name: &str) -> gtk::Button {
    let b = gtk::Button::from_icon_name(icon);
    b.set_tooltip_text(Some(name));
    audit::label(&b, name);
    b.add_css_class("flat");
    b.add_css_class("circular");
    b
}

/// One bar: the widgets of a window's view of the session.
pub struct Bar {
    root: adw::BreakpointBin,
    bar: gtk::Box,
    session: Session,
    progress: gtk::Scale,
    title: gtk::Label,
    subtitle: gtk::Label,
    elapsed: gtk::Label,
    remaining: gtk::Label,
    play: gtk::Button,
    prev: gtk::Button,
    next: gtk::Button,
    back: gtk::Button,
    fwd: gtk::Button,
    close: gtk::Button,
    speed: gtk::MenuButton,
    speed_pop: gtk::Popover,
    volume: gtk::Scale,
    vol_box: gtk::Box,
    updating: Cell<bool>,
    last: RefCell<Option<MiniState>>,
}

impl Bar {
    fn new(session: &Session) -> Rc<Bar> {
        let title_text = session.title();

        // the cover: a coloured card with the title until the picture is there
        let cover_box = gtk::Overlay::new();
        cover_box.set_size_request(48, 48);
        cover_box.set_valign(gtk::Align::Center);
        cover_box.add_css_class("card");
        cover_box.set_overflow(gtk::Overflow::Hidden);
        cover_box.set_accessible_role(gtk::AccessibleRole::Presentation);
        let fallback = gtk::Box::new(gtk::Orientation::Vertical, 0);
        fallback.set_size_request(48, 48);
        fallback.add_css_class(&covers::placeholder_class(&title_text));
        cover_box.set_child(Some(&fallback));
        if let Some(t) = session
            .cover_path()
            .as_deref()
            .and_then(|p| covers::thumbnail(p, 96))
        {
            let pic = gtk::Picture::new();
            pic.set_content_fit(gtk::ContentFit::Cover);
            pic.set_can_shrink(true);
            pic.set_paintable(Some(&t));
            pic.set_accessible_role(gtk::AccessibleRole::Presentation);
            cover_box.add_overlay(&pic);
        }

        let title = gtk::Label::new(None);
        title.set_xalign(0.0);
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        title.set_width_chars(6);
        title.set_max_width_chars(30);
        title.add_css_class("heading");
        let subtitle = gtk::Label::new(None);
        subtitle.set_xalign(0.0);
        subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
        subtitle.set_width_chars(6);
        subtitle.set_max_width_chars(36);
        subtitle.add_css_class("caption");
        subtitle.add_css_class("dim-label");
        let names = gtk::Box::new(gtk::Orientation::Vertical, 0);
        names.set_valign(gtk::Align::Center);
        names.append(&title);
        names.append(&subtitle);
        let left = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        left.append(&cover_box);
        left.append(&names);

        // the transport
        let prev = icon_button("media-skip-backward-symbolic", &tr("Previous Chapter"));
        let back = icon_button("media-seek-backward-symbolic", &tr("Back 15 seconds"));
        let play = icon_button("media-playback-start-symbolic", &tr("Play"));
        play.remove_css_class("flat");
        play.add_css_class("suggested-action");
        let fwd = icon_button("media-seek-forward-symbolic", &tr("Forward 30 seconds"));
        let next = icon_button("media-skip-forward-symbolic", &tr("Next Chapter"));
        let elapsed = gtk::Label::new(Some("0:00"));
        let remaining = gtk::Label::new(Some("-0:00"));
        for l in [&elapsed, &remaining] {
            l.add_css_class("caption");
            l.add_css_class("numeric");
            l.add_css_class("dim-label");
        }
        elapsed.set_width_chars(5);
        remaining.set_width_chars(6);
        elapsed.set_xalign(1.0);
        remaining.set_xalign(0.0);
        let centre = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        centre.set_valign(gtk::Align::Center);
        for w in [
            elapsed.upcast_ref::<gtk::Widget>(),
            prev.upcast_ref(),
            back.upcast_ref(),
            play.upcast_ref(),
            fwd.upcast_ref(),
            next.upcast_ref(),
            remaining.upcast_ref(),
        ] {
            centre.append(w);
        }

        // speed, volume, open, close
        let speed = gtk::MenuButton::new();
        speed.set_label(&speed_text(1.0));
        speed.set_tooltip_text(Some(&tr("Playback Speed")));
        audit::label(&speed, &tr("Playback Speed"));
        speed.add_css_class("flat");
        let speed_pop = gtk::Popover::new();
        let sbox = gtk::Box::new(gtk::Orientation::Vertical, 2);
        sbox.set_margin_all(6);
        for p in PRESETS {
            let b = gtk::Button::with_label(&speed_text(p));
            b.add_css_class("flat");
            audit::label(&b, &trf("Speed {}", &[&speed_text(p)]));
            let (s, pop) = (session.clone(), speed_pop.clone());
            b.connect_clicked(move |_| {
                pop.popdown();
                s.set_speed(p);
            });
            sbox.append(&b);
        }
        speed_pop.set_child(Some(&sbox));
        speed.set_popover(Some(&speed_pop));
        let volume = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 0.05);
        volume.set_draw_value(false);
        volume.set_value(1.0);
        volume.set_size_request(90, -1);
        audit::label(&volume, &tr("Volume"));
        let vol_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        vol_box.set_valign(gtk::Align::Center);
        let vol_icon = gtk::Image::from_icon_name("audio-volume-high-symbolic");
        vol_icon.set_accessible_role(gtk::AccessibleRole::Presentation);
        vol_box.append(&vol_icon);
        vol_box.append(&volume);
        let close = icon_button("window-close-symbolic", &tr("Close Mini Player"));
        let right = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        right.set_valign(gtk::Align::Center);
        right.set_halign(gtk::Align::End);
        for w in [
            speed.upcast_ref::<gtk::Widget>(),
            vol_box.upcast_ref(),
            close.upcast_ref(),
        ] {
            right.append(w);
        }

        let row = gtk::CenterBox::new();
        row.set_start_widget(Some(&left));
        row.set_center_widget(Some(&centre));
        row.set_end_widget(Some(&right));
        row.set_margin_start(12);
        row.set_margin_end(8);
        row.set_margin_top(4);
        row.set_margin_bottom(6);

        // the thin progress line along the top edge
        let progress = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        progress.set_draw_value(false);
        progress.set_hexpand(true);
        progress.set_increments(15.0, 60.0);
        progress.add_css_class("mini-progress");
        audit::label(&progress, &tr("Position in the audiobook"));

        let bar = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bar.add_css_class("mini-player");
        bar.set_widget_name("mini-player");
        // the whole bar opens the full player; the label names that
        audit::label(&bar, &trf("Open the audiobook player: {}", &[&title_text]));
        bar.set_accessible_role(gtk::AccessibleRole::Group);
        bar.set_focusable(true);
        bar.set_cursor_from_name(Some("pointer"));
        bar.add_css_class("clickable");
        bar.append(&progress);
        bar.append(&row);

        // narrow windows drop the secondary parts, widest first (`rules::drops_at`)
        let root = adw::BreakpointBin::new();
        root.set_size_request(MIN_WIDTH, rules::MIN_HEIGHT);
        root.set_child(Some(&bar));
        // libadwaita applies only the last breakpoint that matches, so each one hides its part and all
        // the parts that go before it (the thresholds fall along `ALL_PARTS`)
        let widgets_of = |part: Part| -> Vec<gtk::Widget> {
            match part {
                Part::Volume => vec![vol_box.clone().upcast()],
                Part::Speed => vec![speed.clone().upcast()],
                Part::Times => vec![elapsed.clone().upcast(), remaining.clone().upcast()],
                Part::ChapterSkip => vec![prev.clone().upcast(), next.clone().upcast()],
                Part::Skip => vec![back.clone().upcast(), fwd.clone().upcast()],
            }
        };
        for (i, part) in ALL_PARTS.iter().enumerate() {
            let bp = adw::Breakpoint::new(adw::BreakpointCondition::new_length(
                adw::BreakpointConditionLengthType::MaxWidth,
                rules::drops_at(*part) as f64,
                adw::LengthUnit::Sp,
            ));
            for earlier in &ALL_PARTS[..=i] {
                for w in widgets_of(*earlier) {
                    bp.add_setter(&w, "visible", Some(&false.to_value()));
                }
            }
            root.add_breakpoint(bp);
        }

        let me = Rc::new(Bar {
            root,
            bar: bar.clone(),
            session: session.clone(),
            progress,
            title,
            subtitle,
            elapsed,
            remaining,
            play,
            prev,
            next,
            back,
            fwd,
            close,
            speed,
            speed_pop,
            volume,
            vol_box,
            updating: Cell::new(false),
            last: RefCell::new(None),
        });
        me.connect();
        let w = Rc::downgrade(&me);
        session.subscribe(Box::new(move |st| match w.upgrade() {
            Some(b) => {
                b.update(st);
                true
            }
            None => false,
        }));
        me
    }

    fn connect(self: &Rc<Self>) {
        let s = self.session.clone();
        self.play.connect_clicked({
            let s = s.clone();
            move |_| s.toggle()
        });
        self.prev.connect_clicked({
            let s = s.clone();
            move |_| s.previous_chapter()
        });
        self.next.connect_clicked({
            let s = s.clone();
            move |_| s.next_chapter()
        });
        self.back.connect_clicked({
            let s = s.clone();
            move |_| s.skip(crate::audiobook::SKIP_BACK_MS)
        });
        self.fwd.connect_clicked({
            let s = s.clone();
            move |_| s.skip(crate::audiobook::SKIP_FORWARD_MS)
        });
        self.close.connect_clicked(|_| act(Action::Close));
        let w = Rc::downgrade(self);
        self.progress.connect_change_value(move |_, _, v| {
            if let Some(b) = w.upgrade() {
                if !b.updating.get() {
                    b.session.seek_soon((v.max(0.0) * 1000.0) as u64);
                }
            }
            glib::Propagation::Proceed
        });
        let w = Rc::downgrade(self);
        self.volume.connect_value_changed(move |v| {
            if let Some(b) = w.upgrade() {
                if !b.updating.get() {
                    b.session.set_volume(v.value() as f32);
                }
            }
        });
        // a click anywhere on the bar that is not a control opens the full player
        let click = gtk::GestureClick::new();
        click.set_button(gtk::gdk::BUTTON_PRIMARY);
        let bar = self.bar.clone();
        click.connect_released(move |_, _, x, y| {
            if let Some(hit) = bar.pick(x, y, gtk::PickFlags::DEFAULT) {
                if opens_player(&hit, bar.upcast_ref()) {
                    act(Action::Expand);
                }
            }
        });
        self.bar.add_controller(click);
        // Enter or Space with the focus on the bar itself (a focused button keeps its own Space)
        let open = gtk::EventControllerKey::new();
        let bar = self.bar.clone();
        open.connect_key_pressed(move |_, k, _, _| {
            use gtk::gdk::Key;
            if bar.is_focus() && matches!(k, Key::Return | Key::KP_Enter | Key::space) {
                act(Action::Expand);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.bar.add_controller(open);
        // space on the progress line plays and pauses (arrows seek by 15 s, Page Up/Down by a minute)
        let key = gtk::EventControllerKey::new();
        let s2 = s.clone();
        key.connect_key_pressed(move |_, k, _, _| {
            if k == gtk::gdk::Key::space {
                s2.toggle();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        self.progress.add_controller(key);
    }

    fn update(&self, st: &MiniState) {
        if self.last.borrow().as_ref() == Some(st) {
            return;
        }
        let prev = self.last.borrow_mut().replace(st.clone());
        let changed = |f: &dyn Fn(&MiniState) -> String| match &prev {
            Some(p) => f(p) != f(st),
            None => true,
        };
        self.updating.set(true);
        if changed(&|s| s.title.clone()) {
            audit::label(
                &self.bar,
                &trf("Open the audiobook player: {}", &[&st.title]),
            );
            self.title.set_label(&st.title);
            self.title.set_tooltip_text(Some(&st.title));
        }
        let sub = match &st.error {
            Some(e) => e.clone(),
            None => st.subtitle(),
        };
        if self.subtitle.label() != sub {
            self.subtitle.set_label(&sub);
            self.subtitle.set_tooltip_text(Some(&sub));
            if st.error.is_some() {
                self.subtitle.add_css_class("error");
                self.subtitle.remove_css_class("dim-label");
            } else {
                self.subtitle.remove_css_class("error");
                self.subtitle.add_css_class("dim-label");
            }
        }
        if changed(&|s| s.play_name()) {
            let (icon, name) = if st.playing {
                ("media-playback-pause-symbolic", st.play_name())
            } else {
                ("media-playback-start-symbolic", st.play_name())
            };
            self.play.set_icon_name(icon);
            self.play.set_tooltip_text(Some(&name));
            audit::label(&self.play, &name);
        }
        if changed(&|s| s.elapsed()) {
            self.elapsed.set_label(&st.elapsed());
            self.progress
                .update_property(&[gtk::accessible::Property::ValueText(&st.value_text())]);
        }
        if changed(&|s| s.remaining()) {
            self.remaining.set_label(&st.remaining());
        }
        let max = (st.total_ms as f64 / 1000.0).max(1.0);
        if (self.progress.adjustment().upper() - max).abs() > 0.5 {
            self.progress.set_range(0.0, max);
        }
        let v = st.pos_ms as f64 / 1000.0;
        if (self.progress.value() - v).abs() >= 0.5 {
            self.progress.set_value(v);
        }
        if changed(&|s| speed_text(s.speed)) {
            self.speed.set_label(&speed_text(st.speed));
        }
        if (self.volume.value() - st.volume as f64).abs() > 0.001 {
            self.volume.set_value(st.volume as f64);
        }
        self.updating.set(false);
    }
}

/// Does a click that landed on `hit` (a widget of the bar `root`) open the full player? Not when it
/// landed on a control: a button, the progress line, the volume slider or the speed menu.
pub fn opens_player(hit: &gtk::Widget, root: &gtk::Widget) -> bool {
    let mut w = Some(hit.clone());
    while let Some(x) = w {
        if &x == root {
            return true;
        }
        if x.is::<gtk::Button>()
            || x.is::<gtk::MenuButton>()
            || x.is::<gtk::Range>()
            || x.is::<gtk::Popover>()
        {
            return false;
        }
        w = x.parent();
    }
    true
}

// ---- dev hooks ------------------------------------------------------------------------------------

fn rect(w: &gtk::Widget, rel: &gtk::Widget) -> (i32, i32, i32, i32) {
    w.compute_bounds(rel).map_or((0, 0, 0, 0), |r| {
        (
            r.x().round() as i32,
            r.y().round() as i32,
            r.width().round() as i32,
            r.height().round() as i32,
        )
    })
}

/// `audio:mini-state`: one `mini:` line per window that can show a bar (or `mini: none`).
pub fn state_lines() -> String {
    let lines: Vec<String> = REG.with(|r| {
        let r = r.borrow();
        r.hosts
            .iter()
            .filter_map(|h| {
                let (dock, content, slot) = (h.dock.upgrade()?, h.content.upgrade()?, h.slot.upgrade()?);
                let dock_w: gtk::Widget = dock.clone().upcast();
                let (cx, cy, cw, ch) = rect(&content, &dock_w);
                let host = match h.host {
                    Host::Main => "main",
                    Host::Editor => "editor",
                };
                let mut line = format!(
                    "mini: host={host} session={} bar={} mapped={} dock={}x{} content={}x{}@{cx},{cy}",
                    r.session.is_some(),
                    h.bar.is_some(),
                    slot.is_mapped(),
                    dock.width(),
                    dock.height(),
                    cw,
                    ch,
                );
                if let Some(b) = &h.bar {
                    let (bx, by, bw, bh) = rect(b.root.upcast_ref(), &dock_w);
                    let mapped = |w: &gtk::Widget| w.is_mapped();
                    let mut parts = Vec::new();
                    if b.play.is_mapped() {
                        parts.push("play");
                    }
                    for (name, ws) in [
                        ("volume", vec![b.vol_box.clone().upcast::<gtk::Widget>()]),
                        ("speed", vec![b.speed.clone().upcast()]),
                        ("times", vec![b.elapsed.clone().upcast(), b.remaining.clone().upcast()]),
                        ("chapters", vec![b.prev.clone().upcast(), b.next.clone().upcast()]),
                        ("skip", vec![b.back.clone().upcast(), b.fwd.clone().upcast()]),
                    ] {
                        if ws.iter().all(mapped) {
                            parts.push(name);
                        }
                    }
                    let overlap = by < cy + ch;
                    let outside = [
                        b.play.upcast_ref::<gtk::Widget>(),
                        b.prev.upcast_ref(),
                        b.next.upcast_ref(),
                        b.back.upcast_ref(),
                        b.fwd.upcast_ref(),
                        b.close.upcast_ref(),
                        b.speed.upcast_ref(),
                        b.vol_box.upcast_ref(),
                        b.elapsed.upcast_ref(),
                        b.remaining.upcast_ref(),
                        b.title.upcast_ref(),
                    ]
                    .iter()
                    .filter(|w| w.is_mapped())
                    .filter(|w| {
                        let (x, _, ww, _) = rect(w, &dock_w);
                        x < 0 || x + ww > dock.width()
                    })
                    .count();
                    let scale = gtk::Settings::default()
                        .map(|s| s.gtk_xft_dpi())
                        .filter(|d| *d > 0)
                        .map_or(1.0, |d| d as f64 / (96.0 * 1024.0));
                    let expected = format!(
                        "play{}",
                        rules::shown_parts((bw as f64 / scale) as u32)
                            .iter()
                            .map(|p| format!(",{p}"))
                            .collect::<String>()
                    );
                    line.push_str(&format!(
                        " bar_rect={bw}x{bh}@{bx},{by} overlap={overlap} outside={outside} parts={} expected={expected} title={:?} sub={:?} elapsed={:?} remaining={:?} play={:?} progress={:.0} speed={:?} close={}",
                        parts.join(","),
                        b.title.label(),
                        b.subtitle.label(),
                        b.elapsed.label(),
                        b.remaining.label(),
                        b.play.tooltip_text().unwrap_or_default(),
                        b.progress.value(),
                        b.speed.label().unwrap_or_default(),
                        b.close.is_mapped(),
                    ));
                }
                Some(line)
            })
            .collect()
    });
    if lines.is_empty() {
        "mini: none".into()
    } else {
        lines.join("\n")
    }
}

/// `audio:mini-press=NAME` presses a button of the bar in the main window (play, prev, next, back,
/// fwd, close, `speed=X`, or `click-PART` for a click on a part of the bar). Returns whether there was such a
/// button.
pub fn press(name: &str) -> bool {
    if let Some(part) = name.strip_prefix("click-") {
        return click_part(part);
    }
    let bar = REG.with(|r| {
        r.borrow()
            .hosts
            .iter()
            .find(|h| h.host == Host::Main)
            .and_then(|h| h.bar.clone())
    });
    let Some(b) = bar else { return false };
    let btn = match name {
        "play" => &b.play,
        "prev" => &b.prev,
        "next" => &b.next,
        "back" => &b.back,
        "fwd" => &b.fwd,
        "close" => &b.close,
        n if n.starts_with("speed=") => {
            let want = speed_text(n[6..].parse().unwrap_or(1.0));
            let mut found = false;
            let mut c = b.speed_pop.child().and_then(|c| c.first_child());
            while let Some(w) = c {
                if let Some(btn) = w.downcast_ref::<gtk::Button>() {
                    if btn.label().as_deref() == Some(want.as_str()) {
                        btn.emit_clicked();
                        found = true;
                        break;
                    }
                }
                c = w.next_sibling();
            }
            return found;
        }
        _ => return false,
    };
    btn.emit_clicked();
    true
}

/// `audio:mini-press=click-NAME`: a click on a part of the bar through the same test as a real
/// click (`opens_player`): cover, title, subtitle, elapsed, remaining, progress, play, close, speed,
/// volume. Prints whether the click opened the player and does what it would do.
fn click_part(part: &str) -> bool {
    let bar = REG.with(|r| {
        r.borrow()
            .hosts
            .iter()
            .find(|h| h.host == Host::Main)
            .and_then(|h| h.bar.clone())
    });
    let Some(b) = bar else { return false };
    let w: gtk::Widget = match part {
        "cover" => b.title.parent().and_then(|p| p.prev_sibling()),
        "title" => Some(b.title.clone().upcast()),
        "subtitle" => Some(b.subtitle.clone().upcast()),
        "elapsed" => Some(b.elapsed.clone().upcast()),
        "remaining" => Some(b.remaining.clone().upcast()),
        "progress" => Some(b.progress.clone().upcast()),
        "play" => Some(b.play.clone().upcast()),
        "close" => Some(b.close.clone().upcast()),
        "speed" => Some(b.speed.clone().upcast()),
        "volume" => Some(b.volume.clone().upcast()),
        "empty" => Some(b.bar.clone().upcast()),
        _ => None,
    }
    .unwrap_or_else(|| b.bar.clone().upcast());
    let opens = opens_player(&w, b.bar.upcast_ref());
    eprintln!("mini_click: {part} opens={opens}");
    if opens {
        act(Action::Expand);
    }
    true
}

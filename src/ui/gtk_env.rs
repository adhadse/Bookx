//! Sets a GTK environment variable before GTK starts (`GTK_A11Y`).

/// `glib::setenv` is unsafe in gtk-rs because other threads may read the environment while it changes. It is called
/// once, first thing in `main`, before this program starts a thread or GTK; the only other threads at that point are
/// the runtime's own, which do not touch the environment.
pub fn set_before_gtk(key: &str, value: &str) {
    // SAFETY: single threaded start-up, see above.
    let _ = unsafe { relm4::gtk::glib::setenv(key, value, true) };
}

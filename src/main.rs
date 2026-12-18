// Bookx — a modern e-book library, reader and editor written in Rust.
// Copyright (C) 2023-2026  Anurag Dhadse <hello@adhadse.com>
//
// This program is free software: you can redistribute it and/or modify
// it under the terms of the GNU General Public License as published by
// the Free Software Foundation, either version 3 of the License, or
// (at your option) any later version.
//
// This program is distributed in the hope that it will be useful,
// but WITHOUT ANY WARRANTY; without even the implied warranty of
// MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
// GNU General Public License for more details.
//
// You should have received a copy of the GNU General Public License
// along with this program.  If not, see <https://www.gnu.org/licenses/>.

// No console window next to the app on Windows (bookx-cli is a separate, console program).
#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(
    clippy::type_complexity,
    clippy::large_enum_variant,
    clippy::too_many_arguments
)]

mod a11y;
mod account_model;
mod aids_prefs;
mod annotation_export;
mod annotation_history;
mod annotation_ids;
mod annotation_import;
mod annotation_sync;
mod annotation_sync_ui;
mod app;
mod applog;
mod audiobook;
mod audiobook_link;
mod authors_view;
mod backups;
mod block_box;
mod book_colors;
mod book_formats;
mod bookmark_sync;
mod bulk_fetch;
mod card_layout;
mod chrome_visibility;
mod comic;
mod config;
mod convert_prefs;
mod cover_color;
mod crate_labels;
mod debug_log;
mod desktop_integration;
mod device_covers;
mod device_sync;
mod devices;
mod devtools;
mod diag_addr;
mod diag_facts;
mod diag_fetch;
mod diag_gather;
#[cfg(test)]
mod diag_pii;
mod diag_problems;
#[cfg(test)]
mod diag_replay;
mod diag_stall;
mod diag_system;
mod diagnostics;
mod dict_auto;
mod dict_catalog;
mod dict_install;
mod dictionaries;
mod duplicates;
mod editor_chars;
mod editor_complete;
mod editor_keymap;
mod editor_marks;
mod editor_prefs;
mod editor_search;
mod editor_search_fn;
mod editor_search_fuzzy;
mod editor_search_modes;
mod editor_search_saved;
mod editor_snippets;
mod editor_spell;
mod editor_spell_dicts;
mod editor_state;
mod editor_structure;
mod editor_tools;
mod eink;
mod emailing;
mod export;
mod flow_window;
mod footer_stats;
mod footnotes;
mod fulltext;
mod gestures;
mod goals;
mod goto;
mod grid_columns;
mod grid_fill;
mod hardcover_sync;
mod health_attention;
mod highlight_goto;
mod highlight_repair;
mod i18n;
mod icons;
mod image_view;
mod import;
mod jobs;
mod jump_history;
mod kobo_real_check;
mod kosync_queue;
mod kosync_sync;
mod launch;
mod libraries;
mod library_add;
mod library_cover;
mod library_custom;
mod library_health;
mod library_nav;
mod library_related;
mod library_tagtree;
mod links;
mod look_sync;
mod lookup_prefs;
mod map_thumb_disk;
mod marginals;
mod mcp_host;
mod metadata_fetch;
mod mini_player;
mod mpris;
mod narration;
mod needs_attention;
mod news;
mod news_recipe_form;
mod news_sites;
mod notes_view;
mod opds_browse;
mod os_paths;
mod overlay_play;
mod package_kit;
mod page_list;
mod palette;
mod pdf;
mod plugins;
mod preflight;
mod privacy;
mod reader_cards;
mod reader_themes;
mod reading_dwell;
mod reading_profiles;
mod reading_ruler;
mod reading_stats;
mod readwise_sync;
mod release_consistency;
mod remove_undo;
mod report;
mod rsvp_view;
mod safe_mode;
mod saved_searches;
mod secrets;
mod selection_handles;
mod send_notes;
mod series_view;
mod settings_bus;
mod settings_io;
mod sharing;
mod shelves;
mod shortcuts;
mod side_notes;
mod single_instance;
mod source_priority;
mod sync_activity;
mod sync_bus;
mod sync_live;
mod sync_model;
mod sync_rule;
mod tags;
mod toc_fold;
mod trace;
mod tracker_sync;
mod triage;
mod tts;
mod tts_export;
mod tts_player;
mod tweaks;
mod ui;
mod update;
mod version;
mod vocab_marks;
mod vocabulary;
mod voice_download;
mod web_accounts;
mod web_import;
mod window_geometry;
mod work_groups;
mod works;

/// The engine lives in its own crate; this alias keeps `crate::core::…` paths working.
pub use bookx_core as core;

use relm4::RelmApp;

/// `bookx --apply-update ...` and `bookx --relaunch-after PID` are the update helpers: the new
/// program, started by the old one as it closes. They run before anything else (no window, no
/// library) and never return.
fn run_update_helper() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(job) = bookx_update::swap::Job::from_args(&args) {
        std::process::exit(bookx_update::swap::run_helper(&job));
    }
    if let Some(pid) = bookx_update::swap::relaunch_pid(&args) {
        let exe = std::env::current_exe().unwrap_or_default();
        std::process::exit(bookx_update::swap::run_relaunch(pid, &exe));
    }
}

fn main() {
    run_update_helper();
    if let Some(v) = windows_a11y_backend(
        cfg!(windows),
        std::env::var("GTK_A11Y").ok().as_deref(),
        std::env::var("BOOKX_WIN_A11Y").ok().as_deref(),
    ) {
        ui::gtk_env::set_before_gtk("GTK_A11Y", v);
    }

    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::INFO)
        .with_ansi(false)
        .with_writer(debug_log::Tee)
        .init();
    applog::init();
    safe_mode::init();

    // File arguments are handled by the app itself, not by GApplication.
    let app = RelmApp::new(config::APP_ID).with_args(vec![]);
    if single_instance_forwarding() {
        forward_links_to_running_instance();
    } else if windows_forwarding() {
        forward_over_loopback();
    }
    #[cfg(target_os = "macos")]
    handle_open_document();
    icons::install();
    relm4::set_global_css(include_str!("style.css"));
    relm4::gtk::Window::set_default_icon_name(config::APP_ID);
    app.run::<app::App>(());
}

/// macOS: Finder (double click, "Open With", a file dropped on the Dock icon) does not pass paths on the command
/// line; it tells the running app to open them, which GTK turns into the GApplication `open` signal only when the
/// application has `HANDLES_OPEN` (gtkapplication-quartz.c). The paths then go the same way as "Open With" on
/// Linux: the `app.open-files` action, retried until the window has registered it (a cold start opens the file
/// before the window exists).
#[cfg(target_os = "macos")]
fn handle_open_document() {
    use relm4::gtk::prelude::*;
    use relm4::gtk::{gio, glib};
    let app = relm4::main_adw_application();
    app.set_flags(app.flags() | gio::ApplicationFlags::HANDLES_OPEN);
    app.connect_open(|app, files, _| {
        let uris: Vec<String> = files.iter().map(|f| f.uri().to_string()).collect();
        let cwd = std::env::current_dir().unwrap_or_default();
        let paths: Vec<String> = launch::paths_of_uris(&uris, &cwd)
            .iter()
            .map(|p| p.display().to_string())
            .collect();
        if paths.is_empty() {
            return;
        }
        let app = app.clone();
        let mut tries = 0;
        glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
            tries += 1;
            if app.has_action("open-files") {
                app.activate_action("open-files", Some(&paths.to_variant()));
                return glib::ControlFlow::Break;
            }
            if tries > 100 {
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });
    });
}

/// Handing a file or link to a running Bookx goes over the session bus. Windows has none (GLib: "win32 session dbus
/// binary not found"), and there `register()` before the main loop left a process with no window that never started
/// (found by running the Windows bundle in a VM: `bookx.exe book.epub` hung), so a Windows start with a file opens it
/// itself.
fn single_instance_forwarding() -> bool {
    !cfg!(windows)
}

/// The GTK accessibility backend on Windows. MSYS2's GTK 4.24 is built without AccessKit, the only backend that speaks
/// UI Automation, and has no AT-SPI there, so GTK falls back to its *test* backend: nothing a screen reader can read.
/// That backend also crashed the process (a null `announce` function, fixed in `PageArea::say`; docs/port-windows-a11y.md).
/// It is switched off (`GTK_A11Y=none`) so the app does no accessibility work for nobody; `BOOKX_WIN_A11Y=1` or a
/// `GTK_A11Y` of the user's own keeps GTK's choice. Nothing changes elsewhere.
fn windows_a11y_backend(
    windows: bool,
    gtk_a11y: Option<&str>,
    opt_in: Option<&str>,
) -> Option<&'static str> {
    let opted_in = opt_in.is_some_and(|v| !v.is_empty() && v != "0");
    (windows && gtk_a11y.is_none() && !opted_in).then_some("none")
}

/// Windows: the running Bookx listens on a loopback socket (`single_instance.rs`) and a second start hands it the
/// request. Not when `BOOKX_NO_FORWARD` is set (scenarios that run two instances on purpose).
fn windows_forwarding() -> bool {
    cfg!(windows) && !single_instance::disabled()
}

/// Windows: forward this start to the running Bookx and leave, or become the one that listens. Any failure means
/// "start normally" (the library lock keeps a second window read-only).
fn forward_over_loopback() {
    let args = launch::command_line();
    let req = launch::parse(&args);
    if req.edit || req.safe_mode {
        return;
    }
    let Some(file) = single_instance::instance_file() else {
        return;
    };
    let wire = single_instance::Wire {
        links: req.links.clone(),
        files: req.files.iter().map(|p| p.display().to_string()).collect(),
        docs: req.docs.iter().map(|p| p.display().to_string()).collect(),
    };
    if single_instance::forward(&file, &wire) {
        tracing::info!(
            "single-instance: handed {} file(s), {} link(s), {} document(s) to the running Bookx",
            wire.files.len(),
            wire.links.len(),
            wire.docs.len()
        );
        std::process::exit(0);
    }
    match single_instance::serve(&file, |w| {
        relm4::gtk::glib::MainContext::default().invoke(move || deliver_forwarded(&w));
    }) {
        Ok(port) => tracing::info!("single-instance: listening on 127.0.0.1:{port}"),
        Err(e) => tracing::warn!("single-instance: not listening: {e}"),
    }
}

/// A request from a second start arrives on the main thread: the same actions the D-Bus path uses, then the window
/// is brought forward. The actions exist only once the window is built, so a start-up in progress is waited for.
fn deliver_forwarded(w: &single_instance::Wire) {
    use relm4::gtk::glib;
    use relm4::gtk::prelude::*;
    tracing::info!(
        "single-instance: request: {} file(s), {} link(s), {} document(s)",
        w.files.len(),
        w.links.len(),
        w.docs.len()
    );
    let w = w.clone();
    let mut tries = 0;
    glib::timeout_add_local(std::time::Duration::from_millis(200), move || {
        let app = relm4::main_adw_application();
        tries += 1;
        if !app.has_action("open-files") {
            return if tries > 150 {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            };
        }
        for l in &w.links {
            app.activate_action("open-uri", Some(&l.to_variant()));
        }
        if !w.files.is_empty() {
            app.activate_action("open-files", Some(&w.files.to_variant()));
        }
        for d in &w.docs {
            app.activate_action("open-doc", Some(&d.to_variant()));
        }
        let win = app
            .active_window()
            .or_else(|| app.windows().into_iter().next());
        if let Some(win) = win {
            win.present();
        }
        glib::ControlFlow::Break
    });
}

/// A second `bookx` while Bookx runs (`bookx bookx://open?id=3`, Open With, `bookx --doc book.epub`): hands what
/// it was asked to the running process through application actions and leaves.
fn forward_links_to_running_instance() {
    use relm4::gtk::prelude::*;
    let args = launch::command_line();
    let req = launch::parse(&args);
    if !req.is_forwardable() {
        return;
    }
    let app = relm4::main_adw_application();
    if app.register(relm4::gtk::gio::Cancellable::NONE).is_ok() && app.is_remote() {
        for l in &req.links {
            app.activate_action("open-uri", Some(&l.to_variant()));
        }
        if !req.files.is_empty() {
            let files: Vec<String> = req.files.iter().map(|p| p.display().to_string()).collect();
            app.activate_action("open-files", Some(&files.to_variant()));
        }
        for d in &req.docs {
            app.activate_action("open-doc", Some(&d.display().to_string().to_variant()));
        }
        // let the message go out before this process ends
        app.activate();
        std::process::exit(0);
    }
}

#[cfg(test)]
mod main_tests {
    #[test]
    fn the_windows_accessibility_backend_is_off_unless_asked_for() {
        use super::windows_a11y_backend as f;
        assert_eq!(f(true, None, None), Some("none"));
        assert_eq!(f(true, None, Some("0")), Some("none"));
        assert_eq!(f(true, None, Some("1")), None, "opted in");
        assert_eq!(
            f(true, Some("uia"), None),
            None,
            "the user's own choice stays"
        );
        assert_eq!(f(false, None, None), None, "other systems are untouched");
    }

    #[test]
    fn forwarding_to_a_running_instance_needs_a_session_bus() {
        assert_eq!(super::single_instance_forwarding(), !cfg!(windows));
    }
}

//! Installing a downloaded `.deb` or `.rpm` through PackageKit, the system's package service.
//!
//! Bookx has no privileged code of its own (no setuid helper, no `sudo`): it asks the service on
//! the system bus to install a file and the system asks the user for the password (polkit).
//! The file is already verified against the signed checksums (`bookx-update`); PackageKit is told
//! it may be "untrusted" because our packages are not signed with a distribution key, which is why
//! the password prompt is the administrator's, not a silent install.
//!
//! The calls: `CreateTransaction()` on `/org/freedesktop/PackageKit`, then on the transaction
//! `SetHints(["interactive=true"])` (allows the password prompt) and `InstallFiles(flags, [path])`;
//! the answer is the `ErrorCode` and `Finished` signals.

use relm4::gtk::gio::{self, prelude::*};
use relm4::gtk::glib;
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

const BUS: &str = "org.freedesktop.PackageKit";
const MANAGER_PATH: &str = "/org/freedesktop/PackageKit";
const TRANSACTION_IFACE: &str = "org.freedesktop.PackageKit.Transaction";
/// `PK_EXIT_ENUM_SUCCESS`
const EXIT_SUCCESS: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// No package service on this system (or no system bus): use the system's installer instead.
    Unavailable,
    Failed(String),
}

/// The text for a failed transaction: the service's own words, with a plain one for the
/// "the user said no" cases.
pub fn failure_text(details: &str) -> String {
    let l = details.to_lowercase();
    if l.contains("not authorized")
        || l.contains("not authorised")
        || l.contains("cancel")
        || l.contains("dismissed")
        || l.contains("authentication")
    {
        return "The installation was not allowed or was cancelled".to_string();
    }
    let d = details.trim();
    if d.is_empty() {
        "The package service could not install the update".to_string()
    } else {
        d.chars().take(300).collect()
    }
}

/// Is this D-Bus error "there is no such service"?
fn is_missing_service(e: &glib::Error) -> bool {
    let n = e.to_string();
    n.contains("ServiceUnknown")
        || n.contains("NameHasNoOwner")
        || n.contains("not provided by any .service")
}

type Done = Rc<RefCell<Option<Box<dyn FnOnce(Result<(), Failure>)>>>>;

fn finish(done: &Done, r: Result<(), Failure>) {
    if let Some(d) = done.borrow_mut().take() {
        d(r);
    }
}

/// Installs `path`; `done` is called once on the main thread.
pub fn install_file(path: &Path, done: impl FnOnce(Result<(), Failure>) + 'static) {
    let done: Done = Rc::new(RefCell::new(Some(Box::new(done))));
    let path = path.to_string_lossy().into_owned();
    gio::bus_get(
        gio::BusType::System,
        None::<&gio::Cancellable>,
        move |conn| {
            let Ok(conn) = conn else {
                return finish(&done, Err(Failure::Unavailable));
            };
            let c2 = conn.clone();
            conn.call(
                Some(BUS),
                MANAGER_PATH,
                BUS,
                "CreateTransaction",
                None,
                Some(glib::VariantTy::new("(o)").expect("valid type")),
                gio::DBusCallFlags::NONE,
                60_000,
                None::<&gio::Cancellable>,
                move |res| match res {
                    Err(e) if is_missing_service(&e) => finish(&done, Err(Failure::Unavailable)),
                    Err(e) => finish(&done, Err(Failure::Failed(failure_text(e.message())))),
                    Ok(v) => {
                        let tid = v
                            .child_value(0)
                            .str()
                            .map(str::to_string)
                            .unwrap_or_default();
                        run(c2, tid, path, done);
                    }
                },
            );
        },
    );
}

fn run(conn: gio::DBusConnection, tid: String, path: String, done: Done) {
    let error: Rc<RefCell<Option<String>>> = Rc::default();
    let sub: Rc<RefCell<Option<gio::SignalSubscription>>> = Rc::default();
    {
        let (error, done, sub2) = (error.clone(), done.clone(), sub.clone());
        let s = conn.subscribe_to_signal(
            Some(BUS),
            Some(TRANSACTION_IFACE),
            None,
            Some(&tid),
            None,
            gio::DBusSignalFlags::NONE,
            move |sig| match sig.signal_name {
                "ErrorCode" => {
                    let d = sig
                        .parameters
                        .child_value(1)
                        .str()
                        .unwrap_or("")
                        .to_string();
                    *error.borrow_mut() = Some(d);
                }
                "Finished" => {
                    let exit = sig.parameters.child_value(0).get::<u32>().unwrap_or(0);
                    // dropping the subscription unsubscribes
                    sub2.borrow_mut().take();
                    if exit == EXIT_SUCCESS {
                        finish(&done, Ok(()));
                    } else {
                        let msg = failure_text(&error.borrow().clone().unwrap_or_default());
                        finish(&done, Err(Failure::Failed(msg)));
                    }
                }
                _ => {}
            },
        );
        *sub.borrow_mut() = Some(s);
    }
    let fail = {
        let (done, sub) = (done.clone(), sub.clone());
        move |m: String| {
            sub.borrow_mut().take();
            finish(&done, Err(Failure::Failed(failure_text(&m))));
        }
    };
    let hints = glib::Variant::tuple_from_iter([vec!["interactive=true".to_string()].to_variant()]);
    let (conn2, tid2) = (conn.clone(), tid.clone());
    conn.call(
        Some(BUS),
        &tid,
        TRANSACTION_IFACE,
        "SetHints",
        Some(&hints),
        None,
        gio::DBusCallFlags::NONE,
        30_000,
        None::<&gio::Cancellable>,
        move |res| {
            if let Err(e) = res {
                return fail(e.message().to_string());
            }
            // flags 0: not "only trusted", so a package without a distribution signature is allowed
            // after the administrator's password
            let args = glib::Variant::tuple_from_iter([0u64.to_variant(), vec![path].to_variant()]);
            conn2.call(
                Some(BUS),
                &tid2,
                TRANSACTION_IFACE,
                "InstallFiles",
                Some(&args),
                None,
                gio::DBusCallFlags::NONE,
                // the password prompt and the installation are not part of this call: it returns at once
                30_000,
                None::<&gio::Cancellable>,
                move |res| {
                    if let Err(e) = res {
                        fail(e.message().to_string());
                    }
                },
            );
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_get_a_plain_sentence() {
        for d in [
            "Failed to obtain authentication.",
            "org.freedesktop.packagekit.package-install-untrusted not authorized",
            "Transaction was cancelled",
            "The authentication dialog was dismissed",
        ] {
            assert_eq!(
                failure_text(d),
                "The installation was not allowed or was cancelled",
                "{d}"
            );
        }
    }

    #[test]
    fn other_errors_keep_the_services_words_but_are_bounded() {
        assert_eq!(
            failure_text("dependency problem: libfoo >= 2"),
            "dependency problem: libfoo >= 2"
        );
        assert_eq!(
            failure_text("  "),
            "The package service could not install the update"
        );
        assert_eq!(failure_text(&"x".repeat(1000)).chars().count(), 300);
    }

    #[test]
    fn a_missing_service_is_recognised() {
        let e = glib::Error::new(
            gio::IOErrorEnum::Failed,
            "GDBus.Error:org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable",
        );
        assert!(is_missing_service(&e));
        let e = glib::Error::new(gio::IOErrorEnum::Failed, "something else");
        assert!(!is_missing_service(&e));
    }
}

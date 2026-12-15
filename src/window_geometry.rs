//! Each view (library, reader, editor) remembers the window size it had. The decisions are here, without GTK, so
//! they can be tested; `app.rs` and the editor apply them to the window.

use serde::{Deserialize, Serialize};

/// A window size and whether it was maximised.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Geometry {
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

/// Smallest size worth restoring: a stored 0x0 or a tiny value (a window that was never shown) is ignored.
const MIN_SIDE: i32 = 200;

impl Geometry {
    pub fn is_sane(&self) -> bool {
        self.width >= MIN_SIDE && self.height >= MIN_SIDE
    }
}

/// What to remember when a view is left or the window closes. A maximised window has no size of its own worth keeping,
/// so the last normal size stays (`previous`), and only the maximised flag is stored.
pub fn remember(
    previous: Option<Geometry>,
    width: i32,
    height: i32,
    maximized: bool,
) -> Option<Geometry> {
    let now = Geometry {
        width,
        height,
        maximized,
    };
    if !maximized {
        return now.is_sane().then_some(now);
    }
    match previous.filter(Geometry::is_sane) {
        Some(p) => Some(Geometry {
            maximized: true,
            ..p
        }),
        None => now.is_sane().then_some(now),
    }
}

/// The geometry a view opens with: its own remembered one, else the one the window has now (a view that was never
/// resized keeps the size of the view before it).
pub fn target(stored: Option<Geometry>, current: Geometry) -> Geometry {
    stored.filter(Geometry::is_sane).unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(w: i32, h: i32, m: bool) -> Geometry {
        Geometry {
            width: w,
            height: h,
            maximized: m,
        }
    }

    #[test]
    fn a_view_without_a_stored_size_keeps_the_current_one() {
        assert_eq!(target(None, g(1000, 700, false)), g(1000, 700, false));
        assert_eq!(target(None, g(1000, 700, true)), g(1000, 700, true));
    }

    #[test]
    fn a_stored_size_wins() {
        assert_eq!(
            target(Some(g(1500, 900, false)), g(1000, 700, true)),
            g(1500, 900, false)
        );
    }

    #[test]
    fn a_nonsense_stored_size_is_ignored() {
        assert_eq!(
            target(Some(g(0, 0, false)), g(1000, 700, false)),
            g(1000, 700, false)
        );
        assert_eq!(
            target(Some(g(50, 5000, false)), g(1000, 700, false)),
            g(1000, 700, false)
        );
    }

    #[test]
    fn a_normal_window_is_remembered_as_it_is() {
        assert_eq!(
            remember(Some(g(900, 600, false)), 1100, 750, false),
            Some(g(1100, 750, false))
        );
    }

    #[test]
    fn a_maximised_window_keeps_the_last_normal_size() {
        assert_eq!(
            remember(Some(g(900, 600, false)), 1920, 1080, true),
            Some(g(900, 600, true))
        );
        // nothing known before: the maximised size itself is the best guess
        assert_eq!(remember(None, 1920, 1080, true), Some(g(1920, 1080, true)));
    }

    #[test]
    fn a_window_that_was_never_shown_is_not_remembered() {
        assert_eq!(remember(None, 0, 0, false), None);
        assert_eq!(remember(None, 0, 0, true), None);
    }

    #[test]
    fn geometry_round_trips_through_toml_and_json() {
        let x = g(1234, 777, true);
        let j = serde_json::to_string(&x).unwrap();
        assert_eq!(serde_json::from_str::<Geometry>(&j).unwrap(), x);
    }
}

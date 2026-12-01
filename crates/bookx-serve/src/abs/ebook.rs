//! The e-book side of an audiobook that is linked to an e-book (Bookx's *continue in audiobook / continue reading*):
//! the e-book place and the listening place are one place seen on two scales.
//!
//! * `ebookProgress` (0 to 1, the share of the e-book text) is computed from the listening position through the anchor
//!   points of the link, and a write of `ebookProgress` moves the listening position;
//! * `ebookLocation` (an opaque string of the reader, such as an EPUB CFI) is only remembered, per account, for as long
//!   as it still describes the place: when the listening position moves on, the stored location is no longer given back
//!   (it would point to the old place). It is kept in memory only (it is lost when the server stops).
//!
//! An audiobook without an e-book answers `ebookLocation: null` and `ebookProgress: 0` and ignores what a client sends.

use std::collections::HashMap;
use std::sync::Mutex;

use bookx_core::contracts::{EbookLink, EbookPlaceStore};

/// A stored location is dropped when the place it describes is further than this (a share of the text) from the place.
const SAME_PLACE: f64 = 0.002;
const MAX_PLACES: usize = 20_000;
pub const MAX_LOCATION: usize = 2000;

/// The share of the e-book text at `ms` of audio.
pub fn share_at(anchors: &[(f64, u64)], ms: u64) -> f64 {
    walk(anchors, ms as f64, false).clamp(0.0, 1.0)
}

/// The audio position (ms) at `share` of the e-book text.
pub fn ms_at(anchors: &[(f64, u64)], share: f64) -> u64 {
    let share = if share.is_finite() {
        share.clamp(0.0, 1.0)
    } else {
        0.0
    };
    walk(anchors, share, true).max(0.0) as u64
}

/// Piecewise linear: `x` is a share when `from_share`, else milliseconds; the answer is the other scale.
fn walk(points: &[(f64, u64)], x: f64, from_share: bool) -> f64 {
    let a = |p: &(f64, u64)| if from_share { p.0 } else { p.1 as f64 };
    let b = |p: &(f64, u64)| if from_share { p.1 as f64 } else { p.0 };
    for w in points.windows(2) {
        let (lo, hi) = (a(&w[0]), a(&w[1]));
        if x <= hi {
            if hi <= lo {
                return b(&w[0]);
            }
            let f = ((x - lo) / (hi - lo)).clamp(0.0, 1.0);
            return b(&w[0]) + (b(&w[1]) - b(&w[0])) * f;
        }
    }
    points.last().map_or(0.0, b)
}

/// The e-book progress a book answers: 1 when finished.
pub fn progress_of(e: &EbookLink, position_ms: u64, finished: bool) -> f64 {
    if finished {
        1.0
    } else {
        share_at(&e.anchors, position_ms)
    }
}

/// Whether a stored location still describes the place at `share`.
pub fn still_there(stored_share: f64, share: f64) -> bool {
    (stored_share - share).abs() <= SAME_PLACE
}

/// The remembered location of `book` for `user` when it still describes `share`.
pub fn location_for(
    store: &dyn EbookPlaceStore,
    user: &str,
    book: u64,
    share: f64,
) -> Option<String> {
    store
        .ebook_place(user, book)
        .filter(|(_, s)| still_there(*s, share))
        .map(|(l, _)| l)
}

/// Remembers what a reader said; too long or empty forgets the place.
pub fn remember(
    store: &dyn EbookPlaceStore,
    user: &str,
    book: u64,
    location: &str,
    share: f64,
    now_ms: i64,
) {
    let loc = if location.len() > MAX_LOCATION {
        ""
    } else {
        location
    };
    let _ = store.put_ebook_place(user, book, loc, share, now_ms);
}

/// What the accounts last said about the reader's place, by (account, book), in memory.
#[derive(Default)]
pub struct Places(Mutex<HashMap<(String, u64), (String, f64)>>);

impl Places {
    fn map(&self) -> std::sync::MutexGuard<'_, HashMap<(String, u64), (String, f64)>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn len(&self) -> usize {
        self.map().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl EbookPlaceStore for Places {
    fn ebook_place(&self, user: &str, book: u64) -> Option<(String, f64)> {
        self.map().get(&(user.to_string(), book)).cloned()
    }

    fn put_ebook_place(
        &self,
        user: &str,
        book: u64,
        location: &str,
        share: f64,
        _now_ms: i64,
    ) -> anyhow::Result<()> {
        let mut m = self.map();
        let key = (user.to_string(), book);
        if location.is_empty() || location.len() > MAX_LOCATION || !share.is_finite() {
            m.remove(&key);
            return Ok(());
        }
        if m.len() >= MAX_PLACES && !m.contains_key(&key) {
            // the table is full: forget an arbitrary other place rather than grow
            if let Some(k) = m.keys().next().cloned() {
                m.remove(&k);
            }
        }
        m.insert(key, (location.to_string(), share));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &[(f64, u64)] = &[(0.0, 5_000), (0.5, 60_000), (1.0, 100_000)];

    #[test]
    fn the_two_scales_map_through_the_anchor_points_both_ways() {
        assert_eq!(ms_at(A, 0.0), 5_000);
        assert_eq!(ms_at(A, 0.5), 60_000);
        assert_eq!(ms_at(A, 0.25), 32_500);
        assert_eq!(ms_at(A, 1.0), 100_000);
        assert!((share_at(A, 32_500) - 0.25).abs() < 1e-9);
        assert_eq!(share_at(A, 0), 0.0, "before the first anchor is the start");
        assert_eq!(share_at(A, 1_000_000), 1.0);
        for s in [0.0, 0.1, 0.37, 0.5, 0.9, 1.0] {
            assert!((share_at(A, ms_at(A, s)) - s).abs() < 1e-3, "{s}");
        }
    }

    #[test]
    fn hostile_numbers_stay_inside_the_book() {
        assert_eq!(
            ms_at(A, f64::NAN),
            5_000,
            "not a number is the start, never the end"
        );
        assert_eq!(ms_at(A, f64::INFINITY), 5_000);
        assert_eq!(ms_at(A, -5.0), 5_000);
        assert_eq!(ms_at(A, 9e9), 100_000);
        assert_eq!(ms_at(&[], 0.5), 0);
        assert_eq!(share_at(&[], 5), 0.0);
        assert_eq!(
            share_at(&[(0.0, 0), (1.0, 0)], 0),
            0.0,
            "an empty audio is the start"
        );
        assert_eq!(share_at(&[(0.0, 0), (1.0, 0)], 5), 1.0);
    }

    #[test]
    fn a_location_is_given_back_only_while_it_still_describes_the_place() {
        let p = Places::default();
        remember(&p, "ann", 1, "epubcfi(/6/2)", 0.4, 1);
        assert_eq!(
            location_for(&p, "ann", 1, 0.4).as_deref(),
            Some("epubcfi(/6/2)")
        );
        assert_eq!(
            location_for(&p, "ann", 1, 0.4015).as_deref(),
            Some("epubcfi(/6/2)")
        );
        assert_eq!(
            location_for(&p, "ann", 1, 0.5),
            None,
            "the listener moved on"
        );
        assert_eq!(location_for(&p, "bob", 1, 0.4), None, "another account");
        remember(&p, "ann", 1, "", 0.4, 2);
        assert!(p.is_empty(), "an empty location forgets");
        remember(&p, "ann", 1, &"x".repeat(MAX_LOCATION + 1), 0.4, 3);
        assert!(p.is_empty());
    }

    #[test]
    fn the_table_does_not_grow_without_bound() {
        let p = Places::default();
        for i in 0..(MAX_PLACES as u64 + 50) {
            p.put_ebook_place("ann", i, "c", 0.1, 0).unwrap();
        }
        assert_eq!(p.len(), MAX_PLACES);
    }
}

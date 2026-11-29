//! The mini player (issue #63): the rules of the small audiobook bar docked at the bottom of a window.
//! Pure functions, no GTK: when a bar shows, what it shows, which parts it drops at a narrow width, what
//! happens when another audiobook is started, and when the audio is gone. The widgets are
//! `ui/mini_player.rs`; the playback itself stays in `audiobook::Listening`, the bar and the full player
//! are two views of one session.

use bookx_audio::model::clock;

use crate::i18n::{tr, trf};

/// The kind of window a bar is docked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    /// The main window: the bar replaces itself with the full player while that is open.
    Main,
    /// An editor window: no full player there, so the bar stays while a session exists.
    Editor,
}

/// Does the bar of a window show?
pub fn bar_visible(host: Host, session: bool, full_open: bool) -> bool {
    session && (host == Host::Editor || !full_open)
}

/// What starting the audiobook `requested` does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayRequest {
    /// Nothing plays: open the full player.
    Open,
    /// This book is in the bar: open the full player on the same session.
    Expand,
    /// Another book is in the bar: stop it (the place is saved), then open the new one.
    ReplaceThenOpen,
    /// The full player is open already.
    Ignore,
}

/// `session` is the book of the running session (if any) and whether it is minimised.
pub fn play_request(session: Option<(u64, bool)>, requested: u64) -> PlayRequest {
    match session {
        None => PlayRequest::Open,
        Some((_, false)) => PlayRequest::Ignore,
        Some((id, true)) if id == requested => PlayRequest::Expand,
        Some((_, true)) => PlayRequest::ReplaceThenOpen,
    }
}

/// Parts of the bar that a narrow window drops, in the order they go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Volume,
    Speed,
    Times,
    ChapterSkip,
    Skip,
}

/// The widest bar at which the part is dropped (in `sp`, so large text drops parts earlier).
pub const fn drops_at(p: Part) -> u32 {
    match p {
        Part::Volume => 859,
        Part::Speed => 760,
        Part::Times => 640,
        Part::ChapterSkip => 520,
        Part::Skip => 420,
    }
}

pub const ALL_PARTS: [Part; 5] = [
    Part::Volume,
    Part::Speed,
    Part::Times,
    Part::ChapterSkip,
    Part::Skip,
];

/// The narrowest width the bar is laid out for.
pub const MIN_WIDTH: i32 = 320;
/// The least height the bar asks for (it grows with large text).
pub const MIN_HEIGHT: i32 = 56;

/// Is the part shown in a bar this wide (in `sp`)?
pub fn part_shown(p: Part, width_sp: u32) -> bool {
    width_sp > drops_at(p)
}

/// The names of the shown parts, for the dev line.
pub fn shown_parts(width_sp: u32) -> Vec<&'static str> {
    ALL_PARTS
        .iter()
        .filter(|p| part_shown(**p, width_sp))
        .map(|p| match p {
            Part::Volume => "volume",
            Part::Speed => "speed",
            Part::Times => "times",
            Part::ChapterSkip => "chapters",
            Part::Skip => "skip",
        })
        .collect()
}

/// Why the audiobook of the bar cannot go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Gone {
    Removed,
    FilesMissing,
}

pub fn gone(in_library: bool, source_exists: bool) -> Option<Gone> {
    if !in_library {
        Some(Gone::Removed)
    } else if !source_exists {
        Some(Gone::FilesMissing)
    } else {
        None
    }
}

/// The message of the toast that says why the bar closed.
pub fn gone_message(why: &Gone, title: &str) -> String {
    match why {
        Gone::Removed => trf(
            "{} was removed from the library, so the mini player closed",
            &[&title],
        ),
        Gone::FilesMissing => trf(
            "The audio files of {} are missing, so the mini player closed",
            &[&title],
        ),
    }
}

/// What the bar shows, computed from the session on every tick.
#[derive(Clone, Debug, PartialEq)]
pub struct MiniState {
    pub title: String,
    pub authors: String,
    pub chapter: String,
    pub chapter_no: usize,
    pub chapters: usize,
    pub playing: bool,
    pub pos_ms: u64,
    pub total_ms: u64,
    pub speed: f32,
    pub volume: f32,
    pub error: Option<String>,
}

impl MiniState {
    /// "Author · Chapter", whichever of the two there is.
    pub fn subtitle(&self) -> String {
        subtitle(&self.authors, &self.chapter)
    }
    pub fn elapsed(&self) -> String {
        clock(self.pos_ms)
    }
    pub fn remaining(&self) -> String {
        format!("-{}", clock(self.total_ms.saturating_sub(self.pos_ms)))
    }
    /// The value a screen reader says for the progress line.
    pub fn value_text(&self) -> String {
        trf("{} of {}", &[&clock(self.pos_ms), &clock(self.total_ms)])
    }
    pub fn play_name(&self) -> String {
        if self.playing {
            tr("Pause")
        } else {
            tr("Play")
        }
    }
}

pub fn subtitle(authors: &str, chapter: &str) -> String {
    match (authors.trim(), chapter.trim()) {
        ("", c) => c.to_string(),
        (a, "") => a.to_string(),
        (a, c) => format!("{a} · {c}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st() -> MiniState {
        MiniState {
            title: "Tale".into(),
            authors: "Ann".into(),
            chapter: "The Road".into(),
            chapter_no: 2,
            chapters: 3,
            playing: false,
            pos_ms: 25_000,
            total_ms: 60_000,
            speed: 1.0,
            volume: 1.0,
            error: None,
        }
    }

    #[test]
    fn the_main_bar_gives_way_to_the_full_player_but_the_editor_bar_stays() {
        assert!(bar_visible(Host::Main, true, false));
        assert!(!bar_visible(Host::Main, true, true));
        assert!(!bar_visible(Host::Main, false, false));
        assert!(bar_visible(Host::Editor, true, true));
        assert!(bar_visible(Host::Editor, true, false));
        assert!(!bar_visible(Host::Editor, false, false));
    }

    #[test]
    fn starting_a_book_while_another_is_in_the_bar_replaces_it() {
        assert_eq!(play_request(None, 3), PlayRequest::Open);
        assert_eq!(play_request(Some((3, true)), 3), PlayRequest::Expand);
        assert_eq!(
            play_request(Some((3, true)), 4),
            PlayRequest::ReplaceThenOpen
        );
        assert_eq!(play_request(Some((3, false)), 3), PlayRequest::Ignore);
        assert_eq!(play_request(Some((3, false)), 4), PlayRequest::Ignore);
    }

    #[test]
    fn narrow_bars_drop_the_parts_in_order() {
        assert_eq!(
            shown_parts(1200),
            ["volume", "speed", "times", "chapters", "skip"]
        );
        assert_eq!(shown_parts(800), ["speed", "times", "chapters", "skip"]);
        assert_eq!(shown_parts(700), ["times", "chapters", "skip"]);
        assert_eq!(shown_parts(600), ["chapters", "skip"]);
        assert_eq!(shown_parts(500), ["skip"]);
        assert!(shown_parts(360).is_empty());
        // the thresholds are strictly ordered, so a part never returns at a narrower width
        let d: Vec<u32> = ALL_PARTS.iter().map(|p| drops_at(*p)).collect();
        assert!(d.windows(2).all(|w| w[0] > w[1]));
        assert!(drops_at(Part::Skip) as i32 > MIN_WIDTH);
    }

    #[test]
    fn the_bar_says_what_is_playing_and_how_far() {
        let s = st();
        assert_eq!(s.subtitle(), "Ann · The Road");
        assert_eq!(s.elapsed(), "0:25");
        assert_eq!(s.remaining(), "-0:35");
        assert_eq!(s.value_text(), "0:25 of 1:00");
        assert_eq!(subtitle("", "Ch"), "Ch");
        assert_eq!(subtitle(" Ann ", ""), "Ann");
        assert_eq!(subtitle("", ""), "");
        let mut e = st();
        e.total_ms = 0;
        e.pos_ms = 5;
        assert_eq!(e.remaining(), "-0:00");
    }

    #[test]
    fn the_play_button_is_named_for_what_it_does() {
        let mut s = st();
        assert_eq!(s.play_name(), "Play");
        s.playing = true;
        assert_eq!(s.play_name(), "Pause");
    }

    #[test]
    fn a_removed_book_or_missing_files_close_the_bar() {
        assert_eq!(gone(true, true), None);
        assert_eq!(gone(false, true), Some(Gone::Removed));
        assert_eq!(gone(false, false), Some(Gone::Removed));
        assert_eq!(gone(true, false), Some(Gone::FilesMissing));
        assert!(gone_message(&Gone::Removed, "Tale").contains("Tale"));
        assert!(gone_message(&Gone::FilesMissing, "Tale").contains("missing"));
    }
}

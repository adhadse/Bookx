//! Audiobooks in the library (roadmap PP-G-25): importing a folder, a zip or a file of DRM-free
//! audio as a catalogue entry, loading it for playback, and the listening session that ties the
//! player engine ([`bookx_audio`]) to the saved position, the sleep timer, the bookmarks and the
//! listening statistics. No GTK in here, so it is unit tested; the page is `ui/audiobook_player.rs`.
//!
//! An audiobook is a book of the catalogue whose file is a small generated EPUB (title, narrator,
//! chapter list: what the e-book machinery needs), with an `audiobook` resource that points at
//! the audio (a file or a folder, where it already is) and a format entry for `format:m4b`
//! searches. The scan of the parts is cached next to the settings, so opening a book of 500
//! chapters does not scan it again.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use bookx_audio::model::AudioBook;
use bookx_audio::player::{AudioSink, Event, Player, State as PlayState};
use bookx_audio::state::State;
use bookx_lookup::stats::{ActiveSession, StatsConfig, StatsStore};
use bookx_tts::SleepTimer;
use chrono::{DateTime, Utc};

use crate::core::contracts::ListenStore;
use crate::core::library::ReadPos;

// The catalogue side (import, loading, the link to the e-book) lives in `bookx-audiobooks`, shared
// with `bookx-cli`; these re-exports keep the paths the app uses.
pub use bookx_audiobooks::{
    Loaded, MARKER, Progress, after_import, audio_path, continue_in_audiobook, continue_reading,
    import_now, is_audio_source, is_audiobook, is_own, key_of, load, prepare, state_file,
};

/// Skip lengths of the buttons.
pub const SKIP_BACK_MS: i64 = -15_000;
pub const SKIP_FORWARD_MS: i64 = 30_000;

/// Where the cache, the state of every book and the listening statistics live.
pub fn data_dir() -> Option<PathBuf> {
    crate::config::stats_path().and_then(|p| p.parent().map(|d| d.join("audiobooks")))
}

pub fn listening_stats_path(data: &Path) -> PathBuf {
    data.join("listening.json")
}

/// The text of the main button of the details panel (the msgid; run it through `tr`): an audiobook of its
/// own is played, not read; a book that was started continues.
pub fn primary_action_label(audio: bool, progress: f64) -> &'static str {
    use crate::i18n::N_;
    if progress > 0.0 && progress < 0.98 {
        N_("Continue")
    } else if audio {
        N_("Play")
    } else {
        N_("Read")
    }
}

/// The banner's "start again" action (the msgid): an audiobook is played from the start, a book opened.
pub fn from_start_label(audio: bool) -> &'static str {
    use crate::i18n::N_;
    if audio {
        N_("Play from Start")
    } else {
        N_("Open from Start")
    }
}

/// The entry that opens the book in its context menu and in the selection bar (the msgid).
pub fn open_action_label(audio: bool) -> &'static str {
    use crate::i18n::N_;
    if audio { N_("Play") } else { N_("Read") }
}

/// What the sleep timer is set to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Sleep {
    Off,
    Minutes(u32),
    EndOfChapter,
}

/// Everything about one listening session of one book.
pub struct Listening {
    pub player: Player,
    pub book: AudioBook,
    pub state: State,
    pub book_id: u64,
    pub sleep: SleepTimer,
    data: PathBuf,
    source: PathBuf,
    store: Option<Arc<dyn ListenStore>>,
    stats_path: PathBuf,
    stats: StatsStore,
    session: Option<ActiveSession>,
    armed: Option<u64>,
    last_persist: Instant,
    last_playing: bool,
    /// The sleep timer stopped playback since the last [`Listening::take_slept`].
    slept: bool,
    /// The listener did something that changes the place (play, seek, skip): until then the
    /// saved place is left as it is, so opening a book and closing it again keeps it.
    moved: bool,
    on_progress: Box<dyn FnMut(Progress)>,
}

/// Persist the position this often while playing.
const PERSIST_EVERY_SECS: u64 = 5;

impl Listening {
    pub fn open(
        loaded: Loaded,
        book_id: u64,
        data: &Path,
        sink: Box<dyn AudioSink>,
        on_progress: Box<dyn FnMut(Progress)>,
        catalogue_pos: Option<ReadPos>,
        store: Option<Arc<dyn ListenStore>>,
    ) -> Listening {
        let mut state = bookx_audiobooks::listen::load_state(
            store.as_deref().map(|s| (s, book_id)),
            data,
            &loaded.source,
        );
        let a = loaded.book.clone();
        // the catalogue's position wins when the saved state is older than it never is: use the
        // state, and the catalogue's chapter position only when there is no state
        if state.updated == 0 && state.position_ms == 0 {
            if let Some(p) = catalogue_pos {
                state.position_ms = a.from_readpos(p.spine, p.frac);
            }
        }
        let start = a.resume_position(state.position_ms);
        let stats_path = listening_stats_path(data);
        let stats = StatsStore::load(&stats_path)
            .or_else(|_| StatsStore::new(StatsConfig::default()))
            .unwrap_or_default();
        let player = Player::start(loaded.book, loaded.root, sink, start, state.speed);
        Listening {
            player,
            book: a,
            state,
            book_id,
            sleep: SleepTimer::Off,
            data: data.to_path_buf(),
            source: loaded.source.clone(),
            store,
            stats_path,
            stats,
            session: None,
            armed: None,
            last_persist: Instant::now(),
            last_playing: false,
            slept: false,
            moved: false,
            on_progress,
        }
    }

    pub fn position_ms(&self) -> u64 {
        self.player.status().position_ms
    }

    pub fn is_playing(&self) -> bool {
        self.player.status().state == PlayState::Playing
    }

    pub fn play_pause(&mut self) {
        self.moved = true;
        if self.is_playing() {
            self.player.pause();
        } else {
            self.player.play();
        }
    }

    pub fn skip(&mut self, delta_ms: i64) {
        self.moved = true;
        self.player.skip(delta_ms);
    }

    pub fn seek(&mut self, ms: u64) {
        self.moved = true;
        self.player.seek(ms.min(self.book.total_ms));
    }

    pub fn next_chapter(&mut self) {
        if let Some(p) = self.book.next_chapter(self.position_ms()) {
            self.moved = true;
            self.player.seek(p);
        }
    }

    pub fn previous_chapter(&mut self) {
        let p = self.book.previous_chapter(self.position_ms());
        self.moved = true;
        self.player.seek(p);
    }

    pub fn goto_chapter(&mut self, idx: usize) {
        self.moved = true;
        self.player.seek(self.book.chapter_start(idx));
    }

    pub fn set_speed(&mut self, s: f32) {
        self.player.set_speed(s);
        self.state.speed = self.player.status().speed;
    }

    /// Sets the sleep timer. `now` is the clock the timer is measured on.
    pub fn set_sleep(&mut self, s: Sleep, now: Instant) {
        self.armed = None;
        self.player.pause_at(None);
        self.sleep = match s {
            Sleep::Off => SleepTimer::Off,
            Sleep::EndOfChapter => SleepTimer::EndOfChapter,
            Sleep::Minutes(m) => {
                if m == 0 {
                    SleepTimer::Off
                } else {
                    SleepTimer::At(now + std::time::Duration::from_secs(m as u64 * 60))
                }
            }
        };
    }

    pub fn add_bookmark(&mut self, note: &str, wall: DateTime<Utc>) -> Option<String> {
        let id = self
            .state
            .add_bookmark(self.position_ms(), note, wall.timestamp());
        self.save_state(wall);
        id
    }

    /// Puts a deleted bookmark back at its own position (the Undo of the delete toast).
    pub fn restore_bookmark(&mut self, position_ms: u64, note: &str, wall: DateTime<Utc>) -> bool {
        let ok = self
            .state
            .add_bookmark(position_ms, note, wall.timestamp())
            .is_some();
        self.save_state(wall);
        ok
    }

    pub fn remove_bookmark(&mut self, id: &str, wall: DateTime<Utc>) -> bool {
        let ok = self.state.remove_bookmark(id);
        self.save_state(wall);
        ok
    }

    pub fn go_to_bookmark(&mut self, id: &str) -> bool {
        match self
            .state
            .bookmarks
            .iter()
            .find(|b| b.id == id)
            .map(|b| b.position_ms)
        {
            Some(p) => {
                self.seek(p);
                true
            }
            None => false,
        }
    }

    /// The sleep timer stopped the book since the last call.
    pub fn take_slept(&mut self) -> bool {
        std::mem::take(&mut self.slept)
    }

    /// The file an older Bookx reads and the catalogue's listening tables.
    fn persist(&self) {
        let _ = bookx_audiobooks::listen::save_state(
            self.store.as_deref().map(|s| (s, self.book_id)),
            &self.data,
            &self.source,
            &self.state,
        );
    }

    fn save_state(&mut self, wall: DateTime<Utc>) {
        if self.moved || self.is_playing() {
            self.state.position_ms = self.position_ms();
        }
        self.state.updated = wall.timestamp();
        self.persist();
    }

    fn progress(&self, finished: bool) -> Progress {
        Progress::of(&self.book, self.position_ms(), finished)
    }

    fn end_session(&mut self, wall: DateTime<Utc>) {
        if let Some(s) = self.session.take() {
            let frac = self.book.progress(self.position_ms());
            let session = s.finish(wall, frac, 0, 0, 0);
            let _ = self.stats.record(session);
            let _ = self.stats.save(&self.stats_path);
        }
    }

    /// Called often (a few times a second) from the UI's timer: reacts to the player's events,
    /// the sleep timer, and saves the position now and then. `now` is a monotonic clock for the
    /// sleep timer, `wall` the time for statistics.
    pub fn tick(&mut self, now: Instant, wall: DateTime<Utc>) {
        let st = self.player.status();
        let playing = st.state == PlayState::Playing;
        for e in self.player.poll_events() {
            match e {
                Event::Ended => {
                    self.state.finished = true;
                    self.end_session(wall);
                    self.state.position_ms = 0;
                    self.state.updated = wall.timestamp();
                    self.persist();
                    let mut p = self.progress(true);
                    p.position_ms = self.book.total_ms;
                    (self.on_progress)(p);
                    self.stats
                        .mark_finished(&self.book_id.to_string(), wall.date_naive());
                    let _ = self.stats.save(&self.stats_path);
                    self.last_playing = false;
                    return;
                }
                Event::PausedAt(_) => {
                    if matches!(self.sleep, SleepTimer::EndOfChapter) {
                        self.sleep = SleepTimer::Off;
                        self.slept = true;
                    }
                    self.armed = None;
                }
                Event::Error(_) => {}
            }
        }
        // sleep timer
        if playing && self.sleep.expired(now) {
            self.player.pause();
            self.sleep = SleepTimer::Off;
            self.slept = true;
        }
        if self.sleep.stops_at_chapter_end() && playing {
            let end = self
                .book
                .chapter_at(st.position_ms)
                .map(|c| c.end_ms)
                .unwrap_or(self.book.total_ms);
            if self.armed != Some(end) {
                self.player.pause_at(Some(end));
                self.armed = Some(end);
            }
        }
        // statistics follow what is audible
        match (self.last_playing, playing) {
            (false, true) => {
                self.session = Some(ActiveSession::begin(
                    &self.book_id.to_string(),
                    wall,
                    self.book.progress(st.position_ms),
                ));
            }
            (true, false) => {
                self.end_session(wall);
                self.save_state(wall);
                let p = self.progress(false);
                (self.on_progress)(p);
            }
            _ => {}
        }
        self.last_playing = playing;
        if playing && self.last_persist.elapsed().as_secs() >= PERSIST_EVERY_SECS {
            self.last_persist = Instant::now();
            self.save_state(wall);
            let p = self.progress(false);
            (self.on_progress)(p);
        }
    }

    /// Stops, and saves everything.
    pub fn close(&mut self, wall: DateTime<Utc>) {
        self.player.pause();
        // let the engine publish the paused position
        for _ in 0..50 {
            if self.player.status().state != PlayState::Playing {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        self.end_session(wall);
        self.save_state(wall);
        if self.moved {
            let finished = self.state.finished && self.position_ms() + 1000 >= self.book.total_ms;
            let p = self.progress(finished);
            (self.on_progress)(p);
        }
    }
}

/// The listening statistics as the statistics window shows them, `None` before the first session.
pub fn listening_summary(data: &Path, now: DateTime<Utc>) -> Option<crate::reading_stats::Summary> {
    let store = StatsStore::load(&listening_stats_path(data)).ok()?;
    if store.sessions().is_empty() && store.finished().is_empty() {
        return None;
    }
    Some(crate::reading_stats::summarize(&store, now, &chrono::Local))
}

/// The text of the progress line under a card or in the details: "42 % · 3 h 12 min left".
pub fn progress_text(book: &AudioBook, pos_ms: u64, speed: f32) -> String {
    use crate::i18n::trf;
    let pct = (book.progress(pos_ms) * 100.0).round() as u32;
    let (h, m) = bookx_audio::model::hours_minutes(book.time_left_ms(pos_ms, speed));
    if h > 0 {
        trf("{} % · {} h {} min left", &[&pct, &h, &m])
    } else {
        trf("{} % · {} min left", &[&pct, &m])
    }
}

/// `3 h 12 min` for the length of a book.
pub fn length_text(total_ms: u64) -> String {
    use crate::i18n::trf;
    let (h, m) = bookx_audio::model::hours_minutes(total_ms);
    if h > 0 {
        trf("{} h {} min", &[&h, &m])
    } else {
        trf("{} min", &[&m])
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use bookx_audio::player::{MemorySink, NullSink};
    use bookx_audio::testgen::*;
    use bookx_audiobooks::{load_book_at, state_file};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Duration;

    #[test]
    fn audiobooks_are_played_and_books_are_read() {
        assert_eq!(primary_action_label(true, 0.0), "Play");
        assert_eq!(primary_action_label(false, 0.0), "Read");
        assert_eq!(primary_action_label(true, 1.0), "Play");
        assert_eq!(primary_action_label(false, 0.98), "Read");
        // a started book continues, whichever kind it is
        assert_eq!(primary_action_label(true, 0.4), "Continue");
        assert_eq!(primary_action_label(false, 0.4), "Continue");
        assert_eq!(open_action_label(true), "Play");
        assert_eq!(open_action_label(false), "Read");
        assert_eq!(from_start_label(true), "Play from Start");
        assert_eq!(from_start_label(false), "Open from Start");
    }

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookx-audiobook-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn folder(secs: &[u64]) -> PathBuf {
        let d = tmp().join("My Audio Tale");
        std::fs::create_dir_all(&d).unwrap();
        for (i, s) in secs.iter().enumerate() {
            std::fs::write(
                d.join(format!("{:02} - Part {}.wav", i + 1, i + 1)),
                wav_silence(8000, s * 1000),
            )
            .unwrap();
        }
        d
    }

    fn wait(mut f: impl FnMut() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(20), "timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn listening(
        src: &Path,
        data: &Path,
        sink: Box<dyn AudioSink>,
    ) -> (Listening, Rc<RefCell<Vec<Progress>>>) {
        listening_with(src, data, sink, None)
    }

    fn listening_with(
        src: &Path,
        data: &Path,
        sink: Box<dyn AudioSink>,
        store: Option<Arc<dyn ListenStore>>,
    ) -> (Listening, Rc<RefCell<Vec<Progress>>>) {
        let (b, root) = load_book_at(src, data).unwrap();
        let seen = Rc::new(RefCell::new(Vec::new()));
        let s2 = seen.clone();
        let l = Listening::open(
            Loaded {
                book: b,
                root,
                source: src.to_path_buf(),
            },
            7,
            data,
            sink,
            Box::new(move |p| s2.borrow_mut().push(p)),
            None,
            store,
        );
        (l, seen)
    }

    #[test]
    fn position_speed_and_bookmarks_survive_a_restart() {
        let data = tmp();
        let src = folder(&[10, 10]);
        let (mut l, seen) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        l.seek(12_345);
        l.set_speed(1.5);
        let bm = l.add_bookmark("the good part", Utc::now()).unwrap();
        l.close(Utc::now());
        let last = *seen.borrow().last().unwrap();
        assert_eq!(last.position_ms, 12_345);
        assert_eq!(last.chapter, 1);
        assert!((last.frac - 0.2345).abs() < 1e-3);
        assert!(!last.finished);
        drop(l);
        let (l2, _) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        assert_eq!(l2.state.speed, 1.5);
        assert_eq!(
            l2.position_ms(),
            10_345,
            "resumes two seconds before where it stopped"
        );
        assert_eq!(l2.state.bookmarks.len(), 1);
        assert_eq!(l2.state.bookmarks[0].id, bm);
        assert_eq!(l2.state.bookmarks[0].note, "the good part");
    }

    #[test]
    fn the_place_goes_to_the_file_and_the_store_and_the_store_alone_resumes_it() {
        let store: Arc<dyn ListenStore> =
            Arc::new(bookx_store::SqliteStore::open_in_memory().unwrap());
        let data = tmp();
        let src = folder(&[10, 10]);
        let (mut l, _) = listening_with(
            &src,
            &data,
            Box::new(NullSink { speedup: 0.0 }),
            Some(store.clone()),
        );
        l.seek(12_345);
        l.set_speed(1.5);
        let bm = l.add_bookmark("kept", Utc::now()).unwrap();
        l.close(Utc::now());
        drop(l);
        // the file an older Bookx reads and the table say the same
        let file = State::load(&state_file(&data, &src));
        let row = store.state("", 7).unwrap();
        assert_eq!((row.position_ms, row.speed), (file.position_ms, file.speed));
        assert_eq!(file.position_ms, 12_345);
        assert_eq!(store.bookmarks("", 7)[0].id, bm);
        assert_eq!(file.bookmarks[0].id, bm);
        // without the file the store still resumes
        std::fs::remove_file(state_file(&data, &src)).unwrap();
        let (l2, _) = listening_with(
            &src,
            &data,
            Box::new(NullSink { speedup: 0.0 }),
            Some(store),
        );
        assert_eq!(l2.state.bookmarks.len(), 1);
        assert_eq!(l2.state.speed, 1.5);
        assert_eq!(l2.position_ms(), 10_345);
    }

    #[test]
    fn opening_and_closing_again_keeps_the_saved_place() {
        let data = tmp();
        let src = folder(&[10, 10]);
        let (mut l, _) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        l.seek(15_000);
        l.close(Utc::now());
        drop(l);
        // reopened (two seconds before) and closed at once: the place is still 15 s, not 13 s
        let (mut l2, seen) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        assert_eq!(l2.position_ms(), 13_000);
        l2.close(Utc::now());
        assert!(
            seen.borrow().is_empty(),
            "the catalogue was not told of a move that did not happen"
        );
        drop(l2);
        let (l3, _) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        assert_eq!(l3.state.position_ms, 15_000);
    }

    #[test]
    fn the_catalogue_position_is_used_when_there_is_no_state() {
        let data = tmp();
        let src = folder(&[10, 10]);
        let (b, root) = load_book_at(&src, &data).unwrap();
        let l = Listening::open(
            Loaded {
                book: b,
                root,
                source: src,
            },
            1,
            &data,
            Box::new(NullSink { speedup: 0.0 }),
            Box::new(|_| {}),
            Some(ReadPos {
                spine: 1,
                frac: 0.5,
            }),
            None,
        );
        assert_eq!(l.position_ms(), 13_000);
    }

    #[test]
    fn the_sleep_timer_pauses_after_the_time() {
        let data = tmp();
        let src = folder(&[30, 30]);
        let (mut l, _) = listening(
            &src,
            &data,
            Box::new(MemorySink::with_delay(Duration::from_millis(8))),
        );
        let t0 = Instant::now();
        l.set_sleep(Sleep::Minutes(10), t0);
        l.player.play();
        wait(|| l.is_playing());
        l.tick(t0 + Duration::from_secs(60), Utc::now());
        assert!(l.is_playing(), "10 minutes have not passed");
        l.tick(t0 + Duration::from_secs(601), Utc::now());
        wait(|| !l.is_playing());
        assert!(l.take_slept());
        assert!(!l.take_slept());
        assert_eq!(l.sleep, SleepTimer::Off);
        l.close(Utc::now());
    }

    #[test]
    fn end_of_chapter_stops_exactly_there() {
        let data = tmp();
        let src = folder(&[4, 4]);
        let (mut l, _) = listening(
            &src,
            &data,
            Box::new(MemorySink::with_delay(Duration::from_millis(20))),
        );
        l.seek(1000);
        l.set_sleep(Sleep::EndOfChapter, Instant::now());
        l.player.play();
        let t = Instant::now();
        while !l.take_slept() {
            l.tick(Instant::now(), Utc::now());
            assert!(t.elapsed() < Duration::from_secs(20), "never stopped");
            std::thread::sleep(Duration::from_millis(5));
        }
        wait(|| !l.is_playing());
        assert_eq!(l.position_ms(), 4000);
        assert_eq!(l.sleep, SleepTimer::Off);
        l.close(Utc::now());
    }

    #[test]
    fn listening_time_goes_into_the_statistics_and_finishing_is_recorded() {
        let data = tmp();
        let src = folder(&[7]);
        let (mut l, seen) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        let w0 = Utc::now();
        l.player.play();
        // the null sink is instant: the book ends at once
        let t = Instant::now();
        loop {
            l.tick(
                Instant::now(),
                w0 + chrono::Duration::seconds(t.elapsed().as_millis() as i64),
            );
            if seen.borrow().last().is_some_and(|p| p.finished) {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(5));
        }
        let p = *seen.borrow().last().unwrap();
        assert_eq!((p.fraction, p.finished), (1.0, true));
        assert!(l.state.finished);
        let store = StatsStore::load(&listening_stats_path(&data)).unwrap();
        assert_eq!(store.finished().len(), 1);
        // a session of 30 s is recorded when playing is paused later: own data folder (the run above may
        // have recorded a session of its own) and a book that cannot end before the pause on a slow machine
        let data = tmp();
        let src = folder(&[120]);
        let (mut l2, _) = listening(
            &src,
            &data,
            Box::new(MemorySink::with_delay(Duration::from_millis(5))),
        );
        l2.player.play();
        let w1 = w0 + chrono::Duration::hours(1);
        wait(|| l2.is_playing());
        l2.tick(Instant::now(), w1);
        l2.player.pause();
        wait(|| !l2.is_playing());
        l2.tick(Instant::now(), w1 + chrono::Duration::seconds(30));
        let store = StatsStore::load(&listening_stats_path(&data)).unwrap();
        assert_eq!(store.sessions().len(), 1);
        assert_eq!(store.sessions()[0].duration_secs(), 30);
        l2.close(Utc::now());
    }

    #[test]
    fn chapter_buttons_and_bookmark_jumps() {
        let data = tmp();
        let src = folder(&[10, 10, 10]);
        let (mut l, _) = listening(&src, &data, Box::new(NullSink { speedup: 0.0 }));
        l.goto_chapter(2);
        assert_eq!(l.position_ms(), 20_000);
        l.previous_chapter();
        assert_eq!(
            l.position_ms(),
            10_000,
            "within the first seconds: the chapter before"
        );
        l.seek(15_000);
        l.previous_chapter();
        assert_eq!(l.position_ms(), 10_000, "later in a chapter: its start");
        l.next_chapter();
        assert_eq!(l.position_ms(), 20_000);
        l.next_chapter();
        assert_eq!(l.position_ms(), 20_000, "no chapter after the last");
        l.skip(SKIP_FORWARD_MS);
        assert_eq!(l.position_ms(), 30_000);
        l.skip(SKIP_BACK_MS);
        assert_eq!(l.position_ms(), 15_000);
        l.seek(5000);
        let id = l.add_bookmark("x", Utc::now()).unwrap();
        l.seek(0);
        assert!(l.go_to_bookmark(&id));
        assert_eq!(l.position_ms(), 5000);
        assert!(!l.go_to_bookmark("nope"));
        assert!(l.remove_bookmark(&id, Utc::now()));
        l.close(Utc::now());
    }

    #[test]
    fn progress_texts() {
        let (b, _) = load_book_at(&folder(&[3600, 3600]), &tmp()).unwrap();
        assert_eq!(progress_text(&b, 3_600_000, 1.0), "50 % · 1 h 0 min left");
        assert_eq!(progress_text(&b, 3_600_000, 2.0), "50 % · 30 min left");
        assert_eq!(length_text(b.total_ms), "2 h 0 min");
        assert_eq!(length_text(90_000), "2 min");
    }
}

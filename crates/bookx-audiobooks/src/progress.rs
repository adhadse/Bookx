//! What the catalogue shows after the listener moved.

use bookx_audio::model::AudioBook;
use bookx_core::library::ReadPos;

/// What the catalogue should show after the listener moved.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Progress {
    pub position_ms: u64,
    pub chapter: usize,
    pub frac: f64,
    pub fraction: f64,
    pub finished: bool,
}

impl Progress {
    pub fn read_pos(&self) -> ReadPos {
        ReadPos {
            spine: self.chapter,
            frac: self.frac,
        }
    }
}

impl Progress {
    /// The progress of `book` at `position_ms`; a finished book is at 100 %.
    pub fn of(book: &AudioBook, position_ms: u64, finished: bool) -> Progress {
        let (chapter, frac) = book.to_readpos(position_ms);
        Progress {
            position_ms,
            chapter,
            frac,
            fraction: if finished {
                1.0
            } else {
                book.progress(position_ms)
            },
            finished,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_audio::model::{AudioBook, Chapter, Part};

    fn book() -> AudioBook {
        AudioBook {
            total_ms: 20_000,
            parts: vec![Part {
                path: "a.wav".into(),
                title: "a".into(),
                duration_ms: 20_000,
                format: bookx_audio::Format::Wav,
            }],
            chapters: vec![
                Chapter {
                    title: "One".into(),
                    start_ms: 0,
                    end_ms: 10_000,
                    part: 0,
                },
                Chapter {
                    title: "Two".into(),
                    start_ms: 10_000,
                    end_ms: 20_000,
                    part: 0,
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn progress_follows_the_position_and_a_finished_book_is_whole() {
        let b = book();
        let p = Progress::of(&b, 12_000, false);
        assert_eq!((p.position_ms, p.chapter, p.finished), (12_000, 1, false));
        assert!((p.frac - 0.2).abs() < 1e-9);
        assert!((p.fraction - 0.6).abs() < 1e-9);
        assert_eq!(p.read_pos().spine, 1);
        let f = Progress::of(&b, 12_000, true);
        assert_eq!(f.fraction, 1.0);
        assert!(f.finished);
    }
}

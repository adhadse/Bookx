//! The link between an audiobook and an e-book of the same title: where the reader of the text
//! is in the audio and the other way round.

use std::path::Path;

use anyhow::{Context, Result};
use bookx_audio::model::AudioBook;
use bookx_core::contracts::ListenStore;
use bookx_core::library::{Library, ReadPos};
use chrono::Utc;

use crate::import::load;
use crate::listen::{load_state, save_state};

/// The chapters of an e-book for [`bookx_audio::link`]: one per spine item, titled from the table
/// of contents (the first entry that points into the item) and weighted by the size of its text.
pub fn text_chapters(book: &bookx_core::book::OpenBook) -> Vec<bookx_audio::link::TextChapter> {
    let weights = book.spine_weights();
    let mut titles = vec![String::new(); weights.len()];
    fn walk(
        book: &bookx_core::book::OpenBook,
        entries: &[bookx_core::toc::TocEntry],
        titles: &mut [String],
    ) {
        for e in entries {
            if let Some((i, _)) = book.locate(&e.href) {
                if let Some(t) = titles.get_mut(i) {
                    if t.is_empty() {
                        *t = e.title.clone();
                    }
                }
            }
            walk(book, &e.children, titles);
        }
    }
    walk(book, &book.toc(), &mut titles);
    weights
        .into_iter()
        .zip(titles)
        .map(|(weight, title)| bookx_audio::link::TextChapter { title, weight })
        .collect()
}

/// Where the listener should start when the reader of `book` is at `pos`.
pub fn ebook_to_audio_ms(
    book: &bookx_core::book::OpenBook,
    pos: ReadPos,
    audio: &AudioBook,
) -> u64 {
    bookx_audio::link::text_to_audio(&text_chapters(book), pos.spine, pos.frac, audio)
}

/// Where in `book` the listener at `ms` is.
pub fn audio_to_ebook(book: &bookx_core::book::OpenBook, audio: &AudioBook, ms: u64) -> ReadPos {
    let (spine, frac) = bookx_audio::link::audio_to_text(audio, ms, &text_chapters(book));
    ReadPos { spine, frac }
}

/// "Continue in audiobook": moves the saved listening position of the e-book `id` to where the
/// reader is and returns it (milliseconds). The player then opens there.
pub fn continue_in_audiobook(
    lib: &Library,
    id: u64,
    data: &Path,
    store: Option<&dyn ListenStore>,
) -> Result<u64> {
    let b = lib.get(id).context("no such book")?;
    let pos = b.position.context("this book has not been opened yet")?;
    let loaded = load(&lib.root, b, data)?;
    let ebook = lib.open_book(id)?;
    let ms = ebook_to_audio_ms(&ebook, pos, &loaded.book);
    let keyed = store.map(|s| (s, id));
    let mut st = load_state(keyed, data, &loaded.source);
    st.position_ms = ms;
    st.updated = Utc::now().timestamp();
    save_state(keyed, data, &loaded.source, &st)?;
    Ok(ms)
}

/// "Continue reading": moves the reading place of the e-book `id` to where the listener is.
pub fn continue_reading(
    lib: &mut Library,
    id: u64,
    data: &Path,
    store: Option<&dyn ListenStore>,
) -> Result<ReadPos> {
    let (pos, share) = {
        let b = lib.get(id).context("no such book")?;
        let loaded = load(&lib.root, b, data)?;
        let st = load_state(store.map(|s| (s, id)), data, &loaded.source);
        let ebook = lib.open_book(id)?;
        let pos = audio_to_ebook(&ebook, &loaded.book, st.position_ms);
        let weights = ebook.spine_weights();
        let total: f64 = weights.iter().sum();
        let before: f64 = weights.iter().take(pos.spine).sum();
        let here = weights.get(pos.spine).copied().unwrap_or(0.0) * pos.frac;
        (
            pos,
            if total > 0.0 {
                (before + here) / total
            } else {
                0.0
            },
        )
    };
    lib.set_progress(id, pos, share);
    Ok(pos)
}

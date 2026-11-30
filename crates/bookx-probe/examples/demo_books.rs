//! Writes demo books for trying Deep Check by hand: `cargo run -p bookx-probe --example demo_books -- OUT_DIR`.
//!
//! * `good.epub`: opens everywhere.
//! * `bad-font-hang.epub`: its font makes KOReader's renderer spin forever.
//! * `bad-font-slow.epub`: the same font construction, cheap enough to finish after a while.
//! * `bad-font-in-66-chapters.epub`: the bad font among 66 chapters, like the book in the story.

use std::path::PathBuf;

use bookx_probe::testgen::bomb_font_book;

fn main() -> std::io::Result<()> {
    let dir = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&dir)?;
    for (name, bytes) in [
        ("good.epub", bomb_font_book(1, 1, 1)),
        ("bad-font-hang.epub", bomb_font_book(8, 9, 1)),
        ("bad-font-slow.epub", bomb_font_book(5, 9, 1)),
        ("bad-font-in-66-chapters.epub", bomb_font_book(8, 9, 66)),
    ] {
        std::fs::write(dir.join(name), bytes)?;
    }
    Ok(())
}

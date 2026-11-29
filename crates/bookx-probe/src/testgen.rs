//! Generated books for tests, demos and manual checks: an EPUB whose only font makes FreeType (and so KOReader's
//! crengine) spin on the first glyph it draws. See `docs/deep-check-design.md` §4 for what was reproduced.

use bookx_editing::testepub::{self, clean_epub3, to_bytes};
use bookx_editing::testfont::tiny_otf_subr_bomb;

const CSS: &str = "@font-face { font-family: \"Tiny Test\"; src: url(fonts/f.ttf); }\nbody { font-family: \"Tiny Test\", serif; }\n";

/// A book whose font calls a chain of subroutines `fan^depth` times per glyph (`fan = 8, depth = 9` never
/// finishes, `fan = 1` is harmless), plus `chapters` extra chapters of text that uses the glyphs the font draws.
pub fn bomb_font_book(fan: usize, depth: usize, chapters: usize) -> Vec<u8> {
    let mut f = clean_epub3();
    testepub::set(&mut f, "OEBPS/style.css", CSS.as_bytes().to_vec());
    testepub::set(&mut f, "OEBPS/fonts/f.ttf", tiny_otf_subr_bomb(fan, depth));
    // the font is an OTF: say so in the file name and the manifest
    let mut f: Vec<_> = f
        .into_iter()
        .map(|(n, d)| {
            if n == "OEBPS/fonts/f.ttf" {
                ("OEBPS/fonts/f.otf".to_string(), d)
            } else {
                (n, d)
            }
        })
        .collect();
    testepub::rep(
        &mut f,
        testepub::OPF,
        "fonts/f.ttf\" media-type=\"font/ttf\"",
        "fonts/f.otf\" media-type=\"font/otf\"",
    );
    testepub::rep(&mut f, "OEBPS/style.css", "fonts/f.ttf", "fonts/f.otf");
    for i in 1..=chapters {
        let name = format!("x{i}.xhtml");
        let body = format!("<p>{}</p>", "ABCD ABCD ".repeat(40));
        testepub::add_item(
            &mut f,
            &format!("x{i}"),
            &name,
            "application/xhtml+xml",
            "",
            Some(
                testepub::xhtml3(
                    "<title>t</title><link rel=\"stylesheet\" href=\"style.css\"/>",
                    &body,
                )
                .as_bytes(),
            ),
        );
        testepub::rep(
            &mut f,
            testepub::OPF,
            "</spine>",
            &format!("<itemref idref=\"x{i}\"/></spine>"),
        );
    }
    to_bytes(&f)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_core::archive::Archive;

    #[test]
    fn the_generated_books_are_valid_epubs_with_the_bomb_font() {
        let a = Archive::from_bytes(bomb_font_book(8, 9, 3)).unwrap();
        assert!(a.contains("OEBPS/fonts/f.otf") && !a.contains("OEBPS/fonts/f.ttf"));
        assert_eq!(&a.get("OEBPS/fonts/f.otf").unwrap()[..4], b"OTTO");
        assert!(
            a.get_string("OEBPS/style.css")
                .unwrap()
                .contains("fonts/f.otf")
        );
        assert!(
            a.get_string("OEBPS/content.opf")
                .unwrap()
                .contains("x3.xhtml")
        );
        assert!(
            bookx_core::check::check_book(&a)
                .iter()
                .all(|i| i.severity != bookx_core::check::Severity::Error)
        );
        // the harmless variant differs only in the font
        let b = Archive::from_bytes(bomb_font_book(1, 1, 3)).unwrap();
        assert_ne!(a.get("OEBPS/fonts/f.otf"), b.get("OEBPS/fonts/f.otf"));
    }
}

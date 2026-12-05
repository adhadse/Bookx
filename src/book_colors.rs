//! Which text colour of the book's own CSS the reader paints, without GTK.
//!
//! The rule, in one place (the wiki page "Reading" describes it for users):
//!
//! * **Original colours** (Preferences → Colors): every colour of the book is used, on the page
//!   colour of the book (or a light page). A link keeps the reader's link colour unless the book
//!   colours it on purpose.
//! * **Theme colours** (the default): the page and the body text keep the theme's colours; the book's
//!   *accent* colours (a coloured note reference, page number, word or heading: a colour an element
//!   sets itself, see `Style::accent`) are used when they stay readable on the page, that is
//!   with a contrast of at least 4.5:1 (WCAG AA for small text); a run without a letter or digit (a bar,
//!   a bullet, a dagger: decoration) needs 2:1. A colour that fails the test is dropped and the
//!   theme's text colour is used.
//! * **Custom colours**: the user picked the colours, the book's are ignored.
//!
//! `@media (prefers-color-scheme: dark)` follows the page that is shown: a page darker than the
//! middle (the dark themes, a dark custom page, a dark page of the book) is "dark", every other
//! one (light, sepia) is "light". The book is read once for each scheme (`Style::color_dark`).

use crate::core::doc::{Rgb8, Style};

/// Where the text colours come from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorSource {
    /// The reader's colours only (Custom colours).
    #[default]
    Reader,
    /// The reader's colours, plus the readable accent colours of the book (Theme colours).
    Accents,
    /// The book's colours (Original colours).
    Book,
}

/// What the painter needs to decide: the source and the page the text is painted on.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorCtx {
    pub source: ColorSource,
    /// Page colour, 0 to 1 per channel.
    pub page: (f64, f64, f64),
}

/// Least contrast ratio of an accent colour of text against the page.
pub const MIN_CONTRAST: f64 = 4.5;
/// The same for a run that has no letter or digit: decoration, not something to read.
pub const MIN_CONTRAST_MARK: f64 = 2.0;

impl ColorCtx {
    /// The reader's colours only, on a light page.
    #[cfg(test)]
    pub fn reader() -> Self {
        ColorCtx {
            source: ColorSource::Reader,
            page: (1.0, 1.0, 1.0),
        }
    }

    fn page8(&self) -> [u8; 3] {
        let q = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [q(self.page.0), q(self.page.1), q(self.page.2)]
    }

    /// The page is dark: it is darker than the point where black text gets as much contrast as white.
    pub fn dark(&self) -> bool {
        crate::cover_color::luminance(self.page8()) < 0.179
    }

    /// The colour of a run of text, or `None` for the reader's own colour (the theme's text colour,
    /// or the link colour for a link).
    pub fn text_color(&self, style: &Style, text: &str, is_link: bool) -> Option<Rgb8> {
        if self.source == ColorSource::Reader {
            return None;
        }
        let book = if self.dark() {
            style.color_dark.or(style.color)
        } else {
            style.color
        }?;
        match self.source {
            ColorSource::Reader => None,
            // a link is the link colour unless the book colours it itself
            ColorSource::Book => (!is_link || style.accent).then_some(book),
            ColorSource::Accents => {
                let least = if text.chars().any(char::is_alphanumeric) {
                    MIN_CONTRAST
                } else {
                    MIN_CONTRAST_MARK
                };
                let readable =
                    crate::cover_color::contrast([book.0, book.1, book.2], self.page8()) >= least;
                (style.accent && readable).then_some(book)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn st(color: Option<Rgb8>, dark: Option<Rgb8>, accent: bool) -> Style {
        Style {
            color,
            color_dark: dark,
            accent,
            ..Style::default()
        }
    }

    const WHITE: (f64, f64, f64) = (1.0, 1.0, 1.0);
    const BLACK: (f64, f64, f64) = (0.07, 0.07, 0.07);
    const SEPIA: (f64, f64, f64) = (0.96, 0.93, 0.85);
    const NAVY: Rgb8 = (0x1f, 0x32, 0x63);
    const LIGHT_BLUE: Rgb8 = (0x9d, 0xb2, 0xe6);

    fn ctx(source: ColorSource, page: (f64, f64, f64)) -> ColorCtx {
        ColorCtx { source, page }
    }

    #[test]
    fn the_scheme_follows_the_page_not_the_theme_name() {
        assert!(!ctx(ColorSource::Book, WHITE).dark());
        assert!(!ctx(ColorSource::Book, SEPIA).dark());
        assert!(ctx(ColorSource::Book, BLACK).dark());
        assert!(ctx(ColorSource::Book, (0.0, 0.0, 0.0)).dark());
        assert!(!ctx(ColorSource::Book, (0.5, 0.5, 0.5)).dark());
    }

    #[test]
    fn custom_colours_ignore_the_book() {
        let c = ctx(ColorSource::Reader, WHITE);
        assert_eq!(c.text_color(&st(Some(NAVY), None, true), "x", false), None);
        assert_eq!(
            ColorCtx::reader().text_color(&st(Some(NAVY), None, true), "x", true),
            None
        );
    }

    #[test]
    fn original_colours_use_every_colour_and_the_dark_value_on_a_dark_page() {
        let s = st(Some(NAVY), Some(LIGHT_BLUE), false);
        assert_eq!(
            ctx(ColorSource::Book, WHITE).text_color(&s, "x", false),
            Some(NAVY)
        );
        assert_eq!(
            ctx(ColorSource::Book, BLACK).text_color(&s, "x", false),
            Some(LIGHT_BLUE)
        );
        // no dark value: the plain one
        let s = st(Some(NAVY), None, false);
        assert_eq!(
            ctx(ColorSource::Book, BLACK).text_color(&s, "x", false),
            Some(NAVY)
        );
        assert_eq!(
            ctx(ColorSource::Book, WHITE).text_color(&st(None, None, false), "x", false),
            None
        );
    }

    #[test]
    fn a_link_keeps_its_colour_unless_the_book_colours_it() {
        let c = ctx(ColorSource::Book, WHITE);
        assert_eq!(
            c.text_color(&st(Some((0x33, 0x33, 0x33)), None, false), "x", true),
            None
        );
        assert_eq!(
            c.text_color(&st(Some(NAVY), None, true), "x", true),
            Some(NAVY)
        );
    }

    #[test]
    fn accents_need_to_be_set_by_the_element_and_readable() {
        let c = ctx(ColorSource::Accents, WHITE);
        // the page text colour of the book (no accent) never replaces the theme's
        assert_eq!(
            c.text_color(&st(Some((0x33, 0x33, 0x33)), None, false), "x", false),
            None
        );
        assert_eq!(
            c.text_color(&st(Some(NAVY), None, true), "x", false),
            Some(NAVY)
        );
        assert_eq!(
            c.text_color(&st(Some(NAVY), None, true), "x", true),
            Some(NAVY)
        );
        // light yellow on white: dropped
        assert_eq!(
            c.text_color(&st(Some((0xff, 0xee, 0x88)), None, true), "x", false),
            None
        );
        // navy on a dark page: dropped, its dark value kept
        let d = ctx(ColorSource::Accents, BLACK);
        assert_eq!(d.text_color(&st(Some(NAVY), None, true), "x", false), None);
        assert_eq!(
            d.text_color(&st(Some(NAVY), Some(LIGHT_BLUE), true), "x", false),
            Some(LIGHT_BLUE)
        );
        // the borderline: exactly 4.5 passes, a bit less does not
        let grey = |v: u8| st(Some((v, v, v)), None, true);
        assert!(
            c.text_color(&grey(0x76), "x", false).is_some(),
            "#767676 is 4.54:1"
        );
        assert!(
            c.text_color(&grey(0x7a), "x", false).is_none(),
            "#7a7a7a is 4.3:1"
        );
    }

    #[test]
    fn a_bar_or_bullet_needs_less_contrast_than_text() {
        let gold = st(Some((0xc9, 0xa4, 0x4a)), None, true);
        let c = ctx(ColorSource::Accents, WHITE);
        assert_eq!(c.text_color(&gold, "|", false), Some((0xc9, 0xa4, 0x4a)));
        assert_eq!(
            c.text_color(&gold, " \u{2020} ", false),
            Some((0xc9, 0xa4, 0x4a))
        );
        assert_eq!(
            c.text_color(&gold, "12", false),
            None,
            "a number is text: 2.4:1 is too little"
        );
        let pale = st(Some((0xee, 0xee, 0xee)), None, true);
        assert_eq!(
            c.text_color(&pale, "|", false),
            None,
            "invisible is invisible"
        );
        let sepia = ctx(ColorSource::Accents, SEPIA);
        assert!(sepia.text_color(&gold, "|", false).is_some());
    }
}

//! Short floated text in the margin (print page numbers), without GTK.
//!
//! A book that marks the pages of its print edition has `span.pnum { float: right }` in the
//! middle of a paragraph. A browser puts the number at the edge of the line and lets the words
//! flow around it. The reader keeps the paragraph's flow as it is and draws the number in the
//! margin beside the line it stands in: only *short* floated inline text (a number, a few
//! letters) is treated this way, a long floated text stays inline; the number does not push the
//! text of the line aside, and `clear` is not needed because two numbers on one line are drawn
//! one above the other by the line they belong to.

use crate::core::doc::FloatSide;

/// Longest floated text (in characters, without spaces around it) that is drawn in the margin.
pub const MAX_CHARS: usize = 16;

/// Whether floated text of this kind goes to the margin: it floats, it is short and not empty,
/// and the lines run sideways (a vertical page has no right margin beside a line).
pub fn is_marginal(float: FloatSide, text: &str, vertical: bool) -> bool {
    if float == FloatSide::None || vertical {
        return false;
    }
    let n = text.trim().chars().count();
    (1..=MAX_CHARS).contains(&n)
}

/// Where the left edge of marginal text of width `w` goes, for a column that starts at `col_x`
/// and is `col_w` wide on a page `view_w` wide. It sits `gap` beyond the column edge; when the
/// margin is too narrow it moves back in as far as needed to stay on the page, and never
/// further than `w` back into the column.
pub fn margin_x(side: FloatSide, col_x: f64, col_w: f64, view_w: f64, w: f64, gap: f64) -> f64 {
    match side {
        FloatSide::Left => (col_x - gap - w).max(2.0),
        _ => {
            let x = col_x + col_w + gap;
            let room = (view_w - 2.0 - w).max(col_x + col_w - w);
            x.min(room)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_short_floated_inline_text_is_marginal() {
        assert!(is_marginal(FloatSide::Right, "12", false));
        assert!(is_marginal(FloatSide::Left, " iv ", false));
        assert!(is_marginal(FloatSide::Right, "Seite 12", false));
        assert!(is_marginal(FloatSide::Right, &"x".repeat(MAX_CHARS), false));
        assert!(!is_marginal(
            FloatSide::Right,
            &"x".repeat(MAX_CHARS + 1),
            false
        ));
        assert!(!is_marginal(FloatSide::Right, "  ", false));
        assert!(!is_marginal(FloatSide::None, "12", false));
        assert!(
            !is_marginal(FloatSide::Right, "12", true),
            "not on a vertical page"
        );
    }

    #[test]
    fn the_number_sits_beside_the_column_and_stays_on_the_page() {
        // plenty of room: just beyond the column
        assert_eq!(
            margin_x(FloatSide::Right, 48.0, 600.0, 800.0, 20.0, 8.0),
            656.0
        );
        // a narrow margin: pulled back so that it ends 2px from the edge
        assert_eq!(
            margin_x(FloatSide::Right, 48.0, 600.0, 666.0, 20.0, 8.0),
            644.0
        );
        // no margin at all: it overlaps the end of the line by its own width at most
        assert_eq!(
            margin_x(FloatSide::Right, 0.0, 600.0, 600.0, 20.0, 8.0),
            580.0
        );
        // left floats go to the left margin
        assert_eq!(
            margin_x(FloatSide::Left, 100.0, 600.0, 800.0, 20.0, 8.0),
            72.0
        );
        assert_eq!(
            margin_x(FloatSide::Left, 10.0, 600.0, 800.0, 20.0, 8.0),
            2.0
        );
    }
}

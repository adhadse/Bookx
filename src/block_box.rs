//! Where a block that the book gives a width and `margin: auto` goes in its column, without GTK.

use crate::core::doc::BoxWidth;

/// Narrowest a block gets (the same floor the column text has).
const MIN_WIDTH: f64 = 60.0;

/// `(x, width)` of a block in a column `col_w` wide whose ordinary left edge is `indent`, with `em`
/// pixels to an em. Without a width the block keeps the column from `indent`. Both margins auto
/// centre the box in the space that is left, only the left one auto pushes it to the right edge.
pub fn place(
    width: Option<BoxWidth>,
    auto_left: bool,
    auto_right: bool,
    indent: f64,
    col_w: f64,
    em: f64,
) -> (f64, f64) {
    let avail = (col_w - indent).max(MIN_WIDTH);
    let Some(bw) = width else {
        return (indent, avail);
    };
    let w = match bw {
        BoxWidth::Em(e) => f64::from(e) * em,
        BoxWidth::Percent(p) => f64::from(p) / 100.0 * avail,
    };
    let w = if w.is_finite() {
        w.clamp(MIN_WIDTH.min(avail), avail)
    } else {
        avail
    };
    let spare = avail - w;
    let x = match (auto_left, auto_right) {
        (true, true) => indent + spare / 2.0,
        (true, false) => indent + spare,
        _ => indent,
    };
    (x, w)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_width_keeps_the_column() {
        assert_eq!(place(None, true, true, 20.0, 500.0, 16.0), (20.0, 480.0));
    }

    #[test]
    fn auto_margins_centre_or_push_right() {
        let em = BoxWidth::Em(12.5); // 200 px
        assert_eq!(
            place(Some(em), true, true, 0.0, 500.0, 16.0),
            (150.0, 200.0)
        );
        assert_eq!(
            place(Some(em), true, false, 0.0, 500.0, 16.0),
            (300.0, 200.0)
        );
        assert_eq!(place(Some(em), false, true, 0.0, 500.0, 16.0), (0.0, 200.0));
        assert_eq!(
            place(Some(em), false, false, 0.0, 500.0, 16.0),
            (0.0, 200.0)
        );
        // inside an indented block the space is what is left of the column
        assert_eq!(
            place(Some(em), true, true, 40.0, 500.0, 16.0),
            (40.0 + 130.0, 200.0)
        );
    }

    #[test]
    fn percent_and_the_limits() {
        assert_eq!(
            place(Some(BoxWidth::Percent(50.0)), true, true, 0.0, 400.0, 16.0),
            (100.0, 200.0)
        );
        // wider than the column: the column; tiny: the floor
        assert_eq!(
            place(Some(BoxWidth::Em(100.0)), true, true, 0.0, 400.0, 16.0),
            (0.0, 400.0)
        );
        assert_eq!(
            place(Some(BoxWidth::Em(1.0)), true, true, 0.0, 400.0, 16.0),
            (170.0, 60.0)
        );
        assert_eq!(
            place(Some(BoxWidth::Em(f32::NAN)), true, true, 0.0, 400.0, 16.0),
            (0.0, 400.0)
        );
        // a column narrower than the floor
        assert_eq!(
            place(Some(BoxWidth::Em(1.0)), true, true, 0.0, 40.0, 16.0),
            (0.0, 60.0)
        );
    }
}

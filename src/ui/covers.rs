//! Cover thumbnails and placeholder colours.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use relm4::gtk::{self, gdk, gdk_pixbuf::Pixbuf, prelude::*};

thread_local! {
    static CACHE: RefCell<HashMap<(PathBuf, i32), Option<gdk::Texture>>> = RefCell::new(HashMap::new());
}

pub fn thumbnail(path: &Path, width: i32) -> Option<gdk::Texture> {
    CACHE.with(|c| {
        let key = (path.to_path_buf(), width);
        if let Some(t) = c.borrow().get(&key) {
            return t.clone();
        }
        #[allow(deprecated)]
        let tex = Pixbuf::from_file_at_scale(path, width * 2, width * 3, true)
            .ok()
            .map(|p| gdk::Texture::for_pixbuf(&p));
        if c.borrow().len() > 2000 {
            c.borrow_mut().clear();
        }
        c.borrow_mut().insert(key, tex.clone());
        tex
    })
}

pub fn forget(path: &Path) {
    CACHE.with(|c| c.borrow_mut().retain(|(p, _), _| p != path));
}

pub fn clear() {
    CACHE.with(|c| c.borrow_mut().clear());
}

/// What a generated cover (a book without a picture) shows: the colour class, the title, the authors
/// (left out when there are none) and whether it gets the headphones glyph. Pure, so every place that
/// paints a missing cover stays in step.
#[derive(Debug, PartialEq, Eq)]
pub struct PlaceholderSpec {
    pub class: String,
    pub title: String,
    pub authors: String,
    pub headphones: bool,
}

pub fn placeholder_spec(title: &str, authors: &str, audio: bool) -> PlaceholderSpec {
    let authors = authors.trim();
    PlaceholderSpec {
        class: placeholder_class(title),
        title: title.trim().to_string(),
        authors: // the catalogue says "Unknown" for a book without authors
        if authors == "Unknown" {
            String::new()
        } else {
            authors.to_string()
        },
        headphones: audio,
    }
}

/// The generated cover as a widget: the title and the author in words across the card on the gradient
/// of the grid, a headphones glyph for an audiobook. `size` is the slot (`None`: it fills the slot).
pub fn placeholder_card(
    title: &str,
    authors: &str,
    audio: bool,
    size: Option<(i32, i32)>,
) -> gtk::Box {
    let spec = placeholder_spec(title, authors, audio);
    let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
    card.add_css_class("book-cover");
    card.add_css_class("placeholder-cover");
    card.add_css_class(&spec.class);
    card.set_overflow(gtk::Overflow::Hidden);
    card.set_accessible_role(gtk::AccessibleRole::Presentation);
    if let Some((w, h)) = size {
        card.set_size_request(w, h);
    }
    if spec.headphones {
        let g = gtk::Image::from_icon_name("audio-headphones-symbolic");
        g.set_pixel_size(32);
        g.set_valign(gtk::Align::End);
        g.set_vexpand(true);
        g.add_css_class("cover-title");
        card.append(&g);
    }
    let words = |text: &str, class: &str, valign: gtk::Align| {
        let l = gtk::Label::new(Some(text));
        l.set_wrap(true);
        l.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        l.set_justify(gtk::Justification::Center);
        l.set_ellipsize(gtk::pango::EllipsizeMode::End);
        l.set_lines(4);
        l.set_valign(valign);
        l.set_margin_start(10);
        l.set_margin_end(10);
        l.set_max_width_chars(14);
        l.add_css_class(class);
        l
    };
    let t = words(
        &spec.title,
        "cover-title",
        if spec.headphones {
            gtk::Align::Start
        } else {
            gtk::Align::Center
        },
    );
    t.set_vexpand(true);
    card.append(&t);
    if !spec.authors.is_empty() {
        let a = words(&spec.authors, "cover-author", gtk::Align::Start);
        a.set_lines(2);
        a.set_margin_bottom(10);
        card.append(&a);
    }
    card
}

/// CSS class (`cover-0` … `cover-7`) for a stable placeholder colour.
pub fn placeholder_class(title: &str) -> String {
    let h = title
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    format!("cover-{}", h % 8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_cover_shows_title_and_author_and_the_headphones_of_an_audiobook() {
        let s = placeholder_spec("  LibriVox Weekly Poetry ", "Various", true);
        assert_eq!(s.title, "LibriVox Weekly Poetry");
        assert_eq!(s.authors, "Various");
        assert!(s.headphones);
        assert_eq!(s.class, placeholder_class("  LibriVox Weekly Poetry "));
        let b = placeholder_spec("A Book", "Unknown", false);
        assert_eq!(b.authors, "");
        assert!(!b.headphones);
        // the same title always gets the same colour as in the grid
        assert_eq!(
            placeholder_spec("X", "", false).class,
            placeholder_spec("X", "Y", true).class
        );
    }
}

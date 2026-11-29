//! What "needs attention" counts in Library Health, computed in one place: the badge of the
//! sidebar row, its tooltip, the badges of the Library Health window's section list and the
//! *Attention* group of its Health page all read the same [`Attention`], so they cannot disagree.
//!
//! Trash and Backups have no count: a full trash is not a to-do, and the backup model keeps no
//! "overdue" state to count. No GTK in here, so it is unit tested.

use std::path::Path;

use crate::core::library::Book;
use crate::i18n::{N_, ntr, tr};
use crate::{duplicates, needs_attention, works};

/// The kinds of thing that need a look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Attention {
    /// Books with a weak point (no author, a file-name title, no cover, no language).
    pub weak: usize,
    /// Books whose identifiers could be tidied.
    pub identifiers: usize,
    /// Groups of books that look like copies of each other.
    pub duplicates: usize,
    /// Works that exist as several books and could be merged as formats.
    pub editions: usize,
}

/// One line of the Attention group: the section it leads to and what it says.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    /// The id of the Library Health section ([`crate::ui::health::TABS`]).
    pub tab: &'static str,
    pub text: String,
}

impl Attention {
    /// The counts for these books; `duplicate_groups` is how many duplicate groups the user has
    /// not dismissed (finding them is the slow part, so the caller passes the number).
    pub fn of(books: &[Book], duplicate_groups: usize) -> Attention {
        Attention {
            weak: needs_attention::items(books).len(),
            identifiers: needs_attention::identifier_suggestions(books).len(),
            duplicates: duplicate_groups,
            editions: works::group(books)
                .iter()
                .filter(|w| w.editions.len() > 1)
                .count(),
        }
    }

    /// [`Attention::of`] with the duplicate groups found in the library at `root`.
    pub fn compute(books: &[Book], root: &Path) -> Attention {
        let groups = duplicates::Apart::load(root)
            .hide(duplicates::find(books))
            .len();
        Attention::of(books, groups)
    }

    /// The number on the sidebar badge.
    pub fn total(&self) -> usize {
        self.weak + self.identifiers + self.duplicates + self.editions
    }

    /// The number on the badge of a section of the Library Health window (0: no badge).
    pub fn for_tab(&self, tab: &str) -> usize {
        match tab {
            "attention" => self.weak + self.identifiers,
            "duplicates" => self.duplicates,
            "editions" => self.editions,
            "health" => self.total(),
            _ => 0,
        }
    }

    /// The rows of the Attention group, one per kind that has something; empty when nothing needs
    /// attention.
    pub fn lines(&self) -> Vec<Line> {
        let mut v = Vec::new();
        if self.weak > 0 {
            v.push(Line {
                tab: "attention",
                text: ntr(
                    "{} book has weak metadata",
                    "{} books have weak metadata",
                    self.weak,
                ),
            });
        }
        if self.identifiers > 0 {
            v.push(Line {
                tab: "attention",
                text: ntr(
                    "{} book has identifiers to tidy",
                    "{} books have identifiers to tidy",
                    self.identifiers,
                ),
            });
        }
        if self.duplicates > 0 {
            v.push(Line {
                tab: "duplicates",
                text: ntr(
                    "{} group of duplicates",
                    "{} groups of duplicates",
                    self.duplicates,
                ),
            });
        }
        if self.editions > 0 {
            v.push(Line {
                tab: "editions",
                text: ntr(
                    "{} group of editions to review",
                    "{} groups of editions to review",
                    self.editions,
                ),
            });
        }
        v
    }

    /// The tooltip of the sidebar badge: "3 items need attention: weak metadata, duplicates".
    pub fn tooltip(&self) -> String {
        let kinds: Vec<String> = [
            (self.weak, N_("weak metadata")),
            (self.identifiers, N_("identifiers to tidy")),
            (self.duplicates, N_("duplicates")),
            (self.editions, N_("editions to review")),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(_, k)| tr(k))
        .collect();
        if kinds.is_empty() {
            return tr("Nothing needs attention");
        }
        format!(
            "{}: {}",
            ntr(
                "{} item needs attention",
                "{} items need attention",
                self.total()
            ),
            kinds.join(", ")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(id: u64, title: &str, author: &str, cover: bool, lang: &str) -> Book {
        let mut b: Book = serde_json::from_str(
            r#"{"id":1,"file":"a.epub","meta":{"title":"T","title_sort":"T","authors":["A"],"author_sort":"A","publisher":"","language":"","description":"","tags":[],"series":"","series_index":0.0,"identifiers":[],"published":"","rights":"","rating":0},"added":"2026-01-01T00:00:00Z","modified":"2026-01-01T00:00:00Z","size":1}"#,
        )
        .unwrap();
        b.id = id;
        b.file = format!("{id}.epub");
        b.meta.title = title.into();
        if !author.is_empty() {
            b.meta.authors = vec![author.into()];
        }
        b.meta.language = lang.into();
        b.cover = cover.then(|| "c.jpg".to_string());
        b
    }

    #[test]
    fn a_healthy_library_needs_nothing() {
        let a = Attention::of(&[book(1, "Dune", "Frank Herbert", true, "en")], 0);
        assert_eq!(a, Attention::default());
        assert_eq!(a.total(), 0);
        assert!(a.lines().is_empty());
        assert_eq!(a.tooltip(), "Nothing needs attention");
    }

    #[test]
    fn weak_books_are_counted_and_named() {
        let a = Attention::of(
            &[
                book(1, "Dune", "Frank Herbert", true, "en"),
                book(2, "Poems", "A. Poet", false, ""),
            ],
            0,
        );
        assert_eq!(a.weak, 1);
        assert_eq!(a.total(), 1);
        assert_eq!(a.tooltip(), "1 item needs attention: weak metadata");
        assert_eq!(
            a.lines(),
            vec![Line {
                tab: "attention",
                text: "1 book has weak metadata".into()
            }]
        );
    }

    #[test]
    fn every_surface_reads_the_same_total() {
        let a = Attention {
            weak: 2,
            identifiers: 1,
            duplicates: 3,
            editions: 4,
        };
        assert_eq!(a.total(), 10);
        // the section badges together are the total, so the dialog never disagrees with the sidebar
        let tabs: usize = ["attention", "duplicates", "editions"]
            .iter()
            .map(|t| a.for_tab(t))
            .sum();
        assert_eq!(tabs, a.total());
        assert_eq!(a.for_tab("health"), a.total());
        assert_eq!(a.for_tab("backups"), 0);
        assert_eq!(a.for_tab("history"), 0);
        let lines: Vec<_> = a.lines().into_iter().map(|l| l.tab).collect();
        assert_eq!(lines, ["attention", "attention", "duplicates", "editions"]);
        assert_eq!(
            a.tooltip(),
            "10 items need attention: weak metadata, identifiers to tidy, duplicates, editions to review"
        );
    }

    #[test]
    fn duplicates_and_editions_come_from_the_books() {
        let books = [
            book(1, "Dune", "Frank Herbert", true, "en"),
            book(2, "Dune", "Frank Herbert", true, "en"),
        ];
        let a = Attention::of(&books, 1);
        assert_eq!(a.duplicates, 1);
        assert_eq!(a.editions, 1);
        assert_eq!(a.lines()[0].text, "1 group of duplicates");
        assert_eq!(a.lines()[1].text, "1 group of editions to review");
    }
}

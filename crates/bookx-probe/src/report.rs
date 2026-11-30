//! The result of a deep check in a form a person (and the UI, and `--json`) can use.

use bookx_core::archive::Archive;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::mutation::{self, Category, Part, RefKind, Reference};
use crate::outcome::Outcome;

/// A piece inside one file (a CSS rule, a top-level element of a chapter).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Piece {
    pub file: String,
    pub kind: PieceKind,
    pub line: u32,
    /// The first characters of the piece, one line.
    pub snippet: String,
    /// SHA-256 of the exact text; the fix only applies when the text is still the same.
    pub sha256: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PieceKind {
    CssRule,
    Element,
}

/// What a part has to do with the failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Removing it fixes the book (the cheapest such part), or several together are needed.
    #[default]
    Primary,
    /// Removing it would also fix the book but costs more of it (a stylesheet that loads the bad font).
    Alternative,
    /// Has to be present for the failure to show, but removing it alone does not help.
    Context,
}

/// One thing that makes the book fail.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Culprit {
    #[serde(default)]
    pub role: Role,
    pub part: Part,
    /// Where the rest of the book mentions it.
    pub references: Vec<Reference>,
    /// When bisection went inside the file: the pieces that matter.
    pub inside: Vec<Piece>,
}

/// A typed change that repairs the book.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum FixAction {
    /// Delete the file and every reference to it.
    RemoveItem { path: String },
    /// Delete a font and the `@font-face` rule that loads it.
    RemoveFontFace {
        font: String,
        css_file: String,
        line: u32,
        family: String,
    },
    /// Delete a chapter from the reading order (and the contents).
    DropSpineItem { path: String },
    /// Delete one CSS rule.
    RemoveCssRule {
        file: String,
        line: u32,
        sha256: String,
    },
    /// Delete one element of a chapter.
    RemoveElement {
        file: String,
        line: u32,
        sha256: String,
    },
}

impl FixAction {
    pub fn describe(&self) -> String {
        match self {
            FixAction::RemoveItem { path } => format!("remove {path}"),
            FixAction::RemoveFontFace {
                font,
                css_file,
                line,
                ..
            } => format!("remove the @font-face rule ({css_file} line {line}) and the font {font}"),
            FixAction::DropSpineItem { path } => format!("remove the chapter {path} from the book"),
            FixAction::RemoveCssRule { file, line, .. } => {
                format!("remove the CSS rule at {file} line {line}")
            }
            FixAction::RemoveElement { file, line, .. } => {
                format!("remove the element at {file} line {line}")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// The book opened fine.
    Fine,
    /// It fails and the reason was found.
    Problem,
    /// It fails but the search stopped before (budget, cancel) or could not isolate it.
    Inconclusive,
    /// The engine could not run.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Report {
    pub book_sha256: String,
    pub engine_id: String,
    pub engine_version: String,
    pub engine_label: String,
    pub verdict: Verdict,
    /// What the unmodified book did.
    pub outcome: Outcome,
    pub culprits: Vec<Culprit>,
    pub fixes: Vec<FixAction>,
    /// The failure did not reproduce every time.
    pub flaky: bool,
    /// The search finished (not cut short).
    pub complete: bool,
    pub probes: usize,
    pub elapsed_ms: u64,
    /// What the repaired book did, when it was tested.
    pub fix_outcome: Option<Outcome>,
    /// Remarks for the reader (limits of the isolation, budget notes).
    pub notes: Vec<String>,
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// Typed fixes for a culprit (what a person would do).
pub fn fixes_for(archive: &Archive, c: &Culprit) -> Vec<FixAction> {
    if !c.inside.is_empty() {
        return c
            .inside
            .iter()
            .map(|p| match p.kind {
                PieceKind::CssRule => FixAction::RemoveCssRule {
                    file: p.file.clone(),
                    line: p.line,
                    sha256: p.sha256.clone(),
                },
                PieceKind::Element => FixAction::RemoveElement {
                    file: p.file.clone(),
                    line: p.line,
                    sha256: p.sha256.clone(),
                },
            })
            .collect();
    }
    let _ = archive;
    match c.part.category {
        Category::Font => {
            if let Some(r) = c.references.iter().find(|r| r.kind == RefKind::FontFace) {
                vec![FixAction::RemoveFontFace {
                    font: c.part.path.clone(),
                    css_file: r.file.clone(),
                    line: r.line,
                    family: r.detail.clone(),
                }]
            } else {
                vec![FixAction::RemoveItem {
                    path: c.part.path.clone(),
                }]
            }
        }
        Category::Chapter => vec![FixAction::DropSpineItem {
            path: c.part.path.clone(),
        }],
        _ => vec![FixAction::RemoveItem {
            path: c.part.path.clone(),
        }],
    }
}

/// Applies typed fixes to a copy of the book.
pub fn apply_fixes(archive: &Archive, fixes: &[FixAction]) -> anyhow::Result<Archive> {
    let mut remove: Vec<String> = Vec::new();
    let mut out = archive.clone();
    for f in fixes {
        match f {
            FixAction::RemoveItem { path } | FixAction::DropSpineItem { path } => {
                remove.push(path.clone())
            }
            FixAction::RemoveFontFace { font, .. } => remove.push(font.clone()),
            FixAction::RemoveCssRule { file, sha256, .. } => {
                let text = out.get_string(file).unwrap_or_default();
                if let Some(r) = crate::textparts::split_css(&text)
                    .into_iter()
                    .find(|r| &sha256_hex(text[r.clone()].as_bytes()) == sha256)
                {
                    out.set_string(file, &crate::textparts::without_ranges(&text, &[r]));
                }
            }
            FixAction::RemoveElement { file, sha256, .. } => {
                let text = out.get_string(file).unwrap_or_default();
                if let Some(r) = crate::textparts::body_children(&text)
                    .into_iter()
                    .find(|r| &sha256_hex(text[r.clone()].as_bytes()) == sha256)
                {
                    out.set_string(file, &crate::textparts::without_ranges(&text, &[r]));
                }
            }
        }
    }
    remove.sort();
    remove.dedup();
    if !remove.is_empty() {
        out = mutation::remove(&out, &remove)?;
    }
    Ok(out)
}

fn failure_phrase(o: &Outcome, engine: &str) -> String {
    match o {
        Outcome::Timeout { ms } => format!("Hangs {engine} (no answer after {} s).", ms / 1000),
        Outcome::Crash {
            signal: Some(s), ..
        } => format!("Crashes {engine} (signal {s})."),
        Outcome::Crash {
            code: Some(c),
            detail,
            ..
        } => format!(
            "Makes {engine} fail (exit code {c}{}).",
            if detail.is_empty() {
                String::new()
            } else {
                format!(": {detail}")
            }
        ),
        Outcome::Crash { .. } => format!("Crashes {engine}."),
        Outcome::Slow { ms, baseline_ms } => format!(
            "Opens very slowly in {engine}: {:.1} s where about {:.1} s is normal.",
            *ms as f64 / 1000.0,
            *baseline_ms as f64 / 1000.0
        ),
        Outcome::Ok { pages, ms } => format!(
            "Opens fine in {engine}: {pages} pages in {:.1} s.",
            *ms as f64 / 1000.0
        ),
        Outcome::Unavailable { reason } => format!("Could not check with {engine}: {reason}"),
    }
}

fn where_used(c: &Culprit) -> String {
    let mut refs: Vec<String> = c
        .references
        .iter()
        .filter(|r| r.kind != RefKind::Package)
        .take(3)
        .map(|r| format!("{} line {}", r.file, r.line))
        .collect();
    if refs.is_empty() {
        return String::new();
    }
    let more = c
        .references
        .iter()
        .filter(|r| r.kind != RefKind::Package)
        .count()
        .saturating_sub(refs.len());
    if more > 0 {
        refs.push(format!("and {more} more"));
    }
    format!(", referenced from {}", refs.join(", "))
}

/// The plain-language text of a report (what the dialog and the CLI show).
pub fn render_text(r: &Report) -> String {
    let mut s = String::new();
    s.push_str(&failure_phrase(&r.outcome, &r.engine_label));
    s.push('\n');
    match r.verdict {
        Verdict::Fine | Verdict::Unavailable => {}
        Verdict::Problem | Verdict::Inconclusive => {
            for c in r.culprits.iter().filter(|c| c.role == Role::Primary) {
                if c.inside.is_empty() {
                    s.push_str(&format!(
                        "Removing the {} {} fixes it{}.\n",
                        c.part.category.label(),
                        c.part.path,
                        where_used(c)
                    ));
                } else {
                    for p in &c.inside {
                        let what = match p.kind {
                            PieceKind::CssRule => "the CSS rule",
                            PieceKind::Element => "the element",
                        };
                        s.push_str(&format!(
                            "Removing {what} at {} line {} fixes it: {}\n",
                            p.file, p.line, p.snippet
                        ));
                    }
                }
            }
            let alt: Vec<&str> = r
                .culprits
                .iter()
                .filter(|c| c.role == Role::Alternative)
                .map(|c| c.part.path.as_str())
                .collect();
            if !alt.is_empty() {
                s.push_str(&format!(
                    "Removing {} would also fix it, but takes more of the book with it.\n",
                    alt.join(", ")
                ));
            }
            let ctx: Vec<&str> = r
                .culprits
                .iter()
                .filter(|c| c.role == Role::Context)
                .map(|c| c.part.path.as_str())
                .collect();
            if !ctx.is_empty() {
                s.push_str(&format!(
                    "It only shows together with {}.\n",
                    ctx.join(", ")
                ));
            }
            if r.verdict == Verdict::Inconclusive && !r.complete {
                s.push_str("The search stopped before the cause was pinned down; the result above is the best so far.\n");
            }
            if r.flaky {
                s.push_str("The problem did not appear every time (flaky), so treat the result with care.\n");
            }
            if !r.fixes.is_empty() {
                s.push_str("Fix: ");
                s.push_str(
                    &r.fixes
                        .iter()
                        .map(FixAction::describe)
                        .collect::<Vec<_>>()
                        .join("; "),
                );
                s.push_str(".\n");
            }
            match &r.fix_outcome {
                Some(o) if o.is_ok() => s.push_str(&format!(
                    "The repaired book was tested again and opens fine ({}).\n",
                    match o {
                        Outcome::Ok { pages, ms } =>
                            format!("{pages} pages, {:.1} s", *ms as f64 / 1000.0),
                        _ => String::new(),
                    }
                )),
                Some(o) => s.push_str(&format!(
                    "The repaired book was tested again but still fails: {}\n",
                    failure_phrase(o, &r.engine_label)
                )),
                None => {}
            }
        }
    }
    for n in &r.notes {
        s.push_str(&format!("Note: {n}\n"));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn font_culprit() -> Culprit {
        Culprit {
            part: Part {
                path: "OEBPS/fonts/RMDEVA.OTF".into(),
                id: "f".into(),
                media_type: "font/otf".into(),
                category: Category::Font,
                size: 10,
            },
            references: vec![
                Reference {
                    file: "OEBPS/page_styles.css".into(),
                    line: 5,
                    kind: RefKind::FontFace,
                    detail: "RMDEVA".into(),
                },
                Reference {
                    file: "OEBPS/content.opf".into(),
                    line: 9,
                    kind: RefKind::Package,
                    detail: String::new(),
                },
            ],
            inside: vec![],
            role: Role::Primary,
        }
    }

    fn report(c: Culprit) -> Report {
        let archive = Archive::default();
        let fixes = fixes_for(&archive, &c);
        Report {
            book_sha256: "x".into(),
            engine_id: "koreader".into(),
            engine_version: "v2026.07.1".into(),
            engine_label: "KOReader 2026.07.1 (crengine)".into(),
            verdict: Verdict::Problem,
            outcome: Outcome::Timeout { ms: 12000 },
            culprits: vec![c],
            fixes,
            flaky: false,
            complete: true,
            probes: 9,
            elapsed_ms: 1,
            fix_outcome: Some(Outcome::Ok {
                pages: 120,
                ms: 400,
            }),
            notes: vec![],
        }
    }

    #[test]
    fn the_owners_example_reads_well() {
        let t = render_text(&report(font_culprit()));
        assert!(
            t.starts_with("Hangs KOReader 2026.07.1 (crengine) (no answer after 12 s)."),
            "{t}"
        );
        assert!(
            t.contains("Removing the font OEBPS/fonts/RMDEVA.OTF fixes it, referenced from OEBPS/page_styles.css line 5."),
            "{t}"
        );
        assert!(t.contains("Fix: remove the @font-face rule (OEBPS/page_styles.css line 5) and the font OEBPS/fonts/RMDEVA.OTF."), "{t}");
        assert!(
            t.contains("tested again and opens fine (120 pages, 0.4 s)"),
            "{t}"
        );
    }

    #[test]
    fn crash_slow_and_flaky_phrases() {
        let mut r = report(font_culprit());
        r.outcome = Outcome::Crash {
            signal: Some(11),
            code: None,
            detail: String::new(),
        };
        r.flaky = true;
        r.fix_outcome = Some(Outcome::Timeout { ms: 1000 });
        let t = render_text(&r);
        assert!(t.contains("Crashes KOReader 2026.07.1 (crengine) (signal 11)."));
        assert!(t.contains("flaky"));
        assert!(t.contains("still fails"));
        r.outcome = Outcome::Slow {
            ms: 9000,
            baseline_ms: 300,
        };
        assert!(render_text(&r).contains("9.0 s where about 0.3 s is normal"));
    }

    #[test]
    fn json_round_trip() {
        let r = report(font_culprit());
        let j = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Report>(&j).unwrap(), r);
        assert!(j.contains("\"action\":\"remove_font_face\""));
    }

    #[test]
    fn fixes_match_the_kind_of_part() {
        let a = Archive::default();
        let mut c = font_culprit();
        assert!(matches!(
            fixes_for(&a, &c)[0],
            FixAction::RemoveFontFace { line: 5, .. }
        ));
        c.references.clear();
        assert!(matches!(fixes_for(&a, &c)[0], FixAction::RemoveItem { .. }));
        c.part.category = Category::Chapter;
        assert!(matches!(
            fixes_for(&a, &c)[0],
            FixAction::DropSpineItem { .. }
        ));
    }

    #[test]
    fn apply_fixes_edits_pieces_by_content() {
        use bookx_editing::testepub::{clean_epub3, to_archive};
        let a = to_archive(&clean_epub3());
        let css = a.get_string("OEBPS/style.css").unwrap();
        let rule = crate::textparts::split_css(&css)
            .into_iter()
            .find(|r| css[r.clone()].starts_with("body"))
            .unwrap();
        let fix = FixAction::RemoveCssRule {
            file: "OEBPS/style.css".into(),
            line: 3,
            sha256: sha256_hex(css[rule].as_bytes()),
        };
        let out = apply_fixes(&a, std::slice::from_ref(&fix)).unwrap();
        assert!(
            !out.get_string("OEBPS/style.css")
                .unwrap()
                .contains("body {")
        );
        assert!(
            out.get_string("OEBPS/style.css")
                .unwrap()
                .contains("@font-face")
        );
        // a changed file no longer matches the fingerprint: nothing is removed
        let mut changed = a.clone();
        changed.set_string("OEBPS/style.css", "body { margin: 1px; }");
        let out = apply_fixes(&changed, &[fix]).unwrap();
        assert!(out.get_string("OEBPS/style.css").unwrap().contains("body"));
        let out = apply_fixes(
            &a,
            &[FixAction::DropSpineItem {
                path: "OEBPS/ch2.xhtml".into(),
            }],
        )
        .unwrap();
        assert!(!out.contains("OEBPS/ch2.xhtml"));
    }

    #[test]
    fn pieces_roles_and_every_outcome_phrase() {
        let mut c = font_culprit();
        c.part.category = Category::Stylesheet;
        c.inside = vec![
            Piece {
                file: "a.css".into(),
                kind: PieceKind::CssRule,
                line: 7,
                snippet: ".x { y }".into(),
                sha256: "s".into(),
            },
            Piece {
                file: "c.xhtml".into(),
                kind: PieceKind::Element,
                line: 41,
                snippet: "<table>".into(),
                sha256: "t".into(),
            },
        ];
        let mut alt = font_culprit();
        alt.role = Role::Alternative;
        let mut ctx = font_culprit();
        ctx.part.path = "OEBPS/c3.xhtml".into();
        ctx.role = Role::Context;
        let mut r = report(c);
        r.culprits.push(alt);
        r.culprits.push(ctx);
        r.verdict = Verdict::Inconclusive;
        r.complete = false;
        r.notes.push("budget".into());
        r.fix_outcome = None;
        let t = render_text(&r);
        assert!(
            t.contains("the CSS rule at a.css line 7 fixes it: .x { y }"),
            "{t}"
        );
        assert!(t.contains("the element at c.xhtml line 41"), "{t}");
        assert!(t.contains("would also fix it"), "{t}");
        assert!(t.contains("only shows together with OEBPS/c3.xhtml"), "{t}");
        assert!(
            t.contains("search stopped") && t.contains("Note: budget"),
            "{t}"
        );
        assert!(t.contains("remove the CSS rule at a.css line 7"), "{t}");
        for (o, want) in [
            (
                Outcome::Crash {
                    signal: None,
                    code: Some(4),
                    detail: "boom".into(),
                },
                "exit code 4: boom",
            ),
            (
                Outcome::Crash {
                    signal: None,
                    code: Some(4),
                    detail: String::new(),
                },
                "exit code 4)",
            ),
            (
                Outcome::Crash {
                    signal: None,
                    code: None,
                    detail: String::new(),
                },
                "Crashes",
            ),
            (Outcome::Ok { pages: 3, ms: 100 }, "Opens fine"),
            (
                Outcome::Unavailable {
                    reason: "no net".into(),
                },
                "Could not check",
            ),
        ] {
            r.outcome = o;
            assert!(render_text(&r).contains(want), "{want}");
        }
        for f in [
            FixAction::RemoveItem { path: "p".into() },
            FixAction::DropSpineItem { path: "p".into() },
            FixAction::RemoveElement {
                file: "f".into(),
                line: 1,
                sha256: "x".into(),
            },
        ] {
            assert!(!f.describe().is_empty());
        }
        let a = Archive::default();
        let fixes = fixes_for(&a, &r.culprits[0]);
        assert!(
            matches!(fixes[0], FixAction::RemoveCssRule { .. })
                && matches!(fixes[1], FixAction::RemoveElement { .. })
        );
    }
}

//! Cheap rules learned from findings: when bisection pins a culprit, its fingerprint is stored so the ordinary
//! `check` can warn about the same font or CSS rule instantly, without running the engine.
//!
//! A signature is deliberately narrow: a font is matched by the SHA-256 of its bytes (and described by its
//! sfnt type and table list for people), a CSS rule by its whitespace-normalised text. A signature belongs to
//! an engine and records the version it was seen on; a newer engine may have fixed it, so a hit is a *warning*,
//! never an error. The store is a trait (SQLite `probe_signature` table in a later phase).

use std::path::PathBuf;
use std::sync::Mutex;

use anyhow::{Context, Result};
use bookx_core::archive::Archive;
use bookx_core::util::extension;
use serde::{Deserialize, Serialize};

use crate::mutation::Category;
use crate::report::{PieceKind, Report, sha256_hex};
use crate::textparts::{line_of, split_css};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Pattern {
    Font {
        sha256: String,
        /// "OTTO" (CFF), "true"/"\0\1\0\0" (TrueType), "ttcf", "wOFF" …
        sfnt: String,
        tables: Vec<String>,
        size: u64,
    },
    Css {
        /// The rule with whitespace collapsed.
        normalized: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signature {
    pub engine_id: String,
    pub engine_version: String,
    /// "hang", "crash" or "slow".
    pub effect: String,
    pub pattern: Pattern,
}

impl Signature {
    /// Two signatures are the same finding when engine and pattern agree.
    pub fn same_as(&self, o: &Signature) -> bool {
        self.engine_id == o.engine_id && self.pattern == o.pattern
    }

    pub fn describe(&self) -> String {
        match &self.pattern {
            Pattern::Font {
                sfnt, tables, size, ..
            } => {
                let kind = sfnt_name(sfnt);
                let article = if kind.starts_with(['O', 'U', 'A', 'E', 'I']) {
                    "an"
                } else {
                    "a"
                };
                format!(
                    "{article} {kind} font of {size} bytes with {} tables",
                    tables.len()
                )
            }
            Pattern::Css { normalized } => {
                format!(
                    "the CSS rule `{}`",
                    normalized.chars().take(60).collect::<String>()
                )
            }
        }
    }
}

fn sfnt_name(tag: &str) -> &'static str {
    match tag {
        "OTTO" => "OpenType (CFF)",
        "ttcf" => "TrueType collection",
        "wOFF" | "wOF2" => "web",
        _ => "TrueType",
    }
}

/// `(sfnt tag, table tags)` of a font file; `None` when it does not look like one.
pub fn sfnt_summary(data: &[u8]) -> Option<(String, Vec<String>)> {
    if data.len() < 12 {
        return None;
    }
    let tag = &data[0..4];
    let name = match tag {
        b"OTTO" => "OTTO".to_string(),
        b"ttcf" => "ttcf".to_string(),
        b"wOFF" => "wOFF".to_string(),
        b"wOF2" => "wOF2".to_string(),
        b"true" => "true".to_string(),
        [0, 1, 0, 0] => "0100".to_string(),
        _ => return None,
    };
    let mut tables = Vec::new();
    if matches!(name.as_str(), "OTTO" | "true" | "0100" | "wOFF") {
        let n = u16::from_be_bytes([data[4], data[5]]) as usize;
        for i in 0..n.min(64) {
            let at = 12 + i * if name == "wOFF" { 20 } else { 16 };
            if let Some(t) = data.get(at..at + 4) {
                tables.push(String::from_utf8_lossy(t).trim().to_string());
            }
        }
        tables.sort();
    }
    Some((name, tables))
}

pub fn normalise_css(rule: &str) -> String {
    rule.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The signatures a finished report teaches.
pub fn signatures_from_report(archive: &Archive, report: &Report) -> Vec<Signature> {
    let effect = report.outcome.kind();
    if !report.outcome.is_failure() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for c in report
        .culprits
        .iter()
        .filter(|c| c.role == crate::report::Role::Primary)
    {
        let mk = |pattern| Signature {
            engine_id: report.engine_id.clone(),
            engine_version: report.engine_version.clone(),
            effect: effect.to_string(),
            pattern,
        };
        if c.part.category == Category::Font
            && let Some(data) = archive.get(&c.part.path)
        {
            let (sfnt, tables) = sfnt_summary(data).unwrap_or_default();
            out.push(mk(Pattern::Font {
                sha256: sha256_hex(data),
                sfnt,
                tables,
                size: data.len() as u64,
            }));
        }
        for p in &c.inside {
            if p.kind == PieceKind::CssRule
                && let Some(text) = archive.get_string(&p.file)
                && let Some(r) = split_css(&text)
                    .into_iter()
                    .find(|r| sha256_hex(text[r.clone()].as_bytes()) == p.sha256)
            {
                out.push(mk(Pattern::Css {
                    normalized: normalise_css(&text[r]),
                }));
            }
        }
    }
    out
}

/// Something in a book that matches a stored signature.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub signature: Signature,
    pub file: String,
    pub line: Option<u32>,
}

/// Instant check of a book against signatures. Cost: one SHA-256 per font file and a CSS split per stylesheet.
pub fn match_signatures(archive: &Archive, sigs: &[Signature]) -> Vec<Hit> {
    let mut hits = Vec::new();
    let fonts: Vec<&Signature> = sigs
        .iter()
        .filter(|s| matches!(s.pattern, Pattern::Font { .. }))
        .collect();
    let css: Vec<&Signature> = sigs
        .iter()
        .filter(|s| matches!(s.pattern, Pattern::Css { .. }))
        .collect();
    for name in archive.names() {
        let ext = extension(name);
        if !fonts.is_empty() && matches!(ext.as_str(), "ttf" | "otf" | "ttc" | "woff" | "woff2") {
            let data = archive.get(name).unwrap_or_default();
            let sha = sha256_hex(data);
            for s in &fonts {
                if let Pattern::Font { sha256, .. } = &s.pattern
                    && *sha256 == sha
                {
                    hits.push(Hit {
                        signature: (*s).clone(),
                        file: name.clone(),
                        line: None,
                    });
                }
            }
        }
        if !css.is_empty()
            && ext == "css"
            && let Some(text) = archive.get_string(name)
        {
            for r in split_css(&text) {
                let n = normalise_css(&text[r.clone()]);
                for s in &css {
                    if let Pattern::Css { normalized } = &s.pattern
                        && *normalized == n
                    {
                        hits.push(Hit {
                            signature: (*s).clone(),
                            file: name.clone(),
                            line: Some(line_of(&text, r.start)),
                        });
                    }
                }
            }
        }
    }
    hits
}

pub trait SignatureStore: Send + Sync {
    fn list(&self) -> Vec<Signature>;
    /// Adds the signature unless the same finding is stored already; returns whether it was new.
    fn add(&self, sig: Signature) -> Result<bool>;
}

#[derive(Debug, Default)]
pub struct MemorySignatures(Mutex<Vec<Signature>>);

impl MemorySignatures {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SignatureStore for MemorySignatures {
    fn list(&self) -> Vec<Signature> {
        self.0.lock().expect("store").clone()
    }

    fn add(&self, sig: Signature) -> Result<bool> {
        let mut g = self.0.lock().expect("store");
        if g.iter().any(|s| s.same_as(&sig)) {
            return Ok(false);
        }
        g.push(sig);
        Ok(true)
    }
}

/// One JSON file, written atomically; at most 10 000 signatures.
#[derive(Debug)]
pub struct JsonFileSignatures {
    path: PathBuf,
    lock: Mutex<()>,
}

impl JsonFileSignatures {
    const MAX: usize = 10_000;

    pub fn new(path: PathBuf) -> Self {
        JsonFileSignatures {
            path,
            lock: Mutex::new(()),
        }
    }

    fn load(&self) -> Vec<Signature> {
        match std::fs::metadata(&self.path) {
            Ok(m) if m.len() < (32 << 20) => std::fs::read(&self.path)
                .ok()
                .and_then(|b| serde_json::from_slice(&b).ok())
                .unwrap_or_default(),
            _ => Vec::new(),
        }
    }
}

impl SignatureStore for JsonFileSignatures {
    fn list(&self) -> Vec<Signature> {
        let _g = self.lock.lock().expect("store");
        self.load()
    }

    fn add(&self, sig: Signature) -> Result<bool> {
        let _g = self.lock.lock().expect("store");
        let mut all = self.load();
        if all.iter().any(|s| s.same_as(&sig)) {
            return Ok(false);
        }
        if all.len() >= Self::MAX {
            all.remove(0);
        }
        all.push(sig);
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let tmp = self
            .path
            .with_extension(format!("tmp{}", std::process::id()));
        std::fs::write(&tmp, serde_json::to_vec_pretty(&all)?).context("writing signatures")?;
        std::fs::rename(&tmp, &self.path)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutation::{Part, RefKind, Reference};
    use crate::outcome::Outcome;
    use crate::report::{Culprit, Piece, Verdict};
    use bookx_editing::testepub::{clean_epub3, to_archive};
    use bookx_editing::testfont::{tiny_otf, tiny_ttf};

    fn report_with(culprits: Vec<Culprit>) -> Report {
        Report {
            book_sha256: "x".into(),
            engine_id: "koreader".into(),
            engine_version: "v2026.07.1".into(),
            engine_label: "KOReader".into(),
            verdict: Verdict::Problem,
            outcome: Outcome::Timeout { ms: 1 },
            culprits,
            fixes: vec![],
            flaky: false,
            complete: true,
            probes: 1,
            elapsed_ms: 1,
            fix_outcome: None,
            notes: vec![],
        }
    }

    fn font_culprit(path: &str) -> Culprit {
        Culprit {
            part: Part {
                path: path.into(),
                id: "f".into(),
                media_type: "font/ttf".into(),
                category: Category::Font,
                size: 1,
            },
            references: vec![Reference {
                file: "a.css".into(),
                line: 1,
                kind: RefKind::FontFace,
                detail: String::new(),
            }],
            inside: vec![],
            role: crate::report::Role::Primary,
        }
    }

    #[test]
    fn sfnt_summaries() {
        let (n, t) = sfnt_summary(&tiny_otf()).unwrap();
        assert_eq!(n, "OTTO");
        assert!(t.contains(&"CFF".to_string()) && t.contains(&"cmap".to_string()));
        let (n, t) = sfnt_summary(&tiny_ttf(0)).unwrap();
        assert_eq!(n, "0100");
        assert!(t.contains(&"glyf".to_string()));
        assert!(sfnt_summary(b"hello world, not a font").is_none());
        assert!(sfnt_summary(b"short").is_none());
        // a hostile table count cannot make it read past the data
        let mut evil = b"OTTO\xff\xff\0\0\0\0\0\0".to_vec();
        evil.extend([0u8; 20]);
        assert!(sfnt_summary(&evil).is_some());
    }

    #[test]
    fn a_font_finding_becomes_a_signature_that_matches_the_same_font_elsewhere() {
        let archive = to_archive(&clean_epub3());
        let sigs = signatures_from_report(
            &archive,
            &report_with(vec![font_culprit("OEBPS/fonts/f.ttf")]),
        );
        assert_eq!(sigs.len(), 1);
        assert_eq!(sigs[0].effect, "hang");
        assert!(sigs[0].describe().contains("TrueType font"));
        // another book with the same font under a different name
        let mut other = clean_epub3();
        let font = other
            .iter()
            .find(|(n, _)| n.ends_with("f.ttf"))
            .unwrap()
            .1
            .clone();
        other.push(("OEBPS/fonts/renamed.ttf".into(), font));
        let hits = match_signatures(&to_archive(&other), &sigs);
        assert_eq!(hits.len(), 2);
        // a different font does not match
        let mut different = clean_epub3();
        different.retain(|(n, _)| !n.ends_with("f.ttf"));
        different.push(("OEBPS/fonts/f.ttf".into(), tiny_otf()));
        assert!(match_signatures(&to_archive(&different), &sigs).is_empty());
    }

    #[test]
    fn a_css_finding_matches_regardless_of_whitespace() {
        let archive = to_archive(&clean_epub3());
        let css = archive.get_string("OEBPS/style.css").unwrap();
        let rule = split_css(&css)
            .into_iter()
            .find(|r| css[r.clone()].starts_with("body"))
            .unwrap();
        let mut c = font_culprit("OEBPS/style.css");
        c.part.category = Category::Stylesheet;
        c.inside = vec![Piece {
            file: "OEBPS/style.css".into(),
            kind: PieceKind::CssRule,
            line: 3,
            snippet: String::new(),
            sha256: sha256_hex(css[rule].as_bytes()),
        }];
        let sigs = signatures_from_report(&archive, &report_with(vec![c]));
        assert_eq!(sigs.len(), 1);
        let mut other = archive.clone();
        other.set_string(
            "OEBPS/style.css",
            "p{}\nbody  {\n margin:   0;\n background: url(\"images/cover.png\");\n}\n",
        );
        let hits = match_signatures(&other, &sigs);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].line, Some(2));
    }

    #[test]
    fn healthy_reports_teach_nothing() {
        let archive = to_archive(&clean_epub3());
        let mut r = report_with(vec![font_culprit("OEBPS/fonts/f.ttf")]);
        r.outcome = Outcome::Ok { pages: 1, ms: 1 };
        assert!(signatures_from_report(&archive, &r).is_empty());
    }

    #[test]
    fn stores_deduplicate() {
        let archive = to_archive(&clean_epub3());
        let sig = signatures_from_report(
            &archive,
            &report_with(vec![font_culprit("OEBPS/fonts/f.ttf")]),
        )
        .remove(0);
        let m = MemorySignatures::new();
        assert!(m.add(sig.clone()).unwrap());
        let mut newer = sig.clone();
        newer.engine_version = "v2027".into();
        assert!(!m.add(newer).unwrap());
        assert_eq!(m.list().len(), 1);
        let dir = std::env::temp_dir().join(format!("bookx-probe-sigs-{}", std::process::id()));
        let f = JsonFileSignatures::new(dir.join("s.json"));
        assert!(f.add(sig.clone()).unwrap());
        assert!(
            !JsonFileSignatures::new(dir.join("s.json"))
                .add(sig.clone())
                .unwrap()
        );
        assert_eq!(f.list(), vec![sig]);
        let _ = std::fs::remove_dir_all(dir);
    }
}

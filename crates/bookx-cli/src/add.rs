//! `bookx-cli library add`: books, and audiobooks through `bookx-audiobooks` (the same import as the
//! app's *Add Audiobook*).

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use bookx_audiobooks::discover::{Item, discover};
use bookx_core::library::{AddOutcome, Library};
use serde_json::{Value, json};

use crate::{add_one, audiobooks, is_book_file, libtools};

/// What one path turned into.
struct Done {
    path: PathBuf,
    audiobook: bool,
    outcome: std::result::Result<AddOutcome, String>,
    notes: Vec<String>,
}

fn kind(audiobook: bool) -> &'static str {
    if audiobook { "audiobook" } else { "book" }
}

/// An explicit file: an audio file or a zip of audio is an audiobook, anything else is tried as a book.
fn classify_file(p: &Path) -> Item {
    if !is_book_file(p) && bookx_audiobooks::is_audio_source(p) {
        Item::Audiobook(p.to_path_buf())
    } else {
        Item::Book(p.to_path_buf())
    }
}

#[allow(clippy::too_many_arguments)]
pub fn run(
    paths: &[PathBuf],
    recursive: bool,
    allow_duplicates: bool,
    data_dir: Option<PathBuf>,
    json_out: bool,
    root: &Path,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<i32> {
    if paths.is_empty() {
        bail!("give at least one file or folder to add");
    }
    let mut items: Vec<Item> = Vec::new();
    for p in paths {
        if p.is_dir() {
            let found = discover(p, recursive, &is_book_file);
            items.extend(found.items);
            for (dir, n) in found.loose_audio {
                writeln!(
                    err,
                    "note: {n} audio file(s) lie next to e-books in {} and were not added; \
                     put them in a folder of their own to add them as an audiobook",
                    dir.display()
                )?;
            }
        } else if p.is_file() {
            items.push(classify_file(p));
        } else {
            bail!("{} does not exist", p.display());
        }
    }
    let data = data_dir.unwrap_or_else(audiobooks::default_data_dir);
    let mut guarded = libtools::open_for_write(root)?;
    let lib = &mut guarded.opened.library;
    let mut done = Vec::new();
    for item in items {
        done.push(add_item(lib, item, allow_duplicates, &data));
    }
    lib.save()?;
    let (mut added, mut dups, mut failed) = (0, 0, 0);
    for d in &done {
        match &d.outcome {
            Ok(AddOutcome::Added(_)) => added += 1,
            Ok(AddOutcome::Duplicate(_)) => dups += 1,
            Err(_) => failed += 1,
        }
    }
    if json_out {
        let rows: Vec<Value> = done.iter().map(done_json).collect();
        writeln!(out, "{}", serde_json::to_string_pretty(&rows)?)?;
        for d in &done {
            for n in &d.notes {
                writeln!(err, "note: {}: {n}", d.path.display())?;
            }
        }
    } else {
        for d in &done {
            match &d.outcome {
                Ok(AddOutcome::Added(id)) => writeln!(out, "added #{id}: {}", d.path.display())?,
                Ok(AddOutcome::Duplicate(id)) => {
                    writeln!(out, "duplicate of #{id}: {}", d.path.display())?
                }
                Err(e) => writeln!(err, "failed: {}: {e}", d.path.display())?,
            }
            for n in &d.notes {
                writeln!(err, "note: {}: {n}", d.path.display())?;
            }
        }
        writeln!(out, "{added} added, {dups} duplicate(s), {failed} failed")?;
    }
    Ok(if failed > 0 { 1 } else { 0 })
}

fn add_item(lib: &mut Library, item: Item, allow_duplicates: bool, data: &Path) -> Done {
    match item {
        Item::Book(path) => {
            let outcome = add_one(lib, &path, allow_duplicates).map_err(|e| format!("{e:#}"));
            Done {
                path,
                audiobook: false,
                outcome,
                notes: Vec::new(),
            }
        }
        Item::Audiobook(path) => {
            let outcome = bookx_audiobooks::import_with(lib, &path, data, allow_duplicates)
                .map_err(|e| format!("{e:#}"));
            let mut notes = Vec::new();
            if let Ok(AddOutcome::Added(id)) = &outcome {
                let opus = lib
                    .get(*id)
                    .and_then(|b| bookx_audiobooks::load(&lib.root, b, data).ok())
                    .map_or(0, |l| bookx_audiobooks::unplayable_parts(&l.book));
                if opus > 0 {
                    notes.push(format!(
                        "{opus} Opus file(s) are listed but Bookx cannot play them yet"
                    ));
                }
            }
            Done {
                path,
                audiobook: true,
                outcome,
                notes,
            }
        }
    }
}

fn done_json(d: &Done) -> Value {
    let (status, id, error) = match &d.outcome {
        Ok(AddOutcome::Added(id)) => ("added", Some(*id), None),
        Ok(AddOutcome::Duplicate(id)) => ("duplicate", Some(*id), None),
        Err(e) => ("failed", None, Some(e.clone())),
    };
    json!({
        "path": d.path.to_string_lossy(),
        "kind": kind(d.audiobook),
        "status": status,
        "id": id,
        "error": error,
        "notes": d.notes,
    })
}

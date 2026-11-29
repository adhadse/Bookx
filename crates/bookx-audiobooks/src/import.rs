//! Importing audio into the catalogue and loading it again: a folder, a zip or a file becomes a
//! book whose file is a small generated EPUB, with an `audiobook` resource that points at the
//! audio where it is. The scan of the parts is cached under `data` (a book of 500 chapters opens
//! without scanning again).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bookx_audio::model::AudioBook;
use bookx_audio::scan::{self, Scanned};
use bookx_core::formats::{AUDIOBOOK, FormatFile, Resource};
use bookx_core::library::{AddOutcome, Book, Library, Prepared};

use crate::catalogue::{audio_path, key_of, metadata_of};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn describe_html(a: &AudioBook) -> String {
    let mut h = format!("<h1>{}</h1>\n", esc(&a.title));
    if !a.authors.is_empty() {
        h.push_str(&format!("<p>{}</p>\n", esc(&a.authors.join(" & "))));
    }
    if !a.narrator.is_empty() {
        h.push_str(&format!("<p>Narrated by {}</p>\n", esc(&a.narrator)));
    }
    let (hh, mm) = bookx_audio::model::hours_minutes(a.total_ms);
    h.push_str(&format!(
        "<p>{hh} h {mm} min, {} chapters</p>\n",
        a.chapters.len()
    ));
    h.push_str("<p>This is an audiobook. Open it in Bookx to listen.</p>\n<ol>\n");
    for c in a.chapters.iter().take(500) {
        h.push_str(&format!("<li>{}</li>\n", esc(&c.title)));
    }
    h.push_str("</ol>\n");
    h
}
/// Reads an audio file, folder or zip into something the library can add. A zip is unpacked
/// under `data/unpacked`. Safe to call from a worker thread.
pub fn prepare(path: &Path, data: &Path) -> Result<Prepared> {
    let (scanned, source): (Scanned, PathBuf) = if path.is_dir() {
        let src = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        (scan::scan_folder(&src)?, src)
    } else if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
    {
        let stem = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        let dest = data.join("unpacked").join(format!(
            "{}-{}",
            bookx_audio::text::title_from_file_name(&stem).replace('/', "_"),
            &uuid::Uuid::new_v4().to_string()[..8]
        ));
        let s = scan::scan_zip(path, &dest).inspect_err(|_| {
            let _ = std::fs::remove_dir_all(&dest);
        })?;
        (s, dest)
    } else {
        let src = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
        (scan::scan_file(&src)?, src)
    };
    save_cache(data, &source, &scanned.book);
    let a = &scanned.book;
    let meta = metadata_of(a);
    let chapter = bookx_core::convert::Chapter {
        title: a.title.clone(),
        body: describe_html(a),
    };
    let cover = scanned
        .cover
        .as_ref()
        .map(|c| (c.data.clone(), c.ext.as_str()));
    let archive = bookx_core::convert::create_epub(&meta, &[chapter], cover);
    let bytes = archive.to_bytes()?;
    Ok(Prepared {
        meta,
        cover: scanned.cover.map(|c| (c.data, c.ext)),
        bytes,
        origin: None,
        drm: String::new(),
        source_file: Some(source),
        source_id: None,
    })
}

pub fn cache_file(data: &Path, source: &Path) -> PathBuf {
    data.join(format!("{}.json", key_of(source)))
}

pub fn state_file(data: &Path, source: &Path) -> PathBuf {
    data.join(format!("{}.state.json", key_of(source)))
}

fn save_cache(data: &Path, source: &Path, book: &AudioBook) {
    let _ = std::fs::create_dir_all(data);
    let _ = scan::save_manifest(book, &cache_file(data, source));
}

/// After the catalogue has the book: links the audio and lists its format.
pub fn after_import(lib: &mut Library, id: u64, source: &Path, data: &Path) -> Result<()> {
    let book = load_book_at(source, data)?.0;
    let size: u64 = book
        .parts
        .iter()
        .filter_map(|p| std::fs::metadata(base_of(source).join(&p.path)).ok())
        .map(|m| m.len())
        .sum();
    let first = book.parts.first().context("an audiobook without parts")?;
    let first_path = base_of(source).join(&first.path);
    let format = first.format.name().to_string();
    let label = book.title.clone();
    lib.set_resources(
        id,
        vec![Resource {
            kind: AUDIOBOOK.into(),
            path: source.to_string_lossy().into_owned(),
            label,
        }],
        format!("Linked the audio of \"{}\"", book.title),
    )?;
    if let Some(b) = lib.get_mut(id) {
        b.formats.push(FormatFile {
            file: first_path.to_string_lossy().into_owned(),
            format,
            size,
        });
    }
    lib.save()
}

/// The folder the part paths of a source are relative to.
fn base_of(source: &Path) -> PathBuf {
    if source.is_dir() {
        source.to_path_buf()
    } else {
        source.parent().unwrap_or(Path::new(".")).to_path_buf()
    }
}

/// Adds an audio file, folder or zip to the library at once (`bookx-cli library add`, the dev hooks
/// and tests; the window imports on a worker thread through the generic importer, which ends in the
/// same [`prepare`], `commit_import` and [`after_import`]). `allow_duplicates` as for any import.
///
/// Nothing is left behind by a failure: a zip unpacked for a book that turned out to be a duplicate,
/// or whose import failed, is removed again, and a book whose audio could not be linked is taken
/// out of the catalogue (into the trash, so it can be undone).
pub fn import_with(
    lib: &mut Library,
    path: &Path,
    data: &Path,
    allow_duplicates: bool,
) -> Result<AddOutcome> {
    let p = prepare(path, data)?;
    let source = p.source_file.clone().context("no source")?;
    let unpacked = source.starts_with(data.join("unpacked"));
    let forget = |source: &Path| {
        if unpacked {
            let _ = std::fs::remove_dir_all(source);
        }
    };
    match lib.commit_import(p, allow_duplicates) {
        Ok(AddOutcome::Added(id)) => {
            if let Err(e) = after_import(lib, id, &source, data) {
                let _ = lib.remove(&[id], true);
                forget(&source);
                return Err(e);
            }
            Ok(AddOutcome::Added(id))
        }
        Ok(AddOutcome::Duplicate(id)) => {
            forget(&source);
            Ok(AddOutcome::Duplicate(id))
        }
        Err(e) => {
            forget(&source);
            Err(e)
        }
    }
}

/// [`import_with`] for a library that does not take duplicates; the id of the book (the existing one
/// for a duplicate).
pub fn import_now(lib: &mut Library, path: &Path, data: &Path) -> Result<u64> {
    match import_with(lib, path, data, false)? {
        AddOutcome::Added(id) | AddOutcome::Duplicate(id) => Ok(id),
    }
}

/// How many parts of `book` Bookx cannot play (Opus).
pub fn unplayable_parts(book: &AudioBook) -> usize {
    book.parts.iter().filter(|p| !p.format.playable()).count()
}

/// What is needed to play a book.
#[derive(Debug, Clone)]
pub struct Loaded {
    pub book: AudioBook,
    /// Part paths are relative to this folder.
    pub root: PathBuf,
    /// The audio file or folder.
    pub source: PathBuf,
}

pub fn load_book_at(source: &Path, data: &Path) -> Result<(AudioBook, PathBuf)> {
    let root = base_of(source);
    if let Some(cached) = scan::load_manifest(&cache_file(data, source)) {
        if !cached.parts.is_empty() && cached.parts.iter().all(|p| root.join(&p.path).is_file()) {
            return Ok((cached, root));
        }
    }
    let s = if source.is_dir() {
        scan::scan_folder(source)?
    } else {
        scan::scan_file(source)?
    };
    save_cache(data, source, &s.book);
    Ok((s.book, root))
}

/// Opens the audio of `b` for playback.
pub fn load(lib_root: &Path, b: &Book, data: &Path) -> Result<Loaded> {
    let source = audio_path(lib_root, b).context("this book has no audio linked")?;
    if !source.exists() {
        anyhow::bail!("the audio is not there any more: {}", source.display());
    }
    let (book, root) = load_book_at(&source, data)?;
    Ok(Loaded { book, root, source })
}

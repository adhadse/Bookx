//! `bookx-cli audiobooks`: the audiobooks of a library and where a listener stopped, read through
//! `bookx-audiobooks` and the catalogue's listening tables. Read only.

use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use bookx_audiobooks::listing::{self, Entry};
use clap::Subcommand;
use serde_json::{Value, json};

#[derive(Subcommand, Debug)]
pub enum AudiobooksCmd {
    /// List the audiobooks of the library with their length and how far the listener is
    List(CommonArgs),
    /// Where a listener stopped: one book (`progress ID`) or every book they started
    Progress {
        /// The book (default: every book with a saved place)
        id: Option<u64>,
        #[command(flatten)]
        common: CommonArgs,
    },
}

#[derive(clap::Args, Debug)]
pub struct CommonArgs {
    /// Whose place to show: a server account name (default: the person at this computer)
    #[arg(long, default_value = "")]
    user: String,
    /// The folder of Bookx's audiobook scan cache (default: the app's, in its settings folder)
    #[arg(long)]
    data_dir: Option<PathBuf>,
    #[arg(long)]
    json: bool,
}

pub(crate) fn default_data_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "adhadse", "Bookx")
        .map(|d| d.config_dir().join("audiobooks"))
        .unwrap_or_else(|| PathBuf::from("audiobooks"))
}

pub fn run(cmd: AudiobooksCmd, root: &Path, out: &mut dyn Write) -> Result<i32> {
    if !bookx_store::has_library(root) {
        bail!(
            "no library at {} (add books first, or pass --library)",
            root.display()
        );
    }
    let opened = bookx_store::open_library(root)?;
    let (common, id) = match &cmd {
        AudiobooksCmd::List(c) => (c, None),
        AudiobooksCmd::Progress { id, common } => (common, *id),
    };
    let data = common.data_dir.clone().unwrap_or_else(default_data_dir);
    let mut list = listing::entries(&opened.library, &*opened.store, &data, &common.user);
    let progress = matches!(cmd, AudiobooksCmd::Progress { .. });
    if let Some(id) = id {
        list.retain(|e| e.id == id);
        if list.is_empty() {
            bail!("book {id} has no audiobook");
        }
    } else if progress {
        list.retain(|e| e.state.is_some());
    }
    if common.json {
        let rows: Vec<Value> = list
            .iter()
            .map(|e| {
                let mut v = entry_json(e);
                if progress {
                    v["bookmarks"] = json!(
                        listing::bookmarks(&*opened.store, &common.user, e.id)
                            .iter()
                            .map(|b| json!({
                                "id": b.id,
                                "position_ms": b.position_ms,
                                "note": b.note,
                            }))
                            .collect::<Vec<_>>()
                    );
                }
                v
            })
            .collect();
        writeln!(out, "{}", serde_json::to_string_pretty(&rows)?)?;
    } else if list.is_empty() {
        writeln!(
            out,
            "{}",
            if progress {
                "Nothing listened to yet."
            } else {
                "No audiobooks."
            }
        )?;
    } else {
        for e in &list {
            writeln!(out, "{}", entry_line(e))?;
        }
    }
    Ok(0)
}

fn entry_json(e: &Entry) -> Value {
    json!({
        "id": e.id,
        "title": e.title,
        "authors": e.authors,
        "narrator": e.narrator,
        "series": e.series,
        "own": e.own,
        "source": e.source.to_string_lossy(),
        "available": e.available,
        "duration_ms": e.duration_ms,
        "parts": e.parts,
        "chapters": e.chapters,
        "position_ms": e.state.as_ref().map(|s| s.position_ms),
        "speed": e.state.as_ref().map(|s| s.speed),
        "finished": e.state.as_ref().map(|s| s.finished),
        "updated_ms": e.state.as_ref().map(|s| s.updated_ms),
        "progress": e.progress,
        "chapter": e.chapter,
    })
}

fn clock(ms: u64) -> String {
    let s = ms / 1000;
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

fn entry_line(e: &Entry) -> String {
    let mut l = format!("{:>5}  {}", e.id, e.title);
    if !e.authors.is_empty() {
        l.push_str(&format!("  —  {}", e.authors.join(" & ")));
    }
    match (e.available, e.duration_ms) {
        (true, Some(d)) => l.push_str(&format!("  [{}]", clock(d))),
        _ => l.push_str("  [audio missing]"),
    }
    if let Some(s) = &e.state {
        l.push_str(&format!("  at {}", clock(s.position_ms)));
        if let Some(p) = e.progress {
            l.push_str(&format!(" ({:.0} %)", p * 100.0));
        }
        if s.finished {
            l.push_str(" finished");
        }
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;
    use bookx_core::contracts::ListenState;

    fn entry() -> Entry {
        Entry {
            id: 3,
            title: "A Tale".into(),
            authors: vec!["Ann".into(), "Bob".into()],
            narrator: String::new(),
            series: String::new(),
            own: true,
            source: PathBuf::from("/x"),
            available: true,
            duration_ms: Some(3_725_000),
            parts: 1,
            chapters: 1,
            state: None,
            progress: Some(0.0),
            chapter: None,
        }
    }

    #[test]
    fn the_line_shows_length_place_and_finish() {
        let mut e = entry();
        assert_eq!(entry_line(&e), "    3  A Tale  —  Ann & Bob  [1:02:05]");
        e.state = Some(ListenState {
            position_ms: 61_000,
            speed: 1.0,
            finished: true,
            updated_ms: 1,
            device: String::new(),
        });
        e.progress = Some(1.0);
        assert_eq!(
            entry_line(&e),
            "    3  A Tale  —  Ann & Bob  [1:02:05]  at 0:01:01 (100 %) finished"
        );
        e.available = false;
        e.authors.clear();
        e.state = None;
        assert_eq!(entry_line(&e), "    3  A Tale  [audio missing]");
    }
}

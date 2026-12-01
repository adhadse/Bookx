//! Trait contracts between Bookx crates.
//!
//! Every track of the roadmap (`docs/bookx-feature-roadmap.md`) plugs into one of these traits, so
//! parallel agents only meet at this file. Changing a signature here is a cross-track change.
//!
//! * [`FormatReader`] turns a foreign file into the internal EPUB archive (input formats).
//! * [`FormatWriter`] turns an [`OpenBook`] into bytes of a target format (output formats).
//! * [`Transform`] is one stage between them (smarten punctuation, unwrap lines, …).
//! * [`MetadataSource`] looks metadata up (Open Library, Google Books, …).
//! * [`DeviceDriver`] talks to an e-reader (USB mass storage, Kobo, MTP, …).
//! * [`Store`] persists the catalogue and reading state (JSON today, SQLite next).

use std::path::PathBuf;

use anyhow::{Result, bail};

use super::archive::Archive;
use super::book::OpenBook;
use super::library::Book;
use super::opf::Metadata;

/// Collection of implementations of one contract, looked up by id or file extension.
pub struct Registry<T: ?Sized> {
    items: Vec<Box<T>>,
}

impl<T: ?Sized> Default for Registry<T> {
    fn default() -> Self {
        Registry { items: Vec::new() }
    }
}

impl<T: ?Sized> Registry<T> {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, item: Box<T>) {
        self.items.push(item);
    }

    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.items.iter().map(|b| &**b)
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// Reads one input format.
pub trait FormatReader: Send + Sync {
    /// Stable id, lower case (`"fb2"`).
    fn id(&self) -> &'static str;
    /// File extensions without the dot, lower case.
    fn extensions(&self) -> &'static [&'static str];
    /// Cheap content check on the first bytes, used when the extension is missing or wrong.
    fn sniff(&self, head: &[u8]) -> bool;
    /// Converts the file into the internal EPUB archive.
    fn read(&self, bytes: &[u8]) -> Result<Archive>;
}

/// Writes one output format.
pub trait FormatWriter: Send + Sync {
    fn id(&self) -> &'static str;
    fn extension(&self) -> &'static str;
    fn write(&self, book: &OpenBook) -> Result<Vec<u8>>;
}

/// What a [`Transform`] changed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct TransformReport {
    pub files_changed: usize,
    pub notes: Vec<String>,
}

/// One stage of the conversion/polish pipeline. Must be deterministic and idempotent where possible.
pub trait Transform: Send + Sync {
    fn id(&self) -> &'static str;
    fn apply(&self, book: &mut OpenBook) -> Result<TransformReport>;
}

/// What to look for.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct MetadataQuery {
    pub title: String,
    pub authors: Vec<String>,
    pub isbn: Option<String>,
}

/// A metadata provider (network or local).
pub trait MetadataSource: Send + Sync {
    fn id(&self) -> &'static str;
    fn lookup(&self, query: &MetadataQuery) -> Result<Vec<Metadata>>;
    /// Cover image bytes for a result, if the source has one.
    fn cover(&self, _meta: &Metadata) -> Result<Option<Vec<u8>>> {
        Ok(None)
    }
}

/// A connected reading device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub mount: PathBuf,
    /// Set when this is additional storage (an SD card, a second disk) of another device: the
    /// `id` of that device. Such a storage is a destination for sends and is listed under its
    /// device, never an e-reader of its own.
    pub parent: Option<String>,
}

/// Talks to e-readers.
pub trait DeviceDriver: Send + Sync {
    fn id(&self) -> &'static str;
    /// Devices currently connected that this driver understands.
    fn detect(&self) -> Vec<DeviceInfo>;
    /// Formats the device opens, best first.
    fn preferred_formats(&self) -> &'static [&'static str];
    /// Copies a book to the device. Returns the path on the device.
    fn send(&self, device: &DeviceInfo, file_name: &str, bytes: &[u8]) -> Result<PathBuf>;
    fn list(&self, device: &DeviceInfo) -> Result<Vec<PathBuf>>;
}

/// Persistence of the catalogue. Implementations must be safe to call from several threads.
pub trait Store: Send + Sync {
    fn ids(&self) -> Vec<u64>;
    fn get(&self, id: u64) -> Option<Book>;
    fn put(&self, book: Book) -> Result<()>;
    fn remove(&self, id: u64) -> Result<bool>;
}

/// Where a listener stopped in one audiobook (Audiobookshelf work, phase 0). One per user and book.
/// `updated_ms` is Unix milliseconds of the last accepted write; a read never changes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ListenState {
    pub position_ms: u64,
    pub speed: f32,
    pub finished: bool,
    pub updated_ms: i64,
    /// Which device wrote it (empty: unknown or the desktop app).
    pub device: String,
}

/// A bookmark of a listener. `id` is unique per user and book.
#[derive(Debug, Clone, PartialEq)]
pub struct ListenBookmark {
    pub id: String,
    pub position_ms: u64,
    pub note: String,
    pub created_ms: i64,
}

/// One listening session (a log entry; also what a client names a session so a repeat is not counted twice).
#[derive(Debug, Clone, PartialEq)]
pub struct ListenSession {
    pub id: String,
    pub book_id: u64,
    pub started_ms: i64,
    pub updated_ms: i64,
    pub listened_ms: u64,
    pub start_pos_ms: u64,
    pub end_pos_ms: u64,
    pub device: String,
    pub source: String,
}

/// Bookmarks per user and book (the same cap as the per-book state file).
pub const LISTEN_MAX_BOOKMARKS: usize = 1000;
/// Longest bookmark note kept, in characters.
pub const LISTEN_MAX_NOTE: usize = 2000;
/// Longest user name, bookmark id, session id or device name accepted, in bytes.
pub const LISTEN_MAX_KEY: usize = 256;

/// Persistence of listening positions, bookmarks and sessions, per user. The user `""` is the person at
/// this computer. Implementations must be safe to call from several threads and never delete anything
/// but a bookmark on request: a position is replaced, never dropped. The caller applies the merge rule
/// (newest write wins, an identical position does not bump `updated_ms`); the store just writes.
pub trait ListenStore: Send + Sync {
    fn state(&self, user: &str, book: u64) -> Option<ListenState>;
    fn put_state(&self, user: &str, book: u64, s: &ListenState) -> Result<()>;
    /// Every book the user has a state for, by book id.
    fn all_states(&self, user: &str) -> Vec<(u64, ListenState)>;
    /// By position.
    fn bookmarks(&self, user: &str, book: u64) -> Vec<ListenBookmark>;
    /// Adds the bookmark, or replaces the one with the same id. Fails when the list is full.
    fn put_bookmark(&self, user: &str, book: u64, b: &ListenBookmark) -> Result<()>;
    fn remove_bookmark(&self, user: &str, book: u64, id: &str) -> Result<bool>;
    /// Adds the session, or updates the one of this user with the same id (a repeat is never a duplicate).
    fn put_session(&self, user: &str, s: &ListenSession) -> Result<()>;
    fn session(&self, user: &str, id: &str) -> Option<ListenSession>;
    /// The user's sessions, newest first, `limit` of them from `offset`, and how many there are in all (a store that does
    /// not keep a list answers none).
    fn sessions(&self, _user: &str, _limit: usize, _offset: usize) -> (Vec<ListenSession>, usize) {
        (Vec::new(), 0)
    }
}

/// One audio file of an audiobook, as the servers see it (plain data; built by `bookx-audiobooks`).
#[derive(Debug, Clone, PartialEq)]
pub struct AudioTrack {
    /// Relative to [`AudioItem::root`]; never sent to a client, never taken from a request.
    pub rel_path: String,
    pub title: String,
    pub duration_ms: u64,
    pub size: u64,
    pub mtime_ms: i64,
    pub mime: String,
    /// Extension with the dot (`.mp3`).
    pub ext: String,
    /// Where the file starts in the whole book.
    pub start_ms: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AudioChapter {
    pub title: String,
    pub start_ms: u64,
    pub end_ms: u64,
}

/// An audiobook of the catalogue as the Audiobookshelf-compatible server needs it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct AudioItem {
    pub book_id: u64,
    pub title: String,
    pub authors: Vec<String>,
    pub narrator: String,
    pub series: String,
    pub series_index: Option<f64>,
    /// The tags of the book: they are the collections an account may be limited to.
    pub tags: Vec<String>,
    pub language: String,
    pub description: String,
    pub publisher: String,
    pub published_year: Option<i32>,
    pub isbn: String,
    pub added_ms: i64,
    pub updated_ms: i64,
    pub duration_ms: u64,
    pub size: u64,
    /// The folder `AudioTrack::rel_path` is relative to; every file served is opened inside it.
    pub root: std::path::PathBuf,
    pub tracks: Vec<AudioTrack>,
    pub chapters: Vec<AudioChapter>,
    /// The cover, relative to the library folder.
    pub cover: Option<String>,
    /// The audio is not there (moved or deleted).
    pub missing: bool,
    /// The e-book this audiobook is linked to, when the library serves linked audiobooks.
    pub ebook: Option<EbookLink>,
}

/// The e-book of an audiobook that is linked to one: the file (opened inside the library folder) and how the two
/// scales map to each other.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EbookLink {
    /// Relative to `AudioCatalogue::library_root`.
    pub rel_path: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub mime: String,
    /// With the dot, lower case (`.epub`).
    pub ext: String,
    /// Points known to be the same place: (share of the e-book text 0..1, milliseconds of audio), both increasing,
    /// from `0` to `1` and from the start to the end of the audio.
    pub anchors: Vec<(f64, u64)>,
}

/// The audiobooks of a library at one moment.
#[derive(Debug, Clone, Default)]
pub struct AudioCatalogue {
    /// The library folder (covers are relative to it).
    pub library_root: std::path::PathBuf,
    pub items: Vec<AudioItem>,
}

/// What a token of the Audiobookshelf-compatible API is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    /// Short lived, sent with every request.
    Access,
    /// Long lived, only used to get a new access token; rotated on every use.
    Refresh,
    /// Never expires: for apps written before the access/refresh scheme. Off unless the account opted in.
    Legacy,
}

impl TokenKind {
    pub fn as_str(self) -> &'static str {
        match self {
            TokenKind::Access => "access",
            TokenKind::Refresh => "refresh",
            TokenKind::Legacy => "legacy",
        }
    }

    pub fn parse(s: &str) -> Option<TokenKind> {
        match s {
            "access" => Some(TokenKind::Access),
            "refresh" => Some(TokenKind::Refresh),
            "legacy" => Some(TokenKind::Legacy),
            _ => None,
        }
    }
}

/// Where a token is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenState {
    Live,
    /// Revoked by the user, a logout or a detected reuse.
    Revoked,
    /// A refresh token that was exchanged for a new one; presenting it again means it was copied.
    Rotated,
}

/// One token of the Audiobookshelf-compatible API. Only a hash of the secret is ever stored. The
/// `id` starts with the id of its family (`family/rest`): a refresh token and the tokens it produced
/// share it, so one reuse or one logout can end all of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TokenRecord {
    pub id: String,
    /// The server account name.
    pub user: String,
    pub kind: TokenKind,
    /// Hex SHA-256 of the secret.
    pub hash: String,
    pub created_ms: i64,
    pub last_used_ms: i64,
    /// `0`: never expires.
    pub expires_ms: i64,
    /// What the app called itself at login (never a title or a path).
    pub device: String,
    pub state: TokenState,
}

impl TokenRecord {
    /// The family part of the id.
    pub fn family(&self) -> &str {
        self.id.split_once('/').map_or(&self.id, |(f, _)| f)
    }

    pub fn expired(&self, now_ms: i64) -> bool {
        self.expires_ms != 0 && self.expires_ms <= now_ms
    }
}

/// Persistence of the tokens of the Audiobookshelf-compatible API. Implementations must be safe to call
/// from several threads. Secrets are random 256-bit values, so the lookup key is their plain SHA-256.
pub trait TokenStore: Send + Sync {
    fn put(&self, t: &TokenRecord) -> Result<()>;
    fn find(&self, hash: &str) -> Option<TokenRecord>;
    /// Notes that the token was used (does not change anything else).
    fn touch(&self, id: &str, now_ms: i64) -> Result<()>;
    fn set_state(&self, id: &str, state: TokenState) -> Result<bool>;
    /// Revokes every token of a family; returns how many were live.
    fn revoke_family(&self, family: &str) -> Result<usize>;
    /// Revokes every token of an account ("log out everywhere"); returns how many were live.
    fn revoke_user(&self, user: &str) -> Result<usize>;
    /// Live tokens, newest first, of one account or of all (`None`).
    fn list(&self, user: Option<&str>) -> Vec<TokenRecord>;
    /// Forgets tokens that expired or were revoked before `before_ms`; returns how many.
    fn purge(&self, now_ms: i64, before_ms: i64) -> Result<usize>;
}

/// One stretch of listening (or reading) of the statistics, as a row. Times are Unix milliseconds, positions are book
/// fractions in 0 to 1.
#[derive(Debug, Clone, PartialEq)]
pub struct StatsSessionRow {
    pub book: String,
    pub start_ms: i64,
    pub end_ms: i64,
    pub pages: u32,
    pub words: u64,
    pub characters: u64,
    pub start_pos: f64,
    pub end_pos: f64,
}

/// A book finished on a day (`YYYY-MM-DD`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatsFinishedRow {
    pub book: String,
    pub date: String,
}

/// The statistics of a scope (`"audio"`: the listening of the player at this computer) in the library's database: the
/// sessions, the books finished, and the settings and goals as one JSON text. A session is identified by its book and
/// start, so writing a session that was merged into a longer one replaces its row.
pub trait ListenStatsStore: Send + Sync {
    /// Oldest first.
    fn stats_sessions(&self, scope: &str) -> Vec<StatsSessionRow>;
    fn stats_finished(&self, scope: &str) -> Vec<StatsFinishedRow>;
    fn stats_settings(&self, scope: &str) -> Option<String>;
    fn put_stats_session(&self, scope: &str, row: &StatsSessionRow) -> Result<()>;
    fn put_stats_finished(&self, scope: &str, row: &StatsFinishedRow) -> Result<()>;
    fn put_stats_settings(&self, scope: &str, json: &str) -> Result<()>;
    /// Writes everything given in one transaction (the import of an old file): all of it or none.
    fn put_stats_all(
        &self,
        scope: &str,
        sessions: &[StatsSessionRow],
        finished: &[StatsFinishedRow],
        settings: Option<&str>,
    ) -> Result<()>;
}

/// Most playlists an account may have, books in one, and the longest name and description (bytes).
pub const PLAYLIST_MAX: usize = 200;
pub const PLAYLIST_MAX_BOOKS: usize = 2000;
pub const PLAYLIST_MAX_NAME: usize = 200;
pub const PLAYLIST_MAX_DESCRIPTION: usize = 2000;

/// A list of audiobooks that belongs to one account of the Audiobookshelf-compatible server.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Playlist {
    pub id: String,
    pub user: String,
    pub name: String,
    pub description: String,
    pub created_ms: i64,
    pub updated_ms: i64,
    /// Book ids in order (a book may be listed twice, as in Audiobookshelf).
    pub books: Vec<u64>,
}

/// Playlists in the library's database. A playlist never holds a foreign key to a book: a book that is gone is
/// dropped when the list is shown, the list stays.
pub trait PlaylistStore: Send + Sync {
    /// The account's playlists, oldest first.
    fn playlists(&self, user: &str) -> Vec<Playlist>;
    fn playlist(&self, user: &str, id: &str) -> Option<Playlist>;
    /// Adds the playlist or replaces the one with the same id (and its books) in one step. Fails when it is too big,
    /// when the account has too many or when the id belongs to another account.
    fn put_playlist(&self, p: &Playlist) -> Result<()>;
    fn delete_playlist(&self, user: &str, id: &str) -> Result<bool>;
}

/// Where an e-book reader said it was (`ebookLocation`) for a linked audiobook, with the share of the text it meant.
pub trait EbookPlaceStore: Send + Sync {
    fn ebook_place(&self, user: &str, book: u64) -> Option<(String, f64)>;
    /// Remembers the place; an empty location forgets it.
    fn put_ebook_place(
        &self,
        user: &str,
        book: u64,
        location: &str,
        share: f64,
        now_ms: i64,
    ) -> Result<()>;
}

/// Runs transforms in order, stopping at the first error.
pub fn run_pipeline(
    book: &mut OpenBook,
    stages: &Registry<dyn Transform>,
) -> Result<Vec<(&'static str, TransformReport)>> {
    let mut out = Vec::new();
    for t in stages.iter() {
        let r = t
            .apply(book)
            .map_err(|e| e.context(format!("transform `{}` failed", t.id())))?;
        out.push((t.id(), r));
    }
    Ok(out)
}

/// Finds the reader for a file: by extension first, then by sniffing the content.
pub fn pick_reader<'a>(
    readers: &'a Registry<dyn FormatReader>,
    file_name: &str,
    head: &[u8],
) -> Result<&'a dyn FormatReader> {
    let ext = file_name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    if let Some(r) = readers
        .iter()
        .find(|r| r.extensions().contains(&ext.as_str()))
    {
        return Ok(r);
    }
    match readers.iter().find(|r| r.sniff(head)) {
        Some(r) => Ok(r),
        None => bail!("no reader for `{file_name}`"),
    }
}

#[cfg(test)]
mod token_tests {
    use super::*;

    #[test]
    fn token_kinds_round_trip_and_a_token_knows_its_family_and_expiry() {
        for k in [TokenKind::Access, TokenKind::Refresh, TokenKind::Legacy] {
            assert_eq!(TokenKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(TokenKind::parse("other"), None);
        let mut t = TokenRecord {
            id: "fam/xyz".into(),
            user: "u".into(),
            kind: TokenKind::Access,
            hash: "h".into(),
            created_ms: 0,
            last_used_ms: 0,
            expires_ms: 100,
            device: String::new(),
            state: TokenState::Live,
        };
        assert_eq!(t.family(), "fam");
        assert!(!t.expired(99) && t.expired(100));
        t.expires_ms = 0;
        assert!(!t.expired(i64::MAX), "0 means it never expires");
        t.id = "alone".into();
        assert_eq!(t.family(), "alone");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::{Chapter, create_epub};

    struct Upper;
    impl Transform for Upper {
        fn id(&self) -> &'static str {
            "upper"
        }
        fn apply(&self, book: &mut OpenBook) -> Result<TransformReport> {
            let mut md = book.metadata().clone();
            md.title = md.title.to_uppercase();
            book.set_metadata(md)?;
            Ok(TransformReport {
                files_changed: 1,
                notes: vec![],
            })
        }
    }

    struct Fails;
    impl Transform for Fails {
        fn id(&self) -> &'static str {
            "fails"
        }
        fn apply(&self, _: &mut OpenBook) -> Result<TransformReport> {
            bail!("boom")
        }
    }

    struct Txt;
    impl FormatReader for Txt {
        fn id(&self) -> &'static str {
            "txt"
        }
        fn extensions(&self) -> &'static [&'static str] {
            &["txt"]
        }
        fn sniff(&self, _: &[u8]) -> bool {
            false
        }
        fn read(&self, _: &[u8]) -> Result<Archive> {
            bail!("unused")
        }
    }

    struct Fb2;
    impl FormatReader for Fb2 {
        fn id(&self) -> &'static str {
            "fb2"
        }
        fn extensions(&self) -> &'static [&'static str] {
            &["fb2"]
        }
        fn sniff(&self, head: &[u8]) -> bool {
            head.starts_with(b"<FictionBook")
        }
        fn read(&self, _: &[u8]) -> Result<Archive> {
            bail!("unused")
        }
    }

    fn sample() -> OpenBook {
        let md = Metadata {
            title: "Hello".into(),
            authors: vec!["A".into()],
            ..Default::default()
        };
        let ch = Chapter {
            title: "One".into(),
            body: "<p>hi</p>".into(),
        };
        OpenBook::from_archive(create_epub(&md, &[ch], None)).unwrap()
    }

    #[test]
    fn pipeline_runs_stages_in_order() {
        let mut stages: Registry<dyn Transform> = Registry::new();
        stages.register(Box::new(Upper));
        let mut book = sample();
        let report = run_pipeline(&mut book, &stages).unwrap();
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].0, "upper");
        assert_eq!(book.metadata().title, "HELLO");
    }

    #[test]
    fn pipeline_names_the_failing_stage() {
        let mut stages: Registry<dyn Transform> = Registry::new();
        stages.register(Box::new(Upper));
        stages.register(Box::new(Fails));
        let err = run_pipeline(&mut sample(), &stages).unwrap_err();
        assert!(format!("{err:#}").contains("`fails`"));
    }

    #[test]
    fn reader_is_picked_by_extension_then_by_content() {
        let mut readers: Registry<dyn FormatReader> = Registry::new();
        readers.register(Box::new(Txt));
        readers.register(Box::new(Fb2));
        assert_eq!(pick_reader(&readers, "a.TXT", b"").unwrap().id(), "txt");
        // wrong extension, right content
        assert_eq!(
            pick_reader(&readers, "book.xml", b"<FictionBook xmlns=")
                .unwrap()
                .id(),
            "fb2"
        );
        assert!(pick_reader(&readers, "book.xyz", b"nothing").is_err());
    }
}

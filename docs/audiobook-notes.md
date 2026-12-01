# Audiobooks (PP-G-25): notes

Internal notes: design, decisions, test inventory, caveats. The user-facing text is `wiki/docs/audiobooks.md`.

Status: living | Last reviewed: 2026-11-23 | Owner: area agent, reviewed by @adhadse

## Status (2026-11-20, wave 6)

DONE: import (folder, zip, single file), tags/chapters/cover reading, catalogue entries, library badge/filter/details,
player page, speed with pitch kept, sleep timer, bookmarks with notes, resume, MPRIS, listening statistics, tests.
NOT DONE (on purpose or for lack of time): see "Not done" below.

## What was built

| Piece | Where |
|---|---|
| Format detection, ID3v2/MP4/Vorbis/Ogg/FLAC/WAV readers, chapters, covers | `crates/bookx-audio` (`format`, `id3`, `mp4`, `vorbis`, `ogg`, `probe`, `text`) |
| Folder/zip/file scan, natural order, safe zip unpacking | `bookx-audio::scan` |
| Parts, chapters and the position arithmetic (chapter math, resume, time left) | `bookx-audio::model` |
| Per-book state (position, speed, bookmarks) | `bookx-audio::state` |
| Decoding (Symphonia 0.5, pure Rust) and seeking | `bookx-audio::decode` |
| Speed change with the pitch kept (WSOLA) | `bookx-audio::stretch` |
| Playback engine (worker thread, sinks: command-line player, null, memory) | `bookx-audio::player` |
| Generated test audio (WAV, FLAC, Ogg skeleton, MP4 atoms, ID3) | `bookx-audio::testgen` |
| Import into the catalogue, loading for playback, the e-book link, `Progress` (GTK-free, shared with `bookx-cli`) | `crates/bookx-audiobooks` (`catalogue`, `import`, `link`, `progress`) |
| `Listening` session (sleep timer, stats, saved place, catalogue progress), UI labels; re-exports the crate above so call sites did not change | `src/audiobook.rs` |
| The player page, details group, sidebar row, cover badge, Add Audiobook, stats group | `src/ui/audiobook_player.rs` |
| App wiring (`Msg::PlayAudio`, `audio:` dev hooks), library wiring (badge, sidebar, details, drop, import hook) | `src/app.rs`, `src/ui/library.rs` (small additive edits), `src/import.rs`, `src/book_formats.rs` |

## Decisions

* **An audiobook is a catalogue book** whose file is a small generated EPUB (title, author, narrator, chapter list). Everything
  that expects an EPUB (details, covers, shelves, export, search, full text) keeps working; the audio is an `audiobook`
  resource (`Resource.path` = the folder or file, absolute) plus one `FormatFile` per book with the audio format, so
  `format:m4b` and the *Formats* sidebar group work without any change to the query code. `audiobook:yes` (existing) finds
  them. The marker of "made by an import" is the identifier scheme `bookx-audiobook` (so an e-book with a linked audiobook is
  not mistaken for one). Opening such a book (`Msg::Read`) opens the player instead of the reader.
* **The audio stays where it is** (linked, like the Linked layout). Copying a library of audiobooks (tens of GB) into the library
  folder was not wanted by default, the import runs on the worker thread without a destination, and Calibre users know the
  linked model. Zips are unpacked under `~/.config/bookx/audiobooks/unpacked/` (the one place Bookx owns). A "copy into the
  library" option is a possible follow-up (needs a destination in `Prepared`).
* **Position storage.** In the library database (schema v11, tables `audio_state` and `audio_bookmark`, per user; the person at this
  computer is the user `""`): position (ms), speed, finished, bookmarks with notes. Nothing is written to per-book JSON files any
  more. Older versions kept `~/.config/bookx/audiobooks/<sha256-of-path>.state.json`; those files are imported once at start-up
  and renamed to `.state.json.migrated` (see "Audiobookshelf work" below). For audiobooks made by an import the position is
  mirrored into the catalogue (`Book.position` = chapter + fraction, `progress`, `last_read`), so the library shows the
  percentage, *Continue reading* and the Read status; for an e-book with a linked audiobook only the tables are written, so the
  reading place of the e-book is never overwritten.
* **Scan cache.** `~/.config/bookx/audiobooks/<sha256-of-path>.json` (the `AudioBook` model): a book of 500 chapters opens
  without scanning again; a missing part invalidates it.
* **Chapters** come from the file (MP4 `chpl`, QuickTime chapter text track, ID3 `CHAP`, `CHAPTERnnn` Vorbis comments); without
  marks one chapter per part.
* **Sound output** uses the same mechanism as read aloud (a command-line player fed through a pipe: `pacat`, `pw-cat`, `aplay`),
  not the same code: `bookx_tts::sink::CommandSink` is mono and sentence-based, the audiobook sink is stereo and writes a
  continuous stream. `BOOKX_AUDIO_PLAYER` is the override (like `BOOKX_TTS_PLAYER`), `BOOKX_AUDIO_SINK=null[:N]` plays
  nothing and takes `1/N` of the time (UI scenarios). A pause flushes the pipe (kills the player and starts a new one on
  resume) so it is exact; the position shown is what was written minus the pipe's latency.
* **Sleep timer** reuses `bookx_tts::SleepTimer` (`Off`, `At`, `EndOfChapter`). End of chapter is exact: the engine cuts the
  chunk at the chapter end (`Player::pause_at`).
* **Statistics.** Listening sessions are recorded with `bookx_lookup::stats::StatsStore` and kept in the library's database
  (schema v13: `stats_session`, `stats_finished`, `stats_setting`, scope `audio`; `bookx_audiobooks::stats`). The player writes only the row it changed. An
  older `listening.json` is read once at start-up, written to the database in one transaction, counted, and renamed `listening.json.migrated`
  (never deleted; a second file gets `.migrated.1`; an unreadable one is set aside as `.corrupt`). Same session rules as the reading statistics (same session rules: 5 s minimum, merge within 60 s, streak/day logic from `reading_stats::summarize`).
  Kept apart from reading so reading speed (words per minute) and pages are not skewed; the statistics window has a
  *Listening* group.
* **Speed** 0.5x to 3x with pitch preserved by WSOLA (40 ms windows, 10 ms search, correlation on every 4th sample). Speech
  sounds natural; music would show artefacts. A minute of 44.1 kHz stereo is stretched in a fraction of a second (budget in
  `crates/bookx-audio/tests/perf_budgets.rs`).

## Security (docs/security.md §8)

* Untrusted bytes: ID3v2, MP4 atoms, Vorbis comments, Ogg pages, FLAC blocks, WAV chunks, zip entries, the state and manifest
  JSON. Budgets in `bookx_audio::limits` (tag 24 MiB, `moov` 48 MiB, 5,000 chapters per file, 20,000 items per tag, box depth,
  Ogg pages, 50,000 zip entries, 16 GiB unpacked, depth 6 for folders, 64 images). Bad-input tests: every prefix and many
  byte flips of generated and real files for each parser (`hostile_*`, `truncated_and_flipped_*`), absurd sizes (a frame that
  claims 4 GiB, a box of 2^64-1 bytes, a `moov` over the limit, a 5,000 deep box chain, a bookmark file of 1,500 notes).
  There is no cargo-fuzz target yet (same state as the other parsers).
* Zip entries: names checked by `scan::safe_rel` (no absolute, `..`, `.`, backslash, drive letters, NUL, hidden, `__MACOSX`, over
  300 bytes), symlink entries skipped, only audio and picture entries unpacked, the sizes in the zip are not believed (the copy
  is capped), entry count capped.
* Folders: symlinks are not followed (a link could lead out of the folder); hidden entries skipped.
* No external references: tags are text only; no URL in a tag is ever fetched. Covers are accepted only when the bytes start like
  JPEG, PNG, GIF or WebP.
* No process other than the sound player (`pacat`/`pw-cat`/`aplay` found on `PATH` by name, as read aloud does; arguments are
  rates and channel counts that we compute; the override `BOOKX_AUDIO_PLAYER` is an absolute program path with arguments from the environment (no shell since 2026-11-21), same as
  `BOOKX_TTS_PLAYER`, and is not reachable from a file).
* New dependency: `symphonia` 0.5.5 and its codec/format crates (MPL-2.0, pure Rust, `#![forbid(unsafe_code)]` is not set by
  them; they contain no `unsafe` in the decoders we use except SIMD behind a feature that is off). Listed in `NOTICE.md`.
  RUSTSEC check: no advisory for `symphonia` 0.5.x at the time of writing (run `cargo deny` in CI).

## Tests

* `crates/bookx-audio`: 83 unit tests (tags, hostile input, chapters, folder/zip scans, zip name safety, symlinks,
  decoding of generated and real files, seeking, stretching, player engine with the memory sink: order of parts, speed, pause,
  seek, `pause_at`, errors, Opus refused) and 2 performance budgets (`tests/perf_budgets.rs`: a folder of 500 chapters, a
  minute stretched).
* `crates/bookx-audiobooks`: 8 unit tests (catalogue import, own vs linked, zip, cache, the e-book link both ways, `Progress`).
* `src/audiobook.rs`: 9 unit tests (resume, speed and bookmarks surviving a restart, sleep timer, end of chapter, statistics,
  chapter buttons, progress texts, labels).
* `build-aux/ui-tests-audiobook.sh`: 12 Broadway scenarios (`audio_*`): import of a folder, an M4B and a zip, filters,
  player controls, speed clamps, sleep timers, bookmarks, resume, statistics, finishing, unplayable Opus, a11y/icons, 900x600.
* `build-aux/session/scenarios_audiobook.py`: 3 real-session scenarios (real double click, space, arrows, page keys, menus,
  Escape; MPRIS over the session bus; dark 900x600) with screenshots.

## Mini player (issue #63)

* **One session, several views.** `ui/audiobook_player.rs` keeps the session (`Inner`: the `Listening`, the clock, MPRIS);
  `Session` is a handle to it that the bars subscribe to (`MiniState` on every refresh). The rules are pure functions in
  `src/mini_player.rs` (when a bar shows, which parts a width drops, what starting a book does, when the audio is gone).
  The widgets are `ui/mini_player.rs`: a registry of docked windows (`dock()`), one `Bar` per window.
* **Where it docks.** `app.rs` wraps the toast overlay of the main window in a vertical box with a row for the bar
  (`mini_player::dock`), so the bar is under every library view and under the reader and takes its own height. The editor is
  a separate `adw::Window`, so it calls `dock` too and gets its own bar bound to the same session (`Host::Editor`: it stays
  while a session exists; the main window's bar is hidden while the full player page is open).
* **Minimising** pops the page from the navigation view with `audio_minimising` set, so `AudioPopped` keeps the session
  (`audio_min`); expanding pushes the same page again. Every pop of the page (back arrow, Escape, Ctrl+M) minimises; only *Close* (header button of the page, the bar's Close, `Action::Close`) sets `audio_closing` first so that `AudioPopped` ends the session. The back arrow used to stop playback; the owner changed that ("clicking on the player brings back the view, clicking back minimises").
* **The bar is the button.** A `GestureClick` on the bar opens the full player unless `opens_player` finds a button, menu button, range or popover between the hit widget and the bar; the bar is focusable (Enter/Space on the bar itself, not on a focused button) and has a pointer cursor and a hover tint. There is no Open button any more.
* **Seek icons** are `media-seek-backward-symbolic` / `media-seek-forward-symbolic` (stock Adwaita, with RTL variants) in the bar and in the full player; the tooltips keep the numbers.
* **Centred player and cover.** The block of the full player is `valign=Center` in its scrolled window (a short window scrolls). The generated cover of a book without a picture used a `CenterBox` that gave the title its smallest width (a column of syllables, hyphenated by Pango); it is a vertical box with a headphones glyph now. `audio:layout` measures both.
* **One generated cover.** `covers::placeholder_card` / `placeholder_spec` (pure, unit tested) paint a book without a picture in the Home card and the details panel (the grid and the player have their own labels on the same colour class). The Home card's dev line has `cover=picture|placeholder|none` and `actions=…`. The Devices send list and the 16–40 px thumbnails keep the plain colour. *Play from Start* is `audiobook::from_start_label`.
* Audiobooks of their own say *Play* where books say *Read* (`audiobook::primary_action_label`, `open_action_label`): details button, selection bar, context menu; the banner kicker says *Continue listening*.
* **Narrow widths** use an `adw::BreakpointBin` in `sp` (so large text drops parts earlier). libadwaita applies only the
  last matching breakpoint, so each breakpoint hides its part and every part before it.
* Starting the book in the bar expands; another book replaces it (`play_request`). The book's presence and its files are
  checked about every five seconds and when the library changes; if gone the bar closes with a toast.
* Caveats: the bar stays in a fullscreen reader (not hidden); the main window's smallest width is about 490 px (the
  library's own minimum), so the last collapse levels show only at large text there; the wiki pictures of the bar (library, editor, narrow window)
  were taken in a real GNOME Shell/Wayland session (`_wiki_audiobook_bar*` in `build-aux/session/scenarios_wiki_abs.py`, light and dark), the bar
  was not compared with another player's bar and not photographed in a fullscreen reader; nothing was heard on a real sound card.

## Caveats and not done

* **Nothing was heard on a real sound card.** The tests use the null sink, the memory sink and decode checks; the command-line
  player path (`pacat`/`pw-cat`) is a pipe whose arguments are unit tested, and its start/stop was not listened to. Real
  hardware check needed: play a book through PipeWire, pause/resume (the player is killed and restarted), 3x speed, the end of
  a part (gapless between parts is by continuous writing; there may be a click if the sink restarts at a rate change).
* **Opus** (`.opus`) is imported and listed but not played (Symphonia 0.5/0.6 have no Opus decoder). A pure-Rust Opus decoder
  would be a separate dependency decision.
* **Media keys:** MPRIS Play/Pause/Next/Previous work (tested over D-Bus); seeking and the position property are not exposed
  (`CanSeek` false). The real-session sandbox has no media-keys daemon, so the physical key could not be tested there.
* **Sync of the position** to other devices: nothing generic exists. KOSync is for e-book positions (xpath/percentage of an
  EPUB) and is not extended; the place is only local (catalogue + state file). Documented in the wiki.
* **One place for e-book and audiobook** (wave 11): `bookx_audio::link` maps positions (chapters with the same title are anchors, linear interpolation in between,
  share of text by spine item size); *Continue in Audiobook* / *Continue Reading* rows in the details panel (`src/audiobook.rs`: `continue_in_audiobook`, `continue_reading`).
  Manual, not automatic; weights are file sizes (images, markup count), so the match is rough without titles.
* **Opus: still not played.** No Opus decoder is in `Cargo.lock` (Symphonia 0.5 has none); adding one (`libopus` binding = C code and unsafe, or an unvetted pure-Rust crate) is a dependency decision left to the owner.
* **Position sync** to other devices: not built; the `/bookx` protocol carries e-book positions only. The local place (state file + catalogue) is the single source.
* No fade-out for the sleep timer, no per-chapter speed, no "trim silence", no volume boost, no equaliser.
* The details panel's *Play in Bookx* loads the cached scan on the UI thread; a first load of a linked folder of hundreds of
  files without a cache scans on the UI thread (about 0.1 s for 500 WAV parts, more for MP3 files without a Xing header).
* `bookx-cli library add` imports audio since phase 0 step 5 (the same importer as `Add Audiobook`).
* A library moved to another machine keeps links to audio paths of the old one (the same as Linked layout books).
* MP4 chapter text tracks with 32-bit offsets and `co64` are read; QuickTime chapters of the `tx3g` kind with styled text are
  read as plain text (the style atoms are ignored).
* AAC priming (encoder delay) is not trimmed unless the file declares it (gapless metadata): up to ~50 ms of silence at the
  start of a part.

## Audiobookshelf work, phase 0 (issue #64, `docs/audiobookshelf-research.md`)

Goal: everything about audiobook data in GTK-free crates so `bookx-cli serve` can serve audiobooks later. Nothing user-visible.

* Step 1 (done): `crates/bookx-audiobooks` (`#![forbid(unsafe_code)]`) holds the catalogue side moved out of `src/audiobook.rs`:
  `MARKER`, `key_of`, `is_audiobook`/`is_own`/`audio_path`, `metadata_of`, `prepare`/`after_import`/`import_now`, `load`/`Loaded`
  (the scan cache under a `data` folder that the caller passes), the e-book link (`text_chapters`, `ebook_to_audio_ms`,
  `audio_to_ebook`, `continue_in_audiobook`, `continue_reading`) and `Progress` (with the new `Progress::of`). The app re-exports
  them. `Listening`, the labels (`trf`/`N_`) and the player page stay in the app. `src/audiobook_link.rs` (pairing with e-books)
  was **not** moved: its undo labels use the app's translations and the server does not need it yet.
* Step 2 (done): `ListenStore` (+ `ListenState`, `ListenBookmark`, `ListenSession`, caps) added **additively** to
  `bookx-core/src/contracts.rs`; schema v11 in `bookx-store` (`listen.rs`) creates `audio_state`, `audio_bookmark`,
  `audio_session`, `audio_part`, `audio_chapter`, `abs_token` and implements the trait. The migration only adds empty tables
  (one transaction, the usual pre-update copy `*.pre-v10-<time>` and check); it does not read the old JSON state files (the store
  does not know the app's config folder): importing them is step 3. Decisions: no foreign key to `books` (a rewritten or
  removed book row never takes a listener's place with it); `audio_session` is keyed by `(user, id)` rather than `id` alone,
  so one user cannot overwrite another's session by guessing an id; user, ids, device and source are capped at 256 bytes,
  notes at 2000 characters, 1000 bookmarks per user and book; a non-finite speed is stored as 1.0. `audio_part`,
  `audio_chapter` and `abs_token` have no code yet (the token trait comes with the server auth). Tests:
  `crates/bookx-store/tests/listen_migration.rs` (v10 library keeps books, search indexes and state files; one copy; rollback
  on failure; second open does nothing; a newer database is refused) and unit tests in `listen.rs`.
* Step 3 (done): `bookx_audiobooks::listen` (`load_state`, `save_state`, `import_json_states`). The database is the **only** place
  where the place of a listener lives (owner decision: no per-book JSON for data): `Listening` reads and writes position, speed,
  finished and bookmarks through `ListenStore` and writes no file. A write of an identical position, speed and finished flag
  keeps the stored `updated_ms` (no ping-pong between devices); bookmarks the state no longer lists are removed from the table, a
  position is never deleted. `continue_in_audiobook` / `continue_reading` take the store. A downgrade is not served by a second
  copy of the data: an older Bookx refuses the v11 database, and the way back is the pre-update copy `bookx-library.db.pre-v10-…`
  plus the files as they were.
  **One-time import** (worker thread at start-up and on a library switch, `Shared::start_listen_import`): every
  `<hash>.state.json` of an audiobook of the library whose book has no row in `audio_state` is written into the tables, **then**
  renamed to `<hash>.state.json.migrated` (import first, rename after: a crash in between is finished by the next start; same
  pattern as `bookx-library.json.migrated`). A row that exists is never overwritten (the file is only renamed). A name that is
  taken gets `.migrated.2`, `.3`…; nothing is overwritten or deleted, so the `.migrated` files can be deleted by hand once
  you are happy, or kept. A damaged or oversized file, or a file that no book of the library claims (the book was removed, or
  belongs to another library), is **left untouched** and named in the log (`tracing`); a file whose book could not be written is
  tried again next start. Two books with the same audio share one file: both get the place. Tests: unit tests in `listen.rs`
  (import then rename, crash between the two, existing row kept, damaged, blank, unclaimed, taken name, full set of names,
  failing store, shared file), `Listening` keeps the place only in the store and no `.state.json` appears (`audiobook.rs`), UI
  scenarios `audio_state_tables` and `audio_state_import`.
* Step 4 (done): `bookx_audiobooks::listing` (`entries`, `bookmarks`: the audiobooks of a library as plain `Entry` data with the
  listener's `ListenState`, progress and chapter; read only) and `bookx-cli audiobooks list|progress [ID] [--user U] [--json]
  [--data-dir D]` (`crates/bookx-cli/src/audiobooks.rs`, tests `crates/bookx-cli/tests/audiobooks.rs`, wiki
  `command-line.md`). `bookx-cli` needs `--data-dir` only for the scan cache; the places come from the library. Not done: the server side.
* Step 5 (done): `bookx-cli library add` imports audio through `bookx_audiobooks::import_with` (one implementation: `prepare` +
  `commit_import` + `after_import`; a duplicate zip's unpacking and a book whose audio could not be linked are cleaned up) and
  `bookx_audiobooks::discover` (which paths of a folder are books and which one audiobook, see `wiki/docs/command-line.md`). The
  app's drop handler keeps its own, simpler rule (a folder with e-books below it is only e-books); the CLI additionally imports a
  chapter folder next to e-books as an audiobook, as the owner asked. Loose audio next to e-books is reported, not added.
  `library add` got `--data-dir` and `--json` (rows with `path, kind, status, id, error, notes`). Tests:
  `crates/bookx-cli/tests/library_add_audio.rs` (13), `discover.rs` and `import.rs` unit tests.
* Remaining phase 0: the streaming body (step 5, `bookx-serve`, another branch) and the ABS module (step 6, Phase 1); optionally
  later `audio_part`/`audio_chapter` caching in the store and moving `src/audiobook_link.rs` pairing. The streaming body (step 5) is built in `bookx-serve` separately.

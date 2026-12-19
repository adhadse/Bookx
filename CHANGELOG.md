# Changelog

Hand-written, newest first. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the
project uses [semantic versioning](https://semver.org/). `build-aux/release-check.sh` fails when the newest
versioned heading, `Cargo.toml` and the AppStream metainfo disagree.

## [Unreleased]

## [0.14.0] - 2026-12-19

### Added

- **Bookx tells you about updates and installs them.** When Bookx starts (at most once a day) it looks for a newer release on GitHub, and a notice appears above the library. Click **Update**: the download runs as a background job (with a Cancel button), is checked against the release's signed checksums (the Sigstore signature of the release workflow), and Bookx then asks before it closes or installs anything. A tarball, the Windows zip and the macOS app replace their own folder and open again; a `.deb` or `.rpm` is installed through the system's package service (it asks for your password); a Flatpak bundle opens in the system installer; Arch (AUR), builds from source and Intel Macs get the release page. *Check for Updates* is in the main menu and the command palette. Switch the daily check off in Preferences → General → Updates; Offline mode stops it too.

### Changed

- The Privacy page, the wiki and the list of connections no longer say "no update check": the update check is the one connection Bookx makes without being asked, and it is listed with the others. It sends a plain request for the newest release and nothing else.

## [0.13.1] - 2026-12-15

### Changed

- The library, the reader and the book editor each remember their window size. Opening a book no longer maximises the window: a view you never resized opens at the size of the one before it (issue #153).

### Fixed

- The close, minimise and maximise buttons were missing when you moved them to the left side of the title bar (GNOME Tweaks): the sidebar header bars of the library, the book editor, the PDF reader and the comic reader hid them (issue #153). With the buttons at the start edge (or on a Mac) the library switcher shows only its icon and the search button moves to the main header bar, so the sidebar header is not crowded.

## [0.13.0] - 2026-12-14

Bookx now runs on Windows and macOS as well as Linux. These are the first Windows and macOS downloads: the builds are unsigned, so see the install pages for the one-time steps to open them.

### Added

- The documentation and README present Bookx as an app for Linux, Windows and macOS (not only for GNOME): there are install pages for Windows and macOS (first start, where the data is, Open with, extras such as read aloud voices and spell check dictionaries), a platform support page that lists what differs between the three systems, and Windows and macOS entries in Troubleshooting. Pictures taken on real Windows and macOS systems are in the wiki.

- Releases now carry a Windows zip (`bookx-<version>-windows-x64.zip`) and a Mac app for Apple silicon (`bookx-<version>-macos-arm64.dmg` and `.zip`) next to the Linux files, with the same checksums and signatures. They are not signed with a Windows or Apple publisher certificate yet, so Windows SmartScreen and macOS Gatekeeper ask you to confirm the first start; the install page says how.

- `bookx-cli audio-check` plays a generated tone through read aloud and the audiobook player (a virtual output by default, `--device` for your speakers) and says what reached the output, or that there is no sound device.

### Security

These were found in an independent review of the Windows and macOS builds before the first Windows and macOS release, so
they affect nobody who runs a released version; the Linux builds are only touched where noted.

- **Windows: a crafted `bookx://` link could start Bookx with extra instructions.** A link such as `bookx://x" --doc "\\server\share\a.epub`, opened from a mail, a chat or a `.url` file, could make Bookx import and open a file of the attacker's choosing (and contact that server). A start that carries a `bookx://` link now only opens that link and ignores everything else, and the registered link command is `bookx.exe --link "%1"`. If you ran `Register-FileTypes.cmd` of a test build, run it again.
- **A damaged or hostile audio file could use gigabytes of memory.** A 4 KB WAV file that says its sample rate is 1 Hz made the player allocate 3 GB for a single piece of sound on Windows and macOS. Audio files whose header claims a sample rate outside 4 kHz to 768 kHz or more than 32 channels are refused with an error, the converter works in small pieces, and the playback buffer has a fixed upper size.
- **Windows: a hostile library catalogue could make your PC contact another computer.** A restored backup, a shared library or an imported Calibre database that listed a book at `\\server\share\x.epub` (or a device such as `CON.epub`, or a hidden stream `a.epub:x`) made Bookx's built-in server open it, so Windows sent your sign-in details to that server. Such paths are refused now; only files on a local drive are served as linked files. The Calibre import also refuses device names and `:` in file names on Windows.
- **Windows: another account on the same PC could stop a second Bookx from reaching the open one.** The hand-over between two Bookx programs now has a deadline per connection and serves several connections at a time, uses HMAC-SHA256, and the open Bookx has to prove it knows the shared secret before a request is sent (so a stale file whose port another program now uses sees nothing), and a recorded request cannot be replayed.
- **Windows: read aloud no longer searches `PATH` or `C:\msys64` for `espeak-ng.exe`**, only the copy that comes with Bookx and the official installer folders.
- **Windows: OneDrive and Dropbox "files on demand" books are served** by the built-in server (they were refused as if they were links); the error message now says to keep the file on the computer.
- **Releases:** the Windows, macOS and Flatpak builds that are signed or attested are built without a restored build cache.

### Fixed

- On a Mac the Keyboard Shortcuts window now shows the Command key (⌘) instead of Control (^), like the menus.
- On a Mac, Deep Check now says KOReader has no build for this system instead of downloading KOReader's Linux program that cannot run there.

## [0.12.0] - 2026-12-05

The first release without the beta label. Books with their own style render much closer to other readers.

### Changed

- Releases no longer carry a `-beta` suffix: tags and versions are plain `vX.Y.Z` from 0.12.0 (the numbers stay 0.x). Bookx is no longer labelled beta: the README and wiki banners, the one-time "Thanks for trying the Bookx beta" notice in the library, the "Beta" tag and note in About, and the beta wording of Report a Problem and of the issue report header are gone. Old `-beta.N` tags stay valid for the release tooling.
### Fixed

- **The book's own style, issue #120.** Books that mark the pages of their print edition and colour their notes now look as their CSS says:
  - An EPUB's pages are read as XHTML: `<span class="pbm"/>` is an empty element. Before, it stayed open and everything after it up to the end of the paragraph became its content.
  - **Colours**: `hsl()`, `hsla()` and all CSS colour names, `currentColor`, `!important`, and `@media (prefers-color-scheme: dark)` (a dark page gets the book's dark colours, light and sepia pages its normal ones). With the **Theme** colours the book's accent colours (note references, page numbers, coloured words) are kept when they have a contrast of at least 4.5 : 1 with your page; the page and the body text keep the theme. **Original** uses all the book's colours, **Custom** none.
  - `::before` and `::after` with `content` (a string, `attr()`, quotation marks), for example the bar at a page break.
  - A short element with `float: right` or `left` (a print page number) is drawn in the margin beside its line instead of inside the sentence.
  - `margin: auto` centres a table (row by row) and a block with a `width`.

  See *Reading → The book's own style* in the wiki for what is and is not drawn.

## [0.11.0-beta.1] - 2026-12-03

Three fixes from user reports: WebDAV address check, margins in scroll mode, and OPDS for books linked from a Calibre library.

### Fixed

- The OPDS server and web page now serve books and covers that are linked from a Calibre library outside the library folder (issue #73): they answered "not found", so apps showed no covers and could not download. Covers also carry a cache header, and the error says when a drive may be disconnected.
- **WebDAV (Nextcloud) address "that is not a web address: relative URL without a base"** (#69). Typing the address and pressing **Check Connection** without pressing Enter used to check an empty address, so a correct address was refused. The fields are now stored when the check starts. An address typed without `https://` gets it added, and the messages for a wrong address say what is wrong and show an example.
- The **Margins** setting now works in single column and scroll mode on a wide window: the readable-width cap no longer hides it (issue #98).

## [0.10.1-beta.1] - 2026-12-02

Fixes from the first phone reports on the Audiobookshelf server: covers, and the official app asking for the password again.

### Fixed

- **Audiobookshelf-compatible server, first report from phones** (#64). **Covers now show in the Audiobookshelf app, Voice and Storii**: they ask for covers without a token (as Audiobookshelf allows), and Bookx
  wanted a login for them; Lissen, which sends one, already worked. **The Audiobookshelf app no longer asks for the password every time it starts**: it took its stored login for an old-style one because
  Bookx put the access token itself in `user.token`, where Audiobookshelf puts the account's permanent token. The diagnostics (*About* → *Copy Diagnostics*) now say why a request was refused
  (`expired-token`, `ended-login`, `bad-login`, ...) without anything that identifies you. The first phone evidence is recorded in `docs/audiobookshelf-compat.md`.

## [0.10.0-beta.1] - 2026-12-01

The Audiobookshelf-compatible server is complete, and every Bookx service works on one address and behind a reverse proxy.

### Added

- **Audiobookshelf-compatible server: live updates and downloads** (#64, beta). Apps that keep a live connection (Socket.IO, over WebSocket or long polling:
  Music Assistant, the Python client, the apps' cloud icon) now get it: they are told when your place or bookmarks change on another device, when a session ends.
  The apps can also download a whole book as one zip (`/api/items/:id/download`, up to 4 GiB), a playing session's tracks can be fetched without a login by a
  cast device (`/public/session/:id/track/:index`), and the apps' "scan" buttons answer instead of failing. Limits: 4 live connections per account, 1 MiB per message.
- **Audiobookshelf-compatible server: the phone checklist and the compatibility table** (#64). `docs/audiobookshelf-manual-test.md` lists what to try with Voice, the Audiobookshelf app, Lissen, KOReader and Music Assistant before a release, and the table of clients and routes is complete up to playlists, statistics and e-books. No phone app has been run yet.
- **Listening statistics now live in the library's database** (schema 13). The *Listening* numbers of the statistics window used to be in a file, `listening.json`, next to your
  settings; Bookx reads it once at start-up, moves it into the library (so it is part of backups and travels with the library) and renames the old file `listening.json.migrated`; nothing
  is deleted. The apps of the Audiobookshelf-compatible server now get their own *listening stats* and *sessions* screens from what they played.
- **Audiobookshelf-compatible server: playlists, logins from the command line** (#64, beta). Playlists made in an app are kept in the library, per account, and the
  reader's place of an e-book (`ebookLocation`) survives a restart. `bookx-cli abs tokens list|revoke` shows and ends the logins of the apps; `--abs-max-streams` and
  `--abs-compat-version` are new options of `serve --abs`. The library database is updated to version 12 (a copy of the old one is kept first).
- **Audiobookshelf-compatible server: audiobooks linked to e-books** (#64, beta). A new switch, *Audiobooks linked to e-books* (Preferences → Sync, or
  `bookx-cli serve --abs --abs-linked`), also shows the audiobooks that are linked to an e-book, with the e-book file: the KOReader plugin *audiobookshelfbridge*
  lists those books and downloads the EPUB, and where the e-book reader is and where you listen follow each other (`ebookProgress`). Off until you switch it on.
- **Audiobookshelf-compatible server: series, collections and a fuller home screen** (#64, beta). The apps now list your series (from each book's series name and
  number), your tags as collections, *Continue Series* and *Recent Series* shelves, and search finds authors, narrators, series and tags.

## [0.9.0-beta.1] - 2026-11-30

Deep Check from the command line, and the Audiobookshelf page tells you what to type in the app.

### Added

- **Every service on one address, behind a reverse proxy** (tested): OPDS, the web page and client, downloads, KOReader sync and notes and the Audiobookshelf-compatible API
  answer on one port without colliding, and each works behind nginx, Caddy, HAProxy, Traefik and Apache, at the root or under a sub-path, with or without TLS at the proxy. The
  [reverse-proxy guide](https://bookx.adhadse.com/reverse-proxy/) is rewritten with the tested configurations, a services and route table, WebSocket, streaming and firewall notes and a
  troubleshooting table.
- `X-Forwarded-Prefix` from a trusted proxy sets the sub-path of the links (an explicit `--public-prefix` still wins); `X-Forwarded-Host` from a trusted proxy is checked like `Host`.
- `bookx-cli serve --public-url https://books.example.com` prints the addresses to give to other devices; `bookx-cli mcp --http … --trusted-proxy ADDR` counts wrong tokens per client behind a proxy.
- **Public address in the app:** Preferences → Sync → Advanced has a *Public address*; with it (or a trusted proxy and a host name) the address rows and QR codes show the public address first.
- **Deep Check: will this book open on my e-reader?** (`bookx-cli check --deep`): the book is opened in KOReader's text
  engine (crengine) in a separate program with a hard time limit, and when it hangs, crashes or is very slow, Bookx searches
  for the reason by removing parts of a copy (first which kind of file, then which file, then which style rule or element)
  until the problem disappears. It says in plain words what matters and where it is used ("Removing the font … fixes it,
  referenced from page_styles.css line 5"), `--fix OUT.epub` writes a repaired copy and tests it again on the same engine,
  and results are remembered by file content and engine version. KOReader is downloaded on demand (about 30 MB, pinned
  version, checked against a built-in fingerprint) into the cache folder; the test program runs without network and
  without access to your files when `bubblewrap` is installed, and is always stopped completely. New crate
  `bookx-probe`; see the wiki page *Deep Check*. Running it from *Send to Device* follows.
- **`bookx-cli deep-check install-engine | status | uninstall`**: download the KOReader engine ahead of time (about 30 MB, progress,
  checksum), see where it is and how much space it takes, or remove it. KOReader is never part of a Bookx package; a release check
  (`build-aux/check-no-engine.sh`) fails when a Flatpak, deb, rpm, tarball or packaging file contains or mentions it.
- A font or style rule that Deep Check found harmful earlier is flagged by a plain `bookx-cli check` instantly.
- Privacy page: the one-time KOReader download from github.com is listed.

### Fixed

- Bookx removes `X-Forwarded-*` and `Forwarded` headers from every peer that is not a trusted proxy before it reads a request.
- A sub-path can no longer be named like a service (`/api`, `/app`, `/users`, …): the prefix and the service would have answered the same path.
- `/app` without a slash redirects to `/app/` (relative, so it keeps the proxy's prefix); its page no longer loads its files from outside the app.
- `HEAD` on the Audiobookshelf routes reports the length of the `GET`.
- A trusted proxy is no longer held to the limit of 32 connections per address (every client of the proxy has its address); the total of 64 still applies.
- **The Audiobookshelf page now says what to type in the app.** Under the address it shows the **User name** (`bookx`) and the
  **Password** (**Show**, **Copy**, **Change** that jumps to the field under Advanced), lists the other logins, and the window
  *Accounts and apps* starts with *How to log in*. The QR code is the address only, and says so. Two lines help when an app cannot
  connect: **Connection check** (the server answers its own address, or not), **Last app login** (an app tried and was refused, or
  none tried), and a note when the firewall (firewalld) does not list the port. The wiki page has the steps with the on-screen names,
  what each app calls its fields, and a troubleshooting section for the first login.

## [0.8.0-beta.1] - 2026-11-29

An Audiobookshelf-compatible server, books for a Kobo go where Kobo wants them, and large downloads that resume.

### Added

- **Audiobookshelf-compatible server** (#64, beta): Bookx can now act as a server for the Audiobookshelf apps (Voice, the official
  Audiobookshelf app, Lissen, KOReader's audiobook plugin, Home Assistant and Music Assistant). It is **off until you switch it on**:
  *Preferences → Sync → Audiobookshelf-compatible server* (address, QR code, the apps that are logged in and a button to log them out), or
  `bookx-cli serve --abs`. The apps log in with a Bookx account, see your imported audiobooks with covers and chapters, stream the
  audio (ranges, seeking, downloads) and keep your place and bookmarks, in the same place as the Bookx player: the account `bookx` is you at
  this computer, so the phone and the desktop continue each other (the newest place wins, an old offline upload never moves it back).
  Accounts limited to collections see only those books. Tokens are random, kept only as a hash, expire (1 hour; refresh 30 days,
  replaced on every use) and can be revoked; a login that never expires, for older apps, is opt-in per account. Without HTTPS the command
  line refuses any address other than this computer unless you add `--allow-cleartext`. Not supported yet: live updates between
  devices (Socket.IO), the Audiobookshelf web interface, transcoding, series and collections. New wiki page *Audiobookshelf apps*.
- **`bookx-cli library add` adds audiobooks**: a folder of chapters (also with `CD1`/`CD2` inside), an audio file or a zip
  becomes one audiobook, exactly as *Add Audiobook* in the app does; a folder with e-books and a chapter folder imports both;
  `--data-dir` and `--json` are new.
- **`bookx-cli audiobooks list` and `audiobooks progress`**: list the audiobooks of a library and where the listener stopped
  (`--json`, `--user`), read only.


### Changed

- **Books sent to a Kobo go to the top level of the drive**, not into a `Bookx` folder: that is where Kobo's own help
  says to put books, so they show up directly in *My Books* (and in KOReader's home folder) instead of as a folder.
  Books an earlier version put in `Bookx` are not moved and are still listed in the Devices window; the wiki says how
  to move them. Write `Bookx` in *Folder on the device* to keep using that folder. The default folder of every kind of
  reader was looked up again and written down; Kindle (`documents`), PocketBook, Tolino, Boox and other readers
  (`Books`) are unchanged.

- **Where an audiobook keeps your place:** position, speed, finished and bookmarks are now stored in the library database
  (backups and a copied library carry them) instead of one small file per book in Bookx's settings folder. On the first start the
  old files (`~/.config/bookx/audiobooks/*.state.json`) are imported and renamed to `*.state.json.migrated`; nothing is deleted,
  and you can delete the `.migrated` files once you have seen that your places are there. A file that cannot be read is left as
  it is. The library database moves to schema version 11 (a copy of the old one, `bookx-library.db.pre-v10-…`, is kept first);
  an older Bookx refuses it.

- **Large downloads are streamed and can resume.** The Bookx server (OPDS, web page, `bookx-cli serve`) no longer loads a
  whole file into memory to send it: books and covers are read in small pieces as the device or app takes them, so any
  size works with flat memory. Interrupted downloads continue where they stopped (HTTP `Range`, `If-Range`), and
  readers that revalidate get `304 Not Modified`. At most 64 large files (over 1 MiB) are sent at once (16 per client address); the rest are
  asked to try again. A `Range` header that is malformed or lists several ranges is ignored (the whole file is sent)
  instead of answered with an error.


### Fixed

- **Folder on the device** (Devices → Settings): `/` (or `.`) now means the top level of the device and is kept, for
  any kind of reader. Before, `/` was dropped and `.` was refused, which also stopped the other settings in the window
  (format, template, shelf, the other folders) from being saved. A wrong folder is marked and keeps its last good value
  instead. The rows are also saved when you press Enter, leave a row, change page or close the window.

## [0.7.0-beta.1] - 2026-11-29

A mini player for audiobooks, a library that no longer gets stuck read-only in the Flatpak, and a clearer Library Health.

### Added

- **Mini player for audiobooks** (#63): the back arrow of the audiobook player (or ++escape++, ++ctrl+m++) turns the
  player into a small bar at the bottom of the window and playback goes on. The bar stays while you browse the library,
  Notes & Highlights, Online Catalogues and Devices, read another book or work in the editor. It shows the cover, title
  and chapter, previous chapter, back, play/pause, forward, next chapter, a thin progress line you can click or drag, the
  time listened and left, speed, volume and *Close*. Click anywhere on the bar that is not a control to bring the
  player back. It gets out of the way on narrow windows and at large text. *Close* in the player (and in the bar) stops
  playback and saves your place. The seek buttons are icons now, in the bar and in the player.


### Changed

- **Library Health says what needs attention.** The number on the sidebar's Library Health row now has a tooltip that names
  what it counts ("3 items need attention: weak metadata, duplicates"). Inside the window, the list of pages shows the
  same kind of number next to Needs Attention, Duplicates and Editions, and the Health page starts with an *Attention*
  group with one row per kind that leads to the page that lists them (or says *Nothing needs attention*). One function
  computes the numbers, so they always agree. The sidebar number now also includes duplicate groups, editions to review
  and identifiers to tidy, not only books with weak metadata.
- The content of the audiobook player is centred in the window.
- Audiobooks say **Play** instead of *Read* (details panel, selection bar, context menu), and the home card says
  *Continue listening*.


### Fixed

- **The Devices lists and the annotation History tick books with the library's round check mark.** The lists of books
  to send and books on the device (grid and list) and the History window had the square default check box; they now look
  like the check marks on the library's covers. Check boxes that are options in a dialog stay square.
- **The audiobook (headphones) badge no longer covers the selection check mark.** On the cover tiles the badge now sits
  in the top corner, in a row with the star of a favourite, and the check mark keeps the bottom corner (mirrored in
  right-to-left layouts).
- **Fetch Metadata in Library Health is a normal button again.** On the Needs Attention page it was a large pill in the
  header of its group; it is now the button of a row, as tall as *Check Now* and centred in the row. The buttons in the
  headers of the other groups of that page (*Show in Library*, *Cancel*, *Clean Up*) and of the series window are centred too.
- A book without a picture (an audiobook whose files carry no cover) showed an empty rectangle on the Home card and in the details panel. Both now show the generated cover of the grid: title and author in words, with headphones for an audiobook. The card says *Play from Start* for an audiobook.
- A generated cover of an audiobook without a picture in the player shows its title in words across the card instead of one syllable per line.
- **A Flatpak Bookx could open the library read-only for good, so nothing could be imported or changed.** The library lock
  named the Bookx process by number, and inside a Flatpak every Bookx has the same number; after an update or a kill the
  next start took the leftover lock for another running Bookx. The lock is now the operating system's file lock, which
  ends with its process, whatever its number.
- A library that is open read-only now says so in a banner on the library itself (it was only in Library Health), a
  refused import says why instead of "1 failed", and a failed import no longer writes the whole book into the log.

## [0.6.0-beta.1] - 2026-11-28

E-readers are recognised by what they are, and you choose where books are sent.

### Added

- **Folder on the device** (Devices window → Settings): choose where *Send to Device* puts books for each kind of reader,
  for example `koreader/books` on a Kindle whose KOReader home is not `documents` (#60).

### Fixed

- A USB stick with a `Books` folder or a Calibre library no longer shows up as an e-reader (#58). Bookx recognises
  e-readers by their hardware (USB ids and the names the device reports), not by folder names. Sticks and other drives
  are only listed under *Other drives* in the Devices window, never in the library, where *Use as an e-reader* lets you
  choose one yourself (and *Stop using as an e-reader* undoes it).
- A reader's SD card is now offered as extra storage under its reader, for example *Nook, memory card (SDHC)*, and can
  be chosen in Send to Device (#57).
- The Devices window and the device button no longer freeze the window while Bookx looks for devices (#57).

### Changed

- `bookx-cli device-check` shows the hardware facts and says clearly when a drive is not an identified e-reader.

## [0.5.0-beta.1] - 2026-11-24

Online Catalogues work again.

### Fixed
- **Online Catalogues: Standard Ebooks never loaded.** It now gives its catalogue only to Patrons Circle members and
  answers 401; Bookx had no way to sign in to the built-in catalogues and showed a bare "HTTP error 401". The page now
  explains it and offers **Sign In** (email address of the membership as user name, empty password, kept in the keyring).
  Errors of every catalogue are in words: sign-in needed or refused, address not found, server down for maintenance
  (Project Gutenberg was, at the time of writing), no answer in time. Project Gutenberg's address is now
  `www.gutenberg.org`.

## [0.4.0-beta.1] - 2026-11-24

Starts the 0.4 line: a much richer problem report, and sync that works with servers that match books by file content.

### Added
- **Report a Problem tells us what went wrong.** It starts with a *Summary and suspected area* (what failed last, in which
  feature, how serious, what to try), then the recent operations of every feature (import, conversion, devices, sync,
  backups, read aloud, search, the reader and more) with their outcome, recent problems grouped with counts instead of
  60 KB of repeated warnings, and facts about the system: Flatpak sandbox, the library folder's file system and free
  space (as classes), the sync client and the helper programs. It is reachable from the Sync window, the Devices window and
  the reader and editor menus, which put that area first.
- **Privacy:** no titles, authors, file names, paths, host names or user-chosen device names. Server addresses read like
  `http://<ip:private>:30260/api/koreader`. Two switches, both off, add the titles of the books involved and the server host.
  The report is still only made on your computer and you read it before anything is sent.
- `build-aux/triage-report.py` reads a pasted report and names the area and the next questions (for maintainers).

### Fixed
- **Sync with Grimmory and other servers that match books by their file** (issue #49): Bookx used its own re-packed copy of
  an EPUB, and for a PDF the EPUB it converts it to, so the server never knew the book (HTTP 404 on every push). Bookx now
  also remembers the id of the file as it was imported and uses it first. A 404 now says that the server does not know this
  book and what to try. EPUBs imported by an earlier version have to be added again from the server.

## [0.3.0-beta.3] - 2026-11-23

### Added
- **Annotation history:** every change to a highlight, note or bookmark is remembered, whoever made it (you, an e-reader
  sync, an import). *History* (reader Notes tab, library Notes view, a book's menu) lists them by day with **Restore**,
  multi-select, search and filters. After a sync removes annotations a message says so with **Undo**. A restored highlight
  is not deleted by the next sync. Kept at least 90 days and 500 changes; local, and included in library backups.
- **Device names:** e-readers that report a model code now show their product name (about 50 Boox models, Kobo, Kindle,
  PocketBook, reMarkable), and a device can be renamed in Devices.
- The Sync window, Preferences and the empty library say plainly that sync never copies or deletes books.
- Library updates: before the database is upgraded Bookx keeps a copy (`bookx-library.db.pre-v<N>-<time>`, the newest two),
  checks the result afterwards, and does not start when the copy cannot be made.

### Changed
- The library database is upgraded to schema version 10 (the history table). It happens by itself on first start; an older
  Bookx will not open it, use the copy to go back.
- Rust 2024 edition; the downloads badge in the README; the wiki has screen-recorded videos for read aloud, speed reading
  and the reading ruler; the internal docs were sorted into `docs/archive` and `docs/outdated`.

### Fixed
- Library keys (F9 sidebar, Ctrl+A, Ctrl+F, Ctrl+O, ...) did nothing on the first start of a beta version until you
  clicked into the library: the keyboard focus starts on the beta notice above the library, outside the page that owned
  those keys. The notices now carry them too.
- A flaky UI scenario that read the screen before the app had finished (live updates from the e-reader).
- Debian 13, Debian 12 and Ubuntu 24.04 ship a GTK older than 4.20: they are not supported by the native packages (use the
  Flatpak); this is now stated on the install page.

## [0.3.0-beta.2] - 2026-11-23

### Fixed
- The packages of 0.3.0-beta.1 were built on Fedora 45 and ran only there (glibc 2.44, OpenSSL 4 in the .rpm
  requirements). They are now built on Fedora 43 (glibc 2.42), the .rpm lists only the packages it needs, and the .deb
  requires glibc 2.42.

### Added
- The release pipeline installs the .deb, .rpm and tarball on Fedora 43/44/45, Ubuntu 25.10/26.04, Debian testing and
  Arch and starts the app before it publishes (`build-aux/distro-matrix.sh`).

## [0.3.0-beta.1] - 2026-11-22

The first beta of 0.3.0, published on GitHub Releases only. Bugs are expected; please report them.

### Added
- Report a Problem (Main Menu): a readable log report and a GitHub issue; a beta notice in About.

### Changed
- Release files are named `Bookx-<version>-linux-<arch>.<ext>`; docs install from GitHub Releases first.
- The wiki dark theme uses the same fonts as the light one.

Everything below under 0.3.0 is part of this beta.

## [0.3.0] - 2026-11-22

The first public release. Everything since 0.2.0 (waves 5 to 11), grouped by what you see.

### Added
- Library: custom columns; live updates of highlights and progress while a KOReader sync runs; QR code to open the
  OPDS server from a phone; Wallabag read-later; safe mode for a damaged settings folder; French and Hindi translations
  (Spanish and German were already there).
- Reading: more typography settings and reading aids; CBR and DJVU through helper programs when installed.
- Backups: lock, change password and rekey of a backup repository.
- Plugins: a trust sheet before a plugin is enabled (the signature format exists; verification is not built yet).
- Editor: syntax-highlighted code editing (GtkSourceView 5), editor preferences, shortcuts and snippets, structure
  tools, editor plugins (plugin ABI v2, `editor-action`), narration while editing, a Problems panel, a command palette
  (Ctrl+Shift+P) and a Main Menu with Preferences, Keyboard Shortcuts, Help and About.
- Library: responsive header, jobs panel, a secondary Library menu (Reading Statistics, Vocabulary, Reading Trackers,
  Audiobooks, Online Catalogues, news), a configurable sidebar (Recent, Home, Favourites, Notes, shelves, Saved
  Searches), Move to Trash with Undo, Library Health with a sidebar of pages (Health, Duplicates, Editions, Needs
  Attention, Backups, Trash), reading goals, Add Folder with a count.
- Devices: the Devices window with the covers of the books on the device, a connect banner, an *Always sync when
  connected* switch (off by default) and a summary of what moves in which direction before a sync.
- Sync: Bookx sync (extended KOSync) for KOReader over Wi-Fi with a small KOReader plugin for highlights, notes and
  bookmarks (colour and style included); a Sync window and a Sync page in Preferences with a four-step checklist, an
  OPDS server and a web page for other apps, and the server and login remembered across restarts.
- Backups: off-site, incremental and content-addressed backups of the catalogue, book files, covers and notes to a
  folder, drive, network or cloud-drive mount or WebDAV, with encryption, verify after write, retention and restore;
  passwords are kept in the system keyring.
- Reading: read aloud with natural offline voices (Kokoro and Piper) and voice servers, a player card with media keys;
  audiobooks (folders, M4B, MP3, chapters, speed, sleep timer, bookmarks); a comic reader (CBZ/CBT, two-page, webtoon,
  smart zoom, guided view, right-to-left); vertical Japanese and Chinese text with ruby; a reading ruler; selection
  handles; a Footer Statistics dialog and Preferences group; Previous and Next Position buttons; a bookmark key
  (Ctrl+D) and Go to key (Ctrl+L); undo toasts for removed highlights, bookmarks and vocabulary terms.
- Vocabulary: add a term with your own definition without a dictionary, glossary import and export.
- Notes: a Notes view with filters (highlights, notes, bookmarks), import of highlights and bookmarks, and jump to the
  highlight in the book.
- Preferences: twelve pages with one search that also reads choices, an MCP page for AI assistants with token
  confirmation, a Keyboard Shortcuts page with import, export and Reset All (with Undo), section keys
  (Ctrl+Page Down and Ctrl+Page Up).
- Packaging: `.deb` and `.rpm` metadata (`cargo deb`, `cargo generate-rpm`), `build-aux/release-check.sh`
  (`make release-check`), `build-aux/tarball.sh`, release workflow with checksums.
- Plugin compatibility test with golden ABI v1 and v2 plugins; the ABI stability policy is documented in the plugin
  guide.
- Public wiki (Zensical, `bookx.adhadse.com`) and a diagnostics report in About.

### Changed
- The shared library server is called the **OPDS server** everywhere (Preferences → Sync, the Sync window, the wiki);
  the list of catalogues you browse is *Online Catalogues*.
- Bookx sync is for KOReader only; other e-readers sync over USB. The Sync menu entry and the Preferences page are both
  named *Sync*; the endpoint is `/bookx`.
- The main menu of the library, the readers and the editor are real menus (arrow keys, menu roles) and end with
  Preferences, Keyboard Shortcuts, Help and About; no label ends with an ellipsis.
- The Footer Statistics group in Preferences has one switch per item with Move Up and Move Down, and its item names are
  searchable.
- The empty library shows one sentence and one primary button; the list of formats moved into a tooltip.
- Preferences has twelve pages (*Dictionaries* is a page, *Patches* a group of *Extensions*, E-ink mode is in General,
  the AI page is called *MCP*).

### Fixed
- The Sync server, its address and the login were not remembered after a restart.
- Highlight colours and styles synced with KOReader were lost or mixed up; existing notes can be repaired.
- Many dialogs did not fit a 900x600 window with larger text; the audiobook player, every Preferences page and the
  secondary windows are covered by the accessibility audit.
- Controls without an accessible name, untranslated labels and tooltips, informational rows that Tab stopped on.
- Flatpak: media keys during read aloud did not work because the sandbox did not allow the player to own its
  media-player name; the AppStream screenshots pointed at a branch that does not exist.

### Security
- Updated `lettre` to 0.11.24 (six SMTP advisories, RUSTSEC-2026-0560 to 0565).
- **Passwords and tokens are never written in clear text.** Without a system keyring Bookx used to keep them in the
  settings file; now they go to an encrypted password store (`secrets.vault`: Argon2id + ChaCha20-Poly1305, master
  password asked once per start, never saved) or, if you decline, stay in memory until Bookx closes. Passwords an older
  version left in `config.json` (and its copies) are removed on first start, and the settings folder is made private;
  you may have to type them again. The assistant token is no longer written to `mcp.json`.
- Image-bomb limits for comic pages; archive entries with `..` are skipped; the Sync server stores only a one-way hash
  of the account password and throttles repeated failures; passwords live in the system keyring, not the settings file.
- A dependency policy (`deny.toml`, `cargo deny` in CI) and the security model in `docs/security.md`.
- Links in books open only as `http`, `https` or `mailto` (never `data:`, `file:`, `javascript:`, `ftp:`); one function
  (`safe_external_url`) now gates the reader, the PDF reader and the editor help links.
- The read-aloud and audiobook player overrides (`BOOKX_TTS_PLAYER`, `BOOKX_AUDIO_PLAYER`) no longer go through `sh -c`:
  an absolute program path plus arguments, run directly. The built-in players are looked up in system directories only.
- Fetching a URL that came from a feed, book or redirect refuses loopback, private, link-local and cloud-metadata
  addresses (checked on the addresses actually connected to, so redirects and DNS rebinding are covered) unless you
  configured or typed that host (OPDS catalogues and WebDAV on your LAN keep working); at most 5 redirects.
- The library server, sync routes and MCP endpoint check the `Host` header (DNS rebinding) and refuse cross-origin
  browser requests; list another public name with `--allow-host` or `BOOKX_ALLOWED_HOSTS`.
- Hostile files: an element with thousands of attributes, HTML nested tens of thousands deep, `:not(` nested deeply in CSS,
  and plugin manifests with tens of thousands of permissions can no longer hang or crash the app; backup and repository
  files can no longer ask for gigabytes of key derivation.
- Release files are signed with Sigstore cosign (keyless) and have build-provenance attestations; see "Verify your
  download" in the install guide.

## [0.2.0] - 2026-11-11

Complete rewrite on the latest GTK 4, libadwaita and Relm4: a new library, a Rust-only reader and a built-in EPUB
editor.

### Added
- Library: covers or table view, tag browser, Calibre-style search, metadata editing, bulk edits, TXT / Markdown /
  HTML import and export, SQLite catalogue with full-text search, Calibre import, backups.
- Reader: two-column pages, single column or scrolling, light / sepia / dark / black themes, highlights, notes,
  bookmarks, in-book search, read aloud with natural offline voices.
- Editor: file browser, code editor with live preview, find and replace, table-of-contents and spine editing, book
  checker.
- Send books to Kobo, Kindle and other e-readers and bring reading progress and notes back.
- Sandboxed WebAssembly plugins (ABI v1) and user patches.
- MCP server for AI assistants (read-only by default), OPDS and KOReader sync servers.
- Translated into Spanish, German, French and Hindi.
- `bookx://` links and a diagnostics report for bug reports.
- Flatpak manifest (GNOME 50 runtime, offline crates), CI workflow.

[Unreleased]: https://github.com/adhadse/Bookx/compare/v0.14.0...HEAD
[0.14.0]: https://github.com/adhadse/Bookx/releases/tag/v0.14.0
[0.13.1]: https://github.com/adhadse/Bookx/releases/tag/v0.13.1
[0.13.0]: https://github.com/adhadse/Bookx/releases/tag/v0.13.0
[0.12.0]: https://github.com/adhadse/Bookx/releases/tag/v0.12.0
[0.11.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.11.0-beta.1
[0.10.1-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.10.1-beta.1
[0.10.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.10.0-beta.1
[0.9.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.9.0-beta.1
[0.8.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.8.0-beta.1
[0.7.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.7.0-beta.1
[0.6.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.6.0-beta.1
[0.5.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.5.0-beta.1
[0.4.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.4.0-beta.1
[0.3.0-beta.3]: https://github.com/adhadse/Bookx/releases/tag/v0.3.0-beta.3
[0.3.0-beta.2]: https://github.com/adhadse/Bookx/releases/tag/v0.3.0-beta.2
[0.3.0-beta.1]: https://github.com/adhadse/Bookx/releases/tag/v0.3.0-beta.1
[0.3.0]: https://github.com/adhadse/Bookx/releases/tag/v0.3.0
[0.2.0]: https://github.com/adhadse/Bookx/releases/tag/v0.2.0

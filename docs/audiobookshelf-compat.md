# Audiobookshelf-compatible server: what works with which client

Status page for the Audiobookshelf-compatible API of Bookx (issue #64; design in `docs/audiobookshelf-research.md`).
It says what has been **verified, and how**, and what has not. Bookx is not Audiobookshelf: it implements the part of
the protocol that audio clients use and reports the compatibility version `2.38.0` (`abs::COMPAT_VERSION`; clients need at
least 2.26.0, the release that introduced access and refresh tokens).

Verification levels used below:

* **replay**: the recorded answer of a real Audiobookshelf 2.38.0 (`docs/audiobookshelf-captures/`) is compared with Bookx's answer
  (`crates/bookx-serve/tests/abs_conformance.rs`): status, kind of body, and every recorded field present with the same JSON type.
* **fake**: a Rust test replays the call sequence of a client against an in-process server.
* **external**: the real third-party client code runs against `bookx-cli serve --abs` (`crates/bookx-cli/tests/abs_external.rs`,
  `build-aux/abs-client-smoke.py` with `aioaudiobookshelf` 0.2.2, `build-aux/abs-koreader-probe.lua`).
* **device**: not verified on a phone. **Nothing in this file has been run on Android or iOS.**

## Step 1: login and tokens (this change)

| Route | Replay | Fake | External | Notes |
|---|---|---|---|---|
| `GET /ping`, `GET /status` | yes | yes | aioaudiobookshelf | `serverVersion` 2.38.0, `app: "audiobookshelf"`, `authMethods: ["local"]`, extra `implementation: "bookx"` |
| `POST /login` | yes | yes | aioaudiobookshelf | JSON body; `x-return-tokens: true` or not; 400 for a bad body, 401 for wrong credentials |
| `POST /auth/refresh` | yes | yes | not yet (aioaudiobookshelf refreshes only after 1 h) | `x-refresh-token` header or `{"refreshToken"}` body; rotated; reuse revokes the login |
| `POST /logout` | yes | yes | aioaudiobookshelf (end of the smoke run, later steps) | always `{"redirect_url": null}` |
| `GET\|POST /api/authorize`, `GET /api/me` | yes | yes | aioaudiobookshelf | `mediaProgress` and `bookmarks` are empty until the progress step |

| Client | Login | Verified how |
|---|---|---|
| `aioaudiobookshelf` 0.2.2 (Music Assistant, Home Assistant) | works | external (`abs_external.rs`) |
| Voice, official app, Lissen | expected | source reading and replay only; **not verified on a device** |
| KOReader `audiobook.koplugin` (client module) | works through listing and item details (needs `--abs-legacy-token`) | external: KOReader v2026.07.1 LuaJIT running the plugin's `absclient.lua` (`abs_external.rs`, set `KOREADER_DIR` and `ABS_PLUGIN_DIR`) |

## Step 2: the catalogue

| Route | Replay | Fake | External | Notes |
|---|---|---|---|---|
| `GET /api/libraries`, `/api/libraries/:id` (+`include=filterdata`) | yes (07, 08, 09) | yes | aioaudiobookshelf, KOReader plugin | one library, `Audiobooks` |
| `GET /api/libraries/:id/items` | yes (10) | yes | aioaudiobookshelf, KOReader plugin | `limit`, `page`, `sort` (title, author, addedAt, updatedAt, duration, size, published year), `desc`, `minified`, `filter` (authors by id, series by id, narrators, tags, languages; other groups select nothing). No `collapseseries` (always answered uncollapsed) |
| `POST /api/items/batch/get`, `GET /api/items/:id[?expanded=1]` | yes (21, 22) | yes | aioaudiobookshelf, KOReader plugin | `include=progress` comes with the progress step |
| `GET /api/items/:id/cover` | yes (24 for no cover) | yes | no | the original image (no resizing: `width`, `height`, `format` are ignored), only JPEG/PNG/GIF/WebP by their first bytes, 404 otherwise; `?token=` accepted |
| `/api/libraries/:id/personalized` | yes (11) | yes | no | shelves `recently-added`, `discover`, `newest-authors` for a library with items, `[]` for an empty one; `continue-listening` etc. come later |
| `.../series`, `.../collections`, `.../playlists`, `/api/collections`, `/api/playlists` | yes (12, 13, 15, 16) | yes | no | valid and empty |
| `.../authors`, `.../narrators`, `.../filterdata`, `.../stats`, `.../search`, `/api/authors/:id` | yes (14, 09) | yes | no | built from the visible audiobooks; author images are 404 |

Facts about the answers: ids are derived (SHA-256 of the catalogue id and a per-library secret), `ino` values are numbers from a hash of
(book, part, size, mtime), `path` and `relPath` are synthetic (`/audiobooks/<id>/<file name>`), so no filesystem path is sent. A page may hold
at most 5000 items (the answer says which `limit` was applied; Audiobookshelf has no cap). An account limited to collections sees only books
with one of those tags in every route; others answer 404. Only imported audiobooks are served (not e-books with a linked audiobook).

## Step 3: progress, bookmarks and local sessions

| Route | Replay | Fake | External | Notes |
|---|---|---|---|---|
| `GET /api/me/progress/:id`, `GET /api/me/progress`, `mediaProgress` in `login`/`me`/`authorize`, `?include=progress` | yes (17, 19, 30, 32, 34, 35) | yes | aioaudiobookshelf, KOReader plugin | a missing place is 404 as on a real server |
| `PATCH /api/me/progress/:id`, `PATCH /api/me/progress/batch/update` | yes (34-36) | yes | aioaudiobookshelf | overwrites, no timestamp rule; the batch is checked completely before anything is written (max 500) |
| `DELETE /api/me/progress/:progressId` | yes (42, unknown id) | yes | aioaudiobookshelf | the book starts over (position 0, not finished); the row stays so other devices learn of it |
| `GET /api/me/items-in-progress` | yes (18, 33) | yes | aioaudiobookshelf | latest first, `limit` up to 200 |
| bookmarks: `POST`/`PATCH`/`DELETE /api/me/item/:id/bookmark[/:time]`, `GET /api/me/bookmarks` | yes (39-41) | yes | aioaudiobookshelf | keyed by the rounded second like Audiobookshelf's `time`; bookmarks made in the Bookx app are listed and can be removed |
| `POST /api/session/local`, `POST /api/session/local-all` | yes (37, 38) | yes | KOReader plugin (its own calls), aioaudiobookshelf (not exercised) | applied only if the session is not older than the stored place; the session is always kept (a repeated id is not a second row); a bare array to `local-all` changes nothing and answers `{"results":[]}` like the real server |
| `GET /api/me/listening-stats`, `/listening-sessions` | no | yes | aioaudiobookshelf (sessions) | valid and empty: Bookx does not keep listening statistics for the apps yet |

Rules (all in `abs::progress::merge`, unit tested): a sync/PATCH write stamps the place with the time of the write (or the app's own
`lastUpdate` if it is not more than a minute in the future); the same place again changes nothing and does not move `lastUpdate`, so two
devices do not pass a place back and forth and Voice's "newest `lastUpdate` wins" stays stable; reads never change anything; a position is clamped to the
book; less than 10 s left, or `isFinished: true`, is finished; finished stays until a later write puts the position away from the end or says
`isFinished: false` (which starts over, as Audiobookshelf does). The account `bookx` is the place of the desktop player (the same table row), so a phone and the app share it; every other
account has its own. A server started with `--read-only` refuses these writes with 405 (logging in and reading work).

Not exact: `startedAt` is the time of the last write and `finishedAt` is that time for a finished book (Bookx keeps no first-start time yet);
`hideFromContinueListening` is always false and cannot be set; `ebookLocation`/`ebookProgress` are empty; the catalogue's own reading
position (`Book.position`, the progress bar in the library) is not updated by the server, only when the app next opens the book.

## Step 4: playback and files

| Route | Replay | Fake | External | Notes |
|---|---|---|---|---|
| `POST /api/items/:id/play` | yes (25) | yes | aioaudiobookshelf | always direct play (`playMethod 0`); `forceTranscode` and a media-type list that does not fit are ignored (the apps play the original files; there is no transcoder and no HLS, `/hls/...` is 404); a finished book starts at 0; a new session on the same device id closes the previous one |
| `GET /api/session/:id`, `POST /api/session/:id/sync`, `POST /api/session/:id/close` | yes (29, 31) | yes | aioaudiobookshelf | `sync`/`close` move the place with the rules of step 3 and add `timeListened` (at most 24 h per call) to the session log (`audio_session`, source `play`); a body may be empty or `{}`; an unknown or foreign session is 404 |
| `GET /api/items/:id/file/:ino` (also `HEAD`) | yes (27, 28: status, type, `Content-Range`) | yes | aioaudiobookshelf (206 range) | `Range`, `If-Range`, `ETag`, `Last-Modified`, `304`, `416`; `?token=` accepted; bodies are streamed in 64 KiB pieces with the transport's caps (64 streams, 16 per address, files up to 1 MiB take no slot) |
| `GET /api/items/:id/file/:ino/download` | no | yes | no | the same with `Content-Disposition: attachment` |
| `GET /api/items/:id/download` | no | yes | no | the audio files of the item as one stored zip (no compression, no zip64: a file or the whole archive of 4 GiB or more is `413`, more than 2000 files `422`), streamed with an exact `Content-Length`; the CRC-32 is taken while the bytes pass; `?token=` accepted; a file that changed since the scan makes it `404` before anything is sent, one that shrinks while it is sent ends the connection |
| `GET /public/session/:id/track/:index` (1-based) | no | no | no | no login: the session id (a random UUID from `play`) is the credential, the session must still be open, the track counts against its owner's transfers; used by Chromecast and the web client, the apps use `file/:ino` |
| `POST /api/libraries/:id/scan`, `POST /api/items/:id/scan` | no | no | no | nothing to scan (Bookx owns the files): `200 OK` / `{"result":"UPTODATE"}` for a library or item the account may see, `404` otherwise |

Safety of the file route (tests in `tests/abs_play.rs`, rules in `tests/abs_source_rules.rs`): the request names an item and a file id; both must be
visible to the account (a hidden item and a foreign file id are 404); the path comes only from the catalogue, never from the request; the file is opened
inside the audiobook's own folder (canonicalised, symlinks refused, regular files only, opened by handle) and must still have the size and modification
time recorded in the catalogue, else 404 (moved, replaced or deleted); a catalogue entry that names `..`, an absolute path or a folder gives 404. One account may hold
4 transfers at once (the fifth gets 429 with `Retry-After`; places come back when a transfer ends). A read-only server (`--read-only`) still plays, but answers 405 to
`sync` and `close` and records nothing.

## Step 5: switching it on in the app

* **Preferences → Sync → Audiobookshelf-compatible server**: the switch (it opens the library server to the network and makes a library password
  if there is none), the address with copy button and QR code, a note that plain http is not encrypted, and *Accounts and apps*
  (the accounts apps can use: `bookx` with the library password and the accounts of the library server; *Allow older apps* per account; make a
  token that never expires, shown once; the list of logged-in apps with log out; log out everywhere). Tested in `build-aux/ui-tests-sync.sh`
  (`abs_prefs`, Broadway) and end to end through the app's own server code in `src/sharing.rs` (a test logs in, lists, streams, writes the
  place and checks the player's row).
* The diagnostic report has an area *Audiobookshelf-compatible server* (`abs`): a line per login, refresh, failed file or session and per 5xx/429,
  with the class of the route and the status only; no names, ids, tokens, titles or paths (`src/sharing.rs::record_abs_request`,
  rules `abs-login` and `abs-file`).

## The matrix: client x endpoint

Verification: **R** replay of a recording of Audiobookshelf 2.38.0, **F** fake client in Rust (`tests/abs_*.rs`), **E** the real client code runs against
Bookx (`crates/bookx-cli/tests/abs_external.rs`), **S** read in the client's source only, **P** run on a phone (reported by a user, see below), **-** the client does not use it, **x** not
implemented (the client works without it, or does not need it). **Phone evidence so far is one user's report (below)**; the list to do is `docs/audiobookshelf-manual-test.md`.

| Endpoint | Voice | Official app | Lissen | KOReader audiobook plugin | KOReader e-book bridge | aioaudiobookshelf (Music Assistant, Home Assistant) |
|---|---|---|---|---|---|---|
| `/status`, `/ping` | S R F | S R F | S | E (legacy login) | E | E |
| `POST /login`, `/auth/refresh`, `/logout`, `/api/authorize`, `/api/me` | S R F | S R F | S R F | E (token never expires) | E (`x-return-tokens`) | E (refresh: F) |
| `/api/libraries`, `.../items`, `batch/get`, `items/:id` | S R F | S R F | S R F | E | E | E |
| `.../items?filter=ebooks.<base64>`, series and author filters | - | - | - | - | E | - |
| `/api/items/:id/cover` | S F | S F | S F | S | S | - (E for URLs) |
| `personalized` (incl. `continue-series`, `recent-series`), `series`, `collections`, `authors`, `search`, `filterdata`, `stats` | - | S R F | S R F | - | E (search, authors) | F |
| `/api/series/:id`, `/api/collections[/:id]`, `/api/authors/:id?include=items,series` | - | S R F | - | - | E (authors) | F |
| `/api/playlists`, `.../item`, `batch/*`, `collection/:id` | - | S R F | - | - | - | F |
| `/api/me/progress`, `PATCH`, `items-in-progress`, bookmarks | S R F | S R F | S R F | E (`session/local`) | - | E |
| `ebookLocation` / `ebookProgress` (mapped to the listening place) | - | S F | - | - | - | - |
| `session/local`, `local-all` | - | S R F | S R F | E (bare array is a no-op like the real server) | - | F |
| `items/:id/play`, `session/:id` `sync` `close` | S R F | S R F | S R F | - | - | E |
| `me/listening-stats`, `me/listening-sessions` | - | S R F | - | - | - | F |
| `items/:id/file/:ino` (Range) | S F | S F | S F | S | - | E |
| `file/:ino/download` (audio and the e-book of a linked audiobook) | - | S F | - | S | E | - |
| `items/:id/ebook`, `items/:id/download` (zip), `/public/session/:id/track/:index` | - | - | - | - | - | S F |
| Socket.IO (`init`, `user_updated`, `user_item_progress_updated`, `user_session_closed`, `playlist_*`) | - | S F (cloud icon) | - | - | - | S R (python-socketio, websocket and polling) |
| web client, HLS, podcasts, admin routes | - | x | - | - | - | x |

Reading the table: a cell with **E** means the real code of that client ran against a Bookx and did what it does for a user (signed in, listed, downloaded). The official
app's own e-book reader and the stats screens are the places where only the source was read.

## Differences from Audiobookshelf that clients may notice

* Every account is a plain `user`: `permissions.update/delete/upload` are false. There is no admin, no `root`.
* `user.token` is the access token (1 hour), unless the account was given `--abs-legacy-token` **and** the client did not send
  `x-return-tokens: true`: then it is a token that never expires, a new one for every such login (only a hash is stored, so a
  token cannot be shown again; up to 10 per account, the oldest is revoked).
* No cookies, no web client, no OpenID. Socket.IO is minimal (below). Series, collections, playlists, listening statistics and the e-book of a linked audiobook are served (steps 7 to 9); the web client, podcasts, HLS and every administrator route are not. `/status` has no `ConfigPath`/`MetadataPath`.
* A refresh token that was just exchanged may be sent again for 60 seconds and gets the same new tokens (a client that lost the answer retries). A repeat after that, or after Bookx restarted, revokes the whole login and the app has to log in again.
* Rate limit: the failed-login limit of the other Bookx servers (10 failures per minute per address, then 429), not Audiobookshelf's.

## Socket.IO (step 6)

Engine.IO v4 / Socket.IO v4, written for Bookx (`ws.rs`, `abs/socketio.rs`), no dependency. The handshake was recorded from Audiobookshelf 2.38.0 and
is tested against python-socketio (the client of aioaudiobookshelf, so Music Assistant) over both transports.

| What | Bookx |
|---|---|
| Path | `/socket.io/` (also under `/audiobookshelf/` and `--public-prefix`), `EIO=4` only |
| Transports | WebSocket, and long polling (the python client starts with polling). The open packet advertises no upgrade, so a polling client stays on polling |
| Open packet | `pingInterval 25000`, `pingTimeout 20000`, `maxPayload 1048576`; the server pings, a missing pong closes the socket |
| Auth | `40`, then `42["auth", ACCESS_TOKEN]` within 10 s: `init {userId, username}` (no `usersOnline`: nobody is an admin); a bad token is `auth_failed {"message":"Invalid token"}` and the socket stays open for another try; a refresh token is not accepted |
| Events sent | `user_updated` (the user object with the socket's own token, after a progress PATCH, a bookmark added or removed), `user_item_progress_updated {id, sessionId, deviceDescription, data}` (after a session sync, after `session/local` moved the place), `user_session_closed "<id>"` (after a close). Only to the sockets of the account the change belongs to |
| Not sent | `user_stream_update`, `user_online/offline`, every `item_*`, `playlist_*`, `collection_*`, scan and task events (nothing changes the library from the app side) |
| Limits | 1 MiB per message, 200 messages per 10 s, 4 sockets per account (the fifth gets `auth_failed "Too many connections"`), 16 sockets that have not authenticated yet, 256 polling sessions, text only; unmasked frames, bad UTF-8, binary and oversize messages close with 1002/1007/1003/1009 |

Behind a reverse proxy: the WebSocket needs the `Upgrade` and `Connection` headers (the configurations in `docs/reverse-proxy/` have them), a long-polling request is held open for up to 25 seconds so the proxy's read timeout must be longer (the defaults are), and the path follows `--public-prefix` / `X-Forwarded-Prefix` like every other route. Tested through the in-process proxy (stripped prefix, kept prefix with `--public-prefix`, no prefix, TLS ended at the proxy, two proxies: `tests/network_proxy.rs`) and through nginx, Caddy, HAProxy, Traefik and Apache in containers (`build-aux/proxy-tests.sh`). A browser page of another site cannot open the socket (the `Origin` must be the `Host`); apps send no `Origin`.

`build-aux/abs-socketio-probe.py` runs the same client against any server (`--url`, `--user/--password`); against Audiobookshelf 2.38.0 it shows the
events above, plus `user_stream_update` that Bookx does not send.

## Series, collections and shelves (step 7)

All read-only and derived from the catalogue (`abs/shelves.rs`); an account sees only what its collections allow. The shapes were **recorded from
Audiobookshelf 2.38.0** with a library of one series of three books, one collection of two and one author (`docs/audiobookshelf-captures/44` to `57`) and
are checked field by field in both directions (`tests/abs_conformance_shelves.rs`: nothing recorded is missing, nothing is added that the real server does not send).

| Route | Answer (as recorded) |
|---|---|
| `GET /api/libraries/:id/series` | `{results, total, limit, page, sortDesc, minified, include}` plus `sortBy` / `filterBy` only when the request had `sort` / `filter`; a request **without `limit` gets an empty page** (and the right `total`), like the real server; each series is `{id, name, nameIgnorePrefix ("Saga, The"), description, addedAt, updatedAt, libraryId, books}` with the books as minified items **in series order**; there is no sequence field, the number is in each book's `seriesName` ("The Saga #2"). Sort `name`, `numBooks`, `totalDuration`, `addedAt`; `desc`; `filter=progress.<base64 of finished / not-finished / in-progress / not-started>` |
| `GET /api/series/:id` | the series without `books`; `include=progress` adds `progress {libraryItemIds, libraryItemIdsFinished, isFinished}` |
| `GET /api/libraries/:id/collections`, `/api/collections`, `/api/collections/:id` | a collection is a tag of the books, except `Audiobook`; `{id, libraryId, name, description, lastUpdate, createdAt, books}` with the books as expanded items; the real server's collections are made by users, Bookx's are its tags and read-only (no create, edit or delete) |
| `GET /api/libraries/:id/personalized` | shelves in the recorded order: `continue-listening`, `continue-series`, `recently-added`, `recent-series`, `discover`, `listen-again`, `newest-authors`; the shelves carry no `progressLastUpdate`; a `continue-series` book has `media.metadata.series {id, name, sequence}` |
| `GET /api/libraries/:id/search?q=` | also `authors` (no `lastFirst`), `narrators`, `series` (`{series, books}` with expanded books) and `tags` (`{name, numItems}`) |
| `filterdata`, `stats` | the series list (`seriesCount` is computed; the recorded server said 0 although it listed the series); `largestItems`, `longestItems`, `authorsWithCount` |
| `GET /api/authors/:id` | `include=items` adds `libraryItems`, `include=series` adds `series [{id, name, items}]` (each item with `media.metadata.series`); no `numBooks`/`lastFirst` here, they stay in the list |

Fixed on the way (recorded differences): `titleIgnorePrefix` of items is now "Hobbit, The" (the prefix moves to the end; only "The" and "A"; "An" stays), not "Hobbit".

Differences kept: a collection of the real server is made by a user, Bookx has no such thing, so tags stand in; `libraryFiles` of the expanded items is the list of the track
files only. Not here: listening statistics and sessions (`listening-stats` and `listening-sessions` are answered from the session log, below), genres (Bookx has none).

## E-books of linked audiobooks (step 8)

Off by default: `bookx-cli serve --abs --abs-linked` or the switch *Audiobooks linked to e-books* (Preferences → Sync). Then the audiobooks that are linked to an
e-book (not only the imported ones) are items, with the e-book as a file of the item. Recorded from Audiobookshelf 2.38.0 with an e-book next to the audio
(captures 58, 59):

| What | Answer |
|---|---|
| minified item | `media.ebookFormat` ("epub") only when there is an e-book |
| expanded item | `media.ebookFile {ino, metadata{filename, ext, path, relPath, size, times}, isSupplementary, fileType: "ebook", ebookFormat}` and `media.ebookFormat`; `libraryFiles` lists the e-book with `fileType: "ebook"` |
| `GET /api/items/:id/ebook[/:fileid]` | the file with ranges and validators, `Content-Type` of the format, `?token=` accepted; a wrong file id or an item without e-book is 404; counted as one transfer of the account |
| `GET /api/items/:id/file/:ino/download` | also serves the e-book when `ino` is its id: the KOReader bridge downloads the e-book this way |
| `filter=ebooks.<base64>` of the item list | `ebook` / `supplementary` (has an e-book), `no-ebook`; the bridge sends `ebooks.ZWJvb2s%3D` |
| `ebookProgress`, `ebookLocation` of the progress | Bookx **maps** the two places (the real server keeps them apart): `ebookProgress` is the share of the e-book text at the listening position, through the anchor points of the link (chapters with the same title, interpolated between them: the same rule as *Continue in audiobook*); `PATCH {ebookProgress}` without a time moves the listening position (`currentTime` wins when both are sent; values outside 0 to 1 and non-numbers are ignored); `ebookLocation` is remembered per account in memory and given back only while the place still matches (within 0.2 % of the text) |

An item without an e-book answers `ebookLocation: null, ebookProgress: 0` and ignores what a client sends. The e-book files are opened inside the library
folder with the same checks as the audio (a changed file is 404). Verified with the real api.lua of the KOReader plugin *audiobookshelfbridge* run by
KOReader's LuaJIT against both Audiobookshelf 2.38.0 and Bookx (`build-aux/abs-bridge-probe.lua`, `tests/abs_external.rs`, CI step *Real Audiobookshelf clients*).
Not verified: the official app's own e-book reader against the mapping (no phone).

## Playlists, tokens and options (step 9)

Playlists live in the library's database (schema **v12**: `abs_playlist`, `abs_playlist_book`, per account, no foreign key to `books`; a list holds up to 2000 books, an account up to 200
lists, a name 200 bytes, a description 2000). The shapes, error texts and odd rules were recorded from Audiobookshelf 2.38.0 (captures 60 to 65):

| Route | Answer |
|---|---|
| `GET /api/playlists`, `GET /api/libraries/:id/playlists` | `{playlists: [...]}`, `{results, total, limit, page}` of the account's own lists |
| `POST /api/playlists` | `{libraryId, name, description?, items?:[{libraryItemId}]}`; no name `400 Invalid playlist data`; an unknown or invisible book `400 Library item not found`; another library `500 Failed to create playlist`; duplicates inside `items` are kept |
| `GET`, `PATCH`, `DELETE /api/playlists/:id` | a list of another account or an unknown id is `404 Playlist not found`; `PATCH` takes `name` (empty is ignored), `description`, and `items` only to reorder (a different length is `400 ... Length mismatch`); `DELETE` answers `OK` |
| `POST /api/playlists/:id/item`, `/batch/add` | the playlist; a book already in it is `400 Item already in playlist`; an empty batch `400` |
| `DELETE /api/playlists/:id/item/:itemId`, `POST .../batch/remove` | the playlist; a book that is not there is `404 Media item not found in playlist` (ignored in a batch); **removing the last book removes the playlist** |
| `POST /api/playlists/collection/:id` | a playlist of the books of a collection (a tag) |
| Socket.IO | `playlist_added`, `playlist_updated`, `playlist_removed` with the playlist, to the sockets of that account |

A read-only server (`--read-only`) refuses every change of a list (`405`). A book that is gone, or that an account may not see, is left out of its list when shown; the list stays.
`ebookLocation` is kept in the database (`audio_ebook_place`, 5000 per account, 2000 bytes each) and given back only while the place still matches.

`bookx-cli abs tokens list|revoke` shows and ends the logins (`revoke ID | FAMILY | --user NAME | --all`; a secret is never printed; an ended token stops working at once, also on a running server).
`--abs-max-streams N` (1 to 64, default 4) and `--abs-compat-version X.Y.Z` (the `serverVersion` told to the apps, default 2.38.0; also used for `scanVersion`) are options of `serve --abs`.

Updating a library to v12 first copies the database (`...db.pre-v11-<time>`, the two newest are kept), changes it in one transaction and checks it afterwards (`tests/playlists_migration.rs` proves
that no book, text index, listening place, bookmark, session or token is lost, and that a failing update leaves the v11 library as it was).

## Listening sessions and stats (step 9b)

`audio_session` (written by `play`/`sync`/`close` and by `session/local`) now answers the apps' statistics screens, recorded from Audiobookshelf 2.38.0 (captures 66 and 67):

| Route | Answer |
|---|---|
| `GET /api/me/listening-sessions?itemsPerPage=&page=` | `{sessions, total, numPages, page, itemsPerPage}` newest first (default 10, at most 100); a session has the recorded fields (`displayTitle`, `timeListening`, `startTime`, `currentTime`, `deviceInfo`, `mediaMetadata`, `date`, `dayOfWeek`...). The device record holds only the app's name (Bookx keeps no more) and no address |
| `GET /api/me/listening-stats` | `{totalTime, items{id: {id, timeListening, mediaMetadata}}, days{date: seconds}, dayOfWeek{name: seconds}, today, recentSessions}` of the newest 5000 sessions of the account, UTC days; a book the account may no longer see is not counted |

Each account sees only its own sessions. The listening statistics of the desktop player (`bookx_lookup::stats`) are a separate record (schema **v13**, `stats_*` tables, scope `audio`) that
replaces `listening.json`: written row by row, read once from the old file (renamed `listening.json.migrated`), tests in `bookx-store/tests/stats_migration.rs` and `bookx-audiobooks` (`stats.rs`),
Broadway scenario `audio_stats_import`.

## The first report from phones (0.10.0-beta.1, issue #64, Android, F-Droid apps)

| App | What the user saw | Cause found | Fixed in |
|---|---|---|---|
| **Lissen** | works: library, covers, streaming, the place arrives in Bookx | (it sends `Authorization` with every cover request) | **P** |
| **Audiobookshelf app** | lists everything, **no covers**; **asks for the password again** at each start | covers: for a server of 2.17 or newer it asks for covers **without a token** (`getDoesServerImagesRequireToken`), and Bookx wanted one. Password: after `/api/authorize` it compares `serverConfig.token === user.token \|\| user.isOldToken` and, if equal, forces a new login; Bookx put **the access token itself** in `user.token`, Audiobookshelf puts the account's permanent token (a different string, recorded from 2.38.0) | covers public; `user.token` no longer the access token |
| **Voice** | lists and streams, **no covers** | its image loader (`UIAppStartInitializer`) is a plain OkHttp client without the account's token, so `GET .../cover?width=800&format=jpeg` came without `Authorization` | covers public |
| **Storii** | logs in, home view, **no covers**; "server not reachable" until beta.1 (the live connection) | `coverUrl` builds the URL with `ts`/`raw`/`width` and **no** token or header; the earlier message was the Socket.IO connection, answered since 0.10.0-beta.1 | covers public |
| **Vaani** | does not open | the phone's system web view is too old | not ours |

Audiobookshelf 2.38.0 answers `GET /api/items/:id/cover?raw=1` **without any token** with `200 image/jpeg` (recorded), so Bookx now does the same: **a cover needs no login**, only the item
id (an opaque value derived from the library's secret; it has to be known). The answers of `/api/authorize`, `/api/me`, the login with tokens and a refresh now say
`user.token` = a fixed text that is no credential (`bookx-has-no-permanent-token`), except to a client that logged in with the permanent token an account may be allowed
(`--abs-legacy-token`): that one gets its own token back and `isOldToken: true`, as Audiobookshelf does. The same is sent in the `user_updated` event of the live connection.

Why a request was refused is now in the diagnostics (area *Audiobookshelf-compatible server*, key `why`): `no-token`, `unknown-token`, `expired-token`, `ended-login`,
`wrong-kind-of-token`, `permanent-token-not-allowed`, `no-such-account`, `bad-login`, `refresh-*` (`refresh-repeated-within-grace` is a refresh sent twice within a minute and answered,
`refresh-token-used-twice-login-ended` is the reuse that ends a login). The words never reach the app; they hold no token, name or path.

**Still unknown without the user's phone:** whether the official app also loses its login in another way. One difference remains from Audiobookshelf: the real server accepts the same
refresh token again and again (recorded: three refreshes with one token all answered 200), while Bookx rotates it and ends the login when an old one comes back after the one-minute grace
(`docs/security.md`). An app that keeps two copies of the token and uses the older one late would be logged out by Bookx and not by Audiobookshelf; the new diagnostic word
`refresh-token-used-twice-login-ended` shows whether that happens.

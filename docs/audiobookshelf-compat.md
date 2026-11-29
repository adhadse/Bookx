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

## Differences from Audiobookshelf that clients may notice

* Every account is a plain `user`: `permissions.update/delete/upload` are false. There is no admin, no `root`.
* `user.token` is the access token (1 hour), unless the account was given `--abs-legacy-token` **and** the client did not send
  `x-return-tokens: true`: then it is a token that never expires, a new one for every such login (only a hash is stored, so a
  token cannot be shown again; up to 10 per account, the oldest is revoked).
* No cookies, no Socket.IO, no web client, no OpenID. `/status` has no `ConfigPath`/`MetadataPath`.
* A refresh token that was just exchanged may be sent again for 60 seconds and gets the same new tokens (a client that lost the answer retries). A repeat after that, or after Bookx restarted, revokes the whole login and the app has to log in again.
* Rate limit: the failed-login limit of the other Bookx servers (10 failures per minute per address, then 429), not Audiobookshelf's.

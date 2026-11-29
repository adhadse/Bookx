# Audiobookshelf-compatible server: research and design (issue #64)

Research and design for GitHub issue #64 "Implement audiobookshelf server API for syncing". Nothing is implemented in Bookx yet; this
document is what the owner decides from.

Status: research (no code in the app) | Last reviewed: 2026-11-29 | Owner: @adhadse

## Contents

- [1. Summary for the owner](#1-summary-for-the-owner)
- [2. How this was researched, versions, what is verified](#2-how-this-was-researched-versions-what-is-verified)
- [3. The Audiobookshelf protocol](#3-the-audiobookshelf-protocol)
- [4. Real traffic: the minimal flow](#4-real-traffic-the-minimal-flow)
- [5. The clients and the compatibility matrix](#5-the-clients-and-the-compatibility-matrix)
- [6. Bookx today](#6-bookx-today)
- [7. Phase 0: move the audiobook logic out of the GTK app](#7-phase-0-move-the-audiobook-logic-out-of-the-gtk-app)
- [8. Mapping, merge rules, multi-user](#8-mapping-merge-rules-multi-user)
- [9. Streaming design](#9-streaming-design)
- [10. Security checklist (docs/security.md section 8), filled in](#10-security-checklist-docssecuritymd-section-8-filled-in)
- [11. Test strategy without a phone](#11-test-strategy-without-a-phone)
- [12. Blockers and risks, ranked](#12-blockers-and-risks-ranked)
- [13. Phased plan](#13-phased-plan)
- [14. What could not be verified](#14-what-could-not-be-verified)
- [15. Questions for the owner](#15-questions-for-the-owner)
- [16. Harness and reproduction](#16-harness-and-reproduction)

## 1. Summary for the owner

**The idea is feasible and the protocol is small for what clients actually do.** Seven client code bases were read or run (section 5). Every
audio client needs the same core: `/status` + `/ping`, `POST /login`, `POST /auth/refresh`, `GET /api/libraries`,
`GET /api/libraries/:id/items`, `GET /api/items/:id?expanded=1` (or `POST /api/items/batch/get`), `GET /api/items/:id/cover`,
`GET /api/items/:id/file/:ino` with `Range`, `POST /api/items/:id/play`, `POST /api/session/:id/sync|close`,
`POST /api/session/local[-all]`, `GET|PATCH /api/me/progress/:id`, `GET /api/me`. No client needs the ABS web client, HLS transcoding or
a database dump. **A server that ships only the intersection is not useful**: every client that plays audio needs the file endpoint,
so streaming is part of the first shippable phase, not an extra (the issue calls it "not a must have"; for these clients it is).

**Honest blockers (details in section 12):**

1. `bookx-serve` cannot stream today: a response is a `Vec<u8>` and the whole body is buffered (`Response.body`, `net::to_hyper` uses
   `Full<Bytes>`, `serve_file` does `std::fs::read` for a plain `GET`). Hours-long files need a streaming body type in the transport.
2. The audiobook logic is in the GTK app (`src/audiobook.rs`, state files in the app data dir), so `bookx-cli serve` cannot know any
   audiobook. That is Phase 0 (section 7), which the owner has agreed to.
3. Socket.IO: not needed to log in, browse, stream or sync, but the official app shows a "no socket" warning and hides the bookmark
   button without it, and the web client needs it (section 3.8). A minimal server needs a WebSocket dependency: owner decision.
4. Real devices cannot be tested here. What can be: byte-for-byte field comparison against a real server, and two **real third-party
   clients** that already ran against the real ABS 2.38.0 here (section 11).

### Client matrix, short

R = needed for the client's normal use (found in its source), o = optional, - = not used, ? = not checked (section 5 has the table).

| Client | Kind | Needs stream | Needs socket | Auth | Source read |
|---|---|---|---|---|---|
| Voice (Android) | audiobook player | yes (direct `file/:ino`, no HLS) | no | JWT + refresh, server >= 2.26.0 only | yes |
| Official ABS app (Android/iOS) | player | yes (direct play forced, downloads) | degrades without it | JWT + refresh, or legacy token below 2.26 | yes (Nuxt + Kotlin) |
| Lissen (Android) | player | yes | no | JWT + refresh | endpoint list only |
| KOReader `audiobook.koplugin` | e-reader player/downloader | download only | no | legacy `user.token` | yes (ran its client module) |
| KOReader `audiobookshelfbridge` | e-book browser/downloader | e-book download | no | JWT + refresh | grep of endpoints |
| `aioaudiobookshelf` (Music Assistant, Home Assistant) | library | stream by `contentUrl` | optional | JWT + refresh, token | yes (ran it) |
| ABS web client | admin + player | yes | **yes** | cookie/JWT | endpoint grep |
| ShelfPlayer, Plappa, Absorb, AudioBooth, SoundLeaf, yaabsa, Linux/TUI clients (absotui, Toutui, pine, tinybookshelf, Skald, abs_flutter) | players | ? | ? | ? | **not read** |

### Recommended phase order by coverage

| Phase | Content | Unlocks |
|---|---|---|
| 0 | Move audiobook logic to a GTK-free crate, schema v11 (positions, bookmarks, sessions, tokens), no behaviour change | nothing visible; makes everything below possible and headless |
| 1a | Protocol core without audio: `/status`, `/ping`, login, refresh, logout, authorize, `/api/me`, libraries, items, expanded item, batch get, covers, progress, sessions, local sync, bookmarks, conformance tests | progress/sync tools and read-side integrations (Home Assistant, Music Assistant browse); proves the contract |
| 1b | Streaming: `file/:ino` with `Range` through a streaming body, direct-play `play` sessions, `/public/session/:id/track/:i` | **Voice, official app, Lissen, aioaudiobookshelf players, KOReader plugins (downloads)**: the first phase that is useful to people. Ship 1a+1b together |
| 2 | Minimal Socket.IO (`auth` -> `init`, `user_item_progress_updated`), `personalized`, series/authors/collections/search/stats, `file/:ino/download`, `items/:id/download` | removes warnings and missing shelves in the official app; web-client prerequisites |
| 3 | E-book progress (`ebookLocation`, `ebookProgress`) mapped to linked e-books, KOReader e-book flow, EPUB download (`/api/items/:id/ebook`) | the "listen on the phone, read on the Kindle" case of the issue |
| 4 | Web client decision (section 5.5), playlists, podcasts (probably never), HLS transcode (never) | |

Recommended first ship: **Phase 0, then 1a + 1b as one release**, targeting the whole intersection, with **Voice and the official app as
the acceptance clients** (the reporter uses Voice; the official app is the reference implementation of every endpoint).

### Filled security checklist, short (full table in section 10)

New network surface (a second protocol on the existing listener, tokens, a streaming path) is a security change. Everything maps to
controls that already exist (`hostguard`, `net::Limits`, Argon2id account hashes, `safe_join`, per-account collections, Secret
Service) except **three decisions the owner must take**: (a) long-lived opaque bearer tokens for legacy-token clients, stored hashed
(a "blocker" only if declined: KOReader `audiobook.koplugin` needs one); (b) a WebSocket dependency for Socket.IO; (c) plaintext HTTP on
the LAN, because the Android clients are written for it and Android rejects self-signed certificates unless the user installs a CA.
Severity of the new surface when the owner switches it on: S1 per the rubric (opt-in LAN server).

### Refactor plan, short (section 7)

New GTK-free crate `bookx-audiobooks` (domain: catalogue integration, state, progress mapping, ABS mapping), new additive contract
types in `bookx-core::contracts` (`ListenStore`), SQLite schema v11 in `bookx-store`, the ABS router as a module of `bookx-serve`
(`abs/`), `bookx-cli serve --abs`. Six mergeable steps; the app keeps working at each.

### External clients actually run

| Client | Result |
|---|---|
| `aioaudiobookshelf` 0.2.2 (the library of Music Assistant / Home Assistant) | **ran** against real ABS 2.38.0: login, libraries, items, batch get, expanded item, play, ranged stream, sync, progress, bookmarks, close, in-progress, PATCH progress: all ok (`build-aux/abs-client-smoke.py`) |
| KOReader v2026.07.1 runtime (its own LuaJIT, luasocket, json) executing the real `absclient.lua` of `audiobook.koplugin` | **ran** against real ABS: login, ping, libraries, items, item, progress, `/api/session/local`, `/api/session/local-all` (`build-aux/abs-koreader-probe.lua`). Found that the plugin's `local-all` body shape is ignored by the real server (section 5.3) |
| ABS web client | not run against anything but the real server (it is served by it); can not be pointed at another server (section 5.5) |
| Android clients, iOS clients, Linux TUI/GUI clients | not run (section 14) |

## 2. How this was researched, versions, what is verified

* **Server:** `ghcr.io/advplyr/audiobookshelf:latest` run with podman 6.1.3, which reported **serverVersion 2.38.0** (`GET /status`).
  The server source read is `advplyr/audiobookshelf` `master` as of 2026-11-29 (the same version; routers, controllers, models,
  managers). Release list checked: 2.26.0 (2025-07-12, new auth system), 2.38.0 (2026-11-17).
* **API docs:** https://api.audiobookshelf.org/ is reachable (one 2 MB page). I took the endpoint list from the source and from traffic,
  and did **not** diff it against the page; the page is a reference for field names, not authoritative on behaviour (the ABS docs themselves
  warn that apps use "endpoints that are not recommended anymore").
* **Test data:** the four public-domain LibriVox MP3 parts of "Barbara Frietchie" (`~/Documents/Audiobooks`), 828.18 s in total, imported
  as one book of 4 tracks and 4 chapters (chapters from file names/tags). Admin made through `POST /init`. Throwaway container,
  removed at the end.
* **Client sources** (shallow clones, 2026-11-29): `PaulWoitaschek/Voice` (HEAD `31c7884`, 2026-11-28), `advplyr/audiobookshelf-app`,
  `GrakovNe/lissen-android`, `stradichenko/audiobook.koplugin`, `theryanmc/audiobookshelfbridge`, `AlexKucera/absaudio.koplugin`
  (uses `/api/libraries`; not studied further), `aioaudiobookshelf` 0.2.2 from PyPI, ABS web client in `advplyr/audiobookshelf/client`.
  `rasmuslos/ShelfPlayer` is a README-only repository (the app lives elsewhere): not read.
* "**Verified**" below means seen in code **and/or** in traffic here; "**inferred**" is stated as such.

## 3. The Audiobookshelf protocol

Everything here was read in `server/Server.js`, `server/routers/*`, `server/Auth.js`, `server/auth/TokenManager.js`,
`server/controllers/{Me,Session,LibraryItem,Misc}Controller.js`, `server/managers/PlaybackSessionManager.js`,
`server/models/{MediaProgress,User}.js`, `server/SocketAuthority.js`, and confirmed with the running 2.38.0 unless marked.

### 3.1 Routing, base path

* Routes: unauthenticated `/status`, `/ping`, `/healthcheck`, `/init`, `/login`, `/auth/refresh`, `/logout`, `/auth/openid*`;
  `/api/*` behind JWT auth (`router.use('/api', auth.ifAuthNeeded(authMiddleware), apiRouter)`); `/hls/:stream/:file` (needs an open
  stream; no auth beyond the stream id); `/public/*` (shares and `/public/session/:id/track/:index`); `/socket.io`.
* `ROUTER_BASE_PATH` (docker default `/audiobookshelf`) is accepted **in addition to** the root: both `/ping` and `/audiobookshelf/ping`
  answered `{"success":true}` here (verified). Clients accept a server URL with a sub-path (Voice tries the parent paths of what is typed).
  `bookx-serve` already has `public_prefix`.

### 3.2 `/status`, `/ping`

```
GET /status -> {"app":"audiobookshelf","serverVersion":"2.38.0","isInit":true,"language":"en-us","authMethods":["local"],
                "authFormData":{"authLoginCustomMessage":""}}          (ConfigPath/MetadataPath only while not initialised)
GET /ping   -> {"success":true}
```

Client dependence (verified in source): Voice rejects the server unless `app == "audiobookshelf"`, `isInit`, `"local"` in `authMethods`,
and `serverVersion >= 2.26.0` (`ServerFinder.kt`, `MINIMUM_SERVER_VERSION`). The official app reads `/status` for `isInit`, `authMethods`,
`serverVersion` and branches on the version for token handling (`ServerConnectForm.vue`). So Bookx **must report a real, recent ABS
version string** (it is the compatibility version, not Bookx's own) and say `authMethods: ["local"]`.

### 3.3 Authentication (changed in 2.26.0)

* **Before 2.26.0:** `POST /login` returned `user.token`, a JWT without expiry, sent as `Authorization: Bearer <token>`.
* **2.26.0 (2025-07-12), release notes:** "JWT authentication with refresh tokens", API keys, session model, login rate limiter; the old
  token "will continue to function and be removed no earlier than September 30, 2025". **Still accepted in 2.38.0** (verified here:
  `POST /api/authorize` with `user.token` answers 200 and adds `"isOldToken": true`; the code path is
  `TokenManager.jwtAuthCheck`: no `exp` is tolerated and flagged).
* **Now (2.38.0):**
  * `POST /login` `{"username","password"}`. With header `x-return-tokens: true` (all mobile clients send it) the JSON body carries
    `user.accessToken` (1 h, `ACCESS_TOKEN_EXPIRY`) **and** `user.refreshToken` (30 days, `REFRESH_TOKEN_EXPIRY`); without it the refresh
    token is only a cookie. `user.token` (legacy) is still present. Response also has `userDefaultLibraryId`, `serverSettings`,
    `ereaderDevices`, `Source`. `RateLimit-*` headers (40 per 600 s on the route here).
  * `POST /auth/refresh` with header `x-refresh-token: <refresh>` returns the same payload with a new `accessToken` and (because the
    header is present) a rotated `refreshToken` (verified). A bad token: `401 {"error":"Invalid refresh token"}` (verified).
  * `POST /logout` `{"refreshToken"}` or header; answers `{"redirect_url":null}`.
  * Any `/api` route accepts the access token as `Authorization: Bearer` **or** the query parameter `?token=` (verified:
    `GET /api/items/:id/file/:ino?token=...` with `Range` returned 206). API keys are JWTs with `type: "api"` (`/api/api-keys`, admin).
  * Failure answers: `401` with the plain body `Unauthorized`, a missing item `404 Not Found` (plain text), bad login `401 Unauthorized`.
* **Clients treat tokens as opaque strings** (checked: no JWT decoding in Voice, the official app or Lissen). Bookx may issue its own
  random tokens. What clients do depend on: a 401 on `/api/*` triggers a refresh (Voice `TokenRefresher`, official `axios.js`), a 401
  or 403 on refresh forces a new login.

### 3.4 `/api/authorize`, `/api/me`

`POST /api/authorize` returns the same payload as login (verified); `GET /api/me` returns the user object. User object fields seen:
`id, username, email, type (root|admin|user|guest), token, mediaProgress[], seriesHideFromContinueListening[], bookmarks[], isActive,
isLocked, lastSeen, createdAt, permissions{download,update,delete,upload,createEreader,accessAllLibraries,accessAllTags,
accessExplicitContent,selectedTagsNotAccessible}, librariesAccessible[], itemTagsSelected[], hasOpenIDLink`. **`mediaProgress` and
`bookmarks` inside the login/me payload are how clients (Voice, official app) do their first full progress sync**, so they must be
filled.

### 3.5 Libraries and items

* `GET /api/libraries` -> `{"libraries":[{id,name,folders[],displayOrder,icon,mediaType:"book",provider,settings{...},lastScan,createdAt,
  lastUpdate}]}`. Voice reads `id, name, mediaType`; the official app also uses `?include=stats`.
* `GET /api/libraries/:id/items?limit&page&sort&minified=1&collapseseries&filter=` -> `{results[],total,limit,page,sortBy,sortDesc,
  mediaType,minified,collapseseries,include,offset}`. Minified item: `id, ino, libraryId, folderId, path, relPath, isFile, mtimeMs,
  ctimeMs, birthtimeMs, addedAt, updatedAt, isMissing, isInvalid, mediaType, media{id, metadata{title,titleIgnorePrefix,subtitle,
  authorName,authorNameLF,narratorName,seriesName,genres,publishedYear,...}, coverPath, tags, numTracks, numAudioFiles, numChapters,
  duration, size}, numFiles, size`. `filter` values are `group.base64(value)` (authors, series, ...; Lissen's
  `EncodeLibraryFilter.kt`, official app `filter=authors.<b64>`).
* `GET /api/items/:id?expanded=1` and `POST /api/items/batch/get {libraryItemIds[]}` -> `{libraryItems[]}`: the item plus
  `media.audioFiles[]`, `media.tracks[]` (audio file + `title`, `startOffset`, `contentUrl: "/api/items/<id>/file/<ino>"`),
  `media.chapters[{id,start,end,title}]` (seconds, floats), `metadata.authors[{id,name}]`, `narrators`, `series[{id,name,sequence}]`,
  `libraryFiles`. **Voice reads** `tracks[].index, ino, startOffset, duration, title, mimeType, metadata.{filename,size}` and
  `chapters[].start, end, title` (`AudiobookshelfModels.kt`).
* Other calls the apps make on start-up: `GET /api/libraries/:id/personalized` (shelf list; a fresh library returns one shelf
  `recently-added`; captured), `.../series`, `.../collections`, `.../authors` (`{"authors":[...]}`), `.../narrators`, `.../search?q=`,
  `.../playlists`, `GET /api/collections`, `GET /api/playlists` (empty arrays are valid; captured), `GET /api/me/items-in-progress`
  (`{"libraryItems":[...with progressLastUpdate]}`), `GET /api/me/progress` (`{"mediaProgress":[...]}`).
* Covers: `GET /api/items/:id/cover?width=&height=&format=jpeg|webp&raw=1`; auth required (query `?token=` works); 404 without a cover
  (verified; the test item has none). Resizing is the server's job (`CacheManager`).

### 3.6 Playback sessions and streaming

* `POST /api/items/:id/play` body `{deviceInfo{clientName,clientVersion,deviceId,manufacturer,model,sdkVersion}, forceDirectPlay,
  forceTranscode, supportedMimeTypes[], mediaPlayer}` -> a session object (captured, `docs/audiobookshelf-captures/25-*`):
  `id, userId, libraryId, libraryItemId, bookId, episodeId, mediaType, mediaMetadata{...}, chapters[], displayTitle, displayAuthor,
  coverPath, duration, playMethod (0 direct, 1 direct stream, 2 transcode), mediaPlayer, deviceInfo{...}, serverVersion, date,
  dayOfWeek, timeListening, startTime, currentTime, startedAt, updatedAt, audioTracks[], libraryItem{...}`.
  `startTime`/`currentTime` come from the user's saved progress; **a finished item restarts at 0**
  (`PlaybackSessionManager.startSession`). A previous open session of the same user and device is closed first.
* **Direct play vs HLS:** direct play when `forceDirectPlay`, or not `forceTranscode` and the item can be played with
  `supportedMimeTypes`. Otherwise ABS runs ffmpeg and returns `playMethod: 2` with `contentUrl: "/hls/<session>/output.m3u8"`
  (verified with `supportedMimeTypes: ["audio/flac"]` on an MP3 book). **Voice does not use HLS** (it plays
  `/api/items/:id/file/:ino`); the official app sends `forceDirectPlay: true` (`plugins/capacitor/AbsAudioPlayer.js`) and handles
  an `/hls` content URL only as a fallback. A Bookx server can always answer `playMethod: 0` (verified safe for these clients; inferred
  for others).
* **Stream:** `GET /api/items/:id/file/:ino` (Bearer or `?token=`). Express `sendFile`: `206` with `Accept-Ranges: bytes`,
  `Content-Range`, correct `Content-Type` (`audio/mpeg`); an open range `bytes=0-` answers `206` with the whole file
  (`Content-Range: bytes 0-1629748/1629749`); a range past the end is `416` with `Content-Range: bytes */<len>`; `..%2f` in the
  `:ino` is `404` (all verified). `Cache-Control: public, max-age=0`.
* **Token-less track URL:** `GET /public/session/:sessionId/track/:index` (index is the 1-based track `index`) needs **no** Authorization:
  the session id is the secret (verified: 206 without any header). Used by ABS web and Chromecast; Bookx can skip it at first.
* `GET /api/items/:id/file/:ino/download` and `GET /api/items/:id/download` (zip) are the download endpoints (official app downloads
  with the former; permission `download`). `GET /api/items/:id/ebook/:fileid?` serves the e-book of an item.

### 3.7 Sync and progress

| Call | Body | Server effect (verified in source and traffic) | Answer |
|---|---|---|---|
| `POST /api/session/:id/sync` | `{currentTime, timeListened, duration}` | session position + listening time added; **media progress updated** with `currentTime`, `duration`; finished when `duration - currentTime < markAsFinishedTimeRemaining` (default 10 s) or the library's percent | `200 OK` (2 bytes, `text/plain`) |
| `POST /api/session/:id/close` | same, or `{}` (Voice sends `{}`: "an empty request only closes the session") | with a body: one last sync; always: session saved, closed | `200 OK` |
| `GET /api/session/:id` | - | the open session | JSON |
| `PATCH /api/me/progress/:libraryItemId[/:episodeId]` | any of `currentTime, duration, progress, isFinished, hideFromContinueListening, ebookLocation, ebookProgress, lastUpdate, finishedAt` | **overwrites unconditionally** (no timestamp check). `isFinished:true` sets progress 1; `isFinished:false` on a finished item zeroes `currentTime`; a changed `currentTime` un-finishes. `lastUpdate` (ms) is honoured as the row's `updatedAt` | `200 OK` |
| `PATCH /api/me/progress/batch/update` | `[{libraryItemId, ...}]` | same per entry | `200 OK` |
| `POST /api/session/local` | the local session JSON of the app (`id, libraryItemId, episodeId, mediaType, timeListening, currentTime, duration, startedAt, updatedAt, startTime, dayOfWeek, date, displayTitle, displayAuthor, deviceInfo, mediaPlayer`) | stores the session; **progress is updated only if the stored progress `updatedAt` is not newer than the session's `updatedAt`** (log line "Not updating progress ... because it has been updated more recently", seen here) | `200 OK` |
| `POST /api/session/local-all` | `{sessions:[...], deviceInfo}` | per session as above | `{"results":[{"id","success":true,"progressSynced":bool}]}` or `{"id","success":false,"error":"Media item not found"}` |
| `GET /api/me/progress/:libraryItemId[/:episodeId]` | - | - | the media progress or `404 Not Found` |
| `DELETE /api/me/progress/:id` | - | remove (by **progress id**) | `200`/`404` |

Media progress object (captured): `id, userId, libraryItemId, episodeId, mediaItemId, mediaItemType:"book", duration, progress (0..1),
currentTime (seconds, float), isFinished, hideFromContinueListening, ebookLocation (string|null), ebookProgress (0..1),
lastUpdate (ms), startedAt (ms), finishedAt (ms|null)`.

Bookmarks (captured): `POST /api/me/item/:id/bookmark {time,title}` -> `{libraryItemId,time,title,createdAt}`;
`PATCH` same path updates by `time`; `DELETE /api/me/item/:id/bookmark/:time`; `GET /api/me/bookmarks` -> `{"bookmarks":[...]}`.
Bookmarks are keyed by `time` (seconds, an integer in the web client) and carry no id.

### 3.8 Socket.IO

* Server: `socket.io` on `/socket.io` (and `<base>/socket.io`); client sends `auth` with the access token, server answers `init` (admins get
  the online users) or `auth_failed`. Events used by clients: `user_updated`, `user_item_progress_updated {id, sessionId,
  deviceDescription, data}`, `playlist_added`, `item_updated`, `author_*`, `series_*`, `stream_reset`, `user_session_closed`, ...
* **Official app** (`plugins/server.js`): connects with `transports: ['websocket']`, `upgrade: false`; on failure the store flag
  `socketConnected` stays false. Effects found: the connection indicator shows a cloud-off warning, the **bookmark button in the player
  is hidden** (`AudioPlayer.vue: v-if="... socketConnected"`), the item page does not redirect to a downloaded copy
  (`pages/item/_id/index.vue`), podcast pages are disabled. Playing, progress and sync **do not depend on it** (they use HTTP).
* **Voice:** no Socket.IO anywhere under `core/audiobookshelf` (verified by grep). **Lissen, KOReader plugins, aioaudiobookshelf
  REST client:** REST only (the library has an optional `SocketClient`).
* **ABS web client:** needs the socket for live data and its login view.

### 3.9 Things that change between versions (evidence of drift)

* 2.26.0: auth system. 2.15.1: session sync `duration` no longer required (comment in `syncSession`). 2.35.1: the KOReader plugin says
  `/api/session/local` is "the correct endpoint for v2.35.1+" (not verified in the source).
* Strict-schema clients break on field changes: Music Assistant issue "Audiobookshelf: podcast sync fails with SchemaError ... (ABS
  2.36.0)" (search result title; not read in full). `aioaudiobookshelf` uses `mashumaro` schemas, so **a Bookx response must contain
  every field the schema requires, with the right types** (e.g. `libraryId` string, `duration` float, `mediaMetadata` object).
* The ABS docs warn that many third-party apps use deprecated endpoints. Tracking cost is real but bounded: the surface Bookx needs is
  about 35 routes (section 5.4), and the recorded fixtures make a drift visible in CI.

## 4. Real traffic: the minimal flow

Captured with `build-aux/abs-capture.py` against ABS 2.38.0; **sanitised full exchanges (ids, tokens, IPs, password replaced) are in
`docs/audiobookshelf-captures/`** (44 files, one per exchange, numbered in call order) and are the seed of the conformance fixtures.
Trimmed extracts (field order as the server sends it):

```
POST /login   (x-return-tokens: true)  {"username":"root","password":"<PASSWORD>"}
200 {"user":{"id":"<id1>","username":"root","email":null,"type":"root","token":"<JWT>","mediaProgress":[...],
     "seriesHideFromContinueListening":[],"bookmarks":[],"isActive":true,"isLocked":false,"lastSeen":null,"createdAt":...,
     "permissions":{...},"librariesAccessible":[],"itemTagsSelected":[],"hasOpenIDLink":false,
     "refreshToken":"<JWT>","accessToken":"<JWT>"},
     "userDefaultLibraryId":"<id5>","serverSettings":{...,"version":"2.38.0",...},"ereaderDevices":[],"Source":"docker"}

GET /api/libraries/<id5>/items?limit=40&page=0&sort=media.metadata.title&minified=1&collapseseries=0
200 {"results":[{"id":"<id3>","ino":"117827245","libraryId":"<id5>","folderId":"<id6>","path":"/audiobooks/Whittier/Barbara Frietchie",
     "relPath":"Whittier/Barbara Frietchie","isFile":false,"mtimeMs":...,"addedAt":...,"updatedAt":...,"isMissing":false,
     "isInvalid":false,"mediaType":"book","media":{"id":"<id4>","metadata":{"title":"LibriVox Weekly Poetry","authorName":
     "John Greenleaf Whittier","narratorName":"","seriesName":"","genres":[],...},"coverPath":null,"tags":[],"numTracks":4,
     "numAudioFiles":4,"numChapters":4,"duration":828.184672,"size":6629480},"numFiles":4,"size":6629480}],
     "total":1,"limit":40,"page":0,"sortBy":"media.metadata.title","sortDesc":false,"mediaType":"book","minified":true,
     "collapseseries":false,"include":"","offset":0}

GET /api/items/<id3>?expanded=1   -> ... "media":{...,"audioFiles":[{index,ino,metadata{filename,ext,path,relPath,size,mtimeMs,...},
     duration,bitRate,codec,channels,chapters:[],metaTags{...},mimeType}],"chapters":[{"id":0,"start":0,"end":203.598005,
     "title":"Barbara Frietchie - Read by KH"},...],"ebookFile":null,"tracks":[{...audioFile fields...,"title":"<file name>",
     "startOffset":203.598005,"contentUrl":"/api/items/<id3>/file/117827247"}, ...]}

POST /api/items/<id3>/play  {"deviceInfo":{...},"forceDirectPlay":true,"forceTranscode":false,"supportedMimeTypes":[...],"mediaPlayer":"capture"}
200 {"id":"<id8>","userId":"<id1>","libraryId":"<id5>","libraryItemId":"<id3>","bookId":"<id4>","episodeId":null,"mediaType":"book",
     "mediaMetadata":{...},"chapters":[...],"displayTitle":"LibriVox Weekly Poetry","displayAuthor":"John Greenleaf Whittier",
     "coverPath":null,"duration":828.184672,"playMethod":0,"mediaPlayer":"capture","deviceInfo":{...},"serverVersion":"2.38.0",
     "date":"2026-11-29","dayOfWeek":"Sunday","timeListening":0,"startTime":0,"currentTime":0,"startedAt":...,"updatedAt":...,
     "audioTracks":[...as tracks above...],"libraryItem":{...}}

GET /public/session/<id8>/track/1   Range: bytes=0-1023
206 Content-Type: audio/mpeg  Accept-Ranges: bytes  Content-Range: bytes 0-1023/1629749  Content-Length: 1024  Cache-Control: public, max-age=0

POST /api/session/<id8>/sync   {"currentTime":30.5,"timeListened":10,"duration":828.184672}   -> 200 text/plain "OK"
GET  /api/me/progress/<id3>    -> {"id":"<id2>",...,"duration":828.184672,"progress":0.03682753500658848,"currentTime":30.5,
                                   "isFinished":false,"hideFromContinueListening":false,"ebookLocation":null,"ebookProgress":0,
                                   "lastUpdate":...,"startedAt":...,"finishedAt":null}
POST /api/session/<id8>/close  {"currentTime":61.0,"timeListened":5,"duration":828.184672} -> 200 "OK"
GET  /api/me/progress/<id3>    -> currentTime 61, progress 0.0736...
GET  /api/me/items-in-progress -> {"libraryItems":[{...minified item...,"progressLastUpdate":...}]}
PATCH /api/me/progress/<id3>   {"currentTime":120.0,"duration":828.18,"progress":0.1449,"isFinished":false} -> 200 "OK"
POST /api/session/local        {local session JSON, updatedAt older than stored progress} -> 200 "OK" (progress NOT changed)
POST /api/session/local-all    {"sessions":[],"deviceInfo":{...}} -> {"results":[]}
POST /api/me/item/<id3>/bookmark {"time":42,"title":"capture"} -> {"libraryItemId":"<id3>","time":42,"title":"capture","createdAt":...}
POST /logout                   -> {"redirect_url":null}
```

Observations that matter for the implementation: numbers are JSON floats in seconds everywhere (positions, durations, chapter
bounds); times of record are milliseconds since epoch; success answers of sync/close/PATCH are the literal text `OK` (clients ignore the body,
Voice uses `Response<Unit>`); the item `ino` values are numeric strings (they are file inodes on the ABS server; Bookx must invent
stable, unique-per-item file ids; clients only treat them as opaque path segments: Voice requires non-empty, no `/`).

## 5. The clients and the compatibility matrix

### 5.1 What each client does (from source)

**Voice** (`PaulWoitaschek/Voice`, `core/audiobookshelf/impl`, HEAD 2026-11-28; module first appears in tag `26.11.1`, commit
`513594085` of 2026-10-30 moved it into this layout, earlier history not traced). FOSS variant: on by default; Play variant: behind the
feature flag `audiobookshelf` (default off) (`AudiobookshelfFeatureFlag.kt`). A server that is connected stays when the flag is off.
* Needs server >= 2.26.0; talks to `status`, `login` (`x-return-tokens: true`), `auth/refresh` (header `x-refresh-token`), `logout`,
  `api/me`, `api/libraries`, `api/libraries/{id}/items?limit&page&minified=1`, `api/items/batch/get`,
  `PATCH api/items/{id}/media` (title/authors/series edits; only on a user edit), `PATCH api/me/progress/{id}`
  `{currentTime,duration,progress,isFinished?}`, bookmarks `POST|PATCH api/me/item/{id}/bookmark`,
  `DELETE .../bookmark/{time}`, `POST api/items/{id}/play`, `POST api/session/{id}/sync`, `POST api/session/{id}/close` (empty `{}` body),
  `GET api/items/{id}/cover?width=800&format=jpeg`, `GET api/items/{id}/file/{ino}` (Media3 `OkHttpDataSource` with the account
  token; ranges). No Socket.IO, no HLS, no `personalized`/series/authors.
* Model: server books are *remote books* (`abs://item/<id>`), library mirrored by paging `items` and `batch/get` (tracks, chapters).
  Chapters map to tracks (`BookMapping.kt`: one Voice chapter per track, marks inside). Offline: downloads go into a Media3 cache keyed by
  the `abs://` ids (`AudiobookshelfMedia.kt`).
* **Progress rule (`ProgressSync.kt`): "the newest position wins".** It remembers the server `lastUpdate` it last saw; if the server's
  `lastUpdate` is newer and differs it takes the server position, unless it is playing or its own `lastPlayedAt` is newer, in which case
  it sends. Listening: a session per stretch of listening, `sync` every **30 s** while playing, close 10 min after a pause
  (`ListeningSessionReporter.kt`). So **Bookx must return a believable `lastUpdate` (ms) per progress** and must not bump it on reads.
* Network: `network_security_config.xml` allows **cleartext HTTP** and trusts **system and user-installed CAs** ("Audiobookshelf servers
  run at home: on plain http ... or with certificates the listener installed").

**Official app** (`advplyr/audiobookshelf-app`; Nuxt/Capacitor UI + Kotlin player service). From grep of Kotlin and JS: `GET /ping`,
`POST /api/authorize`, `POST /login` (+ `x-return-tokens`), `POST /auth/refresh`, `POST /logout`, `GET /api/libraries?include=stats`,
`GET /api/libraries/{id}/personalized`, `.../items?...&filter=series.<b64>|authors.<b64>`, `.../series?minified=1&sort=name&limit=10000`,
`.../collections?...`, `.../authors`, `.../search?q=`, `GET /api/items/{id}?expanded=1[&include=progress]`, `.../cover`,
`POST /api/items/{id}/play[/{episodeId}]` (`forceDirectPlay: true`), `GET|POST /api/session/{id}[/sync|/close]`,
`POST /api/session/local`, `POST /api/session/local-all`, `PATCH /api/me/progress/{id}`, `GET /api/me`, `GET /api/me/items-in-progress`,
`GET /api/me/listening-stats`, `GET /api/series/{id}`, `GET /api/collections/{id}`, `GET /api/playlists/{id}`,
`GET /api/items/{id}/file/{ino}/download`, `.../ebook` download, plus podcast routes, and **Socket.IO** (section 3.8). It checks the server
version: below 2.26 it keeps the legacy `user.token`, from 2.26 it uses access + refresh tokens and forces a re-login if it holds an old
token. Cleartext HTTP allowed (`usesCleartextTraffic="true"`, and `cleartextTrafficPermitted="true"`).

**Lissen** (`GrakovNe/lissen-android`): Retrofit interface (verified list): `login`, `auth/refresh`, `api/authorize`, `api/me`,
`api/libraries`, `.../{id}`, `.../items`, `.../authors`, `.../narrators`, `.../personalized`, `.../playlists`, `.../search`, `.../stats`,
`api/items/{id}`, `.../cover` (+`?raw=1`), `api/items/batch/get`, `POST api/items/{id}/play[/{episodeId}]`, `POST api/session/{id}/sync`,
`POST api/session/local-all`, `GET api/me/progress/{id}`, bookmarks `POST|DELETE`, `api/authors/{id}[?include=items]` and `/image`.
No `PATCH me/progress`, no socket usage found in the interface.

**KOReader `audiobook.koplugin`** (`stradichenko`, 2026-11-28; `absclient.lua`, **run here**): `GET /status` and `ping` (it calls
`GET /api/libraries` as the ping, which needs the token), `POST /login` (takes `data.token or data.user.token`: **legacy token only,
no refresh**), `GET /api/libraries`, `.../items?limit&page&sort&minified=1`, `GET /api/items/{id}?expanded=1`, `GET /api/items/{id}/cover`
(URL for the plugin's own download), `GET /api/me/progress/{id}`, `POST /api/session/local` (body `{libraryItemId, currentTime, duration,
isFinished, timeListened:0}`, no session `id`, no `updatedAt`), `POST /api/session/local-all` (**body is a bare JSON array**), and a file
download by URL. Its docs ask for "ABS v2.0 or later". It is the one real e-reader audiobook client, and it only works if the server keeps
accepting a non-expiring `user.token`.

**KOReader `audiobookshelfbridge`** (`theryanmc`): browse and download **e-books** to KOReader: `/status`, `/login`, `/auth/refresh`,
`/logout`, `/api/me`, `/api/libraries`, `.../items`, `/api/items/batch/get`, `/api/items/{id}`, `/api/authors/{id}`; the e-book download
URL was not traced. Relevant to phase 3 only.

**`aioaudiobookshelf`** 0.2.2 (**run here**; used by the Music Assistant provider and Home Assistant): `login`, `auth/refresh`, `logout`,
`api/authorize`, `api/libraries[/{id}[/items|/series|/collections|/playlists|/personalized|/filterdata|/authors|/narrators]]`,
`api/items/{id}`, `api/items/batch/get`, `/api/items/{id}/play`, `api/session/{id}[/sync|/close]`, `session/local[-all]`,
`api/me`, `me/progress`, `me/items-in-progress`, `me/listening-sessions`, bookmarks, playlists, collections, series, authors,
podcast episodes, and an optional Socket.IO client. Strict `mashumaro` schemas (section 3.9).

**ABS web client** (`client/`, Nuxt SPA, GPL-3.0): about 50 distinct calls in components and pages: everything above plus admin
(users, backups, API keys, notifications, logger, tools, RSS feeds, podcasts) and Socket.IO. Same-origin only: `axios.baseURL =
routerBasePath` (default `/audiobookshelf`).

**Not read:** ShelfPlayer (iOS), Plappa (iOS), Absorb, AudioBooth, SoundLeaf, Still, Storii, Verbara, Voca, yaabsa, Harmshelf; Linux and
terminal clients found by search: absotui (Rust TUI, VLC/mpv), Toutui (Rust TUI), pine (Go TUI, mpv), tinybookshelf (Qt5), Skald (desktop),
abs_flutter. They are ABS clients, therefore a subset of the same API; their exact needs are not verified.

### 5.2 Matrix (client x endpoint)

R = used in the normal flow (found in source), o = optional / feature-specific, - = not used, ? = not checked. Columns: **V** Voice,
**A** official app, **L** Lissen, **K** KOReader `audiobook.koplugin`, **B** `audiobookshelfbridge`, **P** `aioaudiobookshelf`,
**W** web client. "Tier" is the phase that implements it.

| Endpoint | V | A | L | K | B | P | W | Tier |
|---|---|---|---|---|---|---|---|---|
| `GET /status` | R | R | ? | R | R | - | R | 1a |
| `GET /ping` | - | R | ? | R | - | - | R | 1a |
| `POST /login` | R | R | R | R | R | R | R | 1a |
| `POST /auth/refresh` | R | R | R | - | R | R | R | 1a |
| `POST /logout` | R | R | ? | - | R | R | R | 1a |
| `POST /api/authorize` | - | R | R | - | - | R | R | 1a |
| `GET /api/me` | R | R | R | - | R | R | R | 1a |
| `GET /api/libraries` | R | R | R | R | R | R | R | 1a |
| `GET /api/libraries/:id` | - | o | R | - | - | R | R | 1a |
| `GET /api/libraries/:id/items` | R | R | R | R | R | R | R | 1a |
| `POST /api/items/batch/get` | R | - | R | - | R | R | - | 1a |
| `GET /api/items/:id[?expanded=1]` | - | R | R | R | R | R | R | 1a |
| `GET /api/items/:id/cover` | R | R | R | R | ? | o | R | 1a |
| `GET /api/me/progress/:id` | - | o | R | R | - | R | R | 1a |
| `PATCH /api/me/progress/:id` | R | R | - | - | - | R | R | 1a |
| `PATCH /api/me/progress/batch/update` | - | - | - | - | - | o | - | 1a |
| `GET /api/me/items-in-progress` | - | R | - | - | - | R | R | 1a |
| `GET /api/me/progress` | - | - | - | - | - | R | - | 1a |
| `POST|PATCH|DELETE /api/me/item/:id/bookmark` | o | o | o | - | - | o | R | 1a |
| `POST /api/session/local` | - | R | - | R | - | R | - | 1a |
| `POST /api/session/local-all` | - | R | R | R* | - | R | - | 1a |
| `POST /api/items/:id/play` | R | R | R | - | - | R | R | 1b |
| `POST /api/session/:id/sync` | R | R | R | - | - | R | R | 1b |
| `POST /api/session/:id/close` | R | R | ? | - | - | R | R | 1b |
| `GET /api/session/:id` | - | R | ? | - | - | R | - | 1b |
| `GET /api/items/:id/file/:ino` (Range) | R | R | R | R | - | via contentUrl | R | 1b |
| `GET /public/session/:id/track/:i` | - | - | - | - | - | - | o | 1b (optional) |
| `GET /api/libraries/:id/personalized` | - | R | R | - | - | R | R | 2 |
| `GET /api/libraries/:id/series|collections|authors|narrators|search|stats` | - | R | R | - | o | R | R | 2 |
| `GET /api/series/:id`, `/api/collections/:id`, `/api/authors/:id` (+image) | - | R | R | - | R | R | R | 2 |
| `GET /api/playlists`, `/api/collections` | - | R | R | - | - | R | R | 2 (empty lists) |
| `GET /api/me/listening-stats` | - | o | - | - | - | o | R | 2 |
| `GET /api/items/:id/file/:ino/download`, `/api/items/:id/download` | - | R | - | R | ? | - | R | 2 |
| Socket.IO `/socket.io` | - | R (degrades) | - | - | - | o | R | 2 |
| `GET /api/items/:id/ebook`, `ebookLocation`/`ebookProgress` | - | o | - | - | R | - | R | 3 |
| `PATCH /api/items/:id/media`, `POST /api/items/batch/update` | o | - | - | - | - | - | R | never (read-only library) |
| `DELETE /api/items/:id`, admin routes (users, backups, tools, scan ...) | - | - | - | - | - | - | R | **never** |
| `/hls/:stream/:file`, transcode | - | o | - | - | - | - | R | never |
| podcasts | - | R | R | - | - | R | R | never (out of scope) |

`K*`: the plugin sends a bare array to `local-all`; the real ABS ignores it silently (section 5.3).

### 5.3 Union, intersection, tolerance (the conformance target)

* **Intersection (every audio client, "ABS compatible" minimum):** `/status`, `/ping`, `POST /login`, `GET /api/libraries`,
  `GET /api/libraries/:id/items`, an item read (`/api/items/:id?expanded=1` or `batch/get`: implement both), cover, `GET /api/items/:id/file/:ino`
  with `Range`. For **writing progress** the clients do not share one call: Voice `PATCH me/progress` + session `sync`/`close`, the app
  `PATCH` + sessions + `local`, Lissen session `sync` + `local-all`, KOReader `local`. All of them converge on one internal
  "update progress" function, so implement all three paths on it (cheap). Refresh tokens are needed by every client except K.
* **Union by popularity (inferred, no download counts were checked):** official app and Voice first (Phase 1/2), then Lissen, then the
  integrations (aioaudiobookshelf), then the web client (Phase 4, blocked on the licence/hosting decision).
* **Tolerance of missing endpoints:** the clients do **not** all tolerate absent routes. Evidence: the official app's home screen calls
  `personalized`, `series`, `collections`, `authors`; a `404` there shows an error banner or an empty tab (inferred from the source,
  **not tested on a device**). Voice calls none of them. Plan: answer every route in the matrix with a valid empty or minimal JSON
  (`{"results":[],"total":0,...}`), never a 404 for a route a client calls at start-up. That is what a fresh real ABS does (captured:
  `series`, `collections`, `playlists` all empty-but-valid).
* **Quirks to copy, not fix:** (1) `PATCH me/progress` overwrites with no timestamp rule while `session/local` is last-update-wins; (2)
  `local-all` with a bare array returns nothing and changes nothing (the KOReader plugin's batch sync is therefore a no-op on a real ABS:
  verified here, progress stayed at the earlier value); (3) sync/close answer text `OK`, not JSON; (4) starting a session on a finished
  item restarts at 0; (5) a missing progress is `404`.

### 5.4 The conformance surface in numbers

Tier 1a+1b: 31 routes. Tier 2: about 12 more. Never: every admin and mutation route that edits the library (the sync rule of
`docs/sync-rules.md`: nothing that a sync does may delete or alter a book file; the ABS delete/edit/scan/upload/backup/tools
routes are simply not implemented, which also keeps the server read-only for files).

### 5.5 The ABS web client: can Bookx serve or reuse it?

* It is a **separate Nuxt build inside the ABS repository** (`client/`, built to `client/dist` and served by the server). It talks to
  its own origin only (`axios.baseURL = routerBasePath`, default `/audiobookshelf`, `process.env.ROUTER_BASE_PATH`), uses cookies/JWT,
  needs Socket.IO, and its feature set is the admin UI (users, libraries, backups, scans, metadata matching, tools). **It cannot be
  pointed at another server** by configuration; it would have to be served by Bookx from the same origin (a static bundle under the
  same host and prefix) and Bookx would need most of the admin API to avoid dead screens.
* **Licence (reported, not decided):** the ABS repository is GPL-3.0 (`package.json` `"license": "GPL-3.0"`, `LICENSE` is GPLv3).
  Bookx is `GPL-3.0-or-later` (workspace `Cargo.toml`). Bundling the client bundle into Bookx releases or the Flatpak is a
  redistribution of GPL-3.0 code: allowed by a GPL-3.0 project, the combined work is distributed under GPL-3.0, and Bookx would have to
  list it in `NOTICE.md` with the source offer (the build recipe or a pinned tag). Without source being bundled, "load it from the user's
  own ABS server" is not possible. What an independent re-implementation of the API (no ABS code copied) implies: protocol and field
  names are interface facts; the server routers and controllers were **read to learn the behaviour, no code is copied**, and the
  fixtures here are recordings of our own requests against a throwaway server (the fixture content is an ABS-shaped JSON of public
  test data; consider keeping only the structure if a lawyer is asked). The trademark "Audiobookshelf" should not be used as the name
  of the Bookx feature ("Audiobookshelf-compatible API" is a factual statement; ask before putting the logo in the UI).
* Recommendation (for the owner to decide): do not ship the web client in Phase 1 to 3. Bookx already has its own web page (`/app`).

## 6. Bookx today

All facts read in the repository at `origin/main` (`9b261b6`).

| Area | Where | Notes |
|---|---|---|
| Audio domain (GTK-free) | `crates/bookx-audio` (`model`, `scan`, `state`, `link`, `probe`, `id3`, `mp4`, `decode`, `stretch`, `player`, ...) | no dependency on any other Bookx crate (only `symphonia`); `AudioBook{title, authors, narrator, series, parts[Part{path,title,duration_ms,format}], chapters[Chapter{title,start_ms,end_ms,part}], total_ms}`; position = ms from the start of the whole book |
| Per-book state | `bookx_audio::state::State{position_ms, speed, bookmarks[Bookmark{id,position_ms,note,created}], updated(unix s), finished}` | one JSON file per book in `<config>/audiobooks/<sha256(path)[..8]>.state.json` (`src/audiobook.rs::state_file`); 1000 bookmarks max |
| Scan cache | `<config>/audiobooks/<key>.json` | `AudioBook` manifest; invalid when a part is missing |
| Catalogue integration | `src/audiobook.rs` | an audiobook is a catalogue `Book` whose file is a generated stub EPUB; resource kind `AUDIOBOOK` (`crate::core::formats`) holds the folder/file path (absolute); identifier scheme `bookx-audiobook` (`MARKER`) means "made by an import". Position mirrored as `Book.position` (chapter + fraction) |
| Listening session | `src/audiobook.rs::Listening` | owns the `Player`, sleep timer (`bookx_tts::SleepTimer`), stats (`bookx_lookup::stats::StatsStore`, `listening.json`), persists every 5 s; **GTK-free code but app-crate-local** (uses `crate::i18n`, `crate::core`, `crate::reading_stats`) |
| E-book link | `bookx_audio::link` (chapter anchors, interpolation) + `src/audiobook.rs::{ebook_to_audio_ms, audio_to_ebook, continue_in_audiobook, continue_reading}`; pairing `src/audiobook_link.rs` + `bookx_sources::audiobooks` | manual "Continue in Audiobook / Continue Reading"; an e-book with a linked audiobook has the `AUDIOBOOK` resource but no marker |
| UI | `src/ui/audiobook_player.rs`, `src/mpris.rs` | GTK only |
| Servers | `crates/bookx-serve`: `server.rs` (`handle(cfg, req) -> Response`, pure), `net.rs` (hyper transport, `Limits`), `http.rs` (`Request`, `Response`, `parse_range`), `hostguard.rs`, `accounts.rs` (Argon2id `keyhash`, `Account{name,hash,collections}`, `Access`), `kosync.rs`, `opds.rs`, `cert.rs` (self-signed), `qr.rs` | `LibraryProvider = Arc<dyn Fn() -> LibrarySnapshot>`; snapshot = root + `Vec<Book>`; `Book` has `file` (EPUB), `cover`, `meta` |
| In-app server | `src/sharing.rs` (`ShareSettings`: port, lan, password, kosync, annotations, https, cert, allowed_hosts, trusted_proxies, public_prefix, accounts, guest_collections), UI `src/ui/*` (share window with QR) | |
| Headless | `bookx-cli serve` (`crates/bookx-cli/src/lib.rs`, `ServeArgs`: `--bind --port --user --read-only --kosync --account name:pw:collections --guest-collection --trusted-proxy --public-prefix --tls-cert/--tls-key --allow-host`) | |
| Catalogue DB | `crates/bookx-store` `SqliteStore`, `SCHEMA_VERSION = 10`, `PRAGMA user_version`, a pre-update copy `*.pre-vN` and `migration_safety.rs` | |
| Secrets | `crates/bookx-secrets` (`SecretStore`, Secret Service via `oo7`, fallback `secrets.vault` Argon2id + ChaCha20-Poly1305, memory in tests) | |

**Can `bookx-cli serve` serve audiobooks today? No (confirmed by reading).** `route_download` only serves
`/download/<id>.epub` from `Book.file` (for an audiobook that is the generated stub EPUB, not audio); the audio state and the scan cache live in
the app's config directory, which `bookx-cli` does not know; no server module has a notion of parts, chapters or positions; `Response.body`
is a `Vec<u8>` and `net::to_hyper` wraps it in `Full<Bytes>`; `serve_file` reads a plain `GET` with `std::fs::read` and a range with
`read_range` into a `Vec` (64 MiB pre-allocation cap, unbounded read length). KOSync stores one `Progress{document, progress, percentage,
device, timestamp}` per user and document in a JSON file (`kosync::JsonFileStore`) and the client decides conflicts; Bookx's own sync rule is
"position, notes, bookmarks move; files never" (`docs/sync-rules.md`).

**How Bookx merges positions elsewhere:** KOSync keeps the last write and offers the user a jump (`offer_jump`, `src/sync_live.rs`;
"nothing ever moves the page by itself"); the Kobo/KOReader cable sync uses `syncplan` with a "restarted" gate and lists conflicts. There is
no furthest-wins rule for positions today.

## 7. Phase 0: move the audiobook logic out of the GTK app

**Goal (owner decision):** everything about audiobook data lives in GTK-free crates, so `bookx-cli serve` and the app share it. Rules to
obey: `bookx-core` never depends on GTK; library crates are `#![forbid(unsafe_code)]`; crates meet in `contracts.rs`.

### 7.1 Target layout and why

```
bookx-audio        unchanged: tags, scan, model, state types, decode, player (no bookx deps)
bookx-core         + contracts.rs: ListenStore trait and plain data types (additive)
bookx-store        + schema v11 tables, implements ListenStore
bookx-audiobooks   NEW (GTK-free, forbid(unsafe_code)): catalogue integration + domain logic
bookx-serve        + abs/ module: ABS-compatible router; reads audiobooks through a provider closure, not through bookx-audio
bookx-cli          serve --abs; wires store + audiobooks + serve
bookx (app)        keeps ui/, mpris, Listening session glue; calls bookx-audiobooks
```

* **Why a new crate and not `bookx-audio`:** `bookx-audio` has no Bookx dependencies (only `symphonia`) and is the cleanest unit in the
  workspace; the catalogue integration needs `bookx-core` (`Library`, `Book`, `Resource`, `opf`). Mixing them would make every audio parser test
  link the library layer. **Why not `bookx-serve`:** `bookx-serve` depends only on `bookx-core`; the protocol must not know how audio is
  scanned. **Why not `bookx-store`:** it is persistence; domain rules (merge, mapping, import) are not.
* **Dependency direction (no cycles):** `bookx-audiobooks -> {bookx-core, bookx-audio, bookx-lookup (stats)}`; `bookx-store -> bookx-core`
  (implements the trait; does not depend on `bookx-audiobooks`); `bookx-serve -> bookx-core` only (gets a
  `Arc<dyn AudiobookProvider>` closure like `LibraryProvider`); `bookx-cli -> all`; `bookx (app) -> all`. `Listening` (player, sleep timer,
  `bookx_tts::SleepTimer`) stays in the app for now: the server never plays audio, and moving it would pull `bookx-tts` into the new crate.

### 7.2 What moves where

| From (`src/audiobook.rs` unless noted) | To | Notes |
|---|---|---|
| `MARKER`, `key_of`, `is_audio_source`, `is_audiobook`, `is_own`, `audio_path`, `metadata_of`, `describe_html`, `prepare`, `after_import`, `import_now`, `Loaded`, `load`, `load_book_at`, scan cache read/write | `bookx-audiobooks::{catalogue, import}` | `data_dir()` becomes a parameter (`AudioDirs{cache, unpacked}`), no `crate::config`; CLI passes its own |
| `text_chapters`, `ebook_to_audio_ms`, `audio_to_ebook`, `continue_in_audiobook`, `continue_reading` (and `src/audiobook_link.rs` pairing glue: `scan_candidates`, `pair_candidates`, `find`, `link`, `unlink`, `resource_for`) | `bookx-audiobooks::link` | already GTK-free; `trf` message text in `describe` stays in the app (UI string) |
| `Progress`, `Progress::read_pos`, `Listening::progress` math | `bookx-audiobooks::progress` | pure functions: `(AudioBook, pos_ms, finished) -> Progress` |
| `bookx_audio::state::{State, Bookmark}` | stays in `bookx-audio` (file format of the old state files), and `bookx-audiobooks::state` converts to/from the new store types; the JSON files are read once by the migration | |
| `progress_text`, `length_text`, `Sleep`, `Listening`, `listening_summary` | stay in the app | UI strings and playback |
| new: `bookx-audiobooks::abs_model` | `AbsItemView` (what the router needs: ids, title, authors, narrator, series, chapters, tracks with `{index, file_id, rel path, size, mime, start_ms, duration_ms}`, cover path, duration, size, added/updated), built from `Book + AudioBook` | the serve layer sees plain data, no `bookx-audio` types |
| new: `bookx-audiobooks::merge` | pure merge rules (section 8.3) | unit tested |

Not moved: `src/ui/audiobook_player.rs`, `src/mpris.rs`, `Msg::PlayAudio`, the dev hooks (`audio:*`), which keep working because the app
calls the same functions through the new crate.

### 7.3 Catalogue (SQLite) changes: schema v11

Rule (`docs/design-audit.md` section 4, `AGENTS.md`): numbered migration in **one transaction** on open, the pre-update copy
(`*.pre-v10`) and check, an older Bookx refuses a newer database with a clear message, a test that opens a v10 database and one built by
the previous release's code and proves nothing is lost, counts equal before and after, budget for big libraries.

```
audio_state   (user TEXT NOT NULL, book_id INTEGER NOT NULL, position_ms INTEGER NOT NULL, speed REAL NOT NULL DEFAULT 1.0,
               finished INTEGER NOT NULL DEFAULT 0, updated_ms INTEGER NOT NULL, device TEXT NOT NULL DEFAULT '',
               PRIMARY KEY (user, book_id))            -- user '' = the person at this computer
audio_bookmark(user TEXT, book_id INTEGER, id TEXT, position_ms INTEGER, note TEXT, created_ms INTEGER, PRIMARY KEY (user, book_id, id))
audio_session (id TEXT PRIMARY KEY, user TEXT, book_id INTEGER, started_ms INTEGER, updated_ms INTEGER, listened_ms INTEGER,
               start_pos_ms INTEGER, end_pos_ms INTEGER, device TEXT, source TEXT)   -- listening log + local-session dedupe
audio_part    (book_id INTEGER, idx INTEGER, rel_path TEXT, size INTEGER, mtime_ms INTEGER, duration_ms INTEGER, mime TEXT,
               file_id TEXT NOT NULL, PRIMARY KEY (book_id, idx))                     -- replaces the JSON scan cache
audio_chapter (book_id INTEGER, idx INTEGER, title TEXT, start_ms INTEGER, end_ms INTEGER, PRIMARY KEY (book_id, idx))
abs_token     (id TEXT PRIMARY KEY, user TEXT, kind TEXT, hash TEXT, created_ms, last_used_ms, expires_ms, device TEXT, revoked INTEGER)
```

* Migration data: each `*.state.json` is matched to its book through the book's `AUDIOBOOK` resource path (`key_of(path)`), converted to the
  `user = ''` row; the state files are **kept** one release (copied, not moved), bookmarks converted with their ids; scan caches rebuilt
  lazily (not migrated; they are a cache). `listening.json` stays where it is (`StatsStore`).
* Headless needs: the catalogue already lives in the library folder; the new tables make the audio state travel with the library (backup,
  `bookx-cli`), which the files under `~/.config/bookx/audiobooks` do not.
* A bookmark's identity in ABS is its `time`; Bookx keeps its own ids and maps by rounded second (section 8.2).
* Existing sync rule applies: **no migration or sync step may delete an audiobook, its files or its history**; test mirrors
  `a_device_that_deletes_everything_keeps_every_book...`.

### 7.4 Contract changes in `crates/bookx-core/src/contracts.rs` (cross-track; say so in the PR)

All additive; no existing signature changes.

```rust
pub struct ListenState { pub position_ms: u64, pub speed: f32, pub finished: bool, pub updated_ms: i64, pub device: String }
pub struct ListenBookmark { pub id: String, pub position_ms: u64, pub note: String, pub created_ms: i64 }
pub struct ListenSession { pub id: String, pub book_id: u64, pub started_ms: i64, pub updated_ms: i64,
                           pub listened_ms: u64, pub start_pos_ms: u64, pub end_pos_ms: u64, pub device: String, pub source: String }
pub trait ListenStore: Send + Sync {
    fn state(&self, user: &str, book: u64) -> Option<ListenState>;
    fn put_state(&self, user: &str, book: u64, s: &ListenState) -> Result<()>;      // caller applied the merge rule
    fn all_states(&self, user: &str) -> Vec<(u64, ListenState)>;
    fn bookmarks(&self, user: &str, book: u64) -> Vec<ListenBookmark>;
    fn put_bookmark(&self, user: &str, book: u64, b: &ListenBookmark) -> Result<()>;
    fn remove_bookmark(&self, user: &str, book: u64, id: &str) -> Result<bool>;
    fn put_session(&self, user: &str, s: &ListenSession) -> Result<()>;
    fn session(&self, user: &str, id: &str) -> Option<ListenSession>;
}
pub trait TokenStore: Send + Sync { /* issue, find-by-hash, rotate refresh, revoke, list, purge expired */ }
```

`Store` (books) is untouched. MCP (`bookx-mcp`) may later read `ListenStore`; not part of this work.

### 7.5 Steps (each mergeable, app works after each)

1. **Extract** `bookx-audiobooks` with the pure functions (`progress`, `merge`, `abs_model` skeleton, `link`) and re-export from
   `src/audiobook.rs` (`pub use bookx_audiobooks::...`) so call sites do not change. Tests move with the code. CI: clippy, the
   `audio_*` Broadway scenarios, unchanged.
2. **Catalogue + import** moves (`prepare`, `import_now`, `after_import`, `load`), `data_dir` becomes a parameter. `bookx-cli library add`
   gains audio import (today it cannot: noted in `docs/audiobook-notes.md`).
3. **Contracts + schema v11** in `bookx-store` with the migration, the data-loss test, the pre-update copy; the app still reads the state files
   (dual-write: it writes the file **and** the table), so a downgrade to the previous release still finds its files.
4. **App switches reads to the store** (`Listening::open`, `save_state`); state files only read by the migration and a fallback; a UI scenario
   proves resume after restart still works (`audio_resume` exists).
5. **Streaming body** in `bookx-serve` (section 9) with its own tests, usable by OPDS downloads too (fixes the unbounded `fs::read`).
6. **ABS module** (Phase 1) on top.

Estimate for steps 1 to 4: about 6 to 8 focused days (large, because the migration is user data and the dual-write must be proven).

## 8. Mapping, merge rules, multi-user

### 8.1 Identities

| ABS | Bookx | Rule |
|---|---|---|
| user `id`, `username`, `type` | `Account.name` (bookx-serve accounts), `type: "user"`; the in-app owner is a user of the same set; no admin or root exposed | the ABS user id is derived: UUIDv5 of `bookx-abs-user:<name>` (stable) |
| library | one library `Audiobooks` (`mediaType: "book"`), `id` stable UUID stored in settings; `folders` empty or one synthetic folder | items = catalogue books with the `AUDIOBOOK` resource and `is_own` (and, optionally, linked audiobooks of e-books: a setting) |
| item `id` | UUIDv5 of `bookx-abs-item:<library-uuid>:<book id>` | opaque to clients; no `/`; stable across restarts and restores; **never** the integer id alone (clients might compare ordering) |
| `ino` (track id) | decimal string from a stable hash of `(book id, part index, size, mtime)` | unique per item; changes when the file changes (Voice's download cache is keyed by `abs://item/<id>/track/<index>/<ino>`), so use content-stable inputs |
| tracks | `bookx_audio::model::Part` in order; `startOffset` = `part_start`, `duration` seconds float | `mimeType` from `Format` (`audio/mpeg`, `audio/mp4` for m4b/m4a/aac, `audio/flac`, `audio/ogg`, `audio/wav`); **Opus** parts are listed but cannot be streamed to Bookx's own player; clients (ExoPlayer) play Opus, so allow it for the server |
| chapters | `Chapter{title,start_ms,end_ms}` -> `{id: idx, start: s, end: s, title}` | seconds as floats |
| `media.duration` | `total_ms / 1000` | |
| cover | the book cover (catalogue `cover`) | resizing: see 9.4; first version serves the original if its content type is image/* and size is capped, `width`/`height`/`format` ignored |
| series, narrators, genres | `Book.meta` series/narrator, tags | `series[{id,name,sequence}]` ids derived like items |

### 8.2 Progress mapping

| ABS media progress | Bookx |
|---|---|
| `currentTime` s (float) | `position_ms = round(currentTime * 1000)`, clamped to `0..=total_ms`; the other direction `position_ms / 1000.0` |
| `duration` s | informational: ignored on write (Bookx knows `total_ms`); a large mismatch (> 2 s) is logged and the stored duration wins; echoed from Bookx on read |
| `progress` 0..1 | derived (`position_ms / total_ms`), never stored; on write only used if `currentTime` is absent |
| `isFinished` | `State.finished`; set when the client says so or when `total - position < threshold` (10 s default, ABS `markAsFinishedTimeRemaining`); the Bookx player's own finish rule is the same constant in the new crate |
| `lastUpdate` ms / `startedAt` / `finishedAt` | `updated_ms` (the time of the last accepted write; the client's `lastUpdate` is accepted if given and not in the future by more than a minute) / first write / when finished |
| `ebookLocation` / `ebookProgress` | Phase 3: for a book with a linked e-book (`bookx_audio::link`), the e-book fraction mapped from the audio position and back; null otherwise |
| speed | not part of ABS progress; kept in `audio_state.speed` (the web/official app keep playback rate on the device) |
| chapter | derived from the position (`AudioBook::chapter_index_at`); Bookx's catalogue `ReadPos{spine, frac}` is written through `AudioBook::to_readpos` as the app does now |

### 8.3 Conflict and merge rules

* Rule in Bookx today: last write wins locally (the app is the only writer) and KOSync offers the jump. For ABS the **protocol fixes the
  rules**, and clients rely on them, so mirror them exactly:
  1. `session/sync`, `session/close` (with body), `PATCH me/progress`: **apply unconditionally**, set `updated_ms = now`.
  2. `session/local` and `local-all`: **apply only if `session.updatedAt >= stored.updated_ms`**; always store the session in
     `audio_session` (dedupe by the client-supplied `id`; a repeated id updates, never duplicates).
  3. The app/UI path (the person listening in Bookx): the same newest-wins by `updated_ms`. Because Voice takes the server position only when
     the server `lastUpdate` is newer than what it last saw, **a read must never change `updated_ms`**, and a write of an **identical**
     position must not bump it either (avoids ping-pong between two devices).
  4. "Furthest wins" is **not** used for positions: it would make "go back 30 s" impossible and ABS has no such rule. Finished is sticky only
     until the next position write that is not within the threshold of the end (ABS rule, section 3.7).
  5. Never move a position backwards to earlier than the start of the last session's `startTime` by a server rule; the server is a
     store, the client decides (like KOSync).
* Safety: the same bookkeeping that protects books in `docs/sync-rules.md` applies: a sync can only create/update `audio_state`,
  `audio_bookmark`, `audio_session`; a test scans the ABS module for any call that removes a file or a book (extend `sync_rule.rs`).

### 8.4 Multi-user

* One ABS user per Bookx server account (`accounts.rs`), password hash = existing Argon2id `keyhash`; per-account **collections** (tags)
  filter the library exactly as for OPDS (`Access::allows(&Book)`), applied in **every** route including `batch/get`, covers, `file/:ino`,
  `play`, `me/progress/:id`, `local-all` (an id outside the account's collections answers `404`, never `403`, as OPDS does).
* `audio_state.user` is the account name; the person at the computer is `''` and is the owner account of the in-app server when sharing is
  on (login name `bookx`, `sharing::USER`). The in-app server today has a single shared password plus optional accounts: map "the
  `bookx` user" to the `''` state so the desktop player and the phone share one position, which is the point of the issue.
* A second account listening to the same book has its own position (rows keyed by user). The e-book catalogue position (`Book.position`)
  is mirrored only for the owner (`''`).
* ABS roles: all Bookx accounts are `type: "user"` with `permissions {download: true, update: false, delete: false, upload: false, ...}`;
  admin-only screens are not offered.

## 9. Streaming design

### 9.1 What exists and what is missing

`hyper` is already the transport (`net.rs`), with a connection cap, per-peer cap, header/body/idle timeouts, a minimum write rate
(`write_min_rate` 128 KiB/s with a write deadline of `write_timeout + bytes/min_rate`), a failed-login throttle (10 per 60 s, 429), a
trusted-proxy list, TLS. **Missing:** a response body that is not fully in memory. Plan: `Response` gets a second variant
(`Body::Bytes(Vec<u8>)` | `Body::File { path/handle, start, len }`); `net::to_hyper` maps it to a hyper body that reads 64 KiB chunks from a
file handle opened once (`tokio::fs`/`spawn_blocking` reads), so memory per stream is constant. `serve_file` uses it for **all** downloads (fixes
the whole-file `std::fs::read` for EPUBs too).

### 9.2 Range rules

* Single range only; `parse_range` already returns `Bytes{start,end}`, `Full`, `Unsatisfiable`. Add: multi-range (`bytes=0-1,5-6`) answered as the
  whole file or `416`, never multipart. Open-ended `bytes=N-` answered `206` with the rest (as ABS), streamed, not buffered. Suffix `bytes=-N`
  supported. `If-Range` ignored (always honours the range).
* Headers as ABS: `Accept-Ranges: bytes`, `Content-Range`, `Content-Type` from the part's mime, `Content-Length`; plus Bookx's
  `X-Content-Type-Options: nosniff`, `Cache-Control: private, max-age=0`.
* Caps: concurrent file streams per account (default 4), per peer (the existing `max_connections_per_ip`), total (existing
  `max_connections`); a stream that stalls under `write_min_rate` is dropped by the existing deadline. The `max_requests_per_connection` (1000)
  is fine for ranged players.
* A 24-hour file (a 1 to 2 GB `m4b`) is only ever read in chunks at the offsets clients ask for (ExoPlayer seeks with ranges); no
  transcoding, no ffmpeg, no cache. Seeking in VBR MP3 without a Xing header is the client's problem (same as ABS).

### 9.3 Which file may be read (path safety)

* The router never takes a path from the request. `:ino` and the item id are looked up in the catalogue table `audio_part` (`file_id`), which
  yields a stored `rel_path` and a root. The root is one of: the audiobook's linked folder/file (`AUDIOBOOK` resource, absolute), or the unpacked
  zip folder under `<config>/audiobooks/unpacked/`.
* Open sequence: join root + `rel_path` (a plain relative path with no `..`, no absolute, no NUL, re-validated by `scan::safe_rel` rules), **canonicalise,
  require `starts_with(canonical root)`** (the existing `safe_join`, which also defeats symlinks inside the folder), open the handle, then
  `fstat` the handle (regular file, not a FIFO/device) and **compare size and mtime with `audio_part`**; a mismatch answers `404` and flags the
  item for rescan (the file moved or changed, "linked folders that move"). Serve from that handle, never re-resolve the path after the check.
* Scanning never follows symlinks (already true: `docs/audiobook-notes.md`), so a symlinked part cannot appear in `audio_part`;
  a symlink created later fails the canonical-root check.
* Only files that belong to an item the **account may see** (collections filter) are reachable: the lookup is `(item -> account access) ->
  part`, one query, so there is no id enumeration across accounts.
* A linked folder that no longer exists: `isMissing: true` is reported in the item (as ABS) and the file answers `404`.

### 9.4 Covers

Cover bytes are read with the same containment check; only `image/*` content types by magic bytes (the scanner already accepts only JPEG, PNG, GIF,
WebP). `width/height/format`: version 1 ignores them (the apps accept any size; Voice asks for 800 px JPEG; check on device). A resizing
step would need an image decoder in the server (the `image` crate is not a `bookx-serve` dependency: **owner decision if wanted**).

### 9.5 Not needed

HLS, transcode, `/public/session/:id/track/:i` (optional), `/public/share/*`, downloads as zip (`items/:id/download`: Phase 2, streamed zip with
no compression, size cap).

## 10. Security checklist (docs/security.md section 8), filled in

Severity of the new exposure when the owner switches it on: **S1** (opt-in LAN server, same class as the content server).
"Test" names are the tests to write (none exist yet) in the style of `crates/bookx-serve/tests/{evil_wire,hardening,server_integration}.rs`.

### 10.1 The eight items of section 8

| # | Item | Answer for this feature | Mitigation | Proving test |
|---|---|---|---|---|
| 1 | Untrusted bytes | Yes: JSON bodies of login, sync, local sessions (clients can be hostile or buggy), `Range` header, query strings, path segments (`:id`, `:ino`, `:time`), `x-refresh-token`; the audio files' tags are already parsed by `bookx-audio` (budgets exist) | `serde_json` with typed structs (`deny_unknown_fields` **not** used on purpose: clients send extra fields), body cap `max_body` (1 MiB, `local-all` batches may need 4 MiB: per-route cap), depth limit through `serde_json` recursion limit, string length caps (title 1 KiB, note 2 KiB as `state::MAX_NOTE`), numeric clamps (`currentTime` finite, `0..=total`), max sessions per `local-all` (500) | `evil_abs.rs`: huge/deep/NaN/negative/`1e400` JSON, 10 MB body, 100 000 sessions, header with 10 000 range pairs, `Range: bytes=9999999999999999999-`, overlong ids; each must give 4xx within a time budget, no panic |
| 2 | Path from a file or the network | `:ino`/id are lookup keys, **never paths** (9.3); stored `rel_path` comes from the scanner/zip (`safe_rel`) | canonicalise + containment against the stored root, open by handle, fstat size/mtime match, no re-resolution; only `audio_part` rows | `abs_stream_rejects_traversal_symlink_and_moved_file`: `ino=../../etc/passwd`, `%2e%2e`, a symlink swapped in after the scan, a part replaced by a longer file, a deleted folder; zip-unpacked audiobook inside the data dir cannot read `config.json`/`secrets.vault` next to it |
| 3 | Executes something | No process spawned by the server; no ffmpeg; no shell | HLS/transcode not implemented (always direct play) | grep test (as `sync_rule.rs`): no `Command` in `abs/` |
| 4 | Listener or user-supplied URL | **Yes, a new route family on the existing listener** (no new port): off by default, loopback by default (`bind 127.0.0.1`), separate switch from OPDS/KOSync (a LAN user must opt in to "Audiobookshelf-compatible API"), same `hostguard` (Host/Origin), `net::Limits`, TLS option, `trusted_proxies`, `public_prefix`. No outgoing URL is fetched by the server (no SSRF surface) | Preferences switch + `bookx-cli serve --abs` (flag, never implied by `--bind 0.0.0.0` alone); a warning in the UI when cleartext on non-loopback (the Android clients want cleartext, 12) | `abs_is_off_by_default`, `abs_routes_pass_hostguard` (a wrong `Host` is refused on every `/api/*`, `/login`, `/status`), `abs_needs_the_switch` (404 when off even with credentials) |
| 5 | New dependency | Phase 1: **none** (own router on hyper; `serde_json`, `sha2`, `argon2` (keyhash), `uuid`-like v5 hashing: can be done with `sha2`, already present). Phase 2: a WebSocket implementation for Socket.IO (see 10.2) | prefer a minimal own engine.io v4 websocket framing (RFC 6455 is small) or `tungstenite` (MIT/Apache, `forbid(unsafe)` is not set by it) | `cargo deny` job (`ci.yml`), `NOTICE.md` entry, `cargo audit` state in `docs/security-log.md` |
| 6 | Secret | **Yes**: ABS access/refresh/legacy tokens and account passwords | tokens: 256-bit random from the OS RNG, **only a SHA-256 hash is stored** (`abs_token.hash`; a 256-bit random token needs no slow KDF), shown once; account passwords: existing Argon2id `keyhash`; the in-app share password already lives in the Secret Service/vault (`bookx-secrets`); nothing new in config/JSON/logs; `Config::secret_fields` updated if a field is added | `abs_tokens_are_not_stored_in_clear` (scan the db and settings file after issuing tokens), `secret_scan` tests of `src/config.rs`, `abs_errors_never_contain_a_token` |
| 7 | Widens a capability | Yes: a phone on the LAN can read **audio files** and **write listening positions/bookmarks/sessions**; it cannot add, change or delete books or files | statement added to the capability section of `docs/security.md` when implemented; second reviewer; routes that mutate library data are not registered | `abs_routes_are_a_closed_list` (a table test of every registered route and method; anything else is `404`/`405`) |
| 8 | Regression test | Every fix gets a failing-first test (rule) | `docs/security.md` section 6 process unchanged | per item above |

### 10.2 The extra items of the brief

| Topic | Answer | Mitigation | Test |
|---|---|---|---|
| Defaults | off; loopback; opt-in per feature; QR/address shown only when on | as item 4 | `abs_is_off_by_default` |
| Host-name guard | `hostguard::check` runs first for every route (`handle`) | unchanged; docs for reverse proxies via `--allow-host` | `abs_routes_pass_hostguard` |
| Trusted proxy | `X-Forwarded-For` believed only from listed proxies for the failed-login throttle | unchanged (`Limits.trusted_proxies`) | existing `x_forwarded_for_is_ignored_without_a_trusted_proxy` plus an ABS login variant |
| Authentication | `POST /login` checks the account (constant-time compare, Argon2id), issues access (1 h) + refresh (30 d, rotated on use, old one invalid) + legacy token only if the owner enables "legacy token" (KOReader plugin); `Authorization: Bearer` and `?token=` (required by ABS for stream URLs; query tokens end up in logs: strip from our logs, **never log the query string**) | rotation: refresh reuse of a rotated token revokes the whole token family; revocation: per device in the settings page, "log out everywhere"; expiry purge | `abs_refresh_rotation_and_reuse_revokes`, `abs_logout_revokes`, `abs_token_in_query_is_not_logged` |
| Rate limiting | the existing per-peer failed-credential throttle (`auth_max_failures` 10 / 60 s then 429) must count **ABS login failures and bad bearer tokens** (today it counts basic-auth failures only) | extend the counter to the `/login` and `/auth/refresh` failures and to 401s on `/api` | `abs_login_failures_are_throttled` |
| Authorisation / IDOR | every route resolves `(account, item)` through `Access::allows`; `me/*` routes use the account of the token, never an id in the path; `DELETE /api/me/progress/:id` takes the progress id and checks owner; `session/:id/*` checks the session's user | outside = `404` | `abs_account_cannot_read_another_accounts_items_progress_or_sessions` (two accounts, disjoint collections, every route, guess ids) |
| Streaming files safely | section 9.3: containment, handle, fstat, only visible parts, no symlinks, no enumeration | | `abs_stream_*` tests above |
| Range abuse | single range, no multipart, no amplification; open range streams (no buffering); per-account concurrent stream cap (default 4); idle and write-rate deadlines (existing) | | `abs_range_abuse` (1000 overlapping ranges, slow reader, 5 parallel streams > cap) |
| DoS, huge library | pagination enforced (`limit` max 200), `minified` item built from catalogue rows, not from files; `personalized`, `series`, `authors` computed from the catalogue with a cached snapshot per library version; no per-request disk scan; the first request on a 50 000-book library must stay under a budget | `perf_budgets.rs` for `abs items page` and `personalized` | `abs_items_page_budget` |
| DoS, slow clients | existing `Limits` (header/body/idle/write timeouts, connection caps) | | `hardening.rs` cases repeated on ABS routes |
| CORS / CSRF for the web client | no web client in Phase 1 to 3; **no CORS headers** (a browser page from another origin cannot read responses); mutations are `Authorization`-header based, not cookie based, so CSRF does not apply; **do not set cookies** (ABS sets `connect.sid`/refresh cookie: Bookx will not); `Origin` check of `hostguard` stays | if the web client is ever served, same-origin only | `abs_has_no_cors_and_sets_no_cookie` |
| Cleartext vs TLS | Android clients allow cleartext and user CAs (Voice, official app: section 5.1). Bookx has TLS (`net::tls_config`, `cert::generate_self_signed`, `--tls-cert/--tls-key`). A self-signed certificate works on Android **only if installed as a user CA**; Voice's `serverUrlCandidates` tries https first for public names and http first for local names; it refuses to send a password over http to a non-local host after a certificate error | default http on loopback; on LAN offer https with the self-signed certificate **and** the exact steps to install it; allow http on a private-address LAN with a visible warning; docs: use a reverse proxy with a real certificate for the internet | `tls.rs`-style test: ABS routes over TLS; `abs_password_never_over_non_local_http` is a client behaviour we cannot test, document it |
| Logging, PII | no tokens, passwords, query strings, e-book/audio titles or file paths in logs or the diagnostic report | the diagnostic-report redaction list gets the ABS route family and `x-refresh-token`; errors are plain `404`/`401` texts | `diagnostic_report` redaction test extended; `abs_errors_never_contain_a_token` |
| Socket.IO / WebSocket | Not needed for Phase 1. Phase 2 adds `GET /socket.io/?EIO=4&transport=websocket` upgrade: a new protocol parser (frames, 1 MiB frame cap, ping/pong, max connections per account 4, auth within 10 s or close, no server-initiated work, events limited to `init`, `user_item_progress_updated`) | own minimal implementation preferred, fuzz target for the frame parser | `evil_ws.rs`, fuzz target `abs_socketio` |
| Dependencies | none in Phase 1; see item 5; licences compatible (MIT/Apache-2.0) | `cargo deny` | CI |
| Fuzz and `evil_*` tests | `fuzz/` targets: `abs_json_bodies`, `abs_range_header`, `abs_path_segments`; `crates/bookx-serve/tests/evil_abs.rs` in normal `cargo test` | | as listed |
| Severity and process | S1 by the rubric when on; a bug that lets an unauthenticated peer read audio or another account's data is S1 (opt-in) and S0 if it became reachable by default; handling per section 6; advisory + regression test mandatory | | |

### 10.3 Items that could block, and what the owner decides

1. **Long-lived tokens for the legacy client** (KOReader `audiobook.koplugin` stores `user.token`, no refresh, no expiry). Options: (a) not
   supported (the plugin cannot log in); (b) opt-in "legacy token" per account, 256-bit, hashed, revocable, shown once, no expiry, labelled
   in the UI as "for older apps". Recommended: (b), default off.
2. **WebSocket dependency or own framing** for Socket.IO (Phase 2). Without it the official app works with a warning icon and no bookmark button.
3. **Cleartext on the LAN** (the clients are designed for it; Bookx's current policy for the content server also allows http). Decide the
   wording of the warning and whether `--abs` refuses `0.0.0.0` without TLS unless `--allow-cleartext` is given (recommended for the CLI,
   warning for the app).
4. **`?token=` in query strings** is part of the ABS protocol (media element URLs). Accepting it widens log/leak risk; recommended: accept only
   on `/api/items/:id/file/:ino`, `/api/items/:id/cover` and the public session track, not on mutations.
5. A **stream cap** default and a "who is listening" view (the audit log of `bookx-mcp` has the pattern).

No item is a hard blocker; (1) and (3) are product decisions.

## 11. Test strategy without a phone

### 11.1 What cannot be verified here

Android: no emulator or device (no Android SDK or KVM image in this environment; an emulator would not change the protocol-level result and
would take hours to set up and run the 20 MB+ apps; not attempted). iOS clients: no. So Voice and the official app are verified **by their
source** (what endpoints, which fields) and by equivalent clients, not by running them. A final manual pass with a real phone is a release
task (hardware test plan row).

### 11.2 Layers

| Layer | What | Where it runs | Phase |
|---|---|---|---|
| A. Fixture conformance | The recorded real-ABS exchanges (`docs/audiobookshelf-captures/`, regenerated by `build-aux/abs-capture.py`) become a table-driven test: for each exchange the Bookx router is called with the same request (ids mapped) and the **field-by-field structure of the response must be a superset** of the recorded one for the fields the matrix says clients read (type, presence, nullability, key order not needed); status code, content type and the literal `OK` bodies equal | `cargo test -p bookx-serve` (no network, no container) | 1a/1b |
| B. Fake client in Rust | One test per client flow replays that client's exact call sequence (Voice: `status, login, me, libraries, items(paged), batch/get, play, sync x3, close, PATCH progress`; official app: + `personalized, authorize, session/local`; Lissen; KOReader) against an in-process server with generated audio (`bookx_audio::testgen`), including **two devices** (conflict rules of 8.3), a hostile client (bad JSON), and streaming a 3 hour generated WAV through 100 ranged reads with constant memory | `cargo test -p bookx-serve` | 1a/1b |
| C. Real third-party clients | `build-aux/abs-client-smoke.py` (aioaudiobookshelf) and `build-aux/abs-koreader-probe.lua` (KOReader runtime + the plugin's own `absclient.lua`) pointed at `bookx-cli serve --abs` | local script + a CI job that downloads pinned versions (the KOReader linux tarball is 30 MB, `pip install aioaudiobookshelf==0.2.2`), skippable with `NET=0` | 1a/1b |
| D. Real-server diff | The same harness against a real ABS container and against Bookx, then diff the sanitised JSON of both (structure only): `build-aux/abs-capture.py` prints identical file names for both | manual before a release, and when ABS releases (a scheduled job could run it against `:latest`) | each phase |
| E. App/UI scenarios | Broadway scenarios in `build-aux/ui-tests.sh`: switch on in Preferences, the address and QR appear, accounts and tokens page, revoke; a dev command `share:abs-status` prints the listening port, account count and last sync time; progress written by the fake client shows in the player (`reader:ui-note` style) | CI (`ui-tests.sh`, own Broadway/D-Bus per scenario) | 1 |
| F. Compatibility matrix | `docs/` table (this one) with a "verified by" column: fixture / fake client / real client / device; updated by each phase | docs | all |

### 11.3 External clients: exactly how each is wired, what it verifies

| Client | Runnable here? | Wiring | Verifies |
|---|---|---|---|
| `aioaudiobookshelf` 0.2.2 | **yes, ran** (against real ABS 2.38.0) | `python3 -m venv .venv && .venv/bin/pip install aioaudiobookshelf==0.2.2 && .venv/bin/python build-aux/abs-client-smoke.py --url http://127.0.0.1:PORT --user U --password P`; CI step with the pinned pip version, `NET=0` skips | login/refresh path, schemas of libraries/items/sessions/progress/bookmarks (strict mashumaro, the most demanding parser), ranged stream, sync, close; Phase 1a/1b |
| KOReader runtime + `audiobook.koplugin` `absclient.lua` | **yes, ran** | download `koreader-linux-x86_64-v2026.07.1.tar.xz`, `git clone` the plugin at a pinned commit, `cd lib/koreader && PLUGIN=... ABS_URL=... ABS_USER=... ABS_PASS=... LD_LIBRARY_PATH=./libs ./luajit .../abs-koreader-probe.lua`; no display needed (only `socketutil` and gettext stubbed) | legacy token login, `local`/`local-all` tolerance, item read; Phase 1a. Full KOReader UI (SDL) was not started; `SDL_VIDEODRIVER=dummy` might allow it (untried) |
| ABS web client | only against ABS | would need a same-origin copy served by Bookx (5.5); out of scope | n/a |
| `absotui`, `Toutui` (Rust TUIs), `pine` (Go), `tinybookshelf` (Qt5), `abs_flutter` | not tried | each can be pointed at a URL + credentials; needs a terminal or display, and mpv/VLC for playback; try as a manual check after Phase 1b (they play with mpv/VLC which would also test ranged streaming and `contentUrl` handling) | Phase 1b manual |
| mpv | not installed here | `mpv --http-header-fields="Authorization: Bearer <token>" http://host/api/items/<id>/file/<ino>`, or `?token=` | ranged streaming, seeking; Phase 1b (and trivially scriptable: `ffprobe`/`curl -r` equivalents) |
| Home Assistant / Music Assistant | not tried (the provider is `aioaudiobookshelf`, covered above) | | |
| Android emulator | no | | |

### 11.4 Acceptance by phase

* **1a:** layers A, B (browse + progress + two-device conflict), C (both real clients pass `abs-client-smoke.py` up to `play`/`sync`/`close`
  without audio, i.e. a build that lacks `file/:ino` is expected to fail only the `Range` step) and E.
* **1b:** layers A+B with streaming, C with the Range step, memory budget test (RSS stays flat for a 3 hour file), `evil_abs.rs`, D diff clean on
  the intersection, manual: Voice + official app on a phone.
* **2:** socket handshake test with `python-socketio` as a real client (`pip install python-socketio[asyncio_client]`, the library `aioaudiobookshelf`
  uses), official-app indicator manual.
* **3:** e-book link round trip test; KOReader e-book plugin (`audiobookshelfbridge`) against the fixture.

## 12. Blockers and risks, ranked

| # | Risk | Severity | Resolution |
|---|---|---|---|
| 1 | **No streaming body in `bookx-serve`** (everything is `Vec<u8>`; `fs::read` of whole files) | blocks Phase 1b | step 5 of Phase 0 (section 9.1); also a latent memory bug for large EPUBs/CBZ downloads |
| 2 | **Audiobook logic and state live in the GTK app and in per-user files**; headless `bookx-cli serve` knows nothing | blocks Phase 1 | Phase 0 (section 7); schema v11 migration is user data: dual-write, copy, data-loss test |
| 3 | **Device compatibility cannot be proven here**: Voice, the official app, Lissen run on Android | high | layers A to D, a manual phone pass in the hardware plan, and say so in the release notes ("tested with: ...") |
| 4 | **Protocol drift**: ABS ships every few weeks (2.26 -> 2.38 in 16 months, new auth, `local` endpoints, schema changes that broke Music Assistant at 2.36); strict clients need exact types | medium, ongoing | fixtures regenerated from a real server each ABS release (a CI job against `:latest` that only reports), report an "ABS compatible version" in `/status`, a documented compatibility matrix, no promise beyond the matrix |
| 5 | **Tolerance of missing routes is unproven** (official app start-up calls `personalized`, `series`, `collections`, `authors`) | medium | answer all matrix routes with valid empty JSON in Phase 1a; confirm on a device |
| 6 | **Socket.IO** absent: warning icon, no bookmark button in the official app, web client unusable | medium (UX) | Phase 2, minimal; owner decides the dependency (10.3) |
| 7 | **Token model**: legacy non-expiring tokens (KOReader plugin) vs short-lived; refresh rotation correctness | medium | opt-in legacy token (10.3); refresh-reuse revokes family |
| 8 | **TLS/cleartext on Android**: self-signed certificates require a user-installed CA; both big clients allow cleartext on purpose | medium | document both paths in the wiki; the app shows the CA export for the self-signed cert; reverse proxy for the internet |
| 9 | **Discoverability**: the apps need `http(s)://host:port` typed in; ABS has no mDNS announcement the apps use (not verified) | low | the share window shows the address and a QR code (existing `qr.rs`), an ABS-flavoured text; Voice accepts addresses without a scheme and with a path |
| 10 | **Licensing/trademark**: re-implementing a protocol is fine; read the server, copied nothing; fixtures are recordings; web client bundling is GPL-3.0 redistribution (5.5); the name/logo | low to medium | owner decision; keep "compatible with Audiobookshelf clients" wording, no logo |
| 11 | **Library shape mismatch**: ABS items are folders of tracks with filesystem inodes; Bookx audiobooks may be a single file (`m4b`), a zip unpacked under the data dir, a linked folder that moves, or an e-book with a linked audiobook | medium | stable ids from `audio_part` (8.1), `isMissing`, rescan on stat mismatch (9.3) |
| 12 | **Position semantics**: chapters/tracks rounding, `duration` mismatch (clients compute against their own duration), Voice maps chapters to tracks | low | fixtures; clamps; stored duration wins |
| 13 | **Security surface** (new routes, tokens, streaming): see section 10; S1 when on | medium | checklist, tests, opt-in |
| 14 | **Maintenance**: about 35 routes and the matrix to keep current; a conformance suite is the cost control | ongoing | fixtures + weekly report job |
| 15 | **Concurrency of two writers** (the desktop player and a phone) on the same book | low | single catalogue writer (the lock file already guarantees one app/CLI process per library; the app's in-process server shares its `Library`), newest-write rule 8.3 |
| 16 | **Headless serve and the library lock**: `bookx-cli serve` opens the library; running the app at the same time is refused by the lock | low | by design; the in-app server is the way to share while the app is open |

## 13. Phased plan

Effort in focused engineering days for one agent/person (rough, +/- 40 %, includes tests and docs), cumulative risk is in Phase 0 and the
streaming body.

| Phase | Deliverables | Acceptance (proof) | Days |
|---|---|---|---|
| **0 Refactor** | `bookx-audiobooks` crate, `ListenStore` contract, schema v11 + migration + dual-write, app on the store, `bookx-cli library add` for audio, streaming `Response` body (also OPDS downloads) | existing `audio_*` Broadway scenarios, `audiobook-notes` tests moved and green, `migration_safety`-style tests (v10 -> v11 counts, copy, refusal of newer), perf budget unchanged, `cargo test --workspace`, `build-aux/coverage.sh` not below baseline | 8 to 12 |
| **1a Protocol core** | `abs/` module: routing, auth (login, refresh, logout, authorize, tokens, throttle), `status/ping`, `me`, libraries, items (minified + expanded + batch get), covers, progress (`GET/PATCH`, batch), sessions (`play` direct, `sync`, `close`, `GET session`, `local`, `local-all`), bookmarks, empty-valid `personalized/series/collections/authors/playlists/search`, `items-in-progress`, Preferences switch + accounts/tokens page + address + QR + wiki page + privacy row, `bookx-cli serve --abs` | layers A, B, C (without audio), E; `evil_abs.rs`; security checklist PR text; docs updated | 8 to 10 |
| **1b Streaming** | `file/:ino` + `public/session` with the streaming body, range rules, stream caps, safe open, stat verification, rescan flag | layers A, B (3 hour file, flat memory), C with Range, `evil_abs.rs` path/range cases, D diff, manual phone pass (Voice, official app) | 4 to 6 |
| **2 Fidelity and Socket.IO** | `personalized` shelves (continue listening, recently added, by series), series/authors/collections/search/stats, `file/:ino/download`, `items/:id/download` (stored zip), minimal Socket.IO, cover resizing (if approved) | python-socketio client test, official-app manual, fixtures for the new routes | 6 to 8 |
| **3 E-book side** | `ebookLocation`/`ebookProgress` <-> linked e-book (`bookx_audio::link`), `/api/items/:id/ebook`, KOReader e-book flow | round-trip test, `audiobookshelfbridge` fixture | 5 to 7 |
| **4 Extras** | web client decision, playlists, listening stats screens | | open |

Total to a shippable Phase 1a+1b including Phase 0: about **20 to 28 days**. Phase 1a alone without streaming is not useful to
people (section 1), only to integrations.

### 13.1 What the owner will see

* **Preferences > Sharing** (existing page `src/sharing.rs`, `ShareSettings`): a switch "Audiobookshelf-compatible server" (off by default;
  needs the server to be on), the address and QR code (reuse the share window), a per-account section: accounts (reuse `SharedAccount`:
  name, password, collections), "App tokens" list (device name, last used, revoke), a checkbox "Allow older apps (long-lived token)" off by
  default, a stream limit field (advanced), the HTTPS switch and certificate export, plain-language warning text for http on the LAN.
* **Privacy page** row: "Audiobookshelf-compatible server: serves audio and your listening position to apps you log in with. Off by default."
* **Wiki** page `wiki/docs/audiobookshelf.md` (how to connect Voice, the official app, KOReader; a compatibility table "tested with
  version x"; limits: no podcasts, no admin, no web client); `build-aux/wiki.sh` must pass; goes live with a release.
* **`bookx-cli serve`**: `--abs` (enable), uses existing `--account name:password:collections`, `--tls-cert/--tls-key`, `--trusted-proxy`,
  `--public-prefix`, `--allow-host`; new `--abs-legacy-token`, `--abs-max-streams N`, `--abs-compat-version 2.38.0`;
  `bookx-cli abs tokens list|revoke`, `bookx-cli abs capture-compare <url>` (maybe: the harness).
* **Dev hooks** (`AGENTS.md` conventions): `share:abs-status` (port, accounts, tokens count, last sync) for the Broadway scenarios.

### 13.2 What to decide first (Phase 0 spike)

A 2 day spike before anything: (1) build the fixture comparison table (layer A) for `login`, `items`, `play`, `sync`, `progress` against a stub
router to prove the field set; (2) prove the streaming body on a 3 hour generated file with flat memory; (3) list what `Listening` needs to
read from the store. Then the owner confirms the answers in section 15.

## 14. What could not be verified

* **Nothing ran on Android or iOS.** Voice, the official app, Lissen, ShelfPlayer, Plappa and the rest: endpoint lists come from source (or search
  results for the ones not read). Whether the official app tolerates an empty `personalized` or missing `series` is inferred, not observed.
* **Voice's earliest release with Audiobookshelf**: the module appears in tag `26.11.1`; older history was not traced; the Play-store variant is flag-off.
* **ShelfPlayer, Plappa, Absorb, AudioBook, SoundLeaf, yaabsa and the Linux/TUI clients**: not read; the claims about them are from the list of
  community apps (https://audiobookshelf.org/docs/documentation/community/community-apps) and search results only.
* **The ABS API docs page** was not diffed against behaviour; the e-book download path of `audiobookshelfbridge` and the exact server logic for
  `ebookLocation` were not traced.
* **Socket.IO wire behaviour** was read from the server source and the official app, not captured on the wire.
* **KOReader UI**: only the plugin's HTTP client module ran under KOReader's runtime; the plugin UI, download and playback paths did not.
* **mDNS/discovery**: ABS clients' use of discovery was not checked (none found in Voice's `ServerFinder`).
* **Transcoding/HLS** was seen only as `playMethod: 2` and the URL; it was not played.
* **Performance numbers for Bookx** (items page for 50 000 books, streaming CPU) do not exist yet.
* The date `2026-11-29` clock of this environment and the ABS 2.38.0 container were used as given.

## 15. Questions for the owner

1. **Scope of phase 1:** ship 1a and 1b together (recommended), or ship 1a first as "sync only" for integrations (Home Assistant, KOReader
   downloads excluded)? 1a alone does not make Voice or the official app useful.
2. **Legacy tokens** for the KOReader audiobook plugin: yes (opt-in per account) or no?
3. **Socket.IO** in Phase 2: own minimal WebSocket framing (no dependency) or a dependency (`tungstenite`)? Or leave out and live with the warning?
4. **The web client**: do not ship (recommended); or investigate bundling (GPL-3.0 redistribution, huge admin surface)?
5. **Name and logo**: "Audiobookshelf-compatible" wording only, without the logo?
6. **Which audiobooks are served:** only imported audiobooks (`is_own`), or also audiobooks linked to e-books (`AUDIOBOOK` resource on an EPUB)? Default only imported?
7. **Account model:** is the in-app owner (the person at the computer) the account `bookx`, sharing its position with the desktop player? Or a dedicated account?
8. **Cleartext policy** on the LAN for the CLI (`--abs` refuses `0.0.0.0` without TLS unless `--allow-cleartext`)?
9. **Cover resizing**: add an image decoder dependency to the server, or serve originals?
10. **Phase 0 timing**: is a schema v11 acceptable while other branches may also bump the schema (a rebase and renumber may be needed)?
11. Is the real-phone pass (Voice and the official app) something the owner can do before a release? It is the only thing this research could not do.

## 16. Harness and reproduction

Files added by this change (throwaway research tools; not part of CI):

| File | Purpose |
|---|---|
| `build-aux/abs-capture.py` | stdlib-only Python: drives a server the way the clients do and writes sanitised exchanges (tokens, ids, IPs, passwords replaced) to a folder; works against a real ABS now and against Bookx later (diff the folders) |
| `build-aux/abs-client-smoke.py` | the real `aioaudiobookshelf` client flow (needs `pip install aioaudiobookshelf`) |
| `build-aux/abs-koreader-probe.lua` | runs the plugin's own `absclient.lua` in KOReader's LuaJIT/luasocket (needs the KOReader tarball and the plugin source) |
| `docs/audiobookshelf-captures/` | the recorded real-server exchanges (ABS 2.38.0, public-domain test audio) = fixtures for layer A |

Reproduce the server (data under the cache folder, not `/tmp`):

```bash
mkdir -p ~/.cache/abs-research/{config,metadata,audiobooks/Whittier}
cp -r "~/Documents/Audiobooks/Barbara Frietchie" ~/.cache/abs-research/audiobooks/Whittier/
podman run -d --name abs -p 13378:80 -v ~/.cache/abs-research/audiobooks:/audiobooks:Z \
  -v ~/.cache/abs-research/config:/config:Z -v ~/.cache/abs-research/metadata:/metadata:Z ghcr.io/advplyr/audiobookshelf:latest
curl -s -X POST localhost:13378/init -H 'content-type: application/json' -d '{"newRoot":{"username":"root","password":"<pw>"}}'
python3 build-aux/abs-capture.py --base http://127.0.0.1:13378 --user root --password '<pw>' --create-library /audiobooks --out /tmp/x
# a new library needs a scan: POST /api/libraries/:id/scan, then run the capture again
podman rm -f abs && podman rmi ghcr.io/advplyr/audiobookshelf:latest && rm -rf ~/.cache/abs-research   # clean up
```

Gotchas found: a library created through the API is not scanned until `POST /api/libraries/:id/scan`; the capture tool exits with "library
has no items yet" until then; the login route is rate limited (`RateLimit-Limit: 40` per 600 s in the response headers, settings say 10 per 600 s), so loops of logins must be avoided.

## 17. Corrections and decisions found while implementing

* **Step 1 (login):** `/api/authorize` is a `POST` on the real server (section 3.4 is right; the task text said `GET`). Bookx answers both.
  A token that is only stored as a hash cannot be "shown once from a settings page and fetched again": the legacy token of an opted-in
  account is therefore created at **login** (a new one per login by an app that did not send `x-return-tokens: true`, at most 10 per account,
  oldest revoked), not looked up. The settings page (step 5) lists and revokes them. Section 10.1 item 6 stands otherwise.
* A bad `x-refresh-token` answers `401 {"error":"Invalid refresh token"}` (as recorded); a missing or malformed login body is `400`
  (not recorded from the real server: passport-local behaviour assumed, **not verified**).
* The failed-login limit counts 401s of `/login`, `/auth/refresh`, bad bearer tokens; **not** an access token that merely expired (an app
  with ten parallel requests after the hour would otherwise block itself).
* Refresh reuse has a 60 s grace window (owner decision 2026-11-29): see `docs/security.md` section 10.
* **Step 2 (catalogue):** a real server answers `personalized` with three shelves for a library with items (`recently-added`, `discover`,
  `newest-authors`, capture 11), so Bookx does too; only an empty library gets `[]`. Real item answers carry the absolute server path in
  `path`/`relPath`: Bookx sends synthetic values (clients only treat them as strings). Authorisation of series/collections is moot: both are empty.
* **Step 4 (playback):** `POST /api/items/:id/play` answers direct play for every request (also `forceTranscode`), documented in `docs/audiobookshelf-compat.md`; the per-account limit of 4 simultaneous transfers is counted with a guard held by the response body (`FileBody::with_guard`). `/public/session/:id/track/:index` is not implemented.

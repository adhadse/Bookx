# Network services

Status: living | Last reviewed: 2026-11-30 | Owner: @adhadse

Every network service Bookx runs, where it listens, how it logs in, how it is switched on, and what changes behind a
reverse proxy. The user-facing guide is the wiki page `wiki/docs/reverse-proxy.md`
(https://bookx.adhadse.com/reverse-proxy/); the tested proxy configurations are in `docs/reverse-proxy/`.

<!-- services:begin -->
| Service | Listens | On by default | Switched on | Login |
|---|---|---|---|---|
| Library pages: web page, downloads, covers, health check | library server, port 8080 | off; loopback only when on | app: Preferences → Sync; `bookx-cli serve` | HTTP Basic (library password, accounts, guest collections) |
| OPDS catalogue | library server, port 8080 | with the library server | with the library server | HTTP Basic |
| Installable web client | library server, port 8080 | with the library server | with the library server | HTTP Basic for the page; the script, style, manifest and icon are public |
| KOReader progress sync (KOSync) | library server, port 8080, under `/bookx` | off | app: Preferences → Sync → KOReader; `bookx-cli serve --kosync FILE` | `x-auth-user` and `x-auth-key` headers (own accounts) |
| KOReader highlights and notes (Bookx plugin) | library server, port 8080, under `/bookx` | on with KOSync (app only) | app: Preferences → Sync → highlights and notes | same as KOSync |
| Audiobookshelf-compatible API | library server, port 8080, at the root and under `/audiobookshelf` | off | app: Preferences → Sync → Audiobookshelf; `bookx-cli serve --abs` | `Authorization: Bearer` access token from `POST /login` |
| Audiobookshelf live updates (Socket.IO over WebSocket or long polling) | library server, port 8080, at `/socket.io/` (also under `/audiobookshelf`) | with the Audiobookshelf-compatible API | with the Audiobookshelf-compatible API | the access token, sent as the first message of the socket (within 10 seconds) |
| MCP server for AI assistants | its own listener, you choose the port | off | `bookx-cli mcp --http ADDR:PORT` | `Authorization: Bearer` token |
<!-- services:end -->

## Routes

Generated from `crates/bookx-serve/src/routes.rs`. A unit test compares it with the routers in the code (the Audiobookshelf,
KOSync, OPDS and library routers are scanned, the web client's files are looked up): adding a route without adding it here
fails `cargo test -p bookx-serve routes`. Refresh with `BOOKX_BLESS=1 cargo test -p bookx-serve routes`. "GET" includes
"HEAD". `{x}` is one path segment.

<!-- routes:begin -->
| Service | Methods | Path | Login |
|---|---|---|---|
| web | GET | `/` | basic |
| web | GET | `/healthcheck` | none |
| web | GET | `/download/{id}.epub` | basic |
| web | GET | `/cover/{id}` | basic |
| web | GET | `/cover/{id}/thumbnail` | basic |
| opds | GET | `/opds` | basic |
| opds | GET | `/opds/opensearch.xml` | basic |
| opds | GET | `/opds/new` | basic |
| opds | GET | `/opds/all` | basic |
| opds | GET | `/opds/search` | basic |
| opds | GET | `/opds/{authors|series|tags}` | basic |
| opds | GET | `/opds/{authors|series|tags}/{name}` | basic |
| pwa | GET | `/app` | basic |
| pwa | GET | `/app/` | basic |
| pwa | GET | `/app/index.html` | basic |
| pwa | GET | `/app/app.js` | public |
| pwa | GET | `/app/app.css` | public |
| pwa | GET | `/app/sw.js` | public |
| pwa | GET | `/app/manifest.webmanifest` | public |
| pwa | GET | `/app/icon.svg` | public |
| kosync | GET | `/bookx/info` | none |
| kosync | GET | `/bookx/healthcheck` | none |
| kosync | POST | `/bookx/users/create` | kosync |
| kosync | GET | `/bookx/users/auth` | kosync |
| kosync | PUT | `/bookx/syncs/progress` | kosync |
| kosync | GET | `/bookx/syncs/progress/{document}` | kosync |
| annotations | GET,PUT | `/bookx/annotations/{md5}` | kosync |
| abs | GET | `/ping` | none |
| abs | GET | `/status` | none |
| abs | POST | `/login` | none |
| abs | POST | `/auth/refresh` | refresh token |
| abs | POST | `/logout` | none |
| abs | GET,POST | `/api/authorize` | bearer |
| abs | GET | `/api/me` | bearer |
| abs | GET | `/api/libraries` | bearer |
| abs | GET | `/api/libraries/{id}` | bearer |
| abs | GET | `/api/libraries/{id}/items` | bearer |
| abs | GET | `/api/libraries/{id}/{sub}` | bearer |
| abs | GET | `/api/collections` | bearer |
| abs | GET | `/api/collections/{id}` | bearer |
| abs | GET | `/api/series/{id}` | bearer |
| abs | GET,POST | `/api/playlists` | bearer |
| abs | GET,PATCH,DELETE | `/api/playlists/{id}` | bearer |
| abs | POST | `/api/playlists/collection/{id}` | bearer |
| abs | POST | `/api/playlists/{id}/item` | bearer |
| abs | DELETE | `/api/playlists/{id}/item/{item}` | bearer |
| abs | POST | `/api/playlists/{id}/batch/add` | bearer |
| abs | POST | `/api/playlists/{id}/batch/remove` | bearer |
| abs | POST | `/api/items/batch/get` | bearer |
| abs | GET | `/api/items/{id}` | bearer |
| abs | GET | `/api/items/{id}/cover` | public (the item id) |
| abs | GET | `/api/authors/{id}` | bearer |
| abs | GET | `/api/authors/{id}/image` | bearer |
| abs | GET | `/api/me/progress` | bearer |
| abs | PATCH | `/api/me/progress/batch/update` | bearer |
| abs | GET,PATCH,DELETE | `/api/me/progress/{id}` | bearer |
| abs | GET | `/api/me/items-in-progress` | bearer |
| abs | GET | `/api/me/bookmarks` | bearer |
| abs | POST,PATCH | `/api/me/item/{id}/bookmark` | bearer |
| abs | DELETE | `/api/me/item/{id}/bookmark/{time}` | bearer |
| abs | GET | `/api/me/listening-stats` | bearer |
| abs | GET | `/api/me/listening-sessions` | bearer |
| abs | POST | `/api/session/local` | bearer |
| abs | POST | `/api/session/local-all` | bearer |
| abs | POST | `/api/items/{id}/play` | bearer |
| abs | GET | `/api/session/{id}` | bearer |
| abs | POST | `/api/session/{id}/sync` | bearer |
| abs | POST | `/api/session/{id}/close` | bearer |
| abs | GET | `/api/items/{id}/file/{ino}` | bearer or ?token |
| abs | GET | `/api/items/{id}/file/{ino}/download` | bearer or ?token |
| abs | GET | `/api/items/{id}/download` | bearer or ?token |
| abs | GET | `/api/items/{id}/ebook` | bearer or ?token |
| abs | GET | `/api/items/{id}/ebook/{file}` | bearer or ?token |
| abs | GET | `/public/session/{id}/track/{index}` | public (the session id) |
| abs | POST | `/api/libraries/{id}/scan` | bearer |
| abs | POST | `/api/items/{id}/scan` | bearer |
| abs_live | GET,POST | `/socket.io/` | token in the first message |
| mcp | POST,DELETE | `/mcp` | bearer |
<!-- routes:end -->

## Settings that apply to the library server

| Setting | CLI | App (Preferences → Sync → Advanced) | Effect |
|---|---|---|---|
| bind address | `--bind` (default `127.0.0.1`) | *Allow other devices on the network* | loopback or all interfaces |
| port | `--port` (8080) | *Port* | `0` picks a free one |
| trusted proxies | `--trusted-proxy ADDR` (repeatable; MCP too) | *Trusted proxy addresses* | `X-Forwarded-For/-Prefix/-Host` are believed only from these peers; from every other peer all `X-Forwarded-*` and `Forwarded` headers are removed before the request is handled (`net::handle`); trusted peers are not held to the per-address connection limit |
| sub-path | `--public-prefix /books` | *Sub-path behind a proxy* | links start with it; wins over `X-Forwarded-Prefix`; cannot start with a reserved name (`server::RESERVED_FIRST_SEGMENTS`) |
| public address | `--public-url https://books.example.com` | *Public address* | printed at start / shown first in address rows and QR codes; its name is allowed as `Host` |
| host names | `--allow-host` (repeatable; MCP too), `BOOKX_ALLOWED_HOSTS` | *Allowed host names* | `Host` (and the trusted `X-Forwarded-Host`) must be an IP, a single label, `.local/.lan/.internal/.localhost/.home.arpa` or listed |
| read only | `--read-only` | — | every write answers 405 in every service (the Audiobookshelf login stays allowed) |
| TLS | `--tls-cert/--tls-key` | *HTTPS* | one certificate for every service on the listener |
| limits | fixed (`net::Limits`) | — | 64 connections, 32 per address (not for a trusted proxy), 1 MiB body, 10 s head / 30 s body, 10 failed logins a minute per client address, stream caps |

## Behaviour on one listener (tested in `crates/bookx-serve/tests/network_coexist.rs`)

- Dispatch order in `server::route`: Audiobookshelf (first path segment in `abs::OWNED`, below an optional `/audiobookshelf`),
  the web client (`/app`), the sync routes (`/bookx/...`, own headers), then the Basic-protected pages.
- The failed-login throttle is **one count per client address across services** (a wrong KOSync key and a wrong Basic password add up),
  once per attempt; an expired Audiobookshelf access token is not a failed login.
- Errors keep each service's style: plain text and a Basic challenge (pages, OPDS), JSON `{"message"}` (sync), plain text without a
  challenge (Audiobookshelf; an unknown `/api/...` route needs a login first).
- `HEAD` answers with the headers of the `GET`, including `Content-Length` (it did not for the Audiobookshelf routes: fixed).
- A path with `%2e%2e`, `..`, `%2f` or a NUL never reaches a file; `//` and a trailing slash are tolerated; case matters.
- MCP is a separate listener (`bookx-cli mcp --http ADDR:PORT`): it never shares the port; `POST /mcp` (also `/`), bearer token, no sub-path setting.

## Collisions found and fixed (2026-11-30)

| Found | Fix |
|---|---|
| A sub-path could be named like a service (`/api`, `/app`, `/users`, `/audiobookshelf`, `/bookx/x`): the prefix and the service answered the same path | `clean_public_prefix` refuses any prefix whose first segment is in `RESERVED_FIRST_SEGMENTS` (also `/socket.io`, reserved for the Audiobookshelf WebSocket) |
| `/app` (no slash) served the page whose relative links then pointed outside the app (`/app.js`) | `308` with a **relative** `Location: app/`, which keeps whatever prefix a proxy published |
| `HEAD` on Audiobookshelf routes answered `Content-Length: 0` | the body is no longer cleared; the transport sends none |
| Whoever could reach the port could send `X-Forwarded-*` | removed from every peer that is not a trusted proxy |
| No way to tell Bookx the prefix per request | `X-Forwarded-Prefix` from a trusted proxy (plain path only, never a reserved name; `--public-prefix` wins) |
| Origin of a page was compared with the proxy-rewritten `Host` | compared with the trusted `X-Forwarded-Host` (also checked like `Host`) |
| The per-address connection cap (32) applied to a proxy, i.e. to the whole public; HAProxy's idle upstream connections used it up | a trusted proxy is bounded by the total (64) only |
| MCP had no `--trusted-proxy`: one wrong token blocked every client of the proxy | `--trusted-proxy` for `bookx-cli mcp --http` |

## Tests

| Layer | Where | Runs |
|---|---|---|
| One listener, everything on | `crates/bookx-serve/tests/network_coexist.rs` | `cargo test` |
| In-process reverse proxy (`tests/support/proxy.rs`): prefixes, strip or keep, TLS end, two chained, forged headers, Host/Origin, escapes, keep-alive, interleaving, limits, WebSocket upgrade | `crates/bookx-serve/tests/network_proxy.rs` | `cargo test` |
| 200 MB through the proxy, `Range`/`If-Range`/`ETag` | `crates/bookx-serve/tests/network_proxy_streaming.rs` | `cargo test` (Linux) |
| MCP next to the library server, behind proxies | `crates/bookx-mcp/tests/behind_proxy.rs` | `cargo test` |
| Route table against the code | `crates/bookx-serve/src/routes.rs` | `cargo test` |
| Real nginx, Caddy, HAProxy, Traefik, Apache from `docs/reverse-proxy/` | `crates/bookx-serve/tests/network_real_proxy.rs`, `build-aux/proxy-tests.sh` | opt in (`REAL_PROXIES=1`); see `docs/ci-gates.md` |
| Public address in the app | `src/sharing.rs`, `src/ui/proxy_settings.rs` unit tests; `sharing_proxy` Broadway scenario | `cargo test`, `build-aux/ui-tests.sh` |
| `bookx-cli serve` prints the addresses | `crates/bookx-cli/tests/cli.rs` | `cargo test` |

## Not verified

- A real KOReader device, Kobo and Audiobookshelf apps behind a proxy; whether the Audiobookshelf apps accept a server address with a sub-path
  (the research says they do, nothing was tried on a device).
- Apache with TLS and with WebSocket (`mod_ssl` and `mod_proxy_wstunnel` were not installed for the tests); Windows and macOS proxies.
- Socket.IO itself (the WebSocket endpoint of the Audiobookshelf Phase 2 work): `/socket.io` is reserved and a harness test sends an upgraded
  connection through every real proxy except Apache to an echo server; the Bookx endpoint has its own `#[ignore]`d test (see below).

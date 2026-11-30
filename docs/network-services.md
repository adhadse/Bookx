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
| abs | GET | `/api/playlists` | bearer |
| abs | POST | `/api/items/batch/get` | bearer |
| abs | GET | `/api/items/{id}` | bearer |
| abs | GET | `/api/items/{id}/cover` | bearer or ?token |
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
| mcp | POST,DELETE | `/mcp` | bearer |
| Service | Listens | On by default | Switched on | Login |
|---|---|---|---|---|
| Library pages: web page, downloads, covers, health check | library server, port 8080 | off; loopback only when on | app: Preferences → Sync; `bookx-cli serve` | HTTP Basic (library password, accounts, guest collections) |
| OPDS catalogue | library server, port 8080 | with the library server | with the library server | HTTP Basic |
| Installable web client | library server, port 8080 | with the library server | with the library server | HTTP Basic for the page; the script, style, manifest and icon are public |
| KOReader progress sync (KOSync) | library server, port 8080, under `/bookx` | off | app: Preferences → Sync → KOReader; `bookx-cli serve --kosync FILE` | `x-auth-user` and `x-auth-key` headers (own accounts) |
| KOReader highlights and notes (Bookx plugin) | library server, port 8080, under `/bookx` | on with KOSync (app only) | app: Preferences → Sync → highlights and notes | same as KOSync |
| Audiobookshelf-compatible API | library server, port 8080, at the root and under `/audiobookshelf` | off | app: Preferences → Sync → Audiobookshelf; `bookx-cli serve --abs` | `Authorization: Bearer` access token from `POST /login` |
| MCP server for AI assistants | its own listener, you choose the port | off | `bookx-cli mcp --http ADDR:PORT` | `Authorization: Bearer` token |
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
| abs | POST | `/logout` | bearer |
| abs | GET,POST | `/api/authorize` | bearer |
| abs | GET | `/api/me` | bearer |
| abs | GET | `/api/libraries` | bearer |
| abs | GET | `/api/libraries/{id}` | bearer |
| abs | GET | `/api/libraries/{id}/items` | bearer |
| abs | GET | `/api/libraries/{id}/{sub}` | bearer |
| abs | GET | `/api/collections` | bearer |
| abs | GET | `/api/playlists` | bearer |
| abs | POST | `/api/items/batch/get` | bearer |
| abs | GET | `/api/items/{id}` | bearer |
| abs | GET | `/api/items/{id}/cover` | bearer or ?token |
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
| mcp | POST,DELETE | `/mcp` | bearer |
| Service | Listens | On by default | Switched on | Login |
|---|---|---|---|---|
| Library pages: web page, downloads, covers, health check | library server, port 8080 | off; loopback only when on | app: Preferences → Sync; `bookx-cli serve` | HTTP Basic (library password, accounts, guest collections) |
| OPDS catalogue | library server, port 8080 | with the library server | with the library server | HTTP Basic |
| Installable web client | library server, port 8080 | with the library server | with the library server | HTTP Basic for the page; the script, style, manifest and icon are public |
| KOReader progress sync (KOSync) | library server, port 8080, under `/bookx` | off | app: Preferences → Sync → KOReader; `bookx-cli serve --kosync FILE` | `x-auth-user` and `x-auth-key` headers (own accounts) |
| KOReader highlights and notes (Bookx plugin) | library server, port 8080, under `/bookx` | on with KOSync (app only) | app: Preferences → Sync → highlights and notes | same as KOSync |
| Audiobookshelf-compatible API | library server, port 8080, at the root and under `/audiobookshelf` | off | app: Preferences → Sync → Audiobookshelf; `bookx-cli serve --abs` | `Authorization: Bearer` access token from `POST /login` |
| MCP server for AI assistants | its own listener, you choose the port | off | `bookx-cli mcp --http ADDR:PORT` | `Authorization: Bearer` token |
# Network services

<!-- services:begin -->
<!-- services:end -->

<!-- routes:begin -->
<!-- routes:end -->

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
| KOReader `audiobook.koplugin` | expected (needs `--abs-legacy-token`) | the probe needs libraries; runs from step 2 |

## Differences from Audiobookshelf that clients may notice

* Every account is a plain `user`: `permissions.update/delete/upload` are false. There is no admin, no `root`.
* `user.token` is the access token (1 hour), unless the account was given `--abs-legacy-token` **and** the client did not send
  `x-return-tokens: true`: then it is a token that never expires, a new one for every such login (only a hash is stored, so a
  token cannot be shown again; up to 10 per account, the oldest is revoked).
* No cookies, no Socket.IO, no web client, no OpenID. `/status` has no `ConfigPath`/`MetadataPath`.
* A refresh token that was just exchanged may be sent again for 60 seconds and gets the same new tokens (a client that lost the answer retries). A repeat after that, or after Bookx restarted, revokes the whole login and the app has to log in again.
* Rate limit: the failed-login limit of the other Bookx servers (10 failures per minute per address, then 429), not Audiobookshelf's.

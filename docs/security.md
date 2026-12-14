# Security model, vulnerability handling, and the path to a hardened Bookx

Date: 2026-11-13, updated 2026-11-22 (gap table and counts re-checked against the tree: G5, G10, G11, G13, unsafe recount). Status: audit + programme plan; section 4.2 tracks what is done. Companion to `SECURITY.md` (the public disclosure policy) and `AGENTS.md` (the working
agreement).

Status: living | Last reviewed: 2026-11-23 | Owner: @adhadse

## Contents

- [1. The failure patterns this design avoids](#1-the-failure-patterns-this-design-avoids)
- [2. Scope and adversary model](#2-scope-and-adversary-model)
- [3. Assets](#3-assets)
- [4. Current state (audited 2026-11-13)](#4-current-state-audited-2026-11-13)
- [5. The rule for each vulnerability class](#5-the-rule-for-each-vulnerability-class)
- [6. Vulnerability handling: how Bookx keeps the number small](#6-vulnerability-handling-how-bookx-keeps-the-number-small)
- [7. Roadmap](#7-roadmap)
- [8. Per-change security checklist](#8-per-change-security-checklist)
- [9. Anti-patterns Bookx will not adopt](#9-anti-patterns-bookx-will-not-adopt)
- [10. Change records](#10-change-records)
- [11. GitHub settings and ownership (applied 2026-11-21)](#11-github-settings-and-ownership-applied-2026-11-21)
- [12. Fuzzing and hostile inputs](#12-fuzzing-and-hostile-inputs)
- [13. Release signing and key custody (decision 2026-11-21)](#13-release-signing-and-key-custody-decision-2026-11-21)

Bookx reads files it did not create and runs network services on the user's machine. This document
states what it trusts, what it does not, what it does when something goes wrong, and how the code gets
harder to break over time.

---

## 1. The failure patterns this design avoids

Applications that open files they did not create fail in a small number of predictable ways. Each
pattern below is a rule in this repository, not a historical note.

A setuid helper that creates and removes directories on user-controlled paths, forwards user-controlled
argv to `mount`, and resolves its program through `PATH` is unsafe no matter how carefully it is
patched: the bugs are in the shape of the design, not in the lines of code. Seven patterns follow from
that, and each one maps to a rule here:

1. **Inventing a privilege boundary to bridge a platform gap.** A helper that runs as root only because
   the platform lacks a portable API is wrong by construction. Use the platform's broker
   (udisks/polkit/portals) instead. *Rule: no privilege change, ever. Devices go through gvfs/GIO/udisks
   (Bookx already does this).*
2. **Reviewing a function instead of a capability.** If nobody writes down "this component may create and
   remove directories anywhere on the system, and run arbitrary programs as root", the review has no
   unit to work with. *Rule: every component that touches the outside world gets a written capability
   statement.*
3. **Time-of-check to time-of-use.** A path validated and then re-resolved (`realpath`, `stat`, `exec`)
   can be swapped in between. *Rule: validate and use the same handle (`openat2`, `chdir` + `"."`);
   never re-open a path you already checked.*
4. **Untrusted strings at an exec boundary.** *Rule: no shell, no `PATH` lookup, no user-controlled
   element in argv.*
5. **Assumptions instead of defence in depth.** "Unprivileged users cannot create symlinks in `/dev`" is
   false (there is `/dev/shm`), and the same shape of reasoning fails everywhere. *Rule: never reason
   from "the user can't do that".*
6. **A response process that gates on proof.** Making a reporter produce a weaponised exploit before the
   report is believed, shipping patches without a regression test, and moving an issue to *fixed*
   before the test exists all turn one bug into a permanent one. *Rule: triage on impact, fix with a
   failing test, one owner per advisory, "fixed" means "the test fails before and passes after".*
7. **Convenience winning over security.** Shipping the widest possible behaviour so it "just works" is
   how a design hole survives for years. *Rule: secure default, opt-in risk, documented in the UI when
   the user widens exposure.*

## 2. Scope and adversary model

Default deployment: one user on a desktop or laptop, Flatpak or a distro package. The app is not
multi-tenant and does not run as root. Adversaries, in order of likelihood:

| # | Adversary | Entry point |
|---|---|---|
| A1 | A malicious book file (the common case: downloaded, shared, bought) | EPUB/FB2/FBZ/MOBI/AZW3/CBZ/PDF/DOCX/ODT/HTMLZ parsing, images, fonts, KOSync sidecars |
| A2 | A malicious network peer | OPDS feeds, RSS for news, metadata sources, Calibre/KOSync clients, MCP client, WebDAV server |
| A3 | A malicious plugin or patch the user installs | WebAssembly module, TOML patch set |
| A4 | Another local user, only when a LAN server is enabled | content server, KOSync, MCP HTTP |
| A5 | A compromised dependency or build | 603 packages in `Cargo.lock` (2026-11-22), Flatpak runtime, GitHub Actions |
| A6 | A corrupted or hostile backup / library from elsewhere | `.bookxbackup`, imported library folder, Calibre `metadata.db` |

Out of scope: an attacker who already runs code as the user (that is not a boundary Bookx can hold),
kernel or GTK bugs, and physical access. It is still worth limiting the blast radius of A1–A3,
because "the damage is already done" is wrong when the user's library, keyring
and cloud credentials are what is behind the boundary.

**Trust boundaries:** process boundary (Bookx never changes uid), Flatpak sandbox, the wasm sandbox,
each network listener, and every `Command::new`. Bookx has no setuid component and no root path at all.

## 3. Assets

- The library: book files, `metadata.db`, per-book hashes, annotations, reading positions.
- Secrets in the Secret Service or `secrets.vault`: sharing password, e-mail password, KOSync password, WebDAV and
  backup passwords, MCP bearer token (`src/config.rs:522-543`, `src/mcp_host.rs`).
- The user's filesystem reachable from the app (documents, `/run/media`, gvfs).
- Integrity of backups and of what is written to e-readers.
- The user's identity against third parties (no telemetry; that is a feature, keep it).

## 4. Current state (audited 2026-11-13)

### 4.1 Controls that are already in place

| Area | Evidence |
|---|---|
| Memory safety by construction | Every library crate is `#![forbid(unsafe_code)]` (all 18 workspace library crates, including all parsers). The `bookx` GTK crate has **9** `unsafe` uses (recounted by grep 2026-11-22: `page_area.rs` 3, `ui/editor/row_data.rs` 4, `ui/audit.rs` 2; the old count of 20 included code that has since been replaced by safe wrappers), each with a `// SAFETY:` comment (8 comments, one per block or pair), all gtk-rs object-data (`set_data`/`data`) and the `GtkAccessibleText` vtable in `src/ui/page_area.rs`; none of them touch untrusted input. The only other `unsafe` in the repository is in the plugin test fixture `crates/bookx-plugin/tests/fixtures/rust_plugin` (a WebAssembly guest, not Bookx code). All library crates forbid it (`bookx-cli` in `lib.rs`). |
| No privilege boundary | No setuid/setgid, no mount helper, no root path. Devices via gvfs/MTP (`crates/bookx-serve/src/mtp.rs`) and `bookx-store/src/guard.rs` for mount-point safety. |
| No JavaScript in the reader | Own Pango/cairo layout engine; `<script>`/`<style>`/`<template>` are dropped (`crates/bookx-core/src/html.rs:516`). PDF links are scheme-allowlisted (`src/ui/reader_pdf.rs:1284`). |
| Archive limits | `read_zip_limited` caps entries, per-entry and total size, and skips `..` entries (`crates/bookx-formats/src/common.rs:575-610`), with a traversal regression test. TTS model archives refuse unsafe paths and verify hashes (`crates/bookx-tts/src/download.rs:823`). |
| XML without entity expansion | `roxmltree` (no external/internal entity expansion); DTDs are parsed, never fetched. |
| Server hardening | Loopback bind by default, optional basic auth with constant-time compare, per-peer failed-auth throttle, request/body/connection limits, range parsing (`crates/bookx-serve/src/server.rs`, `net.rs`). MCP adds a ≥16-char bearer token, origin allowlist and throttling (`crates/bookx-mcp/src/http.rs`). |
| Secrets at rest | Secret Service via `oo7` on Linux, the Keychain / Credential Manager through `keyring` on macOS / Windows, else Bookx's encrypted `secrets.vault` (Argon2id + ChaCha20-Poly1305, master password never stored), else memory only; **no secret is ever written in clear text**, plaintext of older versions is scrubbed on load (`bookx-secrets`, `src/secrets.rs`, `src/config.rs`). The sync server stores a salted Argon2id hash of the account key. SMTP refuses to send a password in clear text (`crates/bookx-serve/src/mail.rs:365`). |
| Deep Check engine (`bookx-probe`) | A third-party program (KOReader's `luajit`, downloaded once, SHA-256 pinned) opens a *copy* of a book under a watchdog: own process group killed on deadline/cancel/exit, bubblewrap namespaces when usable (no network, `/home` hidden, read-only file system, only the probe folder writable, `--die-with-parent`), `prlimit` address-space/CPU/files/file-size limits, scrubbed environment, no shell, absolute paths, output capped (`crates/bookx-probe/src/runner.rs`, `install.rs`). Without bubblewrap (Flatpak) only the process group and the limits remain; the report says so. |
| Plugin sandbox | `wasmi` interpreter with fuel, memory pages and wall-clock timeout; capabilities limited to `network:<host>` and, for `editor-action` plugins (ABI v2), `editor.read` / `editor.write` on the open book only (path rules, protected `mimetype`/`META-INF`, call and size limits, copy of the book, checkpoint; `crates/bookx-plugin/src/editor.rs`), no filesystem (`crates/bookx-plugin/src/runtime.rs`, `manifest.rs`). |
| Device safety | Library guard refuses removable/network mount points for the catalogue (`bookx-store/src/guard.rs`). |
| Book checker | Structural checks that also flag remote resources, scripts and unsafe names (`crates/bookx-editing/src/validate/`). |

### 4.2 Gaps

Status as of 2026-11-21. "Done" rows stay for the record.

| # | Gap | Status |
|---|---|---|
| G1 | No `SECURITY.md`, no private channel. | **Done.** `SECURITY.md`; GitHub private vulnerability reporting enabled 2026-11-21 (section 11). |
| G2 | No threat model. | **Done.** This document. |
| G3 | No dependency audit in CI. | **Mostly done.** `deny.toml`, `cargo deny` job in `ci.yml`, `.github/dependabot.yml`; Dependabot alerts and security updates enabled on GitHub 2026-11-21. Open: SBOM, scheduled run (workflows have never run on GitHub). |
| G4 | No fuzzing, no hostile-input corpus. | **Done (first version), 2026-11-21.** `fuzz/` (13 targets, section 12) and `crates/*/tests/evil_*.rs` (hostile inputs in normal `cargo test`). Open: nightly fuzz job, hours of real fuzzing, a shared `Limits` type (P1.3). |
| G5 | The GTK crate cannot `forbid(unsafe_code)`; its `unsafe` uses had no `// SAFETY:` comment (9 uses, all commented, 2026-11-22; 10 since the Windows port: one more `glib::setenv` in `src/ui/gtk_env.rs`, with its `// SAFETY:`). | **Done (wave 11).** Every one of the 9 `unsafe` uses has a `// SAFETY:` comment (`src/ui/page_area.rs`, `audit.rs`, `editor/row_data.rs`); all are gtk-rs `set_data`/`data` calls and the accessibility vtable; none touches untrusted input. The crate still cannot `forbid(unsafe_code)`. |
| G6 | `is_external` accepts `ftp://` and `data:`. | **Done 2026-11-21.** `is_external` is kept as a classification (converters need `data:` images to count as "not a book file"); every place that *opens* a link goes through `bookx_core::util::safe_external_url` (http, https, mailto only; control characters, spaces, backslash, bidi and zero-width characters, non-ASCII scheme, `mailto:?attach=` refused). Reader, PDF reader, editor help links and `ui::open_uri` use it. |
| G7 | `BOOKX_TTS_PLAYER` runs through `sh -c`. | **Done 2026-11-21**, and the same pattern in `BOOKX_AUDIO_PLAYER`: words are split with quoting only, the program must be an absolute path, `{rate}` is replaced per argument after splitting; built-in players are found only in `/usr/bin`, `/bin`, `/usr/local/bin`, `/app/bin`, never through `PATH`. |
| G8 | No SSRF guard. | **Done 2026-11-21** for everything that fetches through `bookx_sources::fetch::UreqFetcher` (metadata, covers, Add from the Web, news and read-later, online catalogues, link checks, plugin `http_get`, MCP fetch): a resolver plugged into ureq (`netguard.rs`) drops loopback, private, link-local (169.254.169.254), 100.64/10, fc00::/7, IPv4-in-IPv6, 6to4, NAT64, Teredo, documentation, multicast and reserved addresses on every hop; max 5 redirects; http and https only; body and time caps as before. The host of an OPDS catalogue you added, or of an address you typed in Add from the Web, is trusted (`trust_host`). WebDAV, KOSync, SMTP and the TTS voice server are addresses you configure and use their own clients (no redirects followed). Not covered: a configured HTTP(S) proxy (its own DNS), Add-from-the-Web typed host rebinding (user typed it, accepted). |
| G9 | No `Origin`/`Host` check. | **Done 2026-11-21.** `bookx_serve::hostguard` runs before every route of the content server, OPDS, `/bookx` sync and in the MCP endpoint: `Host` must be an IP literal, a one-label name, `*.local`, `*.localhost`, `*.home.arpa`, `*.lan`, `*.internal`, the machine name or listed (`--allow-host`, `BOOKX_ALLOWED_HOSTS`); a request with a foreign `Origin`, or `Sec-Fetch-Site: cross-site` on a non-GET, gets 403. Native clients (KOReader, OPDS apps) send no `Origin`. MCP keeps its own origin allow-list as well. |
| G10 | Plugins are not signed; the install dialog does not show capabilities in plain language. | **Partly done; open (S2): signature verification.** Wave 11 built the *capability sheet* in plain words before a plugin is switched on (`ui/plugin_trust.rs`, `bookx_plugin::trust::capabilities`), pin by hash (`fingerprint`: SHA-256 of `plugin.toml` and the `.wasm`; a changed plugin does not run until allowed again) and the `plugin.sig` format with limits. **Still open:** nothing in the tree can verify ed25519 (no crate; `UnsupportedVerifier` shows *signed, not verified*), owner decision B9. 2026-11-21: manifests are capped at 64 permission lines and `url_host` rejects ports above 65535. |
| G11 | Tarball installs are unsandboxed. | **Open (P2), unchanged 2026-11-22.** No `bwrap`/Landlock wrapper exists in the tree; the Flatpak is the sandboxed and recommended install. |
| G12 | No security step in `AGENTS.md`, no label, no owner. | **Done.** Section 6 of `AGENTS.md`; `security` label created and owner named (section 11). |
| G13 | Release artifacts not signed. | **Decided and wired 2026-11-21, not yet run.** Section 13: Sigstore cosign keyless + build-provenance attestation in `release.yml`. SBOM and Flatpak provenance still open. Actions pinned by SHA (counted 2026-11-22): `nightly.yml` and `ci.yml` fully, `ci.yml` 13 of 14, `release.yml`, `ci.yml` (Rust job) and the three `package-*.yml` files not (26 pinned, 18 unpinned). Tarball packing is deterministic (`build-aux/tarball.sh`, `SOURCE_DATE_EPOCH`); binaries are not reproducible. |
| G14 | Quadratic or recursive parsing of hostile markup (found by the new evil tests). | **Done 2026-11-21.** roxmltree and html5ever compare each attribute with the earlier ones (30 000 attributes took 7 s in debug, a million would take minutes): `parse_xml` refuses more than 5000 attributes on an element and `parse_html_document`/`parse_html_fragment` return an empty document. html5ever overflowed the stack on 100 000 nested `<div>`: nesting above 2000 is treated the same way. `:not(` nesting in the CSS selector parser overflowed the stack: limited to 8. All untrusted HTML parsing in the workspace now goes through the guarded functions. |
| G16 | Without a keyring, passwords and tokens stayed **in clear text in `config.json`** (and the MCP token in `mcp.json`); the sync server kept the raw MD5 account key. | **Done 2026-11-21.** See the change record below. |
| G15 | Backup and repository files could request 1 GiB and 64 passes of Argon2. | **Done 2026-11-21.** `crypto::kdf_is_reasonable` (at most 256 MiB, 10 passes, 8 lanes; Bookx writes 19 MiB, 2, 1) used by `.bookxbackup` and the repository. |

## 5. The rule for each vulnerability class

Each row is the rule new code must follow, and the test that proves it.

| Class | Bookx rule | Test |
|---|---|---|
| Memory safety | No `unsafe` in library crates: `#![forbid(unsafe_code)]` is set and must stay. In `bookx` (GTK) the only allowed `unsafe` is gtk-rs object-data and FFI vtable glue, each with a `// SAFETY:` comment; pointer arithmetic on data from a file or the network is never allowed. | Compile time for the crates; review for the app crate. |
| Path traversal / zip slip | Never write or read by a name from an archive. `read_zip_limited`-style limits, reject absolute paths and `..` components, then join and verify containment on the canonical path. | `common.rs::read_zip_skips_path_traversal_entries`, `download.rs::an_unsafe_oversized_or_linked_member_is_not_unpacked`. |
| Decompression and parse bombs | Every parser that takes untrusted bytes takes an explicit budget (entries, bytes in, bytes out, nesting depth, time). No unbounded `read_to_end`. | A budget test per parser: the bomb is rejected with an error, not an OOM. |
| XML entities | `roxmltree` only; never enable entity resolution, never fetch a DTD. | A test feeding an XXE and a billion-laughs document. |
| Script and markup injection | Reader renders text; it never executes markup. No web view, ever. Server pages escape all metadata (`server.rs` tests). | A book with `<script>` renders as text. |
| URI handlers | Allowlist `http`, `https`, `mailto`; confirm before opening. Never `file:` or a scheme that can launch a local handler. | Unit test on `is_external` / the PDF equivalent. |
| SSRF | Any URL that came from a book, feed or remote server is resolved and checked: no loopback, link-local, private, or metadata addresses unless the user typed it. | `Fetcher` test with a fake resolver. |
| Auth, CSRF, rebinding | Servers default to loopback, auth optional but warned, constant-time compare, throttle, `Origin`/`Host` checks on mutations. | `server.rs` auth/CSRF scenarios. |
| Secrets | Keyring, else the encrypted `secrets.vault` (master password), else memory only. **Never** in config, other plain files, logs, error messages, crash dumps, backups or MCP resources, whatever the state of the stores (`Vault::persist` blanks every secret in the copy it is given). Test backend is memory-only. | `config.rs` `no_vault_state_ever_puts_a_secret_in_the_file`, `no_serialization_path_carries_a_secret`, `bookx-secrets` file tests, UI scenarios `secrets_*`. |
| Crypto | AEAD with a reviewed construction, KDF parameters documented, never invent a format. | Vector tests; restore of a tampered backup must fail. |
| Command execution | Fixed argv, absolute program or a user-chosen program from settings; no `sh -c`, no `PATH` search for anything security-relevant. | A test that a crafted book title never reaches an argv element. |
| Untrusted wasm | Fuel, memory and time limits; capabilities declared and shown to the user; host imports reviewed like public API. | `runtime.rs` limit tests; a plugin that loops and one that allocates must fail cleanly. |
| Supply chain | New dependency needs a reason, an audit, a license check and a `NOTICE.md` entry. Lockfile changes are reviewed, not rubber-stamped. | `cargo deny` in CI. |
| DoS | Budgets in the parser layer, limits in the transport layer, perf tests for hostile input. | `perf_budgets.rs` cases for pathological input. |

## 6. Vulnerability handling: how Bookx keeps the number small

The goal is not "no bugs"; it is "few, found early, fixed fast, never twice".

**Intake.** `SECURITY.md` points to GitHub private vulnerability reporting (Security Advisories). No
public issue for an unfixed report. Anything that arrives in a public issue is moved to a private
advisory within one working day, with a neutral public reply.

**Triage.** Acknowledge in 3 business days, decide severity in 10. Severity is impact × exposure ×
preconditions, not reporter volume:

| Severity | Meaning | Examples | Fix target |
|---|---|---|---|
| S0 | Code execution, secret exfiltration, or library corruption in the default configuration, reachable from A1–A3. | Malicious EPUB writes outside the library and runs a program; MCP token leaks to any web page. | 7 days |
| S1 | The same, but the user must opt in (LAN server, plugin install, import a hostile library). | Content-server CSRF when bound to `0.0.0.0`. | 30 days |
| S2 | Denial of service, local information disclosure, server-side XSS in a page the user opens. | A book that OOMs the app; OPDS feed reading `~/.ssh`. | 90 days |
| S3 | Requires an attacker who already controls the process or the account. | `BOOKX_TTS_PLAYER` shell usage. | Next release |
| S4 | Hardening, no demonstrated impact. | Missing `forbid(unsafe_code)`. | Backlog |

**Fixing.** In this order, always: (1) a test that reproduces the attack and fails, (2) the fix, (3)
the test passes, (4) a second person reviews the diff adversarially — "what else can this input
reach?", (5) the advisory. A fix without a regression test is not a fix. If the fix is in a parser, the
same input goes into the fuzz corpus.

**Advisory.** GHSA (and a CVE when it crosses a trust boundary for users) for S0–S2, published after
the release. Reporter credited unless they ask otherwise. Supported versions: the latest release and
the previous minor. Backports only for S0/S1.

**Tracking.** A `security` label, a milestone per advisory, and a monthly `docs/security-log.md`
entry: open advisories, their age, dependency advisories acted on, fuzz hours, and the last
threat-model review. That log is how "very few vulnerabilities" becomes a measurable claim instead of
a hope.

**Metrics to watch:** time-to-triage, time-to-fix by severity, advisories reopened (should be zero),
percent of untrusted-input parsers with a budget test and a fuzz target, count of crates older than 24
months, and secrets found in logs/config during tests (must be zero).

## 7. Roadmap

### P0 — Foundations (about a week)

Status 2026-11-22: items 1 to 5 done (item 4's scheduled run and SBOM are open; the `// SAFETY:` comments of item 3 were added in wave 11).

1. `SECURITY.md` with scope, private reporting, targets, credit, supported versions.
2. This document, linked from `AGENTS.md`; the per-change checklist (below) added there.
3. Keep `#![forbid(unsafe_code)]` on all 18 library crates; `// SAFETY:` comments on the 9
   GTK `unsafe` blocks (done) in `bookx` and a review rule that no new one parses untrusted data.
4. CI job: `cargo deny check advisories bans licenses sources` with a committed `deny.toml`;
   Dependabot for `cargo` and `github-actions`, weekly.
5. A `security` label, and one named owner for advisories.

Acceptance: CI fails when a shipped crate matches a published advisory; `cargo deny` is clean today;
the checklist is in `AGENTS.md`.

### P1 — Make the parsers prove themselves (2–4 weeks)

Status 2026-11-21: items 1 and 2 have a first version (`fuzz/`, `crates/*/tests/evil_*.rs`; the nightly job and real
fuzzing hours are open), item 4 is done (G6 to G9), item 3 (one shared `Limits` type) is done in wave 11 (`crates/bookx-core/src/limits.rs`, `crates/bookx-audio/src/limits.rs`); real fuzz hours and the nightly job remain.

1. `cargo fuzz` targets for the six entry points: zip container, OPF/XML, XHTML, CSS, PDF, and the
   KOSync sidecar reader. Seed corpus from `data/` test books; nightly job with a time budget.
2. A `tests/evil/` corpus checked into the repository and run by a normal test: zip bomb, 100k-entry
   zip, deep nesting, billion laughs, truncated everything, `..` and absolute names, a PDF with a
   link loop, a 1 GB declared image. Each must fail cleanly within a time and memory budget.
3. One `Limits` type shared by all parsers, threaded through the app path, not just `bookx-formats`.
4. SSRF guard in `Fetcher` (G8); `Origin`/`Host` check on content-server mutations (G9); narrow
   `is_external` to `http`/`https`/`mailto` (G6); replace `sh -c` in the TTS sink with argv (G7).

Acceptance: a new untrusted-input parser cannot be merged without a budget test and a fuzz target
(checked in review); the evil corpus runs in under 30 s in CI.

### P2 — Reduce blast radius (a quarter)

1. Sandbox the non-Flatpak install too: a `bwrap`/Landlock wrapper or portal-only file access; make
   the Flatpak the recommended install and document the difference.
2. Sign releases (decided: Sigstore cosign keyless, section 13; wired in `release.yml`) and generate an SBOM (`cargo cyclonedx`) per release; publish
   both next to the tarball. Verify the Flatpak build provenance.
3. Plugin trust: signature or pin-by-hash, a plain-language capability sheet at install
   ("can talk to openlibrary.org"), and an "unverified plugin" banner.
4. Backup crypto review: Argon2id KDF, documented parameters, tamper tests, key rotation, and a
   restore-from-untrusted-file test.
5. Dependency policy: maximum age, maintenance check, one-in-one-out for large crates.

Acceptance: an S1 in the parser or server layer is contained by the sandbox; a user can tell what a
plugin may do before installing it.

### P3 — Continuous

- Quarterly threat-model review (this document), with the diff of the last quarter's trust-boundary
  changes as the input.
- Annual external review of the parsers and the network surface, or a paid bug-bounty window if the
  project can afford it.
- An incident runbook (who does what in the first hour) and one tabletop exercise a year.
- "Red team Thursday": for each feature shipped, someone writes the attack and adds it to the evil
  corpus.
- Keep the `docs/security-log.md` monthly entry.

### P4 — When servers and MCP become first class

- Authenticated by default, per-user scoping, real TLS guidance instead of self-signed by default,
  and an audit-log view for MCP writes (the log already exists in `bookx-mcp`).
- Treat every remote peer as A4 even on loopback: a browser on the same machine is a remote peer.

### P5 — Future work from the review of the Windows and macOS ports (2026-12-14)

From `docs/security-review-ports-2026-12.md`; the findings fixed before the first release are in the change record of
2026-12-14. Open:

- **F4, rest.** `open_contained` has no containment re-check after the open on Windows and macOS (Linux compares
  `/proc/self/fd`). Fix: `fcntl(F_GETPATH)` on macOS, `same_file::Handle` of the opened file against the path and a new
  `canonicalize` + `starts_with(root)` on Windows; 8.3 short names are covered by the same check. Needs someone who
  can write inside the library folder at the same time (a synced or hostile removable library).
- **F3, the app side.** The same absolute catalogue path (UNC) is opened by the app itself (reader, import, health
  check) through `Library::book_path`, not only by the content server. Refuse UNC unless the library root the user
  chose is that share, and show "this book is on a network share" instead of connecting.
- **F7.** macOS: `com.apple.security.cs.disable-library-validation` is applied to every executable
  (`build-aux/macos-bundle.sh`, `EXEC_OPTS`), but only the process that loads the downloaded ONNX Runtime needs it.
  Not changed before the release because the signed path cannot be exercised in a pull request (the checks sign ad
  hoc, without the hardened runtime), and a wrong entitlement would break read aloud only in the release. Plan, best
  first: (1) run the ONNX inference in a helper executable signed with the entitlement while `bookx-bin` keeps
  library validation (the app parses hostile books, the helper only model files); (2) drop the entitlement from
  `espeak-ng` and the launcher; (3) ship the ONNX Runtime inside the app, signed by us. Residual risk: code running
  as the same user can plant a library for any of our processes (S3/S4). The downloaded runtime is hash-checked at
  download, not at load: hash it right before `ort::init_from` and ignore `ORT_DYLIB_PATH` outside debug builds.
- **F8, rest.** The MSYS2 and Homebrew packages that decide the bundled libraries are unpinned (the signature says
  who built, not from what); `cargo install --locked cargo-deb cargo-generate-rpm` has no version.
- **F10.** The diagnostics scrubber (`diagnostics::redact`, `debug_log::scrub`) misses lower-cased Windows paths, a
  foreign profile name with a space and UNC host names.
- **F11.** Dev hooks (`BOOKX_DEV_SCRIPT`, `convertto=`, `win-dump`) exist in release builds on every system: gate them
  behind a debug build or `BOOKX_DEV=1`.
- **F12.** No owner-only mode on Windows for secret-bearing files in a folder the user chose (`.bookx-abs-secret`,
  the `serve` key and state of the CLI); keep real secrets out of the library folder.
- **F13.** No explicit DLL search hardening on Windows (`SetDefaultDllDirectories`, or `DEPENDENTLOADFLAG` for MSVC
  builds); the default search starts in the application folder, which is fine for the zip as long as the DLL
  closure is complete.
- **Single instance, the rest.** The instance file is not removed on a clean exit (now harmless: the next start
  overwrites it and a squatter learns nothing).
- Fuzz targets for the audio converter (rate and channel extremes) and for `launch::parse`.

## 8. Per-change security checklist

Paste into the PR description for any change that touches untrusted input, a path, a network, a
process, a secret or a dependency.

- [ ] **Untrusted bytes?** Which parser, what budget (entries/bytes/depth/time), which bad-input test,
      which fuzz target?
- [ ] **Path from a file or the network?** Joined *and* containment-checked after canonicalisation;
      opened by handle, not re-resolved after the check.
- [ ] **Executes something?** No shell, no `PATH` search, no untrusted argv element.
- [ ] **Listener or user-supplied URL?** Loopback default, auth default where it makes sense, SSRF
      guard, `Origin`/`Host` check on mutations.
- [ ] **New dependency?** Audit, license, `NOTICE.md`, pinned, justified.
- [ ] **Secret?** Keyring, encrypted store or memory only; not in config or any plain file, logs, errors, backups, resources or tests. A new secret field goes into `Config::secret_fields` (the scan tests then cover it).
- [ ] **Widens a capability?** The capability statement in this document is updated, and someone else
      reviewed it.
- [ ] **Regression test** fails before the fix and passes after. No exceptions.

## 9. Anti-patterns Bookx will not adopt

- No setuid/setgid helper, no root path, no "just shell out to mount".
- No shell-string interpolation, no `PATH` lookup for a program that matters.
- No "an unprivileged user cannot do that" as a mitigation.
- No fix without a failing test; no "Fix Released" that only means "committed".
- No silent security fix: if it crosses a trust boundary, it gets an advisory.
- No telemetry, no install UUID, no phone-home. Bookx collects nothing to leak.

## 10. Change records

### 2026-12-14: fixes from the review of the Windows and macOS ports (F1, F2, F3, F4 in part, F5, F6, F8, F9)

An independent review of `port-spike` (`docs/security-review-ports-2026-12.md`, no critical or high finding) listed three
findings to fix before the first Windows and macOS release and several cheap ones. They are fixed in one change; each
has a regression test that failed before. Nobody ran a released version with these defects (found before the first
Windows and macOS release); the Linux builds are touched by F2 (audio, `native` feature), F3 (the pure rule is shared,
its Unix branch is unchanged) and F6 (Windows only).

| | Finding | Fix | Test that failed before |
|---|---|---|---|
| F1 [S1] | `bookx://` shared the file-open command line: `bookx://x" --doc "\\evil\share\a.epub` became `--doc` | A start that carries a link is link-only (`launch::effective_args`, used by every reader of the command line: requests, `--edit`, `--safe-mode`, forwarding); the protocol command is `"bookx.exe" --link "%1"` and `--link` consumes exactly one argument that must be a link; `Register-FileTypes.cmd` runs with delayed expansion off | `launch::tests::a_link_with_smuggled_arguments_is_only_a_link`, `the_link_option_takes_one_link_or_nothing`, `crafted_urls_split_by_the_shell_stay_one_link`; `integrate::tests::the_registration_has_every_extension_the_command_and_no_machine_wide_key` (the protocol command) |
| F2 [S2] | a 1 Hz WAV made one 8192-frame chunk 3.1 GB at a 48 kHz device | the decoder refuses rates outside 4 kHz to 768 kHz and channel counts outside 1 to 32 (`decode::check_format`, at open, in `stream_info` and on every packet); the converter clamps the source rate to 1 kHz to 1 MHz, works in pieces of at most 2^20 output samples and its caller writes in such pieces; the ring is capped at 2^24 samples | `hostile_format::a_one_hertz_wav_is_refused_instead_of_played`, `absurd_rates_and_channel_counts_are_refused_with_an_error` (10 MHz, `u32::MAX`, 65535 channels), `resample::tests::a_tiny_source_rate_cannot_make_the_converter_allocate_gigabytes` (786 432 008 samples before), `buffer::tests::the_ring_never_grows_past_its_cap_whatever_the_device_reports` |
| F3 [S1/S2] | UNC, `\\?\UNC\`, `\\.\` device, `CON.epub`, `a.epub:stream` paths were opened as linked files (outbound SMB/WebDAV with the user's NTLM credentials) | `stream::linked_path_ok(path, kind, windows)` on top of `bookx_core::util::windows_local_path_ok`: a local drive (`C:\` or `\\?\C:\`) and plain components only; pure and OS-parameterised, so the Windows cases run on Linux and on the Windows runner (ports.yml) | `stream::tests::unc_device_and_stream_paths_are_not_linked_files_on_windows`, `util::tests::windows_paths_that_leave_the_local_drives_are_not_local`; the Unix rule is pinned by `the_unix_rule_is_unchanged` |
| F4 [S2], part | OneDrive/Dropbox placeholders were refused as links (availability) | `FileType::is_symlink()` instead of the raw reparse attribute (a cloud placeholder is not a name surrogate); the 404 text names the cause | Windows only: `a_plain_file_opens_and_a_symlink_to_it_does_not_on_windows` (ports.yml). The post-open containment re-check is future work (P5) |
| F5 [S2/S3] | the single-instance listener was serial with per-read timeouts (one idle or dripping client blocked forwarding, reproduced); the server was not authenticated; replay; prefix hash | per-connection thread with one 2 s deadline for the whole conversation, at most 8 connections, HMAC-SHA256, mutual challenge-response with a fresh nonce per side and direction label: the client sends nothing but a nonce until the server proved the secret; no replay by construction | `single_instance::tests::an_idle_connection_does_not_block_a_legitimate_second_start`, `a_client_that_drips_bytes_is_cut_off_at_the_deadline_and_blocks_nobody`, `a_program_that_only_owns_the_port_never_sees_the_request`, `a_recorded_conversation_cannot_be_replayed` |
| F6 [S2/S3] | Calibre `safe_rel` accepted Windows device names and `:` | on Windows every component must pass `windows_component_ok` (also no wildcard or other reserved characters, no trailing dot or space); other systems unchanged | `calibre::tests::windows_device_names_and_streams_are_not_book_paths` |
| F8 [S4] | release jobs restored `target` and the cargo registry from `actions/cache` (prefix `restore-keys`) | cache steps of the Windows and macOS packages are skipped when `inputs.sign` is set; the release's Flatpak job passes `cache: false`; unsigned runs (ports, nightly) keep the caches | workflow lint (`actionlint`); no unit test possible |
| F9 [S3] | espeak-ng searched `PATH` and `C:\msys64\ucrt64\bin` on Windows | Windows: the program's own folder (the zip's copy always wins), then the two `eSpeak NG` folders under Program Files; no `PATH`, no msys64. `BOOKX_ESPEAK` still names a program explicitly | `phonemize::tests::on_windows_neither_path_nor_a_user_writable_folder_is_searched` |

Checklist (section 8), per finding:

- **Untrusted bytes?** F2: an audio header is untrusted; budgets are the ranges above and `MAX_PIECE_SAMPLES`; bad-input tests in `crates/bookx-audio/tests/hostile_format.rs`; no fuzz target yet (P5). F1: the text of a link is untrusted; `launch::effective_args` is pure and tested with quotes, spaces, `--doc`, `--edit`, `--safe-mode` and UNC paths. F5: lines of at most 256 KiB, 2 s, 1000 entries as before.
- **Path from a file or the network?** F3 and F6: a path from the catalogue or from `metadata.db` is classified by a pure function before any open (nothing is opened for a UNC or device path); the Unix rule is unchanged. F4: still opened with the reparse point flag and refused when it is a symlink or junction.
- **Executes something?** F9 removes two places where a planted `espeak-ng.exe` would run. F1: the argument list of a link start is one element; no shell is involved (the registry command is `exe --link "%1"`; the `%1` of a URL protocol is not escaped by Windows, which is why the receiving side ignores everything but the link). `Register-FileTypes.cmd` quotes every path and now disables delayed expansion, so `!` in a folder name stays inert.
- **Listener?** F5: loopback only as before; now an idle or slow client costs one thread for 2 s at most, never the listener; more than 8 simultaneous connections are closed at once.
- **New dependency / secret?** `hmac` 0.12 was already in `Cargo.lock` (`bookx-secrets`, `bookx-backup`); it is now also a direct dependency of `bookx` (no new crate version; `cargo deny check` unchanged). No new secret.
- **Widens a capability?** No: every change narrows what is accepted, except F4 (placeholders of cloud providers are now read as regular files; they are the user's own files that Windows fills in on first read).
- **Regression test?** Failing output before the fix was recorded for every row except F8 and the Windows-only F4 test (not run on Linux).

Residual risk and what was not run: nothing in this change was executed on Windows or macOS by the author (the Windows VM was in use); Windows-only tests and the pure Windows rules run on the `ports.yml` Windows job. F4's cloud placeholder read through a handle opened with `FILE_FLAG_OPEN_REPARSE_POINT` is reasoned from the Win32 documentation, not observed. F7 is documented, not changed (see P5). F10 to F13 are future work (P5).

### 2026-12-13: Windows single instance over a loopback socket (docs/bugs.md #46)

Windows has no session bus, so a second `bookx.exe book.epub` opened a second read-only window. The running Bookx now listens on `127.0.0.1:<port chosen by the system>` and publishes the port and a random secret in `instance.json` in the per-user local data folder (`src/single_instance.rs`). Checklist (section 8):

- **Untrusted bytes?** One line of at most 256 KiB, read within 2 s, JSON with at most 1000 entries; anything else gets `no` and nothing runs. Bad-input tests: `garbage_and_unfinished_lines_are_refused`, `too_many_entries_are_refused`.
- **Path from a file or the network?** The paths in a request are what the user's own second process was started with, and go through the same `app.open-files` / `open-doc` actions as Open With on Linux (import, never executed). A request is only honoured when it is signed with the secret, so another local account (which can reach the loopback port) cannot make Bookx import anything: `a_request_signed_with_another_secret_is_refused_and_nothing_runs`.
- **Executes something?** No.
- **Listener?** Loopback only, an owner-only file (`0600` on Unix, the account's ACL on `%LOCALAPPDATA%` on Windows), HMAC-SHA256 with the secret as key, compared in constant time, and the secret never goes over the wire. The first version sent the request before the server proved anything and accepted a replay; that was corrected on 2026-12-14 (see that record): now the server proves the secret first, so a stale file whose port another program now uses sees only a random nonce.
- **New dependency / secret?** No new dependency (`sha2`, `uuid` through `bookx_mcp::generate_token` are already there). The secret lives only in that file and in memory; it is not a configuration field.
- **Fail-safe:** no file, nobody listening, no answer in 2 s or a wrong answer means "start normally"; the library lock stays the source of truth.
- **Scenario on the real bundle:** `open_while_running` in the Windows VM.

Also in this change: `src/ui/gtk_env.rs` is a one-line `unsafe` (`glib::setenv` before GTK and any thread start) to set `GTK_A11Y=none` on Windows, because GTK 4.24's UI Automation backend crashes the process through the page text widget (docs/port-windows-vm.md section 3).


### 2026-12-02: OPDS serves books linked from a Calibre library outside the library folder (issue #73)

Linked books keep absolute paths in the catalogue and were refused as "outside the library root". This is a deliberate widening of what the content server reads, so the rule is narrow:

- **Path from a file or the network?** The path comes from the catalogue, never from the request (which carries a numeric id). Relative paths stay contained below the library root as before. The catalogue has no "linked" flag; an absolute path is what marks a link. An absolute path is served only when its file name is not a dotfile, has no `..` component, and its extension is a book, audio or comic format (`epub kepub mobi azw azw3 pdf fb2 fbz cbz cbr cbt djvu rtf docx odt htmlz txtz mp3 m4a m4b ogg opus flac wav`) for downloads, or an image extension for covers. It is opened with `O_NOFOLLOW | O_NONBLOCK` and only then checked to be a regular file from the open descriptor (no check-then-open gap; symlink, FIFO, directory, device and missing files give 404).
- **What a hostile catalogue (restored backup, imported library file) can now read:** only files with those book, audio or image extensions that the Bookx account can read, one book id at a time. It cannot read `id_rsa`, dotfiles, `/etc/passwd`, `.txt` or any other extension, nor follow a symlink.
- **Regression tests:** `server::tests::linked_calibre_files_outside_the_library_are_served` and `streaming::symlinks_traversal_and_special_files_are_refused` (the one deliberate exception: a linked regular book file is served).

### 2026-11-30: several services on one address, behind reverse proxies (tests and fixes)

Checklist (section 8) for the change that proved the services coexist on one listener and behind real proxies (PR "Several services on one address…"):

- [x] **Untrusted bytes?** Request heads and bodies keep the budgets of `net::Limits` (unchanged). New: the `X-Forwarded-Prefix` header is a
      value from the network. It is read only from a trusted proxy, must already be `/a/b` (no `//`, no trailing slash), is cleaned by
      `clean_public_prefix` (letters, digits, `-_.~`, no `.`/`..` segments) and may not start with a name a service owns
      (`RESERVED_FIRST_SEGMENTS`); `--public-prefix` always wins. Tests: `a_forged_prefix_through_a_trusted_proxy_is_only_ever_a_plain_path`,
      `public_prefix_cleaning`.
- [x] **Path from a file or the network?** No new file path. Dot segments and encoded slashes through a proxy (`dot_segments_and_encoded_slashes_cannot_escape_through_the_proxy`,
      the real-proxy test `/download/..%2f..%2f..%2fetc%2fpasswd`) never reach a file. The `/app` redirect is relative (`Location: app/`), so no host or path from the request is echoed.
- [x] **Executes something?** The test harness starts proxies (`nginx`, `caddy`, `haproxy`, `traefik`, `httpd`, `podman`) with fixed argument lists and generated config files in a scratch folder;
      no shell, no user input. Nothing of this is in the shipped binaries.
- [x] **Listener or user-supplied URL?** No new listener. Closed a hole in an existing one: **any peer could send `X-Forwarded-*`/`Forwarded` headers and have them read** (they were not read before, so
      nothing depended on them, but the new prefix and host handling would have been exploitable). `net::handle` now removes every such header from every peer that is not in `Limits::trusted_proxies`
      before the handlers run. Test: `forged_forwarding_headers_from_an_untrusted_peer_change_nothing`, `an_untrusted_proxy_is_not_believed`. `--public-url` is validated (`clean_public_url`: http/https, host only, no login, path, query or fragment).
      `X-Forwarded-Host` from a trusted proxy is checked like `Host` and used for the `Origin` comparison (`origin_of_the_page_is_compared_with_the_public_host`,
      `a_forged_forwarded_host_through_a_trusted_proxy_is_checked_like_host`).
- [x] **New dependency?** None in a shipped crate (`url` moved from dev to normal dependency of `bookx-cli`, already in the tree for `bookx-serve`); `rustls` is a dev-dependency of `bookx-mcp` for the tests.
- [x] **Secret?** None added. The proxy tests assert that no answer echoes the password, the Basic header or the sync key (`credentials_pass_through_and_are_not_logged_in_answers`).
- [x] **Widens a capability?** Slightly: a trusted proxy is no longer held to the per-address limit of 32 connections (still bounded by the total of 64), because every client of the proxy has its
      address; without that the per-address cap was a cap on the whole public and HAProxy's idle upstream connections exhausted it (found by the real-proxy tests). `a_trusted_proxy_is_not_held_to_the_per_address_connection_limit`
      shows an untrusted peer is still held to it. MCP gained `--trusted-proxy` (`a_wrong_token_is_counted_against_the_client_behind_a_trusted_proxy`).
- [x] **Regression tests** fail before the fix: HEAD length of the Audiobookshelf routes (`odd_paths_never_reach_the_wrong_service`), reserved prefixes (`public_prefix_cleaning`), `/app` redirect
      (`app_without_a_slash_redirects_relatively`), the forwarded headers and the per-address limit (tests above).

Risk left: a **trusted** proxy that passes a client's own `X-Forwarded-Prefix` (nginx without `proxy_set_header X-Forwarded-Prefix …`) lets a client choose the prefix of the links in **its own** responses (a plain path, never a host);
the documented configurations set or empty the header. Responses behind a login are `Cache-Control: no-store`; an open server behind a shared cache could be poisoned, so the guide says not to cache.

### 2026-11-29: Audiobookshelf-compatible API, step 5 (the in-app switch, tokens in the UI, diagnostics), issue #64

* **Listener / capability:** the app's own server (`src/sharing.rs`) can now serve the API (`ShareSettings.abs`, off by default, saved in the settings file as a switch and a list of
  account names; no token and no password is saved there). Switching it on makes the library server open to the network and creates a library password when there is none (the same steps as the Bookx
  sync switch); the user is told in the page that plain http is not encrypted (Android apps allow it), and HTTPS stays one switch away.
* **Secret:** the tokens live in `abs_token` of the library database as hashes; the settings window can list them (user, device label, last use), end one, end all of an account, and make
  a token that never expires for an account the owner allowed (shown once in a dialog, never stored in clear, never printed by the test hooks: `abs_prefs` checks that no token text appears).
* **Diagnostics:** the recorder area `abs` keeps only the route class and the status; the triage rules `abs-login` and `abs-file` read it. No id, token, title, user name or path
  reaches it (`record_abs_request`, `the_request_hook_gets_only_a_class_and_a_status`).
* **Tests:** `sharing::tests::the_app_serves_audiobooks_to_an_audiobookshelf_app_and_shares_the_place_with_the_player` (the app's server code with a real library), the Broadway scenario `abs_prefs`.

### 2026-11-29: Audiobookshelf-compatible API, step 4 (playback sessions and audio files), issue #64

Capability widened: a logged-in app can **read the audio files** of the audiobooks its account may see. Checklist: *Path from the network:* the route takes an item id and a
file id, never a path; both are looked up in the catalogue (`Index::track_of`), the stored relative path is opened with `stream::open_contained` inside the audiobook's folder
(canonical path inside the folder, final symlink refused, regular files only, descriptor checked), and the opened file must have the recorded size and modification time, else 404.
Tests: `nothing_outside_the_book_can_be_reached_and_a_changed_file_is_not_served` (`..`, absolute path, a folder, a sibling secret, hostile file ids),
`a_file_swapped_for_a_link_or_changed_after_the_scan_is_not_served` (symlink swapped in after the scan, longer file, other time, deleted file and folder).
*IDOR:* `another_account_cannot_use_a_session_or_an_item_it_may_not_see` (sessions, files, downloads of a hidden item; an id of one item with another item's file id).
*Range abuse and DoS:* single range only (existing `parse_range`), per-account limit of 4 transfers (`StreamCounter`, held by a guard in the response body until it has been sent) next to the
transport's 64 streams / 16 per address; open sessions are memory-only, 50 per account, 1000 in all, idle ones forgotten after 24 h (`the_number_of_sessions_is_bounded...`);
`hostile_ids_bodies_and_ranges_on_the_playback_routes`; a 3 GiB sparse file read in 100 ranges (`a_huge_file_is_read_in_ranges_without_loading_it`). *No process:* no ffmpeg, no HLS
(`tests/abs_source_rules.rs` fails if the module starts a process, deletes or writes a library file, or opens a file other than through the contained open). No new dependency.
`?token=` in a URL (the app's player) is accepted on the file, download and cover routes only.

### 2026-11-29: Audiobookshelf-compatible API, step 3 (progress, bookmarks, local sessions), issue #64

Capability widened: a logged-in app may now **write** the listening place, bookmarks and session log of its own account (`audio_state`,
`audio_bookmark`, `audio_session`); nothing else (no book, no file, no other account). Untrusted bytes: JSON bodies of `PATCH me/progress`,
`batch/update` (500 entries), `session/local` and `local-all` (500 sessions), bookmarks; every number must be finite and is clamped to the book
(`merge`, `update_from`), ids and titles are length-capped (`LISTEN_MAX_KEY`, 2000 characters), a batch is validated completely before it is written.
IDOR: every route resolves the item through the account's visible items and the place through the account's own listen user, so another account's
place, bookmark or progress id answers 404 (`one_account_never_reads_or_writes_anothers_places_or_items_it_may_not_see`). `--read-only` refuses the
writes (405). No new dependency, no path, no process. Tests: `tests/abs_progress.rs`, `abs::progress` unit tests, `tests/abs_conformance.rs`.

### 2026-11-29: Audiobookshelf-compatible API, step 1 (login and tokens), issue #64

A second protocol on the existing listener (`crates/bookx-serve/src/abs/`), off unless `ServerConfig.abs` is set
(`bookx-cli serve --abs`). Severity when switched on: S1 (opt-in LAN server). Checklist (research §10, this step):

* **Untrusted bytes:** JSON bodies of `/login`, `/auth/refresh`, `/logout` (typed fields, name 256 B, password 1 KiB, token 256 B, body cap =
  the transport's `max_body`, 1 MiB); `Authorization`, `x-refresh-token`, the query string and path segments. `tests/evil_abs.rs` (deep, huge,
  NaN, duplicate-key, NUL, lone-surrogate bodies, 900 KB bodies, hostile headers and paths, odd methods, parallel clients).
* **Path:** none yet (ids are lookup keys; files come with the playback step).
* **Executes something:** nothing.
* **Listener:** same listener, same `hostguard`, limits, TLS and trusted proxies; `--abs` needs a login, refuses a non-loopback bind without
  TLS unless `--allow-cleartext`. No cookies, no CORS headers (`there_are_no_cookies_and_no_cors_headers`).
* **Dependency:** none new (`sha2`, `getrandom`, `argon2` were there).
* **Secret:** tokens are 256 random bits (`bxa_`, `bxr_`, `bxl_` prefixes), only the SHA-256 is stored in `abs_token`
  (`tokens_are_random_and_only_their_hash_is_stored`); account passwords stay Argon2id; the id secret lives in the hidden `.bookx-abs-secret`
  (0600) of the library and is not a credential (ids are not guessable from it).
* **Capability:** a phone can log in and, in later steps, read audio and write listening places; no route changes books (`the_route_list_is_closed`).
* **Throttle:** wrong passwords, unknown bearer tokens and bad refresh tokens count in the failed-login limit of the other servers; an
  access token that only ran out does not (it is how an app asks for a refresh), see `an_expired_access_token_is_refused_and_not_counted_as_a_failed_login`.
* **Refresh reuse** revokes the whole login, except for a 60 s grace window (owner decision): a refresh token that was just exchanged and is
  presented again within 60 s gets the same new token pair back (a client that lost the answer retries). The answer is kept in memory only
  (it holds working tokens, which are never stored in clear), at most 256 answers, dropped after the window and on restart; after the
  window or after a restart a repeat revokes the login (`a_refresh_repeated_inside_the_grace_window_gets_the_same_answer`,
  `a_reuse_after_the_grace_window_ends_the_login_and_others_are_unaffected`, `after_a_restart_a_repeat_is_a_reuse`,
  `the_grace_memory_is_bounded_and_forgets`). Residual risk: someone who copied the old token within 60 s gets the pair too; the copy needs the
  old refresh token, which only crossed the network once. Removing an account ends its tokens at once.
* **Query-string tokens** exist only for cover and audio URLs (`accepts_query_token`); they are never accepted on `/api/me`. Logs: the transport does not log requests.

### 2026-11-29: streamed file responses and `Range` (ABS blocker 1)

`Response.body` used to be a `Vec<u8>` and `serve_file` did `std::fs::read`, so a book was read whole into memory per request
(and a 24 h audio file could not be served at all). Files are now `Response.stream` (`stream::FileBody`) and the transport reads
64 KiB chunks as the peer drains them (`net::Body`).

* **Range behaviour** (`http::parse_range`, RFC 9110 §14): one `bytes=a-b`, `a-`, `-n` is `206` with `Content-Range`; end past the file is
  clamped; numbers beyond `u64` are "huge", not errors (start huge: `416`, end or suffix huge: clamped); a start at or past the end, `-0` or an
  empty file: `416` with `Content-Range: bytes */len`; **ignored (`200` whole file)**: no header, another unit, malformed (spaces, signs, `a>b`,
  hex, non-ASCII digits), a header over 256 bytes and **several ranges** (a server may ignore `Range`; no `multipart/byteranges` is built, so there is
  no amplification and no range-count to bound). `If-Range` (strong `ETag` or exact `Last-Modified`) else `200`; `If-None-Match`
  (weak compare, `*`) then `If-Modified-Since` give `304`. `HEAD` answers the same head with no body.
* **Limits** (`Limits`, all configurable): `max_streams` 64 (`503`, `Retry-After`), `max_streams_per_ip` 16 (`429`; the address is the one after the
  trusted-proxy resolution); the existing write deadline (`write_timeout` + bytes/`write_min_rate`, 30 s + 128 KiB/s) applies to every chunk, so a client
  that stops reading loses the stream (the deadline grants `bytes written since the last flush / write_min_rate` extra, so with the defaults the socket buffer of a few MB adds up to about 50 s; tests that need a fast cut-off set `write_min_rate` high); the permit is released when the body is dropped (end, error or disconnect). `max_body` is the *request* limit and is
  unchanged: a file is not bounded by it.
* **Slot threshold** (`stream_slot_min_bytes`, default 1 MiB): bodies of at most that many bytes (covers, small books, short ranges) take **no** slot, because a
  client fetching a page of covers or several clients behind one NAT or proxy address (no trusted proxy configured) would otherwise be refused for no reason. Worst
  case for small files: each needs a connection, so at most `max_connections` (64) x 1 MiB in flight, each still under the write deadline (30 s + 1 MiB at 128 KiB/s
  = 38 s) and one 64 KiB chunk of memory per body, so at most about 4 MiB of buffers and 64 connections held for at most 38 s per request; per address
  `max_connections_per_ip` (32) bounds it further. Larger bodies are the ones that can hold a connection for hours, so only they are capped. Defaults 64 / 16 (research
  doc: Voice and the official app open one direct-play stream plus a few parallel downloads and covers; the research gives no larger figure, so these leave room for several
  devices behind one address).

Checklist (§8):

* **Untrusted bytes?** Request headers `Range`, `If-Range`, `If-None-Match`, `If-Modified-Since`: parsed without allocation proportional to input
  (256 byte cap for `Range`, hyper's header limits above it). Tests: `http::tests::range_table`, `tests/evil_range.rs` (about 2000 generated and 50 hand-made hostile values), `tests/streaming.rs`.
* **Path from a file or the network?** `stream::open_contained`: canonicalise root and target, require the prefix, **open** with `O_NOFOLLOW|O_NONBLOCK` (a FIFO swapped in
  cannot block), then check the *opened* handle is a regular file, still the inode the path names (dev/ino) and, on Linux, that `/proc/self/fd/N` is inside the root. Remaining window:
  a directory component swapped to a symlink between `canonicalize` and `open` by someone who can already write the library; on Linux the `/proc` check closes it, elsewhere it is
  accepted (an attacker with write access to the library folder owns it anyway). Tests: `symlinks_traversal_and_special_files_are_refused`.
* **Executes something?** No. **Listener?** No new one; the layers before a file is opened are unchanged: host guard, login, read-only/collection access, routing, auth throttle. The stream slot is taken after the handler decided to send a file.
* **New dependency?** None (`tokio` task spawning and `hyper::body` were already in use; `nix::libc` for the open flags).
* **Denial of service:** memory is `streams x 64 KiB` (measured: 200 MB file, peak RSS growth under 2 MB, `tests/streaming_memory.rs`); concurrency capped globally and per address; slow reader cut by the write deadline
  (`a_client_that_stops_reading_is_cut_off_by_the_write_deadline`); disconnects release the slot and the handle (`client_disconnect_mid_stream_releases_everything`); a file that shrinks ends the connection short, one that
  grows is not sent past the announced length. Known limits: a stream's disk reads use the blocking pool (`handler_threads` wide), so a stalled network file system can hold those threads; `Serving` now lasts until the body is written so the idle timer does not start mid-download (`a_long_download_outlives_the_idle_timeout…`).
* **Regression test:** the old path read the whole file (`streaming_memory` fails on it by about 200 MB).

### 2026-11-21: trusted proxies, sub-path, web client, accounts, QR code, Wallabag, Wikipedia, Hardcover (T6/T8)

Checklist (§8):

* **Untrusted bytes?** Yes: Wallabag/Hardcover/Wikipedia JSON and Wallabag HTML (`wallabag::parse_page`, `hardcover::parse_page`, `wikipedia::parse_response`), the
  OPDS XML read by the web client script. HTML goes through `clean_fragment` (whitelist) plus, for Wikipedia, a noise filter; the script uses `textContent`
  only. Tests: `wallabag::tests::article_text_goes_through_the_whitelist`, `pwa::tests::no_file_loads_anything_from_another_site_or_runs_inline`.
* **Path from file/network?** None used as a file path. The sub-path is validated (`clean_public_prefix`, test `public_prefix_cleaning`).
* **Executes something?** No.
* **Listener / user URL?** No new listener; new routes `/app/*` pass `hostguard`, the login (page) and the limits. The Wallabag address is user typed: its host is
  trusted for private addresses (`netguard::trust_url`), pictures and links inside articles are **not**: `tests/wallabag_live.rs` proves a picture on another
  private address is never contacted. Wikipedia only asks `*.wikipedia.org` (`requests_only_go_to_wikipedia`). Hardcover has a fixed endpoint.
  The new `Fetcher::post` has the same offline switch, scheme check and guarded resolver as `get`.
* **Secret?** Wallabag client secret, password, token and the Hardcover token are `Config::secret_fields` (keyring/vault, never the settings file; test
  `web_accounts::tests::old_settings_without_accounts_load_and_the_secrets_stay_out_of_the_file`). Tokens travel in headers, never in URLs or error texts
  (`the_token_goes_in_the_header_only…`, `errors_name_the_problem_and_never_the_token`). Account passwords are Argon2id hashes (`keyhash`), a plain value in the settings is not a login (`accounts_and_guest_reach_the_server_config_and_plain_passwords_do_not`).
* **Widens a capability?** `X-Forwarded-For` is believed only from addresses the user listed (default none; `/0` refused): regression tests
  `x_forwarded_for_is_ignored_without_a_trusted_proxy` (a rotating header cannot dodge the throttle), `a_trusted_proxy_makes_the_throttle_count_each_client`,
  `forwarded_for_is_believed_only_from_a_trusted_proxy`. A guest can read the listed collections without a login (opt-in, read only, empty list = no guest);
  wrong credentials are never downgraded to guest (`a_guest_reads_some_collections_and_nothing_else`); an account sees only its collections in every route
  (`accounts_see_only_their_collections`). The public static files of `/app/` contain nothing of the library.
* **Dependency?** None (own QR encoder, `qr.rs`, checked against an independent decoder).


### 2026-11-21: no secret in clear text, ever (G16)

Owner decision: "under no circumstances the passwords/tokens should be saved unencrypted". Checklist (§8):

* **Secret?** Yes, this is the change. Design: `Vault::persist` empties **every** secret in the serialized copy whatever the state
  of the stores (the old "kept: value that cannot be stored stays in the copy" path is gone), and `Config::file_text` clears them
  once more afterwards. Stores, in order: system keyring; else `FileStore` (`crates/bookx-secrets/src/file.rs`, `secrets.vault`
  next to `config.json`): header `BOOKXVLT` + version + Argon2id parameters (default 64 MiB, 3 passes, 1 lane, checked with
  `kdf_is_reasonable`: at most 256 MiB, 10 passes, 8 lanes) + salt + sequence number; per item ChaCha20-Poly1305 with a random
  nonce and the header plus the item name as associated data; HMAC-SHA256 over the whole file, **checked first, in constant
  time**, so a wrong master password and a damaged file give one answer and no partial data; temp file 0600, fsync, rename,
  fsync of the folder; file at most 1 MiB, 512 items, 128-byte names, 16 KiB values; keys and the unlocked values are `Zeroizing`.
  The master password is never stored. Else: memory only for the session (`Not saved: it is forgotten when Bookx closes`).
  UI: `src/ui/secrets_unlock.rs` (create / unlock / forgot dialogs, asked at most once per session; "Not Now" / "Don't Save" means
  memory only). Duplicated crypto instead of a dependency on `bookx-backup` (that crate pulls in the whole server and store); the
  KDF bounds are the same.
* **Migration:** plain text secrets found in `config.json` are moved into the keyring, or kept in memory when there is none, and
  the file is rewritten at once without them (0600, folder 0700); `config.json.tmp` is removed and `.old`, `.bak`, `~`, `.orig`
  copies that parse as settings are rewritten without secrets (`config::scrub_copies`). A one-time toast says
  "Saved passwords were removed from the settings file". `mcp.json` no longer has a writable token field (`token_fallback` is
  read only, to move an old value); without a store the MCP token is made again at each start.
* **Audit of other places:** settings export (`settings_io`, secrets blanked, import never reads them), Debug Information
  (`debug_log::scrub` with the live secrets), diagnostics (`diagnostics::gather` reads no secret field), dev hooks (`kosync:dump`
  prints booleans only; `secrets:has` prints an equality, never a value), `bookx-cli` (reads `saved_searches` from the settings, prints
  no setting), backups (catalogue and books; the passphrase is not in them), MCP resources (library only).
* **Sync server:** the KOSync account key (MD5 hex of the password, which KOReader sends as `x-auth-key`; **a protocol limit**: the
  key is the credential and MD5 is fast) is stored as a salted Argon2id hash (`bookx-serve/src/keyhash.rs`, 19 MiB, 2 passes),
  verified in constant time with a unknown-user dummy hash; successes are cached in memory as HMAC under a per-process key;
  raw keys of older `kosync.json` files are hashed when the file is opened; the file is written 0600. The MCP bearer token was
  already compared with `constant_time_eq`.
* **KOReader plugin:** stores only the MD5 key in `settings/bookx_sync.lua`, never the password (checked in `main.lua`,
  `bookxsync.lua`); documented in the wiki (`koreader-sync.md`, "What is stored on the e-reader"). **Future (not done):** per-device
  revocable keys so one lost e-reader can be cut off without changing the account password.
* **Regression tests** (fail on the old code, whose `Vault::persist` left the value in the file): `config::secret_tests::
  without_a_keyring_the_file_never_has_a_password`, `no_vault_state_ever_puts_a_secret_in_the_file`,
  `no_serialization_path_carries_a_secret`, `plain_text_in_the_file_is_scrubbed_even_without_a_keyring`,
  `scrubbing_removes_secrets_from_old_copies_and_makes_the_folder_private`; `bookx-secrets` file tests (round trip, wrong password,
  every byte flip and every truncation, hostile KDF/count/size, rollback, item swap, 0600/0700, create never overwrites);
  `bookx-serve` `the_account_key_is_never_on_disk_and_old_files_are_upgraded`; UI scenarios `secrets_no_keyring_not_in_file`,
  `secrets_master_password_vault`, `secrets_migrate_plaintext`, `secrets_no_keyring`; `crates/bookx-secrets/tests/evil_vault.rs`
  and the `vault` fuzz target.
* **Residual risks:** malware running as the user while the keyring or the store is unlocked can read the secrets (out of scope,
  §2). A weak master password can be attacked offline by someone who copies `secrets.vault` (Argon2id slows it, length is enforced
  at 10 characters, no strength estimator). Rollback of `secrets.vault` to an older copy between sessions is not detectable. Key
  names in the vault are readable (they say which services have a password, not what it is). Secrets live in ordinary `String`s
  in memory while Bookx runs (GTK entries and the keyring client are not zeroized); swap and core dumps are not addressed.
  The first-run dialog and unlock dialog were exercised only through the dev hooks, not by a person (no session test).
  Old copies of `config.json` made by *other* tools (backups of the home folder, snapshots) cannot be reached by Bookx: existing
  users should rotate passwords they care about.

### 2026-11-21: P1 fixes (G6 to G9, G14, G15), fuzzing, GitHub setup, release signing

Checklist (§8). Each fix has a test that fails on the old code; new user strings: none (no `po` change).

* **G6 URI handlers.** `bookx_core::util::safe_external_url`; tests `only_http_https_and_mailto_are_ever_opened` (60 refused
  forms: case, tabs/newlines in the scheme, NUL and control characters, fullwidth scheme letters, bidi/zero-width, backslash,
  userinfo-less empty hosts, `file:`, `data:`, `javascript:`, `ftp:`, `smb:`, relative and protocol-relative links,
  `mailto:?attach=` in plain and percent-encoded form) and `is_external_stays_a_classification_not_permission`. Wired into
  `Input::FollowLink` (reader), `reader_pdf::activate_link`, `format_actions::open_url`, and `ui::open_uri` (which now accepts
  only `file:///` addresses built by the app, plus what the function accepts).
* **G7 command execution.** `bookx-audio/src/command.rs` (the one copy; read aloud runs its player through `bookx-audio` too); tests `words_split_with_quotes_and_no_expansion`,
  `the_program_must_be_an_absolute_path`, `substitution_cannot_add_words`, `system_players_are_not_looked_up_through_path`,
  `a_custom_player_is_never_run_through_a_shell` (a `; touch` / `$(touch)` / `sh -c` value creates no file). UI tests now set
  `BOOKX_TTS_PLAYER=/bin/cat`.
* **G8 SSRF.** `bookx-sources/src/netguard.rs`, `fetch.rs`; tests: address tables (blocked and allowed), `loopback_and_metadata_addresses_are_refused_before_any_connection`
  (127.1, decimal and hex forms, `localhost`, `[::1]`, 169.254.169.254, fd00:ec2::254, `::ffff:127.0.0.1`: the local listener
  sees zero connections), `a_host_the_user_configured_may_be_local`, `a_redirect_to_a_private_address_is_not_followed`,
  `redirect_loops_stop_at_the_cap`, `only_http_and_https_are_fetched`, `the_body_cap_is_enforced`.
* **G9 Host/Origin.** `bookx-serve/src/hostguard.rs`, `server::handle`, `bookx-mcp/src/http.rs`; tests in `hostguard`,
  `a_rebinding_host_and_a_cross_origin_post_never_reach_a_route`, `a_dns_rebinding_host_is_refused_even_with_the_token`,
  `request_heads_with_hostile_hosts_never_reach_the_library`. Reviewed in the same pass, no change needed: bearer and basic
  credentials are compared in constant time, failed credentials are throttled per peer address (10 per minute, 429 for a
  minute, KOSync `x-auth-key` included, `failed_kosync_logins_count_too`), request line 8 KiB, head 16 KiB, 100 headers, body
  1 MiB, header 10 s, body 30 s, idle 15 s, 64 connections and 32 per peer. Known weak point: behind a reverse proxy every client
  shares the proxy's address, so one wrong password throttles everyone (documented in the wiki; trusted-proxy setting still open).
  `POST /bookx/users/create` is open registration by design (KOReader registers itself); with the Origin check a web page can
  no longer call it.
* **G14/G15.** `util::has_attribute_flood`, `has_excessive_nesting`, `parse_html_document/_fragment`; tests
  `an_attribute_flood_is_refused_in_linear_time`, `absurd_html_nesting_is_refused_before_the_parser_can_overflow`,
  `deeply_nested_not_is_refused_instead_of_overflowing_the_stack`, `key_settings_beyond_what_bookx_writes_are_refused`, and the
  evil corpus. Plugin manifest: `MAX_PERMISSIONS` (64; 50 000 permission lines took 23 s) and port range in `url_host`.
* **Untrusted bytes / fuzz.** Section 12. **New dependency:** none in the app (the `fuzz/` workspace pulls `libfuzzer-sys`,
  not shipped). **Secret:** none. **Widens a capability:** no, narrows several.
* **Behaviour changes users may notice:** a feed or book link to a LAN address is no longer fetched; a catalogue on the LAN
  works because you added it; a reverse proxy needs `--allow-host`/`BOOKX_ALLOWED_HOSTS` for dotted public names; a custom
  player command must start with an absolute path.

### 2026-11-20: editor plugin API (ABI v2) and EPUB 3 narration (CE-019, CE-422)

* Untrusted bytes: SMIL documents of a book are parsed by `bookx_editing::media_overlay::parse_smil` (16 MiB, 200 000 `par`,
  depth 32, DTD refused, clock values bounded; references to other schemes, absolute paths and paths that leave the book are dropped,
  never followed). WAV headers are bounds-checked in `overlay_play::wav_info`; clips are cut to 10 minutes; audio in memory is capped.
  Tests: `hostile_references_are_dropped`, `malformed_smil_is_an_error_not_a_panic`, `size_depth_and_count_limits`,
  `a_hostile_smil_is_survived`, `wav_headers_are_checked`.
* Path from a file: plugin paths go through `editor::valid_book_path` / `is_protected` before the host touches the archive; tests
  `escape_attempts_never_reach_the_book` (Rust and through a real wasm module).
* Executes something: no. Listener / URL: no. New dependency: none. Secret: none.
* Widens a capability: yes, plugins of the new kind `editor-action` may read and change the open book after the user switched them
  on and read the permission text; the capability statement above is updated. Needs a second reviewer.

### 2026-11-20: audiobooks (wave 6, PP-G-25)

Checklist (§8) for `crates/bookx-audio`, `src/audiobook.rs`, `src/ui/audiobook_player.rs`:

* **Untrusted bytes:** ID3v2 (v2.2-2.4 frames, unsynchronisation, `CHAP`, `APIC`), MP4 atoms (`moov`, `chpl`, `ilst`, chapter
  text track with `stbl` tables), Vorbis comments and Ogg pages, FLAC blocks, WAV chunks, Symphonia decoding of whole files,
  zip entries, the per-book state and cache JSON. Budgets in `bookx_audio::limits` (see `docs/audiobook-notes.md`); tests
  that feed every prefix and byte flips of generated and real files and absurd sizes; no `unsafe`; no cargo-fuzz target yet.
* **Paths:** zip entry names go through `scan::safe_rel` (absolute, `..`, backslash, drive letter, NUL, hidden and over-long
  names are skipped) and the unpacked path is checked to stay under the destination; folders are walked without following
  symlinks; part paths in the cache are relative to the audio folder and joined on load (a cache written by hand could name
  `../x`: parts are only opened for reading by the decoder, never written or executed, and a part that does not exist makes the
  cache invalid).
* **Executes something:** only the sound player (`pacat`, `pw-cat`, `aplay`) by name with rate/channel arguments of our own;
  the shell override `BOOKX_AUDIO_PLAYER` is an environment setting, like `BOOKX_TTS_PLAYER`.
* **Listener / URL:** none (MPRIS is a D-Bus service on the user's own session bus, as read aloud has).
* **New dependency:** `symphonia` 0.5.5 and codec/format crates (MPL-2.0), in `NOTICE.md`.
* **Secret:** none. **Capability:** a book can now make Bookx read audio files from the folder it links to, with the same
  rights as the user; nothing is written there.
* **Regression tests:** hostile-input tests per parser, `safe_names`, `zip_entries_are_checked_and_unpacked`,
  `symlinks_are_not_followed`, `the_list_and_notes_are_bounded`.

### 2026-11-20: comic reader (wave 6, PP-G-24)

Checklist (§8) for `crates/bookx-comic`, `crates/bookx-formats/src/comic.rs`, `src/comic.rs`, `src/ui/reader_comic.rs`:

* **Untrusted bytes:** the page pictures of a CBZ/CBT (JPEG, PNG, GIF, WebP through the `image` crate) and ComicInfo.xml. Budgets in
  `bookx_comic::decode`: a header that claims more than 160 megapixels or 40 000 pixels on a side is refused **before** anything is
  allocated (`dimensions` reads the header only; the decoder also gets `Limits` for width, height and 1 GiB of allocation); the decoded
  page is reduced to at most 4096 px on its longest side and 12 megapixels (2400 px on e-ink) on a worker thread, and the cache of
  decoded pages has a byte budget (320 MiB, pages on screen are never evicted). The converter drops a page whose header claims an
  absurd size (`decode::is_bomb`), so it never enters the library. The archive readers already bound entry size, total size and entry
  count. Tests: `image_bombs_are_refused_from_the_header` (a 70-byte PNG claiming 900 megapixels), `an_image_bomb_page_is_left_out`,
  `a_small_header_with_missing_data_fails_cleanly`, `garbage_is_an_error_not_a_panic`, the UI scenarios `comic_bomb` and
  `comic_corrupt`. No cargo-fuzz target for the page decoder yet (the `image` crate is the exposed parser).
* **Path from a file:** page names from the archive are never used as paths: the converter renames every page to
  `images/page-NNNN.ext`, entries with `..` are skipped (`archive_entry_names_cannot_reach_outside_the_book`). Per-book settings are
  keyed by the numeric book id.
* **Executes something:** no. **Listener / URL:** no. **New dependency:** none new (`image`, `zip`, `serde` were already in the tree;
  the new crate `bookx-comic` is ours). **Secret:** none.
* **Widens a capability:** no. The settings file `comics.json` holds layout choices only.
* **Regression test:** the real-session swipe test (`comic_manga`) failed before the fix of a drag that also counted as a click
  (an interface bug, not a security one).

### 2026-11-20: release hardening pass (wave 6, PP-C-19)

* Dependency audit: `cargo deny` 0.21 (installed under `~/.cache/tools`, advisory database fetched from GitHub) found six
  vulnerabilities in `lettre` 0.11.23 (RUSTSEC-2026-0560 to 0565: STARTTLS reply injection, SMTP command injection by dot-stuffing,
  quoted local part delivered to another mailbox, two panics, unbounded reply buffering). `lettre` is used by the *Send by e-mail*
  feature of `bookx-serve`. **Fixed** by `cargo update -p lettre` to 0.11.24 (Cargo.lock and `build-aux/cargo-sources.json`
  regenerated); regression test `release_consistency::lettre_is_past_the_smtp_advisories`. This is an advisory-worthy change if
  0.2.0 binaries are in use: the issue was present in the 0.2.0 tree.
* Seven "unmaintained" notices remain (no known vulnerability): `chrono`, `ttf-parser`, `smartstring` (via `rhai`), `zvariant`,
  `zbus_names`, `zvariant_derive` (via `oo7`), `rustybuzz` (dev-dependency only). They are listed with reasons in `deny.toml`;
  `cargo deny check advisories bans licenses sources` is clean with them. Gap G3 is now half closed: a committed policy and a CI job
  (`deny` in `ci.yml`, never run on GitHub), but no scheduled run, no Dependabot and no SBOM yet.
* Licences: every crate in the lock file has a licence the policy allows (MIT, Apache-2.0, ISC, BSD, Zlib, Unicode, CC0, 0BSD,
  bzip2-1.0.6, CDLA-Permissive-2.0, MPL-2.0, LGPL-2.1-or-later as an alternative, GPL-3.0-or-later for our own crates). New
  since the 0.2.0 files: `symphonia` (MPL-2.0) and its codec crates, `extended`, `bitflags` 1.3 (audiobooks, uncommitted at the
  time of writing); `NOTICE.md` now lists them and the remaining direct dependencies. Wave 5 itself changed no dependencies.
* Narration / plugins / overlays (wave 5): re-read against the checklist, nothing new; the plugin ABI is now frozen by the golden
  tests (`crates/bookx-plugin/tests/abi_compat.rs`), so a host change cannot silently widen what an old plugin may do.
* Flatpak permissions re-checked against the manifest: network, IPC, Wayland/X11 fallback, DRI, PulseAudio, Documents, `/run/media`,
  `xdg-run/gvfs` and `gvfsd`, `org.gtk.vfs.*`; no home/host/all-devices/session-bus/ssh-agent. Guarded by `release_consistency::
  the_flatpak_manifest_stays_minimal`, `desktop_integration` and `release-check.sh`. `--share=network` and `/run/media` are the
  widest and are needed (see `docs/packaging-notes.md`).
* Release pipeline: the release workflow builds with `--locked`, runs `release-check.sh` first, never pushes tags, and publishes
  `SHA256SUMS`. Artefacts are not signed (P2 item 2 stays open). Workflows have never run on GitHub.

### 2026-11-20: Sync UX, KOReader plugin and wave-6 regressions

Per-change checklist (§8) for the wireless sync and editor fixes in the final wave:

- **Untrusted bytes?** Annotation JSON from `/bookx` is still parsed by the existing size-capped readers in
  `bookx-serve::annotation_sync`; the colour merge adds no new parse path. `bookxmd5.lua` hashes only a local password string
  with bounded length; vectors cover 55/56/57-byte and 1000-byte inputs (`koreader-plugin/tests/run.sh`).
- **Path from a file or the network?** No new path join. The plugin installer copies a fixed list of seven files into KOReader's
  `plugins` directory; it does not use a path supplied by a file or the network.
- **Executes something?** No shell or `PATH` lookup added. The plugin's KOReader-facing callbacks are wrapped in `pcall` so a
  malformed settings file or dialog error cannot become a device crash; the error reporter itself is fail-safe.
- **Listener or user-supplied URL?** No new listener. `/bookx` replaces `/kosync` with no alias; the server's existing auth and
  loopback defaults are unchanged. The plugin's server URL comes from the device's own settings form.
- **New dependency?** None. `bookxmd5.lua` is original, dependency-free Lua (MIT, listed in `NOTICE.md`); it replaces the
  optional KOReader `ffi/sha2` module so a missing FFI library cannot panic.
- **Secret?** Still only the one-way hash in the plugin settings; the plaintext password is never stored, sent or logged, and an
  empty password field means “keep the saved hash”. No secret appears in the new tests.
- **Widens a capability?** No. The sync plugin is unchanged in scope; the UI edits only configuration.
- **Regression tests?** `docs/bugs.md` rows 17–21: plugin exceptions and MD5, device colour preservation, preview follow race,
  external-editor events, and the virtual Contents list scroll. Each has a test that fails without its fix.

### 2026-11-21: incremental backup repository with book files (D9)

Checklist (§8) for `crates/bookx-backup/src/repo/`, `bookx-serve` streaming WebDAV, `bookx-cli backup`; the full text with
test names is in `docs/backup-notes.md` (D9).

* **Untrusted bytes:** repository config, manifests, journal records, blobs and WebDAV answers; budgets and bad-input tests
  as listed there (manifest 128 MiB / 1 000 000 files, bounded blob reads, Argon2 limits, no decompression).
* **Paths:** manifest paths validated twice (`validate_rel`), restored component by component without following links,
  temp-name-then-rename; repository paths limited to `[A-Za-z0-9._-]`, three segments.
* **Executes something:** no. **Listener / URL:** no listener; user-typed WebDAV address as before.
* **New dependency:** `hmac`, `subtle`, `zeroize` (already in the lock file). **Secret:** passphrase from the keyring only,
  zeroized keys, never in state/logs/manifests.
* **Capability:** Bookx now copies book files to user-chosen places and can write book files into a chosen folder on
  restore; the capability statement above still needs updating and a second reviewer.
* **Regression tests:** `a_hostile_manifest_cannot_write_outside_the_target`, `a_link_in_the_target_is_never_followed_on_restore`,
  `an_old_snapshot_renamed_to_look_new_is_refused`, `tampered_truncated_and_missing_blobs_are_caught_for_both_kinds_of_place`.


## 11. GitHub settings and ownership (applied 2026-11-21)

Applied with the `gh` CLI as `adhadse` (admin on `adhadse/Bookx`); branch protection and code were not touched.

| Setting | State | Command |
|---|---|---|
| Private vulnerability reporting | enabled | `gh api -X PUT repos/adhadse/Bookx/private-vulnerability-reporting` |
| `security` label | created (`#B60205`) | `gh label create security --color B60205 --description "Security issue or hardening (advisories go through private reporting)" -R adhadse/Bookx` |
| Dependabot alerts | enabled | `gh api -X PUT repos/adhadse/Bookx/vulnerability-alerts` |
| Dependabot security updates | enabled | `gh api -X PUT repos/adhadse/Bookx/automated-security-fixes` |
| Secret scanning and push protection | enabled | `gh api -X PATCH repos/adhadse/Bookx` with `{"security_and_analysis":{"secret_scanning":{"status":"enabled"},"secret_scanning_push_protection":{"status":"enabled"}}}` |
| Advisory owner | **@adhadse** (repository owner), named in `SECURITY.md` | |

Not enabled (not available on this plan or not wanted): secret-scanning validity checks and non-provider patterns; code
scanning (CodeQL) is a possible next step. To switch a setting on by hand: repository **Settings → Code security**. To check:
`gh api repos/adhadse/Bookx --jq .security_and_analysis` and `gh api repos/adhadse/Bookx/private-vulnerability-reporting`.

## 12. Fuzzing and hostile inputs

* `fuzz/` is its own Cargo workspace (excluded from the main one, so `cargo test --workspace` never builds it). Targets:
  `epub`, `formats` (all readers incl. PDF; first byte picks the extension), `html`, `css`, `wire` (annotation JSON, KOSync routes,
  Host check), `lua` (KOReader sidecar), `backup` (`.bookxbackup` header, manifest JSON, paths), `plugin` (manifest and wasm),
  `comic` (page images), `pdf`, `url` (link gate, host and origin checks, blocked addresses).
* With nightly and `cargo install cargo-fuzz`: `cargo +nightly fuzz run css`. Without them, the targets are replay programs and
  compile-check on stable: `cargo check --manifest-path fuzz/Cargo.toml --no-default-features`;
  `cargo run --manifest-path fuzz/Cargo.toml --no-default-features --bin css -- fuzz/corpus/css`. Seeds are under `fuzz/corpus/`
  (about 100 KB; keep under 200 KB). `fuzz/README.md` has the commands. No libFuzzer run was possible on the machine that wrote
  this (no `cargo-fuzz`), so the targets have only been replayed on their seeds.
* Deterministic corpus tests (run in `cargo test`, about 30 s together, no network): `bookx-formats/tests/evil_inputs.rs`
  (garbage and magic prefixes for every extension, truncation of valid files, XML entity bombs, XXE, nesting, RTF braces,
  zip names, zip bombs, entry-count floods, lying EOCD and sizes, overlapping entries, MOBI size lies, image bombs, PDF loops),
  `bookx-core/tests/evil_epub.rs` (nesting, floods, zip layouts, OPF), `bookx-text/tests/evil_css.rs`,
  `bookx-serve/tests/evil_wire.rs`, `bookx-backup/tests/evil_backup.rs`, `bookx-plugin/tests/evil_plugin.rs`,
  `bookx-comic/tests/evil_images.rs`. They found three real bugs (G14) and two limits worth tightening (G15, plugin permissions).
* Not covered yet: the Bookx sync server under network-level fuzzing (the HTTP layer is hyper), `bookx-audio` tag parsers (they have
  their own prefix/bit-flip tests), `bookx-store` (SQLite import of a hostile Calibre `metadata.db`), `bookx-lookup` StarDict, and a
  memory ceiling for the evil tests (time is bounded, RSS is not). The 512 MiB `Archive::MAX_MEMBER` bomb is not run in tests because it
  needs that much memory; the budgets are tested with the explicit limits of `read_zip_limited`.

## 13. Release signing and key custody (decision 2026-11-21)

**Decision: Sigstore cosign, keyless, from GitHub Actions; plus GitHub build-provenance attestations. No long-lived key exists.**

* Why: a signing key held by one person is the most likely thing to leak or be lost; keyless signing ties a signature to the
  identity of the workflow (`https://github.com/adhadse/Bookx/.github/workflows/release.yml@refs/tags/v…`) and records it in the
  public Rekor transparency log. Nothing to rotate, back up or protect. Cost: verifying needs `cosign` (or `gh`) and the signatures only prove
  "built by this workflow for a tag", not that the tag's code is good; a compromised repository account or workflow can still sign.
* **Key custody: none.** There is no private key, no secret in GitHub, no hardware token. The only trust anchors are GitHub's OIDC
  issuer, Sigstore's Fulcio/Rekor, and the repository's tag protection (the owner pushes tags; branch protection was left alone).
* What `release.yml` does (publish job, never run yet): `SHA256SUMS` of every file, `actions/attest-build-provenance` over
  `dist/*`, `cosign sign-blob --yes --bundle FILE.sigstore.json FILE` for every file including `SHA256SUMS`, then `cosign verify-blob`
  with the identity regexp above, then the GitHub release. `src/release_consistency.rs` checks that these steps stay in the file.
* Windows and macOS files (decision R6 to R10 in `docs/port-release-notes.md`): built by `package-desktop.yml` with read-only permissions; Authenticode and
  Developer ID signing use secrets only in guarded steps that exist only for a version tag (`sign: true`), and never in a dry run; `publish` is the only job
  with `id-token`, and it signs these files with cosign like all others.
* User steps: wiki `install.md`, "Verify your download" (`sha256sum -c`, `cosign verify-blob`, `gh attestation verify`).
* Open: SBOM (`cargo cyclonedx`) next to the tarball; pin third-party actions by commit SHA (Dependabot keeps them current);
  verify the Flatpak build provenance; reproducible binaries; first real run and a check that the verify step passes
  with the installed cosign version (`cosign-installer@v3` installs the latest 2.x/3.x; the `--bundle` form works in both).

### 2026-11-29: Deep Check (`bookx-probe`, `bookx-cli check --deep`)

Runs a third-party program on untrusted EPUBs and downloads a binary. Severity when used: S2 (user-started, local; the program is KOReader
itself, which the book would meet on the device anyway). Checklist:

* **Untrusted bytes:** the EPUB through `Archive` (existing member/total/count limits) and the new scanners (`split_css`, reference regexes,
  roxmltree). `tests/evil_epub.rs`: not a zip, truncated zip, a 600 MB zip bomb, traversal and absolute member names, a 20 000-item manifest, 400
  real parts under a probe budget, 200 000 CSS rules, unclosed markup, control characters, odd member names. The KOReader archive: pinned SHA-256
  and size before anything is unpacked; tar entries only regular files and directories below `lib/koreader/`, normal path components, caps (20 000
  entries, 200 MB per file, 500 MB total); `install::tests::hostile_archives_are_neutralised`.
* **Path from a file or the network:** archive member names are never used as file-system paths; the engine gets one copy of the book in its
  own folder (`ko-<pid>-<n>/`), deleted afterwards. Install paths are built from the pinned version string.
* **Executes something:** yes, `luajit` of the pinned KOReader, `bwrap` and `prlimit` from fixed `/usr/bin`-style directories (never `PATH`), no
  shell, argv built from our own paths, environment built from scratch, stdin `/dev/null`, output capped. Cleanup guaranteed by process-group
  SIGKILL before reaping and (with bubblewrap) the PID namespace; `runner::tests` (tree, stragglers, cancel, caps, escaped `setsid` process under
  bubblewrap) and `koreader_e2e` (100 real timeouts, no process or folder left).
* **Listener or user URL:** none. One fixed download, https only, host allow-list also after redirects (`fetch::host_allowed`).
* **New dependency:** `lzma-rs` 0.3 (MIT, pure Rust; `crc`, `crc-catalog`, `byteorder`, `log`), `rustix` feature `process` (already a
  dependency), `tar`, `ureq`, `sha2` (already used). `build-aux/cargo-sources.json` regenerated. No asset shipped, so no `NOTICE.md` entry.
* **Secret:** none.
* **Widens a capability:** yes, Bookx now starts a downloaded third-party program. The row "Deep Check engine" above is the capability
  statement; it needs a second reviewer. Residual risk without bubblewrap: KOReader runs with the user's rights and network (it would have to be
  exploited by the book to misuse them).
* **Regression test:** new feature; the failing-before tests are the real hang (`the_whole_chain_finds_the_font…`) and the survivors checks.


### 2026-11-30: Audiobookshelf-compatible API, step 6 (Socket.IO, archive download, public track), issue #64

**Untrusted input / listener / secret.** New attack surface on the existing library listener (no new port).

* *WebSocket and Engine.IO/Socket.IO parsing (`ws.rs`, `abs/socketio.rs`):* hand-written; the client frame must be masked, text only, 1 MiB per message
  (the length is checked from the header, before a byte of payload is buffered), continuation frames reassembled up to the same cap, control frames at most
  125 bytes, UTF-8 checked, 200 messages per 10 s, 20 malformed Socket.IO packets then close. Tests: `ws::tests` (every byte split of valid frames, every
  violation), `tests/abs_socket.rs` (handshake, close codes, flood, limits), `tests/evil_ws.rs` (random bytes after the handshake, random frames and packets,
  truncated and malformed upgrades, random polling sids and bodies; the server stays up and answers `/ping`).
* *Who may connect:* the upgrade goes through the host guard (a wrong `Host` is 403) and refuses a request with an `Origin` that is not the host (a web page
  of another site cannot open the socket). The socket authenticates by access token within 10 s or is closed; 4 sockets per account, 16 unauthenticated in all
  (`503` beyond), 256 polling sessions. A refresh token and an expired token are `auth_failed`. A bad token costs the same as a bad `Authorization` (it is
  not counted twice in the failed-login throttle, since the check does not pass the HTTP layer; the 10-second window and the 20-packet cap bound guessing per
  socket, the 16-socket cap bounds the number of sockets).
* *What leaves:* only events for the account that owns the socket (`Pushed.user == socket user`, tested with a second account). `user_updated` carries the
  socket's own access token (as Audiobookshelf does) and the account's progress and bookmarks, nothing of another account.
* *Shutdown:* sockets get a `stop` signal and close with 1001; `Server::shutdown` does not wait for them.
* *Archive download (`zipstream.rs`):* the names come from the catalogue (`rel_path`) and are checked again (no `..`, `.`, leading `/`, backslash or NUL, 512
  bytes); tracks are opened through `open_contained` and must still match size and mtime; at most 2000 files; no zip64 so 4 GiB per file and in all, over that
  is `413` before a byte is sent; the archive length is exact before the first byte, the CRC is computed while streaming (no second read, no temp file, memory
  is one 64 KiB chunk); counted as one transfer of the account (the same guard as a file).
* *Public track (`/public/session/:id/track/:index`):* no login, so the credential is the session id (a v4 UUID, 122 bits, only valid while the session is open
  and idle ones are dropped after 24 h); it serves only that session's tracks, the same file rules as `file/:ino`, counted against the session owner. Because the id can be in a URL
  that an app logs, it is a bearer secret as long as the session is open; closing the session (the app does at the end of listening) ends it.
* *No new dependency, no `unsafe`, no process.* `tests/abs_source_rules.rs` still passes and also checks that the single-file and the archive route open tracks only through the one helper.
* *Scan routes:* do nothing (Bookx owns the files); they answer only for a library or item the account may see.

### 2026-12-01: Audiobookshelf-compatible API, step 8 (e-book of a linked audiobook, KOReader bridge), issue #64

**Widens a capability, off by default** (`abs_linked`, `--abs-linked`): with it on, the e-book file of a book that has an audiobook linked is sent to the logged-in apps, and
the audio of a *linked* folder (a folder anywhere on the disk that the user linked) is served as well, not only imported audiobooks.

* *Path:* the e-book is opened with `open_contained` inside the library folder from the catalogue's relative path, never from the request; size and mtime must still match
  (a changed file is 404); the same per-account transfer counter and the same `Range` rules as the audio; the file id in the URL must be the item's own (a hash of the item,
  path, size and time). A linked audio folder is opened inside *its own* root, as before for imported books. `tests/abs_source_rules.rs` still passes.
* *Untrusted input:* `ebookProgress` is a number in 0 to 1 (anything else is ignored); `ebookLocation` is an opaque string kept per account in memory, at most 2000 bytes, at most
  20 000 entries (a full table drops another entry), never parsed, never written to disk or a log, returned only to the account that sent it.
* *Parsing of the e-book:* the catalogue build opens the EPUB to read the chapter titles and sizes (the same code as *Continue in audiobook*, `OpenBook`); a file that does not
  open gives a plain share of the book. That happens once per catalogue build (cached 30 s), by the user's own library files.
* *Privacy:* nothing new leaves unless the user switched it on; the apps get titles, authors and files they could not see before.
* *Dependencies:* none. CI downloads the plugin audiobookshelfbridge at a pinned commit for the real-client test.

### 2026-12-01: Audiobookshelf-compatible API, step 9 (playlists, e-book places, token commands, schema v12), issue #64

**User data and a schema change.** Schema v12 adds `abs_playlist`, `abs_playlist_book` and `audio_ebook_place`; the update copies the database first (`.pre-v11-`), runs in one transaction, is verified
afterwards, and `tests/playlists_migration.rs` is the data-loss test (every older row, book and text index counted before and after; a failing update rolled back; a library from a newer Bookx refused).

* *Untrusted input:* playlist names (200 bytes, cut), descriptions (2000, cut), book lists (2000, an item id must resolve to a book the account may see), JSON bodies of any shape (only objects and arrays of the
  expected form are read; the others are `400`); `ebookLocation` (opaque, 2000 bytes, 5000 per account, stored by bound parameter only, never parsed or logged).
* *Authorization:* every playlist route is keyed by the account name: another account's id is `404`, not `403` (no existence oracle); a book an account may not see cannot be added, and is not shown if the
  account's collections change later. `tests/abs_playlists.rs::a_playlist_belongs_to_its_account...`.
* *No foreign keys to books:* removing a book never removes a list; a playlist is written whole in one transaction.
* *Command line:* `abs tokens` opens the library database like the other commands; it prints ids, accounts and device names, **never the hash**; `revoke` needs a token id, a family, `--user` or `--all` (nothing
  given is an error, not "everything").
* *Options:* `--abs-max-streams` is bounded (1 to 64) and `--abs-compat-version` is three numbers; both are refused before the server starts. They change what is told to apps and how many transfers an account may
  open; they open no port and do not change authentication.
* *No new dependency.*

### 2026-12-01: listening statistics in the database and the session screens (step 9b), issue #64

**User data and a schema change** (v13; copy first, one transaction, verified: `bookx-store/tests/stats_migration.rs` is the data-loss test: books, text index, listening places, bookmarks, playlists and e-book places of a real v12 library
are counted before and after, and a failing update rolls back).

* *Untrusted input:* `listening.json` is a file written by an older Bookx, but a copied library or a synced folder can bring any file: it is parsed with the same size-free `serde_json` as before, **never trusted**: a row that
  ends before it starts, has a non-finite position, an over-long book id or a date that is not `YYYY-MM-DD` makes the import fail as a whole (nothing written, the file kept); an unreadable file is moved aside, never deleted or overwritten;
  the settings text is bounded (4096 bytes) and an invalid one is replaced by the defaults.
* *Deleting:* the import renames, never removes; a second file is renamed with a number, so no earlier backup is overwritten.
* *Server:* `listening-sessions` and `listening-stats` read only the asking account's rows (`audio_session` keyed by the account), skip books the account may not see, cap the page size at 100 and the stats at the newest 5000
  sessions, and put no address of an app in the answer. No new route is writable.
* *No new dependency* (`bookx-audiobooks` depends on `bookx-lookup`, already a workspace crate).

### 2026-12-02: covers without a login and `user.token` (first report from phones), issue #64

**Widens a capability, as the real server does.** `GET /api/items/:id/cover` no longer needs a login: Audiobookshelf 2.38.0 answers it without any token (recorded), and the official app,
Voice and Storii ask for covers that way (their image loaders send no token); a cover that needs a login is a missing cover in them.

* *What it exposes:* the cover picture of an item to whoever has the item's id. The ids are derived from the library's secret (`ids::derive`), not from the book number or the title, and no list of them can be had without a
  login, so they have to be known; an unknown id and an item without a cover are both `404`. An account that may not see a book (limited to collections) can still have its **cover** fetched by someone who has its id;
  nothing else of the book (files, details, progress) is reachable. `tests/abs_cover_clients.rs::the_cover_of_a_book_an_account_may_not_see...` says so.
* *Path and size:* unchanged: the file is the one the catalogue names, opened inside the library folder, image types only (by their first bytes), streamed, one range. No query parameter is read (`width`, `format`, `raw`, `ts`, `token`).
* *Throttle:* a request without a token is not a failed login, so a home screen of covers cannot lock the address out of logging in (`asking_for_covers_without_a_token_never_counts...`).
* *`user.token`:* a client that is not using the permanent token an account was allowed gets a fixed text that is no credential in `user.token`; it can no longer be mistaken for the access token. Nothing secret is added or removed.
* *Diagnostics:* every refusal (401/403) is kept with a fixed reason word (`WHYS` in `abs/mod.rs`); the word travels in an internal header that the request hook takes off before the answer leaves, so a client never sees it
  (`a_refusal_says_why_to_the_diagnostics_and_never_to_the_client`). No token, name, id or path is recorded.

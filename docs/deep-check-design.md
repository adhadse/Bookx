# Deep Check: design, experiments, numbers

Internal notes (not for the wiki; the user page is `wiki/docs/deep-check.md`).

Status: phase A shipped in the first PR | Last reviewed: 2026-11-29 | Owner: Deep Check track

## Contents

- [The idea](#the-idea)
- [Phases](#phases)
- [1. What was tried to run crengine without a screen](#1-what-was-tried-to-run-crengine-without-a-screen)
- [2. The probe](#2-the-probe)
- [3. Why not the full reader.lua, and the "Restoring user input handling" line](#3-why-not-the-full-readerlua-and-the-restoring-user-input-handling-line)
- [4. Reproducing the owner's failure: what worked and what did not](#4-reproducing-the-owners-failure-what-worked-and-what-did-not)
- [5. The watchdog and what it guarantees](#5-the-watchdog-and-what-it-guarantees)
- [6. Numbers](#6-numbers)
- [7. The search](#7-the-search)
- [8. Getting KOReader onto the machine](#8-getting-koreader-onto-the-machine)
- [9. Results, cache and signatures](#9-results-cache-and-signatures)
- [10. Security notes (docs/security.md §8)](#10-security-notes-docssecuritymd-8)
- [11. Not verified](#11-not-verified)
- [12. Questions for the owner](#12-questions-for-the-owner)

## The idea

An EPUB opened fine in Bookx and hung KOReader on a Kobo (a font, `RMDEVA.OTF`, referenced from `page_styles.css`
line 5). Bookx should find out **before sending** whether a book is trouble for the reader that will open it, and say
why. The approach: open the book in the real engine (crengine, inside KOReader) in a subprocess with a hard deadline;
when that fails, shrink the book (delta debugging) until the failure disappears; report the part that matters, offer a
repaired copy and test it on the same engine. Cache by file hash and engine version; turn findings into cheap rules.

The crate is `crates/bookx-probe` (GTK-free, `#![forbid(unsafe_code)]`). The command is `bookx-cli check --deep`.

## Phases

| Phase | What | Status |
|---|---|---|
| **A** | research, this document, `bookx-probe`, `check --deep`, wiki page, tests | this PR |
| **B** | Send to device. State of `main` (2026-11-29, after #85/#86/#88): the hook is `src/ui/preflight.rs` (`show(...)`, called from `src/ui/devices.rs` when sending, and from `src/ui/library.rs` for *Check Before Sending…* and send-by-mail); its logic is `src/preflight.rs` (`BookReport`, `Dest`, `Level`, one-click fixes). Deep Check becomes one more *report line* per book there (a `Level::Warning` or `Level::Error` with a *Fix* that applies the repaired copy), computed on the same background `jobs()` thread, with progress and Cancel. Needs: an `Option<Report>` source (cache first: instant), a Preferences group (*Deep Check*: run on import / on send / never; engine download, size, *Delete the downloaded engine*), a counts-only item in the diagnostic report, mockups and Broadway scenarios with `BOOKX_PROBE_ENGINE=mock` (the env is not read yet; add it to the CLI's `make_engine` and the app glue). Kobo books now go to the top level of the drive and the folder setting is `Folder on the device` (#88): deep check does not depend on the destination folder, only on the engine, so the preflight needs no change for it; the *Send the repaired copy* choice must send the repaired file under the original file name. KOReader-based engines say nothing about Nickel: for a Kobo with Nickel the line says "KOReader only". | next, after #90 is merged |
| **C** | Store: `probe_result` and `probe_signature` tables with a numbered migration. **Schema is v11 on main now** (`bookx-store` `SCHEMA_VERSION`, taken by the audiobooks work), so this is **v12**; check `git log origin/main` again before writing it. The JSON-file stores of phase A are replaced behind the same traits (`ResultStore`, `SignatureStore`); import the JSON files once. Instant rule warnings from signatures also in the editor's checks. | after B |
| **D** | KOReader plugin feedback: `koreader-plugin/` reports "opened but input never restored" (the `Restoring user input handling` line is the right on-device signal, see §3) to the Bookx sync server (`crates/bookx-serve`, opt-in, privacy first), shown in the report and turned into signatures. | after C |

What phase A already contains of B-D: the traits `ResultStore` and `SignatureStore` with JSON-file implementations in
the cache folder, and an instant warning in the plain `check` from stored signatures.

## 1. What was tried to run crengine without a screen

KOReader 2026.07.1 (`koreader-linux-x86_64-v2026.07.1.tar.xz`, 30 144 476 bytes, 94 MB unpacked,
SHA-256 `299aadb28147a25e9432ced1214ea444a4184393b5ae97cf42402c8a61b1a1b0`, taken from the `digest` GitHub shows for the
release asset; it needs glibc >= 2.35). The archive contains `bin/koreader` (a shell script) and `lib/koreader/` with a
`luajit` binary, the Lua `frontend/` and `common/` trees and the native libraries (`libs/libkoreader-cre.so` is
crengine, `libs/libfreetype.so.6`, `libs/libharfbuzz.so.0`).

| Option | Result |
|---|---|
| **A. KOReader's own `luajit` + its `frontend` modules, no UI** (`DocumentRegistry:openDocument`, `render`, `getPageCount`, `drawCurrentView`), `SDL_VIDEODRIVER=dummy` | **chosen.** 0.09 s for a 14-page book, 0.29 s for a 165-page book (72 pages drawn), 50 MB RSS, no display needed, exits by itself with a verdict. It uses the very crengine and FreeType of the device build. |
| B. `reader.lua` of the emulator build with `SDL_VIDEODRIVER=dummy` | works headless (no `xvfb-run` needed, and there is none on this machine), logs "Restoring user input handling" after 0.41 s, but never exits by itself, and the line comes **before** the first page is painted (§3). Kept as a possible later `--full-ui` confirmation, not used. |
| C. `xvfb-run reader.lua` | not needed: SDL3's `dummy` video driver is enough. |
| D. a standalone `cr3` / crengine build | would need a build toolchain and would not be the code KOReader runs. Not tried. |
| E. Kobo's Nickel | there is no desktop Nickel and no way to run it. **Nothing in Deep Check says anything about Nickel.** Rule-based checks (and a FreeType font test) are the only options there and are not part of phase A. |
| F. `kepubify`, other converters | convert, they do not render. Not relevant. |

Details of A: the script (`crates/bookx-probe/src/probe.lua`) is written to the probe's own folder and run as
`luajit probe.lua book.epub` with the KOReader folder as the working directory (its Lua code and `ffi.load` use relative
paths). `KO_MULTIUSER=1` and `HOME` pointing into the probe folder put every file KOReader writes (settings, the font
list cache, `cr3cache`) there, so the install folder can be read-only. It sets the two switches the reader's defaults
have on (publisher style sheet, embedded fonts), opens, renders, reads the page count and **draws** the first 40 pages
and a spread of about 40 more over the rest: FreeType only loads glyph outlines when a page is painted, and that is
where the failure of §4 happens (pagination alone does not trigger it).

## 2. The probe

Verdict of one probe (`Outcome`):

| Outcome | When |
|---|---|
| `Ok { pages, ms }` | exit 0 and the line `PROBE ok pages=N` |
| `Timeout { ms }` | the deadline passed (or `RLIMIT_CPU` fired: SIGXCPU) |
| `Crash { signal, code, detail }` | killed by a signal, or any non-zero exit (including a Lua error, "could not open") |
| `Slow { ms, baseline_ms }` | `Ok`, but longer than `max(2500 ms, 5 x (150 ms + 400 ms per MB))`; the numbers come from §6 |
| `Unavailable { reason }` | not installed, offline, unsupported machine, cancelled: says nothing about the book |

`Slow` is decided by the caller from the time (`SlowPolicy`), not by the engine. During the search a probe's deadline is
capped at the slow threshold of the copy (plus 0.5 s): anything slower counts as a failure anyway, so waiting for a
hang to run into 12 s every time would only cost minutes.

## 3. Why not the full reader.lua, and the "Restoring user input handling" line

The owner suggested watching KOReader's log for `Restoring user input handling` after opening the file. Measured with
`reader.lua` under `SDL_VIDEODRIVER=dummy`: the line appears **0.41-0.46 s** after start for every one of the 38 test
books, including the book whose font hangs the renderer forever (§4). It is logged when the UI finishes starting, before
the first page of the book is painted; the paint then happens in the UI loop. So the line proves "KOReader started and
the reader opened the file", not "the book can be read". The headless probe draws pages itself and is therefore the
deterministic verdict. The line is still the right signal for the **on-device** report of phase D (the plugin can see
"opened, but input never came back"), where the whole UI exists.

## 4. Reproducing the owner's failure: what worked and what did not

**Could not reproduce** the owner's actual book (`RMDEVA.OTF` is not available to me) and **did not** reproduce a hang
with any of these, all embedded in an EPUB with an `@font-face` and used by the text (Latin and, for a Lohit
Devanagari font, Hindi text), probed with the headless probe and with the full `reader.lua`:

| Font corruption | Result with KOReader 2026.07.1 |
|---|---|
| truncated at 50 % (OTF, TTF) | opens; `FT_New_Memory_Face failed: 0x93`, font ignored |
| zero-length file, an HTML page named `.otf`, 120 MB of padding | opens; "document font ignored: file too small / too big" |
| `maxp.numGlyphs` = 65535, `loca` garbage, `cmap` all 0xFF, `hhea.numberOfHMetrics` huge | opens, fallback font |
| `CFF` table half overwritten with garbage | opens; **page count changes** (5 vs 14): the font is used and is broken, no hang |
| composite glyphs that reference each other (depth 255, every glyph two components of the next) | opens; **0.79 s instead of 0.1 s** (FreeType guards recursion) |
| `fpgm` / `prep` replaced by an endless `JMPR` loop (TrueType bytecode) | opens (FreeType's opcode limit) |
| `GSUB` / `GPOS` filled with 0xFF, zeros or noise; Devanagari text | opens (HarfBuzz limits) |
| `cmap` format 12 with 1.5 million groups; TTC with 5000 faces | opens (0.13 s / 0.37 s) |

**Reproduced a real hang** with a *CFF subroutine bomb*: an OpenType/CFF font (like `RMDEVA.OTF` is, an `.OTF`) whose
glyph outline program calls a global subroutine that calls the next one `fan` times, `depth` levels deep. FreeType (in
KOReader's bundle) limits the nesting depth but not the number of calls, so one glyph costs `fan^depth` calls.
Generated by `bookx_editing::testfont::tiny_otf_subr_bomb(fan, depth)` (a 900-byte font) and, for the first experiment, with
fontTools on Montserrat Bold:

| fan x depth | Probe time (draws a page with the glyphs) |
|---|---|
| 3 x 9, 4 x 9 | 0.10 s, 0.14 s (the same book without the bomb: 0.09 s) |
| 5 x 9 | 0.37 s (4 x) |
| 6 x 9 | **killed by the 30 s deadline** |
| 8 x 9, 100 x 9 | killed by the deadline; pagination finished, the hang is in `drawCurrentView` |

Important detail: **pagination finishes**, the process hangs when the first page with a glyph of the bad font is
*painted*. A "does it open and paginate" check would have said OK; the probe has to draw pages. This is a
*class* of failure ("an outline program that costs unbounded time"), plausible for a CFF `.OTF` and the symptom the
owner saw (the reader stops answering, one core at 100 %), but it is **not proof** that this is what `RMDEVA.OTF` does.
Whether it is can only be told with that file: `bookx-cli check --deep` on the real book will say, and either way
bisection will name the font.

Not reproduced: a *crash* by a book (the crash path is covered by a fake engine and by shell scripts that kill themselves
with SIGSEGV; an earlier ad-hoc run of the probe on a non-book text file named `version.log` segfaulted crengine once, not
investigated). The generated books are in `bookx_probe::testgen` and `cargo run -p bookx-probe --example demo_books -- DIR`.

## 5. The watchdog and what it guarantees

`runner::run` runs one program:

- **No shell**, absolute program path, **scrubbed environment** built from scratch (`HOME`, `KO_MULTIUSER`, `LC_ALL`,
  `SDL_*`, `PATH`), no inherited file descriptors but pipes, stdin is `/dev/null`.
- Own **process group** (`Command::process_group(0)`, safe Rust); on deadline, cancel, or **normal exit** the whole group
  gets SIGKILL (`rustix::process::kill_process_group`) *before* the child is reaped (the exit is detected with `waitid`
  and `WNOWAIT`, so the group id cannot be reused in between). Stragglers that outlive their parent are killed too.
- With **bubblewrap** (`/usr/bin/bwrap`, used only when a self-test shows it can create namespaces):
  `--unshare-all --die-with-parent --new-session`, the file system read-only, `/home`, `/root`, `/tmp`, `/run` replaced by
  empty tmpfs, KOReader's folder bound read-only, the probe's own folder the only writable place. Killing `bwrap` kills the
  PID namespace's init and with it every process inside, **even one that called `setsid`** (tested).
  Measured inside: the network has only `lo`; writing to `/usr` gives "Read-only file system"; `/home` is empty.
- **`prlimit`** (`/usr/bin/prlimit`): address space 3 GiB (KOReader ran the 165-page book with 50 MB RSS and still
  worked at 256 MB of address space), CPU 60 s, open files 512, file size 64 MiB, no core files.
- **Output** is read through bounded buffers (64 KB each of stdout and stderr, the rest discarded, never stored).
- Probes work on **copies** only: the engine copies the book into its own folder, which is deleted afterwards.

What this does **not** guarantee: without bubblewrap (a Flatpak, a system without user namespaces) only the process group,
the limits and the scrubbed environment remain: the engine could reach the network and read the user's files (it would
have to be exploited to do so; it is KOReader running a book). The report says so (`isolation_note`). A process that
leaves the process group *and* is not in a namespace would survive a kill: KOReader does not do that. `RLIMIT_AS` does
not bound memory exactly (shared mappings count); there is no cgroup memory limit.

**Orphans:** `koreader_e2e::many_probes_leave_no_processes_and_no_folders` starts probes that all hit the deadline and
then scans `/proc` for any process whose command line contains the probe folder, and checks the folder is gone. With
`BOOKX_PROBE_LONG=1` it does 100 runs. Result: **100 runs, 100 deadlines, 100.4 s, no process left and no folder left** (bubblewrap on); a second test does 8 runs with
`Isolation::Off` (process group only) with the same result.

## 6. Numbers

Machine: 32 threads, NVMe, debug build of Bookx, KOReader 2026.07.1, no sandbox unless said.

| What | Time |
|---|---|
| one probe, 14-page book | 0.09-0.13 s (with bubblewrap and prlimit: 0.13 s) |
| one probe, 165-page book (190 KB) | 0.19-0.29 s, 50 MB RSS |
| probe that hits the deadline | deadline + about 10 ms (process group kill) |
| `bookx-cli check --deep` on a good book (cache cold) | 0.08-0.27 s |
| bad font among a few files (23 probes, 12 s baseline deadline, 4 workers) | 21.7 s |
| bad font among 66 chapters (31 probes) | 37.0 s |
| the same, before probe deadlines were capped at the slow threshold | 30.7 s / 60.9 s |
| download + unpack of KOReader (30 MB (28.7 MiB)) | about 18 s in a debug build (pure-Rust xz decoder) |
| installed size | 94 MB |

The slow baseline (`150 ms + 400 ms/MB`) is the measured scale of an ordinary book; it is an estimate from two books
and a generated one, not a calibrated median per size. `SlowPolicy` is a struct so the numbers can be tuned without
touching the search.

## 7. The search

`diagnose()` (`crates/bookx-probe/src/diagnose.rs`):

1. **Baseline** probe with the full deadline. `Ok` -> done in one probe. `Unavailable` -> report that.
2. **Confirm** the failure by opening the unmodified book again. If it passes this time the finding is **flaky**: no
   culprit is named.
3. **Stage A, kinds.** Blank out every font, every image, every stylesheet, every chapter, ... one kind at a time (all in
   parallel). Kinds whose blanking makes the failure disappear are the ones that matter. If no single kind does, a ddmin
   over the kinds finds the smallest combination; if blanking *everything* still fails the cause is not in a file
   (packing, package file, the engine) and the report says so.
4. **Stage B/C, files.** ddmin over the manifest items of those kinds. "Blanking" is `mutation::neutralise`: the item
   stays but its content becomes the smallest valid file of its kind (1x1 PNG/JPEG/GIF/WebP, empty SVG, empty stylesheet,
   empty chapter, empty font file which crengine ignores). The book stays a valid EPUB, no reference fixing needed.
   Any manifest item can be a candidate; nothing is hard-coded for fonts. Zeller's ddmin returns a 1-minimal set: a bad
   chapter among 66 takes about 2 log2(66) probes, run on a bounded pool, the first failing configuration *in order* is
   taken, so the answer does not depend on the worker count or on timing (tested).
5. **Roles.** Each part of the minimal set is tested alone. The parts whose blanking alone fixes the book are **fixing**; the
   cheapest to lose (font < image < media < other < stylesheet < contents < chapter) is the **primary** culprit, the other fixing
   ones are **alternatives** ("removing style.css would also fix it, but takes more of the book"), the rest is **context**
   ("only shows together with chapter 3"). If none fixes it alone, all of them are primary. In the real-engine test the
   report reads: *"Removing the font OEBPS/fonts/f.otf fixes it, referenced from OEBPS/style.css line 1. Removing
   OEBPS/style.css would also fix it, but takes more of the book with it. It only shows together with OEBPS/x3.xhtml."*
6. **Stage D, inside a file.** For a primary stylesheet or chapter: ddmin over the top-level CSS rules / the elements of
   `<body>` ("this `@font-face` block", "this `<table>` at line 41"). Each piece carries a SHA-256 of its text so the fix only
   applies to the same text.
7. **Fix and re-test.** Typed `FixAction`s (`RemoveFontFace`, `RemoveItem`, `DropSpineItem`, `RemoveCssRule`,
   `RemoveElement`) are applied with `mutation::remove`, which really deletes the item and drops every reference (the
   `@font-face` rule, `url()` declarations, `@import`, `<link>`, `<img>`, `<object>`, `<a href>` keeps its text,
   navigation entries, cover metadata, `fallback` attributes, guide) and is tested to leave `check_book` free of errors.
   The repaired book is probed on the same engine; if it still fails, the search runs again on it (up to 4 rounds: two
   independent bad fonts are both found).
8. A **budget** (`max_probes` default 120, `max_time` 10 min) and a **Cancel** flag stop the search at any point; the
   report says "inconclusive" with the best result so far. `seed != 0` shuffles the candidates deterministically (the answer
   must not change; tested).

Built on `bookx-core` (`Archive`, `OpenBook`, `check_book`, `resolve_href`) and `bookx-editing` (`testepub`/`testfont`
fixtures; the manifest/spine removal is `Package::remove_manifest_item`); there is no second EPUB writer.

## 8. Getting KOReader onto the machine

Not shipped. `install::install(cache_root, release, fetcher, ...)`:

- The release is **pinned in the source** (version, URL, SHA-256, size) for x86_64 and aarch64
  (`koreader-linux-arm64-...`, digest `68b399a9...523a0b`, taken from the same GitHub release). KOReader publishes no
  detached signature; GitHub's per-asset `digest` is the only checksum, and it was copied once from the API at release
  time. Updating the pin is a code change reviewed in a PR.
- The `Fetcher` trait streams to a `.partial` file while hashing; only https and only the hosts `github.com`,
  `objects.githubusercontent.com`, `release-assets.githubusercontent.com`, `github-releases.githubusercontent.com` (also
  after redirects); the size is capped at the pinned size + 1 MB.
- Size or SHA mismatch -> the partial file is deleted and the error says so; it is **never** unpacked or executed.
- Unpacking: pure-Rust xz (`lzma-rs`, MIT) into memory (cap 560 MB), then `tar` entry by entry: only **regular files and
  directories below `lib/koreader/`**, path components must be normal (no `..`, no absolute), symlinks and special files
  skipped, at most 20 000 entries, 200 MB per file, 500 MB total. Executable bit only from the archive's mode.
- Extracted into `<cache>/koreader/.<pid>-<version>.tmp`, then **one `rename`** to `<cache>/koreader/<version>/` with a
  marker file holding the SHA-256. A marker that does not match the pinned hash is not trusted.
- Offline: the error is "cannot reach ... (are you offline?)"; `--no-download` says what to do.
- Where: `~/.cache/bookx/deep-check/koreader/` (CLI: `directories` cache dir; `BOOKX_PROBE_CACHE` overrides; `BOOKX_KOREADER_DIR`
  points at a folder somebody unpacked by hand and skips the download).

### Never shipped, a step of its own (owner requirement, verified)

- **No package contains the engine.** `build-aux/check-no-engine.sh` fails when the Flatpak manifest, the Flathub files, the
  deb/rpm metadata in `Cargo.toml`, the `Makefile`, the AUR/Homebrew/MSYS2/Scoop/winget files or `data/` mention
  `koreader-linux`, `lib/koreader`, `luajit` or the release URL, and (given a directory) when a staged tree has `luajit`,
  `reader.lua`, `libkoreader-*` or anything under `lib/koreader/`. It runs in `release-check.sh` (so in CI) and in
  `tarball.sh` on the staged tree before packing. `crates/bookx-probe/tests/not_bundled.rs` runs it under `cargo test` and checks
  that it really refuses a tree with `luajit`. Bookx's own sync *plugin* (`koreader-plugin/`) is shipped and is not the engine.
- **Nothing downloads by itself.** The only callers of `install()` are `bookx-cli check --deep` (when the engine is missing, and
  `--no-download` forbids it) and `bookx-cli deep-check install-engine`.
- **Explicit commands:** `deep-check install-engine` (progress every 5 MB, Ctrl-C or the stop flag cancels; leftovers of a killed
  download are removed on the next start), `deep-check status` (installed? version, path, size, whether bubblewrap/prlimit are
  there; `--json`), `deep-check uninstall` (deletes `<cache>/koreader/` and reports the size freed).
- **App (phase B), a background job in the Jobs panel** (`src/jobs.rs`, `Hub::start/progress/log/finish/cancel`, `CancelToken`):
  a new `Kind::Engine` ("Deep Check engine", verb "Downloading", icon e.g. `folder-download-symbolic`) with two stages shown
  in the detail line: *Downloading KOReader · 12 of 30.1 MB* (fraction from the `Fetcher` progress callback) and *Unpacking*
  (no fraction). The worker thread calls `bookx_probe::install::install` with a `Cancel::from_flag` tied to the job's
  `CancelToken` (cancel = *Cancel* in the panel; the partial file is deleted). Failure (offline, checksum) finishes the job with the
  error text and offers the panel's *Retry* (`set_retry`). It is started (a) by *Preferences → Deep Check → Download the engine*,
  and (b) when a deep check is requested and the engine is missing: the preflight shows "Deep Check needs KOReader (30.1 MB,
  one time) — *Download*" and does **not** start anything before the user presses it; offline mode refuses the job. The deep check
  itself is another job (`Kind::Engine`'s sibling `Kind::Check`) with the probe count as progress and *Cancel* mapped to
  `Cancel`. *Delete the downloaded engine* sits next to the download button and shows the size (`installed_size`). The three
  strings and the new kinds go through `tr()` and the four po files.

## 9. Results, cache and signatures

- **Result cache** key: SHA-256 of the book file + engine id + engine version + the options that change a verdict
  (timeout, slow policy). Only finished answers (`Fine`, `Problem`, not flaky, search complete) are stored. Trait
  `ResultStore`; `JsonFileStore` (`results.json`, atomic write, 2000 entries, oldest dropped) and `MemoryStore`.
  **The SQLite table (`probe_result`) comes in phase C with the next schema number.** `--fix` and `--no-cache` bypass it.
- **Signatures** (`signatures.rs`): a font is `sha256 + sfnt type + table list + size`; a CSS rule is its whitespace-
  normalised text; each carries the engine and version. After a `Problem`, `check --deep` stores them
  (`signatures.json`); plain `check` matches a book against them in a few milliseconds (one SHA-256 per font) and prints a
  **warning** ("a OpenType (CFF) font of 912 bytes with 9 tables found earlier by Deep Check: it made koreader hang
  (v2026.07.1)"). A hit is never an error: a newer engine may have fixed it. Chapters are not fingerprinted.
  `SignatureStore` trait; the table `probe_signature` is phase C.

## 10. Security notes (docs/security.md §8)

This feature runs a third-party program on untrusted EPUBs and downloads a binary. The PR description carries the
checklist; the facts:

- Untrusted bytes: the EPUB is parsed by `Archive` (existing limits: member 512 MB, total 2 GB, 200 000 members) and by
  the new text scanners (`split_css`, the reference regexes, roxmltree); `evil_epub.rs` feeds not-a-zip, a zip bomb, traversal
  names, a 20 000-item manifest, 200 000 CSS rules, unclosed markup and control characters. The engine process gets only the
  copy in its own folder; archive member names are never used as file-system paths by this crate (the copy is the zip as bytes).
- Process spawn: absolute paths only (`/usr/bin/bwrap`, `/usr/bin/prlimit`, the installed `luajit`), no shell, no `PATH`
  lookup for a program that matters (`PATH` inside the sandbox is for KOReader's own helpers), environment built from scratch.
- Network: one fixed download (host allow-list, https only), user started, hash-pinned. The engine itself has no network under
  bubblewrap.
- No `unsafe` in the crate (`#![forbid(unsafe_code)]`), no setuid helper.
- Dependency added: `lzma-rs` 0.3 (MIT, pure Rust, `crc`/`byteorder`/`log` transitively), `rustix` (already used) with the
  `process` feature, `tar` and `ureq` (already in the workspace).
- KOReader's code is not audited by us; it is the program the user would run on the device anyway, and runs here unprivileged
  and (with bubblewrap) cut off. The residual risk without bubblewrap is stated in §5.

## 11. Not verified

- The owner's `RMDEVA.OTF` failure itself (§4).
- Anything about **Nickel** or any other reader; **ARM** builds (the pin exists, the code path is the same, never run);
  macOS and Windows (the crate's process code is Unix only; `check --deep` there answers "not available"); **Flatpak** (no
  bubblewrap inside the sandbox, so the fallback of §5 applies; whether `luajit` starts in the runtime was not tested).
- Hangs outside crengine (KOReader's UI, plugins, the device's memory and CPU: a book that takes 3 s here can take a minute on an
  e-reader's CPU; the slow policy is a desktop number).
- That the verdict of the headless probe equals what the device does for every book (settings differ: the probe uses KOReader
  defaults, fonts and embedded-style switches on, a 600x800 view; a user's custom style tweaks are not modelled).
- A cgroup memory limit; `prlimit` is the only memory bound.
- 100 runs of the orphan test were done once on this machine (§5), not in CI (CI has no KOReader unless the e2e test is given
  one; it skips).

## 12. Questions for the owner

1. **CI and the real engine.** The end-to-end tests skip without KOReader. Do you want a CI job that downloads the 30 MB (28.7 MiB)
   archive (cached with `actions/cache`) and runs `koreader_e2e`? It would be the only test that notices a KOReader update
   changing behaviour.
2. **The pinned version.** Pinning means a Bookx release tests against one KOReader. Keep that, or let Bookx also accept a newer
   KOReader the user installed (`BOOKX_KOREADER_DIR` already does)?
3. **Default timeout 12 s** (baseline) and **slow floor 2.5 s**: the desktop is much faster than a Kobo. Should the "slow" verdict
   be scaled for a CPU class (for example 5x for Kobo Clara-class devices)?
4. Can you send me the book with `RMDEVA.OTF` (or just the font and `page_styles.css`)? That settles §4.
5. Without bubblewrap (Flatpak) should the deep check ask once before running, since KOReader then runs without namespaces?

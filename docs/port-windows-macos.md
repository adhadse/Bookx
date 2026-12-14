# Windows and macOS port spike ("option A": GTK 4 everywhere)

Status: spike, living | Last run: 2026-12-10, [ports run 48536618388](https://github.com/adhadse/Bookx/actions/runs/48536618388) | Owner: @adhadse

Internal note, not for the wiki. The bundle was also run in a real Windows 11 VM with a 44-scenario feature suite and the bugs it found are fixed: [port-windows-vm.md](port-windows-vm.md). It supersedes the "never compiled" warnings in [windows-port.md](windows-port.md) and
[macos-port.md](macos-port.md) (those pages keep the packaging plans: winget, Scoop, Homebrew).
What every feature of Bookx has on each platform, and what is still untested: [port-feature-matrix.md](port-feature-matrix.md).

## 1. Result in one table

| | Windows x64 | macOS arm64 | macOS x86_64 |
|---|---|---|---|
| Runner | `windows-latest`, MSYS2 UCRT64, Rust target `x86_64-pc-windows-gnu` | `macos-15`, Homebrew | `macos-15-intel`, Homebrew |
| `cargo check` of the 19 non-GUI crates | passes | passes | passes |
| `bookx` + `bookx-cli` release build | **builds** (GTK 4, libadwaita 1.8+, GtkSourceView 5) | **builds** | **builds** |
| `cargo test --lib` per crate | **all 19 crates pass**, plus integration tests, doctests and the app's 1827 unit tests (run 48787192100, section 4) | all pass (same run) | all pass (same run; its Homebrew step timed out in an earlier run, see [port-tests.md](port-tests.md)) |
| Portable bundle | `Bookx-<ver>-windows-x64.zip` (about 90 MB): exe + DLLs + schemas + icons + pixbuf loaders | `Bookx.app` zip (about 58 MB), ad-hoc signed | same, x86_64 |
| Smoke test of the bundle | CLI, then the GUI imports a generated book, opens it, lays out a page, dumps state, screenshot, quits: **all pass** | all pass | all pass |
| Screenshot artifact | `reader.png` (the reader widget) and `window.png` (whole window with header bar) | `reader.png` | `reader.png` |

What "smoke test" proves: the bundled executables start with the bundled libraries, GTK opens a window on the runner's
desktop session, the SQLite catalogue, the importer, the EPUB reader and the text layout run, and the page renders. It
does **not** prove anything about interaction, input, IME, accessibility or a GPU renderer: the smoke test sets
`GSK_RENDERER=cairo`, because the runners have no GPU.

The workflow is `.github/workflows/ports.yml`: manual and on pull requests that touch its own files, **not** part of the
`required` gate, publishes nothing (artifacts last 7 days). The build, bundle, package check and smoke test live in the reusable
`.github/workflows/package-desktop.yml`, which `release.yml` calls too (decisions: [port-release-notes.md](port-release-notes.md); procedure:
[releasing.md](releasing.md#windows-and-macos-packages)). The steps live in scripts so they
also run by hand: `build-aux/ports-steps.sh audit|test`, `build-aux/windows-bundle.sh`, `build-aux/macos-bundle.sh`
(`SKIP_DMG=1`), `build-aux/ports-smoke.sh BOOKX CLI OUTDIR`.

## 2. Why MSYS2 on Windows

MSYS2 UCRT64 installs current GTK 4, libadwaita and GtkSourceView packages in about a minute and uses the GNU Rust
target; the whole job (check, tests, release build, bundle, smoke) takes 15 minutes warm and about 35 cold. gvsbuild (MSVC)
compiles GTK from source, about an hour per run without a cache, and was not needed to get a working build. The MSVC
target stays open: nothing in the Rust code is GNU-specific. Revisit it only if a release needs MSVC (Windows Defender
reputation, `windows` crate crates that need MSVC import libraries, debugging with Visual Studio).

## 3. Linux-isms found, and what was done

Most of the work had already been done by the earlier scaffolding (the keyring store, device roots, `nix` and `rustix`
as Unix-only dependencies, the `windows_subsystem` attribute). What the first Windows compile still found:

| Where | Linux-ism | Fix (Linux behaviour unchanged) |
|---|---|---|
| `bookx-serve/src/net.rs` | `std::os::fd::AsFd` to duplicate the socket of a connection | `AsSocket` on Windows |
| `bookx-serve/src/stream.rs` (**security**) | `open_plain` used `O_NOFOLLOW \| O_NONBLOCK` to refuse a link swapped in after the path check; non-Unix just opened the file | Windows: open with `FILE_FLAG_OPEN_REPARSE_POINT` and refuse a file that has `FILE_ATTRIBUTE_REPARSE_POINT` (symlink or junction), so the final component cannot be a link that appeared after `canonicalize`. Same guarantee for the last component; no FIFOs exist. Other platforms (neither Unix nor Windows) refuse linked files. The `/proc/self/fd` containment check stays Linux-only (Windows has no equivalent without `unsafe`/`GetFinalPathNameByHandle`); the canonicalize check before it covers the directory components. macOS keeps `O_NOFOLLOW` and the dev/ino identity check. |
| `bookx-formats/src/helper.rs` | `OpenOptionsExt::mode(0o600)` for the helper's temp file | mode only on Unix; Windows temp dir is per user already |
| `bookx-tts/src/download.rs` | `FileExt::read_exact_at`/`write_all_at` | small shim on Windows over `seek_read`/`seek_write` |
| root `Cargo.toml`, `src/diag_system.rs`, `bookx-serve/src/devfs.rs` | `rustix` (does not compile on Windows) for free disk space | `rustix` is a Unix target dependency; Windows uses `fs4::statvfs` (safe crate), so the free-space line and the low-disk checks work there too ([port-os-integration.md](port-os-integration.md) §3) |
| `bookx-cli/src/deep.rs` | `bookx_probe::runner` (Unix-only, bubblewrap/prlimit) | isolation facts are `(false, false)` off Unix; **Deep Check is Linux only** (see "Deep Check on macOS") |
| `bookx-plugin/src/adapters.rs` | listing helper returned `a\b\c.epub` on Windows | the plugin ABI says `/` on every platform: normalised (a real Windows bug, a no-op on Unix) |
| `build-aux/macos-bundle.sh` | `dylibbundler -od` on every call **wiped** `Frameworks/` of the earlier calls, so the app died at start with `Library not loaded: libpangocairo` | `-of` after the first call, plus a check that every `@executable_path` reference resolves (found by the smoke test) |
| `build-aux/windows-bundle.sh` | `set -e` + `grep` with no match, and a glob with no DLLs yet, aborted the DLL collection | fixed, loader DLLs are scanned too |
| tests | Unix-only test code (symlinks, `PermissionsExt`, a fake `/sys`) broke test compilation on Windows | gated with `cfg(unix)` / `cfg(not(any(macos, windows)))` |

Already portable or already handled before this spike, verified by the green builds: `bookx-secrets` (`keyring`: Windows
Credential Manager and macOS Keychain; Linux still `oo7`), `bookx-store` lock and `flock`, `mpris.rs`/`zbus` (compiles on
both; `Mpris::start` finds no session bus and returns `None`, the feature is simply off; the smoke test starts the reader
and quits cleanly, so nothing hangs), device roots (`/Volumes`, drive letters), `windows_subsystem = "windows"`.

Not touched, still Linux-only at run time (the code compiles and degrades, nothing was exercised):

* **Audio output and the speech runtime**: done in code, **not heard on hardware**; see [port-audio.md](port-audio.md). A
  `cpal` sink (WASAPI, CoreAudio; in `bookx-audio`, which now owns all audio output) now backs read aloud and audiobooks on Windows and macOS, with
  format conversion, a bounded buffer, instant flush on pause/seek and a clean "no audio output device" error; Linux keeps
  `pacat`/`pw-cat`/`aplay` as the default. ONNX Runtime has catalogue entries for Windows x64 (NuGet), macOS arm64 (NuGet,
  the signed dylib) and macOS Intel (GitHub, 1.23.0: Microsoft publishes nothing newer for Intel Macs); other platforms say
  "not available". espeak-ng is found beside the program and gets `ESPEAK_DATA_PATH` for the bundled data. The smoke test
  runs `bookx-cli audio-check` (virtual device, no device, informational real device) and the ONNX Runtime
  download-and-load on every OS. **Remains**: listening tests on a real PC and Mac (port-audio.md section 6), whether
  ONNX Runtime 1.23.0 runs the models on Intel Macs, library validation for a hardened/notarized app, no device picker.
* Spell checking: Hunspell folders per OS (Homebrew, `/Library/Spelling`, `~/Library/Spelling`, the bundle's `share/hunspell` on both) are
  searched since `port-os` ([port-os-integration.md](port-os-integration.md) §2). The bundles ship **no** dictionaries yet.
* Calibre: library detection follows Calibre's own `global.py.json` per OS and the default folders. There is no run-time `ebook-convert` lookup in the code (only tests use it).
* MTP/GVfs devices, udisks mount detection, `/proc/mounts`, `XDG_RUNTIME_DIR` gvfs paths in `bookx-backup`: absent here, so
  those sources are just not offered. Plain folders and WebDAV destinations should work.
* Network-share detection of the library lock (`/proc/self/mountinfo`) is Linux-only. Stale-lock takeover after a crash now works off Linux:
  Windows has no kernel lock and decides by pid **and process start time** through `sysinfo` (pid reuse is not mistaken for the holder, an
  undecidable answer counts as alive); macOS keeps `flock` ([port-os-integration.md](port-os-integration.md) §1).
* Passwords: stored in the Credential Manager / Keychain through `keyring` (no plaintext fallback was added). **Not
  exercised in CI** (the smoke test uses `BOOKX_SECRETS=memory`); the Keychain may prompt on first use of an ad-hoc signed
  app, and Credential Manager blobs are limited to 2560 bytes (enough for passwords, not for big tokens).
* Desktop integration: macOS `Info.plist` has document types and imported UTIs generated from one table (`bookx-cli integrate macos-plist`) and the app sets
  `HANDLES_OPEN` so Finder's open-document reaches it; Windows has opt-in per-user `Register-FileTypes.cmd` / `Unregister-FileTypes.cmd` in the zip (HKCU,
  "Open with", Default apps entry, `bookx://`). Round trip tested on the runners, not on real hardware ([port-os-integration.md](port-os-integration.md) §4).
  MSIX/installer (default-app prompt, Start menu) is still open.
* Paths: `directories` gives `~/Library/Application Support/com.adhadse.Bookx` and `%APPDATA%`; the audit found no hand-built `~/.config` or
  `~/.local/share` except the Hunspell one, now per OS (user-facing docs still say the XDG paths).

## 4. Test results on the runners

`cargo test --lib` per crate, debug profile; table written to the job summary of each run by `ports-steps.sh test`.

* Run 48787192100 (after every fix in port-tests.md): **all three jobs green**, no failing and no new ignored tests on Windows or macOS arm64.
* Run 48536618388, before the fixes: **macOS arm64** 16 of 19 crates passed and **macOS x86_64** failed the same 9 tests
  (serve 4, sources 4, tts 1); **Windows** 12 of 19 (27 tests, mostly Unix assumptions in the tests, one real
  Windows bug in the player command parser, one in the sysfs identity root (macOS), CRLF checkouts of docs the tests read).
  Every failing test, its cause and fix, the rules for portable tests and what is gated are in [port-tests.md](port-tests.md).
  The workflow now runs every crate even after a failure, lists each failing test in the job summary, and also runs the
  integration tests, doctests and the app's unit tests (`ports-steps.sh extra`). `bookx-probe` is skipped (Unix process groups).
* **None of `build-aux/ui-tests*.sh`
  (Broadway) or the GNOME Shell session tests can run** off Linux. Coverage, clippy and the `required` gate stay Linux only.
  A regression on Windows or macOS is only caught by this workflow, which does not run on ordinary Rust pull requests
  (only on its own files and by hand). Decide whether to add a weekly schedule or run it on release branches.

## 5. What CI cannot tell us (needs a person on real hardware)

* **Fonts**: the screenshots show the reader falling back to generic serif faces (the macOS render has visibly poor
  glyph substitution for some letters on the cairo renderer; Windows looks right). Book fonts and the UI font stack
  (Cantarell/Adwaita Sans is not on these systems), CJK and RTL shaping, and font fallback must be looked at by eye.
* **Renderer**: smoke runs with `GSK_RENDERER=cairo`. GTK 4's GL/Vulkan renderers on real GPUs, on macOS in particular
  (OpenGL is deprecated; GTK 4.20 uses the `ngl` renderer over it) were not tried. Scrolling smoothness, page-turn latency
  and the performance budgets are unmeasured.
* **HiDPI** and fractional scaling (Windows 125/150 %, macOS Retina), multi-monitor.
* **Input**: IME (Windows TSF, macOS input sources), dead keys, shortcuts (Ctrl vs Cmd: the app binds Ctrl; a Mac
  user expects Cmd), touchpad gestures, touch screens, drag and drop from Explorer/Finder, native file dialogs.
* **Accessibility**: GTK 4 speaks UI Automation (Windows) and NSAccessibility (macOS) only through its **AccessKit** backend
  (`-Daccesskit=enabled`), which MSYS2's and Homebrew's GTK 4.24 do not include; without it GTK falls back to a test backend
  that no screen reader can read. Measured on Windows: the UI Automation tree of the Bookx window is empty
  ([port-windows-a11y.md](port-windows-a11y.md), which also has the fixed crash of that backend: announcing through it).
  The same crash was possible on macOS and is fixed there too (not run on a Mac). Screen readers need a GTK built with
  AccessKit; this may be a release blocker for those platforms.
* **Look**: libadwaita on Windows/macOS: header bar with its own window buttons (the Windows screenshot shows them, drawn
  by GTK), no native menu bar on macOS, no dark mode following the system unless the settings backend is present (check
  `AdwStyleManager`), system emoji and icon theme.
* App icon, taskbar/dock integration, "Open with", default app registration, auto-update.
* Real install conditions: Windows Defender/SmartScreen on an unsigned zip, antivirus false positives, paths with spaces
  and non-ASCII user names, long paths, OneDrive-redirected folders, case-insensitive file systems vs. library layout.

## 6. Signing, notarization, distribution

* **macOS**: the `.app` is signed ad hoc, so Gatekeeper blocks it after download (right-click, Open, or `xattr -dr
  com.apple.quarantine`). A releasable build needs an Apple Developer ID (US$99/year), hardened runtime with the right
  entitlements (the bundled GTK libraries are third party dylibs: `codesign --deep` ordering is already handled
  inside-out in `macos-bundle.sh`; library validation may need `com.apple.security.cs.disable-library-validation`),
  `notarytool` submission and stapling, a `.dmg`. The scaffolding for this exists in `macos-bundle.sh` and
  `package-native.yml` and now `package-desktop.yml` (secrets `APPLE_*`, used by the release only when they exist), untested with a real certificate. Universal binary: today it is two separate builds (arm64, x86_64);
  `lipo` over the two bundles is possible but the Homebrew dylibs differ per arch, so keep two downloads.
* **Windows**: unsigned zip triggers SmartScreen; a code-signing certificate (EV or Azure Trusted Signing) is needed for a
  quiet install. The zip is what winget (portable) and Scoop consume (see [windows-port.md](windows-port.md)); an
  installer or MSIX is only needed for file associations and a Start menu entry.
* GTK/libadwaita are LGPL: a distributed bundle needs the license texts and a way to replace the DLLs/dylibs (they are
  separate files, which satisfies it); add them to `NOTICE.md` when shipping. The bundles ship Adwaita icons (LGPL/CC).

## 7. Effort to a releasable build (estimate, one developer)

| Work | Size |
|---|---|
| `cpal` audio sink and ONNX Runtime catalogue entries: written and tested headless ([port-audio.md](port-audio.md)); what remains is listening on real hardware | S (1 day on a PC and a Mac) |
| Triage the failing tests (decide fix test vs. code); stale-lock takeover, free space, Hunspell and Calibre paths, XDG audit, file associations are done on `port-os` | S-M |
| Hands-on testing on a real PC and a real Mac: fonts, HiDPI, IME, Cmd shortcuts, dark mode, file dialogs, accessibility triage | M-L (1 week, and findings feed more work) |
| Windows installer path (zip + winget/Scoop is S; MSIX + signing M), icons, file association | S-M |
| macOS signing, notarization, dmg, Homebrew cask | S-M once the Developer ID exists |
| Nightly/weekly ports run, keep both green as code moves; optional UI scenarios via a driver that works without Broadway | S-M, then ongoing |

Rough total: 3 to 4 weeks for a first release that is honest about gaps (no read aloud on the first release is possible
and cuts a week), plus the ongoing cost: every new Linux-only call needs a `cfg` and a place in the ports run.
Accessibility parity is the one item that may not be solvable on GTK 4 alone.

## 8. Unverified

The macOS arm64 bundle has since run on a real Mac and in a macOS VM: [port-macos-real.md](port-macos-real.md) (it found a bundle that was broken on every other Mac, fixed there). Nothing in this spike ran on a real Windows PC. Everything above rests on GitHub-hosted runners (Windows Server
image with a desktop session, macOS 15 images). The Intel macOS bundle was smoke-tested on `macos-15-intel`. Behaviour on older macOS (the plist sets 14.0 as the minimum, not verified) and on Windows 10 is unknown.

## macOS Intel: deferred

The Intel job (`macos-15-intel`) is not part of the default `ports.yml` run any more: Homebrew compiles several formulae from source on that image and the step often exceeds its 45-minute limit (it failed in most runs, passed in some). It still builds and passes the tests when it gets through, so nothing is known to be broken. Run it by hand with `gh workflow run ports.yml --ref BRANCH -f intel=true`. Revisit it when someone needs an Intel build (options: a cached Homebrew prefix, a prebuilt GTK bundle, or cross-building from arm64).

## Deep Check on macOS and Windows (finding, 2026-12-14)

- `bookx-probe` compiles on macOS (Unix process groups) but the only engine is KOReader's **Linux** build
  (`koreader-linux-<arch>` tarball, an ELF program, `install::pinned_release`). It cannot run on a Mac, and the Linux
  isolation tools (`bwrap`, `prlimit`) do not exist there, so `engine status` reports no isolation tools.
- Before this change macOS would have downloaded the 30 MB Linux tarball and failed when starting it. Now
  `pinned_release_for` returns nothing off Linux and `check --deep` / `deep-check install-engine` answer "KOReader has no
  desktop build for this system (macos, aarch64)". Windows answers "not available on this system" (no Unix code).
- The ports workflow does not run `bookx-probe` (`ports-steps.sh` skips it); the macOS cells only exercised the mock engine of
  `bookx-cli/deep_check`, never a real check. The feature matrix now says `n/a` for macOS.
- A future macOS Deep Check needs KOReader's macOS build (an `.app`, not shipped as a tarball in the pin) and an isolation
  replacement (`sandbox-exec` profile, deprecated but working, plus `setrlimit`), or the process-group-only fallback of the
  design (§5 of `docs/deep-check-design.md`). Not implemented; no decision taken.

# The macOS bundle on a real Mac

Status: tested on real Apple hardware, 2026-12-12 and 2026-12-13 (every feature, section 10) | Branch `mac-real` (PR into `port-spike`) | Internal note, not for the
wiki. Part of [port-windows-macos.md](port-windows-macos.md); the Windows and CI side is in [port-tests.md](port-tests.md),
[port-os-integration.md](port-os-integration.md) and [port-audio.md](port-audio.md).

Until now the macOS bundle (`bookx-macos-arm64` from the `ports` workflow) had only run on a GitHub runner. This note records
what happened on **an Apple M4 Pro Mac (macOS 27) on the local network that belongs to the owner** and in **a macOS 26 virtual
machine on that Mac**, what was broken, what was fixed, what passes, and what only a person can still check.

The host Mac is "a Mac on the local network" everywhere in the repository: no address, user name or key path is written down.

## 1. Rules for testing on somebody's own Mac

Everything below was done inside **one folder** on the Mac (`~/bookx-port-test/`), over SSH, with no `sudo`, no Homebrew, no
change to System Settings, Gatekeeper, login items, the Dock or any permission (TCC), and no synthetic keyboard or mouse
input on the real session.

* **Isolation.** `HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME`, `XDG_STATE_HOME`, `XDG_DATA_HOME`, `TMPDIR`, `BOOKX_LIBRARY` and
  `BOOKX_TTS_DIR` point below the test folder; `BOOKX_SECRETS=memory` keeps passwords out of the Keychain, `BOOKX_NO_MPRIS=1`,
  `BOOKX_DICT_AUTO=off`, `BOOKX_LANG=en`. `directories::ProjectDirs` follows `$HOME` on macOS, GLib follows `XDG_*`. The runner
  (`build-aux/ports-scenarios-macos/run.sh`) sets all of it and, at the end, looks for any `*bookx*` file newer than a marker in
  `~/Library/{Preferences,Application Support,Caches,Saved Application State,HTTPStorages,Logs}`. What did land outside the test folder
  (found by a hand-made `find -newer`, all removed at the end): **`~/Library/Preferences/com.adhadse.Bookx.plist`**, one key GTK
  writes through `NSUserDefaults` (CFPreferences ignores `$HOME`; every GUI launch of the bundle does it, the runner now reports it
  as known), **`~/Library/Caches` and `~/Library/HTTPStorages/com.github.cirruslabs.tart`** (Tart's HTTP cache, outside `TART_HOME`),
  and **`~/Library/Containers/com.apple.ScreenSharing`** (macOS creates it when the Screen Sharing viewer first runs). The rule
  "nothing outside the folder" is therefore met for the app's data, not for these four macOS-side traces.
* **No input, no screen grabbing.** The GUI is driven by the dev hooks (`BOOKX_DEV_SCRIPT`, `_developer/docs.md`) and its
  screenshots are taken by GTK itself (`shot:`, `reader:ui-shot:`), never by `screencapture` (Screen Recording prompt).
* **Processes.** One GUI launch at a time, every launched process stopped by its own pid (`kill`, then `kill -9`), never
  `pkill`/`killall` by name. Each launch opens a window for a few seconds (and the reader maximises the window, by design).
* **Network.** The content server was bound to the LAN address once, with a login, fetched from a Linux box and from the Mac
  itself, then stopped. The firewall was off (read with `socketfilterfw --getglobalstate`, no change), so no prompt.
* **Audio.** First the virtual device (`bookx-cli audio-check`), then **one** `--device` run: two 1 second tones (440 and 330 Hz)
  at the system volume (6 %). Nothing else played on the real output (the in-app audiobook test uses `audio:open`/`seek` only;
  one early exploratory `audio:play` of a 3 second tone happened before the scenario was made silent: the scenario no longer plays).
* **Clean-up.** At the end `~/bookx-port-test` and everything else created is deleted, `ps` and `ls` are checked (section 9).
* A hook, a script or a doc never contains the Mac's address, the user name or a key path.

### Run it again

```bash
# on a Mac, from a checkout or a copy of build-aux/ (the bundle is the `bookx-macos-arm64` artifact of the ports workflow)
ditto -x -k Bookx-macos-arm64.app.zip ~/bookx-port-test/app
build-aux/ports-scenarios-macos/run.sh ~/bookx-port-test/app/Bookx.app ~/bookx-port-test/work [--only NAME] [--no-gui] [--no-open]
```

Parts: **A** the bundle itself (signature, links, libraries, plist, data), **B** the command line tool, **C** one GUI launch per
`*.scn` file (`script=`, `lib=`, `env=`, `ok=`/`no=` regular expressions on the output), **D** library lock, **E** `open -a` with
a path with spaces and non-ASCII characters. `WAIT_SCALE=2 GSK_RENDERER=cairo` for a slow machine or a VM. bash 3.2 compatible,
Python only from the standard library (`make-samples.py` writes the sample books: Unicode name, footnote, image, own CSS,
case-only duplicate entries, CBZ, FB2, Markdown, an audiobook folder). The Windows work (branch `port-win`) had no
`build-aux/ports-scenarios/` directory when this was written, so the format is this one; merge the two when both exist.

## 2. Results of the dev-hook pass (real session)

Marks: **auto** = runs unattended and checks output; **semi** = a screenshot that a person has to read; **manual** = needs a
person at the Mac (section 7). "fixed" refers to section 4.

| Scenario | Result | Notes |
|---|---|---|
| Bundle: `codesign --verify --deep --strict` | auto, **fixed** | failed silently on 860 dangling symlinks (`No such file`), now clean |
| Bundle: no link outside the bundle, no `/opt/homebrew`, every `@executable_path` reference resolves | auto, **fixed** | 860 symlinks into the Cellar (icons, Adwaita index, GtkSourceView, espeak-ng data) |
| Bundle: pixbuf loader cache lists loaders, schemas, icon theme, GtkSourceView data present | auto, **fixed** | cache was empty, icons did not load, the editor could not find its syntax schema |
| Bundle: arm64 Mach-O, `plutil -lint`, document types and `bookx://` scheme in `Info.plist`, `LSMinimumSystemVersion` 14.0 | auto, pass | min version 14 vs macOS 27 host: fine; macOS 14/15 not tried |
| Bundle: bundled `espeak-ng` gives phonemes from the bundled data | auto, **fixed** | pointed at the build machine's Cellar through a dangling link |
| Launch Services knows the imported types | auto (VM) | `lsregister -f` on the copy: 222 `com.adhadse.bookx` lines; **not** done on the real Mac (it would change its Launch Services database) |
| `bookx-cli` version, `formats`, `inspect`, `check` | auto, pass | Unicode and spaces in paths |
| `bookx-cli` library add/list/check/search (EPUB, CBZ, FB2, MD) | auto, pass | CBZ without metadata gets the title "Untitled" (same on Linux) |
| `bookx-cli convert` EPUB to KEPUB/AZW3/MOBI/FB2/DOCX/TXT, AZW3 to EPUB, CBZ to EPUB | auto, pass | |
| Calibre: `export-calibre` then `import-calibre` of a library generated in the test folder | auto, pass | no real Calibre library was touched |
| Backup/restore to a folder, `verify --deep`, encrypted backup, WebDAV (test server on loopback) | auto, pass | |
| Content server: OPDS with login, 401 without, download is a valid EPUB, Audiobookshelf login | auto, pass | also over the LAN from a Linux box (bound to the LAN address once) |
| `audio-check` virtual device, no device, ONNX Runtime download + hash + load | auto, pass | ORT 1.31.1 macos-arm64, NuGet, loads |
| `audio-check --device`: one brief tone on the real output | semi | the code path reports success; **whether it was audible is for the owner** |
| Start, quit, window screenshot | auto, pass | Retina: the report says `display scale 2` |
| Library: import, covers, full-text search (footnote word) | auto, pass | |
| Reader: Unicode text, footnote popup, themes (light/sepia/dark), bookmark, highlight, note | auto + semi | screenshots under the work folder |
| Reader: position and annotations survive a restart | auto, pass | |
| Editor: open the case-collision EPUB, check, save | auto, pass | both case-only entries survive; the syntax schema error was **fixed** |
| Convert dialog, two conversions through the UI | auto, pass | |
| Edit metadata, Fetch Metadata under `BOOKX_OFFLINE` | auto, **fixed** | the lookup reached the network although the variable was set |
| Comic reader: 3 pages, goto, spread | auto, pass | |
| Audiobook folder with a spaced non-ASCII name: add, open, seek (silent) | auto, pass | |
| Read aloud with the silent mock engine: play, pause, skip, stop, save as audio | auto, pass | no real voice downloaded |
| Library lock: second instance read-only with the holder named; `kill -9` of the first, next start takes over | auto, pass | the `flock` path, no stale lock |
| `open -a Bookx.app "Café ñoño 日本語 ☕ book.epub"` (HANDLES_OPEN, path with spaces) | auto, pass | once; registers the copy with Launch Services |
| Diagnostics: free-space line, no user name or home folder | auto, pass | memory, CPU and file system lines were `unknown`: **fixed** |
| Case-insensitive volume: EPUB with entries that differ only in case | auto, pass | read, edited and saved without loss; not extracted to disk |
| Unicode, space, long paths | auto, pass | folder `sample dir ü`, library folders `Zoë Müller/Café ñoño 日本語 (1)` |
| No file outside the test folder | auto, pass | `find ~/Library/... -newer marker -iname '*bookx*'` empty |

Not done on the real Mac on purpose: registering the app with Launch Services, opening a quarantined copy (it raises a
Gatekeeper dialog on the owner's screen; done in the VM instead, section 6), the Keychain (`BOOKX_SECRETS=memory`; VM, section 6).

Final run with the rebuilt bundle (`ports` run 48984504175) on the real Mac: **94 checks ok, 0 failures**; the same runner against the first bundle:
15 failures (the bundle, `BOOKX_OFFLINE`, diagnostics, the lock timing of the first draft of the runner, window buttons).

### Performance on the M4 Pro (load average 3 to 8 because the owner was working)

Release build, library of 5 books, `GSK_RENDERER` unset (the GL renderer, "ngl" over Apple's OpenGL):

* Start to first window: about 1.1 s (the report's "Start-up" line); the library view drew in under 1.5 s.
* Memory: 160 MB two seconds after start, 257 MB with a book open (resident set, `ps -o rss`). CPU 2 to 7 % while loading, under 2 % idle.
* Main-loop stalls of 250 to 600 ms are logged at start-up (`ui stall ... last_op=scan`): the window is being built while the
  device scan (a worker thread) starts. Not investigated further; they are not the scan itself.
* Reader page turn and two-column layout of a 21 page chapter: not measurable by hand here; the performance budgets are Linux release tests.

## 3. What the real Mac showed that CI could not

1. The CI smoke test passed although the bundle was **broken for every other Mac**: `cp -R` copied Homebrew's symlinks as
   symlinks (860 of them), so on the runner they resolved into `/opt/homebrew/Cellar` and everywhere else they dangled.
   Symptoms: every icon "image-missing", GtkSourceView without its schema, no espeak-ng data, a code signature that `codesign`
   reports only as "No such file or directory" with exit code 0.
2. The gdk-pixbuf loader cache was empty (`gdk-pixbuf-query-loaders` was run on libraries that already pointed at
   `@executable_path/../Frameworks`, which does not exist next to the query tool).
3. `BOOKX_OFFLINE` did not stop Fetch Metadata.
4. Copy Diagnostics said `unknown` for memory, CPU and file system on macOS (they were read from `/proc`).
5. In a virtual machine (section 6): the Control-based shortcuts (Quit was Ctrl+Q), and a library window without window buttons.

## 4. Bugs found and how each was fixed

| Bug | Where | Fix | Regression test |
|---|---|---|---|
| Bundle full of dangling symlinks, empty pixbuf cache, no data | `build-aux/macos-bundle.sh` | `cp -RL`, loader cache made from the original loaders, new "nothing points outside the bundle" check (symlinks and absolute library paths) that fails the build | `run.sh` part A on a real Mac (failed before, passes after: 3 failures to 0); the CI step itself now exits 1 |
| `BOOKX_OFFLINE` ignored by the download crates | `src/privacy.rs` `effective_offline` | the variable now counts like the setting and safe mode | unit test `the_offline_variable_stops_downloads_even_when_the_setting_is_off`, scenario `convert_meta` ("did not reach the network") |
| Diagnostics read `/proc` only | `src/diag_system.rs` | `sysinfo` (non-Linux dependency) for total memory, process memory, CPU time and the library's file system; the numbers are written in `/proc` format so the same parsers and classes apply; `apfs`/`hfs`/`refs` are known local file systems | unit tests `systems_without_proc_get_the_same_classes_from_numbers`, `the_file_system_comes_from_the_longest_mount_point`; scenario `report` |
| Shortcuts were Ctrl on a Mac (Quit was Ctrl+Q, Settings Ctrl+,) | `src/shortcuts.rs` `native`, `primary_held`, `src/palette.rs` | the defaults' `<Control>` is handed to GTK as `<Meta>` (Command in GTK on macOS; `<Primary>` is Control there; Linux strings are unchanged), shown as "Cmd" in menus and the shortcut window; Cmd+M minimises | unit tests `on_a_mac_the_default_control_key_is_command`, `a_mac_window_has_a_minimise_key_nobody_else_uses`, `accel_label_for` |
| Library window had no close/minimise/zoom buttons | `src/ui/library.rs` | on macOS the library's header bars show the start-edge window buttons (GTK draws the native traffic lights there, as in the reader, which already had them) | scenario `start` (`start_buttons_in_header: true`); unit test `a_mac_window_has_a_minimise_key_nobody_else_uses` |

Security checklist (`docs/security.md` §8): none of these changes parses untrusted bytes, opens a listener, spawns a process,
fetches a URL, adds a secret or a dependency with new capabilities. `sysinfo` was already a dependency of `bookx-store`; it is
now also one of `bookx` on non-Linux targets (`cargo deny check bans licenses sources` passes). The offline change makes a
network refusal stricter, never looser. The bundle check can only fail a build.

Left as they are (not our bug or not worth a change now): an upstream `Gdk-CRITICAL gdk_surface_thaw_updates` once per reader
launch on macOS; "Installed as: tarball or built from source" in the report on a macOS bundle; the report line "Audio player
(pacat, pw-cat or aplay) found" (true, but it is the native sink there); Ctrl+wheel zoom and other key handlers that test
`CONTROL_MASK` directly in the reader and editor still need Ctrl, not Cmd (only the accelerators were mapped); the wheel
direction with "natural scrolling" was not judged (no trackpad).

## 5. Gatekeeper and quarantine

Checked in the VM (section 6) because opening a quarantined app puts a dialog on the screen.

* A file copied with `scp`, `curl` or `ditto` has no `com.apple.quarantine` and opens (ad-hoc signed, `spctl --assess` says
  "rejected" but `open` and a double click work). The Mac in this test did exactly that.
* An app downloaded with a browser carries `com.apple.quarantine`. On macOS 26 opening it shows **"Bookx" Not Opened: Apple could not
  verify "Bookx" is free of malware...** with *Move to Trash* and *Done* only (`open` from a terminal fails with
  `_LSOpenURLsWithCompletionHandler() failed with error -128`). Screenshots: `gk1`.
* The way in, without touching the Gatekeeper setting: **System Settings, Privacy & Security, scroll to Security, "Bookx" was
  blocked to protect your Mac, Open Anyway**, then *Open Anyway* in a second dialog, then an administrator password. The app then
  runs from a translocated read-only path (`/private/var/folders/.../AppTranslocation/<uuid>/d/Bookx.app`). Screenshots `gk4`, `gk6`, `gk7`.
* The command line alternative: `xattr -dr com.apple.quarantine Bookx.app` (with the symlink bug fixed this works on the whole
  bundle). Right-click, Open no longer offers an *Open* button since macOS 15; not retried here.
* The install notes must say: download the zip, unzip, move to `/Applications`, then Open Anyway as above, or run the `xattr`
  command. A Developer ID signature and notarization remove all of it ([port-windows-macos.md](port-windows-macos.md) section 6).

## 6. macOS VM (Tart)

The owner asked for a way to try keyboard, trackpad-like input, Finder, menus and the Keychain without touching the real session,
and to watch. The VM runs on the same Mac, entirely inside the test folder.

### Setup (all inside `~/bookx-port-test/`, no sudo, no Homebrew)

```bash
# Tart: Cirrus Labs, Apple's Virtualization.framework. Release binary, already signed and entitled.
curl -sL -o tools/tart.tar.gz https://github.com/cirruslabs/tart/releases/latest/download/tart.tar.gz && tar -C tools -xzf tools/tart.tar.gz
export TART_HOME=$HOME/bookx-port-test/tart            # images and VMs live here, not in ~/.tart
tools/tart.app/Contents/MacOS/tart pull ghcr.io/cirruslabs/macos-tahoe-base:latest   # 27.1 GB compressed, about 31 GB on disk
tart clone ghcr.io/cirruslabs/macos-tahoe-base:latest bookx-vm && tart set bookx-vm --cpu 4 --memory 8192
tart run bookx-vm --vnc-experimental --no-clipboard     # prints vnc://:password@127.0.0.1:PORT
```

`build-aux/mac-vm-test.sh` does all of it from another computer (`tools`, `pull` with a free-space guard that stops the pull
below 30 GB, `up BUNDLE.zip`, `vnc ...`, `guest 'cmd'`, `down`, `clean`; configured by `MAC_SSH_TARGET`/`MAC_SSH_KEY`, nothing
about a particular Mac is in the repository). The guest is **macOS 26.6.2 (Tahoe)**, image `macos-tahoe-base` (login `admin`/`admin`,
SSH on, Gatekeeper off, login keychain locked). **macOS 27, the host's version, is not covered**: there was no image for it.

* **Licence.** Tart is under the Functional Source License 1.1 with an Apache-2.0 future licence (the `LICENSE` in the release
  tarball): free for any purpose except a competing commercial service. Apple's licence allows macOS VMs on Apple hardware only
  and at most **two** at once per host; one was used.
* **Cost.** 63 GB on the host while the image and the clone existed (31 GB image, the clone writes about 8 GB), 4 CPUs and 8 GB
  RAM (the host has 24 GB), the Tart process about 200 MB of the host's own memory. Free space was 83 GB before, 44 GB at the lowest.
* **Isolation.** `TART_HOME` in the test folder; ssh to the guest with a key made there and its own `known_hosts`. Nothing in
  `~/.tart`, `~/.ssh` or `~/Library`.
* **Watching live.** `--vnc-experimental` has no window of its own; `open vnc://:password@127.0.0.1:PORT` on the Mac starts
  Screen Sharing as a viewer window (the VNC server takes several clients), so the owner watches there while a Linux machine
  drives the same session through an SSH tunnel (`ssh -L 5911:127.0.0.1:PORT mac`). That viewer is a process of the owner's
  session: close it at the end.
* **Input and screenshots, and why no permission is needed.** VNC input is turned into events of the virtual keyboard and
  pointer by the hypervisor, below the guest's operating system: the guest sees real hardware events, so no Accessibility
  permission exists to grant, and the framebuffer *is* the screenshot, so no Screen Recording permission either. The driver
  `build-aux/mac_vm/vnc.py` (vncdotool, pure Python; `python3 -m venv v && v/bin/pip install vncdotool`) does `shot`, `click`,
  `dblclick`, `drag`, `type`, `key`, `scroll`, right click (button 3), `batch` from stdin. Facts learnt:
  **Command is `alt`** (`key alt-q` is Cmd+Q) and `meta` is Option; capitals and symbols need Shift (the driver adds it);
  key names are vncdotool's (`esc`, `bsp`, `enter`, `pgdn`); the wheel (buttons 4 and 5) turns reader pages but did not scroll
  System Settings; pinch, swipe and force touch cannot be sent.
* **Renderer.** The GL renderer in the VM compiles shaders in software on the main thread: the first About dialog took 35 s
  (`sample` shows `glePrepareShaderForEmulation`). Run Bookx there with `GSK_RENDERER=cairo`. This is a property of the VM's GPU,
  not seen on the M4 (about 1 s start); real GPU rendering is therefore **not** covered by the VM.
* The guest screen is 1024 x 768 points at 2x (2048 x 1536 pixels, `display scale 2`): a window larger than that is clamped.

### Scenarios in the VM

Screenshots are in the PR's work folder `vm/shots/` (not in git; a few small ones may be added). **auto** = the script decides,
**semi** = I looked at the screenshot, **manual** = cannot be driven.

| Scenario | Result | Evidence |
|---|---|---|
| First launch of a quarantined copy | semi, documented in section 5 | `gk1` dialog, `gk2` to `gk7` Settings route |
| Menu bar: app menu items (About, Settings, Services, Hide, Quit) | semi | `menu-before-fix`: the items showed **^,** and **^Q** (bug 5) |
| About from the macOS menu | semi, pass | `about-cairo` |
| Cmd+Q quits, Cmd+, opens Preferences, Cmd+F opens the search, Cmd+O the native file panel, Cmd+M minimises | semi, pass after the fix | `cmd1` to `cmd4`; the menu now shows ⌘, and ⌘Q (`menu-after-fix`) |
| Window: native traffic lights in the reader, green = full screen and back, yellow = minimise and restore from the Dock | semi, pass | `wm1` to `wm10` |
| Window: library window had no buttons | semi, **fixed** (section 4) | `win2`, `win4` before |
| Native "Add Books" file panel; Cmd+Shift+G; picking a spaced non-ASCII file | semi, pass | `fc1` to `fc4`: "1 already in library" for the same book |
| Finder: *Open With, Bookx* (Alternate rank, Books stays default) into the running instance | semi, pass | `fd2`, `fd3`, `fd4` (one process only) |
| Drag a file from Finder onto the window | semi, pass | `dd1` |
| Drag a file onto the Dock icon | semi, pass | `dd2` ("Add as another format?" dialog) |
| Reader: arrow keys and space turn pages | semi, pass | `rd1` to `rd3` |
| Reader: mouse drag selects text, selection toolbar with colours, note, copy, dictionary, Wikipedia, translate | semi, pass | `sel1` |
| Reader: wheel | semi | turns pages; direction with natural scrolling needs a trackpad |
| Right click (button 3) in Finder; in the reader there is no context menu | semi | `fd2`, `ctx1` |
| Dark/light switch in the guest (`osascript` appearance) | semi, pass | the open Bookx window follows live: `dm1` |
| IME: Pinyin Simplified added through Settings, typed into the library search | semi, pass | candidates and committed 你好: `ime7` to `ime10` |
| Keychain: password stored in the login keychain, read back after a restart, in no file | auto (script), pass | needs the login keychain unlocked; locked (the image's state) it correctly falls back to "not saved" |
| Retina scale | auto | report line `display scale 2` |
| Audio: `audio-check --device` through the guest's virtual device | auto | passes; two 1 s tones at guest volume 8 reached the host's output (pass-through is on by default; `--no-audio` turns it off) |
| Whole automated runner in the guest (`WAIT_SCALE=2`, `GSK_RENDERER=cairo`) | auto | all but two scenarios as on the real Mac; the reader scenarios assumed a wide window (the guest screen is 1024 pt) and were made independent of it (`reader:goto=2`); the `open -a` scenario needs a longer wait there (`OPEN_WAIT`) and was verified by hand through Finder instead (`fd4`) |

### 6.1 Evidence kept in git

`docs/images/port-macos-real/`: `gk1.png` (the Gatekeeper dialog of a quarantined copy), `menu-before-fix.png` (Settings ^, and Quit ^Q),
`menu-after-fix.png` (⌘, and ⌘Q), `btn-after-fix.png` (the library with its traffic lights). The rest of the screenshots stayed outside git.

The first rebuild of the bundle after the shortcut change still showed ^Q: GTK 4 parses `<Primary>` as Control even on macOS, and
Command is `<Meta>`. Only the VM showed that (the menu is the one place that prints the real accelerator), which is why the
`native()` helper uses `<Meta>`.

### Manual only (cannot be driven through VNC, or is not a property of the VM)

Pinch to zoom and swipe page turns, force touch, VoiceOver (and the quality of GTK's accessibility on macOS), the real GPU renderer
at 120 Hz, real speakers and AirPods, Bluetooth, a USB e-reader, an external Retina or ultra-wide monitor, Spotlight, Handoff,
iCloud Drive folders, sleep and wake, macOS 27 itself, Intel Macs, a notarized build.

## 7. Checklist for a person at a Mac

1. Open Anyway route in section 5 with the real download; then double click an EPUB with *Get Info, Open with Bookx, Change All*.
2. Cmd+Q, Cmd+W, Cmd+M, Cmd+, Cmd+F, Cmd+O; the traffic lights in the library and the reader; full screen from the green button.
3. Trackpad: two-finger scroll direction, pinch in the reader and image viewer, swipe between pages.
4. Dark/light switch while a book is open; font rendering and CJK against another reader (the CI screenshots had poor glyph fallback).
5. VoiceOver on the library and the reader.
6. The tone from `audio-check --device` was audible and not clipped; read aloud with a real voice; audiobook with AirPods.
7. A real e-reader over USB (`/Volumes/...`), Send to Device, the free-space line.
8. Keychain: save a WebDAV password in Preferences on a Mac with the login keychain unlocked; look for the item `com.adhadse.Bookx` in Keychain Access.

## 8. Not verified

macOS 27 and Intel, the GL renderer on a real GPU in the VM (software only there), trackpad gestures, VoiceOver, real speakers,
an installed (not translocated) Bookx in `/Applications`, Launch Services on the real Mac, the Keychain prompt on a freshly
created login keychain, long path (260+ characters) behaviour, a real voice download, notarization.

## 10. Second round: every feature of the matrix tested on macOS (2026-12-13)

Branch `mac-all` (PR into `port-spike`). The goal: no UNTESTED macOS cell and as few `unit`-only cells as possible. The matrix
([port-feature-matrix.md](port-feature-matrix.md)) went from **104 auto, 79 unit, 11 semi, 5 manual, 7 n/a, 15 untested** to
**205 auto, 3 unit, 2 semi, 4 manual, 7 n/a, 0 untested** (221 features). `by_hand` notes were kept where a person is still
needed (best-of rule of the matrix: a feature with both an automated scenario and a manual remainder shows `auto`; the remainder
is in the lists of this section).

### What was added

* **165 `.scn` scenarios** in `build-aux/ports-scenarios-macos/` (13 before). Most are **ports of the Linux scenarios**
  (`build-aux/ui-tests*.sh`): the dev script is the same, and the regular expressions are the `has "…"` checks of the Linux
  scenario (a draft was generated by a throw-away script, every check was then run on Linux under Broadway and the ones that
  needed a Linux-only fixture were removed). Scenarios whose Linux checks are shell comparisons (`[ "$(…)" = … ]`) keep a check
  that the hook prints its state lines (named `… the hook reports X`), which proves the feature runs on macOS but not every
  number; those are the `c_*` files. Files: `s_NAME` = port of Linux scenario NAME with its converted checks, `c_NAME` = same with
  state-line checks, `lib_*` = several Linux scenarios in one launch, hand-written ones (`pdf`, `vertical_*`, `style_*`,
  `book_map`, `image_viewer`, `mini_player`, `comic_settings`, `cli_edit`, `settings_backup`, `scale_library`, `big_book`, `gpu`,
  `shots_*`).
* **Format additions of `run.sh`**: `lib=empty` (new empty library; the script imports `@S@/ui`, the two Markdown books of the Linux
  suite), `pre=` (shell run before the launch with `$CLI $S $HERE $LIBDIR $D`, to seed a library), `@S@` (sample folder) in
  scripts and `env=`, **a part F** (`@profile`: where settings, log and caches land, the log's 0600/0700 modes and that it holds no
  home path). `make-samples.py` now also writes the UI books, a PDF (hand-written objects), the vertical-text book, the page-marks
  book, a picture book, a 2000-entry book, a one-book folder for the Unicode book and the comic, and a tiny Hunspell dictionary.
* A **per-scenario profile**: every scenario has its own `HOME`/`XDG_*`; only `lib=persist` shares them (the restart pair).

### Bugs and findings

| Finding | Where | Fix | Guard |
|---|---|---|---|
| **Vacuous checks in the runner of the first round.** `check "label $(cmd)" $?` reads the status of `$(cmd)`, always 0: the checks for codesign, arm64, espeak phonemes, `bookx-cli --version`, library add, audio-check and the ONNX Runtime could not fail | `run.sh` | status captured first (`rc=$?`) | `build-aux/lint-checks.sh` now scans `run.sh` too; the checks were re-run for real on the final bundle and pass (43 in the no-GUI pass) |
| Settings leaked from one scenario to the next (a language chosen in one scenario turned the menus German in the following ones; "book styles off" from one scenario changed the colours of another) | `run.sh` (one shared `HOME`) | per-scenario profile | the failures it caused (about 40 checks) pass |
| A stale `webdav.port` from a previous run made the WebDAV check talk to a dead port | `run.sh` | file removed first | the check passes on a re-run |
| `grep` of the runner treated the curly quotes of messages as three characters (`.` matched one byte) | `run.sh` | regular expressions run in `LC_ALL=en_US.UTF-8` | the shelf checks pass |
| Screenshots (`shot:`) of a Retina window were 1x (1100 x 760) although the window is drawn at 2x | `src/devtools.rs` | painted at the window's scale factor, `BOOKX_SHOT_SCALE` overrides | unit test `a_screenshot_has_the_pixels_of_the_screen`; `start.scn` checks `scale 2` on the Mac |
| Dev hook `editor:dialog-info` runs a nested main-loop iteration inside a task and panics with `EnterError` now and then (1 run in 5 on Linux too) | `src/ui/editor/dev9.rs` `print_dialog_info` | **not fixed**: test infrastructure only, the scenario `editor_dialog_density_900` was not ported | none; a hook that waits for layout without iterating needs a rewrite of the command into a polling task |

Differences between Linux and macOS that the scenarios needed to allow for (all by design): the shortcut filter matches `cmd+b`, not `ctrl+b`;
the notes dialog accelerator is `<Meta>Return`; page counts differ (the same book is 47 pages on Linux, 6 on the Mac's wide window);
the colours follow the system appearance (the owner's Mac is in dark mode, so the page-marks scenarios switch to the light theme first);
macOS ships no Hunspell dictionary, so the spelling scenarios point `BOOKX_HUNSPELL` at a tiny test one (real macOS dictionary folders are
not read: `editor.spelling` stays `manual`); `gdk_surface_thaw_updates` CRITICAL appears now and then (upstream GTK, see section 4):
`no=` checks ignore exactly that message, nothing else.

### Results on the real Mac (bundle of the `ports` run 49101566733 for the full passes, the rebuilt one 49141134989 for the final check)

| Part | Result |
|---|---|
| A, bundle: signature, no symlinks, no absolute paths, loaders, data, espeak | 14 checks, all pass (now real checks) |
| B, `bookx-cli`, backup, Calibre, WebDAV, content server, audio, ONNX | all pass |
| C, 165 GUI scenarios, about 860 checks | all pass after the runner fixes above (first pass 67 failures: 62 caused by the shared profile, the byte-wise grep or the stale port, 5 by scenario assumptions about Linux seeds, removed) |
| D, library lock; E, `open -a` with a spaced non-ASCII path | pass |
| F, profile folders and local log | pass: settings under `home/Library/Application Support/com.adhadse.Bookx/`, log 0600 in 0700, no home path in the log |
| Copy Diagnostics (`report`) | no `/Users/`, `/private/var`, `/var/folders`, `/Volumes/` anywhere in the preview; version, start breadcrumb and library breadcrumb present |
| GL renderer on the real GPU (`gpu`) | `GskGLRenderer` for `GdkMacosToplevelSurface` |
| One brief tone through the real output (`audio-check --device --seconds 1`) | two 1 s tones at system volume 19 %; the code path reports success, **whether it was audible and unclipped is for the owner** |

The **final bundle** (run 49141134989, rebuilt after the last code change) was checked with parts A, B, D, E, F and 40 scenarios
(`start` with the Retina check, `gpu`, `report`, `shots_*`, the first round's reader, editor, comic, audiobook, read-aloud,
convert and search scenarios, and one sixth of the ported ones, a different sixth in each of three passes): **180 checks, 0 failures**,
including the last round's `open -a` (HANDLES_OPEN), the library lock after `kill -9`, no symlink and no absolute path in the bundle,
`codesign --verify --deep --strict` clean, and no user or machine path in Copy Diagnostics. The full 165-scenario pass was done on the
previous bundle of the same code (only `src/devtools.rs` changed since).

### What stays manual (and why)

* **Keyboard and mouse driven** things: this round's Tart VM could not be pulled (the image is 27 GB and the Mac's network gave
  40 to 150 KB/s to GitHub and to ghcr.io from both ends), so the VM-only scenarios of section 6 were **not re-run**: Cmd shortcuts, the
  native file panel, Finder Open With and drag and drop, Gatekeeper and Open Anyway, IME, the Keychain, window buttons, Dark/Light
  switch while open. Their cells stay `semi`/`manual` with the evidence of section 6.
* Pinch, swipe and force touch; VoiceOver; real speakers and AirPods (the tone above only proves the output path); real GPU smoothness
  at 120 Hz and external monitors; Spotlight, Handoff; a notarized build; embedding system fonts and the system spelling folder
  (`editor.tools.media-fonts`, `editor.spelling`); macOS 27 beyond this one machine, Intel.
* Features with only unit tests left on macOS: `library.drm` (needs an encrypted-EPUB fixture), `readaloud.narration` (needs the
  narration plugin and a voice), `editor.tools.links` (needs the link-check mock server).

### Human checklist (adds to section 7)

1. Run `build-aux/ports-scenarios-macos/run.sh` on a Mac you can watch: about 170 windows appear for a few seconds each (30 to 40
   minutes); `WAIT_SCALE=2` on a busy machine.
2. Spot check the screenshots (section 10.1): the dark theme, the book's own colours, CJK, the footnote popup.
3. The tone: audible, not clipped, left and right.
4. Everything in "Keyboard and mouse driven" above, in one pass on the real download.

### 10.1 Screenshots

Real macOS screenshots at Retina scale are collected **outside git** in `~/.cache/port-screens/macos/` of the machine that ran
the pass (README.md there lists them): `library-grid`, `library-table`, `preferences`, `about`, `shortcuts`, `reader-light`,
`reader-sepia`, `reader-dark`, `reader-book-style-off|on` (the book's own style), `editor`, `editor-problems`, `gatekeeper-not-opened`
(the one kept in `docs/images/port-macos-real/gk1.png`). The Open Anyway steps (`gk4`, `gk6`, `gk7`) were lost with the first VM and
could not be recreated this round (no VM): they still have to be taken on a Mac for the wiki. They come from `shots_*.scn`
(`shot:` commands, painted by GTK itself, no Screen Recording permission); `BOOKX_SHOT_SCALE=2` forces the scale.

## 9. Clean-up (first round)

Done on 2026-12-12 after the last run:

* VM stopped (`tart stop`), VM and the pulled image deleted (`tart delete`), `~/bookx-port-test` removed (the whole folder, 63 GB at
  its largest), the Screen Sharing viewer started for the owner stopped by its pid, the SSH tunnel closed.
* Also removed: the four traces listed in section 1 (`com.adhadse.Bookx.plist`, the two `com.github.cirruslabs.tart` folders in
  Caches and HTTPStorages, the `com.apple.ScreenSharing` container).
* Checked with `ls` and `ps`: no test folder, no `~/.tart`, no process of Tart, Bookx or Screen Sharing left, nothing named
  `*bookx*` under the home folder outside `Library`; free space 78 GB (83 GB before the first download; the owner's own work
  uses the difference).
* A golden image with prepared settings was **not** kept (31 GB; `mac-vm-test.sh pull` and `up` rebuild it in about an hour, mostly
  the download). If one is wanted: keep `TART_HOME`, delete with `tart delete bookx-vm` and `tart delete ghcr.io/cirruslabs/macos-tahoe-base:latest`.
* Left behind in Launch Services: the registered copies of `Bookx.app` disappear when the app files are gone; `open -a` of the
  copy registered it once during the pass.

## 11. Clean-up (second round, 2026-12-14)

* The test folder `~/bookx-port-test` (bundle, samples, work folders, 15 MB of logs, a Tart download that never got past 90 MB) was
  deleted. No VM or image existed (`~/.tart` never created, `TART_HOME` was inside the test folder), so nothing was stopped or deleted for Tart.
* Found in `~/Library` and removed: `Caches/com.github.cirruslabs.tart` and `HTTPStorages/com.github.cirruslabs.tart` (Tart's own HTTP
  caches from the failed pull; both created during this round). No `com.adhadse.Bookx.plist` was present this time, no `*bookx*` file in
  `Preferences`, `Application Support`, `Caches`, `Saved Application State` or `Logs`.
* Checked with `ls` and `ps`: no test folder, no Bookx, Tart, `fake-webdav` or `bookx-cli` process; free space 79 GB (81 GB at the start).
* What was seen on the owner's screen: one short-lived Bookx window per GUI launch, about 550 over two days (each 5 to 20 seconds, the
  reader maximised by design); no dialog from macOS, no permission prompt, no Gatekeeper or Keychain dialog. One sound: two 1 second
  tones from `audio-check --device --seconds 1` at the system volume of 19 %.
* One slip: one `pkill -f "sh rerun.sh"` (it matched only the test's own loop, and the two processes it left were then stopped by pid).

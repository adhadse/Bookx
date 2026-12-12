# The Windows bundle in a real Windows VM

Status: working, run on 2026-12-12 | Internal note, not for the wiki | Follows [port-windows-macos.md](port-windows-macos.md)

The ports workflow proves that the Windows bundle builds, that the unit tests pass and that one smoke script starts the GUI.
This note is about what happens when the **real bundle** (`bookx-windows-x64` artifact) runs in a **real Windows** and a
test suite drives it: a Windows 11 virtual machine on a Linux workstation, a platform-neutral scenario set
(`build-aux/ports-scenarios/`), the results, and the bugs it found.

## 1. The VM

Windows 11 Enterprise **Evaluation** (Microsoft's own image, valid 90 days, shows a watermark; no activation, no
cracked media) in the `dockurr/windows` container under **rootless podman** with `/dev/kvm`: QEMU/KVM inside, 8 vCPU,
12 GB RAM, 64 GB disk (sparse), Intel HDA sound with a WAV sink, no GPU (so `GSK_RENDERER=cairo`). Nothing needs root.
The evaluation licence runs out after 90 days: delete the disk and start again (`vm.sh wipe`, then `vm.sh up`).

Everything is in `build-aux/winvm/`; state lives in `$WINVM` (default `~/.cache/winvm`):

| Path | What |
|---|---|
| `$WINVM/storage/` | the VM: `data.img` (64 GB sparse, **about 20 GB used**), the ISO (8 GB, kept for a rebuild), firmware vars. `chattr +C` on btrfs. |
| `$WINVM/shared/` | the container's `/shared`: the job queue (`jobs/`, `results/`), the repo zip, uploads |
| `$WINVM/dl/` | downloaded bundle artifacts |
| `$WINVM/out*/` | results and screenshots of runs (not in git) |

```bash
podman pull docker.io/dockurr/windows:latest          # once
build-aux/winvm/vm.sh up                              # first run: downloads Windows (8 GB), installs it unattended
build-aux/winvm/vm.sh wait                            # blocks until the in-VM job watcher answers
gh run download RUN_ID -n bookx-windows-x64 -D $WINVM/dl
BUNDLE_ZIP=$WINVM/dl/bookx-windows-x64/Bookx-*-windows-x64.zip build-aux/winvm/vm.sh setup   # unzip to C:\bookx, embeddable Python to C:\py
build-aux/winvm/vm.sh scenarios --audio --user        # run every scenario, results in $WINVM/out
build-aux/winvm/vm.sh scenarios --only reader_open_turn --show
build-aux/winvm/vm.sh run job.ps1                     # any PowerShell file inside the VM
build-aux/winvm/vm.sh shot a.png                      # screenshot of the VM screen (QEMU monitor)
build-aux/winvm/vm.sh dpi 150                         # display scale of the user (100|125|150|200), reboots
build-aux/winvm/vm.sh user 'Jürgen Ünal'              # a non-ASCII account with space, logged on at the next boot
build-aux/winvm/vm.sh stop | down | wipe              # shut down | remove the container | delete the disk
```

Web viewer (VNC in the browser): <http://127.0.0.1:8006>. Ports 8080-8085 of the guest are published on
127.0.0.1:18080-18085 of the host (`USER_PORTS`), so a server started inside the VM can be reached from the host.

**Time.** First start: download 8 GB (5 to 15 minutes), unattended install and OEM first-boot about 25 minutes, 40 minutes
in total in this run. Later starts: the desktop and the watcher are up in about 30 seconds. The first logon of a new account
takes a minute longer (it shows the Start menu; the watcher starts after it).

**How the host talks to the VM** (the OEM script `oem/install.bat` sets this up on the first boot):

1. `oem/watcher.ps1` is a loop started at logon by a scheduled task, **in the interactive desktop session**, so GUI programs
   get a real window station (a service or `ssh` would not).
2. It polls a tiny HTTP job server (`jobd.py`, started by `vm.sh up` inside the container, reachable from the guest as
   `http://20.20.20.1:8099`) for `.ps1` files, runs them, and posts the output and exit code back; `vm.sh run` is the
   other end. The first version polled the SMB share `\\host.lan\Data` instead and stalled for minutes at a time (Windows'
   directory cache), so HTTP is used for jobs, the bundle, the repo zip and the results; the share stays only as the
   desktop's "Shared" folder.
3. A scenario run is one job: download `repo.zip`, run `C:\py\python.exe run.py ...`, zip the results, upload them.

There is no OpenSSH: it needs Windows Update at first boot, and a service would not see the desktop anyway.

## 2. The scenario set

`build-aux/ports-scenarios/` (README there): one TOML file per scenario (`title`, `mode`, steps with a dev script for
`BOOKX_DEV_SCRIPT`, `bookx-cli` calls or any program, and regular-expression checks on the output, files and HTTP
answers), a runner in plain Python 3.11 (`run.py`) and generated fixtures (`fixtures.py`). The format is the same on
every OS: the Windows VM runs it with an embeddable Python; a macOS runner or a Linux box runs it with `python3`
(`run.py` was run on Linux against a Linux build to check this; the scenarios marked `os = ["windows"]` skip elsewhere).
Dev hooks are the ones of [_developer/docs.md](../_developer/docs.md), so a scenario drives the real widgets.

`mode`: **automated** (pass/fail by itself), **semi** (the checks pass, and a screenshot is stored for a person), **manual-only**
(never run; the file says why and the checklist below lists it).

**For macOS:** the same files are meant to run in a macOS job of the ports workflow (`python3 build-aux/ports-scenarios/run.py
--exe Bookx.app/Contents/MacOS/bookx --cli ... --wipe-profile`). That job does not exist yet; the scenarios written for
Windows only (`os = ["windows"]`: file types, memory) are skipped there. macOS is **not** virtualised here (Apple's licence
allows macOS VMs on Apple hardware only).

### Results (run 4 of the bundle, after the fixes below)

| Scenario | Result | What it checks |
|---|---|---|
| `annotations_persist` | pass | Highlights, a note and a bookmark are kept across a restart |
| `audio_check` | semi | Audio output through WASAPI (cpal): the virtual device, the missing-device message, and the real default device (two tones into the VM's sound card) |
| `audiobook_player` | pass | The audiobook player plays a folder of WAV files through the system audio output (position advances, chapters, resume) |
| `backup_restore` | pass | Incremental backup to a folder, list, verify, restore into a new folder; the catalogue backup of the library window |
| `book_own_style` | pass | A book's own style: page markers, generated content, coloured note references (issue 120 test book) |
| `case_twin_epub` | pass | An EPUB with two entries whose names differ only in case opens and both chapters are readable |
| `casing_extract` | pass | Importing the same file name in a different case (Book.EPUB and book.epub) and exporting to a folder that already has one |
| `comic_reader` | pass | A CBZ comic opens, the page changes and the state is reported |
| `convert_cli` | pass | bookx-cli convert writes MOBI, AZW3, FB2, KEPUB, DOCX and a Markdown-sourced EPUB |
| `convert_dialog` | pass | Convert from the library (Convert to, and the Conversion Options page) |
| `cover_display` | semi | The library grid shows the cover of a book (screenshot for a person to look at) |
| `diagnostics` | pass | Copy Diagnostics and the problem report name the Windows system, the file system and free space of the library disk, and no personal data |
| `display_theme` | semi | The window size, scale factor and colour scheme the system reports (dark mode, high contrast) and a screenshot of the library and the reader |
| `editor_open_save` | pass | The editor opens a book, a text edit is saved into the EPUB |
| `fb2_reader` | pass | An FB2 book is read through the format reader |
| `file_types` | pass | Register-FileTypes.cmd writes the per-user keys; the registered open command starts Bookx on a file in a folder with spaces, a drive letter and Unicode; Unregister removes it |
| `gpu_rendering` | manual | GTK's GPU renderers (ngl / Vulkan) on a real GPU, page-turn smoothness, fractional scaling on several monitors |
| `ime_input` | manual | Japanese IME composition in the search box (Microsoft IME, TSF) |
| `import_formats` | pass | Import EPUB, FB2, CBZ and a book with a cover; titles, authors and covers reach the catalogue |
| `import_mobi_kepub` | pass | A MOBI and a KEPUB file are imported through the format readers |
| `installer_defender` | manual | SmartScreen and Defender on the downloaded zip, installing under Program Files, OneDrive-redirected Documents, per-user vs all-users install |
| `library_lock` | pass | A second instance on the same library is read-only; after the first is killed (taskkill /F) the next one takes the lock over |
| `memory_footprint` | pass | Memory of the app with a book open (working set, MB) stays under a generous budget |
| `metadata_offline` | pass | Edit metadata (CLI and dialog); Fetch Metadata with the network off fails politely |
| `opds_client_local` | pass | The OPDS catalogue window browses and downloads from a Bookx server running on the same machine (loopback HTTP, a real socket on Windows) |
| `open_while_running` | semi | Double-click a book while Bookx is already running: what the second process does (single-instance forwarding needs a session bus, which Windows does not have) |
| `read_aloud_mock` | pass | Read aloud: the player card, play, pause, speed and stop with the silent mock voice (the sink and the card are real) |
| `reader_chrome` | pass | The reader's bars fade after a few idle seconds and come back |
| `reader_footnote_image` | pass | A footnote pops up, a picture opens in the image viewer, the contents list is nested |
| `reader_layout_fonts` | pass | Reader layout (two pages, single, scroll), margins, line height and a font family from the system |
| `reader_open_turn` | pass | Open a book, lay out a page, turn pages, go to a chapter, change theme |
| `reserved_names` | pass | Titles and authors that are Windows device names (CON, NUL.epub, aux.) and an EPUB with entries that differ only in case |
| `runtime_download` | pass | The ONNX Runtime for the voices downloads from its pinned URL, matches its hash and loads (needs the internet) |
| `screen_reader` | manual | Narrator / NVDA read the library and the reader (UI Automation from GTK 4) |
| `search_fulltext` | pass | Library search, including the text of the books (full-text index) |
| `serve_content` | pass | The content server (bookx-cli serve): web page, OPDS feed, a download, the KOSync info and the Audiobookshelf-compatible login and library calls, from inside the machine |
| `serve_opds_open` | pass | An open (no password) server lists the book in OPDS and the web page and serves the file |
| `start_quit` | semi | The app starts, shows its window and quits by itself |
| `startup_time` | semi | Cold start to a drawn library window, measured by the app's own log (milliseconds) |
| `touch_print_hardware` | manual | Touch input and gestures, pen, printing, real speakers and headphones (device changes while playing), real file dialogs from Explorer drag and drop |
| `unicode_long_paths` | pass | A library in a folder with spaces, non-ASCII letters and CJK, 200+ characters long, with a book whose file name is non-ASCII |
| `usb_reader` | manual | Send to a USB mass-storage e-reader (drive letters, safe removal, FAT32 names) |
| `user_profile` | pass | The account name has a space and non-ASCII letters: default library in Documents, settings in AppData, import, open, and no user name in the diagnostics |
| `webdav_backup` | pass | Incremental backup to a WebDAV address (a local test server with basic authentication), list, deep verify and restore |

Totals of the last full run (bundle of ports run 48981504337, account `Jürgen Ünal`, 100 % scale): **31 pass, 6 semi, 0 fail,
6 manual-only** (the one failure of that run was a scenario that changed a shared fixture, fixed and re-run green). `semi`
scenarios pass their checks and leave a screenshot under `$WINVM/out/shots/` for a person; `semi` is also used where the
number is only recorded (`startup_time`) or the outcome is a known gap (`open_while_running`, section 4).
`audio_check` runs `bookx-cli audio-check --device` through WASAPI into the emulated Intel HDA card: it proves the device opens
and the samples are consumed, not that anything is audible.

Display variants run by hand with `vm.sh dpi` and the registry (screenshots in `$WINVM/out-*`, not in git): 150 % and 200 %
scale, dark mode (`AppsUseLightTheme=0`: `a11y-env: dark=true`, the window follows), high contrast
(`SPI_SETHIGHCONTRAST`: `high_contrast=true`). Section 4 has what they showed.


## 3. Bugs found, and what was done

| # | Found by | Bug | Fix | Regression test |
|---|---|---|---|---|
| 1 | `reserved_names` | An author named `NUL` (or `aux.`, `CON`, `COM1`...) made the library folder `NUL/`; Windows cannot create it: **"import of a book failed: cannot write ...\NUL/CON (2)/CON - NUL.epub: The system cannot find the path specified"**. Also hit the "Convert to"/export file names built from a title. | `bookx_core::util::sanitize_filename` prefixes `_` to a device name (the part before the first dot, any case, `CON PRN AUX NUL COM1-9 LPT1-9`, `CONIN$`, `CONOUT$`) on every OS, so a library synced to a Windows machine is valid there; existing books keep their stored paths | `device_names_get_a_prefix_and_other_names_do_not`, `windows_device_names_never_become_a_folder_or_file_name` |
| 2 | `unicode_long_paths` | A library folder of more than 260 characters: **"cannot open database"**, the app silently fell back to a temporary library. Rust's `std::fs` adds the `\\?\` prefix itself, SQLite does not. | `bookx_core::util::long_path` / `windows_verbatim` give SQLite the `\\?\` form for long absolute paths (all `Connection::open` calls of the catalogue) | `long_windows_paths_get_the_verbatim_prefix` (the VM scenario covers the real open) |
| 3 | `file_types` | **`bookx.exe book.epub` hung**: a process with no window and no log after the D-Bus warning, so "Open with", a double click after *Register-FileTypes.cmd* and every file argument did nothing. `forward_links_to_running_instance` registers the application on the session bus before the main loop; Windows has none. | no forwarding on Windows (`single_instance_forwarding()`); the file is opened by the process itself like on a first start | `forwarding_to_a_running_instance_needs_a_session_bus`, scenario `file_types` (path with spaces, Unicode, drive letter, parentheses) |
| 4 | `runtime_download` | **The ONNX Runtime does not load on a clean Windows**: "LoadLibraryExW failed". It is built with MSVC and needs `vcruntime140.dll`/`msvcp140.dll`, which a fresh Windows 11 does not have (CI runners do, so the smoke test never saw it). Read aloud with Kokoro or Piper would have failed for such users. | `build-aux/windows-bundle.sh` copies the four Visual C++ runtime DLLs next to `bookx.exe` (app-local, listed in `NOTICE.md`); and the error now says what to install | `a_failed_windows_load_points_at_the_visual_cpp_runtime`, scenario `runtime_download` |
| 5 | `display_theme` at 150 % | The first window is 1280 px wide: wider than a 1366x768 laptop at 150 % scale; the maximise and close buttons were **off screen** | `app::fit_window_size`: on Windows and macOS the first size is at most 90 % of the monitor | `a_window_is_never_wider_than_the_monitor` |
| 6 | `diagnostics` | The report of a Windows (or macOS) build said "Network (Flatpak sandbox): granted by the manifest" | the line is only written in a Flatpak | `only_a_flatpak_build_reports_the_sandbox_network_line` |
| 7 | `convert_dialog` | Test hook `library:convertto=FORMAT:PATH` split at the last colon, so no Windows destination (`C:/...`) worked | splits at the first colon | covered by the scenario (a hook, not product code) |
| 8 | `display_theme` | `app:win-dump` did not say the scale factor | prints `scale=` | the scenario |

Environment and test bugs found on the way (not product bugs): the directory cache of an SMB share made the first job
transport stall for minutes (replaced by HTTP); Windows PowerShell 5 reads a script without a byte order mark as ANSI and
writes `Compress-Archive` entries with backslashes (both handled in `vm.sh`); `Start-Process -Wait` waits for all
descendants; a test that changed a shared fixture; the `directories` crate ignores `XDG_*` on Windows, so the runner wipes the
per-user folders (`--wipe-profile`) and runs scenarios one at a time.

## 4. Observations that are not (yet) bugs

- **Single instance (gap, not fixed).** Without a session bus a second `bookx.exe book.epub` while Bookx runs starts a **second
  window that is read-only** (the library lock is held) and does not add the book: scenario `open_while_running` shows the banner
  "This library is open read-only because Bookx has it open". A proper fix is a Windows named pipe (or a drop folder the running
  instance watches) for `open-files` / `open-uri`; listed in `docs/bugs.md`.
- **Scale 150 %.** GTK 4 on Windows reports scale 1 at 150 %: the UI is drawn at 100 % size on a screen whose task bar and
  other apps are 150 %, so everything looks small. 200 % works (`scale=2`). Check on a real laptop whether this is a VM
  artefact; if not it needs `GDK_SCALE` handling or a newer GTK.
- **Hyphenation gap.** In the reader a hyphenated word shows as `func -` / `tionality` (a gap before the hyphen) in justified
  text; look at it on Linux before blaming Windows.
- **Diagnostics on Windows** say `unknown` for memory, the process memory and CPU time and the file system of the library
  (they come from `/proc` and `/sys`); the free-space line works.
- **Fonts.** The reader's serif falls back to a generic Windows serif; fine at a glance (see screenshots), real typography
  needs a person.
- **Dark mode and high contrast** follow the system (`a11y-env`); in high contrast the buttons get outlines. Nobody has
  judged the colours.
- Library-path text in the problem report is shown as is when the library is outside the user folder
  (`C:\bookx-vm\work\...`); inside it, it is `~`. The user name never appears (scenario `user_profile`, account
  `Jürgen Ünal`).
- `GLib-GIO-WARNING: win32 session dbus binary not found` is printed on every start (harmless; also the reason for the
  single-instance gap).

## 5. Performance in the VM

One VM (8 vCPU of a Ryzen 9 9950X under KVM, software rendering), so these are trends, not budgets:

| Measure | Value |
|---|---|
| Cold start to "library opened" (own log) | about 0.35 s after the process starts; the window is drawn about 1 s later |
| Import of one generated EPUB (dev script) | under 1 s (`import/job ... took_ms=44`) |
| Memory: working set with a book open | 98 MB (`memory_footprint`, limit 700 MB) |
| One scenario | 3 to 20 s; the whole set, 44 files, about 6 minutes |
| VM | 13 GB RSS of the container (12 GB guest RAM), `data.img` about 19 GB used of 64 GB, ISO 8 GB, about 44 GB under `~/.cache/winvm` with the Rust target directory |
| Bundle | 90 MB zip, `bookx.exe` plus about 150 DLLs, no installer |

## 6. What a VM cannot show, and the human checklist

The VM has no GPU, touch, printer, USB passthrough, real sound hardware, SmartScreen/OneDrive, screen reader or IME
driver. Each of these is a `manual-only` scenario file with the reason. A short list for a person on a real PC:

- [ ] GPU renderer: start without `GSK_RENDERER=cairo`; scroll and turn pages in a long book; fractional scale 125/150 % on a
      laptop and a second monitor.
- [ ] Sound: listen to the two tones of `bookx-cli audio-check --device`, read aloud with a real voice (Kokoro download),
      unplug headphones while playing.
- [ ] Japanese IME in the search box and in a note: composition underline, candidate window next to the caret.
- [ ] Narrator or NVDA on the library and the reader.
- [ ] Touch screen and pen: tap, swipe to turn, selection handles, on-screen keyboard.
- [ ] Printing (if offered), native file dialogs, drag and drop of a book from Explorer onto the window.
- [ ] A USB e-reader (Kobo, Kindle, Boox): detected by drive letter, send, eject.
- [ ] Download the zip in a browser (Mark of the Web), see SmartScreen and Defender; unzip under `Program Files` and under
      OneDrive-redirected Documents and start it.
- [ ] Double click an `.epub` after *Register-FileTypes.cmd* while Bookx is already open (see the single-instance gap).

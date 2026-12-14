# The Windows bundle in a real Windows VM

Status: working, every feature of the matrix run on 2026-12-13 | Internal note, not for the wiki | Follows [port-windows-macos.md](port-windows-macos.md)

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
build-aux/winvm/vm.sh watch                           # a visible run of every scenario in priority order (section 2a)
build-aux/winvm/vm.sh screens [1x|200]                # the curated wiki screenshots of the current display scale
build-aux/winvm/vm.sh prep                            # quiet the desktop: no OneDrive or notification pop-ups, no sleep
build-aux/winvm/vm.sh run job.ps1                     # any PowerShell file inside the VM
build-aux/winvm/vm.sh shot a.png                      # screenshot of the VM screen (QEMU monitor)
build-aux/winvm/vm.sh dpi 150                         # display scale of the user (100|125|150|200), reboots
build-aux/winvm/vm.sh user 'Jürgen Ünal'              # a non-ASCII account with space, logged on at the next boot
build-aux/winvm/vm.sh stop | down | wipe              # shut down | remove the container | delete the disk
```

**Web viewer (VNC in the browser): <http://localhost:8006>** (`vm.sh up` publishes container port 8006 on 127.0.0.1 and warns when it does not answer; the page is noVNC and shows the real Windows desktop, where the Bookx windows appear: the scenario runner and the Bookx windows run in the logged-on desktop session of the watcher, not in a hidden one). Ports 8080-8085 of the guest are published on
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

### 2a. The visible run (`vm.sh watch`)

`vm.sh watch [--pause S] [--slow F] [runner args]` runs every scenario in the priority order of
`build-aux/ports-scenarios/order.txt` (start and the library, the reader, annotations, formats, library tools, the editor,
preferences and appearance, audio, servers and tools, the long tail) with the window in front: after every command of a dev
script the runner waits `--pause` seconds (default 1.5), `--slow` stretches every `wait:`, `build-aux/winvm/watch.ps1` (started in the
desktop session by the runner) shows the scenario name and its title in a bar at the top of the screen (always on top, no focus,
mouse clicks fall through), keeps the mouse pointer over the window in front (so the browser view shows where things happen)
and takes a full-screen screenshot every four seconds into `$OUT/watch/`; `vm.sh` copies all screenshots to `$WINVM/shots/`.
Windows are not minimised. A scenario file can opt out of the added pauses with `watch = false`. Open <http://localhost:8006>
before starting it. A plain run (`vm.sh scenarios`) is the same without pauses and takes about 25 minutes.

Screenshots: `vm.sh screens 1x` (after `vm.sh dpi 100`) and `vm.sh screens 200` (after `vm.sh dpi 200`) run the `screens` scenario, which
starts the app per scene and takes a **whole-screen** picture of the real Windows desktop (window frame, task bar, the
evaluation watermark) with `screenshot.ps1`. The curated set is copied under descriptive names to
`~/.cache/port-screens/windows/` (`library`, `library-selection`, `reader-light|dark|sepia`, `reader-menu`, `reader-book-map`,
`book-own-style`, `editor`, `editor-check`, `preferences`, `preferences-reading`, `about`, `dialog-shortcuts`, `dialog-statistics`,
`dialog-report`, each as `NAME-1x.png` and `NAME-200.png`). They are not in git (size); the wiki will need to crop and frame them.

### 2b. Results (bundle of ports run 49129367072, account `Jürgen Ünal`, 100 % scale)

| Scenario | Result | What it checks |
|---|---|---|
| `start_quit` | semi (5 checks, 3 s) | The app starts, shows its window and quits by itself |
| `library_selection_menus` | pass (16 checks, 11 s) | Library window: selecting books, the selection header, the main and book menus, marks, favourites and the sidebar |
| `cover_display` | semi (4 checks, 8 s) | The library grid shows the cover of a book (screenshot for a person to look at) |
| `import_formats` | pass (12 checks, 12 s) | Import EPUB, FB2, CBZ and a book with a cover; titles, authors and covers reach the catalogue |
| `reader_open_turn` | pass (9 checks, 13 s) | Open a book, lay out a page, turn pages, go to a chapter, change theme |
| `reader_menu_typography` | pass (9 checks, 16 s) | Reader menu and Appearance popover, text options, hyphenation and optimal breaks, style tweaks, the reading ruler |
| `reader_chrome` | pass (3 checks, 16 s) | The reader's bars fade after a few idle seconds and come back |
| `reader_layout_fonts` | pass (4 checks, 10 s) | Reader layout (two pages, single, scroll), margins, line height and a font family from the system |
| `reader_footnote_image` | pass (4 checks, 10 s) | A footnote pops up, a picture opens in the image viewer, the contents list is nested |
| `book_own_style` | pass (5 checks, 9 s) | A book's own style: page markers, generated content, coloured note references (issue 120 test book) |
| `reader_looks_footer_goto` | pass (9 checks, 17 s) | Per-book looks and profiles, your own themes, the night schedule, the footer, Go to, jump history and printed page labels |
| `reader_select_notes_map` | pass (10 checks, 20 s) | Selecting text (handles, keyboard), highlights and notes in the sidebar, the book map, speed reading, vocabulary and reading statistics |
| `annotations_persist` | pass (6 checks, 19 s) | Highlights, a note and a bookmark are kept across a restart |
| `annotations_notes_export` | pass (18 checks, 32 s) | Annotations: import Kindle clippings, highlights stay anchored, export (Markdown, Readwise, Kindle), the notes window and the history |
| `lookup_dict_vocab` | pass (8 checks, 15 s) | Look-up (dictionary offer, Wikipedia offline), saved words, own definitions and the vocabulary window |
| `reader_formats_rtl_vertical` | pass (29 checks, 40 s) | Fixed-layout and right-to-left books, vertical Japanese text, a book that cannot be opened and a copy-protected book |
| `pdf_reader` | pass (9 checks, 28 s) | PDF: open, navigate, outline, select and highlight with a note, search, crop and invert, bookmarks, reflow, narrow menu |
| `fb2_reader` | pass (2 checks, 8 s) | An FB2 book is read through the format reader |
| `comic_reader` | pass (6 checks, 6 s) | A CBZ comic opens, the page changes and the state is reported |
| `comic_settings` | pass (7 checks, 10 s) | Comic reading settings in Preferences (direction, fit, guided view, grey), per-book memory and e-ink, thumbnails and the next volume |
| `search_fulltext` | pass (8 checks, 14 s) | Library search, including the text of the books (full-text index) |
| `library_shelves_saved` | pass (18 checks, 20 s) | Shelves (create, add, drop books on them, open), saved searches and virtual libraries, several libraries and the background jobs list |
| `library_catalogue_tools` | pass (18 checks, 14 s) | Catalogue tools: custom columns, search and replace, records by ISBN, series, authors, tag tree, notes on authors, editions, citations |
| `library_health_attention` | pass (13 checks, 9 s) | Library Health (check, trash, undo, tabs, tidy), file integrity, needs attention, duplicates and the undo toast |
| `library_trackers_preflight` | pass (7 checks, 19 s) | Reading trackers (Goodreads export preview and import) and the checks before sending or converting a book with no title or author |
| `library_lock` | pass (7 checks, 13 s) | A second instance on the same library is read-only; after the first is killed (taskkill /F) the next one takes the lock over |
| `open_while_running` | pass (16 checks, 22 s) | Double-click a book while Bookx is already running: the second process hands the file to the first one (loopback socket, signed request), which adds the book and comes to the front; a start without a file only brings the window forward |
| `file_types` | pass (9 checks, 7 s) | Register-FileTypes.cmd writes the per-user keys; the registered open command starts Bookx on a file in a folder with spaces, a drive letter and Unicode; Unregister removes it |
| `editor_open_save` | pass (5 checks, 10 s) | The editor opens a book, a text edit is saved into the EPUB |
| `editor_window_prefs_palette` | pass (9 checks, 19 s) | The editor: window layout at 900 px, the Book menu, the command palette, editor preferences, view and colour schemes |
| `editor_fits_screen` | pass (6 checks, 7 s) | The editor window is not wider than the screen (1380x860 does not fit a 1280x800 screen; the buttons on the right were off screen) |
| `editor_edit_search_tags` | pass (14 checks, 17 s) | Editing: find and replace in several modes, tag actions, the table of contents, splitting and merging, snippets, special characters, files |
| `editor_check_reports_history` | pass (8 checks, 17 s) | Checking the book (problems list), reports, checkpoints, compare, revert, fix and clean, styles tools, accessibility, spelling |
| `editor_preview_css` | pass (6 checks, 11 s) | Preview and Live CSS in the editor: synchronised scrolling, click to select the source, reload, the style of a paragraph |
| `editor_code_spelling_fonts` | pass (20 checks, 26 s) | Editor code view (syntax, marks, pairs, hidden characters, format, insert, auto close), spelling with a dictionary and a personal one, fonts and the cover |
| `editor_plugin_trim` | pass (15 checks, 15 s) | A WebAssembly plugin in the editor (Tools, Plugins): the example plugin trims trailing white space, one checkpoint, and a plugin that is not switched on offers nothing |
| `editor_links_narration_settings` | pass (28 checks, 36 s) | Editor: external links check and download, repair, narration into the EPUB and its playback, open from the command line; Settings Backup |
| `prefs_window_search_shortcuts` | pass (11 checks, 12 s) | Preferences: the pages, search, keyboard shortcuts (rebind, conflict, export, import), the command palette, language, settings backup, sources priority |
| `prefs_mcp_safe_mode` | pass (15 checks, 7 s) | The AI assistants (MCP) settings page, safe mode, patches and extensions, the update behaviour of the build |
| `display_theme` | semi (5 checks, 8 s) | The window size, scale factor and colour scheme the system reports (dark mode, high contrast) and a screenshot of the library and the reader |
| `display_scale` | semi (6 checks, 8 s) | The display scale: what GTK reports for the window (scale factor, surface scale, text DPI, GTK version) and that the first window fits the screen; run at 100, 125, 150, 175 and 200 % with vm.sh dpi |
| `screens` | semi (32 checks, 245 s) | Screenshots of the real GTK UI of this platform for the wiki: library, reader (light, dark, sepia), the book's own style, editor, preferences, About and dialogs (whole screen, taken in the desktop session) |
| `audiobook_player` | pass (8 checks, 8 s) | The audiobook player plays a folder of WAV files through the system audio output (position advances, chapters, resume) |
| `audiobook_library_mini` | pass (9 checks, 11 s) | Audiobooks in the library (badges, the Audiobooks window, empty state), the mini player bar, listening statistics |
| `read_aloud_mock` | pass (4 checks, 10 s) | Read aloud: the player card, play, pause, speed and stop with the silent mock voice (the sink and the card are real) |
| `read_aloud_settings_save` | pass (7 checks, 19 s) | Read aloud settings page, saving a chapter and the book as audio with the silent mock voice, and a voice server that is not there |
| `audio_check` | semi (3 checks, 5 s) | Audio output through WASAPI (cpal): the virtual device, the missing-device message, and the real default device (two tones into the VM's sound card) |
| `convert_dialog` | pass (9 checks, 10 s) | Convert from the library (Convert to, and the Conversion Options page) |
| `convert_cli` | pass (12 checks, 0 s) | bookx-cli convert writes MOBI, AZW3, FB2, KEPUB, DOCX and a Markdown-sourced EPUB |
| `metadata_offline` | pass (9 checks, 11 s) | Edit metadata (CLI and dialog); Fetch Metadata with the network off fails politely |
| `serve_content` | pass (7 checks, 4 s) | The content server (bookx-cli serve): web page, OPDS feed, a download, the KOSync info and the Audiobookshelf-compatible login and library calls, from inside the machine |
| `serve_opds_open` | pass (6 checks, 4 s) | An open (no password) server lists the book in OPDS and the web page and serves the file |
| `opds_client_local` | pass (7 checks, 18 s) | The OPDS catalogue window browses and downloads from a Bookx server running on the same machine (loopback HTTP, a real socket on Windows) |
| `backup_restore` | pass (9 checks, 15 s) | Incremental backup to a folder, list, verify, restore into a new folder; the catalogue backup of the library window |
| `webdav_backup` | pass (8 checks, 3 s) | Incremental backup to a WebDAV address (a local test server with basic authentication), list, deep verify and restore |
| `diagnostics` | pass (13 checks, 6 s) | Copy Diagnostics and the problem report name the Windows system, the file system and free space of the library disk, and no personal data |
| `import_mobi_kepub` | pass (5 checks, 8 s) | A MOBI and a KEPUB file are imported through the format readers |
| `reserved_names` | pass (9 checks, 8 s) | Titles and authors that are Windows device names (CON, NUL.epub, aux.) and an EPUB with entries that differ only in case |
| `casing_extract` | pass (3 checks, 0 s) | Importing the same file name in a different case (Book.EPUB and book.epub) and exporting to a folder that already has one |
| `case_twin_epub` | pass (5 checks, 9 s) | An EPUB with two entries whose names differ only in case opens and both chapters are readable |
| `unicode_long_paths` | pass (9 checks, 12 s) | A library in a folder with spaces, non-ASCII letters and CJK, 200+ characters long, with a book whose file name is non-ASCII |
| `user_profile` | pass (11 checks, 10 s) | The account name has a space and non-ASCII letters: default library in Documents, settings in AppData, import, open, and no user name in the diagnostics |
| `library_scale` | pass (9 checks, 43 s) | A library of 3000 books stays responsive: Calibre import, the grid and table views, select all, search |
| `startup_time` | semi (4 checks, 2 s) | Cold start to a drawn library window, measured by the app's own log (milliseconds) |
| `memory_footprint` | pass (3 checks, 12 s) | Memory of the app with a book open (working set, MB) stays under a generous budget |
| `runtime_download` | pass (2 checks, 2 s) | The ONNX Runtime for the voices downloads from its pinned URL, matches its hash and loads (needs the internet) |
| `gpu_rendering` | manual | GTK's GPU renderers (ngl / Vulkan) on a real GPU, page-turn smoothness, fractional scaling on several monitors |
| `ime_input` | manual | Japanese IME composition in the search box (Microsoft IME, TSF) |
| `installer_defender` | manual | SmartScreen and Defender on the downloaded zip, installing under Program Files, OneDrive-redirected Documents, per-user vs all-users install |
| `screen_reader` | manual | Narrator / NVDA read the library and the reader (UI Automation from GTK 4) |
| `touch_print_hardware` | manual | Touch input and gestures, pen, printing, real speakers and headphones (device changes while playing), real file dialogs from Explorer drag and drop |
| `usb_reader` | manual | Send to a USB mass-storage e-reader (drive letters, safe removal, FAT32 names) |

**Totals: 59 pass, 7 semi, 0 fail, 6 manual-only** (72 files, 66 are run; `opds_client_local` needed `BOOKX_OFFLINE` unset because localhost OPDS follows Offline mode, fixed in the scenario). The visible run (`vm.sh watch`, pauses of 1.5 s, the same scenarios in priority order) on the previous bundle gave 58 pass, 7 semi, 0 fail, 6 manual-only in about an hour. `semi` = the checks pass and a screenshot is left for a person (or a number is only recorded).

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
| 9 | `open_while_running` (the gap of section 4 of the first run) | A second `bookx.exe book.epub` while Bookx runs started a second read-only window | Single instance over a loopback socket with a signed request (`src/single_instance.rs`, bug 46 in [bugs.md](bugs.md), record in [security.md](security.md)) | 7 unit tests, the scenario on the real bundle |
| 10 | `reader_select_notes_map`, `lookup_dict_vocab` | **The process dies with an access violation** (call through a null pointer) on keyboard selection in the reader and on saving a vocabulary word: `gtk_accessible_announce` on GTK's test backend, which has no `announce` function (found with gdb in the VM, [port-windows-a11y.md](port-windows-a11y.md)) | `PageArea::say` announces only through backends that can (bug 49); the backend stays off on Windows (`GTK_A11Y=none`) because MSYS2's GTK has no UI Automation backend | `a11y::only_contexts_that_implement_announce_are_asked_to`, scenario `a11y_backend_selection_vocab` |
| 11 | `reader_select_notes_map` | Reading Statistics: `<1 min` read as markup (all systems) | escaped (bug 47) | `a_duration_under_a_minute_is_safe_in_markup` |
| 12 | `annotations_notes_export` | A remembered Notes view at start-up: GTK warning, wrong page (all systems) | page built first (bug 48) | Broadway scenario `notes_view_restored` |
| 13 | the first screenshots | `func -` gap in justified text: Georgia has no U+2010 | Pango's own breaking for such fonts (bug 50) | `a_font_without_the_hyphen_glyph_keeps_pangos_own_breaking` |
| 14 | `diagnostics` | `unknown` memory, CPU time and file system on Windows | sysinfo (already in), and a Windows path match for the file system (bug 51) | `a_windows_drive_holds_its_folders_whatever_the_spelling`, scenario `diagnostics` |
| 15 | the visible run | The editor window (1380x860) was wider than a 1280x800 screen: buttons and preview off screen | `app::fitted_to_screen` for the editor too (bug 53) | `a_window_is_never_wider_than_the_monitor`, scenario `editor_fits_screen` |

Environment and test bugs found on the way (not product bugs): the directory cache of an SMB share made the first job
transport stall for minutes (replaced by HTTP); Windows PowerShell 5 reads a script without a byte order mark as ANSI and
writes `Compress-Archive` entries with backslashes (both handled in `vm.sh`); `Start-Process -Wait` waits for all
descendants; a test that changed a shared fixture; the `directories` crate ignores `XDG_*` on Windows, so the runner wipes the
per-user folders (`--wipe-profile`) and runs scenarios one at a time.

## 4. Observations that are not (yet) bugs

- **Display scale (bug 52, a GTK limit).** Measured with the `display_scale` scenario (`app:win-dump`) at the five scales, 1280x800 screen,
  GTK 4.24.2, the same bundle:

  | Windows scale | window (logical) | `scale` / `surface_scale` | text DPI (`xft_dpi`) |
  |---|---|---|---|
  | 100 % | 1152x720 | 1 / 1.00 | 96 |
  | 125 % | 1152x720 | 1 / 1.00 | 120 |
  | 150 % | 1152x720 | 1 / 1.00 | 144 |
  | 175 % | 1152x716 | 1 / 1.00 | 168 |
  | 200 % | 576x352 | 2 / 2.00 | 96 |

  GTK 4 on Windows takes the monitor scale as `floor(dpi / 96)`: 1 for 100 to 199 %, 2 at 200 %, and ignores `GDK_SCALE` and
  `GDK_DPI_SCALE` (probed with the bundle's own GTK through ctypes). So at 125 to 175 % the text is at the right size (it follows the
  system DPI) but icons, paddings and bars are drawn at 100 %: that is the "looks small" the owner saw. The first window fits the screen
  at every scale (90 % of the monitor, bug 5). A fix inside Bookx would mean scaling every metric of the CSS by hand. The one switch that
  gives proportional UI today is GTK's own `GDK_WIN32_DISABLE_HIDPI=1` (Windows then stretches the window as for an old program: right
  size, softer text); screenshots of both ways are in `$WINVM/shots/dpi150-*.png`. Nobody has judged it on a real laptop.
- **No screen reader support on Windows** (bug 49, [port-windows-a11y.md](port-windows-a11y.md)): the GTK of the bundle (MSYS2) is built without AccessKit, GTK's only UI Automation bridge, and falls back to its test backend; the UI Automation tree of the Bookx window is empty (0 descendants, `build-aux/winvm/uia-dump.ps1`). The crash that this backend caused (announcing through it) is fixed; the backend stays off (`GTK_A11Y=none`, `BOOKX_WIN_A11Y=1` switches it on). The screen reader scenario stays manual until a GTK with AccessKit is bundled.
- **Fonts.** The reader's default serif is Georgia (oldstyle numerals); fine at a glance, real typography needs a person.
- **Dark mode and high contrast** follow the system (`a11y-env`); in high contrast the buttons get outlines. Nobody has judged the colours.
- Library-path text in the problem report is shown as is when the library is outside the user folder
  (`C:\bookx-vm\work\...`); inside it, it is `~`. The user name never appears (scenarios `user_profile`, `diagnostics`).
- `GLib-GIO-WARNING: win32 session dbus binary not found` is printed on every start (harmless; D-Bus is not used on Windows).
- A GTK warning "Invalid text buffer iterator" appears when the dev hook `editor:addheading` runs after other edits in the same file
  (found on the way, in a combination of dev hooks only; the split/merge scenario runs it in a fresh window). Not investigated.
- `platform.update` (no self-update, no phone-home) is still covered only by unit tests: a test that proves "no outgoing connection" needs a
  positive control (a feature that does call out through a recording proxy); the one tried did not reach the proxy and was dropped.

## 5. Performance in the VM

One VM (8 vCPU of a Ryzen 9 9950X under KVM, software rendering), so these are trends, not budgets:

| Measure | Value |
|---|---|
| Cold start to "library opened" (own log) | about 0.35 s after the process starts; the window is drawn about 1 s later |
| Import of one generated EPUB (dev script) | under 1 s (`import/job ... took_ms=44`) |
| Memory: working set with a book open | 98 MB (`memory_footprint`, limit 700 MB) |
| One scenario | 3 to 20 s; the whole set, 72 files, about 25 minutes (a visible run takes longer) |
| VM | 13 GB RSS of the container (12 GB guest RAM), `data.img` about 19 GB used of 64 GB, ISO 8 GB, about 44 GB under `~/.cache/winvm` with the Rust target directory |
| Bundle | 90 MB zip, `bookx.exe` plus about 150 DLLs, no installer |

## 6. What a VM cannot show, and the human checklist

The VM has no GPU, touch, printer, USB passthrough, real sound hardware, SmartScreen/OneDrive, screen reader or IME
driver. Each of these is a `manual-only` scenario file with the reason (`gpu_rendering`, `ime_input`, `installer_defender`, `screen_reader`,
`touch_print_hardware`, `usb_reader`). Everything else of the [feature matrix](port-feature-matrix.md) has an `auto` or `semi`
scenario on Windows (the one exception is listed in section 4). A short list for a person on a real PC:

- [ ] GPU renderer: start without `GSK_RENDERER=cairo`; scroll and turn pages in a long book; fractional scale 125/150 % on a
      laptop and a second monitor (section 4: is the chrome at 100 % there too?).
- [ ] Sound: listen to the two tones of `bookx-cli audio-check --device`, read aloud with a real voice (Kokoro download),
      unplug headphones while playing.
- [ ] Japanese IME in the search box and in a note: composition underline, candidate window next to the caret.
- [ ] Narrator or NVDA on the library and the reader: only once the bundle has a GTK with AccessKit (nothing to read today, [port-windows-a11y.md](port-windows-a11y.md)).
- [ ] Touch screen and pen: tap, swipe to turn, selection handles, on-screen keyboard.
- [ ] Printing (if offered), native file dialogs, drag and drop of a book from Explorer onto the window.
- [ ] A USB e-reader (Kobo, Kindle, Boox): detected by drive letter, send, eject.
- [ ] Download the zip in a browser (Mark of the Web), see SmartScreen and Defender; unzip under `Program Files` and under
      OneDrive-redirected Documents and start it.
- [ ] Double click an `.epub` after *Register-FileTypes.cmd* while Bookx is already open: the window should come to the front
      (the VM proves the book is added; Windows may only flash the task bar button when another program has the focus).
- [ ] A system Hunspell dictionary for the spell checker (the scenario uses a dictionary in `BOOKX_HUNSPELL_USER`).

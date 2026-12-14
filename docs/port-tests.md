# Unit tests on Windows and macOS

Internal notes for the `ports` workflow (`.github/workflows/ports.yml`, overview in [port-windows-macos.md](port-windows-macos.md)).
Goal: the lib tests of every crate pass on Windows x64 (MSYS2 UCRT64, GNU target), macOS arm64 and macOS x86_64, without
weakening any Linux test. The workflow is not part of the `required` gate and does not run on ordinary Rust pull requests, but **its test steps are
honest**: see "A red test is a red step".

## A red test is a red step

The two test steps (*Unit tests of the GTK-free crates*, *Integration tests, doctests and app unit tests*) used to be
`continue-on-error`, so a failing test never turned the job red and five Windows failures sat unnoticed for several runs.
Now:

* every crate still runs after a failure, so one run lists every failing test (the tables and the "Failing tests" block);
* each failed test is recorded in `ports-logs/failures-LABEL.tsv` (`group`, `crate`, `test`; a crate that does not build or
  times out is recorded as `*`);
* at the end of the step `build-aux/ports-verdict.sh` compares the record with `build-aux/ports-known-failures.txt` and the step
  **fails** when a test failed that is not in the list, and **also** when a listed test no longer fails (delete the line: the
  list only shrinks);
* the steps are not `continue-on-error` in `package-desktop.yml`, which both `ports.yml` and `release.yml` call (the release
  passes `with_tests: true`), so a release never publishes a package of a platform whose tests fail. The audit step
  (`cargo check`) stays informational: the release build that follows fails on a real compile error;
* the list is empty today and should stay empty. A line is `label | group | crate | test | reason | owner | date`, with an
  issue or `docs/bugs.md` row in the reason; the file explains the fields. A flaky test must not be listed (it would turn the
  step red whenever it happens to pass): fix it;
* the logic is tested by `build-aux/tests/test_ports_verdict.py` (the verdict, and `ports-steps.sh` with a fake `cargo`) and
  `build-aux/tests/test_release_workflows.py` (no `continue-on-error` on the test steps, the release runs them).

## How to run

* In CI: the `ports` workflow, steps *Unit tests of the GTK-free crates* (`build-aux/ports-steps.sh test LABEL`) and
  *Integration tests, doctests and app unit tests* (`ports-steps.sh extra LABEL`). Every crate runs even when an earlier one
  failed (the step fails at the end); the job summary has one table per group and a "Failing tests" block listing every failed test with the first
  line of its panic message. The raw logs are the `bookx-<os>-logs` artifacts (`ports-logs/`).
* Locally on a Mac or in an MSYS2 UCRT64 shell: `build-aux/ports-steps.sh test mac-local` (output to stdout when
  `GITHUB_STEP_SUMMARY` is unset). On a Mac run `build-aux/ports-steps.sh loopback` once first (see below).
* `extra` runs integration tests (`--tests`, tests whose name contains `budget` or `perf` skipped: debug builds on shared
  runners say nothing about performance), doctests, and `cargo test -p bookx --bin bookx` (the app's unit tests; they need no
  display, anything that does fails and shows up in the list).

## What was wrong, and the fix

Failures found in run 48536618388 (Windows: 12 of 19 crates passed, macOS arm64: 16 of 19; macOS x86_64 failed exactly like
arm64: the same 9 tests).

| Test (crate) | OS | Cause | Fix |
|---|---|---|---|
| `command::the_program_must_be_an_absolute_path`, `substitution_cannot_add_words` (`bookx-audio`, `bookx-tts`) | Windows | tests used `/usr/bin/pacat`, not absolute on Windows | **Test**: `abs()` helper builds `/x` or `C:/x` |
| `command::split_words` (same) | Windows | **Code**: an unquoted `\` escaped the next character, so a player set as `C:\Tools\play.exe` became `C:Toolsplay.exe` | `split_words` treats `\` as an ordinary character on Windows (`split_words_as(spec, backslash_is_path)`); regression test `a_backslash_is_a_path_separator_on_windows_and_an_escape_elsewhere` runs both modes on Linux. Quoted words are unchanged |
| `discover::a_mixed_folder_imports_...` (`bookx-audiobooks`) | Windows | expected `sub/c.epub`, got `sub\c.epub` | **Test**: expectations built from path components joined with `/` |
| `places::a_gvfs_folder_lists_only_the_mounts_that_hold_files` (`bookx-backup`) | Windows | GVfs mount names contain `:`, not creatable on NTFS | **Test**: `#[cfg(unix)]` (GVfs is a Linux desktop service) |
| `settings::old_destinations_gain_book_backup...` (`bookx-backup`) | Windows | label is `/mnt/usb\Bookx Backup` (joined with the OS separator) | **Test**: expectation built with `Path::join` |
| `deep::engines_and_their_failures` (`bookx-cli`) | Windows | Deep Check is KOReader's Linux build; on Windows it correctly says it is unavailable | **Test**: `#[cfg(unix)]`, plus `deep_check_says_it_is_unavailable_without_unix` for the other side |
| `mtp::*` x4 (`bookx-serve`) | Windows | fixture dirs named `mtp:host=...` | **Test**: module `#[cfg(all(test, unix))]` (GVfs MTP is Linux only) |
| `devices::target_dirs` | Windows, macOS | `Books` and `books` are the same folder on a case-insensitive volume, so `Books` is returned | **Test**: accepts either spelling when the volume folds case, checks it resolves to the existing folder |
| `devices::default_roots` | Windows, macOS | asserted that `/run/media`, `/media`, `/mnt` roots exist | **Test**: only asserted on Linux |
| `devices::send_to_kindle...`, `send_to_generic...`, `listing_the_top_level_of_a_kobo...` | Windows | `ends_with("/documents/...")` and `/`-joined names | **Test**: `Path::ends_with(Path::join(..))`, names normalised to `/` |
| `devices::a_kindle_sends_to_the_folder_the_user_chose_and_lists_it` | Windows, macOS | `send` returns the canonical path (`\\?\D:\...`, `/private/var/...`), `list` the mount's own | **Test**: compares canonical paths. Note: the `\\?\` prefix is shown to users by `send`'s return value; harmless today, strip it if the UI ever displays it |
| `identity::sysfs_identity_reads_usb_scsi_and_filesystem_facts` | macOS | **Code**: the USB path was made relative to the *non-canonical* sysfs root while the block directory is canonical (macOS temp dirs are symlinks; real `/sys` is not, so Linux never saw it) | `SysfsIdentity::identify` canonicalises its root first; regression test `a_sysfs_root_that_is_a_symlink_still_gives_a_relative_usb_path` (symlinked root, fails before the fix on Linux) |
| `routes::*` x6 (`bookx-serve`) | Windows | Git checked the docs and sources out with CRLF (`core.autocrlf=true` on the runner); the tests compare them byte for byte with `<!-- x:begin -->\n` markers | **Repo**: `.gitattributes` with `* text=auto eol=lf`. Every file in the index is already LF; this only changes working trees. It also keeps shell scripts runnable under MSYS2 |
| `fetch::*` x4 (`bookx-sources`) | macOS | tests bind `127.0.0.2`, `.11` ... `.14`; macOS only has `127.0.0.1` | **Environment**: the SSRF guard trusts hosts, not ports, so parallel tests each need their own loopback host and cannot share `127.0.0.1`. `ports-steps.sh loopback` adds the aliases (`ifconfig lo0 alias`, passwordless sudo on the runners); it runs by itself in `test` and `extra`. The tests were not changed |
| `download::origin_tests::the_last_origin_is_waited_for_however_slow` (`bookx-tts`) | macOS | **Test**: `quick()` carries a 100 KB/s minimum speed meant for origins that have another one behind them, and the test gave it to the *last* origin, whose tuning is the caller's as given. The server's 16 KB per 120 ms (133 KB/s) was only just over it | the test passes `min_speed: None`, which is what production does for a last origin |

The first run of the new `extra` step (integration tests, doctests, app unit tests) found more:

| Test | OS | Cause | Fix |
|---|---|---|---|
| `bookx-store` Calibre import tests, `bookx-cli` `library_health` copy test | Windows | **Code**: with `--absolute` the stored book path was `<canonical library dir>/` + `Frank Herbert/Dune (1)` + `/Dune.epub`. `canonicalize` returns a `\\?\` path on Windows and a verbatim path does not accept `/`, so the files could not be read | `calibre_file` pushes the components one by one; unit test `calibre_files_are_joined_by_component_...` (only meaningful on Windows: there is no Linux way to make the old code fail, the integration tests are the regression test) |
| device `send` (`write_new_file`) | Windows, macOS | **Code**: returned the canonical path (`\\?\D:\...`, `/private/var/...`) while `list` and the caller use the mount's own spelling, so `send(..)` and `list(..)` disagreed and a user would see the `\\?\` form | the returned path is spelled like the mount that was passed in (the write still goes through the checked canonical folder); regression test `the_path_a_send_returns_is_spelled_like_the_mount_even_when_that_is_a_symlink` fails before the fix on Linux. Fixes `device_zoo`, `devices_integration` and the app's `devices::tests::*` on macOS |
| `bookx-core` `library_files` x3 | Windows | helper compared `.bookx/` with the OS separator | **Test**: helper normalises to `/` |
| `bookx-mcp` `imports_only_from_allowed_folders` | Windows | used `/etc/passwd` as "a file outside", which does not exist there, so the error said "does not exist" not "outside" | **Test**: uses the test executable |
| `bookx-cli` `library_add_audio` zip test | Windows | string prefix with `/` | **Test**: `Path::starts_with` |
| `bookx-cli` `deep_check::missing_engine...`, `device_check::file_names_fat_cannot_store_fail`, `bookx-serve` zoo MTP tests, app `a_link_in_the_way_is_refused` | Windows | Deep Check is Linux only; fixture names with `?` or `mtp:`; symlinks need a privilege | **Test**: `#[cfg(unix)]` |
| `bookx-serve` `hardening::shutdown_with_open_connections_is_prompt_and_closes_them` | Windows | **Behaviour**: `shutdown(Read)` on a duplicate handle does not wake a read that is half way through a request, so the two half-sent requests are closed by the forced stage after the 3 s grace instead of at once. Idle and answered connections are closed at once | **Test**: limit 3.5 s on Windows. If a prompt stop on Windows matters, the connection task needs its own cancel (select on the stop channel while reading), not a socket shutdown |

| `diag_pii::*` x5, `diagnostics::redact`, `debug_log` (app) | Windows | **Code, a privacy bug**: the report scrubbers only knew `/` paths and the `USER` variable. On Windows the library folder (`D:\\Books\\Alice's Ebooks`), the home folder (`C:\\Users\\Anna`) and the account name (`USERNAME`) stayed in a "Debug information" report that users paste into issues | `redact` and `Scrubber` match a path written with either separator, hide `X:\\Users\\name` and `/Users/name`, and `diagnostics::current_user()` reads `USER`, then `USERNAME`, then `LOGNAME`; tests `windows_home_folders_are_hidden_with_either_separator`, `a_windows_library_folder_is_hidden_whatever_separator_the_text_uses` (fail before the fix on Linux) and the existing sentinel tests. Security checklist: this hardens an existing redaction, nothing is weakened |
| device `send_to_kobo_goes_to_the_top_level` and two more | Windows, macOS | followed from the `write_new_file` change: they compared with the canonical mount | **Test**: compare with the mount |
| `bookx-serve` `hardening` `Client::is_closed` | macOS | `set_read_timeout` on a connection the server already reset fails with EINVAL | **Test helper**: that counts as closed |
| app `devices::tests::mtp_storages_are_devices...` | Windows | `mtp:host=` folder | **Test**: `#[cfg(unix)]` |

| `bookx-serve` `httpc::tests::*` (one-shot test servers) | Windows | flaky: the server closed the socket with part of the request unread, and Windows then resets the connection and can drop the reply the client has not read | **Test**: the server half-closes and drains the request before closing |

Fixed in the Windows follow-up (PR "Ports: remaining Windows test failures"); after #129 the lock, `free_space` and Deep Check
tests pass on Windows, and the one failure left was in the app:

| Test | OS | Cause | Fix |
|---|---|---|---|
| `dict_install::*` x3 (app) | Windows | **Code**: `install_archive` kept the opened `StarDict` (its `.dict` file handle) alive while it renamed the folder, and Windows cannot move a folder with an open file in it ("Access denied"). It also removed an existing dictionary before the move, so a failed move lost the old one, and a rename onto an existing folder fails on Windows | the reader is dropped before the move; `replace_dir` moves an existing folder aside, moves the new one in and puts the old one back if that fails; regression test `replace_dir_swaps_an_existing_directory_and_keeps_the_old_one_on_failure` (runs on Linux) |
| `dict_install::a_tar_gz_is_unpacked_...` (reinstall step) | Windows | **Test**: the test still held the loaded dictionaries (open files) while reinstalling over them | the test drops `loaded` first |

Caveat (not fixed): on Windows, installing over or removing a dictionary that the running app has loaded fails with "Access
denied" (the old one is kept). The UI offers Install only for dictionaries that are not installed, so it does not occur today;
a future "update dictionary" must unload it first.

`bookx-serve` `streaming::a_long_download_outlives_the_idle_timeout_and_the_connection_stays_usable` failed on both macOS jobs:
the server finishes writing 48 MB into large macOS socket buffers long before the slow test client has read them, so its 300 ms
idle timer ran out before the follow-up request. **Test**: the follow-up request is now pipelined with the first and its answer
read after the drain (the drain no longer reads into it).

`bookx-sources` `cache::tests::entries_expire_by_source...` (Windows, intermittent): the test folder was named from `Instant::now()`,
whose ticks are coarse on Windows, so two parallel tests shared a folder. **Test**: a counter. (Rule 1 below.)

Windows failures that sat behind `continue-on-error` until the steps were made honest (found in the logs of the security
run 49218835777; all were tests that assumed Linux, none a code bug):

| Test (crate) | OS | Cause | Fix |
|---|---|---|---|
| `phonemize::tests::espeak_is_looked_for_beside_the_program_then_path_then_the_platform_places` (`bookx-tts`) | Windows | **Test**: `PATH` was written `"/usr/bin:/bin"`, which the host splits with its own separator (`;` on Windows) | the test builds the value with `std::env::join_paths`. The rules F9 (program folder, then the two eSpeak NG folders, no `PATH` on Windows) hold and have their own tests |
| `items::tests::an_installed_item_says_so_and_has_nothing_to_download`, `factory::tests::an_installed_kokoro_is_found_whatever_model_the_settings_name` (`bookx-tts`) | Windows | **Test**: it installed a fake runtime as `libonnxruntime.so`; Windows looks for `onnxruntime.dll` | the file is named `models::RUNTIME_LIB` (per platform) |
| `download::origin_tests::the_catalogue_lists_nuget_first_and_github_behind_it` (`bookx-tts`) | Windows | **Test**: the runtime pack of the host has a single origin (NuGet) on Windows and macOS arm64 by design | it checks the Linux pack (`runtime_pack_for("linux", "x86_64")`); the new `windows_and_macos_arm64_have_nuget_only_and_intel_macos_github_only` checks the others, on every OS |
| `deep::tests::the_engine_commands_report_install_and_remove` (`bookx-cli`) | Windows | **Test**: it expected `install-engine` to try a download and say "offline"; Deep Check is Unix only and KOReader has no Windows build, so the command says so | the download half is `#[cfg(unix)]`; the other half asserts the "no desktop build" answer (and that nothing is downloaded) |

The same logs show macOS arm64 failing the tts tests above, and four more tests that assumed Linux:

| Test | OS | Cause | Fix |
|---|---|---|---|
| `deep::tests::engines_and_their_failures`, `the_engine_commands_report_install_and_remove` (`bookx-cli`) | macOS | **Test**: macOS is Unix but KOReader's only build is for Linux, so "download" says "no desktop build" | the download halves now check `target_os = "linux"`; the other systems assert the "no desktop build" answer |
| `devices::tests::real_mode_only_lists_removable_mounts_and_never_reads_inside_them` (`bookx-serve`) | macOS | **Test**: the real driver reads `/proc/mounts` on Linux only; on a Mac it lists `/Volumes` (the runner's own disk) | `#[cfg(target_os = "linux")]` (gated list below) |
| `palette::tests::accelerators_are_shown_for_people`, `editor_palette_finds_commands...`, `shortcuts::tests::an_action_with_two_defaults...`, `display_falls_back_to_the_given_default` (app) | macOS | **Test**: Mac shows `Cmd+O`, the tests expected `Ctrl+O` for the host-native label | the expected modifier follows `cfg!(target_os = "macos")` (the explicit `accel_label_for(.., true/false)` asserts are unchanged) |

Known infrastructure problem: the macOS x86_64 job's *Homebrew dependencies* step can time out (45 min, bottles missing so
formulae compile from source, run 48751332613); its tests then do not run. Re-run the job.

## The GUI smoke test waits for state, it does not sleep

`build-aux/ports-smoke.sh` drives the real app with `BOOKX_DEV_SCRIPT`. It used to be time based
(`wait:2000,read:1,wait:4000,reader:dump,reader:columns,reader:page-text,reader:ui-shot:…,shot:…,quit`) and failed
on most `pull_request` runs of the Windows job (exit 3, the GUI exited 0, runs 49267606893, 49257348736, 49246724121,
49229033172 and others) while `workflow_dispatch` runs of the same commit passed.

Evidence (artifacts `desktop-smoke-windows-x64`): every failing `gui.err` is 39 lines and ends exactly at the last line of
`reader:dump` (`bookmarks_notes: 0`); the passing ones have 43 lines, the same 39 and then `columns:`, `page_text:` and
`shot: true`. The book opened in the same 3 s in both, the app-level `shot:` (window.png) was written in both. So
the layout was never the problem: the reader had been *sent* `dump`, `columns`, `page-text` and `ui-shot` and the app
quit while the later ones were still in the reader's input queue. `reader:*` is fire and forget (the app emits the command
to the reader component, whose queue is served by the main loop later), `quit` is handled by the app at once, and the
GLib main loop on the Windows runner stops before it has served the whole queue.
Linux and macOS happen to serve it first. Why the PR event loses and the manual dispatch wins more often could not be
established from the logs (same commit, same image, same speed, 14 s smoke step in both); what is certain is the truncation point, and that a sleep
cannot fix a queue ordering problem.

The fix (`src/devtools.rs`): every `reader:*` command the app queues to the page or comic reader is counted when sent and marked
(a prefix inside the command itself; an extra message would change the order the queue is served in, which broke the
`cards_restore` scenarios) and the reader counts it when it starts to handle it; `quit` waits (20 ms ticks, 10 s at most, prints
`quit: gave up waiting…`; no wait when the reader was closed) until every command sent has been handled. Nothing in the script needs a sleep any more:

```
until:window:60000,read:1,until:page-ready:60000,reader:dump,reader:columns,reader:page-text,reader:ui-shot:PATH,shot:PATH,quit
```

How to write a smoke step without sleeps: wait with `until:<probe>[:<ms>]` (`window` = main window on screen,
`page-ready` = the page of the book has text, `reader`, `!reader`, see `_developer/docs.md`), then queue the commands
and end with `quit`; `quit` already waits for the reader to finish them. A `wait:N` is only for things nothing can be
waited on (an animation). `ports-smoke.sh` keeps the checks strict (a reader that does not open still fails: `until:page-ready`
times out, no `columns:` line) and prints the **whole** `gui*.err` and `gui*.out` on failure. `GUI_RETRY=1` makes it run
the GUI a second time with a fresh profile (both logs kept, `gui-2.err`); it is off because a failed run is not startup jitter.
Regression scenario: `script_quit_drains` in `build-aux/ui-tests.sh` (it queues the commands right before `quit`; on
Linux/Broadway the old code happened to pass it too, the race only showed on the Windows runner).

## Portability rules for tests

1. Temporary files: `std::env::temp_dir()` with a unique name (a UUID or a counter, never a timestamp: clocks are coarse on
   Windows), or `tempfile`; never `/tmp`. Do not compare against paths
   you did not build with the same API: macOS temp dirs are symlinks (`/var` -> `/private/var`) and `canonicalize` changes
   them; on Windows it adds `\\?\`.
2. Build paths with `Path::join`; assert with `Path::ends_with` / `strip_prefix`, not `to_string_lossy().ends_with("/x")`.
   When a test needs a string, turn `\` into `/` once, in a helper.
3. A path that must be absolute: `/x` is not absolute on Windows. Use `C:/x` on Windows (see `abs()` in the player command
   tests); forward slashes are valid there.
4. Stored or generated names never contain `:`, `*`, `?`, `"`, `<`, `>`, `|` in fixtures that Windows must create (GVfs and
   MTP mount names do: gate those tests `#[cfg(unix)]` and say why).
5. File mode bits, `chmod`, ownership, `/proc`, `/sys`, `statvfs`, symlinks and abstract sockets are Unix. Gate with
   `#[cfg(unix)]` and, when the other OS has its own behaviour, add the counterpart test (`#[cfg(not(unix))]`). Creating a
   symlink on Windows needs a privilege; do not rely on it.
6. Case-insensitive volumes (macOS default, Windows): two names differing only in case are one file. Do not create both in
   a test; compare folded names when the code may return either.
7. Network: bind `127.0.0.1` and port 0. If a test needs several distinct hosts (the SSRF guard is per host), say so;
   `127.0.0.N` for N > 1 is available on Linux and Windows and on macOS only after `ports-steps.sh loopback`. Tests that
   reach the internet honour `NET=0`.
8. Line endings: the repo is checked out with LF everywhere (`.gitattributes`). A fixture that needs CRLF writes it
   explicitly in the test.
9. Timing: no assertion on the speed of a shared runner in a lib test (put it in `tests/perf_budgets.rs`, which `extra`
   skips). When a test depends on a throttle, keep a factor of at least 3 between the throttle and the limit.
10. Do not skip a test to make a port green. If the feature is missing on the OS, either implement it, or gate the Unix-only
    test and write the test of what the other OS does. Every `#[cfg(...)]` gate and `ignore` goes in the list below.

## Gated or ignored on purpose

| Test | Gated for | Reason |
|---|---|---|
| `bookx-backup places::a_gvfs_folder_lists_only_the_mounts_that_hold_files` | not Unix | GVfs is a Linux desktop service |
| `bookx-serve devices::real_mode_only_lists_removable_mounts_...` | not Linux | reads `/proc/mounts` and sysfs; a Mac lists `/Volumes` |
| `bookx-serve mtp::*` | not Unix | GVfs MTP mount names contain `:` |
| `bookx-cli deep::engines_and_their_failures` | not Unix | Deep Check needs KOReader's Linux build; the unavailable message has its own test |
| `bookx-serve identity::a_sysfs_root_that_is_a_symlink_...`, `devices::the_path_a_send_returns_...` | not Unix | need `symlink` |
| `bookx-cli deep_check::missing_engine_with_no_download_...` | not Unix | Deep Check is Linux only |
| `bookx-cli device_check::file_names_fat_cannot_store_fail` | not Unix | fixture file name contains `?` |
| `bookx-serve device_zoo` MTP tests (2) | not Unix | `mtp:host=` folders |
| app `annotation_sync_ui::a_link_in_the_way_is_refused` | not Unix | needs `symlink` |

## Not run by the ports workflow

* `bookx-probe` (a Linux tool: KOReader and Unix process groups).
* Performance budgets (`tests/perf_budgets.rs`) and anything that needs the network beyond loopback.
* The GUI scenarios (`build-aux/ui-tests*.sh`: Broadway) and the GNOME Shell session tests.
* Unaudited, no test found a problem: reserved Windows file names (`CON`, `NUL`, trailing dots or spaces) in the other
  name generators than `bookx-sources::template`; maximum path length (260) in the library and cache layout; duplicate
  names that differ only by case when extracting EPUBs on macOS.

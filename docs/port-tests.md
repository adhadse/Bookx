# Unit tests on Windows and macOS

Internal notes for the `ports` workflow (`.github/workflows/ports.yml`, overview in [port-windows-macos.md](port-windows-macos.md)).
Goal: the lib tests of every crate pass on Windows x64 (MSYS2 UCRT64, GNU target), macOS arm64 and macOS x86_64, without
weakening any Linux test. The workflow is non-blocking; it does not run on ordinary Rust pull requests.

## How to run

* In CI: the `ports` workflow, steps *Unit tests of the GTK-free crates* (`build-aux/ports-steps.sh test LABEL`) and
  *Integration tests, doctests and app unit tests* (`ports-steps.sh extra LABEL`). Every crate runs even when an earlier one
  failed; the job summary has one table per group and a "Failing tests" block listing every failed test with the first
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

Known infrastructure problem: the macOS x86_64 job's *Homebrew dependencies* step can time out (45 min, bottles missing so
formulae compile from source, run 48751332613); its tests then do not run. Re-run the job.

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

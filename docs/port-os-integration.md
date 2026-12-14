# Windows and macOS: library lock, paths, free space, file associations

Status: implemented, verified by unit tests on Linux and by the ports workflow; **not tried on real Windows or macOS
hardware** (section 7) | Branch `port-os` | Internal note, not for the wiki. Part of [port-windows-macos.md](port-windows-macos.md).

## 1. Stale library lock

Code: `crates/bookx-store/src/guard.rs`.

How a library is locked (unchanged, Linux and macOS): `<library>/.bookx-lock` carries the kernel's `flock`
(`rustix`, Unix only). The kernel releases it when the process ends, however it ends, so a killed Bookx never leaves a
stale lock there and no process id is consulted. The file content (`LockHolder`: pid, host, since, app, flock, **start**)
is only for the message, and for two cases that still need a liveness answer:

* a lock file written by an older Bookx that did not use `flock` (`flock: false`), and
* a file system that cannot lock (`TryLock::Unsupported`: some network mounts, **all of Windows**: the
  `flock` code is `cfg(unix)`, and a Windows byte-range lock is mandatory, so a second process could not even read the holder's name from the locked file). Then `acquire_by_pid` creates the file with
  `create_new`, and a leftover file is taken over only if its writer is gone.

"Is the writer gone" is `holder_alive(&LockHolder)`:

1. `probe_process(pid)`: Linux `/proc/<pid>` exists (unchanged); Windows and macOS `sysinfo` (`refresh_processes_specifics`
   for that one pid: `CreateToolhelp32Snapshot`/`OpenProcess` on Windows, `proc_pidinfo` on macOS), which also returns
   the process start time. `sysinfo` is a safe wrapper, the library crate stays `#![forbid(unsafe_code)]`.
2. `same_process_alive(probe, recorded_start)` decides, a pure function:

| probe | result |
|---|---|
| `Missing` (no such pid) | dead: take over |
| `Running`, start time known and different from the recorded one (more than 2 s) | **pid reuse**: the holder is dead, take over |
| `Running`, start time equal (or recorded `0`, or the system gives none) | alive |
| `Unknown` (system cannot be asked) | **alive** (fail safe) |

Fail-safe rule: whenever liveness cannot be decided the lock counts as held. A live holder is never robbed; the worst case is
that the user is told the library is open elsewhere and deletes `.bookx-lock` by hand (the message says so).
The start time is written by `acquire_with` (`own_start`, `0` on Linux, where nothing changed). A lock from another computer
(`host` differs) is never taken over. In a Flatpak the pid check is skipped (`in_sandbox`), as before.

Known limits: on Windows a process of another user may be invisible to `sysinfo`, which reads as `Missing` (a library
shared between two Windows accounts is out of scope: the lock file would be in a folder both write to). The start time has
one-second granularity. Windows has no kernel lock yet: two processes starting in the same millisecond are separated by
`create_new` only.

Tests (`guard.rs`): `a_holder_is_judged_by_pid_and_start_time_and_fails_safe` (the table above),
`a_pid_lock_of_a_real_process_is_kept_while_it_lives_and_taken_over_after_it_is_killed` (spawns `sleep`/`ping`, holds, `Busy`,
kills, `Acquired`), `a_reused_pid_with_another_start_time_is_not_the_holder` (macOS/Windows only: real pid, wrong start).

## 2. Paths of other programs, per OS

Code: `src/os_paths.rs` (pure functions of `Os` and `Env`, tested for all three systems on Linux).

Bookx's **own** folders always come from `directories::ProjectDirs::from("com","adhadse","Bookx")` (config, data, cache,
dictionaries, plugins, states): `~/.config/Bookx` etc. on Linux (not moved), `~/Library/Application Support/com.adhadse.Bookx` on
macOS, `%APPDATA%\adhadse\Bookx\{config,data}` and `%LOCALAPPDATA%` on Windows. The audit (grep for `XDG_`, `/usr`, `HOME`, `.local`,
`.config`) found no other hand-built config/data path; the remaining hits are tests, `/etc/os-release` and `/etc/hostname`
(diagnostics, they degrade to "unknown"), `/usr/bin/firewall-cmd` (Linux only, absent means no firewall hint) and `/usr/share/locale`
(see below). The GApplication/GLib `XDG_DATA_DIRS` lookups of GTK are set by the bundle launchers.

Hunspell dictionaries (`hunspell_dirs`; `BOOKX_HUNSPELL` still overrides; the user's imported folder `…/hunspell` is added by `editor_spell_dicts`):

| OS | Folders, in order |
|---|---|
| Linux (unchanged) | `/usr/share/hunspell`, `/usr/share/myspell`, `/usr/share/myspell/dicts`, `~/.local/share/hunspell` |
| macOS | `Bookx.app/Contents/Resources/share/hunspell`, `/opt/homebrew/share/hunspell`, `/usr/local/share/hunspell`, `/Library/Spelling`, `~/Library/Spelling` |
| Windows | `<exe dir>\..\share\hunspell` (the bundle: `Bookx\share\hunspell`, a folder users can drop `xx_YY.aff/.dic` into), `<exe dir>\share\hunspell`, `%APPDATA%\hunspell` |

The bundles do **not** ship dictionaries yet (licences differ per dictionary, see `NOTICE.md` before adding): until one is installed,
spell check says no dictionary was found, like on a Linux without hunspell.

Calibre library detection (`calibre_hint`, the start folder of "Import Calibre Library"): first the library Calibre itself used last,
from `global.py.json` (`library_path`), then `Calibre Library`, `Calibre-Bibliothek`, `calibre` in Documents, then the same in the home folder.

| OS | Calibre configuration file |
|---|---|
| Linux | `$XDG_CONFIG_HOME/calibre/global.py.json` or `~/.config/calibre/global.py.json` |
| macOS | `~/Library/Preferences/calibre/global.py.json` |
| Windows | `%APPDATA%\calibre\global.py.json` |
| any | `$CALIBRE_CONFIG_DIRECTORY/global.py.json` when set (Calibre's own override) |

(Linux detection used to look only in Documents; it now also follows Calibre's pointer, a pure improvement.)

Translations: `i18n::locale_dirs` also looks next to the program (`Bookx\share\locale`, `Bookx.app/Contents/Resources/share/locale`);
the embedded `.po` files make this optional. The `ebook-convert` lookup mentioned in the earlier gap list does not exist in
the code (Calibre's converter is not called at run time; only tests use it), so there was nothing to add.

StarDict dictionaries live in `ProjectDirs::data_dir()/dictionaries` (already per OS).

## 3. Free disk space

`bookx_serve::devfs::free_space` (also used by backups, device cards, restore) has `nix::statvfs` on Unix, and on Windows
`fs4::statvfs` (`GetDiskFreeSpaceExW`, "available to this user" and total, quota aware) behind the same function. `fs4` is a
safe crate, the `unsafe` lives in the dependency. The app's `diag_system::free_space` (Copy Diagnostics, Report a problem)
returns the same numbers on Windows, so the free-space line appears there too. It is still reported only as a **class**
(nearly full, some GB, plenty), never a number: diagnostics stay free of PII (`diag_facts` redaction is unchanged). The
sanitising of raw numbers (`space_from`: total 0 is `None`, free never above total) is a pure function with a test.

## 4. File associations

One table, `FILE_TYPES` in `crates/bookx-cli/src/integrate.rs` (extensions, media type, macOS UTI, display name). A test keeps
the media types equal to the `MimeType=` line of `data/com.adhadse.Bookx.desktop` (the app crate's `desktop_integration`
tests keep that line equal to the formats Bookx reads), so adding a format on Linux fails a test until the other two systems follow.

### Windows (opt-in, per user, no administrator)

The zip cannot register itself. The bundle has `Register-FileTypes.cmd` and `Unregister-FileTypes.cmd` at its root. They run
`bin\bookx-cli.exe integrate windows-reg --exe <bin\bookx.exe> [--unregister] --out %TEMP%\bookx-filetypes.reg` and then `reg import`.
The `.reg` text is `integrate::windows_reg(exe, register)`, a pure function (unit-tested: keys, escaping of paths with spaces and
non-ASCII, removal undoes every key). The file is UTF-16 LE with BOM and CRLF, as `reg import` needs for non-ASCII paths.

What registration writes, all under `HKEY_CURRENT_USER` (nothing machine-wide):

* `Software\Classes\Bookx.Book` (ProgID): `DefaultIcon` = `"bookx.exe",0`, `shell\open` = "Open with Bookx", `shell\open\command` = `"bookx.exe" "%1"`.
* `Software\Classes\.<ext>\OpenWithProgids`: value `Bookx.Book` (REG_NONE) for every extension of the table. This **adds** Bookx to
  "Open with" and does not take the default away from another program (Windows 10/11 do not let a program claim defaults anyway).
* `Software\Classes\Applications\bookx.exe` with `FriendlyAppName`, `shell\open\command`, `SupportedTypes`.
* `Software\Bookx\Capabilities` (+ `FileAssociations`) and `Software\RegisteredApplications` value `Bookx`: Bookx shows in Settings, Default apps.
* `Software\Classes\bookx` (`URL Protocol`) with an open command: `bookx://` links.

Unregistering deletes the `Bookx.Book`, `Applications\bookx.exe`, `bookx` and `Software\Bookx` keys and removes the `Bookx.Book` value from each
`OpenWithProgids` and `Bookx` from `RegisteredApplications`. Empty `.ext` keys it may have created stay (harmless).
Moving the folder breaks the registered path: run the Unregister and Register scripts again.

Bookx opens a path on the command line (`bookx.exe "C:\Users\Me Too\My Books\a book.epub"`, which is what `"%1"` gives): `launch::path_of`
keeps one argument as one path; `file:///D:/Books/a%20b.epub` has its URI slash before the drive letter removed
(`launch::file_uri_path`, tested on all systems, plus a `cfg(windows)` test with drive letters and spaces that the ports workflow runs).
A second launch while Bookx runs forwards the files to the first (`app.open-files`), unchanged.

### macOS

`Info.plist` gets `CFBundleDocumentTypes` (role Viewer, rank **Alternate**, so Preview and Books keep the default) and
`UTImportedTypeDeclarations` from `bookx-cli integrate macos-plist`, called by `macos-bundle.sh`. System types (EPUB, PDF, RTF,
ODT, DOCX) are only referenced; types Apple does not declare (mobi, azw, azw3, kepub, fb2, fbz, cbz, cbr, cbt, djvu, lrf, chm) are imported
under `com.adhadse.bookx.<ext>` with extension and MIME tags. The plist has `CFBundleURLTypes` for `bookx://` since the first spike.

Finder's "open document" arrives as `application:openURLs:` on GTK's delegate, which calls `g_application_open` **only when the application has
`HANDLES_OPEN`** (read in `gtk/gtkapplication-quartz.c`; before this change Bookx did not set it, so the event was dropped). `main.rs`
`handle_open_document` (macOS only) sets the flag, connects `open`, turns the `GFile`s into absolute paths (`launch::paths_of_uris`, tested) and
activates `app.open-files` once the window has registered it (retry every 200 ms for 20 s: a cold start from Finder opens the file before the window exists).
`NSTreatUnknownArgumentsAsOpen` is set to NO by GTK, so there is no duplicate open through argv.

## 5. Checks in CI

`build-aux/ports-smoke.sh` (run for all three by `ports.yml`): the CLI prints the registry file (path with spaces escaped) and the removal file and the
plist entries; on macOS the bundle's `Info.plist` has the document types, `plutil -lint` passes and `lsregister -f` makes Launch Services
know `com.adhadse.bookx.azw3`; on Windows the bundle has both scripts and the smoke test really runs `Register-FileTypes.cmd` in the runner's HKCU,
queries `.epub\OpenWithProgids` and the open command with `reg query`, then runs `Unregister-FileTypes.cmd` and checks the ProgID key is gone.

## 6. Human checklist on real hardware

Windows 10/11 (and a user name with a space and an umlaut):
1. Unzip to `C:\Users\<name>\Apps\Bookx`, run `Register-FileTypes.cmd`: "Open with" on an `.epub` lists Bookx with its icon; choosing it opens the book; a path with spaces works.
2. Settings, Apps, Default apps lists Bookx; set it default for `.epub` there; double click opens the book; with Bookx already running the book opens in the running window.
3. `bookx://open?id=1` typed in Win+R opens the library entry.
4. Move the folder: the old entry fails; Unregister (old location needs `bookx-cli`), Register again.
5. `Unregister-FileTypes.cmd`: the entries vanish from "Open with" (may need a sign-out to refresh Explorer's cache).
6. Kill Bookx in Task Manager while a library is open, start Bookx again: no "library in use" message.
7. Diagnostics (Copy Diagnostics) show a free-space line; no path, user name or number of bytes in it.
8. Spell check with a dictionary dropped into `Bookx\share\hunspell`; Calibre import offers the library named by Calibre's `global.py.json`.

macOS 14/15 (Apple silicon and Intel):
1. Copy `Bookx.app` to /Applications (right-click, Open for the first time). Finder, right-click an `.epub`, Open With lists Bookx.
2. Double click a `.cbz` after "Get Info, Open with Bookx, Change All": the book opens; with Bookx closed (cold start) and open (running).
3. Drop an `.azw3` on the Dock icon: it opens (imported UTI).
4. `kill -9` Bookx with a library open, start again: no "library in use" message.
5. Hunspell: `brew install hunspell` plus a dictionary in `/opt/homebrew/share/hunspell` or a `.dic/.aff` pair in `~/Library/Spelling`.

## 7. Unverified and limits

* No real Windows or macOS hardware was used. The Windows registry round trip and the Launch Services registration are exercised on the runners only.
* `handle_open_document` reads correctly against GTK's source but was never seen receiving a real Finder event; if events arrive twice or not at all, look here first.
* Windows: no kernel lock, so the pid + start time rule is the only protection; another user's process may look dead (section 1).
* Windows does not make Bookx the default for any type (that is the user's choice in Settings). An MSIX or installer is still the route to a Start menu entry and a default-app prompt.
* The CSS for none of this changed; no wiki page changed: the wiki documents the Linux install, and the Windows and macOS builds are not released.
* `cargo deny check advisories` reports serde_json, serde and lettre advisories that are already present on `port-spike` (not caused by the new dependencies `sysinfo` and `fs4`); bans, licences and sources pass.

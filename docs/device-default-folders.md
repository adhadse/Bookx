# Default folder per kind of e-reader

Internal note (not on the wiki). Where *Send to Device* puts a book when *Devices → Settings → Folder on the
device* is empty, `DeviceKind::target_subdir` in `crates/bookx-serve/src/devices.rs` (USB disks) and the same
function for MTP storages in `crates/bookx-serve/src/mtp.rs`. Researched 2026-11-29 from vendor help pages and
calibre's own device drivers. **Nothing here was checked on real hardware by the agent**; the owner reported on a
real Kobo with 0.7.0-beta.1 that books sent to `Bookx` appear in a folder instead of directly in the library, which
is what the Kobo evidence below predicts.

## The table

| Kind (Bookx) | Default before | Default now | Why | Sources |
|---|---|---|---|---|
| Kobo (USB disk) | `Bookx` | **top level of the drive** (`/mnt/onboard`) | Kobo's help: "Drag the PDF or ePub files into the 'Kobo eReader' drive". calibre's `KOBO` driver has `EBOOK_DIR_MAIN = ''`. KOReader's home on a Kobo is `/mnt/onboard`, so the top level is also KOReader's home. Books in a sub folder show as a folder in the Kobo library instead of directly | [Kobo help](https://help.kobo.com/hc/en-us/articles/360024775093-Add-non-protected-PDF-and-ePub-files-to-your-Kobo-eReader-using-your-computer), [calibre `kobo/driver.py`](https://github.com/kovidgoyal/calibre/blob/master/src/calibre/devices/kobo/driver.py) (`EBOOK_DIR_MAIN = ''`, `SUPPORTS_SUB_DIRS = True`), [KOReader discussion #12532 (a Kobo's `ExcludeSyncFolders`: hidden folders are not imported)](https://github.com/koreader/koreader/discussions/12532), [r/kobo: `/mnt/onboard/` is the drive root](https://www.reddit.com/r/kobo/comments/p5oeai/when_i_am_browsing_my_ereaders_file_system_in/), [KOReader issue #360 (file manager opens at `/mnt/onboard`)](https://github.com/koreader/koreader/issues/360) |
| Kindle | `documents` | `documents` (unchanged) | Amazon: "The Kindle volume contains a folder called 'documents'. You can add Kindle-compatible files to this folder"; calibre `kindle/driver.py` `EBOOK_DIR_MAIN = 'documents'` | [Kindle user guide](https://d1ergij2b6wmg5.cloudfront.net/kug/kindle_paperwhite_12th/v1/en-US/html/kug.html), [Amazon help](https://www.amazon.com/gp/help/customer/display.html?nodeId=TCUBEdEkbIhK07ysFu), calibre `kindle/driver.py` |
| PocketBook | `Books` | `Books` (unchanged) | PocketBook's manuals: "find the [Books] folder on the computer disk or the /internal storage/root directory"; any folder is indexed, `Books` is the documented one; calibre `POCKETBOOK626`: `EBOOK_DIR_MAIN = 'Books'` (older PocketBooks: calibre uses the top level) | [InkPad X Pro manual](https://support.pocketbook-int.com/fw/1040D/u/3.6.5/manual/User_Manual_InkPad_X_Pro_EN.pdf), calibre `misc.py` (`POCKETBOOK626`), `eb600/driver.py` |
| Tolino (a "generic" disk) | `Books` | `Books` (unchanged) | tolino's help: "Bitte legen Sie Ihre Bücher immer im Ordner „Books“ auf der tolino eReader Festplatte ab"; calibre's `TOLINO` driver uses the top level, so both work | [tolino FAQ](https://mytolino.de/tolino-faq/ebooks-auf-den-tolino-ereader-laden/), calibre `eb600/driver.py` (`TOLINO`) |
| Boox and other Android e-readers (shown as MTP, `mtp.rs`) | `Books` | `Books` (unchanged) | The Boox *Library* scans `Books`, `Shop`, `Wifi Transfer`/`Push` by default and anything else only when a scan path is added (`Books` and `Shop` are the preset paths of the 4.x manuals); calibre's MTP driver sends to the first existing of `Calibre_Companion`, `Books`, `eBooks/import`, `eBooks`, `wordplayer/calibretransfer`, `sdcard/ebooks`, else `Books` | [Boox 4.0 firmware notes](https://ewritable.net/brands/boox/firmware/4-0/), [BOOX Note manual (default scanned paths)](https://goodereader.com/blog/guides/onyx/noteprouserguide.pdf), [BOOX Mobile ePaper manual](https://boulanger.scene7.com/is/content/Boulanger/6949710312390_n_0), calibre `mtp/driver.py` |
| Nook (NOOK Glowlight, a "generic" disk) | `Books` | `Books` (unchanged, **not right for old Nooks**) | calibre sends to `NOOK/Books` on newer Nooks and `NOOK/My Files` on older ones (`NOOK_COLOR.EBOOK_DIR_MAIN`); Bookx cannot tell the model, so `Books` is used and the person can set the folder | calibre `nook/driver.py` |
| Sony PRS | not a kind | not a kind | calibre uses `database/media/books`; Bookx has no Sony kind, a person sets the folder | calibre `prs505/driver.py` |
| Any other mass-storage reader | `Books` (an existing `books` keeps its case) | unchanged | most calibre drivers for generic readers use `Books`, `eBooks` or the top level; `Books` is the most common | calibre `devices/misc.py` |
| MTP storages (phones, Android tablets) | `Books` | unchanged | see the Boox row | calibre `mtp/driver.py` |
| WebDAV folder | the folder the person gives | unchanged | not a device kind | — |

The user can always choose another folder per kind (*Folder on the device*), or `/` for the top level of any kind.

## What this change touches on a Kobo

- **Shelves**: `src/devices.rs` `shelve` builds the content id `file:///mnt/onboard/<rel>` from the real path below
  the drive, so a book at the top level is `file:///mnt/onboard/Dune.kepub.epub` (tested: `send_to_kobo_goes_to_the_top_level`,
  `sent_books_land_on_the_kobo_shelf_and_a_broken_database_only_warns`, scenario `device_options`).
- **Books on the device**: the window lists the whole device (`devfs::list_books`: depth 6, 20 000 books and now
  200 000 entries at most, hidden folders such as `.kobo`, `.adds`, KOReader's `<book>.sdr` folders, system folders and
  symbolic links skipped); `MassStorageDriver::list` (used by the CLI and tests) is bounded the same way. Budget:
  `listing_the_top_level_of_a_big_kobo_is_quick` (3 000 books with their `.sdr` folders and 2 000 hidden files).
- **`device-check`**: without `--all` it checks the folder Bookx sends to, now the top level (depth 4, hidden folders
  skipped); a book is also found by its path below the device (`--book Bookx/Old.kepub.epub`).
- **Remove from Device** only removes book files (and a book's `.sdr` folder) inside the device
  (`devfs::remove_book`); `.kobo/KoboReader.sqlite` and other non-book files are refused (test
  `a_kobo_at_the_top_level_lists_books_not_system_files_and_removes_only_book_files`).
- **Sending** never overwrites (`write_new_file`: ` (1)`) and stays inside the device (a `Bookx` folder that is a
  symbolic link out of the device is refused: `send_refuses_symlink_escape`, now with the folder chosen in the settings).
- **Old books**: nothing is moved. Books an earlier version put in `Bookx/` are still listed and still read by
  KOReader. The wiki says how to move them.

## Not verified on hardware

- That a Kobo imports a book at the top level of the drive with the exact file names Bookx makes (it is what Kobo
  documents; only the owner's Libra has been used so far).
- Where a Kindle, PocketBook, Boox (MTP), Tolino and Nook of any model really look today; the table is from vendor
  text and calibre, not from a test on the devices.
- A Kobo with the `ExcludeSyncFolders` setting changed.

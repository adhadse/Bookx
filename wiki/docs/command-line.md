# Command line

`bookx-cli` does the library and conversion work without the GUI. Build it with
`cargo build --release -p bookx-cli` (see [Install](install.md#command-line-tool)). Run `bookx-cli --help` and
`bookx-cli <command> --help` for every option. The Windows zip has it as `bin\bookx-cli.exe` and the Mac app as
`Bookx.app/Contents/MacOS/bookx-cli` (run it from a terminal; the examples below write `bookx-cli`). Deep Check is Linux-only.

## Library location

The library is `--library DIR`, else `$BOOKX_LIBRARY`, else `~/Documents/Bookx Library` (the same default as the
app). Commands that change the library take its lock (`.bookx-lock`) and stop with a clear message when another
Bookx has it open.

## Exit codes

| Code | Meaning |
|---|---|
| `0` | success |
| `1` | the command found problems (for example `check`) |
| `2` | usage or runtime error |

## Commands

| Command | What it does |
|---|---|
| `formats` | list the input and output formats (`--json`) |
| `presets` | list the built-in conversion presets |
| `convert INPUT OUTPUT` | convert a book; the format comes from the output extension |
| `meta show FILE` / `meta set FILE` | show or change metadata of a book file |
| `check FILE` | check a book for structural problems (`--json`); exit code 1 when errors are found. `--deep` also opens the book in KOReader's reader engine under a time limit and finds what makes it hang or crash (`--fix OUT.epub`, `--timeout`, `--no-download`; see [Deep Check](deep-check.md)) |
| `deep-check install-engine` / `status` / `uninstall` | download KOReader for [Deep Check](deep-check.md#engine) ahead of time (about 30 MB), see where it is and how big, or delete it again |
| `device-check MOUNT` | show how a mounted drive was identified (USB ids, device strings, additional storage; never a serial number, UUID or label), validate the folder layout of an e-reader and its books (`--kind`, `--book`, `--all`, `--json`); a drive that is not an identified e-reader needs `--kind`; read-only, for a Kobo it also shows model, firmware and database facts |
| `audio-check` | play a generated tone through read aloud and the audiobook player into a virtual output and report what arrived (no sound, no hardware needed); `--device` plays through your real speakers (you should hear two tones), `--seconds N`; a computer without a sound device gets a message, not a crash |
| `library …` | manage the library, see below |
| `search QUERY` | search the library with the [query language](library.md#search) (`--sort`, `--desc`, `--json`) |
| `audiobooks list` / `audiobooks progress [ID]` | the audiobooks of the library and where the listener stopped (`--json`, `--user`), read only |
| `serve` | serve the library over OPDS and the web, with optional Bookx sync accounts |

### convert

```bash
bookx-cli formats
bookx-cli convert book.fb2 book.kepub.epub --smarten --device kobo
bookx-cli convert book.epub book.mobi --preset "Kindle (MOBI)"
bookx-cli convert book.epub book.txt --report      # what the format lost, what was changed
bookx-cli inspect book.azw3                        # metadata, contents tree, word/image/link counts
```

Presets: *Kindle (MOBI)*, *Kindle (AZW3)*, *Kobo (KEPUB)*, *Generic e-ink (EPUB 2)*, *Plain text to book*.
`--device` takes `kindle`, `kobo`, `eink` or `tablet`. Other options: `--epub-version 2|3`, `--smarten`,
`--unsmarten`, `--unwrap-lines [THRESHOLD]`, `--remove-unused-css`, `--remove-blank-paragraphs`,
`--remove-fake-margins`, `--auto-toc [force]`, `--split-large-html`, `--title`, `--author`, `--series`,
`--series-index`, `--tag`, `--language`, `--publisher`, `--cover FILE`, `--jobs N`, `-q`.

### meta

```bash
bookx-cli meta show book.epub --json
bookx-cli meta set book.epub --title "New" --author "A. Writer" --cover cover.png
bookx-cli meta set book.epub --identifier isbn:9781234567890 --rating 4
```

### check and search

```bash
bookx-cli check book.epub
bookx-cli check book.epub --deep --fix repaired.epub   # will it open on an e-reader? see Deep Check
bookx-cli search 'author:le guin rating:>=4' --json
```

### library

```bash
bookx-cli library add ~/Downloads -r        # other formats are converted to EPUB; --allow-duplicates
bookx-cli library add ~/Audio/Dune          # a folder of chapters (CD1/CD2 inside is fine) becomes ONE audiobook
bookx-cli library add Dune.m4b tale.zip     # an audio file, or a zip of chapters, is one audiobook each
bookx-cli library add ~/Downloads -r --json # one JSON row per path: kind, status, id, error, notes
bookx-cli library list --json
bookx-cli library info ID
bookx-cli library remove ID --delete-files
bookx-cli library export ID ~/out.epub
bookx-cli library dump > catalogue.json     # every field of every book
bookx-cli library formats ID                # the format files of a book (main first)
bookx-cli library add-format ID book.azw3   # another format of a book; remove-format ID azw3
bookx-cli library merge-formats 1 2 3 --dry-run   # merge books 2 and 3 into 1 as formats; undo with `library undo`
bookx-cli library authors --json            # people instead of spellings; rename-author "A" "B" --to "C" --dry-run
```

Library health, the same features as the *Library Health* window:

```bash
bookx-cli library backup                    # quick snapshot of the catalogue on this computer
bookx-cli library snapshots
bookx-cli library restore latest
bookx-cli backup plan --to /mnt/nas/bookx   # how big the next backup to a place is (books, covers, catalogue)
bookx-cli backup run  --to /mnt/nas/bookx --encrypt   # only new or changed files are copied; see Backup and restore
bookx-cli backup journal --to /mnt/nas/bookx          # record changed highlights, notes and bookmarks
bookx-cli backup restore latest --to /mnt/nas/bookx --into ~/Books --dry-run   # also: list, verify [--deep], gc
bookx-cli library check --drift             # database, files, covers, file vs catalogue; --fix applies fixes
bookx-cli library import-calibre ~/Calibre\ Library --copy
bookx-cli library export-calibre ~/Exports/calibre   # a Calibre library Calibre can open; the folder must be empty
bookx-cli library layout flat --dry-run     # tree | flat | template --template '{author}/{title}' | linked
bookx-cli library trash list                # also: trash restore ID, trash empty
bookx-cli library history
bookx-cli library undo
bookx-cli library tidy --apply              # one spelling per author and series
bookx-cli library cite --style bibtex -o refs.bib "author:herbert"   # bibtex, ris, csl-json or apa
bookx-cli library fixity                    # SHA-256 check of the book files; exit 1 when one is damaged
bookx-cli library covers --json             # small or odd covers (--all: every cover with its size)
bookx-cli library inbox set ~/Downloads/books   # then: inbox scan | add-all | dismiss-all
bookx-cli library columns add "Pages" --type integer   # custom columns: list [--json] [--values LABEL], remove LABEL
bookx-cli library columns add "Mood" --type enumeration --values "Calm, Tense"
bookx-cli library columns set 12 pages 412  # an empty value clears it; invalid values are refused with the reason
bookx-cli library replace --field title --find "the " --with "" --dry-run   # fields: title authors series publisher language tags comments #label
```

`import-calibre` keeps the files in the Calibre folder unless you pass `--copy`. `export-calibre` writes
`Author/Title (id)/` folders with the book files, `cover.jpg` and `metadata.opf`, plus a `metadata.db`, into a
folder that does not exist yet or is empty (it refuses anything else, and a folder inside the library). It only reads
your library, prints its progress on standard error and exits with 1 when some files could not be copied.

**Audiobooks with `library add`.** It makes the same entry as *Add Audiobook* in the app (title, author, narrator, series
and cover from the tags, the *Audiobook* tag, chapters, the audio linked where it is) and has the same duplicate rule
(`--allow-duplicates`). What counts as an audiobook:

| You give | What happens |
|---|---|
| A folder with audio and no e-book files anywhere below it | One audiobook; sub-folders such as `CD1`, `CD2` belong to it |
| An audio file (`.m4b`, `.m4a`, `.mp3`, `.ogg`, `.flac`, `.wav`) | One audiobook |
| A `.zip` with audio | One audiobook; the audio is unpacked into the data folder (`--data-dir`, default: the one the app uses, `~/.config/bookx/audiobooks/unpacked`), and an unpacked copy of a duplicate is removed again. Entries that try to leave the folder (`../x`) are skipped |
| A folder with e-books (and, with `-r`, sub-folders) | The e-books are added as books; every sub-folder that is a chapter folder is added as one audiobook, never file by file |
| Audio files lying loose in a folder that also has e-books | Not added (an audiobook is a folder, a file or a zip); a note on standard error names the folder. Put them in a folder of their own |

Without `-r` only the files directly in a folder are looked at (a chapter folder is one audiobook either way). A file that
cannot be added is reported with the reason (`failed: PATH: REASON`), the others carry on, and the exit code is 1; the library
is not changed by the failed one. **Opus** files are added and listed but Bookx cannot play them yet; a note says so. `--data-dir`
is also where the scan cache lives (see `audiobooks list`). Like the other commands that write, `library add` takes the library
lock and refuses while another Bookx has the library open.

`columns add` takes `--type text|long_text|integer|float|rating|bool|date|tags|enumeration|composite`, `--label` (default: made from the name),
`--values` for an enumeration and `--template` for a composite column. Search them as `#label:value`
(`bookx-cli search '#pages:>300'`); `library info` and `library list --json` show the values and `library dump` has the
definitions and the values. `replace` takes `--regex`, `--case` and a search for the books to change (default: all), and
is one undo step (`library undo`).

### highlights

```bash
bookx-cli highlights repair --from /run/media/me/KOBOeReader   # what would change (nothing is changed)
bookx-cli highlights repair --from ~/backup/Kobo --apply       # correct colours and styles
bookx-cli highlights repair --from "Book.sdr/metadata.epub.lua" --json
```

Corrects the **colour and style** of highlights that are already in the library (for example imports that
all came in yellow) from what an e-reader says: a mounted e-reader or a copy of its folders (KOReader’s `.sdr`
sidecars and `.kobo/KoboReader.sqlite`), one KOReader `metadata.*.lua`, or a `KoboReader.sqlite`; the highlights the
Bookx sync server received and Bookx’s own sync records are always used when they exist (`--config-dir` names
another settings folder). Highlights are matched by their words; nothing is added or deleted, a colour you chose in
Bookx is left alone, and `--apply` writes one entry in the library’s history so `library undo` takes it back. Running it
again changes nothing. See [Colours and styles from your e-reader](annotations.md#colours-and-styles-from-your-e-reader).

### audiobooks

```bash
bookx-cli audiobooks list                 # id, title, authors, length, and how far you are
bookx-cli audiobooks list --json
bookx-cli audiobooks progress             # every audiobook you started: position, percent, finished
bookx-cli audiobooks progress 42 --json   # one book, with its bookmarks
```

<figure markdown="1">
![A terminal: bookx-cli audiobooks list and its output](assets/cli-audiobooks-list-light.png#only-light)
![A terminal: bookx-cli audiobooks list and its output](assets/cli-audiobooks-list-dark.png#only-dark)
<figcaption markdown="1">`bookx-cli audiobooks list` on a library of five audiobooks (real output).</figcaption>
</figure>

Read only: nothing is changed. The place is the one Bookx saved in the library (the same one the player resumes
from), so it works on a library folder copied to another computer or a server. `--user NAME` shows the place of
a server account instead of yours. The lengths and chapters come from the audio files; a book whose audio folder is
gone is listed as `[audio missing]` and keeps its place. `--data-dir` names the folder of the scan cache (default:
the one Bookx uses in its settings folder).

### catalog, polish, fonts, saved-search, fetch-news, plugin

```bash
bookx-cli catalog --columns title,authors,series --format csv "tag:fantasy" > fantasy.csv
bookx-cli catalog --columns title,#pages --format json    # #label adds a custom column
bookx-cli catalog --format epub --output catalog.epub     # a catalogue book: by title, author, series and tag
bookx-cli polish messy.epub clean.epub      # the editor's automatic fixes, exit 1 if problems remain
bookx-cli fonts book.epub                   # embedded fonts, unused ones, families that are not embedded
bookx-cli saved-search list
bookx-cli saved-search run "To read" --json
bookx-cli fetch-news daily.toml daily.epub  # builds the EPUB of a news recipe (needs the internet)
bookx-cli plugin run ./trim-whitespace trim author:austen          # shows what would change
bookx-cli plugin run ./trim-whitespace trim author:austen --apply  # writes the books
```

`catalog` prints CSV or JSON with the columns you choose (cells that start with `=`, `+`, `-` or `@` are made safe for
spreadsheets). `saved-search` reads the searches saved in the app; a saved search that uses other saved searches can only
be run in the app. `plugin run` runs one *editor action* of a plugin folder over every book a search finds; without
`--apply` nothing is written, with it the library must not be open in Bookx. Only EPUB books are changed.

### edit

```bash
bookx-cli edit book.epub OEBPS/ch1.xhtml --select-text "some words"
```

Starts Bookx with the book open in the editor (it is added to the library if needed). The names after the file are
opened in tabs; `--select-text` selects the first occurrence in the last one. `bookx --edit …` does the same.

### abs

```bash
bookx-cli abs tokens list                       # the apps that are logged in: id, account, kind, app, times
bookx-cli abs tokens list --user kid --json
bookx-cli abs tokens revoke ID                  # one token, or `FAMILY` (the part of the id before the slash) for a whole login
bookx-cli abs tokens revoke --user kid          # every login of an account
bookx-cli abs tokens revoke --all
```

<figure markdown="1">
![A terminal: bookx-cli abs tokens list and its output](assets/cli-abs-tokens-light.png#only-light)
![A terminal: bookx-cli abs tokens list and its output](assets/cli-abs-tokens-dark.png#only-dark)
<figcaption markdown="1">`bookx-cli abs tokens list` after an app logged in (real output).</figcaption>
</figure>

The logins of the apps of the [Audiobookshelf-compatible server](audiobookshelf.md), the same list as *Accounts and apps* in
the app. A token's secret is never shown. Ending a token makes the app log in again; it takes effect at once, also on a
server that is running. A login is a family of an access and a refresh token: ending either one ends the family.

### serve

```bash
bookx-cli serve --port 8080 --user me:secret                 # OPDS + web page
bookx-cli serve --user me:secret --kosync kosync.json        # plus KOReader progress sync
bookx-cli serve --tls-cert cert.pem --tls-key key.pem        # HTTPS
```

<figure markdown="1">
![A terminal: bookx-cli serve --abs and its output](assets/cli-serve-abs-light.png#only-light)
![A terminal: bookx-cli serve --abs and its output](assets/cli-serve-abs-dark.png#only-dark)
<figcaption markdown="1">`bookx-cli serve --abs` on a library of audiobooks (real output; it keeps running until you press Ctrl+C).</figcaption>
</figure>

It binds to `127.0.0.1` by default; use `--bind 0.0.0.0` to reach it from other devices. Without `--user` access is
open, so always set a user when you bind beyond your own computer. `--read-only` and `--title` are also available.
The server only answers to `Host` names it knows (IP addresses, `localhost`, one-word and `.local`/`.lan` names); add a
public name with `--allow-host books.example.com` or `BOOKX_ALLOWED_HOSTS`.
`--account name:password:Kids,Comics` adds a login that sees only the books tagged with one of those collections (no
collections: all books; repeatable); the password is kept only as a salted hash. `--guest-collection Kids` lets visitors
without a login read, never change, the books of that collection. `--trusted-proxy 127.0.0.1`, `--public-prefix /books` and
`--public-url https://books.example.com` are for a reverse proxy: only a trusted proxy is believed when it sends
`X-Forwarded-For`, `-Prefix` and `-Host`; the prefix may not start with a name Bookx uses itself (`bookx`, `opds`, `api`, `app`, …);
`--public-url` (scheme and name only) makes `serve` print the addresses to give to other devices and allows its name as `Host`. The web client at `/app/` (login of the server needed) lists and searches the library and keeps books on
the device for offline reading.
`--abs` also speaks the Audiobookshelf-compatible API, so apps made for Audiobookshelf can log in with one of the server's
accounts (`--user` or `--account`; the user `bookx` is you at this computer). It is off unless you give the flag. On an
address other than `127.0.0.1` it needs `--tls-cert`/`--tls-key`, or `--allow-cleartext` if you accept that passwords
and tokens cross your home network unencrypted (the Android apps allow plain `http`). `--abs-legacy-token NAME` lets
that account get a token that never expires, only for apps that cannot refresh a login (the KOReader audiobook plugin).
`--abs-linked` also serves the audiobooks that are linked to an e-book. `--abs-max-streams N` (1 to 64, default 4) is how many
audio files one account may have open at once, and `--abs-compat-version X.Y.Z` the server version told to the apps (default 2.38.0; raise it when an app asks for a newer server).
`--data-dir` says where the scan cache of audiobooks lives (the same default as `bookx-cli audiobooks`).
To publish it (or `mcp --http`) under a name such as `https://bookx.lan/books`, see
[Put Bookx behind a reverse proxy](reverse-proxy.md), which lists every service and the configurations of nginx, Caddy, Traefik, HAProxy and Apache.

### mcp

```bash
bookx-cli mcp                                    # Model Context Protocol over stdio (read-only)
bookx-cli mcp --http 127.0.0.1:8765 --token T    # Streamable HTTP with a bearer token (--trusted-proxy ADDR behind a proxy)
bookx-cli mcp --allow-write --allow-dir ~/Downloads
```

Lets AI assistants search and read the library. It is read-only unless `--allow-write` is given. See
[MCP (AI assistants)](ai-assistants.md) for the options, the tools and the safety rules.

!!! note "Limitations"
    - `meta set` edits EPUB files.
    - `bookx-cli` is installed by `make install`; the Flatpak includes it too (`flatpak run --command=bookx-cli com.adhadse.Bookx`).
    - The output above reflects the current `--help`; options may be added over time.

## Questions and answers

??? question "How do I install bookx-cli?"
    Build it with `cargo build --release -p bookx-cli` (`make install` puts it next to `bookx`). The Flatpak includes it:
    `flatpak run --command=bookx-cli com.adhadse.Bookx --help`. See [Install](install.md#command-line-tool).

??? question "Which library does it use?"
    `--library DIR`, else the `BOOKX_LIBRARY` variable, else `~/Documents/Bookx Library`, the same default as the app.
    Commands that change the library take its lock and stop with a message when Bookx has it open.

??? question "How do I convert a book?"
    `bookx-cli convert book.fb2 book.kepub.epub --smarten --device kobo`. The format comes from the output extension.
    `bookx-cli presets` lists ready-made presets, for example `--preset "Kindle (MOBI)"`, and `--report` says what the
    format lost.

??? question "How do I see or change a book's metadata?"
    `bookx-cli meta show book.epub --json` and `bookx-cli meta set book.epub --title "New" --author "A. Writer"`. Changing
    metadata edits EPUB files.

??? question "How do I check a book or a library?"
    `bookx-cli check book.epub` lists structural problems (exit code 1 when it finds errors).
    `bookx-cli library check --drift` does the same work as the Check Now button of main menu → Library Health → Health.

??? question "How do I make a backup or restore one from a terminal?"
    `bookx-cli backup run --to /mnt/nas/bookx --encrypt` copies the books, covers, catalogue and notes (only what is new
    after the first run) and `bookx-cli backup restore latest --to /mnt/nas/bookx --into ~/Books --mode replace-all`
    brings them back (add `--dry-run` to see what would happen). `backup plan`, `list`, `verify` and `journal` are
    there too.
    Passwords come from `BOOKX_WEBDAV_PASSWORD` and `BOOKX_BACKUP_PASSPHRASE`, never from the command line. See
    [Backup and restore](backup-and-restore.md#command-line).

??? question "How do I search from a script?"
    `bookx-cli search 'author:le guin rating:>=4' --json`. The query language is the same as in the library search.

??? question "How do I add a folder of books?"
    `bookx-cli library add ~/Downloads -r`. Other formats are converted to EPUB; `--allow-duplicates` keeps duplicates.

??? question "How do I check what is on my e-reader?"
    `bookx-cli device-check /run/media/me/KOBOeReader`, with `--all` for every book. It never writes to the device.

??? question "How do I run the OPDS server without the app?"
    `bookx-cli serve --port 8080 --user me:secret --kosync kosync.json`. It listens on `127.0.0.1` unless you add `--bind
    0.0.0.0`, and you should always set `--user` when you do. The `--kosync` file keeps the Bookx sync accounts. To publish it
    under a name, use a [reverse proxy](reverse-proxy.md).

??? question "How do I let an AI assistant use my library?"
    `bookx-cli mcp` starts the read-only MCP server over stdio; the MCP page of Bookx Preferences (main menu → Preferences)
    has the setup for the app. Details are in [MCP](ai-assistants.md).

??? question "What do the exit codes mean?"
    `0` success, `1` the command found problems, `2` a usage or runtime error.

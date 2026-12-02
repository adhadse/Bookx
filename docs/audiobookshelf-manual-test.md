# Audiobookshelf-compatible server: the test on real phones and readers

Everything of the server is tested by Bookx's own tests, against recordings of Audiobookshelf 2.38.0 and with the real code of three third-party clients
(`aioaudiobookshelf`, the KOReader audiobook plugin, the KOReader e-book bridge). **No phone app has run against it.** This is the list to do before a release
(0.10.0), by hand, on a home network. Record the result of every line in the table at the end and copy it into the release notes; open an issue for each failure with
the **diagnostic report** (main menu → About → Copy Diagnostics, area *Audiobookshelf-compatible server*: routes, statuses and a reason word for every refusal, no names or paths).

## Set up (once)

1. A library with at least: two audiobooks of several parts, one `.m4b` with chapters, one audiobook in a series (series name and number in its metadata), one e-book with an
   audiobook **linked** to it, one audiobook with a cover.
2. Preferences → Sync → switch on **Audiobookshelf-compatible server**. Write down the address, the user name `bookx` and the password (*Show*).
3. In a phone browser on the same Wi-Fi open `http://ADDRESS/ping`: it must say `{"success":true}`. If not, stop: the phone cannot reach Bookx (firewall, other network).
4. Optional: *Audiobooks linked to e-books* on, for the e-book lines.

Terminal on the computer for the checks marked **(cli)**: `bookx-cli abs tokens list`, `bookx-cli audiobooks progress`.

## Voice (Android)

| # | Do | Expect |
|---|---|---|
| V1 | *Connect Audiobookshelf*: address, then `bookx` and the password | signs in; the library shows; wrong password says "That username or password isn't right." |
| V2 | Open an audiobook, play | **covers on the shelf and in the player** (first report: none), title, chapters; plays; the position moves |
| V3 | Pause, close the app, reopen | continues where it stopped; **(cli)** `audiobooks progress` shows the same place |
| V4 | Play a little in Bookx's own player, then open the book in Voice | Voice starts at Bookx's place |
| V5 | Bookmark in Voice, remove it | **(cli)** `audiobooks progress ID --json` lists, then no longer lists it |
| V6 | Download a book for offline, play in airplane mode | plays; the place is sent when the network is back |
| V7 | Switch the server off in Bookx while the app is open | the app says it cannot reach the server, no crash; switch on again: it recovers without logging in again within an hour |
| V8 | **(cli)** `abs tokens list`, then `abs tokens revoke --user bookx` | Voice has to sign in again |

## Audiobookshelf (official app, Android and iOS)

| # | Do | Expect |
|---|---|---|
| A1 | *Connect to Server*: `http://ADDRESS`, `bookx`, password | signs in (iOS may need the address with `http://` and the port). **Close the app completely and open it again, three times, also after more than an hour: it must not ask for the password** (first report: it asked every time) |
| A1b | Library, home, series: look at the covers | covers show (first report: none) |
| A2 | Home screen | shelves: Continue Listening, Continue Series, Recently Added, Recent Series, Discover, Listen Again, Newest Authors; no error screens |
| A3 | Series, Collections, Authors, Search | series show their books in order; collections are the tags; search finds a title, an author and a series |
| A4 | Play, seek, change speed, sleep timer | works; the place is kept on the server (**(cli)** as V3) |
| A5 | Download a book; delete the download | the files arrive complete (size equals the book's size); no leftovers |
| A6 | Playlist: make one, add two books, reorder, remove one, remove the last | the list follows; removing the last book removes it; the playlist is also in `GET /api/playlists` of another app logged in as `bookx` |
| A7 | Stats screen | shows the listening of the session just played (today, per book) |
| A8 | The cloud icon / live connection | records what it shows (the Socket.IO is minimal); a change of place on another device arrives without reopening |
| A9 | A linked audiobook: *Read* the e-book in the app, move on, then *Play* | the audiobook continues at the matching place |

## Lissen (Android)

| # | Do | Expect |
|---|---|---|
| L1 | Server URL, **Login** = `bookx`, password | signs in |
| L2 | Library, play, chapters, resume | as V2 and V3 |
| L3 | Series and collections tabs | not empty when the library has series and tags |

## KOReader (e-reader)

| # | Do | Expect |
|---|---|---|
| K1 | Audiobook plugin: *Audiobookshelf Server URL*, *Log in*. On the computer first: *Accounts and apps* → *Allow older apps* for `bookx` | logs in; lists the audiobooks |
| K2 | Play a part, stop | the place reaches Bookx (**(cli)** as V3) |
| K3 | *audiobookshelfbridge*: sign in, browse (needs *Audiobooks linked to e-books* on) | lists only the books that have an e-book; series and authors drill in |
| K4 | Download an e-book with the bridge | the EPUB arrives complete and opens |
| K5 | Without the setting (off) | the bridge lists nothing and says the library has no e-books |

## Music Assistant / Home Assistant

| # | Do | Expect |
|---|---|---|
| M1 | Add the Audiobookshelf provider: address, `bookx`, password | the library is browsable |
| M2 | Play an audiobook | plays; the place is kept |
| M3 | Change the place in Bookx while connected | Music Assistant notices without a refresh (Socket.IO), or on the next refresh (note which) |

## Behind a reverse proxy (optional)

With the configurations of [the reverse-proxy guide](../wiki/docs/reverse-proxy.md): repeat V1, V2 and A8 through `https://NAME/books` (or the root). The WebSocket needs
the `Upgrade` headers; a long-polling client works without them.

## Result table

| Client and version | Phone / OS | Lines that passed | Lines that failed (issue) | Notes |
|---|---|---|---|---|
| Voice | | | | |
| Audiobookshelf app | | | | |
| Lissen | | | | |
| KOReader audiobook plugin | | | | |
| KOReader audiobookshelfbridge | | | | |
| Music Assistant | | | | |

When every line of a client passes, change its cell in the matrix of `docs/audiobookshelf-compat.md` from **S** (source) to **P** (phone) and say so in the wiki page *What has been checked*.

# Audiobookshelf apps

Bookx can speak the protocol of the Audiobookshelf server, so the many apps made for it can play the audiobooks of your
Bookx library on a phone, tablet or e-reader and keep your place in step with the Bookx player. Bookx is **not**
Audiobookshelf: it has no web interface of its own for this, no admin screens and nothing that changes a book. The apps
can browse, stream, download and remember where you stopped, and that is all.

It is **off until you switch it on** and only your imported audiobooks (*Add Audiobook*, or `bookx-cli library add`) are
offered, not e-books.

## Switch it on

1. Open **Preferences → Sync** and find **Audiobookshelf-compatible server**.
2. Switch it on. Bookx starts its library server, opens it to your network and makes a library password if you have
   none (look under **Advanced**).
3. Type the **address** shown under it into the app, or scan the **QR code** next to it. It looks like
   `http://192.168.1.20:8080`.
4. Log in with the user name **`bookx`** and the library password. To give someone their own login, add an account under
   **Advanced → Library server accounts**: the account name and password work in the apps, and the account sees only the
   collections you chose.

*Accounts and apps* lists the logins of the apps (which app, when it was last used) and lets you log one out, or an
account out of every app.

The address works from other devices on the same network. For use over the internet, put Bookx behind a reverse proxy
with HTTPS ([Reverse proxy](reverse-proxy.md)); do not open the port to the internet as it is.

## What each app needs

| App | How to connect | Notes |
|---|---|---|
| **Voice** (Android) | Choose *Audiobookshelf*, type the address, user `bookx` and the password | Plays, downloads, remembers your place and bookmarks. |
| **Audiobookshelf** (official, Android and iOS) | Server address, user, password | Plays and downloads. The cloud icon says there is no live connection (no socket), and the bookmark button of the player is hidden: Bookx does not offer the live channel yet. |
| **Lissen** (Android) | Server address, user, password | Plays, keeps the place. |
| **KOReader audiobook plugin** | Server address, user, password. Needs *Allow older apps* for that account | The plugin cannot renew a login, so it needs the login that never expires: in **Accounts and apps** switch *Allow older apps (a login that never expires)* on for the account, then log in from the plugin. |
| **Music Assistant, Home Assistant** | The Audiobookshelf provider with the address, user and password | Browses and plays through the same calls. |

Not every app has been tried on a device: see [what has been checked](#what-has-been-checked).

## Your place is shared

The login `bookx` is *you at this computer*: its place in every audiobook is the same one the Bookx player uses. Stop in the
app and Bookx continues from there, and the other way round. Other accounts have their own places. When two devices
disagree, the newer write wins; a recording the app uploaded later never moves your place back if you listened
somewhere else since. A book that is finished stays finished until you move away from the end.

## Security

* **Off by default**, and only while the library server runs.
* Apps log in with a password and then use short-lived tokens that Bookx stores only as a fingerprint. A reused token ends
  that login. *Log out everywhere* ends all of an account's logins.
* **Older apps** may get a login that never expires, only for accounts you allow and only on request; it is shown once.
* The Android apps accept plain `http` on your network. Anybody on that network can then read the password and the audio.
  Bookx says so under the switch. Turn on **HTTPS** under **Advanced** if your app accepts the certificate (a self-signed
  one has to be installed on the phone first), or use a reverse proxy with a real certificate.
* Apps can read the audio of the books their account may see and write their own place. They cannot change, upload
  or delete books or files.

On the command line the same server is `bookx-cli serve --abs`; see [Command line](command-line.md#serve). It refuses to listen
beyond this computer without HTTPS unless you pass `--allow-cleartext`.

## Limits

* No Socket.IO (live updates between devices), no web interface, no podcasts, no transcoding or HLS: the original files are
  always sent, so a device must be able to play them. Opus files are listed but some devices cannot play them.
* Series, collections and playlists are empty. Cover images are sent as they are, not resized.
* Listening statistics are not kept for the apps.
* Only audiobooks that Bookx imported are shown, not e-books with a linked audiobook.
* If you move or replace the audio files after Bookx scanned them, the app gets *not found* for them until you open the
  book in Bookx again.

## What has been checked

The protocol was checked against recorded answers of an Audiobookshelf 2.38.0 server and against two third-party client
libraries that run unchanged (the Python library behind Music Assistant and Home Assistant, and the client module of the
KOReader audiobook plugin). **Voice, the official app and Lissen have not been run on a phone yet**; they are expected to
work from reading their source. See `docs/audiobookshelf-compat.md` in the source for the table, and
[Troubleshooting](troubleshooting.md) if an app cannot connect: check the address (with `http://` and the port), the user
name `bookx`, that **Preferences → Sync** shows the server on, and the firewall.

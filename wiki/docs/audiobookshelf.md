# Audiobookshelf apps

Bookx can speak the protocol of the Audiobookshelf server, so the many apps made for it can play the audiobooks of your
Bookx library on a phone, tablet or e-reader and keep your place in step with the Bookx player. Bookx is **not**
Audiobookshelf: it has no web interface of its own for this, no admin screens and nothing that changes a book. The apps
can browse, stream, download and remember where you stopped, and that is all.

It is **off until you switch it on** and only your imported audiobooks (*Add Audiobook*, or `bookx-cli library add`) are
offered, not e-books.

## Switch it on

1. Open the main menu → **Preferences** → **Sync**. Find the group **Audiobookshelf-compatible server**.
2. Switch on **Audiobookshelf-compatible server**. Bookx starts its library server, opens it to your network and makes a library
   password if you have none.
3. The group now shows what the app asks for. **Type these three things in the app**:

   | The app asks for | In Bookx it is the row | Example |
   |---|---|---|
   | Server address (URL) | **Address for the app** (copy button, **QR code** button) | `http://192.168.1.20:8080` |
   | User name | **User name** (copy button) | `bookx` |
   | Password | **Password**: **Show** (opens a small window with it), **Copy**, **Change** (jumps to the field under Advanced) | the 12 characters Bookx made |

   The QR code only holds the address: apps do not read a user name or password from it.
4. Read **Connection check**: it says whether the server answers at that address (Bookx asks it for its own `/ping`). **Last app
   login** says whether an app has tried to log in, and whether it was refused.
5. Optional: to give someone their own login, add an account under **Advanced → Library server accounts**. The group lists
   them under **Other logins**; each account sees only the collections you chose. **Accounts and apps** at the bottom opens the
   list of logged-in apps, with *Log out* per app and *Log out everywhere* per account, and the window starts with **How to log in**,
   the same three rows.

The address works from other devices on the same network. For use over the internet, put Bookx behind a reverse proxy
with HTTPS ([Reverse proxy](reverse-proxy.md)); do not open the port to the internet as it is.

## What each app needs

| App | Where to type it | The fields it shows | Notes |
|---|---|---|---|
| **Voice** (Android) | *Connect Audiobookshelf* | **Server address**, then **Continue**, then **Username**, **Password** and **Sign in** | Plays, downloads, remembers your place and bookmarks. Wrong password: “That username or password isn't right.” Wrong address: “Voice can't reach an Audiobookshelf server there. Are you on the right network?” |
| **Audiobookshelf** (official, Android and iOS) | *Connect to Server* | **Server address**, **Username**, **Password**, **Submit** | Plays and downloads. The cloud icon says there is no live connection, and the bookmark button of the player is hidden until the live connection is supported. |
| **Lissen** (Android) | *Connect to server* | **Server URL**, **Login** (this is the user name), **Password**, **Connect** | Plays, keeps the place. |
| **KOReader audiobook plugin** | its menu *Audiobookshelf Server URL*, then *Log in to …* | server URL, **Username**, **Password** | Needs *Allow older apps* for the account (see below). |
| **Music Assistant, Home Assistant** | the Audiobookshelf provider of Music Assistant | server URL, user name, password | Browses and plays through the same calls. |

The field names above are the ones in the source of each app (Voice, the official app, Lissen and the KOReader plugin); none of
them was run on a phone here, so a label may differ on your version. Music Assistant's field labels were not checked.

*Older apps.* The KOReader plugin cannot renew a login, so it needs the login that never expires: in **Accounts and apps** switch
*Allow older apps (a login that never expires)* on for the account, then log in from the plugin.

## The app asks for a user name and password

That is expected. Use:

* **User name `bookx`** and the **library password** (the **Password** row of the group, **Show** reveals it), or
* the name and password of an account made under **Advanced → Library server accounts**.

The Audiobookshelf password of another server does not work here, and neither does your Bookx *sync* account of KOReader.

If the app says the login is wrong, look at **Last app login** in the group: it says the app tried and was refused, which means the
address is right and the name or password is not. Names are exact (`bookx`, not `Bookx`). If **Last app login** says no app has
tried, the app never reached Bookx: check the address.

## If the app cannot connect

1. **Address:** it must be the one shown in **Address for the app**, with `http://` (or `https://` when HTTPS is on) and the port.
   Android apps need the port when it is not 80 or 443. The phone must be on the **same network** (Wi-Fi) as this computer, not
   on mobile data or a guest Wi-Fi.
2. **Test it in the phone's browser:** open `http://<address>/ping`. The page must show `{"success":true}`. If it does not, the
   phone cannot reach Bookx, and no app setting will help.
3. **Firewall:** many Linux distributions, Fedora among them, block incoming connections to port 8080 by default. If **Connection
   check** says the server answers but the phone cannot reach it, Bookx shows a note when it sees firewalld running without
   the port. Allow it with `sudo firewall-cmd --add-port=8080/tcp` (until the next restart; add `--permanent` and run
   `sudo firewall-cmd --reload` to keep it).
4. **Server version:** Voice needs an Audiobookshelf server of version 2.26 or newer; Bookx answers as 2.38.0.
5. **HTTPS:** an app that tries `https://` on a plain-http Bookx fails. Type `http://` explicitly.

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

* Live updates between devices (Socket.IO) are minimal: an app that listens gets your place and bookmarks when another device changes them. There is no web interface, no podcasts, no transcoding or HLS: the original files are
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

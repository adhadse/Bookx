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

<figure markdown="1">
![Preferences, Sync page: the Audiobookshelf-compatible server switched on, with its address, the Accounts and apps row and the note about unencrypted connections](assets/abs-prefs-on-light.png#only-light)
![Preferences, Sync page: the Audiobookshelf-compatible server switched on, with its address, the Accounts and apps row and the note about unencrypted connections](assets/abs-prefs-on-dark.png#only-dark)
<figcaption markdown="1">Preferences → Sync after switching it on: the switch, the **address for the app** (with a copy button and a QR code) and **Accounts and apps**. The note under the group is the warning about plain `http` on your network.</figcaption>
</figure>

### The address and the QR code

The address is the one thing every app asks for. It works from other devices on the same network. **Copy address** puts it on
the clipboard; **QR code** shows it as a code you can scan from a phone, so you do not have to type it.

<figure markdown="1">
![The QR code dialog showing the address of the server](assets/abs-qr-light.png#only-light)
![The QR code dialog showing the address of the server](assets/abs-qr-dark.png#only-dark)
<figcaption markdown="1">The **QR code** of the address (here `http://192.168.1.20:8080`, the example address used in all pictures). It holds the address only, not the password.</figcaption>
</figure>

For use over the internet, put Bookx behind a reverse proxy with HTTPS ([Reverse proxy](reverse-proxy.md)); do not open the
port to the internet as it is.

### Accounts and apps

*Accounts and apps* lists the logins of the apps (which app, when it was last used) and lets you log one out, or an account
out of every app.

<figure markdown="1">
![The Accounts and apps window: the account bookx with its switches and buttons, and three apps that are logged in](assets/abs-accounts-light.png#only-light)
![The Accounts and apps window: the account bookx with its switches and buttons, and three apps that are logged in](assets/abs-accounts-dark.png#only-dark)
<figcaption markdown="1">The window *Accounts and apps*: the accounts that may log in, and under **Apps that are logged in** one line per app with a **Log out** button. The three apps here logged in with real requests to the server; no phone app was run to make the picture.</figcaption>
</figure>

### An older app: a login that never expires

Some apps cannot renew a login (the KOReader audiobook plugin is one). For them switch **Allow older apps** on for the
account and press **Make token**: Bookx shows a login that never expires **once**, and keeps only a fingerprint of it. It
then appears in the list of apps as *never expires* and ends with **Log out** like any other.

<figure markdown="1">
![The dialog Token for an older app with the token and the buttons Copy and Close](assets/abs-token-light.png#only-light)
![The dialog Token for an older app with the token and the buttons Copy and Close](assets/abs-token-dark.png#only-dark)
<figcaption markdown="1">The token is shown once. This one belongs to the picture's test library and was never used.</figcaption>
</figure>

<figure markdown="1">
![The Accounts and apps window after a token was made: the list of apps has a line for the older app that never expires](assets/abs-accounts-older-light.png#only-light)
![The Accounts and apps window after a token was made: the list of apps has a line for the older app that never expires](assets/abs-accounts-older-dark.png#only-dark)
<figcaption markdown="1">After **Make token** the list has a line for the older app.</figcaption>
</figure>

### More accounts, HTTPS and the port

Under **Advanced** (the same Sync page) are the settings of the library server that the apps use: the **port**, **Use HTTPS**,
the library password and **Library server accounts**. Turn on HTTPS if your app accepts the certificate; a self-signed one has
to be installed on the phone first.

<figure markdown="1">
![The Advanced rows of the Sync page: Allow other devices on the network, the masked library password, the port and Use HTTPS](assets/abs-advanced-https-light.png#only-light)
![The Advanced rows of the Sync page: Allow other devices on the network, the masked library password, the port and Use HTTPS](assets/abs-advanced-https-dark.png#only-dark)
<figcaption markdown="1">**Advanced**: the library password (masked, with a button to show it), the **port** (the firewall must allow it) and **Use HTTPS**.</figcaption>
</figure>

**Library server accounts** gives someone their own login: the account name and password work in the apps, and the account
sees only the collections (tags) you chose.

<figure markdown="1">
![The Add Account dialog: name, password, repeat the password, and the collections the account may see](assets/abs-account-form-light.png#only-light)
![The Add Account dialog: name, password, repeat the password, and the collections the account may see](assets/abs-account-form-dark.png#only-dark)
<figcaption markdown="1">Adding an account: a name, a password (typed twice) and the collections it may see. Here `kids` sees only books tagged *adventure*.</figcaption>
</figure>

<figure markdown="1">
![The Library server accounts window listing the account kids that sees only adventure, and the Allow guests switch](assets/abs-library-accounts-light.png#only-light)
![The Library server accounts window listing the account kids that sees only adventure, and the Allow guests switch](assets/abs-library-accounts-dark.png#only-dark)
<figcaption markdown="1">The account is listed with what it sees. Changes restart the running server.</figcaption>
</figure>

## What each app needs

| App | How to connect | Notes |
|---|---|---|
| **Voice** (Android) | Choose *Audiobookshelf*, type the address, user `bookx` and the password | Plays, downloads, remembers your place and bookmarks. |
| **Audiobookshelf** (official, Android and iOS) | Server address, user, password | Plays and downloads. The cloud icon says there is no live connection (no socket), and the bookmark button of the player is hidden: Bookx does not offer the live channel yet. |
| **Lissen** (Android) | Server address, user, password | Plays, keeps the place. |
| **KOReader audiobook plugin** | Server address, user, password. Needs *Allow older apps* for that account | The plugin cannot renew a login, so it needs the login that never expires: in **Accounts and apps** switch *Allow older apps (a login that never expires)* on for the account, then log in from the plugin. |
| **Music Assistant, Home Assistant** | The Audiobookshelf provider with the address, user and password | Browses and plays through the same calls. |

Not every app has been tried on a device: see [what has been checked](#what-has-been-checked).

<figure markdown="1">
![Diagram: Audiobookshelf apps reach the Bookx server on your computer, which reads your audiobooks](assets/abs-overview-light.png#only-light)
![Diagram: Audiobookshelf apps reach the Bookx server on your computer, which reads your audiobooks](assets/abs-overview-dark.png#only-dark)
<figcaption markdown="1">Diagram: the apps talk to Bookx over your network and Bookx reads your audiobooks. **The apps themselves are not shown**: Voice, the official app and Lissen have not been run here, so there is no honest screenshot of them.</figcaption>
</figure>

## Your place is shared

The login `bookx` is *you at this computer*: its place in every audiobook is the same one the Bookx player uses. Stop in the
app and Bookx continues from there, and the other way round. Other accounts have their own places. When two devices
disagree, the newer write wins; a recording the app uploaded later never moves your place back if you listened
somewhere else since. A book that is finished stays finished until you move away from the end.

<figure markdown="1">
![Diagram: the Bookx player and an app share one saved place](assets/abs-place-light.png#only-light)
![Diagram: the Bookx player and an app share one saved place](assets/abs-place-dark.png#only-dark)
<figcaption markdown="1">Diagram: one place, two players.</figcaption>
</figure>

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

<figure markdown="1">
![The Privacy page of Preferences listing the Audiobookshelf-compatible server among what Bookx can connect to](assets/abs-privacy-row-light.png#only-light)
![The Privacy page of Preferences listing the Audiobookshelf-compatible server among what Bookx can connect to](assets/abs-privacy-row-dark.png#only-dark)
<figcaption markdown="1">The Privacy page lists the server among everything Bookx can connect to, and says that it is off until you switch it on.</figcaption>
</figure>

### From the command line

On the command line the same server is `bookx-cli serve --abs`; see [Command line](command-line.md#serve). It refuses to listen
beyond this computer without HTTPS unless you pass `--allow-cleartext`.

<figure markdown="1">
![A terminal: bookx-cli serve --abs with a user and a password](assets/cli-serve-abs-light.png#only-light)
![A terminal: bookx-cli serve --abs with a user and a password](assets/cli-serve-abs-dark.png#only-dark)
<figcaption markdown="1">`bookx-cli serve --abs` (real output; the server runs until you press Ctrl+C).</figcaption>
</figure>

## Limits

* No Socket.IO (live updates between devices), no web interface, no podcasts, no transcoding or HLS: the original files are
  always sent, so a device must be able to play them. Opus files are listed but some devices cannot play them.
* Series, collections and playlists are empty. Cover images are sent as they are, not resized.
* Listening statistics are not kept for the apps.
* Only audiobooks that Bookx imported are shown, not e-books with a linked audiobook.
* If you move or replace the audio files after Bookx scanned them, the app gets *not found* for them until you open the
  book in Bookx again.

<figure markdown="1">
![Diagram: what an Audiobookshelf app can do with Bookx and what it cannot](assets/abs-limits-light.png#only-light)
![Diagram: what an Audiobookshelf app can do with Bookx and what it cannot](assets/abs-limits-dark.png#only-dark)
<figcaption markdown="1">Diagram: the limits at a glance.</figcaption>
</figure>

## What has been checked

The protocol was checked against recorded answers of an Audiobookshelf 2.38.0 server and against two third-party client
libraries that run unchanged (the Python library behind Music Assistant and Home Assistant, and the client module of the
KOReader audiobook plugin). **Voice, the official app and Lissen have not been run on a phone yet**; they are expected to
work from reading their source. See `docs/audiobookshelf-compat.md` in the source for the table, and
[Troubleshooting](troubleshooting.md) if an app cannot connect: check the address (with `http://` and the port), the user
name `bookx`, that **Preferences → Sync** shows the server on, and the firewall.

<figure markdown="1">
![A terminal: curl asks the running server for /ping and gets success true](assets/cli-abs-ping-light.png#only-light)
![A terminal: curl asks the running server for /ping and gets success true](assets/cli-abs-ping-dark.png#only-dark)
<figcaption markdown="1">The simplest check you can run yourself: ask the running server whether it is there. `/ping` answers `{"success":true}`.</figcaption>
</figure>

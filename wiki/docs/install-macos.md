# Install on macOS

Bookx for macOS is a normal app, **Bookx.app**, for Macs with an **Apple silicon** chip (M1 or newer). It needs macOS 14
or newer. **Intel Macs are not supported yet**: there is no Intel build in the releases. The Linux and Windows installs are
on the [Install page](install.md).

!!! note "How much has it been tried?"

    The Mac version was run and checked on **macOS 26** (in a virtual machine) and **macOS 27** (on a real Apple
    silicon Mac). macOS 14 and 15, which the app says it supports, were not tried, and neither was VoiceOver or a touch
    pad's pinch and swipe gestures. The app is not signed with an Apple developer certificate and is not notarized yet,
    so macOS asks you to confirm the first start ([below](#the-first-start)). Keep a backup of your library, as on
    every system.

## Install, update and remove

![Bookx on macOS: the library window with the sidebar and five books](assets/mac-library-light.png#only-light)
![Bookx on macOS: the library window with the sidebar and five books](assets/mac-library-dark.png#only-dark)

#### Install

1. Download `bookx-<version>-macos-arm64.dmg` (or the `.zip`, which holds the same app) from
   [GitHub Releases](https://github.com/adhadse/Bookx/releases/latest), and `SHA256SUMS` from the same page.
2. Check the download in Terminal, in the folder you downloaded to:

    ```bash
    shasum -a 256 -c SHA256SUMS --ignore-missing
    ```

    It prints `OK` for your file. The release files are also signed; see [Verify your download](install.md#verify-your-download)
    for `gh attestation verify` and `cosign`.
3. Open the disk image and drag **Bookx** onto **Applications**. With the `.zip`, double-click it and move `Bookx.app`
   to *Applications* yourself.
4. Open Bookx from *Applications* (or Launchpad). The first start needs one extra step, [below](#the-first-start).

#### Update

Bookx looks for updates when it starts. When there is one, click **Update** in the notice above the library: it downloads
the new version, asks to close, replaces `Bookx.app` and opens it again. Your library and settings are not inside the app
and stay as they are. The app must be in a folder you can write to (*Applications* is, for an administrator). See
[Update](install.md#update).

By hand: download the next release and replace `Bookx.app` in *Applications* (quit Bookx first). After replacing it, macOS may
ask you to confirm the first start again.

#### Remove

1. Quit Bookx (**Bookx → Quit**, or ++cmd+q++) and drag `Bookx.app` to the Bin.
2. Optional, to remove settings and downloaded voices too: delete the folder
   `~/Library/Application Support/com.adhadse.Bookx`, the folder `~/Library/Caches/com.adhadse.Bookx` and the file
   `~/Library/Preferences/com.adhadse.Bookx.plist` (in Finder: **Go → Go to Folder…**, ++cmd+shift+g++, then paste the
   path), and the items named `com.adhadse.Bookx` in **Keychain Access**, where saved passwords are kept.

Your library folder (by default *Documents/Bookx Library*) holds your books and is **not** touched by any of this.

## The first start

![Diagram: Bookx Not Opened, then Privacy and Security, Open Anyway, confirm](assets/macos-gatekeeper-light.png#only-light)
![Diagram: Bookx Not Opened, then Privacy and Security, Open Anyway, confirm](assets/macos-gatekeeper-dark.png#only-dark)

The first time you open Bookx, macOS (Gatekeeper) shows **"Bookx" Not Opened** and says Apple could not verify that it
is free of malware. That is because Bookx is not notarized by Apple yet, not because the file is damaged. The dialog
offers only *Move to Trash* and *Done*: choose **Done**. The picture is a drawing of the steps, not a screenshot
(the System Settings pages were not captured):

1. Open **System Settings → Privacy & Security** and scroll down to **Security**.
2. Next to *"Bookx" was blocked to protect your Mac*, click **Open Anyway**.
3. Click **Open Anyway** again in the dialog that follows and enter your password (or use Touch ID).

Bookx opens, and from then on it opens like any app. The **Open Anyway** button is only there for a while (about an hour) after
the blocked attempt; if it is gone, try to open Bookx once more.

If you prefer Terminal, this does the same, once:

```bash
xattr -dr com.apple.quarantine /Applications/Bookx.app
```

(It removes the "downloaded from the internet" mark from the app.) On macOS 15 and newer the old *right-click → Open*
shortcut does not offer an **Open** button for such an app, so use one of the two ways above. Before you do this, check the
download as shown [above](#install-update-and-remove) so that you know it is the file the project built.

On the first start the library is empty and shows the welcome page, as on [every system](getting-started.md); the
default library folder is *Documents/Bookx Library*.

## Keyboard, menus and windows

![Diagram: Ctrl shortcuts of Linux and Windows are Cmd shortcuts on a Mac](assets/macos-keys-light.png#only-light)
![Diagram: Ctrl shortcuts of Linux and Windows are Cmd shortcuts on a Mac](assets/macos-keys-dark.png#only-dark)

- **Cmd instead of Ctrl.** Every shortcut that uses ++ctrl++ in the [shortcut tables](shortcuts.md) is ++cmd++ on a
  Mac: ++cmd+o++ adds books, ++cmd+f++ searches, ++cmd+comma++ opens Preferences, ++cmd+k++ opens the command
  palette, ++cmd+q++ quits. The menus show the Mac symbols (for example ⌘Q). Shortcuts without Ctrl (++f9++,
  ++escape++, the arrow keys, ++space++) are the same. ++cmd+m++ minimises a window.
- A few mouse combinations still use the **Control** key, not Cmd: for example zooming with Ctrl and the mouse wheel in
  the reader and the editor.
- **Menu bar.** The Mac menu bar shows the *Bookx* menu (About, Settings, Services, Hide, Quit). Everything else
  is in Bookx's own buttons and menus in the window, as on every system.
- **Windows.** The red, yellow and green buttons are at the top left of every window; green is full screen and
  back, yellow minimises.
- **Dark mode** follows System Settings → Appearance while Bookx is open.

## Open with and the Dock

![Diagram: Open With in Finder hands the book to Bookx, which adds it to the library](assets/macos-open-with-light.png#only-light)
![Diagram: Open With in Finder hands the book to Bookx, which adds it to the library](assets/macos-open-with-dark.png#only-dark)

Bookx declares the formats it reads (EPUB, KEPUB, MOBI, AZW, AZW3, FB2, FBZ, CBZ, CBR, CBT, PDF, RTF, ODT, DOCX, LRF, CHM and
more), so Finder lists it under **Open With** for those files. It is offered as an *alternative*: Books and Preview
stay the default program for the types they open. To make Bookx the default for one type, select a file, press
++cmd+i++ (Get Info), choose Bookx under **Open with** and press **Change All**.

- Choosing *Open With → Bookx*, double-clicking a file that is set to open with Bookx, or **dropping a file on the Dock
  icon** hands the book to Bookx, which adds it to the library. If Bookx is already running, that window is used: there is
  only one Bookx process. A dropped file may ask *Add as another format?* when the book is already in the library.
- You can also drag a book from Finder onto the library window.
- `bookx://` links open the library entry in Bookx.

## Where your data is

![Diagram: settings and data in Library/Application Support, books in Documents](assets/macos-data-light.png#only-light)
![Diagram: settings and data in Library/Application Support, books in Documents](assets/macos-data-dark.png#only-dark)

| What | Where |
|---|---|
| Library (your books and the catalogue) | `~/Documents/Bookx Library` (change it in *Bookx → Settings* (++cmd+comma++) → *Library*) |
| Settings | `~/Library/Application Support/com.adhadse.Bookx/config.json` |
| Dictionaries, plugins, patches, read-aloud voices | below `~/Library/Application Support/com.adhadse.Bookx/` (`dictionaries`, `plugins`, `patches`, `tts`) |
| Caches (covers, downloaded lists) | `~/Library/Caches/com.adhadse.Bookx` |
| Log and crash notes | `~/Library/Application Support/com.adhadse.Bookx/state` |
| Window and system bits | one small file, `~/Library/Preferences/com.adhadse.Bookx.plist`, which the toolkit (GTK) writes |
| Saved passwords | the **login keychain** (not in a file), items named `com.adhadse.Bookx`; see [Passwords](backup-and-restore.md#passwords) |

To open a folder in Finder use **Go → Go to Folder…** (++cmd+shift+g++) and paste the path. **Main menu → About Bookx →
Troubleshooting** and *Copy Diagnostics* show where the library and the settings file are, with your user name hidden.
The app itself holds no data: you can replace or delete `Bookx.app` at any time.

## Read aloud, spell check and passwords

![Preferences on macOS with the Dictionaries and Text to Speech pages in the list](assets/mac-preferences-light.png#only-light)
![Preferences on macOS with the Dictionaries and Text to Speech pages in the list](assets/mac-preferences-dark.png#only-dark)

| Feature | Included in the app | What you do |
|---|---|---|
| [Read aloud](read-aloud.md) (natural voices) | `espeak-ng` | Press *Read Aloud*: Bookx asks once to download the speech runtime and the Kokoro voice (about 130 MB), from the internet. Voices are kept in `~/Library/Application Support/com.adhadse.Bookx/tts`. Bookx plays through the Mac's sound system (the default output); no player program is needed. The runtime loads on a Mac, but nobody has yet listened to a voice read a whole book on one |
| Spell check in the [editor](editing.md#spelling) | **no dictionaries** | Put Hunspell dictionary files (`xx_YY.aff` and `xx_YY.dic`) into `~/Library/Spelling` (or `/Library/Spelling`). Bookx also looks in `/opt/homebrew/share/hunspell` and `/usr/local/share/hunspell` if you use Homebrew's `hunspell` |
| [Dictionaries](reading.md#dictionaries-and-wikipedia) for look-up | none | Bookx offers to download the StarDict ones, or add your own |

**Passwords** (WebDAV, e-mail, the library server and so on) go into the **login keychain**, never into a file. The first
time, macOS may ask whether Bookx may use the keychain: allow it. If your login keychain is **locked**, Bookx cannot save
the password and says so (it is forgotten when Bookx closes): unlock the keychain in *Keychain Access* and save it
again. The exact wording of the macOS prompts was not recorded on every version.

## What is different on a Mac

![Bookx on macOS: the reader with a book in the Light theme](assets/mac-reader-light.png#only-light)
![Bookx on macOS: the reader with a book in the Light theme](assets/mac-reader-dark.png#only-dark)

Everything else in this wiki applies. These are the differences and limits. The whole list across systems is on
[Platform support](platform-support.md).

- **Apple silicon only**, macOS 14 or newer. No Intel build.
- **No device detection.** Bookx does not notice a plugged-in Kobo, Kindle or USB e-reader (`/Volumes`) and has no phone
  (MTP) support: the detection of mounted devices is a Linux desktop feature. Only plain folders you choose by path are
  offered. Sync over the network (WebDAV folders, KOReader progress sync) works as on Linux. See
  [Devices](devices-and-sharing.md).
- **No media keys, Now Playing or Control Centre controls** for audiobooks and read aloud (they use the Linux MPRIS
  service). The player's own buttons and shortcuts work.
- **No Deep Check**, no Flatpak, no GNOME Online Accounts and no firewall hints. Back up to a folder (an external
  drive, or a folder your cloud client syncs) or WebDAV. If you use the macOS firewall and start the library server for other devices, allow Bookx to accept
  incoming connections there (Bookx gives no firewall hint here).
- **VoiceOver** (the screen reader) was not tried; GTK 4's accessibility support on macOS is much weaker than on Linux.
- **Trackpad gestures** (pinch to zoom, swipe to turn a page) and the direction of the wheel with "natural scrolling" were
  not tried. Page turns with the arrow keys, ++space++ and the mouse wheel work.
- **Input methods:** typing Chinese (Pinyin) into the search box worked in a virtual machine; other input methods were not
  tried.
- Bookx draws its own window frames and header bars (GTK, libadwaita) instead of the native Mac ones, so it looks like
  the Linux and Windows versions, not like a Mac app.

A problem on a Mac? See [Troubleshooting](troubleshooting.md#problems-on-a-mac).

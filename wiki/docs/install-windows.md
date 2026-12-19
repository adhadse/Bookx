# Install on Windows

Bookx for Windows is a **portable folder**: you unzip it, run `bookx.exe` and that is all. There is no installer,
nothing is written to *Program Files* and no administrator rights are needed. It is for 64-bit Windows (x64). The Linux
and macOS installs are on the [Install page](install.md).

!!! note "How much has it been tried?"

    The Windows version was run and checked on **one** system: Windows 11 Enterprise Evaluation in a virtual machine
    (every feature of the app, at 100 % and 200 % display scale, with a user name that has a space and an umlaut). It has
    not been tried on Windows 10, on a laptop with a touch screen, with a screen reader or with a real graphics card.
    The program is not signed with a publisher certificate yet, so Windows asks you to confirm the first start
    ([below](#the-first-start)). Keep a backup of your library, as on every system.

## Install, update and remove

![Bookx on Windows 11: the library window with the sidebar and five books](assets/win-library-light.png#only-light)
![Bookx on Windows 11: the library window with the sidebar and five books](assets/win-library-dark.png#only-dark)

#### Install

1. Download `bookx-<version>-windows-x64.zip` from [GitHub Releases](https://github.com/adhadse/Bookx/releases/latest),
   and `SHA256SUMS` from the same page.
2. Check the download (it catches a damaged or swapped file). In PowerShell, in the folder you downloaded to:

    ```powershell
    (Get-FileHash .\bookx-0.14.0-windows-x64.zip -Algorithm SHA256).Hash.ToLower()
    Select-String 'windows-x64.zip' SHA256SUMS
    ```

    The two lines must show the same 64 characters. The release files are also signed; see
    [Verify your download](install.md#verify-your-download) for `gh attestation verify` and `cosign`.
3. Right-click the zip, choose **Properties**, tick **Unblock** if the box is there, press **OK**. This removes the
   "downloaded from the internet" mark and makes the first start quieter.
4. Right-click the zip, **Extract All**, and pick a folder you can write to: your user folder, *Documents* or another
   drive. **Not** *Program Files*: the folder is portable and Windows protects *Program Files* from programs that write
   there.
5. Open the new `Bookx` folder and double-click `bin\bookx.exe`. If you like, pin it to the Start menu or the task bar
   from its right-click menu.

What is in the folder:

| Path | What it is |
|---|---|
| `bin\bookx.exe` | the app |
| `bin\bookx-cli.exe` | the [command-line tool](command-line.md) (run it from a terminal opened in `bin`) |
| `bin\*.dll`, `share\`, `lib\` | the GTK 4 libraries, icons, the code view's syntax files and the speech helper `espeak-ng`; Bookx needs them next to it, so move the whole folder, never only the `.exe` |
| `Register-FileTypes.cmd`, `Unregister-FileTypes.cmd` | the optional *Open with* entries ([below](#open-with-and-file-types)) |

The four Microsoft **Visual C++ runtime** files (`vcruntime140.dll`, `vcruntime140_1.dll`, `msvcp140.dll`,
`msvcp140_1.dll`) are in `bin` too, so a clean Windows needs nothing extra.

#### Update

Bookx looks for updates when it starts. When there is one, click **Update** in the notice above the library: it downloads
the new version, asks to close, replaces its own folder and opens again. Your library and settings are not in the program
folder and stay as they are. The folder must be one you can write to (not `C:\Program Files`). See [Update](install.md#update).

By hand: download the next release, unzip it into a **new** folder and start it from there. When the new version works, delete
the old folder. If you registered the file types, run `Unregister-FileTypes.cmd` of the old folder first, then
`Register-FileTypes.cmd` of the new one.

#### Remove

1. Run `Unregister-FileTypes.cmd` if you ever ran `Register-FileTypes.cmd`.
2. Delete the `Bookx` folder.
3. Optional, to remove settings and downloaded voices too: delete `%APPDATA%\adhadse\Bookx` and
   `%LOCALAPPDATA%\adhadse\Bookx` (type them into the address bar of File Explorer) and the entries named
   `com.adhadse.Bookx` in **Credential Manager**, where saved passwords are kept.

Your library folder (by default *Documents\Bookx Library*) holds your books and is **not** touched by any of this.

## The first start

![Diagram: Windows protected your PC, More info, Run anyway](assets/windows-smartscreen-light.png#only-light)
![Diagram: Windows protected your PC, More info, Run anyway](assets/windows-smartscreen-dark.png#only-dark)

The first time you run `bookx.exe`, **Windows SmartScreen** may show a blue box: *Windows protected your PC*. It says
that because Bookx is not signed with a code-signing certificate yet, not because the file is damaged. The picture is a
drawing of the steps, not a screenshot (no screenshot of this box was taken):

1. Click **More info** (the words under the paragraph).
2. Click **Run anyway**.

Windows remembers your choice for that file. Do not press *Don't run*. Before you do this, check the download as shown
[above](#install-update-and-remove) so that you know it is the file the project built. If your organisation's
antivirus or policy blocks unsigned programs, Bookx cannot be started there; that is a limit of the missing signature.

On the very first start the library is empty and shows the welcome page, as on [every system](getting-started.md); the
default library folder is *Documents\Bookx Library*.

## Open with and file types

![Diagram: Register-FileTypes.cmd adds Bookx to the Open with list of the current user](assets/windows-file-types-light.png#only-light)
![Diagram: Register-FileTypes.cmd adds Bookx to the Open with list of the current user](assets/windows-file-types-dark.png#only-dark)

An unzipped folder cannot register itself, so Bookx does not appear in *Open with* until you ask:

- Double-click **`Register-FileTypes.cmd`** in the `Bookx` folder. It writes entries for **your user only** (no
  administrator, nothing machine-wide) and says so when it is done.
- Right-click an e-book (`.epub`, `.kepub`, `.mobi`, `.azw3`, `.fb2`, `.cbz` and the other formats Bookx reads), choose
  **Open with** and pick **Bookx**. It is also listed in *Settings, Apps, Default apps*, where you can make it the
  default for a type. Bookx never takes over a default by itself: Windows lets only you choose that.
- `bookx://` links open the library entry in Bookx. A link only ever opens a library entry: whatever else is written
  into it is ignored.
- **`Unregister-FileTypes.cmd`** removes all of it. Explorer may need a sign-out before the list updates.
- If you move the `Bookx` folder, the registered path is wrong: run *Unregister* (from the old place) and *Register*
  (from the new place) again.

Choosing *Open with, Bookx* on a book hands it to Bookx, which adds it to the library. **Only one Bookx runs at a time**: if
Bookx is already open, the book goes to the open window (it is added and the window comes to the front; Windows may only flash its
task bar button when another program has the focus). A second Bookx started on purpose on the same library would open
that library read-only, as on [every system](troubleshooting.md#the-library-opens-read-only).

## Where your data is

![Diagram: settings and data in AppData, books in Documents](assets/windows-data-light.png#only-light)
![Diagram: settings and data in AppData, books in Documents](assets/windows-data-dark.png#only-dark)

| What | Where |
|---|---|
| Library (your books and the catalogue) | `Documents\Bookx Library` (change it in main menu → *Preferences* → *Library*) |
| Settings | `%APPDATA%\adhadse\Bookx\config\config.json` |
| Dictionaries, plugins, patches, read-aloud voices | below `%APPDATA%\adhadse\Bookx\data\` (`dictionaries`, `plugins`, `patches`, `tts`) |
| Caches (covers, downloaded lists) | `%LOCALAPPDATA%\adhadse\Bookx\cache` |
| Log and crash notes | `%LOCALAPPDATA%\adhadse\Bookx\data\state` |
| Saved passwords | the Windows **Credential Manager** (not in a file), under the name `com.adhadse.Bookx`; see [Passwords](backup-and-restore.md#passwords) |

To open a folder, paste the path into the address bar of File Explorer (`%APPDATA%` and `%LOCALAPPDATA%` are filled in
by Windows). **Main menu → About Bookx → Troubleshooting** and *Copy Diagnostics* show where the library and the
settings file are, with your user name hidden. The program folder itself holds no data: you can delete and unzip it again
at any time.

Paths with spaces, accents, Chinese or Japanese letters, and library folders longer than 260 characters work. Titles or
authors that are Windows device names (`CON`, `NUL`, `AUX`) get an underscore in the file name Bookx makes for them.

## Read aloud, spell check and other extras

![Preferences on Windows 11 with the Dictionaries and Text to Speech pages in the list](assets/win-preferences-light.png#only-light)
![Preferences on Windows 11 with the Dictionaries and Text to Speech pages in the list](assets/win-preferences-dark.png#only-dark)

The folder has what Bookx needs to start. A few things are fetched or added later:

| Feature | Included in the folder | What you do |
|---|---|---|
| [Read aloud](read-aloud.md) (natural voices) | `espeak-ng` and the Visual C++ runtime files | Press *Read Aloud*: Bookx asks once to download the speech runtime (about 11 MB) and the Kokoro voice (about 130 MB), from the internet. Voices are kept in `%APPDATA%\adhadse\Bookx\data\tts`. No audio player program is needed: Bookx plays through the Windows sound system |
| Spell check in the [editor](editing.md#spelling) | **no dictionaries** | Put Hunspell dictionary files (`xx_YY.aff` and `xx_YY.dic`) into `Bookx\share\hunspell` (next to `bin`) or `%APPDATA%\hunspell`, then reopen the editor. Without one, the spell check says that no dictionary was found |
| [Dictionaries](reading.md#dictionaries-and-wikipedia) for look-up | none | Bookx offers to download the StarDict ones, or add your own |
| [Audiobooks](audiobooks.md) | the audio decoders are part of Bookx | nothing |

If read aloud says that the speech runtime **could not be loaded** or mentions the **Visual C++ Redistributable**, a file
of the `bin` folder is missing or blocked (for example the folder was unzipped without the DLLs, or an antivirus removed
one). Unzip the release again into a new folder; or install Microsoft's *Visual C++ Redistributable for Visual Studio
2015-2022 (x64)* from <https://aka.ms/vs/17/release/vc_redist.x64.exe> and start Bookx again.

Sound was tried only through a virtual sound card in the virtual machine, not on real speakers or headphones. It plays on the **default** playback device; there is no device picker, and a headset that you
connect while a book is read is used from the next start of reading.

## What is different on Windows

![Bookx on Windows 11: the reader with two columns of text](assets/win-reader-light.png#only-light)
![Bookx on Windows 11: the reader with two columns of text](assets/win-reader-dark.png#only-dark)

Everything else in this wiki applies. These are the differences and limits. The whole list across systems is on
[Platform support](platform-support.md).

- **Screen readers do not work yet.** The graphics toolkit in the Windows download (GTK 4 from MSYS2) was built without
  its UI Automation support, so Narrator and NVDA see an empty window and read only its title. Bookx itself is fully
  usable with the keyboard. There is no setting that turns screen reader support on.
- **Display scale of 125 %, 150 % and 175 %.** GTK 4 on Windows scales the interface in whole steps only: at 100 to
  199 % the icons, spacing and bars are drawn at 100 % while the **text** follows your setting, so the window can look
  small and the text large. At 200 % everything is scaled. If you want one proportional size, start Bookx with the
  environment variable `GDK_WIN32_DISABLE_HIDPI=1` (`$env:GDK_WIN32_DISABLE_HIDPI = "1"; .\bin\bookx.exe`): Windows then stretches the window (the size is right, the picture
  is a little softer). Nobody has judged this on a real laptop yet. The first window is never larger than 90 % of your screen.
- **Colours** follow the system's dark mode and high-contrast setting (or the choice in *Preferences → General*);
  nobody has judged the high-contrast colours on a real PC yet.
- **No device detection.** Bookx does not notice a plugged-in Kobo, Kindle or USB e-reader and has no phone (MTP)
  support: the detection of mounted devices is a Linux desktop feature. Only plain folders and drives you choose by
  path are offered. Sync over the network (WebDAV folders, KOReader progress sync) works as on Linux. See
  [Devices](devices-and-sharing.md).
- **No media keys or lock-screen controls** for audiobooks and read aloud (they use the Linux MPRIS service). The
  player's own buttons and shortcuts work.
- **No Deep Check** (it needs KOReader's Linux build and Unix process isolation); the app says it is unavailable.
- **No Flatpak sandbox**, no GNOME Online Accounts and no firewall hints: back up to a folder (your OneDrive, Dropbox or
  network drive folder works as a place) or WebDAV; if you start the library server for other devices, allow its port in
  Windows Firewall yourself (Bookx gives no firewall hint here).
- **Passwords** are kept in the Windows Credential Manager. Each saved item is limited to about 2.5 KB: enough for
  passwords, not for a very long token.
- **Input methods** (Japanese, Chinese) were not tried at all.

A problem on Windows? See [Troubleshooting](troubleshooting.md#problems-on-windows).

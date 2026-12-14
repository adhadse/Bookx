# Platform support

Bookx runs on **Linux**, **Windows** and **macOS**, with the same library, reader, editor, converter, backups, servers and
read aloud. A few things depend on what the operating system offers, and some have had less testing on Windows and macOS
than on Linux. This page lists what differs. How to install each one: [Linux](install.md), [Windows](install-windows.md),
[macOS](install-macos.md).

## What works where

![Diagram: what each system has, and what only Linux has](assets/platform-support-light.png#only-light)
![Diagram: what each system has, and what only Linux has](assets/platform-support-dark.png#only-dark)

Everything not in this table works the same on all three systems.

| | Linux | Windows | macOS |
|---|---|---|---|
| **Download** | Flatpak bundle, `.rpm`, `.deb`, tarball (x86_64) | portable `.zip` (64-bit Windows) | `.dmg` and `.zip` (Apple silicon, macOS 14 or newer) |
| **Installer, package manager** | packages and Flatpak | none: unzip and run | none: drag to *Applications* |
| **Signed by the OS vendor** | not needed | no, SmartScreen asks on the first start | no, Gatekeeper asks on the first start |
| **Shortcut key** | ++ctrl++ | ++ctrl++ | ++cmd++ |
| **Open with, double click** | registered by the package | `Register-FileTypes.cmd` (optional, per user) | registered by the app |
| **E-readers and USB drives noticed by themselves** | yes | no (choose a folder or drive) | no (choose a folder) |
| **Android phones (MTP) as a device** | yes | no | no |
| **Backup places found by themselves** (drives, network shares, cloud accounts) | yes | no (choose a folder) | no (choose a folder) |
| **Network shares and cloud accounts through the desktop** (GNOME) | yes | no | no |
| **Media keys and system media controls** | yes (MPRIS) | no | no |
| **Firewall hint for the servers** | yes | no | no |
| **Deep Check** | yes | no | no |
| **Sandbox and portals** | Flatpak | no | no |
| **Saved passwords** | Secret Service (GNOME Keyring, KWallet, KeePassXC) or the encrypted store | Credential Manager | login keychain |
| **Read aloud: sound output** | `pacat`, `pw-cat` or `aplay` | built in | built in |
| **Read aloud: `espeak-ng`** | install it (the Flatpak has it) | in the folder | in the app |
| **Spell check dictionaries** | the system's Hunspell packages | add them yourself | add them yourself |
| **Screen reader** | Orca (tested) | off by default | VoiceOver (not tried) |
| **Display scale** | fractional scales | whole steps (see below) | Retina |
| **Tested on** | Fedora, Ubuntu, Debian, Arch; GNOME sessions | Windows 11, in a virtual machine | macOS 26 (virtual machine) and 27 (a Mac) |

Why the Linux-only rows: mounted devices, MTP phones, network shares and cloud accounts are found through services of
Linux desktops (udisks, GVfs, GNOME Online Accounts); the media keys use MPRIS, a Linux desktop standard; the firewall hint reads
`firewall-cmd`; Deep Check runs KOReader's Linux build under Unix process isolation. None of these exists on Windows or macOS yet.

## Limits on Windows

![Bookx on Windows 11: the reader with two columns of text](assets/win-reader-light.png#only-light)
![Bookx on Windows 11: the reader with two columns of text](assets/win-reader-dark.png#only-dark)

- **Screen readers do not work yet.** The GTK 4 in the download has no UI Automation support, so Narrator and NVDA see an
  empty window. See [the details](install-windows.md#what-is-different-on-windows).
- **Display scale 125 to 175 %:** the text follows your setting, the icons and bars do not. `GDK_WIN32_DISABLE_HIDPI=1`
  gives a proportional (a little softer) window.
- **Windows 11 only was tried**, in a virtual machine: no real graphics card, touch screen, pen, printer, USB e-reader,
  Japanese or Chinese input method, speakers or SmartScreen of a real PC. Windows 10 should work and has not been tried.
- **Not signed.** SmartScreen asks once; an organisation that blocks unsigned programs blocks Bookx.
- **No installer** and no entry in *Apps & features*. Update by unzipping a new folder; see
  [Install on Windows](install-windows.md#install-update-and-remove).
- **Windows on Arm** has no build.

## Limits on macOS

![Bookx on macOS: the book editor with the file list, the code and the preview](assets/mac-editor-light.png#only-light)
![Bookx on macOS: the book editor with the file list, the code and the preview](assets/mac-editor-dark.png#only-dark)

- **Apple silicon only.** Macs with an Intel chip have no build yet.
- **Not notarized.** Gatekeeper asks on the first start of each new download; see
  [the first start](install-macos.md#the-first-start).
- **macOS 14 and 15 were not tried** (26 and 27 were). VoiceOver, pinch and swipe gestures, a USB e-reader, AirPods and
  other Bluetooth audio were not tried either.
- **A few Ctrl combinations** with the mouse (zoom with Ctrl and the wheel) still use Control, not Cmd.
- **The look** is Bookx's own (GTK, libadwaita), not the native Mac look: its own window frames and header bars.

## What has been tested

![Diagram: how Bookx was tested on Linux, Windows and macOS](assets/platform-tested-light.png#only-light)
![Diagram: how Bookx was tested on Linux, Windows and macOS](assets/platform-tested-dark.png#only-dark)

Before a release the Linux packages are installed and started in clean containers of each supported distribution, and the
interface is driven by automated tests on Linux (including a real GNOME Shell session). The Windows zip and the Mac app
are built from the same source by the project's GitHub workflows, started on a clean system, and every feature was
run by scripts on Windows 11 (in a virtual machine) and on macOS (in a virtual machine and on a Mac). The Windows and Mac
versions are newer and have had **less testing on real computers than the Linux one**; if something is wrong, please
[report it](troubleshooting.md#problems-on-windows) with *Main menu → Report a Problem*.

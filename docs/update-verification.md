# Self-update: what was tried on real systems

Internal note (not for the wiki). Design and limits: [update-notes.md](update-notes.md). Scripts: `build-aux/update-tests/`.
Test date 2026-12-18/19. "Real" means a real signed release, a real package manager or a real operating system, not a
mock. A mock server cannot sign, so the Sigstore check and the file swap are tested apart, and joined by the test builds.

## How it was tested

| What | How |
|---|---|
| The signature and the redirect | `crates/bookx-update/tests/live.rs` against GitHub (the 0.13.1 `SHA256SUMS` and its Sigstore bundle, through the real redirect to `objects.githubusercontent.com`); unit tests mutate a real bundle |
| `.rpm` and `.deb` | `linux-container.sh IMAGE rpm|deb BINARY`: a rootless podman container with systemd, a real system bus, polkit and PackageKit; the Fedora-43-built release binary of the release workflow at `/usr/bin/bookx`, pretending to be 0.0.1; it finds the real 0.13.1, verifies it, downloads the real package, asks, PackageKit installs it |
| Folder swap, Linux | `linux-container.sh fedora:45 swap-local DEBUG_BINARY`: a fake release server in the container serves the build itself as 99.0.0 (+ `MARKER-NEW`); the real helper replaces `/opt/Bookx` |
| Folder swap, Windows | `windows.ps1` in the Windows 11 VM with a release-profile build made with the `update-test` cargo feature (`package-native.yml`, `cargo_features`) |
| Folder swap, macOS | `macos.sh` on a real Mac (Apple silicon, macOS 27), inside `~/bookx-port-test`, no input on the real session, everything removed afterwards |

A release older than 0.14.0 is never used as the swap helper (the helper is the new program, started from the staging folder, so a
release without the code would start as a normal app); the real 0.13.1 is therefore only used for the package paths.

## Results

| System | Result |
|---|---|
| Fedora 45, `.rpm` (PackageKit, dnf) | passes: package `bookx-0.13.1-1` installed, program replaced, restart offered |
| Fedora 43, `.rpm` | passes (the first transaction takes minutes: PackageKit refreshes metadata; the banner says "Installing") |
| Debian testing, `.deb` (apt) | passes |
| Ubuntu 26.04, `.deb` | passes |
| Linux tarball folder (Fedora 45 container) | passes: marker of the new version in place, old folder removed, `apply.log` ok |
| macOS 27 arm64, real Mac | passes: folder swapped, `apply.log` ok, new instance running (see "found" below) |
| Windows 11 VM | see the end of this file |
| Flatpak | the download and the question are covered by the UI scenario; opening the bundle with the system installer (`gtk::FileLauncher` through the portal) was not tried inside a real Flatpak sandbox |

## What testing found (all fixed, each with a test)

1. **GitHub's REST API answers 403 to shared addresses** (the macOS CI runner on its first run). The updater no longer uses it: it asks
   `github.com/<repo>/releases/latest` (a redirect to the tag) and builds every file address from the tag. Users on an office, campus or VPN address
   would have failed the check.
2. **The swap helper is the new program**: a release without the helper code would start as a normal app (found by updating to the real
   0.13.1, which predates it). `update::SWAP_HELPER_SINCE` = 0.14.0; older releases show the release page.
3. **macOS: `open --env NAME` does not copy the value; it sets the variable empty.** The relaunched app had an empty `HOME` and library path
   and panicked at start (also left a crash report and three folders in the real `~/Library`, removed by hand). The relaunch now passes
   `NAME=VALUE` (`swap::forwarded_env_args`, unit tested) and was re-run on the Mac.
4. A rootless container cannot start the stock polkit unit (it fails at "step USER"): the test harness runs polkitd as a plain D-Bus service.
5. Windows unit test: a Unix-only symlink assertion (`stage` tests) failed on the Windows runner.

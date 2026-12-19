# Updating Bookx from within Bookx

Internal notes (not for the wiki; users read `wiki/docs/install.md#update`). Crate: `crates/bookx-update`; glue: `src/update.rs`,
`src/ui/update.rs`, `src/package_kit.rs`; scenarios: `build-aux/ui-tests-update.sh`; fake server: `build-aux/fake-update-server.py`.

## What it does

1. At start-up (8 s after the window opens, at most once in 24 h, switch in Preferences → General → Updates, on by default,
   stopped by Offline mode) it asks `https://github.com/adhadse/Bookx/releases/latest`, a plain web address that redirects to `.../releases/tag/vX.Y.Z`. The REST API is not used: it answers `403` to anybody on a shared address (an office, a campus, a VPN, a CI runner: the macOS runner of the first CI run), a 24-hour check would fail for those users. Only the tag is read; the file addresses are built from it.
2. A newer final release becomes the **Offer**: a banner above the library ("Bookx 0.14.0 is available" / **Update**, with a close
   button that skips that version). *Main menu → Check for Updates* asks again and says the result in a toast.
3. **Update** starts the job (kind `Update`, in the Jobs panel, cancellable): fetch `SHA256SUMS` and `SHA256SUMS.sigstore.json`,
   verify the bundle, download the one file for this install into `<cache>/updates/<version>/`, hash it on the way, keep it only if the
   hash is the signed one, unpack it (folder kinds) into `…/stage/`.
4. When ready it **asks** (adw::AlertDialog) and the banner offers the same step later (**Restart and Update**, **Install**,
   **Open Installer**). Nothing is closed or installed without the answer.

## How each install is updated (`bookx_update::kind`)

| Install | Detected by | Update |
|---|---|---|
| Unpacked tarball | `<root>/usr/bin/bookx` and `<root>/LICENSE`, root not `/` | `.tar.gz` → stage → helper swaps `<root>` |
| Windows zip | `<root>\bin\bookx.exe`, no `target` in the path | `.zip` → stage → helper swaps `<root>` |
| macOS app | `*.app/Contents/MacOS/…` | `.zip` (arm64 only) → stage → helper swaps the `.app` |
| `.deb` / `.rpm` | exe under `/usr/bin`, `/etc/os-release` family | PackageKit `InstallFiles` (the system asks for the password); *Restart* afterwards |
| Flatpak | `FLATPAK_ID` or `/.flatpak-info` | the verified `.flatpak` is opened with `gtk::FileLauncher` (GNOME Software installs it). No `flatpak-spawn`, no sandbox hole. Flathub will replace this once Bookx is there |
| Arch (AUR), source, `/usr/local`, Intel Mac | everything else | the banner opens the release page |

**The swap** (`bookx_update::swap`): the helper is the *new* program (`bookx --apply-update --pid … --root … --staged … --exe … --log …`,
handled at the top of `main()` before any GTK). It waits for the pid, moves the install folder to `<name>.bookx-old`, **copies** the staged
folder in (a rename would fail on Windows, the helper itself runs from the staged folder), checks the executable arrived, deletes the old
folder, starts the new program (`open -n` on macOS) and writes `<cache>/updates/apply.log`. A failed copy puts the old folder back and
starts it. The next start reads the log (toast "Bookx was updated to …" or the failure) and deletes leftovers. The helper is armed only
when the user agreed, and only for five minutes (a refused save prompt does not leave a trap).

After a package install `bookx --relaunch-after <pid>` waits for the old process and starts Bookx (a second instance started at once would
hand its work to the running one).

## Security (the §8 checklist of `docs/security.md`)

- **Untrusted bytes.** The tag in the redirect (only `vX.Y.Z` of a final release; every file address is built from it, so a hostile `Location` changes nothing else), the signed list and its bundle (256 KB each), the archive. Tests:
  `feed::tests`, `verify::tests` (mutations of a *real* bundle), `stage::tests` (zip slip, absolute, drive letters, backslash, links, hard
  links, bombs by count and size). No fuzz target yet (listed under P5 in `security.md`).
- **Trust.** `verify.rs` checks, offline: the Fulcio chain to a pinned root (`trust.rs`), the Rekor signed entry timestamp with a pinned log
  key (so the 10-minute certificate was valid when the signature was logged), that the log entry names this file, signature and
  certificate, the certificate identity `https://github.com/adhadse/Bookx/.github/workflows/release.yml@refs/tags/<this tag>` with issuer
  `https://token.actions.githubusercontent.com`, and the ECDSA P-256 signature over `SHA256SUMS`. Then the file's SHA-256 must be the listed
  one. The JSON feed is not part of the trust: a swapped release page cannot pass. A signature for tag A cannot vouch for tag B.
  **Limits:** a compromised release workflow or repository account still signs; the pinned anchors age (Sigstore rotation): the check then
  fails closed ("cannot verify") and the banner offers the release page; a Bookx release refreshes them with `build-aux/sigstore-trust.py`.
  Rekor v2 (Ed25519, checkpoints) bundles are not understood yet (also fails closed).
- **Network.** Only `github.com` and `*.githubusercontent.com` over HTTPS, port 443, no credentials in the URL; redirects
  followed by hand, every hop checked (`net::allowed`); sizes capped. Offline mode and the switch stop it. Privacy ledger and wiki updated.
- **Executes something.** The helper is our own just-verified binary, started with fixed arguments (no shell, no `PATH`). PackageKit is a
  D-Bus call; privilege is the system's (polkit), we have no setuid and no `sudo`. macOS uses absolute `/usr/bin/open`, `/bin/kill`.
- **Paths.** The staged folder and the install folder are checked (`is_plain_dir`, not equal, not nested, relative executable path without
  `..`). `can_replace` needs a writable parent; otherwise the update is refused with the reason (Program Files, a read-only /Applications).
- **Dev hooks in release builds** (cf. F11): `BOOKX_UPDATE_FEED` (accepts plain HTTP on 127.0.0.1 only and the files of that server),
  `BOOKX_UPDATE_CURRENT`, `BOOKX_UPDATE_KIND`/`ROOT`/`ARCH`, `BOOKX_UPDATE_AUTO`, `BOOKX_UPDATE_DELAY`. Whoever can set the environment can already run
  code as the user. **`BOOKX_UPDATE_NO_SIGNATURE` exists only in debug builds** (`cfg(debug_assertions)`); a release build has no way to skip
  the signature.
- **Regression tests that fail without the code.** The real-signature test fails if verification is weakened; the mutation tests fail if a
  field of the bundle stops being checked.

## Tests

- `cargo test -p bookx-update` (62 unit tests, the real v0.13.1 signature as a fixture) and `tests/live.rs` (real GitHub; `NET=0` skips).
- `build-aux/ui-tests.sh` scenarios `update_*` (the real app on Broadway against the fake server, signature check skipped).
- Real systems (`docs/update-verification.md`): each packaging format and platform updated from a branch build to the real signed 0.13.1.

## Not done / limits

- No delta updates; no background download without a click; no rollback after a *successful* swap (the old folder is deleted).
- A Windows install under `C:\Program Files` or a macOS app in a folder the user cannot write to cannot update itself (the reason is shown).
- Intel Mac has no download; Windows on ARM has none.
- The check cannot tell a user on a metered connection (the file is 40-90 MB); it only downloads after a click.

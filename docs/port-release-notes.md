# Windows and macOS in a release: decisions and open points

Status: living | Last reviewed: 2026-12-13 | Owner: @adhadse

Internal note, not for the wiki. The procedure (commands, secrets, dry run, verification) is in
[releasing.md](releasing.md#windows-and-macos-packages); this page keeps the reasons, what is untested and what the owner has to
provide. Background: [port-windows-macos.md](port-windows-macos.md), [port-macos-real.md](port-macos-real.md),
[port-windows-vm.md](port-windows-vm.md).

## 1. Decisions

| # | Decision | Why |
|---|---|---|
| R1 | Files: `bookx-<v>-windows-x64.zip`, `bookx-<v>-macos-arm64.dmg`, `bookx-<v>-macos-arm64.zip`. | One scheme with the Linux files (lower case, the version of the tag, the platform words the ecosystem uses: `x64` for Windows as winget and Microsoft write it, `arm64` for Apple). Both macOS files because a dmg is what people expect and a zip is what Homebrew casks, `ditto` and scripts like. `release-names.sh` is the single place that names them. |
| R2 | **No Windows installer in the first release** (no `.msi`, setup `.exe`, MSIX). | The portable folder is the thing that was run in a real Windows 11 VM with the 44-scenario suite; an installer would be a second artifact that nobody has tested (upgrade over an older version, uninstall, per-user vs all-users, file-type registration at install time, the Visual C++ DLLs). An unsigned installer adds a *second* SmartScreen warning and an unsigned MSIX cannot be installed at all. Free tooling exists and the door stays open: **Inno Setup** (`choco install innosetup`, `iscc`) or **WiX 5** (`dotnet tool install wix`) both run on `windows-latest` and are reproducible enough in CI. Do it after the first real-PC round (port-windows-vm.md checklist), together with winget/Scoop manifests, which want either the zip or an installer. `Register-FileTypes.cmd` covers "Open with" in the meantime. |
| R3 | Build with the existing bundle scripts, through one **reusable workflow** `package-desktop.yml`. | `ports.yml` (pull requests, manual) and `release.yml` build the same thing, so a break shows on the pull request, not on release day. `ports.yml` keeps its port-only extras (audit, unit tests) behind the input `with_tests`. |
| R4 | **The smoke test is part of the job and blocking**, and runs on the package, not on the build folder: the Windows zip is unzipped into a new folder; the macOS dmg is mounted and the app copied out. | What users get is what is tested. A package that does not open a book and render a page is not released. (In the old `ports.yml` the smoke test was `continue-on-error`; it had passed on every recent run.) |
| R5 | A content check (`build-aux/desktop-package-check.sh`) looks inside each zip. | It enforces the release rules that a smoke test cannot see: no KOReader engine or luajit, no debug symbols, no build-machine signatures, no absolute or `..` or backslash names, and the files the app cannot start without. Plain tests in `build-aux/tests/test_desktop_package_check.py`. |
| R6 | **All or nothing.** `assemble` needs `tarball`, `distros`, `flatpak` and `desktop` to have *succeeded*; `publish` needs `assemble`. A red Windows or macOS job blocks the Linux files too. | While the desktop builds are first-class files of a release (the install page lists them), a release page with a missing download is worse than a delayed release. Emergency exit: the manual input `linux_only` skips the desktop jobs, names only the Linux files and says on the page that there is no Windows and no macOS download. It cannot be set by a tag push. Revisit when the desktop builds have run through several releases. |
| R7 | **Dry run** (`dry_run` input) is the same workflow up to `assemble`; `publish` carries `if: ${{ !inputs.dry_run && startsWith(github.ref, 'refs/tags/v') }}`, and is the only job with write, `id-token` and `attestations` permissions. | A dry run can build, test, rename and checksum everything without any way to publish, sign against Rekor or attest. Checked by `build-aux/tests/test_release_workflows.py` and `release-check.sh`. Signing steps in the desktop jobs need `sign: true`, which `release.yml` passes only for a real tag. |
| R8 | **Windows signing**: Authenticode, optional, off. Two guarded methods: a `.pfx` in secrets (`signtool`), or Azure Trusted Signing. Only `bookx.exe` and `bookx-cli.exe` are signed (our files, not the MSYS2 DLLs), then the zip is made again. | No certificate exists. When the owner adds secrets the step activates without a workflow change. The status must be `Valid` or the job fails (no half-signed zip). |
| R9 | **macOS signing**: ad hoc now; Developer ID plus notarization of the app, then of the dmg, with stapling, guarded by the five `APPLE_*` secrets (the names `package-native.yml` already uses). The hardened runtime needs the `disable-library-validation` entitlement (`build-aux/macos-entitlements.plist`), because read aloud loads the ONNX Runtime that Bookx downloads at run time (signed by Microsoft). | The app is notarized *before* the zip is made, so the zip carries a ticket that works offline; the dmg is notarized too. |
| R10 | Cosign bundles, build provenance and `SHA256SUMS` cover **every** file, signed by Microsoft/Apple or not. | The two kinds of signature answer different questions (where was it built / does the OS know the publisher). The Sigstore identity stays `release.yml@refs/tags/v…` because `publish` is in `release.yml`. |
| R11 | Intel macOS stays out of the release (the matrix entry exists only in the `intel` input of `ports.yml`; `release-names.sh` refuses an `x86_64` macOS file). | Its Homebrew step often exceeds the time limit (port-windows-macos.md, "macOS Intel: deferred"). |
| R12 | The release page starts with text from `build-aux/release-body.sh`, which follows what the build really did (`windows_signed`, `macos_notarized` outputs). | An unsigned build must tell users what to expect before they download; a signed build must not keep telling them to click through warnings. |
| R13 | `ports.yml` and `package-desktop.yml` pin every action by commit SHA (`msys2/setup-msys2` and `upload-artifact` were on floating tags before). | Release artefacts are built by these files now. `release-check.sh` and a test fail on an unpinned action. |

## 2. Release page boilerplate (unsigned build)

Generated by `build-aux/release-body.sh`; kept here so it can be edited in one place and in plain words:

> **Windows** (`bookx-<version>-windows-x64.zip`): unzip it anywhere you can write and run `bin\bookx.exe`. Nothing is installed.
> **This build is not signed with a Windows code-signing certificate.** The first time you start it, Windows SmartScreen may say
> "Windows protected your PC". Choose **More info**, then **Run anyway**. You can also tick **Unblock** in the zip's Properties before unzipping.
>
> **macOS, Apple silicon** (`bookx-<version>-macos-arm64.dmg` and `.zip`): drag Bookx to Applications. **This build is not notarized by Apple.**
> macOS will say "Bookx" Not Opened. Open **System Settings, Privacy & Security**, scroll to **Security**, choose **Open Anyway** and confirm with your password;
> or run `xattr -dr com.apple.quarantine /Applications/Bookx.app` once.

## 3. What the owner has to provide for signing

| Wanted | What to get | Secrets to add (Settings, Secrets and variables, Actions) | Cost and notes |
|---|---|---|---|
| macOS: no Gatekeeper dialog | Apple Developer Program membership; a **Developer ID Application** certificate exported as `.p12`; an app-specific password for the Apple ID | `APPLE_CERT_P12_BASE64` (`base64 -i cert.p12`), `APPLE_CERT_PASSWORD`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` | US$99 per year. Notarization needs no extra cost. |
| Windows: a publisher name and SmartScreen reputation | Either **Azure Trusted Signing** (an Azure subscription, an identity-validated signing account and certificate profile; a service principal with the *Trusted Signing Certificate Profile Signer* role), or a code-signing certificate from a CA (OV needs time to build reputation; EV removes the SmartScreen warning at once but is a hardware token and does not fit a hosted runner, so an HSM-backed cloud service is the practical route) | Azure: `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE`. PFX: `WINDOWS_CERT_PFX_BASE64`, `WINDOWS_CERT_PASSWORD` | Trusted Signing is a monthly fee of a few US dollars but has eligibility rules for individuals and regions at the time of writing: check before relying on it. A fresh certificate does not remove SmartScreen at once; reputation builds with downloads. |

Advice: put the secrets in a GitHub **environment** with required reviewers and a restriction to `v*` tags, and add `environment:` to the `desktop` call when you do
(the signing steps then cannot run without your approval). Rotating a secret needs no code change.

## 4. What the dry run proves, and what only a real tag proves

Proved by a dry run on GitHub (the whole build, as the tag would run it): the reusable workflow calls from both callers; the Windows and macOS builds; the
content checks and the smoke tests on the unpacked packages; the dmg builds on a CI runner (`create-dmg --skip-jenkins`); the artifact hand-over;
`release-names.sh` on the real set of files (and its refusal of unexpected files); `SHA256SUMS`; the release page text; that `publish` is skipped.

Only a real tag proves: `cosign sign-blob` / `verify-blob` and the attestation over the desktop files (they run the same loop as for Linux, `*` in `dist`, but
never ran on a `.dmg`/`.zip`); that GitHub accepts the asset names; the identity regexp against a desktop file; the `wiki` job after a release that has these files;
and **every signing step** (no certificate exists). Both signing paths and the notarization are written and unit-checked for their guards only.

## 5. Untested or open

* Authenticode steps (PFX and Azure): never run. `signtool` is looked up under `Windows Kits\10\bin\*\x64` on the runner; if the runner image moves it, the step says so and fails.
* Notarization: never run; the hardened-runtime entitlement is a best guess from the audio notes (library validation), to be confirmed with the first signed build
  (start it, play read aloud with a downloaded ONNX Runtime).
* The zip is made with PowerShell `Compress-Archive` on the runner (falling back to `zip`); the content check refuses backslash entry names so a
  zip that other tools could not unpack fails early.
* Intel macOS, Windows on Arm, an installer, winget/Scoop/Homebrew cask manifests, auto-update: deferred.
* The page text claims "macOS 14 or newer (tested on macOS 26)": the plist sets 14 as the minimum and it was not run on 14 or 15 by hand.
* Everything in [port-windows-macos.md](port-windows-macos.md) section 5 (fonts, HiDPI, IME, accessibility on a real PC and Mac) still applies; the release
  page text says that the desktop versions have had less testing.

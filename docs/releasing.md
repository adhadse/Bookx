# Releasing Bookx

For maintainers. This is the exact procedure for a release: which version string, which tag, which GitHub Action runs
in which order, what ends up on the release page and how to check it. Users read `wiki/docs/install.md` instead.

Status: living | Last reviewed: 2026-12-13 | Owner: @adhadse

## Contents

- [What a release contains](#what-a-release-contains)
- [Tags and versions](#tags-and-versions)
- [Workflows, and what runs when](#workflows-and-what-runs-when)
- [Windows and macOS packages](#windows-and-macos-packages)
- [Procedure](#procedure)
- [After the release](#after-the-release)
- [Run the pieces locally](#run-the-pieces-locally)
- [If something goes wrong](#if-something-goes-wrong)

Policy first: **GitHub Releases is the only official channel.** Flathub, Homebrew, winget, Scoop and MSYS2 come later
(`docs/release-plan.md`, `docs/flathub-submission.md`). The Windows and macOS (Apple silicon) packages are part of a release
since the work in [Windows and macOS packages](#windows-and-macos-packages); Intel macOS is deferred.

## What a release contains

| File | Built by | Notes |
|---|---|---|
| `bookx-<version>-linux-x86_64.tar.gz` | `release.yml` job `tarball` (`build-aux/tarball.sh`) | deterministic packing; unpacks to a folder of the same name |
| `bookx_<version>_amd64.deb` | `tarball` (`cargo deb`) | Debian, Ubuntu. Inside, the package version is the Cargo version (a plain `0.12.0`; an old `0.11.0-beta.1` became `0.11.0~beta.1`: cargo-deb rewrites `-` so the final release sorts higher). `0.12.0` sorts above `0.11.0~beta.1` (proved in `build-aux/tests/test_release_version.py`) |
| `bookx-<version>.x86_64.rpm` | `tarball` (`cargo generate-rpm`) | Fedora, openSUSE. The release job passes the version through `build-aux/release-version.sh package-version` to cargo-generate-rpm (a hyphen is invalid in an RPM version, so an old `0.11.0-beta.1` becomes `0.11.0~beta.1`; a plain `0.12.0` is unchanged): check with `rpm -qip` |
| `bookx-<version>-x86_64.flatpak` | `flatpak` (reusable `_flatpak.yml`) | single-file bundle, GNOME 51 runtime from Flathub |
| `bookx-<version>-windows-x64.zip` | `release.yml` job `desktop` (reusable `package-desktop.yml`, `build-aux/windows-bundle.sh`) | portable folder with the GTK DLLs, no installer; Authenticode signed only when the owner added a certificate |
| `bookx-<version>-macos-arm64.dmg` and `.zip` | `desktop` (`build-aux/macos-bundle.sh`) | `Bookx.app` for Apple silicon; ad-hoc signed, or Developer ID signed and notarized when the owner added the Apple secrets |
| `SHA256SUMS` | job `assemble` | covers every file above |
| `<file>.sigstore.json` | job `publish` | cosign keyless signature per file |
| build provenance attestation | job `publish` | verify with `gh attestation verify` |

### Supported distributions (and how it is proved)

The packages are built on **Fedora 43** (glibc 2.42, GTK 4.20, libadwaita 1.8, the minimum Bookx needs): a binary runs on
its build machine's glibc or newer, never older, so the build image is the floor. Never build the release on
`fedora:latest`: the first release did, needed glibc 2.44 and OpenSSL 4 and ran on Fedora 45 only. The `.rpm` has
`auto-req = "no"` (otherwise it requires the exact sonames of the build machine) and the `.deb` requires `libc6 (>= 2.42)`.
The `distros` job of `release.yml` runs `build-aux/distro-matrix.sh dist`: it installs the package of each supported
image (Fedora 43/44/45, Ubuntu 25.10/26.04, Debian testing, Arch) in a container, runs `bookx-cli --version` and starts
`bookx` on Broadway until it logs `library opened`. `publish` needs it, so a package that does not run blocks the release.
Run it yourself: `build-aux/distro-matrix.sh DIR` (podman or docker; `ONLY="fedora:43"` for one image).
Not supported by the native packages (GTK too old): Debian 12/13, Ubuntu 24.04, Fedora 42: they use the Flatpak. When a
new distribution release comes out, add it to the list in the script and to the install page.

### Naming scheme

Each file is named the way its ecosystem names its own (ripgrep, bat and KOReader do the same), always with the version
exactly as in the tag without the `v` (`0.12.0`):

| Kind | Name |
|---|---|
| tarball | `bookx-<version>-linux-<arch>.tar.gz` |
| Debian/Ubuntu | `bookx_<version>_<amd64\|arm64>.deb` |
| Fedora/openSUSE | `bookx-<version>.<x86_64\|aarch64>.rpm` |
| Flatpak bundle | `bookx-<version>-<arch>.flatpak` |
| Windows | `bookx-<version>-windows-x64.zip` |
| macOS, Apple silicon | `bookx-<version>-macos-arm64.dmg`, `bookx-<version>-macos-arm64.zip` |

The tools write their own names (`bookx_0.12.0-1_amd64.deb`, or `bookx_0.11.0~beta.1-1_amd64.deb` for an old tag); `build-aux/release-names.sh` renames them in the
`publish` job before checksums and signatures are made, fails if a kind is missing or doubled, and has a test
(`build-aux/tests/test_release_names.py`). **No `~` in a file name:** GitHub rewrites it to `.` on upload, so the name in
`SHA256SUMS` would not match the download. The packages of an old suffixed tag still carry `0.11.0~beta.1` (so the final 0.11.0 sorts
higher); a plain version has no `~`. The desktop kinds are `bookx-<version>-windows-x64.zip`, `bookx-<version>-macos-arm64.dmg` and
`bookx-<version>-macos-arm64.zip` (the Windows arch is `x64` as Microsoft and winget write it, the Mac one `arm64` as Apple does). `release-names.sh`
also refuses a release directory that holds any other file (and an Intel macOS file), so nothing unexpected is attached.

**There is no AppImage.** Nothing in the repository builds one and we do not promise one: the Flatpak bundle is the
portable, sandboxed single file. An AppImage would be a new packaging task (GTK 4 + libadwaita bundling, GSettings
schemas, pixbuf loaders), tracked in `docs/enhancements.md` if wanted. Do not mention AppImage in release notes.

## Tags and versions

- **Tags are `vX.Y.Z`. No beta suffix since 0.12.0** (owner decision 2026-12-05): releases and versions carry no
  `-beta.N`, and Bookx is not labelled beta anywhere (README, wiki, About, Report a Problem, release notes). The numbers
  stay 0.x because that is the honest maturity. One tag per release, **annotated**, named `v` + the version in
  `Cargo.toml`: `v0.12.0`, `v0.12.1`, `v1.0.0`.
- Tags of the past (`v0.11.0-beta.1`, `-rc.1`, `-alpha.1`) stay valid for the tooling and its tests (`build-aux/release-version.sh`,
  `release-check.sh`), so history can be rebuilt; do not create new ones.
- Every tag is published as a normal release and marked **Latest** (owner decision 2026-11-23): a GitHub pre-release
  does not appear in the repository's Releases box.
- Packages: a plain `0.12.0` sorts above every earlier `0.11.0~beta.1` for dpkg and rpm, and above the AUR's
  `0.11.0beta.1` (`pkgver` drops hyphens only when there are any).
- The tag must match the version in `Cargo.toml` exactly. `build-aux/release-check.sh vX.Y.Z` enforces it, and the
  workflow runs it, so a wrong tag fails before anything is built.
- Never move or delete a pushed tag that has a published release. Fix forward with the next number
  (`v0.12.1`). Signatures and attestations name the tag, so a moved tag breaks verification for everybody.
- The version appears in: every `crates/*/Cargo.toml` and the workspace `Cargo.toml`, `Cargo.lock`,
  `data/com.adhadse.Bookx.metainfo.xml` (`<release version="...">` with notes: the About dialog reads them),
  `CHANGELOG.md`, `build-aux/cargo-sources.json` (regenerated from `Cargo.lock`) and `_pkgver` in
  `packaging/aur/*/PKGBUILD` (checksums and `.SRCINFO` after the release: `packaging/aur/README.md`). `release-check.sh`
  fails if they disagree.

## Workflows, and what runs when

| Workflow | Trigger | What it does | Publishes? |
|---|---|---|---|
| `ci.yml` | pull requests (a push to `main` only warms the caches), manual, and every night through `nightly.yml` | quick checks, Rust (fmt, clippy, i18n, tests, coverage gate), UI shards, wiki build and check (never a deploy), Flatpak (only when packaging changed), final `required` check | no |
| `_flatpak.yml` | called by `ci.yml`, `release.yml`, `nightly.yml` | builds the bundle once (`Bookx-<version>.flatpak`, renamed by `publish`), smoke-tests it | no |
| `wiki-deploy.yml` | called by `release.yml` after `publish`, or manual (`ref`) | builds the wiki of one ref and publishes it to GitHub Pages (https://bookx.adhadse.com) | **the live docs** |
| `nightly.yml` | schedule, manual | UI coverage tier, cold-cache Flatpak build | no |
| `release.yml` | **push of a `v*` tag**, or manual (`skip_gates`, `gates_only`, `dry_run`, `linux_only`) | the release (below) | **yes**, only the `publish` job, only for a tag and never in a dry run |
| `package-desktop.yml` | called by `release.yml` and `ports.yml` | the one definition of how the Windows zip and the macOS app, zip and dmg are built, signed (guarded by secrets), checked and smoke-tested | no (artifacts) |
| `ports.yml` | pull requests that touch the ports, manual | calls `package-desktop.yml` unsigned and adds the port audit and tests; not part of `required` | no (artifacts, 7 days) |
| `package-native.yml` | manual only | the older scaffold for a hand-run macOS `.app/.dmg` or Windows zip; not part of a release | no (artifact only) |
| `flathub-update.yml` | deferred | opens the Flathub update PR after Flathub exists | no |

You never start the build jobs by hand: **pushing the tag is the one action that starts a release.**

### Order inside `release.yml`

```
tag v0.12.0 pushed
   │
   ├── gates      the tagged commit passed CI: its `required` check, a green Nightly on it, or the merged pull request
   │              with a green `required` and an identical tree (build-aux/release-gate.py), else stop
   │      │
   │      ├── tarball   release-check.sh <tag> → cargo build --release → tarball.sh → .deb → .rpm
   │      │      └── distros   the packages installed and started on every supported distribution
   │      ├── version   derives "0.12.0" from the tag (release-version.sh for-run)
   │      │      └── flatpak   _flatpak.yml → bookx-0.12.0-x86_64.flatpak
   │      └── desktop   package-desktop.yml: Windows zip (windows-latest) and macOS dmg + zip (macos-15), signed when the
   │                    secrets exist, content checked, smoke-tested on the package as a user unpacks it
   │
   ├── assemble   (after ALL of the above) release names, SHA256SUMS, `sha256sum -c`, the release page text.
   │              Nothing public: a dry run ends here
   │
   └── publish    (after assemble; never in a dry run, only for a tag) attestation → cosign sign + verify
          │       → GitHub release, the page text, generated notes, marked Latest
          └── wiki      (after publish, tags only) wiki-deploy.yml builds the TAGGED commit and publishes it
```

The docs go live after the release assets are out. A Pages failure turns
`wiki` red but changes nothing about the release. `gates` is why a tag on a red commit does nothing. Emergency only: run the workflow manually with `skip_gates`.

**All or nothing.** `assemble` runs only when `tarball`, `distros`, `flatpak` and `desktop` all succeeded, and `publish` needs `assemble`.
If the Windows or the macOS job fails, **nothing** is published, the Linux files included, exactly as when a Linux job fails. That is
deliberate while the desktop builds are first-class files of a release (a release page whose Windows download is missing is worse than a
later release). The one way around it is the manual input `linux_only` (below).

## Windows and macOS packages

The design decisions and their reasons are in `docs/port-release-notes.md`; this is the procedure view.

### What is built, and how

`release.yml` calls the reusable `.github/workflows/package-desktop.yml` (job `desktop`); `ports.yml` calls the same file for pull
requests and manual runs, so a release attaches what the ports run already built and tested. Inside it:

| | Windows x64 | macOS arm64 |
|---|---|---|
| Runner and toolchain | `windows-latest`, MSYS2 UCRT64, Rust GNU target | `macos-15`, Homebrew GTK 4 |
| Bundle | `build-aux/windows-bundle.sh` (folder `Bookx/` with `bin`, `share`, `lib`), `build-aux/windows-zip.sh` | `build-aux/macos-bundle.sh` (`Bookx.app`, then zip with `ditto`, then dmg with `create-dmg`) |
| Files | `Bookx-<ver>-windows-x64.zip` | `Bookx-<ver>-macos-arm64.zip`, `Bookx-<ver>-macos-arm64.dmg` |
| Content check | `build-aux/desktop-package-check.sh windows ZIP`: required files present, relative portable names, no KOReader engine, no `.pdb` | same with `macos ZIP`, and `codesign --verify --deep --strict` of the unpacked app |
| Smoke test | `build-aux/ports-smoke.sh` on the **unzipped** zip (CLI, library, audio check, file types, GUI opens a book and renders a page) | the same on the app **copied out of the mounted dmg** |

A failed content check or smoke test fails the job. So does a failing test: before the build, `desktop` runs the unit tests
of the GTK-free crates, their integration tests and doctests and the app's unit tests on each platform
(`build-aux/ports-steps.sh test|extra`), and a test that is not in `build-aux/ports-known-failures.txt` turns the job red, so
`assemble` never runs (details and the rules for that list in `docs/port-tests.md`). It adds roughly 20 to 40 minutes to the
desktop job. The release job renames the files (`release-names.sh`, `RELEASE_KINDS="linux windows macos"`),
adds them to `SHA256SUMS`, and `publish` signs and attests them with everything else: **every file gets a cosign keyless bundle, a build
provenance attestation and a `SHA256SUMS` line, signed or not by Microsoft or Apple.** Those are two different things: the Sigstore signature says where
the file was built; the Authenticode or Developer ID signature is what Windows and macOS themselves look at.

No installer yet (no `.msi`, `.exe` setup or `.pkg`): see `docs/port-release-notes.md` for why and when it changes.

### Signing: off until the owner adds secrets

Nothing is required for a release: without secrets Windows is unsigned and macOS is signed **ad hoc**. Every signing step runs only when
the caller passes `sign: true` (`release.yml` does that for a real tag push only, never for a dry run or a manual run) **and** its secret
set is complete; the step then gets just the secrets it needs. Add them under Settings, Secrets and variables, Actions (use a GitHub
*environment* with required reviewers for them if you want a second pair of eyes before a release can use them):

| Platform | Secrets (all must exist for that method) | What happens |
|---|---|---|
| Windows, certificate file | `WINDOWS_CERT_PFX_BASE64` (the `.pfx` in base64), `WINDOWS_CERT_PASSWORD` | `signtool sign /fd SHA256 /tr http://timestamp.digicert.com` on `bookx.exe` and `bookx-cli.exe`, then the zip is made again from the signed folder; the status must be `Valid` or the job fails |
| Windows, Azure Trusted Signing | `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_SIGNING_ENDPOINT`, `AZURE_SIGNING_ACCOUNT`, `AZURE_SIGNING_PROFILE` | `azure/trusted-signing-action` signs the same two files (used only when no PFX is set) |
| macOS | `APPLE_CERT_P12_BASE64` (Developer ID Application certificate), `APPLE_CERT_PASSWORD`, `APPLE_ID`, `APPLE_TEAM_ID`, `APPLE_APP_PASSWORD` (an app-specific password) | the certificate goes into a temporary keychain, `macos-bundle.sh` signs inside-out with `codesign --options runtime --timestamp` and the entitlements in `build-aux/macos-entitlements.plist`, notarizes the app with `notarytool`, staples it, makes the zip from the stapled app, then signs, notarizes and staples the dmg; `spctl --assess` and `stapler validate` must pass; the keychain is deleted at the end |

The job summary and the release page text say which state the build was in (`release-body.sh` reads the outputs `windows_signed` and
`macos_notarized`), so the page never claims a signature that is not there. These signing steps have **never run with a real certificate**; the first
signed release is their first real test, so do it with a tag you can afford to supersede with the next number.

### What an unsigned build means for users (and the page text)

The release page starts with text generated by `build-aux/release-body.sh` (GitHub's generated notes follow it, and when you replace those in
procedure step 10, keep this section). For an unsigned build it reads, in short:

> **Windows.** Unzip the folder anywhere you can write and run `bin\bookx.exe`. This build is not signed with a Windows code-signing certificate, so
> Windows SmartScreen may say "Windows protected your PC": choose **More info**, then **Run anyway** (or tick **Unblock** in the zip's Properties before unzipping).
>
> **macOS (Apple silicon).** Drag Bookx to Applications. This build is not notarized by Apple, so macOS says "Bookx" Not Opened: open **System Settings,
> Privacy & Security**, scroll to **Security**, choose **Open Anyway**, confirm with your password; or run `xattr -dr com.apple.quarantine /Applications/Bookx.app` once.
> (How this looks on macOS 26 is in `docs/port-macos-real.md`, section 5.)

The same steps are on the install page of the wiki (`wiki/docs/install.md`, deployed with the release). When a certificate is added the text for that
system turns into one sentence that it is signed.

### Dry run, and the emergency switch

* **Dry run:** Actions, Release, Run workflow, tick `dry_run` (and `skip_gates` when the branch has no green CI yet), or
  `gh workflow run release.yml --ref BRANCH -f dry_run=true -f skip_gates=true`. It builds the Linux packages and the Flatpak, builds, checks and
  smoke-tests the Windows and macOS packages (unsigned, no secret is read), names and checksums everything, writes the release page text and uploads the
  result as the artifact `release-files`. It stops there: the `publish` job carries `if: ${{ !inputs.dry_run && startsWith(github.ref, 'refs/tags/v') }}` and is
  the only job with `contents: write`, `id-token: write` and `attestations: write`, so a dry run neither signs against the Rekor log, nor attests, nor
  creates a release, nor runs the `wiki` job. A run on a branch cannot publish either way. `build-aux/tests/test_release_workflows.py` checks this structure.
* **`linux_only` (emergency only):** skips the Windows and macOS jobs and publishes the Linux files, with a release page that says there is no Windows and no macOS
  download. Use it only for a security fix that must go out while a desktop build is broken; start it from Actions, Release, Run workflow **on the tag**, with
  `linux_only` ticked. A normal tag push can never use it (inputs exist only for manual runs).

### Run the desktop packages by hand

```bash
# Windows, in an MSYS2 UCRT64 shell
cargo build --release --locked -p bookx -p bookx-cli && build-aux/windows-bundle.sh && build-aux/desktop-package-check.sh windows dist/Bookx-*-windows-x64.zip
# macOS, Homebrew GTK 4
cargo build --release --locked -p bookx -p bookx-cli && build-aux/macos-bundle.sh && build-aux/desktop-package-check.sh macos dist/Bookx-*-macos-*.zip
```

## Procedure

Do the steps in this order. Everything before step 7 is reversible; the tag is not.

1. **Start from a green `main`.** Pushes to `main` do not run the full CI (the pull request did, on an up-to-date branch).
   The commit you tag is the squash merge of a pull request whose `required` check is green, and the last Nightly run
   (Actions, Nightly) is green. `release.yml` `gates` checks the first for you (below); if a Nightly is red, fix that first.
   Dry run of the gate only: Actions, Release, Run workflow, `gates_only`. Dry run of the whole build: `dry_run` (see above); do one
   after any change to the release or desktop workflows and before the first tag that carries them.
2. **Bump the version** everywhere listed above. Regenerate the Flatpak crate list and the lock file:
   `cargo update -w` (workspace only), then `python3 build-aux/flatpak-cargo-sources.py`.
3. **Write the notes:** a `<release version="X" date="YYYY-MM-DD">` block in the metainfo (user-visible changes in
   plain words; `type="stable"` on the release) and a `CHANGELOG.md` entry.
4. **Screenshots:** retake them first if the UI changed (`build-aux/wiki-screenshots.sh`). Do **not** run
   `build-aux/pin-screenshots.sh` before the tag exists: the Flatpak job validates the metainfo screenshot URLs and
   they 404 until the tag is pushed, so CI goes red (found on the first release). Pin only for a Flathub submission, as a
   follow-up commit after the tag.
5. **Run the local gate:** `build-aux/release-check.sh v0.12.0` (or `make release-check`), then the usual
   `cargo fmt`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`,
   `build-aux/lint-checks.sh`, `build-aux/ui-tests.sh`, `build-aux/wiki.sh` (AGENTS.md §4).
6. **Commit and push to `main` through a PR** (or direct push while there is no branch protection). Wait for CI to be
   green on the final commit. This is the commit that gets tagged.
7. **Tag and push** (the only irreversible step; ask the owner first):
   ```bash
   git switch main && git pull --ff-only
   git tag -a v0.12.0 -m "Bookx 0.12.0"
   git push origin v0.12.0
   ```
8. **Watch `release.yml`** (Actions → Release): `gates` → `tarball`, `flatpak` and `desktop` → `assemble` → `publish`. Expect roughly
   30 to 60 minutes cold for Linux and up to twice that for the desktop builds when their caches are cold. If `desktop` is red, nothing is
   published; read its job summary first (the smoke test and content check say what is missing). If a job fails, fix forward: do not move the tag; make a new commit and tag
   (`v0.12.1`). A release that failed before `publish` created nothing public, so you may delete that tag and push it
   again only if no release page exists for it.
9. **Verify the artifacts** from the release page, on a machine that is not the build machine. Linux:
   ```bash
   sha256sum -c SHA256SUMS
   gh attestation verify bookx-0.12.0-x86_64.flatpak --repo adhadse/Bookx
   cosign verify-blob --bundle bookx-0.12.0-x86_64.flatpak.sigstore.json \
     --certificate-identity-regexp '^https://github\.com/adhadse/Bookx/\.github/workflows/release\.yml@refs/tags/v' \
     --certificate-oidc-issuer https://token.actions.githubusercontent.com bookx-0.12.0-x86_64.flatpak
   flatpak install --user ./bookx-0.12.0-x86_64.flatpak      # starts, About shows the version
   sudo apt install ./bookx_*_amd64.deb                      # or: sudo dnf install ./bookx-*.x86_64.rpm
   ```
   Windows (PowerShell; the same `gh` and `cosign` commands work with the zip's name):
   ```powershell
   (Get-FileHash .\bookx-0.12.0-windows-x64.zip -Algorithm SHA256).Hash.ToLower()    # equals the line in SHA256SUMS
   Select-String 'windows-x64.zip' SHA256SUMS
   gh attestation verify .\bookx-0.12.0-windows-x64.zip --repo adhadse/Bookx
   cosign verify-blob --bundle bookx-0.12.0-windows-x64.zip.sigstore.json `
     --certificate-identity-regexp '^https://github\.com/adhadse/Bookx/\.github/workflows/release\.yml@refs/tags/v' `
     --certificate-oidc-issuer https://token.actions.githubusercontent.com bookx-0.12.0-windows-x64.zip
   Get-AuthenticodeSignature .\Bookx\bin\bookx.exe          # after unzipping: Valid when a certificate was configured, NotSigned otherwise
   ```
   macOS:
   ```bash
   shasum -a 256 -c SHA256SUMS --ignore-missing
   gh attestation verify bookx-0.12.0-macos-arm64.dmg --repo adhadse/Bookx
   cosign verify-blob --bundle bookx-0.12.0-macos-arm64.dmg.sigstore.json \
     --certificate-identity-regexp '^https://github\.com/adhadse/Bookx/\.github/workflows/release\.yml@refs/tags/v' \
     --certificate-oidc-issuer https://token.actions.githubusercontent.com bookx-0.12.0-macos-arm64.dmg
   codesign --verify --deep --strict --verbose=2 /Applications/Bookx.app
   spctl --assess --type execute -vv /Applications/Bookx.app   # "accepted" once notarized; "rejected" for an ad-hoc build is expected
   ```
   Then open each desktop package on a real machine (the Open Anyway and SmartScreen routes of the page text, see
   `docs/port-release-notes.md` for what has and has not been tried).
10. **Edit the release page:** replace the generated notes with the plain-words notes, add the "Report a Problem" steps and
    the plain advice to keep a backup of anything you care about (no "beta software" sentence), keep it marked **Latest** (not pre-release).
11. **Announce** only after step 9 passed.

## After the release

- **The wiki is already live** (the `wiki` job built it from the tag). Pushes to `main` never deploy it: the site only
  describes what a download contains. Documentation fixes between releases reach the site by a manual **Wiki deploy** run
  (Actions, Wiki deploy, Run workflow): leave `ref` empty to publish the latest stable release tag (use it only when the tagged
  content is right and only the deploy was missed), or type a tag. A docs hotfix needs a new tag; publishing `main` by hand
  (`ref` = `main`) puts unreleased features on the public site, so do it only knowingly.

- **If the `wiki` job of the release run fails, do not re-run it.** Start a fresh deploy instead:
  `gh workflow run 'Wiki deploy' --ref main -f ref=<the tag>` (Actions, Wiki deploy, Run workflow, `ref` = the tag, for
  example `v0.12.0`; the default `main` would publish unreleased docs). v0.12.0: the first attempt built fine and GitHub
  Pages answered "Deployment failed, try again later" (a GitHub-side failure, not a permission problem; both
  `release.yml` and `wiki-deploy.yml` grant `pages: write` and `id-token: write`). Re-running the job then failed twice
  more: once with "Multiple artifacts named github-pages" (the re-run uploaded a second artifact into the same run; the
  artifact is now named per attempt) and once with "Ensure GITHUB_TOKEN has permission id-token: write", which is the
  generic text printed when the OIDC token request times out. A fresh manual run is a new run with a clean artifact list
  and a new token, and it is what finally deployed v0.12.0.
  v0.13.0: the first attempt failed with "Found 0 artifact(s)" for `github-pages-1`: the artifact was in the run but GitHub
  listed it a few seconds late, and `deploy-pages` looks it up once. A manual run hit the same race. `wiki-deploy.yml` now
  waits (up to 5 minutes, needs `actions: read`, granted in `release.yml` too) until the artifact is listed before it deploys.
- Open a new `[Unreleased]` section in `CHANGELOG.md`; bump `main` to the next version when the next work
  starts, not before.
- Triage reports (GitHub issue forms; the in-app Report a Problem button fills them).
- A stable `vX.Y.Z` follows the exit criteria in `docs/release-plan.md` (enough releases, downloads and no open
  critical bugs).

## Run the pieces locally

```bash
build-aux/release-check.sh v0.12.0             # versions, changelog, metainfo, Flatpak sources, plugin golden files
cargo build --release --locked -p bookx -p bookx-cli && build-aux/tarball.sh dist
cargo deb --no-build -p bookx --output dist/ && cargo generate-rpm -p . -o dist/
build-aux/flatpak.sh                              # Flatpak build with smoke tests
```

## If something goes wrong

| Symptom | Cause and fix |
|---|---|
| `gates` is refused | the message says which: no pull request (a direct push), the pull request's tree differs from the tagged tree (it was not up to date when merged), or its `required` check is not green. Tag a squash-merge commit of a green, up-to-date pull request, wait for a green Nightly on the commit, or use `skip_gates` in an emergency |
| `release-check` fails on the tag | tag and `Cargo.toml` version differ, or a crate/metainfo/changelog was not bumped |
| `flatpak` fails on crates | `build-aux/cargo-sources.json` is stale: regenerate it after any `Cargo.lock` change |
| `desktop` is red, the rest is green | nothing was published (by design). Read the job summary: a missing file (content check), a smoke test line marked `FAIL`, or a signing step. Fix forward with a new commit and tag; use `linux_only` only for an emergency |
| `assemble` fails in `release-names.sh` | a file kind is missing or doubled, or an unexpected file (or an Intel macOS file) is in the release folder; the message names it |
| `publish` fails at cosign verify | the workflow file was renamed: the identity regex in `release.yml` and `wiki/docs/install.md` must match |
| the release is not marked Latest | a newer release exists, or the flag was changed by hand: `gh release edit <tag> --latest --prerelease=false` |

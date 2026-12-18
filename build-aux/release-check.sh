#!/usr/bin/env bash
# Checks that the tree is ready to be tagged. Publishes nothing, needs no network.
#
#   build-aux/release-check.sh            # or: make release-check
#   build-aux/release-check.sh v0.12.0    # also: the tag matches the version (the release workflow does this)
#
# Checks: every crate and the metainfo and the CHANGELOG agree on the version; the relative links of docs/ and the README; the Flatpak sources match
# Cargo.lock; the plugin golden files are unchanged; desktop file, AppStream metainfo and MIME XML validate;
# the deb/rpm assets and the icons exist; the workflow files parse. A tool that is not installed
# (desktop-file-validate, appstreamcli, xmllint) is reported as skipped, never as passed.
set -uo pipefail
cd "$(dirname "$0")/.."

tag="${1:-}"
fail=0
skipped=()
ok() { printf '  ok    %s\n' "$*"; }
bad() { printf '  FAIL  %s\n' "$*" >&2; fail=1; }
skip() { printf '  skip  %s\n' "$*"; skipped+=("$1"); }
APP_ID=com.adhadse.Bookx

echo "==> no KOReader engine in any package"
build-aux/check-no-engine.sh || bad "a packaging file mentions the KOReader engine (Deep Check downloads it on demand, it is never shipped)"

echo "==> versions"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -n "$version" ] || { bad "no version in Cargo.toml"; exit 1; }
ok "Cargo.toml: $version"
for f in crates/*/Cargo.toml; do
    v=$(sed -n 's/^version = "\(.*\)"/\1/p' "$f" | head -1)
    [ "$v" = "$version" ] || bad "$f has version $v"
done
meta=$(sed -n 's/.*<release version="\([^"]*\)".*/\1/p' data/$APP_ID.metainfo.xml | head -1)
[ "$meta" = "$version" ] && ok "metainfo newest release: $meta" || bad "metainfo newest release is '$meta'"
for f in packaging/aur/*/PKGBUILD; do
    [ -f "$f" ] || continue
    v=$(sed -n 's/^_pkgver=\(.*\)/\1/p' "$f" | head -1)
    [ "$v" = "$version" ] && ok "$f: $v" || bad "$f has _pkgver $v (Cargo.toml: $version)"
done
log=$(sed -n 's/^## \[\([0-9][^]]*\)\].*/\1/p' CHANGELOG.md | head -1)
[ "$log" = "$version" ] && ok "CHANGELOG newest version: $log" || bad "CHANGELOG newest version is '$log'"
if [ -n "$tag" ]; then
    # vX.Y.Z (no suffix since 0.12.0); tags of the past with -beta.N / -rc.N / -alpha.N stay valid (release-version.sh)
    if build-aux/release-version.sh tag-matches "$tag" "$version"; then ok "tag $tag matches"
    else bad "tag $tag does not match version $version (tags are v + the Cargo.toml version, e.g. v$version)"; fi
fi

echo "==> Flatpak sources and manifest"
if python3 build-aux/flatpak-cargo-sources.py --check >/dev/null 2>&1; then ok "cargo-sources.json matches Cargo.lock"
else bad "cargo-sources.json is stale: python3 build-aux/flatpak-cargo-sources.py"; fi
if python3 - <<'PY'
import json
m = json.load(open("build-aux/com.adhadse.Bookx.json"))
assert m["id"] == "com.adhadse.Bookx"
for a in m["finish-args"]:
    assert a not in ("--filesystem=host", "--filesystem=home", "--device=all", "--socket=session-bus", "--socket=system-bus"), a
PY
then ok "manifest valid, no broad permissions"; else bad "manifest invalid or too broad"; fi

if python3 -c 'import yaml' 2>/dev/null; then
    if python3 - <<'PY'
import json, yaml
dev = json.load(open("build-aux/com.adhadse.Bookx.json"))
fh = yaml.safe_load(open("packaging/flathub/com.adhadse.Bookx.yml"))
for k in ("id", "runtime", "runtime-version", "sdk", "command"):
    assert dev[k] == fh[k], f"{k} differs between the dev and the Flathub manifest"
assert sorted(dev["finish-args"]) == sorted(fh["finish-args"]), "finish-args differ between the dev and the Flathub manifest"
src = {m["name"]: m for m in fh["modules"]}["bookx"]["sources"]
assert any(isinstance(x, dict) and x.get("type") == "git" and x.get("tag") and x.get("commit") for x in src), "git source"
assert "cargo-sources.json" in src
import json as j
assert j.load(open("packaging/flathub/flathub.json"))
PY
    then ok "Flathub manifest (packaging/flathub) agrees with the development manifest"
    else bad "packaging/flathub manifest differs from build-aux/com.adhadse.Bookx.json"; fi
else skip "python3 yaml not installed (Flathub manifest not compared)"; fi

echo "==> plugin golden files (ABI compatibility)"
if (cd crates/bookx-plugin/tests/golden && sha256sum --quiet -c SHA256SUMS); then ok "golden plugins unchanged"
else bad "golden plugin files changed: this is an ABI break unless intended (docs/plugin-development.md)"; fi

echo "==> README pictures"
if out=$(python3 build-aux/check-readme-images.py 2>&1); then ok "$out"; else bad "README pictures: $out"; fi

echo "==> internal docs links"
if out=$(python3 build-aux/check-docs-links.py 2>&1); then ok "$out"; else bad "docs links: $out"; fi

echo "==> desktop integration"
if command -v desktop-file-validate >/dev/null; then
    desktop-file-validate data/$APP_ID.desktop && ok "desktop-file-validate" || bad "desktop-file-validate"
else skip "desktop-file-validate not installed"; fi
if command -v appstreamcli >/dev/null; then
    appstreamcli validate --no-net data/$APP_ID.metainfo.xml >/dev/null && ok "appstreamcli validate" || bad "appstreamcli validate"
else skip "appstreamcli not installed"; fi
if command -v xmllint >/dev/null; then
    xmllint --noout data/$APP_ID.mime.xml && ok "mime xml" || bad "mime xml"
else skip "xmllint not installed"; fi

echo "==> package contents"
for f in $(grep -o '"data/[^"]*"\|"README.md"\|"NOTICE.md"\|"CHANGELOG.md"\|"LICENSE"' Cargo.toml | tr -d '"' | sort -u); do
    [ -e "$f" ] || bad "packaging metadata names a missing file: $f"
done
ok "deb/rpm asset sources exist (data files and docs)"
[ -f data/icons/hicolor/scalable/apps/$APP_ID.svg ] && [ -f data/icons/hicolor/scalable/apps/$APP_ID-symbolic.svg ] \
    && ok "scalable and symbolic icons" || bad "app icons missing"

echo "==> Windows and macOS packages (docs/releasing.md)"
for f in .github/workflows/package-desktop.yml build-aux/windows-zip.sh build-aux/windows-bundle.sh build-aux/macos-bundle.sh \
         build-aux/macos-entitlements.plist build-aux/desktop-package-check.sh build-aux/release-body.sh build-aux/ports-smoke.sh; do
    [ -f "$f" ] || bad "missing $f"
done
grep -q 'package-desktop.yml' .github/workflows/release.yml && grep -q 'package-desktop.yml' .github/workflows/ports.yml \
    && ok "release.yml and ports.yml build the packages through the same reusable workflow" \
    || bad "release.yml and ports.yml must both call package-desktop.yml"
# the workflows that build or publish files must pin every third-party action by commit SHA, and never use pull_request_target
unpinned=$(grep -hE '^\s*(-\s+)?uses:\s+[^./ ]' .github/workflows/release.yml .github/workflows/package-desktop.yml .github/workflows/ports.yml \
    | grep -vE '@[0-9a-f]{40}(\s|$)' || true)
[ -z "$unpinned" ] && ok "actions of release.yml, package-desktop.yml and ports.yml are pinned by SHA" || bad "an action is not pinned by commit SHA: $unpinned"
grep -q 'pull_request_target' .github/workflows/release.yml .github/workflows/package-desktop.yml .github/workflows/ports.yml \
    && bad "pull_request_target in a release workflow" || ok "no pull_request_target"
if python3 -c 'import yaml' 2>/dev/null; then
    if python3 - <<'PY'
import yaml
r = yaml.safe_load(open(".github/workflows/release.yml"))["jobs"]
p = r["publish"]
assert "dry_run" in p["if"] and "refs/tags/v" in p["if"], "publish must be skipped in a dry run and outside a tag"
assert r["assemble"]["needs"] and set(r["assemble"]["needs"]) >= {"tarball", "distros", "flatpak", "desktop"}, "assemble waits for every build"
assert p["needs"] == "assemble", "publish waits for assemble"
for name, job in r.items():
    if name != "publish":
        perms = job.get("permissions", {})
        assert "id-token" not in perms or name == "wiki", f"{name} must not have id-token (only publish signs; wiki deploys Pages)"
        assert perms.get("contents") != "write", f"{name} must not write contents"
d = yaml.safe_load(open(".github/workflows/package-desktop.yml"))
assert "id-token" not in str(d.get("permissions", {})), "package-desktop has no id-token"
PY
    then ok "publish is the only job that can write, sign or attest, and it never runs in a dry run"
    else bad "release.yml publish/permission structure"; fi
fi

echo "==> update-test build feature"
# the `update-test` cargo feature lets a release-profile build skip the update signature check: it is for the manual test builds
# (package-native.yml, input cargo_features) only, and must never reach a release or the reusable release workflows
if grep -n 'update-test' .github/workflows/release.yml .github/workflows/package-desktop.yml .github/workflows/_flatpak.yml Makefile packaging -r 2>/dev/null | grep -q .; then
    bad "update-test is used by a release workflow or packaging file (it disables the update signature check)"
else ok "no release workflow or packaging file enables the update-test feature"; fi

echo "==> workflows"
if python3 -c 'import yaml' 2>/dev/null; then
    if python3 - <<'PY'
import glob, yaml
for f in sorted(glob.glob(".github/workflows/*.yml")):
    d = yaml.safe_load(open(f))
    assert "jobs" in d and d["jobs"], f
    for n, j in d["jobs"].items():
        assert "runs-on" in j or "uses" in j, (f, n)  # a job is a runner or a reusable workflow
PY
    then ok "workflow YAML parses (never run on GitHub from here)"; else bad "workflow YAML"; fi
else skip "python yaml not installed"; fi
command -v actionlint >/dev/null && { actionlint && ok "actionlint" || bad "actionlint"; } || skip "actionlint not installed"

echo
if [ "$fail" != 0 ]; then echo "release-check: FAILED" >&2; exit 1; fi
if [ "${#skipped[@]}" != 0 ]; then echo "release-check: passed, but skipped: ${skipped[*]}"; else echo "release-check: passed"; fi

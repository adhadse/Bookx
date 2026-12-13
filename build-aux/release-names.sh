#!/usr/bin/env bash
# Names the release files the way each ecosystem names its own (ripgrep, bat, KOReader do the same):
#
#   bookx-<version>-linux-<arch>.tar.gz     tarball
#   bookx_<version>_<debarch>.deb           Debian/Ubuntu   (amd64, arm64)
#   bookx-<version>.<arch>.rpm              Fedora/openSUSE (x86_64, aarch64)
#   bookx-<version>-<arch>.flatpak          Flatpak bundle
#   bookx-<version>-windows-x64.zip         Windows (portable folder, MSYS2 UCRT64 build)
#   bookx-<version>-macos-arm64.dmg         macOS, Apple silicon
#   bookx-<version>-macos-arm64.zip         macOS, the same Bookx.app zipped (ditto)
#
#   build-aux/release-names.sh DIR VERSION [ARCH]     # ARCH default: x86_64 (the Linux packages)
#   RELEASE_KINDS="linux windows macos" build-aux/release-names.sh DIR VERSION
#
# RELEASE_KINDS says which families must be in DIR (default: linux, as before). The release workflow asks for all three;
# only the emergency input `linux_only` asks for linux alone. Intel macOS is deferred: an x86_64 macOS file in DIR is an error.
#
# <version> is the tag without the "v" (0.12.0). The tools write their own names, and GitHub rewrites "~" in an
# asset name to ".", so the file names carry the plain version (the packages of an old suffixed tag still say 0.11.0~beta.1 so that the
# final release sorts higher). Renames in DIR, removes the per-file .sha256 files (SHA256SUMS covers everything),
# prints "old -> new". Fails if a wanted kind is missing or ambiguous, or if any other file is left over, so a release
# never goes out half-renamed or with something unexpected next to the packages. docs/releasing.md has the scheme.
set -euo pipefail

dir="${1:?usage: release-names.sh DIR VERSION [ARCH]}"
version="${2:?usage: release-names.sh DIR VERSION [ARCH]}"
arch="${3:-x86_64}"
case "$arch" in
    x86_64) debarch=amd64 ;;
    aarch64) debarch=arm64 ;;
    *) debarch="$arch" ;;
esac
cd "$dir"

rename_one() { # new-name, glob...
    local new="$1"; shift
    local found=() f
    for f in "$@"; do [ -f "$f" ] && found+=("$f"); done
    if [ "${#found[@]}" -ne 1 ]; then
        echo "release-names: expected exactly one file for $new in $dir, found ${#found[@]}: ${found[*]:-none}" >&2
        exit 1
    fi
    if [ "${found[0]}" != "$new" ]; then mv -- "${found[0]}" "$new"; fi
    echo "${found[0]} -> $new"
}

kinds="${RELEASE_KINDS:-linux}"
wanted=()
for kind in $kinds; do
    case "$kind" in
        linux)
            wanted+=("bookx-$version-linux-$arch.tar.gz" "bookx_${version}_$debarch.deb" "bookx-$version.$arch.rpm" "bookx-$version-$arch.flatpak")
            ;;
        windows) wanted+=("bookx-$version-windows-x64.zip") ;;
        macos) wanted+=("bookx-$version-macos-arm64.dmg" "bookx-$version-macos-arm64.zip") ;;
        *) echo "release-names: unknown kind '$kind' in RELEASE_KINDS (linux, windows, macos)" >&2; exit 2 ;;
    esac
done

if compgen -G "*macos-x86_64*" >/dev/null; then
    echo "release-names: an Intel macOS file is in $dir; Intel is deferred and is not part of a release (docs/releasing.md)" >&2
    exit 1
fi

for kind in $kinds; do
    case "$kind" in
        linux)
            rename_one "bookx-$version-linux-$arch.tar.gz" [Bb]ookx-*-linux-*.tar.gz
            rename_one "bookx_${version}_$debarch.deb" *.deb
            rename_one "bookx-$version.$arch.rpm" *.rpm
            rename_one "bookx-$version-$arch.flatpak" *.flatpak
            ;;
        windows) rename_one "bookx-$version-windows-x64.zip" [Bb]ookx-*-windows-x64.zip ;;
        macos)
            rename_one "bookx-$version-macos-arm64.dmg" [Bb]ookx-*-macos-arm64.dmg
            rename_one "bookx-$version-macos-arm64.zip" [Bb]ookx-*-macos-arm64.zip
            ;;
    esac
done
rm -f -- *.sha256

for f in *; do
    [ -f "$f" ] || continue
    ok=0
    for w in "${wanted[@]}"; do [ "$f" = "$w" ] && ok=1; done
    if [ "$ok" = 0 ]; then
        echo "release-names: unexpected file in $dir: $f (a release holds only: ${wanted[*]})" >&2
        exit 1
    fi
done

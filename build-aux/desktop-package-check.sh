#!/usr/bin/env bash
# Looks inside a Windows or macOS package (a zip) and fails when it does not hold what a release promises.
#
#   build-aux/desktop-package-check.sh windows bookx-0.12.0-windows-x64.zip
#   build-aux/desktop-package-check.sh macos   bookx-0.12.0-macos-arm64.zip
#
# (A listing is searched with here-strings, not `printf | grep -q`: with pipefail the early exit of grep -q breaks the pipe on a long listing.)
# Needs `unzip` only (the runners have it; the unit tests in build-aux/tests/test_desktop_package_check.py use it too).
# Checks: the files the app cannot start without are there, every name is relative and has no `..` or backslash, and
# nothing that must never ship is in it: the KOReader engine (Deep Check downloads it on demand, docs/releasing.md),
# debug symbols and signature files from a build machine.
set -euo pipefail

kind="${1:?usage: desktop-package-check.sh windows|macos ZIP}"
zip="${2:?usage: desktop-package-check.sh windows|macos ZIP}"
[ -f "$zip" ] || { echo "desktop-package-check: no such file: $zip" >&2; exit 1; }

case "$kind" in
    windows)
        required=(
            Bookx/bin/bookx.exe
            Bookx/bin/bookx-cli.exe
            Bookx/share/glib-2.0/schemas/gschemas.compiled
            Bookx/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache
            Bookx/Register-FileTypes.cmd
            Bookx/Unregister-FileTypes.cmd
            Bookx/LICENSE
            Bookx/NOTICE.md
        )
        ;;
    macos)
        required=(
            Bookx.app/Contents/Info.plist
            Bookx.app/Contents/MacOS/bookx
            Bookx.app/Contents/MacOS/bookx-bin
            Bookx.app/Contents/MacOS/bookx-cli
            Bookx.app/Contents/Resources/Bookx.icns
            Bookx.app/Contents/Resources/share/glib-2.0/schemas/gschemas.compiled
            Bookx.app/Contents/Resources/lib/gdk-pixbuf-2.0/loaders.cache
            Bookx.app/Contents/_CodeSignature/CodeResources
        )
        ;;
    *) echo "usage: desktop-package-check.sh windows|macos ZIP" >&2; exit 2 ;;
esac

listing=$(unzip -Z1 "$zip") || { echo "desktop-package-check: $zip is not a readable zip" >&2; exit 1; }
fail=0

for r in "${required[@]}"; do
    grep -qxF -- "$r" <<<"$listing" || { echo "desktop-package-check: missing $r" >&2; fail=1; }
done

bad_name=$(grep -E '^/|(^|/)\.\.(/|$)|\\' <<<"$listing" || true)
[ -z "$bad_name" ] || { echo "desktop-package-check: unsafe or non-portable names:" >&2; printf '%s\n' "$bad_name" | head -5 >&2; fail=1; }

forbidden=$(grep -i -E 'koreader|luajit|\.pdb$|\.sigstore\.json$|(^|/)\.git(/|$)|(^|/)target/' <<<"$listing" || true)
[ -z "$forbidden" ] || { echo "desktop-package-check: files that must not ship:" >&2; printf '%s\n' "$forbidden" | head -5 >&2; fail=1; }

[ "$fail" = 0 ] || exit 1
echo "desktop-package-check: $kind package ok ($(printf '%s\n' "$listing" | wc -l | tr -d ' ') entries)"

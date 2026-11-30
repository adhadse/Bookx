#!/usr/bin/env bash
# Deep Check downloads KOReader's engine on demand; it is NEVER part of a Bookx package (docs/deep-check-design.md §8).
#
#   build-aux/check-no-engine.sh           # the packaging descriptions (Flatpak manifest, deb/rpm in Cargo.toml, Makefile,
#                                          # AUR/Homebrew/MSYS2/Scoop/winget files, desktop data) never mention it
#   build-aux/check-no-engine.sh DIR...    # and a staged tree or unpacked package has no engine files
#
# Bookx's own KOReader *plugin* (koreader-plugin/, a few Lua files for sync) is shipped on purpose and is not the engine.
set -uo pipefail
cd "$(dirname "$(readlink -f "$0")")/.." || exit 2
fail=0

# strings that only an engine bundle or a download of it would contain
forbidden='koreader-linux|koreader/koreader/releases|lib/koreader|luajit|libkoreader|koreader\.sh|/koreader/reader\.lua'
files=(build-aux/com.adhadse.Bookx.json Cargo.toml Makefile)
while IFS= read -r f; do files+=("$f"); done < <(find packaging data -type f 2>/dev/null | sort)
for f in "${files[@]}"; do
    [ -f "$f" ] || continue
    if grep -n -I -E "$forbidden" "$f" >/dev/null 2>&1; then
        echo "FAIL  $f mentions the KOReader engine:" >&2
        grep -n -I -E "$forbidden" "$f" | head -3 >&2
        fail=1
    fi
done
[ "$fail" = 0 ] && echo "  ok    packaging files: no KOReader engine"

for d in "$@"; do
    hits=$(find "$d" \( -name luajit -o -name reader.lua -o -name 'libkoreader-*' -o -path '*/lib/koreader/*' \) 2>/dev/null | head -5)
    if [ -n "$hits" ]; then
        echo "FAIL  $d contains KOReader engine files:" >&2
        echo "$hits" >&2
        fail=1
    else
        echo "  ok    $d: no KOReader engine files"
    fi
done
exit "$fail"

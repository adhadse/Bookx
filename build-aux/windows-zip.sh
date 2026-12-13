#!/usr/bin/env bash
# Packs dist/Bookx into dist/Bookx-<version>-windows-x64.zip and writes its .sha256. Its own script so that the release
# workflow can run it again after the executables were signed (the zip holds the signed files).
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
OUT=dist
[ -d "$OUT/Bookx" ] || { echo "no $OUT/Bookx: run build-aux/windows-bundle.sh first" >&2; exit 1; }
DIR="$OUT/Bookx"
echo "==> zip"
ZIP="$OUT/Bookx-$VERSION-windows-x64.zip"
rm -f "$ZIP"
# Info-ZIP, not PowerShell's Compress-Archive: that one wrote "Bookx\bin\bookx.exe" entry names (backslashes), which other unzip
# tools extract as one file with a backslash in its name (found by desktop-package-check.sh in the first dry run).
(cd "$OUT" && zip -qr -X "$(basename "$ZIP")" Bookx)
(cd "$OUT" && sha256sum "$(basename "$ZIP")" | tee "$(basename "$ZIP").sha256")
du -sh "$DIR"
echo "built $ZIP"

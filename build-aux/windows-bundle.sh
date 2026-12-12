#!/usr/bin/env bash
# Collects Bookx and everything it loads into a folder and a zip, from an MSYS2 UCRT64 shell.
#
#   cargo build --release -p bookx -p bookx-cli
#   build-aux/windows-bundle.sh              # -> dist/Bookx/ and dist/Bookx-<version>-windows-x64.zip
#
# Layout (GLib finds `share` and `lib` relative to the executables, so keep it):
#   Bookx/bin/bookx.exe, bookx-cli.exe, espeak-ng.exe, *.dll
#   Bookx/share/{glib-2.0/schemas,icons,gtksourceview-5,espeak-ng-data,...}
#   Bookx/lib/gdk-pixbuf-2.0/...
#
# STATUS: built and smoke-tested in CI only (ports workflow, docs/port-windows-macos.md), never on a real PC. No code signing: SmartScreen will warn on first start of an unsigned exe.
set -euo pipefail
cd "$(dirname "$0")/.."

case "$(uname -s)" in MINGW*|MSYS*|CLANG*|UCRT*) ;; *) echo "windows-bundle.sh runs in an MSYS2 shell only" >&2; exit 1 ;; esac
[ -n "${MINGW_PREFIX:-}" ] || { echo "start an MSYS2 UCRT64 shell (MINGW_PREFIX is empty)" >&2; exit 1; }

TARGET_DIR="${TARGET_DIR:-target/release}"
APP_ID=com.adhadse.Bookx
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
OUT=dist
DIR="$OUT/Bookx"

rm -rf "$DIR"
mkdir -p "$DIR/bin" "$DIR/share/glib-2.0/schemas" "$DIR/share/icons" "$DIR/lib"

echo "==> programs"
cp "$TARGET_DIR/bookx.exe" "$TARGET_DIR/bookx-cli.exe" "$DIR/bin/"
cp "$MINGW_PREFIX/bin/espeak-ng.exe" "$DIR/bin/"

echo "==> DLLs (everything the programs need from $MINGW_PREFIX)"
copy_dlls() {
    # a file with no dependency under $MINGW_PREFIX makes grep exit 1: that is not an error here
    ldd "$1" | awk '/=>/ { print $3 }' | { grep -i "^$MINGW_PREFIX" || true; } | while read -r dll; do
        [ -e "$DIR/bin/$(basename "$dll")" ] || cp "$dll" "$DIR/bin/"
    done
}
# loop until no new DLL appears (dependencies of dependencies)
settle() {
    for _ in 1 2 3 4 5 6; do
        for f in "$DIR"/bin/*.exe "$DIR"/bin/*.dll "$DIR"/lib/gdk-pixbuf-2.0/2.10.0/loaders/*.dll; do
            if [ -e "$f" ]; then copy_dlls "$f"; fi
        done
    done
}
settle

# ONNX Runtime (read aloud with Kokoro/Piper, downloaded at run time) is built with MSVC and needs the Visual C++
# runtime, which a clean Windows does not have (docs/port-windows-vm.md): ship the redistributable DLLs app-local
# (Microsoft's redistribution terms allow this for these files; NOTICE.md). The runner has them in System32.
for f in vcruntime140.dll vcruntime140_1.dll msvcp140.dll msvcp140_1.dll; do
    src=$(cygpath -u "${SYSTEMROOT:-C:\\Windows}")/System32/$f
    if [ -e "$src" ]; then cp "$src" "$DIR/bin/"; else echo "warning: $f not found, read aloud needs the VC++ redistributable on this machine"; fi
done

echo "==> gdk-pixbuf loaders, schemas, icons, GtkSourceView and espeak-ng data"
cp -R "$MINGW_PREFIX/lib/gdk-pixbuf-2.0" "$DIR/lib/"
settle # the loaders have DLL dependencies of their own (librsvg, ...)
# the loader cache must name the loaders relative to the install
GDK_PIXBUF_MODULEDIR="$DIR/lib/gdk-pixbuf-2.0/2.10.0/loaders" gdk-pixbuf-query-loaders \
    | sed "s#$(cygpath -m "$DIR")/#@@#g;s#@@#../#g" > "$DIR/lib/gdk-pixbuf-2.0/2.10.0/loaders.cache" || true
cp "$MINGW_PREFIX"/share/glib-2.0/schemas/*.gschema.xml "$DIR/share/glib-2.0/schemas/"
glib-compile-schemas "$DIR/share/glib-2.0/schemas"
cp -R "$MINGW_PREFIX/share/icons/Adwaita" "$MINGW_PREFIX/share/icons/hicolor" "$DIR/share/icons/"
mkdir -p "$DIR/share/icons/hicolor/scalable/apps"
cp data/icons/hicolor/scalable/apps/$APP_ID.svg "$DIR/share/icons/hicolor/scalable/apps/"
cp -R "$MINGW_PREFIX/share/gtksourceview-5" "$DIR/share/"
cp -R "$MINGW_PREFIX/share/espeak-ng-data" "$DIR/share/"
cp LICENSE NOTICE.md README.md "$DIR/"

echo "==> file type registration scripts (per user, no administrator; docs/port-os-integration.md)"
# the registry text is made by `bookx-cli integrate windows-reg` (one table, unit-tested); `reg import` applies it
say() { printf '%s\n' "$1"; }
for mode in Register Unregister; do
    flag=""; [ "$mode" = Unregister ] && flag=" --unregister"
    {
        say '@echo off'
        say 'setlocal'
        say 'set "REGFILE=%TEMP%\bookx-filetypes.reg"'
        say "\"%~dp0bin\\bookx-cli.exe\" integrate windows-reg --exe \"%~dp0bin\\bookx.exe\"$flag --out \"%REGFILE%\" || goto :fail"
        say 'reg import "%REGFILE%" || goto :fail'
        say 'del "%REGFILE%" >nul 2>&1'
        if [ "$mode" = Register ]; then
            say 'echo Bookx is now offered under "Open with" for e-book files (current user only). Run Unregister-FileTypes.cmd to undo.'
        else
            say 'echo The Bookx file type entries of the current user were removed.'
        fi
        say 'goto :eof'
        say ':fail'
        say 'echo Failed: nothing was changed or the registry refused it.'
        say 'exit /b 1'
    } | sed 's/$/\r/' >"$DIR/$mode-FileTypes.cmd"
done

echo "==> zip"
ZIP="$OUT/Bookx-$VERSION-windows-x64.zip"
rm -f "$ZIP"
(cd "$OUT" && powershell -NoProfile -Command "Compress-Archive -Path Bookx -DestinationPath '$(basename "$ZIP")'" 2>/dev/null \
    || zip -qr "$(basename "$ZIP")" Bookx)
(cd "$OUT" && sha256sum "$(basename "$ZIP")" | tee "$(basename "$ZIP").sha256")
du -sh "$DIR"
echo "built $ZIP"

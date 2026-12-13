#!/usr/bin/env bash
# Builds Bookx.app and a .dmg from a release build, on macOS with Homebrew's GTK 4 stack.
#
#   cargo build --release -p bookx -p bookx-cli
#   build-aux/macos-bundle.sh                # -> dist/Bookx.app, dist/Bookx-<version>-macos-<arch>.zip and .dmg
#
# Environment (all optional):
#   CODESIGN_IDENTITY   "Developer ID Application: Name (TEAMID)"; without it the app is signed ad hoc ("-"),
#                       which runs on the machine that built it and needs right-click > Open elsewhere
#   NOTARY_PROFILE      a `xcrun notarytool store-credentials` profile; with it the app and the dmg are notarized and stapled
#                       (the app first, so the zip carries a ticket that works offline; needs CODESIGN_IDENTITY)
#   TARGET_DIR          where cargo put the binaries (default target/release)
#   SKIP_DMG=1          build the .app and the zip, no .dmg
#
# STATUS: builds in CI (ports workflow, docs/port-windows-macos.md) and was run on a real Mac (docs/port-macos-real.md).
# Needs: brew install gtk4 libadwaita gtksourceview5 adwaita-icon-theme librsvg dylibbundler create-dmg espeak-ng
set -euo pipefail
cd "$(dirname "$0")/.."

[ "$(uname -s)" = Darwin ] || { echo "macos-bundle.sh runs on macOS only" >&2; exit 1; }
for t in dylibbundler iconutil rsvg-convert codesign glib-compile-schemas; do
    command -v "$t" >/dev/null || { echo "missing tool: $t (brew install dylibbundler librsvg glib)" >&2; exit 1; }
done

BREW="$(brew --prefix)"
TARGET_DIR="${TARGET_DIR:-target/release}"
APP_ID=com.adhadse.Bookx
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"; [ "$ARCH" = arm64 ] || ARCH=x86_64
OUT=dist
APP="$OUT/Bookx.app"
C="$APP/Contents"

rm -rf "$APP"
mkdir -p "$C/MacOS" "$C/Frameworks" "$C/Resources/share/glib-2.0/schemas" "$C/Resources/share/icons" "$C/Resources/lib"

echo "==> binaries"
cp "$TARGET_DIR/bookx" "$C/MacOS/bookx-bin"
cp "$TARGET_DIR/bookx-cli" "$C/MacOS/bookx-cli"
# the launcher: GTK needs to be told where the bundled data lives
cat > "$C/MacOS/bookx" <<'LAUNCH'
#!/bin/bash
here="$(cd "$(dirname "$0")" && pwd)"
res="$here/../Resources"
export XDG_DATA_DIRS="$res/share"
export GSETTINGS_SCHEMA_DIR="$res/share/glib-2.0/schemas"
export GDK_PIXBUF_MODULE_FILE="$res/lib/gdk-pixbuf-2.0/loaders.cache"
export GTK_PATH="$res/lib/gtk-4.0"
export ESPEAK_DATA_PATH="$res/share/espeak-ng-data"
export PATH="$here:$PATH"
exec "$here/bookx-bin" "$@"
LAUNCH
chmod +x "$C/MacOS/bookx"

echo "==> shared libraries (dylibbundler rewrites the install names; stdin is closed so a library it cannot find fails instead of prompting for ever)"
dylibbundler -od -b -s "$BREW/lib" -s "$BREW/opt/librsvg/lib" -x "$C/MacOS/bookx-bin" -x "$C/MacOS/bookx-cli" \
    -d "$C/Frameworks" -p @executable_path/../Frameworks/ >/dev/null </dev/null

echo "==> gdk-pixbuf loaders"
LOADERS="$(find "$BREW/lib/gdk-pixbuf-2.0" -name loaders -type d | head -1)"
mkdir -p "$C/Resources/lib/gdk-pixbuf-2.0/loaders"
cp "$LOADERS"/*.so "$C/Resources/lib/gdk-pixbuf-2.0/loaders/" 2>/dev/null || true
for so in "$C"/Resources/lib/gdk-pixbuf-2.0/loaders/*.so; do
    dylibbundler -of -b -s "$BREW/lib" -s "$BREW/opt/librsvg/lib" -x "$so" -d "$C/Frameworks" -p @executable_path/../Frameworks/ >/dev/null </dev/null || true
done
# The cache is made from the ORIGINAL loaders: the bundled copies point at @executable_path/../Frameworks, which does not
# exist next to gdk-pixbuf-query-loaders, so querying them lists no loader at all (found on a real Mac, docs/port-macos-real.md).
# Every entry is then pointed at the bundled copy of the same name.
gdk-pixbuf-query-loaders "$LOADERS"/*.so \
    | sed 's#^"[^"]*/\([^/"]*\)"#"@executable_path/../Resources/lib/gdk-pixbuf-2.0/loaders/\1"#' \
    > "$C/Resources/lib/gdk-pixbuf-2.0/loaders.cache"
grep -q '^"@executable_path/' "$C/Resources/lib/gdk-pixbuf-2.0/loaders.cache" || { echo "the pixbuf loader cache is empty" >&2; exit 1; }

echo "==> GSettings schemas, icons, espeak-ng data"
# Homebrew links the schemas of every formula into one directory; GTK, libadwaita and GtkSourceView are in it
cp "$BREW"/share/glib-2.0/schemas/*.gschema.xml "$C/Resources/share/glib-2.0/schemas/"
glib-compile-schemas "$C/Resources/share/glib-2.0/schemas"
# -L: Homebrew installs most of these as symlinks into the Cellar; copied as links they dangle on any other Mac
cp -RL "$BREW/share/icons/Adwaita" "$C/Resources/share/icons/"
cp -RL "$BREW/share/icons/hicolor" "$C/Resources/share/icons/" 2>/dev/null || true
mkdir -p "$C/Resources/share/icons/hicolor/scalable/apps"
cp data/icons/hicolor/scalable/apps/$APP_ID.svg "$C/Resources/share/icons/hicolor/scalable/apps/"
gtk4-update-icon-cache -f -t "$C/Resources/share/icons/Adwaita" 2>/dev/null || true
cp -RL "$BREW/share/gtksourceview-5" "$C/Resources/share/"
cp -RL "$BREW/share/espeak-ng-data" "$C/Resources/share/"
cp "$BREW/bin/espeak-ng" "$C/MacOS/espeak-ng"
dylibbundler -of -b -s "$BREW/lib" -s "$BREW/opt/librsvg/lib" -x "$C/MacOS/espeak-ng" -d "$C/Frameworks" -p @executable_path/../Frameworks/ >/dev/null </dev/null

echo "==> check that every bundled reference resolves (a missing library would only show when the app starts)"
missing=0
while IFS= read -r f; do
    while IFS= read -r dep; do
        [ -e "$C/MacOS/${dep#@executable_path/}" ] || { echo "MISSING: $f needs $dep" >&2; missing=1; }
    done < <(otool -L "$f" 2>/dev/null | awk 'NR > 1 && /@executable_path\// { print $1 }')
done < <(find "$C/MacOS" "$C/Frameworks" "$C/Resources/lib" -type f \( -perm -u+x -o -name '*.dylib' -o -name '*.so' \))
[ "$missing" = 0 ] || { echo "the bundle has unresolved libraries (see above)" >&2; exit 1; }

echo "==> check that nothing points outside the bundle (a link into the Cellar or a Homebrew path only works on the build machine)"
bad=0
while IFS= read -r l; do echo "SYMLINK: $l" >&2; bad=1; done < <(find "$C" -type l)
while IFS= read -r f; do
    # otool -L lists the library's own install name first for a dylib; only real dependencies matter
    leak="$(otool -L "$f" 2>/dev/null | awk 'NR > 1 && $1 !~ /^(@executable_path\/|\/usr\/lib\/|\/System\/)/ { print $1 }' | grep -v -x -F "$(otool -D "$f" 2>/dev/null | tail -n +2)" || true)"
    [ -z "$leak" ] || { echo "LEAK: $f needs $leak" >&2; bad=1; }
done < <(find "$C/MacOS" "$C/Frameworks" "$C/Resources/lib" -type f \( -perm -u+x -o -name '*.dylib' -o -name '*.so' \))
[ "$bad" = 0 ] || { echo "the bundle refers to files outside itself (see above)" >&2; exit 1; }

echo "==> icon"
ICONSET="$(mktemp -d)/Bookx.iconset"
mkdir -p "$ICONSET"
for s in 16 32 64 128 256 512; do
    rsvg-convert -w $s -h $s data/icons/hicolor/scalable/apps/$APP_ID.svg -o "$ICONSET/icon_${s}x${s}.png"
    rsvg-convert -w $((s * 2)) -h $((s * 2)) data/icons/hicolor/scalable/apps/$APP_ID.svg -o "$ICONSET/icon_${s}x${s}@2x.png"
done
iconutil -c icns "$ICONSET" -o "$C/Resources/Bookx.icns"

echo "==> Info.plist"
# document types and imported type declarations come from `bookx-cli integrate macos-plist` (one table, unit-tested,
# docs/port-os-integration.md); the app handles Finder's "open document" as the GApplication `open` signal
DOCTYPES="$("$TARGET_DIR/bookx-cli" integrate macos-plist)"
cat > "$C/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Bookx</string>
  <key>CFBundleDisplayName</key><string>Bookx</string>
  <key>CFBundleIdentifier</key><string>$APP_ID</string>
  <key>CFBundleExecutable</key><string>bookx</string>
  <key>CFBundleIconFile</key><string>Bookx</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$VERSION</string>
  <key>CFBundleVersion</key><string>$VERSION</string>
  <key>LSMinimumSystemVersion</key><string>14.0</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.reference</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>Anurag Dhadse and the Bookx contributors, GPL-3.0-or-later</string>
  <key>CFBundleURLTypes</key><array><dict>
    <key>CFBundleURLName</key><string>Bookx link</string>
    <key>CFBundleURLSchemes</key><array><string>bookx</string></array>
  </dict></array>
$DOCTYPES
</dict></plist>
PLIST

echo "==> signing"
ID="${CODESIGN_IDENTITY:--}"
OPTS=(--force --timestamp)
EXEC_OPTS=("${OPTS[@]}")
# A Developer ID build gets the hardened runtime (notarization requires it). The entitlement lets the program load the
# ONNX Runtime library that read aloud downloads at run time (signed by Microsoft, not by us).
[ "$ID" = "-" ] || { OPTS+=(--options runtime); EXEC_OPTS=("${OPTS[@]}" --entitlements build-aux/macos-entitlements.plist); }
# inside out: libraries first, then the executables, then the bundle
find "$C/Frameworks" "$C/Resources/lib" -type f \( -name '*.dylib' -o -name '*.so' \) -exec codesign "${OPTS[@]}" -s "$ID" {} \;
for b in espeak-ng bookx-cli bookx-bin bookx; do codesign "${EXEC_OPTS[@]}" -s "$ID" "$C/MacOS/$b"; done
codesign "${EXEC_OPTS[@]}" -s "$ID" "$APP"
codesign --verify --deep --strict "$APP" && echo "signature verifies"

if [ -n "${NOTARY_PROFILE:-}" ] && [ "$ID" != "-" ]; then
    echo "==> notarize and staple the app"
    NZIP="$(mktemp -d)/Bookx-notarize.zip"
    ditto -c -k --keepParent "$APP" "$NZIP"
    xcrun notarytool submit "$NZIP" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$APP"
    rm -f "$NZIP"
fi

echo "==> zip (ditto keeps the signature, the symlinks and the extended attributes)"
ZIP="$OUT/Bookx-$VERSION-macos-$ARCH.zip"
rm -f "$ZIP"
ditto -c -k --keepParent "$APP" "$ZIP"
(cd "$OUT" && shasum -a 256 "$(basename "$ZIP")" | tee "$(basename "$ZIP").sha256")

if [ "${SKIP_DMG:-0}" = 1 ]; then echo "built $APP and $ZIP"; exit 0; fi

echo "==> dmg"
DMG="$OUT/Bookx-$VERSION-macos-$ARCH.dmg"
rm -f "$DMG"
# create-dmg lays the window out through Finder (AppleScript), which a CI runner has no session for: --skip-jenkins
# leaves the layout out there. A second try covers the occasional "Resource busy" of hdiutil.
DMG_OPTS=()
[ -z "${CI:-}" ] || DMG_OPTS+=(--skip-jenkins)
for attempt in 1 2 3; do
    rm -f "$DMG"
    create-dmg ${DMG_OPTS[@]+"${DMG_OPTS[@]}"} --volname "Bookx $VERSION" --window-size 560 340 --icon-size 96 \
        --icon Bookx.app 150 160 --app-drop-link 410 160 "$DMG" "$APP" && break
    [ "$attempt" -lt 3 ] || { echo "create-dmg failed three times" >&2; exit 1; }
    sleep 5
done
[ "$ID" = "-" ] || codesign --force --timestamp -s "$ID" "$DMG"
if [ -n "${NOTARY_PROFILE:-}" ] && [ "$ID" != "-" ]; then
    xcrun notarytool submit "$DMG" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$DMG"
fi
(cd "$OUT" && shasum -a 256 "$(basename "$DMG")" | tee "$(basename "$DMG").sha256")
echo "built $DMG"

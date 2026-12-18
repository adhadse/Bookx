#!/bin/bash
# Updates a macOS Bookx.app to a "new version" on a real Mac, inside ONE folder (~/bookx-port-test), following the rules
# of docs/port-macos-real.md: no sudo, no change outside the folder, no synthetic input (the dev hooks drive the app), every
# launched process stopped by its own pid, everything removed at the end.
#
# The build under test must be made WITH the `update-test` feature (package-native.yml, cargo_features=update-test): it can
# then skip the signature check when told to (the Sigstore check itself is tested against a real release on Linux).
#
#   scp this script, build-aux/fake-update-server.py and the Bookx-*-macos-arm64.zip (or .dmg) into ~/bookx-port-test/in/ and run
#   bash ~/bookx-port-test/in/macos.sh
#
# A fake release server on 127.0.0.1 serves the same zip, plus a MARKER-NEW file, as version 99.0.0. The app pretends to be
# older, downloads it, asks (the dev script answers), closes; the helper replaces Bookx.app and starts it with `open -n`.
set -u
T=$HOME/bookx-port-test
IN=$T/in
ZIP=$(ls "$IN"/Bookx-*-macos-arm64.zip 2>/dev/null | head -1)
if [ -z "$ZIP" ]; then
    # a `package-native.yml` test build has only the disk image: make the zip a release has (what the updater downloads)
    DMG=$(ls "$IN"/Bookx-*-macos-arm64.dmg | head -1)
    rm -rf "$T/mnt" "$T/src"; mkdir -p "$T/mnt" "$T/src"
    hdiutil attach -nobrowse -readonly -noverify -mountpoint "$T/mnt" "$DMG" >/dev/null || { echo "cannot open the disk image"; exit 1; }
    ditto "$T/mnt/Bookx.app" "$T/src/Bookx.app"
    hdiutil detach "$T/mnt" >/dev/null
    ZIP=$IN/Bookx-test-macos-arm64.zip
    ditto -c -k --keepParent "$T/src/Bookx.app" "$ZIP"
    rm -rf "$T/src" "$T/mnt"
fi
rm -rf "$T/inst" "$T/home" "$T/xdg" "$T/tmp" "$T/lib" "$T/updmock" "$T/port" "$T/app.err"
mkdir -p "$T/inst" "$T/home" "$T/xdg/config" "$T/xdg/cache" "$T/xdg/state" "$T/xdg/data" "$T/tmp" "$T/lib"
ditto -x -k "$ZIP" "$T/inst"
APP=$T/inst/Bookx.app
[ -x "$APP/Contents/MacOS/bookx" ] || { echo "no Bookx.app in the zip"; exit 1; }
echo "arch: $(uname -m), macOS $(sw_vers -productVersion)"

FAKE_MACZIP=$ZIP python3 "$IN/fake-update-server.py" "$T/port" "$T/updmock" ok 99.0.0 >/dev/null 2>&1 &
SRV=$!
for _ in $(seq 1 60); do [ -s "$T/port" ] && break; sleep 1; done
PORT=$(cat "$T/port")
echo "fake release server on 127.0.0.1:$PORT"

export REALHOME=$HOME HOME=$T/home XDG_CONFIG_HOME=$T/xdg/config XDG_CACHE_HOME=$T/xdg/cache XDG_STATE_HOME=$T/xdg/state XDG_DATA_HOME=$T/xdg/data TMPDIR=$T/tmp
export BOOKX_SECRETS=memory BOOKX_NO_MPRIS=1 BOOKX_DICT_AUTO=off BOOKX_LANG=en BOOKX_LIBRARY=$T/lib BOOKX_NO_FORWARD=1 GSK_RENDERER=cairo
export BOOKX_UPDATE_AUTO=off BOOKX_UPDATE_CURRENT=0.0.1 BOOKX_UPDATE_FEED=http://127.0.0.1:$PORT/latest BOOKX_UPDATE_NO_SIGNATURE=1
# the new program is started (by `open -n`, with these variables carried over) and runs the same script again: it ends by itself
export BOOKX_DEV_SCRIPT='wait:4000,update:check,wait:6000,update:state,update:start,wait:40000,update:state,update:answer=go,wait:60000,quit'
"$APP/Contents/MacOS/bookx" >"$T/app.out" 2>"$T/app.err" &
FIRST=$!
echo "started pid $FIRST"
for _ in $(seq 1 150); do kill -0 $FIRST 2>/dev/null || break; sleep 2; done
kill -0 $FIRST 2>/dev/null && echo "first process still running" || echo "first process exited"

swapped=no
for _ in $(seq 1 60); do
    if [ -f "$APP/MARKER-NEW" ] && [ ! -e "$APP.bookx-old" ]; then swapped=yes; break; fi
    sleep 2
done
echo "--- what the app said"
grep -E 'update|panicked' "$T/app.err" | sed 's/^/app| /'
echo "--- result"
echo "marker of the new version in Bookx.app: $swapped ($(cat "$APP/MARKER-NEW" 2>&1))"
echo "old app left behind: $(ls -d "$APP.bookx-old" 2>&1 | head -1)"
echo "apply.log: $(cat "$T"/home/Library/Caches/*/updates/apply.log "$T"/home/Library/Caches/*/*/updates/apply.log 2>/dev/null | tr '\n' ' ' | head -c 200)"
sleep 10
echo "new program running: $(ps -axo pid,command | grep -c "$T/inst/Bookx.app/Contents/MacOS/[b]ookx-bin")"
echo "code signature of the new app: $(codesign --verify "$APP" 2>&1 | head -2 | tr '\n' ' ')"
echo "version: $("$APP/Contents/MacOS/bookx-cli" --version 2>&1 | head -1)"

# stop what this test started, by pid and by the path of the test folder only
for pid in $(ps -axo pid,command | grep "$T/inst/Bookx.app" | grep -v grep | awk '{print $1}'); do kill "$pid" 2>/dev/null; done
sleep 2
for pid in $(ps -axo pid,command | grep "$T/inst/Bookx.app" | grep -v grep | awk '{print $1}'); do kill -9 "$pid" 2>/dev/null; done
kill $SRV 2>/dev/null
[ "$swapped" = yes ] && echo "RESULT PASS" || { echo "RESULT FAIL"; exit 1; }

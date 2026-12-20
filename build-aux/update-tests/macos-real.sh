#!/bin/bash
# Updates the REAL, signed Bookx.app of a release to the newest real release on a real Mac, inside ONE folder
# (~/bookx-port-test), following the rules of docs/port-macos-real.md: no sudo, no change outside the folder, no synthetic
# input (the dev hooks drive the app), every launched process stopped by its own pid, everything removed at the end.
#
# No fake server and no signature skipping: the release build pretends to be 0.0.1 (BOOKX_UPDATE_CURRENT works in every
# build), finds the newest release on GitHub through the real redirect, verifies the Sigstore signature of SHA256SUMS and the
# zip's hash, downloads, asks (the dev script answers), closes; the new program swaps Bookx.app and starts with `open -n`.
#
#   scp this script and bookx-X.Y.Z-macos-arm64.zip into ~/bookx-port-test/in/ and run
#   bash ~/bookx-port-test/in/macos-real.sh
#
# The checks: a marker planted in the old app is gone, the old app was removed, apply.log says ok, the new program runs.
set -u
T=$HOME/bookx-port-test
IN=$T/in
ZIP=$(ls "$IN"/bookx-*-macos-arm64.zip 2>/dev/null | head -1)
[ -n "$ZIP" ] || { echo "no bookx-*-macos-arm64.zip in $IN"; exit 1; }
rm -rf "$T/inst" "$T/home" "$T/xdg" "$T/tmp" "$T/lib" "$T/app.err"
mkdir -p "$T/inst" "$T/home" "$T/xdg/config" "$T/xdg/cache" "$T/xdg/state" "$T/xdg/data" "$T/tmp" "$T/lib"
ditto -x -k "$ZIP" "$T/inst"
APP=$T/inst/Bookx.app
[ -x "$APP/Contents/MacOS/bookx" ] || { echo "no Bookx.app in the zip"; exit 1; }
echo "arch: $(uname -m), macOS $(sw_vers -productVersion)"
echo "release app version: $("$APP/Contents/MacOS/bookx-cli" --version 2>&1 | head -1)"
echo "the old version was running" > "$APP/MARKER-OLD"

export REALHOME=$HOME HOME=$T/home XDG_CONFIG_HOME=$T/xdg/config XDG_CACHE_HOME=$T/xdg/cache XDG_STATE_HOME=$T/xdg/state XDG_DATA_HOME=$T/xdg/data TMPDIR=$T/tmp
export BOOKX_SECRETS=memory BOOKX_NO_MPRIS=1 BOOKX_DICT_AUTO=off BOOKX_LANG=en BOOKX_LIBRARY=$T/lib BOOKX_NO_FORWARD=1 GSK_RENDERER=cairo
export BOOKX_UPDATE_AUTO=off BOOKX_UPDATE_CURRENT=0.0.1
unset BOOKX_UPDATE_FEED BOOKX_UPDATE_NO_SIGNATURE
export BOOKX_DEV_SCRIPT='wait:4000,update:check,wait:15000,update:state,update:start,wait:90000,update:state,update:answer=go,wait:60000,quit'
"$APP/Contents/MacOS/bookx" >"$T/app.out" 2>"$T/app.err" &
FIRST=$!
echo "started pid $FIRST"
for _ in $(seq 1 200); do kill -0 $FIRST 2>/dev/null || break; sleep 2; done
kill -0 $FIRST 2>/dev/null && echo "first process still running" || echo "first process exited"

swapped=no
for _ in $(seq 1 60); do
    if [ ! -e "$APP/MARKER-OLD" ] && [ -x "$APP/Contents/MacOS/bookx" ] && [ ! -e "$APP.bookx-old" ]; then swapped=yes; break; fi
    sleep 2
done
echo "--- what the app said"
grep -E 'update|panicked|signature' "$T/app.err" | sed 's/^/app| /'
echo "--- result"
echo "old app replaced (marker gone, program present, old app removed): $swapped"
echo "apply.log: $(cat "$T"/home/Library/Caches/*/updates/apply.log "$T"/home/Library/Caches/*/*/updates/apply.log 2>/dev/null | tr '\n' ' ' | head -c 200)"
sleep 10
echo "new program running: $(ps -axo pid,command | grep -c "$T/inst/Bookx.app/Contents/MacOS/[b]ookx-bin")"
echo "code signature of the new app: $(codesign --verify "$APP" 2>&1 | head -2 | tr '\n' ' ')"
echo "version: $("$APP/Contents/MacOS/bookx-cli" --version 2>&1 | head -1)"

for pid in $(ps -axo pid,command | grep "$T/inst/Bookx.app" | grep -v grep | awk '{print $1}'); do kill "$pid" 2>/dev/null; done
sleep 2
for pid in $(ps -axo pid,command | grep "$T/inst/Bookx.app" | grep -v grep | awk '{print $1}'); do kill -9 "$pid" 2>/dev/null; done
[ "$swapped" = yes ] && echo "RESULT PASS" || { echo "RESULT FAIL"; exit 1; }

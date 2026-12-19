#!/usr/bin/env bash
# Smoke test of a Windows or macOS build (the "ports" workflow; docs/port-windows-macos.md). Works from a bash on
# the runner (MSYS2 on Windows, the default shell on macOS):
#
#   build-aux/ports-smoke.sh BOOKX_EXE BOOKX_CLI_EXE OUTDIR
#
# 1. the command line tool starts and prints its version
# 2. it builds a small book through the Markdown importer and lists it
# 3. the GUI starts, imports the book, opens it in the reader, lays out a page, dumps state and takes a screenshot
#    (BOOKX_DEV_SCRIPT, _developer/docs.md), then quits by itself
# Every check is printed as `ok` or `FAIL`; the exit code is the number of failures. OUTDIR keeps the logs and
# `reader.png` (a render of the window done inside GTK, so it works without a screen grabber).
set -uo pipefail
BIN=$1
CLI=$2
OUT=$3
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)
FAILS=0
check() { # check "what" exit-code
    if [ "$2" -eq 0 ]; then echo "ok   $1"; else echo "FAIL $1"; FAILS=$((FAILS + 1)); fi
}

W=$OUT/work
rm -rf "$W"
mkdir -p "$W/src" "$W/lib" "$W/cfg" "$W/cache" "$W/state"
{
    printf -- '---\ntitle: "Port Smoke Book"\nauthor: "Test Author"\nlanguage: en\n---\n'
    for c in 1 2 3; do
        printf '# Chapter %s\n\n' "$c"
        for p in $(seq 1 25); do
            printf 'Paragraph %s of chapter %s talks about functionality, readers and the world around them in plain words.\n\n' "$p" "$c"
        done
    done
} >"$W/src/book.md"

"$CLI" --version >"$OUT/cli-version.txt" 2>&1
rc=$?
check "bookx-cli --version prints a version ($(head -1 "$OUT/cli-version.txt"))" $rc
"$CLI" --library "$W/lib" library add "$W/src/book.md" >"$OUT/cli-add.txt" 2>&1
check "bookx-cli adds a Markdown file to a library (SQLite catalogue)" $?
"$CLI" --library "$W/lib" library dump >"$OUT/cli-list.txt" 2>&1
grep -q "Port Smoke Book" "$OUT/cli-list.txt"
check "the book is in the catalogue" $?

# the audio path (docs/port-audio.md): read aloud (mono 24 kHz) and the audiobook player into a virtual output, the
# conversion, buffering and sink code of the platform included; then a machine without a sound device must say so
"$CLI" audio-check --seconds 2 >"$OUT/audio-virtual.txt" 2>&1
rc=$?
AUDIO_OK=$(grep -c '^ok' "$OUT/audio-virtual.txt")
check "audio: read aloud and audiobook play into the virtual device ($AUDIO_OK checks ok)" $rc
"$CLI" audio-check --no-device --seconds 1 >"$OUT/audio-nodevice.txt" 2>&1
check "audio: a missing output device is a clear message, not a crash" $?
# the real system output: informational (a runner usually has no sound device, a person's machine plays two tones)
if command -v timeout >/dev/null; then T="timeout 60"; else T=""; fi
$T "$CLI" audio-check --device --seconds 1 >"$OUT/audio-device.txt" 2>&1
DEV_RC=$?
echo "     system audio output (informational, exit $DEV_RC): $(tr '\n' ' ' <"$OUT/audio-device.txt" | cut -c1-300)"
# the speech runtime of this platform: download from NuGet/GitHub, hash check, load with ort (needs the network)
if [ "${NET:-1}" != 0 ]; then
    "$CLI" audio-check --seconds 1 --runtime "$W/ort" >"$OUT/audio-runtime.txt" 2>&1
    rc=$?
    ORT_LINE=$(grep 'onnxruntime:' "$OUT/audio-runtime.txt" | head -1 | sed 's/^ *//')
    check "ONNX Runtime of this platform downloads, matches its pinned hash and loads ($ORT_LINE)" $rc
fi

# file associations: the registry file and the plist entries come from one table in the CLI
"$CLI" integrate windows-reg --exe 'C:\Users\Test User\Bookx\bin\bookx.exe' >"$OUT/filetypes.reg" 2>&1
grep -q 'OpenWithProgids\]' "$OUT/filetypes.reg" && grep -q '\\"C:\\\\Users\\\\Test User\\\\Bookx\\\\bin\\\\bookx.exe\\" \\"%1\\"' "$OUT/filetypes.reg"
check "the registry file for Open with names the program with spaces in its path" $?
"$CLI" integrate windows-reg --exe 'C:\B\bookx.exe' --unregister >"$OUT/filetypes-remove.reg" 2>&1 && grep -q '^\[-HKEY_CURRENT_USER' "$OUT/filetypes-remove.reg"
check "the file that removes the registration deletes the keys" $?
"$CLI" integrate macos-plist >"$OUT/plist-types.xml" 2>&1
grep -q 'UTImportedTypeDeclarations' "$OUT/plist-types.xml" && grep -q 'org.idpf.epub-container' "$OUT/plist-types.xml"
check "the Info.plist document types are generated" $?
BUNDLE_ROOT=$(cd "$(dirname "$BIN")/.." && pwd)
if [ -f "$BUNDLE_ROOT/Info.plist" ]; then
    grep -q 'CFBundleDocumentTypes' "$BUNDLE_ROOT/Info.plist" && grep -q 'UTImportedTypeDeclarations' "$BUNDLE_ROOT/Info.plist" && grep -q 'com.adhadse.bookx.azw3' "$BUNDLE_ROOT/Info.plist"
    check "Bookx.app/Contents/Info.plist declares the e-book document types" $?
    if command -v plutil >/dev/null; then
        plutil -lint "$BUNDLE_ROOT/Info.plist" >"$OUT/plutil.txt" 2>&1
        check "Info.plist is a valid property list (plutil -lint)" $?
        LSREG=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
        if [ -x "$LSREG" ]; then
            "$LSREG" -f "$BUNDLE_ROOT/.." >/dev/null 2>&1
            "$LSREG" -dump 2>/dev/null | grep -q "com.adhadse.bookx.azw3"
            check "Launch Services knows the imported type com.adhadse.bookx.azw3 after registering the app" $?
        fi
    fi
fi
if [ -f "$BUNDLE_ROOT/Register-FileTypes.cmd" ]; then
    grep -q 'integrate windows-reg' "$BUNDLE_ROOT/Register-FileTypes.cmd" && grep -q -- '--unregister' "$BUNDLE_ROOT/Unregister-FileTypes.cmd"
    check "the bundle has Register-FileTypes.cmd and Unregister-FileTypes.cmd" $?
    REGEXE=$(command -v reg.exe || echo /c/Windows/System32/reg.exe)
    if [ -x "$REGEXE" ] || command -v "$REGEXE" >/dev/null; then
        # a real round trip in the runner's own HKCU: register, see it, unregister, see it gone
        NATIVE_ROOT=$(cygpath -w "$BUNDLE_ROOT")
        MSYS2_ARG_CONV_EXCL='*' cmd.exe /c "$NATIVE_ROOT\\Register-FileTypes.cmd" >"$OUT/register.txt" 2>&1
        check "Register-FileTypes.cmd imports the registry file" $?
        MSYS2_ARG_CONV_EXCL='*' "$REGEXE" query 'HKCU\Software\Classes\.epub\OpenWithProgids' >"$OUT/query.txt" 2>&1
        grep -q 'Bookx.Book' "$OUT/query.txt"
        check "HKCU .epub OpenWithProgids lists Bookx.Book after registering" $?
        MSYS2_ARG_CONV_EXCL='*' "$REGEXE" query 'HKCU\Software\Classes\Bookx.Book\shell\open\command' >"$OUT/query-cmd.txt" 2>&1
        grep -qi 'bookx.exe' "$OUT/query-cmd.txt"
        check "the open command points at the bundled bookx.exe" $?
        MSYS2_ARG_CONV_EXCL='*' cmd.exe /c "$NATIVE_ROOT\\Unregister-FileTypes.cmd" >"$OUT/unregister.txt" 2>&1
        check "Unregister-FileTypes.cmd imports the removal" $?
        MSYS2_ARG_CONV_EXCL='*' "$REGEXE" query 'HKCU\Software\Classes\Bookx.Book' >"$OUT/query-after.txt" 2>&1
        ! grep -q 'Bookx' "$OUT/query-after.txt"
        check "the Bookx.Book key is gone after unregistering" $?
    fi
fi

# the GUI. Own config, cache and library so nothing of the runner's profile matters; passwords never leave memory
export BOOKX_SECRETS=memory
export BOOKX_LIBRARY=$W/lib
export XDG_CONFIG_HOME=$W/cfg XDG_CACHE_HOME=$W/cache XDG_STATE_HOME=$W/state
export BOOKX_OFFLINE=1 BOOKX_DICT_AUTO=off BOOKX_UPDATE_AUTO=off
# a native Windows program does not understand MSYS paths (/d/a/...) inside a script text: give it C:/... ones
NATIVE_OUT=$OUT
command -v cygpath >/dev/null && NATIVE_OUT=$(cygpath -m "$OUT")
# No sleeps: `until:` waits for a state (with a timeout), and `quit` waits until the reader has handled the
# commands queued before it (docs/port-tests.md). `window` = the main window is on screen, `page-ready` = the
# reader has laid out a page with text.
export BOOKX_DEV_SCRIPT="until:window:60000,read:1,until:page-ready:60000,reader:dump,reader:columns,reader:page-text,reader:ui-shot:$NATIVE_OUT/reader.png,shot:$NATIVE_OUT/window.png,quit"
LIMIT=${GUI_TIMEOUT:-120}

# one run of the GUI; the logs of attempt N are gui.err / gui.out (N=1) or gui-N.err / gui-N.out
run_gui() {
    local suffix=$1
    rm -f "$OUT/reader.png" "$OUT/window.png"
    "$BIN" >"$OUT/gui$suffix.out" 2>"$OUT/gui$suffix.err" &
    PID=$!
    for _ in $(seq 1 "$LIMIT"); do
        kill -0 "$PID" 2>/dev/null || break
        sleep 1
    done
    if kill -0 "$PID" 2>/dev/null; then
        echo "the GUI was still running after ${LIMIT}s, killing it"
        kill "$PID" 2>/dev/null
        sleep 2
        kill -9 "$PID" 2>/dev/null
        TIMEOUT=1
    else
        TIMEOUT=0
    fi
    wait "$PID" 2>/dev/null
    RC=$?
    echo "GUI exit code $RC"
}
gui_ok() { # the three things a good run shows, in the logs of the attempt with this suffix
    [ "$TIMEOUT" -eq 0 ] &&
        grep -q "^columns:" "$OUT/gui$1.err" "$OUT/gui$1.out" 2>/dev/null &&
        grep -q "Paragraph 1 of chapter 1" "$OUT/gui$1.err" "$OUT/gui$1.out" 2>/dev/null &&
        [ -s "$OUT/reader.png" ]
}

# every step waits for a state, so a failed run is not startup jitter: no retry. A second attempt (fresh profile,
# both logs kept) is made only when GUI_RETRY=1, for a machine that is known to be flaky in some other way.
run_gui ""
SUFFIX=""
if ! gui_ok "" && [ "${GUI_RETRY:-0}" = 1 ]; then
    echo "first GUI run failed, retrying once with a fresh profile (logs: gui.err and gui-2.err)"
    rm -rf "$W/lib" "$W/cfg" "$W/cache" "$W/state"
    mkdir -p "$W/cfg" "$W/cache" "$W/state"
    "$CLI" --library "$W/lib" library add "$W/src/book.md" >/dev/null 2>&1
    run_gui "-2"
    SUFFIX="-2"
fi
[ "$TIMEOUT" -eq 0 ]
check "the GUI ran the script and quit by itself" $?
grep -q "^columns:" "$OUT/gui$SUFFIX.err" "$OUT/gui$SUFFIX.out" 2>/dev/null
check "the reader opened the book and laid out a page (columns line)" $?
grep -q "Paragraph 1 of chapter 1" "$OUT/gui$SUFFIX.err" "$OUT/gui$SUFFIX.out" 2>/dev/null
check "the page text of the book is on screen" $?
[ -s "$OUT/reader.png" ]
rc=$?
SHOT_BYTES=$(wc -c <"$OUT/reader.png" 2>/dev/null || echo 0)
check "a screenshot of the reader was written (${SHOT_BYTES} bytes)" $rc
if [ "$FAILS" -ne 0 ]; then
    # the whole log of every attempt, so the next failure can be read without a rerun
    for f in "$OUT"/gui*.err "$OUT"/gui*.out; do
        [ -e "$f" ] && { echo "--- $(basename "$f") ($(wc -l <"$f") lines)"; cat "$f"; }
    done
else
    echo "--- last lines of the GUI log"
    tail -n 25 "$OUT/gui$SUFFIX.err"
fi
exit "$FAILS"

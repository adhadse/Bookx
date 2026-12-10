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

# the GUI. Own config, cache and library so nothing of the runner's profile matters; passwords never leave memory
export BOOKX_SECRETS=memory
export BOOKX_LIBRARY=$W/lib
export XDG_CONFIG_HOME=$W/cfg XDG_CACHE_HOME=$W/cache XDG_STATE_HOME=$W/state
export BOOKX_OFFLINE=1 BOOKX_DICT_AUTO=off
# a native Windows program does not understand MSYS paths (/d/a/...) inside a script text: give it C:/... ones
NATIVE_OUT=$OUT
command -v cygpath >/dev/null && NATIVE_OUT=$(cygpath -m "$OUT")
export BOOKX_DEV_SCRIPT="wait:2000,read:1,wait:4000,reader:dump,reader:columns,reader:page-text,reader:ui-shot:$NATIVE_OUT/reader.png,shot:$NATIVE_OUT/window.png,quit"
LIMIT=${GUI_TIMEOUT:-120}
"$BIN" >"$OUT/gui.out" 2>"$OUT/gui.err" &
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
[ "$TIMEOUT" -eq 0 ]
check "the GUI ran the script and quit by itself" $?
grep -q "^columns:" "$OUT/gui.err" "$OUT/gui.out" 2>/dev/null
check "the reader opened the book and laid out a page (columns line)" $?
grep -q "Paragraph 1 of chapter 1" "$OUT/gui.err" "$OUT/gui.out" 2>/dev/null
check "the page text of the book is on screen" $?
[ -s "$OUT/reader.png" ]
rc=$?
SHOT_BYTES=$(wc -c <"$OUT/reader.png" 2>/dev/null || echo 0)
check "a screenshot of the reader was written (${SHOT_BYTES} bytes)" $rc
echo "--- last lines of the GUI log"
tail -n 25 "$OUT/gui.err"
exit "$FAILS"

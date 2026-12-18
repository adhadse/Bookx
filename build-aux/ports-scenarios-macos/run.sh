#!/bin/bash
# The macOS scenarios: run on a Mac (the bundle from the ports workflow, `bookx-macos-arm64`), never needs Homebrew.
#
#   build-aux/ports-scenarios-macos/run.sh /path/to/Bookx.app /path/to/workdir [--only NAME] [--no-gui] [--no-open]
#
# Everything the app writes goes below WORKDIR (HOME, XDG_*, TMPDIR and BOOKX_LIBRARY point there, passwords stay in
# memory: BOOKX_SECRETS=memory), so it is safe on a person's own Mac (docs/port-macos-real.md). No synthetic input:
# the GUI is driven by the dev hooks (BOOKX_DEV_SCRIPT, _developer/docs.md) and every process started here is stopped
# by its own pid. Works with the bash 3.2 that macOS ships.
#
# Parts: A the bundle itself, B the command line tool, C one GUI launch per `*.scn` file (format below), D the
# library lock (second instance, kill -9, takeover), E a file opened through Launch Services (`open -a`, once).
#
# *.scn: lines `key=value`
#   WAIT_SCALE=N in the environment multiplies every wait (a slow machine, a virtual machine); GSK_RENDERER=cairo too there
#   script=   BOOKX_DEV_SCRIPT (`@W@` = the scenario's output folder)     lib=none|fresh|persist (a copy of the sample library)
#             `empty` = a new empty library (the script imports `@S@/ui` itself)  `@S@` in a script = the sample folder
#   pre=      shell run before the launch with $CLI, $S (samples), $LIBDIR and $D (output folder) set (repeatable): seeds the library
#   env=      NAME=VALUE (repeatable; `@W@`, `@S@` are replaced)           timeout=SECONDS (default 60)
#   ok=       description|REGEX that must match the app's output           no=  description|REGEX that must not match
set -u
APP=${1:?usage: run.sh Bookx.app WORKDIR [--only NAME] [--no-gui] [--no-open]}
W=${2:?workdir}
shift 2
ONLY=""
GUI=1
OPEN=1
while [ $# -gt 0 ]; do
    case $1 in
    --only) ONLY=$2; shift ;;
    --no-gui) GUI=0 ;;
    --no-open) OPEN=0 ;;
    esac
    shift
done
HERE=$(cd "$(dirname "$0")" && pwd)
APP=$(cd "$APP" && pwd)
mkdir -p "$W"
W=$(cd "$W" && pwd)
C=$APP/Contents
B=$C/MacOS
CLI=$B/bookx-cli
FAILS=0
check() { # check "what" exit-code
    if [ "$2" -eq 0 ]; then echo "ok   $1"; else echo "FAIL $1"; FAILS=$((FAILS + 1)); fi
}
info() { echo "     $*"; }

export REAL_HOME=$HOME
export HOME=$W/home XDG_CONFIG_HOME=$W/xdg/config XDG_CACHE_HOME=$W/xdg/cache XDG_STATE_HOME=$W/xdg/state XDG_DATA_HOME=$W/xdg/data
export TMPDIR=$W/tmp BOOKX_TTS_DIR=$W/tts
export BOOKX_SECRETS=memory BOOKX_NO_MPRIS=1 BOOKX_OFFLINE=1 BOOKX_DICT_AUTO=off BOOKX_UPDATE_AUTO=off BOOKX_LANG=en
mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_DATA_HOME" "$TMPDIR" "$W/out"
S="$W/sample dir ü"
[ -d "$S" ] || python3 "$HERE/make-samples.py" "$S"
PRISTINE=$W/lib-pristine
if [ ! -d "$PRISTINE" ]; then
    mkdir -p "$PRISTINE"
    for f in "Café ñoño 日本語 ☕ book.epub" case-collision.epub "Comic Ünï.cbz" tale.fb2 plain.md; do
        "$CLI" --library "$PRISTINE" library add "$S/$f" >/dev/null 2>&1
    done
fi
marker=$W/.marker
[ -f "$marker" ] || touch "$marker"

if [ -z "$ONLY" ] || [ "$ONLY" = bundle ] || [ "$ONLY" = cli ]; then   # parts A and B (--only NAME skips them for a GUI scenario)
    # ---------------------------------------------------------------- A: the bundle
    echo "== A: the bundle"
    codesign --verify --deep --strict "$APP" >"$W/out/codesign.txt" 2>&1
    [ $? -eq 0 ] && [ ! -s "$W/out/codesign.txt" ]
    rc=$?
    check "codesign --verify --deep --strict passes and says nothing ($(tr '\n' ' ' <"$W/out/codesign.txt" | cut -c1-120))" $rc
    n=$(find "$C" -type l | wc -l | tr -d ' ')
    [ "$n" -eq 0 ]
    check "the bundle has no symbolic links (a link into the Homebrew Cellar dangles on every other Mac; found $n)" $?
    bad=0
    while IFS= read -r f; do
        ids=$(otool -D "$f" 2>/dev/null | tail -n +2)
        leak=$(otool -L "$f" 2>/dev/null | awk 'NR > 1 && $1 !~ /^(@executable_path\/|\/usr\/lib\/|\/System\/)/ { print $1 }' | grep -v -x -F "$ids")
        if [ -n "$leak" ]; then echo "     $f needs $leak"; bad=1; fi
    done < <(find "$C/MacOS" "$C/Frameworks" "$C/Resources/lib" -type f \( -perm -u+x -o -name '*.dylib' -o -name '*.so' \))
    [ "$bad" -eq 0 ]
    check "no library refers to a path outside the bundle (no /opt/homebrew)" $?
    missing=0
    while IFS= read -r f; do
        for dep in $(otool -L "$f" 2>/dev/null | awk 'NR > 1 && /@executable_path\// { print $1 }'); do
            [ -e "$C/MacOS/${dep#@executable_path/}" ] || { echo "     $f needs $dep"; missing=1; }
        done
    done < <(find "$C/MacOS" "$C/Frameworks" "$C/Resources/lib" -type f \( -perm -u+x -o -name '*.dylib' -o -name '*.so' \))
    [ "$missing" -eq 0 ]
    check "every @executable_path reference resolves inside the bundle" $?
    file "$B/bookx-bin" | grep -q arm64
    rc=$?
    check "bookx-bin is arm64 ($(uname -m) host)" $rc
    plutil -lint "$C/Info.plist" >/dev/null 2>&1
    check "Info.plist is a valid property list" $?
    grep -q 'org.idpf.epub-container' "$C/Info.plist" && grep -q 'com.adhadse.bookx.azw3' "$C/Info.plist" && grep -q CFBundleURLSchemes "$C/Info.plist"
    check "Info.plist declares the document types and the bookx:// scheme" $?
    min=$(plutil -extract LSMinimumSystemVersion raw "$C/Info.plist" 2>/dev/null)
    info "LSMinimumSystemVersion $min, this Mac $(sw_vers -productVersion)"
    grep -c '^"@executable_path/' "$C/Resources/lib/gdk-pixbuf-2.0/loaders.cache" | grep -qv '^0$'
    check "the gdk-pixbuf loader cache lists loaders" $?
    [ -f "$C/Resources/share/icons/Adwaita/index.theme" ] && [ -f "$C/Resources/share/glib-2.0/schemas/gschemas.compiled" ] && [ -f "$C/Resources/share/gtksourceview-5/language-specs/language2.rng" ]
    check "the icon theme, the compiled schemas and the GtkSourceView data are present (readable files)" $?
    ESPEAK_DATA_PATH=$C/Resources/share/espeak-ng-data "$B/espeak-ng" -q -x "hello world" >"$W/out/espeak.txt" 2>&1
    grep -q 'h@l' "$W/out/espeak.txt" && ! grep -q 'Error processing' "$W/out/espeak.txt"
    rc=$?
    check "the bundled espeak-ng turns text into phonemes with the bundled data ($(head -c 60 "$W/out/espeak.txt" | tr '\n' ' '))" $rc

    # ---------------------------------------------------------------- B: the command line tool
    echo "== B: bookx-cli"
    "$CLI" --version >"$W/out/version.txt" 2>&1
    rc=$?
    check "bookx-cli --version ($(cat "$W/out/version.txt"))" $rc
    L=$W/lib-cli
    rm -rf "$L"
    mkdir -p "$L"
    for f in "Café ñoño 日本語 ☕ book.epub" case-collision.epub "Comic Ünï.cbz" tale.fb2 plain.md; do
        "$CLI" --library "$L" library add "$S/$f" >"$W/out/add.txt" 2>&1
        rc=$?
        check "library add: $f ($(tail -1 "$W/out/add.txt"))" $rc
    done
    "$CLI" --library "$L" library list | grep -q "Café ñoño 日本語  —  Zoë Müller"
    check "the Unicode title and author come back from the catalogue unchanged" $?
    "$CLI" --library "$L" library check 2>&1 | grep -q ", 0 problem(s)"
    check "library check: no problems" $?
    "$CLI" --library "$L" search 'title:Tale' 2>&1 | grep -q 'FB2 Tale'
    check "search finds a book by title" $?
    for t in out.kepub.epub out.azw3 out.mobi out.fb2 out.docx out.txt; do
        "$CLI" convert "$S/Café ñoño 日本語 ☕ book.epub" "$W/$t" >/dev/null 2>&1 && [ -s "$W/$t" ]
        check "convert EPUB -> $t" $?
    done
    "$CLI" convert "$W/out.azw3" "$W/back.epub" >/dev/null 2>&1 && [ -s "$W/back.epub" ]
    check "convert AZW3 -> EPUB (round trip)" $?
    "$CLI" convert "$S/Comic Ünï.cbz" "$W/comic.epub" >/dev/null 2>&1 && [ -s "$W/comic.epub" ]
    check "convert CBZ -> EPUB" $?
    "$CLI" inspect "$S/case-collision.epub" 2>&1 | grep -q 'Spine: *2 documents'
    check "inspect reads an EPUB whose entries differ only in case (both chapters)" $?
    rm -rf "$W/bk" "$W/restored"
    mkdir -p "$W/bk"
    "$CLI" backup run --library "$L" --to "$W/bk" >/dev/null 2>&1
    check "backup run to a folder" $?
    "$CLI" backup verify --library "$L" --to "$W/bk" --deep 2>&1 | grep -q 'all good'
    check "backup verify --deep" $?
    "$CLI" backup restore --library "$L" --to "$W/bk" --into "$W/restored" >/dev/null 2>&1 && "$CLI" --library "$W/restored" library check 2>&1 | grep -q ", 0 problem(s)"
    check "backup restore into a new library, which checks clean" $?
    mkdir -p "$W/bk-enc"
    BOOKX_BACKUP_PASSPHRASE=pass-phrase-1 "$CLI" backup run --library "$L" --to "$W/bk-enc" --encrypt >/dev/null 2>&1 && BOOKX_BACKUP_PASSPHRASE=pass-phrase-1 "$CLI" backup verify --library "$L" --to "$W/bk-enc" >/dev/null 2>&1
    check "encrypted backup and verify with the passphrase" $?
    rm -rf "$W/calibre" "$W/lib-cal"
    mkdir -p "$W/calibre" "$W/lib-cal"
    "$CLI" library --library "$L" export-calibre "$W/calibre" >/dev/null 2>&1 && "$CLI" library --library "$W/lib-cal" import-calibre "$W/calibre" 2>&1 | grep -q 'book(s) imported'
    check "Calibre library: export, then import into another library" $?
    # a WebDAV destination: the test server of the UI tests (Python, standard library)
    rm -rf "$W/webdav.port" "$W/webdav"
    python3 "$HERE/../fake-webdav.py" "$W/webdav.port" "$W/webdav" bk:pw >/dev/null 2>&1 &
    DAV=$!
    for _ in $(seq 1 40); do [ -s "$W/webdav.port" ] && break; sleep 0.5; done
    PORT=$(cat "$W/webdav.port" 2>/dev/null)
    BOOKX_WEBDAV_PASSWORD=pw "$CLI" backup run --library "$L" --to "http://127.0.0.1:$PORT/" --user bk >/dev/null 2>&1 && rm -rf "$W/restored2" && BOOKX_WEBDAV_PASSWORD=pw "$CLI" backup restore --library "$L" --to "http://127.0.0.1:$PORT/" --user bk --into "$W/restored2" >/dev/null 2>&1 && [ -f "$W/restored2/bookx-library.db" ]
    check "WebDAV backup and restore against a local test server" $?
    kill "$DAV" 2>/dev/null
    wait "$DAV" 2>/dev/null
    # the content server: OPDS with a login, and the Audiobookshelf-compatible API, on loopback
    SP=$((20000 + $$ % 20000))
    "$CLI" serve --library "$L" --bind 127.0.0.1 --port $SP --user t:pw123 --abs >"$W/out/serve.txt" 2>&1 &
    SRV=$!
    sleep 3
    [ "$(curl -s -m 5 -o /dev/null -w '%{http_code}' "http://127.0.0.1:$SP/opds")" = 401 ]
    check "the content server refuses OPDS without a login" $?
    curl -s -m 5 -u t:pw123 "http://127.0.0.1:$SP/opds" | grep -q '<feed'
    check "the content server answers OPDS with the login" $?
    curl -s -m 5 -u t:pw123 -o "$W/dl.epub" "http://127.0.0.1:$SP/download/1.epub" && python3 -c "import sys,zipfile;zipfile.ZipFile(sys.argv[1]).testzip()" "$W/dl.epub"
    check "a book downloads as a valid EPUB" $?
    curl -s -m 5 -X POST -H 'Content-Type: application/json' -d '{"username":"t","password":"pw123"}' "http://127.0.0.1:$SP/login" | grep -q 'serverSettings'
    check "the Audiobookshelf-compatible login answers" $?
    kill "$SRV" 2>/dev/null
    wait "$SRV" 2>/dev/null
    "$CLI" audio-check --seconds 1 >"$W/out/audio-virtual.txt" 2>&1
    rc=$?
    check "audio: read aloud and the audiobook player into the virtual device ($(grep -c '^ok' "$W/out/audio-virtual.txt") checks ok)" $rc
    "$CLI" audio-check --no-device --seconds 1 >"$W/out/audio-none.txt" 2>&1
    check "audio: a missing device is reported, not a crash" $?
    if [ "${NET:-1}" != 0 ]; then
        "$CLI" audio-check --seconds 1 --runtime "$W/ort" >"$W/out/ort.txt" 2>&1
        rc=$?
        check "ONNX Runtime downloads, matches its hash and loads ($(grep 'onnxruntime:' "$W/out/ort.txt" | head -1 | sed 's/^ *//'))" $rc
    fi
fi

# ---------------------------------------------------------------- C: the GUI, one launch per .scn
# the regular expressions run in a UTF-8 locale (`.` is one character, not one byte: the quotes are curly)
# `no=` checks ignore one upstream message: GTK's macOS backend asserts `gdk_surface_thaw_updates: update_freeze_count > 0` now and
# then when a window is shown or closed (docs/port-macos-real.md section 4); every other CRITICAL still fails the check.
run_gui() { # run_gui NAME SCRIPT LIB TIMEOUT PRE-COMMANDS-FILE [ENV...]; output in $W/out/NAME/{err,out}.txt
    local name=$1 script=$2 lib=$3 limit=$4 pre=$5
    shift 5
    local d=$W/out/$name
    mkdir -p "$d"
    script=${script//@W@/$d}
    script=${script//@S@/$S}
    # a slow machine (a virtual machine) scales every wait: WAIT_SCALE=2
    [ "${WAIT_SCALE:-1}" != 1 ] && script=$(printf '%s' "$script" | WS=$WAIT_SCALE perl -pe 's/wait:(\d+)/"wait:" . int($1 * $ENV{WS})/ge')
    # the last commands print after a short delay: do not quit on their heels
    case $script in *,quit) script=${script%quit}wait:1000,quit ;; esac
    local libdir=$W/lib-none
    case $lib in
    fresh) libdir=$W/lib-$name; rm -rf "$libdir"; cp -R "$PRISTINE" "$libdir" ;;
    persist) libdir=$W/lib-persist; [ -d "$libdir" ] || cp -R "$PRISTINE" "$libdir" ;;
    none) libdir=$W/lib-none; mkdir -p "$libdir" ;;
    empty) libdir=$W/lib-$name; rm -rf "$libdir"; mkdir -p "$libdir" ;;
    esac
    if [ -s "$pre" ]; then (export CLI S HERE LIBDIR=$libdir D=$d; . "$pre") >"$d/pre.txt" 2>&1; fi
    : >"$d/err.txt"
    (
        for e in "$@"; do e=${e//@W@/$d}; export "${e//@S@/$S}"; done
        # every scenario has its own settings, caches and state (a language chosen in one must not reach the next);
        # only `lib=persist` shares them, because the restart scenario needs what the first one left
        if [ "$lib" != persist ]; then
            export HOME=$W/h/$name XDG_CONFIG_HOME=$W/h/$name/xdg/config XDG_CACHE_HOME=$W/h/$name/xdg/cache XDG_STATE_HOME=$W/h/$name/xdg/state XDG_DATA_HOME=$W/h/$name/xdg/data TMPDIR=$W/h/$name/tmp
            rm -rf "$W/h/$name"
            mkdir -p "$HOME" "$XDG_CONFIG_HOME" "$XDG_CACHE_HOME" "$XDG_STATE_HOME" "$XDG_DATA_HOME" "$TMPDIR"
        fi
        export BOOKX_LIBRARY=$libdir BOOKX_SIZE=1100x760 BOOKX_DEV_SCRIPT="$script"
        exec "$B/bookx" >"$d/out.txt" 2>"$d/err.txt"
    ) &
    local pid=$!
    local i=0
    while kill -0 "$pid" 2>/dev/null && [ $i -lt "$limit" ]; do sleep 1; i=$((i + 1)); done
    if kill -0 "$pid" 2>/dev/null; then
        echo "     $name: still running after ${limit}s, stopping pid $pid"
        kill "$pid" 2>/dev/null
        sleep 2
        kill -9 "$pid" 2>/dev/null
        TIMED_OUT=1
    else
        TIMED_OUT=0
    fi
    wait "$pid" 2>/dev/null
    LAST_WALL=$i
}

if [ "$GUI" = 1 ]; then
    echo "== C: GUI scenarios (dev hooks, one launch each)"
    for f in "$HERE"/*.scn; do
        name=$(basename "$f" .scn)
        [ -n "$ONLY" ] && [ "$ONLY" != "$name" ] && continue
        script=""; lib=fresh; limit=60; envs=(); oks=(); nos=(); : >"$W/pre-$name.sh"
        while IFS= read -r line; do
            case $line in
            '#'* | '') ;;
            script=*) script=${line#script=} ;;
            lib=*) lib=${line#lib=} ;;
            timeout=*) limit=${line#timeout=} ;;
            env=*) envs+=("${line#env=}") ;;
            pre=*) printf '%s\n' "${line#pre=}" >>"$W/pre-$name.sh" ;;
            ok=*) oks+=("${line#ok=}") ;;
            no=*) nos+=("${line#no=}") ;;
            esac
        done <"$f"
        run_gui "$name" "$script" "$lib" "$limit" "$W/pre-$name.sh" ${envs[@]+"${envs[@]}"}
        check "$name: the script ran to its end and the app quit by itself (${LAST_WALL}s)" $TIMED_OUT
        for o in ${oks[@]+"${oks[@]}"}; do
            LC_ALL=en_US.UTF-8 grep -E -q -- "${o#*|}" "$W/out/$name/err.txt"
            check "$name: ${o%%|*}" $?
        done
        for o in ${nos[@]+"${nos[@]}"}; do
            ! grep -v -F 'gdk_surface_thaw_updates' "$W/out/$name/err.txt" | LC_ALL=en_US.UTF-8 grep -E -q -- "${o#*|}"
            check "$name: ${o%%|*}" $?
        done
    done

    # ------------------------------------------------------------ D: the library lock
    if [ -z "$ONLY" ] || [ "$ONLY" = lock ]; then
        echo "== D: library lock"
        LK=$W/lib-lock
        rm -rf "$LK"
        mkdir -p "$LK" "$W/out/lock"
        (export BOOKX_LIBRARY=$LK BOOKX_DEV_SCRIPT="wait:40000,quit"; exec "$B/bookx" >/dev/null 2>&1) &
        A=$!
        sleep 5
        grep -q '"flock":true' "$LK/.bookx-lock" 2>/dev/null
        check "the first instance holds the library lock (flock)" $?
        (export BOOKX_LIBRARY=$LK BOOKX_DEV_SCRIPT="wait:5000,library:dump,wait:1000,quit"; exec "$B/bookx" >/dev/null 2>"$W/out/lock/b.txt") &
        Bp=$!
        for _ in $(seq 1 30); do kill -0 "$Bp" 2>/dev/null || break; sleep 1; done
        kill -0 "$Bp" 2>/dev/null && { kill -9 "$Bp"; }
        wait "$Bp" 2>/dev/null
        grep -q 'readonly_banner: revealed=true title=This library is open read-only' "$W/out/lock/b.txt"
        check "a second instance opens read-only and says who has the library" $?
        kill -9 "$A" 2>/dev/null
        wait "$A" 2>/dev/null
        sleep 1
        (export BOOKX_LIBRARY=$LK BOOKX_DEV_SCRIPT="wait:5000,library:dump,wait:1000,quit"; exec "$B/bookx" >/dev/null 2>"$W/out/lock/c.txt") &
        Cp=$!
        for _ in $(seq 1 30); do kill -0 "$Cp" 2>/dev/null || break; sleep 1; done
        kill -0 "$Cp" 2>/dev/null && { kill -9 "$Cp"; }
        wait "$Cp" 2>/dev/null
        grep -q 'readonly_banner: revealed=false' "$W/out/lock/c.txt"
        check "after kill -9 of the first instance the next one takes the lock over (no stale lock)" $?
    fi

    # ------------------------------------------------------------ E: a file opened through Launch Services
    if [ "$OPEN" = 1 ] && { [ -z "$ONLY" ] || [ "$ONLY" = open ]; }; then
        echo "== E: open -a with a path with spaces and non-ASCII characters"
        OL=$W/lib-open
        rm -rf "$OL"
        mkdir -p "$OL" "$W/out/open"
        open -n -a "$APP" --stdout "$W/out/open/out.txt" --stderr "$W/out/open/err.txt" \
            --env HOME="$HOME" --env XDG_CONFIG_HOME="$XDG_CONFIG_HOME" --env XDG_CACHE_HOME="$XDG_CACHE_HOME" --env XDG_STATE_HOME="$XDG_STATE_HOME" \
            --env XDG_DATA_HOME="$XDG_DATA_HOME" --env TMPDIR="$TMPDIR" --env BOOKX_SECRETS=memory --env BOOKX_NO_MPRIS=1 --env BOOKX_OFFLINE=1 \
            ${GSK_RENDERER:+--env GSK_RENDERER=$GSK_RENDERER} --env BOOKX_LIBRARY="$OL" --env BOOKX_LANG=en --env "BOOKX_DEV_SCRIPT=wait:${OPEN_WAIT:-9000},library:visible,wait:1000,quit" \
            "$S/Café ñoño 日本語 ☕ book.epub"
        for i in $(seq 1 60); do
            P=$(pgrep -f "$B/bookx-bin" | head -1)
            [ -z "$P" ] && [ "$i" -gt 3 ] && break
            sleep 1
        done
        P=$(pgrep -f "$B/bookx-bin" | head -1)
        [ -n "$P" ] && { kill "$P"; sleep 2; kill -9 "$P" 2>/dev/null; }
        grep -q '^visible: 1 ' "$W/out/open/err.txt"
        check "Finder's open document (HANDLES_OPEN): the book with a spaced non-ASCII path arrived in the library" $?
    fi
fi

# ---------------------------------------------------------------- F: where the app keeps its state
if [ "$GUI" = 1 ] && { [ -z "$ONLY" ] || [ "$ONLY" = profile ]; }; then
    echo "== F: profile folders and the local log"
    CFGF=$(find "$W/home" "$W/xdg" "$W/h" -name config.json -path '*ookx*' 2>/dev/null | head -1)
    [ -n "$CFGF" ] && [ -s "$CFGF" ]
    rc=$?
    check "the settings are written below the redirected home, not in the real ~/Library ($(echo "$CFGF" | sed "s#^$W/##"))" $rc
    LOGF=$(find "$W/home" "$W/xdg" "$W/h" -name bookx.log 2>/dev/null | head -1)
    [ -n "$LOGF" ] && [ -s "$LOGF" ]
    rc=$?
    check "the local log is written below the redirected home ($(echo "$LOGF" | sed "s#^$W/##"))" $rc
    if [ -n "$LOGF" ]; then
        [ "$(stat -f %Lp "$LOGF" 2>/dev/null || stat -c %a "$LOGF")" = 600 ] && [ "$(stat -f %Lp "$(dirname "$LOGF")" 2>/dev/null || stat -c %a "$(dirname "$LOGF")")" = 700 ]
        check "the log file is 0600 in a 0700 folder" $?
        ! grep -q -F "$HOME" "$LOGF"
        check "the log holds no path below the home folder (scrubbed)" $?
    fi
    find "$W/home" "$W/xdg" "$W/h" -type f -path '*ache*' 2>/dev/null | grep -q .
    check "caches are written below the redirected home" $?
fi

# ---------------------------------------------------------------- leaks
echo "== files outside the work folder"
# GTK itself writes one key (NSTreatUnknownArgumentsAsOpen) to ~/Library/Preferences/com.adhadse.Bookx.plist whatever HOME says:
# CFPreferences does not follow HOME. It is reported, not counted; `defaults delete com.adhadse.Bookx` removes it.
[ -f "$REAL_HOME/Library/Preferences/com.adhadse.Bookx.plist" ] && info "known: $REAL_HOME/Library/Preferences/com.adhadse.Bookx.plist (GTK's NSUserDefaults; remove with defaults delete com.adhadse.Bookx)"
leaks=$(find "$REAL_HOME/Library/Preferences" "$REAL_HOME/Library/Application Support" "$REAL_HOME/Library/Caches" "$REAL_HOME/Library/Saved Application State" \
    "$REAL_HOME/Library/HTTPStorages" "$REAL_HOME/Library/Logs" -maxdepth 2 -newer "$marker" \( -iname '*bookx*' -o -iname '*adhadse.bookx*' \) ! -name com.adhadse.Bookx.plist 2>/dev/null | head -5)
[ -z "$leaks" ]
check "no other Bookx file appeared in ~/Library ($leaks)" $?
echo "failures: $FAILS"
exit "$FAILS"

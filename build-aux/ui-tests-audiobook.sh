# Scenarios of audiobooks (docs/pain-points-ebook-managers.md PP-G-25). Sourced by ui-tests.sh (uses its
# `scenario`, `check`, `has`, $ROOT, $CLI, $HERE).
#
# The audio of these scenarios is generated here (silent 8 kHz WAV parts and the tiny M4B of the crate's
# fixtures: no copyrighted audio) and played through BOOKX_AUDIO_SINK=null:20, a sink that plays nothing but
# takes a twentieth of the time the audio would take, so a minute of book plays in three seconds. The
# libraries of the scenarios hold two books (ids 1 and 2), so the first audiobook is id 3.
# Dev commands: `audio:add=PATH`, `audio:open=ID`, `audio:close`, `audio:stats`, and for the open player
# `audio:play|pause|toggle|skip=SECONDS|seek=MS|chapter=N|next|prev|speed=X|volume=X|sleep=MINUTES|sleep=chapter|
# sleep-secs=N|bookmark=NOTE|gobookmark=N|rmbookmark=N|undo|dump`; `library:audiobadges`.

export BOOKX_AUDIO_SINK=null:20

AUD="$ROOT/audio"
mkdir -p "$AUD/Tale"
python3 - "$AUD" <<'PY'
import math, os, struct, sys, wave, zipfile
root = sys.argv[1]
def wav(path, secs, hz=0):
    with wave.open(path, "wb") as w:
        w.setnchannels(1); w.setsampwidth(2); w.setframerate(8000)
        n = int(8000 * secs)
        w.writeframes(b"".join(struct.pack("<h", int(3000 * math.sin(i / 8000 * hz * 6.2832)) if hz else 0) for i in range(n)))
for name, secs, hz in (("01 - The Gate.wav", 20, 220), ("02 - The Road.wav", 30, 330), ("03 - The End.wav", 10, 440)):
    wav(os.path.join(root, "Tale", name), secs, hz)
with zipfile.ZipFile(os.path.join(root, "zipped.zip"), "w", zipfile.ZIP_STORED) as z:
    for name in sorted(os.listdir(os.path.join(root, "Tale"))):
        z.write(os.path.join(root, "Tale", name), "Zipped Tale/" + name)
PY
cp "$HERE/../crates/bookx-audio/tests/fixtures/tiny.m4b" "$AUD/Big Book.m4b"
cp "$HERE/../crates/bookx-audio/tests/fixtures/tiny.opus" "$AUD/Only Opus.opus"

# the catalogue's view of one book: `audio_book <json> <id> <expression on b>`
audio_book() { python3 -c 'import json,sys; b=[x for x in json.loads(sys.argv[1])["books"] if x["id"]==int(sys.argv[2])][0]; sys.exit(0 if eval(sys.argv[3]) else 1)' "$1" "$2" "$3"; }

scenario audio_import "audio:add=$AUD/Tale,audio:add=$AUD/Big Book.m4b,audio:add=$AUD/zipped.zip,wait:600,library:audiobadges,quit" '
    has "^audio: added id=3"; check "a folder of parts is imported as an audiobook" $?
    has "^audio: added id=4"; check "a single M4B is imported" $?
    has "^audio: added id=5"; check "a zip of parts is imported" $?
    audio_book "$LIB" 3 "b[\"meta\"][\"title\"]==\"Tale\" and \"Audiobook\" in b[\"meta\"][\"tags\"]"; check "the book is named after its folder and tagged Audiobook" $?
    audio_book "$LIB" 3 "any(r[\"kind\"]==\"audiobook\" for r in b[\"resources\"]) and any(f[\"format\"]==\"wav\" for f in b[\"formats\"])"; check "the audio is linked and its format is listed (format:wav finds it)" $?
    audio_book "$LIB" 4 "b[\"meta\"][\"title\"]==\"Tiny Tale\" and b[\"meta\"][\"authors\"]==[\"Ann Author\"] and any(f[\"format\"]==\"m4b\" for f in b[\"formats\"])"; check "the M4B tags give title, author and the m4b format" $?
    audio_book "$LIB" 5 "b[\"meta\"][\"title\"]==\"zipped\""; check "a zip is named after the zip when its tags say nothing" $?
    has "^audiobadges: visible=[3-9] sidebar_row=true"; check "the covers show the audiobook badge and the sidebar has the Audiobooks entry" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_filters "audio:add=$AUD/Tale,audio:add=$AUD/Big Book.m4b,wait:400,library:search=format:m4b,wait:500,library:dump,library:search=audiobook:yes,wait:500,library:dump,library:search=,quit" '
    L=$(grep -E "^title:" <<<"$OUT")
    grep -q "^title: Search results | 1 of 4 books" <<<"$L"; check "format:m4b finds the audiobook by its format" $?
    grep -q "^title: Search results | 2 of 4 books" <<<"$L"; check "audiobook:yes finds both audiobooks and not the e-books" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_player "audio:add=$AUD/Tale,audio:open=3,wait:600,audio:dump,audio:play,wait:900,audio:pause,wait:300,audio:dump,audio:seek=25000,audio:dump,audio:next,audio:dump,audio:prev,audio:dump,audio:chapter=0,audio:skip=30,audio:dump,audio:skip=-15,audio:dump,quit" '
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "state=Paused pos=0 chapter=1/3 .*total=60000"; check "the player opens paused at the start of a three chapter, one minute book" $?
    sed -n 2p <<<"$A" | grep -Eq "state=Paused pos=[1-9][0-9]{3,}"; check "playing moves the position and pause stops it" $?
    sed -n 3p <<<"$A" | grep -q "pos=25000 chapter=2/3"; check "seeking lands in the second chapter" $?
    sed -n 4p <<<"$A" | grep -q "pos=50000 chapter=3/3"; check "next chapter goes to the start of the third" $?
    sed -n 5p <<<"$A" | grep -q "pos=20000 chapter=2/3"; check "previous chapter at the start of a chapter goes back one" $?
    sed -n 6p <<<"$A" | grep -q "pos=30000 chapter=2/3"; check "forward 30 seconds" $?
    sed -n 7p <<<"$A" | grep -q "pos=15000 chapter=1/3"; check "back 15 seconds crosses into the chapter before" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_speed "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:seek=30000,audio:dump,audio:speed=2,audio:dump,audio:speed=9,audio:dump,audio:speed=0.1,audio:dump,audio:play,wait:300,audio:speed=1.25,wait:400,audio:pause,audio:dump,quit" '
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "speed=1 .*progress=\"50 % · 1 min left\""; check "the progress line shows percent and time left at normal speed" $?
    sed -n 2p <<<"$A" | grep -q "speed=2 "; check "speed 2x" $?
    sed -n 3p <<<"$A" | grep -q "speed=3 "; check "speeds above 3x are held at 3x" $?
    sed -n 4p <<<"$A" | grep -q "speed=0.5 "; check "speeds below 0.5x are held at 0.5x" $?
    sed -n 5p <<<"$A" | grep -q "speed=1.25 .*error=$"; check "the speed changes while playing without an error" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_sleep "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:sleep=chapter,audio:dump,audio:play,wait:2200,audio:dump,audio:seek=0,audio:sleep-secs=1,audio:play,wait:2500,audio:dump,quit" '
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "sleep=chapter"; check "the end-of-chapter sleep timer is set" $?
    sed -n 2p <<<"$A" | grep -q "state=Paused pos=20000 chapter=2/3 .*sleep=off"; check "it stops exactly at the end of the chapter and switches itself off" $?
    sed -n 3p <<<"$A" | grep -Eq "state=Paused pos=[0-9]+ .*sleep=off"; check "a timer of one second stops playback" $?
    P=$(sed -n 3p <<<"$A" | sed -E "s/.* pos=([0-9]+) .*/\1/")
    [ "${P:-60000}" -lt 59000 ]; check "...before the end of the book" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_bookmarks "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:seek=5000,audio:bookmark=First note,audio:seek=30000,audio:bookmark=,audio:dump,audio:gobookmark=0,audio:dump,audio:rmbookmark=1,audio:dump,audio:close,wait:300,audio:store=3,quit" '
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "bookmarks=2"; check "two bookmarks, one with a note and one without" $?
    sed -n 2p <<<"$A" | grep -q "pos=5000 "; check "a bookmark jumps to its position" $?
    sed -n 3p <<<"$A" | grep -q "bookmarks=1"; check "a bookmark is deleted" $?
    has "^audio_store: .*marks=\[5000:First note\]"; check "the bookmark and its note are saved in the library" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_bookmark_undo "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:seek=5000,audio:bookmark=First note,audio:dump,audio:rmbookmark=0,audio:dump,audio:undo,audio:dump,audio:close,wait:300,audio:store=3,quit" '
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "bookmarks=1"; check "one bookmark with a note" $?
    sed -n 2p <<<"$A" | grep -q "bookmarks=0"; check "deleting it removes it at once, without a question" $?
    sed -n 3p <<<"$A" | grep -q "bookmarks=1"; check "Undo of the Bookmark deleted toast puts it back" $?
    has "^audio_store: .*marks=\[5000:First note\]"; check "with its note and position, saved in the library" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'


scenario audio_resume "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:seek=33000,audio:speed=1.5,wait:300,audio:close,wait:800,audio:open=3,wait:600,audio:dump,audio:close,quit" '
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "pos=31000 chapter=2/3 speed=1.5"; check "reopening resumes two seconds before where it stopped, at the same speed" $?
    audio_book "$LIB" 3 "abs(b[\"progress\"]-0.55)<0.01 and b[\"position\"][\"spine\"]==1"; check "the library shows 55 percent and the chapter" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_state_tables "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:seek=33000,audio:speed=1.5,audio:bookmark=kept,wait:300,audio:close,wait:800,audio:store=3,quit" '
    L=$(grep "^audio_store:" <<<"$OUT")
    grep -q "table_pos=33000 table_speed=1.5 table_bookmarks=1 state_files=0 migrated=0" <<<"$L"; check "the place is in the library tables and no state file appears" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_state_import "audio:add=$AUD/Tale,audio:legacy-state=3:44000,audio:store=3,audio:import,audio:store=3,audio:import,quit" '
    A=$(grep "^audio_store:" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "table_pos=-1 .*state_files=1 migrated=0"; check "an old state file is not in the tables before the import" $?
    sed -n 2p <<<"$A" | grep -q "table_pos=44000 .*state_files=0 migrated=1"; check "the start-up import copies it into the tables and renames the file to .migrated" $?
    has "audio: import .*imported: 1, renamed: 1"; check "the first import reports one book and one renamed file" $?
    has "audio: import .*imported: 0, renamed: 0"; check "a second import changes nothing" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_stats "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:play,wait:600,stats:skew:600,audio:pause,wait:600,audio:close,wait:300,audio:stats,quit" '
    T=$(grep "^audio_stats:" <<<"$OUT" | sed -E "s/.* total=([0-9]+) .*/\1/")
    [ "${T:-0}" -ge 590 ]; check "the listening time is recorded as a session" $?
    has "^audio_stats: .*top=\[\(3, "; check "the book is in the most listened list" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# An old `listening.json` (what an older Bookx leaves) is read into the library's database once and renamed `.migrated`:
# `audio:legacy-stats=ID:SECS` writes one, `audio:stats-import` moves it now (`audio_stats_import: done sessions=N finished=M`),
# `audio:stats-files` lists the files (`audio_stats_files: ...`).
scenario audio_stats_import "audio:add=$AUD/Tale,audio:legacy-stats=3:900,audio:stats-files,audio:stats,audio:stats-import,audio:stats-files,audio:stats,audio:stats-import,quit" '
    F=$(grep "^audio_stats_files:" <<<"$OUT")
    sed -n 1p <<<"$F" | grep -q "^audio_stats_files: listening.json$"; check "an older Bookx leaves listening.json" $?
    sed -n 2p <<<"$F" | grep -q "^audio_stats_files: listening.json.migrated$"; check "after the import the file is only renamed to .migrated" $?
    has "^audio_stats_import: done sessions=1 finished=1$"; check "the import moves the session and the finished book into the database" $?
    sed -n 1p <<<"$(grep "^audio_stats:" <<<"$OUT")" | grep -q "^audio_stats: none$"; check "before the import the database has no listening and the file is not read behind its back" $?
    sed -n 2p <<<"$(grep "^audio_stats:" <<<"$OUT")" | grep -q "total=900 .*finished_year=1"; check "after it the Listening group shows the old session and the finished book, from the database" $?
    has "^audio_stats_import: nofile$"; check "a second import finds nothing and changes nothing" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_finish "audio:add=$AUD/Tale,audio:open=3,wait:400,audio:seek=57000,audio:play,wait:1500,audio:dump,audio:close,wait:900,audio:stats,quit" '
    sed -n 1p <<<"$(grep "^audio: state" <<<"$OUT")" | grep -q "state=Ended pos=60000"; check "the book plays to its end" $?
    audio_book "$LIB" 3 "b[\"progress\"]>=0.98"; check "the library marks it finished" $?
    has "^audio_stats: .*finished_year=1"; check "a finished audiobook counts in the statistics" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_unplayable "audio:add=$AUD/Only Opus.opus,audio:open=3,wait:500,audio:play,wait:600,audio:dump,quit" '
    has "^audio: added id=3"; check "an Opus audiobook is imported" $?
    has "^audio: state=Paused .*error=Bookx cannot play opus"; check "it says that it cannot play Opus instead of failing silently" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_a11y_icons "audio:add=$AUD/Tale,audio:open=3,wait:600,a11y-audit:,library:icons,quit" '
    has "^a11y: controls=[0-9]+ problems=0"; check "every control of the player has an accessible name" $?
    has "^icons: checked=[0-9]+ missing=\[\]"; check "the icons exist" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_narrow_900x600 "audio:add=$AUD/Tale,audio:open=3,wait:600,quit" '
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "the player opens in a 900x600 window without GTK warnings" $?'

# one place in the e-book and its audiobook: the listening place becomes a reading place and back
# (chapter titles that match are anchors, the rest is percent; book 1 is a sample e-book)
scenario audio_one_place "audio:link=1:$AUD/Tale,audio:continue-listening=1,audio:open=1,wait:500,audio:seek=30000,wait:300,audio:close,wait:900,audio:continue-reading=1,audio:continue-listening=1,quit" '
    has "^audio: linked id=1"; check "audio is linked to an e-book" $?
    has "^audio: continue-listening failed: .*not been opened"; check "an e-book that was never opened has no place to continue from (and nothing is written)" $?
    has "^audio: continue-reading spine=[0-9]+ frac=[0-9.]+"; check "the listening place maps to a place in the e-book" $?
    MS=$(grep "^audio: continue-listening ms=" <<<"$OUT" | sed -E "s/.*ms=([0-9]+).*/\1/")
    [ "${MS:-0}" -ge 27000 ] && [ "${MS:-0}" -le 33000 ]; rc=$?; check "and back: the listening place after the round trip is where it was (ms=$MS of 30000)" $rc
    audio_book "$LIB" 1 "b[\"position\"] is not None and b[\"progress\"] > 0.2"; check "the e-book shows the progress of the listening" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# ---- the mini player (issue #63): a bar docked at the bottom of the window, a second view of the one session ----
# Dev commands: `audio:mini` (minimise), `audio:expand`, `audio:mini-close`, `audio:mini-gone`,
# `audio:mini-state` (`mini:` lines, one per window that can dock a bar), `audio:mini-press=play|prev|next|back|fwd|
# expand|close|speed=X`. A `mini:` line has dock=WxH (the window content), content=WxH@x,y (the page area) and
# bar_rect=WxH@x,y (the bar), all in the dock's coordinates.
mini_f() { sed -n "$1p" <<<"$(grep '^mini:' <<<"$OUT")"; } # the Nth mini: line
mini_n() { sed -E "s/.* $2=([0-9]+)x([0-9]+).*/\\${3:-1}/" <<<"$1"; } # mini_n LINE key 1|2: a size
mini_bh() { sed -E 's/.* bar_rect=([0-9]+)x([0-9]+)@.*/\2/' <<<"$1"; }
mini_ch() { sed -E 's/.* content=([0-9]+)x([0-9]+)@.*/\2/' <<<"$1"; }
mini_dh() { sed -E 's/.* dock=([0-9]+)x([0-9]+) .*/\2/' <<<"$1"; }

mkdir -p "$ROOT/audio_gone" && cp -r "$AUD/Tale" "$ROOT/audio_gone/Gone"

scenario audio_mini_dock "audio:add=$AUD/Tale,audio:open=3,wait:600,audio:play,wait:200,audio:mini-state,audio:dump,audio:mini,wait:1500,audio:mini-state,audio:dump,audio:mini-press=play,wait:300,audio:dump,audio:seek=0,audio:mini-press=next,audio:dump,audio:mini-press=back,audio:dump,audio:mini-press=fwd,audio:dump,audio:mini-press=speed=1.5,audio:dump,audio:mini-state,quit" '
    M=$(grep "^mini:" <<<"$OUT"); A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$M" | grep -q "session=true bar=false mapped=false"; check "while the full player shows there is no bar" $?
    B=$(sed -n 2p <<<"$M")
    grep -q "session=true bar=true mapped=true" <<<"$B"; check "minimising shows the bar" $?
    grep -q " title=\"Tale\" sub=\"[^\"]\+\"" <<<"$B"; check "it shows the title and the chapter" $?
    sed -n 1p <<<"$A" | grep -q "state=Playing"; check "the book was playing" $?
    sed -n 2p <<<"$A" | grep -q "state=Playing"; check "minimising does not stop playback" $?
    grep -q "overlap=false" <<<"$B"; check "the bar sits below the page area, covering nothing" $?
    H1=$(mini_ch "$(sed -n 1p <<<"$M")"); H2=$(mini_ch "$B"); BH=$(mini_bh "$B"); DH=$(mini_dh "$B")
    [ "$((H2 + BH))" -eq "$DH" ] && [ "$((H1 - H2))" -eq "$BH" ]; check "the page area shrank by the bar (page ${H1} -> ${H2} px, bar ${BH} px, window content ${DH} px)" $?
    sed -n 3p <<<"$A" | grep -q "state=Paused"; check "Pause in the bar pauses the one session" $?
    sed -n 4p <<<"$A" | grep -q "pos=20000 chapter=2/3"; check "next chapter in the bar moves the session" $?
    sed -n 5p <<<"$A" | grep -q "pos=5000 "; check "back 15 s in the bar" $?
    sed -n 6p <<<"$A" | grep -q "pos=35000 "; check "forward 30 s in the bar" $?
    sed -n 7p <<<"$A" | grep -q "speed=1.5 "; check "the speed menu of the bar sets the speed" $?
    L=$(tail -1 <<<"$M"); grep -q "speed=\"1.5×\"" <<<"$L"; check "and the bar shows it" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the bar follows the user through the library; opening the full view hides it; the back arrow still stops
scenario audio_mini_everywhere "audio:add=$AUD/Tale,audio:open=3,wait:600,audio:mini,wait:1000,audio:mini-state,library:notes,wait:800,audio:mini-state,library:opds=open,wait:800,audio:mini-state,library:nav=home,wait:600,audio:mini-state,a11y-audit:,audio:play,audio:expand,wait:1200,audio:mini-state,audio:dump,audio:back,wait:1500,audio:mini-state,audio:dump,audio:expand,wait:1500,audio:close,wait:900,audio:mini-state,audio:dump,quit" '
    M=$(grep "^mini:" <<<"$OUT")
    [ "$(grep -c "bar=true mapped=true" <<<"$M")" -ge 4 ]; check "the bar is at the bottom of the library, Notes, Online Catalogues and Home" $?
    ! grep "mapped=true" <<<"$M" | grep -q "overlap=true"; check "it never overlaps the page area" $?
    D=$(grep -A0 "^window_fit:" <<<"$OUT" | tail -1)
    grep -q "offscreen=0 clipped_buttons=0" <<<"$D"; check "no control of the window with the bar is outside it or cuts its label: $D" $?
    has "^a11y: controls=[0-9]+ problems=0"; check "every control of the window with the bar has an accessible name" $?
    grep "^mini:" <<<"$OUT" | sed -n 5p | grep -q "bar=true mapped=false"; check "opening the full view hides the bar" $?
    grep "^audio: state" <<<"$OUT" | sed -n 1p | grep -q "state=Playing"; check "and the full view is the same session (still playing)" $?
    grep "^mini:" <<<"$OUT" | sed -n 6p | grep -q "bar=true mapped=true"; check "the back arrow of the full view minimises to the bar" $?
    grep "^audio: state" <<<"$OUT" | sed -n 2p | grep -q "state=Playing"; check "and playback keeps going (the back arrow no longer stops it)" $?
    grep "^mini:" <<<"$OUT" | sed -n 7p | grep -q "session=false bar=false mapped=false"; check "Close of the player stops the session and leaves no bar" $?
    has "^audio: no player"; check "...and no session" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_mini_close "audio:add=$AUD/Tale,audio:open=3,wait:500,audio:toggle,wait:600,stats:skew:600,audio:mini,wait:1000,audio:mini-press=close,wait:800,audio:mini-state,audio:dump,audio:stats,audio:open=3,wait:700,audio:dump,audio:close,quit" '
    has "^mini: host=main session=false bar=false mapped=false"; check "Close removes the bar" $?
    has "^audio: no player"; check "and stops the session" $?
    T=$(grep "^audio_stats:" <<<"$OUT" | sed -E "s/.* total=([0-9]+) .*/\1/")
    [ "${T:-0}" -ge 590 ]; check "the listening time of the minimised session was recorded" $?
    audio_book "$LIB" 3 "b[\"progress\"]>0 and b[\"position\"] is not None"; check "the place was saved" $?
    grep "^audio: state" <<<"$OUT" | head -1 | grep -Eq "state=Paused pos=[1-9][0-9]{3,}"; check "opening the book again resumes where the bar stopped" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# starting the same book again opens the full player on the session; another book replaces it
scenario audio_mini_play_again "audio:add=$AUD/Tale,audio:add=$AUD/Big Book.m4b,audio:open=3,wait:500,audio:seek=25000,audio:mini,wait:1000,audio:open=3,wait:1200,audio:dump,audio:mini-state,audio:mini,wait:1000,audio:open=4,wait:1500,audio:dump,audio:mini-state,quit" '
    A=$(grep "^audio: state" <<<"$OUT"); M=$(grep "^mini:" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "pos=25000 "; check "playing the book that is in the bar opens its full player on the same place" $?
    sed -n 1p <<<"$M" | grep -q "bar=true mapped=false"; check "and hides the bar" $?
    sed -n 2p <<<"$A" | grep -vq "total=60000"; check "another book replaces the one in the bar" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the bar also lives in the editor window, bound to the same session
scenario audio_mini_editor "audio:add=$AUD/Tale,audio:open=3,wait:500,audio:mini,wait:800,edit:1,wait:3000,audio:play,wait:300,audio:mini-state,audio:dump,quit" '
    M=$(grep "^mini:" <<<"$OUT")
    grep -q "host=editor session=true bar=true mapped=true" <<<"$M"; check "the editor window has a bar" $?
    E=$(grep "host=editor" <<<"$M" | tail -1)
    grep -q "overlap=false" <<<"$E" && [ "$(( $(mini_ch "$E") + $(mini_bh "$E") ))" -eq "$(mini_dh "$E")" ]; check "below the editor, covering nothing: $E" $?
    grep "^audio: state" <<<"$OUT" | tail -1 | grep -q "state=Playing"; check "and the same session keeps playing" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the narrowest window the app has (about 500 px): the bar keeps play and Close and drops
# the rest, and none of its controls is outside the window or cuts its label
scenario audio_mini_narrow_500x640 "audio:add=$AUD/Tale,audio:open=3,wait:600,audio:mini,wait:1800,audio:mini-state,a11y-audit:,app:text-scale=1.5,wait:2500,audio:mini-state,a11y-audit:,quit" '
    B=$(grep "^mini:" <<<"$OUT" | head -1); C=$(grep "^mini:" <<<"$OUT" | tail -1)
    grep -q " parts=play,skip expected=play,skip " <<<"$B" && grep -q "close=true" <<<"$B"; check "the bar drops its secondary parts (play, back/forward and Close remain): $B" $?
    grep -q " parts=play expected=play " <<<"$C" && grep -q "close=true" <<<"$C"; check "with text 1.5x (333 sp) only play and Close remain: $C" $?
    ! grep "^mini:" <<<"$OUT" | grep -v " outside=0 " | grep -q .; check "no control of the bar is outside the window" $?
    grep "^window_fit:" <<<"$OUT" | tail -1 | grep -q "clipped_buttons=0"; check "no button cuts its label" $?
    has "^a11y: controls=[0-9]+ problems=0"; check "every control has an accessible name" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# 900x600 with text 1.5x (what the scale scenarios check), then 700x600: the parts shown follow the width in sp
scenario audio_mini_scale_900x600 "audio:add=$AUD/Tale,audio:open=3,wait:600,audio:mini,wait:1500,app:text-scale=1.5,wait:2000,audio:mini-state,a11y-audit:,app:text-scale=1,wait:1500,app:win-size=700x600,wait:2500,audio:mini-state,a11y-audit:,quit" '
    M=$(grep "^mini:" <<<"$OUT")
    for i in 1 2; do
        L=$(sed -n ${i}p <<<"$M"); P=$(sed -E "s/.* parts=([a-z,]*) expected=([a-z,]+) .*/\1 \2/" <<<"$L")
        [ "${P% *}" = "${P#* }" ]; check "the parts shown match the rules for the width (shown / expected: ${P})" $?
        grep -q " outside=0 " <<<"$L"; check "no control of the bar is outside the window" $?
    done
    ! grep "^window_fit:" <<<"$OUT" | grep -q "clipped_buttons=[1-9]"; check "no button cuts its label at large text or 700 px" $?
    ! has "a11y-problem"; check "no accessibility problems with the bar" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the bar closes with a message when its book is removed or its files are gone
scenario audio_mini_gone "audio:add=$ROOT/audio_gone/Gone,audio:open=3,wait:500,audio:mini,wait:1000,audio:mini-state,audio:rm-source,audio:mini-gone,wait:900,audio:mini-state,audio:dump,quit" '
    grep "^mini:" <<<"$OUT" | head -1 | grep -q "bar=true mapped=true"; check "the bar is there" $?
    grep "^mini:" <<<"$OUT" | tail -1 | grep -q "session=false bar=false"; check "when the audio files are gone the bar closes" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the bar must not stall the main loop (BOOKX_STALL_WATCH reports `stall: N ms after <command>`)
scenario audio_mini_stall "audio:add=$AUD/Tale,audio:open=3,wait:500,audio:play,wait:400,audio:mini,wait:1500,audio:expand,wait:1500,audio:mini,wait:1500,audio:mini-close,wait:800,quit" '
    for c in audio:mini audio:expand audio:mini-close; do
        L=$(longest_stall "$c")
        [ "$L" -le "${STALL_BUDGET_MS:-1500}" ]; check "$c blocks the main loop for at most ${STALL_BUDGET_MS:-1500} ms (${L} ms)" $?
    done
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the back arrow minimises (so does Ctrl+M); a click on the bar, but not on its controls, brings the page back;
# the Close of the full player stops and saves
scenario audio_mini_buttons "audio:add=$AUD/Tale,audio:open=3,wait:600,audio:seek=25000,audio:back,wait:1500,audio:mini-state,audio:dump,audio:mini-press=click-play,audio:mini-press=click-progress,audio:mini-press=click-speed,audio:mini-press=click-volume,audio:mini-press=click-close,audio:mini-press=click-cover,wait:1500,audio:mini-state,audio:dump,audio:back,wait:1500,audio:mini-state,audio:mini-press=click-title,wait:1500,audio:mini-state,audio:press-close,wait:1500,audio:mini-state,audio:dump,quit" '
    M=$(grep "^mini:" <<<"$OUT"); C=$(grep "^mini_click:" <<<"$OUT")
    sed -n 1p <<<"$M" | grep -q "bar=true mapped=true"; check "the back arrow of the full player shows the bar and keeps the session" $?
    sed -n 1p <<<"$M" | grep -q "close=true" && ! sed -n 1p <<<"$M" | grep -q "expand="; check "the bar has Close and no Open Full Player button" $?
    for p in play progress speed volume close; do
        grep -q "^mini_click: $p opens=false" <<<"$C"; check "a click on the $p control does not open the player" $?
    done
    grep -q "^mini_click: cover opens=true" <<<"$C"; check "a click on the cover opens the player" $?
    sed -n 2p <<<"$M" | grep -q "mapped=false"; check "and the bar gives way to the full player" $?
    A=$(grep "^audio: state" <<<"$OUT")
    sed -n 1p <<<"$A" | grep -q "pos=25000 chapter=2/3"; check "the first dump is on the place we left" $?
    sed -n 2p <<<"$A" | grep -q "pos=25000 chapter=2/3 .*play_icon=media-playback-start"; check "clicking the controls did not play or move (and the page opened on the same place)" $?
    sed -n 3p <<<"$M" | grep -q "bar=true mapped=true"; check "the back arrow minimises again" $?
    grep -q "^mini_click: title opens=true" <<<"$C" && sed -n 4p <<<"$M" | grep -q "mapped=false"; check "a click on the title opens the player" $?
    sed -n 5p <<<"$M" | grep -q "session=false bar=false"; check "Close in the header of the full player ends the session" $?
    has "^audio: no player"; check "...and returns to the library" $?
    audio_book "$LIB" 3 "abs(b[\"progress\"]-0.416)<0.02"; check "the place was saved (42 %)" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# the generated cover (no picture): the title is wider than 60 % of the card and no taller than half of it
cover_title_ok() { # an audio_layout line
    local c t
    c=$(sed -E "s/.* cover=([0-9]+)x([0-9]+) .*/\1 \2/" <<<"$1"); t=$(sed -E "s/.* cover_title=([0-9]+)x([0-9]+).*/\1 \2/" <<<"$1")
    awk -v c="$c" -v t="$t" 'BEGIN { split(c, a, " "); split(t, b, " "); exit !(b[1] * 10 >= a[1] * 6 && b[2] * 2 <= a[2]) }'
}

# the fixture folder of the scenarios below: made before them, because a scenario starts as soon as it is defined
mkdir -p "$ROOT/audio_lv/LibriVox Weekly Poetry" && cp "$AUD/Tale/"*.wav "$ROOT/audio_lv/LibriVox Weekly Poetry/"

# the block of the full player floats in the middle of the window, on a tall one and on the scale cases
scenario audio_player_centred_1024x900 "audio:add=$ROOT/audio_lv/LibriVox Weekly Poetry,audio:open=3,wait:1500,audio:layout,wait:1500,audio:layout,quit" '
    L=$(grep "^audio_layout:" <<<"$OUT" | tail -1)
    D=$(sed -E "s/.*centre_delta=([0-9]+).*/\1/" <<<"$L")
    grep -q "scrolls=false" <<<"$L" && [ "$D" -le 4 ]; check "the player block is centred in the window body: $L" $?
    cover_title_ok "$L"; check "the title of a cover without a picture wraps in words across the card, not a column of syllables" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

scenario audio_player_scale_900x600 "audio:add=$ROOT/audio_lv/LibriVox Weekly Poetry,audio:open=3,wait:800,app:text-scale=1.5,wait:3000,audio:layout,a11y-audit:,app:text-scale=1,wait:3000,audio:layout,quit" '
    L1=$(grep "^audio_layout:" <<<"$OUT" | head -1); L2=$(grep "^audio_layout:" <<<"$OUT" | tail -1)
    grep -q "scrolls=true" <<<"$L1" || [ "$(sed -E "s/.*centre_delta=([0-9]+).*/\1/" <<<"$L1")" -le 4 ]; check "with large text the block is centred or scrolls, never clipped: $L1" $?
    [ "$(sed -E "s/.*centre_delta=([0-9]+).*/\1/" <<<"$L2")" -le 4 ] || grep -q "scrolls=true" <<<"$L2"; check "at 900x600 it is centred or scrolls: $L2" $?
    ! grep "^window_fit:" <<<"$OUT" | grep -q "offscreen=[1-9]\|clipped_buttons=[1-9]"; check "no control is outside the window or cuts its label" $?
    has "^a11y: controls=[0-9]+ problems=0"; check "every control of the player has a name" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# audiobooks say Play, books say Read (details button, selection bar, context menu)
scenario audio_play_not_read "audio:add=$AUD/Tale,wait:500,library:search=-audiobook:yes,wait:600,library:select1,wait:600,library:primary,library:search=audiobook:yes,wait:700,library:select1,wait:600,library:primary,quit" '
    P=$(grep "^primary:" <<<"$OUT")
    sed -n 1p <<<"$P" | grep -q "details=\"Read\" bar=\"Read\" menu=\"Read\""; check "an e-book has Read in the details panel, the selection bar and the menu" $?
    sed -n 2p <<<"$P" | grep -q "details=\"Play\" bar=\"Play\" menu=\"Play\""; check "an audiobook has Play in the details panel, the selection bar and the menu" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# an audiobook without a picture: the Home banner shows the generated cover of the grid (it used to show an
# empty rectangle) and its buttons say Play where a book says Open
scenario audio_banner_cover "audio:add=$ROOT/audio_lv/LibriVox Weekly Poetry,audio:open=3,wait:600,audio:seek=25000,audio:close,wait:900,library:nav=home,wait:1500,library:viewport=1330x2400,wait:1200,library:banner,library:select1,wait:800,library:primary,quit" '
    B=$(grep "^banner: shown=true" <<<"$OUT" | tail -1)
    grep -q " cover=placeholder " <<<"$B"; check "the banner cover of an audiobook without a picture is the generated cover, not an empty rectangle" $?
    grep -q "actions=\"Continue|Details|Play from Start|Mark as Finished| <<<"$B"; check "the banner buttons of an audiobook say Play from Start" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# and a book keeps Open from Start and its own cover rules
scenario book_banner_labels 'read:1,wait:3500,reader:next,wait:800,close:,wait:1500,library:viewport=1330x2400,wait:1200,library:banner,quit' '
    B=$(grep "^banner: shown=true" <<<"$OUT" | tail -1)
    grep -q "actions=\"Continue|Details|Open from Start|Mark as Finished| <<<"$B"; check "a book keeps Open from Start" $?
    ! grep -q " cover=none " <<<"$B"; check "and its banner cover is not empty" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

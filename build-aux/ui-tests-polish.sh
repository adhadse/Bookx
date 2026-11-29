# UI polish scenarios: what Library Health says needs attention, the size of its buttons, the audiobook
# badge next to the selection check, and the round check marks of the Devices and Sync lists. Sourced by
# ui-tests.sh after ui-tests-audiobook.sh (uses its `scenario`, `check`, `has`, $AUD).
# Dev commands: `library:healthbadge`, `library:health=dump|buttons|tab=NAME`, `library:audiobadges`.

# An audiobook without a cover or a language is weak metadata; the sidebar badge, its tooltip, the
# section badges and the Attention group of the Health page all show the same count.
scenario health_attention "audio:add=$AUD/Tale,wait:800,library:healthbadge,library:health=open,wait:800,library:health=dump,library:health=tab=attention,wait:300,library:health=dump,quit" '
    has "^healthbadge: visible=true label=\"[1-9][0-9]*\" tooltip=\"[0-9]+ items? needs? attention: .*weak metadata"; check "the sidebar badge has a count and its tooltip names what it counts" $?
    N=$(sed -n "s/^health_attention: total=\\([0-9]*\\) .*/\\1/p" <<<"$OUT" | head -1)
    W=$(sed -n "s/^health_attention: .* weak=\\([0-9]*\\) .*/\\1/p" <<<"$OUT" | head -1)
    [ "${N:-0}" -ge 1 ] && [ "${W:-0}" -ge 1 ]; check "the dialog counts the weak book" $?
    grep -q "^healthbadge: .*label=\"$N\"" <<<"$OUT"; check "the sidebar badge and the dialog show the same number ($N)" $?
    has "^health_badges: .*attention=[1-9]"; check "the Needs Attention section has a badge" $?
    has "^health_badges: health=$N "; check "the Health section shows the total" $?
    has "^health_badges: .*backups=- history=-"; check "Backups and Trash have no badge: neither is a to-do" $?
    has "^health_attention_rows: attention-attention=[0-9]+ books? (has|have) weak metadata"; check "the Health page has an Attention row that says what the badge counts" $?
    has "^health_tab: attention"; check "the dump follows the tab" $?
    ! has "panicked|CRITICAL"; check "no errors" $?'

# A library with nothing to look at says so.
scenario health_attention_none "wait:500,library:selectall,wait:300,library:delete,wait:1200,library:healthbadge,library:health=open,wait:800,library:health=dump,quit" '
    has "^health_attention: total=0 "; check "nothing to attend to" $?
    has "^healthbadge: visible=false"; check "the sidebar badge is hidden" $?
    has "^health_attention_rows: attention-none=Nothing needs attention"; check "the Health page says so" $?
    has "^health_badges: health=- duplicates=- editions=- attention=- backups=- history=-"; check "no section has a badge" $?
    ! has "panicked|CRITICAL"; check "no errors" $?'

# Three copies of one book: one group of duplicates, listed in its own row that leads to the Duplicates page.
scenario health_attention_dups "library:healthbadge,library:health=open,wait:800,library:health=dump,library:health=attention-go=duplicates,wait:300,library:health=dump,quit" '
    has "^health_attention: total=[0-9]+ weak=[0-9]+ identifiers=0 duplicates=1 "; check "the three copies are one group of duplicates" $?
    has "^health_badges: .*duplicates=1 "; check "the Duplicates section has a badge with the group count" $?
    has "^health_attention_rows: .*attention-duplicates=1 group of duplicates"; check "the Health page lists the group" $?
    [ "$(grep "^health_tab:" <<<"$OUT" | tail -1)" = "health_tab: duplicates" ]; check "its row leads to the Duplicates section" $?
    ! has "panicked|CRITICAL"; check "no errors" $?'

# Fetch Metadata is a normal button in a row, as tall as Check Now and Show in Library (it used to stretch
# to the height of a group header).
scenario health_buttons 'library:health=open,wait:800,library:health=buttons,library:health=tab=attention,wait:1500,library:health=buttons,library:health=tab=backups,wait:500,library:health=buttons,library:health=tab=duplicates,wait:500,library:health=buttons,quit' '
    hgt() { sed -n "s/^health_button: $1 h=\\([0-9]*\\) .*/\\1/p" <<<"$OUT" | head -1; }
    C=$(hgt "Check Now"); F=$(hgt "Fetch Metadata"); S=$(hgt "Show in Library")
    [ -n "$C" ] && [ -n "$F" ] && [ -n "$S" ]; check "the three buttons are found (Check Now $C, Fetch Metadata $F, Show in Library $S)" $?
    [ "${F:-0}" -ge 1 ] && [ "$((F > C ? F - C : C - F))" -le 2 ]; check "Fetch Metadata is as tall as Check Now (+/- 2 px)" $?
    [ "$((F > S ? F - S : S - F))" -le 2 ]; check "and as tall as Show in Library (+/- 2 px)" $?
    has "^health_button: Fetch Metadata .* row_offset=[0-2]$"; check "Fetch Metadata is a suffix of a row, centred in it (+/- 2 px)" $?
    ! has "panicked|CRITICAL"; check "no errors" $?'

# The headphones badge sits at the top start of the cover, so the selection check box (bottom start)
# never lies on it; a favourite audiobook's star moves past the badge. Rectangles are in cover coordinates.
scenario audio_badge_corner "audio:add=$AUD/Tale,wait:600,library:search=audiobook:yes,wait:900,library:select1,wait:900,library:favourite,wait:1200,library:badge-rects,quit" '
    has "^badge_rects: cover=[0-9,]+ audio=[0-9]+,[0-9]+,[0-9]+,[0-9]+ check=[0-9]+,[0-9]+,[0-9]+,[0-9]+ fav=[0-9]+,[0-9]+,[0-9]+,[0-9]+ "; check "the audiobook cover shows its badge, the selection check and the star" $?
    has "audio_meets_check=false"; check "the badge and the selection check box do not overlap" $?
    has "audio_meets_fav=false"; check "the badge and the favourite star do not overlap" $?
    python3 - "$OUT" <<PY
import re, sys
m = re.search(r"badge_rects: cover=\S+ audio=(\d+),(\d+),(\d+),(\d+) check=(\d+),(\d+),(\d+),(\d+)", sys.argv[1])
ax, ay, aw, ah, cx, cy, cw, ch = map(int, m.groups())
sys.exit(0 if ay < cy and abs(ax - cx) <= 2 else 1)
PY
    check "the badge is above the check box on the same start edge (top start vs bottom start)" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# The same, mirrored: in a right-to-left layout the corners are top end and bottom end.
scenario audio_badge_corner_rtl "audio:add=$AUD/Tale,wait:600,library:search=audiobook:yes,wait:600,library:select1,wait:500,library:favourite,wait:900,library:rtl=on,wait:2000,library:badge-rects,quit" '
    has "rtl=true"; check "the layout is right to left" $?
    has "audio_meets_check=false audio_meets_fav=false"; check "nothing overlaps when mirrored" $?
    python3 - "$OUT" <<PY
import re, sys
m = re.search(r"badge_rects: cover=\d+,\d+,(\d+),\d+ audio=(\d+),(\d+),(\d+),(\d+) check=(\d+),(\d+),(\d+),(\d+)", sys.argv[1])
cw, ax, ay, aw, ah, cx, cy, cwid, ch = map(int, m.groups())
# both sit at the right edge (the start of a right-to-left layout), the badge above the check box
sys.exit(0 if ax + aw > cw // 2 and cx + cwid > cw // 2 and ay < cy else 1)
PY
    check "the badge is top end and the check box bottom end" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

# The Devices lists tick books with the library's round check mark (same style class, same size), in the
# list view and in the grid view; nothing in them keeps the square default.
scenario device_round_checks 'library:grid,wait:800,library:select1,wait:1200,library:check-size,library:annotate,library:selectall,wait:600,library:send-to-device,wait:2500,devwin:device=SDCARD,wait:2000,devwin:dump,devwin:view=list,wait:2500,devwin:dump,quit' '
    has "^library_check: [0-9]+x[0-9]+$"; check "the library has a selection check mark to compare with" $?
    LC=$(sed -n "s/^library_check: \\([0-9]*x[0-9]*\\)$/\\1/p" <<<"$OUT" | head -1)
    has "^devwin_checks: view=[a-z]* on_device_round=[1-9][0-9]* on_device_square=0 to_send_round=[1-9][0-9]* to_send_square=0 "; check "every check box of both Devices lists has the round style class (none square)" $?
    grep -q "^devwin_checks: .*to_send_size=$LC/$LC" <<<"$OUT"; check "its size is the library tile check ($LC) in the list rows and in the tiles" $?
    ! has "panicked|CRITICAL|Gtk-WARNING"; check "no errors or GTK warnings" $?'

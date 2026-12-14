#!/usr/bin/env bash
# The verdict of a ports test step (docs/port-tests.md, "A red test is a red step").
#
#   build-aux/ports-verdict.sh LABEL GROUPS FAILURES KNOWN
#
#   LABEL     windows-x64, macos-arm64, ...
#   GROUPS    comma separated groups this step ran: test, integ, doc, app
#   FAILURES  tab separated lines `group<TAB>crate<TAB>test` written by ports-steps.sh (a crate that did not finish, e.g. a
#             build error or a timeout, has the test `*`)
#   KNOWN     build-aux/ports-known-failures.txt: `label | group | crate | test | reason | owner | date`, label may be `*`
#
# Exit 0 when every failure is in the list and every listed test of these groups failed again. Exit 1, with a Markdown
# block on stdout, when a failure is not listed ("new"), when a listed test no longer fails ("stale": delete the line) or
# when a list line is incomplete ("malformed"). Plain POSIX awk, so it runs in MSYS2 and on macOS.
set -u
LABEL=${1:?label} GROUPS_RUN=${2:?groups} FAILURES=${3:?failures file} KNOWN=${4:?known file}
[ -f "$FAILURES" ] || : >"$FAILURES"
[ -f "$KNOWN" ] || : >"$KNOWN"

awk -F'\t' -v label="$LABEL" -v groups="$GROUPS_RUN" -v known="$KNOWN" '
function trim(s) { gsub(/^[ \t\r]+|[ \t\r]+$/, "", s); return s }
BEGIN {
    n = split(groups, g, ","); for (i = 1; i <= n; i++) run[trim(g[i])] = 1
    while ((getline line < known) > 0) {
        line = trim(line)
        if (line == "" || line ~ /^#/) continue
        k = split(line, f, "|")
        for (i = 1; i <= k; i++) f[i] = trim(f[i])
        if (k != 7 || f[1] == "" || f[2] == "" || f[3] == "" || f[4] == "" || f[5] == "" || f[6] == "" || f[7] == "") {
            bad[++nbad] = line; continue
        }
        if (f[1] != label && f[1] != "*") continue
        if (!(f[2] in run)) continue
        key = f[2] SUBSEP f[3] SUBSEP f[4]
        listed[key] = f[5] " (" f[6] ", " f[7] ")"
        order[++nlisted] = key
    }
}
{
    if (!($1 in run) || $3 == "") next
    key = $1 SUBSEP $2 SUBSEP $3
    failed[key] = 1
    if ($3 == "*") crate_broke[$1 SUBSEP $2] = 1
    if (key in listed) { allowed[++nallowed] = key } else { fresh[++nfresh] = key }
}
END {
    for (i = 1; i <= nlisted; i++) {
        key = order[i]
        if (key in failed) continue
        split(key, p, SUBSEP)
        if ((p[1] SUBSEP p[2]) in crate_broke) continue
        stale[++nstale] = key
    }
    out = ""
    if (nfresh) {
        out = out "**Failing tests that are not in build-aux/ports-known-failures.txt (" nfresh "):**\n\n"
        for (i = 1; i <= nfresh; i++) { split(fresh[i], p, SUBSEP); out = out "- `" p[3] "` (" p[2] ", " p[1] ")\n" }
        out = out "\n"
    }
    if (nstale) {
        out = out "**Listed as known failing but passing now (delete the line from build-aux/ports-known-failures.txt) (" nstale "):**\n\n"
        for (i = 1; i <= nstale; i++) { split(stale[i], p, SUBSEP); out = out "- `" p[3] "` (" p[2] ", " p[1] ")\n" }
        out = out "\n"
    }
    if (nbad) {
        out = out "**Lines of build-aux/ports-known-failures.txt that need `label | group | crate | test | reason | owner | date` (" nbad "):**\n\n"
        for (i = 1; i <= nbad; i++) out = out "- `" bad[i] "`\n"
        out = out "\n"
    }
    if (nallowed) {
        out = out "Known failures that failed again (allowed, " nallowed "):\n\n"
        for (i = 1; i <= nallowed; i++) { split(allowed[i], p, SUBSEP); out = out "- `" p[3] "` (" p[2] ", " p[1] "): " listed[allowed[i]] "\n" }
        out = out "\n"
    }
    if (nfresh || nstale || nbad) {
        printf "#### Verdict (%s, %s): FAILED\n\n%s", label, groups, out
        exit 1
    }
    printf "#### Verdict (%s, %s): no failing test%s\n\n%s", label, groups, (nallowed ? " besides the known ones" : ""), out
}
' "$FAILURES"

#!/usr/bin/env bash
# Fails when the feature matrix is inconsistent (check-feature-matrix.py), or when a UI scenario reads `$?` after a command substitution in the label of `check`:
#     cmd; check "label $(other)" $?      # $? is the status of $(other), always 0: the check is vacuous
# Capture the status first:  cmd; rc=$?; check "label $(other)" $rc
cd "$(dirname "$0")" || exit 2
bad=$(grep -nE 'check "[^"]*\$\(.*" \$\?' ui-tests*.sh session-tests.sh ports-scenarios-macos/run.sh 2>/dev/null)
if [ -n "$bad" ]; then
    echo "lint-checks: \`check \"…\$(…)…\" \$?\` is always true; use rc=\$? before check:" >&2
    echo "$bad" | cut -c1-200 >&2
    exit 1
fi
# a scenario starts as soon as it is defined, so a fixture folder it uses must be made BEFORE the scenario line
# (a `mkdir -p "$ROOT/x"` further down raced with it: audio_player_centred_1024x900 failed in the nightly run)
late=$(python3 - ui-tests*.sh <<'PY'
import re, sys
for f in sys.argv[1:]:
    lines = open(f).read().split("\n")
    made = {}
    for i, l in enumerate(lines):
        m = re.match(r'\s*mkdir -p "(\$ROOT/[A-Za-z0-9_]+)', l)
        if m:
            made.setdefault(m.group(1), i)
    for d, at in made.items():
        for i in range(at):
            if lines[i].startswith("scenario ") and d + "/" in lines[i]:
                print(f"{f}:{i + 1}: uses {d} before line {at + 1} makes it")
PY
)
if [ -n "$late" ]; then
    echo "lint-checks: a scenario uses a fixture folder that is made further down (it starts at once):" >&2
    echo "$late" >&2
    exit 1
fi
# every feature has a test (or an honest "untested") per platform, the wiki is mapped, the baseline only goes down
python3 check-feature-matrix.py || exit 1
echo "lint-checks: ok"

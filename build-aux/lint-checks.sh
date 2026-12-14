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
# every feature has a test (or an honest "untested") per platform, the wiki is mapped, the baseline only goes down
python3 check-feature-matrix.py || exit 1
echo "lint-checks: ok"

#!/usr/bin/env bash
# The audit and test steps of .github/workflows/ports.yml (docs/port-windows-macos.md), kept out of the YAML so they can
# be run by hand on a Mac or in an MSYS2 shell:
#
#   build-aux/ports-steps.sh audit LABEL   # cargo check of every crate except the GTK app, all errors at once
#   build-aux/ports-steps.sh test LABEL    # `cargo test --lib` of those crates, one by one, with a table
#
# Logs go to ports-logs/, a Markdown table to $GITHUB_STEP_SUMMARY (stdout when unset). The exit code is non-zero when
# anything failed; the workflow keeps going anyway (the step is non-blocking) so the table is always produced.
set -uo pipefail
cd "$(dirname "$0")/.."
MODE=${1:?audit|test}
LABEL=${2:-local}
LOGS=ports-logs
mkdir -p "$LOGS"
SUMMARY=${GITHUB_STEP_SUMMARY:-/dev/stdout}
CRATES=$(ls crates)
TMO=
command -v timeout >/dev/null && TMO="timeout 1500"

case "$MODE" in
audit)
    {
        echo "### Audit ($LABEL): \`cargo check\` of every crate except the GTK app"
        echo
    } >>"$SUMMARY"
    cargo check --locked --workspace --exclude bookx --keep-going --message-format short >"$LOGS/audit-$LABEL.log" 2>&1
    rc=$?
    tail -n 5 "$LOGS/audit-$LABEL.log"
    if [ "$rc" -eq 0 ]; then
        echo "All crates type-check." >>"$SUMMARY"
        exit 0
    fi
    {
        echo "| crate | errors | first error |"
        echo "|---|---|---|"
        for c in $CRATES; do
            n=$(grep -cE "^(crates/$c/|.*[/\\\\]crates[/\\\\]$c[/\\\\]).*error" "$LOGS/audit-$LABEL.log")
            [ "$n" -gt 0 ] || continue
            first=$(grep -E "(^|[/\\\\])crates[/\\\\]$c[/\\\\].*error" "$LOGS/audit-$LABEL.log" | head -1 | cut -c1-200 | sed 's/|/\\|/g')
            echo "| $c | $n | \`$first\` |"
        done
        echo
        echo "Failures outside the crates (build scripts, dependencies):"
        echo '```'
        grep -E "^error" "$LOGS/audit-$LABEL.log" | grep -vE "crates[/\\\\]" | sort | uniq -c | head -20
        echo '```'
    } >>"$SUMMARY"
    exit 1
    ;;
test)
    {
        echo "### Unit tests ($LABEL): \`cargo test --lib\` per crate"
        echo
        echo "| crate | result | detail |"
        echo "|---|---|---|"
    } >>"$SUMMARY"
    bad=0
    for c in $CRATES; do
        [ "$c" = bookx-probe ] && continue # needs KOReader and Unix process groups: a Linux tool
        # shellcheck disable=SC2086
        $TMO cargo test --locked -p "$c" --lib --no-fail-fast >"$LOGS/test-$LABEL-$c.log" 2>&1
        rc=$?
        res=$(grep -E "^test result:" "$LOGS/test-$LABEL-$c.log" | tail -1 | cut -c1-120)
        if [ "$rc" -eq 0 ]; then
            echo "| $c | pass | ${res:-no tests} |" >>"$SUMMARY"
        else
            bad=$((bad + 1))
            why=$(grep -E "^(error|test .* FAILED)" "$LOGS/test-$LABEL-$c.log" | head -1 | cut -c1-160 | sed 's/|/\\|/g')
            echo "| $c | **FAIL** | ${res:-did not run}; \`$why\` |" >>"$SUMMARY"
        fi
    done
    exit "$bad"
    ;;
*)
    echo "usage: $0 audit|test LABEL" >&2
    exit 2
    ;;
esac

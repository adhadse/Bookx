#!/usr/bin/env bash
# The audit and test steps of .github/workflows/ports.yml (docs/port-windows-macos.md), kept out of the YAML so they can
# be run by hand on a Mac or in an MSYS2 shell:
#
#   build-aux/ports-steps.sh audit LABEL   # cargo check of every crate except the GTK app, all errors at once
#   build-aux/ports-steps.sh test LABEL    # `cargo test --lib` of those crates, one by one, with a table
#   build-aux/ports-steps.sh loopback      # macOS: add the 127.0.0.N aliases some network tests bind (needs sudo; no-op elsewhere)
#   build-aux/ports-steps.sh extra LABEL   # integration tests and doctests of those crates, then the `bookx` app's unit tests
#
# Logs go to ports-logs/, a Markdown table to $GITHUB_STEP_SUMMARY (stdout when unset).
# Every crate is run even when an earlier one failed, and each failing test is listed with its panic message
# (a "Failing tests" block per crate) so one run shows the whole picture. The failed tests are recorded in
# ports-logs/failures-LABEL.tsv and, at the end of `test` and `extra`, judged by ports-verdict.sh against
# build-aux/ports-known-failures.txt: the exit code is non-zero when a test failed that is not listed, or when a listed
# test passes again. The workflow steps are NOT continue-on-error (docs/port-tests.md).
set -uo pipefail
cd "$(dirname "$0")/.."
MODE=${1:?audit|test|extra}
LABEL=${2:-local}
TEST_ARGS=
LOGS=${PORTS_LOGS:-ports-logs}
mkdir -p "$LOGS"
SUMMARY=${GITHUB_STEP_SUMMARY:-/dev/stdout}
CRATES=${PORTS_CRATES:-$(ls crates)}
FAILURES="$LOGS/failures-$LABEL.tsv"
KNOWN=${PORTS_KNOWN:-build-aux/ports-known-failures.txt}

# verdict GROUPS: the step fails on a failure that is not in the known list, and on a listed one that passes again
verdict() {
    local out rc
    out=$(build-aux/ports-verdict.sh "$LABEL" "$1" "$FAILURES" "$KNOWN")
    rc=$?
    printf '%s\n' "$out" >>"$SUMMARY"
    [ "$rc" -eq 0 ] || echo "ports-verdict: $LABEL ($1) has failures, see the summary above" >&2
    return "$rc"
}

# failing_tests LOG: one bullet per failed test with the first line of its panic message
failing_tests() {
    awk '
        /^---- .* stdout ----$/ { name = $2; want = 1; next }
        want && /panicked at/ { loc = $0; getline msg; sub(/^.*panicked at /, "", loc); gsub(/`/, "", msg);
            printf "- `%s` (%s): %s\n", name, substr(loc, 1, 90), substr(msg, 1, 160); want = 0 }
    ' "$1"
}

# run_group LABEL TITLE CARGO_ARGS...: every crate with the same cargo arguments, table plus failing tests
run_group() {
    local label=$1 title=$2 tag=$3
    shift 3
    {
        echo "### $title ($label)"
        echo
        echo "| crate | result | detail |"
        echo "|---|---|---|"
    } >>"$SUMMARY"
    local bad=0 details=""
    for c in $CRATES; do
        [ "$c" = bookx-probe ] && continue # needs KOReader and Unix process groups: a Linux tool
        local log="$LOGS/$tag-$label-$c.log"
        # shellcheck disable=SC2086
        $TMO cargo test --locked -p "$c" "$@" --no-fail-fast -- $TEST_ARGS >"$log" 2>&1
        local rc=$?
        local passed
        passed=$(grep -E "^test result:" "$log" | sed -E 's/.* ([0-9]+) passed.*/\1/' | awk '{ n += $1 } END { if (NR) print n }')
        if [ "$rc" -eq 0 ]; then
            echo "| $c | pass | ${passed:-0} passed |" >>"$SUMMARY"
        else
            bad=$((bad + 1))
            local names
            names=$(tr -d '\r' <"$log" | sed -nE 's/^test (.+) \.\.\. FAILED$/\1/p')
            # a crate that failed without a failing test (build error, timeout) is recorded as `*`
            [ -n "$names" ] || names='*'
            printf '%s\n' "$names" | awk -v g="$tag" -v c="$c" '{ printf "%s\t%s\t%s\n", g, c, $0 }' >>"$FAILURES"
            local why
            why=$(grep -E "^(error|test .* FAILED)" "$log" | head -1 | cut -c1-160 | sed 's/|/\\|/g')
            echo "| $c | **FAIL** | ${passed:-0} passed, $(grep -c '^test .* FAILED' "$log") failed; \`$why\` |" >>"$SUMMARY"
            local list
            list=$(failing_tests "$log")
            [ -n "$list" ] && details+=$'\n'"**$c**"$'\n\n'"$list"$'\n'
        fi
    done
    if [ -n "$details" ]; then
        {
            echo
            echo "<details open><summary>Failing tests ($title, $label)</summary>"
            echo "$details"
            echo "</details>"
            echo
        } >>"$SUMMARY"
    fi
    return "$bad"
}
TMO=
command -v timeout >/dev/null && TMO="timeout 1500"

# macOS only answers on 127.0.0.1; Linux and Windows route all of 127.0.0.0/8. Tests that need several distinct
# loopback hosts (the SSRF guard trusts hosts, not ports) bind these (docs/port-tests.md).
loopback_aliases() {
    [ "$(uname -s)" = Darwin ] || return 0
    for n in 2 11 12 13 14 31 32; do
        sudo -n ifconfig lo0 alias "127.0.0.$n" up 2>/dev/null || ifconfig lo0 alias "127.0.0.$n" up 2>/dev/null || echo "could not add 127.0.0.$n" >&2
    done
}

case "$MODE" in
loopback)
    loopback_aliases
    ;;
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
    loopback_aliases
    : >"$FAILURES"
    run_group "$LABEL" "Unit tests: \`cargo test --lib\` per crate" test --lib
    verdict test
    exit $?
    ;;
extra)
    loopback_aliases
    bad=0
    : >"$FAILURES"
    TEST_ARGS="--skip budget --skip perf"
    run_group "$LABEL" "Integration tests per crate (\`--tests\`, perf budgets skipped)" integ --tests || bad=$((bad + $?))
    TEST_ARGS=
    run_group "$LABEL" "Doctests per crate" doc --doc || bad=$((bad + $?))
    {
        echo "### App unit tests ($LABEL): \`cargo test -p bookx --bin bookx\`"
        echo
    } >>"$SUMMARY"
    log="$LOGS/app-$LABEL.log"
    # shellcheck disable=SC2086
    $TMO cargo test --locked -p bookx --bin bookx --no-fail-fast >"$log" 2>&1
    rc=$?
    echo "$(grep -E '^test result:' "$log" | tail -1) (exit $rc)" >>"$SUMMARY"
    if [ "$rc" -ne 0 ]; then
        bad=$((bad + 1))
        names=$(tr -d '\r' <"$log" | sed -nE 's/^test (.+) \.\.\. FAILED$/\1/p')
        [ -n "$names" ] || names='*'
        printf '%s\n' "$names" | awk '{ printf "app\tbookx\t%s\n", $0 }' >>"$FAILURES"
        {
            echo
            echo "<details open><summary>Failing tests (app, $LABEL)</summary>"
            echo
            failing_tests "$log"
            grep -E "^error" "$log" | head -5
            echo "</details>"
        } >>"$SUMMARY"
    fi
    verdict integ,doc,app
    exit $?
    ;;
*)
    echo "usage: $0 audit|test|extra LABEL" >&2
    exit 2
    ;;
esac

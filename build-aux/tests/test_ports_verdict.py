"""build-aux/ports-verdict.sh and the failure recording of build-aux/ports-steps.sh: a red test is a red step."""
import os
import shutil
import stat
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
VERDICT = os.path.join(ROOT, "build-aux", "ports-verdict.sh")
STEPS = os.path.join(ROOT, "build-aux", "ports-steps.sh")
REAL_KNOWN = os.path.join(ROOT, "build-aux", "ports-known-failures.txt")
BASH = shutil.which("bash")

FAKE_CARGO = """#!/usr/bin/env bash
# a stand-in for cargo: bookx-tts fails (unit and integration tests alike), bookx-broken does not build
crate=
while [ $# -gt 0 ]; do [ "$1" = -p ] && crate=$2; shift; done
case "$crate" in
bookx-tts)
    echo "test a::b ... ok"
    echo "test phonemize::tests::espeak ... FAILED"
    echo "---- phonemize::tests::espeak stdout ----"
    echo "thread 'x' panicked at src/p.rs:1:1:"
    echo "boom"
    echo "test result: FAILED. 1 passed; 1 failed"
    exit 101 ;;
bookx-broken) echo "error: could not compile"; exit 101 ;;
esac
echo "test result: ok. 3 passed; 0 failed"
"""


def verdict(label, groups, failures, known):
    with tempfile.TemporaryDirectory() as d:
        f, k = os.path.join(d, "f.tsv"), os.path.join(d, "known.txt")
        with open(f, "w") as fh:
            fh.write("".join("\t".join(row) + "\n" for row in failures))
        with open(k, "w") as fh:
            fh.write(known)
        r = subprocess.run([BASH, VERDICT, label, groups, f, k], capture_output=True, text=True)
    return r.returncode, r.stdout


KNOWN = (
    "# a comment\n\n"
    "windows-x64 | test | bookx-tts | m::t | espeak path | adhadse | 2026-12-14\n"
    "* | integ | bookx-core | m::u | everywhere | adhadse | 2026-12-14\n"
)


class Verdict(unittest.TestCase):
    def test_nothing_failed_and_nothing_listed_passes(self):
        rc, out = verdict("windows-x64", "test", [], "")
        self.assertEqual(rc, 0, out)
        self.assertIn("no failing test", out)

    def test_an_unlisted_failure_fails_the_step(self):
        rc, out = verdict("windows-x64", "test", [("test", "bookx-tts", "m::new")], "")
        self.assertEqual(rc, 1)
        self.assertIn("`m::new`", out)
        self.assertIn("not in build-aux/ports-known-failures.txt", out)

    def test_a_listed_failure_is_allowed(self):
        rc, out = verdict("windows-x64", "test", [("test", "bookx-tts", "m::t")], KNOWN)
        self.assertEqual(rc, 0, out)
        self.assertIn("besides the known ones", out)
        self.assertIn("espeak path", out)

    def test_a_listed_test_that_passes_again_fails_the_step(self):
        rc, out = verdict("windows-x64", "test", [], KNOWN)
        self.assertEqual(rc, 1)
        self.assertIn("passing now", out)
        self.assertIn("`m::t`", out)

    def test_the_label_and_the_group_scope_the_list(self):
        # another platform and another group never make an entry stale
        self.assertEqual(verdict("macos-arm64", "test", [], KNOWN)[0], 0)
        self.assertEqual(verdict("windows-x64", "doc", [], KNOWN)[0], 0)
        # `*` is every platform
        self.assertEqual(verdict("macos-arm64", "integ", [], KNOWN)[0], 1)
        self.assertEqual(verdict("macos-arm64", "integ", [("integ", "bookx-core", "m::u")], KNOWN)[0], 0)

    def test_a_failure_of_a_group_this_step_did_not_run_is_ignored(self):
        self.assertEqual(verdict("windows-x64", "test", [("integ", "bookx-tts", "m::new")], "")[0], 0)

    def test_a_listed_failure_in_another_group_or_crate_does_not_cover_it(self):
        rc, _ = verdict("windows-x64", "test,integ", [("integ", "bookx-tts", "m::t")], KNOWN)
        self.assertEqual(rc, 1)
        rc, _ = verdict("windows-x64", "test", [("test", "bookx-core", "m::t")], KNOWN)
        self.assertEqual(rc, 1)

    def test_a_crate_that_did_not_finish_is_a_failure_and_makes_its_listed_tests_unjudged(self):
        rc, out = verdict("windows-x64", "test", [("test", "bookx-tts", "*")], KNOWN)
        self.assertEqual(rc, 1)
        self.assertIn("`*`", out)
        self.assertNotIn("passing now", out)

    def test_an_incomplete_line_fails_the_step(self):
        rc, out = verdict("windows-x64", "test", [], "windows-x64 | test | bookx-tts | m::t | no owner\n")
        self.assertEqual(rc, 1)
        self.assertIn("need `label", out)
        rc, _ = verdict("windows-x64", "test", [], "windows-x64 | test | c | t | why | | 2026-12-14\n")
        self.assertEqual(rc, 1)

    def test_the_real_list_is_well_formed_and_empty_or_justified(self):
        with open(REAL_KNOWN) as fh:
            lines = [l for l in fh.read().splitlines() if l.strip() and not l.startswith("#")]
        for l in lines:
            self.assertEqual(len([p for p in l.split("|") if p.strip()]), 7, l)
        rc, out = verdict("none", "test,integ,doc,app", [], "")
        self.assertEqual(rc, 0, out)


class Steps(unittest.TestCase):
    """ports-steps.sh test LABEL with a fake cargo: the failures are recorded and judged."""

    def run_steps(self, known, crates="bookx-core bookx-tts"):
        with tempfile.TemporaryDirectory() as d:
            bindir = os.path.join(d, "bin")
            os.mkdir(bindir)
            cargo = os.path.join(bindir, "cargo")
            with open(cargo, "w") as fh:
                fh.write(FAKE_CARGO)
            os.chmod(cargo, os.stat(cargo).st_mode | stat.S_IEXEC)
            kn = os.path.join(d, "known.txt")
            with open(kn, "w") as fh:
                fh.write(known)
            summary = os.path.join(d, "summary.md")
            env = dict(
                os.environ,
                PATH=bindir + os.pathsep + os.environ["PATH"],
                PORTS_LOGS=os.path.join(d, "logs"),
                PORTS_CRATES=crates,
                PORTS_KNOWN=kn,
                GITHUB_STEP_SUMMARY=summary,
            )
            r = subprocess.run([BASH, STEPS, "test", "windows-x64"], capture_output=True, text=True, env=env, cwd=ROOT)
            with open(summary) as fh:
                text = fh.read()
            with open(os.path.join(d, "logs", "failures-windows-x64.tsv")) as fh:
                rec = fh.read()
        return r.returncode, text, rec

    def test_a_failing_test_that_is_not_listed_fails_the_step_but_every_crate_runs(self):
        rc, text, rec = self.run_steps("")
        self.assertEqual(rc, 1)
        self.assertEqual(rec, "test\tbookx-tts\tphonemize::tests::espeak\n")
        self.assertIn("| bookx-core | pass |", text)
        self.assertIn("| bookx-tts | **FAIL** |", text)
        self.assertIn("FAILED", text)

    def test_a_crate_that_does_not_build_is_recorded_as_a_crate_failure(self):
        rc, _, rec = self.run_steps("", "bookx-broken")
        self.assertEqual(rc, 1)
        self.assertEqual(rec, "test\tbookx-broken\t*\n")

    def test_the_same_failure_listed_passes_the_step(self):
        known = "windows-x64 | test | bookx-tts | phonemize::tests::espeak | why | me | 2026-12-14\n"
        rc, text, _ = self.run_steps(known)
        self.assertEqual(rc, 0, text)
        self.assertIn("besides the known ones", text)

    def test_a_listed_test_that_passes_fails_the_step(self):
        known = (
            "windows-x64 | test | bookx-tts | phonemize::tests::espeak | why | me | 2026-12-14\n"
            "windows-x64 | test | bookx-core | m::gone | why | me | 2026-12-14\n"
        )
        rc, text, _ = self.run_steps(known)
        self.assertEqual(rc, 1)
        self.assertIn("passing now", text)


if __name__ == "__main__":
    unittest.main()

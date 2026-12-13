import contextlib
import importlib.util
import io
import json
import os
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
BUILD_AUX = os.path.dirname(HERE)


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, os.path.join(BUILD_AUX, file))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


chk = load("check_feature_matrix", "check-feature-matrix.py")
gen = load("gen_feature_matrix", "gen-feature-matrix.py")

MATRIX = """
[wiki]
exempt_sections = ["questions-and-answers"]
[wiki.exempt_pages]
"index.md" = "landing"

[[area]]
id = "lib"
title = "Library"
kind = "gui"

[[area]]
id = "cli"
title = "CLI"
kind = "logic"

[[feature]]
id = "lib.open"
area = "lib"
title = "Open a book"
src = "src/open.rs"
wiki = ["library.md#opening"]
ui = ["open_book", "sidebar_*"]
win = ["open_win"]
mac = ["@cli"]
cargo = ["bookx/open"]

[[feature]]
id = "cli.convert"
area = "cli"
title = "Convert"
src = "crates/x"
wiki = ["library.md#converting"]
cargo = ["x/conv"]
na = { macos = "no such thing on a Mac" }

[[planned]]
id = "planned.later"
title = "Later"
src = "docs/remaining.md"
"""


def tree(matrix=MATRIX, wiki_extra="", baseline=None, write_doc=True):
    root = tempfile.mkdtemp()

    def put(rel, text):
        p = os.path.join(root, rel)
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, "w", encoding="utf8") as f:
            f.write(text)

    put("build-aux/feature-matrix.toml", matrix)
    put("build-aux/ui-tests.sh", "scenario open_book 'x' 'y'\nscenario sidebar_a 'x'\nscenario sidebar_b 'x'\n")
    put("build-aux/session/scenarios.py", "@scenario\ndef session_one(h):\n    pass\n")
    put("build-aux/ports-scenarios/scenarios/open_win.toml", 'title = "t"\nmode = "semi"\n')
    put("build-aux/ports-scenarios/scenarios/only_mac.toml", 'title = "t"\nos = ["macos"]\n')
    put("build-aux/ports-scenarios-macos/start.scn", "script=quit\n")
    put("build-aux/ports-scenarios-macos/run.sh", 'echo "== B: bookx-cli"\n')
    put("build-aux/ports-smoke.sh", "check \"the reader opened the book\" 0\n")
    put("wiki/docs/library.md", "# Library\n\n## Opening\n\n## Converting\n\n## Questions and answers\n" + wiki_extra)
    put("wiki/docs/index.md", "# Home\n\n## Marketing\n")
    put("src/open.rs", "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {}\n}\n")
    put("crates/x/tests/conv.rs", "#[test]\nfn a() {}\n")
    put("crates/x/src/lib.rs", "")
    if baseline is not None:
        put("build-aux/feature-matrix-baseline.json", json.dumps(baseline))
    if write_doc:
        data = chk.load(root)
        cells, _ = chk.evaluate(data, chk.World(root))
        put("docs/port-feature-matrix.md", gen.render(data, cells))
    return root


def problems(root):
    data = chk.load(root)
    world = chk.World(root)
    cells, p = chk.evaluate(data, world)
    return chk.validate_structure(data) + p + chk.check_wiki(data, world), data, cells


def run(root, **kw):
    err = io.StringIO()
    with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
        rc = chk.run(root, **kw)
    return rc, err.getvalue()


GOOD_BASELINE = {"untested": {"linux": 0, "windows": 0, "macos": 0}, "unit_only": {"linux": 9, "windows": 9, "macos": 9}}


class Slugs(unittest.TestCase):
    def test_slug_rules(self):
        self.assertEqual(chk.slug("Output formats (Convert To)"), "output-formats-convert-to")
        self.assertEqual(chk.slug("History and restoring { #history }"), "history")
        self.assertEqual(chk.slug("Favourites, ratings and tags"), "favourites-ratings-and-tags")

    def test_repeated_headings_and_fences(self):
        text = "# A\n## Health\n```\n## not a heading\n```\n## Health\n### Sub\n"
        self.assertEqual(chk.headings(text), [(1, "a"), (2, "health"), (2, "health_1"), (3, "sub")])


class Cells(unittest.TestCase):
    def test_statuses_per_platform(self):
        root = tree(baseline=GOOD_BASELINE)
        p, data, cells = problems(root)
        self.assertEqual(p, [])
        c = cells["lib.open"]
        self.assertEqual(c["linux"]["status"], "auto")  # a scenario and a glob
        self.assertEqual(c["windows"]["status"], "semi")  # the scenario file says semi
        self.assertEqual(c["macos"]["status"], "auto")  # a run.sh part
        self.assertEqual(cells["cli.convert"]["linux"]["status"], "auto")  # a GTK-free feature: the Rust test is end to end
        self.assertEqual(cells["cli.convert"]["macos"]["status"], "na")

    def test_gui_feature_with_only_unit_tests_is_unit_and_nothing_is_untested(self):
        m = MATRIX.replace('ui = ["open_book", "sidebar_*"]\nwin = ["open_win"]\nmac = ["@cli"]\n', "")
        p, _, cells = problems(tree(m))
        self.assertEqual(p, [])
        self.assertEqual({cells["lib.open"][x]["status"] for x in chk.PLATFORMS}, {"unit"})

    def test_nothing_named_is_untested(self):
        m = MATRIX.replace('ui = ["open_book", "sidebar_*"]\nwin = ["open_win"]\nmac = ["@cli"]\ncargo = ["bookx/open"]\n', "")
        _, _, cells = problems(tree(m))
        self.assertEqual({cells["lib.open"][x]["status"] for x in chk.PLATFORMS}, {"untested"})

    def test_by_hand_is_semi_or_manual(self):
        m = MATRIX.replace('win = ["open_win"]\n', 'by_hand = { windows = "manual: a real PC", macos = "semi: VM" }\n')
        _, _, cells = problems(tree(m))
        self.assertEqual(cells["lib.open"]["windows"]["status"], "manual")
        self.assertEqual(cells["lib.open"]["macos"]["status"], "auto")  # run.sh part beats a semi note
        bad = MATRIX.replace('win = ["open_win"]\n', 'by_hand = { windows = "looked at it" }\n')
        p, _, _ = problems(tree(bad))
        self.assertTrue(any("must start with" in x for x in p))


class MissingTests(unittest.TestCase):
    def test_every_kind_of_reference_must_exist(self):
        for old, new, needle in [
            ('"open_book", ', '"nope", ', "ui scenario `nope`"),
            ('"sidebar_*"', '"zzz_*"', "`zzz_*`"),
            ('win = ["open_win"]', 'win = ["gone"]', "Windows scenario `gone`"),
            ('mac = ["@cli"]', 'mac = ["@lock"]', "macOS scenario `@lock`"),
            ('cargo = ["bookx/open"]', 'cargo = ["bookx/missing"]', "cargo ref `bookx/missing`"),
            ('cargo = ["x/conv"]', 'cargo = ["y/conv"]', "cargo ref `y/conv`"),
        ]:
            with self.subTest(needle=needle):
                p, _, _ = problems(tree(MATRIX.replace(old, new)))
                self.assertTrue(any(needle in x for x in p), p)

    def test_a_module_without_a_test_does_not_count(self):
        root = tree()
        with open(os.path.join(root, "src/open.rs"), "w") as f:
            f.write("fn nothing() {}\n")
        p, _, _ = problems(root)
        self.assertTrue(any("bookx/open" in x for x in p))

    def test_a_windows_scenario_for_another_os_does_not_count(self):
        p, _, _ = problems(tree(MATRIX.replace('"open_win"', '"only_mac"')))
        self.assertTrue(any("not for Windows" in x for x in p), p)

    def test_na_with_tests_or_without_reason_is_refused(self):
        p, _, _ = problems(tree(MATRIX.replace('na = { macos = "no such thing on a Mac" }', 'mac = ["start"]\nna = { macos = "x" }')))
        self.assertTrue(any("n/a on macos but lists" in x for x in p), p)
        p, _, _ = problems(tree(MATRIX.replace('"no such thing on a Mac"', '""')))
        self.assertTrue(any("needs a reason" in x for x in p), p)

    def test_unknown_key_and_duplicate_id(self):
        p, _, _ = problems(tree(MATRIX.replace('src = "src/open.rs"', 'src = "src/open.rs"\nwindows = ["x"]')))
        self.assertTrue(any("unknown key `windows`" in x for x in p), p)
        p, _, _ = problems(tree(MATRIX.replace('id = "cli.convert"', 'id = "lib.open"')))
        self.assertTrue(any("duplicate id" in x for x in p), p)


class Wiki(unittest.TestCase):
    def test_a_new_wiki_section_needs_a_feature(self):
        p, _, _ = problems(tree(wiki_extra="\n## Brand new feature\n"))
        self.assertEqual([x for x in p if "brand-new-feature" in x][0][:40], "wiki section `library.md#brand-new-featu")

    def test_questions_and_exempt_pages_need_nothing(self):
        p, _, _ = problems(tree())
        self.assertEqual(p, [])

    def test_a_feature_cannot_name_a_missing_section(self):
        p, _, _ = problems(tree(MATRIX.replace("library.md#opening", "library.md#opned")))
        self.assertTrue(any("`library.md#opned` does not exist" in x for x in p), p)


class Ratchet(unittest.TestCase):
    def test_passes_with_room_and_fails_when_untested_grows(self):
        self.assertEqual(run(tree(baseline=GOOD_BASELINE))[0], 0)
        m = MATRIX.replace('ui = ["open_book", "sidebar_*"]\nwin = ["open_win"]\nmac = ["@cli"]\ncargo = ["bookx/open"]\n', "")
        rc, err = run(tree(m, baseline=GOOD_BASELINE))
        self.assertEqual(rc, 1)
        self.assertIn("untested cells, the baseline allows 0", err)

    def test_unit_only_cannot_grow_either(self):
        m = MATRIX.replace('ui = ["open_book", "sidebar_*"]\nwin = ["open_win"]\nmac = ["@cli"]\n', "")
        rc, err = run(tree(m, baseline={"untested": {"linux": 0, "windows": 0, "macos": 0}, "unit_only": {"linux": 0, "windows": 0, "macos": 0}}))
        self.assertEqual(rc, 1)
        self.assertIn("unit-only", err)

    def test_update_baseline_only_lowers(self):
        root = tree(baseline={"untested": {"linux": 5, "windows": 5, "macos": 5}, "unit_only": {"linux": 0, "windows": 0, "macos": 0}})
        run(root, update_baseline=True)
        with open(os.path.join(root, "build-aux/feature-matrix-baseline.json")) as f:
            now = json.load(f)
        self.assertEqual(now["untested"], {"linux": 0, "windows": 0, "macos": 0})
        self.assertEqual(now["unit_only"], {"linux": 0, "windows": 0, "macos": 0})  # never raised to what is true now


class Generated(unittest.TestCase):
    def test_a_stale_document_fails(self):
        root = tree(baseline=GOOD_BASELINE)
        with open(os.path.join(root, "docs/port-feature-matrix.md"), "a") as f:
            f.write("edited by hand\n")
        rc, err = run(root)
        self.assertEqual(rc, 1)
        self.assertIn("out of date", err)

    def test_document_has_totals_and_lists(self):
        root = tree(baseline=GOOD_BASELINE)
        with open(os.path.join(root, "docs/port-feature-matrix.md")) as f:
            text = f.read()
        self.assertIn("| Linux | 2 | 0 | 0 | 0 | 0 | 0 |", text)
        self.assertIn("### macOS: 0 untested", text)
        self.assertIn("n/a (no such thing on a Mac)", text)
        self.assertIn("`planned.later`", text)


class TheRealMatrix(unittest.TestCase):
    def test_the_repository_matrix_is_consistent(self):
        rc, err = run(chk.ROOT)
        self.assertEqual(rc, 0, err)


if __name__ == "__main__":
    unittest.main()

import hashlib
import importlib.util
import io
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("ts", os.path.join(HERE, "..", "terminal-shot.py"))
ts = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ts)


def text_of(lines):
    return ["".join(t for t, _, _ in line) for line in lines]


@unittest.skipUnless(ts.Image is not None and ts.find_font(), "Pillow or a monospace font is missing")
class Render(unittest.TestCase):
    def test_same_input_same_picture(self):
        a = ts.render("bookx-cli x", "one\ntwo\n", "light")
        b = ts.render("bookx-cli x", "one\ntwo\n", "light")
        self.assertEqual(hashlib.sha256(a.tobytes()).hexdigest(), hashlib.sha256(b.tobytes()).hexdigest())

    def test_dark_differs_from_light_and_grows_with_lines(self):
        light = ts.render("c", "x", "light")
        dark = ts.render("c", "x", "dark")
        self.assertNotEqual(light.tobytes(), dark.tobytes())
        self.assertGreater(ts.render("c", "x\ny\nz", "light").height, light.height)

    def test_is_framed_with_a_transparent_margin(self):
        img = ts.render("c", "x", "light")
        self.assertEqual(img.mode, "RGBA")
        self.assertEqual(img.getpixel((0, 0))[3], 0)


class Text(unittest.TestCase):
    def test_colours_are_kept_and_other_escapes_dropped(self):
        lines = ts.parse_ansi("\x1b[1;31mred\x1b[0m plain\x1b[2K\x1b]0;title\x07 end")
        self.assertEqual(text_of(lines), ["red plain end"])
        self.assertEqual(lines[0][0], ("red", 1, True))
        self.assertEqual(lines[0][1][1:], (None, False))

    def test_carriage_return_keeps_the_last_text(self):
        self.assertEqual(text_of(ts.parse_ansi("10%\r50%\r100% done\nnext")), ["100% done", "next"])

    def test_trailing_blank_lines_and_tabs(self):
        self.assertEqual(text_of(ts.parse_ansi("a\tb\n\n\n")), ["a        b"])

    def test_wrap_at_the_column(self):
        rows = ts.wrap(ts.parse_ansi("abcdefghij"), 4)
        self.assertEqual(text_of(rows), ["abcd", "efgh", "ij"])

    def test_wrap_keeps_runs_and_colours(self):
        rows = ts.wrap([[("ab", 1, False), ("cdef", None, False)]], 4)
        self.assertEqual(text_of(rows), ["abcd", "ef"])
        self.assertEqual(rows[0][0], ("ab", 1, False))

    def test_cut_marks_the_hidden_lines(self):
        lines = ts.parse_ansi("\n".join(str(i) for i in range(10)))
        self.assertEqual(text_of(ts.cut(lines, head=2, tail=1)), ["0", "1", "(7 lines not shown)", "9"])
        self.assertEqual(len(ts.cut(lines, head=5, tail=5)), 10)
        self.assertEqual(ts.cut(lines), lines)

    def test_masking_paths_and_private_addresses(self):
        out = ts.mask("at /tmp/x/home/Books on 192.168.1.162 and 10.0.0.7, 8.8.8.8", [("/tmp/x/home", "~")])
        self.assertEqual(out, "at ~/Books on 192.168.1.20 and 192.168.1.20, 8.8.8.8")


class Manifest(unittest.TestCase):
    def test_parse(self):
        m = ts.parse_manifest("# c\n[a-b]\npage = x.md\nrun = $CLI one\n  two\n\n[c]\nhead = 3\n")
        self.assertEqual(list(m), ["a-b", "c"])
        self.assertEqual(m["a-b"], {"page": "x.md", "run": "$CLI one two"})
        self.assertEqual(m["c"], {"head": "3"})

    def test_garbage_is_an_error(self):
        with self.assertRaises(ValueError):
            ts.parse_manifest("[a]\nnot a pair\n")

    def test_the_real_manifest_parses_and_names_its_page(self):
        with open(os.path.join(HERE, "..", "wiki-terminal.txt"), encoding="utf-8") as f:
            m = ts.parse_manifest(f.read())
        self.assertTrue(m)
        for name, e in m.items():
            self.assertIn("run", e, name)
            self.assertTrue(e.get("page", "").endswith(".md"), name)

    def test_a_command_is_run_for_real(self):
        import tempfile
        with tempfile.TemporaryDirectory() as d:
            cli = os.path.join(d, "fake-cli")
            with open(cli, "w") as f:
                f.write("#!/bin/sh\necho \"hello $HOME\"\n")
            os.chmod(cli, 0o755)
            work = os.path.join(d, "w")
            os.makedirs(work)
            shown, out = ts.run_entry({"run": "$CLI --x"}, cli, os.path.join(HERE, "..", ".."), work)
            self.assertEqual(shown, "bookx-cli --x")
            self.assertEqual(out.strip(), "hello ~")


if __name__ == "__main__":
    unittest.main()

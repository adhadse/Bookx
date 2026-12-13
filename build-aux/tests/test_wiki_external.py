import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
BUILD = os.path.join(HERE, "..")


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, os.path.join(BUILD, file))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


ext_mod = load("wiki_external", "wiki-external.py")
cwp = load("cwp", "check-wiki-pictures.py")

GOOD = {"page": "a.md", "os": "windows", "source": "windows/x.png", "crop": "1,2,30,40", "width": "900",
        "captured": "2026-12-13, Windows 11 in a virtual machine"}


def problems(entry, pages=None, alts=None, sizes=None, reserved=()):
    return cwp.external_problems({"pic": entry}, ext_mod.crop_box, {"a.md": ["pic"]} if pages is None else pages,
                                 {("a.md", "pic"): "Bookx on Windows 11"} if alts is None else alts, sizes or {}, reserved)


class Manifest(unittest.TestCase):
    def test_blocks_are_read(self):
        path = os.path.join(HERE, "wiki-external-test.txt")
        text = "# comment\n[one]\npage = a.md b.md\nos = macos\ncaptured = x # not a comment\n\n[two]\npage = c.md\n"
        with open(path, "w", encoding="utf8") as f:
            f.write(text)
        try:
            got = ext_mod.entries(path)
        finally:
            os.remove(path)
        self.assertEqual(list(got), ["one", "two"])
        self.assertEqual(got["one"]["page"], "a.md b.md")
        self.assertEqual(got["one"]["captured"], "x # not a comment")

    def test_crop_box(self):
        self.assertIsNone(ext_mod.crop_box(None))
        self.assertEqual(ext_mod.crop_box("1,2,3,4"), (1, 2, 3, 4))
        for bad in ("1,2,3", "5,5,2,9", "a,b,c,d"):
            with self.assertRaises(ValueError):
                ext_mod.crop_box(bad)

    def test_the_real_manifest_is_clean(self):
        ext, crop_box = cwp.external_pictures()
        self.assertTrue(ext)
        self.assertEqual(cwp.external_problems(ext, crop_box, cwp.manifest(), {}, {}), [])


class Rules(unittest.TestCase):
    def test_a_good_entry_passes(self):
        self.assertEqual(problems(GOOD), [])

    def test_every_key_is_required(self):
        for key in ("page", "os", "source", "captured"):
            e = dict(GOOD)
            del e[key]
            self.assertTrue(any(f"no {key}" in p for p in problems(e)), key)

    def test_the_source_must_be_a_capture_of_that_system(self):
        self.assertTrue(any("source must be below windows/" in p for p in problems(dict(GOOD, source="macos/x.png"))))
        self.assertTrue(any("os must be" in p for p in problems(dict(GOOD, os="linux", source="linux/x.png"))))

    def test_the_page_must_list_and_show_it_and_the_alt_must_name_the_system(self):
        self.assertTrue(any("must list pic" in p for p in problems(GOOD, pages={"a.md": []})))
        self.assertTrue(any("alt text" in p for p in problems(GOOD, alts={("a.md", "pic"): "A window"})))
        self.assertEqual(problems(dict(GOOD, os="macos", source="macos/x.png"), alts={("a.md", "pic"): "Bookx on a Mac"}), [])

    def test_a_big_file_and_a_reserved_name_are_refused(self):
        big = {"pic-light.png": cwp.EXTERNAL_MAX_BYTES + 1}
        self.assertTrue(any("over the" in p for p in problems(GOOD, sizes=big)))
        self.assertTrue(any("also a terminal picture" in p for p in problems(GOOD, reserved={"pic"})))

    def test_a_bad_crop_is_reported(self):
        self.assertTrue(any("crop needs" in p for p in problems(dict(GOOD, crop="9,9,1,1"))))


if __name__ == "__main__":
    unittest.main()

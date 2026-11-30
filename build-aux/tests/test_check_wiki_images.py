import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("cwi", os.path.join(HERE, "..", "check-wiki-images.py"))
cwi = importlib.util.module_from_spec(spec)
spec.loader.exec_module(cwi)

PAGE = """# Title

Intro without picture is fine (level 1).

## Has one

![alt](assets/a-light.png#only-light)

## Container

### Child with figure

<figure markdown="1">
<img src="assets/b.png">
</figure>

### Child without

text

## Admonition

??? question "Why"
    ![x](assets/c.png)

## Fenced

text

```
![not](a-picture.png)
```

### Deep

#### Deeper

![d](assets/d.png)

## Video

<video poster="assets/p.png"></video>
"""


class Images(unittest.TestCase):
    def test_offenders(self):
        bad = [s["slug"] for s in cwi.offenders(PAGE)]
        self.assertEqual(bad, ["child-without", "fenced"])

    def test_deeper_heading_belongs_to_its_section(self):
        slugs = [s["slug"] for s in cwi.offenders(PAGE)]
        self.assertNotIn("deep", slugs)

    def test_container_is_exempt_but_not_with_text(self):
        self.assertEqual(cwi.offenders("## A\n\n### B\n\n![x](a.png)\n"), [])
        self.assertEqual([s["slug"] for s in cwi.offenders("## A\n\ntext\n\n### B\n\n![x](a.png)\n")], ["a"])

    def test_duplicate_slugs_are_numbered(self):
        slugs = [s["slug"] for s in cwi.sections("## A\n\n## A\n\n")]
        self.assertEqual(slugs, ["a", "a-1"])

    def test_ratchet(self):
        found = {"p.md": cwi.offenders("## A\n\ntext\n\n## B\n\n![x](a.png)\n")}
        new, stale = cwi.compare(found, {"p.md": ["a"]})
        self.assertEqual((new, stale), ([], []))
        new, stale = cwi.compare(found, {})
        self.assertEqual([(p, s["slug"]) for p, s in new], [("p.md", "a")])
        new, stale = cwi.compare(found, {"p.md": ["a", "b"]})
        self.assertEqual(stale, [("p.md", "b")])

    def test_nav_pages(self):
        pages = cwi.nav_pages('x = 1\nnav = [\n { "Home" = "index.md" },\n { "U" = ["a.md", { "M" = "b.md" }] },\n]\nother = "c.md"\n')
        self.assertEqual(pages, ["index.md", "a.md", "b.md"])

    def test_the_real_wiki_matches_its_baseline(self):
        found, _ = cwi.scan()
        new, stale = cwi.compare(found, cwi.load_baseline())
        self.assertEqual([(p, s["slug"]) for p, s in new], [])
        self.assertEqual(stale, [])


if __name__ == "__main__":
    unittest.main()

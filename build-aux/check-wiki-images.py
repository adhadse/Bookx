#!/usr/bin/env python3
"""Every section and subsection of the public wiki carries at least one picture (ratchet).

    build-aux/check-wiki-images.py            # check (run by build-aux/wiki.sh and CI)
    build-aux/check-wiki-images.py --list     # every offender with page, heading and line
    build-aux/check-wiki-images.py --update   # drop baseline entries that are fixed (never adds one)
    build-aux/check-wiki-images.py --init     # (re)write the baseline from scratch: only for the first run

The rule (owner decision: "at least one image for each section/subsection"):
  * the pages of the nav in wiki/zensical.toml are checked; every `##` and `###` heading is a section;
  * the section's own text is everything up to the next `##` or `###` heading (a `####` or deeper heading belongs
    to the section it is in), so a picture in a `###` does not satisfy its `##`;
  * a picture is a Markdown image `![..](..)`, an `<img>`, a `<figure>`, a `<picture>` or a `<video>` (its poster),
    anywhere in the section's text, also inside an admonition or a `??? question` block; not inside a code fence;
  * the only exemption: a heading that is a pure container, i.e. has no text of its own (blank lines only) and is
    followed by a `###` heading. Everything else needs a picture: a screenshot, a terminal picture
    (build-aux/terminal-shot.py) or a clearly labelled diagram. Questions in an FAQ and "Limits" sections are NOT
    exempt: a `??? question` block inside a section counts for it, and a section that is only a list of limits
    gets a diagram or the picture of the thing that is limited.

Ratchet: build-aux/wiki-images-baseline.json lists the sections that had no picture when the rule was introduced
(page + heading slug). The check fails for
  * an offender that is not in the baseline (a new or changed section without a picture), and
  * a baseline entry that now has a picture, or whose heading no longer exists (so the list only shrinks; run
    --update to remove it).
It prints the number of sections, offenders and baselined offenders. Standard library only.
"""
import argparse
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOCS = os.path.join(ROOT, "wiki", "docs")
CONFIG = os.path.join(ROOT, "wiki", "zensical.toml")
BASELINE = os.path.join(ROOT, "build-aux", "wiki-images-baseline.json")

FENCE = re.compile(r"^\s*(```|~~~)")
HEADING = re.compile(r"^(#{1,6})\s+(.*?)\s*#*\s*$")
IMAGE = re.compile(r"!\[[^\]]*\]\([^)\s]+|<(?:img|figure|picture|video)\b", re.I)


def slug(text):
    text = re.sub(r"<[^>]+>", "", text)
    text = re.sub(r"\[([^\]]*)\]\([^)]*\)", r"\1", text)
    text = text.replace("`", "").strip().lower()
    return "".join("-" if ch == " " else ch for ch in text if ch.isalnum() or ch in "-_ ")


def sections(text):
    """[{slug, title, level, line, has_image, empty, next_level}] for every `##` and `###` heading."""
    out = []
    seen = {}
    cur = None
    fenced = False
    for n, raw in enumerate(text.splitlines(), 1):
        if FENCE.match(raw):
            fenced = not fenced
            continue
        if fenced:
            continue
        m = HEADING.match(raw)
        if m and len(m.group(1)) in (2, 3):
            if cur is not None:
                cur["next_level"] = len(m.group(1))
            title = m.group(2)
            s = slug(title)
            seen[s] = seen.get(s, 0) + 1
            if seen[s] > 1:
                s = f"{s}-{seen[s] - 1}"
            cur = {"slug": s, "title": title, "level": len(m.group(1)), "line": n,
                   "has_image": False, "empty": True, "next_level": None}
            out.append(cur)
            continue
        if cur is None or m:
            continue
        if raw.strip():
            cur["empty"] = False
        if IMAGE.search(raw):
            cur["has_image"] = True
    return out


def offenders(text):
    """The sections without a picture, container headings excepted."""
    found = []
    for s in sections(text):
        if s["has_image"]:
            continue
        if s["empty"] and s["level"] == 2 and s["next_level"] == 3:
            continue
        found.append(s)
    return found


def nav_pages(config_text):
    start = config_text.index("nav = [")
    depth = 0
    end = start
    for i in range(config_text.index("[", start), len(config_text)):
        depth += config_text[i] == "["
        depth -= config_text[i] == "]"
        if depth == 0:
            end = i
            break
    return re.findall(r'"([^"]+\.md)"', config_text[start:end])


def scan(docs=DOCS, config=CONFIG):
    with open(config, encoding="utf-8") as f:
        pages = nav_pages(f.read())
    result = {}
    total = 0
    for page in pages:
        with open(os.path.join(docs, page), encoding="utf-8") as f:
            text = f.read()
        total += len(sections(text))
        bad = offenders(text)
        if bad:
            result[page] = bad
    return result, total


def compare(found, baseline):
    """(new offenders [(page, section)], stale baseline entries [(page, slug, why)])."""
    new = []
    stale = []
    for page, bad in found.items():
        known = set(baseline.get(page, []))
        new += [(page, s) for s in bad if s["slug"] not in known]
    for page, slugs in baseline.items():
        bad = {s["slug"] for s in found.get(page, [])}
        for s in slugs:
            if s not in bad:
                stale.append((page, s))
    return new, stale


def load_baseline(path=BASELINE):
    try:
        with open(path, encoding="utf-8") as f:
            return json.load(f)["pages"]
    except FileNotFoundError:
        return {}


def write_baseline(pages, path=BASELINE):
    data = {"comment": "Wiki sections without a picture when the rule was introduced. Only shrinks: see build-aux/check-wiki-images.py.",
            "pages": {p: sorted(s) for p, s in sorted(pages.items()) if s}}
    with open(path, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=1)
        f.write("\n")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--update", action="store_true")
    ap.add_argument("--init", action="store_true")
    args = ap.parse_args(argv)
    found, total = scan()
    baseline = load_baseline()
    if args.init:
        write_baseline({p: [s["slug"] for s in bad] for p, bad in found.items()})
        print(f"baseline written: {sum(len(b) for b in found.values())} sections of {total}")
        return 0
    new, stale = compare(found, baseline)
    count = sum(len(b) for b in found.values())
    if args.list:
        for page, bad in found.items():
            for s in bad:
                print(f"wiki/docs/{page}:{s['line']}: {'#' * s['level']} {s['title']}")
    if args.update:
        if new:
            print("refusing to update: there are new offenders (add pictures, never baseline them)", file=sys.stderr)
        else:
            write_baseline({p: [s["slug"] for s in bad] for p, bad in found.items()})
            print(f"baseline updated: {count} left ({len(stale)} removed)")
            return 0
    for page, s in new:
        print(f"wiki/docs/{page}:{s['line']}: section '{s['title']}' has no picture "
              "(add a screenshot, a terminal picture or a labelled diagram; see AGENTS.md)", file=sys.stderr)
    for page, s in stale:
        print(f"{page}: '{s}' is in build-aux/wiki-images-baseline.json but now has a picture or is gone: "
              "run build-aux/check-wiki-images.py --update", file=sys.stderr)
    print(f"wiki images: {total} sections, {count} without a picture ({count - len(new)} baselined, {len(new)} new)")
    return 1 if new or stale else 0


if __name__ == "__main__":
    sys.exit(main())

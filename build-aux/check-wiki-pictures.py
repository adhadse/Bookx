#!/usr/bin/env python3
"""Checks the pictures of the public wiki against build-aux/wiki-pictures.txt (standard library only):

  * every picture of the manifest exists as assets/<name>-light.png and -dark.png and is shown by its page, in both styles
    (`![..](assets/x-light.png#only-light)` and `![..](assets/x-dark.png#only-dark)`) with alt text;
  * every picture a page shows is in the manifest for that page, so a scene (build-aux/session/scenarios_wiki*.py) takes it;
  * no asset is unused (no orphans);
  * pictures captured outside this repository (Windows and macOS windows, build-aux/wiki-external.txt, made into assets by
    build-aux/wiki-external.py) count as taken by that tool; each block needs its source, the OS and when/where it was captured, the
    page(s) must list and show it, the alt text must name the operating system, and each file stays under a size limit;
  * terminal pictures (build-aux/wiki-terminal.txt) and diagrams (build-aux/wiki-diagrams.py) count as taken by their tool;
    the page a terminal entry names must list it in the manifest;
  * every scene named in the manifest's scene list exists in the scenario files and every picture's scene is run by
    build-aux/wiki-screenshots.sh;
  * the feature pages each have the pictures they should (a minimum per page);
  * the assets stay below the size budget (30 MB);
  * the short videos of build-aux/wiki-videos.txt: each exists as -light/-dark .mp4 and .webm with a poster, is shown by its page in
    both styles in a <video controls muted loop data-clip> (assets/videos.js plays it; no autoplay attribute, so reduced motion holds) with a description (aria-describedby -> the figcaption), has a scene in
    build-aux/session/scenarios_wiki_video.py, and no clip is orphaned or over its size budget (build-aux/wiki_video.py).

  build-aux/check-wiki-pictures.py [--budget-mb 30]
"""
import os
import re
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
DOCS = os.path.join(ROOT, "wiki", "docs")
ASSETS = os.path.join(DOCS, "assets")
MANIFEST = os.path.join(ROOT, "build-aux", "wiki-pictures.txt")
SHOTS = os.path.join(ROOT, "build-aux", "wiki-screenshots.sh")
SCENES = os.path.join(ROOT, "build-aux", "session")
MIN_PICTURES = {"library.md": 8, "reading.md": 8, "editing.md": 8, "preferences.md": 6, "getting-started.md": 1,
                "read-aloud.md": 2, "devices-and-sharing.md": 2, "news-and-web.md": 1, "backup-and-restore.md": 1,
                "annotations.md": 1, "shortcuts.md": 1, "privacy.md": 1, "ai-assistants.md": 1,
                "plugins-and-patches.md": 1, "progress-sync.md": 1}


def manifest():
    pages = {}
    for line in open(MANIFEST, encoding="utf8"):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        page, _, names = line.partition(":")
        pages[page.strip()] = names.split()
    return pages


def generated_pictures():
    """({terminal picture id: page}, {diagram id: None}): pictures that build-aux/terminal-shot.py (wiki-terminal.txt) and
    build-aux/wiki-diagrams.py make instead of a scene."""
    terminal, cur = {}, None
    for line in open(os.path.join(ROOT, "build-aux", "wiki-terminal.txt"), encoding="utf8"):
        m = re.match(r"^\[([a-z0-9-]+)\]\s*$", line)
        if m:
            cur = m.group(1)
            terminal[cur] = None
        m = re.match(r"^page\s*=\s*(\S+)", line)
        if m and cur:
            terminal[cur] = m.group(1)
    src = open(os.path.join(ROOT, "build-aux", "wiki-diagrams.py"), encoding="utf8").read()
    block = re.search(r"^DIAGRAMS = \{(.*?)\}", src, re.M | re.S)
    diagrams = {n: None for n in re.findall(r'"([a-z0-9-]+)":', block.group(1))} if block else {}
    return terminal, diagrams


EXTERNAL_MAX_BYTES = 250_000
EXTERNAL_OS_WORDS = {"windows": ("windows",), "macos": ("macos", "mac")}


def external_pictures():
    """{name: {key: value}} of build-aux/wiki-external.txt (the module reads it without Pillow)."""
    import importlib.util
    spec = importlib.util.spec_from_file_location("wiki_external", os.path.join(ROOT, "build-aux", "wiki-external.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod.entries(os.path.join(ROOT, "build-aux", "wiki-external.txt")), mod.crop_box


def external_problems(ext, crop_box, pages, alts, sizes, reserved=()):
    """What is wrong with the externally captured pictures. `pages` is the manifest {page: [names]}, `alts` {(page, name):
    alt text of the light variant}, `sizes` {file name: bytes}, `reserved` the names of terminal pictures and diagrams."""
    out = []
    for name, e in ext.items():
        where = f"build-aux/wiki-external.txt [{name}]"
        for key in ("page", "os", "source", "captured"):
            if not e.get(key, "").strip():
                out.append(f"{where}: no {key}")
        if name in reserved:
            out.append(f"{where}: the name is also a terminal picture or a diagram")
        os_name = e.get("os", "")
        if os_name not in EXTERNAL_OS_WORDS:
            out.append(f"{where}: os must be windows or macos")
        elif not e.get("source", "").startswith(os_name + "/"):
            out.append(f"{where}: the source must be below {os_name}/ (a capture of that system)")
        try:
            crop_box(e.get("crop"))
            int(e.get("width", "1000"))
        except ValueError as err:
            out.append(f"{where}: {err}")
        for page in e.get("page", "").split():
            if name not in pages.get(page, []):
                out.append(f"{where}: {page} must list {name} in build-aux/wiki-pictures.txt")
            alt = alts.get((page, name))
            words = EXTERNAL_OS_WORDS.get(os_name, ())
            if alt is not None and not any(w in alt.lower() for w in words):
                out.append(f"{page}: the alt text of {name} must say which system it was captured on ({' or '.join(words)}): {alt!r}")
        for style in ("light", "dark"):
            size = sizes.get(f"{name}-{style}.png")
            if size is not None and size > EXTERNAL_MAX_BYTES:
                out.append(f"assets/{name}-{style}.png is {size // 1024} KB, over the {EXTERNAL_MAX_BYTES // 1024} KB limit for a captured picture "
                           f"(lower its width in {where})")
    return out


def video_manifest():
    pages = {}
    path = os.path.join(ROOT, "build-aux", "wiki-videos.txt")
    for line in open(path, encoding="utf8"):
        line = line.strip()
        if line and not line.startswith("#"):
            page, _, names = line.partition(":")
            pages[page.strip()] = names.split()
    return pages


def video_problems():
    """The video rules (see the module docstring); returns (problems, number of clips shown)."""
    sys.path.insert(0, os.path.dirname(__file__))
    import wiki_video
    problems = []
    pages = video_manifest()
    listed = {n for v in pages.values() for n in v}
    shown = {}
    for f in sorted(os.listdir(DOCS)):
        if not f.endswith(".md"):
            continue
        text = open(os.path.join(DOCS, f), encoding="utf8").read()
        for m in re.finditer(r"^(<video\b[^>]*>)(.*?)</video>", text, re.M | re.S):
            tag, inner = m.groups()
            srcs = re.findall(r'<source src="assets/([a-z0-9-]+)-(light|dark)\.(mp4|webm)"', inner)
            if not srcs:
                problems.append(f"{f}: a <video> without <source src=assets/NAME-light|dark.mp4|webm>")
                continue
            name, style = srcs[0][0], srcs[0][1]
            shown.setdefault(f, {}).setdefault(name, set()).add(style)
            if sorted(e for _, _, e in srcs) != ["mp4", "webm"] or any(n != name or s != style for n, s, _ in srcs):
                problems.append(f"{f}: the video {name} ({style}) needs one .mp4 and one .webm source of the same clip")
            for attr in ("controls", "muted", "loop", "playsinline", "data-clip", "poster=", "aria-describedby="):
                if attr not in tag:
                    problems.append(f"{f}: the video {name} has no {attr.rstrip('=')}")
            if "autoplay" in tag:
                problems.append(f"{f}: the video {name} has autoplay; assets/videos.js starts it (and not for prefers-reduced-motion)")
            if f'poster="../assets/{name}-poster-{style}.webp"' not in tag:
                problems.append(f"{f}: the video {name} ({style}) must use ../assets/{name}-poster-{style}.webp as poster")
            d = re.search(r'aria-describedby="([^"]+)"', tag)
            if d and f'id="{d.group(1)}"' not in text:
                problems.append(f"{f}: the video {name} describes itself with #{d.group(1)}, which is not on the page")
    for page, names in pages.items():
        for n in names:
            for style in ("light", "dark"):
                for fn in (f"{n}-{style}.mp4", f"{n}-{style}.webm", f"{n}-poster-{style}.webp"):
                    if not os.path.exists(os.path.join(ASSETS, fn)):
                        problems.append(f"{page}: assets/{fn} is missing (run build-aux/wiki-screenshots.sh)")
                if style not in shown.get(page, {}).get(n, set()):
                    problems.append(f"{page}: the manifest lists the video {n} but the page does not show its {style} variant")
    for page, vids in shown.items():
        for n in vids:
            if n not in pages.get(page, []):
                problems.append(f"{page}: shows the video {n}, which build-aux/wiki-videos.txt does not list for this page")
    used = {n for v in shown.values() for n in v}
    for f in sorted(os.listdir(ASSETS)):
        m = re.match(r"^([a-z0-9-]+?)(-poster)?-(light|dark)\.(webm|mp4|webp)$", f)
        if m and (not f.endswith(".webp") or m.group(2)) and m.group(1) not in used:
            problems.append(f"assets/{f} is not used by any page (orphan)")
    scenes = open(os.path.join(SCENES, "scenarios_wiki_video.py"), encoding="utf8").read()
    for n in sorted(listed):
        if f'"{n}"' not in scenes:
            problems.append(f"no scene records the video {n}")
    sizes = []
    for f in sorted(os.listdir(ASSETS)):
        if f.endswith((".webm", ".mp4")):
            sizes.append(os.path.getsize(os.path.join(ASSETS, f)))
            if sizes[-1] > wiki_video.MAX_CLIP_BYTES:
                problems.append(f"assets/{f}: {sizes[-1] / 1024:.0f} KB is over the {wiki_video.MAX_CLIP_BYTES // 1024} KB budget")
    problems += wiki_video.total_problems(sizes)
    js = open(os.path.join(ASSETS, "videos.js"), encoding="utf8").read() if os.path.exists(os.path.join(ASSETS, "videos.js")) else ""
    if "prefers-reduced-motion" not in js:
        problems.append("assets/videos.js must keep videos paused for prefers-reduced-motion: reduce")
    if "assets/videos.js" not in open(os.path.join(ROOT, "wiki", "zensical.toml"), encoding="utf8").read():
        problems.append("wiki/zensical.toml does not load assets/videos.js (extra_javascript)")
    return problems, len(sizes)


def main():
    budget = 30.0
    if "--budget-mb" in sys.argv:
        budget = float(sys.argv[sys.argv.index("--budget-mb") + 1])
    problems = []
    pages = manifest()
    listed = {n for v in pages.values() for n in v}
    # what each page shows
    shown = {}
    alts = {}
    for f in sorted(os.listdir(DOCS)):
        if not f.endswith(".md"):
            continue
        text = open(os.path.join(DOCS, f), encoding="utf8").read()
        light = re.findall(r"!\[([^\]]*)\]\(assets/([a-z0-9-]+)-light\.png#only-light\)", text)
        dark = {m for m in re.findall(r"assets/([a-z0-9-]+)-dark\.png", text)}
        # HTML blocks (the landing page): <img class="only-light" src="assets/x-light.png">
        for name in re.findall(r'<img[^>]*src="assets/([a-z0-9-]+)-light\.png[^"]*"', text):
            shown.setdefault(f, []).append(name)
        for alt, name in light:
            shown.setdefault(f, []).append(name)
            alts[(f, name)] = alt
            if not alt.strip():
                problems.append(f"{f}: the picture {name} has no alt text")
            if name not in dark:
                problems.append(f"{f}: the picture {name} is shown in the light style only")
    # captions: a screenshot pair followed directly by an italic line puts the caption in the same paragraph as the
    # (hidden) second picture, so it runs on and wraps unevenly. Captions belong in <figure><figcaption>.
    for f in sorted(os.listdir(DOCS)):
        if not f.endswith(".md"):
            continue
        lines = open(os.path.join(DOCS, f), encoding="utf8").read().split("\n")
        for i, line in enumerate(lines[:-1]):
            if re.match(r"^\s*!\[[^\]]*\]\(assets/[a-z0-9-]+-dark\.png#only-dark\)\s*$", line):
                nxt = lines[i + 1]
                if re.match(r"^\s*\*[^ *]", nxt) or re.match(r"^\s*\*\*[^*]+\*[^*]", nxt):
                    problems.append(f"{f}:{i + 2}: an italic caption directly under a picture; use "
                                    f'<figure markdown="1"> ... <figcaption markdown="1">...</figcaption></figure>')
        text = "\n".join(lines)
        for m in re.finditer(r"<figure\b[^>]*>(.*?)</figure>", text, re.S):
            body = m.group(1)
            if "-light.png#only-light" in body and ("-dark.png#only-dark" not in body):
                problems.append(f"{f}: a figure shows the light picture without the dark one")
            if "<figcaption" not in body:
                problems.append(f"{f}: a figure without a figcaption")
    for page, names in pages.items():
        for n in names:
            for style in ("light", "dark"):
                if not os.path.exists(os.path.join(ASSETS, f"{n}-{style}.png")):
                    problems.append(f"{page}: assets/{n}-{style}.png is missing (run build-aux/wiki-screenshots.sh)")
            if n not in shown.get(page, []):
                problems.append(f"{page}: the manifest lists {n} but the page does not show it")
    for page, names in shown.items():
        for n in names:
            if n not in pages.get(page, []):
                problems.append(f"{page}: shows {n}, which build-aux/wiki-pictures.txt does not list for this page "
                                f"(no scene takes it)")
    for page, minimum in MIN_PICTURES.items():
        have = len(shown.get(page, []))
        if have < minimum:
            problems.append(f"{page}: {have} pictures, at least {minimum} expected")
    # orphans: an asset no page shows
    used = {n for v in shown.values() for n in v}
    for f in sorted(os.listdir(ASSETS)):
        m = re.match(r"^([a-z0-9-]+)-(light|dark)\.png$", f)
        if m and m.group(1) not in used:
            problems.append(f"assets/{f} is not used by any page (orphan)")
    # the scene script knows every picture (it fails when one was not taken)
    sh = open(SHOTS, encoding="utf8").read()
    if "wiki-pictures.txt" not in sh:
        problems.append("build-aux/wiki-screenshots.sh does not read wiki-pictures.txt")
    # every picture is taken by some scene: its name is a string in a scenario file (wshot, dialog_shot, popover_shot, or a
    # table of names; the theme and preferences pictures are built from a key, so their keys are checked)
    literals = set()
    src_all = ""
    for f in os.listdir(SCENES):
        if f.startswith("scenarios") and f.endswith(".py"):
            src_all += open(os.path.join(SCENES, f), encoding="utf8").read()
    literals.update(re.findall(r'"([a-z0-9-]+)"', src_all))
    taken = {n for n in listed if n in literals}
    taken.update(f"reader-theme-{k}" for k in ("light", "sepia", "dark") if f'"{k}"' in src_all)
    ext = open(os.path.join(SCENES, "scenarios_wiki_ext.py"), encoding="utf8").read()
    taken.update(f"preferences-{slug}" for slug in re.findall(r'\("[^"]+", "([a-z]+)"\)', ext.split("PREFS_PAGES")[1].split("]")[0]))
    terminal, diagrams = generated_pictures()
    taken.update(terminal)
    taken.update(diagrams)
    ext, crop_box = external_pictures()
    taken.update(ext)
    for n in sorted(listed):
        if n not in taken:
            problems.append(f"no scene takes the picture {n}")
    for n, page in terminal.items():
        if n not in pages.get(page, []):
            problems.append(f"build-aux/wiki-terminal.txt says {n} is shown by {page}, but build-aux/wiki-pictures.txt does not list it there")
    sizes = {f: os.path.getsize(os.path.join(ASSETS, f)) for f in os.listdir(ASSETS)}
    problems += external_problems(ext, crop_box, pages, alts, sizes, set(terminal) | set(diagrams))
    total = sum(sizes.values()) / 1e6
    if total > budget:
        problems.append(f"the assets are {total:.1f} MB, over the {budget:.0f} MB budget")
    vp, n_clips = video_problems()
    problems += vp
    print(f"wiki pictures: {len(listed)} listed, {sum(len(v) for v in shown.values())} shown on pages, "
          f"assets {total:.1f} MB (budget {budget:.0f} MB)")
    for p in problems:
        print("  - " + p)
    print(f"{len(problems)} problems")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())

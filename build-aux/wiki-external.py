#!/usr/bin/env python3
"""Makes the wiki pictures that were captured outside this repository (Windows and macOS screenshots) (Pillow only).

  build-aux/wiki-external.py --src ~/.cache/port-screens [--out wiki/docs/assets] [--only NAME ...] [--list]

The Linux screenshots of the wiki are taken by scenes (build-aux/wiki-screenshots.sh). A Windows or macOS window cannot be
taken by a Linux session, so those pictures are real captures of the real app on a real Windows 11 or macOS machine, made
by the scenarios of build-aux/ports-scenarios/ (Windows, `vm.sh screens`) and build-aux/ports-scenarios-macos/ (macOS,
`BOOKX_SHOT_SCALE=2`). The raw captures are big and stay outside git (the layout below is what `--src` points at):

    <src>/windows/library-1x.png        <src>/macos/library-grid.png        ...

This script only crops, shrinks and frames them like every other wiki picture (build-aux/screenshot-frame.py) and writes
<out>/<name>-light.png and <out>/<name>-dark.png (the same pixels, the outline and shadow of each page palette), so the
framing, centring, size and light/dark checks treat them like any picture. Nothing is drawn or retouched. A capture is made
on one system colour scheme only: the picture is the same on the light and the dark page, which the page's caption says.

The list is build-aux/wiki-external.txt: one block per picture (`[name]`, `page`, `os`, `source`, optional `crop` and
`width`, and `captured`, the date and machine). build-aux/check-wiki-pictures.py checks the block, the files, their size and
that the page shows the picture with a caption that names the operating system. A picture that can not be a real capture (the
SmartScreen dialog, the Open Anyway steps) is a labelled diagram instead (build-aux/wiki-diagrams.py), never a faked window.
"""
import argparse
import importlib.util
import os
import re
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
MANIFEST = os.path.join(HERE, "wiki-external.txt")
DEFAULT_WIDTH = 1000


def entries(path=MANIFEST):
    """{name: {key: value}} of the `[name]` blocks; `#` starts a comment."""
    out, cur = {}, None
    for line in open(path, encoding="utf8"):
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        m = re.match(r"^\[([a-z0-9-]+)\]$", line)
        if m:
            cur = out.setdefault(m.group(1), {})
            continue
        key, sep, value = line.partition("=")
        if cur is not None and sep:
            cur[key.strip()] = value.strip()
    return out


def crop_box(text):
    """'x0,y0,x1,y1' to a tuple, or None."""
    if not text:
        return None
    parts = [int(p) for p in text.split(",")]
    if len(parts) != 4 or parts[2] <= parts[0] or parts[3] <= parts[1]:
        raise ValueError(f"crop needs x0,y0,x1,y1 with x1>x0 and y1>y0, got {text!r}")
    return tuple(parts)


def render(entry, src):
    """The cropped and shrunk capture of one entry, as RGBA."""
    from PIL import Image

    img = Image.open(os.path.join(src, entry["source"])).convert("RGBA")
    box = crop_box(entry.get("crop"))
    if box:
        img = img.crop(box)
    width = int(entry.get("width", DEFAULT_WIDTH))
    if img.width > width:
        img = img.resize((width, round(img.height * width / img.width)), Image.LANCZOS)
    return img


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--src", default=os.path.expanduser("~/.cache/port-screens"))
    ap.add_argument("--out", default=os.path.join(HERE, "..", "wiki", "docs", "assets"))
    ap.add_argument("--only", nargs="*")
    ap.add_argument("--list", action="store_true")
    a = ap.parse_args(argv)
    manifest = entries()
    if a.list:
        print("\n".join(manifest))
        return 0
    spec = importlib.util.spec_from_file_location("screenshot_frame", os.path.join(HERE, "screenshot-frame.py"))
    frame = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(frame)
    for name, entry in manifest.items():
        if a.only and name not in a.only:
            continue
        img = render(entry, a.src)
        for scheme in ("light", "dark"):
            frame.save_window(frame.frame_detail(img, scheme), os.path.join(a.out, f"{name}-{scheme}.png"))
        print(name)
    return 0


if __name__ == "__main__":
    sys.exit(main())

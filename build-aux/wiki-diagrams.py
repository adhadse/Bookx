#!/usr/bin/env python3
"""Labelled diagrams for the public wiki, where the thing cannot be photographed (a phone app, a network layout).

  build-aux/wiki-diagrams.py [--out wiki/docs/assets] [--only ID ...] [--list]

Writes <out>/<id>-light.png and <out>/<id>-dark.png for every diagram of DIAGRAMS (the pages that show them are
listed in build-aux/wiki-pictures.txt like every picture). Pillow only, deterministic, drawn at 2x and shrunk.

A diagram is never a screenshot: it is flat, drawn in the colours of the site, and carries the word "Diagram" in
its corner; the page's caption says what it shows and why there is no photograph. Do not draw an app's window here.
"""
import argparse
import os
import sys

from PIL import Image, ImageDraw, ImageFont

HERE = os.path.dirname(os.path.abspath(__file__))
SCALE = 2
FONT_FILES = ["/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf", "/usr/share/fonts/rsms-inter-fonts/Inter-Regular.ttf",
              "/usr/share/fonts/google-noto-vf/NotoSans[wght].ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
              "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "/usr/share/fonts/TTF/DejaVuSans.ttf"]
THEMES = {
    "light": {"bg": (255, 255, 255), "box": (246, 245, 244), "line": (192, 191, 188), "text": (46, 52, 54), "dim": (94, 92, 100),
              "accent": (53, 132, 228), "accent_bg": (225, 238, 252), "good": (38, 162, 105), "bad": (192, 28, 40)},
    "dark": {"bg": (36, 36, 36), "box": (48, 48, 48), "line": (94, 92, 100), "text": (238, 238, 236), "dim": (176, 175, 172),
             "accent": (120, 174, 237), "accent_bg": (36, 62, 96), "good": (87, 227, 137), "bad": (246, 97, 81)},
}


def font(size, bold=False):
    for f in FONT_FILES:
        if os.path.exists(f):
            ft = ImageFont.truetype(f, size * SCALE)
            if bold:
                try:
                    ft.set_variation_by_name("Bold")
                except Exception:  # noqa: BLE001  (a font without a Bold instance: the regular weight)
                    pass
            return ft
    return ImageFont.load_default(size * SCALE)


class Canvas:
    def __init__(self, w, h, scheme):
        self.th = THEMES[scheme]
        self.w, self.h = w, h
        self.img = Image.new("RGB", (w * SCALE, h * SCALE), self.th["bg"])
        self.d = ImageDraw.Draw(self.img)

    def text(self, x, y, s, size=15, bold=False, colour="text", anchor="la"):
        self.d.text((x * SCALE, y * SCALE), s, font=font(size, bold), fill=self.th[colour], anchor=anchor)

    def lines(self, cx, y, rows, size=14, colour="dim", gap=6):
        for r in rows:
            self.text(cx, y, r, size, colour=colour, anchor="ma")
            y += size + gap

    def box(self, x, y, w, h, title, rows=(), accent=False, r=12):
        th = self.th
        self.d.rounded_rectangle((x * SCALE, y * SCALE, (x + w) * SCALE, (y + h) * SCALE), r * SCALE,
                                 fill=th["accent_bg"] if accent else th["box"], outline=th["accent"] if accent else th["line"], width=2 * SCALE)
        self.text(x + w / 2, y + 16, title, 17, True, anchor="ma")
        self.lines(x + w / 2, y + 44, rows)

    def arrow(self, x0, y0, x1, y1, label="", both=False, colour="accent"):
        th = self.th
        c = th[colour]
        self.d.line((x0 * SCALE, y0 * SCALE, x1 * SCALE, y1 * SCALE), fill=c, width=3 * SCALE)
        heads = [(x1, y1, x0, y0)] + ([(x0, y0, x1, y1)] if both else [])
        for hx, hy, fx, fy in heads:
            dx, dy = hx - fx, hy - fy
            n = (dx * dx + dy * dy) ** 0.5 or 1
            ux, uy = dx / n, dy / n
            s = 10
            pts = [(hx, hy), (hx - ux * s - uy * s * 0.6, hy - uy * s + ux * s * 0.6), (hx - ux * s + uy * s * 0.6, hy - uy * s - ux * s * 0.6)]
            self.d.polygon([(px * SCALE, py * SCALE) for px, py in pts], fill=c)
        if label:
            self.text((x0 + x1) / 2, (y0 + y1) / 2 - 24, label, 13, colour="dim", anchor="ma")

    def tag(self):
        self.text(self.w - 14, 12, "DIAGRAM", 11, True, "dim", anchor="ra")

    def done(self):
        return self.img.resize((self.w, self.h), Image.LANCZOS)


def abs_overview(scheme):
    c = Canvas(920, 300, scheme)
    c.tag()
    c.box(20, 70, 220, 150, "Audiobookshelf apps", ["Voice, Audiobookshelf, Lissen,", "KOReader plugin, Home Assistant", "(on a phone, tablet or e-reader)"])
    c.box(350, 70, 220, 150, "Bookx on your computer", ["the library server", "(Preferences → Sync)", "http://192.168.1.20:8080"], accent=True)
    c.box(680, 70, 220, 150, "Your audiobooks", ["the folders and files you", "imported into the library", "and where you stopped"])
    c.arrow(244, 125, 348, 125, "your network", both=True)
    c.arrow(572, 125, 678, 125, "reads", both=True)
    c.text(460, 252, "The apps only browse, stream, download and remember your place. Nothing is changed or uploaded.", 14, colour="dim", anchor="ma")
    return c.done()


def abs_place(scheme):
    c = Canvas(920, 300, scheme)
    c.tag()
    c.box(20, 70, 220, 150, "Bookx player", ["on your computer", "(also the mini player bar)"])
    c.box(350, 70, 220, 150, "Your place", ["saved in the library", "chapter, position, finished", "for the user name bookx"], accent=True)
    c.box(680, 70, 220, 150, "An app", ["logged in as bookx", "stops and continues", "at the same second"])
    c.arrow(244, 125, 348, 125, "same place", both=True)
    c.arrow(572, 125, 678, 125, "newer write wins", both=True)
    c.text(460, 252, "Other accounts have places of their own. A recording uploaded later never moves your place back.", 14, colour="dim", anchor="ma")
    return c.done()


def abs_linked(scheme):
    c = Canvas(920, 300, scheme)
    c.tag()
    c.box(20, 70, 220, 150, "The e-book", ["a book of your library", "with an audiobook linked", "(Bookx shows both)"])
    c.box(350, 70, 220, 150, "One place", ["chapters with the same title", "are matched, the rest is", "worked out by share of text"], accent=True)
    c.box(680, 70, 220, 150, "An app", ["listens, or reads the", "e-book it downloaded", "from the server"])
    c.arrow(244, 125, 348, 125, "same place", both=True)
    c.arrow(572, 125, 678, 125, "ebookProgress", both=True)
    c.text(460, 252, "Off until you switch on Audiobooks linked to e-books. The e-book file is only sent to the apps you logged in.", 14, colour="dim", anchor="ma")
    return c.done()


def abs_limits(scheme):
    c = Canvas(920, 240, scheme)
    c.tag()
    c.box(20, 50, 420, 150, "What an app can do", ["browse the audiobooks of its account", "stream and download the original files", "remember the place and keep bookmarks",
                                                  "show covers (as stored, not resized)"], accent=True)
    c.box(480, 50, 420, 150, "What it cannot do", ["change, upload or delete books or files", "play podcasts or run a transcoder", "manage the server (no admin screens, no web client)",
                                                  "get anything but the original audio file"])
    return c.done()


def deep_check(scheme):
    c = Canvas(920, 300, scheme)
    c.tag()
    c.box(20, 70, 220, 150, "Your book", ["the EPUB file", "(never changed)", "stays on this computer"])
    c.box(350, 70, 220, 150, "Deep Check", ["opens a temporary copy in", "KOReader's text engine,", "in a sandbox, with a time limit"], accent=True)
    c.box(680, 70, 220, 150, "The report", ["hangs, crashes or crawls,", "which font, style rule or", "chapter is the reason"])
    c.arrow(244, 125, 348, 125, "copy")
    c.arrow(572, 125, 678, 125, "findings")
    c.text(460, 252, "Only the one-time download of KOReader uses the network. The book never leaves your computer.", 14, colour="dim", anchor="ma")
    return c.done()


def deep_check_scope(scheme):
    c = Canvas(920, 250, scheme)
    c.tag()
    c.box(20, 50, 420, 160, "What Deep Check says something about", ["KOReader's text engine (crengine), the reader on", "most Kobo, Kindle, Boox, PocketBook and Android", "e-readers that run KOReader", "hangs, crashes and very slow books (EPUB only)"], accent=True)
    c.box(480, 50, 420, 160, "What it cannot tell you", ["the built-in reader of a device (Kobo's own", "software, a Kindle's own reader)", "that a book that passes opens on every device", "whether the book looks right"])
    return c.done()


def _proxy(name):
    """A diagram of the reverse-proxy page: the layouts are in build-aux/proxy_diagrams.py, drawn on this Canvas."""
    def draw(scheme):
        import importlib.util
        spec = importlib.util.spec_from_file_location("proxy_diagrams", os.path.join(HERE, "proxy_diagrams.py"))
        mod = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(mod)
        return mod.draw(name, scheme, Canvas)
    return draw


DIAGRAMS = {"abs-overview": abs_overview, "abs-place": abs_place, "abs-linked": abs_linked, "abs-limits": abs_limits, "deep-check-flow": deep_check, "deep-check-scope": deep_check_scope,
    "proxy-overview": _proxy("proxy-overview"),
    "proxy-services": _proxy("proxy-services"),
    "proxy-one-address": _proxy("proxy-one-address"),
    "proxy-routes": _proxy("proxy-routes"),
    "proxy-address": _proxy("proxy-address"),
    "proxy-start": _proxy("proxy-start"),
    "proxy-nginx": _proxy("proxy-nginx"),
    "proxy-caddy": _proxy("proxy-caddy"),
    "proxy-traefik": _proxy("proxy-traefik"),
    "proxy-haproxy": _proxy("proxy-haproxy"),
    "proxy-apache": _proxy("proxy-apache"),
    "proxy-websocket": _proxy("proxy-websocket"),
    "proxy-streaming": _proxy("proxy-streaming"),
    "proxy-tls": _proxy("proxy-tls"),
    "proxy-hosts": _proxy("proxy-hosts"),
    "proxy-limits": _proxy("proxy-limits"),
    "proxy-mcp": _proxy("proxy-mcp"),
    "proxy-fixed-address": _proxy("proxy-fixed-address"),
    "proxy-firewall": _proxy("proxy-firewall"),
    "proxy-check": _proxy("proxy-check"),
    "proxy-troubleshooting": _proxy("proxy-troubleshooting"),
    "proxy-tested": _proxy("proxy-tested")}


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--out", default=os.path.join(HERE, "..", "wiki", "docs", "assets"))
    ap.add_argument("--only", nargs="*")
    ap.add_argument("--list", action="store_true")
    a = ap.parse_args(argv)
    if a.list:
        print("\n".join(DIAGRAMS))
        return 0
    sys.path.insert(0, HERE)
    import importlib.util
    spec = importlib.util.spec_from_file_location("screenshot_frame", os.path.join(HERE, "screenshot-frame.py"))
    frame = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(frame)
    for name, fn in DIAGRAMS.items():
        if a.only and name not in a.only:
            continue
        for scheme in ("light", "dark"):
            frame.save_detail(frame.frame_detail(fn(scheme).convert("RGBA"), scheme), os.path.join(a.out, f"{name}-{scheme}.png"))
        print(name)
    return 0


if __name__ == "__main__":
    sys.exit(main())

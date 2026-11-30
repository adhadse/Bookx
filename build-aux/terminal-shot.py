#!/usr/bin/env python3
"""Pictures of command lines for the public wiki: a command and its REAL output, drawn as a framed terminal window
(light and dark, the same frame and shadow as the other detail pictures, build-aux/screenshot-frame.py).

  build-aux/terminal-shot.py --manifest build-aux/wiki-terminal.txt --cli PATH/TO/bookx-cli [--out wiki/docs/assets]
                             [--only ID ...] [--work DIR] [--root REPO]
      runs every entry of the manifest on generated fixtures with the real binary and writes
      <out>/<id>-light.png and <out>/<id>-dark.png
  build-aux/terminal-shot.py --render COMMAND --output FILE --scheme light|dark OUT.png     # draw only

Nothing is typed by hand: the output comes from running the command (stdout and stderr, in order) in a sandbox with
its own HOME, library and config. The only edits are masking, listed here and nowhere else: the sandbox folders are
shown as `~/...`, any private IPv4 address becomes 192.168.1.20, and the binary is shown as `bookx-cli`.

The manifest (build-aux/wiki-terminal.txt) is blocks of `key = value` under `[id]`:
  page     the wiki page that shows it (checked by check-wiki-pictures.py through wiki-pictures.txt)
  show     the command as the page shows it (default: run, with $CLI replaced by bookx-cli)
  run      the shell command; $CLI is the binary, $FIX the fixtures (the sandbox home, with Audiobooks/), $LIB the library, $HOME the sandbox home, $DEMO the demo_books program (--demo-books)
  setup    shell lines run first, silently, with the same variables (`;;` separates lines)
  timeout  seconds after which a command that never ends (a server) is stopped; what it printed so far is the output
  head, tail   keep this many first/last lines; a line "(N lines not shown)" marks the cut
  cols     wrap width in characters (default 100)
  cache    `fresh`: the entry gets an empty Deep Check cache (to show the download); the others share --probe-cache
  signal   `int` stops the command with SIGINT (a server prints its goodbye), default `term`

Terminal text: ANSI colours (SGR 30-37, 90-97, bold, reset) are drawn, every other escape is dropped, `\\r` keeps the
last overwritten text, tabs go to 8 columns, a line longer than `cols` wraps at the column (no hyphenation).
Stdlib and Pillow only; the font is JetBrains Mono (or Adwaita Mono / DejaVu Sans Mono / Liberation Mono, whichever is
installed first), so a picture is deterministic for a font. Look at the result before committing it.
"""
import argparse
import importlib.util
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile

try:
    from PIL import Image, ImageDraw, ImageFont
except ImportError:  # the text handling and the manifest work without Pillow (the unit tests of a runner that lacks it)
    Image = ImageDraw = ImageFont = None

HERE = os.path.dirname(os.path.abspath(__file__))
frame = None
if Image is not None:
    _spec = importlib.util.spec_from_file_location("screenshot_frame", os.path.join(HERE, "screenshot-frame.py"))
    frame = importlib.util.module_from_spec(_spec)
    _spec.loader.exec_module(frame)

FONT_DIRS = ["/usr/share/fonts/jetbrains-mono-fonts", "/usr/share/fonts/adwaita-mono-fonts", "/usr/share/fonts/dejavu-sans-mono-fonts",
             "/usr/share/fonts/liberation-mono", "/usr/share/fonts/truetype/dejavu", "/usr/share/fonts/truetype/liberation",
             "/usr/share/fonts/TTF"]
FONT_FILES = [("JetBrainsMono-Regular.ttf", "JetBrainsMono-Bold.ttf"), ("AdwaitaMono-Regular.ttf", "AdwaitaMono-Bold.ttf"),
              ("DejaVuSansMono.ttf", "DejaVuSansMono-Bold.ttf"), ("LiberationMono-Regular.ttf", "LiberationMono-Bold.ttf")]
SIZE = 15
PAD = 14
HEADER = 38

THEMES = {
    "light": {"bg": (255, 255, 255), "fg": (23, 20, 33), "head": (235, 235, 235), "title": (60, 60, 60), "prompt": (38, 162, 105),
              "dim": (94, 92, 100),
              "ansi": [(23, 20, 33), (192, 28, 40), (38, 162, 105), (162, 115, 76), (18, 72, 139), (163, 71, 186), (42, 161, 179), (208, 207, 204)]},
    "dark": {"bg": (30, 30, 30), "fg": (238, 238, 236), "head": (48, 48, 48), "title": (220, 220, 220), "prompt": (87, 227, 137),
             "dim": (154, 153, 150),
             "ansi": [(23, 20, 33), (246, 97, 81), (87, 227, 137), (248, 228, 92), (120, 174, 237), (220, 138, 221), (99, 214, 224), (208, 207, 204)]},
}
BRIGHT_LIFT = 40

SGR = re.compile(r"\x1b\[([0-9;]*)m")
ESC = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07\x1b]*(?:\x07|\x1b\\)|[@-Z\\-_])")
PRIVATE_IP = re.compile(r"\b(?:192\.168\.\d{1,3}\.\d{1,3}|10\.\d{1,3}\.\d{1,3}\.\d{1,3}|172\.(?:1[6-9]|2\d|3[01])\.\d{1,3}\.\d{1,3})\b")


def find_font(bold=False):
    override = os.environ.get("BOOKX_TERMINAL_FONT")
    if override and os.path.exists(override) and not bold:
        return override
    for regular, strong in FONT_FILES:
        for d in FONT_DIRS:
            p = os.path.join(d, strong if bold else regular)
            if os.path.exists(p):
                return p
    return None


def parse_ansi(text):
    """[[ (text, colour index or None, bold) ... ] per line]: SGR colours and bold are kept, everything else removed."""
    lines = []
    for raw in text.replace("\r\n", "\n").split("\n"):
        raw = next((seg for seg in reversed(raw.split("\r")) if seg), "")
        runs = []
        colour, bold = None, False
        pos = 0
        for m in re.finditer(r"\x1b\[[0-9;]*m|" + ESC.pattern, raw):
            if m.start() > pos:
                runs.append((raw[pos:m.start()], colour, bold))
            pos = m.end()
            sm = SGR.fullmatch(m.group(0))
            if sm:
                for code in [int(x) if x else 0 for x in sm.group(1).split(";")] or [0]:
                    if code == 0:
                        colour, bold = None, False
                    elif code == 1:
                        bold = True
                    elif code == 22:
                        bold = False
                    elif 30 <= code <= 37:
                        colour = code - 30
                    elif 90 <= code <= 97:
                        colour = code - 90 + 8
                    elif code == 39:
                        colour = None
        if pos < len(raw):
            runs.append((raw[pos:], colour, bold))
        runs = [(t.replace("\t", "        "), c, b) for t, c, b in runs]
        lines.append([(re.sub(r"[\x00-\x08\x0b-\x1f\x7f]", "", t), c, b) for t, c, b in runs])
    while lines and not any(t for t, _, _ in lines[-1]):
        lines.pop()
    return lines


def wrap(lines, cols):
    """Wraps every line of runs at `cols` characters; returns the rows."""
    rows = []
    for runs in lines:
        row, n = [], 0
        for text, colour, bold in runs or [("", None, False)]:
            while len(text) > cols - n:
                take = cols - n
                if take > 0:
                    row.append((text[:take], colour, bold))
                rows.append(row)
                row, n, text = [], 0, text[take:]
            row.append((text, colour, bold))
            n += len(text)
        rows.append(row)
    return rows


def cut(lines, head=None, tail=None):
    """Keeps the first `head` and last `tail` lines when there are more, with a marker line between."""
    if head is None and tail is None:
        return lines
    h, t = head or 0, tail or 0
    if len(lines) <= h + t + 1:
        return lines
    hidden = len(lines) - h - t
    return lines[:h] + [[(f"({hidden} lines not shown)", None, False)]] + (lines[-t:] if t else [])


def mask(text, replacements):
    """The masking the module docstring promises; `replacements` is [(real, shown)]."""
    for real, shown in replacements:
        text = text.replace(real, shown)
    return PRIVATE_IP.sub("192.168.1.20", text)


def render(command, output, scheme, cols=100, head=None, tail=None, title="Terminal"):
    """The framed picture (RGBA) of `$ command` followed by `output`."""
    if Image is None:
        raise SystemExit("Pillow is needed to draw the picture")
    th = THEMES[scheme]
    reg, bold = find_font(False), find_font(True)
    if not reg:
        raise SystemExit("no monospace font found (JetBrains Mono, Adwaita Mono, DejaVu Sans Mono or Liberation Mono)")
    f, fb = ImageFont.truetype(reg, SIZE), ImageFont.truetype(bold or reg, SIZE)
    cw = f.getlength("M")
    lh = SIZE + 6
    body = [[("$ ", "prompt", True), (command, None, False)]]
    body += cut(parse_ansi(output), head, tail)
    rows = wrap(body, cols)
    width = int(round(cols * cw)) + 2 * PAD
    height = HEADER + len(rows) * lh + 2 * PAD
    img = Image.new("RGB", (width, height), th["bg"])
    d = ImageDraw.Draw(img)
    d.rectangle((0, 0, width, HEADER), fill=th["head"])
    tf = ImageFont.truetype(bold or reg, 14)
    d.text(((width - tf.getlength(title)) / 2, HEADER / 2 - 8), title, font=tf, fill=th["title"])
    for i, row in enumerate(rows):
        y = HEADER + PAD + i * lh
        x = float(PAD)
        for text, colour, is_bold in row:
            if colour is None:
                rgb = th["fg"]
            elif colour == "prompt":
                rgb = th["prompt"]
            else:
                rgb = th["ansi"][colour % 8]
                if colour >= 8:
                    rgb = tuple(min(255, v + BRIGHT_LIFT) for v in rgb) if scheme == "dark" else rgb
            d.text((x, y), text, font=fb if is_bold else f, fill=rgb)
            x += cw * len(text)
    return frame.frame_detail(img.convert("RGBA"), scheme)


# ---- the manifest ----------------------------------------------------------------------------------

def parse_manifest(text):
    """{id: {key: value}} in file order; `#` starts a comment line, a value may continue on lines that start with spaces."""
    entries, cur, key = {}, None, None
    for raw in text.splitlines():
        if raw.startswith("#") or not raw.strip():
            continue
        m = re.fullmatch(r"\[([a-z0-9-]+)\]", raw.strip())
        if m:
            cur, key = {}, None
            entries[m.group(1)] = cur
        elif cur is not None and raw[0] in " \t" and key:
            cur[key] += " " + raw.strip()
        elif cur is not None and "=" in raw:
            key, value = raw.split("=", 1)
            key = key.strip()
            cur[key] = value.strip()
        else:
            raise ValueError(f"cannot read manifest line: {raw!r}")
    return entries


def fixtures(root, fix):
    """Generated test data under `fix`: four short audiobooks (build-aux/make-wiki-audiobooks.py, needs ffmpeg: silent MP3
    chapters with tags and a cover) and the tiny M4B of the crates' test fixtures."""
    out = os.path.join(fix, "Audiobooks")
    if not os.path.isdir(out):
        subprocess.run([sys.executable, os.path.join(HERE, "make-wiki-audiobooks.py"), out], check=True, capture_output=True)
    m4b = os.path.join(root, "crates", "bookx-audio", "tests", "fixtures", "tiny.m4b")
    if os.path.exists(m4b):
        shutil.copy(m4b, os.path.join(out, "Tiny Tale.m4b"))


def run_entry(entry, cli, root, work, timeout_default=60, demo=None, probe_cache=None):
    """Runs one manifest entry; returns (shown command, output text)."""
    home = os.path.join(work, "home")
    lib = os.path.join(home, "Bookx Library")
    fix = home
    for d in (home, lib, fix):
        os.makedirs(d, exist_ok=True)
    if "Audiobooks" in entry.get("setup", "") + entry["run"]:  # generated only for the entries that use them
        fixtures(root, fix)
    bindir = os.path.join(work, "bin")
    os.makedirs(bindir, exist_ok=True)
    link = os.path.join(bindir, "bookx-cli")
    if not os.path.exists(link):
        os.symlink(os.path.abspath(cli), link)
    cache = os.path.join(work, "probe-cache") if entry.get("cache") == "fresh" else (probe_cache or os.path.join(work, "probe-cache"))
    env = dict(os.environ, BOOKX_PROBE_CACHE=cache, DEMO=os.path.abspath(demo) if demo else "", HOME=home, XDG_CONFIG_HOME=os.path.join(home, ".config"), XDG_DATA_HOME=os.path.join(home, ".local/share"),
               XDG_CACHE_HOME=os.path.join(home, ".cache"), BOOKX_LIBRARY=lib, BOOKX_SECRETS="memory", NO_COLOR="1",
               BOOKX_LAN_ADDRESS="192.168.1.20", CLI=link, FIX=fix, LIB=lib, TERM="dumb", PATH=bindir + os.pathsep + os.environ["PATH"])
    for line in filter(None, (s.strip() for s in entry.get("setup", "").split(";;"))):
        subprocess.run(["sh", "-c", line], env=env, cwd=home, check=True, capture_output=True, timeout=120)
    timeout = float(entry.get("timeout", timeout_default))
    p = subprocess.Popen(["sh", "-c", entry["run"]], env=env, cwd=fix, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, start_new_session=True)
    try:
        out, _ = p.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        if "timeout" not in entry:
            os.killpg(p.pid, signal.SIGKILL)
            raise SystemExit(f"{entry['run']}: still running after {timeout} s (give it a timeout to stop a server on purpose)")
        os.killpg(p.pid, signal.SIGINT if entry.get("signal") == "int" else signal.SIGTERM)
        try:
            out, _ = p.communicate(timeout=10)
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            out, _ = p.communicate()
    text = out.decode("utf-8", "replace")
    shown_cmd = entry.get("show") or entry["run"].replace("$CLI", "bookx-cli")
    replacements = [(lib, "~/Bookx Library"), (home, "~"), (work, "~")]
    replacements.insert(0, (cache, "~/.cache/bookx/deep-check"))
    return shown_cmd, mask(text, replacements)


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--manifest")
    ap.add_argument("--cli")
    ap.add_argument("--out", default=os.path.join(HERE, "..", "wiki", "docs", "assets"))
    ap.add_argument("--only", nargs="*")
    ap.add_argument("--work")
    ap.add_argument("--root", default=os.path.join(HERE, ".."))
    ap.add_argument("--demo-books", help="the demo_books example (cargo run -p bookx-probe --example demo_books): $DEMO OUTDIR writes the Deep Check books")
    ap.add_argument("--probe-cache", help="where KOReader is kept between entries (BOOKX_PROBE_CACHE); `cache = fresh` entries use their own")
    ap.add_argument("--render")
    ap.add_argument("--output")
    ap.add_argument("--scheme", default="light", choices=("light", "dark"))
    ap.add_argument("--text", action="store_true", help="with --manifest: print the captured text, draw nothing")
    ap.add_argument("files", nargs="*")
    a = ap.parse_args(argv)
    if a.render:
        with open(a.output, encoding="utf-8") as f:
            frame.save_detail(render(a.render, f.read(), a.scheme), a.files[0])
        return 0
    if not (a.manifest and a.cli):
        ap.error("--manifest and --cli, or --render")
    with open(a.manifest, encoding="utf-8") as f:
        entries = parse_manifest(f.read())
    base = a.work or tempfile.mkdtemp(prefix="bookx-terminal-", dir=os.environ.get("TMPDIR"))
    for name, entry in entries.items():
        if a.only and name not in a.only:
            continue
        work = os.path.join(base, name)
        shutil.rmtree(work, ignore_errors=True)
        os.makedirs(work)
        shown, text = run_entry(entry, a.cli, os.path.abspath(a.root), work, demo=a.demo_books, probe_cache=a.probe_cache)
        if a.text:
            print(f"[{name}]\n$ {shown}\n{text}")
            continue
        kw = dict(cols=int(entry.get("cols", 100)), head=int(entry["head"]) if "head" in entry else None,
                  tail=int(entry["tail"]) if "tail" in entry else None)
        for scheme in ("light", "dark"):
            frame.save_detail(render(shown, text, scheme, **kw), os.path.join(a.out, f"{name}-{scheme}.png"))
        print(f"{name}: {len(text.splitlines())} lines")
    if not a.work:
        shutil.rmtree(base, ignore_errors=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())

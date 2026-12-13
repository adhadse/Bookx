#!/usr/bin/env python3
"""Checks build-aux/feature-matrix.toml (every feature of Bookx and how each platform tests it).

    build-aux/check-feature-matrix.py                    # run every check (what lint-checks.sh does)
    build-aux/check-feature-matrix.py --update-baseline  # lower build-aux/feature-matrix-baseline.json (never raises it)
    build-aux/check-feature-matrix.py --summary          # print the totals per platform and exit

Fails when
  * the TOML is malformed (unknown keys, duplicate ids, a platform marked n/a that also lists tests);
  * a test named in the matrix does not exist: a ui-tests scenario (`ui`), a session scenario (`session`), a cargo module or
    crate (`cargo`), a Windows scenario file (`win`), a macOS scenario file or run.sh part (`mac`), a ports-smoke check (`smoke`);
  * a `##` section of the public wiki (wiki/docs) is not named by any feature (`wiki = ["page.md#slug"]`), or a feature names a
    section that does not exist: a new wiki feature forces a matrix entry;
  * the number of UNTESTED (or unit-only) cells of a platform is above build-aux/feature-matrix-baseline.json: it may only go down;
  * docs/port-feature-matrix.md is not what build-aux/gen-feature-matrix.py makes from the TOML.

Cell statuses: auto (a test of that platform runs unattended on the real build), unit (only Rust unit tests of the logic of a
GUI feature, no end-to-end), semi (a person looks at a screenshot), manual (needs a person, or the scenario says manual-only),
na (cannot exist there, with the reason), untested. See docs/port-feature-matrix.md for how to add a feature.
No dependencies beyond Python 3.11.
"""
import fnmatch
import glob
import importlib.util
import json
import os
import re
import sys
import tomllib

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
PLATFORMS = ("linux", "windows", "macos")
RANK = {"untested": 0, "unit": 1, "manual": 2, "semi": 3, "auto": 4}

FEATURE_KEYS = {
    "id", "area", "title", "src", "wiki", "kind", "ui", "session", "cargo", "win", "mac", "smoke", "by_hand", "na",
}
AREA_KEYS = {"id", "title", "kind", "note"}
PLANNED_KEYS = {"id", "title", "src"}
ID_RE = re.compile(r"^[a-z0-9-]+(\.[a-z0-9-]+)+$")

# parts of build-aux/ports-scenarios-macos/run.sh that are not .scn files, and the line that proves each exists
MAC_PARTS = {
    "@bundle": "== A: the bundle",
    "@cli": "== B: bookx-cli",
    "@convert": 'convert EPUB -> ',
    "@backup": "backup verify --deep",
    "@calibre": "Calibre library: export",
    "@serve": "content server answers OPDS",
    "@audio-check": "audio-check --no-device",
    "@runtime": "ONNX Runtime downloads",
    "@lock": "takes the lock over",
    "@open": "HANDLES_OPEN",
    "@profile": "== F: profile folders and the local log",
}
# checks of build-aux/ports-smoke.sh (run on Windows and macOS by the ports workflow)
SMOKE = {
    "cli": "bookx-cli --version prints a version",
    "audio": "audio: read aloud and audiobook play",
    "runtime": "the speech runtime of this platform",
    "filetypes": "registry file for Open with",
    "reader": "the reader opened the book",
}
# crates that the ports workflow does not test (build-aux/ports-steps.sh), and tests it skips
PORTS_SKIPPED_CRATES = {"bookx-probe"}
TEST_MARK = re.compile(r"#\[(?:test|gtk::test|tokio::test|cfg\(test\))")


def read(path):
    with open(path, encoding="utf8", errors="replace") as f:
        return f.read()


def slug(heading):
    """The anchor python-markdown (toc) and Zensical give a heading; `{ #id }` overrides it."""
    m = re.search(r"\{\s*#([\w-]+)\s*\}", heading)
    if m:
        return m.group(1)
    h = re.sub(r"\{.*?\}", "", heading)
    s = re.sub(r"[^\w\s-]", "", h.strip().lower())
    return re.sub(r"[-\s]+", "-", s).strip("-")


def headings(text):
    """[(level, slug)] of a markdown page in order, repeated slugs get _1, _2 like python-markdown. Fenced code is skipped."""
    out, seen, fence = [], {}, False
    for line in text.splitlines():
        if re.match(r"^\s*(```|~~~)", line):
            fence = not fence
            continue
        m = None if fence else re.match(r"^(#{1,6})\s+(.*?)\s*#*\s*$", line)
        if not m:
            continue
        s = slug(m.group(2))
        if s in seen:
            seen[s] += 1
            s = f"{s}_{seen[s]}"
        else:
            seen[s] = 0
        out.append((len(m.group(1)), s))
    return out


# ---------------------------------------------------------------------------------------------------- what exists


def ui_scenarios(root):
    names = set()
    for p in glob.glob(os.path.join(root, "build-aux", "ui-tests*.sh")):
        names.update(re.findall(r"^scenario +([A-Za-z0-9_:.-]+)", read(p), re.M))
    return names


def session_scenarios(root):
    names = set()
    for p in glob.glob(os.path.join(root, "build-aux", "session", "scenarios*.py")):
        names.update(re.findall(r"^@scenario(?:\([^)]*\))?\s*\n(?:async )?def ([A-Za-z0-9_]+)", read(p), re.M))
    return names


def win_scenarios(root):
    """name -> (mode, os list) from build-aux/ports-scenarios/scenarios/*.toml"""
    out = {}
    for p in glob.glob(os.path.join(root, "build-aux", "ports-scenarios", "scenarios", "*.toml")):
        with open(p, "rb") as f:
            d = tomllib.load(f)
        out[os.path.splitext(os.path.basename(p))[0]] = (d.get("mode", "automated"), d.get("os", ["windows", "macos", "linux"]))
    return out


def mac_scenarios(root):
    d = os.path.join(root, "build-aux", "ports-scenarios-macos")
    names = {os.path.splitext(f)[0] for f in os.listdir(d) if f.endswith(".scn")}
    run_sh = read(os.path.join(d, "run.sh"))
    for part, marker in MAC_PARTS.items():
        if marker in run_sh:
            names.add(part)
    return names


def smoke_checks(root):
    text = read(os.path.join(root, "build-aux", "ports-smoke.sh"))
    return {k for k, marker in SMOKE.items() if marker in text}


def crate_names(root):
    return set(os.listdir(os.path.join(root, "crates")))


def resolve_cargo(root, ref):
    """Files that make the cargo ref, or [] when it does not exist. `crate/module` or `bookx/module` or `crate`."""
    crate, _, mod = ref.partition("/")
    if crate == "bookx":
        base = [os.path.join(root, "src")]
        sub = [""] + ["ui", "ui/editor", "editor_tools"]
    elif crate in crate_names(root):
        base = [os.path.join(root, "crates", crate)]
        sub = ["tests", "src"]
    else:
        return []
    files = []
    if not mod:
        for b in base:
            for dp, _, fs in os.walk(b):
                files += [os.path.join(dp, f) for f in fs if f.endswith(".rs")]
    else:
        for b in base:
            for s in sub:
                top = os.path.join(b, s) if s else b
                for cand in (os.path.join(top, mod + ".rs"), os.path.join(top, mod, "mod.rs")):
                    if os.path.isfile(cand):
                        files.append(cand)
                d = os.path.join(top, mod)
                if os.path.isdir(d):
                    for dp, _, fs in os.walk(d):
                        files += [os.path.join(dp, f) for f in fs if f.endswith(".rs")]
    return [f for f in files if TEST_MARK.search(read(f))]


def wiki_sections(root):
    """{page.md: {"h2": [slugs], "all": set of slugs}}"""
    out = {}
    for p in sorted(glob.glob(os.path.join(root, "wiki", "docs", "*.md"))):
        hs = headings(read(p))
        out[os.path.basename(p)] = {"h2": [s for lvl, s in hs if lvl == 2], "all": {s for _, s in hs}}
    return out


# ---------------------------------------------------------------------------------------------------- the matrix


def load(root=ROOT):
    with open(os.path.join(root, "build-aux", "feature-matrix.toml"), "rb") as f:
        return tomllib.load(f)


class World:
    """Everything the refs can point at, read once."""

    def __init__(self, root=ROOT):
        self.root = root
        self.ui = ui_scenarios(root)
        self.session = session_scenarios(root)
        self.win = win_scenarios(root)
        self.mac = mac_scenarios(root)
        self.smoke = smoke_checks(root)
        self.wiki = wiki_sections(root)
        self._cargo = {}

    def cargo(self, ref):
        if ref not in self._cargo:
            self._cargo[ref] = resolve_cargo(self.root, ref)
        return self._cargo[ref]

    def glob(self, names, pat):
        return sorted(n for n in names if fnmatch.fnmatchcase(n, pat)) if "*" in pat else ([pat] if pat in names else [])


def area_kind(data, f):
    areas = {a["id"]: a for a in data.get("area", [])}
    return f.get("kind") or areas.get(f["area"], {}).get("kind", "gui")


def evaluate(data, world):
    """{feature id: {platform: {"status": s, "detail": [..], "reason": str}}} and the list of problems with the refs."""
    problems, result = [], {}
    for f in data.get("feature", []):
        fid = f["id"]
        kind = area_kind(data, f)
        na = f.get("na", {})
        by_hand = f.get("by_hand", {})
        cells = {}
        for plat in PLATFORMS:
            if plat in na:
                if not str(na[plat]).strip():
                    problems.append(f"{fid}: na.{plat} needs a reason")
                cells[plat] = {"status": "na", "detail": [], "reason": na[plat]}
                continue
            found = []  # (status, text)
            for ref in f.get("cargo", []):
                files = world.cargo(ref)
                if not files:
                    problems.append(f"{fid}: cargo ref `{ref}` names no module or crate with tests")
                    continue
                if plat != "linux":
                    crate = ref.split("/")[0]
                    if crate in PORTS_SKIPPED_CRATES or ref.endswith("/perf_budgets"):
                        continue
                # a GTK-free crate's tests are end-to-end for a GTK-free feature; the app's own unit tests are always only "unit"
                found.append(("auto" if kind == "logic" and ref.split("/")[0] != "bookx" else "unit", f"cargo:{ref}"))
            if plat == "linux":
                for key, names, label in (("ui", world.ui, "ui"), ("session", world.session, "session")):
                    for ref in f.get(key, []):
                        hit = world.glob(names, ref)
                        if not hit:
                            problems.append(f"{fid}: {label} scenario `{ref}` does not exist")
                        else:
                            found.append(("auto", f"{label}:{ref}"))
            if plat == "windows":
                for ref in f.get("win", []):
                    if ref not in world.win:
                        problems.append(f"{fid}: Windows scenario `{ref}` does not exist in build-aux/ports-scenarios/scenarios/")
                        continue
                    mode, oses = world.win[ref]
                    if "windows" not in oses:
                        problems.append(f"{fid}: Windows scenario `{ref}` is not for Windows (os = {oses})")
                        continue
                    found.append(({"automated": "auto", "semi": "semi", "manual-only": "manual"}.get(mode, "auto"), f"win:{ref}"))
            if plat == "macos":
                for ref in f.get("mac", []):
                    if ref not in world.mac:
                        problems.append(f"{fid}: macOS scenario `{ref}` does not exist in build-aux/ports-scenarios-macos/")
                        continue
                    found.append(("auto", f"mac:{ref}"))
            if plat != "linux":
                for ref in f.get("smoke", []):
                    if ref not in world.smoke:
                        problems.append(f"{fid}: ports-smoke check `{ref}` does not exist")
                    else:
                        found.append(("auto", f"smoke:{ref}"))
            if plat in by_hand:
                text = str(by_hand[plat])
                m = re.match(r"(semi|manual): *(.+)", text)
                if not m:
                    problems.append(f"{fid}: by_hand.{plat} must start with `semi:` or `manual:`")
                else:
                    found.append((m.group(1), "by hand: " + m.group(2)))
            best = max((s for s, _ in found), key=lambda s: RANK[s], default="untested")
            cells[plat] = {"status": best, "detail": [t for _, t in found], "reason": ""}
        result[fid] = cells
    return result, problems


def validate_structure(data):
    problems = []
    areas = {}
    for a in data.get("area", []):
        for k in a:
            if k not in AREA_KEYS:
                problems.append(f"area {a.get('id')}: unknown key `{k}`")
        if a.get("kind") not in ("gui", "logic"):
            problems.append(f"area {a.get('id')}: kind must be gui or logic")
        areas[a["id"]] = a
    ids = set()
    for f in data.get("feature", []):
        fid = f.get("id", "?")
        for k in f:
            if k not in FEATURE_KEYS:
                problems.append(f"{fid}: unknown key `{k}`")
        for k in ("id", "area", "title", "src", "wiki"):
            if k not in f:
                problems.append(f"{fid}: missing `{k}`")
        if not ID_RE.match(fid):
            problems.append(f"{fid}: id must look like `area.name`")
        if fid in ids:
            problems.append(f"{fid}: duplicate id")
        ids.add(fid)
        if f.get("area") not in areas:
            problems.append(f"{fid}: unknown area `{f.get('area')}`")
        if f.get("kind", "gui") not in ("gui", "logic"):
            problems.append(f"{fid}: kind must be gui or logic")
        for k in ("na", "by_hand"):
            for plat in f.get(k, {}):
                if plat not in PLATFORMS:
                    problems.append(f"{fid}: {k}.{plat} is not a platform")
        for plat in f.get("na", {}):
            if plat == "windows" and (f.get("win")):
                problems.append(f"{fid}: n/a on windows but lists Windows scenarios")
            if plat == "macos" and f.get("mac"):
                problems.append(f"{fid}: n/a on macos but lists macOS scenarios")
            if plat == "linux" and (f.get("ui") or f.get("session")):
                problems.append(f"{fid}: n/a on linux but lists Linux scenarios")
    pids = set()
    for p in data.get("planned", []):
        for k in p:
            if k not in PLANNED_KEYS:
                problems.append(f"planned {p.get('id')}: unknown key `{k}`")
        if p.get("id") in pids or p.get("id") in ids:
            problems.append(f"planned {p.get('id')}: duplicate id")
        pids.add(p.get("id"))
    return problems


def check_wiki(data, world):
    problems = []
    cfg = data.get("wiki", {})
    exempt_pages = cfg.get("exempt_pages", {})
    exempt_sections = set(cfg.get("exempt_sections", []))
    mapped = set()
    for f in data.get("feature", []):
        for ref in f.get("wiki", []):
            page, _, anchor = ref.partition("#")
            if page not in world.wiki or anchor not in world.wiki[page]["all"]:
                problems.append(f"{f['id']}: wiki section `{ref}` does not exist")
            mapped.add(ref)
    for page, info in world.wiki.items():
        if page in exempt_pages:
            continue
        for s in info["h2"]:
            if s in exempt_sections:
                continue
            if f"{page}#{s}" not in mapped:
                problems.append(f"wiki section `{page}#{s}` is not mapped to any feature in build-aux/feature-matrix.toml")
    for page in exempt_pages:
        if page not in world.wiki:
            problems.append(f"wiki.exempt_pages names `{page}` which does not exist")
    return problems


def totals(data, cells):
    """{platform: {status: count}}"""
    t = {p: {s: 0 for s in list(RANK) + ["na"]} for p in PLATFORMS}
    for f in data.get("feature", []):
        for p in PLATFORMS:
            t[p][cells[f["id"]][p]["status"]] += 1
    return t


def baseline_numbers(t):
    return {
        "untested": {p: t[p]["untested"] for p in PLATFORMS},
        "unit_only": {p: t[p]["unit"] for p in PLATFORMS},
    }


def check_baseline(t, baseline):
    problems = []
    now = baseline_numbers(t)
    for key in ("untested", "unit_only"):
        for p in PLATFORMS:
            if now[key][p] > baseline.get(key, {}).get(p, 0):
                problems.append(
                    f"{p}: {now[key][p]} {key.replace('_', '-')} cells, the baseline allows {baseline.get(key, {}).get(p, 0)} "
                    "(add a test, mark the cell n/a with a reason, or record a by_hand check; the number may only go down)"
                )
    return problems


def load_gen():
    spec = importlib.util.spec_from_file_location("gen_feature_matrix", os.path.join(HERE, "gen-feature-matrix.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def check_generated(root, data, cells):
    path = os.path.join(root, "docs", "port-feature-matrix.md")
    want = load_gen().render(data, cells)
    have = read(path) if os.path.exists(path) else ""
    if have != want:
        return ["docs/port-feature-matrix.md is out of date: run build-aux/gen-feature-matrix.py"]
    return []


def run(root=ROOT, update_baseline=False, summary=False):
    data = load(root)
    problems = validate_structure(data)
    world = World(root)
    cells, p2 = evaluate(data, world)
    problems += p2 + check_wiki(data, world)
    problems = list(dict.fromkeys(problems))
    t = totals(data, cells)
    if summary:
        for p in PLATFORMS:
            print(p, {k: v for k, v in t[p].items()})
        return 0
    bpath = os.path.join(root, "build-aux", "feature-matrix-baseline.json")
    baseline = json.loads(read(bpath)) if os.path.exists(bpath) else {}
    if update_baseline:
        now = baseline_numbers(t)
        for key in now:
            for p in PLATFORMS:
                if p in baseline.get(key, {}):
                    now[key][p] = min(now[key][p], baseline[key][p])
        with open(bpath, "w", encoding="utf8") as f:
            json.dump(now, f, indent=2)
            f.write("\n")
        print(f"baseline written: {now}")
        return 0
    problems += check_baseline(t, baseline)
    if not problems:
        problems += check_generated(root, data, cells)
    if problems:
        print("feature-matrix: FAILED", file=sys.stderr)
        for p in problems:
            print("  " + p, file=sys.stderr)
        return 1
    n = len(data.get("feature", []))
    print(f"feature-matrix: ok ({n} features; untested " + ", ".join(f"{p} {t[p]['untested']}" for p in PLATFORMS) + ")")
    return 0


if __name__ == "__main__":
    sys.exit(run(update_baseline="--update-baseline" in sys.argv, summary="--summary" in sys.argv))

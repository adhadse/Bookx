#!/usr/bin/env python3
"""Writes docs/port-feature-matrix.md from build-aux/feature-matrix.toml.

    build-aux/gen-feature-matrix.py           # rewrite the file
    build-aux/gen-feature-matrix.py --check   # exit 1 when the file is not what the TOML makes (check-feature-matrix.py does this too)
"""
import importlib.util
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
PLATFORMS = ("linux", "windows", "macos")
NAMES = {"linux": "Linux", "windows": "Windows", "macos": "macOS"}
ORDER = ["auto", "unit", "semi", "manual", "na", "untested"]


def _checker():
    spec = importlib.util.spec_from_file_location("check_feature_matrix", os.path.join(HERE, "check-feature-matrix.py"))
    mod = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(mod)
    return mod


def cell(c):
    s = c["status"]
    if s == "na":
        r = c["reason"].strip()
        r = r if len(r) <= 60 else r[:57].rsplit(" ", 1)[0] + "..."
        return f"n/a ({r})"
    if s == "untested":
        return "**UNTESTED**"
    return s


def render(data, cells):
    areas = data.get("area", [])
    feats = data.get("feature", [])
    chk = _checker()
    t = chk.totals(data, cells)
    L = []
    w = L.append
    w("# Feature matrix: what is tested where")
    w("")
    w("Internal note, not the wiki. **Generated** from `build-aux/feature-matrix.toml` by `build-aux/gen-feature-matrix.py`; do not edit")
    w("by hand. `build-aux/check-feature-matrix.py` (run by `build-aux/lint-checks.sh`) fails when this file is stale, when a test named in the")
    w("matrix does not exist, when a section of the public wiki is not mapped to a feature, or when the number of UNTESTED cells goes up.")
    w("")
    w(f"{len(feats)} features in {len(areas)} areas, three platforms. How the platforms are tested: [Windows VM](port-windows-vm.md) "
      "(TOML scenarios in `build-aux/ports-scenarios/`), [real Mac and Tart VM](port-macos-real.md) (`build-aux/ports-scenarios-macos/`), "
      "[unit tests on Windows and macOS](port-tests.md) (the `ports` workflow runs every crate's tests and the app's unit tests), "
      "[audio](port-audio.md), [OS integration](port-os-integration.md); Linux has `build-aux/ui-tests*.sh` (Broadway), `build-aux/session/` "
      "(real GNOME Shell) and `cargo test`.")
    w("")
    w("## Legend")
    w("")
    w("| Cell | Meaning |")
    w("|---|---|")
    w("| auto | a test of that platform runs unattended on the real build and decides pass or fail. For a GUI feature that is a UI scenario (Linux: `ui`/`session`; Windows: a `ports-scenarios` file; macOS: a `.scn` file or a part of `run.sh`); for a GTK-free feature (the CLI, servers, backup, conversion) a Rust test, which the `ports` workflow runs on Windows and macOS too |")
    w("| unit | only Rust unit tests of the logic behind a GUI feature: the widgets are not exercised on that platform |")
    w("| semi | the checks pass and a person looks at a screenshot, or it was checked once by hand and the note says where |")
    w("| manual | needs a person (hardware, a screen reader, a real service); nothing runs it |")
    w("| n/a (reason) | cannot exist on that platform by design |")
    w("| **UNTESTED** | expected on that platform and nothing covers it: this is the work list |")
    w("")
    w("## Totals")
    w("")
    w("| Platform | " + " | ".join(ORDER) + " |")
    w("|---|" + "---|" * len(ORDER))
    for p in PLATFORMS:
        w(f"| {NAMES[p]} | " + " | ".join(str(t[p][s]) for s in ORDER) + " |")
    w("")
    w("## How to add a feature")
    w("")
    w("1. Add a `[[feature]]` to `build-aux/feature-matrix.toml`: a stable `id` (`area.name`), the `area`, a `title` (name and one line), "
      "`src` (code path) and `wiki` (the `page.md#section` list it documents; a new `##` section of `wiki/docs` must be named by some feature, "
      "or the check fails).")
    w("2. Name the tests per platform: `ui`/`session` (Linux scenarios; `prefix*` is allowed), `cargo` (`crate/module`, runs on all three), `win` "
      "(file in `build-aux/ports-scenarios/scenarios/`), `mac` (`.scn` file or a `run.sh` part), `smoke`; or `by_hand` (`semi:`/`manual:` plus where); "
      "or `na` with the reason when the feature cannot exist there. Nothing named means UNTESTED, which is allowed only while the baseline "
      "(`build-aux/feature-matrix-baseline.json`) has room: it may only go down.")
    w("3. Run `build-aux/gen-feature-matrix.py` and commit the result, then `build-aux/check-feature-matrix.py`. After you add tests, "
      "run `build-aux/check-feature-matrix.py --update-baseline` to lower the baseline.")
    w("")
    w("Not shipped (planned, partial or decided against) features are listed at the end and are not tested on purpose.")
    w("")
    # ---- tables
    by_area = {a["id"]: [] for a in areas}
    for f in feats:
        by_area[f["area"]].append(f)
    w("## Features by area")
    for a in areas:
        fs = by_area[a["id"]]
        if not fs:
            continue
        w("")
        w(f"### {a['title']}")
        w("")
        if a.get("note"):
            w(a["note"])
            w("")
        w("| Feature | Linux | Windows | macOS |")
        w("|---|---|---|---|")
        for f in fs:
            w(f"| `{f['id']}`: {f['title']} | " + " | ".join(cell(cells[f["id"]][p]) for p in PLATFORMS) + " |")
        w("")
        w("<details><summary>Tests and sources of this area</summary>")
        w("")
        for f in fs:
            w(f"- `{f['id']}` (source: {f['src']})")
            for p in PLATFORMS:
                c = cells[f["id"]][p]
                if c["status"] == "na":
                    w(f"    - {NAMES[p]}: n/a, {c['reason']}")
                elif c["detail"]:
                    shown = ", ".join(f"`{d}`" if not d.startswith("by hand") else d for d in c["detail"])
                    w(f"    - {NAMES[p]}: {shown}")
        w("")
        w("</details>")
    # ---- untested lists
    w("")
    w("## UNTESTED, by platform, in priority order")
    w("")
    w("Priority is the order of the areas above (library and reading first). Run the item's platform with the scenario runner of that "
      "platform: Windows `build-aux/ports-scenarios/run.py` ([how](port-windows-vm.md)), macOS `build-aux/ports-scenarios-macos/run.sh` "
      "([how](port-macos-real.md)), Linux `build-aux/ui-tests.sh`.")
    for p in PLATFORMS:
        items = [f for f in feats if cells[f["id"]][p]["status"] == "untested"]
        w("")
        w(f"### {NAMES[p]}: {len(items)} untested")
        w("")
        if not items:
            w("None.")
        for i, f in enumerate(items, 1):
            w(f"{i}. `{f['id']}`: {f['title']}")
    w("")
    w("## Unit-only: the logic has Rust tests, the widgets are not exercised on that platform")
    w("")
    w("These are the next candidates for a Windows or macOS scenario, in priority order (a GUI feature that only a unit test covers). "
      "The Linux scenario in brackets is the one to port: its dev script (`build-aux/ui-tests*.sh`) usually runs unchanged in "
      "`build-aux/ports-scenarios/scenarios/*.toml` or a `.scn` file.")
    for p in ("windows", "macos"):
        items = [f for f in feats if cells[f["id"]][p]["status"] == "unit"]
        w("")
        w(f"### {NAMES[p]}: {len(items)} unit-only")
        w("")
        for i, f in enumerate(items, 1):
            hint = f.get("ui", [])[:3]
            w(f"{i}. `{f['id']}`: {f['title']}" + (f" [Linux: {', '.join(hint)}]" if hint else ""))
    items = [f for f in feats if cells[f["id"]]["linux"]["status"] == "unit"]
    w("")
    w(f"### Linux: {len(items)} unit-only")
    w("")
    for i, f in enumerate(items, 1):
        w(f"{i}. `{f['id']}`: {f['title']}")
    w("")
    w("## Not shipped")
    w("")
    w("Planned, partial or decided against (`docs/remaining.md`, `docs/roadmap-status.md`, README non-goals). Not in the tables: nothing to test yet.")
    w("")
    for pl in data.get("planned", []):
        w(f"- `{pl['id']}`: {pl['title']} ({pl['src']})")
    w("")
    return "\n".join(L)


def main():
    chk = _checker()
    data = chk.load(ROOT)
    world = chk.World(ROOT)
    cells, problems = chk.evaluate(data, world)
    if problems:
        print("fix feature-matrix.toml first:", *problems, sep="\n  ", file=sys.stderr)
        return 1
    text = render(data, cells)
    path = os.path.join(ROOT, "docs", "port-feature-matrix.md")
    if "--check" in sys.argv:
        have = open(path, encoding="utf8").read() if os.path.exists(path) else ""
        if have != text:
            print("docs/port-feature-matrix.md is out of date: run build-aux/gen-feature-matrix.py", file=sys.stderr)
            return 1
        return 0
    with open(path, "w", encoding="utf8") as f:
        f.write(text)
    print(f"wrote {path}")
    return 0


if __name__ == "__main__":
    sys.exit(main())

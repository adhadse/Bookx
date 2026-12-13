#!/usr/bin/env python3
"""results-table.py RESULTS.json...: the results of a scenario run as a Markdown table (docs/port-windows-vm.md) and the totals."""
import json
import sys
from pathlib import Path


def main(paths: list[str]) -> int:
    rows: dict[str, dict] = {}
    for p in paths:
        for r in json.loads(Path(p).read_text(encoding="utf-8")):
            if r["name"] not in rows or r["status"] not in ("skip",):
                rows[r["name"]] = r
    order = [l.strip() for l in (Path(__file__).resolve().parent.parent / "ports-scenarios" / "order.txt").read_text().splitlines() if l.strip() and not l.startswith("#")]
    names = sorted(rows, key=lambda n: (order.index(n) if n in order else len(order), n))
    print("| Scenario | Result | What it checks |\n|---|---|---|")
    n = {}
    for name in names:
        r = rows[name]
        st = r["status"]
        n[st] = n.get(st, 0) + 1
        checks = len(r.get("checks", []))
        extra = f" ({checks} checks, {r.get('seconds', 0):.0f} s)" if checks else ""
        print(f"| `{name}` | {st}{extra} | {r.get('title', '')} |")
    print()
    print("Totals: " + ", ".join(f"{v} {k}" for k, v in sorted(n.items())))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))

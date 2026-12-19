#!/usr/bin/env python3
"""Runs the platform-neutral feature scenarios of the ports (docs/port-windows-vm.md, build-aux/ports-scenarios/README.md).

  python3 run.py --exe BOOKX --cli BOOKX_CLI --work DIR [--out DIR] [--only a,b] [--list] [--no-net] [--wipe-profile]
                 [--watch [--pause S] [--slow F] [--helper watch.ps1]] [--ordered]

A scenario is one TOML file in scenarios/. It runs steps (a GUI run driven by BOOKX_DEV_SCRIPT, a bookx-cli call, any
program, a background instance that is killed later) and checks their output with regular expressions. Standard library
only (Python 3.11+: tomllib), so the same file runs in the Windows VM, on a macOS runner and on Linux.

Result: one line per scenario and check on stdout, results.json in --out, exit code = number of failed scenarios.
"""
import argparse
import json
import os
import re
import shutil
import signal
import subprocess
import sys
import time
import tomllib
import urllib.request
from pathlib import Path

HERE = Path(__file__).resolve().parent
WINDOWS = os.name == "nt"
OS_NAME = "windows" if WINDOWS else ("macos" if sys.platform == "darwin" else "linux")


def posix(p) -> str:
    """Forward slashes everywhere: Windows takes them, and the dev script and the TOML files stay portable."""
    return str(p).replace("\\", "/")


def profile_dirs() -> list[Path]:
    """The per-user folders of the app (the `directories` crate ignores XDG_* on Windows and macOS)."""
    if WINDOWS:
        return [Path(os.environ[k]) / "adhadse" / "Bookx" for k in ("APPDATA", "LOCALAPPDATA") if k in os.environ]
    if OS_NAME == "macos":
        h = Path.home() / "Library"
        return [h / "Application Support" / "com.adhadse.Bookx", h / "Caches" / "com.adhadse.Bookx"]
    return []


def kill_hard(proc: subprocess.Popen) -> None:
    if proc.poll() is not None:
        return
    if WINDOWS:
        subprocess.run(["taskkill", "/F", "/T", "/PID", str(proc.pid)], capture_output=True)
    else:
        os.kill(proc.pid, signal.SIGKILL)


class Watch:
    """The visible run: a pause after every GUI step, slower waits, the scenario name on screen, screenshots.

    On Windows a helper (`build-aux/winvm/watch.ps1`) runs in the desktop session: a caption bar, the pointer parked
    over the window in front and full-screen screenshots on request. Elsewhere only the pauses apply.
    """

    def __init__(self, a, out: Path):
        self.pause = a.pause
        self.slow = a.slow
        self.dir = out / "watch"
        self.dir.mkdir(parents=True, exist_ok=True)
        self.proc = None
        self.n = 0
        helper = Path(a.helper) if a.helper else HERE.parent / "winvm" / "watch.ps1"
        if WINDOWS and helper.exists():
            for f in ("stop", "shot.req"):
                (self.dir / f).unlink(missing_ok=True)
            self.proc = subprocess.Popen(
                ["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-WindowStyle", "Hidden", "-File", str(helper), str(self.dir)],
                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, stdin=subprocess.DEVNULL)

    def caption(self, text: str) -> None:
        (self.dir / "caption.txt").write_text(text, encoding="utf-8")

    def shot(self, name: str, wait: float = 3.0) -> None:
        if not self.proc:
            return
        target = self.dir / f"{name}.png"
        req = self.dir / "shot.req"
        req.write_text(str(target), encoding="utf-8")
        t0 = time.time()
        while req.exists() and time.time() - t0 < wait:
            time.sleep(0.1)

    def stop(self) -> None:
        if self.proc:
            (self.dir / "stop").write_text("1")
            try:
                self.proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                kill_hard(self.proc)

    def script(self, script: str) -> tuple[str, float]:
        """The dev script with a pause after every command and the waits stretched; and the seconds this adds."""
        out, added = [], 0.0
        for cmd in script.split(","):
            if cmd.startswith("wait:"):
                try:
                    ms = int(cmd[5:])
                except ValueError:
                    out.append(cmd)
                    continue
                stretched = int(ms * self.slow)
                added += (stretched - ms) / 1000
                out.append(f"wait:{stretched}")
                continue
            if cmd == "quit":
                out.append(f"wait:{int(self.pause * 2000)}")
                added += self.pause * 2
            out.append(cmd)
            if cmd != "quit" and cmd:
                out.append(f"wait:{int(self.pause * 1000)}")
                added += self.pause
        return ",".join(out), added


def ordered(files: list[Path]) -> list[Path]:
    """The scenarios in the priority order of order.txt (core reading and library first); unlisted ones last."""
    order = [l.strip() for l in (HERE / "order.txt").read_text(encoding="utf-8").splitlines() if l.strip() and not l.startswith("#")]
    rank = {n: i for i, n in enumerate(order)}
    return sorted(files, key=lambda f: (rank.get(f.stem, len(rank)), f.stem))


class Ctx:
    def __init__(self, a, name: str):
        self.a = a
        self.name = name
        self.dir = Path(a.work).resolve() / name
        self.vars = {
            "exe": posix(a.exe),
            "cli": posix(a.cli),
            "work": posix(self.dir),
            "lib": posix(self.dir / "lib"),
            "fix": posix(Path(a.work).resolve() / "fixtures"),
            "shots": posix(Path(a.out).resolve() / "shots"),
            "name": name,
            "sep": os.sep,
            "bundle": posix(Path(a.exe).resolve().parent.parent),
            "py": posix(sys.executable),
            "ports": posix(HERE),
            "tag": os.environ.get("PORTS_TAG", "1x"),  # the display scale the screenshots are taken at (screens scenario)
        }
        self.lib_override = None
        self.spec: dict = {}
        self.bg: dict[str, tuple[subprocess.Popen, Path]] = {}
        self.results: list[dict] = []

    def sub(self, s: str) -> str:
        for k, v in self.vars.items():
            s = s.replace("{" + k + "}", v)
        # {port:FILE}: the port a server wrote to FILE (fake-webdav.py binds a free one)
        return re.sub(r"\{port:([^}]+)\}", lambda m: Path(m.group(1)).read_text().strip(), s)

    def env(self, extra: dict) -> dict:
        e = dict(os.environ)
        d = self.dir
        e.update(
            BOOKX_SECRETS="memory",
            BOOKX_LIBRARY=self.lib_override or str(d / "lib"),
            XDG_CONFIG_HOME=str(d / "cfg"),
            XDG_CACHE_HOME=str(d / "cache"),
            XDG_STATE_HOME=str(d / "state"),
            XDG_DATA_HOME=str(d / "data"),
            BOOKX_OFFLINE="1",
            BOOKX_NO_FORWARD="1",  # a second instance on purpose must not hand its work to the first (Windows)
            BOOKX_DICT_AUTO="off",
            BOOKX_UPDATE_AUTO="off",
            BOOKX_NO_MPRIS="1",
            GSK_RENDERER="cairo",
            RUST_BACKTRACE="1",
        )
        if self.lib_override == "default":
            e.pop("BOOKX_LIBRARY", None)
        for k, v in extra.items():
            if v == "@unset":  # a variable the harness sets by default and this step wants absent
                e.pop(k, None)
            else:
                e[k] = self.sub(str(v))
        return e

    def check(self, what: str, ok: bool, detail: str = "") -> None:
        self.results.append({"check": what, "ok": bool(ok), "detail": detail if not ok else ""})


def run_checks(ctx: Ctx, step: dict, out: str, rc: int | None) -> None:
    label = step.get("label") or step.get("gui", step.get("run", step.get("cli", step.get("kill", step.get("wait", "")))))
    label = (" ".join(label) if isinstance(label, list) else str(label))[:60]
    for rx in step.get("expect", []):
        ok = re.search(ctx.sub(rx), out, re.M) is not None
        ctx.check(f"expect /{rx}/", ok, f"not found; last output: {out[-600:]!r}")
    for rx in step.get("reject", []):
        ok = re.search(ctx.sub(rx), out, re.M) is None
        m = re.search(ctx.sub(rx), out, re.M)
        ctx.check(f"reject /{rx}/", ok, f"found: {m.group(0)!r}" if m else "")
    if "exit" in step and rc is not None:
        ctx.check(f"exit code {step['exit']}", rc == step["exit"], f"was {rc}")
    for f in step.get("files", []):
        p = Path(ctx.sub(f))
        ctx.check(f"file exists {f}", p.exists() and (p.is_dir() or p.stat().st_size > 0), str(p))
    for f in step.get("files_absent", []):
        ctx.check(f"file absent {f}", not Path(ctx.sub(f)).exists(), "")
    for f, rx in step.get("file_contains", []):
        p = Path(ctx.sub(f))
        try:
            txt = p.read_bytes().decode("utf-8", "replace")
        except OSError as e:
            ctx.check(f"{f} contains /{rx}/", False, str(e))
            continue
        ctx.check(f"{f} contains /{rx}/", re.search(ctx.sub(rx), txt, re.M) is not None, txt[-300:])
    for f, rx in step.get("file_rejects", []):  # [file, regex]: the file must not match
        p = Path(ctx.sub(f))
        txt = p.read_bytes().decode("utf-8", "replace") if p.exists() else ""
        m = re.search(ctx.sub(rx), txt, re.M)
        ctx.check(f"{f} has no /{rx}/", m is None, f"found: {m.group(0)!r}" if m else "")
    for item in step.get("http", []):  # [url, regex] or [url, regex, "POST", body]
        url, rx = ctx.sub(item[0]), item[1]
        req = urllib.request.Request(url, method=item[2] if len(item) > 2 else "GET", data=item[3].encode() if len(item) > 3 else None,
                                     headers={"Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(req, timeout=10) as r:
                body = r.read(200000).decode("utf-8", "replace")
        except Exception as e:  # noqa: BLE001 - any failure is the result
            body = f"ERROR {e}"
        ctx.check(f"{req.get_method()} {url} matches /{rx}/", re.search(rx, body, re.M) is not None, body[:300])


def spawn(ctx: Ctx, argv: list[str], env: dict, name: str) -> tuple[subprocess.Popen, Path]:
    log = ctx.dir / f"{name}.log"
    f = open(log, "wb")
    kw = {}
    if WINDOWS:
        kw["creationflags"] = 0x00000200  # CREATE_NEW_PROCESS_GROUP
    p = subprocess.Popen(argv, stdout=f, stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL, env=env, cwd=ctx.dir, **kw)
    return p, log


def read_log(log: Path) -> str:
    try:
        return log.read_bytes().decode("utf-8", "replace")
    except OSError:
        return ""


def do_step(ctx: Ctx, step: dict, i: int) -> None:
    timeout = step.get("timeout", 120) * float(os.environ.get("PORTS_TIMEOUT_SCALE", "1"))
    env = ctx.env(step.get("env", {}))
    if "sleep" in step:
        time.sleep(step["sleep"])
        run_checks(ctx, step, "", None)
        return
    if "write" in step:  # write = [path, text]
        p = Path(ctx.sub(step["write"][0]))
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_text(ctx.sub(step["write"][1]), encoding="utf-8")
        run_checks(ctx, step, "", None)
        return
    if "mkdir" in step:
        for d in step["mkdir"]:
            Path(ctx.sub(d)).mkdir(parents=True, exist_ok=True)
        run_checks(ctx, step, "", None)
        return
    if "copy" in step:  # copy = [src, dst]
        src, dst = (Path(ctx.sub(x)) for x in step["copy"])
        dst.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(src, dst) if src.is_dir() else shutil.copy2(src, dst)
        run_checks(ctx, step, "", None)
        return
    if "kill" in step:
        p, log = ctx.bg.pop(step["kill"])
        time.sleep(step.get("after", 0))
        alive = p.poll() is None
        kill_hard(p)
        p.wait(timeout=30)
        out = read_log(log)
        ctx.check(f"{step['kill']} was still running when killed", alive, "it had exited by itself")
        run_checks(ctx, step, out, None)
        return
    if "fullshot" in step:  # a screenshot of the whole screen (Windows only): the real window with its frame and the desktop
        target = Path(ctx.sub(step["fullshot"]))
        target.parent.mkdir(parents=True, exist_ok=True)
        if not WINDOWS:
            ctx.check("full-screen screenshots are taken on Windows only", True)
            return
        script = HERE.parent / "winvm" / "screenshot.ps1"
        subprocess.run(["powershell.exe", "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", str(script), str(target)], capture_output=True, timeout=60)
        ctx.check(f"screenshot {target.name}", target.exists() and target.stat().st_size > 0, str(target))
        return
    if "wait" in step:
        p, log = ctx.bg.pop(step["wait"])
        try:
            rc = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            kill_hard(p)
            p.wait()
            ctx.check(f"{step['wait']} finished within {timeout:.0f}s", False, read_log(log)[-600:])
            return
        run_checks(ctx, step, read_log(log), rc)
        return
    if "open_with" in step:  # what a double click does: the registered "open" command of a ProgID with %1 replaced
        import winreg  # Windows only

        progid, target = step["open_with"][0], ctx.sub(step["open_with"][1])
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, rf"Software\Classes\{progid}\shell\open\command") as k:
            command = winreg.QueryValue(k, None)
        line = command.replace("%1", target).replace("%L", target)
        env["BOOKX_DEV_SCRIPT"] = ctx.sub(step["gui"])
        step = dict(step, opened_command=line)
        p, log = spawn(ctx, line, env, f"step{i}")  # a command LINE, as CreateProcess gets it from the shell
        if "background" in step:
            ctx.bg[step["background"]] = (p, log)
            time.sleep(step.get("settle", 0))
            return
        try:
            rc = p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            kill_hard(p)
            p.wait()
            ctx.check("the opened app finished in time", False, read_log(log)[-600:])
            return
        out = read_log(log)
        if ctx.a.show:
            print(f"----- {ctx.name} step {i} opened with {line}\n{out}\n-----")
        ctx.check(f"opened with: {line[:150]}", True)
        run_checks(ctx, step, out, rc)
        return
    if "gui" in step:
        env["BOOKX_DEV_SCRIPT"] = ctx.sub(step["gui"])
        if WATCH and ctx.spec.get("watch", True):
            env["BOOKX_DEV_SCRIPT"], extra_s = WATCH.script(env["BOOKX_DEV_SCRIPT"])
            timeout += extra_s * 1.2 + 20
        argv = [ctx.vars["exe"]] + [ctx.sub(x) for x in step.get("args", [])]
    elif "cli" in step:
        argv = [ctx.vars["cli"]] + [ctx.sub(x) for x in step["cli"]]
    elif "run" in step:
        argv = [ctx.sub(x) for x in step["run"]]
    elif any(k in step for k in ("http", "files", "files_absent", "file_contains", "file_rejects")):
        run_checks(ctx, step, "", None)  # only checks: the state of the machine after earlier steps
        return
    else:
        ctx.check("step has a known kind", False, str(step))
        return
    if "background" in step:
        ctx.bg[step["background"]] = spawn(ctx, argv, env, step["background"])
        time.sleep(step.get("settle", 0))
        return
    p, log = spawn(ctx, argv, env, f"step{i}")
    t0 = time.time()
    try:
        if WATCH and "gui" in step:
            tick = 0
            while p.poll() is None and time.time() - t0 < timeout:
                time.sleep(0.5)
                tick += 1
                if tick % 8 == 4:  # a screenshot of the screen every four seconds
                    WATCH.n += 1
                    WATCH.shot(f"{ctx.name}-{WATCH.n:03d}")
            rc = p.wait(timeout=1)
        else:
            rc = p.wait(timeout=timeout)
        timed_out = False
    except subprocess.TimeoutExpired:
        kill_hard(p)
        p.wait()
        rc, timed_out = None, True
    dt = time.time() - t0
    out = read_log(log)
    (ctx.dir / f"step{i}.txt").write_text(out, encoding="utf-8")
    if ctx.a.show:
        print(f"----- {ctx.name} step {i} (exit {rc})\n{out}\n-----")
    if "gui" in step:
        ctx.check(f"the GUI ran its script and quit by itself ({dt:.1f}s)", not timed_out, f"still running after {timeout:.0f}s")
    elif timed_out:
        ctx.check("the program finished in time", False, f"{timeout:.0f}s")
    run_checks(ctx, step, out, rc)


WATCH: "Watch | None" = None


def run_scenario(a, path: Path, fixtures_ok: bool, position: str = "") -> dict:
    name = path.stem
    spec = tomllib.loads(path.read_text(encoding="utf-8"))
    res = {"name": name, "title": spec.get("title", ""), "mode": spec.get("mode", "automated"), "needs": spec.get("needs", [])}
    oses = spec.get("os", ["windows", "macos", "linux"])
    if OS_NAME not in oses:
        return res | {"status": "skip", "reason": f"not for {OS_NAME}"}
    if res["mode"] == "manual-only":
        return res | {"status": "manual", "reason": spec.get("why", "")}
    for need in res["needs"]:
        if need == "net" and a.no_net:
            return res | {"status": "skip", "reason": "NET=0"}
        if need == "user" and not a.user:
            return res | {"status": "skip", "reason": "needs --user (run as the non-ASCII account: vm.sh user)"}
        if need == "audio" and not a.audio:
            return res | {"status": "skip", "reason": "no --audio"}
        if need == "windows-admin" and not a.admin:
            return res | {"status": "skip", "reason": "no --admin"}
    ctx = Ctx(a, name)
    ctx.spec = spec
    if WATCH:
        WATCH.caption(f"{position}  {name}: {res['title']}"[:140])
    if ctx.dir.exists():
        shutil.rmtree(ctx.dir, ignore_errors=True)
    ctx.dir.mkdir(parents=True)
    if spec.get("lib") == "default":  # the app's own default: Documents/Bookx Library of the current user
        lib = posix(Path.home() / "Documents" / "Bookx Library")
        shutil.rmtree(lib, ignore_errors=True)
        ctx.vars["lib"] = lib
        ctx.lib_override = "default"
    elif "lib" in spec:  # a library folder with an awkward name: {work} is already known here
        lib = ctx.sub(spec["lib"])
        ctx.vars["lib"] = lib
        ctx.lib_override = lib
    if a.wipe_profile and spec.get("wipe_profile", True):
        for d in profile_dirs():
            shutil.rmtree(d, ignore_errors=True)
    t0 = time.time()
    try:
        for i, step in enumerate(spec.get("step", [])):
            do_step(ctx, step, i)
    except Exception as e:  # noqa: BLE001 - a runner error is a failed scenario
        ctx.check("runner error", False, repr(e))
    finally:
        for p, _ in ctx.bg.values():
            kill_hard(p)
    failed = [r for r in ctx.results if not r["ok"]]
    status = "fail" if failed else "pass"
    if status == "pass" and res["mode"] == "semi":
        status = "semi"
    return res | {"status": status, "seconds": round(time.time() - t0, 1), "checks": ctx.results}


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe")
    ap.add_argument("--cli")
    ap.add_argument("--work", default="ports-work")
    ap.add_argument("--out", default="ports-out")
    ap.add_argument("--only", default="")
    ap.add_argument("--list", action="store_true")
    ap.add_argument("--no-net", action="store_true")
    ap.add_argument("--show", action="store_true", help="print everything the programs said")
    ap.add_argument("--audio", action="store_true", help="the machine has an audio output (or a virtual one)")
    ap.add_argument("--user", action="store_true", help="running as the account with a non-ASCII name")
    ap.add_argument("--admin", action="store_true")
    ap.add_argument("--watch", action="store_true", help="a visible run: pauses, slow waits, the scenario name on screen, screenshots (implies --ordered)")
    ap.add_argument("--pause", type=float, default=1.5, help="--watch: seconds to wait after each GUI step")
    ap.add_argument("--slow", type=float, default=1.0, help="--watch: multiplier for every wait: of a dev script")
    ap.add_argument("--helper", default="", help="--watch: the on-screen helper (default build-aux/winvm/watch.ps1, Windows only)")
    ap.add_argument("--ordered", action="store_true", help="run in the priority order of order.txt (core reading and library first)")
    ap.add_argument("--wipe-profile", action="store_true", help="delete the per-user app folders before every scenario (a disposable machine only)")
    a = ap.parse_args()
    global WATCH
    files = sorted((HERE / "scenarios").glob("*.toml"))
    if a.ordered or a.watch:
        files = ordered(files)
    if a.only:
        want = set(a.only.split(","))
        files = [f for f in files if f.stem in want]
    if a.list:
        for f in files:
            s = tomllib.loads(f.read_text(encoding="utf-8"))
            print(f"{f.stem:32} {s.get('mode', 'automated'):12} {s.get('title', '')}")
        return 0
    if not (a.exe and a.cli):
        ap.error("--exe and --cli are needed")
    Path(a.out).mkdir(parents=True, exist_ok=True)
    Path(a.out, "shots").mkdir(exist_ok=True)
    work = Path(a.work)
    work.mkdir(parents=True, exist_ok=True)
    subprocess.run([sys.executable, str(HERE / "fixtures.py"), "--cli", a.cli, str(work / "fixtures")], check=True)
    results = []
    if a.watch:
        WATCH = Watch(a, Path(a.out).resolve())
    for k, f in enumerate(files, 1):
        r = run_scenario(a, f, True, f"{k}/{len(files)}")
        results.append(r)
        print(f"{r['status'].upper():7} {r['name']:32} {r.get('seconds', ''):>6} {r.get('reason', '')}")
        for c in r.get("checks", []):
            if not c["ok"]:
                print(f"          FAIL {c['check']}\n               {c['detail'][:700]}")
        sys.stdout.flush()
    if WATCH:
        WATCH.caption("done")
        WATCH.stop()
    Path(a.out, "results.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    n = {k: sum(1 for r in results if r["status"] == k) for k in ("pass", "semi", "fail", "skip", "manual")}
    print("summary:", " ".join(f"{k}={v}" for k, v in n.items()))
    return n["fail"]


if __name__ == "__main__":
    sys.exit(main())

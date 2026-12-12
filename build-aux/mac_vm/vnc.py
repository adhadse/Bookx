#!/usr/bin/env python3
"""Drives a macOS virtual machine through its VNC endpoint (docs/port-macos-real.md, "macOS VM (Tart)").

Input goes through the VNC protocol, which the hypervisor turns into events of the virtual keyboard and pointer, so
nothing inside the guest needs an Accessibility permission; the framebuffer is the screenshot, so nothing needs a
Screen Recording permission either. Needs `vncdotool` (pure Python: `pip install vncdotool` in a venv).

  vnc.py --port 5901 [--password PW] COMMAND [ARGS]       one command, or
  vnc.py --port 5901 [--password PW] batch < commands.txt   one command per line (blank lines and # ignored)

Commands (coordinates are pixels of the VNC framebuffer; `shot` prints the size):
  shot FILE [MAXW]     save a screenshot (and FILE.small.png of at most MAXW pixels)           click X Y [BUTTON]     BUTTON 1 left (default), 2 middle, 3 right
  dblclick X Y         double click                 move X Y
  drag X1 Y1 X2 Y2     press, move, release         type TEXT              typed key by key (Latin-1 characters)
  key COMBO            `super-q`, `super-comma`, `ctrl-super-f`, `return`, `escape`, `f11` ... (alt = Command, meta = Option (on the macOS guest tried, see ALIASES; `cmd` and `option` work too))
  scroll up|down [N]   N wheel clicks at the pointer (a two-finger scroll)                    wait SECONDS
  hold-key KEY SECS    key held down for SECONDS     ctrlclick X Y          Control+click (a right click on macOS)

Pinch, swipe and force-touch gestures cannot be sent through VNC: those stay manual.
"""
import argparse
import sys
import time

from vncdotool import api


def connect(port, password, host="127.0.0.1"):
    return api.connect(f"{host}::{port}", password=password or None, timeout=20)


# characters a US keyboard types with Shift, and the key they sit on
SHIFTED = {"~": "`", "!": "1", "@": "2", "#": "3", "$": "4", "%": "5", "^": "6", "&": "7", "*": "8", "(": "9", ")": "0",
           "_": "-", "+": "=", "{": "[", "}": "]", "|": "\\", ":": ";", '"': "'", "<": ",", ">": ".", "?": "/"}


# friendly names -> vncdotool's. On the macOS guests tried, VNC's `alt` is Command and `meta` is Option.
ALIASES = {"cmd": "alt", "command": "alt", "option": "meta", "opt": "meta", "escape": "esc", "backspace": "bsp", "delete": "del",
           "return": "enter", "comma": ",", "period": ".", "pageup": "pgup", "pagedown": "pgdn", "control": "ctrl"}


def press_char(c, ch):
    """Types one character: Shift is held for capitals and for the symbols above (`type` alone would send the unshifted key)."""
    if ch == " ":
        c.keyPress("space")
    elif ch.isupper() or ch in SHIFTED:
        c.keyDown("shift")
        c.keyPress(ch.lower() if ch.isupper() else SHIFTED[ch])
        c.keyUp("shift")
    else:
        c.keyPress(ch)


def run(c, words):
    cmd, a = words[0], words[1:]
    if cmd == "shot":
        from PIL import Image

        c.captureScreen(a[0])
        im = Image.open(a[0])
        print("shot", a[0], "x".join(str(v) for v in im.size))
        if len(a) > 1 and im.width > int(a[1]):  # a smaller copy next to it, cheap to look at
            small = im.convert("RGB")
            small.thumbnail((int(a[1]), int(a[1])))
            small.save(a[0].rsplit(".", 1)[0] + ".small.png")
    elif cmd in ("click", "dblclick"):
        c.mouseMove(int(a[0]), int(a[1]))
        c.pause(0.15)
        for _ in range(2 if cmd == "dblclick" else 1):
            c.mousePress(int(a[2]) if len(a) > 2 else 1)
            c.pause(0.08)
    elif cmd == "move":
        c.mouseMove(int(a[0]), int(a[1]))
    elif cmd == "ctrlclick":
        c.mouseMove(int(a[0]), int(a[1]))
        c.keyDown("ctrl")
        c.mousePress(1)
        c.keyUp("ctrl")
    elif cmd == "drag":
        x1, y1, x2, y2 = (int(v) for v in a[:4])
        c.mouseMove(x1, y1)
        c.pause(0.15)
        c.mouseDown(1)
        steps = 12
        for i in range(1, steps + 1):
            c.mouseMove(x1 + (x2 - x1) * i // steps, y1 + (y2 - y1) * i // steps)
            c.pause(0.03)
        c.mouseUp(1)
    elif cmd == "type":
        for ch in " ".join(a):
            press_char(c, ch)
            c.pause(0.03)
    elif cmd == "key":
        c.keyPress("-".join(ALIASES.get(k, k) for k in a[0].split("-")))
    elif cmd == "hold-key":
        c.keyDown(a[0])
        c.pause(float(a[1]))
        c.keyUp(a[0])
    elif cmd == "scroll":
        button = 4 if a[0] == "up" else 5
        for _ in range(int(a[1]) if len(a) > 1 else 3):
            c.mousePress(button)
            c.pause(0.05)
    elif cmd == "wait":
        time.sleep(float(a[0]))
    else:
        sys.exit(f"unknown command {cmd}")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--port", required=True, type=int)
    p.add_argument("--password", default="")
    p.add_argument("--host", default="127.0.0.1")
    p.add_argument("words", nargs="+")
    args = p.parse_args()
    c = connect(args.port, args.password, args.host)
    try:
        if args.words[0] == "batch":
            for line in sys.stdin:
                line = line.strip()
                if line and not line.startswith("#"):
                    run(c, line.split(" "))
        else:
            run(c, args.words)
    finally:
        api.shutdown()


if __name__ == "__main__":
    main()

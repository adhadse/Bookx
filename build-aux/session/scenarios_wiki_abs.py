"""Wiki pictures of the Audiobookshelf-compatible server and of the audiobook bars (build-aux/wiki-screenshots.sh; the
leading "_" keeps the scenes out of the normal run). Imported by scenarios.py.

The sandbox shows the address 192.168.1.20 (BOOKX_LAN_ADDRESS, src/sharing.rs) and the fake password `correct-horse`; the
logins of the apps are made by real HTTP calls to the running server with the User-Agent of the app they stand for (no
phone app was run: the pictures show Bookx, never an app). The audio is silence (build-aux/make-wiki-audiobooks.py).
"""
import json
import os
import socket
import subprocess
import sys
import time
import urllib.request

from harness import scenario
from scenarios_wiki import wshot, shelf
from scenarios_wiki_ext import lib_start, snap, dialog_box, dialog_shot, click, ui, popup_box

HERE = os.path.dirname(os.path.abspath(__file__))
PASSWORD = "correct-horse"
ADDRESS = "192.168.1.20"
PORT = 8080
APPS = ["Voice/1.4.2 (Android 14)", "Audiobookshelf/0.9.80 (iOS 17)", "KOReader audiobook plugin"]


def make_audiobooks(c):
    out = os.path.join(c.dir, "audiobooks")
    subprocess.run([sys.executable, os.path.join(HERE, "..", "make-wiki-audiobooks.py"), out], check=True, capture_output=True)
    return out


def add_script(folder):
    """Dev script that imports the generated audiobooks."""
    names = sorted(os.listdir(folder))
    return ",".join(f"audio:add={os.path.join(folder, n)},wait:300" for n in names)


def abs_start(c, extra=""):
    """The library with four audiobooks on the shelf and the server settings of the sandbox (port 8080, a fake password)."""
    with socket.socket() as s:
        if s.connect_ex(("127.0.0.1", PORT)) == 0:
            raise RuntimeError(f"port {PORT} is in use: the pictures show the default address")
    folder = make_audiobooks(c)
    lib_start(c, cfg={"share": {"port": PORT, "password": PASSWORD}}, books=True,
              script="wait:1500," + add_script(folder) + extra,
              env={"BOOKX_LAN_ADDRESS": ADDRESS, "BOOKX_AUDIO_SINK": "null:20"})
    time.sleep(2.0)
    return folder


def login(user="bookx", agent=APPS[0], password=PASSWORD):
    """A real login of an app (what Voice or the official app sends first) and one call with its token, so the list
    of apps shows when it was used."""
    req = urllib.request.Request(f"http://127.0.0.1:{PORT}/login", data=json.dumps({"username": user, "password": password}).encode(),
                                 headers={"Content-Type": "application/json", "User-Agent": agent, "x-return-tokens": "true"})
    with urllib.request.urlopen(req, timeout=10) as r:
        got = json.load(r)
    token = got.get("user", {}).get("accessToken") or got.get("user", {}).get("token")
    if token:
        use = urllib.request.Request(f"http://127.0.0.1:{PORT}/api/libraries", headers={"Authorization": f"Bearer {token}", "User-Agent": agent})
        urllib.request.urlopen(use, timeout=10).read()
    return got


def open_prefs(c):
    before = snap(c)
    c.sb.key(",", ("Control",))
    time.sleep(1.5)
    box = dialog_box(before, snap(c))
    click(c, "list item", "Sync", pause=1.5)
    return box


def scroll_to_group(c, box, title="Audiobookshelf-compatible server"):
    """Scrolls the Sync page until the group's title is inside the dialog; returns its node."""
    x0, y0, x1, y1 = box
    for _ in range(20):
        n = [n for n in c.find(None, rx=f"^{title}$") if n.showing and n.box[2] > 0]
        if n and y0 + 60 <= c.screen_box(n[-1])[1] <= y1 - 200:
            return n[-1]
        c.sb.scroll(4, (x0 + x1) // 2 + 60, (y0 + y1) // 2)
        time.sleep(0.3)
    return None


def group_box(c, box, first="Audiobookshelf-compatible server", last=None):
    """The screen rectangle of the Audiobookshelf group: from its title down to the last row that matches `last`."""
    head = [n for n in c.find(None, rx=f"^{first}$") if n.showing and n.box[2] > 0]
    if not head:
        return None
    x0, y0 = c.screen_box(head[0])[:2]
    tail = [n for n in c.find(None, rx=last or "^(The apps connect|Accounts and apps)$") if n.showing and n.box[2] > 0]
    y1 = max(c.screen_box(n)[3] for n in tail) if tail else box[3] - 20
    return (box[0] + 250, y0 - 12, box[2] - 6, y1 + 12)


@scenario
def _wiki_abs_prefs(c):
    """Preferences → Sync → Audiobookshelf-compatible server: switched on, the QR code, accounts and apps, an older-app token."""
    abs_start(c)
    box = open_prefs(c)
    c.note(f"prefs box {box}")
    scroll_to_group(c, box)
    sw = c.wait_node("switch", rx="Audiobookshelf-compatible server", timeout=5)
    if sw:
        c.click_node(sw)
        time.sleep(3.0)
    scroll_to_group(c, box)
    for agent in APPS:
        try:
            login(agent=agent)
        except Exception as e:  # noqa: BLE001
            c.note(f"login failed: {e}")
    try:
        login(password="wrong-password")  # a refused login, so Last app login has something to say
    except Exception:  # noqa: BLE001  (401 is the point)
        pass
    time.sleep(2.0)
    scroll_to_group(c, box)
    for _ in range(4):  # the title to the top of the dialog: the group is tall
        h = [n for n in c.find(None, rx="^Audiobookshelf-compatible server$") if n.showing and n.box[2] > 0]
        if h and c.screen_box(h[-1])[1] > box[1] + 150:
            c.sb.scroll(1, (box[0] + box[2]) // 2 + 60, (box[1] + box[3]) // 2)
            time.sleep(0.4)
    chk = c.wait_node(None, rx="^Check now$", timeout=3)
    if chk:
        c.click_node(chk)
        time.sleep(3.5)
    ui(c, labels=True)
    wshot(c, "abs-prefs-on", crop=group_box(c, box), pad=0)
    # the switch for audiobooks linked to e-books (wiki/docs/audiobookshelf.md, "Audiobooks linked to e-books"); the page
    # shows a diagram until this picture is taken, then list `abs-linked-switch` in build-aux/wiki-pictures.txt
    linked = [n for n in c.find(None, rx="^Audiobooks linked to e-books$") if n.showing and n.box[2] > 0]
    if linked:
        b = c.screen_box(linked[0])
        wshot(c, "abs-linked-switch", crop=(box[0] + 250, b[1] - 24, box[2] - 6, b[3] + 40), pad=0)
    rows = [n for n in c.find(None, rx="^(Connection check|Last app login)$") if n.showing and n.box[2] > 0]
    if rows:
        top = min(c.screen_box(n)[1] for n in rows)
        bottom = max(c.screen_box(n)[3] for n in rows)
        wshot(c, "abs-connection-check", crop=(box[0] + 250, top - 40, box[2] - 6, bottom + 50), pad=0)
    show = [n for n in c.find(None, rx="^(Show|Show the library password)$") if n.showing and n.box[2] > 0]
    if show:
        dialog_shot(c, "abs-password", lambda: c.click_node(show[0]), wait=1.5)
        c.sb.key("Escape")
        time.sleep(1.0)
    qr = [n for n in c.find("button", "QR code") if n.showing and n.box[2] > 0]
    if qr:
        n = max(qr, key=lambda n: n.box[1])
        dialog_shot(c, "abs-qr", lambda: c.click_node(n), wait=2.0)
        c.sb.key("Escape")
        time.sleep(1.0)
    c.sb.scroll(3, (box[0] + box[2]) // 2 + 60, (box[1] + box[3]) // 2)
    time.sleep(0.6)
    manage = [n for n in c.find(None, rx="^Accounts and apps$") if n.showing and n.box[2] > 0]
    manage = manage[-1] if manage else None
    if manage:
        before_manage = snap(c)
        dbox_m = dialog_shot(c, "abs-accounts", lambda: c.click_node(manage), wait=2.0) and None
        dbox_m = dialog_box(before_manage, snap(c))
        mid = ((dbox_m[0] + dbox_m[2]) // 2, (dbox_m[1] + dbox_m[3]) // 2) if dbox_m else (640, 420)
        c.sb.scroll(6, *mid)
        time.sleep(0.8)
        if dbox_m:
            wshot(c, "abs-apps", crop=dbox_m, pad=-6)
        c.sb.scroll(-6, *mid)
        time.sleep(0.6)
        ui(c, labels=True)
        legacy = c.find("switch", rx="^bookx$") or c.find("switch", rx="Allow older apps")
        if legacy:
            c.click_node(legacy[-1])
            time.sleep(1.5)
        make = c.wait_node("button", rx="^Make token$", timeout=4)
        if make:
            c.click_node(make)
            time.sleep(2.0)
            heading = c.find(None, rx="^Token for an older app$")
            parts = [n for n in heading + c.find("button", "Copy") + c.find("button", "Close") + c.find(None, rx="^bxl_") if n.showing]
            wshot(c, "abs-token", crop=parts, pad=34, minsize=(520, 300))
            click(c, "button", "Close", pause=1.0)
            wshot(c, "abs-accounts-older", crop=dialog_box(before_manage, snap(c)), pad=-6)
        c.sb.key("Escape")
        time.sleep(1.0)
    c.check("prefs shots", sw)


@scenario
def _wiki_abs_advanced(c):
    """The Advanced rows of the Sync page that matter for the apps: HTTPS and the library server accounts."""
    abs_start(c)
    box = open_prefs(c)
    scroll_to_group(c, box)
    sw = c.wait_node("switch", rx="Audiobookshelf-compatible server", timeout=5)
    if sw:
        c.click_node(sw)
        time.sleep(3.0)
    adv = None
    x0, y0, x1, y1 = box
    for _ in range(25):
        found = [n for n in c.find(None, rx="^Advanced$") if n.showing and n.box[2] > 0]
        if found and y0 + 60 <= c.screen_box(found[-1])[1] <= y1 - 80:
            adv = found[-1]
            break
        c.sb.scroll(4, (x0 + x1) // 2 + 60, (y0 + y1) // 2)
        time.sleep(0.3)
    if adv:
        c.click_node(adv)
        time.sleep(1.2)
        mid = ((x0 + x1) // 2 + 60, (y0 + y1) // 2)
        for _ in range(40):  # down to the HTTPS rows, then back until the first of them is high up in the dialog
            c.sb.scroll(3, *mid)
            time.sleep(0.25)
            first = [n for n in c.find(None, rx="^Use HTTPS$") if n.showing and n.box[2] > 0]
            if first and c.screen_box(first[0])[1] < y1 - 330:
                break
        first = [n for n in c.find(None, rx="^Allow other devices on the network$") if n.showing and n.box[2] > 0]
        for _ in range(8):
            if first and c.screen_box(first[0])[1] > y0 + 90:
                break
            c.sb.scroll(-2, *mid)
            time.sleep(0.3)
            first = [n for n in c.find(None, rx="^Allow other devices on the network$") if n.showing and n.box[2] > 0]
        ui(c, labels=True)
        top = c.screen_box(first[0])[1] if first else y0 + 90
        last = [n for n in c.find(None, rx="^Make a new self-signed certificate$") if n.showing and n.box[2] > 0]
        bottom = c.screen_box(last[0])[3] if last else y1 - 20
        wshot(c, "abs-advanced-https", crop=(x0 + 230, top - 26, x1 - 8, min(bottom + 34, y1 - 4)), pad=0)
        for _ in range(40):
            c.sb.scroll(3, *mid)
            time.sleep(0.25)
            m = [n for n in c.find("label", rx="^Manage$") if n.showing and n.box[2] > 0]
            if m and c.screen_box(m[0])[1] > y0 + 100 and c.screen_box(m[0])[3] < y1 - 10:
                break
        manage = [n for n in c.find("label", rx="^Manage$") if n.showing and n.box[2] > 0]
        if manage:
            before = snap(c)
            c.click_node(manage[0])
            time.sleep(1.8)
            add = c.wait_node("button", "Add Account", timeout=5)
            if add:
                c.click_node(add)
                time.sleep(1.5)
                for title, text in (("Name", "kids"), ("Password", PASSWORD), ("Repeat the password", PASSWORD)):
                    field = c.wait_node(None, rx=f"^{title}$", timeout=4)
                    if field:
                        c.click_node(field)
                        c.sb.key("a", ("Control",))
                        c.sb.type(text)
                        time.sleep(0.3)
                tag = c.wait_node("switch", rx="^adventure", timeout=3) or c.wait_node(None, rx="^adventure$", timeout=3)
                if tag:
                    c.click_node(tag)
                time.sleep(0.8)
                wshot(c, "abs-account-form", crop=dialog_box(before, snap(c)), pad=-6)
                click(c, "button", rx="^Add$", pause=1.5)
                wshot(c, "abs-library-accounts", crop=dialog_box(before, snap(c)), pad=-6)
    c.check("advanced open", adv)


# ---- the audiobook bar (UX-12) and the rest of the audiobook page ------------------------------------------------

def play_audiobook(c, title="Treasure Island", size="1280x800", seconds=4.0):
    """The library with generated audiobooks; opens one with a double click, plays it for a few seconds (real speed on
    the null sink) and goes to chapter 2 so the bar shows a place that is not the start."""
    folder = make_audiobooks(c)
    lib_start(c, books=True, size=size, script="wait:1500," + add_script(folder), env={"BOOKX_AUDIO_SINK": "null:1"})
    card = c.wait_node("table cell", rx=title)
    if not card:
        c.note("the audiobook card is not there")
        c.shot("no-card")
        return False
    time.sleep(0.5)
    card = c.wait_node("table cell", rx=title)
    c.sb.double_click(*card.center())
    if not c.wait_node("button", rx="^Play$", timeout=10):
        c.note("the player did not open")
        c.shot("no-player")
        return False
    time.sleep(0.8)
    c.sb.key("Page_Down")
    time.sleep(0.8)
    c.sb.key("space")
    time.sleep(seconds)
    return True


def to_bar(c):
    """Escape: the player minimises into the bar; returns the bar's Close button."""
    c.sb.key("Escape")
    time.sleep(1.5)
    return c.wait_node("button", "Close Mini Player", timeout=6)


@scenario
def _wiki_audiobook_bar(c):
    """The mini player bar in the library, in the editor and with the shell's media controls."""
    ok = play_audiobook(c)
    close = to_bar(c) if ok else None
    if close:
        wshot(c, "audiobook-mini-bar")
        bx = c.screen_box(close)
        wshot(c, "audiobook-mini-bar-detail", crop=(256, bx[1] - 30, 1280, bx[3] + 26), pad=0)
        from scenarios_editor_tools import open_editor
        if open_editor(c):
            time.sleep(1.5)
            wshot(c, "audiobook-mini-editor")
        c.check("bar shots", True)
    else:
        c.check("the bar shows", False)


@scenario
def _wiki_audiobook_bar_narrow(c):
    """The bar on a narrow window: it keeps play/pause and Close."""
    ok = play_audiobook(c, size="560x800")
    close = to_bar(c) if ok else None
    if close:
        wshot(c, "audiobook-mini-narrow")
    c.check("narrow bar", close)


def palette(c, query, wait=1.8):
    """Runs a library command through the command palette (Ctrl+K)."""
    c.sb.key("k", ("Control",))
    time.sleep(0.8)
    c.sb.type(query)
    time.sleep(0.8)
    c.sb.key("Return")
    time.sleep(wait)


@scenario
def _wiki_audiobook_misc(c):
    """Audiobooks in the library: the sidebar entry, the saved place, the listening statistics and the link window."""
    ok = play_audiobook(c, seconds=5.0)
    close = to_bar(c) if ok else None
    if not close:
        c.check("the bar shows", False)
        return
    c.sb.key("Escape")
    time.sleep(0.8)
    c.sb.key("Escape")  # clears the selection the double click made
    time.sleep(0.8)
    entry = c.wait_node("list item", rx="^Audiobooks", timeout=4)
    if entry:
        c.click_node(entry)
        time.sleep(1.5)
        wshot(c, "audiobook-library")
    card = c.wait_node("table cell", rx="Treasure Island")
    if card:
        c.sb.click(*card.center())
        time.sleep(1.5)
        wshot(c, "audiobook-resume", crop=(906, 80, 1274, 520), pad=0)
    stop = c.wait_node("button", "Close Mini Player", timeout=4)
    if stop:  # closing the player ends the session, so the time listened is counted
        c.click_node(stop)
        time.sleep(1.5)
    before = snap(c)
    palette(c, "Reading Statistics", wait=2.0)
    box = dialog_box(before, snap(c))
    if box:
        for _ in range(12):
            lis = [n for n in c.find(None, rx="^Listening") if n.showing and n.box[2] > 0]
            if lis and box[1] + 60 <= c.screen_box(lis[0])[1] <= box[3] - 260:
                break
            c.sb.scroll(3, (box[0] + box[2]) // 2, (box[1] + box[3]) // 2)
            time.sleep(0.3)
        ui(c, labels=True)
        wshot(c, "audiobook-stats", crop=box, pad=-6)
        c.sb.key("Escape")
        time.sleep(1.0)
    c.check("library shots", True)


# ---- the Devices window: other drives and the folder on the device ------------------------------------------------

@scenario
def _wiki_devices_more(c):
    """Devices → Settings: the Other drives group (a USB stick Bookx does not know), the Use as an e-reader dialog and the
    Folder on the device rows."""
    from scenarios_a11y import open_devices, show_devices_page
    from scenarios_devices import fake_kobo
    from scenarios_wiki import no_rings, settings
    fake_kobo(c)
    stick = os.path.join(c.dir, "mounts", "USB Stick")
    os.makedirs(os.path.join(stick, "Documents"), exist_ok=True)
    with open(os.path.join(stick, "notes.txt"), "w") as f:
        f.write("not an e-reader\n")
    no_rings()
    c.start(books=("tiny", "alice"), settings=settings(), size="1280x900")
    win = open_devices(c)
    c.check("the Devices window opens", win)
    show_devices_page(c, "Settings")
    time.sleep(1.0)
    before = snap(c)
    box = None
    for _ in range(10):
        n = [n for n in c.find(None, rx="^Other drives$") if n.showing and n.box[2] > 0]
        if n and 150 < c.screen_box(n[0])[1] < 560:
            break
        c.sb.scroll(3, 640, 450)
        time.sleep(0.5)
    ui(c, labels=True)
    n = [n for n in c.find(None, rx="^Other drives$") if n.showing and n.box[2] > 0]
    if n:
        head = c.screen_box(n[0])
        rows = [m for m in c.find(None, rx="USB Stick|Not a known e-reader") if m.showing and m.box[2] > 0]
        bottom = max([c.screen_box(m)[3] for m in rows] or [head[3] + 120])
        wshot(c, "device-other-drives", crop=(head[0] - 30, head[1] - 20, head[0] + 560, min(bottom + 30, 880)), pad=0)
    use = c.wait_node("button", rx="^Use as an e-reader$", timeout=4) or c.wait_node("label", rx="^Use as an e-reader$", timeout=2)
    if use:
        before = snap(c)
        c.click_node(use)
        time.sleep(1.8)
        dbox = dialog_box(before, snap(c))
        if dbox:
            wshot(c, "device-use-as-ereader", crop=dbox, pad=-6)
        c.sb.key("Escape")
        time.sleep(1.0)
    row = None
    for _ in range(10):
        found = [m for m in c.find("label", rx="^Kobo \\(empty") if m.showing and m.box[2] > 0]
        if found and 250 < found[0].center()[1] < 650:
            row = found[0]
            break
        c.sb.scroll(-3 if found and found[0].center()[1] < 250 else 3, 640, 450)
        time.sleep(0.5)
    if row:
        c.sb.click(*row.center())
        time.sleep(0.5)
        c.sb.type("koreader/books")
        time.sleep(1.0)
        c.sb.key("Return")
        time.sleep(0.8)
        c.sb.scroll(-1, 640, 450)
        time.sleep(0.6)
        wshot(c, "device-folder-on-device", crop=(300, 130, 980, 760), pad=0)
    c.check("devices shots", use or row)


@scenario
def _wiki_lib_health_attention(c):
    """Library Health → Health: the Attention group at the top lists what the badge counts (audiobooks that have no
    language and no identifiers are weak metadata; a second copy of a book is a group of duplicates)."""
    import shutil
    folder = make_audiobooks(c)
    copy = os.path.join(c.dir, "alice-copy.epub")
    shutil.copy(c.books["alice"], copy)
    with open(copy, "ab") as f:  # another file of the same book: same title and author, different bytes
        f.write(b"\0")

    lib_start(c, books=True, script="wait:1500," + add_script(folder) + f",library:import={copy},wait:1500",
              env={"BOOKX_AUDIO_SINK": "null:20"})
    time.sleep(2.0)
    before = snap(c)
    click(c, "list item", "Library Health", pause=1.5)
    hbox = dialog_box(before, snap(c))
    c.note(f"health box {hbox}")
    if hbox:
        ui(c, labels=True)
        wshot(c, "library-health-attention-group", crop=(hbox[0] + 232, hbox[1] + 50, hbox[2] - 6, hbox[1] + 290), pad=0)
    c.check("attention shot", hbox)


@scenario
def _wiki_abs_privacy(c):
    """Preferences → Privacy → What Bookx can connect to: the row of the Audiobookshelf-compatible server."""
    abs_start(c)
    before = snap(c)
    c.sb.key(",", ("Control",))
    time.sleep(1.5)
    box = dialog_box(before, snap(c))
    click(c, "list item", "Privacy", pause=1.5)
    row = None
    for _ in range(25):
        found = [n for n in c.find(None, rx="^Audiobookshelf-compatible server \\(apps") if n.showing and n.box[2] > 0]
        if found and box[1] + 70 <= c.screen_box(found[0])[1] <= box[3] - 120:
            row = found[0]
            break
        c.sb.scroll(3, (box[0] + box[2]) // 2 + 60, (box[1] + box[3]) // 2)
        time.sleep(0.3)
    ui(c, labels=True)
    if row:
        b = c.screen_box(row)
        wshot(c, "abs-privacy-row", crop=(box[0] + 240, b[1] - 130, box[2] - 8, b[3] + 90), pad=0)
    c.check("privacy row", row)

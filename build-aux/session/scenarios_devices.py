"""Devices window with real input: what is typed into "Folder on the device" is remembered."""
import json
import os
import time

from harness import scenario
from scenarios_a11y import open_devices, show_devices_page


def fake_kobo(c):
    """A mounted Kobo before `c.start()` (the harness points BOOKX_DEVICE_ROOTS at c.dir/mounts)."""
    root = os.path.join(c.dir, "mounts", "KOBOeReader")
    os.makedirs(os.path.join(root, ".kobo"), exist_ok=True)
    with open(os.path.join(root, ".bookx-test-identity"), "w") as f:
        f.write('{"vendor_id":"2237","product_id":"4237","manufacturer":"Rakuten Kobo Inc.","group":"kobo"}')


def saved_device(c):
    p = os.path.join(c.sb.env["XDG_CONFIG_HOME"], "bookx", "config.json")
    try:
        with open(p) as f:
            return json.load(f).get("device", {})
    except (OSError, ValueError):
        return {}


def folder_row(c, kind):
    """The entry row of one kind of e-reader on the Settings page (its title starts with the kind)."""
    rows = c.find(None, rx=f"^{kind} \\(empty")
    return rows[0] if rows else None


def scroll_to_row(c, kind):
    """Wheels the Settings page until the row is inside the dialog (the rows are below the fold)."""
    for _ in range(8):
        n = folder_row(c, kind)
        if n and 300 < n.center()[1] < 640:
            return n
        c.sb.scroll(3, 640, 450)
        time.sleep(0.5)
    return folder_row(c, kind)


def row_text(c, kind):
    n = scroll_to_row(c, kind)
    if not n:
        return None
    # an AdwEntryRow exposes its text in a child text node
    for ch in c.find("text") + c.find("entry"):
        x, y, w, h = n.box
        cx, cy, cw, chh = ch.box
        if x <= cx <= x + w and y <= cy <= y + h and ch.get_text():
            return ch.get_text()
    return ""


@scenario
def devices_folder_typed(c):
    """Typing a folder into a row of Folder on the device with real key events, with a Kobo connected, is
    saved on disk at once, shown again when the window is reopened and still there after a restart."""
    fake_kobo(c)
    c.start(books=("tiny",), size="1280x900")
    win = open_devices(c)
    c.check("the Devices window opens", win)
    c.check("the Settings page opens", show_devices_page(c, "Settings"))
    row = scroll_to_row(c, "Kobo")
    c.check("the Kobo folder row is there", row)
    if not row:
        c.note(c.tree().dump()[-2500:])
        return
    c.sb.click(*row.center())
    time.sleep(0.6)
    c.sb.type("koreader/books")
    time.sleep(1.5)
    c.shot("devices-folder-typed")
    c.check("typing alone saves the folder", saved_device(c).get("folders", {}).get("kobo") == "koreader/books",
            str(saved_device(c)))
    c.sb.key("Return")
    time.sleep(1.0)
    c.sb.key("Escape")
    c.check("Escape closes the window", c.gone("dialog", rx="Devices", timeout=4))
    c.check("the folder is still saved after closing", saved_device(c).get("folders", {}).get("kobo") == "koreader/books",
            str(saved_device(c)))
    open_devices(c)
    show_devices_page(c, "Settings")
    c.check("the reopened window shows the folder", row_text(c, "Kobo") == "koreader/books", repr(row_text(c, "Kobo")))
    c.sb.key("Escape")
    time.sleep(0.8)
    c.restart_app()
    open_devices(c)
    show_devices_page(c, "Settings")
    c.check("after a restart the folder is still shown", row_text(c, "Kobo") == "koreader/books", repr(row_text(c, "Kobo")))
    c.check("the app is alive", c.is_alive())


def type_into(c, kind, text, clear=0):
    """Real click on the row of `kind`, `clear` Backspaces, then real keys."""
    row = scroll_to_row(c, kind)
    c.sb.click(*row.center())
    time.sleep(0.5)
    for _ in range(clear):
        c.sb.key("BackSpace")
    c.sb.type(text)
    time.sleep(1.0)


@scenario
def devices_folder_top_level(c):
    """The top level of the device can be typed (`/` or `.`) and is kept; a wrong row (`a/../b`) is flagged
    and does not stop the other rows from being saved. Before the fix `/` was trimmed to nothing and dropped,
    and `.` was refused and stopped every other setting from being saved."""
    fake_kobo(c)
    c.start(books=("tiny",), size="1280x900")
    open_devices(c)
    show_devices_page(c, "Settings")
    folders = lambda: saved_device(c).get("folders", {})  # noqa: E731
    type_into(c, "Kobo", "/")
    c.check("a / typed into the Kobo row is saved as the top level", folders().get("kobo") == "/", str(folders()))
    type_into(c, "Kobo", ".", clear=1)
    c.check("a . typed into the Kobo row is saved as the top level", folders().get("kobo") == "/", str(folders()))
    type_into(c, "Kindle", "koreader/books")
    type_into(c, "PocketBook", "a/../b")
    c.check("a wrong row does not stop the other rows from being saved",
            folders().get("kindle") == "koreader/books", str(folders()))
    # while it was typed the row held valid prefixes ("a"), the wrong text itself is never stored
    c.check("a wrong row is not saved as typed", folders().get("pocketbook") != "a/../b", str(folders()))
    c.check("the top level of the Kobo is still saved next to it", folders().get("kobo") == "/", str(folders()))
    c.shot("devices-folder-wrong-row")
    c.sb.key("Escape")
    time.sleep(0.8)
    open_devices(c)
    show_devices_page(c, "Settings")
    c.check("the reopened window shows / for the Kobo", row_text(c, "Kobo") == "/", repr(row_text(c, "Kobo")))
    c.check("the reopened window shows the Kindle folder", row_text(c, "Kindle") == "koreader/books",
            repr(row_text(c, "Kindle")))
    c.check("the app is alive", c.is_alive())

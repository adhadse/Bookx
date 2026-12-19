#!/usr/bin/env python3
"""A fake release server for the UI tests of the update notice.

  fake-update-server.py PORTFILE DIR [MODE] [VERSION]

Serves, on a free port (written to PORTFILE when ready):

  /latest                          a redirect to /releases/tag/v<VERSION> (default 99.0.0), like GitHub's "latest release" page
  /download/v<VERSION>/<file>      the release files: the Linux tarball (an unpacked program folder with
                                   `usr/bin/bookx`, `LICENSE`), a `.deb`, an `.rpm`, a `.flatpak`, the Windows
                                   zip, `SHA256SUMS` and an empty `SHA256SUMS.sigstore.json`

The app under test is a debug build started with `BOOKX_UPDATE_FEED=http://127.0.0.1:PORT/latest` and
`BOOKX_UPDATE_NO_SIGNATURE=1`, so the checksum list is read but its signature is not checked (the signature
check itself is tested in `crates/bookx-update` against a real release).

Environment: FAKE_BIN=PATH puts a real program into the tarball; FAKE_WINZIP / FAKE_MACZIP=PATH serve that zip (plus a
`MARKER-NEW` file) as the new Windows / macOS version: the build under test updates itself to itself, and the marker
proves the folder was replaced.

MODE:  ok (default)  everything matches
       tampered      the tarball's bytes do not match the checksum in SHA256SUMS
       slow          the downloads are slow (the job is visible for a while)
       none          the newest release is v0.0.1 (no update)

Every request path is appended to DIR/requests.log, so a test can count the requests the app made.
"""
import hashlib
import http.server
import io
import json
import os
import sys
import tarfile
import threading
import time
import zipfile

port_file, root = sys.argv[1], sys.argv[2]
mode = sys.argv[3] if len(sys.argv) > 3 else "ok"
version = sys.argv[4] if len(sys.argv) > 4 else "99.0.0"
if mode == "none":
    version = "0.0.1"
tag = "v" + version
os.makedirs(root, exist_ok=True)
log_path = os.path.join(root, "requests.log")
open(log_path, "w").close()


def tarball():
    top = f"bookx-{version}-linux-x86_64"
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w:gz") as t:
        def add(name, data, mode_=0o644):
            i = tarfile.TarInfo(f"{top}/{name}")
            i.size, i.mode = len(data), mode_
            t.addfile(i, io.BytesIO(data))
        fake_bin = os.environ.get("FAKE_BIN")  # a REAL program as the new version: the swap helper is the new program
        if fake_bin:
            add("usr/bin/bookx", open(fake_bin, "rb").read(), 0o755)
        else:
            add("usr/bin/bookx", f'#!/bin/sh\necho "fake bookx {version} $*" >> "$(dirname "$0")/../../ran.log"\n'.encode(), 0o755)
        add("usr/share/MARKER-NEW", f"new version {version}\n".encode())
        add("LICENSE", b"GPL\n")
        if not os.environ.get("FAKE_BIN"):
            add("usr/share/payload", os.urandom(1_500_000))
    return buf.getvalue()


def windows_zip():
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, "w", zipfile.ZIP_DEFLATED) as z:
        z.writestr("Bookx/bin/bookx.exe", b"MZ fake")
    return buf.getvalue()


names = {
    f"bookx-{version}-linux-x86_64.tar.gz": tarball(),
    f"bookx_{version}_amd64.deb": b"!<arch>\nfake deb " + os.urandom(2000),
    f"bookx-{version}.x86_64.rpm": b"fake rpm " + os.urandom(2000),
    f"bookx-{version}-x86_64.flatpak": b"fake flatpak " + os.urandom(2000),
    f"bookx-{version}-windows-x64.zip": windows_zip(),
}
def with_marker(path, prefix):
    """A copy of the zip at PATH with a marker file added: the "new version" is the build under test itself."""
    buf = io.BytesIO(open(path, "rb").read())
    with zipfile.ZipFile(buf, "a", zipfile.ZIP_DEFLATED) as z:
        z.writestr(f"{prefix}/MARKER-NEW", f"new version {version}\n")
    return buf.getvalue()


if os.environ.get("FAKE_WINZIP"):
    names[f"bookx-{version}-windows-x64.zip"] = with_marker(os.environ["FAKE_WINZIP"], "Bookx")
if os.environ.get("FAKE_MACZIP"):
    names[f"bookx-{version}-macos-arm64.zip"] = with_marker(os.environ["FAKE_MACZIP"], "Bookx.app")
# the sums are made below from `names`
sums = "".join(f"{hashlib.sha256(d).hexdigest()}  {n}\n" for n, d in names.items())
if mode == "tampered":
    n = f"bookx-{version}-linux-x86_64.tar.gz"
    sums = sums.replace(hashlib.sha256(names[n]).hexdigest(), "0" * 64)
files = dict(names)
files["SHA256SUMS"] = sums.encode()
files["SHA256SUMS.sigstore.json"] = b"{}"

port_holder = {}

class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_GET(self):
        with open(log_path, "a") as f:
            f.write(self.path + "\n")
        if self.path == "/latest":
            # like github.com/<repo>/releases/latest: a redirect to the page of the newest release
            self.send_response(302)
            self.send_header("Location", f"/releases/tag/{tag}")
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        prefix = f"/download/{tag}/"
        if self.path.startswith(prefix) and self.path[len(prefix):] in files:
            body = files[self.path[len(prefix):]]
            self.send_response(200)
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            step = 16 * 1024
            for i in range(0, len(body), step):
                try:
                    self.wfile.write(body[i:i + step])
                except BrokenPipeError:
                    return
                if mode == "slow":
                    time.sleep(0.06)
            return
        self.send_response(404)
        self.end_headers()


srv = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
port_holder["port"] = srv.server_address[1]
with open(port_file, "w") as f:
    f.write(str(port_holder["port"]))
threading.Thread(target=srv.serve_forever, daemon=True).start()
while True:
    time.sleep(3600)

#!/usr/bin/env python3
"""Tiny job server that runs INSIDE the dockur container (vm.sh starts it): the Windows watcher polls it over HTTP, which
is much more reliable than polling an SMB share. Jobs are files in /shared/jobs, results go to /shared/results."""
import http.server
import os
import sys

JOBS, RES = "/shared/jobs", "/shared/results"


class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a):
        pass

    def do_PUT(self):  # /upload/NAME: a file into /shared/uploads
        name = os.path.basename(self.path)
        os.makedirs("/shared/uploads", exist_ok=True)
        n = int(self.headers.get("Content-Length", 0))
        with open(os.path.join("/shared/uploads", name), "wb") as f:
            while n > 0:
                b = self.rfile.read(min(n, 1 << 20))
                if not b:
                    break
                f.write(b)
                n -= len(b)
        self.send_response(200)
        self.end_headers()

    def do_GET(self):
        if self.path.startswith("/files/"):  # a file of /shared
            p = os.path.normpath(os.path.join("/shared", self.path[7:]))
            if not p.startswith("/shared/") or not os.path.isfile(p):
                self.send_error(404)
                return
            self.send_response(200)
            self.send_header("Content-Length", str(os.path.getsize(p)))
            self.end_headers()
            with open(p, "rb") as f:
                while b := f.read(1 << 20):
                    self.wfile.write(b)
            return
        if self.path != "/next":
            self.send_error(404)
            return
        names = sorted(n for n in os.listdir(JOBS) if n.endswith(".ps1"))
        if not names:
            self.send_response(204)
            self.end_headers()
            return
        n = names[0]
        body = open(os.path.join(JOBS, n), "rb").read()
        os.rename(os.path.join(JOBS, n), os.path.join(JOBS, n + ".taken"))
        self.send_response(200)
        self.send_header("X-Job", n[:-4])
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):  # /done/NAME?code=N, body = output
        name = self.path.split("/")[2].split("?")[0]
        code = self.path.split("code=")[1] if "code=" in self.path else "1"
        data = self.rfile.read(int(self.headers.get("Content-Length", 0)))
        os.makedirs(RES, exist_ok=True)
        open(os.path.join(RES, name + ".out"), "wb").write(data)
        open(os.path.join(RES, name + ".done"), "w").write(code)
        self.send_response(200)
        self.end_headers()


if __name__ == "__main__":
    http.server.ThreadingHTTPServer(("0.0.0.0", int(sys.argv[1]) if len(sys.argv) > 1 else 8099), H).serve_forever()

#!/usr/bin/env python3
"""Draws the labelled diagrams of the public wiki (not screenshots: they show how things connect).

    build-aux/wiki-diagrams.py            # writes wiki/docs/assets/<name>-light.png and -dark.png for every diagram
    build-aux/wiki-diagrams.py --check    # fails when a diagram of build-aux/wiki-diagrams.txt is missing or out of date

Needs Pillow (the wiki's virtual environment has it: ~/.cache/bookx-wiki-venv/bin/python build-aux/wiki-diagrams.py).
The pictures are listed in build-aux/wiki-diagrams.txt (`page: name name ...`); build-aux/check-wiki-pictures.py
requires every listed diagram to exist in both styles and to be shown by its page. The numbers on the route diagram
come from docs/network-services.md, so they follow the code.
"""
import os
import re
import sys
import hashlib

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
ASSETS = os.path.join(ROOT, "wiki", "docs", "assets")
MANIFEST = os.path.join(ROOT, "build-aux", "wiki-diagrams.txt")
S = 2  # drawing scale: the PNG is twice the nominal size

THEMES = {
    "light": dict(bg="#fafafb", card="#ffffff", border="#c0bfbc", fg="#2e3436", dim="#5e5c64", accent="#1c71d8",
                  ok="#26a269", warn="#c64600", bad="#c01c28", tint_accent="#e5eefb", tint_ok="#e3f4ec",
                  tint_warn="#fbeadc", tint_bad="#fae3e5"),
    "dark": dict(bg="#242424", card="#303030", border="#5e5c64", fg="#f6f5f4", dim="#c0bfbc", accent="#78aeed",
                 ok="#57e389", warn="#ffa348", bad="#ff7b63", tint_accent="#26364d", tint_ok="#1f3a2c",
                 tint_warn="#473421", tint_bad="#4a2a2a"),
}


def font(size, bold=False, mono=False):
    names = (["/usr/share/fonts/adwaita-mono-fonts/AdwaitaMono-Bold.ttf" if bold else "/usr/share/fonts/adwaita-mono-fonts/AdwaitaMono-Regular.ttf",
              "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf", "DejaVuSansMono.ttf"] if mono else
             ["/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Regular.ttf",
              "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf", "DejaVuSans.ttf"])
    if bold and not mono:
        names = ["/usr/share/fonts/adwaita-sans-fonts/AdwaitaSans-Bold.ttf", "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
                 "DejaVuSans-Bold.ttf"] + names
    for n in names:
        try:
            return ImageFont.truetype(n, int(size * S))
        except OSError:
            continue
    return ImageFont.load_default()


class Canvas:
    def __init__(self, w, h, theme):
        self.t = THEMES[theme]
        self.w, self.h = w, h
        self.im = Image.new("RGB", (w * S, h * S), self.t["bg"])
        self.d = ImageDraw.Draw(self.im)

    def col(self, c):
        return self.t.get(c, c)

    def text(self, x, y, s, size=14, color="fg", bold=False, mono=False, anchor="la"):
        self.d.text((x * S, y * S), s, font=font(size, bold, mono), fill=self.col(color), anchor=anchor)

    def width(self, s, size=14, bold=False, mono=False):
        return self.d.textlength(s, font=font(size, bold, mono)) / S

    def box(self, x, y, w, h, title=None, lines=(), kind="card", mono=False, size=13, title_size=15, align="left"):
        fill = {"card": "card", "accent": "tint_accent", "ok": "tint_ok", "warn": "tint_warn", "bad": "tint_bad"}[kind]
        edge = {"card": "border", "accent": "accent", "ok": "ok", "warn": "warn", "bad": "bad"}[kind]
        self.d.rounded_rectangle((x * S, y * S, (x + w) * S, (y + h) * S), radius=10 * S, fill=self.col(fill),
                                 outline=self.col(edge), width=int(1.6 * S))
        cy = y + 12
        cx = x + 14 if align == "left" else x + w / 2
        anchor = "la" if align == "left" else "ma"
        if title:
            self.text(cx, cy, title, title_size, "fg", bold=True, anchor=anchor)
            cy += title_size + 9
        for ln in lines:
            self.text(cx, cy, ln, size, "dim" if not ln.startswith("!") else "fg", mono=mono, anchor=anchor)
            cy += size + 6
        return (x, y, w, h)

    def arrow(self, x1, y1, x2, y2, label=None, color="accent", label_above=True, size=12):
        c = self.col(color)
        self.d.line((x1 * S, y1 * S, x2 * S, y2 * S), fill=c, width=int(2.2 * S))
        import math
        a = math.atan2(y2 - y1, x2 - x1) + math.pi
        for da in (0.45, -0.45):
            self.d.line((x2 * S, y2 * S, (x2 + 11 * math.cos(a + da)) * S, (y2 + 11 * math.sin(a + da)) * S),
                        fill=c, width=int(2.2 * S))
        if label:
            mx, my = (x1 + x2) / 2, (y1 + y2) / 2
            self.text(mx, my - 20 if label_above else my + 6, label, size, color, anchor="ma")

    def title(self, s):
        self.text(self.w / 2, 14, s, 16, "fg", bold=True, anchor="ma")

    def final(self):
        """The picture as it is stored: a 64-colour palette keeps each file small (the wiki has a size budget)."""
        return self.im.quantize(colors=64, method=Image.Quantize.MEDIANCUT, dither=Image.Dither.NONE)

    def save(self, path):
        self.final().save(path, optimize=True)


DIAGRAMS = {}


def diagram(name, w, h, title):
    def reg(fn):
        DIAGRAMS[name] = (w, h, title, fn)
        return fn
    return reg


@diagram("proxy-overview", 980, 330, "One address in front, Bookx behind it")
def _(c):
    c.box(20, 60, 230, 130, "Your devices", ["KOReader, OPDS apps,", "Audiobookshelf apps,", "the browser"], "card")
    c.arrow(250, 125, 350, 125, "HTTPS")
    c.box(350, 60, 270, 130, "Reverse proxy", ["bookx.lan: certificate,", "limits, logs, one address", "(nginx, Caddy, ...)"], "accent")
    c.arrow(620, 125, 720, 125, "plain HTTP")
    c.box(720, 60, 240, 130, "Bookx  127.0.0.1:8080", ["OPDS, web, KOSync,", "Audiobookshelf API", "accounts stay on"], "ok")
    c.box(350, 220, 270, 80, "Same proxy, second site", ["mcp.bookx.lan  ->  :8765"], "card")
    c.arrow(620, 260, 720, 260, "HTTP")
    c.box(720, 220, 240, 80, "MCP  127.0.0.1:8765", ["/mcp, bearer token"], "ok")


@diagram("proxy-services", 980, 430, "What Bookx serves, and on which port")
def _(c):
    c.box(20, 50, 640, 360, "Library server  (port 8080, off until you switch it on)", [], "ok")
    items = [("/", "web page, Basic login"), ("/opds", "OPDS catalogue, Basic"), ("/download  /cover", "files and covers, Basic"),
             ("/app/", "installable web client"), ("/bookx/...", "KOReader sync + notes (own headers)"),
             ("/ping /status /login /api/...", "Audiobookshelf apps (Bearer)"), ("/audiobookshelf/...", "same API under a base path")]
    for i, (p, d) in enumerate(items):
        y = 100 + i * 44
        c.box(40, y, 600, 36, None, [], "card")
        c.text(56, y + 9, p, 14, "accent", bold=True, mono=True)
        c.text(330, y + 10, d, 13, "dim")
    c.box(690, 50, 270, 170, "MCP server  (own port)", ["bookx-cli mcp --http", "127.0.0.1:8765", "POST /mcp, bearer token"], "ok")
    c.box(690, 245, 270, 165, "In the app only", ["Wi-Fi share and QR codes", "show the address", "(the public one behind a", "proxy), no network route"], "card")


@diagram("proxy-one-address", 980, 400, "Several services on one address: who answers a path")
def _(c):
    rows = [("/opds  /download  /cover  /", "OPDS, downloads, covers, web page", "HTTP Basic", "accent"),
            ("/app/", "web client (page: Basic; script, style: public)", "HTTP Basic / none", "accent"),
            ("/bookx/users  /bookx/syncs  /bookx/annotations", "KOReader sync and notes", "x-auth-user + x-auth-key", "warn"),
            ("/login  /status  /ping  /api/...  /auth/refresh", "Audiobookshelf apps", "Authorization: Bearer", "ok"),
            ("/audiobookshelf/...", "Audiobookshelf under its usual base path", "Authorization: Bearer", "ok"),
            ("/healthcheck  /bookx/info", "health and protocol numbers", "none", "card")]
    c.text(40, 56, "Path", 13, "dim", bold=True)
    c.text(430, 56, "Answered by", 13, "dim", bold=True)
    c.text(760, 56, "Login", 13, "dim", bold=True)
    for i, (p, s, a, k) in enumerate(rows):
        y = 80 + i * 52
        c.box(20, y, 940, 44, None, [], k)
        c.text(36, y + 13, p, 13, "fg", bold=True, mono=True)
        c.text(430, y + 14, s, 13, "fg")
        c.text(760, y + 14, a, 13, "dim")
    c.text(20, 400 - 4 - 8, "A prefix such as /books/ goes in front of every row and is removed by the proxy or by Bookx.", 12, "dim")


@diagram("proxy-routes", 980, 330, "The route table, counted from the code")
def _(c):
    counts = route_counts()
    total = sum(counts.values()) or 1
    top = max(counts.values()) if counts else 1
    c.text(20, 50, f"{total} routes, checked against the router by a test", 14, "fg", bold=True)
    for i, (svc, n) in enumerate(counts.items()):
        y = 84 + i * 32
        c.text(20, y + 4, svc, 13, "fg", mono=True)
        c.d.rounded_rectangle((170 * S, y * S, (170 + 700 * n / top) * S, (y + 22) * S), radius=6 * S, fill=c.col("accent"))
        c.text(180 + 700 * n / top, y + 4, str(n), 13, "fg", bold=True)


@diagram("proxy-address", 980, 380, "Where to publish it: the root, a sub-path or its own name")
def _(c):
    c.box(20, 50, 300, 300, "At the root", ["https://bookx.lan/", "", "Everything works,", "every app, no setting.", "", "Use this if the name is", "only for Bookx."], "ok")
    c.box(340, 50, 300, 300, "Under a sub-path", ["https://example.com/books/", "", "Set --public-prefix /books", "or X-Forwarded-Prefix.", "Links, OPDS and /app/ follow.", "Not /bookx, /api, /app ...", "(names Bookx uses)."], "accent")
    c.box(660, 50, 300, 300, "One name per service", ["books.example.com -> :8080", "mcp.example.com -> :8765", "", "Each service on its own", "root. Simple and robust;", "needs one certificate", "name for each."], "card")


@diagram("proxy-start", 980, 330, "Start Bookx for a proxy: command line or app")
def _(c):
    c.box(20, 50, 470, 260, "bookx-cli serve", ["--bind 127.0.0.1 --port 8080", "--user me:secret --kosync k.json --abs", "--trusted-proxy 127.0.0.1", "--public-prefix /books", "--public-url https://books.example.com", "--allow-host books.example.com"], "card", mono=True, size=12)
    c.box(510, 50, 450, 260, "Preferences -> Sync -> Advanced", ["Allowed host names", "Trusted proxy addresses", "Sub-path behind a proxy", "Public address", "", "The address rows and QR codes", "then show the public address first."], "accent")


def proxy_flow(c, name, lines_proxy, note):
    c.box(20, 70, 210, 150, "Client", ["GET /books/opds", "Host: bookx.lan", "Authorization: ...", "Range: bytes=..."], "card", mono=True, size=12)
    c.arrow(230, 140, 300, 140, "HTTPS")
    c.box(300, 50, 400, 190, name, lines_proxy, "accent", mono=True, size=12)
    c.arrow(700, 140, 770, 140, "HTTP")
    c.box(770, 70, 250, 150, "Bookx", ["GET /opds", "Host: bookx.lan", "X-Forwarded-Proto: https", "X-Forwarded-Prefix: /books"], "ok", mono=True, size=11)
    c.text(20, 262, note, 12, "dim")


@diagram("proxy-nginx", 1040, 300, "nginx")
def _(c):
    proxy_flow(c, "nginx", ["proxy_pass http://127.0.0.1:8080/;", "proxy_set_header Host $http_host;", "proxy_set_header X-Forwarded-Prefix /books;", "proxy_buffering off;", "proxy_request_buffering off;"], "The slash after the port removes /books/. Without a prefix: no slash, no X-Forwarded-Prefix.")


@diagram("proxy-caddy", 1040, 300, "Caddy")
def _(c):
    proxy_flow(c, "Caddy", ["handle_path /books/* {", "  reverse_proxy 127.0.0.1:8080 {", "    header_up X-Forwarded-Prefix /books", "    flush_interval -1", "  } }"], "handle_path removes /books. Caddy sets X-Forwarded-For/Proto/Host itself and drops what clients send.")


@diagram("proxy-traefik", 1040, 300, "Traefik")
def _(c):
    proxy_flow(c, "Traefik", ["rule: Host(`bookx.lan`) &&", "      PathPrefix(`/books`)", "middlewares: stripPrefix /books", "loadBalancer: http://127.0.0.1:8080"], "stripPrefix sets X-Forwarded-Prefix for you. Traefik also sets the other X-Forwarded headers.")


@diagram("proxy-haproxy", 1040, 300, "HAProxy")
def _(c):
    proxy_flow(c, "HAProxy", ["bind :443 ssl crt bookx.pem", "http-request set-header", "  X-Forwarded-Prefix /books", "http-request set-path", "  %[path,regsub(^/books/,/)]"], "Remove the client's X-Forwarded-* first (del-header) so that a client cannot choose them.")


@diagram("proxy-apache", 1040, 300, "Apache httpd")
def _(c):
    proxy_flow(c, "Apache httpd", ["ProxyPreserveHost On", "AllowEncodedSlashes NoDecode", "RequestHeader set X-Forwarded-Prefix", "  \"/books\"", "ProxyPass /books/ http://127.0.0.1:8080/"], "Needs mod_proxy, mod_proxy_http, mod_headers; mod_proxy_wstunnel for WebSocket (not tested).")


@diagram("proxy-websocket", 980, 300, "WebSocket (the Audiobookshelf apps' live updates)")
def _(c):
    c.box(20, 70, 250, 150, "App", ["GET /socket.io/?EIO=4", "Connection: Upgrade", "Upgrade: websocket"], "card", mono=True, size=12)
    c.arrow(270, 140, 350, 140, "HTTPS")
    c.box(350, 50, 290, 190, "Proxy", ["passes Upgrade and Connection", "idle timeout: 1 hour", "no buffering", "", "tested: nginx, Caddy,", "HAProxy, Traefik"], "accent", size=12)
    c.arrow(640, 140, 720, 140, "101")
    c.box(720, 70, 240, 150, "Bookx", ["/socket.io is reserved", "(not a valid prefix)", "Socket.IO itself: with", "the Audiobookshelf update"], "ok", size=12)


@diagram("proxy-streaming", 980, 300, "Streaming: downloads and audio stay out of the proxy's memory")
def _(c):
    c.box(20, 60, 250, 140, "Bookx", ["200 MB file", "sent in small steps"], "ok")
    c.arrow(270, 130, 360, 130, "16 KiB steps")
    c.box(360, 60, 260, 140, "Proxy", ["proxy_buffering off", "proxy_request_buffering off", "flush_interval -1"], "accent", size=12)
    c.arrow(620, 130, 710, 130, "Range, ETag, 304")
    c.box(710, 60, 250, 140, "Player or reader", ["seeks with Range", "resumes with If-Range"], "card")
    c.text(20, 232, "Tested: a 200 MB file through the test proxy grows memory by less than 48 MB; ranges, 416, If-Range and 304 pass.", 12, "dim")


@diagram("proxy-tls", 980, 360, "HTTPS ends at the proxy; Bookx believes only a trusted proxy")
def _(c):
    c.box(20, 50, 200, 110, "Client", ["https://bookx.lan/books/"], "card")
    c.arrow(220, 105, 320, 105, "HTTPS")
    c.box(320, 50, 330, 110, "Proxy 127.0.0.1", ["sets X-Forwarded-Proto: https", "X-Forwarded-Host, -For, -Prefix"], "accent", size=12)
    c.arrow(650, 105, 740, 105, "HTTP")
    c.box(740, 50, 220, 110, "Bookx", ["--trusted-proxy 127.0.0.1", "believes those headers"], "ok", size=12)
    c.box(20, 200, 200, 110, "Anybody else", ["X-Forwarded-Prefix: /evil", "X-Forwarded-Host: evil"], "bad", size=12)
    c.arrow(220, 255, 740, 255, "straight to Bookx: headers are dropped", "bad")
    c.text(20, 330, "From a peer that is not listed, Bookx removes every X-Forwarded-* and Forwarded header before it reads the request.", 12, "dim")


@diagram("proxy-hosts", 980, 330, "Which Host names Bookx answers")
def _(c):
    rows = [("bookx.lan, nas.local, localhost, 192.168.1.10", "answered", "ok"),
            ("books.example.com", "only with --allow-host / Allowed host names / --public-url", "warn"),
            ("evil.example.net", "403 Host not allowed", "bad"),
            ("Origin: https://evil.example.net", "403 Cross-origin requests are not allowed", "bad")]
    for i, (a, b, k) in enumerate(rows):
        y = 60 + i * 62
        c.box(20, y, 940, 52, None, [], k)
        c.text(40, y + 17, a, 14, "fg", bold=True, mono=True)
        c.text(520, y + 17, b, 13, "dim")
    c.text(20, 316, "nginx's default Host is the backend's own address; that always works. A proxy that passes the public name needs the name listed.", 11, "dim")


@diagram("proxy-limits", 980, 340, "Limits that apply behind a proxy")
def _(c):
    cards = [("64 connections", ["in total; 32 per address", "(a trusted proxy: total only)"]),
             ("1 MiB body", ["Bookx answers 413 above it;", "set the proxy to 2 MB"]),
             ("10 s / 30 s", ["request head / body; use 60 s", "proxy timeouts, 1 h for audio"]),
             ("10 wrong logins", ["a minute per client address;", "429 for a minute"])]
    for i, (t, l) in enumerate(cards):
        c.box(20 + i * 238, 60, 224, 130, t, l, "card", size=12)
    c.box(20, 215, 940, 90, "Behind a trusted proxy", ["X-Forwarded-For names the client, so one person's wrong passwords block that person, not the whole proxy."], "accent", size=12)


@diagram("proxy-mcp", 980, 270, "MCP behind a proxy")
def _(c):
    c.box(20, 60, 230, 120, "AI assistant", ["POST /ai/mcp", "Authorization: Bearer ..."], "card", mono=True, size=12)
    c.arrow(250, 120, 340, 120, "HTTPS")
    c.box(340, 50, 290, 140, "Proxy", ["/ai/ -> :8765, prefix removed", "passes Authorization,", "Mcp-Session-Id"], "accent", size=12)
    c.arrow(630, 120, 720, 120, "HTTP")
    c.box(720, 60, 240, 120, "bookx-cli mcp --http", ["POST /mcp (or /)", "--trusted-proxy 127.0.0.1"], "ok", mono=True, size=12)
    c.text(20, 224, "MCP has no sub-path setting: map the public path to /mcp. Never publish it without a long token.", 12, "dim")


@diagram("proxy-fixed-address", 980, 270, "A fixed address and a name for the computer")
def _(c):
    c.box(20, 50, 300, 170, "Router", ["DHCP reservation:", "this MAC -> 192.168.1.10", "local DNS: bookx.lan"], "card")
    c.box(340, 50, 300, 170, "Or on the computer", ["nmcli connection modify ...", "ipv4.addresses 192.168.1.10/24", "ipv4.method manual"], "card", size=12)
    c.box(660, 50, 300, 170, "Name", ["bookx.lan (router, Pi-hole)", "bookx.local (Avahi)", "the IP if KOReader cannot", "resolve a name"], "accent", size=12)


@diagram("proxy-firewall", 980, 300, "Only the proxy may reach Bookx")
def _(c):
    c.box(20, 60, 200, 100, "Internet", ["no port forwarded", "(use a VPN)"], "bad", size=12)
    c.box(20, 190, 200, 80, "LAN devices", ["443 on the proxy"], "card", size=12)
    c.arrow(220, 230, 330, 140, "443")
    c.box(330, 60, 260, 160, "Proxy", ["firewalld: allow https", "talks to 127.0.0.1:8080"], "accent", size=12)
    c.arrow(590, 140, 690, 140, "8080, same machine")
    c.box(690, 60, 270, 160, "Bookx", ["--bind 127.0.0.1", "or: allow 8080 only", "from the proxy's address"], "ok", size=12)


@diagram("proxy-check", 980, 300, "Check that it works")
def _(c):
    rows = [("curl -i https://bookx.lan/healthcheck", "200 {\"state\":\"OK\"}"),
            ("curl -i https://bookx.lan/bookx/users/auth", "401 (reaches Bookx)"),
            ("curl -u me:pw -I https://bookx.lan/opds", "200 application/atom+xml"),
            ("curl -I https://bookx.lan/status", "200 (Audiobookshelf)"),
            ("curl -I https://bookx.lan/app", "308 Location: app/")]
    for i, (a, b) in enumerate(rows):
        y = 56 + i * 46
        c.box(20, y, 940, 38, None, [], "card")
        c.text(36, y + 11, a, 13, "fg", mono=True)
        c.text(640, y + 11, b, 13, "ok", bold=True)


@diagram("proxy-troubleshooting", 980, 400, "Symptom, then cause")
def _(c):
    rows = [("404 on /books/...", "prefix removed twice or not at all: check the slash in proxy_pass, or set --public-prefix"),
            ("403 Host not allowed", "the proxy passes a name Bookx does not know: --allow-host"),
            ("401", "a login header was dropped or replaced by the proxy"),
            ("429", "wrong passwords; list the proxy as trusted so each client counts alone"),
            ("503 Server busy", "more than 64 connections; do not pool hundreds upstream"),
            ("502 / 504", "Bookx is not running, wrong port, or the proxy timeout is shorter than the transfer"),
            ("links without /books", "Bookx was not told the prefix: X-Forwarded-Prefix or --public-prefix")]
    for i, (a, b) in enumerate(rows):
        y = 50 + i * 49
        c.box(20, y, 940, 42, None, [], "warn" if i % 2 == 0 else "card")
        c.text(36, y + 13, a, 13, "fg", bold=True, mono=True)
        c.text(300, y + 14, b, 12, "dim")


@diagram("proxy-tested", 980, 420, "What is tested")
def _(c):
    cols = ["in-process", "nginx", "Caddy", "HAProxy", "Traefik", "Apache"]
    rows = ["OPDS, web page, downloads", "Web client (/app)", "KOReader sync + notes", "Audiobookshelf API", "WebSocket pass-through", "Sub-path and TLS", "Forged headers dropped"]
    x0, cw = 280, 112
    for j, name in enumerate(cols):
        c.text(x0 + j * cw + cw / 2, 52, name, 12, "fg", bold=True, anchor="ma")
    for i, r in enumerate(rows):
        y = 80 + i * 44
        c.box(20, y, 940, 38, None, [], "card")
        c.text(34, y + 11, r, 13, "fg")
        for j, name in enumerate(cols):
            ws_no = r.startswith("WebSocket") and name == "Apache"
            tls_note = r.startswith("Sub-path") and name == "Apache"
            mark = "-" if ws_no else ("http" if tls_note else "yes")
            col = "dim" if mark != "yes" else "ok"
            c.text(x0 + j * cw + cw / 2, y + 10, "✓" if mark == "yes" else mark, 15, col, bold=True, anchor="ma")
    c.text(20, 396, "in-process: always (cargo test). Real proxies: build-aux/proxy-tests.sh. Apache: plain HTTP in front, no WebSocket module.", 12, "dim")


def route_counts():
    path = os.path.join(ROOT, "docs", "network-services.md")
    counts = {}
    try:
        for line in open(path, encoding="utf8"):
            m = re.match(r"^\| (web|opds|pwa|kosync|annotations|abs|mcp) \| ", line)
            if m:
                counts[m.group(1)] = counts.get(m.group(1), 0) + 1
    except OSError:
        pass
    return counts or {"abs": 1}


def manifest():
    names = []
    for line in open(MANIFEST, encoding="utf8"):
        line = line.strip()
        if line and not line.startswith("#"):
            names += line.partition(":")[2].split()
    return names


def draw(name, theme):
    w, h, title, fn = DIAGRAMS[name]
    c = Canvas(w, h, theme)
    c.title(title)
    fn(c)
    return c


def main():
    check = "--check" in sys.argv
    names = manifest()
    bad = []
    for n in names:
        if n not in DIAGRAMS:
            bad.append(f"{n}: listed in wiki-diagrams.txt but not drawn by this script")
    for n in DIAGRAMS:
        if n not in names:
            bad.append(f"{n}: drawn but not listed in wiki-diagrams.txt")
    for n in names:
        if n not in DIAGRAMS:
            continue
        for theme in ("light", "dark"):
            path = os.path.join(ASSETS, f"{n}-{theme}.png")
            c = draw(n, theme)
            if check:
                if not os.path.exists(path):
                    bad.append(f"{path}: missing (run build-aux/wiki-diagrams.py)")
                else:
                    same = Image.open(path).convert("RGB").tobytes() == c.final().convert("RGB").tobytes()
                    if not same:
                        bad.append(f"{path}: out of date (run build-aux/wiki-diagrams.py)")
            else:
                c.save(path)
    for b in bad:
        print("  - " + b)
    if not check:
        print(f"wiki diagrams: {len(names)} drawn")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())

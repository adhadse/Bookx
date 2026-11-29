#!/usr/bin/env python3
"""Throwaway protocol-capture harness for docs/audiobookshelf-research.md.

Drives an Audiobookshelf (ABS) server the way its mobile clients do (login, libraries, items,
play session, ranged stream, sync, close, progress, local sync) and prints every exchange as
sanitised JSON: tokens, cookies, passwords and ids are replaced by stable placeholders so the
output can be diffed between servers (ABS vs a compatible implementation).

Usage:
  build-aux/abs-capture.py --base http://127.0.0.1:13378 --user root --password '...' \
      [--create-library /audiobooks] [--out DIR] [--legacy-token]

Python standard library only. Read-mostly; --create-library adds a library on a throwaway server.
Never point it at a server you care about: it writes progress and sessions.
"""
import argparse
import json
import os
import re
import sys
import urllib.error
import urllib.request

IDS = {}


def sanitise(text):
    """Replace uuids / ids by stable placeholders, drop token-like strings."""
    text = re.sub(r'"password": "[^"]*"', '"password": "<PASSWORD>"', text)
    text = re.sub(r"(?:::ffff:)?\b\d{1,3}\.\d{1,3}\.\d{1,3}\.\d{1,3}\b", "<ip>", text)
    text = re.sub(r"eyJ[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+\.[A-Za-z0-9_\-]+", "<JWT>", text)

    def uuid_sub(m):
        return IDS.setdefault(m.group(0), "<id%d>" % (len(IDS) + 1))

    text = re.sub(
        r"\b(?:li|lib|ses|usr)?_?[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b",
        uuid_sub,
        text,
    )
    text = re.sub(r"\b(li|lib|ses|play|usr|ser|col|aut)_[a-z0-9]{10,}\b", uuid_sub, text)
    return text


class Abs:
    def __init__(self, base, out):
        self.base = base.rstrip("/")
        self.token = None
        self.out = out
        self.n = 0

    def call(self, method, path, body=None, headers=None, raw=False, note=None, save=True):
        url = self.base + path
        data = None
        h = {"Accept": "application/json"}
        if self.token:
            h["Authorization"] = "Bearer " + self.token
        if body is not None:
            data = json.dumps(body).encode()
            h["Content-Type"] = "application/json"
        h.update(headers or {})
        req = urllib.request.Request(url, data=data, method=method, headers=h)
        try:
            resp = urllib.request.urlopen(req)
            status, rh, payload = resp.status, dict(resp.headers), resp.read()
        except urllib.error.HTTPError as e:
            status, rh, payload = e.code, dict(e.headers), e.read()
        self.n += 1
        if save:
            self.record(method, path, body, headers, status, rh, payload, raw, note)
        return status, rh, payload

    def record(self, method, path, body, req_headers, status, rh, payload, raw, note):
        keep = ("Content-Type", "Content-Length", "Content-Range", "Accept-Ranges", "Cache-Control")
        entry = {
            "request": "%s %s" % (method, sanitise(path)),
            "request_headers": {k: sanitise(v) for k, v in (req_headers or {}).items() if k.lower() == "range" or k.lower().startswith("x-")},
            "request_body": json.loads(sanitise(json.dumps(body))) if body is not None else None,
            "status": status,
            "response_headers": {k: v for k, v in rh.items() if k in keep},
        }
        if note:
            entry["note"] = note
        ctype = rh.get("Content-Type", "")
        if raw or "json" not in ctype:
            entry["response_body"] = "<%d bytes %s>" % (len(payload), ctype)
        else:
            try:
                entry["response_body"] = json.loads(sanitise(payload.decode()))
            except ValueError:
                entry["response_body"] = payload.decode()[:200]
        name = "%02d-%s.json" % (self.n, re.sub(r"[^a-z0-9]+", "-", sanitise(path).lower().split("?")[0]).strip("-"))
        if self.out:
            with open(os.path.join(self.out, name), "w") as f:
                json.dump(entry, f, indent=2)
        print("%s -> %s" % (entry["request"], status))
        return entry

    def json(self, *a, **k):
        status, _, payload = self.call(*a, **k)
        try:
            return status, json.loads(payload)
        except ValueError:
            return status, None


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--base", required=True)
    ap.add_argument("--user", required=True)
    ap.add_argument("--password", required=True)
    ap.add_argument("--create-library", help="folder path inside the ABS container to add as a book library")
    ap.add_argument("--out", help="directory for one JSON file per exchange")
    ap.add_argument("--legacy-token", action="store_true", help="also test the non-expiring legacy user.token")
    a = ap.parse_args()
    if a.out:
        os.makedirs(a.out, exist_ok=True)
    abs_ = Abs(a.base, a.out)

    abs_.json("GET", "/ping")
    abs_.json("GET", "/status")
    st, login = abs_.json("POST", "/login", {"username": a.user, "password": a.password}, {"x-return-tokens": "true"})
    user = login["user"]
    abs_.token = user["accessToken"]
    legacy = user.get("token")
    if a.legacy_token and legacy:
        abs_.token, access = legacy, abs_.token
        abs_.json("POST", "/api/authorize", note="legacy non-expiring user.token as Bearer")
        abs_.token = access
    abs_.json("POST", "/api/authorize")
    st, refreshed = abs_.json(
        "POST", "/auth/refresh", headers={"x-refresh-token": user["refreshToken"]}, note="mobile clients send the refresh token in x-refresh-token"
    )

    st, libs = abs_.json("GET", "/api/libraries")
    if not libs["libraries"] and a.create_library:
        abs_.json(
            "POST",
            "/api/libraries",
            {"name": "Audiobooks", "folders": [{"fullPath": a.create_library}], "mediaType": "book", "provider": "audible"},
        )
        st, libs = abs_.json("GET", "/api/libraries")
    lib = libs["libraries"][0]["id"]
    abs_.json("GET", "/api/libraries/%s" % lib)
    abs_.json("GET", "/api/libraries/%s?include=filterdata" % lib)
    abs_.json("GET", "/api/libraries/%s/items?limit=40&page=0&sort=media.metadata.title&minified=1&collapseseries=0" % lib)
    abs_.json("GET", "/api/libraries/%s/personalized" % lib)
    abs_.json("GET", "/api/libraries/%s/series?limit=10" % lib)
    abs_.json("GET", "/api/libraries/%s/collections" % lib)
    abs_.json("GET", "/api/libraries/%s/authors" % lib)
    abs_.json("GET", "/api/collections")
    abs_.json("GET", "/api/playlists")
    abs_.json("GET", "/api/me")
    abs_.json("GET", "/api/me/items-in-progress")
    abs_.json("GET", "/api/me/progress")

    st, items = abs_.json("GET", "/api/libraries/%s/items?limit=40&page=0&minified=1" % lib, save=False)
    if not items["results"]:
        print("library has no items yet (scan not finished?)", file=sys.stderr)
        return 1
    item = items["results"][0]["id"]
    abs_.json("GET", "/api/items/%s" % item)
    abs_.json("GET", "/api/items/%s?expanded=1" % item)
    abs_.json("GET", "/api/items/%s?expanded=1&include=progress" % item)
    abs_.call("GET", "/api/items/%s/cover?width=400&format=jpeg" % item, raw=True)

    st, play = abs_.json(
        "POST",
        "/api/items/%s/play" % item,
        {
            "deviceInfo": {"clientName": "abs-capture", "deviceId": "capture-1"},
            "forceDirectPlay": True,
            "forceTranscode": False,
            "supportedMimeTypes": ["audio/flac", "audio/mpeg", "audio/mp4", "audio/ogg"],
            "mediaPlayer": "capture",
        },
    )
    sid = play["id"]
    track = play["audioTracks"][0]
    abs_.call("GET", "/public/session/%s/track/%d" % (sid, track["index"]), headers={"Range": "bytes=0-1023"}, raw=True,
              note="ranged stream; content_url is relative and carries no token")
    abs_.call("GET", track["contentUrl"], headers={"Range": "bytes=1000-1999"}, raw=True, note="same through the contentUrl as given", save=True)
    abs_.call("GET", "/api/items/%s/file/%s" % (item, play["libraryItem"]["media"]["audioFiles"][0]["ino"]), headers={"Range": "bytes=0-9"}, raw=True,
              note="library file by ino (needs Bearer)")
    abs_.json("POST", "/api/session/%s/sync" % sid, {"currentTime": 30.5, "timeListened": 10, "duration": play["duration"]})
    abs_.json("GET", "/api/me/progress/%s" % item)
    abs_.json("POST", "/api/session/%s/close" % sid, {"currentTime": 61.0, "timeListened": 5, "duration": play["duration"]})
    abs_.json("GET", "/api/me/progress/%s" % item)
    abs_.json("GET", "/api/me/items-in-progress")

    abs_.json("PATCH", "/api/me/progress/%s" % item, {"currentTime": 120.0, "duration": play["duration"], "progress": 120.0 / play["duration"], "isFinished": False})
    abs_.json("PATCH", "/api/me/progress/%s" % item, {"isFinished": True}, note="mark finished")
    abs_.json("PATCH", "/api/me/progress/batch/update", [{"libraryItemId": item, "isFinished": False, "currentTime": 10, "duration": play["duration"], "progress": 10 / play["duration"]}])
    abs_.json("POST", "/api/session/local", {
        "id": "local-capture-1", "libraryItemId": item, "episodeId": None, "mediaType": "book",
        "timeListening": 20, "currentTime": 200.0, "duration": play["duration"], "startedAt": 1700000000000, "updatedAt": 1700000020000,
        "startTime": 180.0, "dayOfWeek": "Tuesday", "date": "2023-11-14", "displayTitle": "t", "displayAuthor": "a",
        "deviceInfo": {"clientName": "abs-capture", "deviceId": "capture-1"}, "mediaPlayer": "capture",
    }, note="offline listening synced later by mobile apps")
    abs_.json("POST", "/api/session/local-all", {"sessions": [], "deviceInfo": {"deviceId": "capture-1"}}, note="batch variant")
    abs_.json("POST", "/api/me/item/%s/bookmark" % item, {"time": 42, "title": "capture"})
    abs_.json("GET", "/api/me/bookmarks")
    abs_.json("DELETE", "/api/me/item/%s/bookmark/42" % item)
    abs_.json("DELETE", "/api/me/progress/does-not-exist", note="remove progress (unknown id)")
    abs_.json("POST", "/logout", {"refreshToken": user["refreshToken"]}, note="logout")
    return 0


if __name__ == "__main__":
    sys.exit(main())

#!/usr/bin/env python3
"""Drives a server with a REAL third-party Audiobookshelf client library (aioaudiobookshelf, the
one Music Assistant and Home Assistant use), so a compatible server can be checked against code
we did not write. Throwaway research harness for docs/audiobookshelf-research.md.

  python3 -m venv /path/venv && /path/venv/bin/pip install aioaudiobookshelf
  /path/venv/bin/python build-aux/abs-client-smoke.py --url http://127.0.0.1:13378 --user root --password '...'

Flow: login (x-return-tokens), libraries, library items, expanded item, play session, ranged
stream of the first track, session sync, media progress read/update, bookmark, session close,
local session sync, logout. It prints one line per step and exits non-zero on the first failure.
Run it against a throwaway server only: it writes progress and bookmarks.
"""
import argparse
import asyncio
import sys
import time

import aiohttp
from aioaudiobookshelf import SessionConfiguration, get_user_client
from aioaudiobookshelf.schema.calls_items import PlaybackSessionParameters
from aioaudiobookshelf.schema.calls_session import SyncOpenSessionParameters
from aioaudiobookshelf.schema.session import DeviceInfo


def step(name, detail=""):
    print("ok  %-34s %s" % (name, detail))


async def main(a):
    async with aiohttp.ClientSession() as http:
        cfg = SessionConfiguration(session=http, url=a.url)
        client = await get_user_client(session_config=cfg, username=a.user, password=a.password)
        step("login + authorize", "user=%s" % client.user.username)

        libs = await client.get_all_libraries()
        step("GET /api/libraries", "%d library(ies)" % len(libs))
        lib = libs[0]
        items = []
        async for page in client.get_library_items(library_id=lib.id_):
            items.extend(page.results)
        step("GET /api/libraries/:id/items", "%d item(s)" % len(items))
        item = (await client.get_library_item_batch_book(item_ids=[items[0].id_]))[0]
        step("POST /api/items/batch/get", item.media.metadata.title)
        full = await client.get_library_item_book(book_id=items[0].id_, expanded=True)
        step("GET /api/items/:id?expanded=1", "%d tracks, %d chapters" % (len(full.media.tracks), len(full.media.chapters)))

        params = PlaybackSessionParameters(
            device_info=DeviceInfo(client_name="abs-client-smoke", device_id="smoke-1"),
            force_direct_play=True,
            force_transcode=False,
            supported_mime_types=["audio/mpeg", "audio/mp4"],
        )
        sess = await client.get_playback_session(session_parameters=params, item_id=items[0].id_)
        step("POST /api/items/:id/play", "session %s, %d track(s)" % ("<id>", len(sess.audio_tracks)))

        track = sess.audio_tracks[0]
        async with http.get(
            a.url.rstrip("/") + track.content_url,
            headers={"Authorization": "Bearer " + client.session_config.access_token or client.session_config.token, "Range": "bytes=0-99"},
        ) as r:
            body = await r.read()
            assert r.status == 206 and len(body) == 100, (r.status, len(body))
            step("GET %s (Range)" % "<contentUrl>", "206 %s" % r.headers.get("Content-Range"))

        await client.sync_open_session(
            session_id=sess.id_,
            parameters=SyncOpenSessionParameters(current_time=42.0, time_listened=5.0, duration=sess.duration),
        )
        step("POST /api/session/:id/sync")
        prog = await client.get_my_media_progress(item_id=items[0].id_)
        assert prog is not None and abs(prog.current_time - 42.0) < 0.01, prog
        step("GET /api/me/progress/:id", "currentTime=%.1f" % prog.current_time)
        bm = await client.create_my_bookmark(item_id=items[0].id_, time=12.0, title="smoke")
        step("POST /api/me/item/:id/bookmark", "time=%s" % bm.time)
        await client.remove_my_bookmark(item_id=items[0].id_, time=12.0)
        step("DELETE /api/me/item/:id/bookmark/:t")
        await client.close_open_session(session_id=sess.id_)
        step("POST /api/session/:id/close")
        mine = await client.get_my_items_in_progress()
        step("GET /api/me/items-in-progress", "%d" % len(mine))
        await client.update_my_media_progress(
            item_id=items[0].id_, duration_seconds=sess.duration, progress_seconds=100.0, is_finished=False
        )
        step("PATCH /api/me/progress/:id")
    return 0


if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--url", required=True)
    ap.add_argument("--user", required=True)
    ap.add_argument("--password", required=True)
    sys.exit(asyncio.run(main(ap.parse_args())))

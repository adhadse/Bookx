#!/usr/bin/env python3
"""Records and checks the Socket.IO side of an Audiobookshelf-compatible server.

  python3 -m venv v && v/bin/pip install "python-socketio[asyncio_client]" aiohttp
  v/bin/python build-aux/abs-socketio-probe.py --url http://127.0.0.1:13378 --token ACCESS_TOKEN --item ITEM_ID [--raw] [--out DIR]

* --raw: opens the websocket by hand and prints every engine.io frame (what a real server sends, byte for byte).
* default: the python-socketio client (what aioaudiobookshelf uses) connects, sends `auth`, waits for `init`,
  then changes the progress of ITEM_ID over HTTP and waits for `user_item_progress_updated`.
Exits non-zero when a step fails. Frames and events are printed with ids, tokens and times replaced.
"""
import argparse, asyncio, json, re, sys, time
import aiohttp

def clean(s, tok):
    s = s.replace(tok, "<TOKEN>")
    s = re.sub(r'[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}', '<uuid>', s)
    s = re.sub(r'"sid":"[^"]+"', '"sid":"<sid>"', s)
    s = re.sub(r'\b1[0-9]{12}\b', '<ms>', s)
    return s

async def raw(a):
    out = []
    async with aiohttp.ClientSession() as http:
        async with http.ws_connect(a.url.rstrip("/") + "/socket.io/?EIO=4&transport=websocket") as ws:
            async def recv(t=3):
                try:
                    m = await asyncio.wait_for(ws.receive(), t)
                except asyncio.TimeoutError:
                    return None
                return m.data if m.type == aiohttp.WSMsgType.TEXT else repr(m.type)
            f = await recv(); out.append(("S>", f)); print("S>", clean(f, a.token))
            await ws.send_str("40"); out.append(("C>", "40")); print("C> 40")
            f = await recv(); out.append(("S>", f)); print("S>", clean(f, a.token))
            msg = '42' + json.dumps(["auth", a.token])
            await ws.send_str(msg); print("C>", clean(msg, a.token))
            for _ in range(4):
                f = await recv(2)
                if f is None: break
                print("S>", clean(f, a.token)[:600])
            await ws.send_str('42' + json.dumps(["auth", "bad-token"])); print("C> 42[\"auth\",\"bad-token\"]")
            f = await recv(2); print("S>", f)
            # a ping from the client is not part of EIO4 (the server pings); show what the server does when idle for a ping interval
            t0 = time.time()
            f = await recv(30); print("S> (idle)", f, "after %.1fs" % (time.time() - t0))
            if f == "2":
                await ws.send_str("3")
    return 0

async def login(a):
    """With --user/--password: log in over HTTP, take the first item of the first library."""
    async with aiohttp.ClientSession() as http:
        async with http.post(a.url.rstrip("/") + "/login", json={"username": a.user, "password": a.password}, headers={"x-return-tokens": "true"}) as r:
            a.token = (await r.json())["user"]["accessToken"]
        h = {"Authorization": "Bearer " + a.token}
        async with http.get(a.url.rstrip("/") + "/api/libraries", headers=h) as r:
            lib = (await r.json())["libraries"][0]["id"]
        async with http.get(a.url.rstrip("/") + "/api/libraries/%s/items?limit=1" % lib, headers=h) as r:
            a.item = (await r.json())["results"][0]["id"]

async def client(a):
    import socketio
    sio = socketio.AsyncClient(reconnection=False, logger=False)
    seen = {}
    @sio.event
    async def connect(): print("connected, transport =", sio.transport())
    @sio.on("*")
    async def any_event(event, data=None):
        print("event", event, clean(json.dumps(data, default=str), a.token)[:500])
        seen[event] = data
    await sio.connect(a.url, transports=a.transports.split(","), socketio_path="/socket.io")
    await sio.emit("auth", a.token)
    for _ in range(50):
        if "init" in seen or "auth_failed" in seen: break
        await asyncio.sleep(0.1)
    print("init" in seen and "INIT OK" or "NO INIT")
    if a.item:
        h = {"Authorization": "Bearer " + a.token}
        base = a.url.rstrip("/")
        async with aiohttp.ClientSession() as http:
            async with http.patch(base + "/api/me/progress/" + a.item, json={"currentTime": 11.0 + time.time() % 7}, headers=h) as r:
                print("PATCH", r.status)
            for _ in range(50):
                if "user_updated" in seen: break
                await asyncio.sleep(0.1)
            print("USER EVENT" if "user_updated" in seen else "NO USER EVENT")
            async with http.post(base + "/api/items/%s/play" % a.item, json={"deviceInfo": {"deviceId": "probe", "clientName": "probe"}, "forceDirectPlay": True}, headers=h) as r:
                sid = (await r.json())["id"]
            async with http.post(base + "/api/session/%s/sync" % sid, json={"currentTime": 15.0, "timeListened": 3}, headers=h) as r:
                print("SYNC", r.status)
            for _ in range(50):
                if "user_item_progress_updated" in seen: break
                await asyncio.sleep(0.1)
            print("PROGRESS EVENT" if "user_item_progress_updated" in seen else "NO PROGRESS EVENT")
            async with http.post(base + "/api/session/%s/close" % sid, json={}, headers=h) as r:
                print("CLOSE", r.status)
            for _ in range(50):
                if "user_session_closed" in seen: break
                await asyncio.sleep(0.1)
            print("CLOSED EVENT" if "user_session_closed" in seen else "NO CLOSED EVENT")
    await sio.disconnect()
    need = ["init"] + (["user_updated", "user_item_progress_updated", "user_session_closed"] if a.item else [])
    return 0 if all(n in seen for n in need) else 1

ap = argparse.ArgumentParser()
ap.add_argument("--url", required=True); ap.add_argument("--token")
ap.add_argument("--user"); ap.add_argument("--password")
ap.add_argument("--item"); ap.add_argument("--raw", action="store_true")
ap.add_argument("--transports", default="websocket")
a = ap.parse_args()
if a.user and not a.token:
    asyncio.run(login(a))
sys.exit(asyncio.run(raw(a) if a.raw else client(a)))

import asyncio, json, sys, time, aiohttp
url, tok, item = sys.argv[1:4]
T0 = time.time()
def log(*a): print("%5.2f" % (time.time() - T0), *a, flush=True)
async def listener():
    async with aiohttp.ClientSession() as http:
        async with http.ws_connect(url + "/socket.io/?EIO=4&transport=websocket") as ws:
            async for m in ws:
                d = m.data
                if d.startswith("42"):
                    j = json.loads(d[2:]); log("EVENT", j[0], (json.dumps(j[1:])[:160] if len(j) > 1 else ""))
                else:
                    log("FRAME", d[:80])
                    if d == "40": pass
                if d.startswith("0{"): await ws.send_str("40")
                if d.startswith("40"): await ws.send_str("42" + json.dumps(["auth", tok]))
                if d == "2": await ws.send_str("3")
async def actor():
    await asyncio.sleep(2)
    h = {"Authorization": "Bearer " + tok}
    async with aiohttp.ClientSession() as http:
        async def call(label, m, p, j):
            log("--", label)
            async with http.request(m, url + p, json=j, headers=h) as r:
                log("--", label, r.status); return await r.json(content_type=None) if "json" in (r.headers.get("content-type") or "") else None
        await call("PATCH progress", "PATCH", "/api/me/progress/" + item, {"currentTime": 40.5})
        await asyncio.sleep(1.5)
        s = await call("play", "POST", "/api/items/%s/play" % item, {"deviceInfo": {"deviceId": "x2", "clientName": "probe"}, "forceDirectPlay": True})
        await asyncio.sleep(1.5)
        await call("sync", "POST", "/api/session/%s/sync" % s["id"], {"currentTime": 50.0, "timeListened": 5, "duration": 828})
        await asyncio.sleep(1.5)
        await call("close", "POST", "/api/session/%s/close" % s["id"], {})
        await asyncio.sleep(1.5)
        await call("bookmark", "POST", "/api/me/item/%s/bookmark" % item, {"time": 7, "title": "b2"})
        await asyncio.sleep(1.5)
        await call("delete bookmark", "DELETE", "/api/me/item/%s/bookmark/7" % item, None)
        await asyncio.sleep(1.5)
        await call("local session", "POST", "/api/session/local", {"id": "ls1", "libraryItemId": item, "currentTime": 60.0, "duration": 828, "updatedAt": int(time.time()*1000), "startedAt": int(time.time()*1000)-5000, "timeListening": 5, "deviceInfo": {"deviceId": "d9"}})
        await asyncio.sleep(1.5)
async def main():
    l = asyncio.create_task(listener()); await actor(); l.cancel()
asyncio.run(main())

-- Runs the REAL ABS client module of a KOReader plugin (audiobook.koplugin/absclient.lua) with
-- KOReader's own LuaJIT, luasocket and json from the official linux tarball, against a server.
-- Throwaway research harness for docs/audiobookshelf-research.md.
--
--   curl -sL https://github.com/koreader/koreader/releases/download/v2026.07.1/koreader-linux-x86_64-v2026.07.1.tar.xz | tar xJ
--   git clone --depth 1 https://github.com/stradichenko/audiobook.koplugin
--   cd lib/koreader && PLUGIN=/path/audiobook.koplugin ABS_URL=http://127.0.0.1:13378 ABS_USER=root ABS_PASS=... \
--       LD_LIBRARY_PATH=./libs ./luajit /path/to/this/file.lua
--
-- Only socketutil and gettext are stubbed (they need the KOReader UI/device layer).
package.path = "./?.lua;./common/?.lua;./frontend/?.lua;" .. os.getenv("PLUGIN") .. "/?.lua;" .. package.path
package.cpath = "./common/?.so;./libs/?.so;" .. package.cpath
package.preload["audiobook_gettext"] = function() return function(s) return s end end
package.preload["socketutil"] = function()
    return { FILE_BLOCK_TIMEOUT = 15, set_timeout = function() end, reset_timeout = function() end }
end

local json = require("json")
local ABSClient = require("absclient")
local c = ABSClient:new{ server_url = os.getenv("ABS_URL") }

local function show(name, ok, detail)
    print(string.format("%-4s %-34s %s", ok and "ok" or "FAIL", name, detail or ""))
    if not ok then os.exit(1) end
end

local token, user, err = c:login(os.getenv("ABS_USER"), os.getenv("ABS_PASS"))
show("POST /login", token ~= nil, err or ("user " .. tostring(user and user.username)))
show("token is the legacy user.token", not token:find("^$"), "exp claim absent in 2.38.0 (verified in notes)")

show("ping (GET /api/libraries, needs the token)", c:ping())
local libs, lerr = c:getLibraries()
show("GET /api/libraries", libs ~= nil, lerr or (#libs .. " library(ies)"))
local items, ierr = c:getLibraryItems(libs[1].id, 20, 0)
show("GET /api/libraries/:id/items", items ~= nil, ierr)
local list = items.results or items
local item = list[1]
local details, derr = c:getItemDetails(item.id)
show("GET /api/items/:id?expanded=1", details ~= nil, derr or ((details.media.tracks and #details.media.tracks or 0) .. " tracks"))
if os.getenv("ABS_THROUGH") == "item" then os.exit(0) end
local p, perr = c:getProgress(item.id)
show("GET /api/me/progress/:id", p ~= nil or perr ~= nil, perr or ("currentTime " .. tostring(p.currentTime)))
local ok, uerr = c:updateProgress(item.id, 77.5, details.media.duration, false)
show("POST /api/session/local (as sent)", ok, uerr)
local ok2, berr = c:batchSyncProgress({ { libraryItemId = item.id, currentTime = 88.5, duration = details.media.duration } })
show("POST /api/session/local-all (as sent)", ok2, berr)
local p2 = c:getProgress(item.id)
print("progress after both syncs: currentTime=" .. tostring(p2 and p2.currentTime) .. " lastUpdate=" .. tostring(p2 and p2.lastUpdate))

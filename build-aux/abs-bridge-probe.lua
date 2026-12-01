-- Runs the REAL api.lua of the KOReader plugin audiobookshelfbridge (e-book browser and downloader) with KOReader's own
-- LuaJIT, luasocket and json from the official linux tarball, against an Audiobookshelf-compatible server: sign in, list
-- the libraries, the items with an e-book (the filter the plugin sends), one item, the series and author drill-ins, a
-- search, and the download of the e-book through `/api/items/:id/file/:ino/download`. Prints one line per call and exits
-- 1 at the first that fails.
--
--   cd $KOREADER_DIR && BRIDGE=/path/audiobookshelfbridge.koplugin ABS_URL=http://127.0.0.1:8080 ABS_USER=bookx \
--       ABS_PASS=... OUT=/tmp/out LD_LIBRARY_PATH=./libs ./luajit /path/to/abs-bridge-probe.lua
--
-- Only the settings file, socketutil, the image decoder and gettext are replaced (they need the device and UI layer).
package.path = "./?.lua;./common/?.lua;./frontend/?.lua;" .. os.getenv("BRIDGE") .. "/?.lua;" .. package.path
package.cpath = "./common/?.so;./libs/?.so;" .. package.cpath

require("ffi/loadlib")
local mem = { server = os.getenv("ABS_URL") }
package.preload["audiobookshelfbridge/settings"] = function()
    return {
        read = function(_, k, d) if mem[k] == nil then return d end return mem[k] end,
        write = function(_, k, v) mem[k] = v end,
    }
end
package.preload["ui/renderimage"] = function() return { renderImageData = function() return nil end } end
package.preload["socketutil"] = function()
    local ltn12 = require("ltn12")
    return {
        FILE_BLOCK_TIMEOUT = 15, FILE_TOTAL_TIMEOUT = -1, LARGE_BLOCK_TIMEOUT = 15, LARGE_TOTAL_TIMEOUT = 60,
        set_timeout = function() end, reset_timeout = function() end,
        table_sink = function(t) return ltn12.sink.table(t) end,
        file_sink = function(f) return ltn12.sink.file(f) end,
    }
end

local Api = require("audiobookshelfbridge/api")
local function show(name, ok, detail)
    print(string.format("%-4s %-40s %s", ok and "ok" or "FAIL", name, detail or ""))
    if not ok then os.exit(1) end
end

local ok, reason = Api:login(os.getenv("ABS_USER"), os.getenv("ABS_PASS"))
show("login (x-return-tokens)", ok, tostring(reason))
show("signed in", Api:isSignedIn())
local libs = Api:getLibraries()
show("GET /api/libraries", libs and #libs >= 1, libs and (#libs .. " library(ies)"))
local lib = libs[1].id
local items, ierr = Api:getLibraryItems(lib)
show("items with an e-book (filter ebooks.ZWJvb2s=)", items ~= nil, ierr or (#items .. " item(s)"))
show("at least one e-book item", #items >= 1)
local id = items[1].id
local meta = Api:getLibraryItemsMetadata(items)
show("POST /api/items/batch/get", meta ~= nil)
local item, derr = Api:getLibraryItem(id)
show("GET /api/items/:id?expanded=1", item ~= nil, derr)
local file
for _, f in ipairs(item.libraryFiles or {}) do
    if type(f) == "table" and f.fileType == "ebook" then file = f end
end
show("libraryFiles has the e-book file", file ~= nil and file.metadata.filename ~= nil, file and file.metadata.filename)
local out = os.getenv("OUT")
os.execute("mkdir -p '" .. out .. "'")
local dok, dreason, dcode = Api:downloadFile(id, file.ino, file.metadata.filename, out)
show("GET /api/items/:id/file/:ino/download", dok, tostring(dreason) .. " " .. tostring(dcode))
local f = io.open(out .. "/" .. file.metadata.filename, "rb")
local size = f and #f:read("*a") or -1
show("the file is on disk with the listed size", size == tonumber(file.metadata.size), size .. " bytes")
local a = item.media and item.media.metadata and item.media.metadata.authors
local authors = a or {}
local au = authors[1]
if au then
    local ai, aerr = Api:getAuthorItems(au.id)
    show("GET /api/authors/:id?include=items,series", ai ~= nil, aerr)
end
local sres, serr = Api:getSearchResults(lib, (item.media.metadata.title or "a"):sub(1, 4))
show("GET /api/libraries/:id/search", sres ~= nil, serr)
if os.getenv("SERIES") then
    local si, sierr = Api:getSeriesItems(lib, os.getenv("SERIES"))
    show("series drill-in (filter series.<base64 id>)", si ~= nil, sierr)
end
Api:signOut()
show("logout", not Api:isSignedIn())

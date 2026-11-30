-- Bookx Deep Check: opens one book with KOReader's crengine without a user interface and draws pages.
-- Runs from KOReader's own folder (see koreader.rs). Prints "PROBE ..." lines; the exit code is 0 only after
-- "PROBE ok". Nothing here writes outside HOME.
io.stdout:setvbuf("line")
package.path = "common/?.lua;frontend/?.lua;" .. package.path
package.cpath = "common/?.so;common/?.dll;/usr/lib/lua/?.so;" .. package.cpath

local function main(path)
    require("ffi/loadlib")
    require("setupkoenv")
    G_defaults = require("luadefaults"):open()
    local DataStorage = require("datastorage")
    G_reader_settings = require("luasettings"):open(DataStorage:getDataDir() .. "/settings.reader.lua")
    local Device = require("device")
    local CanvasContext = require("document/canvascontext")
    CanvasContext:init(Device)
    local DocumentRegistry = require("document/documentregistry")
    local Blitbuffer = require("ffi/blitbuffer")

    local doc = DocumentRegistry:openDocument(path)
    if not doc then
        print("PROBE open-failed")
        return 3
    end
    -- the reader's defaults: publisher style sheet and embedded fonts on
    doc:setEmbeddedStyleSheet(1)
    doc:setEmbeddedFonts(1)
    print("PROBE opened")
    doc:render()
    local pages = doc:getPageCount()
    print(string.format("PROBE rendered pages=%d", pages))
    -- draw the first pages and a spread over the rest: glyphs are only loaded when a page is painted
    local want, seen = {}, {}
    local function add(p)
        if p >= 1 and p <= pages and not seen[p] then
            seen[p] = true
            want[#want + 1] = p
        end
    end
    for p = 1, math.min(pages, 40) do add(p) end
    local step = math.max(1, math.floor(pages / 40))
    for p = 1, pages, step do add(p) end
    add(pages)
    local bb = Blitbuffer.new(600, 800, Blitbuffer.TYPE_BB8)
    for _, p in ipairs(want) do
        doc:gotoPage(p)
        doc:drawCurrentView(bb, 0, 0, { x = 0, y = 0, w = 600, h = 800 }, 0)
    end
    print(string.format("PROBE ok pages=%d drawn=%d", pages, #want))
    doc:close()
    return 0
end

local ok, rc = pcall(main, arg[1])
if not ok then
    print("PROBE error " .. tostring(rc):gsub("[\r\n]+", " "):sub(1, 300))
    os.exit(4)
end
os.exit(rc)

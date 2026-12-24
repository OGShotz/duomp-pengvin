-- duomp_screen.luau: puts Duomp's menu, chat and names on the screen through VISE.
-- For when another mod keeps ScriptHook VI's overlay from drawing, so F6 seems to do nothing.
-- Needs VISE and draw_with=vise in mods\duomp\online.ini. Goes in the scripts folder. GPL-3.0-or-later.

local PLACES = { 0x5D10000000, 0x6D10000000, 0x7D10000000 } -- the same as in Duomp's src/screen.rs
local LIST, EACH, MOST, CHUNK = 64, 16384, 16376, 4096
local TEXT = 0.06    -- a text's size is a part of this much of the screen's height
local STALE = 0.5    -- seconds without a new frame until nothing is drawn any more

local read, ui = vise.memory and vise.memory.read, vise.ui
if not (read and ui and ui.on_hud and ui.draw_text_px) then
    vise.log("duomp_screen: this VISE is too old for it")
    return
end

local place, lookAt = nil, 0
local items, last, lastAt = {}, nil, 0

local function find(now)
    if now < lookAt then return end
    lookAt = now + 1
    for _, p in PLACES do
        local b = read(p, 12)
        if b and buffer.readstring(b, 0, 8) == "DUOMPDRW" and buffer.readu32(b, 8) == 1 then
            place = p
            vise.log("duomp_screen: Duomp is here")
            return
        end
    end
end

local function whole(at, size)
    local all = buffer.create(size)
    for from = 0, size - 1, CHUNK do
        local n = math.min(CHUNK, size - from)
        local b = read(at + from, n)
        if not b then return nil end
        buffer.copy(all, from, b, 0, n)
    end
    return all
end

local function parse(b, size)
    local list, i = {}, 0
    while i < size do
        local kind = buffer.readu8(b, i)
        local box = kind == 1
        if not (box or kind == 2) or i + (box and 21 or 19) > size then return nil end
        local d = {
            x = buffer.readf32(b, i + 1), y = buffer.readf32(b, i + 5),
            w = buffer.readf32(b, i + 9), h = box and buffer.readf32(b, i + 13) or 0,
        }
        local c = buffer.readu32(b, i + (box and 17 or 13))
        d.r, d.g = bit32.rshift(c, 24) / 255, bit32.band(bit32.rshift(c, 16), 255) / 255
        d.b, d.a = bit32.band(bit32.rshift(c, 8), 255) / 255, bit32.band(c, 255) / 255
        i += box and 21 or 17
        if not box then
            local n = buffer.readu8(b, i + 1)
            if i + 2 + n > size then return nil end
            d.align, d.text = buffer.readu8(b, i), buffer.readstring(b, i + 2, n)
            i += 2 + n
        end
        table.insert(list, d)
    end
    return list
end

local function refresh(now)
    local head = read(place, 16)
    if not head then place, last, items = nil, nil, {} return end
    local at = place + LIST + bit32.band(buffer.readu32(head, 12), 1) * EACH
    local h = read(at, 8)
    if not h then return end
    local number, size = buffer.readu32(h, 0), buffer.readu32(h, 4)
    local key = at + number / 4294967296
    if key == last or size > MOST then return end
    local list = {}
    if size > 0 then
        local b = whole(at + 8, size)
        local again = read(at, 4)
        -- Written over while it was read: the next one comes at once.
        if not b or not again or buffer.readu32(again, 0) ~= number then return end
        list = parse(b, size)
        if not list then return end
    end
    items, last, lastAt = list, key, now
end

ui.on_hud(function()
    local now = vise.time.clock()
    if not place then find(now) end
    if not place then return end
    refresh(now)
    if now - lastAt > STALE then return end
    local w, h = ui.viewport_size()
    if not w or w <= 0 then return end
    for _, d in items do
        if d.text then
            local size = d.w * h * TEXT
            if size >= 1 then ui.draw_text_px(d.x * w, d.y * h, d.text, size, d.r, d.g, d.b, d.a, 0, d.align) end
        else
            ui.draw_rect(d.x * w, d.y * h, d.w * w, d.h * h, d.r, d.g, d.b, d.a)
        end
    end
end)
vise.log("duomp_screen: ready")

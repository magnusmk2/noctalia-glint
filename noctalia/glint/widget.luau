-- Bar widget: a bulb glyph plus one live swatch per Hue channel while syncing.
-- Left click opens the panel, right click starts or stops sync, scroll sets brightness.
-- The status file is read asynchronously: every 2 s when idle, 4x a second when live.

local T = require("./glint.luau")

local IDLE_MS = 2000
local LIVE_MS = 250

local bin = T.binary(noctalia.getenv("HOME"), noctalia.fileExists)
local statusPath = (noctalia.getenv("XDG_RUNTIME_DIR") or "/tmp") .. "/glint/status"
local status = T.parseStatus(nil)
local inFlight = false
local stalled = 0
local busy = false
local pendingBrightness = nil
local lastKey = ""

local function tr(key, subst) return noctalia.tr(key, subst) end

local function paint()
  local view = T.widgetView(status)
  local key = view.glyph .. view.color .. table.concat(view.swatches, ",")
  if key ~= lastKey then
    lastKey = key
    local children = { ui.glyph({ name = view.glyph, color = view.color, size = 16 }) }
    for i, c in view.swatches do
      table.insert(children, ui.box({ key = "sw" .. i, width = 5, height = 12, radius = 2, fill = c }))
    end
    barWidget.render(ui.row({ align = "center", gap = 2 }, children))
  end
  local stateText = tr("state." .. status.state)
  local rows = { { key = tr("tooltip.state"), value = stateText } }
  if status.areaName ~= "" then table.insert(rows, { key = tr("tooltip.area"), value = status.areaName }) end
  if status.state == "streaming" then
    table.insert(rows, { key = tr("tooltip.display"), value = status.output })
    table.insert(rows, { key = tr("tooltip.rate"), value = tr("tooltip.fps", { fps = string.format("%.0f", status.fps) }) })
    table.insert(rows, { key = tr("tooltip.brightness"), value = tostring(pendingBrightness or status.brightness) .. "%" })
  end
  if status.message ~= "" then table.insert(rows, { key = tr("tooltip.message"), value = status.message }) end
  table.insert(rows, { key = tr("tooltip.hint_key"), value = tr("tooltip.hint") })
  barWidget.setTooltip(rows)
end

local function poll()
  if inFlight then
    stalled += 1
    if stalled < 5 then return end
    inFlight = false -- a lost callback must not freeze the widget
  end
  stalled = 0
  inFlight = true
  local function done(contents)
    inFlight = false
    status = T.parseStatus(contents)
    local active = T.isActive(status)
    -- The Control Center tile has no tick of its own; it watches this.
    if noctalia.state.get("glint.active") ~= active then noctalia.state.set("glint.active", active) end
    noctalia.setUpdateInterval(if active then LIVE_MS else IDLE_MS)
    paint()
  end
  if not noctalia.readFileAsync(statusPath, done) then done((noctalia.readFile(statusPath))) end
end

local function run(argv, onDone)
  busy = true
  local ok = noctalia.runAsync(argv, function(result)
    busy = false
    if result.exitCode ~= 0 then
      local detail = string.match(result.stderr or "", "^glint: ([^\n]*)") or result.stderr or ""
      noctalia.notifyError(tr("error.title"), detail ~= "" and detail or tr("error.exit_code", { code = result.exitCode }))
    end
    if onDone then onDone() end
    poll()
  end, 20000)
  if not ok then
    busy = false
    noctalia.notifyError(tr("error.title"), tr("error.not_started"))
  end
end

function update()
  poll()
end

function onClick()
  noctalia.togglePanel(if noctalia.state.get("glint.pinned") then T.PINNED else T.PANEL)
end

function onRightClick()
  if busy then return end
  run(T.argv(bin, "toggle"))
end

function onScroll(axis, steps, _startsGesture)
  if axis ~= "vertical" or steps == 0 then return end
  local value = T.scrollBrightness(pendingBrightness or status.brightness, steps)
  pendingBrightness = value
  noctalia.osd.show("bulb", tostring(value) .. "%", { progress = value / 100 })
  if busy then return end -- the latest value is sent when the running command finishes
  local function flush()
    local v = pendingBrightness
    if v == nil or v == status.brightness then pendingBrightness = nil return end
    run(T.argv(bin, "set", "brightness", tostring(v)), function()
      if pendingBrightness == v then pendingBrightness = nil else flush() end
    end)
  end
  flush()
end

if noctalia.getConfig("start_with_shell") == true then
  run(T.argv(bin, "start"))
end
noctalia.setUpdateInterval(IDLE_MS)
paint()
poll()

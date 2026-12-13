-- Panel: live strip preview, start/stop, source, look, layout and stop behaviour.
-- Every control sends one `glint set <key> <value>`; the daemon applies it live and
-- persists it. Status is re-read 4x a second while the panel is open.

local T = require("./glint.luau")

local bin = T.binary(noctalia.getenv("HOME"), noctalia.fileExists)
local runDir = (noctalia.getenv("XDG_RUNTIME_DIR") or "/tmp") .. "/glint"
local huectlConfig = noctalia.expandPath("~/.config/huectl/config.json")
local bridgeFile = noctalia.expandPath((noctalia.getenv("XDG_CONFIG_HOME") or "~/.config") .. "/glint/bridge.toml")
local POLL_MS = 250

local status = T.parseStatus(nil)
local areas, outputs = {}, {}
local draft = {} -- slider values while dragging
local busy = nil -- id of the running command
local message = nil
local pairIp = ""
local radiusScale = 1
local closeButton = true
local sinceRead = 0
local reading = false
local lastStatus = nil
-- Opened as the persistent "pinned" entry: stays open until unpinned. Persistent panels
-- cannot hold ui.select yet, so area and display show as text there.
local pinned = false
local render

local function tr(key, subst) return noctalia.tr(key, subst) end

local function paired() return status.paired or noctalia.fileExists(bridgeFile) end

local function readFile(path, onDone)
  if not noctalia.readFileAsync(path, onDone) then onDone((noctalia.readFile(path))) end
end

local function readStatus(onDone)
  if reading then return end
  reading = true
  readFile(runDir .. "/status", function(contents)
    reading = false
    -- Polled 4x a second while open: rebuild only when something changed.
    local changed = contents ~= lastStatus
    if changed then
      lastStatus = contents
      status = T.parseStatus(contents)
    end
    if onDone then onDone() end
    if changed or onDone then render() end
  end)
end

local function readCatalog()
  readFile(runDir .. "/catalog", function(contents)
    areas, outputs = T.parseCatalog(contents)
    render()
  end)
end

local function run(id, argv, onOk, always)
  if busy then return end
  busy = id
  message = nil
  render()
  local ok = noctalia.runAsync(argv, function(result)
    busy = nil
    if result.exitCode ~= 0 then
      local detail = string.match(result.stderr or "", "glint: ([^\n]*)") or ""
      message = { text = detail ~= "" and detail or tr("error.exit_code", { code = result.exitCode }), error = true }
    elseif onOk then
      onOk(result)
    end
    if always then always() end
    render() -- busy and message changed even if the status file did not
    readStatus()
  end, 30000)
  if not ok then
    busy = nil
    message = { text = tr("error.not_started"), error = true }
    render()
  end
end

local function set(key, value)
  run("set-" .. key, T.argv(bin, "set", key, tostring(value)))
end

-- ── Building blocks (house style shared with the other magnus/* plugins) ─────

local function label(text, size, color, extra)
  local props = { text = text, fontSize = size, color = color or "on_surface", maxLines = 1 }
  if extra then for k, v in pairs(extra) do props[k] = v end end
  return ui.label(props)
end

local function card(key, title, children)
  local body = {}
  if title then table.insert(body, label(title, 13, "on_surface", { fontWeight = "bold" })) end
  for _, c in children do table.insert(body, c) end
  return ui.column({ key = key, gap = 8, padding = 8, paddingH = 12, fill = "surface_container", radius = 8 * radiusScale }, body)
end

-- Label above a full-width control, for choices too wide to share a row.
local function stacked(key, text, control)
  return ui.column({ key = key, gap = 4 }, { label(text, 12, "on_surface"), ui.row({ align = "center" }, { control }) })
end

local function field(key, text, control)
  return ui.row({ key = key, align = "center", gap = 8 }, {
    ui.row({ width = 92 }, { label(text, 12, "on_surface") }),
    ui.row({ flexGrow = 1, align = "center", gap = 4 }, { control }),
  })
end

-- Exclusive choice as a row of small buttons (ui.segmented needs a newer host).
local function choices(key, list, current, prefix, onPick)
  local buttons = {}
  for _, v in list do
    table.insert(buttons, ui.button({
      key = key .. "-" .. v,
      text = tr(prefix .. "." .. v),
      variant = if v == current then "primary" else "ghost",
      selected = v == current,
      controlSize = "sm",
      flexGrow = 1,
      enabled = busy == nil,
      tooltip = tr(prefix .. "_tip." .. v),
      onClick = function() if v ~= current then onPick(v) end end,
    }))
  end
  return ui.row({ key = key, gap = 2, flexGrow = 1, padding = 2, fill = "surface_container_high", radius = 6 * radiusScale }, buttons)
end

local function slider(key, settingKey, min, max, step, value, suffix)
  local shown = draft[key] or value
  return ui.row({ key = key, align = "center", gap = 8, flexGrow = 1 }, {
    ui.slider({
      key = key .. "-slider", min = min, max = max, step = step, value = shown, flexGrow = 1, controlSize = "sm",
      onChange = function(v) draft[key] = tonumber(v); render() end,
      onDragEnd = function()
        local v = draft[key]
        if v ~= nil and v ~= value then set(settingKey, math.floor(v + 0.5)) end
        draft[key] = nil
      end,
    }),
    label(tostring(math.floor(shown + 0.5)) .. suffix, 12, "on_surface_variant", { width = 40 }),
  })
end

local function toggle(key, checked, onChange)
  return ui.toggle({ key = key, checked = checked, enabled = busy == nil, onChange = function(v) onChange(v == "true") end })
end

-- ── Sections ──────────────────────────────────────────────────────────────────

local function preview()
  local cells = {}
  local active = T.isActive(status)
  local n = math.max(#status.widths, 3)
  for i = 1, n do
    local w = status.widths[i] or (1 / n)
    local fill = if active and status.colors[i] then status.colors[i] else "surface_container_highest"
    table.insert(cells, ui.box({ key = "cell" .. i, height = 22, flexGrow = math.max(w, 0.02) * 100, radius = 4 * radiusScale, fill = fill }))
  end
  return ui.row({ key = "preview", gap = 3 }, cells)
end

-- Live screen from the daemon (pixel stream), with the sampled zones outlined. Dragging
-- draws a capture box: shown live via `glint draft`, saved with `set box` on release.
local SCREEN_W, SCREEN_MAX_H = 392, 300
local drag = nil -- { ax, ay, bx, by }
local draftAge, draftBusy = 0, false

local function shownOutput()
  local name = if T.isActive(status) and status.output ~= "" then status.output elseif status.setOutput ~= "" then status.setOutput else nil
  for _, o in outputs do
    if name == nil or o.name == name then return o end
  end
  return nil
end

local function sendDraft(text)
  if draftBusy then return end
  draftBusy, draftAge = true, 0
  if not noctalia.runAsync(T.argv(bin, "draft", text), function() draftBusy = false end, 5000) then draftBusy = false end
end

local function screen()
  local o = shownOutput()
  local w, h = 16, 9
  if o then
    local a, b = string.match(o.size, "^(%d+)x(%d+)$")
    if a then w, h = tonumber(a), tonumber(b) end
  end
  local height = math.min(math.floor(SCREEN_W * h / w + 0.5), SCREEN_MAX_H)
  local function at(x, y) return tonumber(x) or 0, tonumber(y) or 0 end
  return ui.pixelStream({
    key = "screen", path = runDir .. "/preview.sock", width = SCREEN_W, height = height, radius = 6 * radiusScale,
    onPointerDown = function(x, y) local ax, ay = at(x, y); drag = { ax, ay, ax, ay } end,
    onPointerMove = function(x, y)
      if not drag then return end
      drag[3], drag[4] = at(x, y)
      local box = T.dragBox(drag[1], drag[2], drag[3], drag[4])
      if box and draftAge >= 100 then sendDraft(box) end
    end,
    onPointerUp = function(x, y)
      if not drag then return end
      drag[3], drag[4] = at(x, y)
      local box = T.dragBox(drag[1], drag[2], drag[3], drag[4])
      drag = nil
      if box then set("box", box) end
    end,
    onPointerCancel = function() drag = nil; noctalia.runAsync(T.argv(bin, "draft", "clear"), function() end, 5000) end,
  })
end

local function stateLine()
  if status.state == "streaming" then
    return tr("line.streaming", { area = status.areaName, output = status.output, fps = string.format("%.0f", status.fps), cpu = string.format("%.1f", status.cpu) })
  elseif status.state == "error" then
    return tr("line.error")
  end
  return tr("state." .. status.state)
end

local function heroCard()
  local active = T.isActive(status)
  local main = ui.button({
    key = "main",
    text = tr(if active then "actions.stop" else "actions.start"),
    glyph = if busy == "toggle" then "loader-2" elseif active then "player-stop" else "player-play",
    variant = if active then "outline" else "primary",
    controlSize = "sm",
    enabled = busy == nil and paired(),
    onClick = function() run("toggle", T.argv(bin, if active then "stop" else "start")) end,
  })
  local identify = ui.button({
    key = "identify",
    glyph = if busy == "identify" then "loader-2" else "focus-2",
    variant = "ghost",
    controlSize = "sm",
    tooltip = tr("actions.identify_tip"),
    enabled = busy == nil and paired() and not active,
    onClick = function() run("identify", T.argv(bin, "identify")) end,
  })
  local err = if message ~= nil then message elseif status.state == "error" and status.message ~= "" then { text = status.message, error = true } else nil
  return card("hero", nil, {
    screen(),
    label(tr(if status.region == "custom" then "screen.custom" elseif status.region == "auto" then "screen.auto" else "screen.band"), 11, "on_surface_variant", { key = "screen-hint", maxLines = 2 }),
    preview(),
    ui.row({ align = "center", gap = 6 }, {
      label(stateLine(), 12, if status.state == "error" then "error" else "on_surface_variant", { flexGrow = 1 }),
      identify,
      main,
    }),
    -- Always present so a message does not push the controls under the pointer.
    label(if err then err.text else "\u{a0}", 11, if err and err.error then "error" else "primary", { key = "message", maxLines = 2 }),
  })
end

local function pairIpTrimmed(): string return (string.gsub(pairIp, "^%s*(.-)%s*$", "%1")) end

local function pair()
  if pairIpTrimmed() == "" then return end
  run("pair", T.argv(bin, "pair", "--ip", pairIpTrimmed()), function() readCatalog() end)
end

local function pairingCard()
  local children = {
    label(tr("pair.body"), 12, "on_surface_variant", { maxLines = 4 }),
    ui.row({ key = "pair-row", gap = 6, align = "center" }, {
      ui.input({
        key = "pair-ip", value = pairIp, placeholder = tr("pair.ip_placeholder"), controlSize = "sm", flexGrow = 1,
        onChange = function(v)
          local wasEmpty = pairIpTrimmed() == ""
          pairIp = v or ""
          if wasEmpty ~= (pairIpTrimmed() == "") then render() end
        end,
        onSubmit = function(v) pairIp = v or pairIp; pair() end,
      }),
      ui.button({
        key = "pair-button", text = tr("pair.button"), glyph = if busy == "pair" then "loader-2" else "plug-connected",
        variant = "primary", controlSize = "sm", enabled = busy == nil and pairIpTrimmed() ~= "", onClick = pair,
      }),
    }),
  }
  if noctalia.fileExists(huectlConfig) then
    table.insert(children, ui.button({
      key = "import", text = tr("pair.import"), glyph = if busy == "import" then "loader-2" else "link",
      variant = "outline", controlSize = "sm", enabled = busy == nil,
      onClick = function() run("import", T.argv(bin, "import-huectl"), function() readCatalog() end) end,
    }))
  end
  return card("pair", tr("pair.title"), children)
end

-- ui.select indexes are 0-based; options are matched by their text first.
local function picked(names: { string }, index: string, text: string?): number?
  for i, n in names do
    if n == text then return i end
  end
  local i = tonumber(index)
  return if i then i + 1 else nil
end

local function sourceCard()
  local areaNames, areaIdx = {}, 0
  for i, a in areas do
    table.insert(areaNames, tr("source.area_entry", { name = a.name, n = a.channels }))
    if a.id == status.setArea or (status.setArea == "" and a.id == status.area) then areaIdx = i end
  end
  local outNames, outIdx = {}, 0
  for i, o in outputs do
    table.insert(outNames, o.name .. "  " .. o.size .. (if o.rotated then "  " .. tr("source.rotated") else ""))
    if o.name == status.setOutput or (status.setOutput == "" and o.name == status.output) then outIdx = i end
  end
  if pinned then
    local hint = { tooltip = tr("source.unpin_to_change"), flexGrow = 1 }
    return card("source", tr("source.title"), {
      field("area", tr("source.area"), label(areaNames[areaIdx] or tr("source.pick"), 12, "on_surface_variant", hint)),
      field("output", tr("source.display"), label(outNames[outIdx] or tr("source.pick"), 12, "on_surface_variant", hint)),
      field("region", tr("source.region"), choices("region", { "band", "auto", "custom" }, status.region, "region", function(v) set("region", v) end)),
      if status.region == "auto" then field("redetect", tr("source.redetect"), slider("redetect", "redetect", 5, 60, 5, status.redetect, " s")) else nil,
    })
  end
  return card("source", tr("source.title"), {
    field("area", tr("source.area"), ui.select({
      key = "area-select", options = areaNames, selectedIndex = if areaIdx > 0 then areaIdx - 1 else nil,
      placeholder = tr("source.pick"), controlSize = "sm", enabled = busy == nil and #areas > 0, flexGrow = 1,
      onChange = function(i, text) local a = areas[picked(areaNames, i, text) or 0]; if a then set("area", a.id) end end,
    })),
    field("output", tr("source.display"), ui.select({
      key = "output-select", options = outNames, selectedIndex = if outIdx > 0 then outIdx - 1 else nil,
      placeholder = tr("source.pick"), controlSize = "sm", enabled = busy == nil and #outputs > 0, flexGrow = 1,
      onChange = function(i, text) local o = outputs[picked(outNames, i, text) or 0]; if o then set("output", o.name) end end,
    })),
    field("region", tr("source.region"), choices("region", { "band", "auto", "custom" }, status.region, "region", function(v) set("region", v) end)),
    if status.region == "auto" then field("redetect", tr("source.redetect"), slider("redetect", "redetect", 5, 60, 5, status.redetect, " s")) else nil,
  })
end

local function lookCard()
  return card("look", tr("look.title"), {
    stacked("intensity", tr("look.intensity"), choices("intensity", T.INTENSITIES, status.intensity, "intensity", function(v) set("intensity", v) end)),
    field("brightness", tr("look.brightness"), slider("brightness", "brightness", 1, 100, 1, status.brightness, "%")),
    field("saturation", tr("look.saturation"), slider("saturation", "saturation", 0, 300, 5, status.saturation, "%")),
    field("mode", tr("look.mode"), choices("mode", { "vivid", "natural" }, status.mode, "mode", function(v) set("mode", v) end)),
    field("bars", tr("look.black_bars"), toggle("bars-toggle", status.blackBars, function(on) set("black_bars", on and "on" or "off") end)),
  })
end

local function layoutCard()
  return card("layout", tr("layout.title"), {
    field("edge", tr("layout.edge"), choices("edge", T.EDGES, status.edge, "edge", function(v) set("edge", v) end)),
    field("depth", tr("layout.depth"), slider("depth", "depth", 5, 60, 1, status.depth, "%")),
    field("widths", tr("layout.widths"), choices("widths", { "coverage", "equal" }, status.widthsMode, "widths", function(v) set("widths", v) end)),
    field("reverse", tr("layout.reverse"), toggle("reverse-toggle", status.reverse, function(on) set("reverse", on and "on" or "off") end)),
    field("channels", tr("layout.channels"), choices("channels", { "each", "single" }, status.channels, "channels", function(v) set("channels", v) end)),
  })
end

local function stopCard()
  return card("stop", nil, {
    field("on-stop", tr("stop.title"), choices("on-stop", T.ON_STOP, status.onStop, "stop", function(v) set("on_stop", v) end)),
  })
end

render = function()
  local header = {
    ui.glyph({ name = "bulb", size = 18, color = "primary" }),
    label(tr("title"), 16, "on_surface", { fontWeight = "bold", flexGrow = 1 }),
    ui.button({ key = "refresh", glyph = "refresh", variant = "ghost", controlSize = "sm", tooltip = tr("actions.refresh"),
      enabled = busy == nil, onClick = function() run("refresh", T.argv(bin, "refresh"), nil, readCatalog) end }),
    ui.button({ key = "pin", glyph = if pinned then "pinned-off" else "pin", variant = "ghost", controlSize = "sm",
      tooltip = tr(if pinned then "actions.unpin" else "actions.pin"), onClick = function()
        -- Swap to the other entry: the persistent one stays open until unpinned.
        local argv = if pinned then { "noctalia", "msg", "panel-open", T.PANEL } else { "noctalia", "msg", "panel-open", T.PINNED, "pinned" }
        noctalia.runAsync(argv, function() end, 5000)
        panel.close()
      end }),
  }
  if closeButton then
    table.insert(header, ui.button({ key = "close", glyph = "x", variant = "ghost", controlSize = "sm", tooltip = tr("actions.close"), onClick = function() panel.close() end }))
  end
  local sections = if paired() then { sourceCard(), lookCard(), layoutCard(), stopCard() } else { pairingCard() }
  panel.render(ui.column({ key = "glint", flexGrow = 1, gap = 8, align = "stretch" }, {
    ui.row({ align = "center", gap = 6 }, header),
    heroCard(),
    ui.scroll({ key = "body", flexGrow = 1, gap = 8, align = "stretch" }, sections),
  }))
end

function onFrameTick(dt)
  draftAge += dt
  sinceRead += dt
  if sinceRead >= POLL_MS then
    sinceRead = 0
    readStatus()
  end
end

function onOpen(context)
  pinned = context == "pinned"
  if pinned then noctalia.state.set("glint.pinned", true) end
  radiusScale = noctalia.getSetting("shell.corner_radius_scale") or 1
  closeButton = noctalia.getSetting("shell.show_close_buttons") ~= false
  message = nil
  draft = {}
  render()
  readStatus()
  -- First open: `refresh` starts the idle daemon, which writes both files.
  if noctalia.fileExists(runDir .. "/catalog") and noctalia.fileExists(runDir .. "/status") then
    readCatalog()
  elseif paired() then
    run("refresh", T.argv(bin, "refresh"), nil, readCatalog)
  end
  panel.setNeedsFrameTick(true)
end

function onClose()
  if pinned then noctalia.state.set("glint.pinned", false) end
  panel.setNeedsFrameTick(false)
end

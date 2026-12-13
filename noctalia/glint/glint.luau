--!strict
-- Pure helpers shared by the widget and the panel: parse the daemon's status and
-- catalog files and build command lines. No host calls, so it runs under plain luau.

local M = {}

M.PANEL = "magnus/glint:panel"
M.PINNED = "magnus/glint:pinned"

export type Status = {
  state: string, message: string, paired: boolean,
  area: string, areaName: string, output: string,
  fps: number, colors: { string }, widths: { number }, cpu: number, captureMs: number,
  setArea: string, setOutput: string, intensity: string,
  brightness: number, saturation: number, gamma: number,
  mode: string, blackBars: boolean, onStop: string,
  edge: string, depth: number, reverse: boolean, widthsMode: string, channels: string,
  region: string, box: { number }, redetect: number,
}

export type AreaEntry = { id: string, name: string, channels: number, status: string }
export type OutputEntry = { name: string, size: string, rotated: boolean }

M.INTENSITIES = { "instant", "subtle", "moderate", "high", "intense" }
M.ON_STOP = { "restore", "leave", "off" }
M.EDGES = { "auto", "bottom", "top" }

local function split(s: string, sep: string): { string }
  local out = {}
  if s == "" then return out end
  for part in string.gmatch(s .. sep, "(.-)" .. sep) do table.insert(out, part) end
  return out
end

function M.parseKv(text: string?): { [string]: string }
  local kv = {}
  for line in string.gmatch(text or "", "[^\n]+") do
    local k, v = string.match(line, "^([%w_]+)=(.*)$")
    if k then kv[k] = v end
  end
  return kv
end

local function num(v: string?, default: number): number
  return tonumber(v or "") or default
end

function M.parseStatus(text: string?): Status
  local kv = M.parseKv(text)
  local colors = {}
  for _, c in split(kv.colors or "", ",") do
    if string.match(c, "^#%x%x%x%x%x%x$") then table.insert(colors, c) end
  end
  local widths = {}
  for _, w in split(kv.widths or "", ",") do table.insert(widths, num(w, 0)) end
  return {
    state = kv.state or "stopped",
    message = kv.message or "",
    paired = kv.paired == "1",
    area = kv.area or "",
    areaName = kv.area_name or "",
    output = kv.output or "",
    fps = num(kv.fps, 0),
    colors = colors,
    widths = widths,
    cpu = num(kv.cpu, 0),
    captureMs = num(kv.capture_ms, 0),
    setArea = kv.set_area or "",
    setOutput = kv.set_output or "",
    intensity = kv.intensity or "high",
    brightness = num(kv.brightness, 100),
    saturation = num(kv.saturation, 130),
    gamma = num(kv.gamma, 100),
    mode = kv.mode or "vivid",
    blackBars = kv.black_bars ~= "off",
    onStop = kv.on_stop or "restore",
    edge = kv.edge or "auto",
    depth = num(kv.depth, 20),
    reverse = kv.reverse == "on",
    widthsMode = kv.widths_mode or "coverage",
    channels = kv.channels or "each",
    region = kv.region or "band",
    box = M.parseBox(kv.box or "") or { 0, 0, 1, 1 },
    redetect = num(kv.redetect, 30),
  }
end

-- "x0,y0,x1,y1" -> four numbers, nil when malformed.
function M.parseBox(text: string): { number }?
  local v = {}
  for part in string.gmatch(text, "[^,]+") do
    local n = tonumber(part)
    if n == nil then return nil end
    table.insert(v, n)
  end
  return if #v == 4 then v else nil
end

-- A drag from (ax, ay) to (bx, by), fractions of the preview, as a box string; nil when
-- smaller than the daemon's 5 % minimum on either side.
function M.dragBox(ax: number, ay: number, bx: number, by: number): string?
  local clamp = function(v) return math.clamp(v, 0, 1) end
  local x0, x1 = clamp(math.min(ax, bx)), clamp(math.max(ax, bx))
  local y0, y1 = clamp(math.min(ay, by)), clamp(math.max(ay, by))
  if x1 - x0 < 0.05 or y1 - y0 < 0.05 then return nil end
  return string.format("%.3f,%.3f,%.3f,%.3f", x0, y0, x1, y1)
end

function M.parseCatalog(text: string?): ({ AreaEntry }, { OutputEntry })
  local areas, outputs = {}, {}
  for line in string.gmatch(text or "", "[^\n]+") do
    local f = split(line, "\t")
    if f[1] == "area" and #f >= 5 then
      table.insert(areas, { id = f[2], name = f[3], channels = num(f[4], 0), status = f[5] })
    elseif f[1] == "output" and #f >= 4 then
      table.insert(outputs, { name = f[2], size = f[3], rotated = f[4] ~= nil and f[4] ~= "normal" })
    end
  end
  return areas, outputs
end

function M.isActive(s: Status): boolean
  return s.state == "streaming" or s.state == "starting" or s.state == "identifying"
end

-- Bar widget presentation: glyph, colour role and the swatches to draw.
function M.widgetView(s: Status): { glyph: string, color: string, swatches: { string } }
  if s.state == "error" then return { glyph = "bulb-off", color = "error", swatches = {} } end
  if s.state == "streaming" then return { glyph = "bulb-filled", color = "primary", swatches = s.colors } end
  if M.isActive(s) then return { glyph = "bulb", color = "primary", swatches = s.colors } end
  return { glyph = "bulb", color = "on_surface", swatches = {} }
end

function M.indexOf(list: { string }, value: string): number
  for i, v in list do
    if v == value then return i end
  end
  return 1
end

-- Brightness after a scroll of `steps` detents (negative = up = brighter), 5 % each.
function M.scrollBrightness(current: number, steps: number): number
  return math.clamp(current - steps * 5, 1, 100)
end

function M.argv(bin: string, ...: string): { string }
  local out = { bin }
  for _, a in { ... } do table.insert(out, a) end
  return out
end

-- Absolute path of the daemon binary, falling back to PATH lookup.
function M.binary(home: string?, exists: (string) -> boolean): string
  local local_ = (home or "") .. "/.local/bin/glint"
  if home and exists(local_) then return local_ end
  return "glint"
end

return M

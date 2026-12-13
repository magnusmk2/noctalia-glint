-- Host stubs for running widget.luau / panel.luau under plain luau. Records UI trees,
-- commands, notifications and file reads so cases can assert on effects.
H = { files = { ["/h/.local/bin/glint"] = "bin" }, state = {}, runs = {}, notices = {}, tree = nil, tooltip = nil, interval = nil, frameTick = false, config = {}, osd = nil, closed = false }

local function node(kind) return function(props, children) return { kind = kind, props = props or {}, children = children or {} } end end
ui = {}
for _, k in { "column", "row", "scroll", "box", "label", "glyph", "button", "select", "slider", "toggle", "input", "spacer", "separator", "pixelStream" } do ui[k] = node(k) end

noctalia = {
  state = {
    get = function(k) return H.state[k] end,
    set = function(k, v) H.state[k] = v end,
    watch = function() end,
  },
  tr = function(key, subst)
    local s = key
    if subst then for k, v in pairs(subst) do s ..= " " .. k .. "=" .. tostring(v) end end
    return s
  end,
  getenv = function(n) return ({ HOME = "/h", XDG_RUNTIME_DIR = "/run/u" })[n] end,
  expandPath = function(p) return (string.gsub(p, "^~", "/h")) end,
  fileExists = function(p) return H.files[p] ~= nil end,
  readFile = function(p) return H.files[p] end,
  readFileAsync = function(p, cb) cb(H.files[p]); return true end,
  runAsync = function(argv, cb, _t) table.insert(H.runs, { argv = argv, cb = cb }); return true end,
  notifyError = function(t, b) table.insert(H.notices, { t, b }) end,
  setUpdateInterval = function(ms) H.interval = ms end,
  togglePanel = function(id) H.toggled = id end,
  getConfig = function(k) return H.config[k] end,
  getSetting = function(k) return ({ ["shell.corner_radius_scale"] = 1, ["shell.show_close_buttons"] = true })[k] end,
  osd = { show = function(icon, value, opts) H.osd = { icon, value, opts } end },
}
barWidget = {
  render = function(t) H.tree = t end,
  setTooltip = function(r) H.tooltip = r end,
}
panel = {
  render = function(t) H.tree = t end,
  close = function() H.closed = true end,
  setNeedsFrameTick = function(on) H.frameTick = on end,
}

-- Depth-first search for a node whose props.key matches.
function find(tree, key)
  if tree == nil then return nil end
  if tree.props and tree.props.key == key then return tree end
  for _, c in tree.children or {} do
    local f = find(c, key)
    if f then return f end
  end
  return nil
end

function lastRun() return H.runs[#H.runs] end
function finish(code, stderr) local r = lastRun(); r.cb({ exitCode = code or 0, stdout = "", stderr = stderr or "" }) end

FAILS = 0
function check(name, cond) if not cond then FAILS += 1; print("FAIL " .. name) end end

STATUS_LIVE = "v=1\nstate=streaming\npaired=1\narea=abc\narea_name=Office\noutput=DP-3\nfps=30\ncolors=#ff0000,#00ff00,#0000ff\nwidths=0.375,0.4375,0.1875\ncpu=1.2\nset_area=abc\nset_output=DP-3\nintensity=high\nbrightness=80\nsaturation=160\nmode=vivid\nblack_bars=on\non_stop=leave\nedge=auto\ndepth=20\nreverse=off\nwidths_mode=coverage\nchannels=each\n"
STATUS_IDLE = "v=1\nstate=idle\npaired=1\nbrightness=80\n"
CATALOG = "v=1\narea\tabc\tOffice\t3\tinactive\narea\tdef\tLounge\t5\tinactive\noutput\tDP-3\t3840x2160\tnormal\noutput\tDP-2\t1440x2560\t90\n"

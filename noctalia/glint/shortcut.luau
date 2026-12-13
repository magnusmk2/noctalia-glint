-- Control Center tile: click toggles sync, right click opens the panel. It has no
-- tick of its own, so it follows the "glint.active" state the bar widget publishes,
-- and reads the status file once on load and after each click.

local T = require("./glint.luau")

local runDir = (noctalia.getenv("XDG_RUNTIME_DIR") or "/tmp") .. "/glint"
local bin = T.binary(noctalia.getenv("HOME"), noctalia.fileExists)
local active = false

local function paint()
  shortcut.setLabel(noctalia.tr("shortcut.label"))
  shortcut.setIcon("bulb-filled", "bulb")
  shortcut.setActive(active)
  shortcut.setEnabled(true)
end

local function readStatus()
  active = T.isActive(T.parseStatus(noctalia.readFile(runDir .. "/status")))
  paint()
end

noctalia.state.watch("glint.active", function(value)
  active = value == true
  paint()
end)

function onClick()
  active = not active -- optimistic; corrected by the widget's next poll
  paint()
  noctalia.runAsync(T.argv(bin, "toggle"), function(result)
    if result.exitCode ~= 0 then
      noctalia.notifyError(noctalia.tr("title"), string.match(result.stderr or "", "glint: ([^\n]*)") or "")
    end
    readStatus()
  end)
end

function onRightClick()
  noctalia.togglePanel(if noctalia.state.get("glint.pinned") then T.PINNED else T.PANEL)
end

readStatus()

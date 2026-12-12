-- Unit tests for tinge.luau. Run: luau tests/tinge_test.luau (from the plugin dir).
local T = require("../tinge")

local failures = 0
local function check(name, cond)
  if not cond then failures += 1; print("FAIL " .. name) end
end

local STATUS = "v=1\nstate=streaming\nmessage=\npaired=1\narea=abc\narea_name=Office\noutput=DP-3\nfps=29.8\n"
  .. "colors=#ff0000,#00ff00,bad,#0000ff\nwidths=0.3750,0.4375,0.1875\ncontent=0,0,1,1\ncapture_ms=8.1\ncpu=1.5\n"
  .. "set_area=abc\nset_output=DP-3\nset_fps=30\nintensity=instant\nbrightness=80\nsaturation=160\ngamma=100\n"
  .. "mode=natural\nblack_bars=off\non_stop=leave\nedge=bottom\ndepth=20\nreverse=on\nwidths_mode=equal\n"

local s = T.parseStatus(STATUS)
check("state", s.state == "streaming" and s.paired and s.areaName == "Office")
check("colors drop invalid", #s.colors == 3 and s.colors[3] == "#0000ff")
check("widths", #s.widths == 3 and math.abs(s.widths[2] - 0.4375) < 1e-6)
check("numbers", s.fps == 29.8 and s.brightness == 80 and s.saturation == 160 and s.cpu == 1.5)
check("settings", s.intensity == "instant" and s.mode == "natural" and not s.blackBars and s.onStop == "leave" and s.reverse and s.widthsMode == "equal")

local empty = T.parseStatus(nil)
check("defaults", empty.state == "stopped" and not empty.paired and #empty.colors == 0 and empty.brightness == 100 and empty.blackBars)
check("garbage", T.parseStatus("nonsense\n=x\nstate").state == "stopped")

local areas, outputs = T.parseCatalog("v=1\narea\tid1\tOffice\t3\tinactive\narea\tbroken\noutput\tDP-3\t3840x2160\tnormal\noutput\tDP-2\t1440x2560\trotated\n")
check("catalog areas", #areas == 1 and areas[1].name == "Office" and areas[1].channels == 3)
check("catalog outputs", #outputs == 2 and not outputs[1].rotated and outputs[2].rotated)

local v = T.widgetView(s)
check("widget live", v.glyph == "bulb-filled" and #v.swatches == 3)
check("widget idle", #T.widgetView(empty).swatches == 0)
local e = T.parseStatus("state=error\nmessage=boom\n")
check("widget error", T.widgetView(e).color == "error" and e.message == "boom")
check("active", T.isActive(T.parseStatus("state=identifying")) and not T.isActive(empty))

check("scroll up brighter", T.scrollBrightness(80, -2) == 90)
check("scroll clamps", T.scrollBrightness(98, -3) == 100 and T.scrollBrightness(3, 4) == 1)
check("indexOf", T.indexOf(T.INTENSITIES, "high") == 4 and T.indexOf(T.INTENSITIES, "x") == 1)
local a = T.argv("tinge", "set", "brightness", "50")
check("argv", #a == 4 and a[1] == "tinge" and a[4] == "50")
check("binary local", T.binary("/h", function(p) return p == "/h/.local/bin/tinge" end) == "/h/.local/bin/tinge")
check("binary path", T.binary("/h", function() return false end) == "tinge")

if failures > 0 then error(failures .. " failure(s)") end
print("tinge_test: all passed")

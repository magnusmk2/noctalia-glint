H.files["/h/.config/glint/bridge.toml"] = "x"
H.files["/run/u/glint/status"] = STATUS_LIVE
H.files["/run/u/glint/catalog"] = CATALOG
onOpen(nil)
check("frame tick on", H.frameTick)
check("no command on open with files present", #H.runs == 0)
check("preview colours", find(H.tree, "cell1").props.fill == "#ff0000")
check("preview widths", find(H.tree, "cell2").props.flexGrow > find(H.tree, "cell1").props.flexGrow)
check("stop button while live", find(H.tree, "main").props.text == "actions.stop")
check("identify disabled while live", find(H.tree, "identify").props.enabled == false)
local areaSel = find(H.tree, "area-select")
check("area options, first selected (0-based)", #areaSel.props.options == 2 and areaSel.props.selectedIndex == 0)
local outSel = find(H.tree, "output-select")
check("rotated display listed and labelled", #outSel.props.options == 2 and string.find(outSel.props.options[2], "source.rotated", 1, true) ~= nil)
check("intensity selected", find(H.tree, "intensity-high").props.selected == true)

areaSel.props.onChange("1", areaSel.props.options[2])
check("area set by id", lastRun().argv[2] == "set" and lastRun().argv[3] == "area" and lastRun().argv[4] == "def")
check("controls disabled while busy", find(H.tree, "intensity-subtle").props.enabled == false)
finish(0)

-- Screen preview: pixel stream sized to the display; a drag draws a box.
local scr = find(H.tree, "screen")
check("screen preview streams from the daemon", scr.props.path == "/run/u/glint/preview.sock")
check("screen keeps the 16:9 shape of DP-3", scr.props.width == 392 and scr.props.height == 221)
local n0 = #H.runs
scr.props.onPointerDown("0.1", "0.2")
scr.props.onPointerMove("0.5", "0.6")
check("no draft before 100 ms", #H.runs == n0)
onFrameTick(120)
find(H.tree, "screen").props.onPointerMove("0.5", "0.6")
check("draft box sent while dragging", lastRun().argv[2] == "draft" and lastRun().argv[3] == "0.100,0.200,0.500,0.600")
lastRun().cb({ exitCode = 0, stdout = "", stderr = "" })
find(H.tree, "screen").props.onPointerUp("0.62", "0.65")
check("release saves the box", lastRun().argv[3] == "box" and lastRun().argv[4] == "0.100,0.200,0.620,0.650")
finish(0)
local n1 = #H.runs
scr = find(H.tree, "screen")
scr.props.onPointerDown("0.3", "0.3")
scr.props.onPointerUp("0.32", "0.5")
check("a tiny drag saves nothing", #H.runs == n1)
find(H.tree, "region-auto").props.onClick()
check("region auto", lastRun().argv[3] == "region" and lastRun().argv[4] == "auto")
finish(0)
check("no redetect slider outside auto", find(H.tree, "redetect-slider") == nil)
H.files["/run/u/glint/status"] = STATUS_LIVE .. "region=auto\nredetect=45\n"
onFrameTick(300)
local rd = find(H.tree, "redetect-slider")
check("redetect slider in auto", rd ~= nil and rd.props.value == 45)
rd.props.onChange("60")
rd.props.onDragEnd()
check("redetect set on release", lastRun().argv[3] == "redetect" and lastRun().argv[4] == "60")
finish(0)
H.files["/run/u/glint/status"] = STATUS_LIVE
onFrameTick(300)
check("drag box helper clamps and orders", T.dragBox(0.9, 1.2, 0.2, 0.5) == "0.200,0.500,0.900,1.000")
check("box parser", T.parseBox("0.1,0.2,0.3,0.4")[4] == 0.4 and T.parseBox("0.1,x") == nil)

-- Slider: drag shows a draft value; only the release sends one command.
local sl = find(H.tree, "brightness-slider")
sl.props.onChange("63.4")
check("draft shown", find(H.tree, "brightness-slider").props.value == 63.4)
local before = #H.runs
find(H.tree, "brightness-slider").props.onDragEnd()
check("one set on release", #H.runs == before + 1 and lastRun().argv[4] == "63")
finish(0)

find(H.tree, "intensity-subtle").props.onClick()
check("intensity set", lastRun().argv[3] == "intensity" and lastRun().argv[4] == "subtle")
finish(0)
local n = #H.runs
find(H.tree, "intensity-high").props.onClick()
check("same choice sends nothing", #H.runs == n)

-- Every remaining control sends exactly its own setting.
check("current display selected (0-based)", find(H.tree, "output-select").props.selectedIndex == 0)
find(H.tree, "output-select").props.onChange("1", find(H.tree, "output-select").props.options[2])
check("output set to the rotated display", lastRun().argv[3] == "output" and lastRun().argv[4] == "DP-2")
finish(0)
find(H.tree, "output-select").props.onChange("0", nil)
check("index alone is read as 0-based", lastRun().argv[4] == "DP-3")
finish(0)
find(H.tree, "saturation-slider").props.onChange("200")
find(H.tree, "saturation-slider").props.onDragEnd()
check("saturation set on release", lastRun().argv[3] == "saturation" and lastRun().argv[4] == "200")
finish(0)
find(H.tree, "depth-slider").props.onChange("35.2")
find(H.tree, "depth-slider").props.onDragEnd()
check("depth set on release", lastRun().argv[3] == "depth" and lastRun().argv[4] == "35")
finish(0)
for _, c in { { "mode-natural", "mode", "natural" }, { "edge-top", "edge", "top" }, { "widths-equal", "widths", "equal" }, { "channels-single", "channels", "single" } } do
  find(H.tree, c[1]).props.onClick()
  check(c[1] .. " sets " .. c[2], lastRun().argv[3] == c[2] and lastRun().argv[4] == c[3])
  finish(0)
end
check("channels choice shows the current mode", find(H.tree, "channels-each").props.selected == true)
find(H.tree, "reverse-toggle").props.onChange("true")
check("reverse on", lastRun().argv[3] == "reverse" and lastRun().argv[4] == "on")
finish(0)
find(H.tree, "identify").props.onClick()
check("identify runs", lastRun().argv[2] == "identify")
finish(0)
find(H.tree, "refresh").props.onClick()
check("refresh runs", lastRun().argv[2] == "refresh")
finish(0)

find(H.tree, "bars-toggle").props.onChange("false")
check("black bars off", lastRun().argv[3] == "black_bars" and lastRun().argv[4] == "off")
finish(0)
find(H.tree, "on-stop-restore").props.onClick()
check("on_stop restore", lastRun().argv[3] == "on_stop" and lastRun().argv[4] == "restore")
finish(1, "glint: saved live but not to disk: denied\n")
check("error message shown", find(H.tree, "message").props.text == "saved live but not to disk: denied")

find(H.tree, "main").props.onClick()
check("stop runs stop", lastRun().argv[2] == "stop")
finish(0)

H.files["/run/u/glint/status"] = STATUS_IDLE
onFrameTick(300)
check("start when idle", find(H.tree, "main").props.text == "actions.start" and find(H.tree, "main").props.enabled)
check("idle preview neutral", find(H.tree, "cell1").props.fill == "surface_container_highest")

-- Not paired: only the pairing card, with Lumen import when its config exists.
H.files["/h/.config/glint/bridge.toml"] = nil
H.files["/run/u/glint/status"] = "v=1\nstate=idle\npaired=0\n"
H.files["/h/.config/huectl/config.json"] = "{}"
onFrameTick(300)
check("pairing card", find(H.tree, "pair") ~= nil and find(H.tree, "look") == nil)
check("start disabled unpaired", find(H.tree, "main").props.enabled == false)
check("pair button disabled while the address is empty", find(H.tree, "pair-button").props.enabled == false)
find(H.tree, "pair-ip").props.onChange("192.0.2.10")
check("pair button enabled after typing", find(H.tree, "pair-button").props.enabled == true)
find(H.tree, "pair-ip").props.onSubmit("192.0.2.10")
check("enter pairs by IP", lastRun().argv[2] == "pair" and lastRun().argv[3] == "--ip" and lastRun().argv[4] == "192.0.2.10")
finish(0)
find(H.tree, "import").props.onClick()
check("import runs", lastRun().argv[2] == "import-huectl")
finish(0)

-- First open without daemon files runs refresh, which starts the daemon.
H.files["/h/.config/glint/bridge.toml"] = "x"
H.files["/run/u/glint/status"] = nil
H.files["/run/u/glint/catalog"] = nil
onOpen(nil)
check("refresh on first open", lastRun().argv[2] == "refresh")
finish(0)
onClose()
check("frame tick off", not H.frameTick)
find(H.tree, "close").props.onClick()
check("close button", H.closed)

-- A failed refresh (bridge down) still re-reads the catalog: displays come from Wayland.
H.files["/run/u/glint/catalog"] = nil
H.files["/run/u/glint/status"] = nil
onOpen(nil)
H.files["/run/u/glint/catalog"] = "v=1\noutput\tHEADLESS-1\t1600x1000\tnormal\n"
finish(1, "glint: bridge unreachable\n")
check("catalog read after failed refresh", #find(H.tree, "output-select").props.options == 1)
check("refresh error shown", find(H.tree, "message").props.text == "bridge unreachable")

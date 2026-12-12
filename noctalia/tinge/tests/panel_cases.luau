H.files["/h/.config/tinge/bridge.toml"] = "x"
H.files["/run/u/tinge/status"] = STATUS_LIVE
H.files["/run/u/tinge/catalog"] = CATALOG
onOpen(nil)
check("frame tick on", H.frameTick)
check("no command on open with files present", #H.runs == 0)
check("preview colours", find(H.tree, "cell1").props.fill == "#ff0000")
check("preview widths", find(H.tree, "cell2").props.flexGrow > find(H.tree, "cell1").props.flexGrow)
check("stop button while live", find(H.tree, "main").props.text == "actions.stop")
check("identify disabled while live", find(H.tree, "identify").props.enabled == false)
local areaSel = find(H.tree, "area-select")
check("area options", #areaSel.props.options == 2 and areaSel.props.selectedIndex == 1)
local outSel = find(H.tree, "output-select")
check("rotated display hidden", #outSel.props.options == 1)
check("intensity selected", find(H.tree, "intensity-high").props.selected == true)

areaSel.props.onChange("2", "Lounge")
check("area set by id", lastRun().argv[2] == "set" and lastRun().argv[3] == "area" and lastRun().argv[4] == "def")
check("controls disabled while busy", find(H.tree, "intensity-subtle").props.enabled == false)
finish(0)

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

find(H.tree, "bars-toggle").props.onChange("false")
check("black bars off", lastRun().argv[3] == "black_bars" and lastRun().argv[4] == "off")
finish(0)
find(H.tree, "on-stop-restore").props.onClick()
check("on_stop restore", lastRun().argv[3] == "on_stop" and lastRun().argv[4] == "restore")
finish(1, "tinge: saved live but not to disk: denied\n")
check("error message shown", find(H.tree, "message").props.text == "saved live but not to disk: denied")

find(H.tree, "main").props.onClick()
check("stop runs stop", lastRun().argv[2] == "stop")
finish(0)

H.files["/run/u/tinge/status"] = STATUS_IDLE
onFrameTick(300)
check("start when idle", find(H.tree, "main").props.text == "actions.start" and find(H.tree, "main").props.enabled)
check("idle preview neutral", find(H.tree, "cell1").props.fill == "surface_container_highest")

-- Not paired: only the pairing card, with Lumen import when its config exists.
H.files["/h/.config/tinge/bridge.toml"] = nil
H.files["/run/u/tinge/status"] = "v=1\nstate=idle\npaired=0\n"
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
H.files["/h/.config/tinge/bridge.toml"] = "x"
H.files["/run/u/tinge/status"] = nil
H.files["/run/u/tinge/catalog"] = nil
onOpen(nil)
check("refresh on first open", lastRun().argv[2] == "refresh")
finish(0)
onClose()
check("frame tick off", not H.frameTick)
find(H.tree, "close").props.onClick()
check("close button", H.closed)

-- A failed refresh (bridge down) still re-reads the catalog: displays come from Wayland.
H.files["/run/u/tinge/catalog"] = nil
H.files["/run/u/tinge/status"] = nil
onOpen(nil)
H.files["/run/u/tinge/catalog"] = "v=1\noutput\tHEADLESS-1\t1600x1000\tnormal\n"
finish(1, "tinge: bridge unreachable\n")
check("catalog read after failed refresh", #find(H.tree, "output-select").props.options == 1)
check("refresh error shown", find(H.tree, "message").props.text == "bridge unreachable")

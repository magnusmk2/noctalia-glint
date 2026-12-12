H.files["/run/u/tinge/status"] = STATUS_LIVE
update()
check("polls live fast", H.interval == 250)
check("publishes active for the Control Center tile", H.state["tinge.active"] == true)
check("three swatches", find(H.tree, "sw3") ~= nil and find(H.tree, "sw3").props.fill == "#0000ff")
check("tooltip has area", H.tooltip[2].value == "Office")

onClick()
check("click toggles panel", H.toggled == "magnus/tinge:panel")

onRightClick()
check("right click toggles sync", lastRun().argv[2] == "toggle" and lastRun().argv[1] == "/h/.local/bin/tinge")
onRightClick()
check("no double toggle while busy", #H.runs == 1)
finish(0)

-- Scroll up twice quickly: first sends 85, the second waits and then sends 90.
onScroll("vertical", -1, true)
check("osd shown", H.osd[2] == "85%")
check("sends 85", lastRun().argv[3] == "brightness" and lastRun().argv[4] == "85")
onScroll("vertical", -1, false)
check("coalesces while busy", #H.runs == 2 and H.osd[2] == "90%")
finish(0)
check("then sends 90", #H.runs == 3 and lastRun().argv[4] == "90")
finish(0)
onScroll("horizontal", 1, true)
check("ignores horizontal", #H.runs == 3)

-- Errors surface as a notification with the daemon's message.
onRightClick()
finish(1, "tinge: Office is already streaming from another app\n")
check("error notified", H.notices[#H.notices][2] == "Office is already streaming from another app")

H.files["/run/u/tinge/status"] = STATUS_IDLE
update()
check("idle polls slow", H.interval == 2000 and find(H.tree, "sw1") == nil)
check("publishes inactive for the Control Center tile", H.state["tinge.active"] == false)

H.files["/run/u/tinge/status"] = nil
update()
check("missing file is safe", H.interval == 2000)

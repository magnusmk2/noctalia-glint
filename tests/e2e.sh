#!/bin/bash
# End-to-end test, no network: the real glint daemon captures a headless Sway output
# showing known test patterns and streams to a fake bridge that decodes every HueStream
# packet and records light writes. Checks effects at the bridge, not the UI.
#
#   dev/run.sh sh -c 'cargo build --release --bin glint --example fakebridge --example pattern \
#     && cp /target/release/glint /target/release/examples/{fakebridge,pattern} /src/dist/'
#   tests/e2e.sh
. "$(dirname "$0")/lib.sh"

# ── Pairing ────────────────────────────────────────────────────────────────
bridge
out=$(t start 2>&1); check "start refused before pairing" grep -q "not paired" <<<"$out"
out=$(t pair --ip 127.0.0.1 2>&1); check "pair reports the link button" grep -q "link button" <<<"$out"
bridge --link
check "pair succeeds with the link button" t pair --ip 127.0.0.1
check "credentials are mode 600" [ "$($U stat -c %a $CFG/bridge.toml)" = 600 ]
check "certificate pinned at pairing" $U grep -q "$(fb cert)" $CFG/bridge.toml
t refresh >/dev/null
t set brightness 77 >/dev/null
$U sed -i 's/^brightness = .*/brightness = 64/' $CFG/config.toml
t pair --ip 127.0.0.1 >/dev/null
check "pairing tells a running daemon (status paired)" [ "$(st paired)" = 1 ]
check "settings written outside the daemon are reloaded" [ "$(st brightness)" = 64 ]
t set brightness 100 >/dev/null

# ── Sync: mapping and colours ──────────────────────────────────────────────
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff
for kv in "edge bottom" "depth 20" "intensity instant" "saturation 100" "gamma 100" "mode natural" "on_stop leave" "black_bars on"; do t set $kv >/dev/null; done
t start >/dev/null
check "sync reaches streaming" wait_state streaming
sleep 2
check "bridge area active while syncing" [ "$(fb status)" = active ]
check "packets arrive" [ "$(fb packets)" -gt 40 ]
check "no malformed or early packets" [ "$(fb bad)" = 0 ]
check "widths follow reported coverage" [ "$(st widths)" = "0.3750,0.4375,0.1875" ]
expect_chan "left channel (2) is red" 2 255 0 0
expect_chan "centre channel (1) is green" 1 0 255 0
expect_chan "right channel (0) is blue" 0 0 0 255
check "status shows live colours" grep -q "#ff0000" <<<"$(st colors)"

# ── Live settings ──────────────────────────────────────────────────────────
pid=$($U pgrep -x glint)
t set brightness 50 >/dev/null; sleep 1
c=$(chan 2); set -- $c
check "brightness 50 dims output live" test "${1:-255}" -lt 220 -a "${1:-0}" -gt 60
t set brightness 100 >/dev/null
t set reverse on >/dev/null; sleep 1
expect_chan "reverse puts channel 0 on the left" 0 255 0 0
t set reverse off >/dev/null
check "settings applied without restarting" test "$($U pgrep -x glint)" = "$pid" -a "$(st state)" = streaming

# ── Black bars ─────────────────────────────────────────────────────────────
bg 0.2 0.375:ff0000 0.8125:00ff00 1:0000ff
sleep 2
expect_chan "band moves inside the letterboxed picture" 2 255 0 0
t set black_bars off >/dev/null; sleep 1
expect_chan "without detection the band samples the black bar" 2 0 0 0
t set black_bars on >/dev/null

# ── Every remaining option, checked by its effect at the bridge ────────────
STRIPES="0.375:ff0000 0.8125:00ff00 1:0000ff"
bg 0 $STRIPES
rgb() { chan "$1"; }
# max |a-b| over components of two "r g b" strings
same() { set -- $1 $2; [ $(( ($1-$4)*($1-$4) <= 9 && ($2-$5)*($2-$5) <= 9 && ($3-$6)*($3-$6) <= 9 )) = 1 ]; }

t set widths equal >/dev/null; sleep 1
check "widths equal splits the band evenly" [ "$(st widths)" = "0.3333,0.3333,0.3333" ]
t set widths coverage >/dev/null

t set channels single >/dev/null; sleep 1
check "status reports channels=single" [ "$(st channels)" = single ]
check "single colour: left and right channel get the same colour" same "$(rgb 2)" "$(rgb 0)"
check "single colour: centre channel too" same "$(rgb 1)" "$(rgb 0)"
set -- $(rgb 1)
check "single colour mixes the whole band (red, green and blue all present)" test "$1" -gt 60 -a "$2" -gt 60 -a "$3" -gt 40
t set channels each >/dev/null; sleep 1
expect_chan "channels each restores per-channel colours" 2 255 0 0
out=$(t set channels both 2>&1); check "invalid channels value is refused" grep -q "not each or single" <<<"$out"

t set saturation 0 >/dev/null; sleep 1
set -- $(rgb 2)
check "saturation 0 turns output grey" test $(( ($1-$2)*($1-$2) < 100 && ($2-$3)*($2-$3) < 100 )) = 1
t set saturation 100 >/dev/null

bg 0 0.375:808080 0.8125:00ff00 1:0000ff
set -- $(rgb 2); g100=$1
t set gamma 200 >/dev/null; sleep 1
set -- $(rgb 2); g200=$1
check "gamma 200 darkens mid-tones ($g100 -> $g200)" test "$g200" -lt $((g100 - 20))
t set gamma 100 >/dev/null

bg 0 0.1875:ff0000 0.375:808080 0.8125:00ff00 1:0000ff
set -- $(rgb 2); nat=$(( $1 - $2 ))
t set mode vivid >/dev/null; sleep 1
set -- $(rgb 2); viv=$(( $1 - $2 ))
check "vivid mode favours the saturated colour (red-green $nat -> $viv)" test "$viv" -gt $((nat + 20))
t set mode natural >/dev/null

bg 0 top=0.2:ffff00 $STRIPES
expect_chan "edge bottom samples the bottom band" 2 255 0 0
t set edge top >/dev/null; sleep 1
expect_chan "edge top samples the top band" 2 255 255 0
t set edge auto >/dev/null; sleep 1
expect_chan "edge auto picks bottom for lights below the screen" 2 255 0 0

bg 0 bottom=0.1:ffffff $STRIPES
t set depth 10 >/dev/null; sleep 1
expect_chan "depth 10 samples only the bottom 10%" 2 255 255 255
t set depth 20 >/dev/null; sleep 1
set -- $(rgb 2)
check "depth 20 also takes in the picture above" test "$1" -gt 200 -a "$2" -lt 230
bg 0 $STRIPES

t set fps 15 >/dev/null; sleep 2.5
check "fps 15 applies live (measured $(st fps))" awk -v f="$(st fps)" 'BEGIN { exit !(f > 11 && f < 17) }'
t set fps 30 >/dev/null; sleep 2.5
check "fps 30 applies live (measured $(st fps))" awk -v f="$(st fps)" 'BEGIN { exit !(f > 24 && f < 33) }'

# Smoothing: time until the left channel settles on a new colour.
settle() {
  $U sh -c 'systemctl --user stop pattern 2>/dev/null; systemctl --user reset-failed pattern 2>/dev/null'
  $U systemd-run -q --user --unit=pattern -E WAYLAND_DISPLAY=wayland-1 /dist/pattern 0 1:0000ff
  $U sh -c 'start=$(date +%s%N); for i in $(seq 100); do l=$(grep "^last=" /tmp/fb.stats | cut -d= -f2- | tr " " "\n" | grep "^2:" | cut -d: -f2); r=${l%%,*}; b=${l##*,}; if [ "$r" -lt 20 ] && [ "$b" -gt 230 ]; then echo $(( ($(date +%s%N) - start) / 1000000 )); exit; fi; sleep 0.05; done; echo 99999'
}
unsettle() { bg 0 $STRIPES; }
t set intensity instant >/dev/null; sleep 0.5
fast=$(settle); unsettle
t set intensity subtle >/dev/null; sleep 0.5
slow=$(settle); unsettle
t set intensity instant >/dev/null
check "instant follows a cut quickly (${fast} ms)" test "$fast" -lt 800
check "subtle smooths: settles later than instant (${slow} ms vs ${fast} ms)" test "$slow" -gt $((fast + 250)) -a "$slow" -lt 99999

# Rotated outputs: the pattern is drawn as displayed; channels must still map left to right.
for tf in 90 180 270 flipped flipped-90 flipped-180 flipped-270; do
  sw -q output HEADLESS-1 transform $tf
  bg 0 top=0.5:ffffff $STRIPES; sleep 0.5
  check "transform $tf is really applied" grep -q "\"transform\": \"$tf\"" <<<"$(sw -t get_outputs)"
  ok_all=1
  for spec in "2 255 0 0" "1 0 255 0" "0 0 0 255"; do set -- $spec; c=$(rgb $1); near $2 $3 $4 $c || ok_all=0; done
  check "transform $tf: bottom band still red, green, blue left to right" [ $ok_all = 1 ]
done
sw -q output HEADLESS-1 transform normal
bg 0 $STRIPES
out=$(t probe HEADLESS-1 2>&1)
check "probe samples each channel region of a named display" grep -q "sample channel 2 .* -> #ff0000" <<<"$out"

# Outputs: switch live to a second display, then lose it.
sw -q create_output; sleep 1
t set output HEADLESS-2 >/dev/null; sleep 1.5
check "output switches live to a display plugged in after sync started" [ "$(st output)" = HEADLESS-2 ]
set -- $(rgb 2)
check "a different display gives different colours" test ! "$1 $2 $3" = "255 0 0"
t set output HEADLESS-1 >/dev/null; sleep 1.5
expect_chan "switching back restores the picture" 2 255 0 0
t set output HEADLESS-9 >/dev/null; sleep 1
check "an unknown display is reported and sync carries on" test "$(st state)" = streaming -a "$(st output)" = HEADLESS-1
check "the report names the display" grep -q "HEADLESS-9 not found" <<<"$(st message)"
t set output HEADLESS-1 >/dev/null
t refresh >/dev/null
cat_=$($U cat /run/user/1000/glint/catalog)
check "catalog lists both areas" grep -q "Bulb corner" <<<"$cat_"
check "catalog lists every display with its transform" grep -q $'output\tHEADLESS-2\t' <<<"$cat_"

# Areas: switch live, deleted area.
AREA2=00000000-0000-4000-8000-0000000000ab
t set area $AREA2 >/dev/null
check "area switch restarts on the new area" wait_state streaming
sleep 1
check "packets now go to the second area" [ "$(fb last_area)" = $AREA2 ]
check "the first area was released" [ "$(fb status)" = inactive ]
set -- $(rgb 0)
check "single-channel area samples the box around its light (mostly green: $1 $2 $3)" test "$2" -gt 200 -a "$2" -gt $(( $1 * 2 )) -a "$3" -lt 30
t set area 00000000-0000-4000-8000-0000000000aa >/dev/null; wait_state streaming; sleep 1
check "switching back releases the second area" [ "$(fb status2)" = inactive ]
t stop >/dev/null; wait_state idle
t set area 00000000-0000-4000-8000-0000000000ff >/dev/null
t start >/dev/null; wait_state error
check "a deleted area is reported" grep -q "no longer exists" <<<"$(st message)"
t set area 00000000-0000-4000-8000-0000000000aa >/dev/null

# Capture failure: the chosen display disappears.
t set output HEADLESS-2 >/dev/null
t start >/dev/null; wait_state streaming
sw -q output HEADLESS-2 unplug
for _ in $(seq 75); do [ "$(st state)" = error ] && break; sleep 0.2; done
check "a lost display stops sync with an error" grep -q -i "capture\|display" <<<"$(st message)"
check "and releases the area" [ "$(fb status)" = inactive ]
t stop >/dev/null
check "stop clears the error back to idle" test "$(st state)" = idle -a -z "$(st message)"
t set output HEADLESS-1 >/dev/null

# ── Panel preview (pixel stream) ───────────────────────────────────────────
$U mkdir -p /tmp/s && podman cp "$D/container/stream.py" $CT:/tmp/s/stream.py
pv() { $U python3 /tmp/s/stream.py /run/user/1000/glint/preview.sock "$@"; }
t refresh >/dev/null
out=$(pv 0.2,0.5 0.9,0.5)
check "idle preview: frame fits 480 px with the display's shape" grep -q "^480 300 " <<<"$out"
check "idle preview shows the screen (red stripe)" grep -q "^0.2,0.5 255 0 0" <<<"$out"
check "preview is paced to at most 4 fps" test "$(head -1 <<<"$out" | cut -d' ' -f3)" -ge 200
t set region band >/dev/null; t set edge bottom >/dev/null; t set depth 20 >/dev/null
t start >/dev/null; wait_state streaming; sleep 1
out=$(pv 0.2,0.7967 0.2,0.5)
# The band (y 0.8..1) is outlined in its live colour inside a 1 px dark edge.
check "live preview outlines the sampled band" grep -q "^0.2,0.7967 0 0 0" <<<"$out"
check "inside the band the picture is untouched" grep -q "^0.2,0.5 255 0 0" <<<"$out"
t draft 0.1,0.1,0.5,0.5 >/dev/null
out=$(pv 0.3,0.103)
check "a draft box is drawn in the preview" grep -q "^0.3,0.103 255 210 0" <<<"$out"
out=$(t draft 0.1,0.1 2>&1); check "a malformed draft is refused" grep -q "four numbers" <<<"$out"
t stop >/dev/null; wait_state idle

# ── Capture region: Auto and a custom box ──────────────────────────────────
# A noisy "video" (mean ~#40a0e0) in a box over the stripes; Auto must find the box.
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff video=0.25,0.2,0.65,0.6:40a0e0
close() { awk -v a="$1" -v b="$2" 'BEGIN{split(a,x,",");split(b,y,",");for(i=1;i<=4;i++){d=x[i]-y[i];if(d<0)d=-d;if(d>0.03)exit 1}}'; }
t set channels each >/dev/null; t set depth 20 >/dev/null; t set edge bottom >/dev/null
t set region auto >/dev/null
t start >/dev/null; wait_state streaming
for _ in $(seq 75); do close "$(st content)" 0.25,0.2,0.65,0.6 && break; sleep 0.2; done
check "auto finds the moving picture" close "$(st content)" 0.25,0.2,0.65,0.6
check "auto status reports the region" test "$(st region)" = auto
sleep 1
for c in 0 1 2; do expect_chan "auto samples the picture, channel $c" $c 64 160 224; done
# Hyprland says a window is fullscreen (fake IPC socket): the whole display is the picture.
podman cp "$D/container/fakehypr.py" $CT:/tmp/s/fakehypr.py
res=${RES:-1600x1000}; $U systemd-run -q --user --unit=fakehypr python3 /tmp/s/fakehypr.py ${res%x*} ${res#*x}
$U sh -c 'echo 2 > /tmp/hypr.fs'
for _ in $(seq 25); do close "$(st content)" 0,0,1,1 && break; sleep 0.2; done
check "a fullscreen window makes auto use the whole display" close "$(st content)" 0,0,1,1
bg 0.2 0.375:ff0000 0.8125:00ff00 1:0000ff
for _ in $(seq 40); do close "$(st content)" 0,0.2,1,0.8 && break; sleep 0.2; done
check "fullscreen auto still trims black bars" close "$(st content)" 0,0.2,1,0.8
$U sh -c 'echo 0 > /tmp/hypr.fs'
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff video=0.25,0.2,0.65,0.6:40a0e0
for _ in $(seq 75); do close "$(st content)" 0.25,0.2,0.65,0.6 && break; sleep 0.2; done
check "leaving fullscreen goes back to finding the picture" close "$(st content)" 0.25,0.2,0.65,0.6
$U systemctl --user stop fakehypr
# Nothing moving for the redetect time (plus the ~8 s motion memory): the whole display.
t set redetect 5 >/dev/null
check "status reports redetect" test "$(st redetect)" = 5
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff
for _ in $(seq 100); do close "$(st content)" 0,0,1,1 && break; sleep 0.2; done
check "nothing moving falls back to the whole display" close "$(st content)" 0,0,1,1
t set redetect 30 >/dev/null
t set box 0,0,0.375,1 >/dev/null; sleep 1
check "a custom box switches the region" test "$(st region)" = custom -a "$(st box)" = 0.000,0.000,0.375,1.000
check "the band follows the box" close "$(st content)" 0,0,0.375,1
for c in 0 1 2; do expect_chan "custom box samples inside it, channel $c" $c 255 0 0; done
out=$(t set box 0.1,0.1,0.11,0.9 2>&1); check "a tiny box is refused" grep -q "at least 5" <<<"$out"
t set region band >/dev/null; sleep 1
check "band samples the whole display again" close "$(st content)" 0,0,1,1
t stop >/dev/null; wait_state idle
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff

# ── Stop behaviours ────────────────────────────────────────────────────────
t stop >/dev/null
check "stop returns to idle" wait_state idle
check "stop releases the area" test "$(fb status)" = inactive -a "$(fb stops)" -ge 1
check "on_stop leave writes no light state" [ "$(fb light_puts)" = 0 ]
bg 0 0.375:ff0000 0.8125:00ff00 1:0000ff
t set on_stop restore >/dev/null; t start >/dev/null; wait_state streaming; sleep 1; t stop >/dev/null; wait_state idle
check "on_stop restore puts the saved state back" test "$(fb light_puts)" = 1
check "restored state is the one saved before streaming" sh -c "$U grep -q '\"brightness\":42' $ST"
t set on_stop off >/dev/null; t start >/dev/null; wait_state streaming; sleep 1; t stop >/dev/null; wait_state idle
check "on_stop off turns the lights off" sh -c "$U grep '^last_light_put=' $ST | grep -q '\"on\":false'"
t set on_stop leave >/dev/null

# ── Identify and resume ────────────────────────────────────────────────────
t start >/dev/null; wait_state streaming
t identify >/dev/null
check "identify interrupts a running sync" wait_state identifying
check "sync resumes after identify" wait_state streaming
t identify >/dev/null; wait_state identifying; t stop >/dev/null; sleep 4
check "stop during identify cancels the resume" [ "$(st state)" = idle ]

# ── Refusals and SIGTERM ───────────────────────────────────────────────────
bridge --active
t start >/dev/null; wait_state error
check "a changed bridge certificate is refused" grep -q "certificate changed" <<<"$(st message)"
unpin
t start >/dev/null; wait_state error
check "an area in use elsewhere is refused" grep -q "already streaming" <<<"$(st message)"
check "a refused start does not take the area" [ "$(fb starts)" = 0 ]
bridge
t start >/dev/null; wait_state streaming
stops=$(fb stops)
$U systemctl --user stop glint.service; sleep 0.5
check "SIGTERM releases the area" test "$(fb status)" = inactive -a "$(fb stops)" -gt "$stops"
check "socket removed on exit" sh -c "! $U test -e /run/user/1000/glint/control.sock"

# ── Import, quit ───────────────────────────────────────────────────────────
$U sh -c 'cat > /tmp/huectl.json <<X
{"bridge_ip": "127.0.0.1", "app_key": "test-app-key", "client_key": "00112233445566778899aabbccddeeff",
 "sync_saturation": 1.6, "sync_fps": 24, "sync_output": "HEADLESS-1"}
X'
t refresh >/dev/null
t import-huectl /tmp/huectl.json >/dev/null
check "import-huectl carries settings into a running daemon" test "$(st saturation)" = 160 -a "$(st set_fps)" = 24
check "imported credentials are private" [ "$($U stat -c %a $CFG/bridge.toml)" = 600 ]
t start >/dev/null; wait_state streaming
t quit >/dev/null; sleep 1
check "quit stops sync and exits" sh -c "! $U pgrep -x glint"
check "quit releases the area" [ "$(fb status)" = inactive ]

podman rm -f $CT >/dev/null
echo "e2e: $pass passed, $fail failed"
[ "$fail" = 0 ]

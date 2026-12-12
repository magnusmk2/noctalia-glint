#!/bin/bash
# End-to-end test, no network: the real glint daemon captures a headless Sway output
# showing known test patterns and streams to a fake bridge that decodes every HueStream
# packet and records light writes. Checks effects at the bridge, not the UI.
#
#   dev/run.sh sh -c 'cargo build --release --bin glint --example fakebridge --example pattern \
#     && cp /target/release/glint /target/release/examples/{fakebridge,pattern} /src/dist/'
#   tests/e2e.sh
set -u
D=$(cd "$(dirname "$0")" && pwd)
R=$(cd "$D/.." && pwd)
export CT=glint-e2e
U=$D/container/u.sh
pass=0 fail=0
ok() { echo "PASS $1"; pass=$((pass + 1)); }
bad() { echo "FAIL $1${2:+ ($2)}"; fail=$((fail + 1)); }
check() { local n=$1; shift; if "$@"; then ok "$n"; else bad "$n"; fi; }

for f in glint fakebridge pattern; do [ -x "$R/dist/$f" ] || { echo "missing dist/$f (see header)"; exit 1; }; done

# ── Container: user manager and headless Sway (no Noctalia needed) ─────────
podman rm -f $CT >/dev/null 2>&1 || true
podman run -d --name $CT --systemd=always --network=none -v "$R/dist":/dist:ro,Z glint-click-test >/dev/null || exit 1
podman exec $CT systemctl is-system-running --wait >/dev/null 2>&1 || true
podman exec $CT sh -c 'mkdir -p /run/user/1000 && chown tester:tester /run/user/1000 && chmod 700 /run/user/1000'
for _ in 1 2 3; do
  podman exec $CT sh -c 'systemctl reset-failed tester-manager 2>/dev/null; rm -rf /run/user/1000/systemd'
  podman exec $CT systemd-run -q --unit=tester-manager -p User=tester -p Delegate=yes -p Type=notify -p NotifyAccess=all -E XDG_RUNTIME_DIR=/run/user/1000 /usr/lib/systemd/systemd --user 2>/dev/null && break
  sleep 1
done
sleep 1
$U sh -c 'mkdir -p ~/.config/sway ~/.config/systemd/user && printf "output HEADLESS-1 resolution 1600x1000\n" > ~/.config/sway/config'
$U systemd-run -q --user --unit=sway -E WLR_BACKENDS=headless -E WLR_RENDERER=pixman -E WLR_LIBINPUT_NO_DEVICES=1 sway
for _ in $(seq 20); do $U test -S /run/user/1000/wayland-1 && break; sleep 0.5; done
# The CLI starts glint.service on demand; this test unit points it at the fake bridge.
$U sh -c 'cat > ~/.config/systemd/user/glint.service <<EOF
[Service]
Environment=GLINT_BRIDGE_PORT=8443 GLINT_DTLS_PORT=2100 WAYLAND_DISPLAY=wayland-1
ExecStart=/dist/glint daemon
EOF
systemctl --user daemon-reload'

T=/dist/glint ST=/tmp/fb.stats CFG=/home/tester/.config/glint
TE="env GLINT_BRIDGE_PORT=8443 GLINT_DTLS_PORT=2100"
fb() { $U sh -c "grep '^$1=' $ST | cut -d= -f2-"; }
st() { $U sh -c "grep '^$1=' /run/user/1000/glint/status 2>/dev/null | cut -d= -f2-"; }
chan() { fb last | tr ' ' '\n' | grep "^$1:" | cut -d: -f2 | tr ',' ' '; }
near() { local r=$1 g=$2 b=$3; shift 3; [ $# = 3 ] && [ $(( ($1-r)*($1-r) < 1600 && ($2-g)*($2-g) < 1600 && ($3-b)*($3-b) < 1600 )) = 1 ]; }
expect_chan() { local c; c=$(chan "$2"); if near "$3" "$4" "$5" $c; then ok "$1"; else bad "$1" "channel $2 = '$c', want $3 $4 $5"; fi; }
bg() {
  $U systemctl --user stop pattern 2>/dev/null; $U systemctl --user reset-failed pattern 2>/dev/null
  $U systemd-run -q --user --unit=pattern -E WAYLAND_DISPLAY=wayland-1 /dist/pattern "$@"; sleep 1.5
}
bridge() {
  $U systemctl --user stop fakebridge 2>/dev/null; $U systemctl --user reset-failed fakebridge 2>/dev/null
  $U rm -f $ST; $U systemd-run -q --user --unit=fakebridge /dist/fakebridge 8443 2100 $ST "$@"
  for _ in $(seq 25); do $U test -s $ST && break; sleep 0.2; done
}
wait_state() { for _ in $(seq 60); do [ "$(st state)" = "$1" ] && return 0; sleep 0.2; done; return 1; }
unpin() { $U sed -i '/^cert_sha256/d' $CFG/bridge.toml; }
t() { $U $TE $T "$@"; }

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

podman rm -f $CT >/dev/null
echo "e2e: $pass passed, $fail failed"
[ "$fail" = 0 ]

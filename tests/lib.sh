# Shared by e2e.sh and perf.sh: container with headless Sway, fake-bridge glint unit, helpers.
# Source after setting D (tests dir). RES sets the Sway output size (default 1600x1000).
set -u
D=$(cd "$(dirname "$0")" && pwd)
R=$(cd "$D/.." && pwd)
export CT=${CT:-glint-e2e}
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
$U sh -c 'mkdir -p ~/.config/sway ~/.config/systemd/user && printf "output HEADLESS-1 resolution '"${RES:-1600x1000}"'\n" > ~/.config/sway/config'
$U systemd-run -q --user --unit=sway -E WLR_BACKENDS=headless -E WLR_RENDERER=pixman -E WLR_LIBINPUT_NO_DEVICES=1 sway
for _ in $(seq 20); do $U test -S /run/user/1000/wayland-1 && break; sleep 0.5; done
# The CLI starts glint.service on demand; this test unit points it at the fake bridge.
$U sh -c 'cat > ~/.config/systemd/user/glint.service <<EOF
[Service]
Environment=GLINT_BRIDGE_PORT=8443 GLINT_DTLS_PORT=2100 WAYLAND_DISPLAY=wayland-1 HYPRLAND_INSTANCE_SIGNATURE=fake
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
# swaymsg with the real socket (sway names it sway-ipc.<uid>.<pid>.sock).
sw() { $U sh -c 'SWAYSOCK=$(ls /run/user/1000/sway-ipc.*.sock | head -1) exec swaymsg "$@"' sh "$@"; }

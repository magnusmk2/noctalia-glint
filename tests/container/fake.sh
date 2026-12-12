#!/bin/sh
# After start.sh: point the click-test session at the fake bridge (dist/fakebridge) with a
# test pattern on screen, so clicks can be checked against decoded HueStream packets.
# PAIRED=0 removes the pairing to test the pairing card.
set -e
D=$(cd "$(dirname "$0")" && pwd)
U=$D/u.sh
$U sh -c 'mkdir -p ~/.config/systemd/user && cat > ~/.config/systemd/user/glint.service <<X
[Service]
Environment=GLINT_BRIDGE_PORT=8443 GLINT_DTLS_PORT=2100 WAYLAND_DISPLAY=wayland-1
ExecStart=%h/.local/bin/glint daemon
X
systemctl --user daemon-reload
systemctl --user set-environment GLINT_BRIDGE_PORT=8443 GLINT_DTLS_PORT=2100'
if [ "${PAIRED:-1}" = 1 ]; then
  $U sh -c 'printf "bridge_ip = \"127.0.0.1\"\napp_key = \"test-app-key\"\nclient_key = \"00112233445566778899aabbccddeeff\"\n" > ~/.config/glint/bridge.toml; chmod 600 ~/.config/glint/bridge.toml'
else
  $U rm -f /home/tester/.config/glint/bridge.toml
fi
$U sh -c '~/.local/bin/glint quit >/dev/null 2>&1 || true'
$U systemd-run -q --user --unit=fakebridge /dist/fakebridge 8443 2100 /tmp/fb.stats --link
# Noctalia runs `glint pair` itself, so it needs the fake bridge's ports too.
$U systemctl --user stop noctalia
$U systemd-run -q --user --unit=noctalia noctalia
for _ in $(seq 60); do $U test -S /run/user/1000/noctalia-wayland-1.sock && break; sleep 0.5; done
sleep 2
$U noctalia msg plugins enable magnus/glint >/dev/null 2>&1 || true
$U noctalia msg config-reload >/dev/null 2>&1 || true
# After Noctalia, so the pattern sits above its wallpaper.
$U systemd-run -q --user --unit=pattern -E WAYLAND_DISPLAY=wayland-1 /dist/pattern 0 0.375:e03a3a 0.8125:3ac46a 1:3a6ae0
echo "fake bridge session up"

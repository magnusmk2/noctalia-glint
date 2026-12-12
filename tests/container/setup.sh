#!/bin/sh
# Root inside the container: install the real tinge binary and a fresh copy of the
# plugin, a fake pairing pointing at an unreachable TEST-NET bridge, and the bar config.
set -e
H=~tester
P=$H/.local/share/noctalia/plugins/magnus-tinge
rm -rf $P; mkdir -p $P $H/.local/bin $H/.config/sway $H/.config/noctalia $H/.config/tinge
(cd /plugin && cp -r plugin.toml README.md tinge.luau widget.luau panel.luau shortcut.luau translations $P/)
install -m755 /dist/tinge $H/.local/bin/tinge
printf 'bridge_ip = "192.0.2.1"\napp_key = "test"\nclient_key = "00"\n' > $H/.config/tinge/bridge.toml
chmod 600 $H/.config/tinge/bridge.toml
cat > $H/.config/sway/config <<'X'
output HEADLESS-1 resolution 1600x1000
output HEADLESS-1 bg #3050a0 solid_color
default_border none
X
printf '[bar.default]\nend = [ "volume", "tinge", "session" ]\n\n[widget.tinge]\ntype = "magnus/tinge:status"\n' > $H/.config/noctalia/config.toml
chown -R tester:tester $H
systemctl mask polkit >/dev/null 2>&1 || true
rm -f /usr/share/dbus-1/system-services/org.freedesktop.PolicyKit1.service
systemctl reload dbus || true

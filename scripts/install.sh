#!/bin/sh
# Build tinge in the dev container and install only the user-level artefacts:
#   ~/.local/bin/tinge
#   ~/.config/systemd/user/tinge.service
#   ~/.local/share/noctalia/plugins/magnus-tinge/
# No system files, no packages. Settings and pairing in ~/.config/tinge are kept.
#   scripts/install.sh              build and install (or upgrade)
#   scripts/install.sh --uninstall  stop and remove the artefacts above
#   scripts/install.sh --purge      also remove ~/.config/tinge (pairing and settings)
set -eu
repo=$(cd "$(dirname "$0")/.." && pwd)
bin="$HOME/.local/bin/tinge"
unit="$HOME/.config/systemd/user/tinge.service"
plugin="${NOCTALIA_PLUGIN_DIR:-$HOME/.local/share/noctalia/plugins}/magnus-tinge"

stop_daemon() {
  systemctl --user stop tinge.service 2>/dev/null || true
  [ -x "$bin" ] && "$bin" quit 2>/dev/null || true
}

case "${1:-}" in
  --uninstall|--purge)
    stop_daemon
    rm -f "$bin" "$unit"
    rm -rf "$plugin"
    systemctl --user daemon-reload 2>/dev/null || true
    [ "$1" = --purge ] && rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/tinge"
    echo "tinge removed"
    exit 0 ;;
  "") ;;
  *) echo "usage: $0 [--uninstall|--purge]" >&2; exit 2 ;;
esac

mkdir -p "$repo/dist"
"$repo/dev/run.sh" sh -c 'cargo build --release --locked -q && cp /target/release/tinge /src/dist/tinge'

stop_daemon
install -D -m 755 "$repo/dist/tinge" "$bin"
install -D -m 644 "$repo/packaging/tinge.service" "$unit"
systemctl --user daemon-reload
rm -rf "$plugin.new"
mkdir -p "$plugin.new"
(cd "$repo/noctalia/tinge" && cp -r plugin.toml README.md tinge.luau widget.luau panel.luau shortcut.luau translations "$plugin.new/")
[ -f "$repo/noctalia/tinge/thumbnail.webp" ] && cp "$repo/noctalia/tinge/thumbnail.webp" "$plugin.new/"
rm -rf "$plugin"
mv "$plugin.new" "$plugin"
echo "installed $("$bin" keys >/dev/null && echo tinge) to $bin and the plugin to $plugin"

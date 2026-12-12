# Tinge

Native screen-to-Philips-Hue sync for Wayland, controlled from a [Noctalia](https://github.com/noctalia-dev) bar widget and panel.

- **One small process.** A Rust daemon copies only the screen band your lights sample
  (`wlr-screencopy`, shared memory), samples each channel on a fixed grid in linear
  light, and streams HueStream v2 to the bridge over DTLS-PSK in the same process.
  It needs no `ffmpeg`, `wf-recorder` or `openssl s_client`, and does no work when idle.
- **Mapping from the bridge's topology.** Gradient-strip channels get screen widths from
  the entertainment segment table (for example 37.5 / 43.75 / 18.75 % instead of
  equal thirds), in left-to-right order by position. You can choose the edge, band
  depth, direction and widths.
- **Looks right.** Vivid or natural sampling, saturation, brightness and gamma.
  Response presets (instant to subtle) use smoothing based on elapsed time, so they
  react faster on scene cuts and feel the same at any frame rate. Letterbox and
  pillarbox detection probes two thin strips at 4 Hz.
- **Plays well with others.** It refuses an area another app is streaming to. When
  sync stops it can restore the lights, leave them, or turn them off. The bridge
  certificate is pinned on first use.

## Install

Everything builds in a rootless podman container; only the binary, a systemd user
unit and the plugin files are copied to your home directory.

```sh
podman build -t tinge-dev -f dev/Containerfile dev
scripts/install.sh                 # build + install / upgrade
noctalia msg plugins enable magnus/tinge
```

Then add the `magnus/tinge:status` widget to your bar. To remove it: `scripts/install.sh --uninstall`
(`--purge` also deletes `~/.config/tinge`).

## Pairing

```sh
tinge pair --ip 192.0.2.10   # press the bridge's link button first
tinge import-huectl          # or reuse an existing Lumen/huectl pairing and its settings
```

Credentials live in `~/.config/tinge/bridge.toml` (mode 0600) and are never printed.

## CLI

```text
tinge start | stop | toggle | identify | status | refresh | probe | quit
tinge set <key> <value>      # tinge keys lists them; applied live and saved
```

`tinge probe` is read-only: it lists displays and the area's channel regions, and times captures.

## Plugin contract

The daemon writes `$XDG_RUNTIME_DIR/tinge/status` (key=value, 4 Hz while streaming) and
`$XDG_RUNTIME_DIR/tinge/catalog` (areas and displays). Neither contains secrets. The plugin
runs `tinge` commands with `noctalia.runAsync`.

## Development

```sh
dev/run.sh cargo test                          # Rust unit tests
dev/run.sh sh noctalia/tinge/tests/run.sh      # plugin unit + behaviour tests
noctalia plugins lint noctalia/tinge
```

Limits: rotated outputs are not mapped; 10-bit capture is decoded but HDR is not tone-mapped.

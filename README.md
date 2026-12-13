# Glint

Native screen-to-Philips-Hue sync for Wayland, controlled from a [Noctalia](https://github.com/noctalia-dev) bar widget and panel.

- **One small process.** A Rust daemon copies only the screen band your lights sample
  (`wlr-screencopy`, shared memory), samples each channel on a fixed grid in linear
  light, and streams HueStream v2 to the bridge over DTLS-PSK in the same process.
  It needs no `ffmpeg`, `wf-recorder` or `openssl s_client`, and does no work when idle.
- **Mapping from the bridge's topology.** Gradient-strip channels get screen widths from
  the entertainment segment table (for example 37.5 / 43.75 / 18.75 % instead of
  equal thirds), in left-to-right order by position. You can choose the edge, band
  depth, direction and widths, or drive every channel with one colour (Channels: single).
  Any display can be the source, including rotated and flipped ones.
- **Looks right.** Vivid or natural sampling, saturation, brightness and gamma.
  Response presets (instant to subtle) use smoothing based on elapsed time, so they
  react faster on scene cuts and feel the same at any frame rate. Letterbox and
  pillarbox detection probes a thin strip four times a second.
- **Captures the right part of the screen.** Region *Band* samples the edge of the whole
  display, *Box* the edge of a box you drag on the panel's live preview, and *Auto*
  finds the moving picture (a windowed video next to chat, a player window, a
  letterboxed film) and samples its edge. On Hyprland a fullscreen window is used whole
  (minus black bars) and a box stays inside its window. Otherwise Auto looks at the
  display twice a second, uses scene changes to find the whole pane rather than just
  the parts that move, and only shrinks the box after ~30 s of calm (`redetect`, 5–300 s);
  with nothing moving for that long it samples the whole display again; on the benchmark in `bench/regions` it finds the video within
  90 % overlap on 97 % of screens, where small vision models scored 38–61 %.
- **Plays well with others.** It refuses an area another app is streaming to. When
  sync stops it can restore the lights, leave them, or turn them off. The bridge
  certificate is pinned on first use.

- **In the shell.** A bar widget with live channel colours (click: panel, right-click:
  sync on/off, scroll: brightness), a panel with a live preview of the display and
  the sampled zones in their colours, every setting, and pairing by IP,
  and a Control Center "Screen sync" tile (Settings → Control Center → Home shortcuts).

## Requirements

- A Hue bridge (v2) with an Entertainment area, created in the Hue app.
- A Wayland compositor with `wlr-screencopy` (Hyprland, Sway and others) and
  [Noctalia](https://github.com/noctalia-dev) 5.7 or newer for the UI.
- `podman` to build; at run time only OpenSSL.

## Install

Everything builds in a rootless podman container; only the binary, a systemd user
unit and the plugin files are copied to your home directory.

```sh
podman build -t glint-dev -f dev/Containerfile dev
scripts/install.sh                 # build + install / upgrade
noctalia msg plugins enable magnus/glint
```

Then add the `magnus/glint:status` widget to your bar. To remove it: `scripts/install.sh --uninstall`
(`--purge` also deletes `~/.config/glint`).

## Pairing

```sh
glint pair --ip 192.0.2.10   # press the bridge's link button first
glint import-huectl          # or reuse an existing Lumen/huectl pairing and its settings
```

Credentials live in `~/.config/glint/bridge.toml` (mode 0600) and are never printed.

## CLI

```text
glint start | stop | toggle | identify | status | refresh | probe | quit
glint set <key> <value>      # glint keys lists them; applied live and saved
glint set region auto        # or band, custom; glint set box 0.1,0.1,0.6,0.6 draws a box
glint draft <box|clear>      # preview-only box (the panel sends this while dragging)
```

`glint probe` is read-only: it lists displays and the area's channel regions, and times captures.

## Plugin contract

The daemon writes `$XDG_RUNTIME_DIR/glint/status` (key=value, 4 Hz while streaming) and
`$XDG_RUNTIME_DIR/glint/catalog` (areas and displays). Neither contains secrets. The plugin
runs `glint` commands with `noctalia.runAsync`. The panel preview is a Noctalia pixel
stream: the daemon serves `$XDG_RUNTIME_DIR/glint/preview.sock` and captures only while
the panel asks for frames (at most 4 per second).

## Development

```sh
dev/run.sh cargo test                          # Rust unit tests
dev/run.sh sh noctalia/glint/tests/run.sh      # plugin unit + behaviour tests
noctalia plugins lint noctalia/glint
tests/e2e.sh                                   # end to end against a fake bridge (see its header)
tests/perf.sh                                  # CPU, fps, capture time and memory at 4K
```

`tests/e2e.sh` runs the real daemon in a headless Sway container: it captures known
test patterns and streams to `examples/fakebridge.rs`, which decodes every HueStream
packet. `tests/container/` is a kit for click-testing the plugin in a clean Noctalia.

Measured at 4K in the container (`tests/perf.sh`): about 0.4 % of a core for Band or
Box at 30 fps, 1.8 % for Auto (about Band's cost over a Hyprland fullscreen window),
0.0 % idle.

Limits: 10-bit capture is decoded but HDR is not tone-mapped. Auto takes up to ~8 s to
settle on a new layout, keeps the last box while nothing moves (until the redetect
time), and can mistake chat
that scrolls continuously for the whole 8 s for picture.

# Glint

Sync Philips Hue entertainment lights to your screen from the Noctalia bar. The bar
widget shows one live swatch per Hue channel; the panel has a live preview of the
display with the sampled zones outlined, the strip preview, start/stop, area and
display choice, the capture region (Band, Auto with its redetect time, or a Box you drag on the preview),
response, brightness, saturation, colour mode, black-bar handling, band layout and what
happens when sync stops.

The work is done by the `glint` daemon (Rust): it copies only the screen band the
lights sample (wlr-screencopy), and streams to the bridge over DTLS in the same
process. There are no helper processes, and it does no work when idle.

## Plugin

| ID | Entries |
| --- | --- |
| `magnus/glint` | widget `status`, panel `panel`, shortcut `toggle` |

Open the panel from IPC:

```sh
noctalia msg panel-toggle magnus/glint:panel
```

Widget gestures: click opens the panel, right-click starts or stops sync, scroll changes brightness (5 % per step, shown on the OSD).

## Requirements

- The `glint` binary in `~/.local/bin` or on `PATH` (see the repository README to build it).
- A Wayland compositor with `wlr-screencopy-unstable-v1` (Hyprland, Sway, river…).
- A Hue Bridge (v2) with an entertainment area set up in the Hue app.

## Usage

1. Pair once: `glint pair --ip <bridge address>` and press the link button, or use **Use Lumen's pairing and settings** in the panel if Lumen is already set up.
2. Open the panel, pick the area and display, then press **Start sync**.
3. Changes apply immediately while syncing and are saved to `~/.config/glint/config.toml`.
4. **Identify** lights each channel in turn, left to right, so you can check direction; then use **Reverse direction** if needed.

Settings: **Start sync with the shell** starts syncing when the widget loads.

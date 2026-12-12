# Changelog

## 0.2.0 — 2026-12-12

- Rotated and flipped displays can be synced (sampling follows the output transform).
- Channels: "single" drives every channel with one colour (the whole band's average).
- Fix: the panel's area and display dropdowns were off by one (Noctalia's selection
  index is 0-based), so they showed the wrong entry and the first entry could not be
  picked.
- A display plugged in while syncing can be selected; an unknown display is reported
  while sync carries on. Stopping clears a previous error.
- `glint probe [display]` prints each region's sampled colour.
- Tests: the end-to-end suite now checks every setting by its effect at the fake
  bridge (89 checks), and the panel tests drive every control.

## 0.1.0 — 2026-12-12

First public version.

- Native Rust daemon: in-process `wlr-screencopy` capture of only the sampled band,
  linear-light sampling (vivid or natural), saturation, brightness, gamma, response
  presets with elapsed-time smoothing, letterbox/pillarbox detection, HueStream v2
  over DTLS-PSK.
- Channel regions from the bridge's Entertainment topology (segment coverage widths),
  with edge, depth, reverse and equal/coverage overrides.
- Refuses an area another app is streaming to; on stop: restore, leave or turn off.
- Bridge certificate pinned on first use; pairing by link button or reuse of a
  Lumen/huectl pairing.
- Noctalia bar widget, panel (with pairing by IP) and Control Center tile.
- Tests: Rust unit tests, plugin unit and behaviour tests, a 35-check end-to-end
  suite against a fake bridge, and a container click-test kit.

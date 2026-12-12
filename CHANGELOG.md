# Changelog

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

# Changelog

## 0.3.0 — 2026-12-13

- Capture region: *Band* (the whole display, as before), *Box* (drag a box on the
  panel's preview) and *Auto* (finds the moving picture and follows it). Settings
  `region band|auto|custom` and `box x0,y0,x1,y1`.
- Auto keeps the whole video pane, not just the parts that move: on Hyprland a
  fullscreen window is taken whole (black bars still trimmed) and a box never spills
  out of its window; a scene change (most of a rectangle changing at once) gives the
  pane's full extent; the box grows after two agreeing looks but shrinks only after
  the *Redetect after* time (`redetect 5..60` s, default 30; a slider in the panel
  while Auto is on), so calm scenes do not shrink it. With nothing moving for that
  long (video closed or paused) Auto goes back to the whole display.
- Panel: a pin button keeps it open (a persistent copy that ignores outside clicks;
  area and display show as text there, as persistent panels cannot hold dropdowns yet).
- Panel: live preview of the display with the sampled zones outlined in their colours
  (a Noctalia pixel stream served by the daemon; nothing is captured while it is closed).
- Performance: black-bar probing uses one capture per tick instead of two, frames follow
  an absolute schedule (30 fps holds 30.0), the panel re-renders only on change, and the
  binary is 17 % smaller (`opt-level = "s"`). The session lock is no longer held while
  the sync thread stops.
- `bench/regions`: the benchmark behind Auto (vision models vs heuristics).
- Tests: 113 end-to-end checks (Auto, fullscreen via a fake Hyprland socket, box, preview protocol), `tests/perf.sh`.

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

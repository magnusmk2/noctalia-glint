"""Direct Auto mode with the extra signals, each switchable.

  long    motion accumulated over 16 frames (~8 s) instead of 4 (~2 s)
  win     search inside each visible window (Hyprland geometry) instead of the whole screen
  aspect  snap to 16:9 / 1.85 / 2:1 / 21:9 / 2.39 / 4:3 when within 5 %
  combine score {found box, aspect variants, window rects} with the candidate scorer, keep the best
usage: python direct2.py [long] [win] [aspect] [combine]
"""
import json, statistics, sys, time
import numpy as np
from PIL import Image, PngImagePlugin
import region as R
from make_dataset import iou, W, H

PngImagePlugin.MAX_TEXT_CHUNK = 1 << 30
import os
DIR = os.environ.get("OUT", "mv")
F = set(sys.argv[1:])
RATIOS = [16 / 9, 1.85, 2.0, 21 / 9, 2.39, 4 / 3]


def dilate(m, r=7):
    out = m.copy()
    for d in range(1, r + 1):
        out[d:] |= m[:-d]; out[:-d] |= m[d:]
    m2 = out.copy()
    for d in range(1, r + 1):
        out[:, d:] |= m2[:, :-d]; out[:, :-d] |= m2[:, d:]
    return out


def windows(it):
    """What Hyprland would report: visible client windows. Browsers/Discord are maximised (whole screen
    below a 0 px bar here); the desktop scene has the player and a terminal."""
    d = it["decoys"]
    if it["kind"] == "desktop":
        return [d["window"], d["terminal"]]
    return [[0, 0, W, H]]


def search(rgb, mot_blk, raw, win):
    x0, y0, x1, y1 = win
    bx0, by0 = x0 // R.B, y0 // R.B
    sub_rgb = rgb[by0 * R.B: y1, bx0 * R.B: x1]; sub_m = mot_blk[by0 * R.B: y1, bx0 * R.B: x1]
    FR = next((float(x[4:]) for x in F if x.startswith('frac')), 0.0)
    b, score = R.best_rect_scored(sub_rgb, sub_m, raw[by0 * R.B: y1, bx0 * R.B: x1], FR)
    if b is None: return None, -1e9
    b = [b[0] + bx0 * R.B, b[1] + by0 * R.B, b[2] + bx0 * R.B, b[3] + by0 * R.B]
    s = R.snap(b, raw)
    s = [max(s[0], x0), max(s[1], y0), min(s[2], x1), min(s[3], y1)]
    return s, score


def aspect_variants(b):
    w, h = b[2] - b[0], b[3] - b[1]; cx, cy = (b[0] + b[2]) / 2, (b[1] + b[3]) / 2; out = []
    for r in RATIOS:
        if abs((w / h) / r - 1) < 0.05:
            nh = w / r; out.append([b[0], round(cy - nh / 2), b[2], round(cy + nh / 2)])
            nw = h * r; out.append([round(cx - nw / 2), b[1], round(cx + nw / 2), b[3]])
    return [[max(0, o[0]), max(0, o[1]), min(W, o[2]), min(H, o[3])] for o in out]


rows = []
for it in map(json.loads, open(DIR + "/meta.jsonl")):
    sid = it["id"]
    rgb = np.asarray(Image.open(f"{DIR}/{sid}.png").convert("RGB"))
    raw = np.asarray(Image.open(f"{DIR}/{sid}.motionraw{'16' if 'long' in F else ''}.png")) > 0
    t = time.perf_counter()
    mot = dilate(raw)
    wins = windows(it) if "win" in F else [[0, 0, W, H]]
    found = [search(rgb, mot, raw.astype(float), w) for w in wins]
    b = max(found, key=lambda x: x[1])[0]
    if "aspect" in F or "combine" in F:
        cands = [b] + aspect_variants(b) + (wins if "combine" in F else [])
        main = R.main_component(R.picture_mask(rgb, mot.astype(float)))
        if "aspect" not in F:
            cands = [b] + wins
        b = max(cands, key=lambda c: R.score_box(c, main, raw.astype(float)))
    dt = time.perf_counter() - t
    v = it["video"]
    if it["kind"] == "youtube": v = [v[0], v[1], v[2], v[3] - 30]  # still controls bar may be excluded
    rows.append((it["kind"], iou(b, v) if b else 0.0, dt))

print("%-28s IoU>=0.9 %.2f  >=0.8 %.2f  mean %.3f  p50 %.0f ms" % (" ".join(sorted(F)) or "baseline", np.mean([r[1] >= .9 for r in rows]),
      np.mean([r[1] >= .8 for r in rows]), np.mean([r[1] for r in rows]), 1000 * statistics.median(r[2] for r in rows)))
if "v" in F or len(F) >= 3:
    for k in sorted({r[0] for r in rows}):
        v = [r[1] for r in rows if r[0] == k]; print("   %-9s >=0.9 %.2f  mean %.2f  worst %.2f" % (k, np.mean([x >= .9 for x in v]), np.mean(v), min(v)))

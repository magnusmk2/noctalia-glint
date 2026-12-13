"""Auto-region core (what Glint's Auto mode would do), numpy only.

picture_mask: blocks that are photo-like (many colours) AND moving over the frames.
main_component: largest 8-connected region of that mask, as a block mask.
score_box: IoU with the main region x edge contrast (moving just inside, still just outside).
direct_box: bounding box of the main region, in pixels.
"""
import numpy as np

B = 16


def blocks(a, f):
    h, w = a.shape[0] // B, a.shape[1] // B
    return f(a[: h * B, : w * B].reshape(h, B, w, B).transpose(0, 2, 1, 3).reshape(h, w, -1))


def colours(rgb):
    q = (rgb >> 3).astype(np.int32); q = q[..., 0] * 1024 + q[..., 1] * 32 + q[..., 2]
    return blocks(q, lambda b: np.array([[len(np.unique(b[i, j])) for j in range(b.shape[1])] for i in range(b.shape[0])]))


def textlike(rgb):
    """Few colours but sharp contrast: text or flat UI. Smooth picture areas have few colours too, but low contrast."""
    g = rgb.astype(np.int16).mean(-1)
    contrast = blocks(g, lambda b: b.max(-1) - b.min(-1))
    n = colours(rgb)
    return (n <= 40) & (contrast > 60)


def picture_mask(rgb, motion, strict=True):
    moving = blocks(motion > 0, lambda b: b.mean(-1) > 0.3)
    if strict:
        return (colours(rgb) > 40) & moving
    return moving & ~textlike(rgb)


def close(m, r=1):
    """Dilate then erode by r blocks: fills holes and joins nearby pieces."""
    def dil(x):
        y = x.copy()
        for dy in range(-r, r + 1):
            for dx in range(-r, r + 1):
                y |= np.roll(np.roll(x, dy, 0), dx, 1)
        return y
    return ~dil(~dil(m))


def main_component(m):
    h, w = m.shape; lab = np.zeros((h, w), int); best, bl = 0, 0; n = 0
    for i in range(h):
        for j in range(w):
            if m[i, j] and not lab[i, j]:
                n += 1; st = [(i, j)]; lab[i, j] = n; size = 0
                while st:
                    y, x = st.pop(); size += 1
                    for dy in (-1, 0, 1):
                        for dx in (-1, 0, 1):
                            yy, xx = y + dy, x + dx
                            if 0 <= yy < h and 0 <= xx < w and m[yy, xx] and not lab[yy, xx]:
                                lab[yy, xx] = n; st.append((yy, xx))
                if size > best: best, bl = size, n
    return lab == bl if best else m


def fill_bbox(c):
    ys, xs = np.nonzero(c)
    if not len(ys): return c
    out = np.zeros_like(c); out[ys.min(): ys.max() + 1, xs.min(): xs.max() + 1] = True
    return out


def score_box(box, main, motion_px):
    x0, y0, x1, y1 = (round(v / B) for v in box)
    bm = np.zeros_like(main); bm[y0:y1, x0:x1] = True
    region = fill_bbox(main)  # the video rectangle, holes (still dark scenes) filled
    iou = (bm & region).sum() / max(1, (bm | region).sum())
    # edge contrast on pixel motion: 6 px strips inside vs outside each edge
    H, W = motion_px.shape; px = box; c = []
    for ins, out in [((px[1], px[1] + 6, px[0], px[2]), (px[1] - 6, px[1], px[0], px[2])),
                     ((px[3] - 6, px[3], px[0], px[2]), (px[3], px[3] + 6, px[0], px[2])),
                     ((px[1], px[3], px[0], px[0] + 6), (px[1], px[3], px[0] - 6, px[0])),
                     ((px[1], px[3], px[2] - 6, px[2]), (px[1], px[3], px[2], px[2] + 6))]:
        def d(r):
            a, b, l, rr = max(0, r[0]), min(H, r[1]), max(0, r[2]), min(W, r[3])
            return None if a >= b or l >= rr else motion_px[a:b, l:rr].mean()
        i, o = d(ins), d(out)
        c.append(i if o is None else i - o)  # a screen edge counts as still outside
    return iou * (0.5 + 0.5 * max(0.0, float(np.mean(c))))


def direct_box(main, motion_px=None):
    ys, xs = np.nonzero(main)
    if not len(ys): return None
    b = [int(xs.min() * B), int(ys.min() * B), int((xs.max() + 1) * B), int((ys.max() + 1) * B)]
    return snap(b, motion_px) if motion_px is not None else b


def snap(b, mot, reach=2 * B):
    """Move each edge within +-reach px to where motion density changes most (inside high, outside low)."""
    H, W = mot.shape; x0, y0, x1, y1 = b
    cols = mot[y0:y1].mean(0); rows = mot[:, x0:x1].mean(1)
    def best(profile, lo, hi, inside_after):
        cand = range(max(1, lo), min(len(profile) - 1, hi))
        def c(k):
            a, z = profile[max(0, k - 6):k].mean(), profile[k:k + 6].mean()
            return (z - a) if inside_after else (a - z)
        return max(cand, key=c, default=lo)
    x0 = best(cols, x0 - reach, x0 + reach, True); x1 = best(cols, x1 - reach, x1 + reach, False)
    y0 = best(rows, y0 - reach, y0 + reach, True); y1 = best(rows, y1 - reach, y1 + reach, False)
    if y0 <= 6: y0 = 0
    if x0 <= 6: x0 = 0
    if W - x1 <= 6: x1 = W
    if H - y1 <= 6: y1 = H
    return [x0, y0, x1, y1]


def best_rect(rgb, motion):
    """Rectangle (in blocks) maximising sum of weights: +1 moving picture, -1 still, -2 text-like."""
    pm = picture_mask(rgb, motion, False); tl = textlike(rgb)
    w = np.where(pm, 1.0, -1.0) - tl.astype(float)
    h, wd = w.shape; best = (-1e9, None)
    cs = np.vstack([np.zeros(wd), np.cumsum(w, 0)])
    for top in range(h):
        for bot in range(top + 1, h + 1):
            col = cs[bot] - cs[top]                  # column sums for rows top..bot-1
            cur, start = 0.0, 0                      # Kadane over columns
            for j, v in enumerate(col):
                if cur <= 0: cur, start = v, j
                else: cur += v
                if cur > best[0]: best = (cur, (start, top, j + 1, bot))
    if best[1] is None: return None
    x0, y0, x1, y1 = best[1]
    return [x0 * B, y0 * B, x1 * B, y1 * B]


def best_rect_scored(rgb, motion, raw=None, frac=0.0):
    """best_rect plus its weight sum, so rectangles found in different windows can be compared.
    With raw + frac: a block is picture when at least `frac` of its pixels changed (scrolling text
    changes only glyph pixels), with no text-likeness test."""
    if raw is not None and frac:
        f = blocks(raw, lambda b: b.mean(-1))
        pm = picture_mask(rgb, motion, False); tl = textlike(rgb)
        pic = (pm & ~tl) | (f >= frac)
        w = np.where(pic, 1.0, -1.0) - (tl & (f < frac)).astype(float)
    else:
        pm = picture_mask(rgb, motion, False); tl = textlike(rgb)
        w = np.where(pm, 1.0, -1.0) - tl.astype(float)
    h, wd = w.shape; best = (-1e9, None)
    cs = np.vstack([np.zeros(wd), np.cumsum(w, 0)])
    for top in range(h):
        for bot in range(top + 1, h + 1):
            col = cs[bot] - cs[top]; cur, start = 0.0, 0
            for j, v in enumerate(col):
                if cur <= 0: cur, start = v, j
                else: cur += v
                if cur > best[0]: best = (cur, (start, top, j + 1, bot))
    if best[1] is None: return None, -1e9
    x0, y0, x1, y1 = best[1]
    return [x0 * B, y0 * B, x1 * B, y1 * B], best[0]

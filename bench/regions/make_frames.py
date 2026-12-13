"""Turn each scene in mv/ into 4 frames ~0.5 s apart, plus a motion-highlighted image.

Motion: the video pans/zooms (sometimes a scene cut); chat and terminals scroll; a
YouTube thumbnail sometimes plays a hover preview; the mouse cursor moves. Everything
else is still. Writes mv/<id>-<k>.marked.png and mv/<id>.hilite.png.
"""
import json, random
from pathlib import Path
from PIL import Image, ImageChops, ImageDraw, ImageFilter, PngImagePlugin
import make_dataset as md

PngImagePlugin.MAX_TEXT_CHUNK = 1 << 30
import os
D = Path(__file__).parent / os.environ.get("OUT", "mv")
N = 4


def zoom(im, f, dx, dy):
    w, h = im.size; cw, ch = int(w / f), int(h / f)
    x = max(0, min(w - cw, (w - cw) // 2 + dx)); y = max(0, min(h - ch, (h - ch) // 2 + dy))
    return im.crop((x, y, x + cw, y + ch)).resize((w, h))


def scroll(im, box, k, rng):
    x0, y0, x1, y1 = box; y0 += 36
    region = im.crop((x0, y0, x1, y1)); sh = 22 * k
    bg = region.getpixel((3, region.height - 3))
    out = Image.new("RGB", region.size, bg); out.paste(region.crop((0, sh, region.width, region.height)), (0, 0))
    md.text_lines(ImageDraw.Draw(out), rng, (0, region.height - sh, region.width, region.height), "#efeff1")
    im.paste(out, (x0, y0))


def cursor(d, x, y):
    d.polygon([(x, y), (x, y + 20), (x + 5, y + 15), (x + 9, y + 23), (x + 12, y + 22), (x + 8, y + 14), (x + 14, y + 14)], fill="white", outline="black")


def main():
    rng = random.Random(11)
    for it in map(json.loads, open(D / "meta.jsonl")):
        base = Image.open(D / f"{it['id']}.png").convert("RGB"); v = it["video"]; dec = it["decoys"]
        vid = base.crop(v); cut = rng.random() < 0.3 and rng.randint(1, N - 1)
        thumb = dec.get("thumbnail") if rng.random() < 0.4 else None
        scrolls = [dec[k] for k in ("chat", "terminal") if dec.get(k)]
        frames = []
        for k in range(N):
            f = base.copy()
            src = md.still(rng, v[2] - v[0], v[3] - v[1]) if cut and k >= cut else vid
            f.paste(zoom(src, 1 + 0.03 * k, 9 * k, -5 * k), v[:2])
            for b in scrolls:
                scroll(f, b, k, rng)
            if thumb:
                t = f.crop(thumb); f.paste(zoom(t, 1 + 0.06 * k, 4 * k, 0), thumb[:2])
            cursor(ImageDraw.Draw(f), rng.randint(0, md.W - 20), rng.randint(0, md.H - 30))
            frames.append(f)
            md.mark(f, it["cands"]).save(D / f"{it['id']}-{k}.marked.png")
        # motion map: max abs difference against the first frame, dilated; still pixels dimmed
        mot = Image.new("L", base.size, 0)
        for f in frames[1:]:
            mot = ImageChops.lighter(mot, ImageChops.difference(frames[0], f).convert("L"))
        mask = mot.point(lambda p: 255 if p > 10 else 0).filter(ImageFilter.MaxFilter(15))
        dim = Image.blend(Image.new("RGB", base.size), frames[-1], 0.25)
        hl = Image.composite(frames[-1], dim, mask)
        md.mark(hl, it["cands"]).save(D / f"{it['id']}.hilite.png")
        mask.save(D / f"{it['id']}.motion.png")
        mot.point(lambda p: 255 if p > 10 else 0).save(D / f"{it['id']}.motionraw.png")
    print("frames done")


def long_motion(n=16):
    """~8 s at 2 fps: the video drifts and cuts (15% per frame), chat keeps scrolling.
    Motion = any change between consecutive frames, accumulated. Writes mv/<id>.motionraw<n>.png."""
    rng = random.Random(23)
    for it in map(json.loads, open(D / "meta.jsonl")):
        base = Image.open(D / f"{it['id']}.png").convert("RGB"); v = it["video"]; dec = it["decoys"]
        src = base.crop(v); thumb = dec.get("thumbnail") if rng.random() < 0.4 else None
        scrolls = [dec[k] for k in ("chat", "terminal") if dec.get(k)]
        prev, acc = None, Image.new("L", base.size, 0)
        for k in range(n):
            if k and rng.random() < 0.15:
                src = md.still(rng, v[2] - v[0], v[3] - v[1])
            f = base.copy(); f.paste(zoom(src, 1 + 0.02 * (k % 8), 7 * (k % 8), -4 * (k % 8)), v[:2])
            for b in scrolls:
                scroll(f, b, k % 6, rng)
            if thumb:
                t = f.crop(thumb); f.paste(zoom(t, 1 + 0.05 * (k % 4), 4 * (k % 4), 0), thumb[:2])
            cursor(ImageDraw.Draw(f), rng.randint(0, md.W - 20), rng.randint(0, md.H - 30))
            if prev is not None:
                acc = ImageChops.lighter(acc, ImageChops.difference(prev, f).convert("L"))
            prev = f
        acc.point(lambda p: 255 if p > 10 else 0).save(D / f"{it['id']}.motionraw{n}.png")
    print("long motion done")


if __name__ == "__main__":
    import sys
    long_motion(int(sys.argv[2])) if sys.argv[1:2] == ["long"] else main()

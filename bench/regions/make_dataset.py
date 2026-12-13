"""Synthetic screen layouts with a known main-video rectangle and decoy boxes.

Writes out/<id>.png (raw screen), out/<id>.marked.png (lettered candidate boxes)
and out/meta.jsonl. Every layout is drawn here; the "video" is a CC still.
"""
import json, os, random, sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

W, H = 1280, 720
HERE = Path(__file__).parent
STILLS = sorted(p for p in (HERE / "stills").iterdir() if p.suffix.lower() in (".jpg", ".jpeg", ".png"))
FONT = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
WORDS = ("gg lol nice play what was that pog clip it chat is wild no way first time here love this stream "
         "hello from germany that jump though insane how did he do that kekw W L monkas based true sadge").split()
COLOURS = ["#ff4d4d", "#ffb84d", "#4dff88", "#4dd2ff", "#b84dff", "#ff4db8", "#e0e0e0"]
MARKS = ["#ff2d2d", "#2d7dff", "#18c94a", "#ffb400", "#c42dff", "#00d0d0"]


def font(size, bold=False):
    return ImageFont.truetype(BOLD if bold else FONT, size)


def still(rng, w, h):
    im = Image.open(rng.choice(STILLS)).convert("RGB")
    s = max(w / im.width, h / im.height)
    im = im.resize((max(w, int(im.width * s) + 1), max(h, int(im.height * s) + 1)))
    x, y = (im.width - w) // 2, (im.height - h) // 2
    return im.crop((x, y, x + w, y + h))


def fit169(x0, y0, x1, y1, ratio=16 / 9):
    w, h = x1 - x0, y1 - y0
    if w / h > ratio:
        vw, vh = int(h * ratio), h
    else:
        vw, vh = w, int(w / ratio)
    x, y = x0 + (w - vw) // 2, y0 + (h - vh) // 2
    return (x, y, x + vw, y + vh)


def text_lines(d, rng, box, fg, size=13, gap=6, names=True):
    x0, y0, x1, y1 = box
    f, fb = font(size), font(size, True)
    y = y0 + gap
    while y + size < y1 - gap:
        x = x0 + 8
        if names:
            n = "".join(rng.choice("abcdefghijklmnoprstuvwxyz_0123") for _ in range(rng.randint(4, 11))) + ":"
            d.text((x, y), n, fill=rng.choice(COLOURS), font=fb)
            x += d.textlength(n, font=fb) + 5
        for wd in rng.choices(WORDS, k=rng.randint(2, 12)):
            tw = d.textlength(wd + " ", font=f)
            if x + tw > x1 - 6:
                y += size + 3
                x = x0 + 22
                if y + size > y1 - gap:
                    break
            d.text((x, y), wd, fill=fg, font=f)
            x += tw
        y += size + gap


def player_controls(d, v, alpha_dark=True):
    x0, y0, x1, y1 = v
    d.rectangle((x0, y1 - 30, x1, y1), fill=(0, 0, 0))
    d.rectangle((x0 + 10, y1 - 22, x0 + int((x1 - x0) * 0.4), y1 - 19), fill="#ff2d55")
    d.rectangle((x0 + int((x1 - x0) * 0.4), y1 - 22, x1 - 10, y1 - 19), fill="#666")
    d.polygon([(x0 + 12, y1 - 14), (x0 + 12, y1 - 4), (x0 + 21, y1 - 9)], fill="white")


def twitch(rng):
    im = Image.new("RGB", (W, H), "#0e0e10"); d = ImageDraw.Draw(im)
    nav, side, chat = 50, rng.choice([50, 240]), rng.choice([300, 340])
    d.rectangle((0, 0, W, nav), fill="#18181b"); d.text((14, 14), "twitch-ish", fill="#bf94ff", font=font(18, True))
    d.rounded_rectangle((W // 2 - 200, 10, W // 2 + 200, 40), 6, fill="#2a2a2d")
    d.rectangle((0, nav, side, H), fill="#1f1f23")
    for i in range(12):
        y = nav + 12 + i * 46
        d.ellipse((10, y, 40, y + 30), fill=rng.choice(COLOURS))
        if side > 60:
            d.text((50, y + 2), "streamer%d" % i, fill="#efeff1", font=font(13, True)); d.text((50, y + 17), "Just Chatting", fill="#adadb8", font=font(11))
    d.rectangle((W - chat, nav, W, H), fill="#18181b"); d.text((W - chat + 10, nav + 10), "STREAM CHAT", fill="#efeff1", font=font(12, True))
    text_lines(d, rng, (W - chat, nav + 36, W, H - 60), "#efeff1")
    d.rounded_rectangle((W - chat + 10, H - 50, W - 10, H - 14), 6, fill="#2a2a2d")
    v = fit169(side, nav, W - chat, H - 130)
    v = (v[0], nav, v[2], nav + (v[3] - v[1]))
    im.paste(still(rng, v[2] - v[0], v[3] - v[1]), v[:2])
    info = (side, v[3], W - chat, H)
    d.ellipse((side + 14, v[3] + 14, side + 64, v[3] + 64), fill=rng.choice(COLOURS))
    d.text((side + 76, v[3] + 14), "streamer_name", fill="#efeff1", font=font(16, True)); d.text((side + 76, v[3] + 38), "Ranked grind | !socials !discord", fill="#adadb8", font=font(13))
    return im, v, {"chat": (W - chat, nav, W, H), "sidebar": (0, nav, side, H) if side > 60 else None, "info": info,
                   "video+chat": (v[0], v[1], W, v[3]), "page": (side, nav, W, H), "screen": (0, 0, W, H), "video+info": (v[0], v[1], v[2], H)}


def theatre(rng):
    im = Image.new("RGB", (W, H), "#000"); d = ImageDraw.Draw(im)
    chat = rng.choice([300, 340])
    v = fit169(0, 0, W - chat, H)
    im.paste(still(rng, v[2] - v[0], v[3] - v[1]), v[:2])
    d.rectangle((W - chat, 0, W, H), fill="#18181b"); text_lines(d, rng, (W - chat, 30, W, H - 50), "#efeff1")
    return im, v, {"chat": (W - chat, 0, W, H), "screen": (0, 0, W, H), "video+chat": (v[0], v[1], W, v[3]),
                   "left-pane": (0, 0, W - chat, H)}


def youtube(rng):
    dark = rng.random() < 0.5
    bg, fg, sub = ("#0f0f0f", "#f1f1f1", "#aaaaaa") if dark else ("#ffffff", "#0f0f0f", "#606060")
    im = Image.new("RGB", (W, H), bg); d = ImageDraw.Draw(im)
    d.text((16, 16), "VideoTube", fill="#ff0033", font=font(18, True)); d.rounded_rectangle((W // 2 - 260, 10, W // 2 + 200, 44), 18, outline=sub)
    col = 400
    v = fit169(24, 64, W - col - 24, 64 + 480)
    v = (24, 64, 24 + (v[2] - v[0]), 64 + (v[3] - v[1]))
    im.paste(still(rng, v[2] - v[0], v[3] - v[1]), v[:2]); player_controls(d, v)
    d.text((24, v[3] + 12), "Amazing footage you have to see (4K)", fill=fg, font=font(18, True))
    d.text((24, v[3] + 42), "1.2M views  3 days ago", fill=sub, font=font(13))
    text_lines(d, rng, (24, v[3] + 70, v[2], H), fg, 12, names=False)
    rx = W - col
    thumbs = []
    y = 64
    while y + 90 < H:
        t = (rx, y, rx + 168, y + 94)
        im.paste(still(rng, 168, 94), t[:2]); thumbs.append(t)
        d.text((rx + 176, y + 2), "Recommended video title", fill=fg, font=font(13, True)); d.text((rx + 176, y + 22), "Channel  500K views", fill=sub, font=font(11))
        y += 104
    return im, v, {"recommended": (rx, 64, W - 16, H), "thumbnail": rng.choice(thumbs), "screen": (0, 0, W, H),
                   "video+title": (v[0], v[1], v[2], v[3] + 64), "page-left": (0, 56, rx - 8, H),
                   "video+recs": (v[0], v[1], W - 16, v[3])}


def desktop(rng):
    im = still(rng, W, H); d = ImageDraw.Draw(im)
    d.rectangle((0, 0, W, 28), fill="#1e1e2e"); d.text((10, 6), "1  2  3", fill="#cdd6f4", font=font(13)); d.text((W - 80, 6), "21:42", fill="#cdd6f4", font=font(13))
    tw = (rng.randint(30, 120), rng.randint(60, 200)); tw = (tw[0], tw[1], tw[0] + 420, tw[1] + 380)
    d.rectangle(tw, fill="#11111b", outline="#89b4fa", width=2); text_lines(d, rng, (tw[0], tw[1] + 4, tw[2], tw[3]), "#a6e3a1", 12, names=False)
    ww = rng.randint(620, 820); wh = int(ww * 9 / 16) + 66
    wx, wy = rng.randint(380, W - ww - 20), rng.randint(60, H - wh - 20)
    win = (wx, wy, wx + ww, wy + wh)
    d.rectangle(win, fill="#181825", outline="#cba6f7", width=2)
    d.text((wx + 10, wy + 8), "mpv - movie.mkv", fill="#cdd6f4", font=font(13))
    v = (wx + 2, wy + 32, wx + ww - 2, wy + 32 + int((ww - 4) * 9 / 16))
    im.paste(still(rng, v[2] - v[0], v[3] - v[1]), v[:2])
    d.rectangle((wx + 2, v[3], wx + ww - 2, wy + wh - 2), fill="#11111b"); d.rectangle((wx + 12, v[3] + 14, wx + ww - 12, v[3] + 18), fill="#585b70")
    return im, v, {"window": win, "terminal": tw, "screen": (0, 0, W, H), "wallpaper-area": (0, 28, wx - 10, H),
                   "right-of-window": (win[2], 28, W, H) if W - win[2] > 60 else None}


def pip(rng):
    im = Image.new("RGB", (W, H), "#ffffff"); d = ImageDraw.Draw(im)
    d.rectangle((0, 0, W, 48), fill="#f3f3f3"); d.text((16, 14), "Docs - Quarterly plan", fill="#202124", font=font(15, True))
    page = (240, 70, W - 240, H)
    d.rectangle(page, fill="#ffffff", outline="#dadce0"); text_lines(d, rng, (page[0] + 30, page[1] + 30, page[2] - 30, H), "#202124", 13, names=False)
    pw = rng.randint(300, 420); ph = int(pw * 9 / 16)
    v = (W - pw - 24, H - ph - 24, W - 24, H - 24)
    im.paste(still(rng, pw, ph), v[:2]); d.rectangle(v, outline="#000", width=1)
    side_img = (24, 120, 214, 120 + 107)
    im.paste(still(rng, 190, 107), side_img[:2])
    return im, v, {"document": page, "screen": (0, 0, W, H), "image-in-doc": side_img, "lower-half": (0, H // 2, W, H)}


def letterbox(rng):
    im = Image.new("RGB", (W, H), "#000"); d = ImageDraw.Draw(im)
    ratio = rng.choice([2.39, 2.0, 1.85, 4 / 3])
    v = fit169(0, 0, W, H, ratio)
    im.paste(still(rng, v[2] - v[0], v[3] - v[1]), v[:2])
    return im, v, {"screen": (0, 0, W, H), "top-half": (0, 0, W, H // 2), "centre-small": (W // 4, H // 4, 3 * W // 4, 3 * H // 4),
                   "left-two-thirds": (0, 0, 2 * W // 3, H)}


def discord(rng):
    im = Image.new("RGB", (W, H), "#313338"); d = ImageDraw.Draw(im)
    d.rectangle((0, 0, 72, H), fill="#1e1f22")
    for i in range(10):
        d.ellipse((12, 12 + i * 58, 60, 60 + i * 58), fill=rng.choice(COLOURS))
    d.rectangle((72, 0, 312, H), fill="#2b2d31")
    for i in range(16):
        d.text((88, 20 + i * 30), "# channel-%d" % i, fill="#949ba4", font=font(14))
    mem = (W - 240, 0, W, H)
    d.rectangle(mem, fill="#2b2d31")
    for i in range(16):
        d.ellipse((W - 228, 20 + i * 40, W - 196, 52 + i * 40), fill=rng.choice(COLOURS)); d.text((W - 186, 26 + i * 40), "member%d" % i, fill="#dbdee1", font=font(13))
    v = fit169(320, 50, W - 248, H - 90)
    im.paste(still(rng, v[2] - v[0], v[3] - v[1]), v[:2])
    d.text((330, 14), "LIVE  friend is streaming", fill="#f23f43", font=font(15, True))
    return im, v, {"members": mem, "channels": (72, 0, 312, H), "screen": (0, 0, W, H), "stage": (312, 0, W - 240, H),
                   "video+members": (v[0], v[1], W, v[3])}


KINDS = {"twitch": twitch, "theatre": theatre, "youtube": youtube, "desktop": desktop, "pip": pip, "letterbox": letterbox, "discord": discord}


def iou(a, b):
    ix = max(0, min(a[2], b[2]) - max(a[0], b[0])); iy = max(0, min(a[3], b[3]) - max(a[1], b[1]))
    u = (a[2] - a[0]) * (a[3] - a[1]) + (b[2] - b[0]) * (b[3] - b[1]) - ix * iy
    return ix * iy / u


def mark(im, cands):
    im = im.copy(); d = ImageDraw.Draw(im); f = font(22, True)
    used = []
    for i, c in enumerate(cands):
        col = MARKS[i]
        d.rectangle(c, outline=col, width=4)
        lx, ly = c[0] + 6, c[1] + 6
        while any(abs(lx - u[0]) < 34 and abs(ly - u[1]) < 34 for u in used):
            lx += 36
        used.append((lx, ly))
        d.rectangle((lx, ly, lx + 30, ly + 30), fill=col); d.text((lx + 7, ly + 2), "ABCDEF"[i], fill="white", font=f)
    return im


def main(n_per_kind=16, seed=7):
    out = HERE / os.environ.get("OUT", "out"); out.mkdir(exist_ok=True)
    rng = random.Random(seed)
    with open(out / "meta.jsonl", "w") as meta:
        for kind, fn in KINDS.items():
            for k in range(n_per_kind):
                im, v, decoys = fn(rng)
                pool = [b for b in decoys.values() if b and iou(b, v) < 0.8]
                rng.shuffle(pool)
                cands = pool[:rng.randint(3, 5)] + [v]
                rng.shuffle(cands)
                sid = "%s-%02d" % (kind, k)
                im.save(out / f"{sid}.png"); mark(im, cands).save(out / f"{sid}.marked.png")
                meta.write(json.dumps({"id": sid, "kind": kind, "video": v, "cands": cands, "answer": cands.index(v), "decoys": decoys}) + "\n")
    print("scenes:", n_per_kind * len(KINDS))


if __name__ == "__main__":
    main(*(int(a) for a in sys.argv[1:]))

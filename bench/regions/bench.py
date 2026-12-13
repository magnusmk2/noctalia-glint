"""Score candidate-box pickers on out/meta.jsonl: accuracy, confidence, latency, VRAM.

usage: python bench.py <model> [--size 1280] [--limit N]
models: decider (Mapika/decider-2b-vision), clef (Cloudflare/clef-flash),
        qwen4b / qwen2b (Qwen3.5 instruct, LLM-as-Jev option readout)
"""
import argparse, json, statistics, sys, time
from pathlib import Path
import torch
from PIL import Image, PngImagePlugin
PngImagePlugin.MAX_TEXT_CHUNK = 1 << 30
from huggingface_hub import snapshot_download

HERE = Path(__file__).parent
QUESTION = ("This is a screenshot of a computer screen. Coloured rectangles with letter labels mark candidate "
            "capture regions for an ambient light system. Which labelled region covers exactly the main video or "
            "game picture the user is watching, and nothing else: no chat, sidebars, menus, page text, "
            "thumbnails or desktop wallpaper?")
LETTERS = "ABCDEF"


MOTION = {"multi": " The images are consecutive frames about half a second apart: the video picture changes between them, the page around it does not.",
          "hilite": " Areas that did not change over the last two seconds are darkened; areas that changed are shown at full brightness."}
EXTRA = ""


def options(n):
    return ["the region labelled %s" % LETTERS[i] for i in range(n)]


class Decider:
    def __init__(self):
        p = snapshot_download("Mapika/decider-2b-vision"); sys.path.insert(0, p)
        from decider.vision import VisionDecisionModel
        from decider.infer import Example, Q
        self.Example, self.Q = Example, Q
        self.m = VisionDecisionModel(p, grad_ckpt=False).cuda().eval()

    def __call__(self, img, n):
        ex = self.Example("Visual question about a screenshot.", [self.Q(QUESTION + EXTRA, options(n), 0)])
        inp = self.m.prepare([(img, ex)])
        return torch.softmax(self.m.slot_logits(inp)[0, :n].float(), -1)


class Clef:
    def __init__(self):
        p = snapshot_download("Cloudflare/clef-flash"); sys.path.insert(0, p)
        import joint_schema_model as j
        self.j = j
        self.m, self.proc = j.load_release_model(p, device="cuda")

    def __call__(self, img, n):
        rec = {"state": {"task": "Pick the capture region in the attached screenshot."}, "images": img if isinstance(img, list) else [img],
               "questions": {"region": {"type": "choice", "instructions": QUESTION + EXTRA,
                                        "criteria": {LETTERS[i]: o for i, o in enumerate(options(n))}}}}
        enc = self.j.encode_record(self.proc.tokenizer, rec, processor=self.proc)
        batch = self.j.collate_records([enc], self.proc.tokenizer.pad_token_id, torch.device("cuda"))
        logits = self.m(batch)[0][0]
        probs = logits.float().softmax(-1)
        order = enc.questions[0].option_ids
        return torch.stack([probs[order.index(LETTERS[i])] for i in range(n)])


class QwenJev:
    """LLM-as-Jev: numbered options, prefill 'Best answer: [', softmax option-digit logits."""

    def __init__(self, repo):
        from transformers import AutoModelForImageTextToText, AutoProcessor
        self.proc = AutoProcessor.from_pretrained(repo)
        self.m = AutoModelForImageTextToText.from_pretrained(repo, dtype=torch.bfloat16).cuda().eval()
        self.ids = [self.proc.tokenizer.convert_tokens_to_ids(str(i + 1)) for i in range(6)]

    def __call__(self, img, n):
        opts = "\n".join("[%d] %s" % (i + 1, o) for i, o in enumerate(options(n)))
        imgs = img if isinstance(img, list) else [img]
        msgs = [{"role": "user", "content": [{"type": "image"}] * len(imgs) + [{"type": "text", "text":
                 QUESTION + EXTRA + "\n\nOptions:\n" + opts + "\n\nAnswer only with its bracketed numeric identifier."}]}]
        prompt = self.proc.apply_chat_template(msgs, add_generation_prompt=True, enable_thinking=False) + "Best answer: ["
        inp = self.proc(text=[prompt], images=imgs, return_tensors="pt").to("cuda")
        logits = self.m(**inp).logits[0, -1]
        return torch.softmax(logits[self.ids[:n]].float(), -1)


class Heuristic:
    """No model: per 16 px block, many distinct colours = picture, few = UI/text. Score a box by
    purity^4 * area^0.3 (large, almost entirely picture). Reads the unmarked screen."""
    raw = True

    def __call__(self, img, n, cands=None):
        import numpy as np
        a = (np.asarray(img) >> 3).astype(np.int32)
        q = a[..., 0] * 1024 + a[..., 1] * 32 + a[..., 2]
        B = 16; h, w = q.shape[0] // B, q.shape[1] // B
        blk = q[: h * B, : w * B].reshape(h, B, w, B).transpose(0, 2, 1, 3).reshape(h, w, B * B)
        photo = np.array([[len(np.unique(blk[i, j])) > 40 for j in range(w)] for i in range(h)], float)
        s = []
        for x0, y0, x1, y1 in cands:
            r = photo[y0 // B: max(y0 // B + 1, y1 // B), x0 // B: max(x0 // B + 1, x1 // B)]
            sc = r.mean() ** 4 * (r.size ** 0.3)
            if getattr(self, "motion", None) is not None:
                mv = np.asarray(self.motion)[y0:y1, x0:x1] > 0
                sc *= (mv.mean() + 1e-3) ** 2
            s.append(sc)
        t = torch.tensor(s); return t / t.sum()


class Fit:
    """Heuristic v2: IoU with the main moving-picture region x edge contrast."""
    raw = True
    motion = None

    def __call__(self, img, n, cands=None):
        import numpy as np, region as R
        rgb = np.asarray(img); mot = (np.asarray(self.motion) > 0).astype(float)
        main = R.main_component(R.picture_mask(rgb, mot))
        t = torch.tensor([R.score_box(c, main, mot) for c in cands]) + 1e-6
        return t / t.sum()


MODELS = {"fit": Fit, "heuristic": Heuristic, "decider": Decider, "clef": Clef, "qwen4b": lambda: QwenJev("Qwen/Qwen3.5-4B"), "qwen2b": lambda: QwenJev("Qwen/Qwen3.5-2B")}


def main():
    ap = argparse.ArgumentParser(); ap.add_argument("model"); ap.add_argument("--size", type=int, default=1280); ap.add_argument("--limit", type=int); ap.add_argument("--mode", default="single", choices=["single", "multi", "hilite"])
    a = ap.parse_args()
    DATA = HERE / ("out" if a.mode == "single" else "mv")
    items = [json.loads(l) for l in open(DATA / "meta.jsonl")][: a.limit]
    global EXTRA; EXTRA = MOTION.get(a.mode, "")
    if a.mode == "multi" and a.model == "decider": sys.exit("decider takes one image")
    t0 = time.time(); m = MODELS[a.model](); load = time.time() - t0
    rows, lat = [], []
    with torch.inference_mode():
        for k, it in enumerate(items):
            raw = getattr(m, "raw", False)
            def get(name):
                im = Image.open(DATA / name).convert("RGB")
                return im if raw or a.size == im.width else im.resize((a.size, a.size * im.height // im.width), Image.LANCZOS)
            if raw:
                img = get(it["id"] + ".png")
                if a.mode != "single":
                    m.motion = Image.open(DATA / (it["id"] + ".motion.png"))
            elif a.mode == "multi":
                img = [get("%s-%d.marked.png" % (it["id"], k)) for k in range(4)]
            elif a.mode == "hilite":
                img = get(it["id"] + ".hilite.png")
            else:
                img = get(it["id"] + ".marked.png")
            n = len(it["cands"])
            torch.cuda.synchronize(); s = time.perf_counter()
            p = m(img, n, it["cands"]) if raw else m(img, n)
            torch.cuda.synchronize(); dt = time.perf_counter() - s
            if k >= 3:
                lat.append(dt)
            pick = int(p.argmax()); rows.append({"id": it["id"], "kind": it["kind"], "n": n, "answer": it["answer"],
                                                 "pick": pick, "conf": float(p[pick]), "ok": pick == it["answer"]})
    res = {"model": a.model, "mode": a.mode, "size": a.size, "n": len(rows), "load_s": round(load, 1),
           "acc": round(sum(r["ok"] for r in rows) / len(rows), 3),
           "lat_ms_p50": round(1000 * statistics.median(lat), 1), "lat_ms_p95": round(1000 * sorted(lat)[int(0.95 * len(lat))], 1),
           "vram_gb": round(torch.cuda.max_memory_allocated() / 2**30, 1),
           "conf_ok": round(statistics.mean([r["conf"] for r in rows if r["ok"]] or [0]), 2),
           "conf_bad": round(statistics.mean([r["conf"] for r in rows if not r["ok"]] or [0]), 2)}
    hi = [r for r in rows if r["conf"] >= 0.8]
    res["accept@0.8"] = {"coverage": round(len(hi) / len(rows), 2), "precision": round(sum(r["ok"] for r in hi) / len(hi), 3) if hi else None}
    res["by_kind"] = {k: round(statistics.mean(r["ok"] for r in rows if r["kind"] == k), 2) for k in sorted({r["kind"] for r in rows})}
    (HERE / "results").mkdir(exist_ok=True)
    with open(HERE / f"results/{a.model}-{a.mode}-{a.size}.json", "w") as f:
        json.dump({"summary": res, "rows": rows}, f, indent=1)
    print(json.dumps(res))


if __name__ == "__main__":
    main()

"""Write each scene's frame and 16-frame motion mask as raw bytes for examples/autoparity.rs."""
import json, os, sys
import numpy as np
from PIL import Image, PngImagePlugin
PngImagePlugin.MAX_TEXT_CHUNK = 1 << 30
src = sys.argv[1]; dst = f"raw-{src}"; os.makedirs(dst, exist_ok=True)
with open(f"{dst}/index.tsv", "w") as idx:
    for it in map(json.loads, open(f"{src}/meta.jsonl")):
        rgb = np.asarray(Image.open(f"{src}/{it['id']}.png").convert("RGB"))
        m = (np.asarray(Image.open(f"{src}/{it['id']}.motionraw16.png")) > 0).astype(np.uint8)
        rgb.tofile(f"{dst}/{it['id']}.rgb"); m.tofile(f"{dst}/{it['id']}.mask")
        v = it["video"]
        if it["kind"] == "youtube": v = [v[0], v[1], v[2], v[3] - 30]
        idx.write("\t".join([it["id"], it["kind"], str(rgb.shape[1]), str(rgb.shape[0])] + [str(x) for x in v]) + "\n")

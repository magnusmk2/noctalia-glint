# Capture-region benchmark

Measures how well a method finds the main video on a screen: picking among lettered
candidate boxes (`bench.py`) or finding the box directly (`direct2.py`, Glint's Auto mode).
112 synthetic screens over 7 layouts (Twitch, theatre, YouTube, desktop window,
picture-in-picture, letterbox, Discord) with CC-licensed stills as the video
(`stills/SOURCES.tsv`, `stills/CREDITS.tsv`; download them from the listed URLs).

    podman build -t glint-bench -f Containerfile .
    podman run --rm -v "$PWD":/bench:Z -e OUT=mv glint-bench sh -c \
      'python make_dataset.py 16 && python make_frames.py && python make_frames.py long 16'
    ./run.sh python direct2.py long frac0.9 v      # Auto mode
    ./run.sh python bench.py qwen4b --mode hilite   # a vision model (GPU)

`run.sh` passes the host NVIDIA GPU into the container without the container toolkit.
Results (2026-12-13): the motion heuristic beat every model tested; Auto finds the
video within IoU 0.9 on 97 % of screens (96 % on a held-out seed).

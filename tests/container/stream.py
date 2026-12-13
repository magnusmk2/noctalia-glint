"""Pixel-stream client, as Noctalia speaks it: HELLO, REQUEST, then BUFFER (+fd) and FRAME.
Prints `w h interval_ms` and the RGB at each x,y given as fractions: stream.py SOCK 0.2,0.5 ...
FRAMES=n keeps requesting n frames (default 2), as an open panel would."""
import os
import mmap, socket, struct, sys, time
s = socket.socket(socket.AF_UNIX, socket.SOCK_SEQPACKET)
s.connect(sys.argv[1])
s.send(struct.pack("<II", 1, 1))
bufs, frames = {}, []
for _ in range(int(os.environ.get("FRAMES", 2))):
    s.send(struct.pack("<II", 2, 0))
    while True:
        msg, fds, _, _ = socket.recv_fds(s, 64, 1)
        f = struct.unpack("<%dI" % (len(msg) // 4), msg)
        if f[0] == 1:
            bufs[f[1]] = (mmap.mmap(fds[0], f[2] * f[3] * 4, prot=mmap.PROT_READ), f[2], f[3])
        elif f[0] == 2:
            frames.append((time.monotonic(), f[1]))
            break
m, w, h = bufs[frames[-1][1]]
print(w, h, int((frames[-1][0] - frames[0][0]) * 1000 / (len(frames) - 1)))
for p in sys.argv[2:]:
    fx, fy = map(float, p.split(","))
    i = (int(fy * h) * w + int(fx * w)) * 4
    print(p, *m[i:i + 3])

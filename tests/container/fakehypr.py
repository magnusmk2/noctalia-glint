"""Fake Hyprland IPC socket for the Sway test desktop: answers j/monitors and j/clients
for one display (HEADLESS-1, W x H from argv) with one window, fullscreen when the file
/tmp/hypr.fs holds 2. Usage: fakehypr.py W H"""
import json, os, socket, sys
w, h = int(sys.argv[1]), int(sys.argv[2])
path = os.path.join(os.environ["XDG_RUNTIME_DIR"], "hypr", "fake", ".socket.sock")
os.makedirs(os.path.dirname(path), exist_ok=True)
if os.path.exists(path):
    os.unlink(path)
srv = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
srv.bind(path)
srv.listen(4)
while True:
    c, _ = srv.accept()
    cmd = c.recv(256).decode()
    try:
        fs = int(open("/tmp/hypr.fs").read().strip() or 0)
    except OSError:
        fs = 0
    if cmd == "j/monitors":
        out = [{"id": 0, "name": "HEADLESS-1", "x": 0, "y": 0, "width": w, "height": h, "scale": 1,
                "transform": 0, "activeWorkspace": {"id": 1}, "specialWorkspace": {"name": ""}}]
    elif cmd == "j/clients":
        out = [{"at": [0, 0], "size": [w, h], "workspace": {"id": 1}, "fullscreen": fs,
                "mapped": True, "hidden": False}]
    else:
        out = {}
    c.sendall(json.dumps(out).encode())
    c.close()

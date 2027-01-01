#!/usr/bin/env python3
"""Hands for a hidden desktop: hands.py "at 960 540, click, key w 0.5, text ab, move 20 0, wheel 1, wait 1".
It talks to the KWin at $WAYLAND_DISPLAY, which must run with KWIN_WAYLAND_NO_PERMISSION_CHECKS=1: see hidden-desktop.sh."""
import os, socket, struct, sys, time
if os.environ.get("AERO_HIDDEN") != "1": sys.exit("only for a hidden desktop: see hidden-desktop.sh")
KEYS = {"escape": 1, "enter": 28, "space": 57, "shift": 42, "tab": 15, "backspace": 14, "f8": 66, "f11": 87, "up": 103, "down": 108, "left": 105, "right": 106, "ctrl": 29, "altgr": 100}
for row, first in (("1234567890", 2), ("qwertyuiop", 16), ("asdfghjkl;'", 30), ("zxcvbnm,./", 44)):
    KEYS.update({c: first + i for i, c in enumerate(row)})
s = socket.socket(socket.AF_UNIX); s.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
def text(t): b = t.encode() + b"\0"; return struct.pack("<I", len(b)) + b + b"\0" * (-len(b) % 4)
def send(to, op, body=b""): s.sendall(struct.pack("<II", to, (8 + len(body)) << 16 | op) + body)
def read(until):
    data = b""
    while True:
        data += s.recv(65536)
        at = 0
        while len(data) - at >= 8:
            who, word = struct.unpack_from("<II", data, at); size = word >> 16
            if len(data) - at < size: break
            if who == until: return
            if who == 2 and word & 0xffff == 0:
                name, n = struct.unpack_from("<II", data, at + 8)
                if data[at + 16:at + 15 + n] == b"org_kde_kwin_fake_input": found.append(name)
            at += size
        data = data[at:]
found = []
send(1, 1, struct.pack("<I", 2)); send(1, 0, struct.pack("<I", 3)); read(3)
if not found: sys.exit("this desktop takes no input from programs")
send(2, 0, struct.pack("<I", found[0]) + text("org_kde_kwin_fake_input") + struct.pack("<II", 4, 4))
send(4, 0, text("hands") + text("a test"))
fix = lambda v: struct.pack("<i", int(float(v) * 256))
def key(code, down): send(4, 10, struct.pack("<II", code, down))
def tap(code, seconds=0.03): key(code, 1); time.sleep(seconds); key(code, 0); time.sleep(0.03)
for part in ",".join(sys.argv[1:]).split(","):
    verb, *a = part.split()
    if verb == "at": send(4, 9, fix(a[0]) + fix(a[1]))
    elif verb == "move": send(4, 1, fix(a[0]) + fix(a[1]))
    elif verb == "click":
        for down in (1, 0): send(4, 2, struct.pack("<II", {"left": 0x110, "right": 0x111, "middle": 0x112}[a[0] if a else "left"], down)); time.sleep(0.05)
    elif verb == "wheel": send(4, 3, struct.pack("<I", 0) + fix(float(a[0]) * -15))
    elif verb == "key": tap(KEYS[a[0]], float(a[1]) if len(a) > 1 else 0.03)
    elif verb in ("hold", "free"): key(KEYS[a[0]], verb == "hold")
    elif verb == "text": [tap(KEYS[c]) for c in a[0]]
    elif verb == "wait": time.sleep(float(a[0]))
    else: sys.exit(f"what is '{verb}'?")
    time.sleep(0.02)
time.sleep(0.1)

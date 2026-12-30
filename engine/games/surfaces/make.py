"""Makes the scene that shows the game's surfaces: two sheets, and one model whose faces have different ones.
Run it with `python3 make.py`. The files that it makes aren't kept in Git."""
import json, math, os, struct, zlib
here = os.path.dirname(os.path.abspath(__file__))
os.makedirs(here + "/surfaces", exist_ok=True)
os.makedirs(here + "/assets", exist_ok=True)
N = 256

def png(name, at):
    rows = b"".join(b"\0" + b"".join(bytes(at(x, y)) for x in range(N)) for y in range(N))
    part = lambda kind, data: struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    head = part(b"IHDR", struct.pack(">IIBBBBB", N, N, 8, 2, 0, 0, 0))
    open(f"{here}/surfaces/{name}.png", "wb").write(b"\x89PNG\r\n\x1a\n" + head + part(b"IDAT", zlib.compress(rows)) + part(b"IEND", b""))

def seam(x, y):
    row = y // 32
    return y % 32 < 3 or (x + row % 2 * 32) % 64 < 3
def brick(x, y):
    if seam(x, y):
        return 70, 70, 75
    v = 120 + (((x + y // 32 % 2 * 32) // 64 % 4 * 7 + y // 32 * 13) * 37 % 40)
    return v + 5, v, v - 8
png("checks", lambda x, y: (128,) * 3 if (x // 32 + y // 32) % 2 else (160,) * 3)
png("bricks", brick)
png("bricks-h", lambda x, y: (40,) * 3 if seam(x, y) else (200,) * 3)
open(here + "/surfaces/surfaces.txt", "w").write("# NUMBER NAME METRES BUMP SHINE\n1 checks 2.0 0 0\n2 bricks 2.0 0.6 0.2\n")

place, normal, uv, color, corners = [], [], [], [], []
def quad(at, right, up, size, number, tint):
    """A flat face around `at`."""
    n = [right[1] * up[2] - right[2] * up[1], right[2] * up[0] - right[0] * up[2], right[0] * up[1] - right[1] * up[0]]
    first = len(place)
    for a, b in ((-.5, -.5), (.5, -.5), (.5, .5), (-.5, .5)):
        p = [at[i] + right[i] * a * size[0] + up[i] * b * size[1] for i in range(3)]
        place.append(p)
        normal.append(n)
        # Ground lies along X and Z, and on walls V goes down.
        uv.append([p[0], p[2]] if abs(n[1]) > .7 else [p[0] * abs(right[0]) + p[2] * abs(right[2]), -p[1]])
        color.append([*tint, number / 255 if number else 1.0])
    corners.extend(first + i for i in (0, 1, 2, 0, 2, 3))
def box(at, size, numbers, tint):
    x, y, z = [s / 2 for s in size]
    for way, right, up, s in (((0, y, 0), (1, 0, 0), (0, 0, -1), (size[0], size[2])),
                              ((0, 0, z), (1, 0, 0), (0, 1, 0), (size[0], size[1])), ((0, 0, -z), (-1, 0, 0), (0, 1, 0), (size[0], size[1])),
                              ((x, 0, 0), (0, 0, -1), (0, 1, 0), (size[2], size[1])), ((-x, 0, 0), (0, 0, 1), (0, 1, 0), (size[2], size[1]))):
        quad([at[i] + way[i] for i in range(3)], right, up, s, numbers[0 if way[1] else 1], tint)
def model(name):
    parts = [struct.pack(f"<{len(l) * k}f", *[v for e in l for v in e]) for l, k in ((place, 3), (normal, 3), (uv, 2), (color, 4))]
    parts.append(struct.pack(f"<{len(corners)}I", *corners))
    views, at = [], 0
    for p in parts:
        views.append({"buffer": 0, "byteOffset": at, "byteLength": len(p)})
        at += len(p)
    kinds = ("VEC3", "VEC3", "VEC2", "VEC4", "SCALAR")
    list_ = [{"bufferView": i, "componentType": 5125 if i == 4 else 5126, "count": len(corners) if i == 4 else len(place), "type": k} for i, k in enumerate(kinds)]
    list_[0].update(min=[min(p[i] for p in place) for i in range(3)], max=[max(p[i] for p in place) for i in range(3)])
    text = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0, "name": name}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0, "NORMAL": 1, "TEXCOORD_0": 2, "COLOR_0": 3}, "indices": 4, "material": 0}]}],
            "materials": [{"name": "vinyl", "pbrMetallicRoughness": {"metallicFactor": 0, "roughnessFactor": 0.8}}],
            "accessors": list_, "bufferViews": views, "buffers": [{"byteLength": at}]}
    text = json.dumps(text).encode()
    text += b" " * (-len(text) % 4)
    data = b"".join(parts)
    open(f"{here}/assets/{name}.glb", "wb").write(struct.pack("<4sII", b"glTF", 2, 28 + len(text) + len(data)) + struct.pack("<I4s", len(text), b"JSON") + text + struct.pack("<I4s", len(data), b"BIN\0") + data)
    for l in (place, normal, uv, color, corners):
        l.clear()

quad((0, 0, 0), (1, 0, 0), (0, 0, -1), (40, 40), 1, (.25, .23, .22))
box((-4, 2, -4), (5, 4, 4), (1, 2), (.75, .35, .2))
box((3, 1.5, -6), (4, 3, 3), (2, 0), (.2, .45, .65))
model("corner")
# Many small ones, so that far away there are coarser versions.
for i in range(400):
    a = i * 2.4
    r = .3 * math.sqrt(i)
    box((r * math.cos(a), .15 + .1 * (i % 5), r * math.sin(a)), (.4, .3 + .2 * (i % 5), .4), (i % 3, (i + 1) % 3), (.7, .6, .4))
model("heap")
open(here + "/start.aero", "w").write("""# Made by make.py: the game's surfaces, near and far.
add sky sky hour=15 fog=400
add prefs graphics level=5 lasting
add view place position=2,1.7,7 rotation=8,-6 camera
add corner place model shape=corner.glb
add far place position=30,0,-60 model shape=corner.glb
add heap place position=9,0,-8 model shape=heap.glb
add heap2 place position=-14,0,-50 model shape=heap.glb
add none place position=-3.5,0.5,1.5 model shape=box tint=0.9,0.8,0.2
""")

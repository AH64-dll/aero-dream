"""old_scene.py NUMBER OUT: turns one of the five scenes of the first engine (scenes/01.json ..) into a game folder,
to compare both engines. Station, atrium, aquarium, rooftop, coast. Needs numpy."""
import json, math, os, struct, sys, zlib
import numpy as np

root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../..")
number, out = int(sys.argv[1]), sys.argv[2]
doc = json.load(open(f"{root}/scenes/{number:02}.json"))
os.makedirs(out, exist_ok=True)
albedo = {}
for line in open(f"{root}/scenes/water-study.aero"):
    parts = line.split("\t")
    if len(parts) > 5 and parts[1] == "material":
        values = dict(p.split("=") for p in parts[5].split(";"))
        albedo[parts[0]] = ([float(x) for x in values["albedo"].split(",")], float(values["roughness"]))
line_ = lambda c: ((np.asarray(c, float) + 0.055) / 1.055) ** 2.4 * (np.asarray(c) > 0.04045) + np.asarray(c, float) / 12.92 * (np.asarray(c) <= 0.04045)


def png(path, w, h, rgb):
    raw = b"".join(b"\0" + rgb[y * w * 3:(y + 1) * w * 3] for y in range(h))
    chunk = lambda k, d: struct.pack(">I", len(d)) + k + d + struct.pack(">I", zlib.crc32(k + d))
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b"")
    if path:
        open(path, "wb").write(data)
    return data


def glb(name, pos, normal, index, color=None, uv=None, maps=None, thin=False):
    blob, views, accessors, attributes = b"", [], [], {}

    def put(a, kind, target=None, limits=False):
        nonlocal blob
        a = np.ascontiguousarray(a)
        views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": a.nbytes})
        blob += a.tobytes() + b"\0" * (-a.nbytes % 4)
        one = {"bufferView": len(views) - 1, "componentType": 5126 if a.dtype == np.float32 else 5125, "count": len(a) if kind != "SCALAR" else a.size, "type": kind}
        if limits:
            one["min"], one["max"] = a.min(0).tolist(), a.max(0).tolist()
        accessors.append(one)
        return len(accessors) - 1

    attributes["POSITION"] = put(pos.astype(np.float32), "VEC3", limits=True)
    attributes["NORMAL"] = put(normal.astype(np.float32), "VEC3")
    if color is not None:
        attributes["COLOR_0"] = put(line_(color).astype(np.float32), "VEC3")
    if uv is not None:
        attributes["TEXCOORD_0"] = put(uv.astype(np.float32), "VEC2")
    indices = put(index.astype(np.uint32).reshape(-1), "SCALAR")
    pbr = {"metallicFactor": 0.0, "roughnessFactor": 0.6}
    material = {"pbrMetallicRoughness": pbr, "doubleSided": thin}
    doc = {"asset": {"version": "2.0"}, "scene": 0, "scenes": [{"nodes": [0]}], "nodes": [{"mesh": 0}],
           "meshes": [{"primitives": [{"attributes": attributes, "indices": indices, "material": 0}]}], "materials": [material]}
    if maps and uv is not None:
        images = []
        for key, place in (("albedo_z", (pbr, "baseColorTexture")), ("normal_z", (material, "normalTexture")), ("orm_z", (pbr, "metallicRoughnessTexture"))):
            if key in maps:
                data = png(None, maps["width"], maps["height"], zlib.decompress(bytes.fromhex(maps[key])))
                views.append({"buffer": 0, "byteOffset": len(blob), "byteLength": len(data)})
                blob += data + b"\0" * (-len(data) % 4)
                images.append({"bufferView": len(views) - 1, "mimeType": "image/png"})
                place[0][place[1]] = {"index": len(images) - 1}
        doc["images"], doc["textures"] = images, [{"source": i} for i in range(len(images))]
    doc |= {"buffers": [{"byteLength": len(blob)}], "bufferViews": views, "accessors": accessors}
    head = json.dumps(doc).encode()
    head += b" " * (-len(head) % 4)
    body = struct.pack("<II", len(head), 0x4E4F534A) + head + struct.pack("<II", len(blob), 0x004E4942) + blob
    open(f"{out}/{name}.glb", "wb").write(struct.pack("<III", 0x46546C67, 2, 12 + len(body)) + body)


def grid(rows, stride, m):
    k = [i * stride + j for i in range(rows - 1) for j in range(stride - 1)]
    return np.array([[a, a + stride, a + 1, a + stride, a + stride + 1, a + 1] for a in k]).reshape(-1, 3)


unit = lambda v: v / np.maximum(np.linalg.norm(v, axis=-1, keepdims=True), 1e-9)


def outward(pos, normal, index):
    """Turns triangles so that they face where their normals do."""
    a, b, c = (pos[index[:, i]] for i in range(3))
    wrong = (np.cross(b - a, c - a) * normal[index].mean(1)).sum(1) < 0
    index = index.copy()
    index[wrong] = index[wrong][:, ::-1]
    return index


def builtin(kind):
    if kind in ("box", "bevel"):
        points = [-1, 1] if kind == "box" else [-1.0, -0.96, -0.90, -0.82, 0.82, 0.90, 0.96, 1.0]
        n = len(points)
        pos, normal, index = [], [], []
        for axis in range(3):
            for side in (-1, 1):
                index.append(grid(n, n, None) + len(pos))
                for a in points:
                    for b in points:
                        v = np.zeros(3)
                        v[axis], v[(axis + 1) % 3], v[(axis + 2) % 3] = side, a, b
                        core = np.clip(v, -0.82, 0.82)
                        way = np.eye(3)[axis] * side if kind == "box" else unit(v - core)
                        pos.append(v if kind == "box" else core + 0.18 * way)
                        normal.append(way)
        return np.array(pos), np.array(normal), np.concatenate(index)
    profile = {"sphere": [(-math.cos(i * math.pi / 24), math.sin(i * math.pi / 24)) for i in range(25)],
               "tube": [(-1, 0), (-1, .95), (-.98, 1), (.98, 1), (1, .95), (1, 0)],
               "dome-refined": [(math.sin(i * math.pi / 80) * 2 - 1, math.cos(i * math.pi / 80)) for i in range(41)]}[kind]
    pos, normal = [], []
    for i, (h, r) in enumerate(profile):
        a, b = profile[max(i - 1, 0)], profile[min(i + 1, len(profile) - 1)]
        for j in range(49):
            c, s = math.cos(j * math.tau / 48), math.sin(j * math.tau / 48)
            pos.append((r * c, h, r * s))
            normal.append((c * r, h, s * r) if kind == "sphere" else ((b[0] - a[0]) * c, a[1] - b[1], (b[0] - a[0]) * s))
    return np.array(pos), unit(np.array(normal)), grid(len(profile), 49, None)


def meadow():
    rng = np.random.default_rng(1)
    pos, normal, color, index = [], [], [], []
    for i in range(330):
        x, z, y, a, r = *(rng.random(2) * 1.92 - 0.96), rng.random() * 1.45 - 0.72, rng.random() * math.tau, 0.016 + rng.random() * 0.033
        k, g = len(pos), 98 + rng.random() * 105
        pos += [(x - r, -1, z), (x + r, -1, z), (x + r * math.cos(a), y, z + r * math.sin(a))]
        normal += [(0, .8, .6)] * 3
        color += [(g / 2, g, 32)] * 3
        index.append((k, k + 1, k + 2))
        if i % 4 == 0:
            k, petals = len(pos), [(250, 244, 218), (252, 195, 65), (255, 184, 209), (180, 185, 253)][i // 4 % 4]
            pos.append((x, y + .1, z)), normal.append((0, 1, 0)), color.append((233, 169, 48))
            for p in range(10):
                c, s, w = math.cos(p * math.tau / 10 + a), math.sin(p * math.tau / 10 + a), r * (1.5 if p % 2 else 2.7)
                pos.append((x + c * w, y + .18, z + s * w)), normal.append(unit(np.array((c * .16, .96, s * .16)))), color.append(petals)
                index.append((k, k + 1 + (p + 1) % 10, k + 1 + p))
    return np.array(pos, float), np.array(normal, float), np.array(index), np.array(color) / 255


templates = {t["id"]: t for t in doc["templates"]}
styles = [templates.get(o.get("instance"), o) for o in doc["objects"]]
thin = {s["mesh"].split(":")[-1] for s in styles if s["finish"] in ("foliage", "wind-blades", "grass", "caustic")}
maps = {m["id"]: m for m in doc.get("surface_maps", [])}
pictured = {m["id"] for m in doc["meshes"] if m.get("surface_map") in maps and ("uv16" in m or m.get("uvs"))}
for m in doc["meshes"]:
    if "v12" in m:
        raw = np.frombuffer(bytes.fromhex(m["v12"]), np.uint8).reshape(-1, 12)
        pos = raw[:, :6].copy().view("<i2") / 32767
        normal, color = unit(raw[:, 6:9].copy().view(np.int8) / 127), raw[:, 9:12] / 255
        index = np.frombuffer(bytes.fromhex(m["i16"]), "<u2").reshape(-1, 3).astype(int)
        uv = None
        if "uv16" in m:
            uv = np.frombuffer(bytes.fromhex(m["uv16"]), "<u2").reshape(-1, 2) / 65535 * m.get("uv_scale", [1, 1])
    else:
        pos, normal, index = np.array(m["positions"], float), np.array(m["normals"], float), np.array(m["indices"]).reshape(-1, 3)
        color = np.array(m["colors"])[:, :3] / 255 if m.get("colors") else None
        uv = np.array(m["uvs"], float) if m.get("uvs") else None
    glb(m["id"], pos, normal, outward(pos, normal, index), color, uv, maps.get(m.get("surface_map")), m["id"] in thin)
for kind in {s["mesh"] for s in styles} & {"box", "bevel", "sphere", "tube", "dome-refined"}:
    pos, normal, index = builtin(kind)
    glb("old-" + kind, pos, normal, outward(pos, normal, index))
if any(s["mesh"] == "meadow-refined" for s in styles):
    pos, normal, index, color = meadow()
    glb("old-meadow-refined", pos, normal, index, color, thin=True)

FINISH = {"metal": "metal=1", "glass": "clear=0.9", "filter-glass": "clear=0.85", "laminated-glass": "clear=0.85", "opal-glass": "clear=0.6 waxy=0.5",
          "silvered-glass": "metal=1", "pearlescent": "coat=0.6", "wet-porcelain": "coat=1", "foliage": "waxy=0.5", "wind-blades": "waxy=0.5",
          "paper-screen": "waxy=0.8", "caustic": "clear=0.9"}
say = lambda *v: ",".join(f"{x:.6g}" for x in v)
lights, air, camera = doc["lights"], doc["environment"]["atmosphere"], doc["camera"]
lines = [f"# {doc['id']}, from scenes/{number:02}.json by scripts/old_scene.py"]
way = unit(np.array(lights["sun_direction"], float))
turn = lambda d: say(math.degrees(math.atan2(-d[0], -d[2])), math.degrees(math.asin(d[1])))
color = np.array(lights["sun_color"]) / 255
lines += [f"add sun sky hour=12 clouds=0.45 fog={14 / max(lights['daylight']['extinction'], 1e-4):.0f} look",
          f"add sunlight place rotation={turn(way)} light kind=2 color={say(*line_(color))} power={lights['sun_intensity'] * 24:.0f} reach=1000"]
eye, target = np.array(camera["eye"], float), np.array(camera["target"], float)
lines.append(f"add eye place position={say(*eye)} rotation={turn(unit(target - eye))} camera angle={math.radians(camera["fov"]):.4f} controls")
for i, l in enumerate(lights.get("local_lights", [])):
    lines.append(f"add lamp-{i} place position={say(*l['position'])} light color={say(*l['color'])} power={l['power'] * 60:.0f} reach={l['radius'] * 2:.1f} size={l['softness'] * 0.3:.2f}")
if "canal_bounds" in air:
    x0, z0, x1, z1, y = air["canal_bounds"]
    c = np.array(air["water_color"])
    lines.append(f"add water place position={say((x0 + x1) / 2, y - 1, (z0 + z1) / 2)} water half={say((x1 - x0) / 2, 1, (z1 - z0) / 2)} open=1 wave_amp=0.02 wave_freq=3 clear=6 color={say(*c)}")
if "water_volume" in air:
    a, b = np.array(air["water_volume"], float).reshape(2, 3)
    a, b = np.minimum(a, b), np.maximum(a, b)
    lines.append(f"add tank place position={say(*(a + b) / 2)} water half={say(*(b - a) / 2)} clear=12 color={say(*np.array(air['water_color']))}")
things = {o["id"]: o for o in doc["objects"]}


def times(a, b):
    v = a[3] * b[:3] + b[3] * a[:3] + np.cross(a[:3], b[:3])
    return np.append(v, a[3] * b[3] - a[:3] @ b[:3])


def world(o):
    """Where it is without its parents, whose sizes didn't count for it."""
    at, turned = np.array(o["position"], float), np.array(o["rotation"], float)
    while "parent" in o:
        o = things[o["parent"]]
        q = np.array(o["rotation"], float)
        at = np.array(o["position"]) + at + 2 * np.cross(q[:3], np.cross(q[:3], at) + q[3] * at)
        turned = times(q, turned)
    return at, turned


for o, s in zip(doc["objects"], styles):
    base, rough = albedo[s["material"]]
    if "tint_srgb" in s:
        base = line_(np.array(s["tint_srgb"]) / 255)
    if "clear" in FINISH.get(s["finish"], ""):
        # The old engine laid glass over a picture as a thin film, so its colours were stronger than those of real glass.
        base = np.array(base, float) ** 0.2
    mesh = s["mesh"].split(":")[-1] if s["mesh"].startswith("custom:") else "old-" + s["mesh"]
    glow = " glow=4" if s["finish"] == "glow" else ""
    at, turned = world(o)
    size = np.array(o["size"], float) / 2
    look = f"{glow} material color={say(*base)} roughness={s.get('surface_roughness', rough):.2f} {FINISH.get(s['finish'], '')}"
    if mesh in pictured:
        # A material of its own would take the place of the pictures in the file.
        look = f" tint={say(*base, 1)}{glow}"
    lines.append(f"add {o['id']} place position={say(*at)} rotation={say(*turned)} scale={say(*size)} model shape={mesh}.glb{look}")
open(f"{out}/start.aero", "w").write("\n".join(lines) + "\n")
print(f"{out}: {len(doc['objects'])} things, {len(doc['meshes'])} meshes")

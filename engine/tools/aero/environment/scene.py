"""Generate plain GLBs and one marked block of start.aero from environment.json."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import sys
import subprocess
import tempfile

# An isolated interpreter loads only the engine's library, never the game directory.
sys.path.insert(0, str(Path(__file__).resolve().parent))
from geometry import build, vec, number, count, add
from placement import Surface, validate
from spread import copies, spread
from texturing import inputs, read_map

SURFACES = {"standard":0, "meadow":2, "stone":3, "timber":4, "ceramic":5}
BEGIN = "# aero-environment v1 "
END = "# end aero-environment"
EXAMPLE = {
    "version": 1, "seed": 8,
    "objects": [
        {"id":"tower","kind":"facade","position":[-3,0,-10],"radius":1.6,"height":7,"floors":5,"bays":16,"taper":.18,"glass":"54909c"},
        {"id":"steps","kind":"stairs","position":[-1,0,-8],"radius":1,"steps":20,"pitch":.16,"turn":260},
        {"id":"kiosk","kind":"facade","position":[3,0,-9],"radius":1.6,"height":2.55,"arc":285,"start":42,"bays":13},
        {"id":"planter","kind":"profile","position":[1.2,0,-5],"rings":[[0,.24],[.5,.36],[.58,.36],[.58,.32],[.5,.31]],"color":"ba6844"},
        {"id":"rail","kind":"sweep","position":[0,0,-6],"path":[[0,0,0],[0,.9,0],[.1,1,0],[1,1,0]],"radius":.038,"color":"bb9362"},
        {"id":"daisies","kind":"scatter","position":[-1,0,-5],"area":[2,2],"height":.2,"count":80,"color":"759436","flowers":["fff8e8","f9c146"]},
    ]
}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def dump(o):
    return json.dumps(o, indent=2, allow_nan=False) + "\n"


def atomic_write(path, data):
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = None
    try:
        with tempfile.NamedTemporaryFile(dir=path.parent, delete=False, suffix=".part") as f:
            tmp = Path(f.name)
            f.write(data)
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, path)
    finally:
        if tmp is not None:
            tmp.unlink(missing_ok=True)


def split_world(raw):
    text = raw.decode("utf-8")
    if BEGIN not in text and END not in text:
        return text + ("" if not text or text.endswith("\n") else "\n"), "", ""
    if text.count(BEGIN) != 1 or text.count(END) != 1:
        raise ValueError("ambiguous generated block in start.aero")
    before, remainder = text.split(BEGIN)
    old, tail = remainder.split(END)
    digest, _, body = old.partition("\n")
    body = body.replace("\r\n", "\n")
    if sha(body.encode()) != digest.strip():
        raise ValueError("manual change in generated block. Move it after the end marker and restore the block before applying")
    return before, body, tail[2:] if tail.startswith("\r\n") else tail.removeprefix("\n")


def transform(p, pos, yaw):
    a = math.radians(yaw)
    u, v = math.cos(a), math.sin(a)
    x, y, z = p
    return add(pos, (u*x + v*z, y, u*z - v*x))


def unique(items):
    out = {}
    for key, val in items:
        if key in out:
            raise ValueError(f"duplicate JSON key {key!r}")
        out[key] = val
    return out


def ask_game(root, options, lines, option):
    """One answer of a private run of the game. The question goes into a file, since a command line has no room for thousands."""
    cli = os.environ.get("AERO_SURVEY_CLI")
    if not cli:
        raise ValueError("use aero environment GAME --live-checks for runtime targets")
    with tempfile.TemporaryDirectory() as folder:
        file = Path(folder) / "asked.txt"
        file.write_text("".join(line + "\n" for line in lines), encoding="utf-8")
        result = subprocess.run([cli, "survey", str(root), *options, f"--{option}={file}"], capture_output=True, encoding="utf-8", errors="replace")
    if result.returncode:
        raise ValueError("survey failed: " + result.stderr.strip())
    return json.loads(result.stdout)


def survey(root, rays, points):
    row = ask_game(root, [f"--rays={rays[0]},{rays[1]}"] if rays else [], [f"{x},{z}" for x, z in points], "points")
    if row["tick"] != 1 or len(row["samples"]) != len(points):
        raise ValueError("survey returned an unexpected tick or count")
    return row["samples"]


class Ground:
    """What objects can be put on: a height, an object that comes earlier, or the land of the running game."""
    def __init__(self, root, meshes, is_live):
        self.root, self.meshes, self.is_live = root, meshes, is_live
        self.sizes = {}

    def learn(self, objects):
        """Asks the game once how large all the models are that it alone knows."""
        names = set()
        for o in objects:
            if isinstance(o, dict) and o.get("kind") in ("model", "spread"):
                some = o.get("models", []) if o["kind"] == "spread" else [o.get("model")]
                names.update(n for n in (some if isinstance(some, list) else []) if isinstance(n, str))
        names = sorted(game_model(self.root, n) for n in names)
        if names and self.is_live:
            for row in ask_game(self.root, [], names, "sizes")["sizes"]:
                self.sizes[row["model"]] = row["min_m"], row["max_m"]

    def foot(self, model):
        """How far below its origin a model stands. Some have it at the foot, with roots below, and some in the middle."""
        if model not in self.sizes:
            raise ValueError("on needs --live-checks here, since only the running game knows how large models are")
        low, high = self.sizes[model]
        return 0 if -low[1] < .12*(high[1]-low[1]) else -low[1]

    def deep(self, p, sink):
        """How far one of many goes into the ground: a share of its height, and more on a slope, where it would stand on
        one edge. What has roots below its origin is made for slopes."""
        if not self.foot(p["model"]):
            return 0
        low, high = self.sizes[p["model"]]
        wide = (high[0]-low[0] + high[2]-low[2]) / 4
        return p["scale"] * min(sink*(high[1]-low[1]) + .4*wide*p["slope"], .6*(high[1]-low[1]))

    def box(self, spots):
        """Around models at (position, yaw, model, scale), or nothing where the game wasn't asked."""
        if any(s[2] not in self.sizes for s in spots):
            return None, None
        ends = []
        for pos, yaw, model, size in spots:
            low, high = self.sizes[model]
            for k in range(8):
                corner = [(high if k >> i & 1 else low)[i]*size[i] for i in range(3)]
                ends.append(transform(corner, pos, yaw))
        axes = list(zip(*ends))
        return [round(min(a), 6) for a in axes], [round(max(a), 6) for a in axes]

    def under(self, on, points):
        """The height and the normal below each [x, z], or None where there is nothing."""
        if type(on) in (int, float):
            return [(number(on, -100000, 100000, "on"), (0, 1, 0))] * len(points)
        if on == "land":
            if not self.is_live:
                raise ValueError("on land needs --live-checks, since only the running game knows its land")
            return [(s["height_m"], s["normal"]) if s["hit"] else None for s in survey(self.root, None, points)] if points else []
        if not isinstance(on, str) or on not in self.meshes:
            raise ValueError("on takes a height in metres, \"land\" or the id of a generated object that comes earlier")
        return [self.meshes[on].at(x, z) for x, z in points]


def words(text, what):
    if not isinstance(text, str) or not text.strip() or len(text) > 2000 or any(c in text for c in "\"\\\r\n"):
        raise ValueError(f"{what} needs one line of text without double quotes")
    return text


def game_model(root, name):
    """A model of the game or a shape in words. Files have to be there, and words are checked by the game."""
    words(name, "model")
    if re.fullmatch(r"\S+\.(glb|gltf|obj|vrm)", name, re.I):
        path = (root / name).resolve()
        if not path.is_relative_to(root.resolve()) or not path.is_file():
            raise ValueError(f"there is no model {name!r} in the game")
    return name


def sizes(n):
    n = [n]*3 if type(n) in (int, float) else n
    return tuple(number(x, .0001, 10000, "scale") for x in vec(n))


def place(name, pos, yaw, shape, size=(1, 1, 1), more=""):
    """One line of the world."""
    def text(v):
        return ",".join(format(n, ".8g") for n in v)
    grown = "" if size == (1, 1, 1) else f" scale={text(size)}"
    return f'add {name} place position={text(pos)} rotation={yaw:.8g}{grown} model shape="{shape}"{more}'


def flag(o, key):
    value = o.get(key, False)
    if type(value) is not bool:
        raise ValueError(f"{key} must be true or false")
    return value


def generate(root, apply=False, before_commit=None, live_checks=False):
    source = root / "start.aero"
    request = root / "environment.json"
    raw = source.read_bytes()
    config = request.read_bytes()
    doc = json.loads(config.decode("utf-8-sig"), object_pairs_hook=unique)
    if not isinstance(doc, dict) or type(doc.get("version")) is not int or doc["version"] != 1 or not isinstance(doc.get("objects"), list):
        raise ValueError("expected version 1 and a list of objects")
    if set(doc) - {"version", "objects", "seed", "checks", "materials"}:
        raise ValueError("unknown top-level field in environment.json")
    checks = doc.get("checks", [])
    if not isinstance(checks, list):
        raise ValueError("checks must be an array")
    targets = {c["target"] for c in checks if isinstance(c, dict) and
               c.get("kind") == "support" and isinstance(c.get("target"), str)}
    targets |= {o["on"] for o in doc["objects"] if isinstance(o, dict) and isinstance(o.get("on"), str)}
    meshes, table = {}, {}
    ground = Ground(root, meshes, live_checks)
    ground.learn(doc["objects"])
    textures = {}
    presets = doc.get("materials", {})
    if not isinstance(presets, dict):
        raise ValueError("materials must be an object")
    for key, preset in presets.items():
        if not re.fullmatch(r"[a-z][a-z0-9_-]{0,47}", key) or not isinstance(preset, dict) or not preset:
            raise ValueError(f"invalid material {key!r}")
        if set(preset) - {"surface", "color", "roughness", "maps", "tile_m", "metallic"}:
            raise ValueError(f"materials.{key} accepts surface, color, roughness, metallic, maps and tile_m")
        inputs(root, preset, textures, f"materials.{key}")
        if preset.get("surface", "standard") not in tuple(SURFACES):
            raise ValueError(f"materials.{key}.surface must be one of " + ", ".join(SURFACES))
        if "color" in preset and (not isinstance(preset["color"], str) or
                                  not re.fullmatch(r"#?[a-fA-F0-9]{6}", preset["color"])):
            raise ValueError(f"materials.{key}.color needs six hexadecimal digits")
        number(preset.get("roughness", .55), 0, 1, f"materials.{key}.roughness")
    seed = count(doc.get("seed", 1), 0, 2**32 - 1, "seed")
    before, old, after = split_world(raw)
    manual = set(re.findall(r"(?mi)^\s*add\s+([\w-]+)", before + "\n" + after))
    names = {n.lower() for n in manual}
    old_lines = {line.split()[1]: line for line in old.splitlines() if line.startswith("add ")}
    rows, lines, pending = [], [], {}
    folder = root / "generated"
    if folder.resolve().parent != root.resolve() or folder.is_symlink() or source.is_symlink():
        raise ValueError("generated and start.aero must stay inside the game")
    for index, o in enumerate(doc["objects"]):
        if not isinstance(o, dict):
            raise ValueError(f"object {index+1} must be an object")
        name = o.get("id", "")
        if not isinstance(name, str) or not re.fullmatch(r"[a-z][a-z0-9_-]{0,47}", name) or name in names:
            raise ValueError(f"object {index+1} needs a unique lowercase id, got {name!r}")
        names.add(name)

        def finish(row, new):
            """Names each of its places and tells what changed. All need names that nobody else has."""
            called = [name] + [f"{name}-{k}" for k in range(2, len(new)+1)]
            for other in called[1:]:
                if other in names:
                    raise ValueError(f"{name}: its copy {other} has the name of something else")
                names.add(other)
            made = [make(n) for n, make in zip(called, new)]
            lines.extend(made)
            old_ones = [old_lines.get(n) for n in called]
            row["status"] = ("new" if old_ones[0] is None else "unchanged" if made == old_ones and not row.pop("is_new", False)
                             and f"{name}-{len(new)+1}" not in old_lines else "changed")
            row.pop("is_new", None)
            row["copies"] = len(new)
            rows.append(row)
            return called

        if o.get("kind") in ("model", "spread"):
            try:
                solid = " body kind=0" if flag(o, "solid") else ""
                look = f' material="{words(o["look"], "look")}"' if "look" in o else ""
                if o["kind"] == "spread":
                    for model in o.get("models", []):
                        game_model(root, model)
                    local = count(o.get("seed", seed), 0, 2**32 - 1, "seed")
                    found = spread(o, int(sha(f"{local}:{name}".encode())[:16], 16), table, lambda points: ground.under(o.get("on", 0), points))
                    if not found:
                        raise ValueError("no place fits. Check area, max_slope_deg, height_range and keep_off")
                    sink = number(o.get("sink", 0), 0, 1, "sink")
                    if sink and "on" not in o:
                        raise ValueError("sink needs on, since it counts from what is below")
                    spots = [(add(p["position"], (0, -ground.deep(p, sink), 0)) if "on" in o else p["position"], p["yaw"], p["model"], (p["scale"],)*3) for p in found]
                    row = dict(id=name, wanted=o["count"])
                else:
                    extra = set(o) - {"id", "kind", "model", "position", "yaw", "scale", "look", "on", "repeat", "solid"}
                    if extra:
                        raise ValueError("unknown parameter(s) " + ", ".join(sorted(extra)))
                    model, size = game_model(root, o["model"]), sizes(o.get("scale", 1))
                    spots = [(p, turn, model, size) for p, turn in spots_of(o, ground)]
                    row = dict(id=name, model=model)
                if "on" in o:
                    spots = [(add(p, (0, ground.foot(model)*size[1], 0)), turn, model, size) for p, turn, model, size in spots]
                low, high = ground.box(spots)
                row.update(position_m=list(spots[0][0]), yaw_deg=spots[0][1], min_m=low, max_m=high)
                called = finish(row, [lambda n, s=s: place(n, s[0], s[1], s[2], s[3], look + solid) for s in spots])
                for one, spot in zip(called, spots):
                    low, high = ground.box([spot])
                    table[one] = dict(row, id=one, position_m=list(spot[0]), yaw_deg=spot[1], min_m=low, max_m=high)
                # The whole of it is what others keep away from.
                table[name] = dict(row) if len(spots) > 1 and o["kind"] == "spread" else table[name]
            except (ValueError, KeyError, TypeError, IndexError) as e:
                raise ValueError(f"{name}: {'it needs ' if isinstance(e, KeyError) else ''}{e}") from e
            continue
        material = o.get("material")
        if "material" in o:
            if not isinstance(material, str) or material not in presets:
                raise ValueError(f"{name}.material references unknown preset {material!r}")
            o = {**presets[material], **o}
            del o["material"]
        maps, map_info, tile = inputs(root, o, textures, name)
        metallic = o.get("metallic", 1 if "orm" in maps else 0)
        whole = o
        o = {k: v for k, v in o.items() if k not in ("maps", "tile_m", "metallic", "on", "repeat", "solid")}
        if "albedo" in maps:
            o.setdefault("color", "ffffff")
        roughness = number(o.get("roughness", 1 if "orm" in maps else .55), 0, 1, "roughness")
        local = count(o.get("seed", seed), 0, 2**32 - 1, "seed")
        try:
            spots = spots_of(whole, ground)
            solid = " body kind=0 shape=6" if flag(whole, "solid") else ""
            m = build(o, int(sha(f"{local}:{name}".encode())[:16], 16))
            data = m.glb(roughness, maps, tile, metallic)
        except (ValueError, KeyError, TypeError, IndexError) as e:
            raise ValueError(f"{name}: {e}") from e
        key = sha(data)
        filename = f"generated/{name}-{key[:16]}.glb"
        path = root / filename
        if path.is_symlink():
            raise ValueError(f"generated asset {filename} is a link")
        if path.exists():
            if sha(path.read_bytes()) != key:
                raise ValueError(f"{filename} was edited. Move custom assets out of generated before applying")
        else:
            pending[path] = data
        surface = o.get("surface", "stone" if o["kind"] == "wall" else "standard")
        if not isinstance(surface, str) or surface not in SURFACES:
            raise ValueError(f"{name}: surface must be one of " + ", ".join(SURFACES))
        more = (f" profile={SURFACES[surface]}" if SURFACES[surface] else "") + solid
        # Turned once for each way that copies look, since they can be many and large.
        turned, boxes = {}, []
        for pos, yaw in spots:
            if yaw not in turned:
                axes = list(zip(*(transform(p, (0, 0, 0), yaw) for p in m.p)))
                turned[yaw] = [min(a) for a in axes], [max(a) for a in axes]
            boxes.append([[round(v, 6) for v in add(pos, end)] for end in turned[yaw]])
        row = dict(id=name, asset=filename, surface=surface, triangles=len(m.indices)//3, bytes=len(data),
                   material=material, roughness=roughness, maps=map_info, tile_m=tile if maps else None,
                   metallic=metallic, position_m=list(spots[0][0]), yaw_deg=spots[0][1],
                   min_m=[min(b[0][i] for b in boxes) for i in range(3)], max_m=[max(b[1][i] for b in boxes) for i in range(3)],
                   is_new=path in pending)
        called = finish(row, [lambda n, s=s: place(n, s[0], s[1], filename, more=more) for s in spots])
        # Whoever stands on it can stand on any of the copies. Checks look at each by its own name.
        for one, (pos, yaw), box in zip(called, spots, boxes):
            table[one] = dict(row, id=one, position_m=list(pos), yaw_deg=yaw, min_m=box[0], max_m=box[1])
            if one in targets and one != name:
                meshes[one] = Surface([transform(p, pos, yaw) for p in m.p], m.indices)
        if name in targets:
            if len(m.p)*len(spots) > 2000000:
                raise ValueError(f"{name} has too many triangles to put things on. Use a simpler object below them")
            meshes[name] = Surface([transform(p, pos, yaw) for pos, yaw in spots for p in m.p],
                                   [i + k*len(m.p) for k in range(len(spots)) for i in m.indices])
    body = "".join(line+"\n" for line in lines)
    result = (before + BEGIN + sha(body.encode()) + "\n" + body + END + "\n" + after).encode()
    removed = sorted(set(old_lines) - names)
    query = (lambda rays, points: survey(root, rays, points)) if live_checks else None
    diagnostics = validate(checks, list(table.values()), meshes, transform, query)
    ok = all(item["ok"] for item in diagnostics)
    if apply and ok:
        for path, data in pending.items():
            atomic_write(path, data)
        if before_commit:
            before_commit()
        for name, (_, info) in textures.items():
            if read_map(root, name)[1] != info:
                raise ValueError(f"texture {name} changed during generation. Retry with latest source")
        if source.read_bytes() != raw or config != request.read_bytes():
            raise ValueError("project changed during generation. Retry against the latest source")
        if result != raw:
            atomic_write(source, result)
    return dict(ok=ok, applied=apply and ok, checks=diagnostics, scene_changed=result != raw, writes=len(pending),
                bytes_to_write=sum(map(len, pending.values())), removed=removed, objects=rows)


def spots_of(o, ground):
    """Where each copy goes and how it is turned. With `on`, its height counts from what is below."""
    pos = vec(o.get("position", (0, 0, 0)))
    yaw = number(o.get("yaw", 0), -3600, 3600, "yaw")
    spots = [(transform(by, pos, yaw), yaw + turn) for by, turn in (copies(o) if "repeat" in o else [((0, 0, 0), 0)])]
    if "on" not in o:
        return spots
    below = ground.under(o["on"], [(p[0], p[2]) for p, _ in spots])
    for k, hit in enumerate(below):
        if hit is None:
            raise ValueError(f"nothing is below its place {k+1} at {spots[k][0][0]:g}, {spots[k][0][2]:g}")
    return [(add(p, (0, hit[0], 0)), turn) for (p, turn), hit in zip(spots, below)]


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("game", type=Path)
    cli.add_argument("--init", action="store_true", help="create a starter recipe if absent")
    cli.add_argument("--apply", action="store_true", help="publish changes after validation")
    cli.add_argument("--live-checks", action="store_true", help="allow isolated game launches for runtime targets")
    args = cli.parse_args()
    try:
        if not (args.game / "start.aero").is_file():
            raise ValueError("expected a game containing start.aero")
        if args.init:
            with (args.game / "environment.json").open("x", encoding="utf-8") as f:
                f.write(dump(EXAMPLE))
        report = generate(args.game, args.apply, live_checks=args.live_checks)
        if not report["ok"]:
            report["error"] = "placement checks failed. No assets or world edits published"
            print(json.dumps(report, allow_nan=False), file=sys.stderr)
            return 1
        print(json.dumps(report, allow_nan=False))
    except (OSError, ValueError, KeyError, AttributeError, TypeError) as e:
        print(json.dumps(dict(ok=False, error=str(e))), file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())

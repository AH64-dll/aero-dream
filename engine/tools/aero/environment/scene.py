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
from placement import validate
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


def survey(root, rays, points):
    cli = os.environ.get("AERO_SURVEY_CLI")
    if not cli:
        raise ValueError("use aero environment GAME --live-checks for runtime targets")
    cmd = [cli, "survey", str(root)]
    if rays:
        cmd.append(f"--rays={rays[0]},{rays[1]}")
    cmd.extend(f"{x},{z}" for x, z in points)
    result = subprocess.run(cmd, capture_output=True, encoding="utf-8", errors="replace")
    if result.returncode:
        raise ValueError("survey failed: " + result.stderr.strip())
    row = json.loads(result.stdout)
    if row["tick"] != 1 or len(row["samples"]) != len(points):
        raise ValueError("survey returned an unexpected tick or count")
    return row["samples"]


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
    meshes = {}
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
        material = o.get("material")
        if "material" in o:
            if not isinstance(material, str) or material not in presets:
                raise ValueError(f"{name}.material references unknown preset {material!r}")
            o = {**presets[material], **o}
            del o["material"]
        maps, map_info, tile = inputs(root, o, textures, name)
        metallic = o.get("metallic", 1 if "orm" in maps else 0)
        o = {k: v for k, v in o.items() if k not in ("maps", "tile_m", "metallic")}
        if "albedo" in maps:
            o.setdefault("color", "ffffff")
        pos = vec(o.get("position", (0, 0, 0)))
        yaw = number(o.get("yaw", 0), -3600, 3600, "yaw")
        roughness = number(o.get("roughness", 1 if "orm" in maps else .55), 0, 1, "roughness")
        local = count(o.get("seed", seed), 0, 2**32 - 1, "seed")
        try:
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
        location = ",".join(format(n, ".8g") for n in pos)
        line = f'add {name} place position={location} rotation={yaw:.8g} model shape="{filename}"'
        surface = o.get("surface", "stone" if o["kind"] == "wall" else "standard")
        if not isinstance(surface, str) or surface not in SURFACES:
            raise ValueError(f"{name}: surface must be one of " + ", ".join(SURFACES))
        if SURFACES[surface]:
            line += f" profile={SURFACES[surface]}"
        lines.append(line)
        status = "new" if name not in old_lines else "changed" if line != old_lines[name] or path in pending else "unchanged"
        world = [transform(p, pos, yaw) for p in m.p]
        if name in targets:
            meshes[name] = world, m.indices
        bounds = list(zip(*world))
        rows.append(dict(id=name, status=status, asset=filename, surface=surface, triangles=len(m.indices)//3, bytes=len(data),
                         material=material, roughness=roughness, maps=map_info, tile_m=tile if maps else None,
                         metallic=metallic, position_m=list(pos), yaw_deg=yaw,
                         min_m=[round(min(a), 6) for a in bounds], max_m=[round(max(a), 6) for a in bounds]))
    body = "".join(line+"\n" for line in lines)
    result = (before + BEGIN + sha(body.encode()) + "\n" + body + END + "\n" + after).encode()
    removed = sorted(set(old_lines) - names)
    query = (lambda rays, points: survey(root, rays, points)) if live_checks else None
    diagnostics = validate(checks, rows, meshes, transform, query)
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

#!/usr/bin/env python3
"""Import a local, triangulated Wavefront OBJ into a new Aero scene JSON."""
import argparse
import json
import math
import re
import sys
from pathlib import Path

CAP = 256 * 1024
VERTICES, INDICES, MESHES = 8192, 24576, 16
FINISHES = ("matte", "tile", "metal", "glow", "glass", "grass", "caustic", "fur")


def bounded(path, cap):
    if not path.is_file():
        raise ValueError("expected a local regular file")
    with path.open("rb") as f:
        data = f.read(cap + 1)
    if len(data) > cap:
        raise ValueError(f"{path.name} exceeds {cap} bytes")
    return data.decode("utf-8")


def unique(items):
    d = {}
    for k, v in items:
        if k in d:
            raise ValueError(f"duplicate JSON key: {k}")
        d[k] = v
    return d


def reject_constant(value):
    raise ValueError(f"invalid JSON number: {value}")


def num(words, count, limit):
    if len(words) != count:
        raise ValueError(f"expected {count} coordinate values")
    result = tuple(map(float, words))
    if not all(math.isfinite(x) and abs(x) <= limit for x in result):
        raise ValueError("nonfinite or out-of-range OBJ coordinate")
    return result


def index(x, length):
    i = int(x)
    p = i - 1 if i > 0 else length + i
    if not i or not 0 <= p < length:
        raise ValueError("OBJ index out of range; declare data before faces")
    return p


def cross(a, b):
    return (a[1]*b[2]-a[2]*b[1], a[2]*b[0]-a[0]*b[2], a[0]*b[1]-a[1]*b[0])


def normal(v):
    q = sum(x*x for x in v)
    if q <= 1e-12 or not math.isfinite(q):
        raise ValueError("degenerate triangle or zero normal")
    return [round(x / math.sqrt(q), 8) or 0 for x in v]


def cook(source, name):
    p, t, n, f = [], [], [], []
    material_labels = False
    for row, line in enumerate(source.splitlines(), 1):
        if len(line) > 8192:
            raise ValueError(f"OBJ line {row} too long")
        parts = line.partition("#")[0].split()
        if not parts:
            continue
        tag, a = parts[0], parts[1:]
        try:
            if tag == "v":
                p.append(num(a, 3, 1e6))
            elif tag == "vt":
                t.append(num(a, 2, 64.0))
            elif tag == "vn":
                n.append(normal(num(a, 3, 1e6)))
            elif tag == "f":
                if len(a) != 3:
                    raise ValueError("triangulate before exporting")
                tri = []
                for token in a:
                    x = token.split("/")
                    if len(x) > 3 or not x[0]:
                        raise ValueError("malformed face corner")
                    tri.append((index(x[0],len(p)),index(x[1],len(t)) if len(x)>1 and x[1] else None,
                                index(x[2],len(n)) if len(x)>2 and x[2] else None))
                f.append(tri)
            elif tag in ("o","g","s","mtllib","usemtl"):
                material_labels |= tag in ("mtllib","usemtl")
            else:
                raise ValueError(f"unsupported OBJ statement {tag}")
            if max(len(p), len(t), len(n))>VERTICES or len(f)*3>INDICES:
                raise ValueError("OBJ exceeds geometry budget")
        except ValueError as e:
            raise ValueError(f"OBJ line {row}: {e}") from e
    if not f:
        raise ValueError("OBJ has no triangles")
    used={x[0] for triangle in f for x in triangle}
    low=[min(p[k][j] for k in used) for j in range(3)]
    hi=[max(p[k][j] for k in used) for j in range(3)]
    half=max(hi[j]-low[j] for j in range(3))/2
    mid=[(hi[j]+low[j])/2 for j in range(3)]
    if half<1e-10:
        raise ValueError("OBJ has degenerate bounds")
    normalized={k:[round(max(-1,min(1,(p[k][j]-mid[j])/half)),8) or 0 for j in range(3)] for k in used}
    has_uv=any(x[1] is not None for triangle in f for x in triangle)
    out_p,out_n,out_t,ix,slots=[],[],[],[],{}
    for fi,triangle in enumerate(f):
        a,b,c=[normalized[x[0]] for x in triangle]
        face=normal(cross([b[j]-a[j] for j in range(3)],[c[j]-a[j] for j in range(3)]))
        for pi,ti,ni in triangle:
            key=(pi,ti,ni,fi if ni is None else None)
            if key not in slots:
                slots[key]=len(out_p)
                out_p.append(normalized[pi]);out_n.append(face if ni is None else n[ni])
                if has_uv:
                    out_t.append([0,0] if ti is None else [round(x,8) or 0 for x in t[ti]])
                if len(out_p)>VERTICES:
                    raise ValueError("geometry budget exceeded after splitting UV/normal seams")
            ix.append(slots[key])
    result=dict(id=name, positions=out_p,normals=out_n,indices=ix)
    if has_uv:
        result["uvs"]=out_t
    return result,material_labels


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("obj",type=Path)
    ap.add_argument("scene",type=Path,help="raw editable scene JSON, not a pinned save")
    ap.add_argument("output",type=Path,help="new output file; no overwrites")
    ap.add_argument("--id",required=True)
    ap.add_argument("--material",required=True,help="material ID from your selected Aero catalog")
    ap.add_argument("--finish",choices=FINISHES,default="matte")
    ap.add_argument("--size",type=float,default=2.0,help="longest axis in metres")
    ap.add_argument("--position",nargs=3,type=float,default=[0.,0.,0.])
    a=ap.parse_args()
    try:
        if not all(re.fullmatch(r"[A-Za-z0-9._-]{1,64}",v) for v in (a.id,a.material)):
            raise ValueError("mesh and material IDs must use 1–64 ASCII ID characters")
        if not 0.001<=a.size<=10000 or not all(-10000<=x<=10000 for x in a.position):
            raise ValueError("instance outside safe size or position range")
        doc=json.loads(bounded(a.scene,CAP),object_pairs_hook=unique,parse_constant=reject_constant)
        if doc.get("format")!="aero-scene" or type(doc.get("version")) is not int or doc["version"] not in (1,2,3):
            raise ValueError("expected a raw Aero scene v1, v2 or v3")
        objects,meshes=doc["objects"],doc.setdefault("meshes",[])
        if len(objects)>=1024 or len(meshes)>=MESHES or any(item["id"]==a.id for item in (*objects,*meshes)):
            raise ValueError("duplicate object/mesh ID or too many objects/meshes")
        mesh,labels=cook(bounded(a.obj,2*1024*1024),a.id)
        if len(mesh["positions"])+sum(len(x["positions"]) for x in meshes)>VERTICES or len(mesh["indices"])+sum(len(x["indices"]) for x in meshes)>INDICES:
            raise ValueError("aggregate custom geometry budget exceeded")
        meshes.append(mesh);doc["version"]=3
        objects.append(dict(id=a.id,mesh=f"custom:{a.id}",position=a.position,size=[a.size]*3,
                            rotation=[0,0,0,1],finish=a.finish,material=a.material))
        result=json.dumps(doc,separators=(",",":"),ensure_ascii=False,allow_nan=False).encode()
        if len(result)>CAP:
            raise ValueError("scene exceeds 256 KiB; simplify the mesh")
        with a.output.open("xb") as out:
            out.write(result)
        if labels:
            print("MTL data was not loaded. The chosen Aero catalog material is used.",file=sys.stderr)
        print(f"{a.output}: {len(mesh['positions'])} vertices, {len(mesh['indices'])//3} triangles; validate in Studio")
    except (OSError,ValueError,KeyError,TypeError,AttributeError,RecursionError) as e:
        ap.exit(1,f"Import refused: {e}\n")


if __name__=="__main__":
    main()


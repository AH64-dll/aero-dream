"""Opt-in placement constraints for generated objects. All distances in metres."""
from math import acos, degrees, hypot
from geometry import cross, number, sub, vec


def top_at(mesh, x, z):
    """Vertical line hit against the highest triangle, including either winding."""
    vertices, indices = mesh
    best = None
    for i in range(0, len(indices), 3):
        a, b, c = (vertices[indices[i+k]] for k in range(3))
        if not (min(a[0], b[0], c[0])-1e-8 <= x <= max(a[0], b[0], c[0])+1e-8
                and min(a[2], b[2], c[2])-1e-8 <= z <= max(a[2], b[2], c[2])+1e-8):
            continue
        u, v = sub(b, a), sub(c, a)
        nx, ny, nz = cross(u, v)
        if abs(ny) < 1e-12:
            continue
        dx, dz = x-a[0], z-a[2]
        s, t = (dz*v[0]-dx*v[2])/ny, (dx*u[2]-dz*u[0])/ny
        if min(s, t, 1-s-t) < -1e-8:
            continue
        height = a[1] + u[1]*s + v[1]*t
        if best is None or height > best[0]:
            length = hypot(nx, ny, nz) * (1 if ny > 0 else -1)
            best = height, [nx/length, ny/length, nz/length]
    return best


class Surface:
    """A mesh to stand on, with its triangles in squares, since many things are put on one."""
    def __init__(self, vertices, indices):
        self.mesh = vertices, indices
        xs, zs = [p[0] for p in vertices], [p[2] for p in vertices]
        self.corner = min(xs), min(zs)
        wide = max(max(xs)-self.corner[0], max(zs)-self.corner[1], 1e-6)
        self.cell = wide / max(1, min(64, int((len(indices)/3)**.5)))
        self.cells = {}
        for i in range(0, len(indices), 3):
            corner = [vertices[k] for k in indices[i:i+3]]
            low = self.key(min(p[0] for p in corner)-1e-6, min(p[2] for p in corner)-1e-6)
            high = self.key(max(p[0] for p in corner)+1e-6, max(p[2] for p in corner)+1e-6)
            for x in range(low[0], high[0]+1):
                for z in range(low[1], high[1]+1):
                    self.cells.setdefault((x, z), []).extend(indices[i:i+3])

    def key(self, x, z):
        return int((x-self.corner[0])//self.cell), int((z-self.corner[1])//self.cell)

    def at(self, x, z):
        return top_at((self.mesh[0], self.cells.get(self.key(x, z), [])), x, z)


def separation(a, b):
    # Signed distance between axis-aligned boxes. Inside, choose the shortest
    # translation that separates the two, including containment.
    gaps = [max(a["min_m"][i]-b["max_m"][i], b["min_m"][i]-a["max_m"][i])
            for i in range(3)]
    return hypot(*(max(0, g) for g in gaps)) if max(gaps) > 0 else max(gaps)


def validate(checks, rows, meshes, transform, query=None):
    groups = {}
    table = {r["id"]: r for r in rows}
    reports = []
    for i, rule in enumerate(checks):
        path = f"checks[{i}]"
        kind = rule.get("kind") if isinstance(rule, dict) else None
        if kind not in ("support", "clearance"):
            raise ValueError(f"{path}.kind must be support or clearance")
        allowed = {"id", "kind", "target", "clearance_m", "tolerance_m"}
        if kind == "support":
            allowed.update(("points", "max_slope_deg"))
        extra = set(rule)-allowed
        if extra:
            raise ValueError(f"{path} unknown fields: {sorted(extra)}")
        name, target = rule.get("id"), rule.get("target")
        if not isinstance(name, str) or name not in table:
            raise ValueError(f"{path}.id must identify a generated object")
        plane = kind == "support" and type(target) in (float, int)
        live = kind == "support" and isinstance(target, dict)
        if live:
            if query is None:
                raise ValueError(f"{path} needs --live-checks to launch the project")
            if target.get("terrain") is True and set(target) == {"terrain"}:
                rays = None
            elif "rays" in target and set(target) <= {"rays", "entity"}:
                rays = vec(target["rays"], 2)
                if rays[0] <= rays[1]:
                    raise ValueError(f"{path}.target.rays needs [top, bottom]")
                if "entity" in target and not isinstance(target["entity"], str):
                    raise ValueError(f"{path}.target.entity needs a name")
            else:
                raise ValueError(f"{path}.target expects terrain=true or rays=[top,bottom]")
        elif plane:
            number(target, -100000, 100000, path+".target")
        elif not isinstance(target, str) or target not in table or target == name:
            raise ValueError(f"{path}.target needs a different generated object" +
                             (" or a plane height" if kind == "support" else ""))
        gap = number(rule.get("clearance_m", 0), 0, 100000, path+".clearance_m")
        tol = number(rule.get("tolerance_m", .001), 0, 100000, path+".tolerance_m")
        a = table[name]
        for who in (name, target if isinstance(target, str) else name):
            if table[who]["min_m"] is None:
                raise ValueError(f"{path}: the size of {who} is only known in the game. Look at it there with `places {who}`")
        base = dict(check=i, kind=kind, id=name, target=target, clearance_m=gap, tolerance_m=tol)
        if kind == "clearance":
            d = separation(a, table[target])
            ok = d >= gap-tol-1e-9
            reports.append(dict(base, ok=ok, proxy="world_aabb", distance_m=round(d, 7),
                                code="ok" if ok else "bounds_too_close",
                                shortfall_m=round(max(gap-d, 0), 7)))
            continue
        limit = number(rule.get("max_slope_deg", 90), 0, 90, path+".max_slope_deg")
        pos = a["position_m"]
        points = rule.get("points", [[0, a["min_m"][1]-pos[1], 0]])
        if not isinstance(points, list) or not 1 <= len(points) <= 64:
            raise ValueError(f"{path}.points needs 1 to 64 local XYZ anchors")
        for j, point in enumerate(points):
            x, y, z = transform(vec(point), pos, a["yaw_deg"])
            info = dict(base, point=j, world_m=[x, y, z], max_slope_deg=limit)
            reports.append(info)
            if live:
                groups.setdefault(rays, []).append(info)
            else:
                hit = (target, [0, 1, 0]) if plane else meshes[target].at(x, z)
                evaluate(info, hit, pos[1])
    for rays, batch in groups.items():
        for start in range(0, len(batch), 128):
            chunk = batch[start:start+128]
            answers = query(rays, [(r["world_m"][0], r["world_m"][2]) for r in chunk])
            if len(answers) != len(chunk):
                raise ValueError("incomplete survey")
            for info, sample in zip(chunk, answers):
                info.update(sample=sample, tick=1)
                hit = (sample["height_m"], sample["normal"]) if sample["hit"] else None
                evaluate(info, hit, table[info["id"]]["position_m"][1])
                if hit and "entity" in info["target"] and info["target"]["entity"] != sample["entity"]:
                    info.update(ok=False, code="unexpected_support")
                    info.pop("suggested_origin_y_m", None)
                    info.pop("delta_y_m", None)
    return reports


def evaluate(info, hit, origin_y):
    if hit is None:
        info.update(ok=False, code="no_surface")
        return
    h, normal = hit
    y = info["world_m"][1]
    length = hypot(*normal)
    if length < 1e-6:
        info.update(ok=False, code="invalid_normal")
        return
    slope = degrees(acos(max(-1, min(1, normal[1]/length))))
    delta = h + info["clearance_m"] - y
    tol = info["tolerance_m"]
    code = ("steep" if slope > info["max_slope_deg"]+1e-7 else "buried" if delta > tol+1e-9
            else "floating" if delta < -tol-1e-9 else "ok")
    info.update(ok=code == "ok", code=code, height_m=h, normal=normal,
                slope_deg=round(slope, 6), distance_m=round(y-h, 7),
                delta_y_m=round(delta, 7), suggested_origin_y_m=round(origin_y+delta, 7))

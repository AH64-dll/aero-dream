"""Where things go: copies in rows, rings and along paths, and models spread over land."""
import math
import random
from geometry import add, count, number, vec

MOST = 2000


def copies(o):
    """Offsets and extra turns for `repeat`, in order. Copy 1 of a row is where the object is."""
    rule = o["repeat"]
    if not isinstance(rule, dict) or len({"row", "ring", "along"} & set(rule)) != 1:
        raise ValueError("repeat takes one of row, ring or along")
    if "row" in rule:
        if set(rule) - {"row", "step"}:
            raise ValueError("repeat with row takes row and step")
        row = rule["row"]
        if not isinstance(row, list) or len(row) != 2:
            raise ValueError("repeat.row needs [along x, along z]")
        nx, nz = (count(n, 1, 500, "repeat.row") for n in row)
        dx, dz = vec(rule.get("step", [1, 1]), 2)
        out = [((i*dx, 0, j*dz), 0) for j in range(nz) for i in range(nx)]
    elif "ring" in rule:
        if set(rule) - {"ring", "radius", "start", "faces"}:
            raise ValueError("repeat with ring takes ring, radius, start and faces")
        n = count(rule["ring"], 1, 500, "repeat.ring")
        r = number(rule.get("radius", 2), .01, 10000, "repeat.radius")
        start = number(rule.get("start", 0), -360, 360, "repeat.start")
        faces = rule.get("faces", "in")
        if faces not in ("in", "out", "same"):
            raise ValueError("repeat.faces must be in, out or same")
        out = []
        for i in range(n):
            turn = start + 360*i/n
            a = math.radians(turn)
            # Models look along -z, which at the front of the ring is towards its middle.
            extra = {"in": turn, "out": turn+180, "same": 0}[faces]
            out.append(((r*math.sin(a), 0, r*math.cos(a)), extra))
    else:
        if set(rule) - {"along", "every", "faces"}:
            raise ValueError("repeat with along takes along, every and faces")
        path = [vec(p, 2) for p in rule["along"]]
        every = number(rule.get("every", 1), .05, 10000, "repeat.every")
        faces = rule.get("faces", "along")
        if faces not in ("along", "same") or len(path) < 2:
            raise ValueError("repeat.along needs two or more [x, z] points, and faces is along or same")
        out, left = [], 0.
        for a, b in zip(path, path[1:]):
            long = math.dist(a, b)
            if long < 1e-6:
                raise ValueError("repeat.along has two points in one place")
            turn = math.degrees(math.atan2(a[0]-b[0], a[1]-b[1]))
            while left <= long + 1e-9:
                k = left/long
                out.append(((a[0]+(b[0]-a[0])*k, 0, a[1]+(b[1]-a[1])*k), turn if faces == "along" else 0))
                left += every
                if len(out) > MOST:
                    break
            left -= long
    if len(out) > MOST:
        raise ValueError(f"more than {MOST} copies. Use fewer, or several objects")
    return out


SPREAD = {"id", "kind", "position", "models", "look", "area", "count", "spacing", "scale", "max_slope_deg", "height_range", "keep_off", "seed", "solid", "on", "sink"}


def spread(o, seed, others, heights):
    """Places for `count` things that stand apart. `heights` finds the land for a list of [x, z]."""
    extra = set(o) - SPREAD
    if extra:
        raise ValueError("unknown parameter(s) " + ", ".join(sorted(extra)))
    wide, deep = vec(o["area"], 2)
    if min(wide, deep) <= 0:
        raise ValueError("area width and depth must be positive")
    wanted = count(o["count"], 1, MOST, "count")
    spacing = number(o.get("spacing", 1), 0, 1000, "spacing")
    low, high = vec(o.get("scale", [.85, 1.2]), 2)
    if not 0 < low <= high <= 100:
        raise ValueError("scale needs [least, most] above 0")
    steep = number(o.get("max_slope_deg", 35), 0, 90, "max_slope_deg")
    least, most = vec(o.get("height_range", [-100000, 100000]), 2)
    models = o["models"]
    if not isinstance(models, list) or not 1 <= len(models) <= 32:
        raise ValueError("models needs 1 to 32 names")
    middle = vec(o.get("position", (0, 0, 0)))
    rng = random.Random(seed)
    off = []
    for k, zone in enumerate(o.get("keep_off", [])):
        if isinstance(zone, str):
            if zone not in others:
                raise ValueError(f"keep_off[{k}] must name an object that comes earlier")
            a, b = others[zone]["min_m"], others[zone]["max_m"]
            if a is None:
                raise ValueError(f"keep_off[{k}]: the size of {zone} is only known in the game. Write [x, z, radius]")
            off.append((a[0]-spacing/2, a[2]-spacing/2, b[0]+spacing/2, b[2]+spacing/2))
        else:
            # A circle: x, z and radius.
            off.append(vec(zone, 3))
    def is_free(x, z):
        for zone in off:
            if len(zone) == 4 and zone[0] <= x <= zone[2] and zone[1] <= z <= zone[3]:
                return False
            if len(zone) == 3 and math.hypot(x-zone[0], z-zone[1]) < zone[2]:
                return False
        return True

    # All that could be needed is chosen first, since every question to the game takes time.
    tries = [(middle[0]+(rng.random()-.5)*wide, middle[2]+(rng.random()-.5)*deep,
              rng.randrange(len(models)), rng.random()*360, rng.uniform(low, high)) for _ in range(min(wanted*8+64, 20000))]
    tries = [t for t in tries if is_free(t[0], t[1])]
    lands = heights([(t[0], t[1]) for t in tries]) if tries else []
    # Neighbours are looked for in cells, or many things would take long.
    cell = max(spacing, .01)
    taken, out = {}, []
    for (x, z, which, yaw, size), land in zip(tries, lands):
        if land is None:
            continue
        y, normal = land
        if not least <= y <= most or math.degrees(math.acos(max(-1, min(1, normal[1])))) > steep:
            continue
        key = math.floor(x/cell), math.floor(z/cell)
        near = (p for i in (-1, 0, 1) for j in (-1, 0, 1) for p in taken.get((key[0]+i, key[1]+j), ()))
        if any(math.hypot(x-p[0], z-p[1]) < spacing for p in near):
            continue
        taken.setdefault(key, []).append((x, z))
        out.append(dict(slope=math.sqrt(max(0, 1-normal[1]**2))/max(normal[1], .1), model=models[which], position=(x, y+middle[1], z), yaw=yaw, scale=size))
        if len(out) == wanted:
            break
    return out

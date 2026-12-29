"""Small, deterministic geometry library for Aero. Metres, Y up, right-handed."""
import json
import math
import random
import struct
from math import sin, cos, tau, sqrt

Y = (0, 1, 0)
ORIGIN = (0, 0, 0)


def add(a, b):
    return tuple(x + y for x, y in zip(a, b))


def sub(a, b):
    return tuple(x - y for x, y in zip(a, b))


def scale(a, k):
    return tuple(x * k for x in a)


def cross(a, b):
    x, y, z = a
    i, j, k = b
    return (y * k - z * j, z * i - x * k, x * j - y * i)


def unit(v):
    length = sqrt(sum(x * x for x in v))
    if length < 1e-9:
        raise ValueError("coincident points or degenerate surface")
    return scale(v, 1 / length)


def radial(r, y, a):
    return (r * sin(a), y, r * cos(a))


def color(s):
    if not isinstance(s, str) or len(s.lstrip("#")) != 6:
        raise ValueError("use six-digit RGB colors")
    return tuple((x / 255) ** 2.2 for x in bytes.fromhex(s.lstrip("#")))


def number(n, lo, hi, what):
    if type(n) not in (int, float) or not lo <= n <= hi:
        raise ValueError(f"{what} must be between {lo} and {hi}")
    return n


def count(n, lo, hi, what):
    if type(n) is not int:
        raise ValueError(f"{what} needs a whole number")
    return number(n, lo, hi, what)


def vec(v, length=3):
    if not isinstance(v, (list, tuple)) or len(v) != length:
        raise ValueError(f"expected {length} coordinates in metres")
    return tuple(number(x, -100000, 100000, "coordinate") for x in v)


class Mesh:
    def __init__(self):
        self.p, self.n, self.rgb, self.indices = [], [], [], []
        self.faces = []

    def quad(self, a, b, c, d, col, normals=None):
        self.face((a, b, c, d), col, normals or [unit(cross(sub(b, a), sub(c, a)))] * 4)

    def face(self, points, col, normals, uv=None):
        if len(self.p) + len(points) > 600000:
            raise ValueError("split this object into smaller assets (600k vertex limit per object)")
        start = len(self.p)
        self.faces.append((start, len(points), uv))
        self.p.extend(points)
        self.n.extend(normals)
        self.rgb.extend([(*col, 1)] * len(points))
        self.indices.extend((start, start + 1, start + 2))
        if len(points) == 4:
            self.indices.extend((start, start + 2, start + 3))

    def profile(self, rings, col, sides=32, start=0, arc=tau, center=ORIGIN):
        """Lathe a list of (height, radius) around Y. The order controls winding."""
        count(sides, 3, 256, "sides")
        if not 2 <= len(rings) <= 256:
            raise ValueError("profile needs 2 to 256 [height, radius] pairs")
        rings = [vec(row, 2) for row in rings]
        distance = 0.
        for (y, r), (h, s) in zip(rings, rings[1:]):
            if min(r, s) < 0 or max(r, s) == 0:
                raise ValueError("radii must be non-negative with at most one zero per segment")
            for j in range(sides):
                a, b = start + j * arc / sides, start + (j + 1) * arc / sides
                normals = [unit(radial(h - y, r - s, t)) for t in (a, b, b, a)]
                points = [add(center, radial(r, y, a)), add(center, radial(r, y, b)),
                          add(center, radial(s, h, b)), add(center, radial(s, h, a))]
                # Close a zero-radius ring with a triangle fan, including the axis.
                if r == 0 or s == 0:
                    pole = 0 if r == 0 else 2
                    del points[pole+1], normals[pole+1]
                    normals[pole] = unit(radial(h-y, r-s, (a+b)/2))
                uv = None
                if r == s:
                    # Put the single wrap seam behind the local +Z front.
                    offset = arc if arc == tau and j >= sides//2 else 0.
                    uv = [(r*(t-start-offset), -v) for t, v in ((a, distance), (b, distance),
                          (b, distance+abs(h-y)), (a, distance+abs(h-y)))]
                self.face(points, col, normals, uv)
            distance += math.hypot(h-y, s-r)

    def sweep(self, path, radius, col, sides=8):
        """Continuous tube with a transported frame and optional varying radii."""
        count(sides, 3, 64, "sides")
        if not 2 <= len(path) <= 2048:
            raise ValueError("sweep needs 2 to 2048 points")
        path = [vec(p) for p in path]
        radii = radius if isinstance(radius, list) else [radius] * len(path)
        if len(radii) != len(path):
            raise ValueError("sweep needs one radius per point or one constant")
        right = None
        old = None
        for i, p in enumerate(path):
            if i and math.dist(p, path[i - 1]) < 1e-6:
                raise ValueError("zero length sweep segment")
            t = unit(sub(path[min(i + 1, len(path) - 1)], path[max(i - 1, 0)]))
            if right is None:
                right = unit(cross(t, Y if abs(t[1]) < .93 else (1, 0, 0)))
            up = unit(cross(t, right))
            right = unit(cross(up, t))
            radius = number(radii[i], 0.0001, 200, "sweep radius")
            normal = [add(scale(right, cos(tau * j / sides)), scale(up, sin(tau * j / sides))) for j in range(sides)]
            ring = [add(p, scale(n, radius)) for n in normal]
            if old:
                for j in range(sides):
                    self.quad(old[j - 1], old[j], ring[j], ring[j - 1], col,
                              [prev[j - 1], prev[j], normal[j], normal[j - 1]])
            old, prev = ring, normal

    def box(self, p, dims, angle, col):
        x = radial(dims[0] / 2, 0, angle + math.pi / 2)
        y = scale(Y, dims[1] / 2)
        z = radial(dims[2] / 2, 0, angle)
        for u, v, n in [(x, y, z), (y, z, x), (z, x, y)]:
            for sign in [1, -1]:
                c = add(p, scale(n, sign))
                a, b = add(u, scale(v, sign)), sub(u, scale(v, sign))
                self.quad(sub(c, a), add(c, b), add(c, a), sub(c, b), col)

    def facade(self, o, col, rng):
        r = number(o["radius"], .25, 200, "radius")
        height = number(o["height"], .2, 600, "height")
        floors = count(o.get("floors", 1), 1, 100, "floors")
        bays = count(o.get("bays", 18), 3, 96, "bays")
        start = math.radians(number(o.get("start", 0), -360, 360, "start angle"))
        arc = math.radians(number(o.get("arc", 360), 1, 360, "arc angle"))
        glass = color(o.get("glass", "518d9d"))
        accent = color(o.get("trim", "baa167"))
        porch = number(o.get("overhang", .12), 0, r, "overhang")
        shift = number(o.get("taper", 0), -.5, .5, "taper")
        for k in range(floors):
            step = height / floors
            base = step * k
            radius = r * (1 - shift * k / floors)
            width = min(step * .043, radius * .038, arc * radius / bays * .15)
            rim = radius + porch
            for y, w, tint in [(base, width, col), (base + step - width, width, col),
                               (base + step * .2, width * .25, accent)]:
                self.profile([(y, radius - width), (y, rim), (y + w, rim),
                              (y + w, radius - width)], tint, bays, start, arc)
            for j in range(bays + int(arc < tau)):
                a = start + j * arc / bays
                self.box(radial(radius, base + step / 2, a), (width, step, width * 2.5), a, col)
                if j < bays and o.get("panes", True):
                    b = a + arc / bays
                    self.quad(radial(radius, base, a), radial(radius, base, b),
                              radial(radius, base + step, b), radial(radius, base + step, a),
                              scale(glass, rng.uniform(.55, 1)))
        if o.get("roof", True) and arc == tau:
            r = radius + porch
            self.profile([(height, 0), (height, r), (height + width, r),
                          (height + width * 1.3, r - width), (height + width * 1.3, 0)], col, bays)

    def stairs(self, o, col):
        radius = number(o["radius"], .25, 40, "radius")
        width = number(o.get("width", radius * .65), .12, 1.85 * radius, "width")
        pitch = number(o.get("pitch", .16), .025, .6, "pitch")
        steps = count(o.get("steps", 20), 2, 512, "steps")
        turn = math.radians(number(o.get("turn", 260), -3600, 3600, "turn"))
        if abs(turn / steps) < .005 or abs(turn / steps) > 1.4:
            raise ValueError("turn per step must be 0.29 to 80 degrees")
        rail = []
        strings = [[], []]
        for j in range(steps):
            a, y = j * turn / steps, j * pitch
            self.box(radial(radius, y, a), (abs(turn) * radius / steps * 1.02, pitch * .42, width), a, col)
            for line, offset in zip(strings, [-.33, .33]):
                line.append(radial(radius + width * offset, y - .4 * pitch, a))
            outer = radial(radius + width * .48, y, a)
            rail.append(add(outer, (0, .92, 0)))
            if j % 2 == 0 or j == steps - 1:
                self.sweep([outer, rail[-1]], .014, col, 6)
        for line in strings:
            self.sweep(line, pitch * .34, scale(col, .75), 8)
        self.sweep(rail, .027, color(o.get("trim", "c89d5b")), 9)

    def scatter(self, o, col, rng):
        """Seeded surface scatter. A bilinear height grid supports sloping ground."""
        w, d = vec(o["area"], 2)
        if min(w, d) <= 0:
            raise ValueError("area width and depth must be positive")
        h = number(o.get("height", .24), .01, 10, "height")
        corners = vec(o.get("heights", [0] * 4), 4)
        palette = [color(v) for v in o.get("flowers", [])]
        for _ in range(count(o["count"], 1, 30000, "count")):
            u, v = rng.random(), rng.random()
            y = (1-v)*((1-u)*corners[0]+u*corners[1])+v*((1-u)*corners[2]+u*corners[3])
            base = ((u - .5) * w, y, (v - .5) * d)
            k = h * rng.uniform(.55, 1.28)
            a = rng.random() * tau
            for j in range(3):
                a += 2.4
                tip = add(base, radial(.49*k, k * (.6 + .14*j), a))
                half = radial(.069*k, 0, a + math.pi / 2)
                mid = add(base, radial(.10*k, k * .44, a))
                self.quad(base, add(mid, half), tip, sub(mid, half), scale(col, rng.uniform(.45, 1)))
            if palette:
                c = rng.choice(palette)
                top = add(base, (0, k, 0))
                self.sweep([base, top], k * .011, col, 4)
                for j in range(5):
                    b = a + j * tau / 5
                    self.quad(top, add(top, radial(.119*k, .05*k, b - .54)),
                              add(top, radial(.198*k, .05*k, b)), add(top, radial(.119*k, .05*k, b + .54)), c)

    def wall(self, o, col, rng):
        """An irregular running bond along an XYZ polyline, with a recessed core."""
        points = [vec(v) for v in o["path"]]
        if not 2 <= len(points) <= 256:
            raise ValueError("wall needs a path of 2 to 256 points")
        width = number(o.get("width", .32), .03, 12, "width")
        block = number(o.get("block", .38), .04, 20, "block")
        height = number(o.get("rise", .19), .025, 8, "rise")
        rows = count(o.get("courses", 4), 1, 40, "courses")
        cap = number(o.get("cap", .06), 0, 2, "cap")
        jitter = number(o.get("variation", .21), 0, .38, "variation")
        palette = [color(s) for s in o.get("colors", [])] or [col]
        mortar = color(o.get("mortar", "494936"))
        lengths = [0.]
        for a,b in zip(points, points[1:]):
            d = math.hypot(b[0]-a[0], b[2]-a[2])
            if d < .005:
                raise ValueError("wall needs distinct points in the horizontal plane")
            lengths.append(lengths[-1] + d)
        length = lengths[-1]
        cols = max(1, round(length / block))
        if (rows + bool(cap)) * (cols+1) > 4300:
            raise ValueError("split this wall into sections of up to 4300 stones")
        def at(t):
            from bisect import bisect_right
            j = min(len(points)-2, bisect_right(lengths, t)-1)
            u = (t-lengths[j]) / (lengths[j+1]-lengths[j])
            return add(points[j], scale(sub(points[j+1],points[j]), u))
        step = length/cols
        for row in range(rows+bool(cap)):
            top = row == rows
            rise = cap if top else height
            offset = .5 if row%2 and cols>1 else 0
            cuts = [0.] + [(k-offset+rng.uniform(-.59,.59)*jitter)*step
                            for k in range(1,cols+bool(offset))] + [length]
            for a,b in zip(cuts,cuts[1:]):
                p,q=at(a),at(b)
                horizontal=(q[0]-p[0],0,q[2]-p[2])
                half=scale(sub(q,p),.5)
                side=unit(cross(horizontal,Y))
                h=height*row
                center=add(scale(add(p,q),.5),scale(Y,h+rise*.5))
                tone=scale(rng.choice(palette),rng.uniform(1-.7*jitter,1+.7*jitter))
                depth=width*(.58 if top else .50)*rng.uniform(1-.39*jitter,1+.39*jitter)
                # The core closes seams at curves. Sloped caps follow the path grade.
                def point(x,y,z):
                    return add(center,add(scale(half,x),add(scale(Y,y*rise*.5),scale(side,depth*z))))
                def strip(r,s,c):
                    for j in range(len(r)):
                        self.quad(r[j-1],r[j],s[j],s[j-1],c)
                corners=[(-1,-1),(-1,1),(1,1),(1,-1)]
                if not top:
                    strip(*[[point(1.035*x,y,.73*z) for x,z in corners] for y in [-1.,1.]],mortar)
                k=rng.uniform(.58,.83)
                outline=[(-1,-k),(-1,k),(-k,1),(k,1),(1,k),(1,-k),(k,-1),(-k,-1)]
                rings=[]
                for y,w in [(-.98,.84),(-.71,.973),(.57,1),(.962,.83)]:
                    ring=[point(x*w*rng.uniform(1-.14*jitter,1),y+rng.uniform(-.13,.13)*jitter,
                                z*w*rng.uniform(1-.21*jitter,1)) for x,z in outline]
                    if rings:
                        strip(rings[-1],ring,tone)
                    rings.append(ring)
                for ring in (rings[-1], list(reversed(rings[0]))):
                    for j in [1,3,5]:
                        self.quad(ring[0],ring[j],ring[j+1],ring[j+2],tone)

    def bounds(self):
        if not self.p:
            raise ValueError("empty mesh")
        return [list(map(min, zip(*self.p))), list(map(max, zip(*self.p)))]

    def coordinates(self, tile):
        """Unroll cylinders. Use local orthonormal axes on the other faces."""
        def dot(a, b):
            return sum(x*y for x, y in zip(a, b))

        coords = []
        for start, count_, uv in self.faces:
            points = self.p[start:start+count_]
            if uv is None:
                # A large triangle gives a stable normal even at chamfers.
                areas = [cross(sub(points[i], points[0]), sub(points[i+1], points[0]))
                         for i in range(1, count_-1)]
                normal = unit(max(areas, key=lambda q: dot(q, q)))
                if abs(normal[1]) > .95:
                    u = unit(cross(normal, (0, 0, 1)))
                else:
                    u = unit(cross(Y, normal))
                v = cross(u, normal)
                uv = [(dot(p, u), dot(p, v)) for p in points]
            # Subtract whole repeats to keep precision on distant local geometry.
            origin = [math.floor(uv[0][i]/tile[i]) for i in range(2)]
            for x, y in uv:
                coords.append((x/tile[0]-origin[0], y/tile[1]-origin[1]))
        return coords

    def glb(self, roughness, maps=None, tile=(1, 1), metallic=0):
        views, access, data = [], [], bytearray()
        for j, values in enumerate([self.p, self.n, self.rgb, self.indices]):
            start = len(data)
            if j == 3:
                data.extend(struct.pack("<%dI" % len(values), *values))
            else:
                pack = struct.Struct("<4f" if j == 2 else "<3f").pack
                for v in values:
                    data.extend(pack(*v))
            views.append(dict(buffer=0, byteOffset=start, byteLength=len(data)-start, target=34963 if j == 3 else 34962))
            access.append(dict(bufferView=j, componentType=5125 if j == 3 else 5126,
                               count=len(values), type=["VEC3", "VEC3", "VEC4", "SCALAR"][j]))
        access[0]["min"], access[0]["max"] = self.bounds()
        material = dict(pbrMetallicRoughness=dict(metallicFactor=metallic, roughnessFactor=roughness), doubleSided=True)
        primitive = dict(attributes=dict(POSITION=0, NORMAL=1, COLOR_0=2), indices=3, material=0)
        doc = dict(asset={"version":"2.0"}, scene=0, scenes=[dict(nodes=[0])], nodes=[dict(mesh=0)],
                   meshes=[dict(primitives=[primitive])], materials=[material], buffers=[dict(byteLength=len(data))],
                   bufferViews=views, accessors=access)
        if maps:
            from texturing import attach
            attach(doc, data, self.coordinates(tile), maps)
        head = json.dumps(doc, separators=(",", ":"), allow_nan=False).encode()
        head += b" " * (-len(head) % 4)
        return (struct.pack("<4sIII4s", b"glTF", 2, 28 + len(head) + len(data), len(head), b"JSON")
                + head + struct.pack("<I4s", len(data), b"BIN\0") + data)


FIELDS = {
    "profile": "rings sides",
    "sweep": "path radius sides",
    "facade": "radius height floors bays start arc overhang glass trim taper panes roof",
    "stairs": "radius pitch steps turn width trim",
    "scatter": "area heights count height flowers",
    "wall": "path width block rise courses variation colors mortar cap",
    "slab": "outline height bevel side",
    "building": "outline height thickness openings floor roof roof_color pitch eaves trim inside glass",
}


def build(o, seed):
    kind = o["kind"]
    if kind not in FIELDS:
        raise ValueError("kind must be one of " + ", ".join(FIELDS))
    extra = set(o) - set(("id kind position yaw color roughness seed surface " + FIELDS[kind]).split())
    if extra:
        raise ValueError("unknown parameter(s) " + ", ".join(sorted(extra)))
    m = Mesh()
    col = color(o.get("color", "e6e5d2"))
    rng = random.Random(seed)
    if kind == "profile":
        m.profile(o["rings"], col, o.get("sides", 32))
    elif kind == "sweep":
        m.sweep(o["path"], o["radius"], col, o.get("sides", 8))
    elif kind == "wall":
        m.wall(o, col, rng)
    elif kind == "stairs":
        m.stairs(o, col)
    elif kind == "facade":
        m.facade(o, col, rng)
    elif kind in ("slab", "building"):
        import plans
        getattr(plans, kind)(m, o, col)
    else:
        m.scatter(o, col, rng)
    return m

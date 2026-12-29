"""Slabs and buildings from outlines drawn on the ground. Metres, Y up."""
import math
from math import tan, radians
from geometry import Y, add, color, count, cross, number, scale, sub, unit, vec


def outline(points):
    """The corners, counterclockwise as seen from above, so that sides face outwards and tops face up."""
    if not isinstance(points, list) or not 3 <= len(points) <= 128:
        raise ValueError("outline needs 3 to 128 [x, z] corners")
    points = [vec(p, 2) for p in points]
    if points[0] == points[-1]:
        raise ValueError("outline closes itself. Leave out the last corner")
    n = len(points)
    for i in range(n):
        if math.dist(points[i], points[(i+1) % n]) < .01:
            raise ValueError("outline has two corners in one place")
        for j in range(i+2, n):
            if (j+1) % n != i and crosses(points[i], points[(i+1) % n], points[j], points[(j+1) % n]):
                raise ValueError(f"outline crosses itself: side {i} and side {j}")
    area = sum(a[0]*b[1] - b[0]*a[1] for a, b in zip(points, points[1:] + points[:1])) / 2
    if abs(area) < 1e-4:
        raise ValueError("outline has no area")
    # Sides keep the numbers they were given, so that openings stay where they belong.
    return points, area > 0


def crosses(a, b, c, d):
    def side(p, q, r):
        return (q[0]-p[0])*(r[1]-p[1]) - (q[1]-p[1])*(r[0]-p[0])
    return side(a, b, c)*side(a, b, d) < 0 and side(c, d, a)*side(c, d, b) < 0


def ears(points):
    """Triangles of an outline that is counterclockwise as seen from above, by their corners' numbers."""
    def turn(a, b, c):
        return (b[1]-a[1])*(c[0]-a[0]) - (b[0]-a[0])*(c[1]-a[1])

    left = list(range(len(points)))
    out = []
    while len(left) > 3:
        for k in range(len(left)):
            i, j, l = left[k-1], left[k], left[(k+1) % len(left)]
            a, b, c = points[i], points[j], points[l]
            if turn(a, b, c) <= 1e-12:
                continue
            if any(min(turn(a, b, points[q]), turn(b, c, points[q]), turn(c, a, points[q])) >= 0
                   for q in left if q not in (i, j, l) and points[q] not in (a, b, c)):
                continue
            out.append((i, j, l))
            del left[k]
            break
        else:
            # Only corners in one line are left, which cover nothing.
            flat = min(range(len(left)), key=lambda k: abs(turn(points[left[k-1]], points[left[k]], points[left[(k+1) % len(left)]])))
            del left[flat]
    if turn(*(points[i] for i in left)) > 1e-12:
        out.append(tuple(left))
    return out


def moved(points, by):
    """The outline further out by so many metres, or further in."""
    n = len(points)
    outs = []
    for i in range(n):
        d = sub(points[(i+1) % n], points[i])
        long = math.hypot(*d)
        outs.append((-d[1]/long, d[0]/long))
    result = []
    for i, p in enumerate(points):
        a, b = outs[i-1], outs[i]
        # Sharp corners would go too far.
        k = by / max(1 + a[0]*b[0] + a[1]*b[1], .3)
        result.append((p[0] + (a[0]+b[0])*k, p[1] + (a[1]+b[1])*k))
    return result


def at(p, y):
    return (p[0], y, p[1])


def lid(mesh, points, y, col, up=True):
    for t in ears(points):
        corners = [at(points[i], y) for i in (t if up else t[::-1])]
        mesh.face(corners, col, [Y if up else (0, -1, 0)] * 3)


def band(mesh, low, y, high, h, col):
    """Sides between two outlines with the same number of corners."""
    for i in range(len(low)):
        j = (i+1) % len(low)
        mesh.quad(at(low[i], y), at(low[j], y), at(high[j], h), at(high[i], h), col)


def slab(mesh, o, col):
    points, is_turned = outline(o["outline"])
    if is_turned:
        points = points[::-1]
    height = number(o.get("height", .2), .005, 200, "height")
    bevel = number(o.get("bevel", 0), 0, height*.9, "bevel")
    side = color(o["side"]) if "side" in o else col
    top = moved(points, -bevel) if bevel else points
    band(mesh, points, 0, points, height-bevel, side)
    if bevel:
        band(mesh, points, height-bevel, top, height, col)
    lid(mesh, top, height, col)
    lid(mesh, points, 0, side, False)


def building(mesh, o, col):
    points, is_turned = outline(o["outline"])
    n = len(points)
    height = number(o.get("height", 2.8), .5, 60, "height")
    thick = number(o.get("thickness", .2), .03, 3, "thickness")
    trim = color(o.get("trim", "f2efe6"))
    inner = color(o["inside"]) if "inside" in o else col
    glass = color(o.get("glass", "5f8793"))
    order = list(range(n))
    if is_turned:
        points = points[::-1]
        # Side k of the turned outline runs from corner k to k+1, which was side n-2-k before.
        order = [(n-2-k) % n for k in range(n)]
    inside = moved(points, -thick)
    openings = {}
    for k, hole in enumerate(o.get("openings", [])):
        path = f"openings[{k}]"
        if not isinstance(hole, dict) or set(hole) - {"side", "at", "width", "height", "sill", "pane"}:
            raise ValueError(f"{path} takes side, at, width, height, sill and pane")
        side = count(hole.get("side"), 0, n-1, path+".side")
        sill = number(hole.get("sill", 0), 0, height, path+".sill")
        size = (number(hole.get("width", .9), .1, 100, path+".width"), number(hole.get("height", 2.05 if sill == 0 else 1.2), .1, height, path+".height"))
        if sill + size[1] > height - .05:
            raise ValueError(f"{path} is higher than the wall, which ends at {height} m")
        openings.setdefault(side, []).append((number(hole.get("at"), 0, 10000, path+".at"), size, sill, hole.get("pane", sill > 0), path))
    for k in range(n):
        p, q = points[k], points[(k+1) % n]
        d = sub(q, p)
        long = math.hypot(*d)
        d = scale(d, 1/long)
        out = (-d[1], d[0])
        ends = [sum(x*y for x, y in zip(sub(c, p), d)) for c in (inside[k], inside[(k+1) % n])]
        if ends[1] - ends[0] < .05:
            raise ValueError(f"side {order[k]} is too short for walls {thick} m thick")
        holes = []
        for middle, (wide, high), sill, pane, path in openings.get(order[k], []):
            # Along the side as it was drawn, from its first corner.
            middle = long - middle if is_turned else middle
            a, b = middle - wide/2, middle + wide/2
            if a < ends[0]+.02 or b > ends[1]-.02:
                raise ValueError(f"{path} doesn't fit into side {order[k]}, which is {long:.2f} m long")
            holes.append((a, b, sill, sill+high, pane, path))
        holes.sort()
        for one, two in zip(holes, holes[1:]):
            if two[0] < one[1] + .02:
                raise ValueError(f"{one[5]} and {two[5]} overlap")

        def spot(t, y, deep):
            return at((p[0] + d[0]*t - out[0]*deep, p[1] + d[1]*t - out[1]*deep), y)

        def piece(a, b, low, high):
            if high - low < 1e-6 or b - a < 1e-6:
                return
            mesh.quad(spot(a, low, 0), spot(b, low, 0), spot(b, high, 0), spot(a, high, 0), col)
            # In a corner that goes inwards the inner side is the longer one.
            a = ends[0] if a == 0 else max(a, ends[0])
            b = ends[1] if b == long else min(b, ends[1])
            if b - a > 1e-6:
                mesh.quad(spot(b, low, thick), spot(a, low, thick), spot(a, high, thick), spot(b, high, thick), inner)

        last = 0
        for a, b, low, high, pane, _ in holes:
            piece(last, a, 0, height)
            piece(a, b, 0, low)
            piece(a, b, high, height)
            # The sides of the hole, seen from within it.
            mesh.quad(spot(a, low, thick), spot(a, high, thick), spot(a, high, 0), spot(a, low, 0), trim)
            mesh.quad(spot(b, low, 0), spot(b, high, 0), spot(b, high, thick), spot(b, low, thick), trim)
            mesh.quad(spot(a, high, thick), spot(b, high, thick), spot(b, high, 0), spot(a, high, 0), trim)
            if low > 0:
                mesh.quad(spot(a, low, 0), spot(b, low, 0), spot(b, low, thick), spot(a, low, thick), trim)
            if pane:
                mesh.quad(spot(a, low, thick/2), spot(b, low, thick/2), spot(b, high, thick/2), spot(a, high, thick/2), glass)
                bar = min(.05, (b-a)/8)
                for t in (a+bar/2, (a+b)/2, b-bar/2):
                    mesh.box(spot(t, (low+high)/2, thick/2), (bar, high-low, bar), math.atan2(out[0], out[1]), trim)
                for y in (low+bar/2, (low+high)/2, high-bar/2):
                    mesh.box(spot((a+b)/2, y, thick/2), (b-a, bar, bar), math.atan2(out[0], out[1]), trim)
            last = b
        piece(last, long, 0, height)
        # The top and the bottom of the wall.
        j = (k+1) % n
        mesh.quad(at(points[k], height), at(points[j], height), at(inside[j], height), at(inside[k], height), col)
        mesh.quad(at(inside[k], 0), at(inside[j], 0), at(points[j], 0), at(points[k], 0), col)
    if o.get("floor", True) is not False:
        lid(mesh, inside, .02, color(o["floor"]) if isinstance(o.get("floor"), str) else scale(inner, .7))
        lid(mesh, inside, 0, inner, False)
    roof = o.get("roof", "flat")
    if roof not in ("none", "flat", "gable"):
        raise ValueError("roof must be none, flat or gable")
    tiles = color(o.get("roof_color", "8a4b38"))
    eaves = number(o.get("eaves", .3), 0, 10, "eaves")
    if roof == "flat":
        wide = moved(points, eaves) if eaves else points
        band(mesh, wide, height, wide, height+.18, tiles)
        lid(mesh, wide, height+.18, tiles)
        lid(mesh, wide, height, inner, False)
    elif roof == "gable":
        gable(mesh, o, points, height, thick, eaves, col, inner, tiles)


def gable(mesh, o, points, height, thick, eaves, col, inner, tiles):
    sides = [sub(points[(i+1) % len(points)], points[i]) for i in range(len(points))]
    if len(points) != 4 or any(abs(a[0]*b[0] + a[1]*b[1]) > .02*math.hypot(*a)*math.hypot(*b) for a, b in zip(sides, sides[1:])):
        raise ValueError("a gable roof needs a rectangle. Use a flat one, or several buildings")
    # The ridge runs along the longer sides.
    if math.hypot(*sides[0]) < math.hypot(*sides[1]):
        points = points[1:] + points[:1]
        sides = sides[1:] + sides[:1]
    a, b, c, e = points
    wide, slope = math.hypot(*sides[1]), tan(radians(number(o.get("pitch", 35), 5, 75, "pitch")))
    rise = wide/2*slope
    along = scale(sides[0], 1/math.hypot(*sides[0]))
    for p, q in ((b, c), (e, a)):
        middle = scale(add(p, q), .5)
        mesh.face([at(p, height), at(q, height), at(middle, height+rise)], col, [unit(cross(sub(at(q, 0), at(p, 0)), Y))]*3)
        # Its other side, seen from under the roof.
        back = scale(sub(scale(add(add(a, b), add(c, e)), .25), middle), thick/max(math.dist(middle, scale(add(add(a, b), add(c, e)), .25)), 1e-6))
        p, q, middle = add(p, back), add(q, back), add(middle, back)
        mesh.face([at(q, height), at(p, height), at(middle, height+rise)], inner, [unit(cross(sub(at(p, 0), at(q, 0)), Y))]*3)
    ridge = [scale(add(e, a), .5), scale(add(b, c), .5)]
    for (p, q), (s, t) in (((a, b), ridge), ((c, e), ridge[::-1])):
        way = along if (p, q) == (a, b) else scale(along, -1)
        out = (-way[1], way[0])
        low = [add(add(p, scale(out, eaves)), scale(way, -eaves)), add(add(q, scale(out, eaves)), scale(way, eaves))]
        top = [add(s, scale(way, -eaves)), add(t, scale(way, eaves))]
        y, h, deep = height - eaves*slope, height + rise, .12*math.sqrt(1+slope*slope)
        lower = [at(low[0], y), at(low[1], y), at(top[1], h), at(top[0], h)]
        upper = [add(v, (0, deep, 0)) for v in lower]
        mesh.quad(*upper, tiles)
        mesh.quad(*lower[::-1], inner)
        for i in (0, 1, 3):
            j = (i+1) % 4
            mesh.quad(lower[i], lower[j], upper[j], upper[i], tiles)

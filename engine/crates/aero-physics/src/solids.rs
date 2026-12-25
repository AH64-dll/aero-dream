//! Contacts between solids with flat faces: hulls, boxes and single triangles.
//!
//! The direction is found by trying every one that can separate two such solids: the faces of
//! both, and the crosses of their edges. The touching faces are then cut against each other, so a
//! piece lying on a floor stands on up to four points and comes to rest. No search is involved
//! that could stop early, which is why a floor of a kilometre holds a splinter as well as a crate.

use crate::collide::{closest_points_segments, ContactPoint, Manifold};
use crate::collide_extra::{clip_poly_buf, PolyBuf};
use crate::collide_mesh::reduce_to_four;
use crate::hull::ConvexHull;
use aero_math::{Quat, Vec3};

#[derive(Clone, Copy)]
pub(crate) enum Solid<'a> {
    Hull(&'a ConvexHull),
    Box(Vec3),
    /// Corners and the side that is solid ground's outside.
    Triangle([Vec3; 3], Vec3),
}

const BOX_FACES: [[usize; 4]; 6] = [[1, 3, 7, 5], [0, 4, 6, 2], [2, 6, 7, 3], [0, 1, 5, 4], [4, 5, 7, 6], [0, 2, 3, 1]];
const BOX_EDGES: [(usize, usize); 12] =
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];
/// Edges of one solid that can take part: the ones close to the other.
const MOST_EDGES: usize = 24;

impl Solid<'_> {
    fn faces(&self) -> usize {
        match self {
            Solid::Hull(h) => h.polygons.len(),
            Solid::Box(_) => 6,
            Solid::Triangle(..) => 1,
        }
    }

    /// The way out of a face and how far along it the face lies.
    fn face(&self, i: usize) -> (Vec3, f32) {
        match self {
            Solid::Hull(h) => (h.polygons[i].normal, h.polygons[i].offset),
            Solid::Box(half) => {
                let sign = if i % 2 == 0 { 1.0 } else { -1.0 };
                match i / 2 {
                    0 => (Vec3::new(sign, 0.0, 0.0), half.x),
                    1 => (Vec3::new(0.0, sign, 0.0), half.y),
                    _ => (Vec3::new(0.0, 0.0, sign), half.z),
                }
            }
            Solid::Triangle(v, n) => (*n, n.dot(v[0])),
        }
    }

    fn corners(&self, face: usize) -> usize {
        match self {
            Solid::Hull(h) => h.polygons[face].verts.len(),
            Solid::Box(_) => 4,
            Solid::Triangle(..) => 3,
        }
    }

    fn corner(&self, face: usize, k: usize) -> Vec3 {
        match self {
            Solid::Hull(h) => h.vertices[h.polygons[face].verts[k] as usize],
            Solid::Box(half) => box_corner(*half, BOX_FACES[face][k]),
            Solid::Triangle(v, _) => v[k],
        }
    }

    /// A number that the corner has in every face it belongs to, so that a piece rocking from one
    /// face to the next keeps the force on the corners it turns over.
    fn corner_number(&self, face: usize, k: usize) -> u32 {
        match self {
            Solid::Hull(h) => h.polygons[face].verts[k],
            Solid::Box(_) => BOX_FACES[face][k] as u32,
            Solid::Triangle(..) => k as u32,
        }
    }

    fn edges(&self) -> usize {
        match self {
            Solid::Hull(h) => h.edges.len(),
            Solid::Box(_) => 12,
            Solid::Triangle(..) => 3,
        }
    }

    fn edge(&self, i: usize) -> (Vec3, Vec3) {
        match self {
            Solid::Hull(h) => (h.vertices[h.edges[i].0 as usize], h.vertices[h.edges[i].1 as usize]),
            Solid::Box(half) => (box_corner(*half, BOX_EDGES[i].0), box_corner(*half, BOX_EDGES[i].1)),
            Solid::Triangle(v, _) => (v[i], v[(i + 1) % 3]),
        }
    }

    /// The ways out of the two faces at an edge.
    fn sides(&self, i: usize) -> [Vec3; 2] {
        match self {
            Solid::Hull(h) => [h.polygons[h.edge_sides[i].0 as usize].normal, h.polygons[h.edge_sides[i].1 as usize].normal],
            Solid::Box(_) => {
                let (axis, corner) = (i / 4, BOX_EDGES[i].0);
                let side = |k: usize| {
                    let sign = if corner >> k & 1 != 0 { 1.0 } else { -1.0 };
                    [Vec3::X, Vec3::Y, Vec3::Z][k] * sign
                };
                [side((axis + 1) % 3), side((axis + 2) % 3)]
            }
            Solid::Triangle(..) => [Vec3::ZERO; 2],
        }
    }

    /// How far the solid reaches along `d`.
    fn reach(&self, d: Vec3) -> f32 {
        match self {
            Solid::Hull(h) => {
                let mut most = f32::MIN;
                for v in &h.vertices {
                    let x = v.dot(d);
                    if x > most {
                        most = x;
                    }
                }
                most
            }
            Solid::Box(half) => half.x * d.x.abs() + half.y * d.y.abs() + half.z * d.z.abs(),
            Solid::Triangle(v, _) => v[0].dot(d).max(v[1].dot(d)).max(v[2].dot(d)),
        }
    }

    fn outermost(&self, d: Vec3) -> (Vec3, u32) {
        let furthest = |all: &[Vec3]| {
            let mut best = (f32::MIN, Vec3::ZERO, 0);
            for (i, v) in all.iter().enumerate() {
                let x = v.dot(d);
                if x > best.0 {
                    best = (x, *v, i as u32);
                }
            }
            (best.1, best.2)
        };
        match self {
            Solid::Hull(h) => furthest(&h.vertices),
            Solid::Box(half) => {
                let i = (d.x >= 0.0) as usize | ((d.y >= 0.0) as usize) << 1 | ((d.z >= 0.0) as usize) << 2;
                (box_corner(*half, i), i as u32)
            }
            Solid::Triangle(v, _) => furthest(v),
        }
    }

    fn center(&self) -> Vec3 {
        match self {
            Solid::Hull(h) => h.center,
            Solid::Box(_) => Vec3::ZERO,
            Solid::Triangle(v, n) => (v[0] + v[1] + v[2]) * (1.0 / 3.0) - *n * 0.05,
        }
    }

    fn bounds(&self) -> (Vec3, Vec3) {
        match self {
            Solid::Hull(h) => (h.local_bounds.min, h.local_bounds.max),
            Solid::Box(half) => (-*half, *half),
            Solid::Triangle(v, _) => (v[0].min(v[1]).min(v[2]), v[0].max(v[1]).max(v[2])),
        }
    }
}

fn box_corner(h: Vec3, i: usize) -> Vec3 {
    Vec3::new(
        if i & 1 != 0 { h.x } else { -h.x },
        if i & 2 != 0 { h.y } else { -h.y },
        if i & 4 != 0 { h.z } else { -h.z },
    )
}

/// An edge in the other's space. Its sides are the ways out of the two faces that meet there, and `turn` is their
/// cross. That isn't known for triangles, which are flat.
#[derive(Clone, Copy)]
struct Edge {
    from: Vec3,
    to: Vec3,
    sides: [Vec3; 2],
    turn: Vec3,
}

/// Whether two edges can be what touches first, whichever way the solids come together. In all directions that a solid
/// can be touched from, an edge has an arc between the directions of its sides, and the two arcs have to cross.
fn can_meet(a: &Edge, b: &Edge) -> bool {
    let (c0, c1) = (-b.sides[0].dot(a.turn), -b.sides[1].dot(a.turn));
    if c0 * c1 >= 0.0 {
        return false;
    }
    let (a0, a1) = (a.sides[0].dot(b.turn), a.sides[1].dot(b.turn));
    a0 * a1 < 0.0 && c0 * a1 > 0.0
}

/// Whether `p` lies over a face, looking along its normal.
fn over(s: &Solid, face: usize, p: Vec3) -> bool {
    let (n, _) = s.face(face);
    let corners = s.corners(face);
    let mut from = s.corner(face, corners - 1);
    for k in 0..corners {
        let to = s.corner(face, k);
        if (to - from).cross(n).dot(p - from) > 1e-4 {
            return false;
        }
        from = to;
    }
    true
}

/// The edges of `s`, moved into the other's space, that pass within `reach` of the other's bounds.
fn near_edges(s: &Solid, at: Vec3, rot: Quat, other: &Solid, reach: f32, out: &mut [Edge; MOST_EDGES]) -> usize {
    let (lo, hi) = other.bounds();
    let grow = Vec3::splat(reach);
    let (lo, hi) = (lo - grow, hi + grow);
    let mut n = 0;
    for i in 0..s.edges() {
        let (a, b) = s.edge(i);
        let (a, b) = (at + rot * a, at + rot * b);
        let (least, most) = (a.min(b), a.max(b));
        if least.x > hi.x || least.y > hi.y || least.z > hi.z || most.x < lo.x || most.y < lo.y || most.z < lo.z {
            continue;
        }
        if n < MOST_EDGES {
            let [l, r] = s.sides(i);
            let sides = [rot * l, rot * r];
            out[n] = Edge { from: a, to: b, sides, turn: sides[1].cross(sides[0]) };
            n += 1;
        }
    }
    n
}

/// Contacts of two solids, with the direction from A to B, or nothing when they are farther
/// apart than `spec`.
pub(crate) fn solid_solid(a: &Solid, pa: Vec3, ra: Quat, b: &Solid, pb: Vec3, rb: Quat, spec: f32) -> Option<Manifold> {
    // Everything is measured in the space of B, which holds the ground more often than not.
    let back = rb.conjugate();
    let at = back * (pa - pb);
    let rot = (back * ra).normalize();
    let into_a = rot.conjugate();
    let b_from_a = into_a * -at;
    let one_sided = if let Solid::Triangle(_, n) = b { Some(*n) } else { None };

    let (mut sep_b, mut face_b) = (f32::MIN, 0);
    for i in 0..b.faces() {
        let (n, off) = b.face(i);
        let s = n.dot(at) - a.reach(into_a * -n) - off;
        if s > spec {
            return None;
        }
        if s > sep_b {
            (sep_b, face_b) = (s, i);
        }
    }
    // The ground's own direction first, so that lying things do not swap between two faces.
    let (mut sep_a, mut face_a) = (f32::MIN, 0);
    for i in 0..a.faces() {
        let (n, off) = a.face(i);
        let out = rot * n;
        let s = n.dot(b_from_a) - b.reach(-out) - off;
        if s > spec {
            return None;
        }
        if s > sep_a && one_sided.is_none_or(|t| out.dot(t) < -0.05) {
            (sep_a, face_a) = (s, i);
        }
    }
    let flat = sep_a.max(sep_b);

    let blank = Edge { from: Vec3::ZERO, to: Vec3::ZERO, sides: [Vec3::ZERO; 2], turn: Vec3::ZERO };
    let mut ea = [blank; MOST_EDGES];
    let mut eb = [blank; MOST_EDGES];
    let close = spec + flat.min(0.0).abs();
    let na = near_edges(a, at, rot, b, close, &mut ea);
    let nb = if na == 0 { 0 } else { near_edges(b, b_from_a, into_a, a, close, &mut eb) };
    for e in &mut eb[..nb] {
        (e.from, e.to) = (at + rot * e.from, at + rot * e.to);
        e.sides = e.sides.map(|s| rot * s);
        e.turn = rot * e.turn;
    }
    let between = b.center() - (at + rot * a.center());
    let mut best = (f32::MIN, Vec3::ZERO, 0, 0);
    for i in 0..na {
        let da = ea[i].to - ea[i].from;
        for j in 0..nb {
            // Triangles are flat, so for them every pair has to be tried.
            if one_sided.is_none() && !can_meet(&ea[i], &eb[j]) {
                continue;
            }
            let db = eb[j].to - eb[j].from;
            let mut n = da.cross(db);
            let len2 = n.length_squared();
            if len2 < 1e-4 * da.length_squared() * db.length_squared() {
                continue;
            }
            n = n * (1.0 / len2.sqrt());
            let out = if one_sided.is_some() { n.dot(between) } else { n.dot(ea[i].sides[0] + ea[i].sides[1]) };
            if out < 0.0 {
                n = -n;
            }
            let s = n.dot(eb[j].from) - n.dot(ea[i].from);
            if s <= best.0 || s <= flat + 0.002 {
                continue;
            }
            let true_s = if let Some(t) = one_sided {
                if n.dot(t) > -0.05 {
                    continue;
                }
                // Only edges that are the outermost of both along the way count.
                -b.reach(-n) - (n.dot(at) + a.reach(into_a * n))
            } else {
                s
            };
            if true_s > spec {
                return None;
            }
            if true_s > best.0 {
                best = (true_s, n, i, j);
            }
        }
    }

    if best.0 > flat + 0.002 + 0.05 * flat.abs() {
        let (_, n, i, j) = best;
        let (on_a, on_b) = closest_points_segments(ea[i].from, ea[i].to, eb[j].from, eb[j].to);
        let mut m = Manifold::empty();
        m.normal = rb * n;
        m.push(ContactPoint {
            point_a: pb + rb * on_a,
            point_b: pb + rb * on_b,
            separation: best.0,
            id: 0x4000_0000 + (i * MOST_EDGES + j) as u32,
        });
        return Some(m);
    }

    let by_b = sep_b + 0.001 + 0.02 * sep_b.abs() >= sep_a;
    let (holds, face, lies, holds_at, holds_rot, lies_at, lies_rot) = if by_b {
        (b, face_b, a, Vec3::ZERO, Quat::IDENTITY, at, rot)
    } else {
        (a, face_a, b, at, rot, Vec3::ZERO, Quat::IDENTITY)
    };
    let (local_n, off) = holds.face(face);
    let n = holds_rot * local_n;
    let height = n.dot(holds_at) + off;
    let toward = lies_rot.conjugate() * -n;
    let (mut facing, mut most) = (0, f32::MIN);
    for i in 0..lies.faces() {
        let d = lies.face(i).0.dot(toward);
        if d > most {
            (facing, most) = (i, d);
        }
    }
    let mut poly = PolyBuf::new();
    for k in 0..lies.corners(facing) {
        poly.push(lies_at + lies_rot * lies.corner(facing, k), lies.corner_number(facing, k));
    }
    let corners = holds.corners(face);
    let mut from = holds_at + holds_rot * holds.corner(face, corners - 1);
    for k in 0..corners {
        let to = holds_at + holds_rot * holds.corner(face, k);
        let side = (to - from).cross(n);
        let len = side.length();
        if len > 1e-6 {
            let side = side * (1.0 / len);
            poly = clip_poly_buf(&poly, side, side.dot(from), 1 + k as u32);
            if poly.len == 0 {
                break;
            }
        }
        from = to;
    }
    let code = ((face as u32) << 20) ^ if by_b { 0x2000_0000 } else { 0 };
    let blank = ContactPoint { point_a: Vec3::ZERO, point_b: Vec3::ZERO, separation: 0.0, id: 0 };
    let mut found = [blank; PolyBuf::MOST];
    let mut count = 0;
    for &(p, id) in &poly.pts[..poly.len] {
        let s = n.dot(p) - height;
        if s <= spec {
            let on = p - n * s;
            let (point_a, point_b) = if by_b { (p, on) } else { (on, p) };
            found[count] = ContactPoint { point_a, point_b, separation: s, id: code ^ id };
            count += 1;
        }
    }
    let way = if by_b { -n } else { n };
    let mut m = Manifold::empty();
    // The face that looks most toward the other is not always the one with the outermost corner.
    let (corner, number) = lies.outermost(toward);
    let deepest = lies_at + lies_rot * corner;
    let deep = n.dot(deepest) - height;
    let least = found[..count].iter().fold(f32::MAX, |l, c| l.min(c.separation));
    if deep < least - 0.002 && deep <= spec && (count == 0 || over(holds, face, holds_rot.conjugate() * (deepest - holds_at))) {
        if count == 0 && one_sided.is_some() {
            return None;
        }
        let on = deepest - n * deep;
        let (point_a, point_b) = if by_b { (deepest, on) } else { (on, deepest) };
        let at = count.min(PolyBuf::MOST - 1);
        found[at] = ContactPoint { point_a, point_b, separation: deep, id: code ^ number };
        count = at + 1;
    }
    reduce_to_four(&mut found[..count], way, &mut m);
    m.normal = rb * way;
    for p in &mut m.points[..m.count] {
        p.point_a = pb + rb * p.point_a;
        p.point_b = pb + rb * p.point_b;
    }
    Some(m)
}

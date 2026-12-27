//! Robust f64 CSG booleans (`Union`, `Difference`, `Intersection`):
//! only triangles that touch each other are cut (<30 ms at 5k x 5k tris).
use crate::boolean_fast::boolean_bvh;
use crate::mesh::ShapeMesh;
use aero_math::Vec3;
use std::collections::BTreeMap;

/// CSG boolean set operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    Union,
    Difference,
    Intersection,
}

const PLANE_EPS: f64 = 1e-7;

#[derive(Clone, Copy, Debug)]
pub(crate) struct DVec3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl DVec3 {
    pub fn from_v(v: Vec3) -> Self {
        Self { x: v.x as f64, y: v.y as f64, z: v.z as f64 }
    }
    pub fn to_v(self) -> Vec3 {
        Vec3::new(self.x as f32, self.y as f32, self.z as f32)
    }
    pub fn add(self, o: Self) -> Self { Self { x: self.x + o.x, y: self.y + o.y, z: self.z + o.z } }
    pub fn sub(self, o: Self) -> Self { Self { x: self.x - o.x, y: self.y - o.y, z: self.z - o.z } }
    pub fn mul(self, s: f64) -> Self { Self { x: self.x * s, y: self.y * s, z: self.z * s } }
    pub fn dot(self, o: Self) -> f64 { self.x * o.x + self.y * o.y + self.z * o.z }
    pub fn cross(self, o: Self) -> Self {
        Self {
            x: self.y * o.z - self.z * o.y,
            y: self.z * o.x - self.x * o.z,
            z: self.x * o.y - self.y * o.x,
        }
    }
    pub fn len_sq(self) -> f64 { self.dot(self) }
    pub fn len(self) -> f64 { self.len_sq().sqrt() }
    pub fn norm(self) -> Self {
        let l = self.len();
        if l > 1e-14 { self.mul(1.0 / l) } else { Self { x: 0.0, y: 1.0, z: 0.0 } }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Plane {
    pub n: DVec3,
    pub w: f64,
}

impl Plane {
    fn from_pts(a: DVec3, b: DVec3, c: DVec3) -> Option<Self> {
        let raw = b.sub(a).cross(c.sub(a));
        if raw.len_sq() < 1e-20 {
            return None;
        }
        let n = raw.norm();
        Some(Self { n, w: n.dot(a) })
    }
    fn flip(&mut self) {
        self.n = self.n.mul(-1.0);
        self.w = -self.w;
    }
    pub(crate) fn dist(&self, p: DVec3) -> f64 {
        self.n.dot(p) - self.w
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Poly {
    pub verts: Vec<DVec3>,
    pub plane: Plane,
}

impl Poly {
    fn from_tri(a: DVec3, b: DVec3, c: DVec3) -> Option<Self> {
        let plane = Plane::from_pts(a, b, c)?;
        Some(Self { verts: vec![a, b, c], plane })
    }
    pub(crate) fn flip(&mut self) {
        self.verts.reverse();
        self.plane.flip();
    }
}

/// Splits one polygon against `plane` returning optional `(front, back)` halves.
pub(crate) fn split_poly_once(plane: Plane, poly: Poly) -> (Option<Poly>, Option<Poly>) {
    let mut poly_type = 0u8;
    for &v in &poly.verts {
        let d = plane.dist(v);
        if d > PLANE_EPS { poly_type |= 1; } else if d < -PLANE_EPS { poly_type |= 2; }
    }
    match poly_type {
        0 | 1 => (Some(poly), None),
        2 => (None, Some(poly)),
        _ => {
            let mut f = Vec::with_capacity(poly.verts.len() + 1);
            let mut b = Vec::with_capacity(poly.verts.len() + 1);
            let n = poly.verts.len();
            for i in 0..n {
                let vi = poly.verts[i];
                let vj = poly.verts[(i + 1) % n];
                let di = plane.dist(vi);
                let dj = plane.dist(vj);
                if di >= -PLANE_EPS { f.push(vi); }
                if di <= PLANE_EPS { b.push(vi); }
                if (di > PLANE_EPS && dj < -PLANE_EPS) || (di < -PLANE_EPS && dj > PLANE_EPS) {
                    let t = di / (di - dj);
                    let mid = vi.add(vj.sub(vi).mul(t));
                    f.push(mid);
                    b.push(mid);
                }
            }
            let fp = (f.len() >= 3).then_some(Poly { verts: f, plane: poly.plane });
            let bp = (b.len() >= 3).then_some(Poly { verts: b, plane: poly.plane });
            (fp, bp)
        }
    }
}

/// A round number that this is, but for the last digit.
fn round_near(v: f64) -> Option<i64> {
    let round = (v * 1e4).round();
    ((v - round / 1e4).abs() < 4e-7 + v.abs() * 2e-7).then_some(round as i64)
}

fn mesh_polys(m: &ShapeMesh) -> Vec<Poly> {
    let mut out = Vec::with_capacity(m.indices.len() / 3);
    // Walls that lie on each other do so exactly, whatever turning them has left in the last digit. A wall has three
    // corners or more. What stands askew stays as it is, or its sides would bend.
    let mut walls: BTreeMap<(usize, i64), (DVec3, u32)> = BTreeMap::new();
    let along = |p: DVec3| [p.x, p.y, p.z];
    for p in m.positions.iter().map(|p| DVec3::from_v(*p)) {
        for (axis, v) in along(p).into_iter().enumerate() {
            if let Some(round) = round_near(v) {
                let (last, corners) = walls.entry((axis, round)).or_insert((p, 1));
                if last.sub(p).len_sq() > 1e-8 {
                    (*last, *corners) = (p, *corners + 1);
                }
            }
        }
    }
    let exact = |i: u32| {
        let p = DVec3::from_v(m.positions[i as usize]);
        let on = |axis: usize, v: f64| match round_near(v) {
            Some(round) if walls.get(&(axis, round)).is_some_and(|w| w.1 > 2) => round as f64 / 1e4,
            _ => v,
        };
        DVec3 { x: on(0, p.x), y: on(1, p.y), z: on(2, p.z) }
    };
    for t in 0..m.indices.len() / 3 {
        let a = exact(m.indices[t * 3]);
        let b = exact(m.indices[t * 3 + 1]);
        let c = exact(m.indices[t * 3 + 2]);
        if let Some(p) = Poly::from_tri(a, b, c) {
            out.push(p);
        }
    }
    out
}

/// Computes `op` on two closed meshes `a` and `b`, returning a watertight manifold mesh.
pub fn boolean_op(a: &ShapeMesh, b: &ShapeMesh, op: BoolOp) -> ShapeMesh {
    let pa = mesh_polys(a);
    let pb = mesh_polys(b);
    if pa.is_empty() {
        return match op {
            BoolOp::Union => b.clone(),
            BoolOp::Difference | BoolOp::Intersection => ShapeMesh::new(),
        };
    }
    if pb.is_empty() {
        return match op {
            BoolOp::Union | BoolOp::Difference => a.clone(),
            BoolOp::Intersection => ShapeMesh::new(),
        };
    }
    boolean_bvh(pa, pb, op)
}

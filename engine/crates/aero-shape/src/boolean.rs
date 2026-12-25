//! Robust f64 CSG booleans (`Union`, `Difference`, `Intersection`):
//! BSP for small meshes and BVH-localized clipping (<30 ms at 5k x 5k tris) for large/curved meshes.
use crate::boolean_fast::boolean_bvh;
use crate::boolean_heal::build_healed_mesh_fast;
use crate::mesh::ShapeMesh;
use aero_math::Vec3;

/// CSG boolean set operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp {
    Union,
    Difference,
    Intersection,
}

const PLANE_EPS: f64 = 1e-7;
const MAX_DEPTH: usize = 512;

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

fn split_poly(
    plane: Plane,
    poly: Poly,
    coplanar_front: &mut Vec<Poly>,
    coplanar_back: &mut Vec<Poly>,
    front: &mut Vec<Poly>,
    back: &mut Vec<Poly>,
) {
    let mut poly_type = 0u8;
    for &v in &poly.verts {
        let d = plane.dist(v);
        if d > PLANE_EPS {
            poly_type |= 1;
        } else if d < -PLANE_EPS {
            poly_type |= 2;
        }
    }
    match poly_type {
        0 => {
            if plane.n.dot(poly.plane.n) > 0.0 {
                coplanar_front.push(poly);
            } else {
                coplanar_back.push(poly);
            }
        }
        1 => front.push(poly),
        2 => back.push(poly),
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
            if f.len() >= 3 { front.push(Poly { verts: f, plane: poly.plane }); }
            if b.len() >= 3 { back.push(Poly { verts: b, plane: poly.plane }); }
        }
    }
}

struct BspNode {
    plane: Option<Plane>,
    polys: Vec<Poly>,
    front: Option<Box<BspNode>>,
    back: Option<Box<BspNode>>,
}

impl BspNode {
    fn new(polys: Vec<Poly>) -> Self {
        let mut node = Self { plane: None, polys: Vec::new(), front: None, back: None };
        node.build(polys, 0);
        node
    }

    fn invert(&mut self) {
        for p in &mut self.polys { p.flip(); }
        if let Some(pl) = &mut self.plane { pl.flip(); }
        if let Some(f) = &mut self.front { f.invert(); }
        if let Some(b) = &mut self.back { b.invert(); }
        std::mem::swap(&mut self.front, &mut self.back);
    }

    /// Standard iterative CSG BSP clip: keeps front + coplanar-same, drops back + coplanar-opposite.
    fn clip_polys(&self, polys: Vec<Poly>) -> Vec<Poly> {
        let mut out = Vec::new();
        let mut stack = vec![(self, polys)];
        while let Some((node, cur)) = stack.pop() {
            let Some(plane) = node.plane else {
                out.extend(cur);
                continue;
            };
            let mut front = Vec::new();
            let mut back = Vec::new();
            let mut cf = Vec::new();
            let mut cb = Vec::new();
            for p in cur {
                split_poly(plane, p, &mut cf, &mut cb, &mut front, &mut back);
            }
            front.extend(cf);
            back.extend(cb);
            if !front.is_empty() {
                match &node.front {
                    Some(f) => stack.push((f, front)),
                    None => out.extend(front),
                }
            }
            if !back.is_empty() {
                if let Some(b) = &node.back {
                    stack.push((b, back));
                }
            }
        }
        out
    }

    fn build(&mut self, polys: Vec<Poly>, depth: usize) {
        if polys.is_empty() { return; }
        if depth >= MAX_DEPTH {
            self.polys.extend(polys);
            return;
        }
        let plane = match self.plane {
            Some(pl) => pl,
            None => {
                // Sample up to 9 candidate planes to keep convex bevel/cylinder trees balanced.
                let n = polys.len();
                let mut best_pl = polys[n / 2].plane;
                let mut best_score = usize::MAX;
                let step = (n / 9).max(1);
                let mut idx = 0;
                while idx < n {
                    let cand = polys[idx].plane;
                    let (mut fc, mut bc, mut sc) = (0usize, 0usize, 0usize);
                    for p in &polys {
                        let mut pt = 0u8;
                        for &v in &p.verts {
                            let d = cand.dist(v);
                            if d > PLANE_EPS { pt |= 1; } else if d < -PLANE_EPS { pt |= 2; }
                        }
                        match pt { 1 => fc += 1, 2 => bc += 1, 3 => sc += 1, _ => {} }
                    }
                    let score = fc.abs_diff(bc) + sc * 2;
                    if score < best_score {
                        best_score = score;
                        best_pl = cand;
                    }
                    idx += step;
                }
                self.plane = Some(best_pl);
                best_pl
            }
        };
        let mut front = Vec::new();
        let mut back = Vec::new();
        let mut cf = Vec::new();
        let mut cb = Vec::new();
        for p in polys {
            split_poly(plane, p, &mut cf, &mut cb, &mut front, &mut back);
        }
        self.polys.extend(cf);
        self.polys.extend(cb);
        if !front.is_empty() {
            match &mut self.front {
                Some(f) => f.build(front, depth + 1),
                None => {
                    let node = Self { plane: None, polys: Vec::new(), front: None, back: None };
                    let mut child = Box::new(node);
                    child.build(front, depth + 1);
                    self.front = Some(child);
                }
            }
        }
        if !back.is_empty() {
            match &mut self.back {
                Some(b) => b.build(back, depth + 1),
                None => {
                    let node = Self { plane: None, polys: Vec::new(), front: None, back: None };
                    let mut child = Box::new(node);
                    child.build(back, depth + 1);
                    self.back = Some(child);
                }
            }
        }
    }
}

fn mesh_polys(m: &ShapeMesh) -> Vec<Poly> {
    let mut out = Vec::with_capacity(m.indices.len() / 3);
    for t in 0..m.indices.len() / 3 {
        let a = DVec3::from_v(m.positions[m.indices[t * 3] as usize]);
        let b = DVec3::from_v(m.positions[m.indices[t * 3 + 1] as usize]);
        let c = DVec3::from_v(m.positions[m.indices[t * 3 + 2] as usize]);
        if let Some(p) = Poly::from_tri(a, b, c) {
            out.push(p);
        }
    }
    out
}

fn poly_aabb(polys: &[Poly]) -> (DVec3, DVec3) {
    let mut min = DVec3 { x: f64::MAX, y: f64::MAX, z: f64::MAX };
    let mut max = DVec3 { x: f64::MIN, y: f64::MIN, z: f64::MIN };
    for p in polys {
        for v in &p.verts {
            min.x = min.x.min(v.x); min.y = min.y.min(v.y); min.z = min.z.min(v.z);
            max.x = max.x.max(v.x); max.y = max.y.max(v.y); max.z = max.z.max(v.z);
        }
    }
    (min, max)
}

fn poly_overlaps_box(p: &Poly, min: DVec3, max: DVec3, pad: f64) -> bool {
    let (pmin, pmax) = poly_aabb(std::slice::from_ref(p));
    pmin.x - pad <= max.x && pmax.x + pad >= min.x
        && pmin.y - pad <= max.y && pmax.y + pad >= min.y
        && pmin.z - pad <= max.z && pmax.z + pad >= min.z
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
    // Use BVH-localized clipping for large/curved meshes (5k x 5k tris under 30 ms).
    if pa.len() + pb.len() > 256 {
        return boolean_bvh(pa, pb, op);
    }
    let (amin, amax) = poly_aabb(&pa);
    let (bmin, bmax) = poly_aabb(&pb);
    let (mut pa_in, mut pa_out) = (Vec::new(), Vec::new());
    for p in pa {
        if poly_overlaps_box(&p, bmin, bmax, 1e-4) { pa_in.push(p); } else { pa_out.push(p); }
    }
    let (mut pb_in, mut pb_out) = (Vec::new(), Vec::new());
    for p in pb {
        if poly_overlaps_box(&p, amin, amax, 1e-4) { pb_in.push(p); } else { pb_out.push(p); }
    }

    let mut out_polys = Vec::new();
    match op {
        BoolOp::Union | BoolOp::Difference => out_polys.extend(pa_out),
        BoolOp::Intersection => {}
    }
    if matches!(op, BoolOp::Union) {
        out_polys.extend(pb_out);
    }
    if !pa_in.is_empty() || !pb_in.is_empty() {
        let mut na = BspNode::new(mesh_polys(a));
        let mut nb = BspNode::new(mesh_polys(b));
        let mut ca = pa_in;
        let mut cb = pb_in;
        match op {
            BoolOp::Union => {
                ca = nb.clip_polys(ca);
                cb = na.clip_polys(cb);
                for p in &mut cb { p.flip(); }
                cb = na.clip_polys(cb);
                for p in &mut cb { p.flip(); }
            }
            BoolOp::Difference => {
                na.invert();
                for p in &mut ca { p.flip(); }
                ca = nb.clip_polys(ca);
                cb = na.clip_polys(cb);
                for p in &mut cb { p.flip(); }
                cb = na.clip_polys(cb);
                for p in &mut ca { p.flip(); }
            }
            BoolOp::Intersection => {
                na.invert();
                nb.invert();
                for p in &mut ca { p.flip(); }
                ca = nb.clip_polys(ca);
                for p in &mut ca { p.flip(); }
                cb = na.clip_polys(cb);
                for p in &mut cb { p.flip(); }
                cb = na.clip_polys(cb);
                for p in &mut cb { p.flip(); }
            }
        }
        out_polys.extend(ca);
        out_polys.extend(cb);
    }
    let flags = vec![true; out_polys.len()];
    build_healed_mesh_fast(&out_polys, &flags)
}

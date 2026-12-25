//! Flat AABB BVH over CSG polygons for fast dual-tree overlap discovery and ray-parity tests.
use crate::boolean::{DVec3, Poly};

#[derive(Clone, Copy, Debug)]
pub(crate) struct BvhNode {
    pub min: DVec3,
    pub max: DVec3,
    /// For leaves (`count > 0`): start index into `indices`. For internal: left child index.
    pub first: u32,
    pub count: u32,
}

pub(crate) struct PolyBvh {
    pub nodes: Vec<BvhNode>,
    pub indices: Vec<u32>,
    pub tri_bounds: Vec<(DVec3, DVec3)>,
}

const LEAF_CAP: usize = 6;
const PAD: f64 = 1e-6;

#[inline]
pub(crate) fn poly_bounds(p: &Poly) -> (DVec3, DVec3) {
    let mut mn = p.verts[0];
    let mut mx = p.verts[0];
    for &v in &p.verts[1..] {
        mn.x = mn.x.min(v.x); mn.y = mn.y.min(v.y); mn.z = mn.z.min(v.z);
        mx.x = mx.x.max(v.x); mx.y = mx.y.max(v.y); mx.z = mx.z.max(v.z);
    }
    (mn, mx)
}

#[inline]
pub(crate) fn aabb_overlap(a_min: DVec3, a_max: DVec3, b_min: DVec3, b_max: DVec3, pad: f64) -> bool {
    a_min.x - pad <= b_max.x && a_max.x + pad >= b_min.x
        && a_min.y - pad <= b_max.y && a_max.y + pad >= b_min.y
        && a_min.z - pad <= b_max.z && a_max.z + pad >= b_min.z
}

#[inline]
fn ray_aabb(o: DVec3, inv_d: DVec3, mn: DVec3, mx: DVec3) -> bool {
    let t1 = (mn.x - o.x) * inv_d.x;
    let t2 = (mx.x - o.x) * inv_d.x;
    let t3 = (mn.y - o.y) * inv_d.y;
    let t4 = (mx.y - o.y) * inv_d.y;
    let t5 = (mn.z - o.z) * inv_d.z;
    let t6 = (mx.z - o.z) * inv_d.z;
    let tmin = t1.min(t2).max(t3.min(t4)).max(t5.min(t6));
    let tmax = t1.max(t2).min(t3.max(t4)).min(t5.max(t6));
    tmax >= 0.0 && tmax >= tmin
}

/// Moller-Trumbore ray-triangle hit returning `Some((t, grazing))`.
#[inline]
fn ray_tri(o: DVec3, d: DVec3, v0: DVec3, v1: DVec3, v2: DVec3) -> Option<(f64, bool)> {
    let e1 = v1.sub(v0);
    let e2 = v2.sub(v0);
    let h = d.cross(e2);
    let a = e1.dot(h);
    if a.abs() < 1e-11 { return None; }
    let f = 1.0 / a;
    let s = o.sub(v0);
    let u = f * s.dot(h);
    if u < -1e-7 || u > 1.0 + 1e-7 { return None; }
    let q = s.cross(e1);
    let v = f * d.dot(q);
    if v < -1e-7 || u + v > 1.0 + 1e-7 { return None; }
    let t = f * e2.dot(q);
    if t <= 1e-8 { return None; }
    let graze = u < 1e-5 || v < 1e-5 || u + v > 1.0 - 1e-5 || a.abs() < 1e-7;
    Some((t, graze))
}

impl PolyBvh {
    pub fn build(polys: &[Poly]) -> Self {
        let n = polys.len();
        let mut tri_bounds = Vec::with_capacity(n);
        let mut centroids = Vec::with_capacity(n);
        let mut indices = Vec::with_capacity(n);
        for (i, p) in polys.iter().enumerate() {
            let b = poly_bounds(p);
            tri_bounds.push(b);
            centroids.push(b.0.add(b.1).mul(0.5));
            indices.push(i as u32);
        }
        let mut bvh = Self {
            nodes: Vec::with_capacity((n * 2).max(1)),
            indices,
            tri_bounds,
        };
        if n > 0 {
            bvh.nodes.push(BvhNode {
                min: DVec3 { x: 0.0, y: 0.0, z: 0.0 },
                max: DVec3 { x: 0.0, y: 0.0, z: 0.0 },
                first: 0,
                count: n as u32,
            });
            bvh.subdivide(0, 0, n, &centroids);
        }
        bvh
    }

    fn subdivide(&mut self, node_idx: usize, start: usize, end: usize, centroids: &[DVec3]) {
        let mut mn = DVec3 { x: f64::MAX, y: f64::MAX, z: f64::MAX };
        let mut mx = DVec3 { x: f64::MIN, y: f64::MIN, z: f64::MIN };
        let mut cmn = mn;
        let mut cmx = mx;
        for &ti in &self.indices[start..end] {
            let (tmin, tmax) = self.tri_bounds[ti as usize];
            mn.x = mn.x.min(tmin.x); mn.y = mn.y.min(tmin.y); mn.z = mn.z.min(tmin.z);
            mx.x = mx.x.max(tmax.x); mx.y = mx.y.max(tmax.y); mx.z = mx.z.max(tmax.z);
            let c = centroids[ti as usize];
            cmn.x = cmn.x.min(c.x); cmn.y = cmn.y.min(c.y); cmn.z = cmn.z.min(c.z);
            cmx.x = cmx.x.max(c.x); cmx.y = cmx.y.max(c.y); cmx.z = cmx.z.max(c.z);
        }
        self.nodes[node_idx].min = mn;
        self.nodes[node_idx].max = mx;
        let count = end - start;
        if count <= LEAF_CAP {
            self.nodes[node_idx].first = start as u32;
            self.nodes[node_idx].count = count as u32;
            return;
        }
        let ex = cmx.x - cmn.x;
        let ey = cmx.y - cmn.y;
        let ez = cmx.z - cmn.z;
        let axis = if ex >= ey && ex >= ez { 0 } else if ey >= ez { 1 } else { 2 };
        let coord = |c: DVec3| match axis { 0 => c.x, 1 => c.y, _ => c.z };
        let split_val = 0.5 * (match axis { 0 => cmn.x + cmx.x, 1 => cmn.y + cmx.y, _ => cmn.z + cmx.z });
        let mut mid = start;
        for i in start..end {
            let ti = self.indices[i] as usize;
            if coord(centroids[ti]) < split_val {
                self.indices.swap(i, mid);
                mid += 1;
            }
        }
        if mid == start || mid == end {
            mid = start + count / 2;
        }
        let left_idx = self.nodes.len();
        let dummy = BvhNode { min: mn, max: mx, first: 0, count: 0 };
        self.nodes.push(dummy);
        self.nodes.push(dummy);
        self.nodes[node_idx].first = left_idx as u32;
        self.nodes[node_idx].count = 0;
        self.subdivide(left_idx, start, mid, centroids);
        self.subdivide(left_idx + 1, mid, end, centroids);
    }

    /// Finds all actually-intersecting (or coplanar-overlapping) triangle index pairs `(ia, ib)`.
    pub fn collect_overlaps(
        &self,
        other: &PolyBvh,
        pa: &[Poly],
        pb: &[Poly],
        a_hits: &mut [Vec<u32>],
        b_hits: &mut [Vec<u32>],
    ) {
        if self.nodes.is_empty() || other.nodes.is_empty() { return; }
        let mut stack = vec![(0u32, 0u32)];
        while let Some((na, nb)) = stack.pop() {
            let a = &self.nodes[na as usize];
            let b = &other.nodes[nb as usize];
            if !aabb_overlap(a.min, a.max, b.min, b.max, PAD) { continue; }
            if a.count > 0 && b.count > 0 {
                let sa = a.first as usize;
                let ea = sa + a.count as usize;
                let sb = b.first as usize;
                let eb = sb + b.count as usize;
                for &ia in &self.indices[sa..ea] {
                    let (amin, amax) = self.tri_bounds[ia as usize];
                    for &ib in &other.indices[sb..eb] {
                        let (bmin, bmax) = other.tri_bounds[ib as usize];
                        if aabb_overlap(amin, amax, bmin, bmax, PAD)
                            && tris_intersect(&pa[ia as usize], &pb[ib as usize])
                        {
                            a_hits[ia as usize].push(ib);
                            b_hits[ib as usize].push(ia);
                        }
                    }
                }
            } else if a.count == 0 && (b.count > 0 || aabb_diag(a) >= aabb_diag(b)) {
                stack.push((a.first, nb));
                stack.push((a.first + 1, nb));
            } else {
                stack.push((na, b.first));
                stack.push((na, b.first + 1));
            }
        }
    }

    /// Exact parity point-in-solid test using up to 3 skewed ray directions to avoid edge grazing.
    pub fn is_inside(&self, p: DVec3, polys: &[Poly]) -> bool {
        if self.nodes.is_empty() { return false; }
        const DIRS: [DVec3; 3] = [
            DVec3 { x: 0.8191520, y: 0.3714217, z: 0.4368934 },
            DVec3 { x: -0.4271832, y: 0.7931125, z: -0.4341521 },
            DVec3 { x: 0.2943118, y: -0.5284193, z: 0.7962121 },
        ];
        let mut inside_votes = 0u32;
        let mut clean_votes = 0u32;
        let mut stack = Vec::with_capacity(64);
        for d in DIRS {
            let inv = DVec3 { x: 1.0 / d.x, y: 1.0 / d.y, z: 1.0 / d.z };
            let mut hits = 0u32;
            let mut grazed = false;
            stack.clear();
            stack.push(0u32);
            while let Some(ni) = stack.pop() {
                let node = &self.nodes[ni as usize];
                if !ray_aabb(p, inv, node.min, node.max) { continue; }
                if node.count > 0 {
                    let s = node.first as usize;
                    for &ti in &self.indices[s..s + node.count as usize] {
                        let vs = &polys[ti as usize].verts;
                        if let Some((_, g)) = ray_tri(p, d, vs[0], vs[1], vs[2]) {
                            hits += 1;
                            if g { grazed = true; }
                        }
                    }
                } else {
                    stack.push(node.first);
                    stack.push(node.first + 1);
                }
            }
            if !grazed {
                return (hits & 1) == 1;
            }
            clean_votes += 1;
            if (hits & 1) == 1 { inside_votes += 1; }
            if clean_votes == 3 { return inside_votes >= 2; }
        }
        inside_votes >= 2
    }
}

#[inline]
fn aabb_diag(n: &BvhNode) -> f64 {
    let dx = n.max.x - n.min.x;
    let dy = n.max.y - n.min.y;
    let dz = n.max.z - n.min.z;
    dx * dx + dy * dy + dz * dz
}

/// Computes the 1D interval along `dir` where triangle `verts` intersects the plane with signed `dists`.
#[inline]
fn tri_line_interval(verts: &[DVec3], dists: [f64; 3], dir: DVec3) -> Option<(f64, f64)> {
    const EPS: f64 = 1e-6;
    let mut mn = f64::MAX;
    let mut mx = f64::MIN;
    let mut count = 0usize;
    for i in 0..3 {
        let j = (i + 1) % 3;
        let di = dists[i];
        let dj = dists[j];
        if di.abs() <= EPS {
            let p = verts[i].dot(dir);
            mn = mn.min(p); mx = mx.max(p); count += 1;
        }
        if (di > EPS && dj < -EPS) || (di < -EPS && dj > EPS) {
            let t = di / (di - dj);
            let q = verts[i].add(verts[j].sub(verts[i]).mul(t)).dot(dir);
            mn = mn.min(q); mx = mx.max(q); count += 1;
        }
    }
    (count > 0).then_some((mn, mx))
}

/// Moller interval-overlap triangle-triangle intersection test (returns true for coplanar overlap too).
#[inline]
fn tris_intersect(pa: &Poly, pb: &Poly) -> bool {
    const EPS: f64 = 1e-6;
    let da = [
        pb.plane.dist(pa.verts[0]),
        pb.plane.dist(pa.verts[1]),
        pb.plane.dist(pa.verts[2]),
    ];
    if (da[0] > EPS && da[1] > EPS && da[2] > EPS) || (da[0] < -EPS && da[1] < -EPS && da[2] < -EPS) {
        return false;
    }
    let db = [
        pa.plane.dist(pb.verts[0]),
        pa.plane.dist(pb.verts[1]),
        pa.plane.dist(pb.verts[2]),
    ];
    if (db[0] > EPS && db[1] > EPS && db[2] > EPS) || (db[0] < -EPS && db[1] < -EPS && db[2] < -EPS) {
        return false;
    }
    let dir = pa.plane.n.cross(pb.plane.n);
    if dir.len_sq() < 1e-10 {
        return true; // Coplanar and AABBs overlap.
    }
    let (Some((a0, a1)), Some((b0, b1))) = (
        tri_line_interval(&pa.verts, da, dir),
        tri_line_interval(&pb.verts, db, dir),
    ) else {
        return false;
    };
    a0.max(b0) <= a1.min(b1) + 1e-6
}

//! Convex hull built via 3D Quickhull, with face planes and half-space clipping.

use crate::mass::MassProps;
use crate::types::{clean_vec3, fmax, hash_u32, hash_vec3, PhysicsError};
use aero_math::{Aabb, Vec3};

/// A closed convex polyhedron with outward CCW triangle faces.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvexHull {
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    pub normals: Vec<Vec3>,
    pub offsets: Vec<f32>,
    /// Coplanar polygon loops merged from `faces`, used for manifold clipping.
    pub polygons: Vec<HullPolygon>,
    /// Every edge between two polygons once.
    pub edges: Vec<(u32, u32)>,
    /// The two polygons at each of them.
    pub edge_sides: Vec<(u32, u32)>,
    pub center: Vec3,
    pub local_bounds: Aabb,
}

/// One merged outward face polygon on a `ConvexHull`.
#[derive(Clone, Debug, PartialEq)]
pub struct HullPolygon {
    pub normal: Vec3,
    pub offset: f32,
    pub verts: Vec<u32>,
}

const MAX_HULL_INPUT: usize = 65_536;
const MAX_HULL_VERTS: usize = 512;

impl ConvexHull {
    /// Builds a closed convex hull from a point cloud using 3D Quickhull.
    pub fn from_points(raw: &[Vec3]) -> Result<Self, PhysicsError> {
        if raw.len() < 4 {
            return Err(PhysicsError::new("convex hull needs at least 4 points"));
        }
        if raw.len() > MAX_HULL_INPUT {
            return Err(PhysicsError::new("convex hull input exceeds limit"));
        }
        let mut pts: Vec<Vec3> = Vec::with_capacity(raw.len());
        for &p in raw {
            if !p.is_finite() {
                continue;
            }
            if !pts.iter().any(|&q| (q - p).length_squared() < 1e-10) {
                pts.push(p);
            }
        }
        if pts.len() < 4 {
            return Err(PhysicsError::new("convex hull points are coincident"));
        }
        let bounds = Aabb::of(&pts);
        let scale = fmax(fmax(bounds.max.x - bounds.min.x, bounds.max.y - bounds.min.y),
            bounds.max.z - bounds.min.z);
        if scale < 1e-6 {
            return Err(PhysicsError::new("convex hull extent is degenerate"));
        }
        let eps = scale * 1e-5;
        let (i0, i1, i2, i3) = initial_simplex(&pts, eps)?;
        let mut used = vec![false; pts.len()];
        used[i0] = true;
        used[i1] = true;
        used[i2] = true;
        used[i3] = true;

        let mut tris: Vec<QFace> = Vec::with_capacity(64);
        let center = (pts[i0] + pts[i1] + pts[i2] + pts[i3]) * 0.25;
        push_oriented_face(&mut tris, &pts, i0, i1, i2, center);
        push_oriented_face(&mut tris, &pts, i0, i2, i3, center);
        push_oriented_face(&mut tris, &pts, i0, i3, i1, center);
        push_oriented_face(&mut tris, &pts, i1, i3, i2, center);

        // Assign each remaining point to the first visible face with largest margin.
        for (pi, &p) in pts.iter().enumerate() {
            if used[pi] {
                continue;
            }
            let mut best = None;
            let mut best_d = eps;
            for (fi, f) in tris.iter().enumerate() {
                let d = f.normal.dot(p) - f.offset;
                if d > best_d {
                    best_d = d;
                    best = Some(fi);
                }
            }
            if let Some(fi) = best {
                tris[fi].outside.push(pi);
            }
        }

        let mut hull_count = 4usize;
        let mut horizon: Vec<(usize, usize)> = Vec::new();
        let mut visible: Vec<bool> = Vec::new();
        let mut reassigned: Vec<usize> = Vec::new();
        while hull_count < MAX_HULL_VERTS {
            // Find the face with the furthest outside point.
            let mut pick_f = None;
            let mut pick_p = 0usize;
            let mut pick_d = eps;
            for (fi, f) in tris.iter().enumerate() {
                if !f.alive {
                    continue;
                }
                for &pi in &f.outside {
                    let d = f.normal.dot(pts[pi]) - f.offset;
                    if d > pick_d {
                        pick_d = d;
                        pick_f = Some(fi);
                        pick_p = pi;
                    }
                }
            }
            let Some(_start_f) = pick_f else { break };
            let eye = pts[pick_p];
            used[pick_p] = true;
            hull_count += 1;

            visible.clear();
            visible.resize(tris.len(), false);
            let mut any_vis = false;
            for (fi, f) in tris.iter().enumerate() {
                if f.alive && f.normal.dot(eye) - f.offset > eps * 0.5 {
                    visible[fi] = true;
                    any_vis = true;
                }
            }
            if !any_vis {
                break;
            }

            // Collect directed horizon edges whose reverse is not on another visible face.
            horizon.clear();
            for (fi, f) in tris.iter().enumerate() {
                if !visible[fi] {
                    continue;
                }
                let e = [(f.v[0], f.v[1]), (f.v[1], f.v[2]), (f.v[2], f.v[0])];
                for &(a, b) in &e {
                    let shared = tris.iter().enumerate().any(|(oi, of)| {
                        visible[oi]
                            && oi != fi
                            && ((of.v[0] == b && of.v[1] == a)
                                || (of.v[1] == b && of.v[2] == a)
                                || (of.v[2] == b && of.v[0] == a))
                    });
                    if !shared {
                        horizon.push((a, b));
                    }
                }
            }

            reassigned.clear();
            for (fi, f) in tris.iter_mut().enumerate() {
                if visible[fi] {
                    f.alive = false;
                    for &pi in &f.outside {
                        if !used[pi] {
                            reassigned.push(pi);
                        }
                    }
                    f.outside.clear();
                }
            }

            let new_start = tris.len();
            for &(a, b) in &horizon {
                push_oriented_face(&mut tris, &pts, a, b, pick_p, center);
            }
            // Reassign orphaned outside points to the newly created cone faces.
            for &pi in &reassigned {
                let p = pts[pi];
                let mut best = None;
                let mut best_d = eps;
                for (fi, f) in tris[new_start..].iter().enumerate() {
                    let d = f.normal.dot(p) - f.offset;
                    if d > best_d {
                        best_d = d;
                        best = Some(new_start + fi);
                    }
                }
                if let Some(fi) = best {
                    tris[fi].outside.push(pi);
                }
            }
        }

        compact_hull(&pts, &tris, center)
    }

    /// Creates a convex hull matching an axis-aligned box with half-extents `half`.
    pub fn from_box(half: Vec3) -> Self {
        let h = Vec3::new(half.x.abs().max(1e-4), half.y.abs().max(1e-4), half.z.abs().max(1e-4));
        let pts = [
            Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, -h.z),
            Vec3::new(h.x, h.y, -h.z), Vec3::new(-h.x, h.y, -h.z),
            Vec3::new(-h.x, -h.y, h.z), Vec3::new(h.x, -h.y, h.z),
            Vec3::new(h.x, h.y, h.z), Vec3::new(-h.x, h.y, h.z),
        ];
        Self::from_points(&pts).expect("unit box hull is always valid")
    }

    /// Clips this hull against the half-space `normal.dot(p) <= offset`.
    pub fn clip_half_space(&self, normal: Vec3, offset: f32) -> Option<Self> {
        let n = normal.normalize();
        if n.length_squared() < 0.5 || !offset.is_finite() {
            return None;
        }
        let mut pts: Vec<Vec3> = Vec::with_capacity(self.vertices.len() + 8);
        let mut inside_any = false;
        let mut outside_any = false;
        for &v in &self.vertices {
            let d = n.dot(v) - offset;
            if d <= 1e-5 {
                pts.push(v);
                if d < -1e-5 {
                    inside_any = true;
                }
            } else {
                outside_any = true;
            }
        }
        if !inside_any {
            return None;
        }
        if !outside_any {
            return Some(self.clone());
        }
        // Intersect every face edge crossing the plane.
        for f in &self.faces {
            let e = [(f[0], f[1]), (f[1], f[2]), (f[2], f[0])];
            for &(ia, ib) in &e {
                let (a, b) = (self.vertices[ia as usize], self.vertices[ib as usize]);
                let da = n.dot(a) - offset;
                let db = n.dot(b) - offset;
                if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
                    let t = da / (da - db);
                    let p = a + (b - a) * t;
                    if p.is_finite() {
                        pts.push(p);
                    }
                }
            }
        }
        Self::from_points(&pts).ok()
    }

    /// Extreme vertex in local space along `dir`.
    #[inline]
    pub fn support(&self, dir: Vec3) -> (Vec3, usize) {
        let mut best_i = 0usize;
        let mut best_d = self.vertices[0].dot(dir);
        for i in 1..self.vertices.len() {
            let d = self.vertices[i].dot(dir);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        (self.vertices[best_i], best_i)
    }

    /// Exact closed-mesh mass properties computed from this hull's faces.
    pub fn mass_props(&self, density: f32) -> MassProps {
        MassProps::from_closed_mesh(&self.vertices, &self.faces, density)
    }

    /// True if local point `p` lies inside or on the surface of the hull.
    pub fn contains_local(&self, p: Vec3, margin: f32) -> bool {
        for i in 0..self.normals.len() {
            if self.normals[i].dot(p) - self.offsets[i] > margin {
                return false;
            }
        }
        true
    }

    pub fn hash_into(&self, state: &mut u64) {
        hash_u32(state, self.vertices.len() as u32);
        for &v in &self.vertices {
            hash_vec3(state, v);
        }
        hash_u32(state, self.faces.len() as u32);
        for &f in &self.faces {
            hash_u32(state, f[0]);
            hash_u32(state, f[1]);
            hash_u32(state, f[2]);
        }
    }
}

struct QFace {
    v: [usize; 3],
    normal: Vec3,
    offset: f32,
    outside: Vec<usize>,
    alive: bool,
}

fn push_oriented_face(tris: &mut Vec<QFace>, pts: &[Vec3], a: usize, b: usize, c: usize, inside: Vec3) {
    let pa = pts[a];
    let n_raw = (pts[b] - pa).cross(pts[c] - pa);
    let len = n_raw.length();
    if len < 1e-10 {
        return;
    }
    let mut normal = n_raw / len;
    let mut v = [a, b, c];
    let mut offset = normal.dot(pa);
    if normal.dot(inside) > offset {
        normal = -normal;
        offset = -offset;
        v = [a, c, b];
    }
    tris.push(QFace { v, normal, offset, outside: Vec::new(), alive: true });
}

fn initial_simplex(pts: &[Vec3], eps: f32) -> Result<(usize, usize, usize, usize), PhysicsError> {
    let mut extremes = [0usize; 6];
    for (i, &p) in pts.iter().enumerate() {
        if p.x < pts[extremes[0]].x { extremes[0] = i; }
        if p.x > pts[extremes[1]].x { extremes[1] = i; }
        if p.y < pts[extremes[2]].y { extremes[2] = i; }
        if p.y > pts[extremes[3]].y { extremes[3] = i; }
        if p.z < pts[extremes[4]].z { extremes[4] = i; }
        if p.z > pts[extremes[5]].z { extremes[5] = i; }
    }
    let (mut i0, mut i1, mut max_d2) = (0usize, 1usize, -1.0f32);
    for &a in &extremes {
        for &b in &extremes {
            let d2 = (pts[a] - pts[b]).length_squared();
            if d2 > max_d2 {
                max_d2 = d2;
                i0 = a;
                i1 = b;
            }
        }
    }
    if max_d2 < eps * eps {
        return Err(PhysicsError::new("convex hull points are collinear"));
    }
    let line = (pts[i1] - pts[i0]).normalize();
    let (mut i2, mut max_l2) = (0usize, -1.0f32);
    for (i, &p) in pts.iter().enumerate() {
        let d = p - pts[i0];
        let perp = d - line * d.dot(line);
        let l2 = perp.length_squared();
        if l2 > max_l2 {
            max_l2 = l2;
            i2 = i;
        }
    }
    if max_l2 < eps * eps {
        return Err(PhysicsError::new("convex hull points are collinear"));
    }
    let tri_n = (pts[i1] - pts[i0]).cross(pts[i2] - pts[i0]).normalize();
    let tri_off = tri_n.dot(pts[i0]);
    let (mut i3, mut max_h) = (0usize, -1.0f32);
    for (i, &p) in pts.iter().enumerate() {
        let h = (tri_n.dot(p) - tri_off).abs();
        if h > max_h {
            max_h = h;
            i3 = i;
        }
    }
    if max_h < eps {
        return Err(PhysicsError::new("convex hull points are coplanar"));
    }
    Ok((i0, i1, i2, i3))
}

fn compact_hull(pts: &[Vec3], tris: &[QFace], interior: Vec3) -> Result<ConvexHull, PhysicsError> {
    let mut remap = vec![u32::MAX; pts.len()];
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut faces: Vec<[u32; 3]> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();
    let mut offsets: Vec<f32> = Vec::new();
    for f in tris {
        if !f.alive {
            continue;
        }
        let mut tri = [0u32; 3];
        for k in 0..3 {
            let old = f.v[k];
            if remap[old] == u32::MAX {
                remap[old] = vertices.len() as u32;
                vertices.push(clean_vec3(pts[old]));
            }
            tri[k] = remap[old];
        }
        if tri[0] == tri[1] || tri[1] == tri[2] || tri[2] == tri[0] {
            continue;
        }
        let pa = vertices[tri[0] as usize];
        let n_raw = (vertices[tri[1] as usize] - pa).cross(vertices[tri[2] as usize] - pa);
        let len = n_raw.length();
        if len < 1e-10 {
            continue;
        }
        let mut n = n_raw / len;
        let mut off = n.dot(pa);
        if n.dot(interior) > off {
            // Reckoned anew, not negated, so that the same faces give the same hull to the last bit.
            tri.swap(1, 2);
            n = (vertices[tri[1] as usize] - pa).cross(vertices[tri[2] as usize] - pa) / len;
            off = n.dot(pa);
        }
        faces.push(tri);
        normals.push(n);
        offsets.push(off);
    }
    if faces.len() < 4 || vertices.len() < 4 {
        return Err(PhysicsError::new("convex hull collapsed during build"));
    }
    Ok(finish(vertices, faces, normals, offsets))
}

/// The hull of faces that were made before, exactly as it was then.
pub(crate) fn hull_of(vertices: Vec<Vec3>, faces: Vec<[u32; 3]>) -> Result<ConvexHull, PhysicsError> {
    if vertices.len() < 4 || faces.len() < 4 || faces.iter().flatten().any(|i| *i as usize >= vertices.len()) {
        return Err(PhysicsError::new("invalid convex hull"));
    }
    let (mut normals, mut offsets) = (Vec::with_capacity(faces.len()), Vec::with_capacity(faces.len()));
    for t in &faces {
        let [a, b, c] = t.map(|i| vertices[i as usize]);
        let raw = (b - a).cross(c - a);
        let len = raw.length();
        if !(len > 0.0) {
            return Err(PhysicsError::new("convex hull has an empty face"));
        }
        let n = raw / len;
        normals.push(n);
        offsets.push(n.dot(a));
    }
    Ok(finish(vertices, faces, normals, offsets))
}

fn finish(vertices: Vec<Vec3>, faces: Vec<[u32; 3]>, normals: Vec<Vec3>, offsets: Vec<f32>) -> ConvexHull {
    let mut center = Vec3::ZERO;
    for &v in &vertices {
        center += v;
    }
    center /= vertices.len() as f32;
    let local_bounds = Aabb::of(&vertices);
    let mut polygons = build_polygons(&vertices, &faces, &normals, &offsets);
    // Slivers have poor normals. A plane that cuts through its own hull would report a gap where there is none.
    for p in &mut polygons {
        for v in &vertices {
            p.offset = fmax(p.offset, v.dot(p.normal));
        }
    }
    let mut edges: Vec<(u32, u32)> = Vec::with_capacity(vertices.len() + polygons.len());
    let mut edge_sides: Vec<(u32, u32)> = Vec::with_capacity(edges.capacity());
    for (side, p) in polygons.iter().enumerate() {
        let side = side as u32;
        for k in 0..p.verts.len() {
            let (a, b) = (p.verts[k], p.verts[(k + 1) % p.verts.len()]);
            let e = (a.min(b), a.max(b));
            match edges.iter().position(|old| *old == e) {
                Some(old) => edge_sides[old].1 = side,
                None => {
                    edges.push(e);
                    edge_sides.push((side, side));
                }
            }
        }
    }
    ConvexHull { vertices, faces, normals, offsets, polygons, edges, edge_sides, center, local_bounds }
}

/// Groups coplanar triangles into ordered convex polygon loops for clean face clipping.
fn build_polygons(
    vertices: &[Vec3],
    faces: &[[u32; 3]],
    normals: &[Vec3],
    offsets: &[f32],
) -> Vec<HullPolygon> {
    let mut groups: Vec<(Vec3, f32, Vec<[u32; 3]>)> = Vec::new();
    // The largest first, as their normals are the best.
    let area = |i: usize| {
        let [a, b, c] = faces[i].map(|k| vertices[k as usize]);
        (b - a).cross(c - a).length_squared()
    };
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by(|a, b| area(*b).total_cmp(&area(*a)).then(a.cmp(b)));
    for i in order {
        let n = normals[i];
        let off = offsets[i];
        let mut placed = false;
        for g in &mut groups {
            if g.0.dot(n) > 0.9998 && (g.1 - off).abs() < 1e-4 {
                g.2.push(faces[i]);
                placed = true;
                break;
            }
        }
        if !placed {
            groups.push((n, off, vec![faces[i]]));
        }
    }
    let mut polygons = Vec::with_capacity(groups.len());
    for (normal, offset, tris) in groups {
        // Boundary edges occur once in directed order (a, b) with no reverse (b, a).
        let mut edges: Vec<(u32, u32)> = Vec::new();
        for t in &tris {
            for &(a, b) in &[(t[0], t[1]), (t[1], t[2]), (t[2], t[0])] {
                let is_internal = tris.iter().any(|o| {
                    (o[0] == b && o[1] == a) || (o[1] == b && o[2] == a) || (o[2] == b && o[0] == a)
                });
                if !is_internal {
                    edges.push((a, b));
                }
            }
        }
        if edges.len() < 3 { continue; }
        let mut loop_v = Vec::with_capacity(edges.len());
        let start = edges[0].0;
        let mut cur = edges[0].1;
        loop_v.push(start);
        for _ in 0..edges.len() {
            if cur == start { break; }
            loop_v.push(cur);
            if let Some(next) = edges.iter().find(|e| e.0 == cur) { cur = next.1; } else { break; }
        }
        // Fallback: sort unique vertices around face centroid if edge walk broke.
        if loop_v.len() < 3 {
            loop_v.clear();
            for t in &tris {
                for &idx in t {
                    if !loop_v.contains(&idx) { loop_v.push(idx); }
                }
            }
            let (u, v) = normal.basis();
            let mut c = Vec3::ZERO;
            for &idx in &loop_v { c += vertices[idx as usize]; }
            c /= loop_v.len() as f32;
            loop_v.sort_by(|&a, &b| {
                let (da, db) = (vertices[a as usize] - c, vertices[b as usize] - c);
                aero_math::atan2(da.dot(v), da.dot(u))
                    .total_cmp(&aero_math::atan2(db.dot(v), db.dot(u)))
            });
        }
        polygons.push(HullPolygon { normal, offset, verts: loop_v });
    }
    polygons
}

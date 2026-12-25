//! Static triangle mesh with a flat BVH and internal-edge metadata to prevent ghost bumps.

use crate::types::{fmax, fmin, hash_u32, hash_vec3, PhysicsError};
use aero_math::{Aabb, Ray, Vec3};

const MAX_TRIS: usize = 2_000_000;
const LEAF_SIZE: usize = 4;

/// Per-triangle outward normal and flags marking interior edges shared with smooth neighbors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TriMeta {
    pub normal: Vec3,
    /// Bit `k` set means edge `(k, (k+1)%3)` is an internal edge with another coplanar/convex face.
    pub smooth_edge_mask: u8,
    /// Neighbor face normals for the three edges (valid when bit `k` is set).
    pub edge_normals: [Vec3; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct BvhNode {
    pub bounds: Aabb,
    /// Positive leaf: `count > 0`, `first` indexes `tri_order`. Internal: `count == 0`, `left=first`.
    pub first: u32,
    pub count: u32,
}

/// Triangle mesh acceleration structure supporting fast overlap and ray queries.
#[derive(Clone, Debug)]
pub struct TriMesh {
    pub vertices: Vec<Vec3>,
    pub indices: Vec<[u32; 3]>,
    pub meta: Vec<TriMeta>,
    pub tri_order: Vec<u32>,
    pub nodes: Vec<BvhNode>,
    pub local_bounds: Aabb,
}

impl TriMesh {
    /// Builds a BVH and computes internal-edge normals so moving shapes slide smoothly across seams.
    pub fn new(vertices: Vec<Vec3>, indices: Vec<[u32; 3]>) -> Result<Self, PhysicsError> {
        if indices.is_empty() {
            return Err(PhysicsError::new("triangle mesh has no triangles"));
        }
        if indices.len() > MAX_TRIS {
            return Err(PhysicsError::new("triangle mesh exceeds limit"));
        }
        for (i, &v) in vertices.iter().enumerate() {
            if !v.is_finite() {
                return Err(PhysicsError::new(format!("triangle mesh vertex {i} is non-finite")));
            }
        }
        let mut valid_indices = Vec::with_capacity(indices.len());
        let mut tri_bounds = Vec::with_capacity(indices.len());
        let mut meta = Vec::with_capacity(indices.len());
        let mut local_bounds = Aabb::EMPTY;
        for (ti, &tri) in indices.iter().enumerate() {
            let max_i = vertices.len() as u32;
            if tri[0] >= max_i || tri[1] >= max_i || tri[2] >= max_i {
                return Err(PhysicsError::new(format!("triangle {ti} index out of range")));
            }
            let (a, b, c) = (vertices[tri[0] as usize], vertices[tri[1] as usize], vertices[tri[2] as usize]);
            let cross = (b - a).cross(c - a);
            let len = cross.length();
            if len < 1e-10 {
                continue;
            }
            let normal = cross / len;
            let bb = Aabb { min: a.min(b).min(c), max: a.max(b).max(c) };
            local_bounds = local_bounds.join(bb);
            valid_indices.push(tri);
            tri_bounds.push(bb);
            meta.push(TriMeta { normal, smooth_edge_mask: 0, edge_normals: [normal; 3] });
        }
        if valid_indices.is_empty() {
            return Err(PhysicsError::new("triangle mesh has only degenerate triangles"));
        }
        compute_internal_edges(&valid_indices, &mut meta);

        let mut tri_order: Vec<u32> = (0..valid_indices.len() as u32).collect();
        let mut centroids: Vec<Vec3> = tri_bounds.iter().map(|b| b.center()).collect();
        let mut nodes: Vec<BvhNode> = Vec::with_capacity(valid_indices.len());
        build_bvh(&mut nodes, &mut tri_order, &tri_bounds, &mut centroids, 0, valid_indices.len());
        Ok(Self { vertices, indices: valid_indices, meta, tri_order, nodes, local_bounds })
    }

    /// Calls `visit(tri_index)` for every triangle whose AABB overlaps `query`.
    pub fn query_aabb(&self, query: &Aabb, visit: &mut dyn FnMut(u32)) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let ni = stack[sp] as usize;
            let node = &self.nodes[ni];
            if !node.bounds.overlaps(query) {
                continue;
            }
            if node.count > 0 {
                let end = (node.first + node.count) as usize;
                for i in node.first as usize..end {
                    visit(self.tri_order[i]);
                }
            } else if sp + 2 <= stack.len() {
                stack[sp] = node.first;
                stack[sp + 1] = node.first + 1;
                sp += 2;
            }
        }
    }

    /// Projects a contact normal away from internal edges so sliding bodies do not catch seams.
    pub fn fix_contact_normal(&self, tri_idx: u32, contact_local: Vec3, raw_normal: Vec3) -> Vec3 {
        let tri = self.indices[tri_idx as usize];
        let m = self.meta[tri_idx as usize];
        if m.smooth_edge_mask == 0 {
            return raw_normal;
        }
        let verts = [
            self.vertices[tri[0] as usize],
            self.vertices[tri[1] as usize],
            self.vertices[tri[2] as usize],
        ];
        // Only skip when the contact normal already matches the face normal to machine precision.
        if raw_normal.dot(m.normal) > 0.999_999 {
            return raw_normal;
        }
        for k in 0..3 {
            if (m.smooth_edge_mask & (1 << k)) == 0 {
                continue;
            }
            let a = verts[k];
            let b = verts[(k + 1) % 3];
            let edge = b - a;
            let e_len2 = edge.length_squared();
            if e_len2 < 1e-12 {
                continue;
            }
            let t = ((contact_local - a).dot(edge) / e_len2).clamp(0.0, 1.0);
            let closest = a + edge * t;
            if (contact_local - closest).length_squared() > 0.08 * 0.08 {
                continue;
            }
            let n_adj = m.edge_normals[k];
            // On smooth/flat internal edges, clamp normal cleanly to face normal so sliding never snags.
            if raw_normal.dot(m.normal) > 0.5 && m.normal.dot(n_adj) > 0.9 {
                return m.normal;
            }
            let mid = (m.normal + n_adj).normalize_or(m.normal);
            if raw_normal.dot(m.normal) < mid.dot(m.normal) || raw_normal.dot(n_adj) < 0.0 {
                return mid;
            }
        }
        raw_normal
    }

    /// Returns triangle vertices in local space.
    #[inline]
    pub fn triangle(&self, tri_idx: u32) -> (Vec3, Vec3, Vec3) {
        let t = self.indices[tri_idx as usize];
        (self.vertices[t[0] as usize], self.vertices[t[1] as usize], self.vertices[t[2] as usize])
    }

    /// Closest local-space ray hit within `max_t` (returns `(t, normal, tri_idx)`).
    pub fn raycast(&self, ray: &Ray, max_t: f32) -> Option<(f32, Vec3, u32)> {
        if self.nodes.is_empty() {
            return None;
        }
        let mut best_t = max_t;
        let mut best_n = Vec3::Y;
        let mut best_tri = u32::MAX;
        let mut stack = [0u32; 64];
        let mut sp = 1usize;
        stack[0] = 0;
        while sp > 0 {
            sp -= 1;
            let node = &self.nodes[stack[sp] as usize];
            if node.bounds.hit(ray, best_t).is_none() {
                continue;
            }
            if node.count > 0 {
                let end = (node.first + node.count) as usize;
                for i in node.first as usize..end {
                    let ti = self.tri_order[i];
                    let (a, b, c) = self.triangle(ti);
                    if let Some(t) = ray_triangle(ray, a, b, c, best_t) {
                        best_t = t;
                        let n = self.meta[ti as usize].normal;
                        best_n = if n.dot(ray.direction) > 0.0 { -n } else { n };
                        best_tri = ti;
                    }
                }
            } else if sp + 2 <= stack.len() {
                let left = node.first as usize;
                let right = left + 1;
                let dl = self.nodes[left].bounds.hit(ray, best_t);
                let dr = self.nodes[right].bounds.hit(ray, best_t);
                match (dl, dr) {
                    (Some(tl), Some(tr)) if tl <= tr => {
                        stack[sp] = right as u32;
                        stack[sp + 1] = left as u32;
                        sp += 2;
                    }
                    (Some(_), Some(_)) => {
                        stack[sp] = left as u32;
                        stack[sp + 1] = right as u32;
                        sp += 2;
                    }
                    (Some(_), None) => { stack[sp] = left as u32; sp += 1; }
                    (None, Some(_)) => { stack[sp] = right as u32; sp += 1; }
                    (None, None) => {}
                }
            }
        }
        if best_tri != u32::MAX { Some((best_t, best_n, best_tri)) } else { None }
    }

    pub fn hash_into(&self, state: &mut u64) {
        hash_u32(state, self.vertices.len() as u32);
        for &v in &self.vertices {
            hash_vec3(state, v);
        }
        hash_u32(state, self.indices.len() as u32);
        for &t in &self.indices {
            hash_u32(state, t[0]);
            hash_u32(state, t[1]);
            hash_u32(state, t[2]);
        }
    }
}

/// Canonical Moller-Trumbore ray-triangle intersection, double-sided.
pub(crate) fn ray_triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3, max_t: f32) -> Option<f32> {
    let e1 = b - a;
    let e2 = c - a;
    let h = ray.direction.cross(e2);
    let det = e1.dot(h);
    if det.abs() < 1e-10 {
        return None;
    }
    let inv = 1.0 / det;
    let s = ray.origin - a;
    let u = s.dot(h) * inv;
    if u < 0.0 || u > 1.0 {
        return None;
    }
    let q = s.cross(e1);
    let v = ray.direction.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = e2.dot(q) * inv;
    if t >= 0.0 && t <= max_t { Some(t) } else { None }
}

fn compute_internal_edges(indices: &[[u32; 3]], meta: &mut [TriMeta]) {
    // Store directed edge keys sorted canonically so we find shared opposite edges without HashMap.
    let mut edges: Vec<(u32, u32, u32, u8)> = Vec::with_capacity(indices.len() * 3);
    for (ti, tri) in indices.iter().enumerate() {
        for k in 0..3u8 {
            let a = tri[k as usize];
            let b = tri[((k + 1) % 3) as usize];
            let (lo, hi) = if a < b { (a, b) } else { (b, a) };
            edges.push((lo, hi, ti as u32, k));
        }
    }
    edges.sort_unstable_by_key(|e| (e.0, e.1, e.2));
    let mut i = 0usize;
    while i + 1 < edges.len() {
        let mut j = i + 1;
        while j < edges.len() && edges[j].0 == edges[i].0 && edges[j].1 == edges[i].1 {
            j += 1;
        }
        if j - i == 2 {
            let (_, _, t0, k0) = edges[i];
            let (_, _, t1, k1) = edges[i + 1];
            let n0 = meta[t0 as usize].normal;
            let n1 = meta[t1 as usize].normal;
            // Mark coplanar or gently angled shared edges as smooth so boxes glide over seams.
            if n0.dot(n1) > 0.1 {
                meta[t0 as usize].smooth_edge_mask |= 1 << k0;
                meta[t0 as usize].edge_normals[k0 as usize] = n1;
                meta[t1 as usize].smooth_edge_mask |= 1 << k1;
                meta[t1 as usize].edge_normals[k1 as usize] = n0;
            }
        }
        i = j;
    }
}

fn build_bvh(
    nodes: &mut Vec<BvhNode>,
    order: &mut [u32],
    bounds: &[Aabb],
    centroids: &mut [Vec3],
    start: usize,
    end: usize,
) -> usize {
    let node_idx = nodes.len();
    let mut bb = Aabb::EMPTY;
    let mut cb = Aabb::EMPTY;
    for i in start..end {
        let ti = order[i] as usize;
        bb = bb.join(bounds[ti]);
        cb = cb.join(Aabb { min: centroids[ti], max: centroids[ti] });
    }
    nodes.push(BvhNode { bounds: bb, first: 0, count: 0 });
    let count = end - start;
    if count <= LEAF_SIZE {
        nodes[node_idx].first = start as u32;
        nodes[node_idx].count = count as u32;
        return node_idx;
    }
    let ext = cb.max - cb.min;
    let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
    let mid_val = fmax(fmin(cb.center()[axis], cb.max[axis]), cb.min[axis]);
    let mut mid = start;
    for i in start..end {
        if centroids[order[i] as usize][axis] < mid_val {
            order.swap(i, mid);
            mid += 1;
        }
    }
    if mid == start || mid == end {
        mid = start + count / 2;
        order[start..end].sort_unstable_by(|&a, &b| {
            centroids[a as usize][axis].total_cmp(&centroids[b as usize][axis])
        });
    }
    let left_idx = nodes.len();
    // Reserve sibling pair contiguously so `right = left + 1`.
    nodes.push(BvhNode { bounds: Aabb::EMPTY, first: 0, count: 0 });
    nodes.push(BvhNode { bounds: Aabb::EMPTY, first: 0, count: 0 });
    fill_bvh(nodes, left_idx, order, bounds, centroids, start, mid);
    fill_bvh(nodes, left_idx + 1, order, bounds, centroids, mid, end);
    nodes[node_idx].first = left_idx as u32;
    nodes[node_idx].count = 0;
    node_idx
}

fn fill_bvh(
    nodes: &mut Vec<BvhNode>,
    node_idx: usize,
    order: &mut [u32],
    bounds: &[Aabb],
    centroids: &mut [Vec3],
    start: usize,
    end: usize,
) {
    let mut bb = Aabb::EMPTY;
    let mut cb = Aabb::EMPTY;
    for i in start..end {
        let ti = order[i] as usize;
        bb = bb.join(bounds[ti]);
        cb = cb.join(Aabb { min: centroids[ti], max: centroids[ti] });
    }
    nodes[node_idx].bounds = bb;
    let count = end - start;
    if count <= LEAF_SIZE {
        nodes[node_idx].first = start as u32;
        nodes[node_idx].count = count as u32;
        return;
    }
    let ext = cb.max - cb.min;
    let axis = if ext.x >= ext.y && ext.x >= ext.z { 0 } else if ext.y >= ext.z { 1 } else { 2 };
    let mid_val = cb.center()[axis];
    let mut mid = start;
    for i in start..end {
        if centroids[order[i] as usize][axis] < mid_val {
            order.swap(i, mid);
            mid += 1;
        }
    }
    if mid == start || mid == end {
        mid = start + count / 2;
        order[start..end].sort_unstable_by(|&a, &b| {
            centroids[a as usize][axis].total_cmp(&centroids[b as usize][axis])
        });
    }
    let left_idx = nodes.len();
    nodes.push(BvhNode { bounds: Aabb::EMPTY, first: 0, count: 0 });
    nodes.push(BvhNode { bounds: Aabb::EMPTY, first: 0, count: 0 });
    fill_bvh(nodes, left_idx, order, bounds, centroids, start, mid);
    fill_bvh(nodes, left_idx + 1, order, bounds, centroids, mid, end);
    nodes[node_idx].first = left_idx as u32;
    nodes[node_idx].count = 0;
}

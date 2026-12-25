//! Compact DFS-ordered 8-bin SAH BVH built on demand for large parallel raycast batches.

use crate::body::BodyStore;
use crate::queries::CastHit;
use crate::queries_geom::{ray_box_inv, ray_sphere, raycast_shape};
use crate::shape::Shape;
use crate::tree::safe_inv_dir;
use crate::types::BodyId;
use crate::world::ShapeSlot;
use aero_math::{Aabb, Mat3, Ray, Vec3};

const LEAF_FLAG: u32 = 0x8000_0000;
const SAH_BINS: usize = 8;

/// Cache-friendly 32-byte DFS BVH node: left child is implicitly `idx + 1`.
#[derive(Clone, Copy)]
#[repr(C)]
struct Node {
    min_x: f32,
    min_y: f32,
    min_z: f32,
    /// If `LEAF_FLAG` set: low bits = leaf index; else = right child node index.
    data: u32,
    max_x: f32,
    max_y: f32,
    max_z: f32,
    /// If leaf: primitive count (always 1 here); else = split axis.
    aux: u32,
}

impl Node {
    #[inline(always)]
    fn hit(&self, ix: f32, iy: f32, iz: f32, oox: f32, ooy: f32, ooz: f32, max_t: f32) -> f32 {
        let tx1 = self.min_x * ix + oox;
        let tx2 = self.max_x * ix + oox;
        let ty1 = self.min_y * iy + ooy;
        let ty2 = self.max_y * iy + ooy;
        let tz1 = self.min_z * iz + ooz;
        let tz2 = self.max_z * iz + ooz;
        let tmin = tx1.min(tx2).max(ty1.min(ty2)).max(tz1.min(tz2)).max(0.0);
        let tmax = tx1.max(tx2).min(ty1.max(ty2)).min(tz1.max(tz2)).min(max_t);
        if tmax >= tmin { tmin } else { f32::INFINITY }
    }
}

#[derive(Clone, Copy)]
enum LeafGeom {
    /// Precomputed inverse rotation matrix avoids quaternion sandwiches per ray.
    Box { pos: Vec3, half: Vec3, inv_r: Mat3 },
    Sphere { pos: Vec3, radius: f32 },
    Other,
}

#[derive(Clone, Copy)]
struct LeafRef {
    body: u32,
    geom: LeafGeom,
}

#[derive(Clone, Copy)]
struct BuildItem {
    bounds: Aabb,
    center: Vec3,
    body: u32,
}

pub(crate) struct RayBvh {
    nodes: Vec<Node>,
    leaves: Vec<LeafRef>,
}

impl RayBvh {
    pub(crate) fn build(bodies: &BodyStore, shapes: &[ShapeSlot]) -> Self {
        let n = bodies.len();
        let mut items = Vec::with_capacity(n);
        for i in 0..n {
            if !bodies.alive[i] || bodies.is_sensor(i) {
                continue;
            }
            let si = bodies.shape[i];
            let Some(shape) = shapes.get(si.index as usize)
                .filter(|s| s.gen == si.gen)
                .and_then(|s| s.shape.as_ref())
            else {
                continue;
            };
            let bb = shape.world_bounds(bodies.pos(i), bodies.rot(i));
            if !bb.min.is_finite() || !bb.max.is_finite() {
                continue;
            }
            items.push(BuildItem { bounds: bb, center: bb.center(), body: i as u32 });
        }
        let mut bvh = Self {
            nodes: Vec::with_capacity(items.len() * 2),
            leaves: Vec::with_capacity(items.len()),
        };
        if !items.is_empty() {
            let count = items.len();
            bvh.build_rec(&mut items[..count], bodies, shapes);
        }
        bvh
    }

    fn build_rec(&mut self, items: &mut [BuildItem], bodies: &BodyStore, shapes: &[ShapeSlot]) -> u32 {
        let node_idx = self.nodes.len() as u32;
        let mut bb = items[0].bounds;
        let mut cbb = Aabb { min: items[0].center, max: items[0].center };
        for it in &items[1..] {
            bb = bb.join(it.bounds);
            cbb = cbb.join(Aabb { min: it.center, max: it.center });
        }
        if items.len() == 1 {
            let bi = items[0].body;
            let i = bi as usize;
            let si = bodies.shape[i];
            let geom = match shapes[si.index as usize].shape.as_ref() {
                Some(Shape::Box { half }) => LeafGeom::Box {
                    pos: bodies.pos(i),
                    half: *half,
                    inv_r: Mat3::from_quat(bodies.rot(i).conjugate()),
                },
                Some(Shape::Sphere { radius }) => LeafGeom::Sphere {
                    pos: bodies.pos(i),
                    radius: *radius,
                },
                _ => LeafGeom::Other,
            };
            let li = self.leaves.len() as u32;
            self.leaves.push(LeafRef { body: bi, geom });
            self.nodes.push(Node {
                min_x: bb.min.x, min_y: bb.min.y, min_z: bb.min.z,
                data: LEAF_FLAG | li,
                max_x: bb.max.x, max_y: bb.max.y, max_z: bb.max.z,
                aux: 1,
            });
            return node_idx;
        }

        // Choose best split across 3 axes using 8-bin SAH (O(N) per level, no sorting).
        let ext = cbb.max - cbb.min;
        let mut best_axis = if ext.x >= ext.y && ext.x >= ext.z { 0 }
            else if ext.y >= ext.z { 1 } else { 2 };
        let mut best_cost = f32::INFINITY;
        let mut best_split = items[0].center[best_axis];
        for axis in 0..3 {
            let span = ext[axis];
            if span < 1e-5 { continue; }
            let inv_span = SAH_BINS as f32 / span;
            let base = cbb.min[axis];
            let mut bin_bb = [Aabb::EMPTY; SAH_BINS];
            let mut bin_cnt = [0usize; SAH_BINS];
            for it in items.iter() {
                let mut b = ((it.center[axis] - base) * inv_span) as isize;
                if b < 0 { b = 0; }
                if b >= SAH_BINS as isize { b = SAH_BINS as isize - 1; }
                let bu = b as usize;
                bin_bb[bu] = if bin_cnt[bu] == 0 { it.bounds } else { bin_bb[bu].join(it.bounds) };
                bin_cnt[bu] += 1;
            }
            let mut left_area = [0.0f32; SAH_BINS - 1];
            let mut left_cnt = [0usize; SAH_BINS - 1];
            let mut cur_bb = Aabb::EMPTY;
            let mut cur_c = 0usize;
            for k in 0..(SAH_BINS - 1) {
                if bin_cnt[k] > 0 {
                    cur_bb = if cur_c == 0 { bin_bb[k] } else { cur_bb.join(bin_bb[k]) };
                    cur_c += bin_cnt[k];
                }
                left_area[k] = if cur_c > 0 { cur_bb.area() } else { 0.0 };
                left_cnt[k] = cur_c;
            }
            let mut right_bb = Aabb::EMPTY;
            let mut right_c = 0usize;
            for k in (1..SAH_BINS).rev() {
                if bin_cnt[k] > 0 {
                    right_bb = if right_c == 0 { bin_bb[k] } else { right_bb.join(bin_bb[k]) };
                    right_c += bin_cnt[k];
                }
                let lc = left_cnt[k - 1];
                if lc > 0 && right_c > 0 {
                    let cost = left_area[k - 1] * lc as f32 + right_bb.area() * right_c as f32;
                    if cost < best_cost {
                        best_cost = cost;
                        best_axis = axis;
                        best_split = base + (k as f32) * (span / SAH_BINS as f32);
                    }
                }
            }
        }
        // In-place partition around `best_split`, falling back to median when degenerate.
        let mut mid = 0usize;
        for i in 0..items.len() {
            if items[i].center[best_axis] < best_split {
                items.swap(i, mid);
                mid += 1;
            }
        }
        if mid == 0 || mid == items.len() {
            mid = items.len() / 2;
        }
        self.nodes.push(Node {
            min_x: bb.min.x, min_y: bb.min.y, min_z: bb.min.z,
            data: 0,
            max_x: bb.max.x, max_y: bb.max.y, max_z: bb.max.z,
            aux: best_axis as u32,
        });
        let (left_items, right_items) = items.split_at_mut(mid);
        let _left = self.build_rec(left_items, bodies, shapes);
        let right = self.build_rec(right_items, bodies, shapes);
        self.nodes[node_idx as usize].data = right;
        node_idx
    }

    #[inline]
    pub(crate) fn raycast(
        &self, bodies: &BodyStore, shapes: &[ShapeSlot], ray: &Ray, max_t: f32,
    ) -> Option<CastHit> {
        if self.nodes.is_empty()
            || !ray.origin.is_finite()
            || !ray.direction.is_finite()
            || !max_t.is_finite()
            || max_t < 0.0
            || ray.direction.length_squared() < 1e-20
        {
            return None;
        }
        let ix = safe_inv_dir(ray.direction.x);
        let iy = safe_inv_dir(ray.direction.y);
        let iz = safe_inv_dir(ray.direction.z);
        let oox = -ray.origin.x * ix;
        let ooy = -ray.origin.y * iy;
        let ooz = -ray.origin.z * iz;
        let mut best_t = max_t;
        let mut best_bi = u32::MAX;
        let mut best_n = Vec3::Y;
        let mut best_is_box: Option<Mat3> = None;

        let nodes = &self.nodes;
        let leaves = &self.leaves;
        let mut idx = 0u32;
        let mut enter_t = nodes[0].hit(ix, iy, iz, oox, ooy, ooz, best_t);
        if enter_t > best_t { return None; }
        let mut stack = [(0u32, 0.0f32); 64];
        let mut sp = 0usize;
        loop {
            if enter_t <= best_t {
                let n = &nodes[idx as usize];
                if (n.data & LEAF_FLAG) != 0 {
                    let lr = &leaves[(n.data & !LEAF_FLAG) as usize];
                    let hit = match lr.geom {
                        LeafGeom::Box { pos, half, inv_r } => {
                            let lo = inv_r * (ray.origin - pos);
                            let ld = inv_r * ray.direction;
                            let id = Vec3::new(
                                safe_inv_dir(ld.x), safe_inv_dir(ld.y), safe_inv_dir(ld.z),
                            );
                            ray_box_inv(lo, id, half, best_t).map(|(t, ln)| (t, ln, Some(inv_r)))
                        }
                        LeafGeom::Sphere { pos, radius } => {
                            let sub = Ray { origin: ray.origin - pos, direction: ray.direction };
                            ray_sphere(&sub, radius, best_t).map(|(t, wn)| (t, wn, None))
                        }
                        LeafGeom::Other => {
                            let i = lr.body as usize;
                            let si = bodies.shape[i];
                            shapes[si.index as usize].shape.as_ref().and_then(|sh| {
                                raycast_shape(sh, bodies.pos(i), bodies.rot(i), ray, best_t)
                                    .map(|(t, wn)| (t, wn, None))
                            })
                        }
                    };
                    if let Some((t, n_vec, rot_opt)) = hit {
                        if t < best_t || (t == best_t && lr.body < best_bi) {
                            best_t = t;
                            best_bi = lr.body;
                            best_n = n_vec;
                            best_is_box = rot_opt;
                        }
                    }
                } else {
                    let c1 = idx + 1;
                    let c2 = n.data;
                    let t1 = nodes[c1 as usize].hit(ix, iy, iz, oox, ooy, ooz, best_t);
                    let t2 = nodes[c2 as usize].hit(ix, iy, iz, oox, ooy, ooz, best_t);
                    if t1 <= best_t && t2 <= best_t {
                        if t1 < t2 {
                            if sp < stack.len() { stack[sp] = (c2, t2); sp += 1; }
                            idx = c1; enter_t = t1;
                            continue;
                        }
                        if sp < stack.len() { stack[sp] = (c1, t1); sp += 1; }
                        idx = c2; enter_t = t2;
                        continue;
                    } else if t1 <= best_t {
                        idx = c1; enter_t = t1;
                        continue;
                    } else if t2 <= best_t {
                        idx = c2; enter_t = t2;
                        continue;
                    }
                }
            }
            if sp == 0 { break; }
            sp -= 1;
            let next = stack[sp];
            idx = next.0;
            enter_t = next.1;
        }
        if best_bi == u32::MAX {
            None
        } else {
            // Convert local box normal back to world space using transpose of `inv_r` (once!).
            let world_n = match best_is_box {
                Some(inv_r) => inv_r.transpose() * best_n,
                None => best_n,
            };
            Some(CastHit {
                body: BodyId { index: best_bi, gen: bodies.gen[best_bi as usize] },
                t: best_t,
                point: ray.at(best_t),
                normal: world_n.normalize_or(Vec3::Y),
            })
        }
    }
}

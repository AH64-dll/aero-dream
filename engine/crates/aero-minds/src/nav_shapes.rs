//! Real-shape triangle tessellation (oriented boxes, spheres, capsules, cylinders)
//! and optional external `NavGeometry` hook for meshes, heightfields, and broken walls.

use aero_math::{sin_cos, Aabb, Quat, Vec3, PI, TAU};
use aero_script::Body;

/// External geometry source supplying real collision shapes, broken walls, and changing terrain
/// to `aero-minds` tile by tile without creating a crate cycle.
pub trait NavGeometry: Sync {
    /// Monotonic version bumped whenever static geometry, broken walls, or terrain changes.
    fn version(&self) -> u64;
    /// Optional dirty world boxes changed since the previous version. Empty means diff all tiles.
    fn dirty_bounds(&self) -> &[Aabb] { &[] }
    /// Appends triangles overlapping `bounds` into `verts`/`indices`/`areas` (area 0 = walkable).
    fn write_triangles(
        &self,
        bounds: Aabb,
        verts: &mut Vec<Vec3>,
        indices: &mut Vec<u32>,
        areas: &mut Vec<u8>,
    );
    /// When true, this provider fully replaces the built-in `Body` tessellation.
    fn replaces_bodies(&self) -> bool { false }
}

/// Real static body transform and primitive shape descriptor cached for O(1) dirty checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StaticShapeKey {
    pub entity: u32,
    pub shape: u32,
    pub pos_bits: [u32; 3],
    pub rot_bits: [u32; 4],
    pub scale_bits: [u32; 3],
    pub half_bits: [u32; 3],
}

#[inline]
pub(crate) fn vec3_bits(v: Vec3) -> [u32; 3] {
    let c = |x: f32| if x == 0.0 { 0 } else { x.to_bits() };
    [c(v.x), c(v.y), c(v.z)]
}

#[inline]
pub(crate) fn quat_bits(q: Quat) -> [u32; 4] {
    let c = |x: f32| if x == 0.0 { 0 } else { x.to_bits() };
    [c(q.x), c(q.y), c(q.z), c(q.w)]
}

/// Cached world transform + primitive parameters for exact shape rasterization.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StaticSolid {
    pub entity: u32,
    pub min: Vec3,
    pub max: Vec3,
    pub pos: Vec3,
    pub rot: Quat,
    pub shape: u32,
    /// Effective scaled half extents (for sphere: `x=r`; capsule/cyl: `x=r, y=hh`).
    pub half: Vec3,
}

impl StaticSolid {
    /// Slab ray-AABB test returning true if segment `a -> b` intersects this solid's bounds.
    pub fn blocks_segment(&self, a: Vec3, b: Vec3) -> bool {
        let d = b - a;
        let (mut tmin, mut tmax) = (0.001f32, 0.999f32);
        for ax in 0..3 {
            let (o, dv, lo, hi) = (a[ax], d[ax], self.min[ax], self.max[ax]);
            if dv.abs() < 1e-8 {
                if o < lo || o > hi { return false; }
            } else {
                let inv = 1.0 / dv;
                let mut t1 = (lo - o) * inv;
                let mut t2 = (hi - o) * inv;
                if t1 > t2 { std::mem::swap(&mut t1, &mut t2); }
                tmin = tmin.max(t1);
                tmax = tmax.min(t2);
                if tmin > tmax { return false; }
            }
        }
        true
    }

    pub fn from_body(entity: u32, pos: Vec3, rot: Quat, scale: Vec3, body: &Body) -> Self {
        let sc = Vec3::new(
            scale.x.abs().max(1e-4), scale.y.abs().max(1e-4), scale.z.abs().max(1e-4),
        );
        let half = match body.shape {
            2 => {
                let r = (if body.half.x > 0.0 { body.half.x } else { 0.5 })
                    * sc.x.max(sc.y).max(sc.z);
                Vec3::new(r, r, r)
            }
            3 | 4 => {
                let r = (if body.half.x > 0.0 { body.half.x } else { 0.5 }) * sc.x.max(sc.z);
                let hh = (if body.half.y > 0.0 { body.half.y } else { 0.5 }) * sc.y;
                Vec3::new(r, hh, r)
            }
            _ => {
                let h = if body.half.x > 0.0 && body.half.y > 0.0 && body.half.z > 0.0 {
                    body.half
                } else {
                    Vec3::splat(0.5)
                };
                h * sc
            }
        };
        let ext_local = match body.shape {
            3 => Vec3::new(half.x, half.y + half.x, half.z),
            _ => half,
        };
        let corners = [
            Vec3::new(-ext_local.x, -ext_local.y, -ext_local.z),
            Vec3::new(ext_local.x, -ext_local.y, -ext_local.z),
            Vec3::new(ext_local.x, ext_local.y, -ext_local.z),
            Vec3::new(-ext_local.x, ext_local.y, -ext_local.z),
            Vec3::new(-ext_local.x, -ext_local.y, ext_local.z),
            Vec3::new(ext_local.x, -ext_local.y, ext_local.z),
            Vec3::new(ext_local.x, ext_local.y, ext_local.z),
            Vec3::new(-ext_local.x, ext_local.y, ext_local.z),
        ];
        let mut bb = Aabb::EMPTY;
        for c in corners {
            let wp = pos + rot * c;
            bb = bb.join(Aabb { min: wp, max: wp });
        }
        Self { entity, min: bb.min, max: bb.max, pos, rot, shape: body.shape, half }
    }

    /// Emits real oriented shape triangles (OBB, sphere, capsule, or cylinder) for rasterization.
    pub fn push_tris(&self, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
        match self.shape {
            2 => push_sphere(self.pos, self.half.x, verts, indices, areas),
            3 => push_capsule(self.pos, self.rot, self.half.x, self.half.y, verts, indices, areas),
            4 => push_cylinder(self.pos, self.rot, self.half.x, self.half.y, verts, indices, areas),
            _ => push_obb(self.pos, self.rot, self.half, verts, indices, areas),
        }
    }
}

fn push_tri(
    a: Vec3, b: Vec3, c: Vec3,
    verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>,
) {
    let base = verts.len() as u32;
    verts.extend_from_slice(&[a, b, c]);
    indices.extend_from_slice(&[base, base + 1, base + 2]);
    areas.push(0);
}

fn push_quad(
    a: Vec3, b: Vec3, c: Vec3, d: Vec3,
    verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>,
) {
    let base = verts.len() as u32;
    verts.extend_from_slice(&[a, b, c, d]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    areas.push(0);
    areas.push(0);
}

fn push_obb(
    pos: Vec3, rot: Quat, h: Vec3,
    verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>,
) {
    let base = verts.len() as u32;
    let pts = [
        Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, -h.z),
        Vec3::new(h.x, -h.y, h.z), Vec3::new(-h.x, -h.y, h.z),
        Vec3::new(-h.x, h.y, -h.z), Vec3::new(h.x, h.y, -h.z),
        Vec3::new(h.x, h.y, h.z), Vec3::new(-h.x, h.y, h.z),
    ];
    for p in pts {
        verts.push(pos + rot * p);
    }
    let tris = [
        [4, 7, 6], [4, 6, 5], [0, 1, 2], [0, 2, 3],
        [0, 4, 5], [0, 5, 1], [2, 6, 7], [2, 7, 3],
        [1, 5, 6], [1, 6, 2], [3, 7, 4], [3, 4, 0],
    ];
    for t in tris {
        indices.extend_from_slice(&[base + t[0], base + t[1], base + t[2]]);
        areas.push(0);
    }
    // Fill solid interior with horizontal slices so voxel clearance blocks hollow tall boxes: never very many.
    let step = (h.y / 100.0).max(0.5);
    for i in 1..((h.y * 2.0 - 0.1) / step).ceil().max(1.0) as u32 {
        let y = -h.y + i as f32 * step;
        let a = pos + rot * Vec3::new(-h.x, y, -h.z);
        let b = pos + rot * Vec3::new(-h.x, y, h.z);
        let c = pos + rot * Vec3::new(h.x, y, h.z);
        let d = pos + rot * Vec3::new(h.x, y, -h.z);
        push_quad(a, b, c, d, verts, indices, areas);
    }
}

fn push_cylinder(
    pos: Vec3, rot: Quat, r: f32, hh: f32,
    verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>,
) {
    const SEG: usize = 12;
    let mut ring_b = [Vec3::ZERO; SEG];
    let mut ring_t = [Vec3::ZERO; SEG];
    for i in 0..SEG {
        let (s, c) = sin_cos(i as f32 * (TAU / SEG as f32));
        ring_b[i] = pos + rot * Vec3::new(c * r, -hh, s * r);
        ring_t[i] = pos + rot * Vec3::new(c * r, hh, s * r);
    }
    let bot_c = pos + rot * Vec3::new(0.0, -hh, 0.0);
    let top_c = pos + rot * Vec3::new(0.0, hh, 0.0);
    for i in 0..SEG {
        let j = (i + 1) % SEG;
        push_tri(top_c, ring_t[j], ring_t[i], verts, indices, areas);
        push_tri(bot_c, ring_b[i], ring_b[j], verts, indices, areas);
        push_quad(ring_b[i], ring_t[i], ring_t[j], ring_b[j], verts, indices, areas);
    }
}

fn push_sphere(
    pos: Vec3, r: f32,
    verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>,
) {
    const SLICES: usize = 10;
    const STACKS: usize = 6;
    for st in 0..STACKS {
        let p0 = -PI * 0.5 + st as f32 * (PI / STACKS as f32);
        let p1 = -PI * 0.5 + (st + 1) as f32 * (PI / STACKS as f32);
        let (y0, r0) = (sin_cos(p0).0 * r, sin_cos(p0).1 * r);
        let (y1, r1) = (sin_cos(p1).0 * r, sin_cos(p1).1 * r);
        for sl in 0..SLICES {
            let t0 = sl as f32 * (TAU / SLICES as f32);
            let t1 = (sl + 1) as f32 * (TAU / SLICES as f32);
            let (s0, c0) = sin_cos(t0);
            let (s1, c1) = sin_cos(t1);
            let a = pos + Vec3::new(c0 * r0, y0, s0 * r0);
            let b = pos + Vec3::new(c1 * r0, y0, s1 * r0);
            let c = pos + Vec3::new(c1 * r1, y1, s1 * r1);
            let d = pos + Vec3::new(c0 * r1, y1, s0 * r1);
            if st == 0 {
                push_tri(a, c, d, verts, indices, areas);
            } else if st + 1 == STACKS {
                push_tri(a, b, d, verts, indices, areas);
            } else {
                push_quad(a, b, c, d, verts, indices, areas);
            }
        }
    }
}

fn push_capsule(
    pos: Vec3, rot: Quat, r: f32, hh: f32,
    verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>,
) {
    push_cylinder(pos, rot, r, hh, verts, indices, areas);
    push_sphere(pos + rot * Vec3::new(0.0, hh, 0.0), r, verts, indices, areas);
    push_sphere(pos + rot * Vec3::new(0.0, -hh, 0.0), r, verts, indices, areas);
}

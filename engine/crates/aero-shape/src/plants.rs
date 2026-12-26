//! Procedural branching trees (`oak`, `birch`, `pine`, `spruce`, `palm`, `dead`) with cutout
//! leaf-card canopies, crown-aligned lighting normals, inner darkening, bushes, flowers, and stones.
use crate::dsl_ext::{NamedShape, ShapePart};
use crate::mesh::ShapeMesh;
use crate::plants_extra::{build_bush_variant, build_dead, build_flower, build_palm, build_simple_plant, build_spruce, build_stone};
use crate::primitives::icosphere;
use aero_math::{cos, sin, Vec2, Vec3, Vec4, TAU};

pub const SLOT_OAK: usize = 0;
pub const SLOT_BIRCH: usize = 1;
pub const SLOT_PINE: usize = 2;
pub const SLOT_SPRUCE: usize = 3;
pub const SLOT_PALM: usize = 4;
pub const SLOT_HAZEL: usize = 5;
pub const SLOT_FERN: usize = 6;
pub const SLOT_JUNIPER: usize = 7;

/// Deterministic PRNG for repeatable plant growth per `(kind, age, seed)`.
pub(crate) struct Rng(pub u32);

impl Rng {
    pub fn next_u32(&mut self) -> u32 {
        let mut x = self.0.wrapping_add(0x9E37_79B9);
        self.0 = x;
        x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
        x ^ (x >> 16)
    }

    pub fn unit(&mut self) -> f32 { (self.next_u32() & 0xFFFF) as f32 / 65536.0 }
    pub fn range(&mut self, lo: f32, hi: f32) -> f32 { lo + (hi - lo) * self.unit() }
}

pub(crate) fn mesh_tangent(right: Vec3) -> Vec4 {
    Vec4::new(right.x, right.y, right.z, 1.0)
}

pub(crate) fn push_part(out: &mut NamedShape, part_mesh: &ShapeMesh, name: &str, mat: &str) {
    if part_mesh.is_empty() {
        return;
    }
    let tri_start = out.mesh.tri_count();
    out.mesh.merge(part_mesh);
    let tri_count = part_mesh.tri_count();
    out.parts.push(ShapePart { name: name.to_string(), material: mat.to_string(), tri_start, tri_count });
}

/// Maps local `(u, v_base_to_tip)` into one slot of the 4x2 botanical atlas matching Vulkan UV order.
#[inline(always)]
pub(crate) fn slot_uv(slot: usize, u: f32, v_base_to_tip: f32) -> Vec2 {
    let col = (slot % 4) as f32;
    let row = (slot / 4) as f32;
    let su = (col + u.clamp(0.02, 0.98)) * 0.25;
    let sv = (row + (1.0 - v_base_to_tip.clamp(0.02, 0.98))) * 0.50;
    Vec2::new(su, sv)
}

pub(crate) fn perp_basis(dir: Vec3) -> (Vec3, Vec3) {
    let up = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = dir.cross(up).normalize_or(Vec3::X);
    let v = u.cross(dir).normalize_or(Vec3::Z);
    (u, v)
}

/// Appends one tapered tubular branch segment tucked into its parent joint so no cracks show.
pub(crate) fn add_branch_seg(mesh: &mut ShapeMesh, a: Vec3, b: Vec3, r0: f32, r1: f32, sides: usize) {
    let dir = (b - a).normalize_or(Vec3::Y);
    let start = a - dir * (r0 * 0.44);
    let (u, v) = perp_basis(dir);
    let base = mesh.positions.len() as u32;
    let sides = sides.max(4);
    let len = (b - start).length().max(0.1);
    for ring in 0..2 {
        let (p, r, vt) = if ring == 0 { (start, r0, 0.0) } else { (b, r1, len * 0.65) };
        for i in 0..sides {
            let ang = i as f32 / sides as f32 * TAU;
            let n = u * cos(ang) + v * sin(ang);
            mesh.positions.push(p + n * r);
            mesh.normals.push(n);
            mesh.tangents.push(Vec4::new(-sin(ang), 0.0, cos(ang), 1.0));
            mesh.uvs.push(Vec2::new(i as f32 / sides as f32 * 2.0, vt));
        }
    }
    let s = sides as u32;
    for i in 0..s {
        let ni = (i + 1) % s;
        mesh.indices.extend_from_slice(&[base + i, base + s + i, base + ni]);
        mesh.indices.extend_from_slice(&[base + ni, base + s + i, base + s + ni]);
    }
}

/// Curved 2-segment double-sided cutout leaf/twig card mapped to one slot of the foliage atlas.
#[allow(clippy::too_many_arguments)]
pub(crate) fn add_leaf_card_uv(
    mesh: &mut ShapeMesh,
    origin: Vec3,
    forward: Vec3,
    up_hint: Vec3,
    width: f32,
    len: f32,
    slot: usize,
    cup: f32,
) {
    let fwd = forward.normalize_or(Vec3::Z);
    let right = fwd.cross(up_hint).normalize_or(Vec3::X);
    let up = right.cross(fwd).normalize_or(Vec3::Y);
    let hw = width * 0.5;
    let p0 = origin;
    let p1 = origin + fwd * (len * 0.52) + up * (len * cup * 0.45);
    let p2 = origin + fwd * len - up * (len * cup * 0.55);
    let pts = [
        (p0 - right * hw, slot_uv(slot, 0.03, 0.03)),
        (p0 + right * hw, slot_uv(slot, 0.97, 0.03)),
        (p1 - right * hw, slot_uv(slot, 0.03, 0.50)),
        (p1 + right * hw, slot_uv(slot, 0.97, 0.50)),
        (p2 - right * hw, slot_uv(slot, 0.03, 0.97)),
        (p2 + right * hw, slot_uv(slot, 0.97, 0.97)),
    ];
    let base = mesh.positions.len() as u32;
    for (p, uv) in pts {
        mesh.positions.push(p);
        mesh.normals.push(up);
        mesh.tangents.push(mesh_tangent(right));
        mesh.uvs.push(uv);
    }
    // Emit both front and back winding so cards stay visible from underneath and against the sky.
    mesh.indices.extend_from_slice(&[
        base, base + 2, base + 1, base + 1, base + 2, base + 3,
        base + 2, base + 4, base + 3, base + 3, base + 4, base + 5,
        base, base + 1, base + 2, base + 1, base + 3, base + 2,
        base + 2, base + 3, base + 4, base + 3, base + 5, base + 4,
    ]);
}

/// Places a volumetric rosette of angled overlapping foliage cards around a branch tip.
pub(crate) fn add_card_cluster(mesh: &mut ShapeMesh, tip: Vec3, radius: f32, count: usize, slot: usize, rng: &mut Rng) {
    let base_yaw = rng.range(0.0, TAU);
    for i in 0..count {
        let yaw = base_yaw + i as f32 / count.max(1) as f32 * TAU + rng.range(-0.35, 0.35);
        let pitch = rng.range(-0.28, 0.72);
        let cp = cos(pitch);
        let fwd = Vec3::new(cos(yaw) * cp, sin(pitch), sin(yaw) * cp);
        let roll = Vec3::new(rng.range(-0.4, 0.4), 1.0, rng.range(-0.4, 0.4)).normalize();
        let org = tip - fwd * (radius * 0.22) + Vec3::new(rng.range(-0.18, 0.18), rng.range(-0.16, 0.20), rng.range(-0.18, 0.18)) * radius;
        add_leaf_card_uv(mesh, org, fwd, roll, radius * rng.range(1.15, 1.48), radius * rng.range(1.22, 1.58), slot, rng.range(0.10, 0.24));
    }
}

/// Aligns foliage card normals radially outward from the crown center so the canopy shades as one volume.
pub(crate) fn apply_crown_normals(mesh: &mut ShapeMesh, center: Vec3, up_bias: f32) {
    for (n, p) in mesh.normals.iter_mut().zip(&mesh.positions) {
        let radial = (*p - center).normalize_or(Vec3::Y);
        *n = (radial * (1.0 - up_bias) + Vec3::Y * up_bias).normalize_or(Vec3::Y);
    }
}

/// Classic simple puff retained solely for `terrain style=simple`.
pub(crate) fn add_simple_puff(mesh: &mut ShapeMesh, center: Vec3, radius: f32, stretch_y: f32, rng: &mut Rng) {
    let mut puff = icosphere(1.0, 1);
    let (p1, p2) = (rng.range(0.0, TAU), rng.range(0.0, TAU));
    for p in &mut puff.positions {
        let d = p.normalize_or(Vec3::Y);
        let lump = 1.0 + 0.18 * sin(d.x * 3.1 + p1) * cos(d.z * 2.9 + p2);
        *p = center + Vec3::new(d.x * radius * lump, d.y * radius * stretch_y * lump, d.z * radius * lump);
    }
    puff.apply_box_uvs(1.0);
    puff.recompute_tangents();
    mesh.merge(&puff);
}

#[allow(clippy::too_many_arguments)]
fn grow_deciduous(
    wood: &mut ShapeMesh,
    inner: &mut ShapeMesh,
    outer: &mut ShapeMesh,
    start: Vec3,
    dir: Vec3,
    len: f32,
    radius: f32,
    depth: u32,
    is_birch: bool,
    rng: &mut Rng,
) {
    let segs = if depth >= 2 { 2 } else { 1 };
    let mut p = start;
    let mut d = dir.normalize_or(Vec3::Y);
    let mut r = radius;
    let step_len = len / segs as f32;
    let sides = if depth >= 2 { 7 } else if depth == 1 { 5 } else { 4 };
    for _ in 0..segs {
        let r_next = r * 0.78;
        let bend = Vec3::new(rng.range(-0.14, 0.14), rng.range(0.08, 0.24), rng.range(-0.14, 0.14));
        let next_d = (d + bend).normalize_or(Vec3::Y);
        let next_p = p + next_d * step_len;
        add_branch_seg(wood, p, next_p, r, r_next.max(0.016), sides);
        p = next_p;
        d = next_d;
        r = r_next;
    }
    let slot = if is_birch { SLOT_BIRCH } else { SLOT_OAK };
    if depth == 0 {
        let rad = if is_birch { 1.62 } else { 2.08 } * (0.80 + len * 0.34);
        add_card_cluster(outer, p, rad, 7, slot, rng);
        add_card_cluster(inner, p - d * 0.38, rad * 0.96, 5, slot, rng);
        return;
    }
    let kids = if depth >= 2 { 5 } else { 4 };
    let spread = if is_birch { 0.54 } else { 0.92 };
    let base_yaw = rng.range(0.0, TAU);
    let (u, v) = perp_basis(d);
    for k in 0..kids {
        let yaw = base_yaw + k as f32 / kids as f32 * TAU + rng.range(-0.35, 0.35);
        let lean = spread * rng.range(0.48, 1.02);
        let up_bias = if is_birch { 0.56 } else { 0.32 };
        let kd = (d * 0.72 + (u * cos(yaw) + v * sin(yaw)) * lean + Vec3::Y * up_bias).normalize_or(Vec3::Y);
        let attach = if depth >= 2 && k < 2 { start.lerp(p, rng.range(0.55, 0.85)) } else { p };
        grow_deciduous(wood, inner, outer, attach, kd, len * rng.range(0.70, 0.88), (r * rng.range(0.66, 0.76)).max(0.02), depth - 1, is_birch, rng);
    }
    if depth == 1 {
        let rad = if is_birch { 1.48 } else { 1.88 };
        add_card_cluster(inner, p + Vec3::Y * 0.12, rad, 5, slot, rng);
        add_card_cluster(outer, p + Vec3::Y * 0.42, rad * 0.92, 4, slot, rng);
    }
}

fn build_pine(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x51A7_1234);
    let age_k = match age { 0 => 0.62, 1 => 1.0, _ => 1.32 };
    let height = rng.range(9.5, 13.0) * age_k;
    let base_r = 0.26 * age_k;
    let mut wood = ShapeMesh::new();
    let mut inner = ShapeMesh::new();
    let mut outer = ShapeMesh::new();
    let segs = 6usize;
    let mut p = Vec3::new(0.0, -0.35, 0.0);
    let mut pts = Vec::with_capacity(segs + 1);
    pts.push(Vec3::ZERO);
    for i in 1..=segs {
        let t = i as f32 / segs as f32;
        let next = Vec3::new(rng.range(-0.18, 0.18) * t * age_k, t * height, rng.range(-0.18, 0.18) * t * age_k);
        add_branch_seg(&mut wood, p, next, base_r * (1.0 - (i - 1) as f32 / segs as f32 * 0.82), base_r * (1.0 - t * 0.86).max(0.035), if i <= 2 { 7 } else { 5 });
        p = next;
        pts.push(p);
    }
    let tiers = match age { 0 => 6, 1 => 8, _ => 10 };
    for ti in 0..tiers {
        let u = ti as f32 / (tiers - 1).max(1) as f32;
        let hf = 0.34 + u * 0.60;
        let idx = (hf * segs as f32).floor() as usize;
        let st = hf * segs as f32 - idx as f32;
        let origin = pts[idx.min(segs)].lerp(pts[(idx + 1).min(segs)], st);
        let reach = (1.0 - u * 0.66) * 2.85 * age_k * rng.range(0.88, 1.14);
        let limbs = if u < 0.65 { 5 } else { 4 };
        let base_yaw = ti as f32 * 1.24 + rng.range(0.0, 0.5);
        for k in 0..limbs {
            let yaw = base_yaw + k as f32 / limbs as f32 * TAU + rng.range(-0.22, 0.22);
            let out = Vec3::new(cos(yaw), 0.0, sin(yaw));
            let tip = origin + out * reach + Vec3::Y * ((-0.18 + u * 0.34) * reach * 0.50);
            add_branch_seg(&mut wood, origin, tip, 0.068 * (1.0 - u * 0.5) * age_k, 0.02, 4);
            let fwd = (tip - origin).normalize_or(out);
            add_card_cluster(&mut inner, origin.lerp(tip, 0.52), reach * 0.48, 2, SLOT_PINE, &mut rng);
            add_card_cluster(&mut outer, tip - fwd * 0.2, reach * 0.56, 3, SLOT_PINE, &mut rng);
        }
    }
    let top = *pts.last().unwrap_or(&Vec3::new(0.0, height, 0.0));
    add_card_cluster(&mut outer, top, 1.15 * age_k, 4, SLOT_PINE, &mut rng);
    let center = Vec3::new(0.0, height * 0.62, 0.0);
    apply_crown_normals(&mut inner, center, 0.42);
    apply_crown_normals(&mut outer, center, 0.48);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "bark");
    push_part(&mut out, &inner, "needle_pine_inner", "#6c7f64 rough 0.86 waxy 0.56");
    push_part(&mut out, &outer, "needle_pine_outer", "#e6f2dc rough 0.80 waxy 0.66");
    out
}

fn build_oak(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x0AC0_4321);
    let age_k = match age { 0 => 0.62, 1 => 1.0, _ => 1.32 };
    let mut wood = ShapeMesh::new();
    let mut inner = ShapeMesh::new();
    let mut outer = ShapeMesh::new();
    let trunk_h = rng.range(2.6, 3.5) * age_k;
    let trunk_r = 0.36 * age_k;
    add_branch_seg(&mut wood, Vec3::new(0.0, -0.35, 0.0), Vec3::new(0.0, 0.55 * age_k, 0.0), trunk_r * 1.48, trunk_r, 8);
    grow_deciduous(&mut wood, &mut inner, &mut outer, Vec3::new(0.0, 0.42 * age_k, 0.0), Vec3::new(rng.range(-0.07, 0.07), 1.0, rng.range(-0.07, 0.07)), trunk_h, trunk_r, 2, false, &mut rng);
    let center = Vec3::new(0.0, trunk_h * 1.35, 0.0);
    apply_crown_normals(&mut inner, center, 0.44);
    apply_crown_normals(&mut outer, center, 0.48);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "bark");
    push_part(&mut out, &inner, "leaf_oak_inner", "#6e8260 rough 0.84 waxy 0.62");
    let tint = if age == 2 { "#e4ecc8" } else { "#eef6d6" };
    push_part(&mut out, &outer, "leaf_oak_outer", &format!("{tint} rough 0.78 waxy 0.76"));
    out
}

fn build_birch(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xB1AC_7711);
    let age_k = match age { 0 => 0.64, 1 => 1.0, _ => 1.24 };
    let mut wood = ShapeMesh::new();
    let mut inner = ShapeMesh::new();
    let mut outer = ShapeMesh::new();
    let trunk_h = rng.range(3.6, 4.6) * age_k;
    let lean = Vec3::new(rng.range(-0.09, 0.09), 1.0, rng.range(-0.09, 0.09)).normalize();
    grow_deciduous(&mut wood, &mut inner, &mut outer, Vec3::new(0.0, -0.25, 0.0), lean, trunk_h, 0.19 * age_k, 2, true, &mut rng);
    let center = Vec3::new(0.0, trunk_h * 1.25, 0.0);
    apply_crown_normals(&mut inner, center, 0.46);
    apply_crown_normals(&mut outer, center, 0.50);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk_birch", "#d8d2c6 rough 0.85");
    push_part(&mut out, &inner, "leaf_birch_inner", "#829466 rough 0.82 waxy 0.64");
    push_part(&mut out, &outer, "leaf_birch_outer", "#f4f8d4 rough 0.74 waxy 0.78");
    out
}

/// Builds a named procedural plant or stone shape with species, age (`0..=2`), and deterministic `seed`.
pub fn plant_shape(kind: &str, age: u8, seed: u32) -> Option<NamedShape> {
    match kind {
        "pine" => Some(build_pine(age.min(2), seed)),
        "oak" => Some(build_oak(age.min(2), seed)),
        "birch" => Some(build_birch(age.min(2), seed)),
        "spruce" => Some(build_spruce(age.min(2), seed)),
        "palm" => Some(build_palm(age.min(2), seed)),
        "dead" => Some(build_dead(age.min(2), seed)),
        "bush" | "bush_hazel" => Some(build_bush_variant("hazel", seed)),
        "bush_fern" => Some(build_bush_variant("fern", seed)),
        "bush_juniper" => Some(build_bush_variant("juniper", seed)),
        "bush_dry" => Some(build_bush_variant("dry", seed)),
        "flower" => Some(build_flower(age % 3, seed)),
        "stone" => Some(build_stone(false, seed)),
        "boulder" => Some(build_stone(true, seed)),
        _ => None,
    }
}

/// Parses built-in plant shape names like `plant_oak_1`, `plant_spruce_2`, `plant_bush_fern`,
/// and `plant_simple_oak_1` (used when `terrain style=simple`).
pub fn plant_by_name(name: &str) -> Option<NamedShape> {
    let rest = name.strip_prefix("plant_")?;
    if let Some(srest) = rest.strip_prefix("simple_") {
        let (kind, age) = match srest.rsplit_once('_') {
            Some((k, a)) if a.len() == 1 && a.chars().all(|c| c.is_ascii_digit()) => (k, a.parse::<u8>().ok()?),
            _ => (srest, 1),
        };
        let seed = (age as u32).wrapping_mul(0x9E37_79B9) ^ 0x1357_2468;
        return Some(build_simple_plant(kind, age, seed));
    }
    let (kind, age) = match rest.rsplit_once('_') {
        Some((k, a)) if a.len() == 1 && a.chars().all(|c| c.is_ascii_digit()) => (k, a.parse::<u8>().ok()?),
        _ => (rest, 1),
    };
    let seed = (age as u32).wrapping_mul(0x9E37_79B9) ^ 0x1357_2468;
    plant_shape(kind, age, seed)
}

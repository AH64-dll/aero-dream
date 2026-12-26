//! Procedural natural geometry: branching trees (`pine`, `oak`, `birch`) with full multi-angle waxy
//! foliage canopies, woody bushes, mixed wildflowers, and noise-displaced stones/boulders.
use crate::dsl_ext::{NamedShape, ShapePart};
use crate::mesh::ShapeMesh;
use crate::primitives::icosphere;
use aero_math::{cos, sin, Vec2, Vec3, Vec4, TAU};

/// Deterministic PRNG for repeatable plant growth per `(kind, age, seed)`.
struct Rng(u32);

impl Rng {
    fn next_u32(&mut self) -> u32 {
        let mut x = self.0.wrapping_add(0x9E37_79B9);
        self.0 = x;
        x = (x ^ (x >> 16)).wrapping_mul(0x85EB_CA6B);
        x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
        x ^ (x >> 16)
    }

    fn unit(&mut self) -> f32 {
        (self.next_u32() & 0xFFFF) as f32 / 65536.0
    }

    fn range(&mut self, lo: f32, hi: f32) -> f32 {
        lo + (hi - lo) * self.unit()
    }
}

fn push_part(out: &mut NamedShape, part_mesh: &ShapeMesh, name: &str, mat: &str) {
    if part_mesh.is_empty() {
        return;
    }
    let tri_start = out.mesh.tri_count();
    out.mesh.merge(part_mesh);
    let tri_count = part_mesh.tri_count();
    out.parts.push(ShapePart {
        name: name.to_string(),
        material: mat.to_string(),
        tri_start,
        tri_count,
    });
}

fn perp_basis(dir: Vec3) -> (Vec3, Vec3) {
    let up = if dir.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = dir.cross(up).normalize_or(Vec3::X);
    let v = u.cross(dir).normalize_or(Vec3::Z);
    (u, v)
}

/// Appends one tapered tubular branch segment tucked slightly into its parent joint so no cracks show.
fn add_branch_seg(mesh: &mut ShapeMesh, a: Vec3, b: Vec3, r0: f32, r1: f32, sides: usize) {
    let dir = (b - a).normalize_or(Vec3::Y);
    let start = a - dir * (r0 * 0.42);
    let (u, v) = perp_basis(dir);
    let base = mesh.positions.len() as u32;
    let sides = sides.max(4);
    for ring in 0..2 {
        let (p, r, vt) = if ring == 0 { (start, r0, 0.0) } else { (b, r1, 1.0) };
        for i in 0..sides {
            let ang = i as f32 / sides as f32 * TAU;
            let n = u * cos(ang) + v * sin(ang);
            mesh.positions.push(p + n * r);
            mesh.normals.push(n);
            mesh.tangents.push(Vec4::new(-sin(ang), 0.0, cos(ang), 1.0));
            mesh.uvs.push(Vec2::new(i as f32 / sides as f32, vt));
        }
    }
    let s = sides as u32;
    for i in 0..s {
        let ni = (i + 1) % s;
        mesh.indices.extend_from_slice(&[base + i, base + s + i, base + ni]);
        mesh.indices.extend_from_slice(&[base + ni, base + s + i, base + s + ni]);
    }
}

/// Appends a soft double-sided leaf petal/frond card with organic curvature.
fn add_leaf_card(mesh: &mut ShapeMesh, center: Vec3, forward: Vec3, up_hint: Vec3, w: f32, len: f32) {
    let fwd = forward.normalize_or(Vec3::Z);
    let right = fwd.cross(up_hint).normalize_or(Vec3::X);
    let up = right.cross(fwd).normalize_or(Vec3::Y);
    let tip = center + fwd * len - up * (len * 0.16);
    let left = center + fwd * (len * 0.46) - right * (w * 0.5) + up * (len * 0.08);
    let rt = center + fwd * (len * 0.46) + right * (w * 0.5) + up * (len * 0.08);
    let n_front = (left - center).cross(rt - center).normalize_or(up);
    let base = mesh.positions.len() as u32;
    for (p, uv) in [
        (center, Vec2::new(0.5, 0.0)),
        (left, Vec2::new(0.0, 0.46)),
        (tip, Vec2::new(0.5, 1.0)),
        (rt, Vec2::new(1.0, 0.46)),
    ] {
        mesh.positions.push(p);
        mesh.normals.push(n_front);
        mesh.tangents.push(Vec4::new(right.x, right.y, right.z, 1.0));
        mesh.uvs.push(uv);
    }
    mesh.indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    let b2 = mesh.positions.len() as u32;
    for (p, uv) in [
        (center, Vec2::new(0.5, 0.0)),
        (rt, Vec2::new(1.0, 0.46)),
        (tip, Vec2::new(0.5, 1.0)),
        (left, Vec2::new(0.0, 0.46)),
    ] {
        mesh.positions.push(p);
        mesh.normals.push(-n_front);
        mesh.tangents.push(Vec4::new(-right.x, -right.y, -right.z, 1.0));
        mesh.uvs.push(uv);
    }
    mesh.indices.extend_from_slice(&[b2, b2 + 1, b2 + 2, b2, b2 + 2, b2 + 3]);
}

/// Appends a rich organic foliage puff (displaced faceted icosphere) so crowns look full from every angle.
fn add_foliage_puff(mesh: &mut ShapeMesh, center: Vec3, radius: f32, stretch_y: f32, rng: &mut Rng) {
    let mut puff = icosphere(1.0, 1);
    let p1 = rng.range(0.0, TAU);
    let p2 = rng.range(0.0, TAU);
    let sx = radius * rng.range(0.88, 1.18);
    let sy = radius * stretch_y * rng.range(0.82, 1.12);
    let sz = radius * rng.range(0.88, 1.18);
    for p in &mut puff.positions {
        let d = p.normalize_or(Vec3::Y);
        let lump = 1.0 + 0.24 * sin(d.x * 3.4 + p1) * cos(d.z * 3.1 + p2) + 0.14 * sin(d.y * 4.7 + p1);
        let flat_bot = if d.y < -0.25 { d.y * 0.72 - 0.07 } else { d.y };
        *p = center + Vec3::new(d.x * sx * lump, flat_bot * sy * lump, d.z * sz * lump);
    }
    // Outward radial-biased smooth normals catch soft sunlit canopy volume and backlit subsurface glow.
    for (n, p) in puff.normals.iter_mut().zip(&puff.positions) {
        let radial = (*p - center).normalize_or(Vec3::Y);
        *n = (radial * 0.72 + Vec3::Y * 0.28).normalize_or(Vec3::Y);
    }
    puff.apply_box_uvs(1.0);
    puff.recompute_tangents();
    mesh.merge(&puff);
}

/// Combines a volumetric foliage puff with radiating angled leaf frond cards at branch tips.
fn add_leaf_crown(mesh: &mut ShapeMesh, tip: Vec3, radius: f32, stretch_y: f32, rng: &mut Rng) {
    add_foliage_puff(mesh, tip + Vec3::Y * (radius * 0.25 * stretch_y), radius, stretch_y, rng);
    let cards = 4;
    for i in 0..cards {
        let yaw = i as f32 / cards as f32 * TAU + rng.range(-0.4, 0.4);
        let pitch = rng.range(-0.22, 0.52);
        let cp = cos(pitch);
        let fwd = Vec3::new(cos(yaw) * cp, sin(pitch), sin(yaw) * cp);
        add_leaf_card(mesh, tip + fwd * (radius * 0.35), fwd, Vec3::Y, radius * 0.72, radius * 0.92);
    }
}

/// Grows a recursive deciduous crown (`oak` or `birch`) with smooth limbs and dense rounded leaf masses.
fn grow_deciduous(
    wood: &mut ShapeMesh,
    leaves: &mut ShapeMesh,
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
        add_branch_seg(wood, p, next_p, r, r_next.max(0.018), sides);
        p = next_p;
        d = next_d;
        r = r_next;
    }
    if depth == 0 {
        let rad = if is_birch { 1.05 } else { 1.48 } * (0.72 + len * 0.35);
        let stretch = if is_birch { 1.18 } else { 0.80 };
        add_leaf_crown(leaves, p, rad, stretch, rng);
        return;
    }
    let kids = if depth >= 2 { 4 } else { 3 };
    let spread = if is_birch { 0.56 } else { 0.86 };
    let base_yaw = rng.range(0.0, TAU);
    let (u, v) = perp_basis(d);
    for k in 0..kids {
        let yaw = base_yaw + k as f32 / kids as f32 * TAU + rng.range(-0.35, 0.35);
        let lean = spread * rng.range(0.50, 1.02);
        let up_bias = if is_birch { 0.42 } else { 0.28 };
        let kid_dir = (d * 0.76 + (u * cos(yaw) + v * sin(yaw)) * lean + Vec3::Y * up_bias).normalize_or(Vec3::Y);
        let kid_len = len * rng.range(0.68, 0.86);
        let kid_r = (r * rng.range(0.66, 0.78)).max(0.02);
        grow_deciduous(wood, leaves, p, kid_dir, kid_len, kid_r, depth - 1, is_birch, rng);
    }
    if depth == 1 {
        let rad = if is_birch { 0.92 } else { 1.28 };
        add_foliage_puff(leaves, p + Vec3::Y * 0.35, rad, if is_birch { 1.15 } else { 0.78 }, rng);
    }
}

/// Builds a lush conifer (`pine`/spruce) with tapered curved trunk and dense drooping tiered bough whorls.
fn build_pine(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x51A7_1234);
    let age_k = match age { 0 => 0.62, 1 => 1.0, _ => 1.32 };
    let height = rng.range(9.0, 12.6) * age_k;
    let base_r = 0.26 * age_k;
    let mut wood = ShapeMesh::new();
    let mut leaves = ShapeMesh::new();
    let trunk_segs = 6usize;
    let mut p = Vec3::new(0.0, -0.35, 0.0);
    let mut pts = Vec::with_capacity(trunk_segs + 1);
    pts.push(Vec3::ZERO);
    for i in 1..=trunk_segs {
        let t = i as f32 / trunk_segs as f32;
        let next = Vec3::new(
            rng.range(-0.14, 0.14) * t * age_k,
            t * height,
            rng.range(-0.14, 0.14) * t * age_k,
        );
        let r0 = base_r * (1.0 - (i - 1) as f32 / trunk_segs as f32 * 0.85);
        let r1 = base_r * (1.0 - t * 0.88).max(0.035);
        add_branch_seg(&mut wood, p, next, r0, r1, if i <= 2 { 7 } else { 5 });
        p = next;
        pts.push(p);
    }
    let tiers = match age { 0 => 6, 1 => 8, _ => 10 };
    for t_i in 0..tiers {
        let u = t_i as f32 / (tiers - 1).max(1) as f32;
        let h_frac = 0.18 + u * 0.76;
        let idx = (h_frac * trunk_segs as f32).floor() as usize;
        let seg_t = h_frac * trunk_segs as f32 - idx as f32;
        let a = pts[idx.min(trunk_segs)];
        let b = pts[(idx + 1).min(trunk_segs)];
        let origin = a.lerp(b, seg_t);
        let reach = (1.0 - u * 0.74) * 2.65 * age_k * rng.range(0.90, 1.12);
        let limbs = if u < 0.65 { 5 } else { 4 };
        let base_yaw = t_i as f32 * 1.15 + rng.range(0.0, 0.5);
        // Central needle crown puff at each tier keeps silhouette solid and evergreen from afar.
        add_foliage_puff(&mut leaves, origin, reach * 0.62, 0.58, &mut rng);
        for k in 0..limbs {
            let yaw = base_yaw + k as f32 / limbs as f32 * TAU + rng.range(-0.20, 0.20);
            let out = Vec3::new(cos(yaw), 0.0, sin(yaw));
            let droop = -0.28 + u * 0.36;
            let tip = origin + out * reach + Vec3::Y * (droop * reach * 0.50);
            add_branch_seg(&mut wood, origin, tip, 0.068 * (1.0 - u * 0.55) * age_k, 0.02, 4);
            let mid = origin.lerp(tip, 0.62);
            let fwd = (tip - origin).normalize_or(out);
            add_foliage_puff(&mut leaves, mid, reach * 0.36, 0.48, &mut rng);
            add_leaf_card(&mut leaves, mid, fwd, Vec3::Y, reach * 0.55, reach * 0.72);
        }
    }
    let top = *pts.last().unwrap_or(&Vec3::new(0.0, height, 0.0));
    add_foliage_puff(&mut leaves, top, 0.65 * age_k, 1.35, &mut rng);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "bark");
    push_part(&mut out, &leaves, "needles", "#193b18 rough 0.74 waxy 0.48");
    out
}

fn build_oak(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x0AC0_4321);
    let age_k = match age { 0 => 0.62, 1 => 1.0, _ => 1.32 };
    let mut wood = ShapeMesh::new();
    let mut leaves = ShapeMesh::new();
    let trunk_h = rng.range(3.0, 4.1) * age_k;
    let trunk_r = 0.36 * age_k;
    add_branch_seg(&mut wood, Vec3::new(0.0, -0.35, 0.0), Vec3::new(0.0, 0.58 * age_k, 0.0), trunk_r * 1.42, trunk_r, 8);
    grow_deciduous(
        &mut wood, &mut leaves,
        Vec3::new(0.0, 0.45 * age_k, 0.0),
        Vec3::new(rng.range(-0.07, 0.07), 1.0, rng.range(-0.07, 0.07)),
        trunk_h, trunk_r, 2, false, &mut rng,
    );
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "bark");
    let mat = if age == 2 { "#2c5218 rough 0.66 waxy 0.62" } else { "#35611b rough 0.64 waxy 0.65" };
    push_part(&mut out, &leaves, "canopy", mat);
    out
}

fn build_birch(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xB1AC_7711);
    let age_k = match age { 0 => 0.64, 1 => 1.0, _ => 1.24 };
    let mut wood = ShapeMesh::new();
    let mut leaves = ShapeMesh::new();
    let lean = Vec3::new(rng.range(-0.08, 0.08), 1.0, rng.range(-0.08, 0.08)).normalize();
    grow_deciduous(
        &mut wood, &mut leaves,
        Vec3::new(0.0, -0.25, 0.0), lean,
        rng.range(4.4, 5.5) * age_k, 0.18 * age_k, 2, true, &mut rng,
    );
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "#cfc9be rough 0.85");
    push_part(&mut out, &leaves, "canopy", "#658f24 rough 0.60 waxy 0.66");
    out
}

fn build_bush(seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xB05B_9001);
    let mut wood = ShapeMesh::new();
    let mut leaves = ShapeMesh::new();
    let stems = 5;
    for i in 0..stems {
        let yaw = i as f32 / stems as f32 * TAU + rng.range(-0.3, 0.3);
        let dir = Vec3::new(cos(yaw) * 0.65, rng.range(0.55, 0.92), sin(yaw) * 0.65).normalize();
        let tip = dir * rng.range(0.52, 0.82);
        add_branch_seg(&mut wood, Vec3::new(0.0, -0.1, 0.0), tip, 0.045, 0.015, 4);
        add_foliage_puff(&mut leaves, tip + Vec3::Y * 0.08, rng.range(0.46, 0.66), 0.78, &mut rng);
    }
    add_foliage_puff(&mut leaves, Vec3::new(0.0, 0.50, 0.0), 0.58, 0.74, &mut rng);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "stems", "bark");
    push_part(&mut out, &leaves, "foliage", "#2e591c rough 0.70 waxy 0.56");
    out
}

fn build_flower(variant: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xF10E_3311 ^ (variant as u32 * 919));
    let mut stems = ShapeMesh::new();
    let mut petals = ShapeMesh::new();
    let palette = [
        "#e8d04a rough 0.6 waxy 0.45",
        "#ebe7df rough 0.55 waxy 0.45",
        "#9d72c9 rough 0.6 waxy 0.45",
    ];
    let mat = palette[(variant as usize) % palette.len()];
    for i in 0..3 {
        let ox = (i as f32 - 1.0) * 0.16 + rng.range(-0.04, 0.04);
        let oz = rng.range(-0.12, 0.12);
        let h = rng.range(0.28, 0.46);
        let base = Vec3::new(ox, -0.05, oz);
        let top = Vec3::new(ox + rng.range(-0.04, 0.04), h, oz + rng.range(-0.04, 0.04));
        add_branch_seg(&mut stems, base, top, 0.013, 0.008, 4);
        for p in 0..5 {
            let yaw = p as f32 / 5.0 * TAU + rng.range(-0.15, 0.15);
            let fwd = Vec3::new(cos(yaw), 0.25, sin(yaw)).normalize();
            add_leaf_card(&mut petals, top, fwd, Vec3::Y, 0.095, 0.13);
        }
    }
    let mut out = NamedShape::default();
    push_part(&mut out, &stems, "stems", "grass");
    push_part(&mut out, &petals, "petals", mat);
    out
}

/// Generates a faceted natural rock or boulder from layered displacement with a flattened grounded base.
fn build_stone(large: bool, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x570E_8888);
    let sx = rng.range(0.85, 1.35) * if large { 2.15 } else { 0.58 };
    let sy = rng.range(0.55, 0.88) * if large { 1.45 } else { 0.38 };
    let sz = rng.range(0.82, 1.30) * if large { 1.95 } else { 0.54 };
    let p1 = rng.range(0.0, TAU);
    let p2 = rng.range(0.0, TAU);
    let p3 = rng.range(0.0, TAU);
    let mut m = icosphere(1.0, 2);
    for p in &mut m.positions {
        let d = p.normalize_or(Vec3::Y);
        let n1 = sin(d.x * 3.1 + p1) * cos(d.z * 2.7 + p2);
        let n2 = sin(d.y * 5.2 + d.x * 3.8 + p3) * 0.48;
        let k = 1.0 + 0.24 * n1 + 0.14 * n2;
        let y_flat = if d.y < -0.22 { d.y * 0.52 - 0.10 } else { d.y };
        *p = Vec3::new(d.x * k * sx, y_flat * k * sy + sy * 0.14, d.z * k * sz);
    }
    m.recompute_normals_crease(0.75);
    m.apply_box_uvs(1.0);
    m.recompute_tangents();
    let mut out = NamedShape::default();
    let mat = if large { "#575552 rough 0.86" } else { "#635f59 rough 0.88" };
    push_part(&mut out, &m, if large { "boulder" } else { "stone" }, mat);
    out
}

/// Builds a named procedural plant or stone shape with species, age (`0..=2`), and deterministic `seed`.
pub fn plant_shape(kind: &str, age: u8, seed: u32) -> Option<NamedShape> {
    match kind {
        "pine" => Some(build_pine(age.min(2), seed)),
        "oak" => Some(build_oak(age.min(2), seed)),
        "birch" => Some(build_birch(age.min(2), seed)),
        "bush" => Some(build_bush(seed)),
        "flower" => Some(build_flower(age % 3, seed)),
        "stone" => Some(build_stone(false, seed)),
        "boulder" => Some(build_stone(true, seed)),
        _ => None,
    }
}

/// Parses built-in plant shape names like `plant_pine_1`, `plant_oak_0`, `plant_flower_2`, `plant_stone`.
pub fn plant_by_name(name: &str) -> Option<NamedShape> {
    let rest = name.strip_prefix("plant_")?;
    let (kind, age) = match rest.rsplit_once('_') {
        Some((k, a)) => (k, a.parse::<u8>().ok()?),
        None => (rest, 1),
    };
    let seed = (age as u32).wrapping_mul(0x9E37_79B9) ^ 0x1357_2468;
    plant_shape(kind, age, seed)
}

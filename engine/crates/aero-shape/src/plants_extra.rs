//! Secondary procedural botanical geometry: spruce, palm, dead tree, four distinct bushes,
//! wildflowers, stones/boulders, and the classic `terrain style=simple` foliage look.
use crate::dsl_ext::NamedShape;
use crate::mesh::ShapeMesh;
use crate::plants::{
    add_branch_seg, add_card_cluster, add_leaf_card_uv, add_simple_puff, apply_crown_normals,
    mesh_tangent, perp_basis, push_part, slot_uv, Rng, SLOT_FERN, SLOT_HAZEL, SLOT_JUNIPER,
    SLOT_PALM, SLOT_SPRUCE,
};
use crate::primitives::icosphere;
use aero_math::{cos, sin, Vec2, Vec3, TAU};

/// Tall conical alpine spruce (15-30 m) with densely overlapping drooping needle curtains.
pub fn build_spruce(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x594C_2244);
    let age_k = match age { 0 => 0.64, 1 => 1.0, _ => 1.32 };
    let height = rng.range(18.0, 22.5) * age_k;
    let base_r = 0.36 * age_k;
    let mut wood = ShapeMesh::new();
    let mut outer = ShapeMesh::new();
    let mut inner = ShapeMesh::new();
    let trunk_segs = 8usize;
    let mut p = Vec3::new(0.0, -0.45, 0.0);
    let mut pts = Vec::with_capacity(trunk_segs + 1);
    pts.push(Vec3::ZERO);
    for i in 1..=trunk_segs {
        let t = i as f32 / trunk_segs as f32;
        let next = Vec3::new(rng.range(-0.10, 0.10) * t * age_k, t * height, rng.range(-0.10, 0.10) * t * age_k);
        let r0 = base_r * (1.0 - (i - 1) as f32 / trunk_segs as f32 * 0.88);
        let r1 = base_r * (1.0 - t * 0.92).max(0.04);
        add_branch_seg(&mut wood, p, next, r0, r1, if i <= 2 { 7 } else { 5 });
        p = next;
        pts.push(p);
    }
    let tiers = match age { 0 => 13, 1 => 18, _ => 22 };
    for ti in 0..tiers {
        let u = ti as f32 / (tiers - 1).max(1) as f32;
        let hf = 0.12 + u * 0.84;
        let idx = (hf * trunk_segs as f32).floor() as usize;
        let st = hf * trunk_segs as f32 - idx as f32;
        let origin = pts[idx.min(trunk_segs)].lerp(pts[(idx + 1).min(trunk_segs)], st);
        let reach = (1.0 - u * 0.80) * 4.1 * age_k * rng.range(0.88, 1.14);
        let limbs = if u < 0.58 { 6 } else if u < 0.85 { 5 } else { 4 };
        let base_yaw = ti as f32 * 1.18 + rng.range(0.0, 0.4);
        for k in 0..limbs {
            let yaw = base_yaw + k as f32 / limbs as f32 * TAU + rng.range(-0.22, 0.22);
            let out = Vec3::new(cos(yaw), 0.0, sin(yaw));
            let droop = -0.52 + u * 0.48 + rng.range(-0.08, 0.08);
            let tip = origin + out * reach + Vec3::Y * (droop * reach * 0.48);
            // Keep wood branch inside foliage envelope so naked poles never poke past needle sprays.
            let wood_tip = origin.lerp(tip, 0.68);
            add_branch_seg(&mut wood, origin, wood_tip, 0.075 * (1.0 - u * 0.6) * age_k, 0.018, 4);
            let fwd = (tip - origin).normalize_or(out);
            let side = out.cross(Vec3::Y).normalize_or(Vec3::X);
            let cw = (reach * 0.68).clamp(0.95, 2.25);
            let cl = (reach * 0.72).clamp(1.05, 2.40);
            for (use_inner, t_pos, sway, lift) in [
                (true, 0.08f32, 0.0f32, 0.12f32),
                (true, 0.34f32, -0.28f32, 0.06f32),
                (false, 0.36f32, 0.28f32, 0.06f32),
                (false, 0.60f32, 0.0f32, -0.02f32),
            ] {
                let at = origin.lerp(tip, t_pos) + Vec3::Y * (cl * lift);
                let dir = (fwd + side * sway - Vec3::Y * 0.24).normalize();
                let mesh_dst = if use_inner { &mut inner } else { &mut outer };
                add_leaf_card_uv(mesh_dst, at, dir, Vec3::Y, cw, cl, SLOT_SPRUCE, 0.30);
            }
            let hang = (fwd - Vec3::Y * 0.54).normalize();
            add_leaf_card_uv(&mut outer, origin.lerp(tip, 0.44) + side * (cw * 0.24), hang, side, cw * 0.85, cl * 0.92, SLOT_SPRUCE, 0.24);
            add_leaf_card_uv(&mut outer, origin.lerp(tip, 0.44) - side * (cw * 0.24), hang, side, cw * 0.85, cl * 0.92, SLOT_SPRUCE, 0.24);
        }
    }
    let top = *pts.last().unwrap_or(&Vec3::new(0.0, height, 0.0));
    for i in 0..4 {
        let yaw = i as f32 / 4.0 * TAU;
        let fwd = Vec3::new(cos(yaw) * 0.35, 0.94, sin(yaw) * 0.35).normalize();
        add_leaf_card_uv(&mut outer, top - Vec3::Y * 0.9, fwd, Vec3::new(-sin(yaw), 0.0, cos(yaw)), 0.95 * age_k, 1.9 * age_k, SLOT_SPRUCE, 0.08);
    }
    let center = Vec3::new(0.0, height * 0.46, 0.0);
    apply_crown_normals(&mut inner, center, 0.40);
    apply_crown_normals(&mut outer, center, 0.46);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "bark");
    push_part(&mut out, &inner, "needle_spruce_inner", "#2f4a2e rough 0.92 waxy 0.42");
    push_part(&mut out, &outer, "needle_spruce_outer", "#84a478 rough 0.88 waxy 0.50");
    out
}

/// Coastal/tropical palm with ringed curving trunk and radiating arched pinnate fronds.
pub fn build_palm(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xFA1E_8811);
    let age_k = match age { 0 => 0.64, 1 => 1.0, _ => 1.28 };
    let height = rng.range(7.5, 10.5) * age_k;
    let lean_ang = rng.range(0.0, TAU);
    let lean_mag = rng.range(0.65, 1.55) * age_k;
    let mut wood = ShapeMesh::new();
    let mut fronds = ShapeMesh::new();
    let segs = 10usize;
    let mut p = Vec3::new(0.0, -0.35, 0.0);
    for i in 1..=segs {
        let t = i as f32 / segs as f32;
        let curve = sin(t * std::f32::consts::FRAC_PI_2);
        let next = Vec3::new(cos(lean_ang) * lean_mag * curve, t * height, sin(lean_ang) * lean_mag * curve);
        let flare = if i == 1 { 1.48 } else { 1.0 };
        let r0 = 0.23 * age_k * (1.0 - (i - 1) as f32 / segs as f32 * 0.42) * flare;
        let r1 = 0.23 * age_k * (1.0 - t * 0.46);
        add_branch_seg(&mut wood, p, next, r0, r1, 7);
        p = next;
    }
    let count = match age { 0 => 8, 1 => 11, _ => 13 };
    for i in 0..count {
        let yaw = i as f32 / count as f32 * TAU + rng.range(-0.18, 0.18);
        let ring = if i % 3 == 0 { 0.56 } else if i % 3 == 1 { 0.18 } else { -0.14 };
        let fwd = Vec3::new(cos(yaw), ring, sin(yaw)).normalize();
        let len = rng.range(2.9, 3.8) * age_k;
        let w = rng.range(1.25, 1.65) * age_k;
        let side = Vec3::new(-sin(yaw), 0.0, cos(yaw));
        add_arched_frond(&mut fronds, p, fwd, side, w, len, 0.42, SLOT_PALM);
    }
    apply_crown_normals(&mut fronds, p - Vec3::Y * 0.6, 0.42);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "bark");
    push_part(&mut out, &fronds, "frond_palm", "#d8e5c0 rough 0.56 waxy 0.62");
    out
}

/// Weathered leafless snag with gnarled twisting dead limbs for alpine timberlines and dry terrain.
pub fn build_dead(age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xDEAD_BEEF);
    let age_k = match age { 0 => 0.65, 1 => 1.0, _ => 1.28 };
    let mut wood = ShapeMesh::new();
    fn grow_snag(w: &mut ShapeMesh, p: Vec3, d: Vec3, len: f32, r: f32, depth: u32, rng: &mut Rng) {
        let segs = if depth >= 2 { 3 } else { 2 };
        let mut cur = p;
        let mut dir = d.normalize_or(Vec3::Y);
        let mut rad = r;
        let sl = len / segs as f32;
        for _ in 0..segs {
            let next_r = rad * 0.72;
            let twist = Vec3::new(rng.range(-0.26, 0.26), rng.range(-0.04, 0.22), rng.range(-0.26, 0.26));
            let next_d = (dir + twist).normalize_or(Vec3::Y);
            let next_p = cur + next_d * sl;
            add_branch_seg(w, cur, next_p, rad, next_r.max(0.015), if depth >= 2 { 7 } else { 4 });
            cur = next_p;
            dir = next_d;
            rad = next_r;
        }
        if depth == 0 {
            return;
        }
        let kids = if depth >= 2 { 3 } else { 2 };
        let (u, v) = perp_basis(dir);
        let byaw = rng.range(0.0, TAU);
        for k in 0..kids {
            let yaw = byaw + k as f32 / kids as f32 * TAU + rng.range(-0.5, 0.5);
            let kd = (dir * 0.65 + (u * cos(yaw) + v * sin(yaw)) * rng.range(0.55, 1.05) + Vec3::Y * 0.15).normalize();
            grow_snag(w, cur, kd, len * rng.range(0.55, 0.80), (rad * 0.68).max(0.018), depth - 1, rng);
        }
    }
    grow_snag(&mut wood, Vec3::new(0.0, -0.35, 0.0), Vec3::new(rng.range(-0.08, 0.08), 1.0, rng.range(-0.08, 0.08)), rng.range(3.6, 5.2) * age_k, 0.38 * age_k, 2, &mut rng);
    let mut out = NamedShape::default();
    push_part(&mut out, &wood, "trunk", "#6b6359 rough 0.90");
    out
}

fn add_arched_frond(mesh: &mut ShapeMesh, base: Vec3, fwd: Vec3, side: Vec3, w: f32, len: f32, droop: f32, slot: usize) {
    let segs = 3usize;
    let up = side.cross(fwd).normalize_or(Vec3::Y);
    let v_base = mesh.positions.len() as u32;
    for s in 0..=segs {
        let t = s as f32 / segs as f32;
        let spine = base + fwd * (t * len) - Vec3::Y * (t * t * len * droop);
        let hw = w * 0.5 * (0.65 + 0.35 * sin(t * std::f32::consts::PI));
        let l = spine - side * hw + up * (hw * 0.18);
        let r = spine + side * hw + up * (hw * 0.18);
        for (p, u) in [(l, 0.04f32), (r, 0.96)] {
            mesh.positions.push(p);
            mesh.normals.push(up);
            mesh.tangents.push(mesh_tangent(side));
            mesh.uvs.push(slot_uv(slot, u, t));
        }
    }
    for s in 0..segs as u32 {
        let i = v_base + s * 2;
        mesh.indices.extend_from_slice(&[i, i + 2, i + 1, i + 1, i + 2, i + 3]);
        mesh.indices.extend_from_slice(&[i, i + 1, i + 2, i + 1, i + 3, i + 2]);
    }
}

/// Builds one of four distinct bushes (`hazel`, `fern`, `juniper`, `dry`).
pub fn build_bush_variant(variant: &str, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0xB05B_9001);
    let mut wood = ShapeMesh::new();
    let mut leaves = ShapeMesh::new();
    let mut out = NamedShape::default();
    match variant {
        "fern" => {
            let count = 9;
            for i in 0..count {
                let yaw = i as f32 / count as f32 * TAU + rng.range(-0.22, 0.22);
                let pitch = rng.range(0.28, 0.85);
                let fwd = Vec3::new(cos(yaw) * cos(pitch), sin(pitch), sin(yaw) * cos(pitch));
                let side = Vec3::new(-sin(yaw), 0.0, cos(yaw));
                add_arched_frond(&mut leaves, Vec3::new(0.0, 0.02, 0.0), fwd, side, rng.range(0.55, 0.82), rng.range(0.95, 1.45), 0.45, SLOT_FERN);
            }
            apply_crown_normals(&mut leaves, Vec3::new(0.0, 0.25, 0.0), 0.55);
            push_part(&mut out, &leaves, "bush_fern", "#e4f2d6 rough 0.78 waxy 0.64");
        }
        "juniper" => {
            for i in 0..5 {
                let yaw = i as f32 / 5.0 * TAU + rng.range(-0.3, 0.3);
                let tip = Vec3::new(cos(yaw) * rng.range(0.55, 0.88), rng.range(0.32, 0.62), sin(yaw) * rng.range(0.55, 0.88));
                add_branch_seg(&mut wood, Vec3::new(0.0, -0.08, 0.0), tip, 0.045, 0.015, 4);
                add_card_cluster(&mut leaves, tip, 0.68, 4, SLOT_JUNIPER, &mut rng);
            }
            apply_crown_normals(&mut leaves, Vec3::new(0.0, 0.25, 0.0), 0.45);
            push_part(&mut out, &wood, "stems", "bark");
            push_part(&mut out, &leaves, "bush_juniper", "#9eb89c rough 0.78 waxy 0.45");
        }
        "dry" => {
            for i in 0..6 {
                let yaw = i as f32 / 6.0 * TAU + rng.range(-0.35, 0.35);
                let tip = Vec3::new(cos(yaw) * rng.range(0.42, 0.78), rng.range(0.48, 0.92), sin(yaw) * rng.range(0.42, 0.78));
                add_branch_seg(&mut wood, Vec3::new(0.0, -0.08, 0.0), tip, 0.04, 0.012, 4);
                add_card_cluster(&mut leaves, tip, 0.58, 3, SLOT_JUNIPER, &mut rng);
            }
            apply_crown_normals(&mut leaves, Vec3::new(0.0, 0.32, 0.0), 0.40);
            push_part(&mut out, &wood, "stems", "#7a6856 rough 0.90");
            push_part(&mut out, &leaves, "bush_dry", "#cbb88d rough 0.84 waxy 0.38");
        }
        _ => {
            // Hazel broadleaf shrub with woody stems and dense leafy card sprays.
            for i in 0..5 {
                let yaw = i as f32 / 5.0 * TAU + rng.range(-0.3, 0.3);
                let tip = Vec3::new(cos(yaw) * rng.range(0.48, 0.76), rng.range(0.55, 0.92), sin(yaw) * rng.range(0.48, 0.76));
                add_branch_seg(&mut wood, Vec3::new(0.0, -0.08, 0.0), tip, 0.042, 0.014, 4);
                add_card_cluster(&mut leaves, tip, 0.86, 5, SLOT_HAZEL, &mut rng);
            }
            add_card_cluster(&mut leaves, Vec3::new(0.0, 0.65, 0.0), 0.82, 4, SLOT_HAZEL, &mut rng);
            apply_crown_normals(&mut leaves, Vec3::new(0.0, 0.40, 0.0), 0.42);
            push_part(&mut out, &wood, "stems", "bark");
            push_part(&mut out, &leaves, "bush_hazel", "#e2f0ce rough 0.82 waxy 0.58");
        }
    }
    out
}

pub fn build_flower(variant: u8, seed: u32) -> NamedShape {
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
            add_petal(&mut petals, top, fwd, 0.095, 0.13);
        }
    }
    let mut out = NamedShape::default();
    push_part(&mut out, &stems, "stems", "grass");
    push_part(&mut out, &petals, "petals", mat);
    out
}

fn add_petal(mesh: &mut ShapeMesh, center: Vec3, fwd: Vec3, w: f32, len: f32) {
    let right = fwd.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = right.cross(fwd).normalize_or(Vec3::Y);
    let tip = center + fwd * len - up * (len * 0.14);
    let left = center + fwd * (len * 0.46) - right * (w * 0.5) + up * (len * 0.06);
    let rt = center + fwd * (len * 0.46) + right * (w * 0.5) + up * (len * 0.06);
    let n = (left - center).cross(rt - center).normalize_or(up);
    let b = mesh.positions.len() as u32;
    for (p, uv) in [(center, Vec2::new(0.5, 0.0)), (left, Vec2::new(0.0, 0.5)), (tip, Vec2::new(0.5, 1.0)), (rt, Vec2::new(1.0, 0.5))] {
        mesh.positions.push(p);
        mesh.normals.push(n);
        mesh.tangents.push(mesh_tangent(right));
        mesh.uvs.push(uv);
    }
    mesh.indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3, b, b + 2, b + 1, b, b + 3, b + 2]);
}

pub fn build_stone(large: bool, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x570E_8888);
    let sx = rng.range(0.88, 1.38) * if large { 2.20 } else { 0.56 };
    let sy = rng.range(0.58, 0.92) * if large { 1.48 } else { 0.42 };
    let sz = rng.range(0.84, 1.32) * if large { 1.98 } else { 0.52 };
    let (p1, p2, p3) = (rng.range(0.0, TAU), rng.range(0.0, TAU), rng.range(0.0, TAU));
    let mut m = icosphere(1.0, 2);
    // Cleave rock against random fracture half-spaces so broken stones show sharp flat planar faces.
    let mut planes = [(Vec3::Y, 0.85f32); 7];
    for pl in &mut planes {
        let yaw = rng.range(0.0, TAU);
        let pitch = rng.range(-0.65, 1.15);
        let cp = aero_math::cos(pitch);
        pl.0 = Vec3::new(aero_math::cos(yaw) * cp, aero_math::sin(pitch), aero_math::sin(yaw) * cp).normalize();
        pl.1 = rng.range(0.62, 0.94);
    }
    for p in &mut m.positions {
        let mut d = p.normalize_or(Vec3::Y);
        for &(pn, pd) in &planes {
            let dot = d.dot(pn);
            if dot > pd {
                d -= pn * (dot - pd) * 0.92;
            }
        }
        let n1 = sin(d.x * 3.1 + p1) * aero_math::cos(d.z * 2.8 + p2) * 0.08;
        let bed = sin(d.y * 4.4 + p3) * 0.05;
        let k = (1.0 + n1 + bed).clamp(0.65, 1.25);
        let base_w = if d.y < 0.0 { 1.0 + (-d.y) * 0.22 } else { 1.0 - d.y * 0.14 };
        let y_flat = if d.y < -0.35 { d.y * 0.72 - 0.10 } else { d.y };
        *p = Vec3::new(d.x * k * sx * base_w, y_flat * k * sy, d.z * k * sz * base_w);
    }
    m.recompute_normals_crease(0.42);
    m.apply_box_uvs(1.0);
    m.recompute_tangents();
    let mut out = NamedShape::default();
    // Neutral albedo lets `aero-render` tint stones to match biome rock (sandstone/granite/basalt).
    push_part(
        &mut out,
        &m,
        if large { "boulder" } else { "stone" },
        if large { "#b4b0aa rough 0.88" } else { "#c0bcb5 rough 0.90" },
    );
    out
}

/// Classic simplified low-poly tree/bush geometry kept for `terrain style=simple`.
pub fn build_simple_plant(kind: &str, age: u8, seed: u32) -> NamedShape {
    let mut rng = Rng(seed ^ 0x5110_1234);
    let age_k = match age { 0 => 0.62, 1 => 1.0, _ => 1.3 };
    let mut wood = ShapeMesh::new();
    let mut crown = ShapeMesh::new();
    let mut out = NamedShape::default();
    match kind {
        "pine" | "spruce" => {
            let h = 9.0 * age_k;
            add_branch_seg(&mut wood, Vec3::new(0.0, -0.3, 0.0), Vec3::new(0.0, h * 0.85, 0.0), 0.24 * age_k, 0.05, 6);
            for i in 0..4 {
                let y = h * (0.28 + i as f32 * 0.18);
                let r = (2.1 - i as f32 * 0.42) * age_k;
                add_simple_puff(&mut crown, Vec3::new(0.0, y, 0.0), r, 0.62, &mut rng);
            }
            push_part(&mut out, &wood, "trunk", "bark");
            push_part(&mut out, &crown, "canopy", "#1d421a rough 0.78 waxy 0.45");
        }
        "dead" => return build_dead(age, seed),
        "bush" | "bush_hazel" | "bush_fern" | "bush_juniper" | "bush_dry" => {
            add_simple_puff(&mut crown, Vec3::new(0.0, 0.45, 0.0), 0.68, 0.75, &mut rng);
            push_part(&mut out, &crown, "foliage", "#2e591c rough 0.72 waxy 0.50");
        }
        _ => {
            let h = 3.8 * age_k;
            add_branch_seg(&mut wood, Vec3::new(0.0, -0.3, 0.0), Vec3::new(0.0, h, 0.0), 0.28 * age_k, 0.16 * age_k, 6);
            add_simple_puff(&mut crown, Vec3::new(0.0, h + 1.2 * age_k, 0.0), 2.3 * age_k, 0.82, &mut rng);
            push_part(&mut out, &wood, "trunk", if kind == "birch" { "#cfc9be rough 0.85" } else { "bark" });
            let mat = if kind == "birch" { "#658f24 rough 0.62 waxy 0.60" } else { "#35611b rough 0.66 waxy 0.58" };
            push_part(&mut out, &crown, "canopy", mat);
        }
    }
    out
}

//! Architectural and rotational procedural primitives: stairs, arch, rounded panel, lathe.
use crate::mesh::ShapeMesh;
use crate::primitives::{
    connect_pole_bottom, connect_pole_top, connect_rings, extrude_polygon, finalize, push_ring,
};
use aero_math::{cos, sin, Vec2, Vec3, PI};

/// Closed monolithic staircase extruded along X (`width` wide, `height` tall, `depth` deep).
pub fn stairs(width: f32, height: f32, depth: f32, steps: usize) -> ShapeMesh {
    let w = width.abs().max(0.05);
    let h = height.abs().max(0.05);
    let d = depth.abs().max(0.05);
    let n = steps.clamp(1, 128);
    let mut prof = Vec::with_capacity(n * 2 + 2);
    prof.push(Vec2::new(-d * 0.5, -h * 0.5));
    prof.push(Vec2::new(d * 0.5, -h * 0.5));
    for i in (0..n).rev() {
        let y_top = -h * 0.5 + h * ((i + 1) as f32 / n as f32);
        let x_front = -d * 0.5 + d * (i as f32 / n as f32);
        let x_back = -d * 0.5 + d * ((i + 1) as f32 / n as f32);
        prof.push(Vec2::new(x_back, y_top));
        prof.push(Vec2::new(x_front, y_top));
    }
    let mut m = extrude_polygon(&prof, &[], w);
    m.transform(&aero_math::Affine {
        position: Vec3::ZERO,
        rotation: aero_math::Quat::from_axis_angle(Vec3::Y, PI * 0.5),
        scale: Vec3::ONE,
    });
    finalize(m, Some(0.5), 1.0)
}

/// Two rails along Y and rungs between them, `gap` from one to the next, the first so high above the lower end.
pub fn ladder(width: f32, height: f32, gap: f32) -> ShapeMesh {
    let (w, h, gap) = (width.abs().max(0.1), height.abs().max(0.1), gap.abs().max(0.08));
    let mut m = ShapeMesh::new();
    for side in [-0.5, 0.5] {
        let mut rail = crate::beveled_box(Vec3::new(0.0175, h * 0.5, 0.035), 0.006, 1);
        rail.transform(&aero_math::Affine { position: Vec3::X * (side * (w - 0.035)), ..aero_math::Affine::IDENTITY });
        m.merge(&rail);
    }
    let along = aero_math::Quat::from_axis_angle(Vec3::Z, PI * 0.5);
    for k in 1..=rungs(h, gap) {
        let mut rung = crate::cylinder(0.016, w - 0.05, 10);
        rung.transform(&aero_math::Affine { position: Vec3::Y * (k as f32 * gap - h * 0.5), rotation: along, scale: Vec3::ONE });
        m.merge(&rung);
    }
    m
}

/// How many rungs a ladder has.
pub fn rungs(height: f32, gap: f32) -> usize {
    (((height - 0.05) / gap.max(0.08)) as usize).clamp(1, 400)
}

/// Closed stone arch spanning `width`, total height `height`, Z thickness `depth`, pillar `thickness`.
pub fn arch(width: f32, height: f32, depth: f32, thickness: f32, segs: usize) -> ShapeMesh {
    let hw = width.abs().max(0.1) * 0.5;
    let hh = height.abs().max(0.1) * 0.5;
    let t = thickness.abs().max(0.02).min(hw * 0.85).min(height.abs() * 0.6);
    let r_in = (hw - t).max(0.02);
    let spring_y = (hh - hw).max(-hh + 0.05);
    let ns = segs.clamp(6, 64);
    let mut prof = Vec::with_capacity(ns * 2 + 6);
    prof.push(Vec2::new(hw, -hh));
    for i in 0..=ns {
        let a = PI * (i as f32 / ns as f32);
        prof.push(Vec2::new(hw * cos(a), spring_y + (hh - spring_y) * sin(a)));
    }
    prof.push(Vec2::new(-hw, -hh));
    prof.push(Vec2::new(-r_in, -hh));
    for i in (0..=ns).rev() {
        let a = PI * (i as f32 / ns as f32);
        prof.push(Vec2::new(r_in * cos(a), spring_y + (hh - spring_y - t).max(0.02) * sin(a)));
    }
    prof.push(Vec2::new(r_in, -hh));
    extrude_polygon(&prof, &[], depth)
}

/// Rounded rectangular panel centered at origin extruded along Z.
pub fn rounded_panel(
    width: f32,
    height: f32,
    thickness: f32,
    corner_r: f32,
    corner_segs: usize,
) -> ShapeMesh {
    let hw = width.abs().max(0.01) * 0.5;
    let hh = height.abs().max(0.01) * 0.5;
    let r = corner_r.abs().min(hw * 0.99).min(hh * 0.99);
    let cs = corner_segs.clamp(1, 32);
    let mut prof = Vec::with_capacity(4 * (cs + 1));
    let centers = [
        (hw - r, hh - r, 0.0),
        (-(hw - r), hh - r, PI * 0.5),
        (-(hw - r), -(hh - r), PI),
        (hw - r, -(hh - r), PI * 1.5),
    ];
    for (cx, cy, start) in centers {
        for i in 0..=cs {
            let a = start + (PI * 0.5) * (i as f32 / cs as f32);
            prof.push(Vec2::new(cx + r * cos(a), cy + r * sin(a)));
        }
    }
    extrude_polygon(&prof, &[], thickness)
}

/// Revolves a 2D `(radius, y)` profile around the Y axis.
pub fn lathe(profile: &[Vec2], segs: usize, cap_ends: bool) -> ShapeMesh {
    if profile.len() < 2 {
        return ShapeMesh::new();
    }
    let ns = segs.clamp(3, 128);
    let mut m = ShapeMesh::new();
    let mut rings: Vec<(bool, u32)> = Vec::with_capacity(profile.len());
    for &p in profile {
        let r = p.x.max(0.0);
        if r < 1e-5 {
            let id = m.positions.len() as u32;
            m.positions.push(Vec3::new(0.0, p.y, 0.0));
            rings.push((true, id));
        } else {
            rings.push((false, push_ring(&mut m, p.y, r, ns)));
        }
    }
    for w in rings.windows(2) {
        match (w[0], w[1]) {
            ((true, p0), (false, r1)) => connect_pole_bottom(&mut m, p0, r1, ns),
            ((false, r0), (true, p1)) => connect_pole_top(&mut m, r0, p1, ns),
            ((false, r0), (false, r1)) => connect_rings(&mut m, r0, r1, ns),
            ((true, _), (true, _)) => {}
        }
    }
    if cap_ends {
        if let Some(&(false, r0)) = rings.first() {
            let c = m.positions.len() as u32;
            m.positions.push(Vec3::new(0.0, profile[0].y, 0.0));
            connect_pole_bottom(&mut m, c, r0, ns);
        }
        if let Some(&(false, r1)) = rings.last() {
            let c = m.positions.len() as u32;
            m.positions.push(Vec3::new(0.0, profile.last().unwrap().y, 0.0));
            connect_pole_top(&mut m, r1, c, ns);
        }
    }
    finalize(m, Some(0.8), 1.0)
}

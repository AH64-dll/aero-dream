//! Second 30 procedural example objects completing the 60-shape catalog (closed, outward normals).
use crate::dsl_ext::{prism, wedge, NamedShape};
use crate::examples_60::{add_part, add_part_xf, from_dsl};
use crate::primitives::{
    beveled_box, capsule, cone, cylinder, extrude_polygon, icosphere, torus, tube_along_spline,
};
use crate::primitives_ext::{arch, lathe, rounded_panel};
use crate::spline::{Spline, SplineKind};
use aero_math::{cos, sin, Affine, Quat, Vec2, Vec3, TAU};

pub fn make_second_30() -> Vec<(&'static str, NamedShape)> {
    vec![
        ("lantern", lantern()),
        ("torch", torch()),
        ("signpost", signpost()),
        ("pillar", pillar()),
        ("pedestal", pedestal()),
        ("fountain", fountain()),
        ("well", well()),
        ("cart", cart()),
        ("boat", boat()),
        ("cannon", cannon()),
        ("axe", axe()),
        ("spear", spear()),
        ("bow", bow()),
        ("key", key_shape()),
        ("gear", gear()),
        ("pipe_bend", pipe_bend()),
        ("valve", valve()),
        ("bollard", bollard()),
        ("planter", planter()),
        ("tent", tent()),
        ("gravestone", gravestone()),
        ("altar", altar()),
        ("throne", throne()),
        ("ladder", ladder()),
        ("chimney", chimney()),
        ("ramp", from_dsl("wedge 1.0 0.7 0.9 mat stone")),
        ("balcony", balcony()),
        ("dome", dome()),
        ("obelisk", obelisk()),
        ("open_crate", open_crate()),
    ]
}

fn lantern() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.16, 0.06, 8), "base", "iron", Vec3::new(0.0, -0.24, 0.0));
    add_part(&mut s, &icosphere(0.12, 1), "flame", "glass_warm", Vec3::new(0.0, -0.02, 0.0));
    add_part(&mut s, &cone(0.19, 0.14, 8), "cap", "iron", Vec3::new(0.0, 0.20, 0.0));
    add_part(&mut s, &torus(0.07, 0.015, 14, 6), "ring", "iron", Vec3::new(0.0, 0.30, 0.0));
    s
}

fn torch() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.04, 0.78, 10), "shaft", "wood", Vec3::new(0.0, -0.10, 0.0));
    add_part(&mut s, &cone(0.11, 0.18, 10), "cup", "iron", Vec3::new(0.0, 0.32, 0.0));
    add_part(&mut s, &icosphere(0.09, 1), "fire", "glass_warm", Vec3::new(0.0, 0.44, 0.0));
    s
}

fn signpost() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.045, 1.15, 10), "post", "wood", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.32, 0.10, 0.025), 0.01, 1), "board", "wood_dark", Vec3::new(0.16, 0.34, 0.0));
    add_part(&mut s, &wedge(0.14, 0.18, 0.04), "arrow", "wood_dark", Vec3::new(0.52, 0.34, 0.0));
    s
}

fn pillar() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.26, 0.08, 0.26), 0.015, 1), "base", "stone", Vec3::new(0.0, -0.54, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.18, 0.48, 0.18), 0.01, 1), "core", "stone", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.26, 0.08, 0.26), 0.015, 1), "top", "stone", Vec3::new(0.0, 0.54, 0.0));
    s
}

fn pedestal() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.36, 0.08, 0.36), 0.02, 1), "step1", "stone", Vec3::new(0.0, -0.34, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.24, 0.24, 0.24), 0.015, 1), "die", "stone", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.32, 0.07, 0.32), 0.02, 1), "cap", "stone", Vec3::new(0.0, 0.28, 0.0));
    s
}

fn fountain() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &torus(0.46, 0.09, 20, 8), "rim", "stone", Vec3::new(0.0, -0.22, 0.0));
    add_part(&mut s, &cylinder(0.44, 0.10, 18), "basin", "stone", Vec3::new(0.0, -0.28, 0.0));
    add_part(&mut s, &cylinder(0.10, 0.56, 12), "spout", "stone", Vec3::new(0.0, 0.02, 0.0));
    add_part(&mut s, &cylinder(0.24, 0.06, 14), "bowl", "stone", Vec3::new(0.0, 0.28, 0.0));
    s
}

fn well() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &torus(0.38, 0.08, 18, 8), "wall_hi", "stone", Vec3::new(0.0, -0.10, 0.0));
    add_part(&mut s, &cylinder(0.38, 0.36, 16), "wall_lo", "stone", Vec3::new(0.0, -0.28, 0.0));
    let post = cylinder(0.035, 0.72, 8);
    add_part(&mut s, &post, "post_l", "wood", Vec3::new(-0.38, 0.18, 0.0));
    add_part(&mut s, &post, "post_r", "wood", Vec3::new(0.38, 0.18, 0.0));
    let roof = [Vec2::new(-0.50, 0.0), Vec2::new(0.50, 0.0), Vec2::new(0.0, 0.32)];
    add_part(&mut s, &extrude_polygon(&roof, &[], 0.65), "roof", "roof", Vec3::new(0.0, 0.50, 0.0));
    s
}

fn cart() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.50, 0.16, 0.32), 0.015, 1), "bed", "wood", Vec3::new(0.0, 0.02, 0.0));
    let wh = torus(0.18, 0.04, 16, 8);
    let wr = Quat::from_axis_angle(Vec3::X, TAU * 0.25);
    for (name, p) in [
        ("w_fl", Vec3::new(-0.34, -0.14, 0.36)),
        ("w_fr", Vec3::new(0.34, -0.14, 0.36)),
        ("w_bl", Vec3::new(-0.34, -0.14, -0.36)),
        ("w_br", Vec3::new(0.34, -0.14, -0.36)),
    ] {
        add_part_xf(&mut s, &wh, name, "wood_dark", Affine { position: p, rotation: wr, scale: Vec3::ONE });
    }
    add_part(&mut s, &beveled_box(Vec3::new(0.32, 0.025, 0.03), 0.008, 1), "tongue", "wood", Vec3::new(0.76, -0.02, 0.0));
    s
}

fn boat() -> NamedShape {
    let prof = [
        Vec2::new(-0.58, 0.16), Vec2::new(-0.42, -0.18),
        Vec2::new(0.42, -0.18), Vec2::new(0.58, 0.16),
    ];
    let mut s = NamedShape::default();
    add_part(&mut s, &extrude_polygon(&prof, &[], 0.54), "hull", "wood", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.06, 0.03, 0.28), 0.008, 1), "seat", "wood_dark", Vec3::new(0.0, 0.08, 0.0));
    s
}

fn cannon() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.32, 0.12, 0.22), 0.015, 1), "carriage", "wood", Vec3::new(0.0, -0.14, 0.0));
    let brl = lathe(&[Vec2::new(0.11, -0.45), Vec2::new(0.09, 0.45), Vec2::new(0.11, 0.48)], 14, true);
    add_part_xf(&mut s, &brl, "barrel", "iron", Affine { position: Vec3::new(0.08, 0.06, 0.0), rotation: Quat::from_axis_angle(Vec3::Z, -TAU * 0.23), scale: Vec3::ONE });
    let wh = cylinder(0.16, 0.06, 12);
    for (x, z) in [(-0.18, 0.25), (-0.18, -0.25), (0.18, 0.25), (0.18, -0.25)] {
        add_part_xf(&mut s, &wh, "wheel", "wood_dark", Affine { position: Vec3::new(x, -0.22, z), rotation: Quat::from_axis_angle(Vec3::X, TAU * 0.25), scale: Vec3::ONE });
    }
    s
}

fn axe() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.03, 0.92, 10), "shaft", "wood", Vec3::new(0.0, -0.08, 0.0));
    add_part(&mut s, &wedge(0.32, 0.24, 0.06), "blade", "steel", Vec3::new(0.16, 0.26, 0.0));
    s
}

fn spear() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.024, 1.15, 8), "shaft", "wood", Vec3::new(0.0, -0.12, 0.0));
    add_part(&mut s, &cone(0.065, 0.26, 4), "tip", "steel", Vec3::new(0.0, 0.56, 0.0));
    s
}

fn bow() -> NamedShape {
    let sp = Spline::new(
        SplineKind::CatmullRom,
        vec![Vec3::new(-0.08, -0.58, 0.0), Vec3::new(0.24, -0.24, 0.0), Vec3::new(0.28, 0.0, 0.0), Vec3::new(0.24, 0.24, 0.0), Vec3::new(-0.08, 0.58, 0.0)],
        false,
        10,
    );
    let mut s = NamedShape::default();
    add_part(&mut s, &tube_along_spline(&sp, 0.032, 8, 20, true), "limb", "wood", Vec3::ZERO);
    add_part(&mut s, &cylinder(0.008, 1.12, 6), "string", "cloth", Vec3::new(-0.08, 0.0, 0.0));
    s
}

fn key_shape() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &torus(0.16, 0.04, 16, 8), "bow", "brass", Vec3::new(0.0, 0.34, 0.0));
    add_part(&mut s, &cylinder(0.032, 0.62, 10), "shaft", "brass", Vec3::new(0.0, -0.10, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.10, 0.04, 0.025), 0.008, 1), "tooth1", "brass", Vec3::new(0.09, -0.28, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.08, 0.04, 0.025), 0.008, 1), "tooth2", "brass", Vec3::new(0.07, -0.39, 0.0));
    s
}

fn gear() -> NamedShape {
    let mut s = NamedShape::default();
    let outer: Vec<Vec2> = (0..16)
        .map(|i| {
            let a = TAU * i as f32 / 16.0;
            let r = if i % 2 == 0 { 0.48 } else { 0.36 };
            Vec2::new(r * cos(a), r * sin(a))
        })
        .collect();
    let hole: Vec<Vec2> = (0..12)
        .map(|i| { let a = TAU * i as f32 / 12.0; Vec2::new(0.14 * cos(a), 0.14 * sin(a)) })
        .collect();
    add_part(&mut s, &extrude_polygon(&outer, &[&hole], 0.14), "cog", "steel", Vec3::ZERO);
    s
}

fn pipe_bend() -> NamedShape {
    let sp = Spline::new(
        SplineKind::CubicBezier,
        vec![Vec3::new(-0.42, -0.36, 0.0), Vec3::new(-0.42, 0.30, 0.0), Vec3::new(0.10, 0.36, 0.0), Vec3::new(0.45, 0.36, 0.0)],
        false,
        16,
    );
    let mut s = NamedShape::default();
    add_part(&mut s, &tube_along_spline(&sp, 0.11, 12, 20, true), "pipe", "iron", Vec3::ZERO);
    s
}

fn valve() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.08, 0.56, 12), "stem", "steel", Vec3::new(0.0, -0.06, 0.0));
    add_part(&mut s, &torus(0.32, 0.045, 18, 8), "wheel", "red_paint", Vec3::new(0.0, 0.24, 0.0));
    let bar = beveled_box(Vec3::new(0.30, 0.025, 0.025), 0.008, 1);
    add_part(&mut s, &bar, "spoke1", "red_paint", Vec3::new(0.0, 0.24, 0.0));
    add_part_xf(&mut s, &bar, "spoke2", "red_paint", Affine { position: Vec3::new(0.0, 0.24, 0.0), rotation: Quat::from_axis_angle(Vec3::Y, TAU * 0.25), scale: Vec3::ONE });
    s
}

fn bollard() -> NamedShape {
    let prof = [Vec2::new(0.19, -0.46), Vec2::new(0.14, 0.20), Vec2::new(0.17, 0.32), Vec2::new(0.0, 0.44)];
    let mut s = NamedShape::default();
    add_part(&mut s, &lathe(&prof, 14, true), "post", "iron", Vec3::ZERO);
    s
}

fn planter() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.36, 0.22, 0.36), 0.02, 1), "box", "stone", Vec3::new(0.0, -0.14, 0.0));
    add_part(&mut s, &icosphere(0.28, 1), "bush", "leaf", Vec3::new(0.0, 0.20, 0.0));
    s
}

fn tent() -> NamedShape {
    let prof = [Vec2::new(-0.56, -0.34), Vec2::new(0.56, -0.34), Vec2::new(0.0, 0.40)];
    let mut s = NamedShape::default();
    add_part(&mut s, &extrude_polygon(&prof, &[], 0.96), "canvas", "cloth", Vec3::ZERO);
    s
}

fn gravestone() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.34, 0.08, 0.16), 0.015, 1), "base", "stone", Vec3::new(0.0, -0.38, 0.0));
    add_part(&mut s, &rounded_panel(0.52, 0.72, 0.12, 0.24, 6), "slab", "stone", Vec3::new(0.0, 0.02, 0.0));
    s
}

fn altar() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.58, 0.07, 0.38), 0.015, 1), "step", "stone", Vec3::new(0.0, -0.28, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.42, 0.20, 0.24), 0.01, 1), "block", "stone", Vec3::new(0.0, -0.02, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.54, 0.06, 0.34), 0.015, 1), "slab", "stone", Vec3::new(0.0, 0.22, 0.0));
    s
}

fn throne() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.34, 0.22, 0.30), 0.02, 1), "base", "wood_dark", Vec3::new(0.0, -0.26, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.30, 0.50, 0.06), 0.02, 1), "back", "wood_dark", Vec3::new(0.0, 0.14, -0.26));
    add_part(&mut s, &beveled_box(Vec3::new(0.06, 0.28, 0.28), 0.015, 1), "arm_l", "brass", Vec3::new(-0.30, -0.04, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.06, 0.28, 0.28), 0.015, 1), "arm_r", "brass", Vec3::new(0.30, -0.04, 0.0));
    s
}

fn ladder() -> NamedShape {
    let mut s = NamedShape::default();
    let rail = cylinder(0.03, 1.24, 8);
    add_part(&mut s, &rail, "rail_l", "wood", Vec3::new(-0.22, 0.0, 0.0));
    add_part(&mut s, &rail, "rail_r", "wood", Vec3::new(0.22, 0.0, 0.0));
    let rung = beveled_box(Vec3::new(0.22, 0.022, 0.022), 0.006, 1);
    for i in 0..5 {
        add_part(&mut s, &rung, "rung", "wood", Vec3::new(0.0, -0.44 + i as f32 * 0.22, 0.0));
    }
    s
}

fn chimney() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.24, 0.56, 0.24), 0.015, 1), "stack", "brick", Vec3::new(0.0, -0.04, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.29, 0.06, 0.29), 0.015, 1), "crown", "stone", Vec3::new(0.0, 0.52, 0.0));
    s
}

fn balcony() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.60, 0.05, 0.34), 0.015, 1), "floor", "stone", Vec3::new(0.0, -0.22, 0.0));
    let rail = beveled_box(Vec3::new(0.58, 0.03, 0.03), 0.008, 1);
    add_part(&mut s, &rail, "top_rail", "iron", Vec3::new(0.0, 0.22, 0.30));
    let bar = cylinder(0.016, 0.42, 6);
    for i in -3..=3 {
        add_part(&mut s, &bar, "bar", "iron", Vec3::new(i as f32 * 0.17, 0.0, 0.30));
    }
    s
}

fn dome() -> NamedShape {
    let mut s = NamedShape::default();
    let prof = (0..=8)
        .map(|i| {
            let a = (TAU * 0.25) * i as f32 / 8.0;
            Vec2::new(0.52 * cos(a), -0.14 + 0.52 * sin(a))
        })
        .collect::<Vec<_>>();
    add_part(&mut s, &lathe(&prof, 20, true), "shell", "brass", Vec3::ZERO);
    add_part(&mut s, &cylinder(0.56, 0.10, 20), "drum", "stone", Vec3::new(0.0, -0.20, 0.0));
    s
}

fn obelisk() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.24, 0.10, 0.24), 0.015, 1), "base", "stone", Vec3::new(0.0, -0.56, 0.0));
    add_part(&mut s, &prism(0.155, 0.90, 4), "shaft", "stone", Vec3::new(0.0, -0.07, 0.0));
    add_part(&mut s, &cone(0.16, 0.28, 4), "cap", "brass", Vec3::new(0.0, 0.48, 0.0));
    s
}

fn open_crate() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.36, 0.03, 0.36), 0.01, 1), "floor", "wood", Vec3::new(0.0, -0.26, 0.0));
    let w_x = beveled_box(Vec3::new(0.03, 0.28, 0.36), 0.008, 1);
    let w_z = beveled_box(Vec3::new(0.34, 0.28, 0.03), 0.008, 1);
    add_part(&mut s, &w_x, "w1", "wood", Vec3::new(-0.33, 0.02, 0.0));
    add_part(&mut s, &w_x, "w2", "wood", Vec3::new(0.33, 0.02, 0.0));
    add_part(&mut s, &w_z, "w3", "wood", Vec3::new(0.0, 0.02, -0.33));
    add_part(&mut s, &w_z, "w4", "wood", Vec3::new(0.0, 0.02, 0.33));
    let _ = (arch, capsule);
    s
}

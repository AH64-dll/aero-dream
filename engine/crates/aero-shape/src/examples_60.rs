//! First 30 procedural example objects built via `shape(...)` DSL (closed, outward normals).
use crate::dsl::shape;
use crate::dsl_ext::{prism, wedge, NamedShape, ShapePart};
use crate::mesh::ShapeMesh;
use crate::primitives::{beveled_box, capsule, cone, cylinder, extrude_polygon, icosphere, torus};
use crate::primitives_ext::{arch, lathe, rounded_panel, stairs};
use aero_math::{cos, sin, Affine, Quat, Vec2, Vec3, TAU};
use std::sync::Arc;

pub(crate) fn add_part(out: &mut NamedShape, part: &ShapeMesh, name: &str, mat: &str, at: Vec3) {
    let mut m = part.clone();
    if at != Vec3::ZERO { m.transform(&Affine::at(at)); }
    let tri_start = out.mesh.tri_count();
    let tri_count = m.tri_count();
    out.mesh.merge(&m);
    out.parts.push(ShapePart { name: name.into(), material: mat.into(), tri_start, tri_count });
}

pub(crate) fn add_part_xf(
    out: &mut NamedShape, part: &ShapeMesh, name: &str, mat: &str, aff: Affine,
) {
    let mut m = part.clone();
    m.transform(&aff);
    let tri_start = out.mesh.tri_count();
    let tri_count = m.tri_count();
    out.mesh.merge(&m);
    out.parts.push(ShapePart { name: name.into(), material: mat.into(), tri_start, tri_count });
}

pub(crate) fn from_dsl(expr: &str) -> NamedShape {
    shape(expr).map(|a: Arc<NamedShape>| (*a).clone()).unwrap_or_default()
}

pub fn make_first_30() -> Vec<(&'static str, NamedShape)> {
    vec![
        ("chair", chair()),
        ("table", table()),
        ("barrel", barrel()),
        ("crate", crate_box()),
        ("door", door()),
        ("window", window_frame()),
        ("stairs", from_dsl("stairs 1.0 0.9 1.2 6 mat stone")),
        ("arch", from_dsl("arch 1.4 1.6 0.4 0.25 mat stone")),
        ("column", column()),
        ("bridge", bridge()),
        ("fence", fence()),
        ("lamp", lamp()),
        ("sword", sword()),
        ("tree", tree()),
        ("rock", rock()),
        ("house", house()),
        ("wheel", wheel()),
        ("bottle", bottle()),
        ("shield", shield()),
        ("anvil", anvil()),
        ("hammer", hammer()),
        ("bench", bench()),
        ("stool", stool()),
        ("bed", bed()),
        ("bookshelf", bookshelf()),
        ("chest", chest()),
        ("goblet", goblet()),
        ("bowl", bowl()),
        ("vase", vase()),
        ("pot", pot()),
    ]
}

fn chair() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.24, 0.03, 0.24), 0.015, 2), "seat", "wood", Vec3::new(0.0, 0.02, 0.0));
    let leg = cylinder(0.025, 0.46, 10);
    for (x, z) in [(-0.18, -0.18), (0.18, -0.18), (-0.18, 0.18), (0.18, 0.18)] {
        add_part(&mut s, &leg, "leg", "wood", Vec3::new(x, -0.22, z));
    }
    let post = cylinder(0.022, 0.46, 10);
    add_part(&mut s, &post, "post_l", "wood", Vec3::new(-0.18, 0.26, -0.19));
    add_part(&mut s, &post, "post_r", "wood", Vec3::new(0.18, 0.26, -0.19));
    add_part(&mut s, &beveled_box(Vec3::new(0.22, 0.11, 0.022), 0.01, 2), "back", "wood", Vec3::new(0.0, 0.37, -0.19));
    s
}

fn table() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.62, 0.04, 0.38), 0.02, 2), "top", "wood", Vec3::new(0.0, 0.32, 0.0));
    let leg = beveled_box(Vec3::new(0.04, 0.34, 0.04), 0.01, 1);
    for (x, z) in [(-0.52, -0.28), (0.52, -0.28), (-0.52, 0.28), (0.52, 0.28)] {
        add_part(&mut s, &leg, "leg", "wood", Vec3::new(x, -0.02, z));
    }
    s
}

fn barrel() -> NamedShape {
    let mut s = NamedShape::default();
    let prof = [
        Vec2::new(0.24, -0.45), Vec2::new(0.32, -0.2), Vec2::new(0.35, 0.0),
        Vec2::new(0.32, 0.2), Vec2::new(0.24, 0.45),
    ];
    add_part(&mut s, &lathe(&prof, 18, true), "staves", "wood", Vec3::ZERO);
    let hoop = torus(0.325, 0.02, 18, 8);
    add_part(&mut s, &hoop, "hoop_top", "iron", Vec3::new(0.0, 0.22, 0.0));
    add_part(&mut s, &hoop, "hoop_bot", "iron", Vec3::new(0.0, -0.22, 0.0));
    s
}

fn crate_box() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::splat(0.38), 0.03, 2), "body", "wood", Vec3::ZERO);
    let rail = beveled_box(Vec3::new(0.41, 0.045, 0.41), 0.01, 1);
    add_part(&mut s, &rail, "rim_top", "wood_dark", Vec3::new(0.0, 0.34, 0.0));
    add_part(&mut s, &rail, "rim_bot", "wood_dark", Vec3::new(0.0, -0.34, 0.0));
    s
}

fn door() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.34, 0.65, 0.04), 0.015, 2), "leaf", "wood", Vec3::ZERO);
    let stile = beveled_box(Vec3::new(0.05, 0.70, 0.07), 0.01, 1);
    add_part(&mut s, &stile, "jamb_l", "wood_dark", Vec3::new(-0.37, 0.0, 0.0));
    add_part(&mut s, &stile, "jamb_r", "wood_dark", Vec3::new(0.37, 0.0, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.42, 0.05, 0.07), 0.01, 1), "lintel", "wood_dark", Vec3::new(0.0, 0.68, 0.0));
    add_part(&mut s, &icosphere(0.045, 1), "knob", "brass", Vec3::new(0.24, -0.05, 0.065));
    s
}

fn window_frame() -> NamedShape {
    let outer = [Vec2::new(-0.45, -0.45), Vec2::new(0.45, -0.45), Vec2::new(0.45, 0.45), Vec2::new(-0.45, 0.45)];
    let hole = [Vec2::new(-0.33, -0.33), Vec2::new(0.33, -0.33), Vec2::new(0.33, 0.33), Vec2::new(-0.33, 0.33)];
    let mut s = NamedShape::default();
    add_part(&mut s, &extrude_polygon(&outer, &[&hole], 0.12), "frame", "wood", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.025, 0.35, 0.04), 0.005, 1), "mullion_v", "wood", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.35, 0.025, 0.04), 0.005, 1), "mullion_h", "wood", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.50, 0.04, 0.16), 0.01, 1), "sill", "stone", Vec3::new(0.0, -0.46, 0.03));
    s
}

fn column() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.28, 0.06, 0.28), 0.015, 1), "plinth", "stone", Vec3::new(0.0, -0.58, 0.0));
    add_part(&mut s, &prism(0.18, 1.08, 12), "shaft", "stone", Vec3::ZERO);
    add_part(&mut s, &beveled_box(Vec3::new(0.27, 0.06, 0.27), 0.015, 1), "capital", "stone", Vec3::new(0.0, 0.58, 0.0));
    s
}

fn bridge() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.75, 0.06, 0.36), 0.015, 1), "deck", "wood", Vec3::new(0.0, 0.16, 0.0));
    let arch_m = arch(1.3, 0.52, 0.56, 0.14, 12);
    add_part(&mut s, &arch_m, "span", "stone", Vec3::new(0.0, -0.10, 0.0));
    let rail = beveled_box(Vec3::new(0.74, 0.035, 0.035), 0.01, 1);
    add_part(&mut s, &rail, "rail_f", "wood", Vec3::new(0.0, 0.36, 0.32));
    add_part(&mut s, &rail, "rail_b", "wood", Vec3::new(0.0, 0.36, -0.32));
    let post = beveled_box(Vec3::new(0.035, 0.12, 0.035), 0.008, 1);
    for x in [-0.65, 0.0, 0.65] {
        for z in [-0.32, 0.32] {
            add_part(&mut s, &post, "post", "wood", Vec3::new(x, 0.26, z));
        }
    }
    s
}

fn fence() -> NamedShape {
    let mut s = NamedShape::default();
    let picket = beveled_box(Vec3::new(0.045, 0.38, 0.025), 0.008, 1);
    for i in -2..=2 {
        add_part(&mut s, &picket, "picket", "wood", Vec3::new(i as f32 * 0.22, 0.0, 0.0));
    }
    let rail = beveled_box(Vec3::new(0.56, 0.035, 0.03), 0.008, 1);
    add_part(&mut s, &rail, "rail_hi", "wood", Vec3::new(0.0, 0.18, -0.025));
    add_part(&mut s, &rail, "rail_lo", "wood", Vec3::new(0.0, -0.18, -0.025));
    s
}

fn lamp() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.18, 0.08, 14), "base", "iron", Vec3::new(0.0, -0.58, 0.0));
    add_part(&mut s, &cylinder(0.035, 1.0, 10), "pole", "iron", Vec3::new(0.0, -0.08, 0.0));
    add_part(&mut s, &icosphere(0.14, 1), "globe", "glass_warm", Vec3::new(0.0, 0.44, 0.0));
    add_part(&mut s, &cone(0.20, 0.14, 12), "shade", "iron", Vec3::new(0.0, 0.56, 0.0));
    s
}

fn sword() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.045, 0.46, 0.014), 0.008, 1), "blade", "steel", Vec3::new(0.0, 0.14, 0.0));
    add_part(&mut s, &cone(0.045, 0.16, 4), "tip", "steel", Vec3::new(0.0, 0.65, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.18, 0.025, 0.03), 0.01, 1), "guard", "brass", Vec3::new(0.0, -0.32, 0.0));
    add_part(&mut s, &capsule(0.028, 0.22, 10, 4), "grip", "leather", Vec3::new(0.0, -0.47, 0.0));
    add_part(&mut s, &icosphere(0.048, 1), "pommel", "brass", Vec3::new(0.0, -0.62, 0.0));
    s
}

fn tree() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.10, 0.58, 10), "trunk", "bark", Vec3::new(0.0, -0.32, 0.0));
    add_part(&mut s, &cone(0.46, 0.52, 12), "canopy_1", "leaf", Vec3::new(0.0, 0.06, 0.0));
    add_part(&mut s, &cone(0.36, 0.46, 12), "canopy_2", "leaf", Vec3::new(0.0, 0.34, 0.0));
    add_part(&mut s, &cone(0.24, 0.36, 10), "canopy_3", "leaf", Vec3::new(0.0, 0.58, 0.0));
    s
}

fn rock() -> NamedShape {
    let mut m = icosphere(0.46, 1);
    for p in &mut m.positions {
        let k = 1.0 + 0.18 * sin(p.x * 7.0 + p.y * 5.0) + 0.14 * cos(p.z * 8.0 - p.x * 3.0);
        *p = Vec3::new(p.x * k * 1.15, p.y * k * 0.72, p.z * k);
    }
    m.recompute_normals_crease(0.7);
    m.apply_box_uvs(1.0);
    m.recompute_tangents();
    let mut s = NamedShape::default();
    add_part(&mut s, &m, "boulder", "stone", Vec3::ZERO);
    s
}

fn house() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.55, 0.38, 0.45), 0.02, 1), "walls", "plaster", Vec3::new(0.0, -0.14, 0.0));
    let prof = [Vec2::new(-0.62, 0.0), Vec2::new(0.62, 0.0), Vec2::new(0.0, 0.44)];
    add_part(&mut s, &extrude_polygon(&prof, &[], 1.02), "roof", "roof", Vec3::new(0.0, 0.23, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.12, 0.22, 0.04), 0.01, 1), "door", "wood", Vec3::new(0.0, -0.30, 0.45));
    add_part(&mut s, &beveled_box(Vec3::new(0.09, 0.20, 0.09), 0.01, 1), "chimney", "brick", Vec3::new(0.28, 0.45, -0.15));
    s
}

fn wheel() -> NamedShape {
    let mut s = NamedShape::default();
    let rim = torus(0.42, 0.065, 22, 10);
    add_part_xf(&mut s, &rim, "rim", "wood", Affine { position: Vec3::ZERO, rotation: Quat::from_axis_angle(Vec3::X, TAU * 0.25), scale: Vec3::ONE });
    let hub = cylinder(0.10, 0.16, 12);
    add_part_xf(&mut s, &hub, "hub", "iron", Affine { position: Vec3::ZERO, rotation: Quat::from_axis_angle(Vec3::X, TAU * 0.25), scale: Vec3::ONE });
    let spoke = cylinder(0.025, 0.78, 8);
    for i in 0..4 {
        let a = i as f32 * TAU / 8.0;
        add_part_xf(&mut s, &spoke, "spoke", "wood", Affine { position: Vec3::ZERO, rotation: Quat::from_axis_angle(Vec3::Z, a), scale: Vec3::ONE });
    }
    s
}

fn bottle() -> NamedShape {
    let prof = [
        Vec2::new(0.16, -0.45), Vec2::new(0.19, -0.35), Vec2::new(0.19, 0.05),
        Vec2::new(0.08, 0.22), Vec2::new(0.075, 0.42), Vec2::new(0.095, 0.45),
    ];
    let mut s = NamedShape::default();
    add_part(&mut s, &lathe(&prof, 18, true), "glass", "glass_green", Vec3::ZERO);
    s
}

fn shield() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &rounded_panel(0.68, 0.84, 0.06, 0.18, 4), "plate", "steel", Vec3::ZERO);
    add_part(&mut s, &icosphere(0.12, 1), "boss", "brass", Vec3::new(0.0, 0.0, 0.05));
    s
}

fn anvil() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.32, 0.08, 0.18), 0.015, 1), "base", "iron", Vec3::new(0.0, -0.26, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.18, 0.16, 0.12), 0.01, 1), "waist", "iron", Vec3::new(0.0, -0.06, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.34, 0.10, 0.15), 0.015, 1), "top", "iron", Vec3::new(0.0, 0.16, 0.0));
    add_part_xf(&mut s, &cone(0.11, 0.34, 12), "horn", "iron", Affine { position: Vec3::new(0.46, 0.16, 0.0), rotation: Quat::from_axis_angle(Vec3::Z, -TAU * 0.25), scale: Vec3::ONE });
    s
}

fn hammer() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.032, 0.72, 10), "handle", "wood", Vec3::new(0.0, -0.14, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.22, 0.10, 0.10), 0.02, 2), "head", "steel", Vec3::new(0.0, 0.26, 0.0));
    s
}

fn bench() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.68, 0.04, 0.22), 0.015, 1), "seat", "wood", Vec3::new(0.0, 0.06, 0.0));
    let leg = beveled_box(Vec3::new(0.05, 0.24, 0.20), 0.01, 1);
    add_part(&mut s, &leg, "leg_l", "iron", Vec3::new(-0.52, -0.18, 0.0));
    add_part(&mut s, &leg, "leg_r", "iron", Vec3::new(0.52, -0.18, 0.0));
    s
}

fn stool() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &cylinder(0.24, 0.06, 16), "seat", "wood", Vec3::new(0.0, 0.24, 0.0));
    let leg = cylinder(0.025, 0.48, 8);
    for i in 0..3 {
        let a = i as f32 * TAU / 3.0;
        add_part(&mut s, &leg, "leg", "wood", Vec3::new(cos(a) * 0.14, 0.0, sin(a) * 0.14));
    }
    s
}

fn bed() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.45, 0.08, 0.68), 0.02, 1), "frame", "wood", Vec3::new(0.0, -0.16, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.42, 0.10, 0.64), 0.03, 2), "mattress", "cloth", Vec3::new(0.0, -0.02, 0.0));
    add_part(&mut s, &beveled_box(Vec3::new(0.45, 0.26, 0.04), 0.015, 1), "headboard", "wood", Vec3::new(0.0, 0.04, -0.66));
    add_part(&mut s, &beveled_box(Vec3::new(0.28, 0.06, 0.14), 0.025, 2), "pillow", "plaster", Vec3::new(0.0, 0.10, -0.46));
    s
}

fn bookshelf() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.42, 0.62, 0.03), 0.01, 1), "back", "wood_dark", Vec3::new(0.0, 0.0, -0.14));
    let side = beveled_box(Vec3::new(0.03, 0.62, 0.17), 0.01, 1);
    add_part(&mut s, &side, "side_l", "wood", Vec3::new(-0.41, 0.0, 0.0));
    add_part(&mut s, &side, "side_r", "wood", Vec3::new(0.41, 0.0, 0.0));
    let shelf = beveled_box(Vec3::new(0.39, 0.025, 0.16), 0.008, 1);
    for y in [-0.58, -0.20, 0.18, 0.58] {
        add_part(&mut s, &shelf, "shelf", "wood", Vec3::new(0.0, y, 0.0));
    }
    s
}

fn chest() -> NamedShape {
    let mut s = NamedShape::default();
    add_part(&mut s, &beveled_box(Vec3::new(0.44, 0.22, 0.28), 0.02, 1), "body", "wood", Vec3::new(0.0, -0.10, 0.0));
    let lid = cylinder(0.27, 0.86, 14);
    add_part_xf(&mut s, &lid, "lid", "wood_dark", Affine { position: Vec3::new(0.0, 0.12, 0.0), rotation: Quat::from_axis_angle(Vec3::Z, TAU * 0.25), scale: Vec3::ONE });
    add_part(&mut s, &beveled_box(Vec3::new(0.06, 0.08, 0.03), 0.01, 1), "clasp", "brass", Vec3::new(0.0, 0.06, 0.29));
    s
}

fn goblet() -> NamedShape {
    let prof = [
        Vec2::new(0.18, -0.38), Vec2::new(0.16, -0.34), Vec2::new(0.04, -0.30),
        Vec2::new(0.04, -0.02), Vec2::new(0.20, 0.10), Vec2::new(0.24, 0.36),
    ];
    let mut s = NamedShape::default();
    add_part(&mut s, &lathe(&prof, 18, true), "cup", "brass", Vec3::ZERO);
    s
}

fn bowl() -> NamedShape {
    let prof = [
        Vec2::new(0.16, -0.18), Vec2::new(0.32, -0.12), Vec2::new(0.42, 0.08),
        Vec2::new(0.38, 0.12), Vec2::new(0.18, -0.06), Vec2::new(0.0, -0.08),
    ];
    let mut s = NamedShape::default();
    add_part(&mut s, &lathe(&prof, 20, true), "bowl", "clay", Vec3::ZERO);
    s
}

fn vase() -> NamedShape {
    let prof = [
        Vec2::new(0.16, -0.45), Vec2::new(0.30, -0.20), Vec2::new(0.26, 0.08),
        Vec2::new(0.11, 0.26), Vec2::new(0.16, 0.44),
    ];
    let mut s = NamedShape::default();
    add_part(&mut s, &lathe(&prof, 18, true), "vase", "clay", Vec3::ZERO);
    s
}

fn pot() -> NamedShape {
    let mut s = NamedShape::default();
    let prof = [Vec2::new(0.24, -0.28), Vec2::new(0.34, 0.20), Vec2::new(0.37, 0.28)];
    add_part(&mut s, &lathe(&prof, 18, true), "body", "clay", Vec3::ZERO);
    let _ = (stairs, wedge);
    s
}

//! Animals as models: a coat of painted hair in the colours of their skin, horn, a wet nose and shining eyes.
use super::people_cook::skinned;
use aero_assets::{cook_full_model, cook_painted_material, CookedModelData, DiskCache, PictureFile};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3, Vec4};
use aero_model::{Material, MeshData, Model, Primitive, PrimitiveMode};
use aero_shape::people::{build_quadruped_body, QuadKind, QuadrupedSpec, SkinnedBody, COAT, EYE, HAIR, HORN, NOSE, QUAD_PARTS};
use std::collections::BTreeMap;
use std::path::Path;

/// How a part looks, what is painted on it, and how many metres a picture of that covers.
fn look(part: u8, kind: QuadKind) -> (Material, Option<&'static str>, f32) {
    let is_sleek = matches!(kind, QuadKind::Horse | QuadKind::Cow | QuadKind::Deer);
    let new = |name: &str, roughness: f32| Material { name: name.into(), base_color: Vec4::ONE, metallic: 0.0, roughness, ..Default::default() };
    match part {
        COAT => (
            Material { sheen_color: Vec3::splat(if is_sleek { 0.25 } else { 0.55 }), base_color: Vec4::new(1.25, 1.25, 1.25, 1.0), ..new("coat", if is_sleek { 0.62 } else { 0.95 }) },
            Some("fur"), match kind { QuadKind::Cat => 0.07, QuadKind::Wolf => 0.16, QuadKind::Dog => 0.11, _ => 0.12 },
        ),
        HAIR => (Material { sheen_color: Vec3::splat(0.3), base_color: Vec4::new(1.25, 1.25, 1.25, 1.0), ..new("hair", 0.75) }, Some("fur"), 0.22),
        HORN => (new("horn", 0.42), None, 1.0),
        NOSE => (Material { clearcoat: 0.6, clearcoat_roughness: 0.3, ..new("nose", 0.5) }, None, 1.0),
        EYE => (Material { clearcoat: 1.0, clearcoat_roughness: 0.04, ..new("eye", 0.25) }, None, 1.0),
        _ => (new("body", 0.8), None, 1.0),
    }
}

/// Hairs lie along the body and hang down on legs, tails and manes: `u` goes along them.
fn uv(p: Vec3, side: usize, hangs: bool) -> Vec2 {
    match side {
        0 if hangs => Vec2::new(-p.y, p.z),
        0 => Vec2::new(p.z + 0.35 * p.y, p.y),
        1 => Vec2::new(p.z, p.x),
        _ => Vec2::new(-p.y, p.x),
    }
}

fn part_of(body: &SkinnedBody, part: u8, metres: f32, height: f32) -> MeshData {
    let mut known: BTreeMap<(u32, usize), u32> = BTreeMap::new();
    let mut out = MeshData::default();
    for (t, _) in body.mesh.indices.chunks_exact(3).zip(&body.part_ids).filter(|t| *t.1 == part as u32) {
        let at = |i: usize| body.mesh.positions[t[i] as usize];
        let n = (at(1) - at(0)).cross(at(2) - at(0)).abs();
        // Seams are where nobody looks for them: a bit rather to the side than above.
        let side = if n.x * 1.2 >= n.y && n.x >= n.z { 0 } else if n.y >= n.z { 1 } else { 2 };
        let hangs = part == HAIR || (at(0) + at(1) + at(2)).y / 3.0 < 0.56 * height;
        for &v in t {
            let new = *known.entry((v, side * 2 + hangs as usize)).or_insert_with(|| {
                let i = v as usize;
                out.positions.push(body.mesh.positions[i]);
                out.normals.push(body.mesh.normals[i]);
                out.uv0.push(uv(body.mesh.positions[i], side, hangs) * (1.0 / metres));
                out.colors.push(body.colors[i]);
                out.joints.push(body.joints[i]);
                out.weights.push(body.weights[i]);
                out.positions.len() as u32 - 1
            });
            out.indices.push(new);
        }
    }
    aero_model::compute_tangents(&mut out);
    out
}

pub(super) fn cook(spec: &QuadrupedSpec, lod: u8, cache_dir: &Path, pool: &Pool) -> Result<(CookedModelData, Vec<[PictureFile; 4]>), String> {
    let body = build_quadruped_body(spec, lod);
    let mut model = Model { default_scene: Some(0), ..Default::default() };
    let (mut primitives, mut textures) = (Vec::new(), Vec::new());
    let cache = DiskCache::new(cache_dir);
    for part in 0..QUAD_PARTS as u8 {
        let (material, painted, metres) = look(part, spec.kind);
        let mesh = part_of(&body, part, metres, spec.height);
        if mesh.indices.is_empty() {
            continue;
        }
        primitives.push(Primitive { mode: PrimitiveMode::Triangles, material: Some(model.materials.len()), mesh, morph_targets: Vec::new() });
        model.materials.push(material);
        textures.push(match painted {
            Some(recipe) => {
                let [color, normal, surface] = cook_painted_material(recipe, 512, &cache, pool).map_err(|e| e.to_string())?;
                [PictureFile::Ready(color), PictureFile::Ready(normal), PictureFile::Ready(surface), PictureFile::None]
            }
            None => std::array::from_fn(|_| PictureFile::None),
        });
    }
    skinned(&mut model, "animal", primitives, body.bone_count as usize);
    let parts = model.extract_parts().map_err(|e| e.message)?;
    Ok((cook_full_model(&model, &parts, &[], pool).map_err(|e| e.to_string())?, textures))
}

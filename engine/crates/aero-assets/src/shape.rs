//! Shapes that are described with words, as models: one material for each look, one part for each material.
use crate::{cook_full_model, CookedModelData};
use aero_jobs::Pool;
use aero_math::{Vec3, Vec4};
use aero_model::{Material, Mesh, MeshData, Model, Node, Primitive, PrimitiveMode, SceneDef};
use aero_shape::{look, NamedShape, ShapeMesh};

pub(crate) fn model(shape: &NamedShape) -> Result<Model, String> {
    let mut looks: Vec<(&str, ShapeMesh)> = Vec::new();
    for part in &shape.parts {
        let at = looks.iter().position(|(material, _)| *material == part.material).unwrap_or_else(|| {
            looks.push((&part.material, ShapeMesh::new()));
            looks.len() - 1
        });
        looks[at].1.add_triangles(&shape.mesh, part.tri_start..part.tri_start + part.tri_count);
    }
    let mut out = Model { default_scene: Some(0), ..Default::default() };
    let mut primitives = Vec::new();
    for (words, mesh) in looks {
        let l = look(words)?;
        let color = Vec3::new(l.color[0], l.color[1], l.color[2]);
        primitives.push(Primitive {
            mode: PrimitiveMode::Triangles,
            material: Some(out.materials.len()),
            mesh: MeshData {
                positions: mesh.positions,
                normals: mesh.normals,
                tangents: mesh.tangents,
                uv0: mesh.uvs,
                indices: mesh.indices,
                ..Default::default()
            },
            morph_targets: Vec::new(),
        });
        out.materials.push(Material {
            name: words.into(),
            base_color: Vec4::new(color.x, color.y, color.z, 1.0),
            metallic: l.metal,
            roughness: l.rough,
            emissive: if l.glow > 0.0 { color } else { Vec3::ZERO },
            emissive_strength: l.glow,
            transmission: l.clear,
            clearcoat: l.coat,
            clearcoat_roughness: 0.07,
            sheen_color: Vec3::splat(l.fuzz),
            waxy: l.waxy,
            ..Default::default()
        });
    }
    out.meshes.push(Mesh { name: "shape".into(), primitives, morph_weights: Vec::new() });
    out.nodes.push(Node {
        name: "shape".into(),
        transform: aero_math::Affine::IDENTITY,
        raw_matrix: None,
        children: Vec::new(),
        mesh: Some(0),
        skin: None,
        camera: None,
        light: None,
        instances: Vec::new(),
    });
    out.scenes.push(SceneDef { name: String::new(), roots: vec![0] });
    Ok(out)
}

/// A shape that isn't in a file: its words, or the name of a ready-made one. `None` if it is neither.
pub fn cook_words(words: &str, pool: &Pool) -> Option<Result<CookedModelData, String>> {
    let made = match aero_shape::is_shape(words) {
        true => aero_shape::eval_named(words).map_err(|e| format!("{e}. See 'help shape'")),
        false => Ok(aero_shape::ready_made(words)?),
    };
    Some(made.and_then(|made| {
        let model = model(&made)?;
        let parts = model.extract_parts().map_err(|e| e.message)?;
        cook_full_model(&model, &parts, &[], pool).map_err(|e| e.to_string())
    }))
}

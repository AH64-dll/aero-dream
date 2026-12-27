//! Shapes that are described with words, as models: one material for each look, one part for each material.
use crate::{cook_full_model, CookedModelData};
use aero_jobs::Pool;
use aero_math::{Vec3, Vec4};
use aero_model::{AlphaMode, Material, Mesh, MeshData, Model, Node, Primitive, PrimitiveMode, SceneDef};
use aero_paint::Recipe;
use aero_shape::{look, picture, NamedShape, Picture, ShapeMesh};

/// Puts the picture where it belongs on this part of a shape.
fn with_picture(mesh: ShapeMesh, picture: &Picture) -> Result<ShapeMesh, String> {
    if picture.is_leaves {
        let known = picture.recipe == "atlas" || aero_paint::LEAVES.contains(&picture.recipe.as_str());
        return if known { Ok(mesh) } else { Err(format!("no leaves '{}', only: {}", picture.recipe, aero_paint::LEAVES.join(" "))) };
    }
    let recipe = aero_paint::parse_recipe(&picture.recipe).map_err(|e| format!("look={}: {e}", picture.recipe))?;
    fn is_flat(r: &Recipe) -> bool {
        match r {
            Recipe::Base { params, .. } => params.planks > 0,
            Recipe::Mix { a, .. } => is_flat(a),
            Recipe::Mod { inner, .. } => is_flat(inner),
        }
    }
    if picture.fits {
        return Ok(mesh);
    }
    let kind = recipe.primary_kind();
    let lies = match kind.lies() {
        // Boards of oak lie the other way than bare oak.
        aero_paint::Lies::Across if is_flat(&recipe) => aero_paint::Lies::Along,
        lies => lies,
    };
    Ok(crate::shape_uv::lay(&mesh, picture.size.unwrap_or(kind.metres()), lies, picture.turn))
}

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
        let picture = picture(words);
        let mut words = words.to_string();
        let mesh = match &picture {
            Some(p) if p.recipe.starts_with(crate::signs::WORDS) => {
                crate::signs::check(&p.recipe)?;
                let (mesh, wide) = crate::signs::lay(&mesh);
                // Whoever paints it has to know this, too, or the letters would be stretched.
                let start = words.find("look=words:").unwrap_or(0);
                let end = words[start..].find(' ').map_or(words.len(), |e| start + e);
                words.insert_str(end, &format!("/wide={wide:.2}"));
                mesh
            }
            Some(p) => with_picture(mesh, p)?,
            None => mesh,
        };
        let is_net = picture.as_ref().is_some_and(|p| !p.is_leaves && aero_paint::parse_recipe(&p.recipe).is_ok_and(|r| r.has_holes()));
        let has_holes = picture.is_some_and(|p| p.is_leaves);
        let color = Vec3::new(l.color[0], l.color[1], l.color[2]);
        primitives.push(Primitive {
            mode: PrimitiveMode::Triangles,
            material: Some(out.materials.len()),
            mesh: MeshData {
                positions: mesh.positions,
                normals: mesh.normals,
                tangents: mesh.tangents,
                uv0: mesh.uvs,
                colors: mesh.shades.iter().map(|s| Vec4::new(*s, *s, *s, 1.0)).collect(),
                indices: mesh.indices,
                ..Default::default()
            },
            morph_targets: Vec::new(),
        });
        out.materials.push(Material {
            name: words,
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
            sway: l.sway,
            alpha_mode: if has_holes { AlphaMode::Mask } else if is_net { AlphaMode::Blend } else { AlphaMode::Opaque },
            alpha_cutoff: if has_holes { 0.4 } else { 0.5 },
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

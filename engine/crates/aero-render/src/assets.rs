//! Static geometry in the default scene, shaded by the entity's material.
use crate::{Result, Shape};
use aero_math::{Mat3, Mat4, Vec2, Vec3};
use aero_model::{Model, ModelError, PrimitiveMode};
use std::io::Read;
use std::path::Path;

pub(crate) fn bytes(root: &Path, name: &str) -> Result<Vec<u8>> {
    const MAX: u64 = 64 * 1024 * 1024;
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let safe = aero_model::safe_asset_path(name).map_err(|e| e.message)?;
    let path = root
        .join(safe)
        .canonicalize()
        .map_err(|e| format!("{name}: {e}"))?;
    if !path.starts_with(root) || !path.is_file() {
        return Err(format!("{name}: expected a regular file in the game folder"));
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX + 1).read_to_end(&mut data))
        .map_err(|e| format!("{name}: {e}"))?;
    if data.len() as u64 > MAX {
        return Err(format!("{name}: exceeds 64 MiB"));
    }
    Ok(data)
}

pub(crate) fn shape(root: &Path, name: &str) -> Result<Shape> {
    let data = bytes(root, name)?;
    let model = aero_model::load_gltf(&data, &mut |_| Err(ModelError::new("embed external buffers")))
        .map_err(|e| format!("{name}: {e}"))?;
    flatten(&model).map_err(|e| format!("{name}: {e}"))
}

fn flatten(model: &Model) -> Result<Shape> {
    let mut out = Shape::default();
    let scene = model
        .scenes
        .get(model.default_scene.unwrap_or(0))
        .ok_or("missing scene")?;
    let mut stack: Vec<_> = scene.roots.iter().map(|&i| (i, Mat4::IDENTITY)).collect();
    let mut seen = vec![false; model.nodes.len()];
    while let Some((index, parent)) = stack.pop() {
        let node = model.nodes.get(index).ok_or("bad node index")?;
        if seen[index] {
            return Err("cycle or repeated node".into());
        }
        seen[index] = true;
        let matrix = parent * node.raw_matrix.unwrap_or_else(|| node.transform.matrix());
        stack.extend(node.children.iter().map(|&i| (i, matrix)));
        let Some(id) = node.mesh else { continue };
        let basis = Mat3 {
            x: matrix.x.xyz(),
            y: matrix.y.xyz(),
            z: matrix.z.xyz(),
        };
        let det = basis.determinant();
        if !det.is_finite() || det == 0.0 {
            return Err("singular transform".into());
        }
        let normal = basis.inverse().transpose();
        for primitive in &model.meshes.get(id).ok_or("bad mesh index")?.primitives {
            let m = &primitive.mesh;
            let n = m.positions.len();
            if primitive.mode != PrimitiveMode::Triangles
                || m.indices.len() % 3 != 0
                || m.indices.iter().any(|&i| i as usize >= n)
                || [m.normals.len(), m.uv0.len()].iter().any(|&k| k != 0 && k != n)
            {
                return Err("invalid triangle data".into());
            }
            if out.positions.len() + n > 1_000_000 || out.triangles.len() + m.indices.len() / 3 > 2_000_000 {
                return Err("static geometry budget exceeded".into());
            }
            let mut generated;
            let normals = if m.normals.is_empty() {
                generated = m.clone();
                aero_model::compute_normals(&mut generated);
                &generated.normals
            } else {
                &m.normals
            };
            let start = out.positions.len() as u32;
            for (i, p) in m.positions.iter().enumerate() {
                let uv = m.uv0.get(i).copied().unwrap_or(Vec2::ZERO);
                let pos = matrix.point(*p).xyz();
                let dir = normal * normals[i];
                if !pos.is_finite() || !dir.is_finite() || !uv.x.is_finite() || !uv.y.is_finite() {
                    return Err("non-finite vertex data".into());
                }
                out.positions.push(pos);
                out.normals.push(dir.normalize_or(Vec3::Y));
                out.uvs.push(uv);
            }
            for t in m.indices.chunks_exact(3) {
                let mut tri = [start + t[0], start + t[1], start + t[2]];
                if det < 0.0 {
                    tri.swap(1, 2);
                }
                out.triangles.push(tri);
            }
        }
    }
    if out.triangles.is_empty() {
        return Err("empty scene".into());
    }
    Ok(out)
}

#[test]
fn lamp_geometry_and_transform() {
    let root = Path::new("../../fixtures/lamp");
    let lamp = shape(root, "signal-lamp.glb").unwrap();
    assert_eq!((lamp.positions.len(), lamp.triangles.len()), (24, 36));
    assert!(!lamp.cut().unwrap().clusters.is_empty());
    assert!(bytes(root, "%2e%2e/drop/start.aero").is_err());
    let mut model =
        aero_model::load_gltf(&bytes(root, "signal-lamp.glb").unwrap(), &mut |_| unreachable!()).unwrap();
    model.nodes[0].transform.position.x = 3.0;
    model.nodes[1].transform.scale.x = -1.0;
    let moved = flatten(&model).unwrap();
    assert_eq!(moved.positions[0].x, 3.0 - lamp.positions[0].x);
    assert_eq!(moved.triangles[0][1], lamp.triangles[0][2]);
    model.nodes[1].children.push(0);
    assert!(flatten(&model).is_err());
}

use aero_gpu::{Commands, Format, Image, ImageDesc};
use std::collections::BTreeMap;

/// Resolve images once. Keep the staging array between frames.
#[derive(Default)]
pub(crate) struct Maps {
    pub images: BTreeMap<String, Image>,
    pub materials: Vec<crate::data::MaterialData>,
}

impl Maps {
    pub fn prepare(&mut self, c: &mut Commands, root: &Path, scene: &crate::Scene) -> Result<()> {
        self.materials.clone_from(&scene.materials);
        for (m, name) in self.materials.iter_mut().zip(&scene.images) {
            if name.is_empty() {
                continue;
            }
            if !self.images.contains_key(name) {
                let data = bytes(root, name)?;
                let png =
                    aero_codec::decode_png(&data, 64 * 1024 * 1024).map_err(|e| format!("{name}: {e}"))?;
                if png.width > 8192 || png.height > 8192 {
                    return Err(format!("{name}: image exceeds 8192 per side"));
                }
                let image = c.gpu.image(&ImageDesc {
                    width: png.width,
                    height: png.height,
                    format: Format::Rgba8Srgb,
                    ..Default::default()
                })?;
                if let Err(e) = c.write_image(&image, 0, 0, &png.pixels) {
                    c.gpu.destroy_image(&image);
                    return Err(e);
                }
                c.barrier(Commands::COPY, Commands::COMPUTE);
                self.images.insert(name.clone(), image);
            }
            m.image = self.images[name].texture;
        }
        Ok(())
    }
}

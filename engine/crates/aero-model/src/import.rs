//! Renderer-facing import helpers: per-primitive draw parts, names, and safe disk URI loading.
use crate::gltf::load_gltf;
use crate::obj::load_obj;
use crate::path::safe_asset_path;
use crate::types::*;
use aero_math::{Mat3, Mat4};
use std::io::Read;
use std::path::Path;

const MAX_EXTERNAL_BYTES: u64 = 64 * 1024 * 1024;

/// One drawable primitive with its own material, textures, vertex colors, skin, morphs, and transform.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawPart {
    pub node_index: usize,
    pub node_name: String,
    pub mesh_index: usize,
    pub mesh_name: String,
    pub primitive_index: usize,
    pub mode: PrimitiveMode,
    pub mesh: MeshData,
    pub material_index: Option<usize>,
    pub skin_index: Option<usize>,
    pub morph_targets: Vec<MorphTarget>,
    pub morph_weights: Vec<f32>,
    pub world_transform: Mat4,
    /// True for non-skinned meshes whose world transform has negative determinant (mirror scale).
    pub flip_winding: bool,
}

/// Resolved image indices referenced by a material (into `Model::images`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MaterialImages {
    pub base_color: Option<usize>,
    pub metallic_roughness: Option<usize>,
    pub normal: Option<usize>,
    pub occlusion: Option<usize>,
    pub emissive: Option<usize>,
    pub transmission: Option<usize>,
    pub clearcoat: Option<usize>,
    pub clearcoat_roughness: Option<usize>,
    pub clearcoat_normal: Option<usize>,
}

impl Model {
    /// Names of all nodes in index order.
    pub fn node_names(&self) -> Vec<&str> {
        self.nodes.iter().map(|n| n.name.as_str()).collect()
    }

    /// Names of all animation clips in index order.
    pub fn clip_names(&self) -> Vec<&str> {
        self.animations.iter().map(|a| a.name.as_str()).collect()
    }

    /// Names of joints referenced by each skin (matching node names).
    pub fn bone_names(&self) -> Vec<Vec<&str>> {
        self.skins
            .iter()
            .map(|s| {
                s.joints
                    .iter()
                    .map(|&j| self.nodes.get(j).map(|n| n.name.as_str()).unwrap_or(""))
                    .collect()
            })
            .collect()
    }

    /// All unique joint node indices across all skins, returning their names in first-seen order.
    pub fn all_bone_names(&self) -> Vec<&str> {
        let mut seen = vec![false; self.nodes.len()];
        let mut out = Vec::new();
        for skin in &self.skins {
            for &j in &skin.joints {
                if let Some(flag) = seen.get_mut(j) {
                    if !*flag {
                        *flag = true;
                        out.push(self.nodes[j].name.as_str());
                    }
                }
            }
        }
        out
    }

    /// Resolves a material's texture slots to image indices in `self.images`.
    pub fn material_images(&self, material_index: Option<usize>) -> MaterialImages {
        let Some(mat) = material_index.and_then(|i| self.materials.get(i)) else {
            return MaterialImages::default();
        };
        let img = |t: Option<TextureInfo>| {
            let ti = t?.texture;
            self.textures.get(ti)?.source
        };
        MaterialImages {
            base_color: img(mat.base_color_tex),
            metallic_roughness: img(mat.metallic_roughness_tex),
            normal: img(mat.normal_tex),
            occlusion: img(mat.occlusion_tex),
            emissive: img(mat.emissive_tex),
            transmission: img(mat.transmission_tex),
            clearcoat: img(mat.clearcoat_tex),
            clearcoat_roughness: img(mat.clearcoat_roughness_tex),
            clearcoat_normal: img(mat.clearcoat_normal_tex),
        }
    }

    /// Expands the active scene into one `DrawPart` per primitive, keeping materials and vertex colors.
    pub fn extract_parts(&self) -> Result<Vec<DrawPart>> {
        let mut roots = Vec::new();
        if let Some(scene) = self.scenes.get(self.default_scene.unwrap_or(0)) {
            roots.extend_from_slice(&scene.roots);
        } else {
            for (i, n) in self.nodes.iter().enumerate() {
                if n.mesh.is_some() {
                    roots.push(i);
                }
            }
        }
        let mut seen = vec![false; self.nodes.len()];
        let mut stack: Vec<(usize, Mat4)> =
            roots.into_iter().rev().map(|i| (i, Mat4::IDENTITY)).collect();
        let mut parts = Vec::new();
        while let Some((ni, parent_world)) = stack.pop() {
            let node = self.nodes.get(ni).ok_or_else(|| ModelError::new("node index out of range"))?;
            if seen[ni] {
                return Err(ModelError::new(format!("cycle or duplicate node reference at {ni}")));
            }
            seen[ni] = true;
            let local = node.raw_matrix.unwrap_or_else(|| node.transform.matrix());
            let world = parent_world * local;
            if let Some(mi) = node.mesh {
                let mesh = self.meshes.get(mi).ok_or_else(|| ModelError::new("mesh index out of range"))?;
                let det = Mat3 { x: world.x.xyz(), y: world.y.xyz(), z: world.z.xyz() }.determinant();
                let flip_winding = node.skin.is_none() && det < 0.0;
                for (pi, prim) in mesh.primitives.iter().enumerate() {
                    parts.push(DrawPart {
                        node_index: ni,
                        node_name: node.name.clone(),
                        mesh_index: mi,
                        mesh_name: mesh.name.clone(),
                        primitive_index: pi,
                        mode: prim.mode,
                        mesh: prim.mesh.clone(),
                        material_index: prim.material,
                        skin_index: node.skin,
                        morph_targets: prim.morph_targets.clone(),
                        morph_weights: mesh.morph_weights.clone(),
                        world_transform: world,
                        flip_winding,
                    });
                }
            }
            for &child in node.children.iter().rev() {
                stack.push((child, world));
            }
        }
        Ok(parts)
    }
}

/// Reads a validated relative URI inside `base_dir` (blocks `..`, schemes, and symlink escapes).
pub fn read_safe_relative(base_dir: &Path, uri: &str) -> Result<Vec<u8>> {
    let safe = safe_asset_path(uri)?;
    let canon_base = base_dir
        .canonicalize()
        .map_err(|e| ModelError::new(format!("asset folder unavailable: {e}")))?;
    let target = canon_base
        .join(&safe)
        .canonicalize()
        .map_err(|e| ModelError::new(format!("{safe}: {e}")))?;
    if !target.starts_with(&canon_base) || !target.is_file() {
        return Err(ModelError::new(format!("{safe}: escapes asset folder or is not a regular file")));
    }
    let mut data = Vec::new();
    std::fs::File::open(&target)
        .and_then(|f| f.take(MAX_EXTERNAL_BYTES + 1).read_to_end(&mut data))
        .map_err(|e| ModelError::new(format!("{safe}: {e}")))?;
    if data.len() as u64 > MAX_EXTERNAL_BYTES {
        return Err(ModelError::new(format!("{safe}: exceeds 64 MiB")));
    }
    Ok(data)
}

/// Returns a safe external URI loader bound to `base_dir` for `load_gltf`.
pub fn fs_asset_loader(base_dir: &Path) -> impl FnMut(&str) -> Result<Vec<u8>> + '_ {
    move |uri| read_safe_relative(base_dir, uri)
}

/// Loads a `.gltf` or `.glb` file from disk, resolving external buffers/images next to it.
pub fn load_gltf_path(path: &Path) -> Result<Model> {
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_EXTERNAL_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| ModelError::new(format!("{}: {e}", path.display())))?;
    if bytes.len() as u64 > MAX_EXTERNAL_BYTES {
        return Err(ModelError::new(format!("{}: exceeds 64 MiB", path.display())));
    }
    let mut loader = fs_asset_loader(base);
    load_gltf(&bytes, &mut loader)
}

/// Loads an `.obj` file from disk, resolving any `mtllib` next to it safely.
pub fn load_obj_path(path: &Path) -> Result<Model> {
    let base = path.parent().unwrap_or_else(|| Path::new("."));
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_EXTERNAL_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|e| ModelError::new(format!("{}: {e}", path.display())))?;
    if bytes.len() as u64 > MAX_EXTERNAL_BYTES {
        return Err(ModelError::new(format!("{}: exceeds 64 MiB", path.display())));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| ModelError::new("OBJ is not valid UTF-8"))?;
    load_obj(text, &mut |uri| {
        let raw = read_safe_relative(base, uri)?;
        String::from_utf8(raw).map_err(|_| ModelError::new(format!("{uri}: MTL is not valid UTF-8")))
    })
}

/// Loads raw image bytes for an `ImageData` (embedded copy or safe read relative to `base_dir`).
pub fn load_image_bytes(base_dir: &Path, img: &ImageData) -> Result<Vec<u8>> {
    match &img.source {
        ImageSource::Embedded { bytes, .. } => Ok(bytes.clone()),
        ImageSource::External(uri) => read_safe_relative(base_dir, uri),
    }
}

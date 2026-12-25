//! Wavefront OBJ and MTL importer with safe relative `mtllib` loading.
use crate::path::safe_asset_path;
use crate::types::*;
use aero_math::{Vec2, Vec3, Vec4};
use std::collections::BTreeMap;

/// Parses a Wavefront OBJ string, loading any referenced `.mtl` files via `load_mtl`.
pub fn load_obj(text: &str, load_mtl: &mut dyn FnMut(&str) -> Result<String>) -> Result<Model> {
    let mut raw_pos = Vec::new();
    let mut raw_uv = Vec::new();
    let mut raw_norm = Vec::new();
    let mut materials: Vec<Material> = Vec::new();
    let mut pictures = Pictures::default();
    let mut mat_map: BTreeMap<String, usize> = BTreeMap::new();
    let mut cur_name = String::from("default");
    let mut cur_mat: Option<usize> = None;
    let mut cur_mesh = MeshData::default();
    let mut vert_map: BTreeMap<(u32, u32, u32), u32> = BTreeMap::new();
    let mut primitives = Vec::new();

    let flush = |prims: &mut Vec<Primitive>, mesh: &mut MeshData, vmap: &mut BTreeMap<_, _>, mat| {
        if !mesh.indices.is_empty() {
            prims.push(Primitive {
                mode: PrimitiveMode::Triangles,
                material: mat,
                mesh: std::mem::take(mesh),
                morph_targets: Vec::new(),
            });
            vmap.clear();
        }
    };

    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut it = line.split_whitespace();
        let Some(cmd) = it.next() else { continue };
        match cmd {
            "v" => {
                let x = parse_f32(&mut it)?;
                let y = parse_f32(&mut it)?;
                let z = parse_f32(&mut it)?;
                raw_pos.push(Vec3::new(x, y, z));
            }
            "vt" => {
                let u = parse_f32(&mut it)?;
                let v = parse_f32(&mut it).unwrap_or(0.0);
                // These files count from the bottom of the picture, and everything else here from its top.
                raw_uv.push(Vec2::new(u, 1.0 - v));
            }
            "vn" => {
                let x = parse_f32(&mut it)?;
                let y = parse_f32(&mut it)?;
                let z = parse_f32(&mut it)?;
                raw_norm.push(Vec3::new(x, y, z).normalize());
            }
            "o" | "g" => {
                flush(&mut primitives, &mut cur_mesh, &mut vert_map, cur_mat);
                if let Some(n) = it.next() {
                    cur_name = n.to_string();
                }
            }
            "mtllib" => {
                if let Some(path) = it.next() {
                    let safe = safe_asset_path(path)?;
                    if let Ok(mtl_text) = load_mtl(&safe) {
                        parse_mtl(&mtl_text, &mut materials, &mut mat_map, &mut pictures);
                    }
                }
            }
            "usemtl" => {
                flush(&mut primitives, &mut cur_mesh, &mut vert_map, cur_mat);
                cur_mat = it.next().and_then(|n| mat_map.get(n).copied());
            }
            "f" => {
                let mut corners = Vec::new();
                for tok in it {
                    let mut parts = tok.split('/');
                    let pi = resolve_idx(parts.next().unwrap_or(""), raw_pos.len())?;
                    let ti = parts.next().and_then(|s| {
                        if s.is_empty() { None } else { resolve_idx(s, raw_uv.len()).ok() }
                    });
                    let ni = parts.next().and_then(|s| {
                        if s.is_empty() { None } else { resolve_idx(s, raw_norm.len()).ok() }
                    });
                    let key = (
                        pi as u32,
                        ti.map(|x| x as u32 + 1).unwrap_or(0),
                        ni.map(|x| x as u32 + 1).unwrap_or(0),
                    );
                    let vi = if let Some(&existing) = vert_map.get(&key) {
                        existing
                    } else {
                        let idx = cur_mesh.positions.len() as u32;
                        cur_mesh.positions.push(raw_pos[pi]);
                        if let Some(t) = ti {
                            cur_mesh.uv0.push(raw_uv[t]);
                        } else if !raw_uv.is_empty() {
                            cur_mesh.uv0.push(Vec2::ZERO);
                        }
                        if let Some(n) = ni {
                            cur_mesh.normals.push(raw_norm[n]);
                        } else if !raw_norm.is_empty() {
                            cur_mesh.normals.push(Vec3::Y);
                        }
                        vert_map.insert(key, idx);
                        idx
                    };
                    corners.push(vi);
                }
                for i in 1..corners.len().saturating_sub(1) {
                    cur_mesh.indices.extend_from_slice(&[corners[0], corners[i], corners[i + 1]]);
                }
            }
            _ => {}
        }
    }
    flush(&mut primitives, &mut cur_mesh, &mut vert_map, cur_mat);
    let _ = cur_name;
    let mut model = Model::default();
    model.materials = materials;
    for (i, file) in pictures.0.into_iter().enumerate() {
        model.textures.push(TextureRef { sampler: None, source: Some(i) });
        model.images.push(ImageData { name: file.clone(), source: ImageSource::External(file) });
    }
    if !primitives.is_empty() {
        model.meshes.push(Mesh { name: "obj".into(), primitives, morph_weights: Vec::new() });
        model.nodes.push(Node {
            name: "obj".into(),
            transform: aero_math::Affine::IDENTITY,
            raw_matrix: None,
            children: Vec::new(),
            mesh: Some(0),
            skin: None,
            camera: None,
            light: None,
            instances: Vec::new(),
        });
        model.scenes.push(SceneDef { name: "default".into(), roots: vec![0] });
        model.default_scene = Some(0);
    }
    Ok(model)
}

fn parse_mtl(text: &str, mats: &mut Vec<Material>, map: &mut BTreeMap<String, usize>, pictures: &mut Pictures) {
    let mut cur: Option<usize> = None;
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        let mut it = line.split_whitespace();
        let Some(cmd) = it.next() else { continue };
        match cmd {
            "newmtl" => {
                if let Some(name) = it.next() {
                    let id = mats.len();
                    mats.push(Material { name: name.to_string(), metallic: 0.0, roughness: 0.7, ..Material::default() });
                    map.insert(name.to_string(), id);
                    cur = Some(id);
                }
            }
            "Kd" => {
                if let (Some(id), Ok(r), Ok(g), Ok(b)) =
                    (cur, parse_f32(&mut it), parse_f32(&mut it), parse_f32(&mut it))
                {
                    let a = mats[id].base_color.w;
                    mats[id].base_color = Vec4::new(r, g, b, a);
                }
            }
            "Ke" => {
                if let (Some(id), Ok(r), Ok(g), Ok(b)) =
                    (cur, parse_f32(&mut it), parse_f32(&mut it), parse_f32(&mut it))
                {
                    mats[id].emissive = Vec3::new(r, g, b);
                }
            }
            "Ns" => {
                if let (Some(id), Ok(ns)) = (cur, parse_f32(&mut it)) {
                    // Convert Phong shininess to approximate GGX roughness.
                    mats[id].roughness = (2.0 / (ns.max(0.0) + 2.0)).sqrt().clamp(0.04, 1.0);
                }
            }
            "d" => {
                if let (Some(id), Ok(d)) = (cur, parse_f32(&mut it)) {
                    mats[id].base_color.w = d.clamp(0.0, 1.0);
                    if d < 0.999 {
                        mats[id].alpha_mode = AlphaMode::Blend;
                    }
                }
            }
            "Tr" => {
                if let (Some(id), Ok(tr)) = (cur, parse_f32(&mut it)) {
                    let d = (1.0 - tr).clamp(0.0, 1.0);
                    mats[id].base_color.w = d;
                    if d < 0.999 {
                        mats[id].alpha_mode = AlphaMode::Blend;
                    }
                }
            }
            "Pr" => {
                if let (Some(id), Ok(v)) = (cur, parse_f32(&mut it)) {
                    mats[id].roughness = v.clamp(0.0, 1.0);
                }
            }
            "Pm" => {
                if let (Some(id), Ok(v)) = (cur, parse_f32(&mut it)) {
                    mats[id].metallic = v.clamp(0.0, 1.0);
                }
            }
            "map_Kd" | "map_Ke" | "map_Pr" | "map_Bump" | "map_bump" | "bump" | "norm" => {
                // Options come first, and only the name matters here.
                if let (Some(id), Some(file)) = (cur, line.split_whitespace().last()) {
                    let texture = Some(pictures.number(&file.replace('\\', "/")));
                    let m = &mut mats[id];
                    match cmd {
                        "map_Kd" => m.base_color_tex = texture,
                        "map_Ke" => {
                            m.emissive_tex = texture;
                            m.emissive = m.emissive.max(Vec3::splat(f32::from(m.emissive == Vec3::ZERO)));
                        }
                        "map_Pr" => (m.metallic_roughness_tex, m.roughness) = (texture, 1.0),
                        _ => m.normal_tex = texture,
                    }
                }
            }
            _ => {}
        }
    }
}

/// The images that materials name, each once.
#[derive(Default)]
struct Pictures(Vec<String>);

impl Pictures {
    fn number(&mut self, file: &str) -> TextureInfo {
        let texture = self.0.iter().position(|f| f == file).unwrap_or_else(|| {
            self.0.push(file.into());
            self.0.len() - 1
        });
        TextureInfo { texture, tex_coord: 0, scale: 1.0, transform: Default::default() }
    }
}

fn parse_f32<'a>(it: &mut impl Iterator<Item = &'a str>) -> Result<f32> {
    let s = it.next().ok_or_else(|| ModelError::new("missing float in OBJ"))?;
    let v: f32 = s.parse().map_err(|_| ModelError::new(format!("bad float '{s}' in OBJ")))?;
    if !v.is_finite() {
        return Err(ModelError::new("non-finite float in OBJ"));
    }
    Ok(v)
}

fn resolve_idx(tok: &str, len: usize) -> Result<usize> {
    let i: isize = tok.parse().map_err(|_| ModelError::new(format!("bad index '{tok}' in OBJ")))?;
    let res = if i > 0 {
        (i - 1) as isize
    } else if i < 0 {
        len as isize + i
    } else {
        return Err(ModelError::new("OBJ index 0 is invalid"));
    };
    if res < 0 || res as usize >= len {
        return Err(ModelError::new("OBJ index out of range"));
    }
    Ok(res as usize)
}

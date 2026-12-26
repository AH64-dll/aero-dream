//! Cooks multi-material 25-bone procedural people with painted PBR streaming `ATEX` texture sets.
use aero_assets::{
    cook_full_model, encode_atex, CookedModelData, PictureFile, ATEX_FLAG_CUTOUT_ALPHA,
    ATEX_FLAG_NORMAL, ATEX_FLAG_ORM, ATEX_FLAG_SRGB,
};
use aero_codec::{generate_cutout_mip_chain, generate_mip_chain, MipKind, RgbaImage};
use aero_jobs::Pool;
use aero_math::{Affine, Vec3, Vec4};
use aero_model::{AlphaMode, Material, Mesh, MeshData, Model, Node, Primitive, PrimitiveMode, SceneDef, Skin};
use aero_shape::people::{
    build_humanoid_cached, paint_eye_texture, paint_fabric_texture, paint_head_with,
    paint_hair_texture, paint_leather_texture, paint_metal_texture, paint_skin_texture,
    HumanoidSpec, PaintedTex, SkinnedBody, PMAT_CAPE, PMAT_COAT, PMAT_COUNT, PMAT_EYE,
    PMAT_HAIR, PMAT_HEAD, PMAT_LEATHER, PMAT_METAL, PMAT_SHIRT, PMAT_SKIN, PMAT_SKIRT,
    PMAT_TROUSERS,
};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Others may be reading or making the same picture: it appears under its name when it is complete.
fn write_whole(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = path.with_extension(format!("{}-{n}.part", std::process::id()));
    std::fs::write(&part, bytes)?;
    std::fs::rename(&part, path)
}

/// Writes one `PaintedTex` set `[albedo, normal, orm]` to `dir/<stem>-*.atex` (skips if already cached).
fn store_tex(dir: &Path, stem: &str, tex: &PaintedTex) -> Result<[PictureFile; 4], String> {
    let _ = std::fs::create_dir_all(dir);
    let p_a = dir.join(format!("{stem}-c.atex"));
    let p_n = dir.join(format!("{stem}-n.atex"));
    let p_o = dir.join(format!("{stem}-s.atex"));
    if !p_a.is_file() || !p_n.is_file() || !p_o.is_file() {
        let img_a = RgbaImage { width: tex.width, height: tex.height, pixels: tex.albedo.clone() };
        let mips_a = if tex.cutout {
            generate_cutout_mip_chain(&img_a, 0.34)
        } else {
            generate_mip_chain(&img_a, MipKind::ColorSrgb)
        };
        let bytes_a: Vec<Vec<u8>> = mips_a.into_iter().map(|m| m.pixels).collect();
        let flags_a = ATEX_FLAG_SRGB | if tex.cutout { ATEX_FLAG_CUTOUT_ALPHA } else { 0 };
        let atex_a = encode_atex(tex.width, tex.height, None, flags_a, &bytes_a);
        write_whole(&p_a, &atex_a).map_err(|e| format!("write {}: {e}", p_a.display()))?;

        let img_n = RgbaImage { width: tex.width, height: tex.height, pixels: tex.normal.clone() };
        let bytes_n: Vec<Vec<u8>> = generate_mip_chain(&img_n, MipKind::NormalMap)
            .into_iter()
            .map(|m| m.pixels)
            .collect();
        let atex_n = encode_atex(tex.width, tex.height, None, ATEX_FLAG_NORMAL, &bytes_n);
        write_whole(&p_n, &atex_n).map_err(|e| format!("write {}: {e}", p_n.display()))?;

        let img_o = RgbaImage { width: tex.width, height: tex.height, pixels: tex.orm.clone() };
        let bytes_o: Vec<Vec<u8>> = generate_mip_chain(&img_o, MipKind::Linear)
            .into_iter()
            .map(|m| m.pixels)
            .collect();
        let atex_o = encode_atex(tex.width, tex.height, None, ATEX_FLAG_ORM, &bytes_o);
        write_whole(&p_o, &atex_o).map_err(|e| format!("write {}: {e}", p_o.display()))?;
    }
    Ok([
        PictureFile::Ready(p_a),
        PictureFile::Ready(p_n),
        PictureFile::Ready(p_o),
        PictureFile::None,
    ])
}

/// Builds the PBR material descriptor matching one `PMAT_*` slot (textures drive exact color/rough/metal).
fn pbr_material(pmat: u8) -> Material {
    let mut m = Material {
        base_color: Vec4::ONE,
        metallic: 1.0,
        roughness: 1.0,
        ..Default::default()
    };
    match pmat {
        PMAT_SKIN => {
            m.name = "skin".into();
            m.waxy = 0.11;
        }
        PMAT_HEAD => {
            m.name = "head".into();
            m.waxy = 0.14;
        }
        PMAT_EYE => {
            m.name = "eye".into();
            m.clearcoat = 1.0;
            m.clearcoat_roughness = 0.045;
        }
        PMAT_HAIR => {
            m.name = "hair".into();
            m.alpha_mode = AlphaMode::Mask;
            m.alpha_cutoff = 0.34;
            m.double_sided = true;
            m.sheen_color = Vec3::splat(0.20);
        }
        PMAT_SHIRT => {
            m.name = "shirt".into();
            m.sheen_color = Vec3::splat(0.28);
        }
        PMAT_TROUSERS => {
            m.name = "trousers".into();
            m.sheen_color = Vec3::splat(0.22);
        }
        PMAT_SKIRT => {
            m.name = "skirt".into();
            m.sheen_color = Vec3::splat(0.28);
        }
        PMAT_COAT => {
            m.name = "coat".into();
            m.sheen_color = Vec3::splat(0.34);
        }
        PMAT_CAPE => {
            m.name = "cape".into();
            m.sheen_color = Vec3::splat(0.30);
        }
        PMAT_LEATHER => {
            m.name = "leather".into();
            m.clearcoat = 0.16;
            m.clearcoat_roughness = 0.32;
        }
        PMAT_METAL => {
            m.name = "metal".into();
        }
        _ => {
            m.name = "body".into();
        }
    }
    m
}

/// Paints only the texture sets actually used by `used_pmats` and caches them in `cache_dir`.
fn bake_used_textures(
    spec: &HumanoidSpec,
    used_pmats: &[u8],
    cache_dir: &Path,
    pool: &Pool,
) -> Result<Vec<[PictureFile; 4]>, String> {
    let tk = spec.texture_key();
    let mut out = Vec::with_capacity(used_pmats.len());
    for &pmat in used_pmats {
        let stem = format!("p_{tk:016x}_m{pmat}");
        // Avoid re-painting if all three `.atex` files already exist on disk.
        let p_a = cache_dir.join(format!("{stem}-c.atex"));
        let p_n = cache_dir.join(format!("{stem}-n.atex"));
        let p_o = cache_dir.join(format!("{stem}-s.atex"));
        if p_a.is_file() && p_n.is_file() && p_o.is_file() {
            out.push([
                PictureFile::Ready(p_a),
                PictureFile::Ready(p_n),
                PictureFile::Ready(p_o),
                PictureFile::None,
            ]);
            continue;
        }
        let tex = match pmat {
            PMAT_HEAD => paint_head_with(spec, 1024, |rows, paint| pool.slices(rows, 16, |first, some| some.iter_mut().enumerate().for_each(|(i, row)| paint(first + i, row)))),
            PMAT_EYE => paint_eye_texture(spec, 256),
            PMAT_HAIR => paint_hair_texture(spec, 512),
            PMAT_SKIN => paint_skin_texture(spec.skin_color, spec.seed.wrapping_add(11), 256),
            PMAT_SHIRT => paint_fabric_texture(spec.shirt.unwrap_or(spec.skin_color), spec.shirt_fab, spec.seed.wrapping_add(23), 256),
            PMAT_TROUSERS => paint_fabric_texture(spec.trousers.unwrap_or(spec.skin_color), spec.trousers_fab, spec.seed.wrapping_add(37), 256),
            PMAT_SKIRT => paint_fabric_texture(spec.skirt.unwrap_or(spec.skin_color), spec.skirt_fab, spec.seed.wrapping_add(41), 256),
            PMAT_COAT => paint_fabric_texture(spec.coat.unwrap_or(spec.skin_color), spec.coat_fab, spec.seed.wrapping_add(53), 256),
            PMAT_CAPE => paint_fabric_texture(spec.cape.unwrap_or(spec.skin_color), aero_shape::people::Fabric::Wool, spec.seed.wrapping_add(59), 256),
            PMAT_LEATHER => paint_leather_texture(spec.belt.unwrap_or(spec.shoes), spec.seed.wrapping_add(67), 256),
            PMAT_METAL => {
                let col = spec.armour.or(spec.helmet).unwrap_or_else(|| aero_shape::people::spec::srgb_hex(0x9a, 0x9e, 0xa8));
                paint_metal_texture(col, spec.seed.wrapping_add(89), 256)
            }
            _ => paint_skin_texture(spec.skin_color, spec.seed, 128),
        };
        out.push(store_tex(cache_dir, &stem, &tex)?);
    }
    Ok(out)
}

/// Splits a multi-material `SkinnedBody` into per-`PMAT_*` `aero_model::Model` primitives and cooks it.
pub(crate) fn cook_humanoid_with_textures(
    spec: &HumanoidSpec,
    lod: u8,
    cache_dir: &Path,
    pool: &Pool,
) -> Result<(CookedModelData, Vec<[PictureFile; 4]>), String> {
    let body: SkinnedBody = build_humanoid_cached(spec, lod).0;
    let nt = body.mesh.indices.len() / 3;

    // Group triangle indices by material part id (preserving sorted deterministic order).
    let mut buckets: [Vec<u32>; PMAT_COUNT] = Default::default();
    for t in 0..nt {
        let pid = body.part_ids.get(t).map(|x| *x as usize).unwrap_or(0).min(PMAT_COUNT - 1);
        buckets[pid].push(body.mesh.indices[t * 3]);
        buckets[pid].push(body.mesh.indices[t * 3 + 1]);
        buckets[pid].push(body.mesh.indices[t * 3 + 2]);
    }

    let mut model = Model { default_scene: Some(0), ..Default::default() };
    let mut primitives = Vec::new();
    let mut used_pmats = Vec::new();
    for pid in 0..PMAT_COUNT {
        if buckets[pid].is_empty() {
            continue;
        }
        // Remap only vertices referenced by this primitive so each GPU part stays compact!
        let mut remap: BTreeMap<u32, u32> = BTreeMap::new();
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut tangents = Vec::new();
        let mut joints = Vec::new();
        let mut weights = Vec::new();
        let use_vcol = matches!(pid as u8, PMAT_HAIR | PMAT_SHIRT | PMAT_TROUSERS | PMAT_SKIRT | PMAT_COAT | PMAT_CAPE);
        let mut colors = Vec::new();
        let mut indices = Vec::with_capacity(buckets[pid].len());
        for &old_v in &buckets[pid] {
            let new_v = match remap.get(&old_v) {
                Some(&nv) => nv,
                None => {
                    let nv = positions.len() as u32;
                    let oi = old_v as usize;
                    positions.push(body.mesh.positions[oi]);
                    normals.push(body.mesh.normals[oi]);
                    uvs.push(body.mesh.uvs[oi]);
                    tangents.push(body.mesh.tangents[oi]);
                    if use_vcol {
                        if pid as u8 == PMAT_HAIR {
                            colors.push(body.colors[oi]);
                        } else {
                            let occ = body.ao[oi].clamp(0.76, 1.0);
                            colors.push(Vec4::new(occ, occ, occ, 1.0));
                        }
                    }
                    joints.push(body.joints[oi]);
                    weights.push(body.weights[oi]);
                    remap.insert(old_v, nv);
                    nv
                }
            };
            indices.push(new_v);
        }
        let mat_idx = model.materials.len();
        model.materials.push(pbr_material(pid as u8));
        used_pmats.push(pid as u8);
        primitives.push(Primitive {
            mode: PrimitiveMode::Triangles,
            material: Some(mat_idx),
            mesh: MeshData {
                positions,
                normals,
                tangents,
                uv0: uvs,
                colors,
                joints,
                weights,
                indices,
                ..Default::default()
            },
            morph_targets: Vec::new(),
        });
    }

    // A root, then the bones of `aero_anim::humanoid_skeleton()`, then the knots of loose cloth.
    let bone_count = body.bone_count as usize;
    let mut nodes = Vec::with_capacity(bone_count + 1);
    nodes.push(Node {
        name: "humanoid".into(),
        transform: Affine::IDENTITY,
        raw_matrix: None,
        children: (1..=bone_count).collect(),
        mesh: Some(0),
        skin: Some(0),
        camera: None,
        light: None,
        instances: Vec::new(),
    });
    let mut skin_joints = Vec::with_capacity(bone_count);
    for b in 0..bone_count {
        nodes.push(Node {
            name: format!("b{b}"),
            transform: Affine::IDENTITY,
            raw_matrix: None,
            children: Vec::new(),
            mesh: None,
            skin: None,
            camera: None,
            light: None,
            instances: Vec::new(),
        });
        skin_joints.push(b + 1);
    }
    model.meshes.push(Mesh { name: "person".into(), primitives, morph_weights: Vec::new() });
    model.nodes = nodes;
    model.skins.push(Skin {
        name: "humanoid_skin".into(),
        skeleton: Some(0),
        joints: skin_joints,
        inverse_bind_matrices: Vec::new(),
    });
    model.scenes.push(SceneDef { name: String::new(), roots: vec![0] });

    let parts = model.extract_parts().map_err(|e| e.message)?;
    let cooked = cook_full_model(&model, &parts, &[], pool).map_err(|e| e.to_string())?;
    let textures = bake_used_textures(spec, &used_pmats, cache_dir, pool)?;
    Ok((cooked, textures))
}

/// Resolves a writable cache directory for baked people `.atex` textures.
pub(crate) fn people_cache_dir(folder: Option<PathBuf>) -> PathBuf {
    match folder {
        Some(f) => f.join(".aero").join("cache").join("people"),
        None => std::env::temp_dir().join("aero_people_cache"),
    }
}

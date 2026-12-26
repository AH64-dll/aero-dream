//! glTF 2.0 material (with PBR extensions), camera, light, and node parsers.
use crate::types::*;
use aero_codec::JsonValue;
use aero_math::{Affine, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};

pub(crate) fn str_field(v: &JsonValue, key: &str) -> String {
    v.get(key).and_then(JsonValue::as_str).unwrap_or("").to_string()
}

fn vec_f32(v: Option<&JsonValue>, count: usize) -> Option<Vec<f32>> {
    let arr = v?.as_array()?;
    if arr.len() < count {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for item in &arr[..count] {
        out.push(item.as_f64()? as f32);
    }
    Some(out)
}

fn parse_tex_info(v: Option<&JsonValue>) -> Option<TextureInfo> {
    let obj = v?;
    let texture = obj.get("index").and_then(JsonValue::as_usize)?;
    let tex_coord = obj.get("texCoord").and_then(JsonValue::as_usize).unwrap_or(0) as u32;
    let scale = obj.get("scale").or_else(|| obj.get("strength")).and_then(JsonValue::as_f64).unwrap_or(1.0)
        as f32;
    let mut transform = TextureTransform::default();
    if let Some(tr) = obj.get("extensions").and_then(|e| e.get("KHR_texture_transform")) {
        if let Some(o) = vec_f32(tr.get("offset"), 2) {
            transform.offset = Vec2::new(o[0], o[1]);
        }
        if let Some(s) = vec_f32(tr.get("scale"), 2) {
            transform.scale = Vec2::new(s[0], s[1]);
        }
        if let Some(r) = tr.get("rotation").and_then(JsonValue::as_f64) {
            transform.rotation = r as f32;
        }
        transform.tex_coord = tr.get("texCoord").and_then(JsonValue::as_usize).map(|x| x as u32);
    }
    Some(TextureInfo { texture, tex_coord, scale, transform })
}

pub(crate) fn parse_material(m: &JsonValue) -> Material {
    let mut mat = Material { name: str_field(m, "name"), ..Material::default() };
    if let Some(pbr) = m.get("pbrMetallicRoughness") {
        if let Some(c) = vec_f32(pbr.get("baseColorFactor"), 4) {
            mat.base_color = Vec4::new(c[0], c[1], c[2], c[3]);
        }
        mat.base_color_tex = parse_tex_info(pbr.get("baseColorTexture"));
        if let Some(met) = pbr.get("metallicFactor").and_then(JsonValue::as_f64) {
            mat.metallic = met as f32;
        }
        if let Some(r) = pbr.get("roughnessFactor").and_then(JsonValue::as_f64) {
            mat.roughness = r as f32;
        }
        mat.metallic_roughness_tex = parse_tex_info(pbr.get("metallicRoughnessTexture"));
    }
    mat.normal_tex = parse_tex_info(m.get("normalTexture"));
    mat.occlusion_tex = parse_tex_info(m.get("occlusionTexture"));
    if let Some(em) = vec_f32(m.get("emissiveFactor"), 3) {
        mat.emissive = Vec3::new(em[0], em[1], em[2]);
    }
    mat.emissive_tex = parse_tex_info(m.get("emissiveTexture"));
    mat.double_sided = m.get("doubleSided").and_then(JsonValue::as_bool).unwrap_or(false);
    mat.alpha_cutoff = m.get("alphaCutoff").and_then(JsonValue::as_f64).unwrap_or(0.5) as f32;
    mat.alpha_mode = match m.get("alphaMode").and_then(JsonValue::as_str) {
        Some("MASK") => AlphaMode::Mask,
        Some("BLEND") => AlphaMode::Blend,
        _ => AlphaMode::Opaque,
    };
    if let Some(ext) = m.get("extensions") {
        mat.unlit = ext.get("KHR_materials_unlit").is_some();
        if let Some(es) = ext.get("KHR_materials_emissive_strength") {
            if let Some(s) = es.get("emissiveStrength").and_then(JsonValue::as_f64) {
                mat.emissive_strength = s as f32;
            }
        }
        if let Some(tr) = ext.get("KHR_materials_transmission") {
            mat.transmission = tr.get("transmissionFactor").and_then(JsonValue::as_f64).unwrap_or(0.0) as f32;
            mat.transmission_tex = parse_tex_info(tr.get("transmissionTexture"));
        }
        if let Some(cc) = ext.get("KHR_materials_clearcoat") {
            mat.clearcoat = cc.get("clearcoatFactor").and_then(JsonValue::as_f64).unwrap_or(0.0) as f32;
            mat.clearcoat_tex = parse_tex_info(cc.get("clearcoatTexture"));
            mat.clearcoat_roughness =
                cc.get("clearcoatRoughnessFactor").and_then(JsonValue::as_f64).unwrap_or(0.0) as f32;
            mat.clearcoat_roughness_tex = parse_tex_info(cc.get("clearcoatRoughnessTexture"));
            mat.clearcoat_normal_tex = parse_tex_info(cc.get("clearcoatNormalTexture"));
        }
        if let Some(through) = ext.get("KHR_materials_diffuse_transmission") {
            mat.waxy = through.get("diffuseTransmissionFactor").and_then(JsonValue::as_f64).unwrap_or(0.0) as f32;
        }
        if let Some(ior) = ext.get("KHR_materials_ior") {
            if let Some(v) = ior.get("ior").and_then(JsonValue::as_f64) {
                mat.ior = v as f32;
            }
        }
        if let Some(sp) = ext.get("KHR_materials_specular") {
            if let Some(v) = sp.get("specularFactor").and_then(JsonValue::as_f64) {
                mat.specular_factor = v as f32;
            }
            if let Some(c) = vec_f32(sp.get("specularColorFactor"), 3) {
                mat.specular_color = Vec3::new(c[0], c[1], c[2]);
            }
        }
        if let Some(sh) = ext.get("KHR_materials_sheen") {
            if let Some(c) = vec_f32(sh.get("sheenColorFactor"), 3) {
                mat.sheen_color = Vec3::new(c[0], c[1], c[2]);
            }
            if let Some(r) = sh.get("sheenRoughnessFactor").and_then(JsonValue::as_f64) {
                mat.sheen_roughness = r as f32;
            }
        }
        if let Some(vol) = ext.get("KHR_materials_volume") {
            if let Some(t) = vol.get("thicknessFactor").and_then(JsonValue::as_f64) {
                mat.volume_thickness = t as f32;
            }
            if let Some(c) = vec_f32(vol.get("attenuationColor"), 3) {
                mat.volume_attenuation = Vec3::new(c[0], c[1], c[2]);
            }
        }
    }
    mat
}

pub(crate) fn parse_camera(c: &JsonValue) -> Result<Camera> {
    let name = str_field(c, "name");
    let kind = match c.get("type").and_then(JsonValue::as_str) {
        Some("perspective") => {
            let p = c.get("perspective").ok_or_else(|| ModelError::new("camera missing perspective"))?;
            CameraKind::Perspective {
                yfov: p.get("yfov").and_then(JsonValue::as_f64).unwrap_or(1.0) as f32,
                aspect: p.get("aspectRatio").and_then(JsonValue::as_f64).map(|x| x as f32),
                znear: p.get("znear").and_then(JsonValue::as_f64).unwrap_or(0.1) as f32,
                zfar: p.get("zfar").and_then(JsonValue::as_f64).map(|x| x as f32),
            }
        }
        Some("orthographic") => {
            let o = c.get("orthographic").ok_or_else(|| ModelError::new("camera missing orthographic"))?;
            CameraKind::Orthographic {
                xmag: o.get("xmag").and_then(JsonValue::as_f64).unwrap_or(1.0) as f32,
                ymag: o.get("ymag").and_then(JsonValue::as_f64).unwrap_or(1.0) as f32,
                znear: o.get("znear").and_then(JsonValue::as_f64).unwrap_or(0.1) as f32,
                zfar: o.get("zfar").and_then(JsonValue::as_f64).unwrap_or(100.0) as f32,
            }
        }
        _ => return Err(ModelError::new("unsupported glTF camera type")),
    };
    Ok(Camera { name, kind })
}

pub(crate) fn parse_light(l: &JsonValue) -> Light {
    let color = vec_f32(l.get("color"), 3).map(|c| Vec3::new(c[0], c[1], c[2])).unwrap_or(Vec3::ONE);
    let intensity = l.get("intensity").and_then(JsonValue::as_f64).unwrap_or(1.0) as f32;
    let range = l.get("range").and_then(JsonValue::as_f64).map(|x| x as f32);
    let kind = match l.get("type").and_then(JsonValue::as_str) {
        Some("point") => LightKind::Point { range },
        Some("spot") => {
            let s = l.get("spot");
            let inner = s.and_then(|v| v.get("innerConeAngle")).and_then(JsonValue::as_f64).unwrap_or(0.0);
            let outer = s
                .and_then(|v| v.get("outerConeAngle"))
                .and_then(JsonValue::as_f64)
                .unwrap_or(0.7853982);
            LightKind::Spot { range, inner_angle: inner as f32, outer_angle: outer as f32 }
        }
        _ => LightKind::Directional,
    };
    Light { name: str_field(l, "name"), color, intensity, kind }
}

pub(crate) fn parse_node(n: &JsonValue) -> Result<Node> {
    let mut raw_matrix = None;
    let transform = if let Some(m) = vec_f32(n.get("matrix"), 16) {
        let mat = Mat4 {
            x: Vec4::new(m[0], m[1], m[2], m[3]),
            y: Vec4::new(m[4], m[5], m[6], m[7]),
            z: Vec4::new(m[8], m[9], m[10], m[11]),
            w: Vec4::new(m[12], m[13], m[14], m[15]),
        };
        raw_matrix = Some(mat);
        let sx = mat.x.xyz().length();
        let sy = mat.y.xyz().length();
        let sz = mat.z.xyz().length();
        let rot = Mat3 {
            x: mat.x.xyz().normalize_or(Vec3::X),
            y: mat.y.xyz().normalize_or(Vec3::Y),
            z: mat.z.xyz().normalize_or(Vec3::Z),
        };
        Affine { position: mat.w.xyz(), rotation: Quat::from_mat3(rot), scale: Vec3::new(sx, sy, sz) }
    } else {
        let pos = vec_f32(n.get("translation"), 3).map(|p| Vec3::new(p[0], p[1], p[2])).unwrap_or(Vec3::ZERO);
        let rot = vec_f32(n.get("rotation"), 4)
            .map(|r| Quat::new(r[0], r[1], r[2], r[3]).normalize())
            .unwrap_or(Quat::IDENTITY);
        let sc = vec_f32(n.get("scale"), 3).map(|s| Vec3::new(s[0], s[1], s[2])).unwrap_or(Vec3::ONE);
        Affine { position: pos, rotation: rot, scale: sc }
    };
    let children = n.get("children").and_then(JsonValue::as_array)
        .map(|a| a.iter().filter_map(JsonValue::as_usize).collect())
        .unwrap_or_default();
    let light = n.get("extensions").and_then(|e| e.get("KHR_lights_punctual"))
        .and_then(|k| k.get("light")).and_then(JsonValue::as_usize);
    Ok(Node {
        name: str_field(n, "name"),
        transform,
        raw_matrix,
        children,
        mesh: n.get("mesh").and_then(JsonValue::as_usize),
        skin: n.get("skin").and_then(JsonValue::as_usize),
        camera: n.get("camera").and_then(JsonValue::as_usize),
        light,
        instances: Vec::new(),
    })
}

pub(crate) fn parse_node_instances(
    n: &JsonValue,
    root: &JsonValue,
    views: &[crate::gltf_accessor::BufferView],
    buffers: &[Vec<u8>],
) -> Result<Vec<Affine>> {
    let Some(attrs) = n
        .get("extensions")
        .and_then(|e| e.get("EXT_mesh_gpu_instancing"))
        .and_then(|g| g.get("attributes"))
    else {
        return Ok(Vec::new());
    };
    let trans = if let Some(ti) = attrs.get("TRANSLATION").and_then(JsonValue::as_usize) {
        let (f, _, nc) = crate::gltf_accessor::read_accessor_f32(root, views, buffers, ti)?;
        crate::gltf_accessor::to_vec3(&f, nc)?
    } else {
        Vec::new()
    };
    let rots = if let Some(ri) = attrs.get("ROTATION").and_then(JsonValue::as_usize) {
        let (f, _, nc) = crate::gltf_accessor::read_accessor_f32(root, views, buffers, ri)?;
        crate::gltf_accessor::to_quat(&f, nc)?
    } else {
        Vec::new()
    };
    let scales = if let Some(si) = attrs.get("SCALE").and_then(JsonValue::as_usize) {
        let (f, _, nc) = crate::gltf_accessor::read_accessor_f32(root, views, buffers, si)?;
        crate::gltf_accessor::to_vec3(&f, nc)?
    } else {
        Vec::new()
    };
    let count = trans.len().max(rots.len()).max(scales.len());
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let position = trans.get(i).copied().unwrap_or(Vec3::ZERO);
        let rotation = rots.get(i).copied().map(|q| q.normalize()).unwrap_or(Quat::IDENTITY);
        let scale = scales.get(i).copied().unwrap_or(Vec3::ONE);
        out.push(Affine { position, rotation, scale });
    }
    Ok(out)
}

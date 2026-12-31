//! glTF 2.0 (`.gltf` and `.glb`) importer with common PBR extensions and safe URI loading.
use crate::gltf_accessor::*;
use crate::gltf_meta::{parse_camera, parse_light, parse_material, parse_node, str_field};
use crate::path::{decode_data_uri, safe_asset_path};
use crate::types::*;
use aero_codec::{parse_json, JsonValue};

const GLB_MAGIC: u32 = 0x4654_6C67; // "glTF"
const CHUNK_JSON: u32 = 0x4E4F_534A; // "JSON"
const CHUNK_BIN: u32 = 0x004E_4942; // "BIN\0"
const MAX_EMBEDDED: usize = 256 * 1024 * 1024;

/// Loads a `.glb` or `.gltf` byte buffer, resolving external URIs via `load_external`.
///
/// External URIs are strictly validated with `safe_asset_path` before calling `load_external`.
pub fn load_gltf(bytes: &[u8], load_external: &mut dyn FnMut(&str) -> Result<Vec<u8>>) -> Result<Model> {
    let (text, bin) = document(bytes)?;
    parse_gltf_doc(text, bin, load_external)
}

/// The JSON of a `.glb` or `.gltf`, and the numbers behind it in a `.glb`.
pub(crate) fn document(bytes: &[u8]) -> Result<(&str, Option<&[u8]>)> {
    if bytes.len() >= 12 && u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) == GLB_MAGIC {
        let version = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]);
        if version != 2 {
            return Err(ModelError::new(format!("unsupported GLB version {version}")));
        }
        let total = u32::from_le_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]) as usize;
        if total > bytes.len() || total < 12 {
            return Err(ModelError::new("truncated GLB header length"));
        }
        let mut pos = 12usize;
        let mut json_slice: Option<&[u8]> = None;
        let mut bin_slice: Option<&[u8]> = None;
        while pos + 8 <= total {
            let clen = u32::from_le_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
                as usize;
            let ctype = u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]]);
            let start = pos + 8;
            let end = start.checked_add(clen).ok_or_else(|| ModelError::new("GLB chunk overflow"))?;
            if end > total {
                return Err(ModelError::new("truncated GLB chunk"));
            }
            if ctype == CHUNK_JSON && json_slice.is_none() {
                json_slice = Some(&bytes[start..end]);
            } else if ctype == CHUNK_BIN && bin_slice.is_none() {
                bin_slice = Some(&bytes[start..end]);
            }
            pos = end;
        }
        let jbytes = json_slice.ok_or_else(|| ModelError::new("GLB missing JSON chunk"))?;
        let text = std::str::from_utf8(jbytes).map_err(|_| ModelError::new("GLB JSON not UTF-8"))?;
        Ok((text, bin_slice))
    } else {
        let text = std::str::from_utf8(bytes).map_err(|_| ModelError::new("glTF JSON not UTF-8"))?;
        Ok((text, None))
    }
}

fn parse_gltf_doc(
    text: &str,
    glb_bin: Option<&[u8]>,
    load_external: &mut dyn FnMut(&str) -> Result<Vec<u8>>,
) -> Result<Model> {
    let root = parse_json(text, 64).map_err(|e| ModelError::new(format!("glTF JSON: {e}")))?;
    crate::left_out::check_required(&root)?;
    let mut buffers = load_buffers(&root, glb_bin, load_external)?;
    let views = parse_buffer_views(&root, &mut buffers)?;

    let mut model = Model::default();
    model.default_scene = root.get("scene").and_then(JsonValue::as_usize);
    if let Some(arr) = root.get("samplers").and_then(JsonValue::as_array) {
        for s in arr {
            model.samplers.push(Sampler {
                mag_filter: s.get("magFilter").and_then(JsonValue::as_usize).map(|x| x as u32),
                min_filter: s.get("minFilter").and_then(JsonValue::as_usize).map(|x| x as u32),
                wrap_s: s.get("wrapS").and_then(JsonValue::as_usize).unwrap_or(10497) as u32,
                wrap_t: s.get("wrapT").and_then(JsonValue::as_usize).unwrap_or(10497) as u32,
            });
        }
    }
    if let Some(arr) = root.get("images").and_then(JsonValue::as_array) {
        for img in arr {
            let name = str_field(img, "name");
            let source = if let Some(uri) = img.get("uri").and_then(JsonValue::as_str) {
                if uri.starts_with("data:") {
                    let (mime_type, bytes) = decode_data_uri(uri, MAX_EMBEDDED)?;
                    ImageSource::Embedded { mime_type, bytes }
                } else {
                    ImageSource::External(safe_asset_path(uri)?)
                }
            } else if let Some(bv_i) = img.get("bufferView").and_then(JsonValue::as_usize) {
                let bv = views.get(bv_i).ok_or_else(|| ModelError::new("image bufferView invalid"))?;
                let buf = buffers.get(bv.buffer).ok_or_else(|| ModelError::new("image buffer invalid"))?;
                let end = bv.offset.checked_add(bv.length).ok_or_else(|| ModelError::new("image overflow"))?;
                let slice = buf.get(bv.offset..end).ok_or_else(|| ModelError::new("image out of bounds"))?;
                ImageSource::Embedded { mime_type: str_field(img, "mimeType"), bytes: slice.to_vec() }
            } else {
                return Err(ModelError::new("image has neither uri nor bufferView"));
            };
            model.images.push(ImageData { name, source });
        }
    }
    if let Some(arr) = root.get("textures").and_then(JsonValue::as_array) {
        for t in arr {
            model.textures.push(TextureRef {
                source: t.get("source").and_then(JsonValue::as_usize),
                sampler: t.get("sampler").and_then(JsonValue::as_usize),
            });
        }
    }
    if let Some(arr) = root.get("materials").and_then(JsonValue::as_array) {
        for m in arr {
            model.materials.push(parse_material(m));
        }
    }
    if let Some(arr) = root.get("cameras").and_then(JsonValue::as_array) {
        for c in arr {
            model.cameras.push(parse_camera(c)?);
        }
    }
    if let Some(arr) = root.get("extensions")
        .and_then(|e| e.get("KHR_lights_punctual"))
        .and_then(|k| k.get("lights"))
        .and_then(JsonValue::as_array)
    {
        for l in arr {
            model.lights.push(parse_light(l));
        }
    }
    if let Some(arr) = root.get("meshes").and_then(JsonValue::as_array) {
        for m in arr {
            model.meshes.push(parse_mesh(m, &root, &views, &buffers)?);
        }
    }
    if let Some(arr) = root.get("skins").and_then(JsonValue::as_array) {
        for s in arr {
            let joints = s.get("joints").and_then(JsonValue::as_array)
                .map(|a| a.iter().filter_map(JsonValue::as_usize).collect())
                .unwrap_or_default();
            let ibm = if let Some(ai) = s.get("inverseBindMatrices").and_then(JsonValue::as_usize) {
                let (flat, _, nc) = read_accessor_f32(&root, &views, &buffers, ai)?;
                to_mat4(&flat, nc)?
            } else {
                Vec::new()
            };
            model.skins.push(Skin {
                name: str_field(s, "name"),
                skeleton: s.get("skeleton").and_then(JsonValue::as_usize),
                joints,
                inverse_bind_matrices: ibm,
            });
        }
    }
    if let Some(arr) = root.get("nodes").and_then(JsonValue::as_array) {
        for n in arr {
            let mut node = parse_node(n)?;
            node.instances = crate::gltf_meta::parse_node_instances(n, &root, &views, &buffers)?;
            model.nodes.push(node);
        }
    }
    if let Some(arr) = root.get("scenes").and_then(JsonValue::as_array) {
        for s in arr {
            let roots = s.get("nodes").and_then(JsonValue::as_array)
                .map(|a| a.iter().filter_map(JsonValue::as_usize).collect())
                .unwrap_or_default();
            model.scenes.push(SceneDef { name: str_field(s, "name"), roots });
        }
    }
    if let Some(arr) = root.get("animations").and_then(JsonValue::as_array) {
        for a in arr {
            model.animations.push(parse_animation(a, &root, &views, &buffers)?);
        }
    }
    Ok(model)
}

fn load_buffers(
    root: &JsonValue,
    glb_bin: Option<&[u8]>,
    load_external: &mut dyn FnMut(&str) -> Result<Vec<u8>>,
) -> Result<Vec<Vec<u8>>> {
    let mut out = Vec::new();
    let Some(arr) = root.get("buffers").and_then(JsonValue::as_array) else {
        return Ok(out);
    };
    for (i, b) in arr.iter().enumerate() {
        if let Some(uri) = b.get("uri").and_then(JsonValue::as_str) {
            if uri.starts_with("data:") {
                let (_, bytes) = decode_data_uri(uri, MAX_EMBEDDED)?;
                out.push(bytes);
            } else {
                let safe = safe_asset_path(uri)?;
                out.push(load_external(&safe)?);
            }
        } else if i == 0 {
            let bin = glb_bin.ok_or_else(|| ModelError::new("buffer 0 missing URI and GLB BIN chunk"))?;
            out.push(bin.to_vec());
        } else {
            return Err(ModelError::new("non-zero buffer missing URI"));
        }
    }
    Ok(out)
}

fn parse_mesh(
    m: &JsonValue,
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Mesh> {
    let name = str_field(m, "name");
    let morph_weights = m.get("weights").and_then(JsonValue::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_f64().map(|x| x as f32)).collect())
        .unwrap_or_default();
    let mut primitives = Vec::new();
    if let Some(prims) = m.get("primitives").and_then(JsonValue::as_array) {
        for p in prims {
            primitives.push(parse_primitive(p, root, views, buffers)?);
        }
    }
    Ok(Mesh { name, primitives, morph_weights })
}

fn parse_primitive(
    p: &JsonValue,
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Primitive> {
    let attrs = p.get("attributes").ok_or_else(|| ModelError::new("primitive missing attributes"))?;
    let mut mesh = MeshData::default();
    let pos_i = attrs.get("POSITION").and_then(JsonValue::as_usize)
        .ok_or_else(|| ModelError::new("primitive missing POSITION"))?;
    let (pf, pcnt, pnc) = read_accessor_f32(root, views, buffers, pos_i)?;
    mesh.positions = to_vec3(&pf, pnc)?;
    if let Some(ni) = attrs.get("NORMAL").and_then(JsonValue::as_usize) {
        let (f, _, nc) = read_accessor_f32(root, views, buffers, ni)?;
        mesh.normals = to_vec3(&f, nc)?;
    }
    if let Some(ti) = attrs.get("TANGENT").and_then(JsonValue::as_usize) {
        let (f, _, nc) = read_accessor_f32(root, views, buffers, ti)?;
        mesh.tangents = to_vec4(&f, nc)?;
    }
    if let Some(u0) = attrs.get("TEXCOORD_0").and_then(JsonValue::as_usize) {
        let (f, _, nc) = read_accessor_f32(root, views, buffers, u0)?;
        mesh.uv0 = to_vec2(&f, nc)?;
    }
    if let Some(u1) = attrs.get("TEXCOORD_1").and_then(JsonValue::as_usize) {
        let (f, _, nc) = read_accessor_f32(root, views, buffers, u1)?;
        mesh.uv1 = to_vec2(&f, nc)?;
    }
    if let Some(ci) = attrs.get("COLOR_0").and_then(JsonValue::as_usize) {
        let (f, _, nc) = read_accessor_f32(root, views, buffers, ci)?;
        mesh.colors = to_vec4(&f, nc)?;
    }
    if let Some(ji) = attrs.get("JOINTS_0").and_then(JsonValue::as_usize) {
        let (j, _, nc) = read_accessor_u32(root, views, buffers, ji)?;
        if nc != 4 || j.iter().any(|&index| index > u16::MAX as u32) {
            return Err(ModelError::new("expected four 16-bit joint indices"));
        }
        mesh.joints = j
                .chunks_exact(4)
                .map(|c| [c[0] as u16, c[1] as u16, c[2] as u16, c[3] as u16])
                .collect();
    }
    if let Some(wi) = attrs.get("WEIGHTS_0").and_then(JsonValue::as_usize) {
        let (f, _, nc) = read_accessor_f32(root, views, buffers, wi)?;
        if nc != 4 { return Err(ModelError::new("expected four skin weights")); }
        mesh.weights = to_vec4(&f, nc)?;
    }
    let raw_mode = p.get("mode").and_then(JsonValue::as_usize).unwrap_or(4);
    let raw_idx = if let Some(ii) = p.get("indices").and_then(JsonValue::as_usize) {
        let (idx, _, nc) = read_accessor_u32(root, views, buffers, ii)?;
        if nc != 1 {
            return Err(ModelError::new("primitive indices must be SCALAR"));
        }
        idx
    } else {
        (0..pcnt as u32).collect()
    };
    let (mode, indices) = match raw_mode {
        0 => (PrimitiveMode::Points, raw_idx),
        1 | 2 | 3 => (PrimitiveMode::Lines, raw_idx),
        4 => (PrimitiveMode::Triangles, raw_idx),
        5 => {
            let mut tris = Vec::new();
            for i in 0..raw_idx.len().saturating_sub(2) {
                if i & 1 == 0 {
                    tris.extend_from_slice(&[raw_idx[i], raw_idx[i + 1], raw_idx[i + 2]]);
                } else {
                    tris.extend_from_slice(&[raw_idx[i + 1], raw_idx[i], raw_idx[i + 2]]);
                }
            }
            (PrimitiveMode::Triangles, tris)
        }
        6 => {
            let mut tris = Vec::new();
            for i in 1..raw_idx.len().saturating_sub(1) {
                tris.extend_from_slice(&[raw_idx[0], raw_idx[i], raw_idx[i + 1]]);
            }
            (PrimitiveMode::Triangles, tris)
        }
        _ => return Err(ModelError::new(format!("unsupported glTF primitive mode {raw_mode}"))),
    };
    let vcount = mesh.positions.len();
    for (label, len) in [
        ("NORMAL", mesh.normals.len()),
        ("TANGENT", mesh.tangents.len()),
        ("TEXCOORD_0", mesh.uv0.len()),
        ("TEXCOORD_1", mesh.uv1.len()),
        ("COLOR_0", mesh.colors.len()),
        ("JOINTS_0", mesh.joints.len()),
        ("WEIGHTS_0", mesh.weights.len()),
    ] {
        if len != 0 && len != vcount {
            return Err(ModelError::new(format!("{label} length {len} != POSITION length {vcount}")));
        }
    }
    if indices.iter().any(|&i| i as usize >= vcount) {
        return Err(ModelError::new("primitive index exceeds POSITION vertex count"));
    }
    mesh.indices = indices;
    let mut morph_targets = Vec::new();
    if let Some(targets) = p.get("targets").and_then(JsonValue::as_array) {
        for t in targets {
            let mut mt = MorphTarget::default();
            if let Some(pi) = t.get("POSITION").and_then(JsonValue::as_usize) {
                let (f, _, nc) = read_accessor_f32(root, views, buffers, pi)?;
                mt.positions = to_vec3(&f, nc)?;
            }
            if let Some(ni) = t.get("NORMAL").and_then(JsonValue::as_usize) {
                let (f, _, nc) = read_accessor_f32(root, views, buffers, ni)?;
                mt.normals = to_vec3(&f, nc)?;
            }
            if let Some(ti) = t.get("TANGENT").and_then(JsonValue::as_usize) {
                let (f, _, nc) = read_accessor_f32(root, views, buffers, ti)?;
                mt.tangents = to_vec3(&f, nc)?;
            }
            for (label, len) in [
                ("morph POSITION", mt.positions.len()),
                ("morph NORMAL", mt.normals.len()),
                ("morph TANGENT", mt.tangents.len()),
            ] {
                if len != 0 && len != vcount {
                    return Err(ModelError::new(format!("{label} length {len} != {vcount}")));
                }
            }
            morph_targets.push(mt);
        }
    }
    Ok(Primitive {
        mode,
        material: p.get("material").and_then(JsonValue::as_usize),
        mesh,
        morph_targets,
    })
}

fn parse_animation(
    a: &JsonValue,
    root: &JsonValue,
    views: &[BufferView],
    buffers: &[Vec<u8>],
) -> Result<Animation> {
    let samplers = a.get("samplers").and_then(JsonValue::as_array)
        .ok_or_else(|| ModelError::new("animation missing samplers"))?;
    let mut channels = Vec::new();
    if let Some(chs) = a.get("channels").and_then(JsonValue::as_array) {
        for ch in chs {
            let si = ch.get("sampler").and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("animation channel missing sampler"))?;
            let samp = samplers.get(si).ok_or_else(|| ModelError::new("animation sampler out of range"))?;
            let target = ch.get("target").ok_or_else(|| ModelError::new("animation channel missing target"))?;
            let Some(node) = target.get("node").and_then(JsonValue::as_usize) else { continue };
            let path = match target.get("path").and_then(JsonValue::as_str) {
                Some("translation") => AnimPath::Translation,
                Some("rotation") => AnimPath::Rotation,
                Some("scale") => AnimPath::Scale,
                Some("weights") => AnimPath::Weights,
                _ => continue,
            };
            let interp = match samp.get("interpolation").and_then(JsonValue::as_str) {
                Some("STEP") => AnimInterp::Step,
                Some("CUBICSPLINE") => AnimInterp::CubicSpline,
                None | Some("LINEAR") => AnimInterp::Linear,
                _ => return Err(ModelError::new("unsupported interpolation")),
            };
            let in_i = samp.get("input").and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("sampler missing input"))?;
            let out_i = samp.get("output").and_then(JsonValue::as_usize)
                .ok_or_else(|| ModelError::new("sampler missing output"))?;
            let (times, _, dims) = read_accessor_f32(root, views, buffers, in_i)?;
            if dims != 1 { return Err(ModelError::new("animation input must be scalar")); }
            let (vals, _, nc) = read_accessor_f32(root, views, buffers, out_i)?;
            let values = match path {
                AnimPath::Translation | AnimPath::Scale => AnimValues::Vec3(to_vec3(&vals, nc)?),
                AnimPath::Rotation => AnimValues::Quat(to_quat(&vals, nc)?),
                AnimPath::Weights => AnimValues::Scalars(vals),
            };
            let channel = AnimChannel { target_node: node, path, interp, times, values };
            channel.validate()?;
            channels.push(channel);
        }
    }
    Ok(Animation { name: str_field(a, "name"), channels })
}

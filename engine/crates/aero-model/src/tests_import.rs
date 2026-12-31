//! Tests for per-primitive parts, external glTF files, skins, morphs, negative scales, and process.rs.
use crate::*;
use aero_math::{Vec2, Vec3};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static DIR_SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(tag: &str) -> PathBuf {
    let n = DIR_SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("aero_model_{tag}_{}_{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

#[test]
fn what_a_file_loses_is_told() {
    let told = |json: &str| crate::left_out(json.as_bytes());
    let one = |json: &str, word: &str| {
        let all = told(json);
        assert!(all.len() == 1 && all[0].contains(word), "{word}: {all:?}");
    };
    let material = |inner: &str| format!(r#"{{"asset":{{"version":"2.0"}},"materials":[{{"name":"clay",{inner}}}]}}"#);
    let picture = |inner: &str| material(&format!(r#""pbrMetallicRoughness":{{"baseColorTexture":{{"index":0,{inner}}}}}"#));
    one(&picture(r#""texCoord":1"#), "second UV map");
    one(&picture(r#""extensions":{"KHR_texture_transform":{"scale":[4,4]}}"#), "offset, scale");
    one(&material(r#""extensions":{"KHR_materials_ior":{"ior":1.33}}"#), "ior of materials (clay)");
    one(&material(r#""extensions":{"KHR_materials_specular":{"specularColorFactor":[1,0.5,0.5]}}"#), "specular");
    one(&material(r#""extensions":{"KHR_materials_volume":{"thicknessFactor":0.2}}"#), "volume");
    let node = |inner: &str| format!(r#"{{"asset":{{"version":"2.0"}},"nodes":[{{"name":"post",{inner}}}]}}"#);
    one(&node(r#""camera":0"#), "cameras: add them in the scene, as entities with camera (post)");
    one(&node(r#""extensions":{"KHR_lights_punctual":{"light":0}}"#), "lights");
    one(&node(r#""extensions":{"EXT_mesh_gpu_instancing":{"attributes":{}}}"#), "copies");
    one(&node(r#""extras":{"health":5}"#), "custom properties");
    let mesh = |inner: &str| format!(r#"{{"asset":{{"version":"2.0"}},"meshes":[{{"name":"face","extras":{{"targetNames":["smile"]}},"primitives":[{{{inner}}}]}}]}}"#);
    one(&mesh(r#""attributes":{"JOINTS_1":3}"#), "beyond four");
    one(&mesh(r#""attributes":{},"targets":[{"POSITION":1}]"#), "shape keys");
    // What changes nothing isn't worth a word.
    let plain = material(r#""extensions":{"KHR_materials_ior":{"ior":1.5},"KHR_materials_specular":{"specularFactor":1}},"normalTexture":{"index":0,"texCoord":0,"extensions":{"KHR_texture_transform":{"offset":[0,0]}}}"#);
    assert!(told(&plain).is_empty(), "{:?}", told(&plain));
    assert!(told("not a file").is_empty());
}

#[test]
fn a_file_that_needs_what_nobody_reads_is_refused_by_name() {
    let load = |name: &str| load_gltf(format!(r#"{{"asset":{{"version":"2.0"}},"extensionsRequired":["{name}"]}}"#).as_bytes(), &mut |_| Err(ModelError::new("none"))).map(|_| ()).map_err(|e| e.message);
    let why = load("KHR_draco_mesh_compression").unwrap_err();
    assert!(why.contains("KHR_draco_mesh_compression") && why.contains("Compression"), "{why}");
    assert_eq!(load("KHR_mesh_quantization"), Ok(()));
}

fn push_f32s(bin: &mut Vec<u8>, vals: &[f32]) -> (usize, usize) {
    while bin.len() % 4 != 0 { bin.push(0); }
    let off = bin.len();
    for &v in vals { bin.extend_from_slice(&v.to_le_bytes()); }
    (off, bin.len() - off)
}

fn push_u16s(bin: &mut Vec<u8>, vals: &[u16]) -> (usize, usize) {
    while bin.len() % 4 != 0 { bin.push(0); }
    let off = bin.len();
    for &v in vals { bin.extend_from_slice(&v.to_le_bytes()); }
    (off, bin.len() - off)
}

fn push_bytes(bin: &mut Vec<u8>, vals: &[u8]) -> (usize, usize) {
    while bin.len() % 4 != 0 { bin.push(0); }
    let off = bin.len();
    bin.extend_from_slice(vals);
    (off, bin.len() - off)
}

#[test]
fn external_gltf_multi_primitive_colors_and_names() {
    let dir = temp_dir("ext");
    let tex_dir = dir.join("tex");
    std::fs::create_dir_all(&tex_dir).unwrap();
    let img = aero_codec::RgbaImage {
        width: 2,
        height: 2,
        pixels: vec![
            255, 0, 0, 255, 0, 255, 0, 255,
            0, 0, 255, 255, 255, 255, 255, 255,
        ],
    };
    let png_a = aero_codec::encode_png_rgba8(&img).unwrap();
    let png_b = aero_codec::encode_png_rgba8(&aero_codec::RgbaImage {
        width: 2, height: 2, pixels: vec![128, 128, 255, 255, 128, 128, 255, 255,
            128, 128, 255, 255, 128, 128, 255, 255],
    }).unwrap();
    std::fs::write(tex_dir.join("a.png"), &png_a).unwrap();
    std::fs::write(tex_dir.join("n.png"), &png_b).unwrap();

    let mut bin = Vec::new();
    let (p_off, p_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let (c3_off, c3_len) = push_bytes(&mut bin, &[255, 0, 0, 0, 255, 0, 0, 0, 255]);
    let (c4_off, c4_len) = push_f32s(&mut bin, &[
        1.0, 0.5, 0.25, 0.75, 0.0, 1.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.5,
    ]);
    let (i_off, i_len) = push_u16s(&mut bin, &[0, 1, 2]);
    std::fs::write(dir.join("mesh.bin"), &bin).unwrap();

    let gltf = format!(
        r#"{{
          "asset": {{"version": "2.0"}},
          "scene": 0,
          "scenes": [{{"name": "Main", "nodes": [0, 1]}}],
          "nodes": [
            {{"name": "Body", "mesh": 0}},
            {{"name": "Prop", "mesh": 0, "translation": [2, 0, 0]}}
          ],
          "buffers": [{{"uri": "mesh.bin", "byteLength": {}}}],
          "bufferViews": [
            {{"buffer": 0, "byteOffset": {p_off}, "byteLength": {p_len}}},
            {{"buffer": 0, "byteOffset": {c3_off}, "byteLength": {c3_len}}},
            {{"buffer": 0, "byteOffset": {c4_off}, "byteLength": {c4_len}}},
            {{"buffer": 0, "byteOffset": {i_off}, "byteLength": {i_len}}}
          ],
          "accessors": [
            {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
            {{"bufferView": 1, "componentType": 5121, "normalized": true, "count": 3, "type": "VEC3"}},
            {{"bufferView": 2, "componentType": 5126, "count": 3, "type": "VEC4"}},
            {{"bufferView": 3, "componentType": 5123, "count": 3, "type": "SCALAR"}}
          ],
          "images": [
            {{"name": "albedo", "uri": "tex/a.png"}},
            {{"name": "normal", "uri": "tex/n.png"}}
          ],
          "textures": [{{"source": 0}}, {{"source": 1}}],
          "materials": [
            {{"name": "MatA", "pbrMetallicRoughness": {{"baseColorTexture": {{"index": 0}}}}}},
            {{"name": "MatB", "normalTexture": {{"index": 1}},
              "pbrMetallicRoughness": {{"baseColorFactor": [0.2, 0.4, 0.6, 1.0]}}}}
          ],
          "meshes": [{{"name": "Multi", "primitives": [
            {{"attributes": {{"POSITION": 0, "COLOR_0": 1}}, "indices": 3, "material": 0}},
            {{"attributes": {{"POSITION": 0, "COLOR_0": 2}}, "indices": 3, "material": 1}}
          ]}}]
        }}"#,
        bin.len()
    );
    let gltf_path = dir.join("scene.gltf");
    std::fs::write(&gltf_path, gltf).unwrap();

    let model = load_gltf_path(&gltf_path).unwrap();
    assert_eq!(model.node_names(), vec!["Body", "Prop"]);
    let parts = model.extract_parts().unwrap();
    assert_eq!(parts.len(), 4);
    assert_eq!(parts[0].material_index, Some(0));
    assert_eq!(parts[1].material_index, Some(1));
    assert_eq!(parts[0].node_name, "Body");
    assert_eq!(parts[2].node_name, "Prop");
    assert!((parts[0].mesh.colors[0].x - 1.0).abs() < 1e-5);
    assert!((parts[0].mesh.colors[0].w - 1.0).abs() < 1e-5);
    assert!((parts[1].mesh.colors[0].w - 0.75).abs() < 1e-5);

    let imgs0 = model.material_images(parts[0].material_index);
    let imgs1 = model.material_images(parts[1].material_index);
    assert_eq!(imgs0.base_color, Some(0));
    assert_eq!(imgs1.normal, Some(1));
    assert_eq!(load_image_bytes(&dir, &model.images[0]).unwrap(), png_a);
    assert_eq!(load_image_bytes(&dir, &model.images[1]).unwrap(), png_b);

    // Block path traversal and symlink escapes outside base_dir.
    assert!(read_safe_relative(&dir, "../outside.bin").is_err());
    #[cfg(unix)]
    {
        let secret = std::env::temp_dir().join(format!("aero_secret_{}.bin", std::process::id()));
        std::fs::write(&secret, b"secret").unwrap();
        let link = dir.join("evil.bin");
        let _ = std::os::unix::fs::symlink(&secret, &link);
        assert!(read_safe_relative(&dir, "evil.bin").is_err());
        let _ = std::fs::remove_file(&secret);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn skins_morphs_sparse_negative_scales_and_many_prims() {
    let mut bin = Vec::new();
    let (p_off, p_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let (n_off, n_len) = push_f32s(&mut bin, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
    let (j_off, j_len) = push_bytes(&mut bin, &[0, 1, 0, 0, 0, 1, 0, 0, 1, 0, 0, 0]);
    let (w_off, w_len) = push_f32s(&mut bin, &[
        0.5, 0.5, 0.0, 0.0, 0.25, 0.75, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0,
    ]);
    let (mp_off, mp_len) = push_f32s(&mut bin, &[0.0, 1.0, 0.0]);
    let (mi_off, mi_len) = push_bytes(&mut bin, &[2u8]);
    let (ibm_off, ibm_len) = push_f32s(&mut bin, &[
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -1.0, 0.0, 0.0, 1.0,
    ]);
    let (t_off, t_len) = push_f32s(&mut bin, &[0.0, 1.0]);
    let (mw_off, mw_len) = push_f32s(&mut bin, &[0.0, 1.0]);
    let (tr_off, tr_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 0.0, 2.0, 0.0]);
    let (idx_off, idx_len) = push_u16s(&mut bin, &[0, 1, 2]);

    let prims: Vec<String> = (0..6).map(|k| format!(
        r#"{{"attributes":{{"POSITION":0,"NORMAL":1,"JOINTS_0":2,"WEIGHTS_0":3}},
            "indices":4,"material":{k},"targets":[{{"POSITION":5}}]}}"#
    )).collect();
    let mats: Vec<String> = (0..6).map(|k| format!(r#"{{"name":"M{k}"}}"#)).collect();

    let json = format!(
        r#"{{
          "asset": {{"version": "2.0"}},
          "scene": 0,
          "scenes": [{{"nodes": [0, 1, 2, 3, 4]}}],
          "buffers": [{{"uri": "data:application/octet-stream;base64,{}"}}],
          "bufferViews": [
            {{"buffer": 0, "byteOffset": {p_off}, "byteLength": {p_len}}},
            {{"buffer": 0, "byteOffset": {n_off}, "byteLength": {n_len}}},
            {{"buffer": 0, "byteOffset": {j_off}, "byteLength": {j_len}}},
            {{"buffer": 0, "byteOffset": {w_off}, "byteLength": {w_len}}},
            {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": {idx_len}}},
            {{"buffer": 0, "byteOffset": {mi_off}, "byteLength": {mi_len}}},
            {{"buffer": 0, "byteOffset": {mp_off}, "byteLength": {mp_len}}},
            {{"buffer": 0, "byteOffset": {ibm_off}, "byteLength": {ibm_len}}},
            {{"buffer": 0, "byteOffset": {t_off}, "byteLength": {t_len}}},
            {{"buffer": 0, "byteOffset": {mw_off}, "byteLength": {mw_len}}},
            {{"buffer": 0, "byteOffset": {tr_off}, "byteLength": {tr_len}}}
          ],
          "accessors": [
            {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}},
            {{"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"}},
            {{"bufferView": 2, "componentType": 5121, "count": 3, "type": "VEC4"}},
            {{"bufferView": 3, "componentType": 5126, "count": 3, "type": "VEC4"}},
            {{"bufferView": 4, "componentType": 5123, "count": 3, "type": "SCALAR"}},
            {{"componentType": 5126, "count": 3, "type": "VEC3",
              "sparse": {{"count": 1,
                "indices": {{"bufferView": 5, "componentType": 5121}},
                "values": {{"bufferView": 6}}}}}},
            {{"bufferView": 7, "componentType": 5126, "count": 2, "type": "MAT4"}},
            {{"bufferView": 8, "componentType": 5126, "count": 2, "type": "SCALAR"}},
            {{"bufferView": 9, "componentType": 5126, "count": 2, "type": "SCALAR"}},
            {{"bufferView": 10, "componentType": 5126, "count": 2, "type": "VEC3"}}
          ],
          "materials": [{}],
          "meshes": [{{"name": "HeroMesh", "weights": [0.2], "primitives": [{}]}}],
          "skins": [{{"name": "Rig", "joints": [5, 6], "inverseBindMatrices": 6}}],
          "nodes": [
            {{"name": "SkinnedNeg", "mesh": 0, "skin": 0, "scale": [-1, 1, 1]}},
            {{"name": "MirroredX", "mesh": 0, "scale": [-1, 1, 1]}},
            {{"name": "MirroredXYZ", "mesh": 0, "scale": [-2, -2, -2]}},
            {{"name": "DoubleNeg", "mesh": 0, "scale": [-1, -1, 1]}},
            {{"name": "MatNeg", "mesh": 0,
              "matrix": [-1,0,0,0, 0,1,0,0, 0,0,1,0, 0,0,0,1]}},
            {{"name": "RootBone"}},
            {{"name": "ArmBone"}}
          ],
          "animations": [
            {{"name": "idle", "samplers": [{{"input": 7, "output": 8}}],
              "channels": [{{"sampler": 0, "target": {{"node": 1, "path": "weights"}}}}]}},
            {{"name": "walk", "samplers": [{{"input": 7, "output": 9}}],
              "channels": [{{"sampler": 0, "target": {{"node": 6, "path": "translation"}}}}]}}
          ]
        }}"#,
        b64_encode(&bin),
        mats.join(","),
        prims.join(",")
    );

    let model = load_gltf(json.as_bytes(), &mut |_| Err(ModelError::new("none"))).unwrap();
    assert_eq!(model.clip_names(), vec!["idle", "walk"]);
    assert_eq!(model.all_bone_names(), vec!["RootBone", "ArmBone"]);
    assert_eq!(model.bone_names(), vec![vec!["RootBone", "ArmBone"]]);
    assert_eq!(model.node_names().len(), 7);

    let parts = model.extract_parts().unwrap();
    assert_eq!(parts.len(), 30); // 5 nodes * 6 primitives
    let by_node = |name: &str| parts.iter().find(|p| p.node_name == name).unwrap();
    assert!(!by_node("SkinnedNeg").flip_winding);
    assert!(by_node("MirroredX").flip_winding);
    assert!(by_node("MirroredXYZ").flip_winding);
    assert!(!by_node("DoubleNeg").flip_winding);
    assert!(by_node("MatNeg").flip_winding);

    // Sparse morph target with omitted base bufferView defaults to zero except index 2.
    let mp = &parts[0].morph_targets[0].positions;
    assert_eq!(mp, &vec![Vec3::ZERO, Vec3::ZERO, Vec3::new(0.0, 1.0, 0.0)]);
    let mut local = Vec::new();
    let mut weights = Vec::new();
    model.animations[0].sample(&model.nodes, 0.5, &mut local, &mut weights).unwrap();
    assert!((weights[1][0] - 0.5).abs() < 1e-5);
}

#[test]
fn a_mirrored_seam_splits_its_corners() {
    // Mirrored UV seam across shared edge vertices 1 and 2 must split vertices with +-1 handedness.
    let mut seam = MeshData {
        positions: vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
        ],
        normals: vec![Vec3::Z; 4],
        uv0: vec![
            Vec2::new(0.0, 0.0), Vec2::new(1.0, 0.0), Vec2::new(0.0, 1.0), Vec2::new(0.0, 0.0),
        ],
        indices: vec![0, 1, 2, 1, 3, 2],
        ..MeshData::default()
    };
    compute_tangents(&mut seam);
    assert!(seam.positions.len() > 4, "mirrored UV seam must split vertices");
    let has_pos = seam.tangents.iter().any(|t| t.w == 1.0);
    let has_neg = seam.tangents.iter().any(|t| t.w == -1.0);
    assert!(has_pos && has_neg);
}

#[test]
fn rejects_mismatched_attribute_and_oob_index() {
    let mut bin = Vec::new();
    let (p_off, p_len) = push_f32s(&mut bin, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
    let (i_off, i_len) = push_u16s(&mut bin, &[0, 1, 9]);
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"data:application/octet-stream;base64,{}"}}],
        "bufferViews":[{{"buffer":0,"byteOffset":{p_off},"byteLength":{p_len}}},
                       {{"buffer":0,"byteOffset":{i_off},"byteLength":{i_len}}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
                     {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}]}}"#,
        b64_encode(&bin)
    );
    assert!(load_gltf(json.as_bytes(), &mut |_| Err(ModelError::new("none"))).is_err());
}

fn b64_encode(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity((data.len() + 2) / 3 * 4);
    for c in data.chunks(3) {
        let b0 = c[0] as u32;
        let b1 = if c.len() > 1 { c[1] as u32 } else { 0 };
        let b2 = if c.len() > 2 { c[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        s.push(T[((n >> 18) & 63) as usize] as char);
        s.push(T[((n >> 12) & 63) as usize] as char);
        s.push(if c.len() > 1 { T[((n >> 6) & 63) as usize] as char } else { '=' });
        s.push(if c.len() > 2 { T[(n & 63) as usize] as char } else { '=' });
    }
    s
}

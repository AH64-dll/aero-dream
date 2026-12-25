//! Comprehensive tests for `aero-model`: glTF/GLB, OBJ/MTL, mesh ops, QEM, watertight DAG, and ACOK.
use crate::*;
use aero_math::{cos, sin, Vec2, Vec3, Vec4, PI, TAU};

fn uv_sphere(stacks: usize, slices: usize) -> MeshData {
    let mut positions = Vec::new();
    let mut uv0 = Vec::new();
    let mut indices = Vec::new();
    for i in 0..=stacks {
        let v = i as f32 / stacks as f32;
        let phi = v * PI;
        for j in 0..=slices {
            let u = j as f32 / slices as f32;
            let theta = u * TAU;
            let x = sin(phi) * cos(theta);
            let y = cos(phi);
            let z = sin(phi) * sin(theta);
            positions.push(Vec3::new(x, y, z));
            uv0.push(Vec2::new(u, v));
        }
    }
    let row = slices + 1;
    for i in 0..stacks {
        for j in 0..slices {
            let a = (i * row + j) as u32;
            let b = a + 1;
            let c = a + row as u32;
            let d = c + 1;
            if i > 0 {
                indices.extend_from_slice(&[a, b, c]);
            }
            if i + 1 < stacks {
                indices.extend_from_slice(&[b, d, c]);
            }
        }
    }
    let mut mesh = MeshData { positions, uv0, indices, ..MeshData::default() };
    // Weld seam poles only on position? No — keep seam positions exact; compute_normals handles all.
    compute_normals(&mut mesh);
    mesh
}

fn closed_sphere_welded(stacks: usize, slices: usize) -> MeshData {
    // True closed watertight manifold (shared vertices across seam and single pole vertices).
    let mut positions = vec![Vec3::new(0.0, 1.0, 0.0)];
    for i in 1..stacks {
        let phi = (i as f32 / stacks as f32) * PI;
        for j in 0..slices {
            let theta = (j as f32 / slices as f32) * TAU;
            positions.push(Vec3::new(sin(phi) * cos(theta), cos(phi), sin(phi) * sin(theta)));
        }
    }
    let bot = positions.len() as u32;
    positions.push(Vec3::new(0.0, -1.0, 0.0));
    let mut indices = Vec::new();
    for j in 0..slices {
        let nj = (j + 1) % slices;
        indices.extend_from_slice(&[0, 1 + nj as u32, 1 + j as u32]);
    }
    for i in 0..(stacks - 2) {
        let r0 = 1 + i * slices;
        let r1 = r0 + slices;
        for j in 0..slices {
            let nj = (j + 1) % slices;
            let a = (r0 + j) as u32;
            let b = (r0 + nj) as u32;
            let c = (r1 + j) as u32;
            let d = (r1 + nj) as u32;
            indices.extend_from_slice(&[a, b, c, b, d, c]);
        }
    }
    let last_ring = 1 + (stacks - 2) * slices;
    for j in 0..slices {
        let nj = (j + 1) % slices;
        indices.extend_from_slice(&[(last_ring + j) as u32, (last_ring + nj) as u32, bot]);
    }
    let mut m = MeshData { positions, indices, ..MeshData::default() };
    compute_normals(&mut m);
    m
}

#[test]
fn path_safety_blocks_escapes() {
    assert_eq!(safe_asset_path("textures/albedo.png").unwrap(), "textures/albedo.png");
    assert_eq!(safe_asset_path("./mesh.bin").unwrap(), "mesh.bin");
    for bad in [
        "",
        "/etc/passwd",
        "../secret.bin",
        "a/../../b",
        "%2e%2e/secret.bin",
        "C:/windows/win.ini",
        "http://example.com/a.bin",
        "foo\\bar.bin",
        "a\0b.png",
    ] {
        assert!(safe_asset_path(bad).is_err(), "should reject {bad:?}");
    }
}

#[test]
fn obj_and_mtl_loading() {
    let obj = "mtllib mat.mtl\n\
               v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\n\
               vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\n\
               usemtl brick\n\
               f -4/-4 -3/-3 -2/-2 -1/-1\n";
    let mtl = "newmtl brick\nKd 0.8 0.2 0.1\nNs 16\n";
    let m = load_obj(obj, &mut |p| {
        assert_eq!(p, "mat.mtl");
        Ok(mtl.to_string())
    })
    .unwrap();
    assert_eq!(m.materials.len(), 1);
    assert_eq!(m.meshes[0].primitives[0].mesh.indices.len(), 6);
    assert!((m.materials[0].base_color.x - 0.8).abs() < 1e-5);
    assert!(load_obj("mtllib ../bad.mtl\n", &mut |_| Ok(String::new())).is_err());
}

#[test]
fn gltf_sparse_extensions_and_glb() {
    // Build a binary buffer: 3 vec3 positions (36 bytes), 3 u16 indices (6 + 2 pad),
    // sparse index u8 [1] + pad (4 bytes), sparse value vec3 [0, 5, 0] (12 bytes),
    // 1 mat4 IBM (64 bytes), 2 keyframe times (8 bytes), 2 vec3 translations (24 bytes).
    let mut bin = Vec::new();
    for p in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        for x in p { bin.extend_from_slice(&x.to_le_bytes()); }
    }
    let idx_off = bin.len();
    for i in [0u16, 1, 2] { bin.extend_from_slice(&i.to_le_bytes()); }
    bin.resize(bin.len() + 2, 0);
    let si_off = bin.len();
    bin.extend_from_slice(&[1u8, 0, 0, 0]);
    let sv_off = bin.len();
    for x in [0.0f32, 5.0, 0.0] { bin.extend_from_slice(&x.to_le_bytes()); }
    let t_off = bin.len();
    for x in [0.0f32, 1.0] { bin.extend_from_slice(&x.to_le_bytes()); }
    let v_off = bin.len();
    for x in [0.0f32, 0.0, 0.0, 1.0, 2.0, 3.0] { bin.extend_from_slice(&x.to_le_bytes()); }
    while bin.len() % 4 != 0 { bin.push(0); }

    let json = format!(
        r#"{{
          "asset": {{"version": "2.0"}},
          "scene": 0,
          "scenes": [{{"nodes": [0]}}],
          "nodes": [{{"mesh": 0, "camera": 0, "extensions": {{"KHR_lights_punctual": {{"light": 0}}}}}}],
          "cameras": [{{"type": "perspective", "perspective": {{"yfov": 1.0, "znear": 0.1}}}}],
          "extensions": {{"KHR_lights_punctual": {{"lights": [
            {{"type": "point", "intensity": 10, "color": [1, 0.5, 0]}}
          ]}}}},
          "buffers": [{{"byteLength": {blen}}}],
          "bufferViews": [
            {{"buffer": 0, "byteOffset": 0, "byteLength": 36}},
            {{"buffer": 0, "byteOffset": {idx_off}, "byteLength": 6}},
            {{"buffer": 0, "byteOffset": {si_off}, "byteLength": 1}},
            {{"buffer": 0, "byteOffset": {sv_off}, "byteLength": 12}},
            {{"buffer": 0, "byteOffset": {t_off}, "byteLength": 8}},
            {{"buffer": 0, "byteOffset": {v_off}, "byteLength": 24}}
          ],
          "accessors": [
            {{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
              "sparse": {{"count": 1,
                "indices": {{"bufferView": 2, "componentType": 5121}},
                "values": {{"bufferView": 3}}}}}},
            {{"bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR"}},
            {{"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR"}},
            {{"bufferView": 5, "componentType": 5126, "count": 2, "type": "VEC3"}}
          ],
          "materials": [{{"name": "glass", "extensions": {{
            "KHR_materials_transmission": {{"transmissionFactor": 0.9}},
            "KHR_materials_clearcoat": {{"clearcoatFactor": 0.7, "clearcoatRoughnessFactor": 0.2}},
            "KHR_materials_emissive_strength": {{"emissiveStrength": 4.0}},
            "KHR_materials_unlit": {{}}
          }}}}],
          "meshes": [{{"primitives": [{{"attributes": {{"POSITION": 0}}, "indices": 1, "material": 0}}]}}],
          "animations": [{{"name": "move", "samplers": [{{"input": 2, "output": 3}}],
            "channels": [{{"sampler": 0, "target": {{"node": 0, "path": "translation"}}}}]}}]
        }}"#,
        blen = bin.len()
    );
    let mut jbytes = json.into_bytes();
    while jbytes.len() % 4 != 0 { jbytes.push(b' '); }
    let total = 12 + 8 + jbytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(jbytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&jbytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);

    let m = load_gltf(&glb, &mut |_| Err(ModelError::new("unexpected"))).unwrap();
    // Sparse override moved vertex 1 to (0, 5, 0).
    assert_eq!(m.meshes[0].primitives[0].mesh.positions[1], Vec3::new(0.0, 5.0, 0.0));
    let mat = &m.materials[0];
    assert!(mat.unlit);
    assert!((mat.transmission - 0.9).abs() < 1e-5);
    assert!((mat.clearcoat - 0.7).abs() < 1e-5);
    assert!((mat.emissive_strength - 4.0).abs() < 1e-5);
    assert_eq!(m.lights.len(), 1);
    assert_eq!(m.cameras.len(), 1);
    assert_eq!(m.animations[0].channels.len(), 1);
}

#[test]
fn mesh_processing_and_quantization() {
    let mut m = uv_sphere(16, 24);
    let orig_acmr = compute_acmr(&m.indices, 32);
    compute_tangents(&mut m);
    assert_eq!(m.tangents.len(), m.positions.len());
    for (&n, &t) in m.normals.iter().zip(m.tangents.iter()) {
        assert!(t.xyz().dot(n).abs() < 1e-3);
        assert!(t.w == 1.0 || t.w == -1.0);
    }
    optimize_vertex_cache(&mut m);
    let opt_acmr = compute_acmr(&m.indices, 32);
    assert!(opt_acmr <= orig_acmr + 0.05, "ACMR got worse: {orig_acmr} -> {opt_acmr}");
    optimize_vertex_fetch(&mut m);
    let q = quantize_mesh(&m);
    let dq = q.dequantize();
    let max_pos_err = m.positions.iter().zip(dq.positions.iter())
        .map(|(a, b)| a.distance(*b)).fold(0.0f32, f32::max);
    assert!(max_pos_err < 1e-3, "quant pos err={max_pos_err}");
    let w = weld_vertices(&m);
    assert!(w.positions.len() <= m.positions.len());
}

#[test]
fn simplify_preserves_skin_weights() {
    let mut m = closed_sphere_welded(16, 24);
    m.joints = vec![[0, 1, 0, 0]; m.positions.len()];
    m.weights = m.positions.iter().map(|p| {
        let t = (p.y * 0.5 + 0.5).clamp(0.0, 1.0);
        Vec4::new(t, 1.0 - t, 0.0, 0.0)
    }).collect();
    let orig = m.indices.len() / 3;
    let res = simplify_mesh(&m, orig / 2, None, false);
    assert!(res.mesh.indices.len() / 3 <= orig / 2 + 4);
    for w in &res.mesh.weights {
        let s = w.x + w.y + w.z + w.w;
        assert!((s - 1.0).abs() < 1e-4, "skin weights not normalized: {w:?}");
    }
}

#[test]
fn cluster_hierarchy_cuts_are_watertight() {
    let m = closed_sphere_welded(24, 32);
    let h = build_cluster_hierarchy(&m);
    assert!(h.levels >= 2, "expected multiple LOD levels, got {}", h.levels);
    for c in &h.clusters {
        assert!(c.vertices.len() <= MAX_CLUSTER_VERTS);
        assert!(c.local_indices.len() / 3 <= MAX_CLUSTER_TRIS);
        assert!(c.sphere.radius >= 0.0 && c.parent_error > c.error);
    }
    // Collect every unique error threshold across the hierarchy and verify EVERY cut is watertight!
    let mut thresholds = vec![0.0f32];
    for c in &h.clusters {
        if c.parent_error.is_finite() {
            thresholds.push(c.parent_error);
        }
    }
    thresholds.sort_by(|a, b| a.total_cmp(b));
    thresholds.dedup();
    for t in thresholds {
        let cut = h.select_cut(t);
        assert!(!cut.is_empty());
        let open = h.count_open_edges(&cut);
        assert_eq!(open, 0, "cut at threshold {t} has {open} open edges (crack!)");
    }

    // Cook roundtrip + determinism + tamper rejection.
    let cooked1 = cook_model(&h, true);
    let cooked2 = cook_model(&h, true);
    assert_eq!(cooked1, cooked2, "cook_model must be bit-deterministic");
    let view = CookedModel::load(&cooked1, 64 * 1024 * 1024).unwrap();
    assert_eq!(view.cluster_count, h.clusters.len());
    let unpacked = view.unpack_hierarchy().unwrap();
    assert_eq!(unpacked.clusters.len(), h.clusters.len());
    assert_eq!(unpacked.mesh.indices, h.mesh.indices);
    let mut tampered = cooked1.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 0xAA;
    assert!(CookedModel::load(&tampered, 64 * 1024 * 1024).is_err());

    // Texture cook determinism & roundtrip.
    let tex1 = cook_texture(64, 64, Some(aero_codec::BcFormat::Bc7), true, &[vec![1u8; 4096]], true);
    let tex2 = cook_texture(64, 64, Some(aero_codec::BcFormat::Bc7), true, &[vec![1u8; 4096]], true);
    assert_eq!(tex1, tex2);
    let tview = CookedTexture::load(&tex1, 1024 * 1024).unwrap();
    assert_eq!(tview.mip_bytes(0).unwrap().len(), 4096);
    assert!(tview.srgb);
}

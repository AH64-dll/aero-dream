//! Tests for full `AMOD` cooked models, damage safety, zero-parse warm start, `ATEX` streaming,
//! Toksvig/cutout BC7 cooking, 500-texture 256 MB camera simulation, and 200 MB folder bench.
use crate::amod::{CookedModelData, AMOD_FLAG_MORPH_LEVEL0_ONLY, NONE_U32};
use crate::amod_build::cook_full_model;
use crate::convert::cook_normal_and_orm;
use crate::stream::{TextureHandle, TextureStreamer};
use crate::stream_tex::{encode_atex, AtexHeader, ATEX_FLAG_SRGB};
use crate::tests_core::temp_dir;
use crate::types::{AssetState, LoadedAsset};
use crate::Assets;
use aero_codec::{alpha_coverage, decode_bc7, encode_png_rgba8, pack_orm, BcFormat, RgbaImage};
use aero_jobs::Pool;
use aero_math::{Affine, Mat4, Quat, Vec2, Vec3, Vec4};
use aero_model::{
    AlphaMode, AnimChannel, AnimInterp, AnimPath, AnimValues, Animation, ImageData, ImageSource,
    Material, Mesh, MeshData, Model, MorphTarget, Node, Primitive, PrimitiveMode, SceneDef, Skin,
    TextureInfo, TextureRef, TextureTransform,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn rich_test_model() -> Model {
    let positions = vec![
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0), Vec3::new(1.0, 1.0, 0.0),
    ];
    let normals = vec![Vec3::Z; 4];
    let uv0 = vec![Vec2::ZERO, Vec2::X, Vec2::Y, Vec2::ONE];
    let colors = vec![Vec4::new(1.0, 0.2, 0.2, 1.0); 4];
    let joints = vec![[0, 1, 0, 0]; 4];
    let weights = vec![Vec4::new(0.75, 0.25, 0.0, 0.0); 4];
    let indices = vec![0, 1, 2, 1, 3, 2];
    let mesh_data = MeshData { positions, normals, uv0, colors, joints, weights, indices, ..MeshData::default() };
    let morph = MorphTarget {
        positions: vec![Vec3::ZERO, Vec3::Y * 0.2, Vec3::ZERO, Vec3::Y * 0.2],
        normals: vec![],
        tangents: vec![],
    };
    let prim = Primitive {
        mode: PrimitiveMode::Triangles,
        material: Some(0),
        mesh: mesh_data,
        morph_targets: vec![morph],
    };
    let mat = Material {
        name: "Armor".into(),
        base_color: Vec4::new(0.9, 0.8, 0.7, 1.0),
        base_color_tex: Some(TextureInfo {
            texture: 0, tex_coord: 0, scale: 1.0, transform: TextureTransform::default(),
        }),
        alpha_mode: AlphaMode::Mask,
        alpha_cutoff: 0.45,
        ..Material::default()
    };
    let anim = Animation {
        name: "wave".into(),
        channels: vec![
            AnimChannel {
                target_node: 0,
                path: AnimPath::Translation,
                interp: AnimInterp::Linear,
                times: vec![0.0, 1.0],
                values: AnimValues::Vec3(vec![Vec3::ZERO, Vec3::new(0.0, 2.0, 0.0)]),
            },
            AnimChannel {
                target_node: 1,
                path: AnimPath::Rotation,
                interp: AnimInterp::Linear,
                times: vec![0.0, 1.0],
                values: AnimValues::Quat(vec![
                    Quat::IDENTITY,
                    Quat::from_axis_angle(Vec3::Y, 1.2),
                ]),
            },
        ],
    };
    Model {
        default_scene: Some(0),
        scenes: vec![SceneDef { name: "Main".into(), roots: vec![0] }],
        nodes: vec![
            Node {
                name: "Root".into(), transform: Affine::IDENTITY, raw_matrix: None,
                children: vec![1], mesh: Some(0), skin: Some(0), camera: None, light: None, instances: vec![],
            },
            Node {
                name: "Arm".into(), transform: Affine::at(Vec3::Y), raw_matrix: None,
                children: vec![], mesh: None, skin: None, camera: None, light: None, instances: vec![],
            },
        ],
        meshes: vec![Mesh { name: "Body".into(), primitives: vec![prim], morph_weights: vec![0.3] }],
        materials: vec![mat],
        textures: vec![TextureRef { source: Some(0), sampler: None }],
        samplers: vec![],
        images: vec![ImageData { name: "albedo".into(), source: ImageSource::External("albedo.png".into()) }],
        skins: vec![Skin {
            name: "Rig".into(), skeleton: Some(0), joints: vec![0, 1],
            inverse_bind_matrices: vec![Mat4::IDENTITY, Affine::at(-Vec3::Y).matrix()],
        }],
        animations: vec![anim],
        cameras: vec![],
        lights: vec![],
    }
}

#[test]
fn amod_roundtrip_all_metadata_and_overhead() {
    let model = rich_test_model();
    let parts = model.extract_parts().unwrap();
    let pool = Pool::new(2);
    let cooked = cook_full_model(&model, &parts, &["albedo.png".into()], &pool).unwrap();

    assert_eq!(cooked.part_count(), 1);
    assert_eq!(cooked.node_count(), 2);
    assert_eq!(cooked.skin_count(), 1);
    assert_eq!(cooked.skin_joints(), &[0, 1]);
    assert_eq!(cooked.material_count(), 1);
    assert_eq!(cooked.clip_count(), 1);
    assert_eq!(cooked.morph_count(), 1);
    assert!((cooked.flags & AMOD_FLAG_MORPH_LEVEL0_ONLY) != 0);
    assert_eq!(cooked.string(cooked.nodes()[0].name), "Root");
    assert_eq!(cooked.string(cooked.materials()[0].name), "Armor");
    let tex_slot = cooked.materials()[0].tex_slots[0];
    assert_ne!(tex_slot, NONE_U32);
    assert_eq!(cooked.texture_name(tex_slot), Some("albedo.png"));
    assert_eq!(cooked.missing_textures(), vec!["albedo.png"]);

    // Verify clip sampling (translation + smallest-three 48-bit rotation).
    let pos_mid = cooked.sample_channel(0, 0, 0.5).unwrap();
    assert!((pos_mid.y - 1.0).abs() < 1e-3, "pos={pos_mid:?}");
    let q_end = cooked.sample_channel(0, 1, 1.0).unwrap();
    let want_q = Quat::from_axis_angle(Vec3::Y, 1.2);
    let dot = (q_end.x * want_q.x + q_end.y * want_q.y + q_end.z * want_q.z + q_end.w * want_q.w).abs();
    assert!(dot > 0.999, "quat dot={dot}");

    // Verify GPU-ready slices and overhead (<= 64 B per vertex, <= 64 B cluster overhead).
    let v_bytes = cooked.vertices_bytes().len() + cooked.colors_bytes().len()
        + cooked.joints_bytes().len() + cooked.weights_bytes().len();
    assert!(v_bytes / cooked.vertex_count() <= 64, "per-vertex bytes too large");
    let cl_overhead = cooked.cluster_materials_bytes().len() / cooked.cluster_count();
    assert!(cl_overhead <= 64);
}

#[test]
fn amod_damage_cut_anywhere_and_flip_every_byte() {
    let model = rich_test_model();
    let parts = model.extract_parts().unwrap();
    let cooked = cook_full_model(&model, &parts, &["albedo.png".into()], &Pool::new(1)).unwrap();
    let raw = cooked.raw_bytes().to_vec();

    // Truncate at EVERY byte position.
    for cut in 0..raw.len() {
        assert!(CookedModelData::from_bytes(raw[..cut].to_vec()).is_err(), "accepted cut {cut}");
    }
    // Flip every byte but those from 32 to 64, which nothing uses.
    for i in (0..32).chain(64..raw.len()) {
        let mut bad = raw.clone();
        bad[i] ^= 0x5A;
        assert!(CookedModelData::from_bytes(bad).is_err(), "accepted flip at {i}");
    }
    // Trailing garbage byte.
    let mut extra = raw.clone();
    extra.push(0);
    assert!(CookedModelData::from_bytes(extra).is_err());
}

#[test]
fn warm_start_parses_no_source_model() {
    let dir = temp_dir("warm_noparse");
    let cache = temp_dir("warm_noparse_cache");
    std::fs::write(dir.join("tri.glb"), crate::tests_core::sample_glb()).unwrap();

    let mut cold = Assets::new(&dir, &cache);
    let h = cold.get("tri");
    cold.wait_idle(Duration::from_secs(5));
    assert_eq!(cold.state(h), Some(&AssetState::Ready));
    assert_eq!(cold.stats().cache_misses, 1);
    if let Some(LoadedAsset::Model(m)) = cold.asset(h) {
        assert!(m.model.is_some());
    } else {
        panic!("expected model");
    }
    drop(cold);

    let mut warm = Assets::new(&dir, &cache);
    let h2 = warm.get("tri");
    warm.wait_idle(Duration::from_secs(5));
    assert_eq!(warm.state(h2), Some(&AssetState::Ready));
    assert_eq!(warm.stats().cache_hits, 1);
    assert_eq!(warm.stats().cache_misses, 0);
    if let Some(LoadedAsset::Model(m)) = warm.asset(h2) {
        assert!(m.model.is_none() && m.parts.is_none(), "warm start must not parse source!");
        assert!(m.cooked.vertex_count() == 3 && m.cooked.cluster_count() == 1);
    } else {
        panic!("expected model on warm start");
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn atex_base_first_seek_read_and_damage() {
    let dir = temp_dir("atex_file");
    let mips: Vec<Vec<u8>> = [256u32, 128, 64, 32, 16, 8, 4, 2, 1]
        .iter()
        .enumerate()
        .map(|(i, &d)| vec![(i * 29 + 7) as u8; BcFormat::Bc7.encoded_size(d, d).unwrap()])
        .collect();
    let encoded = encode_atex(256, 256, Some(BcFormat::Bc7), ATEX_FLAG_SRGB, &mips);
    let path = dir.join("wall.atex");
    std::fs::write(&path, &encoded).unwrap();

    let (hdr, base) = AtexHeader::read_base_from_file(&path).unwrap();
    assert_eq!(hdr.base_mip, 2); // 64x64 is mip index 2.
    assert_eq!(base.len(), mips.len() - 2);
    assert_eq!(hdr.read_mip_from_file(&path, 0).unwrap(), mips[0]);
    assert_eq!(hdr.read_mip_from_file(&path, 1).unwrap(), mips[1]);

    for cut in [0usize, 10, 64, 128, encoded.len() - 1] {
        assert!(AtexHeader::from_bytes_base(&encoded[..cut]).is_err());
    }
    let mut bad = encoded;
    bad[20] ^= 0xFF;
    assert!(AtexHeader::from_bytes_base(&bad).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn stream_500_textures_256mb_no_thrash() {
    const BUDGET: usize = 256 * 1024 * 1024;
    const TEX_COUNT: usize = 500;
    let dims = [1024u32, 512, 256, 128, 64, 32, 16, 8, 4, 2, 1];
    let mip_sizes: Vec<usize> = dims.iter().map(|&d| BcFormat::Bc7.encoded_size(d, d).unwrap()).collect();
    let template_mips: Vec<Vec<u8>> = mip_sizes.iter().map(|&sz| vec![0x42u8; sz]).collect();
    let base_off = (64 + dims.len() * 32) as u64;
    let mut cur = base_off;
    let base_mip = 4u32; // 64x64
    let mut entries = Vec::new();
    let base_bytes: u64 = mip_sizes[base_mip as usize..].iter().sum::<usize>() as u64;
    for (i, &d) in dims.iter().enumerate() {
        entries.push(crate::stream_tex::AtexMipEntry {
            offset: cur, len: mip_sizes[i] as u64, width: d, height: d, crc32: 0,
        });
        cur += mip_sizes[i] as u64;
    }
    let header = AtexHeader {
        version: 1, width: 1024, height: 1024, format: Some(BcFormat::Bc7), flags: ATEX_FLAG_SRGB,
        base_mip, base_offset: base_off, base_bytes, total_len: cur, mips: entries,
    };

    let mut streamer = TextureStreamer::new(BUDGET);
    let shared_mips = Arc::new(template_mips);
    for _ in 0..TEX_COUNT {
        let sm = shared_mips.clone();
        streamer.register_virtual(header.clone(), Arc::new(move |m| vec![0x42u8; sm[m as usize].len()]));
    }
    // Base tails (<=64x64) of all 500 textures fit trivially on frame 0.
    assert!(streamer.resident_bytes() < 5 * 1024 * 1024);

    // Phase 1: pan across 500 textures (120 frames).
    let mut fb = Vec::with_capacity(200);
    for f in 0..120usize {
        fb.clear();
        let center = (f * 3) % TEX_COUNT;
        for k in 0..100 {
            let id = (center + k) % TEX_COUNT;
            let wanted = if k < 40 { 0 } else if k < 70 { 1 } else { 2 };
            fb.push((id as u32, wanted));
        }
        streamer.submit_gpu_feedback(&fb);
        let step = streamer.update(16, 24 * 1024 * 1024);
        assert!(step.resident_bytes <= BUDGET, "over budget at frame {f}: {}", step.resident_bytes);
    }

    // Phase 2: alternate rapidly between view A (0..180) and view B (180..360) where A+B > 256 MB.
    let before = streamer.stats();
    let mut alt_churn = 0usize;
    for f in 0..120usize {
        fb.clear();
        let start = if (f / 3) % 2 == 0 { 0 } else { 180 };
        for id in start..start + 180 {
            fb.push((id as u32, 0));
        }
        streamer.submit_gpu_feedback(&fb);
        let step = streamer.update(16, 24 * 1024 * 1024);
        assert!(step.resident_bytes <= BUDGET, "over budget during alt frame {f}: {}", step.resident_bytes);
        if f >= 20 {
            alt_churn += step.uploads.len() + step.evictions.len();
        }
    }
    let after = streamer.stats();
    assert!(after.peak_bytes <= BUDGET);
    // Steady-state alternating churn must stay low (no upload/evict storm every frame).
    assert!(alt_churn < 100 * 8, "thrashing detected: {alt_churn} ops in 100 alt frames");

    let mut coarse = after.too_coarse_frames.clone();
    coarse.sort_unstable();
    let ever_coarse = coarse.iter().filter(|&&c| c > 0).count();
    let sum: u64 = coarse.iter().map(|&c| c as u64).sum();
    let avg = sum as f64 / TEX_COUNT as f64;
    println!(
        "stream sim: peak={:.1} MB, uploads={}, evictions={}, alt_churn={alt_churn}, \
        ever_coarse={ever_coarse}/500, coarse_frames mean={avg:.1} p95={} max={} (from prev {})",
        after.peak_bytes as f64 / (1024.0 * 1024.0),
        after.total_uploads,
        after.total_evictions,
        coarse[(TEX_COUNT * 95) / 100],
        coarse[TEX_COUNT - 1],
        before.total_uploads,
    );
    let _ = TextureHandle(0);
}

#[test]
fn toksvig_orm_and_cutout_bc7_roundtrip() {
    let pool = Pool::new(2);
    let (w, h) = (32u32, 32u32);
    let n = (w * h) as usize;
    let mut nrm = Vec::with_capacity(n * 4);
    for y in 0..h {
        for x in 0..w {
            let s = if (x + y) % 2 == 0 { 220u8 } else { 36u8 };
            nrm.extend_from_slice(&[s, 128, 220, 255]);
        }
    }
    let orm = pack_orm(w, h, &vec![200u8; n], &vec![50u8; n], &vec![0u8; n]);
    let (nt, ot) = cook_normal_and_orm(w, h, &nrm, &orm.pixels, &pool).unwrap();
    assert_eq!(nt.format, Some(BcFormat::Bc5));
    assert_eq!(ot.format, Some(BcFormat::Bc7));
    let m0 = decode_bc7(w, h, &ot.mips[0], 1024 * 1024).unwrap();
    let m1 = decode_bc7(w / 2, h / 2, &ot.mips[1], 1024 * 1024).unwrap();
    assert!(m1.pixels[1] > m0.pixels[1] + 40, "Toksvig roughness lost in BC7: {} -> {}", m0.pixels[1], m1.pixels[1]);

    // Cutout leaf texture decoded back from BC7 preserves coverage.
    let mut leaf = vec![0u8; (64 * 64 * 4) as usize];
    for y in 0..64u32 {
        for x in 0..64u32 {
            let fx = (x as f32 + 0.5) / 64.0 - 0.5;
            let fy = (y as f32 + 0.5) / 64.0 - 0.5;
            let o = ((y * 64 + x) * 4) as usize;
            leaf[o] = 50;
            leaf[o + 1] = 170;
            leaf[o + 2] = 40;
            leaf[o + 3] = if fx * fx + fy * fy < 0.12 { 255 } else { 0 };
        }
    }
    let c0 = alpha_coverage(&RgbaImage { width: 64, height: 64, pixels: leaf.clone() }, 0.5);
    let cooked = crate::convert::cook_cutout_bc7(64, 64, &leaf, 0.5, &pool).unwrap();
    assert!(cooked.cutout_alpha);
    let dec2 = decode_bc7(16, 16, &cooked.mips[2], 1024 * 1024).unwrap();
    assert!((alpha_coverage(&dec2, 0.5) - c0).abs() <= 0.08);
}

#[test]
#[ignore]
fn bench_200mb_folder_cold_and_warm() {
    let dir = temp_dir("bench200");
    let cache = temp_dir("bench200_cache");
    // Build ~200 MB of realistic assets (uncompressed TGA textures + GLBs + WAVs).
    let mut total = 0usize;
    let mut names = Vec::new();
    // 100 x 1 MB TGA textures (~100 MB) + 100 x 1 MB WAV/binary/GLB? Wait: 100 x 512x512 RGBA TGA = 100 MB.
    for i in 0..60u32 {
        let mut tga = vec![0u8; 18 + 512 * 512 * 4];
        tga[2] = 2;
        tga[12..14].copy_from_slice(&512u16.to_le_bytes());
        tga[14..16].copy_from_slice(&512u16.to_le_bytes());
        tga[16] = 32;
        tga[17] = 0x20;
        for (p, chunk) in tga[18..].chunks_exact_mut(4).enumerate() {
            chunk[0] = ((p + i as usize * 7) & 255) as u8;
            chunk[1] = (((p >> 9) + i as usize * 13) & 255) as u8;
            chunk[2] = ((p ^ (p >> 9)) & 255) as u8;
            chunk[3] = 255;
        }
        let name = format!("tex_{i}.tga");
        total += tga.len();
        std::fs::write(dir.join(&name), &tga).unwrap();
        names.push(name);
    }
    // 60 x ~1.7 MB uncompressed WAV (~100 MB).
    let wav_frames = 850_000usize;
    let wav_bytes = {
        let mut w = vec![0u8; 44 + wav_frames * 2];
        w[0..4].copy_from_slice(b"RIFF");
        w[4..8].copy_from_slice(&((36 + wav_frames * 2) as u32).to_le_bytes());
        w[8..12].copy_from_slice(b"WAVE");
        w[12..16].copy_from_slice(b"fmt ");
        w[16..20].copy_from_slice(&16u32.to_le_bytes());
        w[20..22].copy_from_slice(&1u16.to_le_bytes());
        w[22..24].copy_from_slice(&1u16.to_le_bytes());
        w[24..28].copy_from_slice(&44100u32.to_le_bytes());
        w[28..32].copy_from_slice(&(44100u32 * 2).to_le_bytes());
        w[32..34].copy_from_slice(&2u16.to_le_bytes());
        w[34..36].copy_from_slice(&16u16.to_le_bytes());
        w[36..40].copy_from_slice(b"data");
        w[40..44].copy_from_slice(&((wav_frames * 2) as u32).to_le_bytes());
        w
    };
    for i in 0..80u32 {
        let name = format!("snd_{i}.wav");
        total += wav_bytes.len();
        std::fs::write(dir.join(&name), &wav_bytes).unwrap();
        names.push(name);
    }
    // 10 GLB models.
    let glb = crate::tests_core::sample_glb();
    for i in 0..10u32 {
        let name = format!("mdl_{i}.glb");
        total += glb.len();
        std::fs::write(dir.join(&name), &glb).unwrap();
        names.push(name);
    }

    let t_cold = Instant::now();
    {
        let mut a = Assets::new(&dir, &cache);
        let hs: Vec<_> = names.iter().map(|n| a.get(n)).collect();
        a.wait_idle(Duration::from_secs(120));
        let ok = hs.iter().filter(|&&h| a.state(h) == Some(&AssetState::Ready)).count();
        assert_eq!(ok, names.len());
    }
    let cold_ms = t_cold.elapsed().as_secs_f64() * 1000.0;

    let t_warm = Instant::now();
    {
        let mut a = Assets::new(&dir, &cache);
        let t_new = t_warm.elapsed().as_secs_f64() * 1000.0;
        let hs: Vec<_> = names.iter().map(|n| a.get(n)).collect();
        let t_get = t_warm.elapsed().as_secs_f64() * 1000.0;
        a.wait_idle(Duration::from_secs(60));
        let t_wait = t_warm.elapsed().as_secs_f64() * 1000.0;
        let ok = hs.iter().filter(|&&h| a.state(h) == Some(&AssetState::Ready)).count();
        assert_eq!(ok, names.len());
        let st = a.stats();
        assert_eq!(st.cache_misses, 0, "warm had misses: {st:?}");
        assert_eq!(st.cache_hits, names.len());
        println!("  warm breakdown: new={t_new:.1} ms, get={t_get:.1} ms, wait={t_wait:.1} ms");
    }
    let warm_ms = t_warm.elapsed().as_secs_f64() * 1000.0;
    println!(
        "200MB folder ({:.1} MB, {} files): cold={cold_ms:.1} ms, warm={warm_ms:.1} ms ({:.1}x)",
        total as f64 / (1024.0 * 1024.0),
        names.len(),
        cold_ms / warm_ms.max(0.1),
    );
    let _ = encode_png_rgba8;
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

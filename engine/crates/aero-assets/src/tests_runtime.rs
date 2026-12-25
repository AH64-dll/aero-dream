//! Runtime tests (30): non-blocking load, damaged files, cache warm start, hot reload, LRU, 1000 files.
use crate::tests_core::{sample_glb, sample_hdr, sample_png, sample_tga, sample_wav, temp_dir};
use crate::*;
use std::time::{Duration, Instant};

fn wait_for_ready(assets: &mut Assets, h: Handle) {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(5) {
        assets.poll();
        if matches!(assets.state(h), Some(AssetState::Ready | AssetState::Failed(_))) {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn get_returns_stand_in_without_blocking() {
    let dir = temp_dir("nonblock");
    let cache = temp_dir("nonblock_c");
    std::fs::write(dir.join("big.png"), sample_png(64, 64)).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let t0 = Instant::now();
    let h = a.get("big");
    assert!(t0.elapsed() < Duration::from_millis(50));
    assert!(matches!(a.state(h), Some(AssetState::Loading | AssetState::Ready)));
    wait_for_ready(&mut a, h);
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    assert!(matches!(a.asset(h), Some(LoadedAsset::Texture(_))));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn loads_png_with_wrong_extension_and_bc7_mips() {
    let dir = temp_dir("wrongext_png");
    let cache = temp_dir("wrongext_png_c");
    std::fs::write(dir.join("tex.bin"), sample_png(16, 16)).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("tex");
    wait_for_ready(&mut a, h);
    match a.asset(h).unwrap() {
        LoadedAsset::Texture(t) => {
            assert_eq!(t.format, Some(aero_codec::BcFormat::Bc7));
            assert!(t.mips.len() >= 4);
        }
        other => panic!("expected texture, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn normal_map_encodes_bc5_and_roughness_bc4() {
    let dir = temp_dir("bc5_bc4");
    let cache = temp_dir("bc5_bc4_c");
    std::fs::write(dir.join("wall_normal.png"), sample_png(16, 16)).unwrap();
    std::fs::write(dir.join("wall_rough.png"), sample_png(16, 16)).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let hn = a.get("wall_normal");
    let hr = a.get("wall_rough");
    a.wait_idle(Duration::from_secs(5));
    match a.asset(hn).unwrap() {
        LoadedAsset::Texture(t) => assert_eq!(t.format, Some(aero_codec::BcFormat::Bc5)),
        other => panic!("expected BC5, got {other:?}"),
    }
    match a.asset(hr).unwrap() {
        LoadedAsset::Texture(t) => assert_eq!(t.format, Some(aero_codec::BcFormat::Bc4)),
        other => panic!("expected BC4, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn loads_tga_hdr_wav_obj_glb_json_level_proc() {
    let dir = temp_dir("all_types");
    let cache = temp_dir("all_types_c");
    std::fs::write(dir.join("a.tga"), sample_tga(8, 8)).unwrap();
    std::fs::write(dir.join("b.hdr"), sample_hdr(8, 8)).unwrap();
    std::fs::write(dir.join("c.wav"), sample_wav(16000, 128)).unwrap();
    std::fs::write(dir.join("d.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    std::fs::write(dir.join("e.glb"), sample_glb()).unwrap();
    std::fs::write(dir.join("f.json"), r#"{"ok":true}"#).unwrap();
    std::fs::write(dir.join("g.lvl"), "level demo\nentity box 1 2 3 d.obj\n").unwrap();
    std::fs::write(dir.join("h.proc"), "proc 32\nbricks scale=4\nmoss 0.2\n").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let hs: Vec<_> = ["a", "b", "c", "d", "e", "f", "g", "h"].iter().map(|n| a.get(n)).collect();
    a.wait_idle(Duration::from_secs(10));
    for (i, &h) in hs.iter().enumerate() {
        assert_eq!(a.state(h), Some(&AssetState::Ready), "asset {i}: {:?}", a.error(h));
    }
    assert!(matches!(a.asset(hs[0]), Some(LoadedAsset::Texture(_))));
    assert!(matches!(a.asset(hs[1]), Some(LoadedAsset::Texture(_))));
    assert!(matches!(a.asset(hs[2]), Some(LoadedAsset::Audio(_))));
    assert!(matches!(a.asset(hs[3]), Some(LoadedAsset::Model(_))));
    assert!(matches!(a.asset(hs[4]), Some(LoadedAsset::Model(_))));
    assert!(matches!(a.asset(hs[5]), Some(LoadedAsset::Json { .. })));
    assert!(matches!(a.asset(hs[6]), Some(LoadedAsset::Level(_))));
    assert!(matches!(a.asset(hs[7]), Some(LoadedAsset::ProcMaterial(_))));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn damaged_png_reports_actionable_error() {
    let dir = temp_dir("dmg_png");
    let cache = temp_dir("dmg_png_c");
    std::fs::write(dir.join("bad.png"), b"\x89PNG\r\n\x1a\ncorrupt").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("bad");
    wait_for_ready(&mut a, h);
    match a.state(h).unwrap() {
        AssetState::Failed(e) => assert!(e.to_string().contains("Fix:")),
        other => panic!("expected failure, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn damaged_jpg_hdr_tga_wav_ogg_glb_ttf_json_level_proc() {
    let cases: [(&str, &[u8]); 10] = [
        ("bad.jpg", &[0xFF, 0xD8, 0xFF, 0xE0, 0x00]),
        ("bad.hdr", b"#?RADIANCE\ngarbage\n"),
        ("bad.tga", &[0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 8, 0, 8, 0, 32, 0, 1]),
        ("bad.wav", b"RIFF\x10\x00\x00\x00WAVEfmt "),
        ("bad.ogg", b"OggS\x00\x02\x00\x00broken"),
        ("bad.glb", b"glTF\x02\x00\x00\x00\xff\x00\x00\x00bad"),
        ("bad.ttf", b"\x00\x01\x00\x00\x00\x01\x00\x00"),
        ("bad.json", b"{not: valid}"),
        ("bad.lvl", b"level x\nentity only_one_arg\n"),
        ("bad.proc", b"proc 32\nnope_pattern\n"),
    ];
    let dir = temp_dir("dmg_all");
    let cache = temp_dir("dmg_all_c");
    for (name, data) in cases {
        std::fs::write(dir.join(name), data).unwrap();
    }
    let mut a = Assets::new(&dir, &cache);
    let hs: Vec<_> = cases.iter().map(|(n, _)| a.get(n)).collect();
    a.wait_idle(Duration::from_secs(5));
    for ((name, _), &h) in cases.iter().zip(&hs) {
        match a.state(h).unwrap() {
            AssetState::Failed(e) => assert!(!e.hint.is_empty(), "{name}: missing hint"),
            other => panic!("{name}: expected failure, got {other:?}"),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn damaged_gltf_reports_missing_external_textures() {
    let dir = temp_dir("miss_tex");
    let cache = temp_dir("miss_tex_c");
    let mut bin = Vec::new();
    for p in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&p.to_le_bytes());
    }
    std::fs::write(dir.join("mesh.bin"), &bin).unwrap();
    let gltf = format!(
        r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"mesh.bin","byteLength":{}}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}}],
        "images":[{{"uri":"skin.png"}}],"textures":[{{"source":0}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}}}}]}}]}}"#,
        bin.len()
    );
    std::fs::write(dir.join("robot.gltf"), gltf).unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("robot");
    wait_for_ready(&mut a, h);
    let r = a.report(h).unwrap();
    assert!(r.contains("1 texture missing: skin.png"), "report: {r}");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn empty_file_gives_clear_error() {
    let dir = temp_dir("empty_f");
    let cache = temp_dir("empty_f_c");
    std::fs::write(dir.join("zero.png"), b"").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("zero");
    wait_for_ready(&mut a, h);
    assert!(matches!(a.state(h), Some(AssetState::Failed(e)) if e.message.contains("empty")));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn missing_asset_suggests_near_name() {
    let dir = temp_dir("miss_near");
    let cache = temp_dir("miss_near_c");
    std::fs::write(dir.join("sword.obj"), "v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    let mut a = Assets::new(&dir, &cache);
    let h = a.get("swrod");
    match a.state(h).unwrap() {
        AssetState::Failed(e) => assert!(e.hint.contains("sword.obj")),
        other => panic!("expected Failed, got {other:?}"),
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn warm_start_reads_only_from_cache() {
    let dir = temp_dir("warm");
    let cache = temp_dir("warm_c");
    std::fs::write(dir.join("img.png"), sample_png(16, 16)).unwrap();
    std::fs::write(dir.join("sfx.wav"), sample_wav(16000, 128)).unwrap();
    std::fs::write(dir.join("cfg.json"), r#"{"v":1}"#).unwrap();
    std::fs::write(dir.join("mat.proc"), "proc 32\nstone\n").unwrap();
    std::fs::write(dir.join("mdl.glb"), sample_glb()).unwrap();
    {
        let mut cold = Assets::new(&dir, &cache);
        for n in ["img", "sfx", "cfg", "mat", "mdl"] {
            cold.get(n);
        }
        cold.wait_idle(Duration::from_secs(10));
        assert_eq!(cold.stats().cache_misses, 5);
        assert_eq!(cold.stats().cache_hits, 0);
    }
    {
        let mut warm = Assets::new(&dir, &cache);
        for n in ["img", "sfx", "cfg", "mat", "mdl"] {
            warm.get(n);
        }
        warm.wait_idle(Duration::from_secs(10));
        assert_eq!(warm.stats().cache_hits, 5);
        assert_eq!(warm.stats().cache_misses, 0);
    }
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn corrupted_cache_entry_rebuilds_cleanly() {
    let dir = temp_dir("corrupt_c_src");
    let cache = temp_dir("corrupt_c_dst");
    std::fs::write(dir.join("t.png"), sample_png(8, 8)).unwrap();
    {
        let mut a = Assets::new(&dir, &cache);
        a.get("t");
        a.wait_idle(Duration::from_secs(5));
    }
    // Flip a byte in every cache file.
    for entry in std::fs::read_dir(&cache).unwrap().flatten() {
        if entry.path().is_dir() {
            for f in std::fs::read_dir(entry.path()).unwrap().flatten() {
                let mut b = std::fs::read(f.path()).unwrap();
                let last = b.len() - 1;
                b[last] ^= 0xFF;
                std::fs::write(f.path(), b).unwrap();
            }
        }
    }
    let mut a2 = Assets::new(&dir, &cache);
    let h = a2.get("t");
    wait_for_ready(&mut a2, h);
    assert_eq!(a2.state(h), Some(&AssetState::Ready));
    assert_eq!(a2.stats().cache_misses, 1);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn unwritable_or_full_cache_still_loads_assets() {
    let dir = temp_dir("full_cache_src");
    let fake_cache = dir.join("not_a_dir");
    // Creating a regular file where cache directory is expected forces all cache writes to fail.
    std::fs::write(&fake_cache, b"blocker").unwrap();
    std::fs::write(dir.join("ok.json"), r#"{"alive":true}"#).unwrap();
    let mut a = Assets::new(&dir, &fake_cache);
    let h = a.get("ok");
    wait_for_ready(&mut a, h);
    assert_eq!(a.state(h), Some(&AssetState::Ready));
    let _ = std::fs::remove_dir_all(&dir);
}

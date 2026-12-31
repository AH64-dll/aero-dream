//! Core tests (34): content sniffing, errors, index/clashes/1000 files, proc seamlessness, pack, atlas.
use crate::*;
use aero_codec::{encode_png_rgba8, encode_wav, AudioBuffer, RgbaImage, WavFormat};
use aero_draw::SdfFont;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!("aero_assets_{tag}_{}_{}", std::process::id(), n));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    p
}

pub(crate) fn sample_png(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            px[o] = ((x * 255) / w.max(1)) as u8;
            px[o + 1] = ((y * 255) / h.max(1)) as u8;
            px[o + 2] = ((x ^ y) * 13) as u8;
            px[o + 3] = 255;
        }
    }
    encode_png_rgba8(&RgbaImage { width: w, height: h, pixels: px }).unwrap()
}

pub(crate) fn sample_wav(sr: u32, frames: usize) -> Vec<u8> {
    let samples: Vec<f32> = (0..frames).map(|i| aero_math::sin(i as f32 * 0.1) * 0.4).collect();
    encode_wav(&AudioBuffer { sample_rate: sr, channels: 1, samples }, WavFormat::Pcm16).unwrap()
}

pub(crate) fn sample_tga(w: u16, h: u16) -> Vec<u8> {
    let mut b = vec![0u8; 18 + (w as usize) * (h as usize) * 4];
    b[2] = 2;
    b[12..14].copy_from_slice(&w.to_le_bytes());
    b[14..16].copy_from_slice(&h.to_le_bytes());
    b[16] = 32;
    b[17] = 0x20;
    for p in b[18..].chunks_exact_mut(4) {
        p.copy_from_slice(&[64, 128, 220, 255]);
    }
    b
}

pub(crate) fn sample_hdr(w: u32, h: u32) -> Vec<u8> {
    let mut b = format!("#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y {h} +X {w}\n").into_bytes();
    for _ in 0..(w * h) {
        b.extend_from_slice(&[128, 128, 128, 128]);
    }
    b
}

pub(crate) fn sample_glb() -> Vec<u8> {
    let mut bin = Vec::new();
    for p in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
        bin.extend_from_slice(&p.to_le_bytes());
    }
    for i in [0u16, 1, 2] {
        bin.extend_from_slice(&i.to_le_bytes());
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let json = format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0]}}],
        "nodes":[{{"name":"Root","mesh":0}}],"buffers":[{{"byteLength":{}}}],
        "bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":36}},
                       {{"buffer":0,"byteOffset":36,"byteLength":6}}],
        "accessors":[{{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}},
                     {{"bufferView":1,"componentType":5123,"count":3,"type":"SCALAR"}}],
        "meshes":[{{"primitives":[{{"attributes":{{"POSITION":0}},"indices":1}}]}}]}}"#,
        bin.len()
    );
    let mut jb = json.into_bytes();
    while jb.len() % 4 != 0 {
        jb.push(b' ');
    }
    let total = 12 + 8 + jb.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(jb.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&jb);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}

#[test]
fn sniff_png_regardless_of_extension() {
    assert_eq!(detect_kind(&sample_png(4, 4)).unwrap(), AssetKind::Png);
}

#[test]
fn sniff_jpg_magic() {
    assert_eq!(detect_kind(&[0xFF, 0xD8, 0xFF, 0xE0, 0, 16]).unwrap(), AssetKind::Jpg);
}

#[test]
fn sniff_hdr_magic() {
    assert_eq!(detect_kind(&sample_hdr(2, 2)).unwrap(), AssetKind::Hdr);
}

#[test]
fn sniff_tga_header() {
    assert_eq!(detect_kind(&sample_tga(4, 4)).unwrap(), AssetKind::Tga);
}

#[test]
fn sniff_wav_magic() {
    assert_eq!(detect_kind(&sample_wav(16000, 64)).unwrap(), AssetKind::Wav);
}

#[test]
fn sniff_ogg_magic() {
    assert_eq!(detect_kind(b"OggS\x00\x02\x00\x00data").unwrap(), AssetKind::Ogg);
}

#[test]
fn sniff_ttf_and_otf_magic() {
    assert_eq!(detect_kind(b"\x00\x01\x00\x00\x00\x0a").unwrap(), AssetKind::Ttf);
    assert_eq!(detect_kind(b"OTTO\x00\x0a\x00\x00").unwrap(), AssetKind::Otf);
}

#[test]
fn sniff_glb_and_gltf() {
    assert_eq!(detect_kind(&sample_glb()).unwrap(), AssetKind::Glb);
    let gltf = br#"{"asset":{"version":"2.0"},"meshes":[]}"#;
    assert_eq!(detect_kind(gltf).unwrap(), AssetKind::Gltf);
}

#[test]
fn sniff_obj_json_level_and_proc() {
    assert_eq!(detect_kind(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap(), AssetKind::Obj);
    assert_eq!(detect_kind(br#"{"hp": 100}"#).unwrap(), AssetKind::Json);
    assert_eq!(detect_kind(b"level courtyard\nentity hero 0 1 2 robot\n").unwrap(), AssetKind::Level);
    assert_eq!(detect_kind(b"proc 64\nbricks scale=4\n").unwrap(), AssetKind::ProcMaterial);
}

#[test]
fn sniff_rejects_empty_and_whitespace() {
    assert!(!detect_kind(b"").unwrap_err().hint.is_empty());
    assert!(!detect_kind(b"   \n\t ").unwrap_err().hint.is_empty());
}

#[test]
fn sniff_rejects_broken_json_and_unknown_binary() {
    let e1 = detect_kind(b"{broken json").unwrap_err();
    assert!(e1.message.contains("JSON") && !e1.hint.is_empty());
    let e2 = detect_kind(&[0xDE, 0xAD, 0xBE, 0xEF, 0x01, 0x02]).unwrap_err();
    assert!(e2.message.contains("unrecognized") && !e2.hint.is_empty());
}

#[test]
fn explain_error_includes_actionable_hint_all_kinds() {
    let kinds = [
        AssetKind::Png, AssetKind::Jpg, AssetKind::Hdr, AssetKind::Tga, AssetKind::Wav,
        AssetKind::Ogg, AssetKind::Glb, AssetKind::Gltf, AssetKind::Obj, AssetKind::Ttf,
        AssetKind::Otf, AssetKind::ProcMaterial, AssetKind::Json, AssetKind::Level,
    ];
    for k in kinds {
        let e = explain_error(k, "x", "bad");
        assert!(e.to_string().contains("Fix:"));
    }
}

#[test]
fn index_finds_nested_with_or_without_extension() {
    let d = temp_dir("idx_nest");
    std::fs::create_dir_all(d.join("a/b/c")).unwrap();
    std::fs::write(d.join("a/b/c/Knight.GLB"), b"x").unwrap();
    let idx = FolderIndex::scan(&d);
    assert_eq!(idx.resolve("knight").unwrap().rel_path, "a/b/c/Knight.GLB");
    assert_eq!(idx.resolve("Knight.glb").unwrap().rel_path, "a/b/c/Knight.GLB");
    assert_eq!(idx.resolve("a/b/c/knight").unwrap().rel_path, "a/b/c/Knight.GLB");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn index_reports_name_clashes_and_resolves_with_folder() {
    let d = temp_dir("idx_clash");
    std::fs::create_dir_all(d.join("red")).unwrap();
    std::fs::create_dir_all(d.join("blue")).unwrap();
    std::fs::write(d.join("red/crate.obj"), b"x").unwrap();
    std::fs::write(d.join("blue/crate.obj"), b"x").unwrap();
    let idx = FolderIndex::scan(&d);
    assert_eq!(idx.clashes().len(), 1);
    let err = idx.resolve("crate").unwrap_err();
    assert!(err.message.contains("ambiguous") && err.message.contains("red/crate.obj"));
    assert_eq!(idx.resolve("blue/crate").unwrap().rel_path, "blue/crate.obj");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn index_suggests_near_names_on_typo() {
    let d = temp_dir("idx_near");
    std::fs::write(d.join("robot.glb"), b"x").unwrap();
    std::fs::write(d.join("rocket.glb"), b"x").unwrap();
    std::fs::write(d.join("table.obj"), b"x").unwrap();
    let idx = FolderIndex::scan(&d);
    let err = idx.resolve("robt").unwrap_err();
    assert!(err.hint.contains("robot.glb"), "got hint: {}", err.hint);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn index_handles_1000_files() {
    let d = temp_dir("idx_1000");
    for g in 0..10 {
        std::fs::create_dir_all(d.join(format!("g{g}"))).unwrap();
    }
    for i in 0..1000 {
        let p = d.join(format!("g{}/asset_{i:04}.json", i % 10));
        std::fs::write(p, b"{}").unwrap();
    }
    let idx = FolderIndex::scan(&d);
    assert_eq!(idx.entries.len(), 1000);
    assert_eq!(idx.resolve("asset_0777").unwrap().rel_path, "g7/asset_0777.json");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn index_skips_symlinks() {
    let d = temp_dir("idx_sym");
    std::fs::write(d.join("real.json"), b"{}").unwrap();
    #[cfg(unix)]
    let _ = std::os::unix::fs::symlink(d.join("real.json"), d.join("link.json"));
    let idx = FolderIndex::scan(&d);
    assert_eq!(idx.entries.len(), 1);
    let _ = std::fs::remove_dir_all(&d);
}

fn check_seamless(maps: &ProcMaps) {
    let s = maps.width as usize;
    let mut h_diff_sum = 0u64;
    for y in 0..s {
        let l = maps.height_map[y * s] as i32;
        let r = maps.height_map[y * s + s - 1] as i32;
        h_diff_sum += (l - r).abs() as u64;
    }
    let mut v_diff_sum = 0u64;
    for x in 0..s {
        let t = maps.height_map[x] as i32;
        let b = maps.height_map[(s - 1) * s + x] as i32;
        v_diff_sum += (t - b).abs() as u64;
    }
    // Periodic patterns keep seam edge jumps modest relative to full 255 range.
    assert!(h_diff_sum / s as u64 <= 80, "h seam jump={}", h_diff_sum / s as u64);
    assert!(v_diff_sum / s as u64 <= 80, "v seam jump={}", v_diff_sum / s as u64);
    assert_eq!(maps.albedo.len(), s * s * 4);
    assert_eq!(maps.normal.len(), s * s * 4);
    assert_eq!(maps.roughness.len(), s * s);
    assert_eq!(maps.height_map.len(), s * s);
}

#[test]
fn proc_noise_seamless() {
    check_seamless(&generate_proc_maps(&parse_proc_spec("proc 32\nnoise scale=4").unwrap()));
}

#[test]
fn proc_bricks_seamless() {
    check_seamless(&generate_proc_maps(&parse_proc_spec("proc 32\nbricks scale=4").unwrap()));
}

#[test]
fn proc_planks_seamless() {
    check_seamless(&generate_proc_maps(&parse_proc_spec("proc 32\nplanks scale=4").unwrap()));
}

#[test]
fn proc_stone_seamless() {
    check_seamless(&generate_proc_maps(&parse_proc_spec("proc 32\nstone scale=4").unwrap()));
}

#[test]
fn proc_scratches_seamless() {
    check_seamless(&generate_proc_maps(&parse_proc_spec("proc 32\nscratches scale=4").unwrap()));
}

#[test]
fn proc_moss_and_rust_layered() {
    let spec = parse_proc_spec("proc 32 seed=9 strength=3\nstone scale=4\nmoss 0.5\nrust 0.4").unwrap();
    let maps = generate_proc_maps(&spec);
    check_seamless(&maps);
    assert_eq!(spec.overlays.len(), 2);
}

#[test]
fn proc_rejects_empty_and_unknown_pattern() {
    assert!(parse_proc_spec("proc 64\n# comment\n").is_err());
    assert!(parse_proc_spec("proc 64\nlava_unicorn\n").is_err());
}

#[test]
fn proc_deterministic_across_runs() {
    let s = parse_proc_spec("proc 32 seed=42\nbricks scale=4\nmoss 0.2").unwrap();
    let a = generate_proc_maps(&s);
    let b = generate_proc_maps(&s);
    assert_eq!(a.albedo, b.albedo);
    assert_eq!(a.normal, b.normal);
}

#[test]
fn proc_tint_changes_albedo() {
    let a = generate_proc_maps(&parse_proc_spec("proc 32\nnoise").unwrap());
    let b = generate_proc_maps(&parse_proc_spec("proc 32\nnoise color=1.0,0.0,0.0").unwrap());
    assert_ne!(a.albedo, b.albedo);
}

#[test]
fn pack_build_mmap_roundtrip_and_determinism() {
    let d = temp_dir("pack_rt");
    let p = d.join("game.apck");
    let a = sample_png(8, 8);
    let b = b"hello world pack payload".to_vec();
    let entries = [("z/two.bin", b.as_slice()), ("a/one.png", a.as_slice())];
    assert_eq!(build_pack(&entries), build_pack(&[entries[1], entries[0]]));
    write_pack(&p, &entries).unwrap();
    let pack = Pack::open(&p).unwrap();
    assert_eq!(pack.len(), 2);
    assert_eq!(pack.names(), vec!["a/one.png", "z/two.bin"]);
    assert_eq!(pack.get("a/one.png").unwrap(), a.as_slice());
    assert_eq!(pack.get_verified("z/two.bin").unwrap(), b.as_slice());
    #[cfg(all(unix, not(feature = "rattle")))]
    assert!(pack.is_mapped);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn pack_rejects_tampered_and_truncated() {
    let mut raw = build_pack(&[("a", b"secret")]);
    assert!(Pack::from_bytes(raw[..16].to_vec()).is_err());
    let last = raw.len() - 1;
    raw[last] ^= 0x55;
    let err = Pack::from_bytes(raw).err().unwrap();
    assert!(err.message.contains("hash") || err.message.contains("integrity"));
}

#[test]
fn pack_rejects_bad_magic_and_version() {
    let mut raw = build_pack(&[("a", b"ok")]);
    raw[0] = b'X';
    assert!(Pack::from_bytes(raw.clone()).is_err());
    raw[0] = b'A';
    raw[4] = 99;
    assert!(Pack::from_bytes(raw).is_err());
}

#[test]
fn pack_handles_empty_and_missing_entry() {
    let p = Pack::from_bytes(build_pack(&[])).unwrap();
    assert!(p.is_empty());
    assert!(p.get("nope").is_none());
    assert!(p.get_verified("nope").is_err());
}

#[test]
fn sprite_atlas_packs_dedups_overflows_and_clears() {
    let mut at = SpriteAtlas::new(32, 32);
    let px = vec![255u8; 8 * 8 * 4];
    let u1 = at.insert("hero", 8, 8, &px).unwrap();
    assert_eq!(at.insert("hero", 8, 8, &px), Some(u1));
    assert!(at.insert("too_big", 64, 64, &vec![0u8; 64 * 64 * 4]).is_none());
    assert_eq!(at.sprite_count(), 1);
    at.clear();
    assert_eq!(at.sprite_count(), 0);
}

#[test]
fn dynamic_sdf_font_implements_trait_and_arabic() {
    let paths = [
        "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
    ];
    let Some(bytes) = paths.iter().find_map(|p| std::fs::read(p).ok()) else {
        return;
    };
    let font = aero_font::Font::parse(bytes, 0).unwrap();
    let mut sdf = DynamicSdfFont::new(font, 512, 512, 32);
    let g = sdf.glyph_sdf('A', 24.0);
    assert!(g.advance > 0.0 && g.w > 0.0);
    let (w, h, r8) = sdf.atlas_r8();
    assert_eq!(r8.len(), (w * h) as usize);
    assert!(r8.iter().any(|&v| v > 128));
    assert!(r8.iter().any(|&v| v < 128));
    let positioned = sdf.shape_text("Hello", 24.0, None);
    assert_eq!(positioned.len(), 5);
}

#[test]
fn dynamic_sdf_font_shapes_arabic_joining() {
    let paths = [
        "/usr/share/fonts/google-noto-vf/NotoNaskhArabic[wght].ttf",
        "/usr/share/fonts/google-noto/NotoNaskhArabic-Regular.ttf",
        "/usr/share/fonts/google-droid-sans-fonts/DroidKufi-Regular.ttf",
    ];
    let Some(bytes) = paths.iter().find_map(|p| std::fs::read(p).ok()) else {
        return;
    };
    let font = aero_font::Font::parse(bytes, 0).unwrap();
    let mut sdf = DynamicSdfFont::new(font, 512, 512, 32);
    let shaped = sdf.shape_text("سلام", 28.0, Some(1));
    assert!(!shaped.is_empty());
    assert!(sdf.cached_count() > 0);
}

#[test]
fn report_format_matches_agent_style() {
    let model = aero_model::load_gltf(&sample_glb(), &mut |_| {
        Err(aero_model::ModelError::new("none"))
    })
    .unwrap();
    let parts = model.extract_parts().unwrap();
    let cooked = crate::amod_build::cook_full_model(
        &model,
        &parts,
        &["skin.png".to_string(), "bump.png".to_string()],
        &aero_jobs::Pool::new(1),
    )
    .unwrap();
    let a = LoadedAsset::Model(ModelAsset { key: String::new(), left_out: Vec::new(),
        cooked: std::sync::Arc::new(cooked),
        model: None,
        parts: None,
        missing_textures: vec!["skin.png".to_string(), "bump.png".to_string()],
        triangles: 48_200,
        bone_count: 41,
    });
    let r = format_report("robot.glb", &a);
    assert!(r.contains("1 part") && r.contains("48,200 triangles") && r.contains("41 bones"));
    assert!(r.contains("2 textures missing: skin.png, bump.png"), "got: {r}");
}

#[test]
fn report_formats_all_other_kinds() {
    let tex = LoadedAsset::Texture(TextureAsset {
        width: 64, height: 64, format: Some(aero_codec::BcFormat::Bc7), srgb: true,
        cutout_alpha: false, mips: vec![vec![0u8; 4096]], cooked: Vec::new(), atex: Vec::new(),
    });
    assert!(format_report("wall.png", &tex).contains("BC7 sRGB"));
    let lvl = LoadedAsset::Level(LevelAsset {
        name: "arena".into(), entities: Vec::new(), raw: String::new(),
    });
    assert!(format_report("a.lvl", &lvl).contains("arena"));
}

#[test]
fn cache_key_changes_with_content_and_deps() {
    let d = temp_dir("cache_key");
    let c = DiskCache::new(&d);
    let k1 = c.key_for("a.png", b"111", b"");
    let k2 = c.key_for("a.png", b"222", b"");
    let k3 = c.key_for("a.png", b"111", b"dep");
    assert_ne!(k1, k2);
    assert_ne!(k1, k3);
    let _ = std::fs::remove_dir_all(&d);
}

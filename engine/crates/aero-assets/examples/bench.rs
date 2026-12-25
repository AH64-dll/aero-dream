//! Cold vs warm start benchmark for a 200-file mixed asset folder.
use aero_assets::{AssetState, Assets};
use aero_codec::{encode_png_rgba8, encode_wav, AudioBuffer, RgbaImage, WavFormat};
use std::path::Path;
use std::time::{Duration, Instant};

fn make_png(seed: u32, size: u32) -> Vec<u8> {
    let mut px = vec![0u8; (size * size * 4) as usize];
    for y in 0..size {
        for x in 0..size {
            let o = ((y * size + x) * 4) as usize;
            px[o] = ((x * 7 + seed * 13) & 255) as u8;
            px[o + 1] = ((y * 11 + seed * 17) & 255) as u8;
            px[o + 2] = (((x ^ y) * 5 + seed * 29) & 255) as u8;
            px[o + 3] = 255;
        }
    }
    encode_png_rgba8(&RgbaImage { width: size, height: size, pixels: px }).unwrap()
}

fn make_wav(seed: u32) -> Vec<u8> {
    let sr = 22_050;
    let freq = 0.05 + (seed % 10) as f32 * 0.01;
    let samples: Vec<f32> = (0..1024).map(|i| aero_math::sin(i as f32 * freq) * 0.5).collect();
    encode_wav(&AudioBuffer { sample_rate: sr, channels: 1, samples }, WavFormat::Pcm16).unwrap()
}

fn make_glb(seed: u32) -> Vec<u8> {
    let s = 1.0 + (seed % 5) as f32 * 0.25;
    let mut bin = Vec::new();
    for p in [0.0f32, 0.0, 0.0, s, 0.0, 0.0, 0.0, s, 0.0] {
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
        "nodes":[{{"name":"N{seed}","mesh":0}}],"buffers":[{{"byteLength":{}}}],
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

fn populate_200(dir: &Path) -> Vec<String> {
    std::fs::create_dir_all(dir.join("tex")).unwrap();
    std::fs::create_dir_all(dir.join("sfx")).unwrap();
    std::fs::create_dir_all(dir.join("mdl")).unwrap();
    std::fs::create_dir_all(dir.join("data")).unwrap();
    let mut names = Vec::with_capacity(200);
    for i in 0..80u32 {
        let name = format!("tex_{i:03}");
        std::fs::write(dir.join(format!("tex/{name}.png")), make_png(i, 32)).unwrap();
        names.push(name);
    }
    for i in 0..40u32 {
        let name = format!("sfx_{i:03}");
        std::fs::write(dir.join(format!("sfx/{name}.wav")), make_wav(i)).unwrap();
        names.push(name);
    }
    for i in 0..30u32 {
        let name = format!("mdl_{i:03}");
        std::fs::write(dir.join(format!("mdl/{name}.glb")), make_glb(i)).unwrap();
        names.push(name);
    }
    for i in 0..20u32 {
        let name = format!("proc_{i:03}");
        let pat = ["bricks", "planks", "stone", "scratches", "noise"][(i % 5) as usize];
        let txt = format!("proc 32 seed={i}\n{pat} scale=4\nmoss 0.2\n");
        std::fs::write(dir.join(format!("data/{name}.proc")), txt).unwrap();
        names.push(name);
    }
    for i in 0..20u32 {
        let name = format!("cfg_{i:03}");
        std::fs::write(dir.join(format!("data/{name}.json")), format!(r#"{{"id":{i}}}"#)).unwrap();
        names.push(name);
    }
    for i in 0..10u32 {
        let name = format!("lvl_{i:03}");
        let txt = format!("level stage_{i}\nentity player 0 1 0 mdl_000\n");
        std::fs::write(dir.join(format!("data/{name}.lvl")), txt).unwrap();
        names.push(name);
    }
    names
}

fn main() {
    let base = std::env::temp_dir().join(format!("aero_assets_bench_{}", std::process::id()));
    let dir = base.join("assets");
    let cache = base.join("cache");
    let _ = std::fs::remove_dir_all(&base);
    let names = populate_200(&dir);

    let t0 = Instant::now();
    let mut cold = Assets::new(&dir, &cache);
    let hs: Vec<_> = names.iter().map(|n| cold.get(n)).collect();
    cold.wait_idle(Duration::from_secs(60));
    let cold_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let cold_ready = hs.iter().filter(|&&h| cold.state(h) == Some(&AssetState::Ready)).count();
    let cold_stats = cold.stats();
    drop(cold);

    let t1 = Instant::now();
    let mut warm = Assets::new(&dir, &cache);
    let hs2: Vec<_> = names.iter().map(|n| warm.get(n)).collect();
    warm.wait_idle(Duration::from_secs(60));
    let warm_ms = t1.elapsed().as_secs_f64() * 1000.0;
    let warm_ready = hs2.iter().filter(|&&h| warm.state(h) == Some(&AssetState::Ready)).count();
    let warm_stats = warm.stats();
    drop(warm);

    println!(
        "200 mixed files: cold {cold_ms:.1} ms ({cold_ready}/200, hits={}, misses={}) | \
         warm {warm_ms:.1} ms ({warm_ready}/200, hits={}, misses={})",
        cold_stats.cache_hits,
        cold_stats.cache_misses,
        warm_stats.cache_hits,
        warm_stats.cache_misses
    );
    let _ = std::fs::remove_dir_all(&base);
}

//! Benchmarks for `aero-codec`: hashes, ALZ1, DEFLATE/inflate, zlib, PNG, and BC encoders.
use aero_codec::*;
use aero_jobs::Pool;
use std::hint::black_box;
use std::time::Instant;

fn make_realistic_bytes(size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(size);
    let words = [
        "pub fn ", "let mut ", "match ", "return Ok(", "Err(CodecError::", "self.pos",
        "offset", "buffer", "indices", "normal", "tangent", "cluster", "meshlet",
        "alpha", "beta", "gamma", "delta", "shader", "vulkan", "vertex", "pixel",
        "0xFF", "1024", "4096", "32768", "Vec3::new(", "f32", "usize", "u32",
    ];
    let mut seed = 0x1337_CAFE_BABE_1234u64;
    let mut next = || -> usize {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) as usize
    };
    while out.len() < size {
        let w = words[next() % words.len()];
        out.extend_from_slice(w.as_bytes());
        let sep = match next() % 6 {
            0 => b"\n    ".as_slice(),
            1 => b", ".as_slice(),
            2 => b" = ".as_slice(),
            3 => b";\n".as_slice(),
            4 => b" + ".as_slice(),
            _ => b" ".as_slice(),
        };
        out.extend_from_slice(sep);
    }
    out.truncate(size);
    out
}

fn mb_per_s(bytes: usize, iters: u32, elapsed_s: f64) -> f64 {
    (bytes as f64 * iters as f64) / (1024.0 * 1024.0) / elapsed_s
}

fn main() {
    let data = make_realistic_bytes(2 * 1024 * 1024);
    let iters = 30u32;

    let t = Instant::now();
    for _ in 0..iters { black_box(crc32(&data)); }
    println!("crc32        {:8.1} MB/s", mb_per_s(data.len(), iters, t.elapsed().as_secs_f64()));

    let t = Instant::now();
    for _ in 0..iters { black_box(hash64(&data)); }
    println!("hash64       {:8.1} MB/s", mb_per_s(data.len(), iters, t.elapsed().as_secs_f64()));

    let t = Instant::now();
    for _ in 0..10u32 { black_box(sha256(&data)); }
    println!("sha256       {:8.1} MB/s", mb_per_s(data.len(), 10, t.elapsed().as_secs_f64()));

    let t = Instant::now();
    let lz_c = lz_compress(&data);
    println!(
        "alz1 comp    {:8.1} MB/s  ({:.1}% ratio)",
        mb_per_s(data.len(), 1, t.elapsed().as_secs_f64()),
        100.0 * lz_c.len() as f64 / data.len() as f64
    );

    let t = Instant::now();
    for _ in 0..iters { black_box(lz_decompress(&lz_c, data.len()).unwrap()); }
    println!(
        "alz1 decomp  {:8.1} MB/s  (with hash64)",
        mb_per_s(data.len(), iters, t.elapsed().as_secs_f64())
    );

    let t = Instant::now();
    for _ in 0..iters { black_box(lz_decompress_unchecked(&lz_c, data.len()).unwrap()); }
    println!("alz1 rawdec  {:8.1} MB/s", mb_per_s(data.len(), iters, t.elapsed().as_secs_f64()));

    let t = Instant::now();
    let def_c = deflate_compress(&data, 6);
    println!(
        "deflate l6   {:8.1} MB/s  ({:.1}% ratio)",
        mb_per_s(data.len(), 1, t.elapsed().as_secs_f64()),
        100.0 * def_c.len() as f64 / data.len() as f64
    );

    let t = Instant::now();
    for _ in 0..iters { black_box(deflate_decompress(&def_c, data.len()).unwrap()); }
    println!("inflate      {:8.1} MB/s", mb_per_s(data.len(), iters, t.elapsed().as_secs_f64()));

    let z_c = zlib_compress(&data, 6);
    let t = Instant::now();
    for _ in 0..iters { black_box(zlib_decompress(&z_c, data.len()).unwrap()); }
    println!("zlib decomp  {:8.1} MB/s", mb_per_s(data.len(), iters, t.elapsed().as_secs_f64()));

    let (w, h) = (1024u32, 1024u32);
    let mut px = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            px[o] = (x & 255) as u8;
            px[o + 1] = (y & 255) as u8;
            px[o + 2] = ((x ^ y) & 255) as u8;
            px[o + 3] = 255;
        }
    }
    let img = RgbaImage { width: w, height: h, pixels: px };
    let pool = Pool::for_this_machine();
    let t = Instant::now();
    let bc1 = encode_bc1(&img, false, &pool).unwrap();
    println!("bc1 1024x1024 {:7.2} ms  ({} bytes)", t.elapsed().as_secs_f64() * 1000.0, bc1.len());
    let t = Instant::now();
    let bc7 = encode_bc7(&img, &pool).unwrap();
    println!("bc7 1024x1024 {:7.2} ms  ({} bytes)", t.elapsed().as_secs_f64() * 1000.0, bc7.len());
    let png = encode_png_rgba8(&img).unwrap();
    let t = Instant::now();
    black_box(decode_png(&png, 16 * 1024 * 1024).unwrap());
    println!("png dec 1024  {:7.2} ms  ({} bytes)", t.elapsed().as_secs_f64() * 1000.0, png.len());
}

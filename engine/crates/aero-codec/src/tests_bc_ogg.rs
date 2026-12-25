//! Tests for BC1/3/4/5/7 encoders & decoders, mip chains, Vorbis IMDCT, and Ogg Vorbis streaming.
use crate::bc::{encode_bc1, encode_bc3, encode_bc4, encode_bc5};
use crate::bc7::encode_bc7;
use crate::bc7_dec::decode_bc7;
use crate::bc_dec::{decode_bc1, decode_bc3, decode_bc4, decode_bc5};
use crate::image::RgbaImage;
use crate::mip::{generate_mip_chain, MipKind};
use crate::ogg::decode_ogg_vorbis;
use crate::vorbis_bits::{imdct_ref, Imdct};
use aero_jobs::Pool;
use aero_math::sin;

fn sample_image(w: u32, h: u32) -> RgbaImage {
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            pixels[o] = ((x * 255) / (w - 1).max(1)) as u8;
            pixels[o + 1] = ((y * 255) / (h - 1).max(1)) as u8;
            pixels[o + 2] = (((x ^ y) * 9) & 255) as u8;
            pixels[o + 3] = if (x + y) % 11 == 0 { 64 } else { 255 };
        }
    }
    RgbaImage { width: w, height: h, pixels }
}

fn mse(a: &[u8], b: &[u8], alpha: bool) -> f64 {
    let mut sum = 0.0f64;
    let mut cnt = 0.0f64;
    for (pa, pb) in a.chunks_exact(4).zip(b.chunks_exact(4)) {
        let lim = if alpha { 4 } else { 3 };
        for c in 0..lim {
            let d = pa[c] as f64 - pb[c] as f64;
            sum += d * d;
            cnt += 1.0;
        }
    }
    sum / cnt.max(1.0)
}

#[test]
fn bc_formats_quality_and_parallel_determinism() {
    let pool1 = Pool::new(1);
    let pool4 = Pool::new(4);
    let mut img = sample_image(37, 29);
    // Opaque variant for BC1/BC7 mode 1 testing.
    for p in img.pixels.chunks_exact_mut(4) {
        p[3] = 255;
    }
    let bc1_a = encode_bc1(&img, false, &pool1).unwrap();
    let bc1_b = encode_bc1(&img, false, &pool4).unwrap();
    assert_eq!(bc1_a, bc1_b);
    let d1 = decode_bc1(img.width, img.height, &bc1_a, 65536).unwrap();
    let e1 = mse(&img.pixels, &d1.pixels, false);
    assert!(e1 < 250.0, "BC1 MSE too high: {e1}");

    let bc7_op = encode_bc7(&img, &pool4).unwrap();
    let d7_op = decode_bc7(img.width, img.height, &bc7_op, 65536).unwrap();
    let e7_op = mse(&img.pixels, &d7_op.pixels, true);
    assert!(e7_op < 60.0 && e7_op <= e1, "BC7 opaque MSE={e7_op} vs BC1={e1}");

    // Translucent variant for BC3 and BC7 mode 5/6.
    let aimg = sample_image(37, 29);
    let bc3 = encode_bc3(&aimg, &pool4).unwrap();
    let d3 = decode_bc3(aimg.width, aimg.height, &bc3, 65536).unwrap();
    assert!(mse(&aimg.pixels, &d3.pixels, true) < 250.0);

    let bc7 = encode_bc7(&aimg, &pool4).unwrap();
    assert_eq!(bc7, encode_bc7(&aimg, &pool1).unwrap());
    let d7 = decode_bc7(aimg.width, aimg.height, &bc7, 65536).unwrap();
    let e7 = mse(&aimg.pixels, &d7.pixels, true);
    assert!(e7 < 90.0, "BC7 RGBA MSE too high: {e7}");

    // BC4 & BC5.
    let r: Vec<u8> = aimg.pixels.chunks_exact(4).map(|p| p[0]).collect();
    let bc4 = encode_bc4(aimg.width, aimg.height, &r, &pool4).unwrap();
    let d4 = decode_bc4(aimg.width, aimg.height, &bc4, 65536).unwrap();
    let e4: f64 = r
        .iter()
        .zip(d4.pixels.chunks_exact(4))
        .map(|(&x, p)| (x as f64 - p[0] as f64).powi(2))
        .sum::<f64>()
        / r.len() as f64;
    assert!(e4 < 10.0, "BC4 MSE too high: {e4}");

    let rg: Vec<u8> = aimg.pixels.chunks_exact(4).flat_map(|p| [p[0], p[1]]).collect();
    let bc5 = encode_bc5(aimg.width, aimg.height, &rg, &pool4).unwrap();
    let d5 = decode_bc5(aimg.width, aimg.height, &bc5, 65536).unwrap();
    assert_eq!((d5.width, d5.height), (aimg.width, aimg.height));

    // Reject size mismatch / output limit.
    assert!(decode_bc1(37, 29, &bc1_a[..8], 65536).is_err());
    assert!(decode_bc7(37, 29, &bc7, 16).is_err());
}

#[test]
fn mip_srgb_and_normal_renormalize() {
    // Alternating black and white in sRGB should average to ~188 in sRGB (0.5 linear), not 127!
    let base = RgbaImage {
        width: 2,
        height: 2,
        pixels: vec![0, 0, 0, 255, 255, 255, 255, 255, 255, 255, 255, 255, 0, 0, 0, 255],
    };
    let srgb = generate_mip_chain(&base, MipKind::ColorSrgb);
    assert_eq!(srgb.len(), 2);
    assert!((srgb[1].pixels[0] as i32 - 188).abs() <= 2, "got {}", srgb[1].pixels[0]);

    let lin = generate_mip_chain(&base, MipKind::Linear);
    assert!((lin[1].pixels[0] as i32 - 128).abs() <= 1);

    // Opposite X tilted normals average to straight up (0, 0, 1) -> (128, 128, 255).
    let nbase = RgbaImage {
        width: 2,
        height: 1,
        pixels: vec![218, 128, 218, 255, 38, 128, 218, 255],
    };
    let nmip = generate_mip_chain(&nbase, MipKind::NormalMap);
    assert_eq!(nmip.len(), 2);
    assert!((nmip[1].pixels[2] as i32 - 255).abs() <= 1);
}

#[test]
fn vorbis_imdct_matches_reference() {
    for &n in &[64usize, 256, 512] {
        let half = n / 2;
        let spec: Vec<f32> =
            (0..half).map(|k| sin(k as f32 * 0.37) * (1.0 - k as f32 / half as f32)).collect();
        let mut expected = vec![0.0f32; n];
        imdct_ref(&spec, &mut expected);
        let mut got = vec![0.0f32; n];
        Imdct::new(n).transform(&spec, &mut got);
        let max_err = expected.iter().zip(got.iter()).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
        assert!(max_err < 3e-3, "IMDCT n={n} max_err={max_err}");
    }
}

#[test]
fn ogg_rejects_bad_input() {
    assert!(decode_ogg_vorbis(b"", 1024).is_err());
    assert!(decode_ogg_vorbis(b"not an ogg stream at all", 1024).is_err());
}

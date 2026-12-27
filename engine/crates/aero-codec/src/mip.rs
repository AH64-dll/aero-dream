//! Mip chain generation: sRGB, linear, normal maps, Toksvig ORM variance, and cutout alpha coverage.
use crate::image::RgbaImage;
use aero_math::powf;

/// Filtering interpretation for RGBA8 mip-chain downsampling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MipKind {
    ColorSrgb,
    Linear,
    NormalMap,
}

fn srgb_to_linear(u: u8) -> f32 {
    let s = u as f32 / 255.0;
    if s <= 0.04045 { s / 12.92 } else { powf((s + 0.055) / 1.055, 2.4) }
}

/// The byte for some light. Pictures are large and powers slow, so it looks up from which light on each byte is the closest.
fn linear_to_srgb(x: f32) -> u8 {
    const STEPS: usize = 1024;
    static TABLE: std::sync::OnceLock<([f32; 257], [u8; STEPS + 1])> = std::sync::OnceLock::new();
    let (from, first) = TABLE.get_or_init(|| {
        let from: [f32; 257] = std::array::from_fn(|k| {
            let s = (k as f32 - 0.5) / 255.0;
            if k == 256 { f32::MAX } else if s <= 0.04045 { s / 12.92 } else { powf((s + 0.055) / 1.055, 2.4) }
        });
        let below = |light: f32| from.iter().rposition(|f| *f <= light).unwrap_or(0) as u8;
        (from, std::array::from_fn(|i| below((i as f32 / STEPS as f32) * (i as f32 / STEPS as f32) * 0.999_999)))
    });
    let c = x.clamp(0.0, 1.0);
    let mut byte = first[(c.sqrt() * STEPS as f32) as usize];
    while c >= from[byte as usize + 1] {
        byte += 1;
    }
    byte
}

/// Generates a full mip chain down to `1x1` starting with a clone of `base`.
pub fn generate_mip_chain(base: &RgbaImage, kind: MipKind) -> Vec<RgbaImage> {
    let mut chain = Vec::new();
    if base.width == 0 || base.height == 0 {
        return chain;
    }
    chain.push(base.clone());
    let srgb_lut = if kind == MipKind::ColorSrgb {
        let mut t = [0.0f32; 256];
        for (i, v) in t.iter_mut().enumerate() {
            *v = srgb_to_linear(i as u8);
        }
        Some(t)
    } else {
        None
    };

    while let Some(prev) = chain.last() {
        if prev.width == 1 && prev.height == 1 {
            break;
        }
        let nw = (prev.width / 2).max(1);
        let nh = (prev.height / 2).max(1);
        let pw = prev.width as usize;
        let ph = prev.height as usize;
        let mut next = vec![0u8; (nw as usize) * (nh as usize) * 4];
        for y in 0..nh as usize {
            let y0 = (y * ph) / nh as usize;
            let y1 = (((y + 1) * ph + nh as usize - 1) / nh as usize).min(ph).max(y0 + 1);
            for x in 0..nw as usize {
                let x0 = (x * pw) / nw as usize;
                let x1 = (((x + 1) * pw + nw as usize - 1) / nw as usize).min(pw).max(x0 + 1);
                let mut acc = [0.0f32; 4];
                let mut cnt = 0.0f32;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let o = (sy * pw + sx) * 4;
                        let p = &prev.pixels[o..o + 4];
                        match kind {
                            MipKind::ColorSrgb => {
                                let lut = srgb_lut.as_ref().unwrap();
                                acc[0] += lut[p[0] as usize];
                                acc[1] += lut[p[1] as usize];
                                acc[2] += lut[p[2] as usize];
                                acc[3] += p[3] as f32 / 255.0;
                            }
                            MipKind::Linear => {
                                acc[0] += p[0] as f32;
                                acc[1] += p[1] as f32;
                                acc[2] += p[2] as f32;
                                acc[3] += p[3] as f32;
                            }
                            MipKind::NormalMap => {
                                acc[0] += p[0] as f32 * (2.0 / 255.0) - 1.0;
                                acc[1] += p[1] as f32 * (2.0 / 255.0) - 1.0;
                                acc[2] += p[2] as f32 * (2.0 / 255.0) - 1.0;
                                acc[3] += p[3] as f32;
                            }
                        }
                        cnt += 1.0;
                    }
                }
                let o = (y * nw as usize + x) * 4;
                match kind {
                    MipKind::ColorSrgb => {
                        next[o] = linear_to_srgb(acc[0] / cnt);
                        next[o + 1] = linear_to_srgb(acc[1] / cnt);
                        next[o + 2] = linear_to_srgb(acc[2] / cnt);
                        next[o + 3] = (acc[3] / cnt * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                    }
                    MipKind::Linear => {
                        next[o] = (acc[0] / cnt + 0.5).floor().clamp(0.0, 255.0) as u8;
                        next[o + 1] = (acc[1] / cnt + 0.5).floor().clamp(0.0, 255.0) as u8;
                        next[o + 2] = (acc[2] / cnt + 0.5).floor().clamp(0.0, 255.0) as u8;
                        next[o + 3] = (acc[3] / cnt + 0.5).floor().clamp(0.0, 255.0) as u8;
                    }
                    MipKind::NormalMap => {
                        let len = (acc[0] * acc[0] + acc[1] * acc[1] + acc[2] * acc[2]).sqrt();
                        let (nx, ny, nz) = if len > 1e-6 {
                            (acc[0] / len, acc[1] / len, acc[2] / len)
                        } else {
                            (0.0, 0.0, 1.0)
                        };
                        next[o] = ((nx * 0.5 + 0.5) * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                        next[o + 1] = ((ny * 0.5 + 0.5) * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                        next[o + 2] = ((nz * 0.5 + 0.5) * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                        next[o + 3] = (acc[3] / cnt + 0.5).floor().clamp(0.0, 255.0) as u8;
                    }
                }
            }
        }
        chain.push(RgbaImage { width: nw, height: nh, pixels: next });
    }
    chain
}

/// Packs single-channel occlusion (R), roughness (G), and metallic (B) planes into RGBA8 ORM.
pub fn pack_orm(
    width: u32,
    height: u32,
    occlusion: &[u8],
    roughness: &[u8],
    metallic: &[u8],
) -> RgbaImage {
    let n = (width as usize) * (height as usize);
    let mut pixels = vec![255u8; n * 4];
    for i in 0..n {
        pixels[i * 4] = occlusion.get(i).copied().unwrap_or(255);
        pixels[i * 4 + 1] = roughness.get(i).copied().unwrap_or(128);
        pixels[i * 4 + 2] = metallic.get(i).copied().unwrap_or(0);
    }
    RgbaImage { width, height, pixels }
}

/// Builds matched normal and ORM mip chains using Toksvig normal-variance roughness growth.
///
/// Normal vectors are accumulated unnormalized down the pyramid so each mip's normal variance
/// reflects mip 0 directly; flat normals preserve roughness while bumpy regions grow rougher.
pub fn generate_normal_and_orm_mips(
    normal: &RgbaImage,
    orm: &RgbaImage,
) -> (Vec<RgbaImage>, Vec<RgbaImage>) {
    let mut n_mips = Vec::new();
    let mut o_mips = Vec::new();
    if normal.width == 0
        || normal.height == 0
        || normal.width != orm.width
        || normal.height != orm.height
    {
        return (n_mips, o_mips);
    }
    let w0 = normal.width as usize;
    let h0 = normal.height as usize;
    let mut unnorm = Vec::with_capacity(w0 * h0);
    for p in normal.pixels.chunks_exact(4) {
        let nx = p[0] as f32 * (2.0 / 255.0) - 1.0;
        let ny = p[1] as f32 * (2.0 / 255.0) - 1.0;
        let nz = p[2] as f32 * (2.0 / 255.0) - 1.0;
        let l = (nx * nx + ny * ny + nz * nz).sqrt();
        if l > 1e-6 {
            unnorm.push([nx / l, ny / l, nz / l]);
        } else {
            unnorm.push([0.0, 0.0, 1.0]);
        }
    }
    let mut ao_buf: Vec<f32> = orm.pixels.chunks_exact(4).map(|p| p[0] as f32 / 255.0).collect();
    let mut a2_buf: Vec<f32> = orm
        .pixels
        .chunks_exact(4)
        .map(|p| {
            let r = p[1] as f32 / 255.0;
            let r2 = r * r;
            r2 * r2
        })
        .collect();
    let mut mt_buf: Vec<f32> = orm.pixels.chunks_exact(4).map(|p| p[2] as f32 / 255.0).collect();

    n_mips.push(normal.clone());
    o_mips.push(orm.clone());
    let (mut pw, mut ph) = (w0, h0);
    while pw > 1 || ph > 1 {
        let nw = (pw / 2).max(1);
        let nh = (ph / 2).max(1);
        let mut next_u = Vec::with_capacity(nw * nh);
        let mut next_ao = Vec::with_capacity(nw * nh);
        let mut next_a2 = Vec::with_capacity(nw * nh);
        let mut next_mt = Vec::with_capacity(nw * nh);
        let mut n_px = vec![0u8; nw * nh * 4];
        let mut o_px = vec![255u8; nw * nh * 4];

        for y in 0..nh {
            let y0 = (y * ph) / nh;
            let y1 = (((y + 1) * ph + nh - 1) / nh).min(ph).max(y0 + 1);
            for x in 0..nw {
                let x0 = (x * pw) / nw;
                let x1 = (((x + 1) * pw + nw - 1) / nw).min(pw).max(x0 + 1);
                let mut ns = [0.0f32; 3];
                let mut ao_s = 0.0f32;
                let mut a2_s = 0.0f32;
                let mut mt_s = 0.0f32;
                let mut cnt = 0.0f32;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let i = sy * pw + sx;
                        ns[0] += unnorm[i][0];
                        ns[1] += unnorm[i][1];
                        ns[2] += unnorm[i][2];
                        ao_s += ao_buf[i];
                        a2_s += a2_buf[i];
                        mt_s += mt_buf[i];
                        cnt += 1.0;
                    }
                }
                let mean = [ns[0] / cnt, ns[1] / cnt, ns[2] / cnt];
                let len = (mean[0] * mean[0] + mean[1] * mean[1] + mean[2] * mean[2]).sqrt();
                let (nx, ny, nz) = if len > 1e-6 {
                    (mean[0] / len, mean[1] / len, mean[2] / len)
                } else {
                    (0.0, 0.0, 1.0)
                };
                // Toksvig variance in GGX roughness^4 space: var = (1 - len) / len.
                let cl = len.clamp(1e-4, 1.0);
                let toksvig_var = ((1.0 - cl) / cl).min(1.0);
                let base_a2 = a2_s / cnt;
                let out_a2 = (base_a2 + toksvig_var).clamp(0.0, 1.0);
                let out_r = out_a2.sqrt().sqrt();

                let oi = (y * nw + x) * 4;
                n_px[oi] = ((nx * 0.5 + 0.5) * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                n_px[oi + 1] = ((ny * 0.5 + 0.5) * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                n_px[oi + 2] = ((nz * 0.5 + 0.5) * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                n_px[oi + 3] = 255;

                let ao_v = (ao_s / cnt).clamp(0.0, 1.0);
                let mt_v = (mt_s / cnt).clamp(0.0, 1.0);
                o_px[oi] = (ao_v * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                o_px[oi + 1] = (out_r * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
                o_px[oi + 2] = (mt_v * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;

                next_u.push(mean);
                next_ao.push(ao_v);
                next_a2.push(base_a2);
                next_mt.push(mt_v);
            }
        }
        n_mips.push(RgbaImage { width: nw as u32, height: nh as u32, pixels: n_px });
        o_mips.push(RgbaImage { width: nw as u32, height: nh as u32, pixels: o_px });
        unnorm = next_u;
        ao_buf = next_ao;
        a2_buf = next_a2;
        mt_buf = next_mt;
        pw = nw;
        ph = nh;
    }
    (n_mips, o_mips)
}

/// Computes the fraction of texels whose alpha channel meets or exceeds `alpha_cutoff`.
pub fn alpha_coverage(img: &RgbaImage, alpha_cutoff: f32) -> f32 {
    let n = (img.width as usize) * (img.height as usize);
    if n == 0 {
        return 0.0;
    }
    let thresh = (alpha_cutoff.clamp(0.0, 1.0) * 255.0).round() as u8;
    let pass = img.pixels.chunks_exact(4).filter(|p| p[3] >= thresh).count();
    pass as f32 / n as f32
}

/// Generates an sRGB mip chain whose cutout alpha coverage matches mip 0 at every level.
pub fn generate_cutout_mip_chain(base: &RgbaImage, alpha_cutoff: f32) -> Vec<RgbaImage> {
    let mut chain = Vec::new();
    if base.width == 0 || base.height == 0 {
        return chain;
    }
    let cutoff = alpha_cutoff.clamp(0.01, 0.99);
    let target_cov = alpha_coverage(base, cutoff);
    let mut srgb_lut = [0.0f32; 256];
    for (i, v) in srgb_lut.iter_mut().enumerate() {
        *v = srgb_to_linear(i as u8);
    }
    chain.push(base.clone());
    while let Some(prev) = chain.last() {
        if prev.width == 1 && prev.height == 1 {
            break;
        }
        let nw = (prev.width / 2).max(1) as usize;
        let nh = (prev.height / 2).max(1) as usize;
        let pw = prev.width as usize;
        let ph = prev.height as usize;
        let mut next = vec![0u8; nw * nh * 4];
        let mut alphas = vec![0.0f32; nw * nh];
        for y in 0..nh {
            let y0 = (y * ph) / nh;
            let y1 = (((y + 1) * ph + nh - 1) / nh).min(ph).max(y0 + 1);
            for x in 0..nw {
                let x0 = (x * pw) / nw;
                let x1 = (((x + 1) * pw + nw - 1) / nw).min(pw).max(x0 + 1);
                let mut rgb = [0.0f32; 3];
                let mut wsum = 0.0f32;
                let mut asum = 0.0f32;
                let mut cnt = 0.0f32;
                for sy in y0..y1 {
                    for sx in x0..x1 {
                        let o = (sy * pw + sx) * 4;
                        let p = &prev.pixels[o..o + 4];
                        let a = p[3] as f32 / 255.0;
                        let w = a + 0.001;
                        rgb[0] += srgb_lut[p[0] as usize] * w;
                        rgb[1] += srgb_lut[p[1] as usize] * w;
                        rgb[2] += srgb_lut[p[2] as usize] * w;
                        wsum += w;
                        asum += a;
                        cnt += 1.0;
                    }
                }
                let o = (y * nw + x) * 4;
                next[o] = linear_to_srgb(rgb[0] / wsum);
                next[o + 1] = linear_to_srgb(rgb[1] / wsum);
                next[o + 2] = linear_to_srgb(rgb[2] / wsum);
                alphas[y * nw + x] = asum / cnt;
            }
        }
        // Binary search alpha multiplier using 2x2 bilinear sub-texel coverage (matches GPU filtering).
        let mut lo = 0.0f32;
        let mut hi = 4.0f32;
        let eval_cov = |mult: f32| -> f32 {
            let mut pass = 0usize;
            for y in 0..nh {
                let y1 = (y + 1) % nh;
                for x in 0..nw {
                    let x1 = (x + 1) % nw;
                    let a00 = alphas[y * nw + x];
                    let a10 = alphas[y * nw + x1];
                    let a01 = alphas[y1 * nw + x];
                    let a11 = alphas[y1 * nw + x1];
                    for (u, v) in [(0.25f32, 0.25f32), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                        let a = (a00 * (1.0 - u) + a10 * u) * (1.0 - v)
                            + (a01 * (1.0 - u) + a11 * u) * v;
                        if (a * mult).clamp(0.0, 1.0) >= cutoff {
                            pass += 1;
                        }
                    }
                }
            }
            pass as f32 / (nw * nh * 4) as f32
        };
        if target_cov > 0.0 && target_cov < 1.0 {
            for _ in 0..20 {
                let mid = (lo + hi) * 0.5;
                if eval_cov(mid) < target_cov {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
        }
        let scale = if target_cov <= 0.0 {
            0.0
        } else if target_cov >= 1.0 {
            4.0
        } else {
            let c_lo = eval_cov(lo);
            let c_hi = eval_cov(hi);
            if (c_lo - target_cov).abs() <= (c_hi - target_cov).abs() { lo } else { hi }
        };
        for (i, &a) in alphas.iter().enumerate() {
            next[i * 4 + 3] = ((a * scale).clamp(0.0, 1.0) * 255.0 + 0.5).floor().min(255.0) as u8;
        }
        chain.push(RgbaImage { width: nw as u32, height: nh as u32, pixels: next });
    }
    chain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toksvig_grows_roughness_on_bumpy_normals_and_keeps_flat() {
        let (w, h) = (32u32, 32u32);
        let n = (w * h) as usize;
        let flat = RgbaImage { width: w, height: h, pixels: [128u8, 128, 255, 255].repeat(n) };
        let orm = pack_orm(w, h, &vec![200u8; n], &vec![51u8; n], &vec![0u8; n]);
        let (_, flat_om) = generate_normal_and_orm_mips(&flat, &orm);
        assert_eq!(flat_om[0].pixels[1], 51);
        for m in &flat_om[1..] {
            assert!((m.pixels[1] as i32 - 51).abs() <= 2, "flat mip drifted: {}", m.pixels[1]);
        }

        // High-frequency opposing tilted normals cancel out at coarser mips -> roughness grows.
        let mut bumpy_px = Vec::with_capacity(n * 4);
        for y in 0..h {
            for x in 0..w {
                let s = if (x + y) % 2 == 0 { 220u8 } else { 36u8 };
                bumpy_px.extend_from_slice(&[s, 128, 220, 255]);
            }
        }
        let bumpy = RgbaImage { width: w, height: h, pixels: bumpy_px };
        let (_, b_om) = generate_normal_and_orm_mips(&bumpy, &orm);
        assert!(b_om[1].pixels[1] > b_om[0].pixels[1] + 40, "{} -> {}", b_om[0].pixels[1], b_om[1].pixels[1]);
        assert!(b_om[2].pixels[1] >= b_om[1].pixels[1]);
    }

    #[test]
    fn cutout_mips_preserve_alpha_coverage() {
        let (w, h) = (64u32, 64u32);
        let mut px = vec![0u8; (w * h * 4) as usize];
        for y in 0..h {
            for x in 0..w {
                let o = ((y * w + x) * 4) as usize;
                // Organic multi-leaf cutout alpha pattern.
                let fx = (x as f32 + 0.5) / w as f32;
                let fy = (y as f32 + 0.5) / h as f32;
                let dx1 = (fx - 0.35) * 1.4;
                let dy1 = (fy - 0.45) * 1.0;
                let dx2 = (fx - 0.68) * 1.2;
                let dy2 = (fy - 0.58) * 1.5;
                let inside = dx1 * dx1 + dy1 * dy1 < 0.09 || dx2 * dx2 + dy2 * dy2 < 0.08;
                px[o] = 40;
                px[o + 1] = 160;
                px[o + 2] = 40;
                px[o + 3] = if inside { 255 } else { 0 };
            }
        }
        let img = RgbaImage { width: w, height: h, pixels: px };
        let c0 = alpha_coverage(&img, 0.5);
        let chain = generate_cutout_mip_chain(&img, 0.5);
        for (lvl, m) in chain.iter().enumerate().take(chain.len().saturating_sub(2)) {
            let c = alpha_coverage(m, 0.5);
            assert!((c - c0).abs() <= 0.06, "mip {lvl} coverage drifted: {c} vs {c0}");
        }
    }
}

#[cfg(test)]
mod light_tests {
    #[test]
    fn looked_up_bytes_are_the_calculated_ones() {
        for i in 0..=100_000 {
            let c = i as f32 / 100_000.0;
            let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * aero_math::powf(c, 1.0 / 2.4) - 0.055 };
            let exact = s * 255.0;
            assert!((super::linear_to_srgb(c) as f32 - exact).abs() <= 0.501, "{c}");
        }
    }
}

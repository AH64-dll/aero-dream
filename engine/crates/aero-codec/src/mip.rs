//! Mip chain generation with proper sRGB-linear conversion and normal-map renormalization.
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

fn linear_to_srgb(x: f32) -> u8 {
    let c = x.clamp(0.0, 1.0);
    let s = if c <= 0.0031308 { c * 12.92 } else { 1.055 * powf(c, 1.0 / 2.4) - 0.055 };
    (s * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8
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

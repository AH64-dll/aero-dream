//! Paints eye (iris/pupil/sclera/glint), hair-strand cutout, body skin/nails, cloth, leather, and steel textures.
use crate::people::spec::{srgb_hex, HumanoidSpec};
use crate::people::variety::Fabric;
use crate::people::tex_common::{
    fbm, height_to_normal, lin_to_srgb_u8, mix3, pfbm, pnoise, smoothstep, sstep_inv, unorm_u8,
    vnoise, PaintedTex,
};
use aero_math::{atan2, cos, sin, Vec3, PI, TAU};

/// Paints a 256x256 glossy eyeball texture (sclera, limbal ring, radial fibrous iris, pupil, glint).
/// Matches the front-facing hemisphere UV in `append_eyes_and_lids`: center `(0.5, 0.5)` is pupil (`-Z`).
pub fn paint_eye_texture(spec: &HumanoidSpec, size: u32) -> PaintedTex {
    let mut tex = PaintedTex::blank(size, size, false);
    let iris_col = spec.eye_color;
    let iris_inner = mix3(iris_col, srgb_hex(0xb8, 0x86, 0x3c), 0.34);
    let iris_dark = iris_col * 0.34;
    let sclera = srgb_hex(0xdc, 0xd6, 0xce);
    let sclera_edge = srgb_hex(0xc8, 0x98, 0x90);
    let seed = spec.seed.wrapping_add(1337);

    for py in 0..size {
        let v = (py as f32 + 0.5) / size as f32;
        for px in 0..size {
            let u = (px as f32 + 0.5) / size as f32;
            let dx = (u - 0.5) * 2.0;
            let dy = (v - 0.5) * 2.0;
            let r = (dx * dx + dy * dy).sqrt();
            let ang = atan2(dy, dx);

            // Natural realistic iris ratio (~0.56 of sphere radius so eyes look vivid & calm!)
            let iris_r = 0.69;
            let pupil_r = 0.27;

            // Sclera with delicate radial veins near edges.
            let vein_n = fbm(cos(ang) * 4.0 + dx * 2.0, sin(ang) * 4.0 + dy * 2.0, 3, seed);
            let vein = smoothstep(0.66, 0.78, vein_n) * smoothstep(0.72, 1.0, r) * 0.25;
            let mut col = mix3(sclera, sclera_edge, smoothstep(0.75, 1.1, r) * 0.55 + vein);
            let mut rough = 0.08f32;

            // Dark limbal ring framing the colored iris.
            if r < iris_r + 0.03 {
                let fib = vnoise(ang * 22.0 + r * 5.0, r * 14.0, seed.wrapping_add(7));
                let fib2 = vnoise(ang * 48.0, r * 24.0, seed.wrapping_add(19));
                let t_rad = ((r - pupil_r) / (iris_r - pupil_r)).clamp(0.0, 1.0);
                let mut ic = mix3(iris_inner, iris_col, smoothstep(0.0, 0.42, t_rad));
                ic = mix3(ic, iris_dark, smoothstep(0.62, 1.0, t_rad));
                ic = ic * (0.72 + 0.56 * (fib * 0.65 + fib2 * 0.35));
                // Subtle upper eyelid cast shadow across top of iris for depth.
                let lid_sh = smoothstep(0.08, 0.45, -dy) * 0.32;
                ic = ic * (1.0 - lid_sh);
                let limbal = smoothstep(iris_r - 0.06, iris_r, r);
                ic = mix3(ic, Vec3::new(0.02, 0.02, 0.025), limbal * 0.85);
                let iris_mask = sstep_inv(iris_r - 0.01, iris_r + 0.025, r);
                col = mix3(col, ic, iris_mask);
                rough = 0.04;
            }
            // Crisp black pupil.
            let pup_m = sstep_inv(pupil_r - 0.015, pupil_r + 0.015, r);
            col = mix3(col, Vec3::new(0.008, 0.008, 0.012), pup_m);

            // Crisp corneal specular catchlights (keeps eyes vividly alive even under soft sky light).
            let g1 = ((dx + 0.14) * (dx + 0.14) + (dy + 0.16) * (dy + 0.16)).sqrt();
            let glint = sstep_inv(0.035, 0.065, g1) * 0.85;
            col = mix3(col, Vec3::ONE, glint.clamp(0.0, 0.92));

            // The upper lid and its lashes throw a shadow on the ball.
            col = col * (1.0 - 0.50 * smoothstep(0.12, 0.62, -dy) - 0.16 * smoothstep(0.35, 0.75, dy));

            let o = ((py * size + px) * 4) as usize;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.normal[o] = 128;
            tex.normal[o + 1] = 128;
            tex.normal[o + 2] = 255;
            tex.normal[o + 3] = 255;
            tex.orm[o] = 255;
            tex.orm[o + 1] = unorm_u8(rough);
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }
    tex
}

/// Paints a 4-column alpha-cutout hair strip atlas (8-20 painted strands per card, darker roots,
/// lighter tips, wispy tapered ends, varied roughness, and gentle strand-direction normals).
pub fn paint_hair_texture(spec: &HumanoidSpec, size: u32) -> PaintedTex {
    let w = size;
    let h = size;
    let mut tex = PaintedTex::blank(w, h, true);
    let mut height = vec![0.5f32; (w * h) as usize];
    let base = spec.hair_color;
    let root = base * 0.74;
    let tip = mix3(base, srgb_hex(0xdc, 0xca, 0xb2), 0.14);
    let sheen = mix3(base, Vec3::ONE, 0.28);
    let seed = spec.seed.wrapping_add(555);

    for py in 0..h {
        let v = py as f32 / h as f32; // 0 = root (top), 1 = tapered wispy tips (bottom)
        for px in 0..w {
            let u_all = px as f32 / w as f32;
            let col_id = ((u_all * 4.0).floor() as u32).min(3);
            let u = u_all * 4.0 - col_id as f32; // local 0..1 across one lock card
            let c_seed = seed.wrapping_add(col_id.wrapping_mul(193));

            // Gentle per-column wave so neighboring cards never look identical.
            let freq = 2.0 + col_id as f32 * 0.45;
            let wave = sin(v * PI * freq + col_id as f32 * 1.7) * (0.022 + 0.008 * (col_id % 2) as f32);
            let uw = (u + wave).clamp(0.0, 1.0);

            // Soft silky strands per strip (no harsh black/white pinstripe noise!).
            let clump = vnoise(uw * 5.0, v * 1.8, c_seed);
            let strand_a = sin(uw * TAU * (6.0 + col_id as f32 * 1.5) + vnoise(uw * 6.0, v * 2.5, c_seed.wrapping_add(7)) * 1.8) * 0.5 + 0.5;
            let strand_b = vnoise(uw * 14.0, v * 2.8, c_seed.wrapping_add(19));
            let fine = vnoise(uw * 28.0, v * 4.0, c_seed.wrapping_add(47));
            let fibers = strand_a * 0.36 + strand_b * 0.36 + fine * 0.28;

            // Organic side taper + staggered wispy alpha-cutout tips (keeps hair soft & feathered!).
            let center_dist = (u - 0.5).abs() * 2.0; // 0 center, 1 side edge
            let width_taper = (1.0 - v * v * 0.52).max(0.28);
            let side_keep = sstep_inv(width_taper * 0.72, width_taper * 1.02, center_dist);
            let tip_reach = 0.58 + 0.38 * clump + 0.22 * (strand_a - 0.5) - center_dist * 0.22;
            let root_fade = smoothstep(0.0, 0.08, v);
            let tip_cut = sstep_inv(tip_reach - 0.14, tip_reach + 0.04, v);
            let strand_gap = smoothstep(0.18 + v * 0.20, 0.48 + v * 0.22, fibers + (1.0 - v) * 0.14);
            // Keep upper-middle dense enough so scalp isn't bald while edges & tips break into wisps!
            let core_solid = sstep_inv(0.50, 0.78, center_dist) * sstep_inv(0.24, 0.56, v) * root_fade;
            let alpha = (side_keep * tip_cut * strand_gap).max(core_solid).clamp(0.0, 1.0);

            // Root darkening, slightly lighter tips, subtle strand hue/value break-up.
            let mut col = mix3(root, base, smoothstep(0.0, 0.36, v));
            col = mix3(col, tip, smoothstep(0.55, 1.0, v) * 0.42);
            let hi_band = (1.0 - ((v - 0.38) / 0.16).abs()).clamp(0.0, 1.0);
            col = mix3(col, sheen, hi_band * hi_band * smoothstep(0.45, 0.88, strand_a) * 0.36);
            col = col * (0.80 + 0.36 * fibers);

            let ao = (0.84 + 0.16 * v) * (0.78 + 0.22 * fibers);
            let rough = (0.52 + (1.0 - fibers) * 0.22 + (col_id % 2) as f32 * 0.04).clamp(0.46, 0.86);

            let idx = (py * w + px) as usize;
            height[idx] = fibers;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = unorm_u8(alpha);
            tex.orm[o] = unorm_u8(ao);
            tex.orm[o + 1] = unorm_u8(rough);
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }
    height_to_normal(&height, w, h, 0.90, false, &mut tex.normal);
    tex
}

/// Paints a tileable skin texture (256x256) with subtle pores, warmth variation, and matte roughness.
pub fn paint_skin_texture(base: Vec3, seed: u32, size: u32) -> PaintedTex {
    let mut tex = PaintedTex::blank(size, size, false);
    let mut height = vec![0.5f32; (size * size) as usize];
    for py in 0..size {
        let v = py as f32 / size as f32;
        for px in 0..size {
            let u = px as f32 / size as f32;
            let mac = pfbm(u * 4.0, v * 4.0, 4, 3, seed);
            let pore = pfbm(u * 28.0, v * 28.0, 28, 2, seed.wrapping_add(73));
            let pit = smoothstep(0.66, 0.90, pore);
            let col = base * (0.94 + mac * 0.12 - pit * 0.04);
            let idx = (py * size + px) as usize;
            height[idx] = 0.50 + mac * 0.04 - pit * 0.08;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.orm[o] = unorm_u8(0.95 + 0.05 * mac);
            tex.orm[o + 1] = unorm_u8(0.56 + 0.10 * pit + (mac - 0.5) * 0.08);
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }
    height_to_normal(&height, size, size, 2.2, true, &mut tex.normal);
    tex
}

/// Paints a tileable fabric texture tailored to `Fabric` so cotton, denim, wool, and linen read
/// clearly differently from 2 m away (never one flat plastic jumper!).
pub fn paint_fabric_texture(base: Vec3, fabric: Fabric, seed: u32, size: u32) -> PaintedTex {
    let mut tex = PaintedTex::blank(size, size, false);
    let mut height = vec![0.5f32; (size * size) as usize];
    for py in 0..size {
        let v = py as f32 / size as f32;
        for px in 0..size {
            let u = px as f32 / size as f32;
            let heather = pfbm(u * 6.0, v * 6.0, 6, 3, seed);
            let micro = pfbm(u * 24.0, v * 24.0, 24, 2, seed.wrapping_add(17));
            // Multi-scale soft hanging crease shading in normal/AO.
            let fold = (sin(v * TAU * 3.0 + heather * 2.2) * 0.5 + 0.5) * 0.65
                + (sin(u * TAU * 4.0 + v * TAU * 2.0 + heather * 1.4) * 0.5 + 0.5) * 0.35;
            let (col, hval, ao, rough) = match fabric {
                Fabric::Denim => {
                    // Authentic subtle indigo diagonal twill + delicate slub (zero white camo streaks!).
                    let twill = sin((u + v) * TAU * 56.0) * 0.5 + 0.5;
                    let warp_line = sin(u * TAU * 48.0) * 0.5 + 0.5;
                    let slub = smoothstep(0.55, 0.92, pnoise(u * 12.0, v * 48.0, 12, 48, seed.wrapping_add(31)));
                    let fade = pfbm(u * 3.0, v * 3.0, 3, 2, seed.wrapping_add(7));
                    let warp = mix3(base * 0.90, mix3(base, srgb_hex(0xa8, 0xb8, 0xcc), 0.18), slub * 0.08 + twill * 0.10 + fade * 0.06);
                    let c = warp * (0.90 + 0.14 * fold + 0.04 * warp_line);
                    (c, 0.50 + twill * 0.10 + slub * 0.06 + fold * 0.10, 0.84 + 0.16 * fold, 0.86 + (1.0 - twill) * 0.06)
                }
                Fabric::Wool => {
                    // Soft fine matte heather wool (zero chunky waffle bathmat grid!).
                    let fine_k = sin(u * TAU * 84.0) * 0.5 + 0.5;
                    let fuzz = micro * 0.55 + heather * 0.45;
                    let c = base * (0.86 + 0.22 * fuzz + 0.03 * fine_k) * (0.90 + 0.14 * fold);
                    (c, 0.48 + fuzz * 0.12 + fine_k * 0.05 + fold * 0.12, 0.82 + 0.18 * fold, 0.92 + (1.0 - fuzz) * 0.05)
                }
                Fabric::Linen => {
                    // Airy slubbed cross-weave + organic crisp creases.
                    let slub_x = pnoise(u * 52.0, v * 10.0, 52, 10, seed.wrapping_add(13));
                    let slub_y = pnoise(u * 10.0, v * 52.0, 10, 52, seed.wrapping_add(29));
                    let weave = 0.5 * (slub_x + slub_y);
                    let crease = (sin(v * TAU * 5.0 + sin(u * TAU * 2.0) * 2.1) * 0.5 + 0.5).powf(2.0);
                    let c = base * (0.90 + 0.12 * weave + 0.06 * heather) * (0.90 + 0.12 * crease);
                    (c, 0.49 + weave * 0.10 + crease * 0.12, 0.86 + 0.14 * crease, 0.87 + (1.0 - weave) * 0.06)
                }
                Fabric::Cotton => {
                    // Clean fine matte plain weave with natural drape shading.
                    let warp = sin(u * TAU * 92.0) * 0.5 + 0.5;
                    let weft = sin(v * TAU * 92.0) * 0.5 + 0.5;
                    let weave = 0.5 * (warp + weft);
                    let c = base * (0.89 + 0.14 * heather + 0.03 * weave) * (0.90 + 0.12 * fold);
                    (c, 0.50 + weave * 0.06 + fold * 0.10, 0.85 + 0.15 * fold, 0.84 + (1.0 - weave) * 0.06)
                }
            };
            let idx = (py * size + px) as usize;
            height[idx] = hval;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.orm[o] = unorm_u8(ao);
            tex.orm[o + 1] = unorm_u8(rough.clamp(0.78, 0.98));
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }
    let n_str = match fabric {
        Fabric::Denim => 2.0,
        Fabric::Wool => 1.6,
        Fabric::Linen => 1.8,
        Fabric::Cotton => 1.4,
    };
    height_to_normal(&height, size, size, n_str, true, &mut tex.normal);
    tex
}

/// Paints a tileable woven cloth texture (cotton or heavy wool).
pub fn paint_cloth_texture(base: Vec3, heavy_wool: bool, seed: u32, size: u32) -> PaintedTex {
    paint_fabric_texture(base, if heavy_wool { Fabric::Wool } else { Fabric::Cotton }, seed, size)
}

/// Paints a tileable pebbled leather texture (256x256) with subtle grain and edge stitching.
pub fn paint_leather_texture(base: Vec3, seed: u32, size: u32) -> PaintedTex {
    let mut tex = PaintedTex::blank(size, size, false);
    let mut height = vec![0.5f32; (size * size) as usize];
    for py in 0..size {
        let v = py as f32 / size as f32;
        for px in 0..size {
            let u = px as f32 / size as f32;
            let grain = pfbm(u * 18.0, v * 18.0, 18, 3, seed);
            let wear = pfbm(u * 4.0, v * 4.0, 4, 2, seed.wrapping_add(31));
            let col = mix3(base * 0.82, base * 1.18, wear * 0.6 + grain * 0.4);
            let rough = 0.46 + (1.0 - grain) * 0.20;
            let idx = (py * size + px) as usize;
            height[idx] = grain;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.orm[o] = unorm_u8(0.84 + 0.16 * grain);
            tex.orm[o + 1] = unorm_u8(rough);
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }
    height_to_normal(&height, size, size, 2.8, true, &mut tex.normal);
    tex
}

/// Paints a tileable forged plate steel texture (256x256) with brushed grain, scratches, rivets & trim.
pub fn paint_metal_texture(base: Vec3, seed: u32, size: u32) -> PaintedTex {
    let mut tex = PaintedTex::blank(size, size, false);
    let mut height = vec![0.5f32; (size * size) as usize];
    let bright = mix3(base, srgb_hex(0xe4, 0xe8, 0xf0), 0.38);
    let trim = srgb_hex(0xc4, 0x9c, 0x4e); // subtle brass/gold plate edge accent
    for py in 0..size {
        let v = py as f32 / size as f32;
        for px in 0..size {
            let u = px as f32 / size as f32;
            // Truly seamless periodic brush grain in both U (4) and V (36) — eliminates vertical seams!
            let brush = pnoise(u * 4.0, v * 36.0, 4, 36, seed) * 0.65
                + pnoise(u * 8.0, v * 72.0, 8, 72, seed.wrapping_add(13)) * 0.35;
            let patina = pfbm(u * 6.0, v * 6.0, 6, 3, seed.wrapping_add(17));
            let scratch = smoothstep(0.79, 0.85, pfbm(u * 20.0 + v * 6.0, v * 20.0, 20, 2, seed.wrapping_add(91)));
            // Clean hammered trim border & small embossed rivets along bottom/top edges of plate UVs.
            let border = sstep_inv(0.032, 0.048, v).max(smoothstep(0.952, 0.968, v));
            let mut col = mix3(base * 0.86, bright, patina * 0.35 + brush * 0.25 + scratch * 0.40);
            col = mix3(col, trim, (border * 0.58).clamp(0.0, 1.0));
            let rough = (0.18 + (1.0 - brush) * 0.12 + patina * 0.10 - scratch * 0.10 - border * 0.06).clamp(0.12, 0.48);
            let metal = 0.94 - patina * 0.06;
            let ao = 0.85 + 0.15 * brush;

            let idx = (py * size + px) as usize;
            height[idx] = 0.5 + brush * 0.06 - scratch * 0.10 + border * 0.14;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.orm[o] = unorm_u8(ao);
            tex.orm[o + 1] = unorm_u8(rough);
            tex.orm[o + 2] = unorm_u8(metal);
            tex.orm[o + 3] = 255;
        }
    }
    height_to_normal(&height, size, size, 3.4, true, &mut tex.normal);
    tex
}

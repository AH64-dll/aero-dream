//! Paints eye (iris/pupil/sclera/glint), hair-strand cutout, body skin/nails, cloth, leather, and steel textures.
use crate::people::spec::{srgb_hex, HumanoidSpec};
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

/// Paints a 256x512 alpha-cutout hair strand card texture with root-to-tip shading and serrated tips.
pub fn paint_hair_texture(spec: &HumanoidSpec, size: u32) -> PaintedTex {
    let w = size;
    let h = size;
    let mut tex = PaintedTex::blank(w, h, true);
    let mut height = vec![0.5f32; (w * h) as usize];
    let base = spec.hair_color;
    let root = base * 0.48;
    let tip = mix3(base, srgb_hex(0xd8, 0xc8, 0xb0), 0.16);
    let sheen = mix3(base, Vec3::ONE, 0.34);
    let seed = spec.seed.wrapping_add(555);

    for py in 0..h {
        let v = py as f32 / h as f32; // 0 = root (top), 1 = tapered tips (bottom)
        for px in 0..w {
            let u = px as f32 / w as f32;
            // Subtle wavy displacement across each card.
            let wave = sin(v * PI * 2.5 + u * TAU * 2.0) * 0.015;
            let uw = u + wave;

            // Multiple distinct hair strand bundles.
            let lock = vnoise(uw * 18.0, v * 2.2, seed);
            let strand = vnoise(uw * 96.0, v * 6.5, seed.wrapping_add(19));
            let fine = vnoise(uw * 210.0, v * 12.0, seed.wrapping_add(47));
            let fibers = lock * 0.30 + strand * 0.42 + fine * 0.28;

            // Solid opaque upper half (v < 0.55) for closed hair volumes; delicate serrated edge tips below!
            let tip_reach = 0.66 + 0.30 * lock + 0.14 * (strand - 0.5);
            let alpha = if v < 0.52 {
                1.0
            } else {
                let edge_fade = smoothstep(0.02, 0.12, u) * sstep_inv(0.88, 0.98, u);
                let tip_cut = sstep_inv(tip_reach - 0.08, tip_reach + 0.05, v);
                let gap = smoothstep(0.18, 0.45, fibers + (1.0 - v) * 0.38);
                (edge_fade * tip_cut * gap).clamp(0.0, 1.0)
            };

            // Root darkening, anisotropic highlight band around v = 0.38, fine strand hue variation.
            let mut col = mix3(root, base, smoothstep(0.0, 0.28, v));
            col = mix3(col, tip, smoothstep(0.65, 1.0, v) * 0.45);
            let band = (1.0 - ((v - 0.36) / 0.14).abs()).clamp(0.0, 1.0);
            col = mix3(col, sheen, band * band * smoothstep(0.35, 0.85, strand) * 0.45);
            col = col * (0.68 + 0.62 * fibers);

            let ao = (0.45 + 0.55 * v).clamp(0.4, 1.0) * (0.72 + 0.28 * fibers);
            let rough = 0.64 + (1.0 - fibers) * 0.22;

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
    // Tight subtle height strength so strands read silky instead of deep corrugated plastic pipes!
    height_to_normal(&height, w, h, 1.15, false, &mut tex.normal);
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

/// Paints a tileable fine woven cloth texture (256x256) with subtle linen/wool grain and soft shading.
pub fn paint_cloth_texture(base: Vec3, heavy_wool: bool, seed: u32, size: u32) -> PaintedTex {
    let mut tex = PaintedTex::blank(size, size, false);
    let mut height = vec![0.5f32; (size * size) as usize];
    let freq = if heavy_wool { 96.0 } else { 128.0 };
    for py in 0..size {
        let v = py as f32 / size as f32;
        for px in 0..size {
            let u = px as f32 / size as f32;
            let warp = sin(u * TAU * freq);
            let weft = sin(v * TAU * freq + if heavy_wool { u * TAU * 4.0 } else { 0.0 });
            let weave = (warp * 0.5 + 0.5) * (weft * 0.5 + 0.5);
            let heather = pfbm(u * 6.0, v * 6.0, 6, 3, seed);
            let fold = sin(v * TAU * 2.0 + heather * 1.8) * 0.5 + 0.5;
            let hval = 0.50 + weave * 0.06 + heather * 0.06 + fold * 0.06;
            let col = base * (0.88 + 0.14 * heather + 0.04 * weave + 0.04 * fold);
            let ao = 0.90 + 0.10 * weave * fold;
            let rough = if heavy_wool { 0.88 } else { 0.80 } + (1.0 - weave) * 0.05;

            let idx = (py * size + px) as usize;
            height[idx] = hval;
            let o = idx * 4;
            tex.albedo[o] = lin_to_srgb_u8(col.x);
            tex.albedo[o + 1] = lin_to_srgb_u8(col.y);
            tex.albedo[o + 2] = lin_to_srgb_u8(col.z);
            tex.albedo[o + 3] = 255;
            tex.orm[o] = unorm_u8(ao);
            tex.orm[o + 1] = unorm_u8(rough);
            tex.orm[o + 2] = 0;
            tex.orm[o + 3] = 255;
        }
    }
    height_to_normal(&height, size, size, 1.4, true, &mut tex.normal);
    tex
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

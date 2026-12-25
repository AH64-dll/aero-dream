//! Software RGBA8 rasterizer for `DrawList`, matching `aero-draw` SDF math for parity tests.
use crate::draw::{BlurRequest, DrawGlyph, DrawList, DrawPath, DrawQuad, Rect};
use crate::text::FontProvider;
use crate::theme::{srgb, to_srgb8, BlendMode, Color, Gradient, NineSlice};
use aero_math::{cos, sin, Vec2, Vec4};

/// RGBA8 image surface produced by `rasterize`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    /// Linear-blended output converted to sRGB8 RGBA row-major bytes.
    pub pixels: Vec<u8>,
}

impl Canvas {
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [self.pixels[i], self.pixels[i + 1], self.pixels[i + 2], self.pixels[i + 3]]
    }
}

/// Optional texture/image provider for `rasterize_with_images` (returns linear RGBA).
pub type ImageSampler<'a> = &'a dyn Fn(u32, Vec2) -> Color;

/// Rasterize a `DrawList` onto a `clear` background using `font` for glyph coverage.
pub fn rasterize(
    list: &DrawList,
    width: u32,
    height: u32,
    clear: Color,
    font: &dyn FontProvider,
) -> Canvas {
    rasterize_with_images(list, width, height, clear, font, None)
}

/// Rasterize a `DrawList` including backdrop blurs, transforms, nine-slices, and image sampling.
pub fn rasterize_with_images(
    list: &DrawList,
    width: u32,
    height: u32,
    clear: Color,
    font: &dyn FontProvider,
    sampler: Option<ImageSampler<'_>>,
) -> Canvas {
    let total = (width as usize) * (height as usize);
    let mut fb = vec![clear; total];
    if list.blurs.is_empty() {
        for q in &list.quads {
            draw_quad(&mut fb, width, height, q, sampler);
        }
    } else {
        // Draw opaque background quads, blur backdrop regions, then draw translucent panels on top.
        for q in &list.quads {
            if !q.is_shadow && q.color.w * q.opacity >= 0.99 && q.blend == BlendMode::Normal {
                draw_quad(&mut fb, width, height, q, sampler);
            }
        }
        for b in &list.blurs {
            apply_blur(&mut fb, width, height, b);
        }
        for q in &list.quads {
            if q.is_shadow || q.color.w * q.opacity < 0.99 || q.blend != BlendMode::Normal {
                draw_quad(&mut fb, width, height, q, sampler);
            }
        }
    }
    for p in &list.paths {
        draw_path(&mut fb, width, height, p);
    }
    for g in &list.glyphs {
        draw_glyph(&mut fb, width, height, g, font);
    }
    let mut pixels = Vec::with_capacity(total * 4);
    for c in fb {
        pixels.extend_from_slice(&to_srgb8(c));
    }
    Canvas { width, height, pixels }
}

/// Helper to sample an RGBA8 sRGB buffer with bilinear filtering.
pub fn sample_rgba8_bilinear(data: &[u8], w: u32, h: u32, uv: Vec2) -> Color {
    if w == 0 || h == 0 || data.len() < (w * h * 4) as usize {
        return Vec4::new(1.0, 0.0, 1.0, 1.0);
    }
    let fx = (uv.x.clamp(0.0, 1.0) * (w as f32 - 1.0)).max(0.0);
    let fy = (uv.y.clamp(0.0, 1.0) * (h as f32 - 1.0)).max(0.0);
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;
    let px = |x: u32, y: u32| {
        let i = ((y * w + x) * 4) as usize;
        srgb(data[i], data[i + 1], data[i + 2], data[i + 3])
    };
    let top = px(x0, y0) + (px(x1, y0) - px(x0, y0)) * tx;
    let bot = px(x0, y1) + (px(x1, y1) - px(x0, y1)) * tx;
    top + (bot - top) * ty
}

fn apply_blur(fb: &mut [Color], w: u32, h: u32, b: &BlurRequest) {
    let r = (b.radius.round() as i32).clamp(1, 24);
    let area = b.rect.intersect(b.clip);
    let x0 = area.x.floor().max(0.0) as u32;
    let y0 = area.y.floor().max(0.0) as u32;
    let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
    let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let bw = (x1 - x0) as usize;
    let bh = (y1 - y0) as usize;
    let mut tmp = vec![Vec4::ZERO; bw * bh];
    // Separable horizontal pass.
    for dy in 0..bh {
        let y = y0 as usize + dy;
        for dx in 0..bw {
            let x = x0 as i32 + dx as i32;
            let mut sum = Vec4::ZERO;
            let mut cnt = 0.0f32;
            for k in -r..=r {
                let sx = (x + k).clamp(0, w as i32 - 1) as usize;
                sum = sum + fb[y * w as usize + sx];
                cnt += 1.0;
            }
            tmp[dy * bw + dx] = sum * (1.0 / cnt);
        }
    }
    let center = b.rect.center();
    let half = Vec2::new(b.rect.w * 0.5, b.rect.h * 0.5);
    // Vertical pass masked by rounded box SDF.
    for dy in 0..bh {
        let y = y0 + dy as u32;
        for dx in 0..bw {
            let x = x0 + dx as u32;
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - center;
            let sd = rounded_box_sdf(p, half, corner_radius(p, &b.radii));
            let cov = (0.5 - sd).clamp(0.0, 1.0);
            if cov <= 0.001 {
                continue;
            }
            let mut sum = Vec4::ZERO;
            let mut cnt = 0.0f32;
            for k in -r..=r {
                let sy = (dy as i32 + k).clamp(0, bh as i32 - 1) as usize;
                sum = sum + tmp[sy * bw + dx];
                cnt += 1.0;
            }
            let avg = sum * (1.0 / cnt);
            let dst = &mut fb[(y * w + x) as usize];
            *dst = *dst + (avg - *dst) * cov;
        }
    }
}

fn draw_quad(
    fb: &mut [Color],
    w: u32,
    h: u32,
    q: &DrawQuad,
    sampler: Option<ImageSampler<'_>>,
) {
    let half = Vec2::new(q.rect.w * 0.5, q.rect.h * 0.5);
    let pad = if q.is_shadow { q.shadow_blur.max(1.0) } else { 1.0 };
    let tr = q.transform;
    let center = q.rect.center() + tr.translate;
    let (sx, sy) = (tr.scale.x.max(1e-4), tr.scale.y.max(1e-4));
    let c = cos(tr.rotation);
    let s = sin(tr.rotation);
    // Compute conservative axis-aligned bounds of transformed quad.
    let ex = (half.x + pad) * sx;
    let ey = (half.y + pad) * sy;
    let bx = ex * c.abs() + ey * s.abs();
    let by = ex * s.abs() + ey * c.abs();
    let world_rect = Rect::new(center.x - bx, center.y - by, bx * 2.0, by * 2.0);
    let area = world_rect.intersect(q.clip);
    let x0 = area.x.floor().max(0.0) as u32;
    let y0 = area.y.floor().max(0.0) as u32;
    let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
    let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
    let inv_sx = 1.0 / sx;
    let inv_sy = 1.0 / sy;
    for y in y0..y1 {
        for x in x0..x1 {
            let dp = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - center;
            let p = Vec2::new((dp.x * c + dp.y * s) * inv_sx, (-dp.x * s + dp.y * c) * inv_sy);
            let r = corner_radius(p, &q.radii);
            let sd = rounded_box_sdf(p, half, r);
            if q.is_shadow {
                let b = q.shadow_blur.max(1.0);
                let t = (sd / b + 0.15).clamp(0.0, 1.0);
                let soft = (1.0 - t) * (1.0 - t);
                let a = soft * q.color.w * q.opacity;
                if a > 0.0005 {
                    let src = Vec4::new(q.color.x, q.color.y, q.color.z, a);
                    blend_px(&mut fb[(y * w + x) as usize], src, q.blend);
                }
                continue;
            }
            if sd > 0.5 {
                continue;
            }
            let cov = (0.5 - sd).clamp(0.0, 1.0);
            let uv = Vec2::new((p.x + half.x) / q.rect.w.max(1e-4), (p.y + half.y) / q.rect.h.max(1e-4));
            let fill = if let Some(ns) = q.nine_slice {
                sample_nine_slice(ns, q.rect, uv, q.color, sampler)
            } else if let Some((img_id, uv_rect)) = q.image {
                let sub = Vec2::new(
                    uv_rect.x + (uv_rect.z - uv_rect.x) * uv.x,
                    uv_rect.y + (uv_rect.w - uv_rect.y) * uv.y,
                );
                let tex = sampler.map(|f| f(img_id, sub)).unwrap_or(Vec4::ONE);
                let tint = if q.color.w > 0.0 { q.color } else { Vec4::ONE };
                Vec4::new(tex.x * tint.x, tex.y * tint.y, tex.z * tint.z, tex.w * tint.w)
            } else if let Some(grad) = q.gradient {
                eval_gradient(grad, uv)
            } else {
                q.color
            };
            let base = if q.border_width > 0.0 {
                let bt = (sd + q.border_width + 0.5).clamp(0.0, 1.0);
                let ba = q.border_color.w * bt;
                let fa = fill.w * (1.0 - bt);
                let oa = ba + fa;
                if oa > 1e-5 {
                    Vec4::new(
                        (q.border_color.x * ba + fill.x * fa) / oa,
                        (q.border_color.y * ba + fill.y * fa) / oa,
                        (q.border_color.z * ba + fill.z * fa) / oa,
                        oa,
                    )
                } else {
                    Vec4::ZERO
                }
            } else {
                fill
            };
            let src = Vec4::new(base.x, base.y, base.z, base.w * cov * q.opacity);
            if src.w > 0.0005 {
                blend_px(&mut fb[(y * w + x) as usize], src, q.blend);
            }
        }
    }
}

fn sample_nine_slice(
    ns: NineSlice,
    rect: Rect,
    uv: Vec2,
    tint: Color,
    sampler: Option<ImageSampler<'_>>,
) -> Color {
    let map_axis = |u: f32, size: f32, b0: f32, b1: f32, u0: f32, u1: f32| -> f32 {
        let px = u * size;
        if px < b0 && b0 > 1e-4 {
            (px / b0) * u0
        } else if px > size - b1 && b1 > 1e-4 {
            1.0 - u1 + ((px - (size - b1)) / b1) * u1
        } else {
            let mid = (size - b0 - b1).max(1e-4);
            let t = ((px - b0) / mid).clamp(0.0, 1.0);
            u0 + t * (1.0 - u0 - u1)
        }
    };
    let su = map_axis(uv.x, rect.w.max(1.0), ns.left, ns.right, ns.uv_border.x, ns.uv_border.z);
    let sv = map_axis(uv.y, rect.h.max(1.0), ns.top, ns.bottom, ns.uv_border.y, ns.uv_border.w);
    let tex = sampler.map(|f| f(ns.image_id, Vec2::new(su, sv))).unwrap_or(Vec4::ONE);
    let c = if tint.w > 0.0 { tint } else { Vec4::ONE };
    Vec4::new(tex.x * c.x, tex.y * c.y, tex.z * c.z, tex.w * c.w)
}

fn draw_glyph(fb: &mut [Color], w: u32, h: u32, g: &DrawGlyph, font: &dyn FontProvider) {
    let area = g.rect.intersect(g.clip);
    let x0 = area.x.floor().max(0.0) as u32;
    let y0 = area.y.floor().max(0.0) as u32;
    let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
    let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
    for y in y0..y1 {
        for x in x0..x1 {
            let u = (x as f32 + 0.5 - g.rect.x) / g.rect.w.max(1.0);
            let v = (y as f32 + 0.5 - g.rect.y) / g.rect.h.max(1.0);
            let cov = font.sample_glyph(g.ch, u, v);
            if cov > 0.001 {
                let src = Vec4::new(g.color.x, g.color.y, g.color.z, g.color.w * cov * g.opacity);
                blend_px(&mut fb[(y * w + x) as usize], src, g.blend);
            }
        }
    }
    if g.underline {
        let uh = (g.rect.h * 0.08).max(1.0);
        let ur = Rect::new(g.rect.x, g.rect.y + g.rect.h, g.rect.w, uh).intersect(g.clip);
        let ux0 = ur.x.floor().max(0.0) as u32;
        let uy0 = ur.y.floor().max(0.0) as u32;
        let ux1 = (ur.x + ur.w).ceil().clamp(0.0, w as f32) as u32;
        let uy1 = (ur.y + ur.h).ceil().clamp(0.0, h as f32) as u32;
        for y in uy0..uy1 {
            for x in ux0..ux1 {
                let src = Vec4::new(g.color.x, g.color.y, g.color.z, g.color.w * g.opacity);
                blend_px(&mut fb[(y * w + x) as usize], src, g.blend);
            }
        }
    }
}

fn draw_path(fb: &mut [Color], w: u32, h: u32, p: &DrawPath) {
    let polys = p.path.flatten(8);
    if let Some(fill) = p.fill {
        let (mut min_x, mut min_y, mut max_x, mut max_y) = (w as f32, h as f32, 0.0f32, 0.0f32);
        for poly in &polys {
            for pt in poly {
                min_x = min_x.min(pt.x);
                min_y = min_y.min(pt.y);
                max_x = max_x.max(pt.x);
                max_y = max_y.max(pt.y);
            }
        }
        let area = Rect::new(min_x - 1.0, min_y - 1.0, max_x - min_x + 2.0, max_y - min_y + 2.0).intersect(p.clip);
        let x0 = area.x.floor().max(0.0) as u32;
        let y0 = area.y.floor().max(0.0) as u32;
        let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
        let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                let inside = point_in_polys(pt, &polys);
                let d = dist_to_polys(pt, &polys);
                let sd = if inside { -d } else { d };
                let cov = (0.5 - sd).clamp(0.0, 1.0);
                if cov > 0.001 {
                    let src = Vec4::new(fill.x, fill.y, fill.z, fill.w * cov * p.opacity);
                    blend_px(&mut fb[(y * w + x) as usize], src, p.blend);
                }
            }
        }
    }
    if let Some((col, width)) = p.stroke {
        let half = (width * 0.5).max(0.5);
        for poly in &polys {
            let mut min_x = w as f32;
            let mut min_y = h as f32;
            let mut max_x = 0.0f32;
            let mut max_y = 0.0f32;
            for pt in poly {
                min_x = min_x.min(pt.x - half - 1.0);
                min_y = min_y.min(pt.y - half - 1.0);
                max_x = max_x.max(pt.x + half + 1.0);
                max_y = max_y.max(pt.y + half + 1.0);
            }
            let area = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y).intersect(p.clip);
            let x0 = area.x.floor().max(0.0) as u32;
            let y0 = area.y.floor().max(0.0) as u32;
            let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
            let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
            for y in y0..y1 {
                for x in x0..x1 {
                    let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                    let mut best = f32::INFINITY;
                    for seg in poly.windows(2) {
                        best = best.min(dist_to_seg(pt, seg[0], seg[1]));
                    }
                    let cov = (half + 0.5 - best).clamp(0.0, 1.0);
                    if cov > 0.001 {
                        let src = Vec4::new(col.x, col.y, col.z, col.w * cov * p.opacity);
                        blend_px(&mut fb[(y * w + x) as usize], src, p.blend);
                    }
                }
            }
        }
    }
}

fn dist_to_seg(pt: Vec2, a: Vec2, b: Vec2) -> f32 {
    let ab = b - a;
    let len2 = ab.dot(ab).max(1e-6);
    let t = ((pt - a).dot(ab) / len2).clamp(0.0, 1.0);
    (pt - (a + ab * t)).length()
}

fn dist_to_polys(pt: Vec2, polys: &[Vec<Vec2>]) -> f32 {
    let mut best = f32::INFINITY;
    for poly in polys {
        for seg in poly.windows(2) {
            best = best.min(dist_to_seg(pt, seg[0], seg[1]));
        }
    }
    best
}

fn point_in_polys(pt: Vec2, polys: &[Vec<Vec2>]) -> bool {
    let mut inside = false;
    for poly in polys {
        let mut j = poly.len().saturating_sub(1);
        for i in 0..poly.len() {
            let (pi, pj) = (poly[i], poly[j]);
            if ((pi.y > pt.y) != (pj.y > pt.y))
                && (pt.x < (pj.x - pi.x) * (pt.y - pi.y) / (pj.y - pi.y + 1e-9) + pi.x)
            {
                inside = !inside;
            }
            j = i;
        }
    }
    inside
}

fn corner_radius(p: Vec2, radii: &[f32; 4]) -> f32 {
    if p.x >= 0.0 {
        if p.y < 0.0 { radii[1] } else { radii[2] }
    } else if p.y < 0.0 {
        radii[0]
    } else {
        radii[3]
    }
}

fn rounded_box_sdf(p: Vec2, half: Vec2, r: f32) -> f32 {
    let r = r.min(half.x.min(half.y)).max(0.0);
    let qx = p.x.abs() - half.x + r;
    let qy = p.y.abs() - half.y + r;
    let ox = qx.max(0.0);
    let oy = qy.max(0.0);
    (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - r
}

fn eval_gradient(g: Gradient, uv: Vec2) -> Color {
    match g {
        Gradient::Linear { angle_rad, start, end } => {
            let d = Vec2::new(cos(angle_rad), sin(angle_rad));
            let t = ((uv - Vec2::splat(0.5)).dot(d) + 0.5).clamp(0.0, 1.0);
            start + (end - start) * t
        }
        Gradient::Radial { center, radius, inner, outer } => {
            let t = ((uv - center).length() / radius.max(1e-4)).clamp(0.0, 1.0);
            inner + (outer - inner) * t
        }
    }
}

fn blend_px(dst: &mut Color, src: Color, mode: BlendMode) {
    let a = src.w.clamp(0.0, 1.0);
    let out_a = a + dst.w * (1.0 - a);
    let rgb = match mode {
        BlendMode::Normal => {
            if out_a <= 1e-6 {
                [0.0; 3]
            } else {
                let da = dst.w * (1.0 - a);
                [
                    (src.x * a + dst.x * da) / out_a,
                    (src.y * a + dst.y * da) / out_a,
                    (src.z * a + dst.z * da) / out_a,
                ]
            }
        }
        BlendMode::Additive => [dst.x + src.x * a, dst.y + src.y * a, dst.z + src.z * a],
        BlendMode::Multiply => [
            dst.x * (1.0 - a) + dst.x * src.x * a,
            dst.y * (1.0 - a) + dst.y * src.y * a,
            dst.z * (1.0 - a) + dst.z * src.z * a,
        ],
        BlendMode::Screen => [
            dst.x * (1.0 - a) + (1.0 - (1.0 - dst.x) * (1.0 - src.x)) * a,
            dst.y * (1.0 - a) + (1.0 - (1.0 - dst.y) * (1.0 - src.y)) * a,
            dst.z * (1.0 - a) + (1.0 - (1.0 - dst.z) * (1.0 - src.z)) * a,
        ],
    };
    *dst = Vec4::new(rgb[0], rgb[1], rgb[2], out_a);
}

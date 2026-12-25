//! Software RGBA8 rasterizer for `DrawList`, used in tests and visual comparisons.
use crate::draw::{DrawList, DrawPath, DrawQuad, Rect};
use crate::text::FontProvider;
use crate::theme::{to_srgb8, BlendMode, Color, Gradient};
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

/// Rasterize a `DrawList` onto an opaque `clear` background using `font` for glyph coverage.
pub fn rasterize(
    list: &DrawList,
    width: u32,
    height: u32,
    clear: Color,
    font: &dyn FontProvider,
) -> Canvas {
    let total = (width as usize) * (height as usize);
    let mut fb = vec![clear; total];
    for q in &list.quads {
        draw_quad(&mut fb, width, height, q);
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

fn draw_quad(fb: &mut [Color], w: u32, h: u32, q: &DrawQuad) {
    let area = q.rect.intersect(q.clip);
    let x0 = area.x.floor().max(0.0) as u32;
    let y0 = area.y.floor().max(0.0) as u32;
    let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
    let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
    let half = Vec2::new(q.rect.w * 0.5, q.rect.h * 0.5);
    let center = q.rect.center();
    for y in y0..y1 {
        for x in x0..x1 {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5) - center;
            let r = corner_radius(p, &q.radii);
            let sd = rounded_box_sdf(p, half, r);
            if q.is_shadow {
                let b = q.shadow_blur.max(1.0);
                let a = (1.0 - (sd / b).clamp(0.0, 1.0)) * q.color.w * q.opacity;
                if a > 0.001 {
                    let src = Vec4::new(q.color.x, q.color.y, q.color.z, a);
                    blend_px(&mut fb[(y * w + x) as usize], src, q.blend);
                }
                continue;
            }
            if sd > 0.5 {
                continue;
            }
            let cov = (0.5 - sd).clamp(0.0, 1.0);
            let uv = Vec2::new((p.x + half.x) / q.rect.w.max(1.0), (p.y + half.y) / q.rect.h.max(1.0));
            let base = if q.border_width > 0.0 && sd > -q.border_width {
                q.border_color
            } else if let Some(grad) = q.gradient {
                eval_gradient(grad, uv)
            } else {
                q.color
            };
            let src = Vec4::new(base.x, base.y, base.z, base.w * cov * q.opacity);
            if src.w > 0.001 {
                blend_px(&mut fb[(y * w + x) as usize], src, q.blend);
            }
        }
    }
}

fn draw_glyph(fb: &mut [Color], w: u32, h: u32, g: &crate::draw::DrawGlyph, font: &dyn FontProvider) {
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
}

fn draw_path(fb: &mut [Color], w: u32, h: u32, p: &DrawPath) {
    let polys = p.path.flatten(8);
    if let Some(fill) = p.fill {
        let mut min_x = w as f32;
        let mut min_y = h as f32;
        let mut max_x = 0.0f32;
        let mut max_y = 0.0f32;
        for poly in &polys {
            for pt in poly {
                min_x = min_x.min(pt.x);
                min_y = min_y.min(pt.y);
                max_x = max_x.max(pt.x);
                max_y = max_y.max(pt.y);
            }
        }
        let area = Rect::new(min_x, min_y, max_x - min_x, max_y - min_y).intersect(p.clip);
        let x0 = area.x.floor().max(0.0) as u32;
        let y0 = area.y.floor().max(0.0) as u32;
        let x1 = (area.x + area.w).ceil().clamp(0.0, w as f32) as u32;
        let y1 = (area.y + area.h).ceil().clamp(0.0, h as f32) as u32;
        for y in y0..y1 {
            for x in x0..x1 {
                let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                if point_in_polys(pt, &polys) {
                    let src = Vec4::new(fill.x, fill.y, fill.z, fill.w * p.opacity);
                    blend_px(&mut fb[(y * w + x) as usize], src, p.blend);
                }
            }
        }
    }
    if let Some((col, width)) = p.stroke {
        let half = (width * 0.5).max(0.5);
        for poly in &polys {
            for seg in poly.windows(2) {
                let (a, b) = (seg[0], seg[1]);
                let box_r = Rect::new(a.x.min(b.x) - half, a.y.min(b.y) - half, (a.x - b.x).abs() + half * 2.0, (a.y - b.y).abs() + half * 2.0).intersect(p.clip);
                let x0 = box_r.x.floor().max(0.0) as u32;
                let y0 = box_r.y.floor().max(0.0) as u32;
                let x1 = (box_r.x + box_r.w).ceil().clamp(0.0, w as f32) as u32;
                let y1 = (box_r.y + box_r.h).ceil().clamp(0.0, h as f32) as u32;
                let ab = b - a;
                let len2 = ab.dot(ab).max(1e-6);
                for y in y0..y1 {
                    for x in x0..x1 {
                        let pt = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
                        let t = ((pt - a).dot(ab) / len2).clamp(0.0, 1.0);
                        let d = (pt - (a + ab * t)).length();
                        if d <= half + 0.5 {
                            let cov = (half + 0.5 - d).clamp(0.0, 1.0);
                            let src = Vec4::new(col.x, col.y, col.z, col.w * cov * p.opacity);
                            blend_px(&mut fb[(y * w + x) as usize], src, p.blend);
                        }
                    }
                }
            }
        }
    }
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
    let out_rgb = match mode {
        BlendMode::Normal => Vec3_lerp(*dst, src, a),
        BlendMode::Additive => [dst.x + src.x * a, dst.y + src.y * a, dst.z + src.z * a],
        BlendMode::Multiply => Vec3_lerp(*dst, Vec4::new(dst.x * src.x, dst.y * src.y, dst.z * src.z, 1.0), a),
        BlendMode::Screen => {
            let sx = 1.0 - (1.0 - dst.x) * (1.0 - src.x);
            let sy = 1.0 - (1.0 - dst.y) * (1.0 - src.y);
            let sz = 1.0 - (1.0 - dst.z) * (1.0 - src.z);
            Vec3_lerp(*dst, Vec4::new(sx, sy, sz, 1.0), a)
        }
    };
    *dst = Vec4::new(out_rgb[0], out_rgb[1], out_rgb[2], a + dst.w * (1.0 - a));
}

#[allow(non_snake_case)]
fn Vec3_lerp(d: Color, s: Color, a: f32) -> [f32; 3] {
    [d.x * (1.0 - a) + s.x * a, d.y * (1.0 - a) + s.y * a, d.z * (1.0 - a) + s.z * a]
}

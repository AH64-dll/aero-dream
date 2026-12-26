//! Converts `aero_ui::DrawList` into ordered `DrawItem`s for `aero-draw`.
use crate::sdf_font::BitmapAtlas;
use crate::{kind, Batch, DrawItem};
use aero_math::Vec2;
use aero_ui::{BlendMode, DrawList, Gradient};

fn blend_flag(b: BlendMode) -> u32 {
    match b {
        BlendMode::Normal => 0,
        BlendMode::Additive => kind::FLAG_ADDITIVE,
        BlendMode::Multiply => kind::FLAG_MULTIPLY,
        BlendMode::Screen => kind::FLAG_SCREEN,
    }
}

/// Push an `aero_ui::DrawList` into `batch`, using `font_tex` (coverage atlas) and `images` map.
pub fn push_ui_list(
    batch: &mut Batch,
    list: &DrawList,
    bitmap: Option<(&BitmapAtlas, u32)>,
    image_lookup: &dyn Fn(u32) -> (u32, [f32; 4]),
) {
    push_ui_list_with_font(batch, list, bitmap, image_lookup);
}

pub fn push_ui_list_with_font(
    batch: &mut Batch,
    list: &DrawList,
    bitmap: Option<(&BitmapAtlas, u32)>,
    image_lookup: &dyn Fn(u32) -> (u32, [f32; 4]),
) {
    for q in &list.quads {
        let clip = [q.clip.x, q.clip.y, q.clip.w, q.clip.h];
        let mut flags = blend_flag(q.blend);
        let mut item = DrawItem {
            rect: [q.rect.x, q.rect.y, q.rect.w, q.rect.h],
            clip,
            color: q.color.to_array(),
            border_color: q.border_color.to_array(),
            radii: q.radii,
            extra: [0.0, 0.0, 0.0, if q.is_shadow { q.shadow_blur } else { q.border_width }],
            xform: [q.transform.rotation, q.transform.scale.x, q.transform.scale.y, q.opacity],
            meta: [0, batch.white_tex, 1, 0],
            ..Default::default()
        };
        if q.transform.translate != Vec2::ZERO {
            item.rect[0] += q.transform.translate.x;
            item.rect[1] += q.transform.translate.y;
        }
        if q.is_shadow {
            flags |= kind::SHADOW;
        } else if let Some(ns) = q.nine_slice {
            let (tex, _) = image_lookup(ns.image_id);
            item.meta[1] = tex;
            item.radii = [ns.left, ns.right, ns.top, ns.bottom];
            item.extra = ns.uv_border.to_array();
            flags |= kind::NINE_SLICE;
        } else if let Some((img_id, uv_r)) = q.image {
            let (tex, _) = image_lookup(img_id);
            item.meta[1] = tex;
            item.uv = uv_r.to_array();
            flags |= kind::IMAGE;
        } else if let Some(g) = q.gradient {
            match g {
                Gradient::Linear { angle_rad, start, end } => {
                    item.color = start.to_array();
                    item.color2 = end.to_array();
                    item.extra[0] = angle_rad;
                    flags |= kind::QUAD | kind::FLAG_GRAD_LINEAR;
                }
                Gradient::Radial { center, radius, inner, outer } => {
                    item.color = inner.to_array();
                    item.color2 = outer.to_array();
                    item.extra[0] = center.x;
                    item.extra[1] = center.y;
                    item.extra[2] = radius;
                    flags |= kind::QUAD | kind::FLAG_GRAD_RADIAL;
                }
            }
        } else {
            flags |= kind::QUAD;
        }
        item.meta[0] = flags;
        batch.items.push(item);
    }

    for p in &list.paths {
        let polys = p.path.flatten(8);
        let prev_clip = batch.default_clip;
        batch.default_clip = [p.clip.x, p.clip.y, p.clip.w, p.clip.h];
        if let Some(fill) = p.fill {
            let c = [fill.x, fill.y, fill.z, fill.w * p.opacity];
            for poly in &polys {
                let tris = ear_clip(poly);
                for (a, b, d) in tris {
                    batch.push_triangle(a, b, d, c, 0.0);
                }
            }
        }
        if let Some((sc, width)) = p.stroke {
            let c = [sc.x, sc.y, sc.z, sc.w * p.opacity];
            for poly in &polys {
                for w in poly.windows(2) {
                    batch.push_line(w[0], w[1], width, c);
                }
            }
        }
        batch.default_clip = prev_clip;
    }

    if let Some((atlas, tex_id)) = bitmap {
        for g in &list.glyphs {
            let uv = atlas.glyph_uv(g.ch);
            batch.items.push(DrawItem {
                rect: [g.rect.x, g.rect.y, g.rect.w, g.rect.h],
                clip: [g.clip.x, g.clip.y, g.clip.w, g.clip.h],
                color: g.color.to_array(),
                uv,
                xform: [0.0, 1.0, 1.0, g.opacity],
                meta: [kind::GLYPH_COV | blend_flag(g.blend), tex_id, 2, 0], // SHARP_CLAMP = 2
                ..Default::default()
            });
            if g.underline {
                let uh = (g.rect.h * 0.08).max(1.0);
                batch.items.push(DrawItem {
                    rect: [g.rect.x, g.rect.y + g.rect.h, g.rect.w, uh],
                    clip: [g.clip.x, g.clip.y, g.clip.w, g.clip.h],
                    color: g.color.to_array(),
                    xform: [0.0, 1.0, 1.0, g.opacity],
                    meta: [kind::QUAD | blend_flag(g.blend), batch.white_tex, 1, 0],
                    ..Default::default()
                });
            }
        }
    }
}

/// Simple ear-clipping triangulator for UI vector paths (handles convex & concave polygons).
pub fn ear_clip(raw: &[Vec2]) -> Vec<(Vec2, Vec2, Vec2)> {
    let mut pts: Vec<Vec2> = raw.to_vec();
    if pts.len() >= 2 && (pts[0] - *pts.last().unwrap()).length() < 1e-4 {
        pts.pop();
    }
    if pts.len() < 3 {
        return Vec::new();
    }
    let area: f32 = (0..pts.len())
        .map(|i| {
            let j = (i + 1) % pts.len();
            pts[i].x * pts[j].y - pts[j].x * pts[i].y
        })
        .sum();
    if area < 0.0 {
        pts.reverse();
    }
    let mut out = Vec::with_capacity(pts.len().saturating_sub(2));
    let mut guard = pts.len() * pts.len() + 4;
    while pts.len() > 3 && guard > 0 {
        guard -= 1;
        let mut clipped = false;
        let n = pts.len();
        for i in 0..n {
            let a = pts[(i + n - 1) % n];
            let b = pts[i];
            let c = pts[(i + 1) % n];
            if cross(a, b, c) <= 1e-5 {
                continue;
            }
            let any_in = (0..n).any(|k| {
                k != (i + n - 1) % n && k != i && k != (i + 1) % n && in_tri(pts[k], a, b, c)
            });
            if !any_in {
                out.push((a, b, c));
                pts.remove(i);
                clipped = true;
                break;
            }
        }
        if !clipped {
            break;
        }
    }
    if pts.len() == 3 {
        out.push((pts[0], pts[1], pts[2]));
    }
    out
}

fn cross(a: Vec2, b: Vec2, c: Vec2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn in_tri(p: Vec2, a: Vec2, b: Vec2, c: Vec2) -> bool {
    let c1 = cross(a, b, p);
    let c2 = cross(b, c, p);
    let c3 = cross(c, a, p);
    c1 >= 0.0 && c2 >= 0.0 && c3 >= 0.0
}

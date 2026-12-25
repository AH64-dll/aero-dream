//! Plain anti-aliased analytic coverage rasterizer for font outlines.
use crate::types::{CoverageBitmap, Outline, PathCmd};
use aero_math::Vec2;

/// Flattens an outline in design units into closed polyline contours in pixel space (Y down).
pub(crate) fn flatten_outline(
    outline: &Outline,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
    height: u32,
) -> Vec<Vec<(Vec2, Vec2)>> {
    let h = height as f32;
    let map = |p: Vec2| Vec2::new(p.x * scale + offset_x, h - (p.y * scale + offset_y));
    let mut contours = Vec::new();
    let mut cur: Vec<(Vec2, Vec2)> = Vec::new();
    let mut pen = Vec2::ZERO;
    let mut start = Vec2::ZERO;

    for &cmd in &outline.cmds {
        match cmd {
            PathCmd::MoveTo(p) => {
                if !cur.is_empty() {
                    if pen.distance(start) > 1e-4 {
                        cur.push((pen, start));
                    }
                    contours.push(std::mem::take(&mut cur));
                }
                pen = map(p);
                start = pen;
            }
            PathCmd::LineTo(p) => {
                let np = map(p);
                if pen.distance(np) > 1e-4 {
                    cur.push((pen, np));
                    pen = np;
                }
            }
            PathCmd::QuadTo(c, p) => {
                let mc = map(c);
                let mp = map(p);
                let steps = quad_steps(pen, mc, mp);
                let mut prev = pen;
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    let u = 1.0 - t;
                    let q = pen * (u * u) + mc * (2.0 * u * t) + mp * (t * t);
                    if prev.distance(q) > 1e-4 {
                        cur.push((prev, q));
                    }
                    prev = q;
                }
                pen = mp;
            }
            PathCmd::CubicTo(c1, c2, p) => {
                let m1 = map(c1);
                let m2 = map(c2);
                let mp = map(p);
                let steps = cubic_steps(pen, m1, m2, mp);
                let mut prev = pen;
                for s in 1..=steps {
                    let t = s as f32 / steps as f32;
                    let u = 1.0 - t;
                    let q = pen * (u * u * u)
                        + m1 * (3.0 * u * u * t)
                        + m2 * (3.0 * u * t * t)
                        + mp * (t * t * t);
                    if prev.distance(q) > 1e-4 {
                        cur.push((prev, q));
                    }
                    prev = q;
                }
                pen = mp;
            }
            PathCmd::Close => {
                if pen.distance(start) > 1e-4 {
                    cur.push((pen, start));
                }
                if !cur.is_empty() {
                    contours.push(std::mem::take(&mut cur));
                }
                pen = start;
            }
        }
    }
    if !cur.is_empty() {
        if pen.distance(start) > 1e-4 {
            cur.push((pen, start));
        }
        contours.push(cur);
    }
    contours
}

fn quad_steps(p0: Vec2, p1: Vec2, p2: Vec2) -> usize {
    let err = p1.distance((p0 + p2) * 0.5);
    (err * 2.0).sqrt().ceil().clamp(2.0, 24.0) as usize
}

fn cubic_steps(p0: Vec2, p1: Vec2, p2: Vec2, p3: Vec2) -> usize {
    let d1 = p1.distance(p0.lerp(p3, 1.0 / 3.0));
    let d2 = p2.distance(p0.lerp(p3, 2.0 / 3.0));
    (d1.max(d2) * 2.0).sqrt().ceil().clamp(2.0, 32.0) as usize
}

/// Rasterizes `outline` into an 8-bit anti-aliased coverage bitmap via analytic trapezoid integration.
pub fn rasterize_coverage(
    outline: &Outline,
    width: u32,
    height: u32,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
) -> CoverageBitmap {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 || !scale.is_finite() || !offset_x.is_finite() || !offset_y.is_finite() {
        return CoverageBitmap { width, height, pixels: vec![0; w.saturating_mul(h)] };
    }
    let contours = flatten_outline(outline, scale, offset_x, offset_y, height);
    let mut area = vec![0.0f32; w * h];
    let mut cover = vec![0.0f32; w * h];

    for contour in &contours {
        for &(mut p0, mut p1) in contour {
            if (p0.y - p1.y).abs() < 1e-6 || !p0.is_finite() || !p1.is_finite() {
                continue;
            }
            let dir = if p1.y > p0.y { 1.0f32 } else { -1.0f32 };
            if dir < 0.0 {
                std::mem::swap(&mut p0, &mut p1);
            }
            let y_min = (p0.y.floor() as isize).max(0);
            let y_max = (p1.y.ceil() as isize).min(h as isize);
            let inv_dy = 1.0 / (p1.y - p0.y);
            for y in y_min..y_max {
                let sy0 = p0.y.max(y as f32);
                let sy1 = p1.y.min((y + 1) as f32);
                if sy1 <= sy0 {
                    continue;
                }
                let dy = (sy1 - sy0) * dir;
                let x0 = p0.x + (p1.x - p0.x) * ((sy0 - p0.y) * inv_dy);
                let x1 = p0.x + (p1.x - p0.x) * ((sy1 - p0.y) * inv_dy);
                let (xa, xb) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
                let x_start = xa.floor() as isize;
                let x_end = (xb.ceil() as isize).max(x_start + 1);
                let row = y as usize * w;
                if x_end <= 0 {
                    // Edge entirely left of pixel 0 contributes full winding to pixel 0+.
                    area[row] += dy;
                    cover[row] += dy;
                    continue;
                }
                if x_start >= w as isize {
                    continue;
                }
                if x_start < 0 {
                    let frac = (0.0 - xa) / (xb - xa).max(1e-6);
                    let clipped = dy * frac.clamp(0.0, 1.0);
                    // Winding crossing left of pixel 0 affects pixel 0 and all pixels right of it.
                    area[row] += clipped;
                    cover[row] += clipped;
                }
                let clamp_s = x_start.max(0);
                let clamp_e = x_end.min(w as isize);
                for x in clamp_s..clamp_e {
                    let fx0 = xa.max(x as f32) - x as f32;
                    let fx1 = xb.min((x + 1) as f32) - x as f32;
                    let avg_x = 0.5 * (fx0 + fx1);
                    let w_frac = if xb - xa > 1e-6 { (fx1 - fx0) / (xb - xa) } else { 1.0 };
                    let partial_dy = dy * w_frac;
                    area[row + x as usize] += partial_dy * (1.0 - avg_x);
                    cover[row + x as usize] += partial_dy;
                }
            }
        }
    }

    let mut pixels = vec![0u8; w * h];
    for y in 0..h {
        let mut winding = 0.0f32;
        let row = y * w;
        for x in 0..w {
            let cov = winding + area[row + x];
            let alpha = cov.abs().clamp(0.0, 1.0);
            pixels[row + x] = (alpha * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
            winding += cover[row + x];
        }
    }
    CoverageBitmap { width, height, pixels }
}

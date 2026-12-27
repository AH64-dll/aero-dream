//! Multi-channel signed distance field (MSDF) generator preserving sharp corners.
use crate::types::{MsdfBitmap, Outline, PathCmd};
use aero_math::Vec2;

const CH_R: u8 = 1;
const CH_G: u8 = 2;
const CH_B: u8 = 4;
const CH_CYAN: u8 = CH_G | CH_B;
const CH_MAGENTA: u8 = CH_R | CH_B;
const CH_YELLOW: u8 = CH_R | CH_G;
const CH_WHITE: u8 = CH_R | CH_G | CH_B;

#[derive(Clone, Copy)]
enum Seg {
    Line(Vec2, Vec2),
    Quad(Vec2, Vec2, Vec2),
    Cubic(Vec2, Vec2, Vec2, Vec2),
}

#[derive(Clone, Copy)]
struct Edge {
    seg: Seg,
    color: u8,
}

impl Seg {
    fn start(&self) -> Vec2 {
        match *self {
            Self::Line(a, _) | Self::Quad(a, _, _) | Self::Cubic(a, _, _, _) => a,
        }
    }
    fn end(&self) -> Vec2 {
        match *self {
            Self::Line(_, b) | Self::Quad(_, _, b) | Self::Cubic(_, _, _, b) => b,
        }
    }
    fn start_dir(&self) -> Vec2 {
        match *self {
            Self::Line(a, b) => (b - a).normalize(),
            Self::Quad(a, b, c) => {
                let d = b - a;
                if d.length_squared() > 1e-8 { d.normalize() } else { (c - a).normalize() }
            }
            Self::Cubic(a, b, c, d) => {
                let v = b - a;
                if v.length_squared() > 1e-8 {
                    v.normalize()
                } else if (c - a).length_squared() > 1e-8 {
                    (c - a).normalize()
                } else {
                    (d - a).normalize()
                }
            }
        }
    }
    fn end_dir(&self) -> Vec2 {
        match *self {
            Self::Line(a, b) => (b - a).normalize(),
            Self::Quad(a, b, c) => {
                let d = c - b;
                if d.length_squared() > 1e-8 { d.normalize() } else { (c - a).normalize() }
            }
            Self::Cubic(a, b, c, d) => {
                let v = d - c;
                if v.length_squared() > 1e-8 {
                    v.normalize()
                } else if (d - b).length_squared() > 1e-8 {
                    (d - b).normalize()
                } else {
                    (d - a).normalize()
                }
            }
        }
    }
    fn point(&self, t: f32) -> Vec2 {
        let u = 1.0 - t;
        match *self {
            Self::Line(a, b) => a.lerp(b, t),
            Self::Quad(a, b, c) => a * (u * u) + b * (2.0 * u * t) + c * (t * t),
            Self::Cubic(a, b, c, d) => {
                a * (u * u * u) + b * (3.0 * u * u * t) + c * (3.0 * u * t * t) + d * (t * t * t)
            }
        }
    }
    fn tangent(&self, t: f32) -> Vec2 {
        let u = 1.0 - t;
        match *self {
            Self::Line(a, b) => (b - a).normalize(),
            Self::Quad(a, b, c) => ((b - a) * u + (c - b) * t).normalize(),
            Self::Cubic(a, b, c, d) => {
                ((b - a) * (u * u) + (c - b) * (2.0 * u * t) + (d - c) * (t * t)).normalize()
            }
        }
    }
    fn split_half(&self) -> (Seg, Seg) {
        match *self {
            Self::Line(a, b) => {
                let m = (a + b) * 0.5;
                (Self::Line(a, m), Self::Line(m, b))
            }
            Self::Quad(a, b, c) => {
                let ab = (a + b) * 0.5;
                let bc = (b + c) * 0.5;
                let m = (ab + bc) * 0.5;
                (Self::Quad(a, ab, m), Self::Quad(m, bc, c))
            }
            Self::Cubic(a, b, c, d) => {
                let ab = (a + b) * 0.5;
                let bc = (b + c) * 0.5;
                let cd = (c + d) * 0.5;
                let abc = (ab + bc) * 0.5;
                let bcd = (bc + cd) * 0.5;
                let m = (abc + bcd) * 0.5;
                (Self::Cubic(a, ab, abc, m), Self::Cubic(m, bcd, cd, d))
            }
        }
    }
    /// A circle that it lies in.
    fn circle(&self) -> (Vec2, f32) {
        let points = match *self {
            Self::Line(a, b) => [a, b, a, b],
            Self::Quad(a, b, c) => [a, b, c, c],
            Self::Cubic(a, b, c, d) => [a, b, c, d],
        };
        let middle = (points[0] + points[1] + points[2] + points[3]) * 0.25;
        (middle, points.iter().map(|p| p.distance(middle)).fold(0.0, f32::max))
    }
    /// Computes `(signed_dist, pseudo_dist, ortho)` from `p` to this segment.
    fn distance(&self, p: Vec2) -> (f32, f32, f32) {
        match *self {
            Self::Line(a, b) => {
                let ab = b - a;
                let len_sq = ab.length_squared();
                if len_sq < 1e-12 {
                    return (p.distance(a), p.distance(a), 0.0);
                }
                let ap = p - a;
                let t = ap.dot(ab) / len_sq;
                let dir = ab / len_sq.sqrt();
                let side = if dir.cross(ap) >= 0.0 { 1.0 } else { -1.0 };
                let closest = a + ab * t.clamp(0.0, 1.0);
                let dist = p.distance(closest);
                let ortho = (dir.cross((p - closest).normalize_or(Vec2::Y))).abs();
                let pseudo = if t < 0.0 || t > 1.0 {
                    dir.cross(ap).abs()
                } else {
                    dist
                };
                (dist * side, pseudo * side, ortho)
            }
            Self::Quad(..) | Self::Cubic(..) => {
                let samples = match *self { Self::Quad(..) => 12, _ => 16 };
                let mut best_t = 0.0f32;
                let mut best_d2 = f32::MAX;
                for i in 0..=samples {
                    let t = i as f32 / samples as f32;
                    let d2 = p.distance(self.point(t));
                    if d2 < best_d2 {
                        best_d2 = d2;
                        best_t = t;
                    }
                }
                // Local ternary/golden refinement around best sampled parameter.
                let mut step = 1.0 / samples as f32;
                for _ in 0..5 {
                    let t0 = (best_t - step).max(0.0);
                    let t1 = (best_t + step).min(1.0);
                    let d0 = p.distance(self.point(t0));
                    let d1 = p.distance(self.point(t1));
                    if d0 < best_d2 {
                        best_d2 = d0;
                        best_t = t0;
                    }
                    if d1 < best_d2 {
                        best_d2 = d1;
                        best_t = t1;
                    }
                    step *= 0.5;
                }
                let q = self.point(best_t);
                let tan = self.tangent(best_t);
                let ap = p - q;
                let side = if tan.cross(ap) >= 0.0 { 1.0 } else { -1.0 };
                let ortho = tan.cross(ap.normalize_or(Vec2::Y)).abs();
                let pseudo = if best_t <= 1e-4 {
                    let sd = self.start_dir();
                    sd.cross(p - self.start()).abs()
                } else if best_t >= 1.0 - 1e-4 {
                    let ed = self.end_dir();
                    ed.cross(p - self.end()).abs()
                } else {
                    best_d2
                };
                (best_d2 * side, pseudo * side, ortho)
            }
        }
    }
}

/// Evaluates the median of an RGB8 MSDF texel as normalized signed distance in `[0, 1]`.
pub fn msdf_median(rgb: [u8; 3]) -> f32 {
    let a = rgb[0].min(rgb[1]);
    let b = rgb[0].max(rgb[1]);
    a.max(b.min(rgb[2])) as f32 / 255.0
}

/// Generates a 3-channel MSDF (`RGB8`, edge at `0.5`, spread `px_range` pixels).
pub fn generate_msdf(
    outline: &Outline,
    width: u32,
    height: u32,
    scale: f32,
    offset_x: f32,
    offset_y: f32,
    px_range: f32,
) -> MsdfBitmap {
    let w = width as usize;
    let h = height as usize;
    if w == 0 || h == 0 {
        return MsdfBitmap { width, height, pixels: Vec::new() };
    }
    let mut contours = build_contours(outline, scale, offset_x, offset_y, height);
    for c in &mut contours {
        color_contour(c);
    }
    let edges: Vec<Edge> = contours.iter().flat_map(|c| c.iter().copied()).collect();
    let circles: Vec<(Vec2, f32)> = edges.iter().map(|e| e.seg.circle()).collect();
    let inv_range = 1.0 / px_range.max(1e-4);

    // Pre-flatten segments for fast exact winding sign check at each texel.
    let seg_lines: Vec<(Vec2, Vec2)> = edges.iter().flat_map(|e| seg_to_lines(&e.seg)).collect();
    let mut pixels = vec![0u8; w * h * 3];

    for y in 0..h {
        let py = y as f32 + 0.5;
        for x in 0..w {
            let px = x as f32 + 0.5;
            let p = Vec2::new(px, py);
            if edges.is_empty() {
                continue;
            }
            let mut best = [(f32::MAX, f32::MAX, -1.0f32); 3]; // (|dist|, signed_pseudo, ortho)
            for (e, (middle, radius)) in edges.iter().zip(&circles) {
                // Most are farther away than what was found already.
                let farthest = (0..3).filter(|ch| e.color & (1 << ch) != 0).map(|ch| best[ch].0).fold(0.0, f32::max);
                if p.distance(*middle) - radius > farthest + 0.01 {
                    continue;
                }
                let (sd, pd, ortho) = e.seg.distance(p);
                let ad = sd.abs();
                for ch in 0..3 {
                    if (e.color & (1 << ch)) == 0 {
                        continue;
                    }
                    let (bd, _, bo) = best[ch];
                    if ad < bd - 1e-4 || ((ad - bd).abs() <= 1e-4 && ortho > bo) {
                        best[ch] = (ad, pd, ortho);
                    }
                }
            }
            let inside = winding_nonzero(p, &seg_lines);
            let sign = if inside { 1.0f32 } else { -1.0f32 };
            let o = (y * w + x) * 3;
            for ch in 0..3 {
                // Combine true channel sign with winding test for consistent inside/outside polarity.
                let mag = best[ch].1.abs().min(best[ch].0 + 1.0);
                let val = sign * mag * inv_range + 0.5;
                pixels[o + ch] = (val * 255.0 + 0.5).floor().clamp(0.0, 255.0) as u8;
            }
        }
    }
    MsdfBitmap { width, height, pixels }
}

fn build_contours(outline: &Outline, scale: f32, ox: f32, oy: f32, height: u32) -> Vec<Vec<Edge>> {
    let h = height as f32;
    let map = |p: Vec2| Vec2::new(p.x * scale + ox, h - (p.y * scale + oy));
    let mut contours = Vec::new();
    let mut cur: Vec<Edge> = Vec::new();
    let mut pen = Vec2::ZERO;
    let mut start = Vec2::ZERO;
    let push_line = |c: &mut Vec<Edge>, a: Vec2, b: Vec2| {
        if a.distance(b) > 1e-4 {
            c.push(Edge { seg: Seg::Line(a, b), color: CH_WHITE });
        }
    };
    for &cmd in &outline.cmds {
        match cmd {
            PathCmd::MoveTo(p) => {
                if !cur.is_empty() {
                    push_line(&mut cur, pen, start);
                    contours.push(std::mem::take(&mut cur));
                }
                pen = map(p);
                start = pen;
            }
            PathCmd::LineTo(p) => {
                let np = map(p);
                push_line(&mut cur, pen, np);
                pen = np;
            }
            PathCmd::QuadTo(c, p) => {
                let mc = map(c);
                let mp = map(p);
                if pen.distance(mp) > 1e-4 || pen.distance(mc) > 1e-4 {
                    cur.push(Edge { seg: Seg::Quad(pen, mc, mp), color: CH_WHITE });
                }
                pen = mp;
            }
            PathCmd::CubicTo(c1, c2, p) => {
                let m1 = map(c1);
                let m2 = map(c2);
                let mp = map(p);
                if pen.distance(mp) > 1e-4 || pen.distance(m1) > 1e-4 || pen.distance(m2) > 1e-4 {
                    cur.push(Edge { seg: Seg::Cubic(pen, m1, m2, mp), color: CH_WHITE });
                }
                pen = mp;
            }
            PathCmd::Close => {
                push_line(&mut cur, pen, start);
                if !cur.is_empty() {
                    contours.push(std::mem::take(&mut cur));
                }
                pen = start;
            }
        }
    }
    if !cur.is_empty() {
        push_line(&mut cur, pen, start);
        contours.push(cur);
    }
    contours
}

fn is_corner(a: Vec2, b: Vec2) -> bool {
    a.dot(b) <= 0.0 || a.cross(b).abs() > 0.1411
}

fn color_contour(edges: &mut Vec<Edge>) {
    let n = edges.len();
    if n == 0 {
        return;
    }
    let mut corners = Vec::new();
    for i in 0..n {
        let prev = edges[(i + n - 1) % n].seg.end_dir();
        let next = edges[i].seg.start_dir();
        if is_corner(prev, next) {
            corners.push(i);
        }
    }
    if corners.is_empty() {
        for e in edges.iter_mut() {
            e.color = CH_WHITE;
        }
    } else if corners.len() == 1 {
        let ci = corners[0];
        if n >= 3 {
            edges[ci].color = CH_CYAN;
            for k in 1..n - 1 {
                edges[(ci + k) % n].color = CH_WHITE;
            }
            edges[(ci + n - 1) % n].color = CH_YELLOW;
        } else {
            let (s0, s1) = edges[ci].seg.split_half();
            let (s2, _) = s1.split_half();
            edges.splice(
                ci..=ci,
                [
                    Edge { seg: s0, color: CH_CYAN },
                    Edge { seg: s2, color: CH_WHITE },
                    Edge { seg: s1.split_half().1, color: CH_YELLOW },
                ],
            );
        }
    } else {
        let palette = [CH_CYAN, CH_YELLOW, CH_MAGENTA];
        let mut color_i = 0usize;
        let first = corners[0];
        let mut corner_ptr = 0usize;
        for step in 0..n {
            let idx = (first + step) % n;
            if corner_ptr < corners.len() && corners[corner_ptr] == idx {
                color_i = (color_i + 1) % 3;
                // Avoid giving first and last corner the same color.
                if corner_ptr == corners.len() - 1 && color_i == 1 {
                    color_i = 2;
                }
                corner_ptr += 1;
            }
            edges[idx].color = palette[color_i];
        }
    }
}

fn seg_to_lines(seg: &Seg) -> Vec<(Vec2, Vec2)> {
    match *seg {
        Seg::Line(a, b) => vec![(a, b)],
        Seg::Quad(..) => {
            let mut out = Vec::with_capacity(8);
            let mut p0 = seg.point(0.0);
            for i in 1..=8 {
                let p1 = seg.point(i as f32 / 8.0);
                out.push((p0, p1));
                p0 = p1;
            }
            out
        }
        Seg::Cubic(..) => {
            let mut out = Vec::with_capacity(12);
            let mut p0 = seg.point(0.0);
            for i in 1..=12 {
                let p1 = seg.point(i as f32 / 12.0);
                out.push((p0, p1));
                p0 = p1;
            }
            out
        }
    }
}

fn winding_nonzero(p: Vec2, lines: &[(Vec2, Vec2)]) -> bool {
    let mut wind = 0i32;
    for &(a, b) in lines {
        if a.y <= p.y {
            if b.y > p.y && (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y) > 0.0 {
                wind += 1;
            }
        } else if b.y <= p.y && (b.x - a.x) * (p.y - a.y) - (p.x - a.x) * (b.y - a.y) < 0.0 {
            wind -= 1;
        }
    }
    wind != 0
}

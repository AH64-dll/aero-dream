//! Renderer-facing draw list (quads, glyphs, vector paths, blur requests) plus path trim/morph.
use crate::theme::{BlendMode, Color, Gradient, NineSlice, Transform2D};
use aero_math::{Vec2, Vec4};

/// Axis-aligned rectangle in logical UI pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(self, p: Vec2) -> bool {
        p.x >= self.x && p.y >= self.y && p.x <= self.x + self.w && p.y <= self.y + self.h
    }
    pub fn intersect(self, o: Rect) -> Rect {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
    }
    pub fn center(self) -> Vec2 {
        Vec2::new(self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// Textured, solid, gradient, rounded, bordered, or shadow quad command.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawQuad {
    pub rect: Rect,
    pub clip: Rect,
    pub color: Color,
    pub gradient: Option<Gradient>,
    pub border_color: Color,
    pub border_width: f32,
    pub radii: [f32; 4],
    pub image: Option<(u32, Vec4)>,
    pub nine_slice: Option<NineSlice>,
    pub is_shadow: bool,
    pub shadow_blur: f32,
    pub transform: Transform2D,
    pub opacity: f32,
    pub blend: BlendMode,
}

/// Positioned glyph draw command referencing a `FontProvider` glyph ID.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawGlyph {
    pub rect: Rect,
    pub clip: Rect,
    pub ch: char,
    pub glyph_id: u32,
    pub uv_min: Vec2,
    pub uv_max: Vec2,
    pub color: Color,
    pub opacity: f32,
    pub underline: bool,
    pub blend: BlendMode,
}

/// Backdrop blur region requested for the renderer's post-process pass.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlurRequest {
    pub rect: Rect,
    pub clip: Rect,
    pub radius: f32,
    pub radii: [f32; 4],
}

/// Vector path command for icons, radial wedges, and motion graphics.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PathCmd {
    MoveTo(Vec2),
    LineTo(Vec2),
    QuadTo(Vec2, Vec2),
    CubicTo(Vec2, Vec2, Vec2),
    Close,
}

/// Reusable vector path supporting trim (`0..=1`) and morph interpolation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Path {
    pub cmds: Vec<PathCmd>,
}

impl Path {
    pub fn new() -> Self {
        Self { cmds: Vec::new() }
    }
    pub fn move_to(&mut self, p: Vec2) {
        self.cmds.push(PathCmd::MoveTo(p));
    }
    pub fn line_to(&mut self, p: Vec2) {
        self.cmds.push(PathCmd::LineTo(p));
    }
    pub fn quad_to(&mut self, ctrl: Vec2, to: Vec2) {
        self.cmds.push(PathCmd::QuadTo(ctrl, to));
    }
    pub fn cubic_to(&mut self, c1: Vec2, c2: Vec2, to: Vec2) {
        self.cmds.push(PathCmd::CubicTo(c1, c2, to));
    }
    pub fn close(&mut self) {
        self.cmds.push(PathCmd::Close);
    }

    /// Flatten curves into line polylines (`steps` segments per curve).
    pub fn flatten(&self, steps: usize) -> Vec<Vec<Vec2>> {
        let steps = steps.max(1);
        let mut polys: Vec<Vec<Vec2>> = Vec::new();
        let mut cur = Vec2::ZERO;
        let mut start = Vec2::ZERO;
        for &cmd in &self.cmds {
            match cmd {
                PathCmd::MoveTo(p) => {
                    polys.push(vec![p]);
                    cur = p;
                    start = p;
                }
                PathCmd::LineTo(p) => {
                    if polys.is_empty() {
                        polys.push(vec![cur]);
                    }
                    polys.last_mut().unwrap().push(p);
                    cur = p;
                }
                PathCmd::QuadTo(c, p) => {
                    if polys.is_empty() {
                        polys.push(vec![cur]);
                    }
                    let poly = polys.last_mut().unwrap();
                    for s in 1..=steps {
                        let t = s as f32 / steps as f32;
                        let u = 1.0 - t;
                        poly.push(cur * (u * u) + c * (2.0 * u * t) + p * (t * t));
                    }
                    cur = p;
                }
                PathCmd::CubicTo(c1, c2, p) => {
                    if polys.is_empty() {
                        polys.push(vec![cur]);
                    }
                    let poly = polys.last_mut().unwrap();
                    for s in 1..=steps {
                        let t = s as f32 / steps as f32;
                        let u = 1.0 - t;
                        let pt = cur * (u * u * u)
                            + c1 * (3.0 * u * u * t)
                            + c2 * (3.0 * u * t * t)
                            + p * (t * t * t);
                        poly.push(pt);
                    }
                    cur = p;
                }
                PathCmd::Close => {
                    if let Some(poly) = polys.last_mut() {
                        if poly.last().copied() != Some(start) {
                            poly.push(start);
                        }
                    }
                    cur = start;
                }
            }
        }
        polys
    }

    /// Return a new path keeping only the normalized arc-length slice `[start, end]`.
    pub fn trim(&self, start: f32, end: f32) -> Path {
        let s = start.clamp(0.0, 1.0);
        let e = end.clamp(0.0, 1.0);
        if e <= s {
            return Path::new();
        }
        let polys = self.flatten(8);
        let mut total = 0.0f32;
        for poly in &polys {
            for w in poly.windows(2) {
                total += (w[1] - w[0]).length();
            }
        }
        if total <= 1e-6 {
            return Path::new();
        }
        let d0 = total * s;
        let d1 = total * e;
        let mut out = Path::new();
        let mut acc = 0.0f32;
        for poly in &polys {
            let mut active = false;
            for w in poly.windows(2) {
                let seg = (w[1] - w[0]).length();
                if seg <= 1e-6 {
                    continue;
                }
                let next = acc + seg;
                if next >= d0 && acc <= d1 {
                    let t0 = ((d0 - acc) / seg).clamp(0.0, 1.0);
                    let t1 = ((d1 - acc) / seg).clamp(0.0, 1.0);
                    let p0 = w[0] + (w[1] - w[0]) * t0;
                    let p1 = w[0] + (w[1] - w[0]) * t1;
                    if !active {
                        out.move_to(p0);
                        active = true;
                    }
                    out.line_to(p1);
                } else {
                    active = false;
                }
                acc = next;
            }
        }
        out
    }

    /// Interpolate between `self` and `other` at `t` (`0..=1`) via uniform arc-length resampling.
    pub fn morph(&self, other: &Path, t: f32, samples: usize) -> Path {
        let n = samples.max(2);
        let a = resample_path(self, n);
        let b = resample_path(other, n);
        let mut out = Path::new();
        for i in 0..n {
            let p = a[i] + (b[i] - a[i]) * t;
            if i == 0 {
                out.move_to(p);
            } else {
                out.line_to(p);
            }
        }
        out
    }
}

fn resample_path(path: &Path, samples: usize) -> Vec<Vec2> {
    let polys = path.flatten(8);
    let mut pts: Vec<Vec2> = Vec::new();
    for poly in polys {
        pts.extend(poly);
    }
    if pts.is_empty() {
        return vec![Vec2::ZERO; samples];
    }
    if pts.len() == 1 {
        return vec![pts[0]; samples];
    }
    let mut cum = vec![0.0f32; pts.len()];
    for i in 1..pts.len() {
        cum[i] = cum[i - 1] + (pts[i] - pts[i - 1]).length();
    }
    let total = *cum.last().unwrap();
    if total <= 1e-6 {
        return vec![pts[0]; samples];
    }
    let mut out = Vec::with_capacity(samples);
    let mut seg = 0usize;
    for i in 0..samples {
        let d = total * (i as f32 / (samples - 1) as f32);
        while seg + 1 < cum.len() - 1 && cum[seg + 1] < d {
            seg += 1;
        }
        let span = (cum[seg + 1] - cum[seg]).max(1e-6);
        let f = ((d - cum[seg]) / span).clamp(0.0, 1.0);
        out.push(pts[seg] + (pts[seg + 1] - pts[seg]) * f);
    }
    out
}

/// Vector path draw command with optional fill, stroke, trim, and clip rect.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawPath {
    pub path: Path,
    pub clip: Rect,
    pub fill: Option<Color>,
    pub stroke: Option<(Color, f32)>,
    pub opacity: f32,
    pub blend: BlendMode,
}

/// Complete ordered list of UI primitives handed to the renderer each frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub quads: Vec<DrawQuad>,
    pub glyphs: Vec<DrawGlyph>,
    pub paths: Vec<DrawPath>,
    pub blurs: Vec<BlurRequest>,
}

impl DrawList {
    pub fn clear(&mut self) {
        self.quads.clear();
        self.glyphs.clear();
        self.paths.clear();
        self.blurs.clear();
    }
}

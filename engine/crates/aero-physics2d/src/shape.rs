//! 2D shapes including convex polygons, smooth ghost-vertex chains, and one-way platforms.

use crate::types::{clean_nonneg, inv_rot2, rot2, Aabb2, PhysicsError2D};
use aero_math::{sin_cos, Vec2};

/// Mass, center of mass, and scalar moment of inertia about Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProps2D {
    pub mass: f32,
    pub inv_mass: f32,
    pub center: Vec2,
    pub inertia: f32,
    pub inv_inertia: f32,
}

impl MassProps2D {
    pub const ZERO: Self = Self {
        mass: 0.0, inv_mass: 0.0, center: Vec2::ZERO, inertia: 0.0, inv_inertia: 0.0,
    };

    pub fn new(mass: f32, center: Vec2, inertia: f32) -> Self {
        if !mass.is_finite() || mass <= 0.0 { return Self::ZERO; }
        let ii = if inertia.is_finite() && inertia > 1e-12 { 1.0 / inertia } else { 0.0 };
        Self { mass, inv_mass: 1.0 / mass, center, inertia: inertia.max(0.0), inv_inertia: ii }
    }
}

/// Closed CCW convex polygon with cached outward edge normals.
#[derive(Clone, Debug, PartialEq)]
pub struct Polygon2D {
    pub vertices: Vec<Vec2>,
    pub normals: Vec<Vec2>,
}

impl Polygon2D {
    /// Builds a CCW convex hull polygon from arbitrary 2D points (Andrew monotone chain).
    pub fn from_points(raw: &[Vec2]) -> Result<Self, PhysicsError2D> {
        let mut pts: Vec<Vec2> = raw.iter().copied().filter(|p| p.is_finite()).collect();
        if pts.len() < 3 {
            return Err(PhysicsError2D::new("polygon needs at least 3 finite points"));
        }
        pts.sort_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
        pts.dedup_by(|a, b| (*a - *b).length_squared() < 1e-10);
        if pts.len() < 3 {
            return Err(PhysicsError2D::new("polygon points are coincident"));
        }
        let mut lower: Vec<Vec2> = Vec::with_capacity(pts.len());
        for &p in &pts {
            while lower.len() >= 2 {
                let n = lower.len();
                if (lower[n - 1] - lower[n - 2]).cross(p - lower[n - 2]) > 1e-7 { break; }
                lower.pop();
            }
            lower.push(p);
        }
        let mut upper: Vec<Vec2> = Vec::with_capacity(pts.len());
        for &p in pts.iter().rev() {
            while upper.len() >= 2 {
                let n = upper.len();
                if (upper[n - 1] - upper[n - 2]).cross(p - upper[n - 2]) > 1e-7 { break; }
                upper.pop();
            }
            upper.push(p);
        }
        lower.pop();
        upper.pop();
        lower.extend_from_slice(&upper);
        if lower.len() < 3 {
            return Err(PhysicsError2D::new("polygon points are collinear"));
        }
        let mut normals = Vec::with_capacity(lower.len());
        for i in 0..lower.len() {
            let e = lower[(i + 1) % lower.len()] - lower[i];
            normals.push(Vec2::new(e.y, -e.x).normalize_or(Vec2::Y));
        }
        Ok(Self { vertices: lower, normals })
    }

    pub fn rectangle(half: Vec2) -> Result<Self, PhysicsError2D> {
        if !half.is_finite() || half.x <= 0.0 || half.y <= 0.0 {
            return Err(PhysicsError2D::new("box half extents must be positive"));
        }
        let verts = vec![
            Vec2::new(-half.x, -half.y),
            Vec2::new(half.x, -half.y),
            Vec2::new(half.x, half.y),
            Vec2::new(-half.x, half.y),
        ];
        let normals = vec![-Vec2::Y, Vec2::X, Vec2::Y, -Vec2::X];
        Ok(Self { vertices: verts, normals })
    }

    pub fn support(&self, dir: Vec2) -> Vec2 {
        let mut best = self.vertices[0];
        let mut best_d = best.dot(dir);
        for &v in &self.vertices[1..] {
            let d = v.dot(dir);
            if d > best_d { best_d = d; best = v; }
        }
        best
    }

    pub fn mass_props(&self, density: f32) -> MassProps2D {
        let mut area2 = 0.0f32;
        let mut cx = 0.0f32;
        let mut cy = 0.0f32;
        let mut inertia_z = 0.0f32;
        let n = self.vertices.len();
        for i in 0..n {
            let a = self.vertices[i];
            let b = self.vertices[(i + 1) % n];
            let c = a.cross(b);
            area2 += c;
            cx += (a.x + b.x) * c;
            cy += (a.y + b.y) * c;
            inertia_z += c * (a.x * a.x + a.x * b.x + b.x * b.x + a.y * a.y + a.y * b.y + b.y * b.y);
        }
        if area2 <= 1e-8 { return MassProps2D::ZERO; }
        let area = area2 * 0.5;
        let center = Vec2::new(cx / (3.0 * area2), cy / (3.0 * area2));
        let mass = area * density;
        let i_origin = density * inertia_z / 12.0;
        let inertia = (i_origin - mass * center.length_squared()).max(0.0);
        MassProps2D::new(mass, center, inertia)
    }
}

/// One segment in a smooth chain with neighbor ghost vertices to suppress seam bumps.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChainSegment2D {
    pub ghost_prev: Vec2,
    pub p1: Vec2,
    pub p2: Vec2,
    pub ghost_next: Vec2,
}

#[derive(Clone, Debug)]
pub struct CompoundChild2D {
    pub shape: Shape2D,
    pub offset: Vec2,
    pub angle: f32,
}

#[derive(Clone, Debug)]
pub enum Shape2D {
    Circle { radius: f32 },
    /// Capsule along local Y with total length `2 * (half_height + radius)`.
    Capsule { half_height: f32, radius: f32 },
    Polygon(Polygon2D),
    Segment { a: Vec2, b: Vec2 },
    /// Static chain made of segments with ghost vertices eliminating internal edge snags.
    Chain { segments: Vec<ChainSegment2D>, one_sided: bool },
    /// One-way platform segment solid only when approached along `-normal` from above.
    OneWayPlatform { a: Vec2, b: Vec2, normal: Vec2 },
    Compound(Vec<CompoundChild2D>),
}

impl Shape2D {
    pub fn circle(radius: f32) -> Result<Self, PhysicsError2D> {
        if !radius.is_finite() || radius <= 0.0 {
            return Err(PhysicsError2D::new("circle radius must be positive"));
        }
        Ok(Self::Circle { radius })
    }

    pub fn capsule(half_height: f32, radius: f32) -> Result<Self, PhysicsError2D> {
        if !half_height.is_finite() || half_height < 0.0 || !radius.is_finite() || radius <= 0.0 {
            return Err(PhysicsError2D::new("invalid capsule dimensions"));
        }
        Ok(Self::Capsule { half_height, radius })
    }

    pub fn box_shape(half: Vec2) -> Result<Self, PhysicsError2D> {
        Ok(Self::Polygon(Polygon2D::rectangle(half)?))
    }

    /// Builds a smooth static chain from an ordered polyline (open or closed loop).
    pub fn chain(points: &[Vec2], closed: bool, one_sided: bool) -> Result<Self, PhysicsError2D> {
        let min_pts = if closed { 3 } else { 2 };
        if points.len() < min_pts || points.iter().any(|p| !p.is_finite()) {
            return Err(PhysicsError2D::new("chain needs valid finite points"));
        }
        let n = points.len();
        let seg_count = if closed { n } else { n - 1 };
        let mut segments = Vec::with_capacity(seg_count);
        for i in 0..seg_count {
            let p1 = points[i];
            let p2 = points[(i + 1) % n];
            let ghost_prev = if i > 0 {
                points[i - 1]
            } else if closed {
                points[n - 1]
            } else {
                p1 + (p1 - p2)
            };
            let ghost_next = if i + 2 < n {
                points[i + 2]
            } else if closed {
                points[(i + 2) % n]
            } else {
                p2 + (p2 - p1)
            };
            segments.push(ChainSegment2D { ghost_prev, p1, p2, ghost_next });
        }
        Ok(Self::Chain { segments, one_sided })
    }

    pub fn one_way(a: Vec2, b: Vec2) -> Result<Self, PhysicsError2D> {
        let e = b - a;
        if e.length_squared() < 1e-8 || !a.is_finite() || !b.is_finite() {
            return Err(PhysicsError2D::new("one-way platform endpoints degenerate"));
        }
        // Left-hand perpendicular points upward for left-to-right segments.
        let normal = e.perp().normalize();
        Ok(Self::OneWayPlatform { a, b, normal })
    }

    pub fn is_convex(&self) -> bool {
        matches!(self, Self::Circle { .. } | Self::Capsule { .. } | Self::Polygon(_))
    }

    pub fn is_one_way(&self) -> bool {
        matches!(self, Self::OneWayPlatform { .. })
    }

    pub fn world_bounds(&self, pos: Vec2, c: f32, s: f32) -> Aabb2 {
        match *self {
            Self::Circle { radius } => {
                Aabb2 { min: pos - Vec2::splat(radius), max: pos + Vec2::splat(radius) }
            }
            Self::Capsule { half_height, radius } => {
                let d = rot2(Vec2::new(0.0, half_height), c, s).abs();
                let ext = d + Vec2::splat(radius);
                Aabb2 { min: pos - ext, max: pos + ext }
            }
            Self::Polygon(ref p) => {
                let mut bb = Aabb2::EMPTY;
                for &v in &p.vertices {
                    let wp = pos + rot2(v, c, s);
                    bb = bb.join(Aabb2 { min: wp, max: wp });
                }
                bb
            }
            Self::Segment { a, b } | Self::OneWayPlatform { a, b, .. } => {
                let wa = pos + rot2(a, c, s);
                let wb = pos + rot2(b, c, s);
                Aabb2 { min: wa.min(wb), max: wa.max(wb) }
            }
            Self::Chain { ref segments, .. } => {
                let mut bb = Aabb2::EMPTY;
                for seg in segments {
                    let w1 = pos + rot2(seg.p1, c, s);
                    let w2 = pos + rot2(seg.p2, c, s);
                    bb = bb.join(Aabb2 { min: w1.min(w2), max: w1.max(w2) });
                }
                bb
            }
            Self::Compound(ref children) => {
                let mut bb = Aabb2::EMPTY;
                for ch in children {
                    let (sc, ss) = sin_cos(ch.angle);
                    let wc = c * sc - s * ss;
                    let ws = s * sc + c * ss;
                    let wp = pos + rot2(ch.offset, c, s);
                    bb = bb.join(ch.shape.world_bounds(wp, wc, ws));
                }
                bb
            }
        }
    }

    pub fn support_world(&self, pos: Vec2, c: f32, s: f32, dir: Vec2) -> Vec2 {
        let ld = inv_rot2(dir, c, s);
        let lp = match *self {
            Self::Circle { radius } => ld.normalize_or(Vec2::Y) * radius,
            Self::Capsule { half_height, radius } => {
                let y = if ld.y >= 0.0 { half_height } else { -half_height };
                Vec2::new(0.0, y) + ld.normalize_or(Vec2::Y) * radius
            }
            Self::Polygon(ref p) => p.support(ld),
            _ => Vec2::ZERO,
        };
        pos + rot2(lp, c, s)
    }

    pub fn mass_props(&self, density: f32) -> MassProps2D {
        let d = clean_nonneg(density, 1.0);
        match *self {
            Self::Circle { radius } => {
                let r = radius.max(0.0);
                let m = aero_math::PI * r * r * d;
                MassProps2D::new(m, Vec2::ZERO, 0.5 * m * r * r)
            }
            Self::Capsule { half_height, radius } => {
                let h = half_height * 2.0;
                let r = radius;
                let rect_m = 2.0 * r * h * d;
                let circ_m = aero_math::PI * r * r * d;
                let total = rect_m + circ_m;
                let i_rect = rect_m * ((2.0 * r) * (2.0 * r) + h * h) / 12.0;
                let i_circ = circ_m * (0.5 * r * r + half_height * half_height + 0.5 * r * h);
                MassProps2D::new(total, Vec2::ZERO, i_rect + i_circ)
            }
            Self::Polygon(ref p) => p.mass_props(d),
            Self::Compound(ref children) => {
                let mut total_m = 0.0f32;
                let mut com = Vec2::ZERO;
                for ch in children {
                    let mp = ch.shape.mass_props(d);
                    let (cs, ss) = sin_cos(ch.angle);
                    total_m += mp.mass;
                    com += (ch.offset + rot2(mp.center, cs, ss)) * mp.mass;
                }
                if total_m <= 1e-8 { return MassProps2D::ZERO; }
                com /= total_m;
                let mut inertia = 0.0f32;
                for ch in children {
                    let mp = ch.shape.mass_props(d);
                    let (cs, ss) = sin_cos(ch.angle);
                    let p = ch.offset + rot2(mp.center, cs, ss);
                    inertia += mp.inertia + mp.mass * (p - com).length_squared();
                }
                MassProps2D::new(total_m, com, inertia)
            }
            _ => MassProps2D::ZERO,
        }
    }
}

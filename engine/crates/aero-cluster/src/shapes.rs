//! Shapes that need no file, one metre large so that a scale is a size in metres, and larger ones for tests.
use crate::types::Shape;
use aero_math::{cos, noise::fractal, sin, Vec2, Vec3, Vec4};
use std::f32::consts::{PI, TAU};

pub const BUILT_IN: [&str; 7] = ["box", "sphere", "capsule", "cylinder", "cone", "plane", "wedge"];

/// Such a shape, also under the names that others have for it.
pub fn make(name: &str) -> Option<Shape> {
    Some(match name {
        "box" | "cube" => cube(),
        "sphere" | "ball" => turned(&arc(0.0, 0.5, 24, 0.0, PI), 48),
        "capsule" => {
            let mut line = arc(0.25, 0.25, 12, 0.0, PI * 0.5);
            line.extend(arc(-0.25, 0.25, 12, PI * 0.5, PI));
            turned(&line, 32)
        }
        "cylinder" => {
            let mut s = Shape::default();
            let up = Vec2::new(0.0, 1.0);
            let out = Vec2::new(1.0, 0.0);
            line(&mut s, &[(Vec2::new(0.0, 0.5), up), (Vec2::new(0.5, 0.5), up)], 48);
            line(&mut s, &[(Vec2::new(0.5, 0.5), out), (Vec2::new(0.5, -0.5), out)], 48);
            line(&mut s, &[(Vec2::new(0.5, -0.5), -up), (Vec2::new(0.0, -0.5), -up)], 48);
            s
        }
        "cone" => {
            let mut s = Shape::default();
            let side = Vec2::new(1.0, 0.5).normalize();
            line(&mut s, &[(Vec2::new(0.0, 0.5), side), (Vec2::new(0.5, -0.5), side)], 48);
            let down = Vec2::new(0.0, -1.0);
            line(&mut s, &[(Vec2::new(0.5, -0.5), down), (Vec2::new(0.0, -0.5), down)], 48);
            s
        }
        "plane" | "quad" => {
            let mut s = Shape::default();
            face(&mut s, Vec3::ZERO, Vec3::X * 0.5, Vec3::Z * -0.5);
            s
        }
        "wedge" | "ramp" => wedge(),
        _ => return None,
    })
}

fn face(s: &mut Shape, middle: Vec3, across: Vec3, up: Vec3) {
    let first = s.positions.len() as u32;
    for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
        s.positions.push(middle + across * x + up * y);
        s.normals.push(across.cross(up).normalize());
        s.uvs.push(Vec2::new(x * 0.5 + 0.5, 0.5 - y * 0.5));
    }
    s.triangles.push([first, first + 1, first + 2]);
    s.triangles.push([first, first + 2, first + 3]);
}

fn cube() -> Shape {
    let mut s = Shape::default();
    let h = 0.5;
    for (across, up) in [
        (Vec3::X, Vec3::Y),
        (-Vec3::X, Vec3::Y),
        (Vec3::X, -Vec3::Z),
        (Vec3::X, Vec3::Z),
        (-Vec3::Z, Vec3::Y),
        (Vec3::Z, Vec3::Y),
    ] {
        face(&mut s, across.cross(up) * h, across * h, up * h);
    }
    s
}

fn wedge() -> Shape {
    let mut s = Shape::default();
    let h = 0.5;
    face(&mut s, Vec3::Y * -h, Vec3::X * h, Vec3::Z * h);
    face(&mut s, Vec3::Z * -h, Vec3::X * -h, Vec3::Y * h);
    face(&mut s, Vec3::ZERO, Vec3::X * h, Vec3::new(0.0, h, -h));
    for side in [-1.0f32, 1.0] {
        let first = s.positions.len() as u32;
        let x = side * h;
        for p in [Vec3::new(x, -h, h), Vec3::new(x, -h, -h), Vec3::new(x, h, -h)] {
            s.positions.push(p);
            s.normals.push(Vec3::X * side);
            s.uvs.push(Vec2::new(p.z + h, h - p.y));
        }
        s.triangles.push(if side > 0.0 {
            [first, first + 1, first + 2]
        } else {
            [first, first + 2, first + 1]
        });
    }
    s
}

fn arc(middle: f32, radius: f32, steps: u32, from: f32, to: f32) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for i in 0..=steps {
        let a = from + (to - from) * i as f32 / steps as f32;
        let across = if a == 0.0 || a >= PI { 0.0 } else { sin(a) };
        let n = Vec2::new(across, cos(a));
        out.push((Vec2::new(n.x * radius, middle + n.y * radius), n));
    }
    out
}

fn turned(outline: &[(Vec2, Vec2)], sides: u32) -> Shape {
    let mut s = Shape::default();
    line(&mut s, outline, sides);
    s
}

fn line(s: &mut Shape, outline: &[(Vec2, Vec2)], sides: u32) {
    let first = s.positions.len() as u32;
    let wide = sides + 1;
    for (j, (p, n)) in outline.iter().enumerate() {
        for i in 0..wide {
            let a = (i % sides) as f32 / sides as f32 * TAU;
            let (x, z) = (sin(a), cos(a));
            s.positions.push(Vec3::new(p.x * x, p.y, p.x * z));
            s.normals.push(Vec3::new(n.x * x, n.y, n.x * z));
            s.uvs.push(Vec2::new(i as f32 / sides as f32, j as f32 / (outline.len() - 1) as f32));
        }
    }
    for j in 0..outline.len() as u32 - 1 {
        for i in 0..sides {
            let a = first + j * wide + i;
            let (top, bottom) = (outline[j as usize].0.x, outline[j as usize + 1].0.x);
            if bottom > 0.0 {
                s.triangles.push([a, a + wide, a + wide + 1]);
            }
            if top > 0.0 {
                s.triangles.push([a, a + wide + 1, a + 1]);
            }
        }
    }
}

pub fn recompute_normals(s: &mut Shape) {
    s.normals.clear();
    s.normals.resize(s.positions.len(), Vec3::ZERO);
    for t in &s.triangles {
        let a = s.positions[t[0] as usize];
        let b = s.positions[t[1] as usize];
        let c = s.positions[t[2] as usize];
        let n = (b - a).cross(c - a);
        for &v in t {
            s.normals[v as usize] += n;
        }
    }
    for n in &mut s.normals {
        *n = n.normalize_or(Vec3::Y);
    }
}

/// 1. Displaced noise rock (closed sphere displaced with multi-octave fBM).
pub fn noise_rock(rings: u32, sides: u32) -> Shape {
    let mut s = turned(&arc(0.0, 1.0, rings, 0.0, PI), sides);
    for p in &mut s.positions {
        let d = p.normalize_or(Vec3::Y);
        let n = fractal(d * 2.3, 4, 7);
        let r = 0.8 + 0.35 * n + 0.08 * sin(d.x * 7.0) * cos(d.y * 5.0);
        *p = d * r;
    }
    recompute_normals(&mut s);
    s
}

/// 2. Statue-like metaball/implicit surface via dual-contour / surface-projected icosphere.
pub fn implicit_blob(rings: u32, sides: u32) -> Shape {
    let mut s = turned(&arc(0.0, 1.0, rings, 0.0, PI), sides);
    let balls = [
        (Vec3::new(0.0, -0.35, 0.0), 0.70f32),
        (Vec3::new(0.0, 0.35, 0.05), 0.50f32),
        (Vec3::new(0.40, 0.15, 0.0), 0.32f32),
        (Vec3::new(-0.38, 0.10, 0.10), 0.30f32),
        (Vec3::new(0.0, 0.85, 0.0), 0.28f32),
    ];
    let field = |p: Vec3| -> f32 {
        let mut sum = 0.0f32;
        for &(c, r) in &balls {
            let d2 = (p - c).length_squared().max(1e-4);
            sum += (r * r) / d2;
        }
        sum
    };
    for p in &mut s.positions {
        let dir = p.normalize_or(Vec3::Y);
        let (mut lo, mut hi) = (0.1f32, 2.0f32);
        for _ in 0..20 {
            let mid = (lo + hi) * 0.5;
            if field(dir * mid) > 1.0 {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        *p = dir * ((lo + hi) * 0.5);
    }
    recompute_normals(&mut s);
    s
}

fn add_box(s: &mut Shape, center: Vec3, half: Vec3, mat: u32, color: Vec4) {
    let dirs = [
        (Vec3::X * half.x, Vec3::Y * half.y, Vec3::Z * half.z),
        (-Vec3::X * half.x, Vec3::Y * half.y, -Vec3::Z * half.z),
        (Vec3::Z * half.z, Vec3::X * half.x, Vec3::Y * half.y),
        (Vec3::X * half.x, Vec3::Z * half.z, -Vec3::Y * half.y),
        (Vec3::Y * half.y, Vec3::Z * half.z, Vec3::X * half.x),
        (-Vec3::Y * half.y, Vec3::Z * half.z, -Vec3::X * half.x),
    ];
    for (ac, up, off) in dirs {
        let base = s.positions.len() as u32;
        let n = ac.cross(up).normalize();
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            s.positions.push(center + off + ac * x + up * y);
            s.normals.push(n);
            s.uvs.push(Vec2::new(x * 0.5 + 0.5, 0.5 - y * 0.5));
            s.colors.push(color);
        }
        s.triangles.push([base, base + 1, base + 2]);
        s.triangles.push([base, base + 2, base + 3]);
        s.materials.push(mat);
        s.materials.push(mat);
    }
}

fn add_panel(s: &mut Shape, center: Vec3, ac: Vec3, up: Vec3, segs: u32, mat: u32, color: Vec4) {
    let base = s.positions.len() as u32;
    let n = ac.cross(up).normalize();
    let w = segs + 1;
    for j in 0..w {
        let v = j as f32 / segs as f32;
        for i in 0..w {
            let u = i as f32 / segs as f32;
            s.positions.push(center + ac * (u * 2.0 - 1.0) + up * (v * 2.0 - 1.0));
            s.normals.push(n);
            s.uvs.push(Vec2::new(u, v));
            s.colors.push(color);
        }
    }
    for j in 0..segs {
        for i in 0..segs {
            let a = base + j * w + i;
            s.triangles.push([a, a + 1, a + w + 1]);
            s.triangles.push([a, a + w + 1, a + w]);
            s.materials.push(mat);
            s.materials.push(mat);
        }
    }
}

/// 3. Multi-part building with flat subdivided panels, pillars, trims, and multiple materials.
pub fn multipart_building() -> Shape {
    let mut s = Shape::default();
    let wall = Vec4::new(0.8, 0.78, 0.72, 1.0);
    let glass = Vec4::new(0.25, 0.45, 0.75, 1.0);
    let trim = Vec4::new(0.35, 0.33, 0.30, 1.0);
    for floor in 0..8 {
        let y = floor as f32 * 1.2;
        add_box(&mut s, Vec3::new(0.0, y, 0.0), Vec3::new(4.0, 0.12, 3.0), 2, trim);
        for bay in -3..=3 {
            let x = bay as f32 * 1.1;
            add_box(&mut s, Vec3::new(x, y + 0.6, 2.85), Vec3::new(0.18, 0.48, 0.18), 0, wall);
            add_box(&mut s, Vec3::new(x, y + 0.6, -2.85), Vec3::new(0.18, 0.48, 0.18), 0, wall);
            if bay < 3 {
                let wx = x + 0.55;
                add_panel(&mut s, Vec3::new(wx, y + 0.6, 2.86), Vec3::X * 0.35, Vec3::Y * 0.42, 3, 1, glass);
                add_panel(&mut s, Vec3::new(wx, y + 0.6, -2.86), -Vec3::X * 0.35, Vec3::Y * 0.42, 3, 1, glass);
            }
        }
    }
    add_panel(&mut s, Vec3::new(0.0, 9.6, 0.0), Vec3::X * 4.0, -Vec3::Z * 3.0, 8, 2, trim);
    for k in -4..=4 {
        add_box(&mut s, Vec3::new(k as f32 * 0.9, 9.75, 2.9), Vec3::new(0.35, 0.25, 0.15), 2, trim);
        add_box(&mut s, Vec3::new(k as f32 * 0.9, 9.75, -2.9), Vec3::new(0.35, 0.25, 0.15), 2, trim);
    }
    s
}

/// 4. Skinned tube with smooth 4-bone blend weights along Y.
pub fn skinned_tube(rings: u32, sides: u32) -> Shape {
    let mut outline = Vec::with_capacity(rings as usize + 3);
    let out_n = Vec2::new(1.0, 0.0);
    outline.push((Vec2::new(0.0, 2.0), Vec2::new(0.0, 1.0)));
    outline.push((Vec2::new(0.4, 2.0), Vec2::new(0.0, 1.0)));
    for i in 0..=rings {
        let t = i as f32 / rings as f32;
        let y = 2.0 - t * 4.0;
        let r = 0.4 + 0.08 * sin(t * TAU * 2.0);
        outline.push((Vec2::new(r, y), out_n));
    }
    outline.push((Vec2::new(0.4, -2.0), Vec2::new(0.0, -1.0)));
    outline.push((Vec2::new(0.0, -2.0), Vec2::new(0.0, -1.0)));
    let mut s = turned(&outline, sides);
    for &p in &s.positions {
        let t = ((p.y + 2.0) * 0.25).clamp(0.0, 1.0) * 3.0;
        let b0 = (t.floor() as u16).min(2);
        let f = t - b0 as f32;
        s.joints.push([b0, b0 + 1, 0, 0]);
        s.weights.push(Vec4::new(1.0 - f, f, 0.0, 0.0));
    }
    s
}

/// 5. Canopy of separate foliage cards (each card is a 2-triangle quad).
pub fn foliage_cards(count: u32) -> Shape {
    let mut s = Shape::default();
    s.is_foliage = true;
    for i in 0..count {
        let fi = i as f32;
        let u = (fi * 0.618_034) % 1.0;
        let v = ((fi * 0.754_877) % 1.0) * 2.0 - 1.0;
        let phi = u * TAU;
        let r_xy = (1.0 - v * v).max(0.0).sqrt();
        let rad = 0.6 + 0.8 * ((fi * 0.381_966) % 1.0);
        let center = Vec3::new(cos(phi) * r_xy * rad, v * rad * 0.8 + 1.0, sin(phi) * r_xy * rad);
        let n = (center - Vec3::new(0.0, 1.0, 0.0)).normalize_or(Vec3::Y);
        let up = if n.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
        let tx = up.cross(n).normalize() * 0.16;
        let ty = n.cross(tx).normalize() * 0.16;
        let base = s.positions.len() as u32;
        for (sx, sy, uv) in [
            (-1.0, -1.0, Vec2::new(0.0, 0.0)),
            (1.0, -1.0, Vec2::new(1.0, 0.0)),
            (1.0, 1.0, Vec2::new(1.0, 1.0)),
            (-1.0, 1.0, Vec2::new(0.0, 1.0)),
        ] {
            s.positions.push(center + tx * sx + ty * sy);
            s.normals.push(n);
            s.uvs.push(uv);
        }
        s.triangles.push([base, base + 1, base + 2]);
        s.triangles.push([base, base + 2, base + 3]);
    }
    s
}

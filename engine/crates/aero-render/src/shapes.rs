//! Shapes that need no file. All are one metre large, so that a scale is a size in metres.
use crate::mesh::Shape;
use aero_math::{cos, sin, Vec2, Vec3};
use std::f32::consts::{PI, TAU};

pub const BUILT_IN: [&str; 7] = ["box", "sphere", "capsule", "cylinder", "cone", "plane", "wedge"];

pub fn make(name: &str) -> Option<Shape> {
    Some(match name {
        "box" => cube(),
        "sphere" => turned(&arc(0.0, 0.5, 24, 0.0, PI), 48),
        "capsule" => {
            // Twice as high as wide.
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
        "plane" => {
            let mut s = Shape::default();
            face(&mut s, Vec3::ZERO, Vec3::X * 0.5, Vec3::Z * -0.5);
            s
        }
        "wedge" => wedge(),
        _ => return None,
    })
}

/// A flat square from its middle and two half sides. Its normal is `across` x `up`.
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
        (Vec3::Z, Vec3::X),
        (Vec3::X, Vec3::Z),
        (Vec3::Y, Vec3::Z),
        (-Vec3::Y, Vec3::Z),
    ] {
        face(&mut s, across.cross(up) * h, across * h, up * h);
    }
    s
}

/// A ramp that rises towards -Z.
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
        s.triangles.push(if side > 0.0 { [first, first + 1, first + 2] } else { [first, first + 2, first + 1] });
    }
    s
}

/// Points of an outline, right of the axis, with their normals: an arc from the top.
fn arc(middle: f32, radius: f32, steps: u32, from: f32, to: f32) -> Vec<(Vec2, Vec2)> {
    let mut out = Vec::new();
    for i in 0..=steps {
        let a = from + (to - from) * i as f32 / steps as f32;
        // Exactly on the axis at the poles.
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

/// Turns an outline that goes from top to bottom around the Y axis.
fn line(s: &mut Shape, outline: &[(Vec2, Vec2)], sides: u32) {
    let first = s.positions.len() as u32;
    let wide = sides + 1;
    for (j, (p, n)) in outline.iter().enumerate() {
        for i in 0..wide {
            // The last column is exactly the first, with another uv.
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

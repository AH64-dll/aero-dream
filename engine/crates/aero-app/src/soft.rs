//! What cloth and ropes look like: a grid and a tube with a bone at each point that the physics moves.
use aero_math::{cos, sin, Mat3, Quat, Vec2, Vec3, Vec4, TAU};
use aero_mech::{Mechanics, SoftView};
use aero_render::{Library, Moved, Shape};
use aero_script::{row_of, Cloth, Rope};
use aero_world::World;
use std::collections::{BTreeMap, BTreeSet};

type Torn = BTreeSet<(usize, usize)>;

/// Remembers which torn shapes it has made.
#[derive(Default)]
pub(crate) struct Soft {
    /// How many links had torn, for the name of each shape.
    torn: BTreeMap<String, usize>,
}

impl Soft {
    /// All cloth and ropes as they hang now.
    pub fn show(&mut self, world: &World, mechanics: &Mechanics, library: &Library) -> Vec<Moved> {
        let mut out = Vec::new();
        for view in mechanics.cloths() {
            let Some(c) = row_of::<Cloth>(world, view.entity.index) else { continue };
            let (cols, rows) = (c.cols.clamp(2, 64) as usize, c.rows.clamp(2, 64) as usize);
            if view.points.len() != cols * rows {
                continue;
            }
            let space = c.spacing.max(0.02);
            let whole = format!("cloth {cols} {rows} {space}");
            let shape = self.shape(library, &view, whole, |torn| cloth(cols, rows, space, torn));
            out.push(Moved { entity: view.entity, shape, pieces: draped(view.points, cols, space), hold: None });
        }
        for view in mechanics.ropes() {
            let Some(r) = row_of::<Rope>(world, view.entity.index) else { continue };
            let parts = view.points.len() - 1;
            let step = r.end_offset.length().max(1e-3) / parts as f32;
            let whole = format!("rope {parts} {step} {}", r.width);
            let shape = self.shape(library, &view, whole, |torn| rope(parts, step, r.width * 0.5, torn));
            out.push(Moved { entity: view.entity, shape, pieces: strung(view.points, step), hold: None });
        }
        out
    }

    /// Whole ones share their shape. One that is torn gets its own, and a new one whenever it tears further.
    fn shape(&mut self, library: &Library, view: &SoftView, whole: String, make: impl Fn(&Torn) -> Shape) -> String {
        let torn: Torn = view.torn().map(|(a, b)| (a.min(b), a.max(b))).collect();
        let name = if torn.is_empty() { whole } else { format!("torn {} {}", view.entity.index, view.entity.generation) };
        let is_known = library.has(&name) && (torn.is_empty() || self.torn.get(&name) == Some(&torn.len()));
        if !is_known {
            if let Err(why) = library.put(&name, &make(&torn)) {
                eprintln!("{name}: {why}");
            }
            self.torn.insert(name.clone(), torn.len());
        }
        name
    }

    pub fn clear(&mut self) {
        self.torn.clear();
    }
}

/// More vertices than points, so that few points still look round, but never too many.
fn finer(points: usize, most: usize) -> usize {
    (most / points.max(1)).clamp(1, 4)
}

/// Lies in X and -Y, with its first point in the middle of the world. It has two sides, a little apart.
fn cloth(cols: usize, rows: usize, space: f32, torn: &Torn) -> Shape {
    let k = finer(cols.max(rows), 36);
    let (wide, high) = ((cols - 1) * k + 1, (rows - 1) * k + 1);
    let mut s = Shape { has_morphs: true, ..Shape::default() };
    for side in [1.0f32, -1.0] {
        for j in 0..high {
            for i in 0..wide {
                let (c, r) = ((i / k).min(cols - 2), (j / k).min(rows - 2));
                let (u, v) = (i as f32 / k as f32, j as f32 / k as f32);
                let (a, b) = (u - c as f32, v - r as f32);
                s.positions.push(Vec3::new(u * space, -v * space, side * 0.004));
                s.normals.push(Vec3::Z * side);
                s.uvs.push(Vec2::new(i as f32 / (wide - 1) as f32, j as f32 / (high - 1) as f32));
                let first = (r * cols + c) as u16;
                s.joints.push([first, first + 1, first + cols as u16, first + cols as u16 + 1]);
                s.weights.push(Vec4::new((1.0 - a) * (1.0 - b), a * (1.0 - b), (1.0 - a) * b, a * b));
            }
        }
    }
    // A square with a torn thread is gone. That is the hole.
    let is_gone = |c: usize, r: usize| {
        let at = |c: usize, r: usize| r * cols + c;
        let (a, b, d, e) = (at(c, r), at(c + 1, r), at(c, r + 1), at(c + 1, r + 1));
        [(a, b), (a, d), (a, e), (b, d), (b, e), (d, e)].iter().any(|link| torn.contains(link))
    };
    for j in 0..high - 1 {
        for i in 0..wide - 1 {
            if !torn.is_empty() && is_gone(i / k, j / k) {
                continue;
            }
            for back in [false, true] {
                let a = (if back { wide * high } else { 0 } + j * wide + i) as u32;
                let (b, c, d) = (a + 1, a + wide as u32, a + wide as u32 + 1);
                s.triangles.extend(if back { [[a, d, c], [a, b, d]] } else { [[a, c, d], [a, d, b]] });
            }
        }
    }
    hold_something(&mut s);
    s
}

/// What takes each point of the flat cloth to where it is, turned as the cloth is there.
fn draped(points: &[Vec3], cols: usize, space: f32) -> Vec<(Quat, Vec3)> {
    let rows = points.len() / cols;
    let at = |c: usize, r: usize| points[r * cols + c];
    let one = |i: usize| {
        let (c, r) = (i % cols, i / cols);
        let across = at((c + 1).min(cols - 1), r) - at(c.saturating_sub(1), r);
        let up = at(c, r.saturating_sub(1)) - at(c, (r + 1).min(rows - 1));
        let x = across.normalize_or(Vec3::X);
        let z = x.cross(up).normalize_or(x.basis().0);
        let turn = Quat::from_mat3(Mat3 { x, y: z.cross(x), z });
        (turn, points[i] - turn * Vec3::new(c as f32 * space, r as f32 * -space, 0.0))
    };
    (0..points.len()).map(one).collect()
}

const SIDES: usize = 8;

/// Hangs down from the middle of the world.
fn rope(parts: usize, step: f32, radius: f32, torn: &Torn) -> Shape {
    let k = finer(parts, 96);
    let rings = parts * k + 1;
    let mut s = Shape { has_morphs: true, ..Shape::default() };
    let around = |j: usize| {
        let a = (j % SIDES) as f32 / SIDES as f32 * TAU;
        Vec3::new(cos(a), 0.0, sin(a))
    };
    for i in 0..rings {
        let node = (i / k).min(parts - 1);
        let along = i as f32 / k as f32;
        for j in 0..=SIDES {
            s.positions.push(around(j) * radius - Vec3::Y * (along * step));
            s.normals.push(around(j));
            s.uvs.push(Vec2::new(j as f32 / SIDES as f32, along * step));
            s.joints.push([node as u16, node as u16 + 1, 0, 0]);
            let part = along - node as f32;
            s.weights.push(Vec4::new(1.0 - part, part, 0.0, 0.0));
        }
    }
    let is_gone = |node: usize| torn.contains(&(node, node + 1));
    let wide = SIDES as u32 + 1;
    for i in (0..rings - 1).filter(|i| !is_gone(i / k)) {
        for j in 0..SIDES as u32 {
            let a = i as u32 * wide + j;
            s.triangles.extend([[a, a + 1, a + wide + 1], [a, a + wide + 1, a + wide]]);
        }
    }
    let mut lid = |node: usize, is_top: bool| {
        let first = s.positions.len() as u32;
        let normal = if is_top { Vec3::Y } else { -Vec3::Y };
        let middle = -Vec3::Y * (node as f32 * step);
        for j in 0..=SIDES {
            s.positions.push(if j == SIDES { middle } else { middle + around(j) * radius });
            s.normals.push(normal);
            s.uvs.push(Vec2::ZERO);
            s.joints.push([node as u16, 0, 0, 0]);
            s.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
        }
        for j in 0..SIDES as u32 {
            let (a, b) = (first + j, first + (j + 1) % SIDES as u32);
            s.triangles.push(if is_top { [first + SIDES as u32, b, a] } else { [first + SIDES as u32, a, b] });
        }
    };
    // Both ends of every piece that is left.
    for node in 0..=parts {
        let (has_above, has_below) = (node > 0 && !is_gone(node - 1), node < parts && !is_gone(node));
        if has_below && !has_above {
            lid(node, true);
        }
        if has_above && !has_below {
            lid(node, false);
        }
    }
    hold_something(&mut s);
    s
}

/// What takes each point of the straight rope to where it is. Turns no more than it has to, so that it isn't twisted.
fn strung(points: &[Vec3], step: f32) -> Vec<(Quat, Vec3)> {
    let last = points.len() - 1;
    let (mut way, mut turn) = (-Vec3::Y, Quat::IDENTITY);
    let mut out = Vec::with_capacity(points.len());
    for (i, at) in points.iter().enumerate() {
        let next = (points[(i + 1).min(last)] - points[i.saturating_sub(1)]).normalize_or(way);
        turn = (Quat::from_to(way, next) * turn).normalize();
        way = next;
        out.push((turn, *at - turn * (Vec3::Y * (i as f32 * -step))));
    }
    out
}

/// Something that is torn to its last thread would be a shape without triangles, which nobody can make.
fn hold_something(s: &mut Shape) {
    if s.triangles.is_empty() {
        s.triangles.push([0, 0, 0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a vertex goes with these bones.
    fn bent(s: &Shape, i: usize, bones: &[(Quat, Vec3)]) -> Vec3 {
        let one = |k: usize, w: f32| {
            let (turn, at) = bones[s.joints[i][k] as usize];
            (turn * s.positions[i] + at) * w
        };
        let w = s.weights[i];
        one(0, w.x) + one(1, w.y) + one(2, w.z) + one(3, w.w)
    }

    #[test]
    fn cloth_goes_where_its_points_are() {
        // A quarter turn about Y, somewhere else.
        let points: Vec<Vec3> = (0..12).map(|i| Vec3::new(5.0, 3.0 - (i / 4) as f32 * 0.5, (i % 4) as f32 * -0.5)).collect();
        let (shape, bones) = (cloth(4, 3, 0.5, &Torn::new()), draped(&points, 4, 0.5));
        shape.validate().unwrap();
        for i in 0..shape.positions.len() {
            let p = shape.positions[i];
            assert!((bent(&shape, i, &bones) - Vec3::new(5.0 + p.z, 3.0 + p.y, -p.x)).length() < 1e-4, "{i}");
        }
        let hole = cloth(4, 3, 0.5, &Torn::from([(0, 1)]));
        assert_eq!(hole.triangles.len() * 6, shape.triangles.len() * 5);
    }

    #[test]
    fn rope_goes_where_its_points_are() {
        let points: Vec<Vec3> = (0..5).map(|i| Vec3::new(i as f32 * 0.5, 2.0, 0.0)).collect();
        let (shape, bones) = (rope(4, 0.5, 0.02, &Torn::new()), strung(&points, 0.5));
        shape.validate().unwrap();
        for i in 0..shape.positions.len() {
            let p = bent(&shape, i, &bones);
            assert!((p.x + shape.positions[i].y).abs() < 1e-4 && (p.y - 2.0).abs() < 0.021, "{i}: {p:?}");
        }
        // Two ends more where it is torn, and one of four parts less.
        let torn = rope(4, 0.5, 0.02, &Torn::from([(1, 2)]));
        torn.validate().unwrap();
        let k = finer(4, 96);
        assert_eq!(torn.triangles.len(), 3 * k * SIDES * 2 + 4 * SIDES);
    }

    #[test]
    fn faces_look_outwards() {
        let shape = rope(3, 1.0, 0.1, &Torn::new());
        for t in &shape.triangles {
            let [a, b, c] = t.map(|i| shape.positions[i as usize]);
            let n = shape.normals[t[0] as usize] + shape.normals[t[1] as usize];
            assert!((b - a).cross(c - a).dot(n) > 0.0);
        }
        let shape = cloth(3, 3, 1.0, &Torn::new());
        for t in &shape.triangles {
            let [a, b, c] = t.map(|i| shape.positions[i as usize]);
            assert!((b - a).cross(c - a).dot(shape.normals[t[0] as usize]) > 0.0);
        }
    }
}

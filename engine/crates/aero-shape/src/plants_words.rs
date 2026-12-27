//! Plants from words: `plant live_oak height 11 spread 1.2 moss 0.8 seed 3`. Each number makes another one.
use crate::dsl_ext::NamedShape;
use crate::mesh::ShapeMesh;
use crate::plants::{apply_crown_normals, mesh_tangent, perp_basis, push_part, Rng};
use crate::primitives::icosphere;
use aero_math::{cos, sin, Affine, Quat, Vec2, Vec3, Vec4, PI, TAU};

/// Every kind of plant, how high it is if nobody says, and what it is.
pub const PLANTS: [(&str, f32, &str); 17] = [
    ("spruce", 18.0, "dark and pointed, its branches hang"),
    ("pine", 17.0, "bare trunk below, tufts of long needles on top"),
    ("birch", 14.0, "white and slender, its twigs hang"),
    ("live_oak", 11.0, "wide old oak with long bent limbs, moss 0.7 hangs from it"),
    ("oak", 11.0, "upright oak"),
    ("cypress", 17.0, "swamp cypress with a wide foot, knees and moss"),
    ("coconut", 9.0, "bent palm with long feathers and nuts"),
    ("cabbage", 8.0, "straight palm with a ball of fans"),
    ("palmetto", 1.6, "low bush of fans"),
    ("reeds", 1.8, "at the water"),
    ("grass", 0.7, "a tuft"),
    ("fern", 0.8, "a rosette of fern"),
    ("broad", 1.5, "elephant ears"),
    ("bush", 1.6, "round and thick"),
    ("flowers", 1.5, "a bush with flowers"),
    ("ivy", 2.5, "hangs down a wall or from above"),
    ("log", 0.45, "a dead trunk that lies there, height is how thick"),
];

/// What the words after the kind say.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Wish {
    pub height: f32,
    pub spread: f32,
    pub lean: f32,
    pub moss: Option<f32>,
    pub seed: u32,
}

/// Wood and the pictures of leaves of one plant.
pub(crate) struct Growing {
    pub wood: ShapeMesh,
    pub leaves: ShapeMesh,
    pub under: ShapeMesh,
    pub moss: ShapeMesh,
    pub rng: Rng,
}

/// Metres that a picture of bark covers.
pub(crate) const BARK: f32 = 0.85;

/// A round limb through these points, each with its thickness, closed at the end. `waves` bulges it out like roots do.
pub(crate) fn limb(mesh: &mut ShapeMesh, points: &[(Vec3, f32)], sides: usize, waves: &dyn Fn(usize, f32) -> f32) {
    let first = mesh.positions.len() as u32;
    let (mut u, mut v) = perp_basis((points[1].0 - points[0].0).normalize_or(Vec3::Y));
    // Whole pictures around it, about one for each metre.
    let around = (points[0].1 * TAU / BARK).round().max(1.0);
    let mut along = 0.0;
    for (k, &(at, radius)) in points.iter().enumerate() {
        let before = points[k.saturating_sub(1)].0;
        let after = points[(k + 1).min(points.len() - 1)].0;
        let way = (after - before).normalize_or(Vec3::Y);
        // The frame goes along without turning around the limb.
        u = (u - way * u.dot(way)).normalize_or(Vec3::X);
        v = way.cross(u).normalize_or(Vec3::Z);
        along += (at - before).length();
        for i in 0..=sides {
            let a = i as f32 / sides as f32 * TAU;
            let out = u * cos(a) + v * sin(a);
            mesh.positions.push(at + out * (radius * waves(k, a)));
            mesh.normals.push(out);
            mesh.tangents.push(mesh_tangent(v * cos(a) - u * sin(a)));
            mesh.uvs.push(Vec2::new(i as f32 / sides as f32 * around, along / BARK));
        }
    }
    let ring = sides as u32 + 1;
    for k in 0..points.len() as u32 - 1 {
        for i in 0..sides as u32 {
            let a = first + k * ring + i;
            mesh.indices.extend_from_slice(&[a, a + 1, a + ring, a + 1, a + ring + 1, a + ring]);
        }
    }
    let (end, radius) = points[points.len() - 1];
    if radius > 0.02 {
        let last = first + (points.len() as u32 - 1) * ring;
        let middle = mesh.positions.len() as u32;
        mesh.positions.push(end);
        mesh.normals.push(u.cross(v).normalize_or(Vec3::Y));
        mesh.tangents.push(Vec4::new(1.0, 0.0, 0.0, 1.0));
        mesh.uvs.push(Vec2::new(0.5, 0.5));
        (0..sides as u32).for_each(|i| mesh.indices.extend_from_slice(&[last + i, last + i + 1, middle]));
    }
}

pub(crate) fn round(_: usize, _: f32) -> f32 {
    1.0
}

/// A strip with a picture on it that follows `line`, seen from both sides. `across` says how wide it is and where to at each
/// point, `u` which part of the picture it shows, from its lower edge to its upper one.
pub(crate) fn strip(mesh: &mut ShapeMesh, line: &[Vec3], across: &dyn Fn(usize) -> Vec3, u: [f32; 2]) {
    let first = mesh.positions.len() as u32;
    let count = line.len();
    for (k, at) in line.iter().enumerate() {
        let side = across(k);
        let way = line[(k + 1).min(count - 1)] - line[k.saturating_sub(1)];
        let normal = side.cross(way).normalize_or(Vec3::Y);
        let v = 1.0 - (k as f32 / (count - 1) as f32).clamp(0.012, 0.988);
        for (s, u) in [(-0.5, u[0]), (0.5, u[1])] {
            mesh.positions.push(*at + side * s);
            mesh.normals.push(normal);
            mesh.tangents.push(mesh_tangent(side.normalize_or(Vec3::X)));
            mesh.uvs.push(Vec2::new(u.clamp(0.012, 0.988), v));
        }
    }
    for k in 0..count as u32 - 1 {
        let a = first + k * 2;
        let quad = [a, a + 1, a + 2, a + 1, a + 3, a + 2];
        mesh.indices.extend_from_slice(&quad);
        mesh.indices.extend(quad.chunks(3).flat_map(|t| [t[0], t[2], t[1]]));
    }
}

/// A sheet of leaves that bends down a little towards its tip.
pub(crate) fn spray(mesh: &mut ShapeMesh, from: Vec3, way: Vec3, wide: f32, long: f32, droop: f32, rng: &mut Rng) {
    let way = way.normalize_or(Vec3::Y);
    let roll = Vec3::new(rng.range(-0.5, 0.5), 1.0, rng.range(-0.5, 0.5));
    let side = way.cross(roll).normalize_or(Vec3::X) * wide;
    let line = [0.0f32, 0.55, 1.0].map(|t| from + way * (long * t) - Vec3::Y * (droop * long * t * t));
    strip(mesh, &line, &|_| side, [0.0, 1.0]);
}

impl Growing {
    pub fn new(seed: u32, salt: u32) -> Growing {
        let empty = ShapeMesh::new;
        Growing { wood: empty(), leaves: empty(), under: empty(), moss: empty(), rng: Rng(seed.wrapping_mul(0x9E37_79B9) ^ salt) }
    }

    /// A bunch of leaves around the end of a twig.
    pub fn bunch(&mut self, at: Vec3, way: Vec3, size: f32, count: usize) {
        let start = self.rng.range(0.0, TAU);
        for i in 0..count {
            let yaw = start + i as f32 / count as f32 * TAU + self.rng.range(-0.3, 0.3);
            let rise = self.rng.range(-0.25, 0.75);
            let out = Vec3::new(cos(yaw), rise, sin(yaw)) + way * 0.55;
            let (wide, long) = (size * self.rng.range(0.95, 1.3), size * self.rng.range(1.0, 1.35));
            // The lower ones are in the shade of the others.
            let to = if rise < 0.05 { &mut self.under } else { &mut self.leaves };
            spray(to, at - out.normalize_or(Vec3::Y) * (size * 0.18), out, wide, long, 0.16, &mut self.rng);
        }
    }

    /// A curtain of moss under a limb: two strips that cross each other.
    fn curtain(&mut self, at: Vec3, long: f32, wide: f32) {
        let yaw = self.rng.range(0.0, PI);
        let column = (self.rng.unit() * 4.0).floor().min(3.0) * 0.25;
        let bend = Vec3::new(self.rng.range(-0.08, 0.08), 0.0, self.rng.range(-0.08, 0.08)) * long;
        let line = [0.0f32, 0.3, 0.65, 1.0].map(|t| at - Vec3::Y * (long * t) + bend * (t * t));
        for turn in [0.0, 1.45] {
            let side = Vec3::new(cos(yaw + turn), 0.0, sin(yaw + turn)) * wide;
            strip(&mut self.moss, &line, &|_| side, [column + 0.006, column + 0.244]);
        }
    }

    /// Moss along a limb, `much` from 0 to 1, more of it where the limb is level.
    fn hang(&mut self, points: &[(Vec3, f32)], much: f32, longest: f32) {
        for pair in points.windows(2) {
            let [(a, ra), (b, _)] = [pair[0], pair[1]];
            let long = (b - a).length();
            let level = 1.0 - ((b.y - a.y) / long.max(1e-3)).abs() * 0.7;
            let count = long * 1.9 * much * level;
            let count = count.floor() as usize + usize::from(self.rng.unit() < count.fract());
            for _ in 0..count {
                let at = a.lerp(b, self.rng.unit()) - Vec3::Y * (ra * 0.5);
                let size = self.rng.unit();
                self.curtain(at, longest * (0.30 + 0.70 * size * size), 0.42 + 0.40 * size);
            }
        }
    }

    /// A limb that goes `way`, wanders, and is drawn to `aim` (upwards or not) on its way.
    pub fn wander(&mut self, from: Vec3, way: Vec3, long: f32, thick: f32, steps: usize, wild: f32, aim: Vec3) -> Vec<(Vec3, f32)> {
        let mut out = vec![(from, thick)];
        let (mut at, mut way) = (from, way.normalize_or(Vec3::Y));
        for k in 1..=steps {
            let t = k as f32 / steps as f32;
            let off = Vec3::new(self.rng.range(-1.0, 1.0), self.rng.range(-0.8, 0.8), self.rng.range(-1.0, 1.0)) * wild;
            way = (way + off + aim * (0.6 / steps as f32)).normalize_or(Vec3::Y);
            at += way * (long / steps as f32);
            out.push((at, thick * (1.0 - 0.82 * t)));
        }
        out
    }

    pub fn done(mut self, center: Vec3, bark: &str, leaves: &str, tints: [&str; 2]) -> NamedShape {
        apply_crown_normals(&mut self.leaves, center, 0.35);
        apply_crown_normals(&mut self.under, center, 0.20);
        apply_crown_normals(&mut self.moss, center, 0.10);
        let mut out = NamedShape::default();
        push_part(&mut out, &self.wood, "wood", bark);
        push_part(&mut out, &self.under, "leaves_under", &format!("{} leaves={leaves}", tints[0]));
        push_part(&mut out, &self.leaves, "leaves", &format!("{} leaves={leaves}", tints[1]));
        push_part(&mut out, &self.moss, "moss", "leaves=moss sway 1.6 waxy 0.75");
        crate::plants_shade::shade(&mut out, 0.5);
        out
    }
}

fn live_oak(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0x1EAF_0A41);
    let (h, reach) = (w.height, w.height * 0.88 * w.spread);
    let thick = 0.052 * h;
    let fork = h * g.rng.range(0.15, 0.20);
    let lean = Vec3::new(g.rng.range(-0.1, 0.1) + w.lean, 1.0, g.rng.range(-0.1, 0.1)).normalize_or(Vec3::Y);
    let roots: Vec<f32> = (0..6).map(|_| g.rng.range(0.0, TAU)).collect();
    let trunk: Vec<(Vec3, f32)> = (0..=7)
        .map(|k| {
            let t = k as f32 / 7.0;
            (lean * (fork * 1.12 * t - 0.25), thick * (1.0 + 0.75 * (1.0 - t) * (1.0 - t) * (1.0 - t)))
        })
        .collect();
    limb(&mut g.wood, &trunk, 18, &|k, a| {
        let low = (1.0 - k as f32 / 5.0).max(0.0);
        1.0 + roots.iter().map(|r| 0.42 * low * low * (cos(a - r).max(0.0)).powi(10)).sum::<f32>() + 0.05 * sin(a * 3.0 + k as f32)
    });
    let top = trunk[7].0;
    let limbs = 10;
    let start = g.rng.range(0.0, TAU);
    let much = w.moss.unwrap_or(0.7);
    for n in 0..limbs {
        let yaw = start + n as f32 / limbs as f32 * TAU + g.rng.range(-0.28, 0.28);
        let out = Vec3::new(cos(yaw), 0.0, sin(yaw));
        // Two go up, the others far out.
        let is_high = n % 3 == 1;
        let (rise, long) = if is_high { (g.rng.range(1.1, 1.6), reach * 0.82) } else { (g.rng.range(0.32, 0.62), reach * g.rng.range(0.92, 1.12)) };
        let from = top - lean * (fork * g.rng.range(0.02, 0.22));
        let aim = if is_high { Vec3::Y * 0.2 + out * 0.4 } else { out * 0.5 - Vec3::Y * 0.12 };
        let strong = thick * g.rng.range(0.44, 0.58);
        let main = g.wander(from - out * (thick * 0.3), out + Vec3::Y * rise, long, strong, 12, 0.17, aim);
        limb(&mut g.wood, &main, 10, &|k, a| 1.0 + 0.07 * sin(a * 2.0 + k as f32 * 1.7));
        g.hang(&main[2..], much * 1.3, h * 0.26);
        for k in 3..=12 {
            let (at, r) = main[k];
            let way = (main[k].0 - main[k - 1].0).normalize_or(out);
            let sides = if k == 12 { 1 } else { 1 + usize::from(k % 3 == 0) };
            for s in 0..sides {
                let side = way.cross(Vec3::Y).normalize_or(Vec3::X) * if (k + s) % 2 == 0 { 1.0 } else { -1.0 };
                let dir = if k == 12 { way } else { way * 0.55 + side * g.rng.range(0.6, 1.0) + Vec3::Y * g.rng.range(0.25, 1.0) };
                let long = h * g.rng.range(0.15, 0.25) * (1.15 - 0.03 * k as f32);
                let sub = g.wander(at, dir, long, (r * 0.62).clamp(0.035, 0.12), 5, 0.22, Vec3::Y * 0.35);
                limb(&mut g.wood, &sub, 6, &round);
                g.hang(&sub[1..], much * 1.3, h * 0.19);
                // Light has to find its way through between them.
                for (j, &(p, _)) in sub.iter().enumerate().skip(3) {
                    let away = Vec3::new(g.rng.range(-1.0, 1.0), g.rng.range(0.1, 0.9), g.rng.range(-1.0, 1.0));
                    let tip = if j == 5 { p } else { p + away * (0.055 * h) };
                    if j < 5 {
                        limb(&mut g.wood, &[(p, 0.022), (tip, 0.010)], 4, &round);
                    }
                    g.bunch(tip, away * 0.4 + Vec3::Y * 0.2, h * 0.086, if j == 4 { 4 } else { 6 });
                }
            }
        }
    }
    g.done(top + Vec3::Y * (h * 0.16), "look=oak_bark/seed=4/fits", "live_oak", ["#93a886", "#f2f7d8"])
}

fn oak(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0x0AC0_77E1);
    let h = w.height;
    let lean = Vec3::new(g.rng.range(-0.05, 0.05) + w.lean, 1.0, g.rng.range(-0.05, 0.05));
    let trunk = g.wander(-Vec3::Y * 0.3, lean, h * 0.78, h * 0.034, 10, 0.05, Vec3::Y * 0.4);
    limb(&mut g.wood, &trunk, 14, &|k, a| 1.0 + if k < 2 { 0.28 + 0.12 * sin(a * 5.0) } else { 0.04 * sin(a * 3.0 + k as f32) });
    for k in 3..=10 {
        for n in 0..4 {
            let yaw = k as f32 * 2.4 + n as f32 * TAU / 4.0 + g.rng.range(-0.4, 0.4);
            let out = Vec3::new(cos(yaw), 0.0, sin(yaw));
            let t = (k - 3) as f32 / 7.0;
            let long = h * 0.36 * w.spread * (1.0 - 0.55 * t) * g.rng.range(0.8, 1.1);
            let main = g.wander(trunk[k].0, out + Vec3::Y * (0.35 + 0.9 * t), long, trunk[k].1 * 0.42, 6, 0.16, Vec3::Y * 0.3);
            limb(&mut g.wood, &main, 6, &round);
            g.hang(&main[2..], w.moss.unwrap_or(0.0), h * 0.13);
            for &(p, _) in &main[2..] {
                let away = Vec3::new(g.rng.range(-1.0, 1.0), g.rng.range(0.0, 0.8), g.rng.range(-1.0, 1.0));
                limb(&mut g.wood, &[(p, 0.024), (p + away * (0.07 * h), 0.010)], 4, &round);
                g.bunch(p + away * (0.07 * h), away * 0.5, h * 0.098, 6);
            }
        }
    }
    g.done(Vec3::Y * (h * 0.52), "look=oak_bark/seed=9/fits", "oak", ["#8ea57e", "#eef4d2"])
}

fn cypress(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0xC1B2_3355);
    let h = w.height;
    let thick = h * 0.024;
    let lean = Vec3::new(g.rng.range(-0.03, 0.03) + w.lean, 1.0, g.rng.range(-0.03, 0.03)).normalize_or(Vec3::Y);
    let bend = Vec3::new(g.rng.range(-0.02, 0.02), 0.0, g.rng.range(-0.02, 0.02)) * h;
    let trunk: Vec<(Vec3, f32)> = (0..=14)
        .map(|k| {
            // Close together at the wide foot.
            let t = aero_math::powf(k as f32 / 14.0, 1.7);
            let foot = aero_math::exp(-t * h / 1.1) * 2.3;
            (lean * (h * 0.97 * t - 0.4) + bend * sin(t * PI), thick * (1.0 - 0.80 * t + foot))
        })
        .collect();
    let turn = g.rng.range(0.0, TAU);
    limb(&mut g.wood, &trunk, 24, &|k, a| {
        let low = (1.0 - k as f32 / 8.0).max(0.0);
        1.0 + 0.24 * low * sin(a * 7.0 + turn) * (0.8 + 0.2 * sin(a * 3.0))
    });
    for _ in 0..7 {
        let (yaw, far) = (g.rng.range(0.0, TAU), thick * g.rng.range(4.5, 9.0));
        let high = g.rng.range(0.25, 0.8);
        let at = Vec3::new(cos(yaw) * far, -0.3, sin(yaw) * far);
        let r = g.rng.range(0.08, 0.15);
        limb(&mut g.wood, &[(at, r * 1.7), (at + Vec3::Y * (0.3 + high * 0.4), r), (at + Vec3::Y * (0.3 + high), r * 0.55)], 7, &round);
    }
    let much = w.moss.unwrap_or(0.45);
    let point = |t: f32| lean * (h * 0.97 * t - 0.4) + bend * sin(t * PI);
    let count = 40;
    for n in 0..count {
        let t = 0.36 + 0.62 * (n as f32 / (count - 1) as f32);
        let yaw = n as f32 * 2.4 + g.rng.range(-0.3, 0.3);
        let out = Vec3::new(cos(yaw), 0.0, sin(yaw));
        let long = h * 0.21 * w.spread * (1.0 - 0.62 * ((t - 0.45).max(0.0) / 0.55)) * g.rng.range(0.65, 1.1);
        let main = g.wander(point(t), out + Vec3::Y * 0.22, long, thick * 0.26 * (1.25 - t), 4, 0.12, out * 0.5);
        limb(&mut g.wood, &main, 5, &round);
        g.hang(&main[1..], much, h * 0.10);
        for (k, &(p, _)) in main.iter().enumerate().skip(1) {
            g.bunch(p + Vec3::Y * 0.05, out * 0.6, h * 0.058, if k == 4 { 6 } else { 4 });
        }
    }
    g.bunch(point(1.0), Vec3::Y, h * 0.05, 6);
    g.done(Vec3::Y * (h * 0.6), "#e8ddd0 look=bark/seed=7/tint=2.2,1.9,1.7/fits", "cypress", ["#9db38c", "#f0f6d6"])
}

/// A feather of a palm: it goes up, and its own weight bends it down. Both halves hang from the rib like a roof.
fn feather(mesh: &mut ShapeMesh, from: Vec3, way: Vec3, long: f32, wide: f32, droop: f32, roof: f32) {
    let way = way.normalize_or(Vec3::Y);
    let flat = Vec3::new(way.x, 0.0, way.z).normalize_or(Vec3::X);
    let side = flat.cross(Vec3::Y).normalize_or(Vec3::X);
    let mut line = [Vec3::ZERO; 8];
    let (mut at, mut dir) = (from, way);
    for (k, p) in line.iter_mut().enumerate() {
        *p = at;
        dir = (dir - Vec3::Y * (droop * (0.12 + 0.05 * k as f32))).normalize_or(-Vec3::Y);
        at += dir * (long / 7.0);
    }
    for half in [-1.0f32, 1.0] {
        let first = mesh.positions.len() as u32;
        for (k, p) in line.iter().enumerate() {
            let along = (line[(k + 1).min(7)] - line[k.saturating_sub(1)]).normalize_or(flat);
            let up = side.cross(along).normalize_or(Vec3::Y);
            let up = if up.y < 0.0 { -up } else { up };
            let out = side * (half * cos(roof)) - up * sin(roof);
            let normal = (up * cos(roof) + side * (half * sin(roof))).normalize_or(Vec3::Y);
            let v = 1.0 - (k as f32 / 7.0).clamp(0.012, 0.988);
            for (far, u) in [(0.0, 0.5), (0.5, 0.5 + half * 0.488)] {
                mesh.positions.push(*p + out * (wide * far));
                mesh.normals.push(normal);
                mesh.tangents.push(mesh_tangent(side));
                mesh.uvs.push(Vec2::new(u, v));
            }
        }
        for k in 0..7 {
            let a = first + k * 2;
            let quad = [a, a + 1, a + 2, a + 1, a + 3, a + 2];
            mesh.indices.extend_from_slice(&quad);
            mesh.indices.extend(quad.chunks(3).flat_map(|t| [t[0], t[2], t[1]]));
        }
    }
}

fn palm_trunk(g: &mut Growing, h: f32, thick: f32, lean: f32, foot: f32) -> Vec3 {
    let yaw = g.rng.range(0.0, TAU);
    let to = Vec3::new(cos(yaw), 0.0, sin(yaw)) * (lean * h);
    let trunk: Vec<(Vec3, f32)> = (0..=16)
        .map(|k| {
            let t = k as f32 / 16.0;
            // It starts out to the side, then grows straight up.
            let out = 1.0 - (1.0 - t) * (1.0 - t);
            (Vec3::Y * (h * t - 0.25) + to * (0.35 * t + 0.65 * out), thick * (1.0 - 0.32 * t + foot * aero_math::exp(-t * h * 1.6)))
        })
        .collect();
    limb(&mut g.wood, &trunk, 14, &round);
    trunk[16].0
}

fn coconut(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0xC0C0_0123);
    let h = w.height;
    let lean = g.rng.range(0.10, 0.24) + w.lean;
    let top = palm_trunk(&mut g, h, 0.155 + 0.004 * h, lean, 0.9);
    let count = 22;
    let long = (2.6 + 0.16 * h).min(4.6) * w.spread;
    for n in 0..count {
        // From those that stand up in the middle to old ones that hang.
        let t = n as f32 / (count - 1) as f32;
        let yaw = n as f32 * 2.399_96 + g.rng.range(-0.15, 0.15);
        let rise = 1.55 - 2.05 * t + g.rng.range(-0.12, 0.12);
        let way = Vec3::new(cos(yaw), rise, sin(yaw));
        let size = long * g.rng.range(0.88, 1.08) * (0.80 + 0.20 * sin(t * PI));
        let to = if t > 0.82 { &mut g.under } else { &mut g.leaves };
        feather(to, top, way, size, size * 0.40, 1.0 + 0.4 * t, 0.42 + 0.25 * t);
    }
    let mut nuts = ShapeMesh::new();
    for n in 0..7 {
        let yaw = n as f32 * 0.9 + g.rng.range(0.0, 0.5);
        let mut nut = icosphere(0.125, 2);
        let stretch = Affine { position: top + Vec3::new(cos(yaw) * 0.23, -0.20 - 0.07 * (n % 3) as f32, sin(yaw) * 0.23), rotation: Quat::IDENTITY, scale: Vec3::new(1.0, 1.25, 1.0) };
        nut.transform(&stretch);
        nuts.merge(&nut);
    }
    let mut out = g.done(top - Vec3::Y * 1.2, "look=palm_bark/seed=3/fits", "coconut", ["#d8c08a", "#ffffff"]);
    push_part(&mut out, &nuts, "nuts", "#6d7a30 rough 0.5");
    out
}

fn fan_leaf(g: &mut Growing, from: Vec3, way: Vec3, size: f32, stalk: f32, is_old: bool) {
    let way = way.normalize_or(Vec3::Y);
    let side = way.cross(Vec3::Y).normalize_or(Vec3::X);
    let up = side.cross(way);
    let line: Vec<Vec3> = [0.0f32, 0.40, 0.70, 1.0]
        .iter()
        .map(|t| {
            // The stalk is as long as asked for, the fan bends down behind it.
            let far = if *t <= 0.4 { stalk * t / 0.4 } else { stalk + size * (t - 0.4) / 0.6 };
            let past = ((t - 0.4) / 0.6).max(0.0);
            from + way * far + up * (0.10 * size * sin(past * PI)) - Vec3::Y * (0.45 * size * past * past)
        })
        .collect();
    let to = if is_old { &mut g.under } else { &mut g.leaves };
    strip(to, &line, &|_| side * (size * 1.65), [0.0, 1.0]);
}

fn cabbage(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0x5AB4_1111);
    let h = w.height;
    let lean = g.rng.range(0.0, 0.05) + w.lean;
    let top = palm_trunk(&mut g, h, 0.20 + 0.004 * h, lean, 0.35);
    let count = 50;
    for n in 0..count {
        let t = n as f32 / (count - 1) as f32;
        let yaw = n as f32 * 2.399_96 + g.rng.range(-0.2, 0.2);
        let rise = if t < 0.4 { 2.6 - 4.6 * t } else { 0.76 - 1.9 * (t - 0.4) } + g.rng.range(-0.15, 0.15);
        let size = g.rng.range(0.85, 1.1) * w.spread;
        let stalk = g.rng.range(0.95, 1.35) * w.spread;
        fan_leaf(&mut g, top - Vec3::Y * (0.5 * t), Vec3::new(cos(yaw), rise, sin(yaw)), size, stalk, t > 0.84);
    }
    g.done(top - Vec3::Y * 0.3, "look=palm_bark/seed=8/rows=12/fits", "fan", ["#cbb07c", "#ffffff"])
}

/// Leaves that all come out of the ground in the same place.
fn rosette(w: &Wish, salt: u32, leaves: &str, count: usize, wide: f32, rise: [f32; 2], droop: f32, crossed: bool) -> NamedShape {
    let mut g = Growing::new(w.seed, salt);
    for n in 0..count {
        let yaw = n as f32 * 2.399_96 + g.rng.range(-0.25, 0.25);
        let t = (n as f32 + 0.5) / count as f32;
        let steep = rise[1] + (rise[0] - rise[1]) * t + g.rng.range(-0.1, 0.1);
        let way = Vec3::new(cos(yaw), steep, sin(yaw)).normalize_or(Vec3::Y);
        let long = w.height * g.rng.range(0.80, 1.12) * (1.0 + 0.25 * t);
        let foot = Vec3::new(cos(yaw), 0.0, sin(yaw)) * (0.10 * w.height * t * w.spread) - Vec3::Y * 0.04;
        let side = if crossed {
            let a = g.rng.range(0.0, TAU);
            Vec3::new(cos(a), 0.0, sin(a))
        } else {
            way.cross(Vec3::Y).normalize_or(Vec3::X)
        } * (w.height * wide * w.spread);
        let line = [0.0f32, 0.25, 0.5, 0.75, 1.0].map(|t| foot + way * (long * t) - Vec3::Y * (droop * long * t * t * t));
        strip(&mut g.leaves, &line, &|_| side, [0.0, 1.0]);
    }
    g.done(-Vec3::Y * (w.height * 0.4), "bark", leaves, ["#ffffff", "#ffffff"])
}

fn palmetto(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0xFA17_0099);
    let count = 24;
    for n in 0..count {
        let t = n as f32 / count as f32;
        let yaw = n as f32 * 2.399_96 + g.rng.range(-0.3, 0.3);
        let foot = Vec3::new(g.rng.range(-0.3, 0.3), -0.05, g.rng.range(-0.3, 0.3)) * w.spread;
        let size = w.height * g.rng.range(0.34, 0.46);
        let stalk = w.height * g.rng.range(0.55, 0.75);
        fan_leaf(&mut g, foot, Vec3::new(cos(yaw), 2.2 - 1.9 * t, sin(yaw)), size, stalk, false);
    }
    g.done(-Vec3::Y * 0.3, "bark", "fan", ["#cbb07c", "#e4f2c4"])
}

fn bush(w: &Wish, leaves: &str) -> NamedShape {
    let mut g = Growing::new(w.seed, 0xB054_2222);
    let h = w.height;
    for n in 0..13 {
        let yaw = n as f32 * 2.399_96;
        let t = (n as f32 + 0.5) / 13.0;
        let out = Vec3::new(cos(yaw) * t * w.spread, 1.25 - 0.85 * t, sin(yaw) * t * w.spread);
        let stem = g.wander(-Vec3::Y * 0.05, out, h * 0.66, 0.018 * h, 4, 0.14, Vec3::Y * 0.2);
        limb(&mut g.wood, &stem, 5, &round);
        for &(p, _) in &stem[1..] {
            g.bunch(p, out * 0.7, h * 0.27, 5);
        }
    }
    g.done(Vec3::Y * (h * 0.2), "bark look=bark/fits", leaves, ["#a9bc98", "#ffffff"])
}

fn ivy(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0x11F1_0007);
    let wide = 0.9 * w.spread;
    for layer in 0..3 {
        let off = Vec3::new(g.rng.range(-0.1, 0.1), 0.0, 0.03 + 0.05 * layer as f32);
        let long = w.height * g.rng.range(0.75, 1.0);
        let line = [0.0f32, 0.33, 0.66, 1.0].map(|t| off + Vec3::new(0.0, w.height - long * t, 0.04 * sin(t * 5.0 + layer as f32)));
        strip(&mut g.leaves, &line, &|_| Vec3::X * wide, [0.0, 1.0]);
    }
    g.done(Vec3::new(0.0, w.height * 0.5, -2.0), "bark", "ivy", ["#ffffff", "#ffffff"])
}

fn log(w: &Wish) -> NamedShape {
    let mut g = Growing::new(w.seed, 0x7061_0010);
    let r = w.height * 0.5;
    let long = 3.4 * w.spread;
    let line: Vec<(Vec3, f32)> = (0..=8)
        .map(|k| {
            let t = k as f32 / 8.0;
            (Vec3::new((t - 0.5) * long, r * 0.92, 0.08 * sin(t * 4.0)), r * (1.0 - 0.22 * t))
        })
        .collect();
    let turn = g.rng.range(0.0, TAU);
    limb(&mut g.wood, &line, 14, &|k, a| 1.0 + 0.06 * sin(a * 3.0 + turn + k as f32 * 0.8));
    let stub = g.rng.range(-0.8, 0.8);
    limb(&mut g.wood, &[(Vec3::new(stub, r, 0.0), r * 0.4), (Vec3::new(stub + 0.25, r * 2.5, 0.15), r * 0.2)], 7, &round);
    g.done(Vec3::ZERO, "look=oak_bark/seed=2/moss=0.4/fits", "ivy", ["#ffffff", "#ffffff"])
}

pub(crate) fn plant(kind: &str, w: &Wish) -> Option<NamedShape> {
    Some(match kind {
        "spruce" | "pine" | "birch" => crate::plants_north::tree(kind, w)?.in_words(),
        "live_oak" => live_oak(w),
        "oak" => oak(w),
        "cypress" => cypress(w),
        "coconut" => coconut(w),
        "cabbage" => cabbage(w),
        "palmetto" => palmetto(w),
        "reeds" => rosette(w, 0x4EED_0001, "reed", 9, 0.62, [2.2, 6.0], 0.10, true),
        "grass" => rosette(w, 0x64A5_0002, "grass", 7, 0.95, [1.8, 5.0], 0.16, true),
        "fern" => rosette(w, 0xFE4E_0003, "fern", 15, 0.42, [0.45, 1.9], 0.55, false),
        "broad" => rosette(w, 0xB40A_0004, "broad", 12, 0.46, [0.75, 2.6], 0.42, false),
        "bush" => bush(w, "hazel"),
        "flowers" => bush(w, "flowers"),
        "ivy" => ivy(w),
        "log" => log(w),
        _ => return None,
    })
}

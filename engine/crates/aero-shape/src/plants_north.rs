//! Trees of northern forests. `terrain` puts thousands of them up, with the picture that all forests share, and
//! `plant spruce height 18` makes a single one with its own.
use crate::dsl_ext::NamedShape;
use crate::plants::{push_part, slot_uv, Rng, SLOT_BIRCH, SLOT_HAZEL, SLOT_OAK, SLOT_PINE, SLOT_SPRUCE};
use crate::plants_words::{limb, round, spray, strip, Growing, Wish};
use aero_math::{cos, powf, sin, Vec3, TAU};

/// A tree before it is known which pictures it gets.
pub(crate) struct Tree {
    grown: Growing,
    bark: [&'static str; 2],
    leaves: &'static str,
    slot: usize,
    /// Of the leaves in the shade and of the others.
    tints: [&'static str; 2],
}

impl Tree {
    /// With its own pictures.
    pub fn in_words(self) -> NamedShape {
        let g = &self.grown;
        let mut out = NamedShape::default();
        push_part(&mut out, &g.wood, "wood", self.bark[0]);
        push_part(&mut out, &g.under, "leaves_under", &format!("{} leaves={}", self.tints[0], self.leaves));
        push_part(&mut out, &g.leaves, "leaves", &format!("{} leaves={}", self.tints[1], self.leaves));
        crate::plants_shade::shade(&mut out, 0.5);
        out
    }

    /// With those of the forest.
    pub fn in_forest(mut self) -> NamedShape {
        for mesh in [&mut self.grown.under, &mut self.grown.leaves] {
            mesh.uvs.iter_mut().for_each(|uv| *uv = slot_uv(self.slot, uv.x, 1.0 - uv.y));
        }
        let g = &self.grown;
        let mut out = NamedShape::default();
        push_part(&mut out, &g.wood, "trunk", self.bark[1]);
        push_part(&mut out, &g.under, "leaf_under", &format!("{} rough 0.85 waxy 0.55", self.tints[0]));
        push_part(&mut out, &g.leaves, "leaf_outer", &format!("{} rough 0.80 waxy 0.60", self.tints[1]));
        crate::plants_shade::shade(&mut out, 1.0);
        out
    }

    /// Light falls on it as on a round crown, on a branch as on a branch: some of both.
    fn lit_from(mut self, middle: Vec3, flat: f32) -> Tree {
        for (mesh, up) in [(&mut self.grown.leaves, 0.35), (&mut self.grown.under, 0.05)] {
            for (n, p) in mesh.normals.iter_mut().zip(&mesh.positions) {
                let away = Vec3::new(p.x, (p.y - middle.y) * 0.5, p.z).normalize_or(Vec3::Y);
                let own = if n.y < 0.0 { -*n } else { *n };
                *n = (away * (1.0 - flat) + own * flat + Vec3::Y * up).normalize_or(Vec3::Y);
            }
        }
        self
    }
}

fn around(rng: &mut Rng, yaw: f32) -> (Vec3, Vec3) {
    let yaw = yaw + rng.range(-0.25, 0.25);
    (Vec3::new(cos(yaw), 0.0, sin(yaw)), Vec3::new(-sin(yaw), 0.0, cos(yaw)))
}

fn at_height(trunk: &[(Vec3, f32)], y: f32) -> (Vec3, f32) {
    let k = trunk.windows(2).position(|p| p[1].0.y >= y).unwrap_or(trunk.len() - 2);
    let [(a, ra), (b, rb)] = [trunk[k], trunk[k + 1]];
    let t = ((y - a.y) / (b.y - a.y).max(1e-3)).clamp(0.0, 1.0);
    (a.lerp(b, t), ra + (rb - ra) * t)
}

/// Straight up, wide at its foot. `thick` is its radius for its height.
fn trunk(g: &mut Growing, w: &Wish, thick: f32, wild: f32, sides: usize) -> Vec<(Vec3, f32)> {
    let (h, r) = (w.height, w.height * thick);
    let bend = Vec3::new(g.rng.range(-1.0, 1.0), 0.0, g.rng.range(-1.0, 1.0)) * (wild * h);
    let steps = 9;
    let line: Vec<(Vec3, f32)> = (0..=steps)
        .map(|k| {
            let t = powf(k as f32 / steps as f32, 1.4);
            let y = -0.35 + (h + 0.35) * t;
            let foot = 0.75 * powf((1.0 - y.max(0.0) / (r * 6.0)).max(0.0), 2.0);
            let off = bend * sin(t * 4.2) + Vec3::X * (w.lean * h * t);
            (off + Vec3::Y * y, r * (1.0 - 0.95 * t + foot))
        })
        .collect();
    let turn = g.rng.range(0.0, TAU);
    limb(&mut g.wood, &line, sides, &|k, a| 1.0 + if k < 3 { 0.10 * sin(a * 5.0 + turn) } else { 0.0 });
    line
}

/// One branch of a spruce: it hangs, its end looks up again. Twigs lie to both sides like a roof and hang below it.
fn frond(g: &mut Growing, from: Vec3, thick: f32, out: Vec3, side: Vec3, long: f32, rise: f32, is_rich: bool) {
    let sag = 0.16 * long;
    let line = [0.0f32, 0.3, 0.62, 1.0].map(|t| from + out * (long * t) + Vec3::Y * (rise * long * t - sag * sin(t * 2.6) * t.min(0.7) * 1.4));
    if long > 0.9 {
        limb(&mut g.wood, &[(line[0], thick), (line[1], thick * 0.7), (line[2], thick * 0.35)], 4, &round);
    }
    let wide = long * g.rng.range(0.42, 0.54) + 0.16;
    let roll = g.rng.range(-0.22, 0.22);
    for s in [-1.0f32, 1.0] {
        let fall = (side * s - Vec3::Y * (0.42 + roll * s)).normalize_or(side) * wide;
        let half = line.map(|p| p + fall * 0.5);
        strip(&mut g.leaves, &half, &|_| fall * s, if s < 0.0 { [0.0, 0.5] } else { [0.5, 1.0] });
    }
    if is_rich {
        // A curtain of twigs under it.
        let fall = (Vec3::Y * -1.0 + side * g.rng.range(-0.3, 0.3)) * (wide * 0.62);
        let below = [line[0].lerp(line[1], 0.4), line[1], line[2], line[2].lerp(line[3], 0.6)].map(|p| p + fall * 0.5);
        strip(&mut g.under, &below, &|_| fall, [0.5, 1.0]);
    }
}

fn spruce(w: &Wish) -> Tree {
    let mut g = Growing::new(w.seed, 0x594C_2244);
    let h = w.height;
    let line = trunk(&mut g, w, 0.0135, 0.004, 8);
    let whorls = (12.0 + h * 0.66).round() as usize;
    let mut turn = g.rng.range(0.0, TAU);
    for n in 0..whorls {
        let t = 0.07 + 0.90 * powf(n as f32 / (whorls - 1) as f32, 0.80);
        let reach = (h * 0.195 * powf(1.0 - t, 0.72) + 0.28) * w.spread;
        let count = 5;
        turn += 2.4;
        for k in 0..count {
            let (out, side) = around(&mut g.rng, turn + k as f32 / count as f32 * TAU);
            let long = reach * g.rng.range(0.76, 1.12);
            // Old branches hang, young ones look up.
            let rise = -0.34 + 1.05 * t * t + g.rng.range(-0.08, 0.08);
            let (from, r) = at_height(&line, h * (t + g.rng.range(-0.014, 0.014)));
            frond(&mut g, from, r * 0.30, out, side, long, rise, t < 0.93);
        }
    }
    for k in 0..3 {
        let (out, side) = around(&mut g.rng, k as f32 * 2.1);
        let from = line[line.len() - 1].0 - Vec3::Y * (h * 0.045);
        frond(&mut g, from, 0.01, out * 0.25 + Vec3::Y, side, h * 0.055, 0.0, false);
    }
    let middle = Vec3::Y * (h * 0.45);
    Tree { grown: g, bark: ["look=bark/seed=3/tint=1.5,1.3,1.2/fits", "#8d7460 rough 0.95"], leaves: "spruce", slot: SLOT_SPRUCE, tints: ["#8f9c8c", "#ffffff"] }.lit_from(middle, 0.45)
}

fn pine(w: &Wish) -> Tree {
    let mut g = Growing::new(w.seed, 0x51A7_1234);
    let h = w.height;
    let line = trunk(&mut g, w, 0.0125, 0.010, 9);
    // A few dead stubs where branches were.
    for n in 0..5 {
        let (out, _) = around(&mut g.rng, n as f32 * 2.4);
        let (from, r) = at_height(&line, h * (0.22 + 0.055 * n as f32));
        let long = g.rng.range(0.4, 1.1);
        limb(&mut g.wood, &[(from, r * 0.20), (from + (out + Vec3::Y * g.rng.range(-0.3, 0.2)) * long, 0.008)], 4, &round);
    }
    let limbs = (12.0 + h * 0.85).round() as usize;
    for n in 0..limbs {
        let t = 0.46 + 0.51 * powf(n as f32 / (limbs - 1) as f32, 0.9);
        let (out, side) = around(&mut g.rng, n as f32 * 2.4);
        let crown = (t - 0.40) / 0.60;
        // Flat and wide in the middle of the crown, round at its top.
        let long = h * w.spread * (0.055 + 0.150 * sin((crown * 0.80 + 0.22).min(1.0) * 3.0)) * g.rng.range(0.7, 1.15);
        let (from, r) = at_height(&line, h * t);
        let rise = -0.05 + 0.75 * crown * crown + g.rng.range(-0.12, 0.12);
        let main = g.wander(from, out + Vec3::Y * rise, long, (r * 0.42).max(0.02), 4, 0.16, Vec3::Y * 0.35);
        limb(&mut g.wood, &main, 5, &round);
        for (k, &(p, r)) in main.iter().enumerate().skip(1) {
            let ends = if k == 4 { 1 } else { 2 };
            for e in 0..ends {
                let away = if k == 4 { out * 0.7 + Vec3::Y * 0.5 } else { side * if e == 0 { 1.0 } else { -1.0 } + out * 0.6 + Vec3::Y * g.rng.range(0.15, 0.6) };
                let tip = p + away.normalize_or(Vec3::Y) * (h * g.rng.range(0.018, 0.042));
                if k < 4 {
                    limb(&mut g.wood, &[(p, r * 0.5), (tip, 0.008)], 3, &round);
                }
                tuft(&mut g, tip, away, h * 0.058, if k == 4 { 5 } else { 3 });
            }
        }
    }
    let top = line[line.len() - 1].0;
    tuft(&mut g, top - Vec3::Y * 0.3, Vec3::Y, h * 0.062, 6);
    let middle = Vec3::Y * (h * 0.66);
    Tree { grown: g, bark: ["look=bark/seed=5/tint=2.6,1.7,1.2/fits", "#b98a68 rough 0.95"], leaves: "pine", slot: SLOT_PINE, tints: ["#8c998a", "#ffffff"] }.lit_from(middle, 0.35)
}

/// Twigs that look away from the end of a branch, mostly upwards, the lowest of them in the shade.
fn tuft(g: &mut Growing, at: Vec3, way: Vec3, size: f32, count: usize) {
    let way = way.normalize_or(Vec3::Y);
    let start = g.rng.range(0.0, TAU);
    for k in 0..count {
        let (out, _) = around(&mut g.rng, start + k as f32 / count as f32 * TAU);
        let rise = g.rng.range(0.05, 0.80);
        let to = if rise < 0.24 { &mut g.under } else { &mut g.leaves };
        let long = size * g.rng.range(1.05, 1.45);
        spray(to, at - way * (size * 0.35), out * 0.8 + Vec3::Y * rise + way * 0.65, long, long * 1.1, 0.10, &mut g.rng);
    }
}

fn birch(w: &Wish) -> Tree {
    let mut g = Growing::new(w.seed, 0xB1AC_7711);
    let h = w.height;
    let line = trunk(&mut g, w, 0.0105, 0.014, 9);
    let limbs = (15.0 + h * 0.8).round() as usize;
    for n in 0..limbs {
        let t = 0.26 + 0.70 * (n as f32 / (limbs - 1) as f32);
        let (out, side) = around(&mut g.rng, n as f32 * 2.4);
        let crown = (t - 0.22) / 0.78;
        let long = h * w.spread * (0.07 + 0.165 * sin(powf(crown, 0.75) * 2.9)) * g.rng.range(0.8, 1.15);
        let (from, r) = at_height(&line, h * t);
        // Up first, then its thin end bows down.
        let steep = g.rng.range(0.9, 1.4);
        let main = g.wander(from, out + Vec3::Y * steep, long, (r * 0.40).max(0.014), 4, 0.10, out * 0.7 - Vec3::Y * 0.9);
        limb(&mut g.wood, &main, 5, &round);
        for (k, &(p, _)) in main.iter().enumerate().skip(1) {
            for s in [-1.0f32, 1.0] {
                let away = if k == 4 { out * 0.8 + side * (s * 0.4) } else { side * s + out * 0.4 };
                let long = h * g.rng.range(0.085, 0.125);
                // They hang down from where they start.
                let dir = away + Vec3::Y * g.rng.range(-0.55, 0.25);
                let to = if k < 2 { &mut g.under } else { &mut g.leaves };
                spray(to, p, dir, long * 0.95, long, 0.45, &mut g.rng);
                if g.rng.unit() < 0.7 {
                    spray(&mut g.under, p - Vec3::Y * 0.05, dir * 0.6 - Vec3::Y * 0.7, long * 0.8, long * 1.1, 0.2, &mut g.rng);
                }
            }
        }
    }
    let top = line[line.len() - 1].0;
    for k in 0..4 {
        let (out, _) = around(&mut g.rng, k as f32 * 1.6);
        spray(&mut g.leaves, top - Vec3::Y * (h * 0.05), out * 0.5 + Vec3::Y, h * 0.07, h * 0.08, 0.2, &mut g.rng);
    }
    let middle = Vec3::Y * (h * 0.6);
    Tree { grown: g, bark: ["look=bark/seed=8/tint=6.5,6.3,5.9/fits", "#d8d2c6 rough 0.85"], leaves: "birch", slot: SLOT_BIRCH, tints: ["#a9b59a", "#ffffff"] }.lit_from(middle, 0.30)
}

fn oak(w: &Wish) -> Tree {
    let mut g = Growing::new(w.seed, 0x0AC0_4321);
    let h = w.height;
    let line = trunk(&mut g, w, 0.026, 0.010, 11);
    let limbs = 17;
    for n in 0..limbs {
        let t = 0.24 + 0.68 * (n as f32 / (limbs - 1) as f32);
        let (out, _) = around(&mut g.rng, n as f32 * 2.4);
        let crown = (t - 0.18) / 0.82;
        let long = h * w.spread * (0.11 + 0.27 * sin(powf(crown, 0.7) * 2.75)) * g.rng.range(0.85, 1.12);
        let (from, r) = at_height(&line, h * t);
        let main = g.wander(from, out + Vec3::Y * (0.30 + 0.9 * crown), long, r * 0.46, 5, 0.17, Vec3::Y * 0.25);
        limb(&mut g.wood, &main, 6, &round);
        for (k, &(p, r)) in main.iter().enumerate().skip(2) {
            let ends = if k == 5 { 1 } else { 2 };
            for _ in 0..ends {
                let away = Vec3::new(g.rng.range(-1.0, 1.0), g.rng.range(-0.1, 0.9), g.rng.range(-1.0, 1.0)) + out * 0.3;
                let tip = if k == 5 { p } else { p + away * (0.065 * h) };
                if k < 5 {
                    limb(&mut g.wood, &[(p, r * 0.5), (tip, 0.012)], 3, &round);
                }
                g.bunch(tip, away * 0.5, h * 0.088, 5);
            }
        }
    }
    g.bunch(line[line.len() - 1].0 - Vec3::Y * 0.4, Vec3::Y, h * 0.09, 6);
    let middle = Vec3::Y * (h * 0.55);
    Tree { grown: g, bark: ["look=oak_bark/seed=9/fits", "#96806a rough 0.95"], leaves: "oak", slot: SLOT_OAK, tints: ["#9aa88c", "#ffffff"] }.lit_from(middle, 0.25)
}

/// Many stems from one foot that lean out, with leaves from their middle on.
pub(crate) fn hazel(seed: u32) -> Tree {
    let mut g = Growing::new(seed, 0xB05B_9001);
    for n in 0..13 {
        let t = (n as f32 + 0.5) / 13.0;
        let (out, _) = around(&mut g.rng, n as f32 * 2.4);
        let way = out * (1.05 * t + 0.05) + Vec3::Y * (1.25 - 0.55 * t);
        let long = g.rng.range(1.15, 1.75);
        let stem = g.wander(out * 0.08 - Vec3::Y * 0.08, way, long, 0.020, 4, 0.10, Vec3::Y * 0.25);
        limb(&mut g.wood, &stem, 4, &round);
        for &(p, _) in &stem[2..] {
            g.bunch(p, out * 0.5 + Vec3::Y * 0.3, 0.36, 4);
        }
    }
    Tree { grown: g, bark: ["bark look=bark/fits", "#a08c78 rough 0.95"], leaves: "hazel", slot: SLOT_HAZEL, tints: ["#a3b094", "#ffffff"] }.lit_from(Vec3::Y * 0.7, 0.30)
}

pub(crate) fn tree(kind: &str, w: &Wish) -> Option<Tree> {
    Some(match kind {
        "spruce" => spruce(w),
        "pine" => pine(w),
        "birch" => birch(w),
        "oak" => oak(w),
        _ => return None,
    })
}

/// How high the trees of `terrain` are when they are young, grown and old.
pub(crate) fn forest_tree(kind: &str, age: u8, seed: u32) -> Option<NamedShape> {
    let heights = match kind {
        "spruce" => [12.0, 19.5, 27.0],
        "pine" => [12.5, 19.0, 24.0],
        "birch" => [9.0, 14.5, 18.5],
        "oak" => [9.5, 14.0, 18.0],
        _ => return None,
    };
    let wish = Wish { height: heights[age.min(2) as usize], spread: 1.0, lean: 0.0, moss: None, seed };
    Some(tree(kind, &wish)?.in_forest())
}

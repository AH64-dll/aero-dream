//! Coats, skirts, capes and long hair: coarse nets of knots that hang on a body, bump into its limbs, and move all
//! that is sewn to them. The fine surface follows the knots as it follows bones, so that a skirt costs a few
//! microseconds for each tick, however fine it is.
use aero_math::{Affine, Mat3, Quat, Vec3};

/// Small steps are what makes cloth calm: each does everything once. So many of them for one that is seen well.
pub const STEPS: usize = 5;
/// How many ticks new clothes hang before anybody sees them.
const SETTLES: usize = 50;
/// Knots stay so far off the skin, for the folds between them.
const MARGIN: f32 = 0.024;
const GRAVITY: f32 = 9.81;

/// How a cloth behaves.
#[derive(Clone, Copy, Debug)]
pub struct Feel {
    /// How strongly it wants its own shape: 0 is silk, 1 is a stiff coat.
    pub stiff: f32,
    /// How much the air holds it: a heavy cloth has little.
    pub air: f32,
    /// How much of the way of the body it goes along without being pulled, from 0 to 1.
    pub along: f32,
}

/// One cloth or lock of hair. Its knot in some row and column is `first + row * across + column`.
#[derive(Clone, Copy, Debug)]
pub struct Sheet {
    pub first: usize,
    pub across: usize,
    pub down: usize,
    /// The last column is beside the first.
    pub is_round: bool,
    /// So many rows from the top are sewn to the body.
    pub held: usize,
    /// So many rows of an open sheet are buttoned up.
    pub buttons: usize,
    /// A bit for each limb that it bumps into.
    pub touches: u32,
    /// Which way it is off the body, seen from the body at rest. Zero if that is another way for each knot, as around legs.
    pub faces: Vec3,
    pub feel: Feel,
}

/// Something of the body that is in the way: a line with a thickness at each end.
#[derive(Clone, Copy, Debug)]
pub struct Limb {
    pub bone: usize,
    pub ends: [Vec3; 2],
    pub thick: [f32; 2],
}

/// So many knots of a row are worked on at once.
const LANES: usize = 16;
type Lane = [f32; LANES];

/// The knots of one row, or something else that each of them has.
#[derive(Clone, Copy)]
struct Row {
    x: Lane,
    y: Lane,
    z: Lane,
}

/// How long the threads of a row are. Below zero is none.
struct Weave {
    /// To the row above, to the next column, both ways across the field above, and to the row above that.
    up: Lane,
    aside: Lane,
    slant: [Lane; 2],
    far: Lane,
}

/// All that somebody wears, as it was sewn.
#[derive(Default)]
pub struct Worn {
    pub sheets: Vec<Sheet>,
    /// Of each knot, seen from the body at rest.
    pub rest: Vec<Vec3>,
    /// Which bones it goes with, as far as it does.
    pub holds: Vec<[(u16, f32); 2]>,
    pub limbs: Vec<Limb>,
    turns: Vec<Quat>,
    /// What a knot of a skirt goes along with if the legs move: more and more the nearest of them, down to the hem.
    legs: Vec<[(u16, f32); 4]>,
    /// How far each is from what holds it.
    drop: Vec<f32>,
    /// Which way each knot is off the body, at rest.
    outward: Vec<Vec3>,
    /// Of each row of each sheet.
    weaves: Vec<Weave>,
    /// How near each knot of a row may come to each limb, and the middle between it and its neighbour, and that of the
    /// field below. By row, then by limb.
    gaps: Vec<[Lane; 3]>,
    /// Of what hangs around the legs, from its top down: how high each row is, and half as wide and deep as it is.
    bells: Vec<Vec<[f32; 3]>>,
}

/// How it hangs just now, in the world.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Hang {
    pub at: Vec<Vec3>,
    pub speed: Vec<Vec3>,
    limbs: Vec<[Vec3; 2]>,
    /// The middle of what is held.
    middle: Vec3,
}

/// What the world does to it.
#[derive(Clone, Copy, Default)]
pub struct Weather {
    pub wind: Vec3,
    /// How high the ground is, if that matters.
    pub ground: Option<f32>,
    /// A push from a blow, in m/s.
    pub jolt: Vec3,
    pub dt: f32,
    /// Fewer than `STEPS` for somebody far away.
    pub steps: usize,
    /// Nothing holds the body up: what is around its legs stays there, however it falls.
    pub is_limp: bool,
}

/// The nearest point of a line and how far along it is.
fn nearest(p: Vec3, a: Vec3, b: Vec3) -> (Vec3, f32) {
    let way = b - a;
    let t = ((p - a).dot(way) / way.length_squared().max(1e-9)).clamp(0.0, 1.0);
    (a + way * t, t)
}

/// How far points have to go so that they are off a limb, and how far along the limb that is. Cloth is always on the
/// same side: whatever got through, as fast as legs are, is brought back to where `outward` points.
#[inline(always)]
fn lift(p: &Row, outward: &Row, ends: [Vec3; 2], gap: &Lane, size: f32) -> (Row, Lane) {
    let (a, way) = (ends[0], ends[1] - ends[0]);
    let long = way.length_squared().max(1e-9);
    let along = way / long.sqrt();
    let (mut out, mut part) = (Row::ZERO, [0.0; LANES]);
    for i in 0..LANES {
        let gap = gap[i] * size;
        let (x, y, z) = (p.x[i] - a.x, p.y[i] - a.y, p.z[i] - a.z);
        let t = ((x * way.x + y * way.y + z * way.z) / long).max(0.0).min(1.0);
        let (x, y, z) = (x - way.x * t, y - way.y * t, z - way.z * t);
        let far = x * x + y * y + z * z;
        let (ox, oy, oz) = (outward.x[i], outward.y[i], outward.z[i]);
        let same = if t > 0.0 && t < 1.0 { ox * along.x + oy * along.y + oz * along.z } else { 0.0 };
        let (nx, ny, nz) = (ox - along.x * same, oy - along.y * same, oz - along.z * same);
        let share = (nx * nx + ny * ny + nz * nz).max(1e-9).sqrt();
        let (nx, ny, nz) = (nx / share, ny / share, nz / share);
        let off = x * nx + y * ny + z * nz;
        let room = gap * gap - (far - off * off);
        let short = room.max(0.0).sqrt() - off;
        let is_through = room > 0.0 && short > 0.0 && far < gap * gap * 16.0;
        // A limb that points the same way as the cloth is only a thing to bump into.
        let near = far.max(1e-9).sqrt();
        let bump = (gap - near) / near;
        let is_bump = share < 0.35;
        let is_hit = gap > 0.0 && if is_bump { bump > 0.0 } else { is_through };
        let pick = |n: f32, d: f32| if !is_hit { 0.0 } else if is_bump { d * bump } else { n * short };
        (out.x[i], out.y[i], out.z[i]) = (pick(nx, x), pick(ny, y), pick(nz, z));
        part[i] = t;
    }
    (out, part)
}

fn frame(aside: Vec3, down: Vec3) -> Quat {
    let y = down.normalize_or(-Vec3::Y);
    let z = aside.cross(y).normalize_or(Vec3::Z);
    Quat::from_mat3(Mat3 { x: y.cross(z), y, z })
}

impl Sheet {
    fn knot(&self, row: usize, column: usize) -> usize {
        self.first + row * self.across + column
    }

    /// The column that many further, or the last one.
    fn beside(&self, column: usize, by: isize) -> usize {
        let (to, n) = (column as isize + by, self.across as isize);
        if self.is_round { to.rem_euclid(n) as usize } else { to.clamp(0, n - 1) as usize }
    }

    /// How each knot is turned, from where its neighbours are.
    fn turns(&self, at: &[Vec3], mut f: impl FnMut(usize, Quat)) {
        for row in 0..self.down {
            for column in 0..self.across {
                let of = |r: usize, c: usize| at[self.knot(r, c)];
                let down = of((row + 1).min(self.down - 1), column) - of(row.saturating_sub(1), column);
                let aside = of(row, self.beside(column, 1)) - of(row, self.beside(column, -1));
                f(self.knot(row, column), frame(aside, down));
            }
        }
    }
}

impl Row {
    const ZERO: Row = Row { x: [0.0; LANES], y: [0.0; LANES], z: [0.0; LANES] };

    fn of(points: &[Vec3]) -> Row {
        let mut row = Row::ZERO;
        points.iter().enumerate().for_each(|(i, p)| row.set(i, *p));
        row
    }

    fn get(&self, i: usize) -> Vec3 {
        Vec3::new(self.x[i], self.y[i], self.z[i])
    }

    fn set(&mut self, i: usize, p: Vec3) {
        (self.x[i], self.y[i], self.z[i]) = (p.x, p.y, p.z);
    }

    /// Everybody's neighbour, of the first `wide`.
    fn next(&self, wide: usize) -> Row {
        let mut out = *self;
        for (to, from) in [(&mut out.x, &self.x), (&mut out.y, &self.y), (&mut out.z, &self.z)] {
            to[..LANES - 1].copy_from_slice(&from[1..]);
            to[wide - 1] = from[0];
        }
        out
    }

    /// The other way around.
    fn last(&self, wide: usize) -> Row {
        let mut out = *self;
        for (to, from) in [(&mut out.x, &self.x), (&mut out.y, &self.y), (&mut out.z, &self.z)] {
            to[1..].copy_from_slice(&from[..LANES - 1]);
            to[0] = from[wide - 1];
        }
        out
    }

    #[inline(always)]
    fn add(&mut self, o: &Row, share: f32) {
        for i in 0..LANES {
            self.x[i] += o.x[i] * share;
            self.y[i] += o.y[i] * share;
            self.z[i] += o.z[i] * share;
        }
    }
}

/// How threads from `a` to `b` pull at `b`; `a` gets the opposite. `pulled` and `pushed` are how hard they are to
/// stretch and to press together: the lower the harder, and infinity for not at all.
#[inline(always)]
fn thread(a: &Row, b: &Row, long: &Lane, size: f32, pulled: f32, pushed: f32) -> Row {
    let mut out = Row::ZERO;
    for i in 0..LANES {
        let (x, y, z) = (a.x[i] - b.x[i], a.y[i] - b.y[i], a.z[i] - b.z[i]);
        let is = (x * x + y * y + z * z).max(1e-10).sqrt();
        let more = is - long[i] * size;
        let gives = if more > 0.0 { pulled } else { pushed };
        let k = if long[i] >= 0.0 { more / (is * gives) } else { 0.0 };
        (out.x[i], out.y[i], out.z[i]) = (x * k, y * k, z * k);
    }
    out
}

impl Worn {
    pub fn new(sheets: Vec<Sheet>, rest: Vec<Vec3>, holds: Vec<[(u16, f32); 2]>, limbs: Vec<Limb>) -> Worn {
        let mut worn = Worn { turns: vec![Quat::IDENTITY; rest.len()], gaps: Vec::new(), outward: Vec::new(), legs: Vec::new(), drop: Vec::new(), sheets, rest, holds, limbs, weaves: Vec::new(), bells: Vec::new() };
        for s in &worn.sheets {
            assert!(s.across <= LANES, "a sheet has at most {LANES} columns");
            s.turns(&worn.rest, |k, turn| worn.turns[k] = turn);
            let outward = (s.first..s.first + s.across * s.down).map(|k| if s.faces == Vec3::ZERO { worn.turns[k] * Vec3::Z } else { s.faces });
            worn.outward.extend(outward);
            for k in s.first..s.first + s.across * s.down {
                let row = (k - s.first) / s.across;
                worn.drop.push((worn.rest[k] - worn.rest[s.knot(0, (k - s.first) % s.across)]).length());
                worn.legs.push(worn.near_legs(s, k, row as f32 / (s.down - 1).max(1) as f32));
            }
            let last = if s.is_round { s.across } else { s.across - 1 };
            let rest = |row: usize, column: usize| worn.rest[s.knot(row, column)];
            for row in 0..s.down {
                let lane = |to: usize, f: &dyn Fn(usize) -> Vec3| -> Lane { core::array::from_fn(|c| if c < to { f(c).length() } else { -1.0 }) };
                let (above, far) = (row.saturating_sub(1), row.saturating_sub(2));
                worn.weaves.push(Weave {
                    up: lane(s.across, &|c| rest(row, c) - rest(above, c)),
                    aside: lane(last, &|c| rest(row, c) - rest(row, s.beside(c, 1))),
                    slant: [lane(last, &|c| rest(above, c) - rest(row, s.beside(c, 1))), lane(last, &|c| rest(above, s.beside(c, 1)) - rest(row, c))],
                    far: lane(s.across, &|c| rest(row, c) - rest(far, c)),
                });
                for l in &worn.limbs {
                    let room = |p: Vec3| {
                        let (q, t) = nearest(p, l.ends[0], l.ends[1]);
                        (l.thick[0] + (l.thick[1] - l.thick[0]) * t + MARGIN).min((p - q).length() + MARGIN * 0.5)
                    };
                    let low = (row + 1).min(s.down - 1);
                    let lane = |to: usize, f: &dyn Fn(usize) -> Vec3| -> Lane { core::array::from_fn(|c| if c < to { room(f(c)) } else { -1.0 }) };
                    worn.gaps.push([
                        lane(s.across, &|c| rest(row, c)),
                        lane(last, &|c| (rest(row, c) + rest(row, s.beside(c, 1))) * 0.5),
                        lane(if low > row { last } else { 0 }, &|c| (rest(row, c) + rest(row, s.beside(c, 1)) + rest(low, c) + rest(low, s.beside(c, 1))) * 0.25),
                    ]);
                }
            }
        }
        let around_legs = |s: &&Sheet| s.faces == Vec3::ZERO && worn.limbs.iter().enumerate().any(|(i, l)| s.touches >> i & 1 != 0 && l.bone == crate::H_THIGH_L);
        worn.bells = worn.sheets.iter().filter(around_legs).map(|s| {
            (0..s.down).map(|row| {
                let all = &worn.rest[s.first + row * s.across..s.first + (row + 1) * s.across];
                let half = |f: fn(&Vec3) -> f32| all.iter().map(|p| f(p).abs()).fold(0.0, f32::max);
                [all[0].y, half(|p| p.x), half(|p| p.z)]
            }).collect()
        }).collect();
        worn
    }

    /// Where this point of an arm has to be so that it isn't inside of a coat or a skirt. All seen from the body at rest.
    fn outside(&self, p: Vec3, thick: f32) -> Vec3 {
        let (mut wide, mut deep) = (0.0f32, 0.0f32);
        for bell in &self.bells {
            let row = bell.partition_point(|b| b[0] > p.y);
            let Some(low) = bell.get(row).or(bell.last()) else { continue };
            // Below the hem it ends within a hand's breadth, and it starts at the waist.
            let fades = if row == 0 { 0.0 } else { 1.0 - ((low[0] - p.y) / 0.08).clamp(0.0, 1.0) };
            let high = bell[row.saturating_sub(1)];
            let t = ((high[0] - p.y) / (high[0] - low[0]).max(1e-4)).clamp(0.0, 1.0);
            let begins = ((bell[0][0] - p.y) / 0.08).clamp(0.0, 1.0) * fades;
            wide = wide.max((high[1] + (low[1] - high[1]) * t + thick) * begins);
            deep = deep.max((high[2] + (low[2] - high[2]) * t + thick) * begins);
        }
        if wide <= 1e-3 || deep <= 1e-3 {
            return p;
        }
        let share = ((p.x / wide) * (p.x / wide) + (p.z / deep) * (p.z / deep)).sqrt();
        // What is far inside is in front of the belly, and has no way that is nearer than the others.
        let part = aero_math::smoothstep(0.25, 0.55, share);
        if share >= 1.0 || part <= 0.0 {
            return p;
        }
        let out = 1.0 + (1.0 / share - 1.0) * part;
        Vec3::new(p.x * out, p.y, p.z * out)
    }

    /// Spreads the arms so that hands hang beside a wide coat, not in it. `is_free` says which arm has nothing else to do.
    /// `model` has to be that of the pose, and is again afterwards.
    pub fn spread_arms(&self, skeleton: &crate::Skeleton, pose: &mut crate::Pose, model: &mut [Affine], is_free: [bool; 2]) {
        use crate::character::*;
        if self.bells.is_empty() || is_free == [false; 2] {
            return;
        }
        let bind = &skeleton.bind_model;
        for (side, [upper, lower, hand, fingers]) in [[H_UPPER_ARM_L, H_FOREARM_L, H_HAND_L, H_FINGERS_L], [H_UPPER_ARM_R, H_FOREARM_R, H_HAND_R, H_FINGERS_R]].into_iter().enumerate() {
            if !is_free[side] {
                continue;
            }
            for (from, to, t, thick) in [(lower, hand, 0.6, 0.045), (hand, fingers, 0.0, 0.04), (hand, fingers, 1.0, 0.035)] {
                let hips = &model[H_PELVIS];
                let turn = bind[H_PELVIS].rotation * hips.rotation.conjugate();
                let p = model[from].position.lerp(model[to].position, t);
                let at_rest = turn * (p - hips.position) + bind[H_PELVIS].position;
                let clear = self.outside(at_rest, thick);
                if clear == at_rest {
                    continue;
                }
                let shoulder = model[upper].position;
                let to = p + turn.conjugate() * (clear - at_rest);
                let by = aero_math::Quat::from_to((p - shoulder).normalize_or(-Vec3::Y), (to - shoulder).normalize_or(-Vec3::Y));
                let above = model[skeleton.parents[upper] as usize].rotation;
                crate::sway::turned(pose, upper, above, by);
                skeleton.compute_model(pose, model);
            }
        }
    }

    /// The limbs around which a knot hangs, and how much it goes along with each.
    fn near_legs(&self, s: &Sheet, k: usize, low: f32) -> [(u16, f32); 4] {
        let mut out = [(self.holds[k][0].0, 0.0f32); 4];
        let share = if s.faces == Vec3::ZERO { (low * 1.6).min(1.0) } else { 0.0 };
        if share > 0.0 {
            for l in (0..self.limbs.len()).filter(|l| s.touches >> l & 1 != 0) {
                let l = &self.limbs[l];
                let far = (self.rest[k] - nearest(self.rest[k], l.ends[0], l.ends[1]).0).length_squared().max(1e-4);
                let near = 1.0 / (far * far);
                let to = match out.iter().position(|o| o.1 > 0.0 && o.0 as usize == l.bone) {
                    Some(same) => same,
                    // The weakest makes room.
                    None => (0..4).min_by(|a, b| out[*a].1.total_cmp(&out[*b].1)).unwrap_or(0),
                };
                if near > out[to].1 {
                    out[to] = (l.bone as u16, near);
                }
            }
        }
        let sum: f32 = out.iter().map(|o| o.1).sum();
        out.iter_mut().for_each(|o| o.1 *= share / sum.max(1e-9));
        out
    }

    pub fn knots(&self) -> usize {
        self.rest.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// Where each knot would be if it were a stiff part of the body. `bones` tell how each bone moved from its rest,
    /// in the world.
    fn wanted(&self, bones: &[Affine], out: &mut Vec<Vec3>) {
        out.clear();
        out.extend(self.rest.iter().zip(&self.holds).zip(&self.legs).map(|((p, holds), legs)| {
            let sum = |all: &[(u16, f32)]| all.iter().filter(|h| h.1 > 0.0).map(|(bone, share)| bones[*bone as usize].point(*p) * *share).fold(Vec3::ZERO, |a, b| a + b);
            let share: f32 = legs.iter().map(|l| l.1).sum();
            if share > 0.0 { sum(holds) * (1.0 - share) + sum(legs) } else { sum(holds) }
        }));
    }

    fn middle(&self, at: &[Vec3]) -> Vec3 {
        let mut sum = (Vec3::ZERO, 0.0);
        for s in &self.sheets {
            for p in &at[s.first..s.first + s.held.max(1) * s.across] {
                sum = (sum.0 + *p, sum.1 + 1.0);
            }
        }
        sum.0 / f32::max(sum.1, 1.0)
    }

    fn limbs_now(&self, bones: &[Affine]) -> Vec<[Vec3; 2]> {
        self.limbs.iter().map(|l| l.ends.map(|e| bones[l.bone].point(e))).collect()
    }

    /// Hangs it on a body as it was sewn, without any motion.
    pub fn put_on(&self, bones: &[Affine], hang: &mut Hang) {
        self.wanted(bones, &mut hang.at);
        hang.speed.clear();
        hang.speed.resize(self.rest.len(), Vec3::ZERO);
        hang.limbs = self.limbs_now(bones);
        hang.middle = self.middle(&hang.at);
    }

    /// Lets one tick go by. `room` is only room to work in.
    pub fn step(&self, bones: &[Affine], weather: &Weather, hang: &mut Hang, room: &mut Vec<Vec3>) {
        let fits = hang.at.len() == self.rest.len() && hang.limbs.len() == self.limbs.len();
        self.wanted(bones, room);
        let middle = self.middle(room);
        let way = middle - hang.middle;
        // Whoever was put somewhere else didn't run there.
        if !fits || !(way.length_squared() < 1.5 * 1.5) || weather.dt <= 0.0 {
            self.put_on(bones, hang);
            // It was sewn wide. Nobody should see it fall.
            let calm = Weather { wind: Vec3::ZERO, jolt: Vec3::ZERO, dt: 1.0 / 60.0, steps: 2, ..*weather };
            let limbs = hang.limbs.clone();
            let size = bones.first().map_or(1.0, |b| b.scale.x.abs()).max(1e-3);
            for _ in 0..if weather.dt > 0.0 { SETTLES } else { 0 } {
                self.sheets.iter().for_each(|s| self.weave(s, bones, &calm, hang, room, &limbs, (size, Vec3::ZERO)));
            }
            return hang.speed.fill(Vec3::ZERO);
        }
        hang.middle = middle;
        let limbs = self.limbs_now(bones);
        let size = bones.first().map_or(1.0, |b| b.scale.x.abs()).max(1e-3);
        for s in &self.sheets {
            let (free, to) = (s.first + s.held.max(1) * s.across, s.first + s.down * s.across);
            let along = way * s.feel.along;
            for p in &mut hang.at[free..to] {
                *p += along;
            }
            self.weave(s, bones, weather, hang, room, &limbs, (size, along / weather.dt));
        }
        hang.limbs = limbs;
    }

    /// The small steps of one sheet. `room` is where each knot would be on a stiff body.
    fn weave(&self, s: &Sheet, bones: &[Affine], weather: &Weather, hang: &mut Hang, room: &[Vec3], limbs: &[[Vec3; 2]], (size, carried): (f32, Vec3)) {
        let steps = weather.steps.clamp(1, STEPS);
        let h = weather.dt / steps as f32;
        let per = 1.0 / (h * h);
        let (wide, held) = (s.across, s.held.max(1));
        let first_weave: usize = self.sheets.iter().take_while(|o| o.first < s.first).map(|o| o.down).sum();
        let weaves = &self.weaves[first_weave..first_weave + s.down];
        let part = |all: &[Vec3], row: usize| Row::of(&all[s.first + row * wide..s.first + (row + 1) * wide]);
        let rows = |all: &[Vec3]| -> Vec<Row> { (0..s.down).map(|row| part(all, row)).collect() };
        let (mut at, mut speed, goal) = (rows(&hang.at), rows(&hang.speed), rows(room));
        // The air holds the broad side and lets the narrow one pass, but never more than all of the difference.
        let (wind, broad, all) = (weather.wind - carried, 2.6 * s.feel.air / size * weather.dt, 0.35 * s.feel.air / size * weather.dt);
        for row in held..s.down {
            let (mut next, mut last) = (at[row].next(wide), at[row].last(wide));
            if !s.is_round {
                next.set(wide - 1, at[row].get(wide - 1));
                last.set(0, at[row].get(0));
            }
            let (above, below, speed) = (at[row - 1], at[(row + 1).min(s.down - 1)], &mut speed[row]);
            for i in 0..LANES {
                let (ax, ay, az) = (next.x[i] - last.x[i], next.y[i] - last.y[i], next.z[i] - last.z[i]);
                let (bx, by, bz) = (below.x[i] - above.x[i], below.y[i] - above.y[i], below.z[i] - above.z[i]);
                let (nx, ny, nz) = (ay * bz - az * by, az * bx - ax * bz, ax * by - ay * bx);
                let long = (nx * nx + ny * ny + nz * nz).max(1e-20);
                let (x, y, z) = (wind.x - speed.x[i], wind.y - speed.y[i], wind.z - speed.z[i]);
                let hit = (x * nx + y * ny + z * nz) / long * broad.min(0.65);
                let all = all.min(0.35);
                speed.x[i] += nx * hit + x * all + weather.jolt.x;
                speed.y[i] += ny * hit + y * all + weather.jolt.y;
                speed.z[i] += nz * hit + z * all + weather.jolt.z;
            }
        }
        let start = at[..held].to_vec();
        let mut before = at.clone();
        let outward: Vec<Row> = (0..s.down).map(|row| {
            let mut out = Row::ZERO;
            for c in 0..wide {
                let k = s.knot(row, c);
                let own = bones[self.holds[k][0].0 as usize].rotation * self.outward[k];
                let share: f32 = self.legs[k].iter().map(|l| l.1).sum();
                let turned = self.legs[k].iter().filter(|l| l.1 > 0.0).fold(own * (1.0 - share), |a, l| a + bones[l.0 as usize].rotation * self.outward[k] * l.1);
                out.set(c, turned.normalize_or(own));
            }
            out
        }).collect();
        // Which rows a limb may get to in this tick, on its way.
        let mut close: Vec<(usize, usize)> = Vec::new();
        for l in (0..self.limbs.len()).filter(|l| s.touches >> l & 1 != 0) {
            let (was, is) = (hang.limbs[l], limbs[l]);
            let ends = [0, 1].map(|e| (was[e] + is[e]) * 0.5);
            let goes = (is[0] - was[0]).length().max((is[1] - was[1]).length());
            let (from, way) = (ends[0], ends[1] - ends[0]);
            let long = way.length_squared().max(1e-9);
            for row in held..s.down {
                let gaps = &self.gaps[(first_weave + row) * self.limbs.len() + l][0];
                let (p, speed) = (&at[row], &speed[row]);
                let mut count = 0u32;
                for i in 0..LANES {
                    let (x, y, z) = (p.x[i] - from.x, p.y[i] - from.y, p.z[i] - from.z);
                    let t = ((x * way.x + y * way.y + z * way.z) / long).max(0.0).min(1.0);
                    let (x, y, z) = (x - way.x * t, y - way.y * t, z - way.z * t);
                    let fast = (speed.x[i].abs() + speed.y[i].abs() + speed.z[i].abs()) * weather.dt;
                    let far = (gaps[i] + 0.03) * size + goes + fast;
                    count += (gaps[i] > 0.0 && x * x + y * y + z * z < far * far) as u32;
                }
                if count > 0 {
                    close.push((row, l));
                }
            }
        }
        let stiff = s.feel.stiff.clamp(0.0, 1.0);
        let soft = |strong: f32| per / strong;
        let shape = 1.0 / (1.0 + soft(12.0 + 260.0 * stiff));
        let calm = (1.0 - 0.6 * h) / h;
        for step in 0..steps {
            let done = (step + 1) as f32 / steps as f32;
            for row in 0..held {
                at[row] = start[row];
                at[row].add(&start[row], -done);
                at[row].add(&goal[row], done);
            }
            for row in held..s.down {
                speed[row].y.iter_mut().for_each(|v| *v -= GRAVITY * h);
                before[row] = at[row];
                at[row].add(&speed[row], h);
            }
            for row in held..s.down {
                // Down from what holds it, so that a pull gets to the hem in one go.
                let (upper, lower) = at.split_at_mut(row);
                let (up, here) = (&mut upper[row - 1], &mut lower[0]);
                // Each knot wants to be where its shape has it from the one above.
                for (here, up, goal, over) in [(&mut here.x, &up.x, &goal[row].x, &goal[row - 1].x), (&mut here.y, &up.y, &goal[row].y, &goal[row - 1].y), (&mut here.z, &up.z, &goal[row].z, &goal[row - 1].z)] {
                    for i in 0..LANES {
                        here[i] += (up[i] + goal[i] - over[i] - here[i]) * shape;
                    }
                }
                let weave = &weaves[row];
                let above = (row > held) as u32 as f32;
                let both = 1.0 + above;
                let pull = thread(up, here, &weave.up, size, both, both + soft(4000.0));
                here.add(&pull, 1.0);
                up.add(&pull, -above);
                // Neighbours in two turns, so that nobody is pulled from both sides at once.
                for turn in 0..2 {
                    let mut pull = thread(&here.next(wide), here, &weave.aside, size, 2.0 + soft(30000.0), 2.0 + soft(100.0 + 900.0 * stiff));
                    for i in 0..LANES {
                        let on = (i % 2 == turn) as u32 as f32;
                        (pull.x[i], pull.y[i], pull.z[i]) = (pull.x[i] * on, pull.y[i] * on, pull.z[i] * on);
                    }
                    here.add(&pull, 1.0);
                    here.add(&pull.last(wide), -1.0);
                }
                let slant = both + soft(300.0 + 2500.0 * stiff);
                let pull = thread(up, &here.next(wide), &weave.slant[0], size, slant, slant);
                here.add(&pull.last(wide), 1.0);
                up.add(&pull, -above);
                let pull = thread(&up.next(wide), here, &weave.slant[1], size, slant, slant);
                here.add(&pull, 1.0);
                up.add(&pull.last(wide), -above);
                if row > held {
                    let far = &mut upper[row - 2];
                    let above = (row - 2 >= held) as u32 as f32;
                    let pull = thread(far, here, &weave.far, size, f32::INFINITY, 1.0 + above + soft(150.0 + 3000.0 * stiff));
                    here.add(&pull, 1.0);
                    far.add(&pull, -above);
                }
                if row < s.buttons && !s.is_round {
                    let middle = (here.get(0) + here.get(wide - 1)) * 0.5;
                    here.set(0, middle);
                    here.set(wide - 1, middle);
                }
            }
            for (row, l) in &close {
                let (row, l) = (*row, *l);
                let (was, is) = (hang.limbs[l], limbs[l]);
                let ends = [0, 1].map(|e| was[e].lerp(is[e], done));
                let gaps = &self.gaps[(first_weave + row) * self.limbs.len() + l];
                let (own, here) = (&outward[row], at[row]);
                let (mut push, t) = lift(&here, own, ends, &gaps[0], size);
                // It is dragged along a bit.
                let (from, turn) = ((is[0] - was[0]) / steps as f32, (is[1] - was[1] - is[0] + was[0]) / steps as f32);
                for i in 0..LANES {
                    let hard = push.x[i] * push.x[i] + push.y[i] * push.y[i] + push.z[i] * push.z[i];
                    let on = if hard > 0.0 { 0.3 } else { 0.0 };
                    let x = from.x + turn.x * t[i] + before[row].x[i] - here.x[i] - push.x[i];
                    let y = from.y + turn.y * t[i] + before[row].y[i] - here.y[i] - push.y[i];
                    let z = from.z + turn.z * t[i] + before[row].z[i] - here.z[i] - push.z[i];
                    let into = (x * push.x[i] + y * push.y[i] + z * push.z[i]) / hard.max(1e-20);
                    push.x[i] += (x - push.x[i] * into) * on;
                    push.y[i] += (y - push.y[i] * into) * on;
                    push.z[i] += (z - push.z[i] * into) * on;
                }
                at[row].add(&push, 1.0);
                // The cloth between the knots goes around a limb as well.
                let mut middle = at[row];
                middle.add(&at[row].next(wide), 1.0);
                let mut mid = Row::ZERO;
                mid.add(&middle, 0.5);
                let (push, _) = lift(&mid, own, ends, &gaps[1], size);
                at[row].add(&push, 0.5);
                at[row].add(&push.last(wide), 0.5);
                if row + 1 < s.down {
                    let low = at[row + 1];
                    let mut mid = Row::ZERO;
                    for part in [&at[row], &at[row].next(wide), &low, &low.next(wide)] {
                        mid.add(part, 0.25);
                    }
                    let (push, _) = lift(&mid, own, ends, &gaps[2], size);
                    for row in [row, row + 1] {
                        at[row].add(&push, 0.5);
                        at[row].add(&push.last(wide), 0.5);
                    }
                }
            }
            if s.faces == Vec3::ZERO {
                let (some, more) = if weather.is_limp { (0.03, 0.28) } else { (0.06, 0.8) };
                for row in held..s.down {
                    let (at, goal) = (&mut at[row], &goal[row]);
                    for i in 0..wide {
                        let most = some * size + more * size * self.drop[s.knot(row, i)];
                        let (x, y, z) = (at.x[i] - goal.x[i], at.y[i] - goal.y[i], at.z[i] - goal.z[i]);
                        let far = (x * x + y * y + z * z).max(1e-10).sqrt();
                        let back = ((far - most) / far).max(0.0) * 0.4;
                        at.x[i] -= x * back;
                        at.y[i] -= y * back;
                        at.z[i] -= z * back;
                    }
                }
            }
            let floor = weather.ground.map_or(f32::MIN, |g| g + 0.01);
            for row in held..s.down {
                let (at, before, speed) = (&mut at[row], &before[row], &mut speed[row]);
                for i in 0..LANES {
                    let hold = if at.y[i] < floor { 0.4 } else { 0.0 };
                    at.x[i] += (before.x[i] - at.x[i]) * hold;
                    at.z[i] += (before.z[i] - at.z[i]) * hold;
                    at.y[i] = at.y[i].max(floor);
                    let (x, y, z) = ((at.x[i] - before.x[i]) * calm, (at.y[i] - before.y[i]) * calm, (at.z[i] - before.z[i]) * calm);
                    let most = 30.0 / (x * x + y * y + z * z).max(900.0).sqrt();
                    (speed.x[i], speed.y[i], speed.z[i]) = (x * most, y * most, z * most);
                }
            }
        }
        for row in 0..s.down {
            for c in 0..wide {
                hang.at[s.knot(row, c)] = at[row].get(c);
                if row >= held {
                    hang.speed[s.knot(row, c)] = speed[row].get(c);
                }
            }
        }
    }

    /// How each knot moved from its rest, in the world: what the surface follows. Bones move those who are too far
    /// away to be worth more.
    pub fn moves(&self, bones: &[Affine], hang: Option<&Hang>, out: &mut Vec<Affine>) {
        let first = out.len();
        let Some(hang) = hang.filter(|h| h.at.len() == self.rest.len()) else {
            out.extend(self.rest.iter().zip(&self.holds).map(|(p, holds)| {
                let (a, b) = (&bones[holds[0].0 as usize], &bones[holds[1].0 as usize]);
                let rotation = if holds[1].1 > 0.0 { a.rotation.nlerp(b.rotation, holds[1].1) } else { a.rotation };
                let at = a.point(*p) * holds[0].1 + b.point(*p) * holds[1].1;
                Affine { position: at - rotation * (a.scale * *p), rotation, scale: a.scale }
            }));
            return;
        };
        let scale = bones.first().map_or(Vec3::ONE, |b| b.scale);
        out.resize(first + self.rest.len(), Affine::IDENTITY);
        for s in &self.sheets {
            let mut put = |k: usize, rotation: Quat| {
                out[first + k] = Affine { position: hang.at[k] - rotation * (scale * self.rest[k]), rotation, scale };
            };
            if s.across > 1 {
                s.turns(&hang.at, |k, turn| put(k, turn * self.turns[k].conjugate()));
                continue;
            }
            // A lock turns with what it hangs on, and then as it is bent.
            let mut turn = bones[self.holds[s.first][0].0 as usize].rotation;
            for row in 0..s.down {
                let (k, up, low) = (s.first + row, s.first + row.saturating_sub(1), s.first + (row + 1).min(s.down - 1));
                let (was, is) = (turn * (self.rest[low] - self.rest[up]), hang.at[low] - hang.at[up]);
                turn = (Quat::from_to(was.normalize_or(Vec3::Y), is.normalize_or(Vec3::Y)) * turn).normalize();
                put(k, turn);
            }
        }
    }
}

impl Hang {
    /// Carry the excess of a sharp turn with the body. Let ordinary turns
    /// move the cloth through the pins, leaving it free to trail behind.
    pub fn turn_with_body(&mut self, pivot: Vec3, yaw: f32, dt: f32) {
        let free = 2.5 * dt.max(0.0);
        if yaw.abs() <= free || dt <= 0.0 {
            return;
        }
        let turn = Quat::from_axis_angle(Vec3::Y, yaw - yaw.clamp(-free, free));
        // The old limb sweep and the knots must stay in the same frame.
        for p in self.at.iter_mut().chain(self.limbs.iter_mut().flatten()).chain([&mut self.middle]) {
            *p = pivot + turn * (*p - pivot);
        }
        for v in &mut self.speed {
            *v = turn * *v;
        }
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&(self.at.len() as u16).to_le_bytes());
        out.extend_from_slice(&(self.limbs.len() as u16).to_le_bytes());
        for v in self.at.iter().chain(&self.speed).chain(self.limbs.iter().flatten()).chain([&self.middle]) {
            for x in v.to_array() {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }

    /// Also how many bytes it took.
    pub fn load(bytes: &[u8]) -> Option<(Hang, usize)> {
        let head = bytes.get(..4)?;
        let (knots, limbs) = (u16::from_le_bytes([head[0], head[1]]) as usize, u16::from_le_bytes([head[2], head[3]]) as usize);
        let count = knots * 2 + limbs * 2 + 1;
        let all = bytes.get(4..4 + count * 12)?;
        let mut each = all.chunks_exact(12).map(|c| {
            let of = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
            Vec3::new(of(0), of(4), of(8))
        });
        let hang = Hang {
            at: each.by_ref().take(knots).collect(),
            speed: each.by_ref().take(knots).collect(),
            limbs: (0..limbs).map(|_| Some([each.next()?, each.next()?])).collect::<Option<_>>()?,
            middle: each.next()?,
        };
        let is_sound = hang.at.iter().chain(&hang.speed).chain([&hang.middle]).all(|v| v.is_finite());
        is_sound.then_some((hang, 4 + count * 12))
    }
}

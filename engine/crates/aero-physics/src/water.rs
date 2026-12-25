//! Water with a surface: columns of water on uneven ground, which flow to where the surface is lower. Waves, wakes,
//! floods and dry land all come from that. Deterministic, and always on one thread.
use aero_math::{cos, exp, sin, Vec3};

/// One region of water. Cells go along X first, then along Z.
#[derive(Clone, Debug)]
pub struct WaterGrid {
    /// The corner with the least X and Z.
    pub corner: [f32; 2],
    pub cell: f32,
    pub size: [usize; 2],
    /// Heights of what is under the water, in metres of the world.
    pub ground: Vec<f32>,
    /// Metres of water in each cell.
    pub depth: Vec<f32>,
    /// Metres per second between a cell and the one before it, along X and along Z. The first ones are the sides.
    pub along_x: Vec<f32>,
    pub along_z: Vec<f32>,
    /// How much bodies lifted the water in each cell.
    lifted: Vec<f32>,
    lifts: Vec<f32>,
    /// How fast the surface rises.
    pub rise: Vec<f32>,
    /// White water, from 0 to 1.
    pub foam: Vec<f32>,
    /// What the depth was at the start, which open sides go back to.
    pub rest: Vec<f32>,
    pub is_open: bool,
    /// Nothing moves, so nothing has to be done.
    pub is_still: bool,
}

/// Part of what a body pushes away that makes waves. With all of it, waves get more force than bodies lose, and those
/// that float never come to rest.
const GIVES: f32 = 0.5;
/// How much of its speed water loses in a second under a hull.
const SQUEEZE: f32 = 30.0;
/// Less water than this counts as none.
pub const FILM: f32 = 0.004;

impl WaterGrid {
    /// Dry ground at `bottom` that covers at least `wide` metres along X and Z, with about `cells` cells.
    pub fn new(corner: [f32; 2], wide: [f32; 2], cells: f32, bottom: f32) -> WaterGrid {
        let cell = (wide[0] * wide[1] / cells.max(16.0)).sqrt().max(0.02);
        let size = wide.map(|w| ((w / cell).round() as usize).clamp(4, 1024));
        // Cells are squares, so one of the sides may be a little longer than asked for.
        let cell = (wide[0] / size[0] as f32).max(wide[1] / size[1] as f32);
        let n = size[0] * size[1];
        let zeros = || vec![0.0f32; n];
        WaterGrid {
            corner, cell, size, ground: vec![bottom; n], depth: zeros(), along_x: zeros(), along_z: zeros(), lifted: zeros(),
            lifts: zeros(), rise: zeros(), foam: zeros(), rest: zeros(), is_open: false, is_still: false,
        }
    }

    pub fn at(&self, x: usize, z: usize) -> usize {
        x + z * self.size[0]
    }

    /// The middle of a cell.
    pub fn middle(&self, x: usize, z: usize) -> [f32; 2] {
        [self.corner[0] + (x as f32 + 0.5) * self.cell, self.corner[1] + (z as f32 + 0.5) * self.cell]
    }

    /// The cells between two corners, as first and last along X and along Z. Nothing if they are outside.
    pub fn cells_in(&self, low: [f32; 2], high: [f32; 2]) -> Option<([usize; 2], [usize; 2])> {
        let mut out = ([0; 2], [0; 2]);
        for i in 0..2 {
            let a = ((low[i] - self.corner[i]) / self.cell).floor().max(0.0);
            let b = ((high[i] - self.corner[i]) / self.cell).floor().min(self.size[i] as f32 - 1.0);
            if !(a <= b) {
                return None;
            }
            (out.0[i], out.1[i]) = (a as usize, b as usize);
        }
        Some(out)
    }

    /// Lets water stand up to `level` in everything that is connected to `from`.
    pub fn fill(&mut self, from: [f32; 2], level: f32) {
        self.depth.iter_mut().for_each(|d| *d = 0.0);
        if let Some((cell, _)) = self.cells_in(from, from) {
            let mut open = vec![cell];
            while let Some([x, z]) = open.pop() {
                let i = self.at(x, z);
                if self.depth[i] > 0.0 || self.ground[i] >= level {
                    continue;
                }
                self.depth[i] = level - self.ground[i];
                if x > 0 { open.push([x - 1, z]); }
                if z > 0 { open.push([x, z - 1]); }
                if x + 1 < self.size[0] { open.push([x + 1, z]); }
                if z + 1 < self.size[1] { open.push([x, z + 1]); }
            }
        }
        self.rest.copy_from_slice(&self.depth);
        self.is_still = false;
    }

    /// The ground under a cell has changed. Water that stood there goes up with it, or falls.
    pub fn set_ground(&mut self, i: usize, height: f32) {
        self.is_still &= self.ground[i] == height;
        self.ground[i] = height;
    }

    /// How much of a cell a body takes up now, in metres of its depth.
    pub fn lift(&mut self, i: usize, metres: f32) {
        self.lifts[i] += metres * GIVES;
    }

    /// Cubic metres of water, without what bodies lifted.
    pub fn volume(&self) -> f32 {
        let sum: f64 = self.depth.iter().zip(&self.lifted).map(|(d, l)| (*d - *l) as f64).sum();
        sum as f32 * self.cell * self.cell
    }

    pub fn step(&mut self, dt: f32, gravity: f32) {
        let [w, h] = self.size;
        let k = dt / self.cell;
        // What bodies push away is on top of the water around them, and flows off from there. It comes a little later
        // and wider than the body, or what floats would bounce on a hump of its own.
        for z in 0..h {
            let row = z * w;
            let mut before = self.lifts[row];
            for i in row..row + w - 1 {
                let own = self.lifts[i];
                self.lifts[i] = (before + 2.0 * own + self.lifts[i + 1]) * 0.25;
                before = own;
            }
        }
        for x in 0..w {
            let mut before = self.lifts[x];
            for z in 0..h - 1 {
                let i = x + z * w;
                let own = self.lifts[i];
                self.lifts[i] = (before + 2.0 * own + self.lifts[i + w]) * 0.25;
                before = own;
            }
        }
        let is_same = self.lifts.iter().zip(&self.lifted).all(|(a, b)| (a - b).abs() < 2e-4);
        if self.is_still && is_same {
            self.lifts.iter_mut().for_each(|l| *l = 0.0);
            return;
        }
        let soon = 1.0 - exp(-dt * 20.0);
        for i in 0..w * h {
            let off = self.lifts[i] - self.lifted[i];
            let change = (if off.abs() < 1e-5 { off } else { off * soon }).clamp(-0.5 * self.depth[i], self.cell);
            if self.depth[i] > FILM {
                self.depth[i] += change;
                self.lifted[i] += change;
            } else {
                self.lifted[i] = 0.0;
            }
        }
        // Deep water has waves that are too fast for the cells. They are slowed down.
        let most_deep = (0.5 / k) * (0.5 / k) / gravity.max(0.1);
        let (most, keeps) = (0.45 / k, exp(-0.06 * dt));
        let flow = |speed: &mut f32, a: (f32, f32), b: (f32, f32)| {
            // Water and ground of the cell before, and of this one.
            let (up_a, up_b) = (a.0 + a.1, b.0 + b.1);
            let is_shut = (a.0 <= FILM && up_b <= a.1) || (b.0 <= FILM && up_a <= b.1) || (a.0 <= FILM && b.0 <= FILM);
            if is_shut {
                *speed = 0.0;
                return;
            }
            // Thin water is held by the ground.
            let thin = a.0.max(b.0);
            let holds = if thin < 0.25 { 1.0 / (1.0 + dt * 0.35 / (thin + 0.02)) } else { 1.0 };
            *speed = ((*speed - gravity * k * (up_b - up_a)) * keeps * holds).clamp(-most, most);
        };
        for z in 0..h {
            for x in 0..w {
                let i = x + z * w;
                let here = (self.depth[i], self.ground[i]);
                if x > 0 {
                    flow(&mut self.along_x[i], (self.depth[i - 1], self.ground[i - 1]), here);
                }
                if z > 0 {
                    flow(&mut self.along_z[i], (self.depth[i - w], self.ground[i - w]), here);
                }
            }
        }
        // Under a hull water has less room, and gets slower.
        for z in 0..h {
            for x in 0..w {
                let i = x + z * w;
                if self.lifted[i] > 1e-3 {
                    let k = 1.0 / (1.0 + dt * SQUEEZE * (self.lifted[i] / (GIVES * self.cell)).min(1.0));
                    self.along_x[i] *= k;
                    self.along_z[i] *= k;
                }
            }
        }
        // What goes through each side, from the depth that it comes from. `rise` holds it for a moment.
        let part = |speed: f32, a: f32, b: f32| speed * (if speed > 0.0 { a } else { b }).min(most_deep);
        // No cell gives more than it has: first how much would leave, then how much may.
        let mut may = std::mem::take(&mut self.rise);
        for z in 0..h {
            for x in 0..w {
                let i = x + z * w;
                let d = self.depth[i];
                let mut leaves = 0.0;
                if x > 0 { leaves += (-part(self.along_x[i], self.depth[i - 1], d)).max(0.0); }
                if z > 0 { leaves += (-part(self.along_z[i], self.depth[i - w], d)).max(0.0); }
                if x + 1 < w { leaves += part(self.along_x[i + 1], d, self.depth[i + 1]).max(0.0); }
                if z + 1 < h { leaves += part(self.along_z[i + w], d, self.depth[i + w]).max(0.0); }
                may[i] = if leaves * k > d { d / (leaves * k) } else { 1.0 };
            }
        }
        let mut change = std::mem::take(&mut self.lifts);
        change.iter_mut().for_each(|c| *c = 0.0);
        for z in 0..h {
            for x in 0..w {
                let i = x + z * w;
                if x > 0 {
                    let through = part(self.along_x[i], self.depth[i - 1], self.depth[i]);
                    let through = through * if through > 0.0 { may[i - 1] } else { may[i] } * k;
                    change[i] += through;
                    change[i - 1] -= through;
                }
                if z > 0 {
                    let through = part(self.along_z[i], self.depth[i - w], self.depth[i]);
                    let through = through * if through > 0.0 { may[i - w] } else { may[i] } * k;
                    change[i] += through;
                    change[i - w] -= through;
                }
            }
        }
        self.rise = may;
        let back = 1.0 - exp(-dt * 6.0);
        for z in 0..h {
            for x in 0..w {
                let i = x + z * w;
                self.depth[i] = (self.depth[i] + change[i]).max(0.0);
                if self.is_open && (x == 0 || z == 0 || x + 1 == w || z + 1 == h) {
                    self.depth[i] += (self.rest[i] - self.depth[i]) * back;
                }
                self.rise[i] = change[i] / dt;
                let speed = self.along_x[i].abs() + self.along_z[i].abs();
                let wild = ((self.rise[i].abs() - 0.7) * 1.6).max(0.0) + ((speed - 1.6) * 0.8).max(0.0);
                let foam = self.foam[i] + (wild.min(3.0) * 1.5 - self.foam[i] * 0.45) * dt;
                self.foam[i] = if self.depth[i] > FILM { foam.clamp(0.0, 1.0) } else { 0.0 };
            }
        }
        change.iter_mut().for_each(|c| *c = 0.0);
        self.lifts = change;
        self.smooth();
        let moves = |v: &[f32]| v.iter().any(|v| v.abs() > 5e-4);
        self.is_still = is_same && !(moves(&self.along_x) || moves(&self.along_z) || self.foam.iter().any(|f| *f > 0.01));
        if self.is_still {
            [&mut self.along_x, &mut self.along_z, &mut self.rise, &mut self.foam].into_iter().flatten().for_each(|v| *v = 0.0);
        }
    }

    /// Takes the smallest waves away, which are only mistakes of the grid.
    fn smooth(&mut self) {
        let [w, h] = self.size;
        for z in 1..h - 1 {
            for x in 1..w {
                let i = x + z * w;
                self.along_x[i] += (self.along_x[i - w] + self.along_x[i + w] - 2.0 * self.along_x[i]) * 0.012;
            }
        }
        for z in 1..h {
            for x in 1..w - 1 {
                let i = x + z * w;
                self.along_z[i] += (self.along_z[i - 1] + self.along_z[i + 1] - 2.0 * self.along_z[i]) * 0.012;
            }
        }
    }

    /// The four cells around a point and their shares.
    fn around(&self, x: f32, z: f32) -> Option<[(usize, f32); 4]> {
        let fx = (x - self.corner[0]) / self.cell - 0.5;
        let fz = (z - self.corner[1]) / self.cell - 0.5;
        let [w, h] = self.size;
        if !(fx >= -0.5 && fz >= -0.5 && fx <= w as f32 - 0.5 && fz <= h as f32 - 0.5) {
            return None;
        }
        let (fx, fz) = (fx.clamp(0.0, w as f32 - 1.001), fz.clamp(0.0, h as f32 - 1.001));
        let (ix, iz) = (fx as usize, fz as usize);
        let (tx, tz) = (fx - ix as f32, fz - iz as f32);
        let i = ix + iz * w;
        Some([(i, (1.0 - tx) * (1.0 - tz)), (i + 1, tx * (1.0 - tz)), (i + w, (1.0 - tx) * tz), (i + w + 1, tx * tz)])
    }

    /// Where the surface is at a point and how the water moves there, if there is any.
    pub fn surface(&self, x: f32, z: f32) -> Option<(f32, Vec3)> {
        let (mut sum, mut height, mut speed) = (0.0, 0.0, Vec3::ZERO);
        let [w, h] = self.size;
        for (i, part) in self.around(x, z)? {
            if self.depth[i] <= FILM {
                continue;
            }
            sum += part;
            height += part * (self.ground[i] + self.depth[i]);
            let (next_x, next_z) = (if i % w + 1 < w { self.along_x[i + 1] } else { 0.0 }, if i / w + 1 < h { self.along_z[i + w] } else { 0.0 });
            speed += Vec3::new(self.along_x[i] + next_x, 2.0 * self.rise[i].clamp(-4.0, 4.0), self.along_z[i] + next_z) * (part * 0.5);
        }
        (sum > 1e-3).then(|| (height / sum, speed / sum))
    }

    /// How fast long waves are at a point: slower than they should be where it is too deep for the cells.
    pub fn wave_speed(&self, x: f32, z: f32, dt: f32, gravity: f32) -> f32 {
        let deep: f32 = self.around(x, z).into_iter().flatten().map(|(i, part)| self.depth[i] * part).sum();
        (deep * gravity).sqrt().clamp(0.2, 0.5 * self.cell / dt)
    }

    /// Pours cubic metres into the cell at a point.
    pub fn pour(&mut self, x: f32, z: f32, volume: f32) {
        self.is_still = false;
        let area = self.cell * self.cell;
        for (i, part) in self.around(x, z).into_iter().flatten() {
            self.depth[i] = (self.depth[i] + volume * part / area).max(0.0);
        }
    }

    /// Pushes the water away from a point: `speed` metres per second there, and less up to `reach`.
    pub fn push_away(&mut self, x: f32, z: f32, speed: f32, reach: f32) {
        let Some((low, high)) = self.cells_in([x - reach, z - reach], [x + reach, z + reach]) else { return };
        self.is_still = false;
        for cz in low[1]..=high[1] {
            for cx in low[0]..=high[0] {
                let i = self.at(cx, cz);
                let [mx, mz] = self.middle(cx, cz);
                // The sides of the cell, half a cell before its middle.
                for (is_x, sx, sz) in [(true, mx - 0.5 * self.cell, mz), (false, mx, mz - 0.5 * self.cell)] {
                    let (dx, dz) = (sx - x, sz - z);
                    let far = (dx * dx + dz * dz).sqrt();
                    let part = (1.0 - far / reach).max(0.0);
                    let push = speed * part * part * (far / (0.15 * reach)).min(1.0) / far.max(1e-3);
                    if is_x && cx > 0 && (self.depth[i] > FILM || self.depth[i - 1] > FILM) {
                        self.along_x[i] += push * dx;
                    } else if !is_x && cz > 0 && (self.depth[i] > FILM || self.depth[i - self.size[0]] > FILM) {
                        self.along_z[i] += push * dz;
                    }
                }
                if self.depth[i] > FILM {
                    let far = ((mx - x) * (mx - x) + (mz - z) * (mz - z)).sqrt();
                    self.foam[i] = self.foam[i].max((1.2 - far / reach * 1.4).clamp(0.0, 1.0));
                }
            }
        }
    }

    /// Adds a ring of white water where something hit the surface.
    pub fn add_foam(&mut self, x: f32, z: f32, reach: f32, amount: f32) {
        let reach = reach.max(self.cell);
        let Some((low, high)) = self.cells_in([x - reach, z - reach], [x + reach, z + reach]) else { return };
        let amount = amount.clamp(0.0, 1.0);
        if amount <= 0.0 {
            return;
        }
        self.is_still = false;
        for cz in low[1]..=high[1] {
            for cx in low[0]..=high[0] {
                let i = self.at(cx, cz);
                if self.depth[i] <= FILM {
                    continue;
                }
                let [mx, mz] = self.middle(cx, cz);
                let far = ((mx - x) * (mx - x) + (mz - z) * (mz - z)).sqrt();
                let part = (1.0 - far / reach).max(0.0);
                self.foam[i] = self.foam[i].max(amount * part);
            }
        }
    }

    /// Nearest wet surface to `(x, z)` within `reach`, returning `(height, nearest_x, nearest_z)`.
    pub fn nearest_wet(&self, x: f32, z: f32, reach: f32) -> Option<(f32, f32, f32)> {
        if let Some((h, _)) = self.surface(x, z) {
            return Some((h, x, z));
        }
        let (low, high) = self.cells_in([x - reach, z - reach], [x + reach, z + reach])?;
        let mut best: Option<(f32, f32, f32, f32)> = None;
        let reach2 = reach * reach;
        for cz in low[1]..=high[1] {
            for cx in low[0]..=high[0] {
                let i = self.at(cx, cz);
                if self.depth[i] <= FILM {
                    continue;
                }
                let [mx, mz] = self.middle(cx, cz);
                let d2 = (mx - x) * (mx - x) + (mz - z) * (mz - z);
                if d2 <= reach2 && best.is_none_or(|b| d2 < b.0) {
                    best = Some((d2, self.ground[i] + self.depth[i], mx, mz));
                }
            }
        }
        best.map(|(_, h, mx, mz)| (h, mx, mz))
    }

    /// Everything that a save needs. The rest comes from the world again.
    pub fn state(&self) -> impl Iterator<Item = f32> + '_ {
        [&self.ground, &self.depth, &self.along_x, &self.along_z, &self.lifted, &self.rise, &self.foam, &self.rest].into_iter().flat_map(|v| v.iter().copied())
    }

    /// The other way round. `false` if there isn't enough.
    pub fn set_state(&mut self, mut from: impl Iterator<Item = f32>) -> bool {
        for v in [&mut self.ground, &mut self.depth, &mut self.along_x, &mut self.along_z, &mut self.lifted, &mut self.rise, &mut self.foam, &mut self.rest] {
            for to in v.iter_mut() {
                let Some(f) = from.next() else { return false };
                *to = f;
            }
        }
        true
    }
}

/// Waves from far away, on top of the others. The shaders have the same in `water.glsl`.
#[derive(Clone, Copy, Debug)]
pub struct Swell {
    /// Metres from the middle to the crest.
    pub high: f32,
    /// Radians per second of the longest ones.
    pub fast: f32,
}

/// For each wave its way, how much faster it is than the longest, its share of the height, and where it starts.
pub const SWELL: [[f32; 5]; 4] = [[0.83, 0.56, 1.0, 0.45, 0.0], [0.97, -0.25, 1.37, 0.26, 1.7], [0.36, 0.93, 1.83, 0.18, 4.1], [-0.55, 0.84, 2.6, 0.11, 2.9]];

impl Swell {
    pub fn height(&self, x: f32, z: f32, time: f32) -> f32 {
        if self.high <= 0.0 {
            return 0.0;
        }
        let one = |w: &[f32; 5]| {
            let fast = self.fast * w[2];
            // In deep water long waves are faster than short ones.
            let turn = fast * fast / 9.81 * (w[0] * x + w[1] * z) - fast * time + w[4];
            sin(turn) * w[3]
        };
        SWELL.iter().map(one).sum::<f32>() * self.high
    }

    /// How fast the surface goes up.
    pub fn rise(&self, x: f32, z: f32, time: f32) -> f32 {
        if self.high <= 0.0 {
            return 0.0;
        }
        let one = |w: &[f32; 5]| {
            let fast = self.fast * w[2];
            -cos(fast * fast / 9.81 * (w[0] * x + w[1] * z) - fast * time + w[4]) * w[3] * fast
        };
        SWELL.iter().map(one).sum::<f32>() * self.high
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 60.0;

    #[test]
    fn a_calm_pool_stays_calm() {
        let mut g = WaterGrid::new([-5.0, -5.0], [10.0, 10.0], 4096.0, 0.0);
        (0..g.ground.len()).for_each(|i| g.set_ground(i, (i % 7) as f32 * 0.1));
        g.fill([0.0, 0.0], 1.0);
        let before = g.volume();
        (0..600).for_each(|_| g.step(DT, 9.81));
        assert!((g.volume() - before).abs() < before * 1e-3);
        let (height, speed) = g.surface(1.0, 2.0).unwrap();
        assert!((height - 1.0).abs() < 1e-3 && speed.length() < 1e-3, "{height} {speed:?}");
    }

    #[test]
    fn a_dam_holds_until_it_has_a_hole() {
        let mut g = WaterGrid::new([0.0, 0.0], [20.0, 5.0], 1600.0, 0.0);
        let wall = |g: &mut WaterGrid, z: std::ops::Range<usize>, high: f32| {
            let x = g.size[0] / 2;
            for z in z {
                let i = g.at(x, z);
                g.set_ground(i, high);
            }
        };
        let deep = g.size[1];
        wall(&mut g, 0..deep, 3.0);
        g.fill([2.0, 2.0], 2.0);
        let before = g.volume();
        assert!((before - 2.0 * 10.0 * 5.0).abs() < 6.0, "{before}");
        (0..120).for_each(|_| g.step(DT, 9.81));
        assert!(g.surface(15.0, 2.5).is_none());
        wall(&mut g, deep / 2 - 2..deep / 2 + 2, 0.0);
        let mut arrives = None;
        for tick in 0..6000 {
            g.step(DT, 9.81);
            if arrives.is_none() && g.surface(19.0, 2.5).is_some() {
                arrives = Some(tick);
            }
        }
        assert!(arrives.is_some_and(|t| (60..400).contains(&t)), "{arrives:?}");
        let (left, right) = (g.surface(3.0, 2.5).unwrap().0, g.surface(17.0, 2.5).unwrap().0);
        assert!((left - right).abs() < 0.03 && (left - 1.0).abs() < 0.1, "{left} {right}");
        assert!((g.volume() - before).abs() < before * 1e-3);
    }

    #[test]
    fn waves_run_as_fast_as_they_should() {
        let mut g = WaterGrid::new([0.0, 0.0], [40.0, 2.0], 8000.0, 0.0);
        g.fill([1.0, 1.0], 0.5);
        for z in 0..g.size[1] {
            for x in 0..8 {
                let i = g.at(x, z);
                g.depth[i] += 0.05;
            }
        }
        let arrives = (0..2000).find(|_| {
            g.step(DT, 9.81);
            g.surface(30.0, 1.0).unwrap().0 > 0.505
        });
        // The square root of depth times gravity: 2.2 metres per second.
        assert!(arrives.is_some_and(|t| (t as f32 * DT - 29.0 / 2.215).abs() < 1.2), "{arrives:?}");
    }

    #[test]
    fn saves_go_on_as_before() {
        let mut g = WaterGrid::new([-3.0, -3.0], [6.0, 6.0], 1000.0, 0.0);
        g.fill([0.0, 0.0], 1.0);
        g.push_away(0.5, 0.2, 4.0, 2.0);
        (0..30).for_each(|_| g.step(DT, 9.81));
        let mut other = WaterGrid::new([-3.0, -3.0], [6.0, 6.0], 1000.0, 0.0);
        let state: Vec<f32> = g.state().collect();
        assert!(other.set_state(state.into_iter()) && !other.set_state([0.0].into_iter()));
        let state: Vec<f32> = g.state().collect();
        other.set_state(state.into_iter());
        for _ in 0..60 {
            g.step(DT, 9.81);
            other.step(DT, 9.81);
        }
        assert!(g.state().zip(other.state()).all(|(a, b)| a.to_bits() == b.to_bits()));
    }
}

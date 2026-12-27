//! Water in the air: what falls over an edge, slams into a wall, or is thrown up by what plunges in. It leaves the
//! grid as drops and comes back where they land, so none is lost on the way.
use crate::water::{WaterGrid, FILM};
use aero_math::{cos, sin, Vec3};

/// Some water that flies as one.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Drop {
    pub at: Vec3,
    pub speed: Vec3,
    /// Cubic metres.
    pub volume: f32,
    /// Seconds in the air. Spray that comes from other drops starts at `SPRAY`.
    pub age: f32,
}

/// Drops of this age and more throw up no others.
pub const SPRAY: f32 = 10.0;
/// Water that finds no room here falls at once.
const MOST: usize = 6000;
/// Cubic metres of the smallest drop that leaves an edge.
const DRIP: f32 = 1e-5;
/// Slower water than this runs up a wall and throws no drops.
const SLAMS: f32 = 1.8;

impl WaterGrid {
    /// From 0 to 1, and the same in every run.
    fn chance(&mut self) -> f32 {
        self.seed = self.seed.wrapping_add(0x9e37_79b9) & 0xff_ffff;
        let mut h = self.seed.wrapping_mul(0x85eb_ca6b);
        h = (h ^ (h >> 13)).wrapping_mul(0xc2b2_ae35);
        ((h ^ (h >> 16)) & 0xffff) as f32 / 65536.0
    }

    fn is_full(&self) -> bool {
        self.flying.len() >= MOST
    }

    /// How far down it has to go from one cell to the next before water flies. Slopes are less steep.
    pub fn edge(&self) -> f32 {
        (1.6 * self.cell).max(0.25)
    }

    /// Whether water of cell `a` falls freely on its way into `b`.
    pub(crate) fn is_edge(&self, a: usize, b: usize) -> bool {
        self.ground[a] - self.ground[b] - self.depth[b] > self.edge()
    }

    /// `metres` of the depth of `a` should go over the edge to `b`, one cell on along X or Z. Says how many fly off, or
    /// nothing if they can't fly.
    pub(crate) fn falls(&mut self, a: usize, b: usize, metres: f32) -> Option<f32> {
        if self.is_full() {
            return None;
        }
        // One drop is enough for all steps of a tick. Neighbours take turns.
        if (self.step_now + b as u32) % self.steps != 0 {
            return Some(0.0);
        }
        let metres = metres * self.steps as f32;
        // What only trickles gathers until it is a drop.
        let least = (DRIP * (0.7 + 0.6 * self.chance()) / (self.cell * self.cell)).min(0.5 * self.depth[a]);
        if metres < least && self.chance() * least > metres {
            return Some(0.0);
        }
        let metres = metres.max(least).min(0.5 * self.depth[a]);
        let w = self.size[0];
        let [ax, az] = self.middle(a % w, a / w);
        let [bx, bz] = self.middle(b % w, b / w);
        let way = Vec3::new(bx - ax, 0.0, bz - az) / self.cell;
        let fast = if a < b { if b - a == 1 { self.along_x[b] } else { self.along_z[b] } } else if a - b == 1 { self.along_x[a] } else { self.along_z[a] }.abs();
        let aside = Vec3::new(way.z.abs(), 0.0, way.x.abs());
        let drift = aside.x * self.along_x[a] + aside.z * self.along_z[a];
        let [r0, r1, r2, r3] = [0; 4].map(|_| self.chance());
        // What is on top is the fastest, and all of it leaves at a little of another time.
        let speed = way * (fast * (0.86 + 0.28 * r1)) + aside * (drift * 0.5 + fast * 0.08 * (r2 - 0.5)) - Vec3::Y * (r3 * 0.16);
        let at = Vec3::new(0.5 * (ax + bx), self.ground[a] + self.depth[a] * (0.15 + 0.8 * r1), 0.5 * (az + bz)) + aside * ((r0 - 0.5) * self.cell) + way * (0.02 * self.cell);
        self.flying.push(Drop { at: at + speed * (r3 / 60.0), speed, volume: metres * self.cell * self.cell, age: 0.0 });
        Some(metres)
    }

    /// Fast water that runs into a wall goes up along it.
    pub(crate) fn slam(&mut self, dt: f32) {
        let [w, h] = self.size;
        for z in 1..h - 1 {
            for x in 1..w - 1 {
                let i = x + z * w;
                if self.depth[i] < 0.05 || self.is_full() {
                    continue;
                }
                let top = self.ground[i] + self.depth[i] + 0.1 + 0.35 * self.cell;
                // Right at the wall it has slowed down, so what counts is what comes behind.
                for (fast, wall, way) in [
                    (self.along_x[i].max(self.along_x[i - 1]), i + 1, Vec3::X),
                    (-self.along_x[i + 1].min(if x + 2 < w { self.along_x[i + 2] } else { 0.0 }), i - 1, -Vec3::X),
                    (self.along_z[i].max(self.along_z[i - w]), i + w, Vec3::Z),
                    (-self.along_z[i + w].min(if z + 2 < h { self.along_z[i + 2 * w] } else { 0.0 }), i - w, -Vec3::Z),
                ] {
                    if fast < SLAMS || self.ground[wall] < top {
                        continue;
                    }
                    let gone = (0.1 * fast * dt / self.cell).min(0.12) * self.depth[i];
                    self.depth[i] -= gone;
                    let [r0, r1, r2] = [0; 3].map(|_| self.chance());
                    let aside = Vec3::new(way.z.abs(), 0.0, way.x.abs());
                    let [mx, mz] = self.middle(x, z);
                    let at = Vec3::new(mx, self.ground[i] + self.depth[i], mz) + way * (0.4 * self.cell) + aside * ((r0 - 0.5) * self.cell);
                    let speed = Vec3::Y * (fast * (0.5 + 0.9 * r1 * r1)) - way * (fast * 0.22 * r2) + aside * (fast * 0.5 * (r0 - 0.5));
                    self.flying.push(Drop { at, speed, volume: gone * self.cell * self.cell, age: 0.05 });
                    self.foam[i] = self.foam[i].max(0.8);
                }
            }
        }
    }

    /// Throws water up around a point: `volume` cubic metres of it, up to `fast` metres per second, from a ring as wide
    /// as `reach`. What plunges in makes a crown, and a blast a column (`steep` near 1).
    pub fn throw_up(&mut self, x: f32, z: f32, reach: f32, volume: f32, fast: f32, steep: f32) {
        let count = ((volume * 6000.0) as usize).clamp(10, 40 + (reach * if steep > 0.7 { 260.0 } else { 80.0 }) as usize).min(MOST.saturating_sub(self.flying.len())).min(700);
        if count == 0 {
            return;
        }
        let area = self.cell * self.cell;
        for n in 0..count {
            let [r0, r1, r2, r3] = [0; 4].map(|_| self.chance());
            let turn = std::f32::consts::TAU * (n as f32 + r0) / count as f32;
            let out = Vec3::new(cos(turn), 0.0, sin(turn));
            let from = reach * if steep > 0.7 { r2.sqrt() } else { 0.75 + 0.35 * r2 };
            let (px, pz) = (x + out.x * from, z + out.z * from);
            let Some((c, _)) = self.cells_in([px, pz], [px, pz]) else { continue };
            let i = self.at(c[0], c[1]);
            let takes = (volume * (0.4 + 1.2 * r3) / count as f32).min(0.3 * self.depth[i] * area);
            if self.depth[i] <= 2.0 * FILM {
                continue;
            }
            let top = self.ground[i] + self.depth[i];
            self.depth[i] -= takes / area;
            // Most are slow, and a few are thrown far.
            let v = fast * (0.3 + 0.7 * r1 * r1);
            let speed = Vec3::Y * (v * (0.6 + 0.4 * steep)) + out * (v * (1.0 - steep) * (0.6 + 0.6 * r3));
            let at = Vec3::new(px, top + 0.02, pz);
            self.flying.push(Drop { at, speed, volume: takes, age: 0.08 * r3 });
        }
        self.is_still = false;
    }

    /// Where falling water lands and how hard, every third of a second while enough of it does: the power of the water
    /// in kilowatts.
    pub fn rush(&mut self) -> Option<(Vec3, f32)> {
        let [power, x, y, z, seconds] = self.lands;
        if seconds < 0.33 {
            return None;
        }
        self.lands = [0.0; 5];
        (power > 0.02 * seconds).then(|| (Vec3::new(x, y, z) / power, power / seconds))
    }

    /// Moves all that flies, and gives back what has landed.
    pub(crate) fn fly(&mut self, dt: f32, gravity: f32) {
        self.lands[4] += dt;
        if self.flying.is_empty() {
            return;
        }
        let area = self.cell * self.cell;
        let mut all = std::mem::take(&mut self.flying);
        let mut thrown = Vec::new();
        all.retain_mut(|d| {
            let before = d.at;
            // Small drops are held by the air.
            let holds = 1.0 / (1.0 + dt * 0.012 * d.speed.length() / aero_math::powf(d.volume.max(1e-9), 1.0 / 3.0).max(0.02));
            d.speed = (d.speed - Vec3::Y * (gravity * dt)) * holds;
            d.at += d.speed * dt;
            d.age += dt;
            if !self.is_open {
                // Shut sides keep it in.
                let near = 0.01 * self.cell;
                let [lx, lz] = [0, 1].map(|n| self.corner[n] + self.size[n] as f32 * self.cell - near);
                let (x, z) = (d.at.x.clamp(self.corner[0] + near, lx), d.at.z.clamp(self.corner[1] + near, lz));
                if x != d.at.x { d.speed.x *= -0.2; }
                if z != d.at.z { d.speed.z *= -0.2; }
                (d.at.x, d.at.z) = (x, z);
            }
            let Some((c, _)) = self.cells_in([d.at.x, d.at.z], [d.at.x, d.at.z]) else {
                // Beyond the sides nobody knows about water.
                return false;
            };
            let mut i = self.at(c[0], c[1]);
            // What has just been thrown up isn't caught by the water that closes under it.
            if d.at.y > self.ground[i] + self.depth[i] || (d.speed.y > 0.0 && d.at.y > self.ground[i] && (d.age < 0.4 || d.age >= SPRAY)) {
                return true;
            }
            if let Some((from, _)) = self.cells_in([before.x, before.z], [before.x, before.z]) {
                let last = self.at(from[0], from[1]);
                if last != i && before.y < self.ground[i] {
                    // A wall. It runs down there.
                    (d.at.x, d.at.z) = (before.x, before.z);
                    (d.speed.x, d.speed.z) = (d.speed.x * -0.15, d.speed.z * -0.15);
                    i = last;
                    if d.at.y > self.ground[i] + self.depth[i] {
                        return true;
                    }
                }
            }
            let hard = d.speed.length();
            let mut left = d.volume;
            if d.age < SPRAY {
                let power = 0.5 * left * hard * hard;
                self.lands[0] += power;
                (self.lands[1], self.lands[2], self.lands[3]) = (self.lands[1] + power * d.at.x, self.lands[2] + power * d.at.y, self.lands[3] + power * d.at.z);
            }
            if d.age < SPRAY && hard > 2.5 && self.flying.len() + thrown.len() < MOST - 8 {
                let gone = left * 0.12;
                left -= gone;
                for _ in 0..2 {
                    let [r0, r1, r2] = [0; 3].map(|_| self.chance());
                    let turn = std::f32::consts::TAU * r0;
                    let flat = hard * 0.22 * (0.3 + r1);
                    let speed = Vec3::new(cos(turn) * flat + d.speed.x * 0.25, hard * (0.1 + 0.32 * r2 * r2), sin(turn) * flat + d.speed.z * 0.25);
                    thrown.push(Drop { at: Vec3::new(d.at.x, self.ground[i] + self.depth[i] + 0.02, d.at.z), speed, volume: gone * 0.5, age: SPRAY });
                }
            }
            let deep = self.depth[i];
            self.depth[i] += left / area;
            // It brings its speed along, to the water of its cell and what lies between that and the next ones.
            let part = 0.5 * (left / (left + area * deep.max(0.03))).min(1.0);
            let w = self.size[0];
            for (speed, own) in [(&mut self.along_x, d.speed.x), (&mut self.along_z, d.speed.z)] {
                speed[i] += (own - speed[i]) * part;
            }
            if c[0] + 1 < w && i + 1 < self.along_x.len() {
                self.along_x[i + 1] += (d.speed.x - self.along_x[i + 1]) * part;
            }
            if i + w < self.along_z.len() {
                self.along_z[i + w] += (d.speed.z - self.along_z[i + w]) * part;
            }
            if hard > 1.5 {
                self.foam[i] = (self.foam[i] + (left / area * 8.0).min(0.25)).min(1.0);
            }
            false
        });
        all.append(&mut self.flying);
        all.append(&mut thrown);
        self.flying = all;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn water_falls_in_an_arc_and_none_is_lost() {
        let mut g = WaterGrid::new([0.0, 0.0], [8.0, 3.0], 2400.0, 0.0);
        // A tank on a cliff, 2 m above the floor, with an open side.
        let land = |g: &mut WaterGrid, floor: f32| {
            for i in 0..g.ground.len() {
                let x = g.middle(i % g.size[0], 0)[0];
                g.set_ground(i, if x < 0.3 { 4.0 } else if x < 3.0 { 2.0 } else { floor });
            }
        };
        land(&mut g, 4.0);
        g.fill([1.0, 1.0], 2.6);
        land(&mut g, 0.0);
        let before = g.volume();
        let (mut lands, mut far) = (None, 0.0f32);
        for tick in 0..240 {
            g.step(1.0 / 60.0, 9.81);
            if g.flying.iter().all(|d| d.age < 0.1) {
                continue;
            }
            let wet = (0..g.depth.len()).filter(|i| g.depth[*i] > FILM && g.ground[*i] == 0.0).map(|i| g.middle(i % g.size[0], 0)[0]);
            let wet: Vec<f32> = wet.collect();
            if lands.is_none() && !wet.is_empty() {
                lands = Some(tick);
                far = wet.iter().fold(0.0f32, |a, b| a.max(*b)) - 3.0;
            }
        }
        // 2 m take 0.64 s, and in that time it gets on.
        assert!(lands.is_some_and(|t| (32..60).contains(&t)), "{lands:?}");
        assert!((0.3..2.5).contains(&far), "{far}");
        assert!((g.volume() - before).abs() < before * 2e-3, "{} of {before}", g.volume());
        (0..2400).for_each(|_| g.step(1.0 / 60.0, 9.81));
        let flies: f32 = g.flying.iter().map(|d| d.volume).sum();
        assert!(flies < 0.02 && (g.volume() - before).abs() < before * 4e-3, "{} of {before}, {flies} fly", g.volume());
    }
}

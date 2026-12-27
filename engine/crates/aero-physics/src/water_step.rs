//! One tick of a water grid. All cells of a row are treated alike and without branches, so that the processor takes
//! eight of them at once.
use crate::water::{Surf, WaterGrid, FILM, GIVES, SQUEEZE};
use aero_math::exp;

/// Cells times steps that one tick may cost: about a millisecond.
const MOST_CELLS: usize = 150_000;
/// Cells that water crosses at most in one step.
const FASTEST: f32 = 0.85;

/// Whether any number fulfils it. Looks at many at once, and stops early only between those.
fn any(all: &[f32], is: impl Fn(f32) -> bool) -> bool {
    all.chunks(64).any(|c| c.iter().fold(false, |found, v| found | is(*v)))
}

/// What the water between two cells does in a tick.
#[derive(Clone, Copy)]
struct Flow {
    dt: f32,
    /// Speed for each metre that one stands higher.
    push: f32,
    keeps: f32,
    most: f32,
    edge: f32,
}

impl Flow {
    /// The new speed between two cells, from the depth of water and the height of ground of both, and from how much
    /// harder `a` is squeezed than `b`, in metres of water.
    #[inline(always)]
    fn speed(&self, old: f32, deep_a: f32, land_a: f32, deep_b: f32, land_b: f32, squeezed: f32) -> f32 {
        let (up_a, up_b) = (deep_a + land_a, deep_b + land_b);
        let (dry_a, dry_b) = (deep_a <= FILM, deep_b <= FILM);
        let is_shut = (dry_a & (up_b <= land_a)) | (dry_b & (up_a <= land_b)) | (dry_a & dry_b);
        // Over an edge only its own depth pushes water, not how far it will fall.
        let head_a = if land_b - up_a > self.edge { land_b } else { up_a };
        let head_b = if land_a - up_b > self.edge { land_a } else { up_b };
        // Thin water is held by the ground, and the more the faster it is.
        let thin = deep_a.max(deep_b);
        let holds = 1.0 / (1.0 + self.dt * (0.05 + 0.006 * old.abs()) / (thin + 0.02));
        let new = ((old - self.push * (head_b - head_a - squeezed)) * self.keeps * holds).max(-self.most).min(self.most);
        if is_shut { 0.0 } else { new }
    }
}

impl WaterGrid {
    /// How many small steps a tick needs, so that waves and floods get as far in it as they should. With only one, water
    /// of small cells would be too slow.
    fn steps_for(&self, tick: f32, gravity: f32) -> u32 {
        let deepest = self.depth.iter().fold(0.0f32, |a, b| a.max(*b));
        // The front of a broken dam runs twice as fast as waves do behind it.
        let wants = 2.0 * (gravity.max(0.1) * deepest).sqrt() * tick / (FASTEST * self.cell);
        let most = (MOST_CELLS / self.depth.len()).clamp(1, 8);
        (wants.ceil() as u32).clamp(1, most as u32)
    }

    pub fn step(&mut self, tick: f32, gravity: f32) {
        let [w, h] = self.size;
        let n = w * h;
        let [mut fx, mut fz, mut may, mut other] = std::mem::take(&mut self.spare);
        // One more column and row of nothing, so that no cell is special.
        fx.resize(n + 1, 0.0);
        fz.resize(n + w, 0.0);
        may.resize(n, 0.0);
        other.resize(n, 0.0);
        if self.has_lifts {
            self.spread_lifts(&mut other);
        }
        let has_surf = self.is_open && self.surf.high() > 0.0;
        self.is_still &= !has_surf;
        let is_same = self.lifts.chunks(64).zip(self.lifted.chunks(64)).all(|(a, b)| a.iter().zip(b).fold(true, |same, (a, b)| same & ((a - b).abs() < 2e-4)));
        if !(self.is_still && is_same) {
            self.steps = self.steps_for(tick, gravity);
            let dt = tick / self.steps as f32;
            for step in 0..self.steps {
                self.step_now = step;
                self.lift_all(dt);
                self.carry_speed(dt, &mut may, &mut other);
                self.speed_up(dt, gravity, &mut may, &mut other);
                self.move_all(dt, gravity, has_surf, [&mut fx, &mut fz, &mut may, &mut other]);
                self.surf.time += dt;
                self.smooth(0.012 / self.steps as f32, &mut other);
            }
            self.slam(tick);
            self.fly(tick, gravity);
            self.carry_foam(tick, &mut other);
            let moves = |v: &[f32]| any(v, |v| v.abs() > 5e-4);
            self.is_still = is_same && self.flying.is_empty() && !(moves(&self.along_x) || moves(&self.along_z) || any(&self.foam, |f| f > 0.01));
            if self.is_still {
                [&mut self.along_x, &mut self.along_z, &mut self.rise, &mut self.foam].into_iter().for_each(|v| v.fill(0.0));
            }
        }
        if self.has_lifts {
            self.lifts.fill(0.0);
            self.has_lifts = false;
        }
        self.spare = [fx, fz, may, other];
    }

    /// What bodies push away is on top of the water around them, and flows off from there. It comes a little later and
    /// wider than the body, or what floats would bounce on a hump of its own.
    fn spread_lifts(&mut self, wide: &mut [f32]) {
        let [w, h] = self.size;
        for (from, to) in self.lifts.chunks_exact(w).zip(wide.chunks_exact_mut(w)) {
            to[0] = (3.0 * from[0] + from[1]) * 0.25;
            for (t, l) in to[1..w - 1].iter_mut().zip(from.windows(3)) {
                *t = (l[0] + 2.0 * l[1] + l[2]) * 0.25;
            }
            to[w - 1] = from[w - 1];
        }
        for (z, to) in self.lifts.chunks_exact_mut(w).enumerate() {
            let row = |z: usize| &wide[z * w..(z + 1) * w];
            let (a, b) = (row(z.max(1) - 1), row(z));
            if z + 1 == h {
                to.copy_from_slice(b);
                continue;
            }
            for (((t, a), b), c) in to.iter_mut().zip(a).zip(b).zip(row(z + 1)) {
                *t = (a + 2.0 * b + c) * 0.25;
            }
        }
    }

    /// The water follows what bodies push away.
    fn lift_all(&mut self, dt: f32) {
        let (soon, cell) = (1.0 - exp(-dt * 20.0), self.cell);
        for ((depth, lifted), lift) in self.depth.iter_mut().zip(&mut self.lifted).zip(&self.lifts) {
            let off = lift - *lifted;
            let change = (if off.abs() < 1e-5 { off } else { off * soon }).max(-0.5 * *depth).min(cell);
            let is_wet = *depth > FILM;
            *depth += if is_wet { change } else { 0.0 };
            *lifted = if is_wet { *lifted + change } else { 0.0 };
        }
    }

    /// Water that moves takes its speed along: that is what makes a flood rush on, and a stream shoot out into a pond.
    fn carry_speed(&mut self, dt: f32, new_x: &mut Vec<f32>, new_z: &mut Vec<f32>) {
        if !any(&self.along_x, |v| v.abs() > 0.05) && !any(&self.along_z, |v| v.abs() > 0.05) {
            return;
        }
        let [w, h] = self.size;
        let k = dt / self.cell;
        // How much a side changes when what is behind it moves up. Sides that are shut have nothing to give.
        let change = |own: f32, behind: f32, ahead: f32, speed: f32| {
            let from = if speed > 0.0 { behind } else { ahead };
            if from == 0.0 { 0.0 } else { (from - own) * (speed.abs() * k).min(0.45) }
        };
        // At the front of a flood, land that was dry gets the speed of what comes. Walls stop it again in `speed_up`.
        let comes = |a: f32, b: f32, deep_a: f32, deep_b: f32| (if deep_b <= FILM { a.max(0.0) } else { 0.0 }) + if deep_a <= FILM { b.min(0.0) } else { 0.0 };
        new_x.copy_from_slice(&self.along_x);
        new_z.copy_from_slice(&self.along_z);
        let m = w - 2;
        for z in 1..h - 1 {
            let i = z * w + 1;
            let (ax, az) = (&self.along_x, &self.along_z);
            // The four sides of the other direction around each, and the neighbours of its own.
            let (own, left, right, up, down) = (&ax[i..][..m], &ax[i - 1..][..m], &ax[i + 1..][..m], &ax[i - w..][..m], &ax[i + w..][..m]);
            let (da, db) = (&self.depth[i - 1..][..m], &self.depth[i..][..m]);
            let (za, zb, zc, zd) = (&az[i - 1..][..m], &az[i..][..m], &az[i - 1 + w..][..m], &az[i + w..][..m]);
            for (x, to) in new_x[i..][..m].iter_mut().enumerate() {
                let (u, v) = (own[x], 0.25 * (za[x] + zb[x] + zc[x] + zd[x]));
                *to = u + if u == 0.0 { comes(left[x], right[x], da[x], db[x]) } else { change(u, left[x], right[x], u) + change(u, up[x], down[x], v) };
            }
            let (own, left, right, up, down) = (&az[i..][..m], &az[i - 1..][..m], &az[i + 1..][..m], &az[i - w..][..m], &az[i + w..][..m]);
            let da = &self.depth[i - w..][..m];
            let (xa, xb, xc, xd) = (&ax[i - w..][..m], &ax[i..][..m], &ax[i - w + 1..][..m], &ax[i + 1..][..m]);
            for (x, to) in new_z[i..][..m].iter_mut().enumerate() {
                let (v, u) = (own[x], 0.25 * (xa[x] + xb[x] + xc[x] + xd[x]));
                *to = v + if v == 0.0 { comes(up[x], down[x], da[x], db[x]) } else { change(v, left[x], right[x], u) + change(v, up[x], down[x], v) };
            }
        }
        // The same for the cells along the four sides, where neighbours are missing.
        let (ax, az, deep) = (&self.along_x, &self.along_z, &self.depth);
        let at = |v: &[f32], x: usize, z: usize| if x < w && z < h { v[x + z * w] } else { 0.0 };
        let mut one = |x: usize, z: usize| {
            let i = x + z * w;
            if x > 0 {
                let (u, v) = (ax[i], 0.25 * (az[i - 1] + az[i] + at(az, x - 1, z + 1) + at(az, x, z + 1)));
                let (left, right) = (ax[i - 1], at(ax, x + 1, z));
                let (up, down) = (if z > 0 { ax[i - w] } else { 0.0 }, at(ax, x, z + 1));
                new_x[i] = u + if u == 0.0 { comes(left, right, deep[i - 1], deep[i]) } else { change(u, left, right, u) + change(u, up, down, v) };
            }
            if z > 0 {
                let (v, u) = (az[i], 0.25 * (ax[i - w] + ax[i] + at(ax, x + 1, z - 1) + at(ax, x + 1, z)));
                let (up, down) = (az[i - w], at(az, x, z + 1));
                let (left, right) = (if x > 0 { az[i - 1] } else { 0.0 }, at(az, x + 1, z));
                new_z[i] = v + if v == 0.0 { comes(up, down, deep[i - w], deep[i]) } else { change(v, left, right, u) + change(v, up, down, v) };
            }
        };
        for x in 0..w {
            one(x, 0);
            one(x, h - 1);
        }
        for z in 1..h - 1 {
            one(0, z);
            one(w - 1, z);
        }
        std::mem::swap(&mut self.along_x, new_x);
        std::mem::swap(&mut self.along_z, new_z);
    }

    fn speed_up(&mut self, dt: f32, gravity: f32, by_x: &mut [f32], by_z: &mut [f32]) {
        let [w, h] = self.size;
        // Where water runs into water it is squeezed and pushes back. Without that, cells at the front of a wave would
        // swing against each other.
        let heavy = 1.0 / gravity.max(0.1);
        let squeeze = |more: f32, deep: f32| {
            let in_by = (-more).max(0.0);
            (in_by * in_by + 0.4 * in_by * (gravity * deep).max(0.0).sqrt()) * heavy
        };
        for z in 0..h {
            let row = z * w..(z + 1) * w;
            let (x, deep) = (&self.along_x[row.clone()], &self.depth[row.clone()]);
            for ((q, x), d) in by_x[row.clone()].iter_mut().zip(x.windows(2)).zip(deep) {
                *q = squeeze(x[1] - x[0], *d);
            }
            by_x[row.end - 1] = squeeze(-x[w - 1], deep[w - 1]);
            if z + 1 < h {
                for (((q, a), b), d) in by_z[row.clone()].iter_mut().zip(&self.along_z[row.clone()]).zip(&self.along_z[row.end..]).zip(deep) {
                    *q = squeeze(b - a, *d);
                }
            } else {
                for ((q, a), d) in by_z[row.clone()].iter_mut().zip(&self.along_z[row]).zip(deep) {
                    *q = squeeze(-a, *d);
                }
            }
        }
        let k = dt / self.cell;
        let flow = Flow { dt, push: gravity * k, keeps: exp(-0.06 * dt), most: FASTEST / k, edge: self.edge() };
        for z in 0..h {
            let row = z * w..(z + 1) * w;
            let (deep, land) = (&self.depth[row.clone()], &self.ground[row.clone()]);
            let speeds = &mut self.along_x[row.clone()][1..];
            let squeezed = &by_x[row.clone()];
            for ((((s, da), la), (db, lb)), q) in speeds.iter_mut().zip(deep).zip(land).zip(deep[1..].iter().zip(&land[1..])).zip(squeezed.windows(2)) {
                *s = flow.speed(*s, *da, *la, *db, *lb, q[0] - q[1]);
            }
            if z > 0 {
                let (deep_a, land_a) = (&self.depth[row.start - w..row.start], &self.ground[row.start - w..row.start]);
                let squeezed = by_z[row.start - w..row.start].iter().zip(&by_z[row.clone()]);
                for ((((s, da), la), (db, lb)), (qa, qb)) in self.along_z[row].iter_mut().zip(deep_a).zip(land_a).zip(deep.iter().zip(land)).zip(squeezed) {
                    *s = flow.speed(*s, *da, *la, *db, *lb, qa - qb);
                }
            }
        }
        // Under a hull water has less room, and gets slower.
        if any(&self.lifted, |l| l > 1e-3) {
            let (squeeze, full) = (dt * SQUEEZE, 1.0 / (GIVES * self.cell));
            for ((x, z), lifted) in self.along_x.iter_mut().zip(&mut self.along_z).zip(&self.lifted) {
                let k = if *lifted > 1e-3 { 1.0 / (1.0 + squeeze * (lifted * full).min(1.0)) } else { 1.0 };
                *x *= k;
                *z *= k;
            }
        }
    }

    /// Water goes from cell to cell, over edges into the air, and gets white.
    fn move_all(&mut self, dt: f32, gravity: f32, has_surf: bool, spare: [&mut Vec<f32>; 4]) {
        let [w, h] = self.size;
        let (n, k) = (w * h, dt / self.cell);
        let [fx, fz, may, change] = spare;
        // What goes through each side, from the depth that it comes from. Deep water has waves that are too fast for the
        // cells, so they are slowed down.
        let most_deep = (0.5 / k) * (0.5 / k) / gravity.max(0.1);
        for ((to, speeds), deep) in fx[..n].chunks_exact_mut(w).zip(self.along_x.chunks_exact(w)).zip(self.depth.chunks_exact(w)) {
            to[0] = 0.0;
            for (((f, s), a), b) in to[1..].iter_mut().zip(&speeds[1..]).zip(deep).zip(&deep[1..]) {
                *f = s * (if *s > 0.0 { *a } else { *b }).min(most_deep);
            }
        }
        for (((f, s), a), b) in fz[w..n].iter_mut().zip(&self.along_z[w..]).zip(&self.depth).zip(&self.depth[w..]) {
            *f = s * (if *s > 0.0 { *a } else { *b }).min(most_deep);
        }
        // No cell gives more than it has: first how much would leave, then how much may.
        for ((((may, d), xs), za), zb) in may.iter_mut().zip(&self.depth).zip(fx.windows(2)).zip(&fz[..n]).zip(&fz[w..]) {
            let leaves = ((-xs[0]).max(0.0) + (-za).max(0.0) + xs[1].max(0.0) + zb.max(0.0)) * k;
            *may = if leaves > *d { d / leaves } else { 1.0 };
        }
        for (f, may) in fx[1..n].iter_mut().zip(may.windows(2)) {
            *f *= k * if *f > 0.0 { may[0] } else { may[1] };
        }
        for ((f, a), b) in fz[w..n].iter_mut().zip(&*may).zip(&may[w..]) {
            *f *= k * if *f > 0.0 { *a } else { *b };
        }
        let gone = self.leave_edges(fx, fz);
        for (((c, xs), za), zb) in change.iter_mut().zip(fx.windows(2)).zip(&fz[..n]).zip(&fz[w..]) {
            *c = xs[0] - xs[1] + za - zb;
        }
        gone.into_iter().for_each(|(i, metres)| change[i] -= metres);

        // Which cells were dry, for waves that run up a beach.
        if has_surf {
            for (was, d) in may.iter_mut().zip(&self.depth) {
                *was = if *d <= FILM { 1.0 } else { 0.0 };
            }
        }
        let often = 1.0 / dt;
        for ((d, r), c) in self.depth.iter_mut().zip(&mut self.rise).zip(&*change) {
            *d = (*d + c).max(0.0);
            *r = c * often;
        }
        if self.is_open {
            let back = 1.0 - exp(-dt * 6.0);
            let sides = (0..w).flat_map(|x| [(x, 0), (x, h - 1)]).chain((1..h - 1).flat_map(|z| [(0, z), (w - 1, z)]));
            for (x, z) in sides {
                let i = x + z * w;
                let wave = if has_surf { self.surf_at(x, z, gravity) } else { 0.0 };
                let goal = if self.rest[i] > FILM { (self.rest[i] + wave).max(0.0) } else { 0.0 };
                self.depth[i] += (goal - self.depth[i]) * if wave != 0.0 { 0.5 } else { back };
            }
        }
        if has_surf {
            self.break_waves(dt, may);
        }
        let dries = exp(-dt / 14.0);
        let speeds = self.along_x.iter().zip(&self.along_z);
        for ((((foam, wet), d), rise), (x, z)) in self.foam.iter_mut().zip(&mut self.wet).zip(&self.depth).zip(&self.rise).zip(speeds) {
            let is_wet = *d > FILM;
            // What churns gets white all over, and what only runs fast has streaks. Bubbles soon leave thin water.
            let churns = ((rise.abs() - 1.3) * 1.2).max(0.0).min(20.0);
            let runs = ((x.abs() + z.abs() - 1.4) * 0.3).max(0.0).min(0.5);
            let fades = if *d < 0.2 { 1.7 } else { 0.8 };
            let new = *foam + (churns * 1.5 + (runs - *foam).max(0.0) * 3.0 - *foam * fades) * dt;
            *foam = if is_wet { new.max(0.0).min(1.0) } else { 0.0 };
            *wet = if is_wet { 1.0 } else { *wet * dries };
        }
    }

    /// Takes what goes over an edge out of the sides that it went through, and says how much each cell lost to the air.
    fn leave_edges(&mut self, fx: &mut [f32], fz: &mut [f32]) -> Vec<(usize, f32)> {
        let [w, h] = self.size;
        let edge = self.edge();
        let mut gone = Vec::new();
        for z in 0..h {
            let row = z * w;
            for (is_x, back) in [(true, 1), (false, w)] {
                if !is_x && z == 0 {
                    continue;
                }
                let first = if is_x { row + 1 } else { row };
                let (a, b) = (first - back..row + w - back, first..row + w);
                let lands = self.ground[a.clone()].iter().zip(&self.ground[b.clone()]);
                let deeps = self.depth[a].iter().zip(&self.depth[b.clone()]);
                let has_edge = lands.zip(deeps).fold(false, |has, ((la, lb), (da, db))| has | (la - lb - db > edge) | (lb - la - da > edge));
                if !has_edge {
                    continue;
                }
                for i in b {
                    let through = if is_x { fx[i] } else { fz[i] };
                    let (from, to) = if through > 0.0 { (i - back, i) } else { (i, i - back) };
                    if through == 0.0 || !self.is_edge(from, to) {
                        continue;
                    }
                    if let Some(metres) = self.falls(from, to, through.abs()) {
                        gone.push((from, metres));
                        *(if is_x { &mut fx[i] } else { &mut fz[i] }) = 0.0;
                    }
                }
            }
        }
        gone
    }

    /// The front of a wave that is steep enough breaks, and what runs up the sand is white in front.
    fn break_waves(&mut self, dt: f32, was_dry: &[f32]) {
        let [w, h] = self.size;
        for z in 0..h {
            for x in 0..w {
                let i = x + z * w;
                if !(self.rise[i] > 0.12 && self.depth[i] < 1.6 && self.depth[i] > FILM) {
                    continue;
                }
                let up = |j: usize| if self.depth[j] > FILM { self.ground[j] + self.depth[j] } else { self.ground[i] + self.depth[i] };
                let (l, r) = (if x > 0 { i - 1 } else { i }, if x + 1 < w { i + 1 } else { i });
                let (n, s) = (if z > 0 { i - w } else { i }, if z + 1 < h { i + w } else { i });
                let (sx, sz) = (up(r) - up(l), up(s) - up(n));
                let steep = (sx * sx + sz * sz).sqrt() / (2.0 * self.cell);
                let breaks = ((steep - 0.12) * 8.0).clamp(0.0, 1.0);
                self.foam[i] += (breaks - self.foam[i]).max(0.0) * (12.0 * dt).min(1.0);
                if was_dry[i] > 0.0 {
                    let speed = self.along_x[i].abs() + self.along_z[i].abs();
                    self.foam[i] = self.foam[i].max((speed * 0.9).min(0.9));
                }
            }
        }
    }

    /// The height of incoming waves at a cell of the side. Nothing where they go out.
    fn surf_at(&self, x: usize, z: usize, gravity: f32) -> f32 {
        let high = self.surf.high();
        let [wx, wz] = self.surf.way.map(|v| v / high.max(1e-6));
        let [w, h] = self.size;
        let comes_in = (x == 0 && wx > 0.2) || (x + 1 == w && wx < -0.2) || (z == 0 && wz > 0.2) || (z + 1 == h && wz < -0.2);
        if !comes_in {
            return 0.0;
        }
        let fast = (gravity.max(0.1) * self.rest[self.at(x, z)].max(0.3)).sqrt();
        let (px, pz) = (x as f32 * self.cell, z as f32 * self.cell);
        high * Surf::at(&self.surf, px * wx + pz * wz, px * -wz + pz * wx, fast)
    }

    /// White water goes with the water.
    fn carry_foam(&mut self, dt: f32, new: &mut Vec<f32>) {
        if !any(&self.foam, |f| f > 0.02) {
            return;
        }
        let [w, h] = self.size;
        let half = 0.5 * dt / self.cell;
        new.copy_from_slice(&self.foam);
        for z in 1..h - 1 {
            let i = z * w;
            let to = &mut new[i + 1..i + w - 1];
            let m = to.len();
            let (row, up, down) = (&self.foam[i..i + w], &self.foam[i - w + 1..][..m], &self.foam[i + w + 1..][..m]);
            let (own, left, right) = (&row[1..][..m], &row[..m], &row[2..][..m]);
            let deep = &self.depth[i + 1..][..m];
            let (xa, xb) = (&self.along_x[i + 1..][..m], &self.along_x[i + 2..][..m]);
            let (za, zb) = (&self.along_z[i + 1..][..m], &self.along_z[i + w + 1..][..m]);
            for x in 0..m {
                let (u, v) = ((xa[x] + xb[x]) * half, (za[x] + zb[x]) * half);
                let stays = (deep[x] <= FILM) | (u.abs() + v.abs() < 1e-3);
                // From where it comes. The smaller step of the two cells keeps it from going through land.
                let (a, b) = (if u > 0.0 { left[x] } else { right[x] }, if v > 0.0 { up[x] } else { down[x] });
                let (u, v) = (u.abs().min(0.5), v.abs().min(0.5));
                let moved = own[x] * (1.0 - u - v) + a * u + b * v;
                to[x] = if stays { own[x] } else { moved };
            }
        }
        std::mem::swap(&mut self.foam, new);
    }

    /// Takes the smallest waves away, which are only mistakes of the grid.
    fn smooth(&mut self, part: f32, new: &mut Vec<f32>) {
        let [w, h] = self.size;
        for z in 1..h - 1 {
            let (before, rest) = self.along_x[(z - 1) * w..(z + 2) * w].split_at_mut(w);
            let (own, after) = rest.split_at_mut(w);
            for ((o, a), b) in own[1..].iter_mut().zip(&before[1..]).zip(&after[1..]) {
                *o += (a + b - 2.0 * *o) * part;
            }
        }
        new.copy_from_slice(&self.along_z);
        for (to, from) in new.chunks_exact_mut(w).zip(self.along_z.chunks_exact(w)).skip(1) {
            for (t, s) in to[1..w - 1].iter_mut().zip(from.windows(3)) {
                *t = s[1] + (s[0] + s[2] - 2.0 * s[1]) * part;
            }
        }
        std::mem::swap(&mut self.along_z, new);
    }
}

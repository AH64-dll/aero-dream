//! Which bonds of a standing thing can't carry what hangs on them.
//!
//! Each cell can move and turn a little, and each bond is a short beam between two of them. The forces that keep everything
//! at rest follow from one large system of equations, which conjugate gradients solve. The last answer is a good start for the next
//! one, so after a break only little work is left, and it is spread over several steps.
use crate::pieces::Pattern;
use aero_math::Vec3;

/// A place and a turn, or a force and a torque.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Six(pub Vec3, pub Vec3);

impl Six {
    fn dot(self, o: Six) -> f32 {
        self.0.dot(o.0) + self.1.dot(o.1)
    }
    fn plus(self, o: Six, k: f32) -> Six {
        Six(self.0 + o.0 * k, self.1 + o.1 * k)
    }
}

/// What to know about a bond in each round.
#[derive(Clone, Copy)]
struct Beam {
    a: u32,
    b: u32,
    from_a: Vec3,
    from_b: Vec3,
    normal: Vec3,
    pull: f32,
    slide: f32,
    turn: f32,
}

#[derive(Clone, Default, Debug)]
pub struct Stress {
    /// How far each cell has moved.
    pub moved: Vec<Six>,
    /// Per-bond normalized stress ratio (`>= 1.0` means exceeding bond strength).
    pub bond_stress: Vec<f32>,
    /// Nothing is left to do until something changes.
    pub is_calm: bool,
    /// Where the search is going, and what is left to balance. Empty after a change.
    pub way: Vec<Six>,
    pub left: Vec<Six>,
}

/// Slides are softer than pulls.
const SLIDES: f32 = 0.4;
/// Below this part of the load, what is missing no longer matters.
const EXACT: f32 = 0.02;

fn force(beam: &Beam, moved: &[Six]) -> (Vec3, Vec3) {
    let (a, b) = (moved[beam.a as usize], moved[beam.b as usize]);
    let gap = b.0 + b.1.cross(beam.from_b) - a.0 - a.1.cross(beam.from_a);
    let along = beam.normal * gap.dot(beam.normal);
    (along * beam.pull + (gap - along) * beam.slide, (b.1 - a.1) * beam.turn)
}

impl Stress {
    pub fn wake(&mut self) {
        self.is_calm = false;
        self.way.clear();
        self.left.clear();
    }

    /// Goes on for up to `rounds`. Gives the bonds that break now, the most strained first.
    ///
    /// `stands` says which cells are part of this, `held` which of them can't move, `load` is the weight of each cell in newtons, and
    /// `strength` what a whole bond holds, in pascals.
    pub fn step(&mut self, p: &Pattern, stands: &[bool], held: &[bool], health: &[f32], load: &[Vec3], strength: f32, rounds: usize) -> Vec<u32> {
        let count = p.cells.len();
        self.moved.resize(count, Six::default());
        self.bond_stress.resize(p.bonds.len(), 0.0);
        let free = |i: u32| stands[i as usize] && !held[i as usize];
        let mut beams = Vec::with_capacity(p.bonds.len());
        let mut numbers = Vec::with_capacity(p.bonds.len());
        let mut own = vec![(0.0f32, 0.0f32); count];
        for (i, b) in p.bonds.iter().enumerate() {
            if health[i] <= 0.0 || !stands[b.a as usize] || !stands[b.b as usize] || !(free(b.a) || free(b.b)) {
                continue;
            }
            let (from_a, from_b) = (b.at - p.cells[b.a as usize].at, b.at - p.cells[b.b as usize].at);
            let long = (from_a - from_b).length().max(1e-3);
            let pull = b.area / long;
            let turn = b.area * b.area / (12.0 * long);
            beams.push(Beam { a: b.a, b: b.b, from_a, from_b, normal: b.normal, pull, slide: pull * SLIDES, turn });
            numbers.push(i as u32);
            for (cell, arm) in [(b.a, from_a), (b.b, from_b)] {
                own[cell as usize].0 += pull;
                own[cell as usize].1 += turn + pull * arm.length_squared();
            }
        }
        if beams.is_empty() {
            self.is_calm = true;
            return Vec::new();
        }
        for i in 0..count {
            if !free(i as u32) || own[i].0 <= 0.0 {
                self.moved[i] = Six::default();
            }
        }
        // What each cell still lacks to be at rest.
        let apply = |x: &[Six], out: &mut [Six]| {
            out.iter_mut().for_each(|o| *o = Six::default());
            for beam in &beams {
                let (f, t) = force(beam, x);
                let (a, b) = (beam.a as usize, beam.b as usize);
                out[a].0 -= f;
                out[a].1 -= beam.from_a.cross(f) + t;
                out[b].0 += f;
                out[b].1 += beam.from_b.cross(f) + t;
            }
            for i in 0..count {
                if !free(i as u32) {
                    out[i] = Six::default();
                }
            }
        };
        let ease = |i: usize, r: Six| if own[i].0 > 0.0 { Six(r.0 / own[i].0, r.1 / own[i].1.max(1e-12)) } else { Six::default() };
        let mut image = vec![Six::default(); count];
        let total: f32 = (0..count).filter(|i| free(*i as u32)).map(|i| load[i].length_squared()).sum::<f32>().max(1e-12);
        if self.way.len() != count || self.left.len() != count {
            apply(&self.moved, &mut image);
            self.left = (0..count).map(|i| if free(i as u32) { Six(load[i] - image[i].0, -image[i].1) } else { Six::default() }).collect();
            self.way = (0..count).map(|i| ease(i, self.left[i])).collect();
        }
        let (way, left) = (&mut self.way, &mut self.left);
        let mut energy: f32 = (0..count).map(|i| left[i].dot(ease(i, left[i]))).sum();
        let mut error = 1.0f32;
        for _ in 0..rounds {
            error = (left.iter().map(|r| r.0.length_squared()).sum::<f32>() / total).sqrt();
            if error < EXACT || energy <= 0.0 {
                break;
            }
            apply(way, &mut image);
            let bends: f32 = way.iter().zip(&image).map(|(w, i)| w.dot(*i)).sum();
            if bends <= 0.0 || !bends.is_finite() {
                break;
            }
            let step = energy / bends;
            let mut next = 0.0;
            for i in 0..count {
                self.moved[i] = self.moved[i].plus(way[i], step);
                left[i] = left[i].plus(image[i], -step);
                next += left[i].dot(ease(i, left[i]));
            }
            let keep = next / energy;
            for i in 0..count {
                way[i] = ease(i, left[i]).plus(way[i], keep);
            }
            energy = next;
        }
        if !self.moved.iter().all(|m| m.0.is_finite() && m.1.is_finite()) {
            self.moved.iter_mut().for_each(|m| *m = Six::default());
        }
        // Halfway to the answer, some bonds may seem to carry more than they will.
        if error > EXACT * 3.0 {
            return Vec::new();
        }
        let mut over: Vec<(f32, u32)> = Vec::new();
        self.bond_stress.fill(0.0);
        for (beam, i) in beams.iter().zip(&numbers) {
            let area = p.bonds[*i as usize].area;
            let (f, t) = force(beam, &self.moved);
            let along = f.dot(beam.normal);
            // The edge of a bent square is strained the most.
            let bend = t.length() * 6.0 / (area * area.sqrt());
            let pull = along / area + bend;
            let press = (bend - along / area) * 0.1;
            let slide = (f - beam.normal * along).length() / area * 0.7;
            let part = pull.max(press).max(slide) / (strength * health[*i as usize]).max(1.0);
            self.bond_stress[*i as usize] = part.max(0.0);
            if part > 1.0 {
                over.push((part, *i));
            }
        }
        if over.is_empty() {
            self.is_calm = true;
            return Vec::new();
        }
        over.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        self.wake();
        // When the worst ones go, others may be relieved or not.
        let least = over[0].0 * 0.7;
        over.iter().filter(|o| o.0 >= least).map(|o| o.1).collect()
    }
}

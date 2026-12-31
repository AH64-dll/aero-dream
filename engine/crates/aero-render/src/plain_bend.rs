//! Bones and weights on the processor, for the plain way of drawing. Matches `bend.comp.glsl`.
use crate::mesh::{Mesh, Stock};
use crate::plain_mesh::{Lean, LANES};
use crate::plain_work::{Moved, Shape};
use crate::pose::Pose;
use aero_assets::NONE_U32;
use aero_math::{Mat4, Quat, Vec3, Vec4};
use crate::camera::Sight;
use crate::paint_light::each_of;
use crate::wide::Wide;
use aero_jobs::Pool;
use std::rc::Rc;
use std::sync::Arc;

/// A bone that only turns and shifts, as two numbers of four parts each. Between two of these, joints keep their width.
#[derive(Clone, Copy, Default)]
struct Dual {
    turn: Vec4,
    shift: Vec4,
}

fn dual(m: &Mat4) -> Option<Dual> {
    let scale = [m.x, m.y, m.z].map(|a| a.xyz().length());
    if scale.iter().any(|s| (s - 1.0).abs() > 1e-3) {
        return None;
    }
    let q = Quat::from_mat3(aero_math::Mat3 { x: m.x.xyz(), y: m.y.xyz(), z: m.z.xyz() }).normalize();
    let (r, t) = (Vec4::new(q.x, q.y, q.z, q.w), m.w);
    let shift = Vec4::new(
        t.x * r.w + t.y * r.z - t.z * r.y,
        -t.x * r.z + t.y * r.w + t.z * r.x,
        t.x * r.y - t.y * r.x + t.z * r.w,
        -t.x * r.x - t.y * r.y - t.z * r.z,
    );
    Some(Dual { turn: r, shift: shift * 0.5 })
}

#[cfg(test)]
fn turned(q: Vec4, v: Vec3) -> Vec3 {
    let axis = q.xyz();
    v + axis.cross(axis.cross(v) + v * q.w) * 2.0
}

/// How far weights move a vertex and its normal.
fn mixed(stock: &Stock, mesh: &Mesh, weights: &[f32], count: usize) -> Vec<[Vec3; 2]> {
    let (m, part) = (&stock.model.cooked, &mesh.part);
    if weights.iter().all(|w| *w == 0.0) {
        return Vec::new();
    }
    let mut out = vec![[Vec3::ZERO; 2]; count];
    for (k, w) in weights.iter().enumerate().filter(|w| *w.1 != 0.0) {
        let morph = m.morphs()[part.morph_first as usize + k];
        for d in &m.morph_deltas()[morph.delta_first as usize..(morph.delta_first + morph.delta_count) as usize] {
            if let Some([place, normal]) = out.get_mut((d.vertex_id - part.vertex_first) as usize) {
                *place += Vec3::from_array(d.dpos) * *w;
                *normal += Vec3::from_array(d.dnorm) * *w;
            }
        }
    }
    out
}

/// Vertices that one core turns in one go.
const SPAN: usize = 1024;
/// How far off a figure may be that only throws a shadow: 2.5 cm.
const UNSEEN: f32 = 0.025;
/// Farther than this behind the eye not even its shadow is seen.
const GONE: f32 = 80.0;

/// One mesh that waits to be turned.
struct Waits {
    shape: usize,
    lean: Arc<Lean>,
    count: usize,
    offsets: Vec<[Vec3; 2]>,
    /// Bones as eight numbers, or if one of them changes sizes as matrices, or none.
    duals: Vec<[f32; 8]>,
    palette: Vec<Mat4>,
    out: Moved,
}

/// All meshes that bones and weights move in one picture. They are turned together, so that all cores have work even if there
/// is one large figure.
#[derive(Default)]
pub(crate) struct Figures {
    waits: Vec<Waits>,
    /// Those of the pictures before, for their room.
    old: Vec<Rc<Moved>>,
    ends: Vec<[Vec3; 2]>,
}

impl Figures {
    /// Puts a mesh on the list. Gives what is drawn of it, whose vertices come with `turn`. `shape` is the number that it gets.
    #[allow(clippy::too_many_arguments)]
    pub fn add(&mut self, shape: usize, stock: &Stock, mesh: &Mesh, lean: &Arc<Lean>, pose: &Pose, matrix: &Mat4, sight: &Sight) -> Shape {
        let rig = &stock.model.rig;
        let mut palette = Vec::new();
        if mesh.part.skin_index == NONE_U32 || !rig.palette(&stock.model.cooked, &mesh.part, pose, &mut palette) {
            palette.clear();
        }
        let finest = lean.version(error(mesh.sphere, &palette, matrix, sight));
        let count = lean.versions.get(finest).map_or(0, |v| v.vertices as usize);
        let offsets = mixed(stock, mesh, rig.weights(&mesh.part, pose), count);
        let duals = palette.iter().map(|m| dual(m).map(|d| [d.turn.x, d.turn.y, d.turn.z, d.turn.w, d.shift.x, d.shift.y, d.shift.z, d.shift.w]));
        let duals = duals.collect::<Option<Vec<_>>>().unwrap_or_default();
        let mut out = match self.old.iter().position(|m| Rc::strong_count(m) == 1) {
            Some(i) => Rc::try_unwrap(self.old.swap_remove(i)).unwrap_or_default(),
            None => Moved::default(),
        };
        let room = count.next_multiple_of(LANES);
        out.at.iter_mut().chain(&mut out.normal).for_each(|v| v.resize(room, 0.0));
        self.waits.push(Waits { shape, lean: lean.clone(), count, offsets, duals, palette, out });
        Shape { lean: lean.clone(), moved: None, sphere: Vec4::ZERO, finest }
    }

    pub fn has_work(&self) -> bool {
        !self.waits.is_empty()
    }

    /// Turns all of them.
    pub fn turn(&mut self, pool: &Pool, shapes: &mut [Shape]) {
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for (i, w) in self.waits.iter().enumerate() {
            spans.extend((0..w.count).step_by(SPAN).map(|from| (i, from)));
        }
        self.ends.clear();
        self.ends.resize(spans.len(), [Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)]);
        // Where each mesh's six lists begin.
        let places: Vec<Lists> = self.waits.iter_mut().map(|w| {
            let [a, b, c] = &mut w.out.at;
            let [d, e, f] = &mut w.out.normal;
            Lists([a, b, c, d, e, f].map(|v| v.as_mut_ptr()))
        }).collect();
        let waits = &self.waits;
        pool.slices(&mut self.ends, 1, |first, ends| {
            for (k, end) in ends.iter_mut().enumerate() {
                let (i, from) = spans[first + k];
                let w = &waits[i];
                let to = (from + SPAN).min(w.count);
                let room = to.next_multiple_of(LANES) - from;
                // SAFETY: spans don't overlap, since SPAN is a multiple of LANES, and `add` made room up to the next one.
                let out = places[i].0.map(|at| unsafe { std::slice::from_raw_parts_mut(at.add(from), room) });
                *end = crate::wide::run(Turn { w, from, to, out });
            }
        });
        for (i, w) in self.waits.drain(..).enumerate() {
            let own = spans.iter().zip(&self.ends).filter(|(s, _)| s.0 == i).map(|(_, e)| *e);
            let sphere = own.reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1])]).map_or(Vec4::ZERO, |[least, most]| ((least + most) * 0.5).extend((most - least).length() * 0.5));
            let moved = Rc::new(w.out);
            if let Some(shape) = shapes.get_mut(w.shape) {
                (shape.moved, shape.sphere) = (Some(moved.clone()), sphere);
            }
            self.old.push(moved);
        }
        // Not more than a crowd needs.
        let most = 2 * places.len() + 8;
        if self.old.len() > most {
            self.old.drain(..self.old.len() - most);
        }
    }
}

struct Lists([*mut f32; 6]);
// SAFETY: `turn` gives each part of them to one thread.
unsafe impl Sync for Lists {}

/// How far off its vertices may be where it is now. Each bone carries the mesh's own sphere along, and no vertex is outside of
/// all of these, wherever a ragdoll or a clip took them.
fn error(sphere: Vec4, palette: &[Mat4], matrix: &Mat4, sight: &Sight) -> f32 {
    let size = |m: &Mat4| [m.x, m.y, m.z].iter().map(|a| a.xyz().length()).fold(0.0, f32::max);
    let all: Vec<Vec3> = if palette.is_empty() { vec![sphere.xyz()] } else { palette.iter().map(|m| m.point(sphere.xyz()).xyz()).collect() };
    let middle = all.iter().fold(Vec3::ZERO, |sum, p| sum + *p) * (1.0 / all.len() as f32);
    let grown = palette.iter().map(size).fold(if palette.is_empty() { 1.0 } else { 0.0 }, f32::max);
    let radius = (all.iter().map(|p| (*p - middle).length()).fold(0.0, f32::max) + sphere.w * grown) * size(matrix);
    let middle = matrix.point(middle).xyz();
    let far = (middle - sight.eye).length() - radius;
    let error = if sight.is_flat { 1.0 } else { far.max(sight.near) } / sight.detail * 0.7;
    if sight.planes.iter().all(|p| p.xyz().dot(middle) + p.w >= -radius) {
        error
    } else if far > GONE && !sight.is_flat {
        f32::MAX
    } else {
        error.max(UNSEEN)
    }
}

/// The vertices of one mesh from `from` to `to`.
struct Turn<'a> {
    w: &'a Waits,
    from: usize,
    to: usize,
    out: [&'a mut [f32]; 6],
}

impl crate::wide::Job for Turn<'_> {
    type Out = [Vec3; 2];

    #[inline(always)]
    fn run<W: Wide>(self) -> [Vec3; 2] {
        let Turn { w, from, to, mut out } = self;
        let lean = &*w.lean;
        let has_bones = !w.palette.is_empty() && lean.joints.len() >= to && lean.weights.len() >= to;
        let (mut least, mut most) = ([W::all(f32::MAX); 3], [W::all(f32::MIN); 3]);
        for first in (from..to).step_by(LANES) {
            let count = (to - first).min(LANES);
            // Lanes behind the last vertex do the last one again.
            let of = |list: &[Vec<f32>; 3], n: usize| std::array::from_fn::<f32, LANES, _>(|k| list[n][first + k.min(count - 1)]);
            let mut at: [[f32; LANES]; 3] = std::array::from_fn(|n| of(&lean.at, n));
            let mut normal: [[f32; LANES]; 3] = std::array::from_fn(|n| of(&lean.normal, n));
            if !w.offsets.is_empty() {
                for k in 0..LANES {
                    if let Some([a, n]) = w.offsets.get(first + k.min(count - 1)) {
                        (at[0][k], at[1][k], at[2][k]) = (at[0][k] + a.x, at[1][k] + a.y, at[2][k] + a.z);
                        (normal[0][k], normal[1][k], normal[2][k]) = (normal[0][k] + n.x, normal[1][k] + n.y, normal[2][k] + n.z);
                    }
                }
            }
            let (mut at, mut normal) = (at.map(W::from), normal.map(W::from));
            if has_bones && !w.duals.is_empty() {
                // The bones of each vertex mixed, then turned so that each list has one of the eight numbers.
                let mut parts = [[0.0; LANES]; 8];
                for k in 0..LANES {
                    let i = first + k.min(count - 1);
                    let (joints, weights) = (&lean.joints[i], &lean.weights[i]);
                    let bone = |n: usize| &w.duals[(joints[n] as usize).min(w.duals.len() - 1)];
                    let main = bone(0);
                    let mut sum = W::load(main) * W::all(weights[0]);
                    for n in 1..4 {
                        if weights[n] > 1e-6 {
                            let one = bone(n);
                            let is_other_way = main[0] * one[0] + main[1] * one[1] + main[2] * one[2] + main[3] * one[3] < 0.0;
                            sum = W::load(one).times_plus(W::all(if is_other_way { -weights[n] } else { weights[n] }), sum);
                        }
                    }
                    for (list, v) in parts.iter_mut().zip(sum.array()) {
                        list[k] = v;
                    }
                }
                let [x, y, z, r, a, b, c, d] = parts.map(W::from);
                let size = W::all(1.0) / (x * x + y * y + z * z + r * r).more(W::all(1e-12)).root();
                let [x, y, z, r, a, b, c, d] = [x, y, z, r, a, b, c, d].map(|v| v * size);
                let axis = [x, y, z];
                let cross = |p: [W; 3], q: [W; 3]| [p[1] * q[2] - p[2] * q[1], p[2] * q[0] - p[0] * q[2], p[0] * q[1] - p[1] * q[0]];
                let turned = |v: [W; 3]| {
                    let inner = cross(axis, v);
                    let more = cross(axis, each_of!(i => v[i].times_plus(r, inner[i])));
                    each_of!(i => v[i] + more[i] + more[i])
                };
                let (move_, side) = ([a, b, c], cross([a, b, c], axis));
                let shift = each_of!(i => {
                    let half = move_[i] * r - axis[i] * d - side[i];
                    half + half
                });
                let to = turned(at);
                (at, normal) = (each_of!(i => to[i] + shift[i]), turned(normal));
            } else if has_bones {
                let (mut to, mut way) = ([[0.0; LANES]; 3], [[0.0; LANES]; 3]);
                let (at_now, normal_now) = (at.map(W::array), normal.map(W::array));
                for k in 0..LANES {
                    let i = first + k.min(count - 1);
                    let (p, n) = (Vec3::new(at_now[0][k], at_now[1][k], at_now[2][k]), Vec3::new(normal_now[0][k], normal_now[1][k], normal_now[2][k]));
                    let (mut sum, mut turn) = (Vec3::ZERO, Vec3::ZERO);
                    for (joint, weight) in lean.joints[i].iter().zip(lean.weights[i]) {
                        let m = &w.palette[(*joint as usize).min(w.palette.len() - 1)];
                        sum += (m.x.xyz() * p.x + m.y.xyz() * p.y + m.z.xyz() * p.z + m.w.xyz()) * weight;
                        turn += (m.y.xyz().cross(m.z.xyz()) * n.x + m.z.xyz().cross(m.x.xyz()) * n.y + m.x.xyz().cross(m.y.xyz()) * n.z) * weight;
                    }
                    for (j, (s, t)) in sum.to_array().into_iter().zip(turn.to_array()).enumerate() {
                        (to[j][k], way[j][k]) = (s, t);
                    }
                }
                (at, normal) = (to.map(W::from), way.map(W::from));
            }
            let place = first - from..first - from + LANES;
            for (list, v) in out.iter_mut().zip(at.into_iter().chain(normal)) {
                v.store(&mut list[place.clone()]);
            }
            (least, most) = (each_of!(i => least[i].less(at[i])), each_of!(i => most[i].more(at[i])));
        }
        let ends = |v: [W; 3], pick: fn(f32, f32) -> f32| {
            let [x, y, z] = v.map(|v| v.array().into_iter().reduce(pick).unwrap_or(0.0));
            Vec3::new(x, y, z)
        };
        [ends(least, f32::min), ends(most, f32::max)]
    }
}

/// The four bones of a vertex, and how much each counts. Together they count once.
pub(crate) fn weights_of(all: &[u16; 4]) -> [f32; 4] {
    let sum = all.iter().map(|w| *w as f32).sum::<f32>();
    all.map(|w| w as f32 / sum.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A strip of 2,500 vertices on five bones.
    fn worm(bones: Vec<Mat4>) -> Waits {
        let count = 2500;
        let mut lean = Lean::default();
        let wave = |i: usize, n: usize| aero_math::sin(i as f32 * (0.37 + n as f32 * 0.21) + n as f32);
        for n in 0..3 {
            lean.at[n] = (0..count + 4).map(|i| wave(i, n) * 2.0).collect();
            lean.normal[n] = (0..count + 4).map(|i| wave(i, n + 3)).collect();
        }
        lean.joints = (0..count).map(|i| [i % 5, (i + 1) % 5, (i / 7) % 5, 0].map(|j| j as u16)).collect();
        lean.weights = (0..count).map(|i| weights_of(&[600, (i % 300) as u16, (i % 90) as u16, 0])).collect();
        let duals = bones.iter().map(|m| dual(m).map(|d| [d.turn.x, d.turn.y, d.turn.z, d.turn.w, d.shift.x, d.shift.y, d.shift.z, d.shift.w])).collect::<Option<Vec<_>>>().unwrap_or_default();
        let room = || std::array::from_fn(|_| vec![0.0; count.next_multiple_of(LANES)]);
        let offsets = (0..count).map(|i| [Vec3::new(wave(i, 1), 0.0, 0.1), Vec3::ZERO]).collect();
        Waits { shape: 0, lean: Arc::new(lean), count, offsets, duals, palette: bones, out: Moved { at: room(), normal: room() } }
    }

    /// The same, one vertex after the other, as `bend.comp.glsl` has it.
    fn slowly(w: &Waits, i: usize) -> [Vec3; 2] {
        let l = &w.lean;
        let at = Vec3::new(l.at[0][i], l.at[1][i], l.at[2][i]) + w.offsets[i][0];
        let normal = Vec3::new(l.normal[0][i], l.normal[1][i], l.normal[2][i]);
        let bones = l.joints[i].map(|j| j as usize);
        let first = dual(&w.palette[bones[0]]).unwrap();
        let mut sum = Dual::default();
        for (b, w_) in bones.iter().zip(l.weights[i]) {
            let one = dual(&w.palette[*b]).unwrap();
            let w_ = if first.turn.dot(one.turn) < 0.0 { -w_ } else { w_ };
            sum = Dual { turn: sum.turn + one.turn * w_, shift: sum.shift + one.shift * w_ };
        }
        let size = 1.0 / sum.turn.dot(sum.turn).sqrt();
        let (r, d) = (sum.turn * size, sum.shift * size);
        let shift = (r.xyz() * -d.w + d.xyz() * r.w - d.xyz().cross(r.xyz())) * 2.0;
        [turned(r, at) + shift, turned(r, normal)]
    }

    #[test]
    fn many_at_once_and_on_all_cores_are_the_same_as_one_by_one() {
        let bone = |i: i32, scale: f32| {
            let i = i as f32;
            aero_math::Affine { position: Vec3::new(i, -0.5 * i, 0.3), rotation: Quat::from_euler(0.4 * i, -1.1 * i, 0.3), scale: Vec3::splat(scale) }.matrix()
        };
        let still = Shape::still(&Arc::new(Lean::default()));
        for scale in [1.0, 1.0005] {
            let bones: Vec<Mat4> = (0..5).map(|i| bone(i, scale)).collect();
            let mut figures = Figures::default();
            figures.waits.push(worm(bones.clone()));
            let mut shapes = [still.clone()];
            figures.turn(&Pool::new(3), &mut shapes);
            let (w, moved) = (worm(bones), shapes[0].moved.clone().unwrap());
            for i in 0..w.count {
                let [at, normal] = slowly(&w, i);
                let got = |l: &[Vec<f32>; 3]| Vec3::new(l[0][i], l[1][i], l[2][i]);
                assert!((got(&moved.at) - at).length() < 1e-4 && (got(&moved.normal) - normal).length() < 1e-4, "{i}: {:?} {at:?}", got(&moved.at));
                assert!((at - shapes[0].sphere.xyz()).length() <= shapes[0].sphere.w + 1e-3);
            }
            // Its room is used again, once nobody draws it any more.
            assert!(figures.old.len() == 1 && Rc::strong_count(&figures.old[0]) == 3);
        }
        // Bones of other sizes go through matrices, and one that stands still changes nothing.
        let mut w = worm(vec![Mat4::IDENTITY; 5]);
        w.duals.clear();
        let mut figures = Figures::default();
        figures.waits.push(w);
        let mut shapes = [still];
        figures.turn(&Pool::new(1), &mut shapes);
        let (w, moved) = (worm(vec![Mat4::IDENTITY; 5]), shapes[0].moved.clone().unwrap());
        assert!((0..w.count).all(|i| (moved.at[2][i] - w.lean.at[2][i] - 0.1).abs() < 1e-5));
    }

    #[test]
    fn a_bone_that_only_turns_is_the_same_both_ways() {
        let q = Quat::from_euler(0.4, -1.1, 0.3);
        let m = aero_math::Affine { position: Vec3::new(1.0, -2.0, 0.5), rotation: q, scale: Vec3::ONE }.matrix();
        let d = dual(&m).unwrap();
        let p = Vec3::new(0.3, 0.7, -0.2);
        let shift = (d.turn.xyz() * -d.shift.w + d.shift.xyz() * d.turn.w - d.shift.xyz().cross(d.turn.xyz())) * 2.0;
        assert!((turned(d.turn, p) + shift - m.point(p).xyz()).length() < 1e-5);
        assert!(dual(&aero_math::Affine { scale: Vec3::splat(2.0), ..aero_math::Affine::IDENTITY }.matrix()).is_none());
        assert_eq!(weights_of(&[0; 4]), [0.0; 4]);
        assert!((weights_of(&[100, 100, 0, 200]).iter().sum::<f32>() - 1.0).abs() < 1e-6);
    }
}

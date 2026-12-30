//! Bones and weights on the processor, for the plain way of drawing. Matches `bend.comp.glsl`.
use crate::mesh::{Mesh, Stock};
use crate::plain_mesh::{Lean, LANES};
use crate::plain_work::{Moved, Shape};
use crate::pose::Pose;
use aero_assets::NONE_U32;
use aero_math::{Mat4, Quat, Vec3, Vec4};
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

/// The mesh as this pose has it: all vertices that a version no finer than `error` uses.
pub(crate) fn bend(stock: &Stock, mesh: &Mesh, lean: &Arc<Lean>, pose: &Pose, palette: &mut Vec<Mat4>, error: f32) -> Shape {
    let rig = &stock.model.rig;
    if mesh.part.skin_index == NONE_U32 || !rig.palette(&stock.model.cooked, &mesh.part, pose, palette) {
        palette.clear();
    }
    let finest = lean.version(error);
    let count = lean.versions.get(finest).map_or(0, |v| v.vertices as usize);
    let offsets = mixed(stock, mesh, rig.weights(&mesh.part, pose), count);
    let duals: Option<Vec<Dual>> = palette.iter().map(dual).collect();
    let room = count.next_multiple_of(LANES);
    let mut out = Moved { at: std::array::from_fn(|_| vec![0.0; room]), normal: std::array::from_fn(|_| vec![0.0; room]) };
    let (mut least, mut most) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
    for i in 0..count {
        let mut at = Vec3::new(lean.at[0][i], lean.at[1][i], lean.at[2][i]);
        let mut normal = Vec3::new(lean.normal[0][i], lean.normal[1][i], lean.normal[2][i]);
        if let Some([a, n]) = offsets.get(i) {
            at += *a;
            normal += *n;
        }
        if let (false, Some(joints), Some(weights)) = (palette.is_empty(), lean.joints.get(i), lean.weights.get(i)) {
            let bones = joints.map(|j| (j as usize).min(palette.len() - 1));
            (at, normal) = match &duals {
                Some(all) => {
                    let first = all[bones[0]];
                    let mut sum = Dual { turn: first.turn * weights[0], shift: first.shift * weights[0] };
                    for k in 1..4 {
                        if weights[k] > 1e-6 {
                            let one = all[bones[k]];
                            let w = if first.turn.dot(one.turn) < 0.0 { -weights[k] } else { weights[k] };
                            sum = Dual { turn: sum.turn + one.turn * w, shift: sum.shift + one.shift * w };
                        }
                    }
                    let size = 1.0 / sum.turn.dot(sum.turn).max(1e-12).sqrt();
                    let (r, d) = (sum.turn * size, sum.shift * size);
                    let shift = (r.xyz() * -d.w + d.xyz() * r.w - d.xyz().cross(r.xyz())) * 2.0;
                    (turned(r, at) + shift, turned(r, normal))
                }
                None => {
                    let (mut to, mut way) = (Vec3::ZERO, Vec3::ZERO);
                    for k in 0..4 {
                        let (m, w) = (&palette[bones[k]], weights[k]);
                        to += (m.x.xyz() * at.x + m.y.xyz() * at.y + m.z.xyz() * at.z + m.w.xyz()) * w;
                        way += (m.y.xyz().cross(m.z.xyz()) * normal.x + m.z.xyz().cross(m.x.xyz()) * normal.y + m.x.xyz().cross(m.y.xyz()) * normal.z) * w;
                    }
                    (to, way)
                }
            };
        }
        (least, most) = (least.min(at), most.max(at));
        for (n, (a, b)) in at.to_array().into_iter().zip(normal.to_array()).enumerate() {
            (out.at[n][i], out.normal[n][i]) = (a, b);
        }
    }
    let sphere = if count == 0 { Vec4::ZERO } else { ((least + most) * 0.5).extend((most - least).length() * 0.5) };
    Shape { lean: lean.clone(), moved: Some(Rc::new(out)), sphere, finest }
}

/// The four bones of a vertex, and how much each counts. Together they count once.
pub(crate) fn weights_of(all: &[u16; 4]) -> [f32; 4] {
    let sum = all.iter().map(|w| *w as f32).sum::<f32>();
    all.map(|w| w as f32 / sum.max(1.0))
}

#[cfg(test)]
mod tests {
    use super::*;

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

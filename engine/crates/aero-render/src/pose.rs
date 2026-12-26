//! Where the parts and bones of a model are at some time of its clips.
use crate::Result;
use aero_assets::{CookedModelData, CookedPart, NONE_U32};
use aero_math::{Affine, Mat4, Quat, Vec3};

/// The order in which nodes are worked out: parents first.
pub(crate) struct Rig {
    order: Vec<u32>,
    /// How many morph weights each node has, and where its own start.
    weights: Vec<(u32, u32)>,
    weight_count: u32,
}

#[derive(Default)]
pub(crate) struct Pose {
    local: Vec<Affine>,
    /// For each node, from the model.
    pub world: Vec<Mat4>,
    pub weights: Vec<f32>,
    values: Vec<f32>,
}

/// A clip and its time. Then maybe another that it takes over from, its time, and how far that is done.
#[derive(Clone, Copy)]
pub(crate) struct Playing {
    pub clip: usize,
    pub time: f32,
    pub before: Option<(usize, f32, f32)>,
}

fn turn(v: &[f32]) -> Quat {
    Quat::new(v[0], v[1], v[2], v[3])
}

impl Rig {
    pub fn new(m: &CookedModelData) -> Result<Rig> {
        let nodes = m.nodes();
        let mut order: Vec<u32> = Vec::with_capacity(nodes.len());
        let mut seen = vec![false; nodes.len()];
        order.extend((0..nodes.len() as u32).filter(|i| nodes[*i as usize].parent == NONE_U32));
        let mut at = 0;
        while at < order.len() {
            let i = order[at] as usize;
            at += 1;
            if std::mem::replace(&mut seen[i], true) {
                return Err("its parts go in a circle".into());
            }
            let n = &nodes[i];
            order.extend(&m.node_children()[n.child_first as usize..(n.child_first + n.child_count) as usize]);
        }
        let mut weights = vec![(0, 0); nodes.len()];
        for p in m.parts() {
            let w = &mut weights[p.node_index as usize];
            w.0 = w.0.max(p.morph_count);
        }
        let mut weight_count = 0;
        for w in &mut weights {
            w.1 = weight_count;
            weight_count += w.0;
        }
        Ok(Rig { order, weights, weight_count })
    }

    pub fn rest(&self, m: &CookedModelData, pose: &mut Pose) {
        self.start(m, pose);
        self.finish(m, pose);
    }

    /// Everything as the file has it.
    fn start(&self, m: &CookedModelData, pose: &mut Pose) {
        pose.local.clear();
        pose.local.extend(m.nodes().iter().map(|n| Affine {
            position: Vec3::from_array(n.translation),
            rotation: turn(&n.rotation),
            scale: Vec3::from_array(n.scale),
        }));
        pose.weights.clear();
        pose.weights.resize(self.weight_count as usize, 0.0);
        for p in m.parts() {
            let first = self.weights[p.node_index as usize].1 as usize;
            for k in 0..p.morph_count as usize {
                pose.weights[first + k] = m.morphs()[p.morph_first as usize + k].default_weight;
            }
        }
    }

    fn play(&self, m: &CookedModelData, pose: &mut Pose, clip: usize, time: f32) {
        self.start(m, pose);
        for channel in 0..m.clips()[clip].channel_count as usize {
            let c = m.clip_channels()[m.clips()[clip].channel_first as usize + channel];
            let Some(count) = m.sample_channel_into(clip, channel, time, &mut pose.values) else { continue };
            let (v, node) = (&pose.values, c.target_node as usize);
            match (c.path, count) {
                (0, 3) => pose.local[node].position = Vec3::new(v[0], v[1], v[2]),
                (1, 4) => pose.local[node].rotation = turn(v),
                (2, 3) => pose.local[node].scale = Vec3::new(v[0], v[1], v[2]),
                (3, _) => {
                    let (most, first) = self.weights[node];
                    let count = count.min(most as usize);
                    pose.weights[first as usize..first as usize + count].copy_from_slice(&v[..count]);
                }
                _ => {}
            }
        }
    }

    fn finish(&self, m: &CookedModelData, pose: &mut Pose) {
        pose.world.clear();
        pose.world.resize(m.nodes().len(), Mat4::IDENTITY);
        for i in &self.order {
            let (i, node) = (*i as usize, &m.nodes()[*i as usize]);
            let local = match m.raw_matrices().get(node.raw_matrix_idx as usize) {
                Some(raw) => Mat4::from_array(*raw),
                None => pose.local[i].matrix(),
            };
            pose.world[i] = if node.parent == NONE_U32 { local } else { pose.world[node.parent as usize] * local };
        }
    }

    /// `other` is only room to work in.
    pub fn evaluate(&self, m: &CookedModelData, playing: Playing, pose: &mut Pose, other: &mut Pose) {
        self.play(m, pose, playing.clip, playing.time);
        if let Some((clip, time, done)) = playing.before {
            let done = done.clamp(0.0, 1.0);
            self.play(m, other, clip, time);
            for (new, old) in pose.local.iter_mut().zip(&other.local) {
                *new = old.lerp(new, done);
            }
            for (new, old) in pose.weights.iter_mut().zip(&other.weights) {
                *new = old + (*new - old) * done;
            }
        }
        self.finish(m, pose);
    }

    /// Overrides skin joint world matrices from a physics ragdoll. Returns true if applied.
    pub fn apply_world_joints(&self, m: &CookedModelData, pose: &mut Pose, joints: &[Mat4]) -> bool {
        if joints.is_empty() {
            return false;
        }
        let mut applied = false;
        for skin in m.skins() {
            let first = skin.joint_first as usize;
            let count = (skin.joint_count as usize).min(joints.len());
            for (k, node) in m.skin_joints()[first..first + count].iter().enumerate() {
                if let Some(dst) = pose.world.get_mut(*node as usize) {
                    *dst = joints[k];
                    applied = true;
                }
            }
        }
        if !applied && pose.world.len() == joints.len() + 1 {
            pose.world.iter_mut().skip(1).zip(joints).for_each(|(dst, src)| *dst = *src);
            applied = true;
        }
        // When an 11-bone ragdoll drives our 25-bone humanoid, inherit parent ragdoll transforms
        // onto hands, feet, jaw, eyes, eyelids, fingers, and hair so no sub-parts stay behind at the origin.
        if applied && joints.len() == 11 && pose.world.len() >= 25 {
            let links: &[(usize, usize)] = &[
                (12, 5),  // hand_l <- forearm_l
                (13, 7),  // hand_r <- forearm_r
                (14, 9),  // foot_l <- shin_l
                (15, 11), // foot_r <- shin_r
                (16, 3),  // jaw <- head
                (17, 3),  // eye_l <- head
                (18, 3),  // eye_r <- head
                (19, 3),  // eyelid_l <- head
                (20, 3),  // eyelid_r <- head
                (21, 5),  // fingers_l <- forearm_l
                (22, 5),  // thumb_l <- forearm_l
                (23, 7),  // fingers_r <- forearm_r
                (24, 7),  // thumb_r <- forearm_r
                (25, 3),  // hair <- head
            ];
            for &(dst, src) in links {
                if dst < pose.world.len() && src < pose.world.len() {
                    pose.world[dst] = pose.world[src];
                }
            }
        }
        applied
    }

    /// Applies an evaluated `aero-anim` pose: either model-space bone deltas (rigid pieces) or local TRS nodes.
    pub fn apply_posed(
        &self,
        m: &CookedModelData,
        pose: &mut Pose,
        transforms: &[Affine],
        weights: &[f32],
        is_world: bool,
    ) {
        if is_world {
            self.start(m, pose);
            self.finish(m, pose);
            // Joint `i` is node `i + 1`. A body may lack the last ones, such as the hair of a bald one.
            pose.world.iter_mut().skip(1).zip(transforms).for_each(|(dst, src)| *dst = src.matrix());
        } else {
            self.start(m, pose);
            let n = pose.local.len().min(transforms.len());
            pose.local[..n].copy_from_slice(&transforms[..n]);
            if !weights.is_empty() {
                let wn = pose.weights.len().min(weights.len());
                pose.weights[..wn].copy_from_slice(&weights[..wn]);
            }
            self.finish(m, pose);
        }
    }

    /// Fills the matrices that a part's vertices follow. False if it has no bones.
    pub fn palette(&self, m: &CookedModelData, part: &CookedPart, pose: &Pose, out: &mut Vec<Mat4>) -> bool {
        out.clear();
        let Some(skin) = m.skins().get(part.skin_index as usize) else { return false };
        if m.joints().is_empty() {
            return false;
        }
        let joints = &m.skin_joints()[skin.joint_first as usize..(skin.joint_first + skin.joint_count) as usize];
        for (k, joint) in joints.iter().enumerate() {
            let world = pose.world.get(*joint as usize).copied().unwrap_or(Mat4::IDENTITY);
            let inverse = if (k as u32) < skin.ibm_count { m.inverse_bind().get(skin.ibm_first as usize + k) } else { None };
            out.push(inverse.map_or(world, |i| world * Mat4::from_array(*i)));
        }
        !out.is_empty()
    }

    pub fn weights<'a>(&self, part: &CookedPart, pose: &'a Pose) -> &'a [f32] {
        let first = self.weights[part.node_index as usize].1 as usize;
        &pose.weights[first..first + part.morph_count as usize]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A body with fewer joints than the pose has, such as a bald one, whose last joint moves hair.
    #[test]
    fn a_joint_moves_its_own_node() {
        let mut shape = crate::Shape::default();
        for j in 0..3u16 {
            for corner in [Vec3::ZERO, Vec3::X, Vec3::Y] {
                shape.positions.push(corner + Vec3::Z * j as f32);
                shape.normals.push(Vec3::Z);
                shape.uvs.push(aero_math::Vec2::ZERO);
                shape.joints.push([j, 0, 0, 0]);
                shape.weights.push(aero_math::Vec4::new(1.0, 0.0, 0.0, 0.0));
            }
            shape.triangles.push([j as u32 * 3, j as u32 * 3 + 1, j as u32 * 3 + 2]);
        }
        let cooked = aero_assets::cook_shape(&shape, &aero_jobs::Pool::new(1)).unwrap();
        let (rig, mut pose) = (Rig::new(&cooked).unwrap(), Pose::default());
        for count in [3, 4] {
            let moved: Vec<Affine> = (0..count).map(|i| Affine { position: Vec3::splat(i as f32 + 1.0), ..Affine::IDENTITY }).collect();
            rig.apply_posed(&cooked, &mut pose, &moved, &[], true);
            assert_eq!(pose.world.len(), 4);
            for (i, node) in pose.world.iter().skip(1).enumerate() {
                assert_eq!(node.point(Vec3::ZERO), moved[i].position.extend(1.0));
            }
        }
    }
}

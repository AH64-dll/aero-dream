//! Where joints are: after each tick for the world, so that scripts and whatever hangs on them can ask, and for the
//! picture. Figures that lie as ragdolls have the joints of their bodies.
use super::*;
use aero_anim::crossfade;
use aero_script::in_world;
use aero_world::Joints;

/// One figure's joints after a tick, seen from the figure.
pub(crate) type Posed = (Entity, Arc<Vec<String>>, Vec<Affine>);

/// The joints of somebody who fell, from the bones that physics moves.
pub(super) fn limp(library: &Library, world: &World, e: Entity, rig: &RigData) -> Option<Vec<Affine>> {
    let rest: &[Vec3] = match &rig.quad {
        Some(quad) => &quad.rest,
        None if rig.is_humanoid => &rig.humanoid_anchors,
        None => return None,
    };
    let bones = library.ragdoll_bones(e).filter(|b| b.len() >= rest.len())?;
    let body = in_world(world, row_of::<Place>(world, e.index)?);
    let back = body.rotation.conjugate();
    Some(bones.iter().zip(rest).map(|((turn, at), rest)| Affine {
        position: body.inverse_point(*turn * *rest + *at),
        rotation: (back * *turn).normalize(),
        scale: Vec3::ONE,
    }).collect())
}

impl Playback {

    /// Writes the new places of joints into the world's list. Who has no new ones keeps the last, and who isn't posed any
    /// more loses them.
    pub(super) fn commit_joints(joints: &mut Joints, posed: &[Posed], stays: &BTreeSet<u32>) {
        joints.keep(|index| stays.contains(&index));
        for (e, names, places) in posed {
            joints.put(*e, names, places);
        }
    }

    /// Tells the renderer where the things are that hang on joints themselves, with their parents' parents too.
    pub(super) fn attach(&self, world: &World, joints: &Joints, follows: bool) {
        let mut out = Vec::new();
        let (ids, places) = rows::<Place>(world);
        for (index, p) in ids.iter().zip(places).filter(|(_, p)| p.joint.0 != 0 && !p.parent.is_none()) {
            if !world.is_alive(p.parent) { continue; }
            let (Some(child), Some(parent)) = (world.entity(*index), row_of::<Place>(world, p.parent.index)) else { continue };
            let joint = joints.of(p.parent, world.texts.get(p.joint)).unwrap_or(Affine::IDENTITY);
            out.push((child, in_world(world, parent).child(&joint).child(&p.affine())));
        }
        self.library.set_attached(out.into_iter(), follows);
    }

    /// A joint of a figure that only plays clips of its file, which no tick works out: the renderer does.
    pub(super) fn joint_now(&self, world: &World, e: Entity, name: &str) -> Option<Affine> {
        let shape = row_of::<Model>(world, e.index)?.shape;
        let rig = match self.rig_by_text.get(&shape) {
            Some((_, rig, _)) => rig.clone(),
            None => {
                let mut asked = self.asked.borrow_mut();
                match asked.get(&shape) {
                    Some(rig) => rig.clone(),
                    None => {
                        let words = world.texts.get(shape);
                        let rig = RigData::build(words, &*self.library.get(words, self.waits).ok().flatten()?)?;
                        asked.insert(shape, rig.clone());
                        rig
                    }
                }
            }
        };
        let number = rig.joint_index(name)?;
        if let Some(limp) = limp(&self.library, world, e, &rig) {
            return limp.get(number).copied();
        }
        let skel = &rig.skeleton;
        let mut out = Pose::new(skel.joint_count(), skel.morph_count());
        out.reset_from(&skel.rest_soa);
        if let Some(a) = row_of::<Animator>(world, e.index) {
            let clip = |t: Text| if t.0 == 0 { None } else { rig.clip_index(world.texts.get(t)) };
            if let Some(now) = clip(if a.active.0 != 0 { a.active } else { a.clip }) {
                rig.clips[now].sample_into(skel, a.time, a.looping != 0, &mut out);
                if let Some(old) = clip(a.previous).filter(|_| a.blend > 0.0) {
                    let (mut before, mut mixed) = (out.clone(), out.clone());
                    rig.clips[old].sample_into(skel, a.previous_time, a.looping != 0, &mut before);
                    crossfade(&before, &out, (a.blend_elapsed / a.blend).clamp(0.0, 1.0), &mut mixed);
                    out = mixed;
                }
            }
        }
        let mut model = vec![Affine::IDENTITY; skel.joint_count()];
        skel.compute_model(&out, &mut model);
        model.get(number).copied()
    }
}

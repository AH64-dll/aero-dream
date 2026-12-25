//! Ragdolls: finds the bones of a model that the bodies of a falling figure carry, or gives the figure limbs of its own.
use aero_math::{Mat3, Mat4, Quat, Vec3, Vec4};
use aero_mech::{BodyShape, Mechanics, Ragdoll, RagdollBone};
use aero_render::{Bone, Hold, Library, Moved, Shape};
use aero_script::{row_of, rows, Model, Place, RagdollRig, Walker};
use aero_world::bytes::{put, put_text, put_words, Reader};
use aero_world::{Entity, World};
use std::collections::BTreeMap;
use std::rc::Rc;

/// How many bodies `Ragdoll::humanoid_template` has.
const BODIES: usize = 11;
const PELVIS: usize = 0;
const TORSO: usize = 1;
const HEAD: usize = 2;
/// For both arms and legs: the upper body, the lower one, and whether it is a leg.
const LIMBS: [(usize, usize, bool); 4] = [(3, 4, false), (5, 6, false), (7, 8, true), (9, 10, true)];

/// Names of bones as the usual programs write them, without what isn't a letter or a digit. `L` stands for the side.
const NAMES: [&[&str]; 5] = [
    &["hips", "pelvis", "hip", "root"],
    &["spine2", "upperchest", "chest", "spine02", "spine03", "torso", "spine1", "spine01", "spine"],
    &["head"],
    &["Larm", "Lupperarm", "upperarmL", "armL", "uparmL"],
    &["Lforearm", "Llowerarm", "forearmL", "lowerarmL", "lowarmL", "Lelbow"],
];
const LEGS: [&[&str]; 2] = [
    &["Lupleg", "Lupperleg", "Lthigh", "thighL", "upperlegL", "uplegL"],
    &["Lleg", "Llowerleg", "Lshin", "Lcalf", "shinL", "calfL", "lowerlegL", "legL", "Lknee"],
];
const ENDS: [&[&str]; 2] = [&["Lhand", "handL", "Lwrist"], &["Lfoot", "footL", "Lankle"]];

/// Who fell, and which bones of its model the bodies carry.
struct Fallen {
    entity: Entity,
    shape: String,
    hold: Rc<Hold>,
}

#[derive(Default)]
pub(crate) struct Limp {
    fallen: BTreeMap<u32, Fallen>,
}

impl Limp {
    /// Tells the physics in which pose those begin that start to fall in this tick.
    pub fn begin(&mut self, world: &World, mechanics: &mut Mechanics, library: &Library) {
        let (entities, rigs) = rows::<RagdollRig>(world);
        for (index, rig) in entities.iter().zip(rigs) {
            let Some(entity) = world.entity(*index).filter(|_| rig.active != 0) else { continue };
            if mechanics.ragdoll_bone_poses(entity).is_some() {
                continue;
            }
            let Some(place) = row_of::<Place>(world, *index) else { continue };
            let walker = row_of::<Walker>(world, *index);
            let template = Ragdoll::humanoid_template(rig.scale.max(0.1));
            let bones = library.bones(world, entity).unwrap_or_default();
            self.fallen.remove(index);
            let poses = match Skeleton::find(&bones) {
                Some(skeleton) => {
                    let poses = skeleton.poses(&bones, &template);
                    let name = row_of::<Model>(world, *index).map_or("", |m| world.texts.get(m.shape));
                    let hold = Rc::new(hold(&bones, &skeleton.joints, &poses));
                    self.fallen.insert(*index, Fallen { entity, shape: name.into(), hold });
                    poses
                }
                None => {
                    // The place of a walker is its middle, and the template stands on the ground.
                    let feet = place.position - place.rotation * Vec3::Y * walker.map_or(0.0, |w| w.height * 0.5);
                    let at = |b: &RagdollBone| (feet + place.rotation * b.position, place.rotation * b.rotation);
                    template.iter().map(at).collect()
                }
            };
            let speed = rig.velocity + walker.map_or(Vec3::ZERO, |w| w.velocity);
            let middle = poses[PELVIS].0;
            let speeds = poses.iter().map(|p| (speed + rig.spin.cross(p.0 - middle), rig.spin)).collect();
            mechanics.set_ragdoll_pose(entity, poses, Some(speeds));
        }
    }

    /// Everybody who is on the ground, or on the way there.
    pub fn show(&mut self, world: &World, mechanics: &Mechanics, library: &Library) -> Vec<Moved> {
        let mut out = Vec::new();
        for (entity, poses) in mechanics.ragdolls() {
            let pieces = poses.iter().map(|(at, turn)| (*turn, *at)).collect();
            if let Some(f) = self.fallen.get(&entity.index).filter(|f| f.entity == entity) {
                out.push(Moved { entity, shape: f.shape.clone(), pieces, hold: Some(f.hold.clone()) });
                continue;
            }
            let scale = row_of::<RagdollRig>(world, entity.index).map_or(1.0, |r| r.scale.max(0.1));
            let shape = format!("figure {scale}");
            if !library.has(&shape) {
                if let Err(why) = library.put(&shape, &figure(&Ragdoll::humanoid_template(scale))) {
                    eprintln!("{shape}: {why}");
                }
            }
            out.push(Moved { entity, shape, pieces, hold: None });
        }
        self.fallen.retain(|_, f| mechanics.ragdoll_bone_poses(f.entity).is_some());
        out
    }

    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put(&mut out, self.fallen.len() as u32);
        for f in self.fallen.values() {
            put_words(&mut out, &[f.entity.index, f.entity.generation]);
            put_text(&mut out, &f.shape);
            put(&mut out, f.hold.nodes.len() as u32);
            for (node, offset) in f.hold.nodes.iter().zip(&f.hold.offsets) {
                put(&mut out, *node);
                put_words(&mut out, &offset.to_array().map(f32::to_bits));
            }
        }
        out
    }

    pub fn load(bytes: &[u8]) -> Result<Limp, String> {
        let mut r = Reader::new(bytes);
        let mut fallen = BTreeMap::new();
        for _ in 0..r.count(16)? {
            let entity = Entity { index: r.u32()?, generation: r.u32()? };
            let shape = r.text()?;
            let mut hold = Hold::default();
            for _ in 0..r.count(68)? {
                hold.nodes.push(r.u32()?);
                let mut offset = [0.0; 16];
                for (to, word) in offset.iter_mut().zip(r.words(16)?) {
                    *to = f32::from_bits(word);
                    if !to.is_finite() {
                        return Err("the save holds broken bones".into());
                    }
                }
                hold.offsets.push(Mat4::from_array(offset));
            }
            fallen.insert(entity.index, Fallen { entity, shape, hold: Rc::new(hold) });
        }
        Ok(Limp { fallen })
    }
}

/// The numbers of the bones in a model that matter.
struct Skeleton {
    /// The one that each body carries. It begins where the body does.
    joints: [usize; BODIES],
    /// Hands and feet, for each of `LIMBS`.
    ends: [Option<usize>; 4],
}

impl Skeleton {
    /// `None` if the model isn't built like a person, or if its bones have names that nobody understands.
    fn find(bones: &[Bone]) -> Option<Skeleton> {
        let plain: Vec<String> = bones.iter().map(|b| plain(&b.name)).collect();
        let find = |names: &[&str], sides: &[&str]| -> Option<usize> {
            names.iter().find_map(|name| {
                sides.iter().find_map(|side| {
                    let wanted = name.replace('L', side);
                    plain.iter().position(|p| *p == wanted)
                })
            })
        };
        const BOTH: [&[&str]; 2] = [&["left", "l"], &["right", "r"]];
        let mut joints = [0; BODIES];
        for (body, names) in [PELVIS, TORSO, HEAD].into_iter().zip(NAMES) {
            joints[body] = find(names, &[""])?;
        }
        let mut ends = [None; 4];
        for (i, (upper, lower, is_leg)) in LIMBS.into_iter().enumerate() {
            let (sides, names) = (BOTH[i % 2], if is_leg { LEGS } else { [NAMES[3], NAMES[4]] });
            joints[upper] = find(names[0], sides)?;
            joints[lower] = find(names[1], sides)?;
            ends[i] = find(ENDS[is_leg as usize], sides);
        }
        // Two bodies that pull at the same bone would tear it apart.
        let mut sorted = joints;
        sorted.sort_unstable();
        sorted.windows(2).all(|w| w[0] != w[1]).then_some(Skeleton { joints, ends })
    }

    /// Where each body has to be so that it lies along its bone.
    fn poses(&self, bones: &[Bone], template: &[RagdollBone]) -> Vec<(Vec3, Quat)> {
        let at = |bone: usize| bones[bone].place.w.xyz();
        let joint = |body: usize| at(self.joints[body]);
        // Limbs with an odd number belong to the right side.
        let arms = joint(5) - joint(3);
        let hips = joint(9) - joint(7);
        let shoulders = (joint(3) + joint(5)) * 0.5;
        let legs = (joint(7) + joint(9)) * 0.5;
        let up = (shoulders - legs).normalize_or(Vec3::Y);
        let turned = |across: Vec3, up: Vec3| {
            let x = (across - up * across.dot(up)).normalize_or(up.basis().0);
            Quat::from_mat3(Mat3 { x, y: up, z: x.cross(up) })
        };
        let mut out: Vec<(Vec3, Quat)> = template.iter().map(|b| (b.position, b.rotation)).collect();
        let tall = (shoulders - legs).length();
        out[PELVIS] = (legs + up * (tall * 0.12), turned(hips, up));
        out[TORSO] = (legs + up * (tall * 0.68), turned(arms, up));
        let neck = (joint(HEAD) - shoulders).normalize_or(up);
        let head = Quat::from_to(up, neck) * out[TORSO].1;
        out[HEAD] = (joint(HEAD) + neck * half(&template[HEAD].shape).y, head);
        for (i, (upper, lower, _)) in LIMBS.into_iter().enumerate() {
            let (start, bend) = (joint(upper), joint(lower));
            let reach = (bend - start).normalize_or(-up);
            // Without a hand or a foot the last bone goes on straight.
            let end = self.ends[i].map_or(bend + reach * (half(&template[lower].shape).y * 2.0), at);
            for (body, from, to) in [(upper, start, bend), (lower, bend, end)] {
                let parent = template[body].parent.unwrap_or(TORSO);
                // As the template has it, and then turned as little as possible.
                let usual = out[parent].1 * template[parent].rotation.conjugate() * template[body].rotation;
                let rest = template[body].position - template[body].joint_anchor;
                let along = if (template[body].rotation * Vec3::Y).dot(rest) < 0.0 { from - to } else { to - from };
                let turn = Quat::from_to((usual * Vec3::Y).normalize(), along.normalize_or(up)) * usual;
                out[body] = ((from + to) * 0.5, turn.normalize());
            }
        }
        out
    }
}

/// `mixamorig:LeftForeArm` and `Left_fore-arm` are the same.
fn plain(name: &str) -> String {
    let own = name.rsplit(':').next().unwrap_or(name);
    let own = own.strip_prefix("Bip01").or_else(|| own.strip_prefix("DEF-")).unwrap_or(own);
    own.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_lowercase()).collect()
}

fn hold(bones: &[Bone], joints: &[usize; BODIES], poses: &[(Vec3, Quat)]) -> Hold {
    let one = |(joint, (at, turn)): (&usize, &(Vec3, Quat))| {
        // Bodies don't scale, so going back is only a turn and a shift. What the model scales stays in the offset.
        let back = turn.conjugate();
        let place = &bones[*joint].place;
        let column = |v: Vec4| (back * v.xyz()).extend(0.0);
        Mat4 { x: column(place.x), y: column(place.y), z: column(place.z), w: (back * (place.w.xyz() - *at)).extend(1.0) }
    };
    Hold { nodes: joints.iter().map(|j| *j as u32).collect(), offsets: joints.iter().zip(poses).map(one).collect() }
}

/// Half its size. A capsule is counted with its round ends.
fn half(shape: &BodyShape) -> Vec3 {
    match shape {
        BodyShape::Box { half } => *half,
        BodyShape::Sphere { radius } => Vec3::splat(*radius),
        BodyShape::Capsule { half_height, radius } => Vec3::new(*radius, half_height + radius, *radius),
        _ => Vec3::splat(0.1),
    }
}

/// A jointed doll for those who have no bones: each body with a round limb around it.
fn figure(template: &[RagdollBone]) -> Shape {
    let mut out = Shape { has_morphs: true, ..Shape::default() };
    for (i, bone) in template.iter().enumerate() {
        let is_limb = matches!(bone.shape, BodyShape::Capsule { .. });
        let Some(part) = aero_render::built_in(if is_limb { "capsule" } else { "sphere" }) else { continue };
        let size = half(&bone.shape);
        let first = out.positions.len() as u32;
        for (p, n) in part.positions.iter().zip(&part.normals) {
            // Round things fill less of a box than its corners do.
            let (place, normal) = if is_limb {
                // The built-in one is a metre tall and half a metre wide. Only its straight part gets longer.
                let r = size.x;
                let straight = p.y.clamp(-0.25, 0.25);
                (Vec3::new(p.x * 4.0 * r, straight * 4.0 * (size.y - r) + (p.y - straight) * 4.0 * r, p.z * 4.0 * r), *n)
            } else {
                let wide = if bone.name == "head" { Vec3::new(0.85, 1.1, 0.95) * size } else { size * 1.2 };
                (Vec3::new(p.x * wide.x, p.y * wide.y, p.z * wide.z) * 2.0, Vec3::new(n.x / wide.x, n.y / wide.y, n.z / wide.z).normalize())
            };
            out.positions.push(place);
            out.normals.push(normal);
            out.joints.push([i as u16, 0, 0, 0]);
            out.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
        }
        out.uvs.extend(&part.uvs);
        out.triangles.extend(part.triangles.iter().map(|t| t.map(|v| v + first)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Affine;

    /// A person as Mixamo names it, looking along Z as glTF wants, with its left at +X.
    fn person(place: &Affine) -> Vec<Bone> {
        let list = [
            ("mixamorig:Hips", 0.0, 1.0), ("mixamorig:Spine", 0.0, 1.1), ("mixamorig:Spine2", 0.0, 1.35),
            ("mixamorig:Head", 0.0, 1.6), ("mixamorig:LeftArm", 0.2, 1.45), ("mixamorig:LeftForeArm", 0.48, 1.45),
            ("mixamorig:LeftHand", 0.74, 1.45), ("mixamorig:RightArm", -0.2, 1.45), ("mixamorig:RightForeArm", -0.48, 1.45),
            ("mixamorig:LeftUpLeg", 0.1, 0.92), ("mixamorig:LeftLeg", 0.1, 0.48), ("mixamorig:LeftFoot", 0.1, 0.08),
            ("mixamorig:RightUpLeg", -0.1, 0.92), ("mixamorig:RightLeg", -0.1, 0.48), ("mixamorig:RightFoot", -0.1, 0.08),
        ];
        let bone = |(name, x, y): (&str, f32, f32)| {
            let own = Affine { position: Vec3::new(x, y, 0.0), rotation: Quat::from_euler(x * 9.0, y, 0.3), scale: Vec3::ONE };
            Bone { name: name.into(), parent: None, place: place.matrix() * own.matrix() }
        };
        list.map(bone).to_vec()
    }

    #[test]
    fn bodies_lie_along_the_bones_and_carry_them() {
        let place = Affine { position: Vec3::new(3.0, 1.0, -2.0), rotation: Quat::from_euler(1.0, 0.2, 0.0), scale: Vec3::ONE };
        let bones = person(&place);
        let skeleton = Skeleton::find(&bones).expect("a person");
        assert_eq!(bones[skeleton.joints[TORSO]].name, "mixamorig:Spine2");
        let template = Ragdoll::humanoid_template(1.0);
        let poses = skeleton.poses(&bones, &template);
        // Neighbours are turned against each other as in the template, so no joint starts beyond its limits.
        for (i, bone) in template.iter().enumerate() {
            let Some(parent) = bone.parent else { continue };
            let relative = |a: Quat, b: Quat| a.conjugate() * b;
            let (now, usual) = (relative(poses[parent].1, poses[i].1), relative(template[parent].rotation, bone.rotation));
            assert!(now.dot(usual).abs() > 0.99, "{}: {now:?} {usual:?}", bone.name);
            let gap = |parent: (Vec3, Quat), own: (Vec3, Quat)| {
                let local = |b: &RagdollBone| b.rotation.conjugate() * (bone.joint_anchor - b.position);
                (parent.0 + parent.1 * local(&template[bone.parent.unwrap()])).distance(own.0 + own.1 * local(bone))
            };
            assert!(gap(poses[parent], poses[i]) < 0.2, "{} {}", bone.name, gap(poses[parent], poses[i]));
        }
        // Nothing has moved yet, so each bone is where it was.
        let hold = hold(&bones, &skeleton.joints, &poses);
        for (i, (at, turn)) in poses.iter().enumerate() {
            let body = Affine { position: *at, rotation: *turn, scale: Vec3::ONE }.matrix();
            let (now, before) = (body * hold.offsets[i], bones[hold.nodes[i] as usize].place);
            for (a, b) in now.to_array().iter().zip(before.to_array()) {
                assert!((a - b).abs() < 1e-4, "{}", template[i].name);
            }
        }
    }

    #[test]
    fn what_has_no_bones_gets_limbs() {
        assert!(Skeleton::find(&[]).is_none());
        let shape = figure(&Ragdoll::humanoid_template(1.0));
        shape.validate().unwrap();
        assert_eq!(shape.joints.iter().map(|j| j[0]).max(), Some(BODIES as u16 - 1));
    }

    #[test]
    fn saves_and_loads() {
        let entity = Entity { index: 4, generation: 3 };
        let hold = Hold { nodes: vec![2, 5], offsets: vec![Mat4::IDENTITY; 2] };
        let fallen = Fallen { entity, shape: "guard.glb".into(), hold: Rc::new(hold.clone()) };
        let limp = Limp { fallen: BTreeMap::from([(4, fallen)]) };
        let back = Limp::load(&limp.save()).unwrap();
        assert_eq!((back.fallen[&4].entity, &*back.fallen[&4].hold), (entity, &hold));
        assert!(Limp::load(&[1, 0, 0, 0, 9]).is_err());
    }
}

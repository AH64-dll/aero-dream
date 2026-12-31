//! What hangs loosely on a skeleton: shirts, cables, hair. Several chains for each figure, and all feel the world: its
//! gravity and wind, and that the figure speeds up, brakes and turns.
use super::*;
use aero_anim::{joint_chain_from, Pose, SphereCollider};

/// Faster changes than this many metres per second in a second are a jump to another place.
const JUMP: f32 = 200.0;

#[derive(Clone, Debug, PartialEq, Default)]
pub(crate) struct Springs {
    pub generation: u32,
    /// Where the figure was, and how far it went in the tick before.
    pub at: Affine,
    pub went: Vec3,
    /// Of each chain the places of its joints seen from the figure, now and a tick before.
    pub chains: Vec<[Vec<Vec3>; 2]>,
}

/// What the chains of one figure need in a tick.
pub(crate) struct SpringInput {
    /// First joint and count of joints of each.
    pub chains: Vec<(usize, usize)>,
    pub stiffness: f32,
    pub damping: f32,
    /// What pulls on them, seen from the figure.
    pub force: Vec3,
    /// How far the figure turned back since the last tick, seen from itself.
    pub turn: Quat,
    pub radius: f32,
    pub before: Option<Springs>,
    pub at: Affine,
    pub went: Vec3,
}

/// `jacket_1*3 cable_1 hair_1*4`: names of joints with how many follow, or one name that may have spaces.
fn chains(rig: &RigData, words: &str, count: usize) -> Vec<(usize, usize)> {
    if let Some(whole) = rig.joint_index(words) {
        return vec![(whole, count)];
    }
    let one = |word: &str| {
        let (name, count) = word.split_once('*').map_or((word, Some(count)), |(name, n)| (name, n.parse().ok()));
        Some((rig.joint_index(name)?, count?.clamp(1, 16)))
    };
    words.split([' ', ',']).filter(|w| !w.is_empty()).filter_map(one).collect()
}

impl SpringInput {
    pub fn new(world: &World, s: &SpringBone, rig: &RigData, place: &Place, before: Option<Springs>, wind: Vec3, dt: f32) -> Option<SpringInput> {
        let chains = chains(rig, world.texts.get(s.joint), s.count as usize);
        if chains.is_empty() {
            return None;
        }
        let at = aero_script::in_world(world, place);
        let went = before.as_ref().map_or(Vec3::ZERO, |b| at.position - b.at.position);
        let per = 1.0 / dt.max(1e-4);
        let mut faster = before.as_ref().map_or(Vec3::ZERO, |b| (went - b.went) * (per * per));
        // Put somewhere else, or it has only begun.
        let has_jumped = faster.length() > JUMP;
        if has_jumped {
            faster = Vec3::ZERO;
        }
        let air = wind - if has_jumped { Vec3::ZERO } else { went * (per * s.feels) };
        let force = -Vec3::Y * s.gravity + air * s.wind - faster * s.feels;
        let back = at.rotation.conjugate();
        let turned = before.as_ref().filter(|_| !has_jumped).map_or(Quat::IDENTITY, |b| (back * b.at.rotation).normalize());
        Some(SpringInput {
            chains, stiffness: s.stiffness, damping: s.damping, radius: s.radius, before, at,
            went: if has_jumped { Vec3::ZERO } else { went },
            force: back * force * (1.0 / at.scale.y.abs().max(1e-3)),
            turn: Quat::IDENTITY.slerp(turned, s.feels.min(1.0)),
        })
    }

    /// Bends the pose, and says how the chains are then.
    pub fn step(&self, generation: u32, skel: &aero_anim::Skeleton, pose: &mut Pose, model: &mut [Affine], dt: f32) -> Springs {
        let mut out = Springs { generation, at: self.at, went: self.went, chains: Vec::with_capacity(self.chains.len()) };
        let sphere = [SphereCollider { center: Vec3::new(0.0, 0.35, 0.0), radius: self.radius }];
        for (number, (first, count)) in self.chains.iter().enumerate() {
            let mut chain = SpringBoneChain::new(skel, joint_chain_from(skel, *first, *count), self.stiffness, self.damping);
            if chain.positions.len() >= 2 {
                if let Some([now, last]) = self.before.as_ref().and_then(|b| b.chains.get(number)) {
                    let turn = |all: &[Vec3]| all.iter().map(|p| self.turn * *p).collect::<Vec<_>>();
                    chain.restore_positions(&turn(now), &turn(last));
                } else {
                    // It begins where the pose has it, not where it was modelled.
                    skel.compute_model(pose, model);
                    let begun: Vec<Vec3> = chain.joints().iter().map(|j| model[*j].position).collect();
                    chain.restore_positions(&begun, &begun);
                }
                chain.step(skel, pose, dt, self.force, if self.radius > 0.0 { &sphere } else { &[] }, model);
            }
            out.chains.push([chain.positions.clone(), chain.previous_positions().to_vec()]);
        }
        out
    }
}

impl Springs {
    pub fn save(&self, out: &mut Vec<u8>) {
        let mut put = |v: u32| out.extend_from_slice(&v.to_le_bytes());
        put(self.generation);
        let (p, q, s, w) = (self.at.position, self.at.rotation, self.at.scale, self.went);
        [p.x, p.y, p.z, q.x, q.y, q.z, q.w, s.x, s.y, s.z, w.x, w.y, w.z].into_iter().for_each(|v| put(v.to_bits()));
        put(self.chains.len() as u32);
        for [now, last] in &self.chains {
            put(now.len() as u32);
            now.iter().chain(last).flat_map(|p| p.to_array()).for_each(|v| put(v.to_bits()));
        }
    }

    /// `next` gives one number after the other.
    pub fn load(mut next: impl FnMut() -> Result<u32, String>) -> Result<Springs, String> {
        let generation = next()?;
        let mut f = || next().map(f32::from_bits);
        let at = Affine { position: Vec3::new(f()?, f()?, f()?), rotation: Quat::new(f()?, f()?, f()?, f()?), scale: Vec3::new(f()?, f()?, f()?) };
        let went = Vec3::new(f()?, f()?, f()?);
        let mut chains = Vec::new();
        for _ in 0..next()?.min(65) {
            let count = next()? as usize;
            if count > 64 || chains.len() == 64 {
                return Err("too many saved spring joints".into());
            }
            let mut list = || (0..count).map(|_| Ok(Vec3::new(f32::from_bits(next()?), f32::from_bits(next()?), f32::from_bits(next()?)))).collect::<Result<Vec<_>, String>>();
            chains.push([list()?, list()?]);
        }
        Ok(Springs { generation, at, went, chains })
    }
}

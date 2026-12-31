//! Worker job types, clip cursor helpers, parallel pose evaluation, and animation state serialization.
use super::gaze::Gaze;
use super::springs::{SpringInput, Springs};
use crate::anim_rig::RigData;
use aero_anim::hands::{lay_hand, lean_over, Hand, Touch};
use aero_anim::worn::{Hang, Weather, Worn};
use aero_anim::{
    blend_three, crossfade, evaluate_humanoid, Figure, Finder, HumanoidGait, Pose,
    QuadrupedGait, Want,
};
use aero_math::{Affine, Quat, Vec3};
use aero_script::Animator;
use aero_world::{Entity, Text, Value, World};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Tells `Figure::follow` that a pose comes from `blend`.
const MIXED: u32 = 1 << 30;
const STATE_MAGIC: &[u8; 4] = b"AANA";

pub(crate) struct Job {
    pub entity: Entity,
    pub rig: Arc<RigData>,
    pub cooked: Arc<aero_assets::CookedModelData>,
    pub lod_skip: bool,
    pub needs_sockets: bool,
    pub base_clip: Option<(usize, f32, bool)>,
    pub prev_clip: Option<(usize, f32, bool, f32)>,
    /// What that one was fading from when `base_clip` began: clip, time, and how far that fade was.
    pub older_clip: Option<(usize, f32, f32)>,
    pub base_move: Option<Move>,
    /// Only if `base_move` is one for the water.
    pub afloat: Option<Afloat>,
    pub prev_move: Option<(Move, f32)>,
    /// A clip of the model or a move, then its time and weight, and whether it repeats.
    pub layer: Option<(Option<usize>, Option<Move>, f32, f32, bool)>,
    /// The layer before that one, which still fades: clip or move, its time, and how far the fade is.
    pub layer_before: Option<(Option<usize>, Option<Move>, f32, f32, bool)>,
    pub added: [Option<Added>; 2],
    /// Over what `animator` plays, or in its place.
    pub mix: Option<crate::anim_blend::Mix>,
    pub loco: Option<LocoInput>,
    pub quad_gait: Option<QuadrupedGait>,
    pub foot_deltas: Option<(f32, f32)>,
    pub look_target: Option<Vec3>,
    pub gaze: Gaze,
    pub spring: Option<SpringInput>,
    pub person: Option<Person>,
    pub wears: Option<Wears>,
    /// Only for somebody on a ladder.
    pub rungs: Option<crate::ladders::Holds>,
    /// What each hand is on.
    pub touches: [Option<Grip>; 2],
}

/// A clip of the model, or a move together with how it is when it adds nothing.
pub(crate) struct Added {
    pub clip: Option<usize>,
    pub shown: Option<(Move, Move)>,
    pub time: f32,
    /// The second of the clip that adds nothing.
    pub from: f32,
    pub weight: f32,
    pub looping: bool,
}

/// Something that a hand is on.
#[derive(Clone, Copy)]
pub(crate) struct Grip {
    pub touch: Touch,
    /// If it hangs at a bone of the same body, `touch` is seen from that.
    pub on: Option<usize>,
}

/// What somebody with a coat, a skirt or long hair needs to know.
pub(crate) struct Wears {
    /// The bones of a ragdoll, if it is one, in the world.
    pub limp: Option<Vec<(aero_math::Quat, Vec3)>>,
    pub hang: Option<Hang>,
    pub place: Affine,
    pub is_near: bool,
    pub weather: Weather,
}

impl Wears {
    /// Moves the cloth on by a tick, and puts its knots after the bones.
    pub fn hang_on(&self, worn: &Worn, ws: &mut WorkerScratch, out: &mut JobOut) {
        ws.bones.clear();
        match &self.limp {
            Some(limp) => ws.bones.extend(limp.iter().map(|b| Affine { position: b.1, rotation: b.0, scale: Vec3::ONE })),
            None => ws.bones.extend(out.transforms.iter().map(|t| self.place.child(t))),
        }
        if ws.bones.len() < aero_anim::HUMANOID_BONES {
            return;
        }
        if self.is_near {
            let mut hang = self.hang.clone().unwrap_or_default();
            worn.step(&ws.bones, &self.weather, &mut hang, &mut ws.knots);
            out.hang = Some(hang);
        }
        ws.bones.truncate(aero_anim::HUMANOID_BONES);
        let bones = std::mem::take(&mut ws.bones);
        let first = ws.moves.len();
        worn.moves(&bones, out.hang.as_ref(), &mut ws.moves);
        ws.bones = bones;
        if self.limp.is_some() {
            out.limp_knots.extend(ws.moves[first..].iter().map(|m| (m.rotation, m.position)));
        }
        let (back, size) = (self.place.rotation.conjugate(), self.place.scale);
        out.transforms.extend(ws.moves.drain(first..).map(|m| Affine {
            position: self.place.inverse_point(m.position),
            rotation: back * m.rotation,
            scale: Vec3::new(m.scale.x / size.x, m.scale.y / size.y, m.scale.z / size.z),
        }));
    }
}

/// The beginnings of the names of moves with closed hands.
const FISTS: [&str; 7] = ["punch", "kick", "slash", "block", "guard", "push", "ladder"];

/// A whole-body move with a beginning and an end.
pub(crate) enum Move {
    /// Its name and seconds since it began.
    Code(String, f32),
    Recorded { finder: Arc<Finder>, moment: usize, part: f32, grasp: Option<Grasp>, rises: bool },
}

/// How somebody lies in the water.
#[derive(Clone, Copy)]
pub(crate) struct Afloat {
    /// How high the hips are above the middle of the body, and how far the head points up, in radians.
    pub lift: f32,
    pub climb: f32,
}

impl Afloat {
    /// `climb` is that of the tick before, and goes on.
    fn lay(&self, climb: &mut f32, dt: f32, pose: &mut Pose) {
        let p = aero_anim::H_PELVIS;
        pose.py[p] += self.lift;
        *climb += (self.climb - *climb) * (1.0 - aero_math::exp(-4.0 * dt));
        let q = Quat::from_axis_angle(Vec3::X, *climb) * Quat::new(pose.rx[p], pose.ry[p], pose.rz[p], pose.rw[p]);
        (pose.rx[p], pose.ry[p], pose.rz[p], pose.rw[p]) = (q.x, q.y, q.z, q.w);
    }
}

/// What the hands hold on to, seen from the body: a point of the edge, and the way along it to the right.
#[derive(Clone, Copy)]
pub(crate) struct Grasp {
    pub at: Vec3,
    pub along: Vec3,
    /// How firmly, from 0 to 1.
    pub holds: f32,
}

impl Move {
    /// `seconds` after it began.
    pub fn recorded(finder: &Arc<Finder>, name: &str, seconds: f32) -> Option<Move> {
        let take = finder.motions.find(name)?;
        let frame = (seconds * aero_anim::RATE).clamp(0.0, (take.count - 1) as f32);
        Some(Move::Recorded { finder: finder.clone(), moment: take.first as usize + frame as usize, part: frame - frame.floor(), grasp: None, rises: true })
    }

    pub fn write(&self, skel: &aero_anim::Skeleton, pose: &mut Pose) -> bool {
        match self {
            Move::Code(name, time) => aero_anim::evaluate_move(name, *time, pose),
            Move::Recorded { finder, moment, part, rises, .. } => {
                finder.pose(*moment, *part, skel, pose);
                if *rises {
                    let m = &finder.motions;
                    let (a, b) = (m.rise_at(*moment), m.rise_at(m.next(*moment)));
                    pose.py[aero_anim::H_PELVIS] += a + (b - a) * part;
                }
                // Recordings know nothing of fingers.
                let name = finder.motions.take_of(*moment).map_or("", |t| t.name.as_str());
                if FISTS.iter().any(|f| name.starts_with(f)) {
                    aero_anim::close_hands(pose, 1.0, 1.0);
                }
                true
            }
        }
    }

    /// Lets the hands take hold of what is there.
    pub fn hold(&self, skel: &aero_anim::Skeleton, pose: &mut Pose, model: &mut [Affine]) {
        let Move::Recorded { grasp: Some(g), .. } = self else { return };
        if g.holds < 1e-3 {
            return;
        }
        skel.compute_model(pose, model);
        let to = [aero_anim::H_HAND_L, aero_anim::H_HAND_R].map(|hand| {
            let aside = (model[hand].position - g.at).dot(g.along);
            // A hand doesn't cross over to the other side.
            g.at + g.along * if hand == aero_anim::H_HAND_L { aside.clamp(-0.4, -0.12) } else { aside.clamp(0.12, 0.4) }
        });
        aero_anim::reach_out(skel, pose, model, [(to[0], g.holds), (to[1], g.holds)]);
    }
}

/// Puts the hands on what they are on. What hangs at the other hand comes last.
pub(crate) fn lay_hands(job: &Job, person: &Person, hands: &mut [Hand; 2], ws: &mut WorkerScratch) {
    if job.touches.iter().all(Option::is_none) && hands.iter().all(Hand::is_idle) {
        return;
    }
    let skel = &job.rig.skeleton;
    let place = Affine { position: person.want.at, rotation: person.rotation, scale: Vec3::ONE };
    skel.compute_model(&ws.out, &mut ws.model);
    lean_over(skel, &mut ws.out, &mut ws.model, &place, hands);
    let hangs = |side: usize| job.touches[side].is_some_and(|g| g.on.is_some());
    for side in if hangs(0) { [1, 0] } else { [0, 1] } {
        let touch = job.touches[side].map(|g| match g.on {
            Some(bone) => {
                let from = place.child(&ws.model[bone]);
                Touch { at: from.point(g.touch.at), palm: from.rotation * g.touch.palm, ..g.touch }
            }
            None => g.touch,
        });
        lay_hand(skel, &mut ws.out, &mut ws.model, &place, side, touch, &mut hands[side], person.want.dt);
    }
}

/// Somebody whose movement goes on from tick to tick.
pub(crate) struct Person {
    pub figure: Figure,
    pub want: Want,
    pub rotation: Quat,
    /// The recordings and which of their styles, or none for movement by code.
    pub recorded: Option<(Arc<Finder>, String)>,
}

pub(crate) struct LocoInput {
    pub gait: HumanoidGait,
    pub idle: Option<usize>,
    pub walk: Option<usize>,
    pub run: Option<usize>,
    pub strafe_l: Option<usize>,
    pub strafe_r: Option<usize>,
    pub back: Option<usize>,
    pub jump: Option<usize>,
    pub fall: Option<usize>,
    pub land: Option<usize>,
    pub crouch: Option<usize>,
}

#[derive(Default)]
pub(crate) struct JobOut {
    pub entity: Entity,
    pub has_pose: bool,
    pub is_world: bool,
    pub transforms: Vec<Affine>,
    pub weights: Vec<f32>,
    pub figure: Option<Figure>,
    pub hang: Option<Hang>,
    /// Of cloth on a ragdoll, in the world.
    pub limp_knots: Vec<(aero_math::Quat, Vec3)>,
    pub spring_state: Option<Springs>,
    /// Joint-index-keyed sockets (zero String allocations per tick!).
    /// All joints, seen from the figure.
    pub socket_joints: Vec<Affine>,
}

pub(crate) struct WorkerScratch {
    pub pose: Pose,
    pub other: Pose,
    pub third: Pose,
    pub out: Pose,
    pub mixed: Pose,
    pub model: Vec<Affine>,
    pub knots: Vec<Vec3>,
    pub bones: Vec<Affine>,
    pub moves: Vec<Affine>,
}

impl WorkerScratch {
    pub fn fit(&mut self, joints: usize, morphs: usize) {
        if self.pose.joint_count < joints || self.pose.morphs.len() < morphs {
            let j = joints.max(self.pose.joint_count);
            let m = morphs.max(self.pose.morphs.len());
            self.pose = Pose::new(j, m);
            self.other = Pose::new(j, m);
            self.third = Pose::new(j, m);
            self.out = Pose::new(j, m);
            self.mixed = Pose::new(j, m);
            self.model = vec![Affine::IDENTITY; j];
        } else if self.model.len() < joints {
            self.model.resize(joints, Affine::IDENTITY);
        }
    }
}

pub(crate) fn advance(a: &Animator, duration: f32, dt: f32) -> (f32, u32) {
    if duration <= 0.0 {
        return (0.0, (a.looping == 0) as u32);
    }
    let delta = a.speed * dt;
    let mut next = a.time + delta;
    let epsilon = (8.0 * f32::EPSILON * duration).min(delta.abs() * 0.001);
    if delta > 0.0 && (duration - next).abs() <= epsilon {
        next = duration;
    }
    if delta < 0.0 && next.abs() <= epsilon {
        next = 0.0;
    }
    if a.looping != 0 {
        let t = next - (next / duration).floor() * duration;
        (if t >= duration { 0.0 } else { t }, 0)
    } else {
        let done = if a.speed < 0.0 { next <= 0.0 } else { next >= duration };
        (next.clamp(0.0, duration), done as u32)
    }
}

pub(crate) fn advance_time(time: f32, speed: f32, looping: bool, duration: f32, dt: f32) -> f32 {
    if duration <= 0.0 {
        return (time + speed * dt).max(0.0);
    }
    let next = time + speed * dt;
    if looping {
        let t = next - (next / duration).floor() * duration;
        if t >= duration { 0.0 } else { t }
    } else {
        next.clamp(0.0, duration)
    }
}

/// `waits` is for those who can only fade between two: a third clip has to wait then.
pub(crate) fn select_clip(a: &mut Animator, shape: Text, duration: f32, waits: bool) {
    let same_model = a.active_shape == shape;
    if same_model && a.active == a.clip {
        return;
    }
    let is_fading = same_model && a.previous.0 != 0 && a.blend > 0.0 && a.blend_elapsed < a.blend;
    if is_fading && a.clip == a.previous && a.older.0 == 0 {
        std::mem::swap(&mut a.active, &mut a.previous);
        std::mem::swap(&mut a.time, &mut a.previous_time);
        a.blend_elapsed = a.blend - a.blend_elapsed;
        return;
    }
    if is_fading && waits {
        return;
    }
    // Three can be seen at once. A fourth takes the place of the one that is seen least.
    let share = if is_fading { a.blend_elapsed / a.blend } else { 1.0 };
    let has_older = is_fading && a.older.0 != 0;
    let (of_older, of_previous) = if has_older { ((1.0 - share) * (1.0 - a.older_share), (1.0 - share) * a.older_share) } else { (0.0, 1.0 - share) };
    if !is_fading {
        (a.older, a.older_time, a.older_share) = (Text(0), 0.0, 0.0);
    } else {
        if of_older > of_previous {
            (a.previous, a.previous_time) = (a.older, a.older_time);
        }
        let below = of_older.max(of_previous);
        (a.older, a.older_time, a.older_share) = (a.previous, a.previous_time, share / (share + below).max(1e-6));
    }
    a.previous = if same_model { a.active } else { Text(0) };
    a.previous_time = a.time;
    a.blend_elapsed = 0.0;
    if a.active.0 != 0 {
        a.time = if a.speed < 0.0 { duration } else { 0.0 };
    }
    a.active = a.clip;
    a.active_shape = shape;
}

/// Goes on with the fade from one layer to the next. True if there is anything to write down.
pub(crate) fn select_layer(a: &mut Animator, dt: f32) -> bool {
    let before = *a;
    if a.layer_active != a.layer_clip {
        // Whoever changes the clip has often set its time already, so the old one comes from the last tick.
        (a.layer_previous, a.layer_previous_time, a.layer_elapsed) = (a.layer_active, a.layer_active_time, 0.0);
        a.layer_active = a.layer_clip;
    }
    if a.layer_elapsed < a.layer_blend {
        a.layer_elapsed = (a.layer_elapsed + dt).min(a.layer_blend);
    }
    if a.layer_elapsed >= a.layer_blend {
        (a.layer_previous, a.layer_previous_time) = (Text(0), 0.0);
    }
    a.layer_active_time = a.layer_time;
    *a != before
}

/// Writes it if it is different.
pub(crate) fn commit_layer(world: &mut World, entity: Entity, a: &Animator) {
    if let Some(now) = world.table("animator").ok().and_then(|t| t.row_of(entity.index)).and_then(|row| aero_script::rows_mut::<Animator>(world).get_mut(row)) {
        *now = *a;
    }
}

/// `figure` is that of the job's person, and goes on.
pub(crate) fn eval_base_pose(job: &Job, figure: &mut Option<Figure>, ws: &mut WorkerScratch) {
    // Where the pose comes from: a change of that is smoothed.
    let mut source = Some(0);
    let rig = &job.rig;
    let skel = &rig.skeleton;
    ws.fit(skel.joint_count(), skel.morph_count());
    ws.out.reset_from(&skel.rest_soa);
    if let (Some(gait), Some(quad)) = (&job.quad_gait, &rig.quad) {
        quad.evaluate(skel, gait, &mut ws.model, &mut ws.out);
    } else if let Some(loco) = &job.loco {
        if rig.is_humanoid {
            evaluate_humanoid(skel, &loco.gait, &mut ws.out);
            // An edge or a small step isn't a jump yet.
            if job.base_move.is_some() {
                source = Some(2);
            } else if !loco.gait.grounded && (loco.gait.air_time > 0.1 || loco.gait.climb > 1.0) {
                source = Some(1);
            } else if let (Some(p), Some(f)) = (&job.person, figure.as_mut()) {
                if let Some((finder, style)) = &p.recorded {
                    if f.go(finder, style, &p.want, skel) {
                        f.write(finder, skel, &mut ws.out);
                        source = None;
                    }
                }
            }
        } else {
            let g = &loco.gait;
            let spd = (g.forward_speed * g.forward_speed + g.side_speed * g.side_speed).sqrt();
            let ws_ref = g.walk_speed.max(0.2);
            let rs_ref = g.run_speed.max(ws_ref + 0.5);
            let sample = |idx: usize, p: &mut Pose, looping: bool| {
                let dur = rig.clips[idx].duration().max(0.0);
                let t = if looping && dur > 0.0 { g.phase * dur } else { g.air_time.min(dur) };
                rig.clips[idx].sample_into(skel, t, looping, p);
            };
            let air_clip = if !g.grounded {
                if g.air_time < 0.3 { loco.jump.or(loco.fall) } else { loco.fall.or(loco.jump) }
            } else if g.land_time > 0.0 {
                loco.land
            } else {
                None
            };
            if let Some(ci) = air_clip {
                sample(ci, &mut ws.out, false);
            } else if g.crouching {
                if let Some(ci) = loco.crouch {
                    sample(ci, &mut ws.out, true);
                }
            } else if let (Some(i_c), Some(w_c), Some(r_c)) = (loco.idle, loco.walk, loco.run) {
                let w_idle = (1.0 - spd / ws_ref).clamp(0.0, 1.0);
                let w_run = ((spd - ws_ref) / (rs_ref - ws_ref)).clamp(0.0, 1.0);
                let w_walk = (1.0 - w_idle - w_run).max(0.0);
                sample(i_c, &mut ws.pose, true);
                let walk_pick = if g.forward_speed < -0.2 {
                    loco.back.unwrap_or(w_c)
                } else if g.side_speed.abs() > g.forward_speed.abs() * 1.2 {
                    if g.side_speed < 0.0 { loco.strafe_l.unwrap_or(w_c) } else { loco.strafe_r.unwrap_or(w_c) }
                } else {
                    w_c
                };
                sample(walk_pick, &mut ws.other, true);
                sample(r_c, &mut ws.third, true);
                blend_three(&ws.pose, &ws.other, &ws.third, w_idle, w_walk, w_run, &mut ws.out);
            } else if let Some(ci) = loco.walk.or(loco.idle).or(loco.run) {
                sample(ci, &mut ws.out, true);
            }
        }
    }
    if let Some((ci, time, looping)) = job.base_clip {
        rig.clips[ci].sample_into(skel, time, looping, &mut ws.pose);
        if let Some((pi, pt, pl, blend)) = job.prev_clip {
            rig.clips[pi].sample_into(skel, pt, pl, &mut ws.other);
            if let Some((oi, ot, share)) = job.older_clip {
                rig.clips[oi].sample_into(skel, ot, pl, &mut ws.third);
                crossfade(&ws.third, &ws.other, share, &mut ws.mixed);
                crossfade(&ws.mixed, &ws.pose, blend, &mut ws.out);
            } else {
                crossfade(&ws.other, &ws.pose, blend, &mut ws.out);
            }
        } else {
            ws.out.reset_from(&ws.pose);
        }
    } else if let Some(base) = &job.base_move {
        // Blend procedural humanoid move over locomotion/idle/previous move with smooth crossfade!
        // A recording says nothing about the face, so that stays as it was.
        let below = if matches!(base, Move::Recorded { .. }) { &ws.out } else { &skel.rest_soa };
        ws.pose.reset_from(below);
        if base.write(skel, &mut ws.pose) {
            if let (Some(a), Some(p), Some(f)) = (&job.afloat, &job.person, figure.as_mut()) {
                a.lay(&mut f.climb, p.want.dt, &mut ws.pose);
            }
            if let Some(r) = &job.rungs {
                skel.compute_model(&ws.pose, &mut ws.model);
                aero_anim::hold_on(skel, &mut ws.pose, &mut ws.model, r.hands, r.feet, r.part);
            }
            source = Some(if let Move::Recorded { moment, finder, .. } = base { 3 + finder.motions.take_of(*moment).map_or(0, |t| t.first) } else { 2 });
            if let Some((before, blend)) = &job.prev_move {
                ws.other.reset_from(&skel.rest_soa);
                if before.write(skel, &mut ws.other) {
                    crossfade(&ws.other, &ws.pose, *blend, &mut ws.out);
                } else {
                    ws.out.reset_from(&ws.pose);
                }
            } else {
                ws.out.reset_from(&ws.pose);
            }
        }
    }
    if job.mix.as_ref().is_some_and(|m| m.lay_over(job, ws)) {
        source = Some(MIXED);
    }
    if let (Some(p), Some(f)) = (&job.person, figure.as_mut()) {
        f.follow(source, p.want.dt, &mut ws.out);
        if job.afloat.is_some() {
            f.soften();
        }
    }
}

pub(crate) fn commit_animator(world: &mut World, entity: Entity, a: &Animator, next: &Animator, time: f32, ended: u32) {
    for (field, before, after) in [
        ("active", a.active, next.active),
        ("active_shape", a.active_shape, next.active_shape),
        ("previous", a.previous, next.previous),
        ("older", a.older, next.older),
    ] {
        if before != after {
            let _ = world.set(entity, "animator", field, &Value::Text(after));
        }
    }
    for (field, before, after) in [
        ("previous_time", a.previous_time, next.previous_time),
        ("blend_elapsed", a.blend_elapsed, next.blend_elapsed),
        ("older_time", a.older_time, next.older_time),
        ("older_share", a.older_share, next.older_share),
    ] {
        if before != after {
            let _ = world.set(entity, "animator", field, &Value::F32(after));
        }
    }
    if time != a.time {
        let _ = world.set(entity, "animator", "time", &Value::F32(time));
    }
    if ended != a.ended {
        let _ = world.set(entity, "animator", "ended", &Value::U32(ended));
    }
}

/// How the large bones of an animal that may fall are turned and shifted from their rest, seen from its place: in the last
/// tick, and in the one before if that is known.
pub(crate) type Large = [Vec<(Quat, Vec3)>; 2];

/// Where somebody looked in the last tick.
#[derive(Clone, Copy, Default)]
pub(crate) struct Heading {
    pub generation: u32,
    pub yaw: f32,
    /// How an animal goes, without jerks: forward, to the side, turning, and how much it is in the air.
    pub pace: [f32; 4],
    pub gaze: Gaze,
    /// Progress of the extra knee bend, independent of the recording.
    pub crouch: f32,
}

pub(crate) fn encode_state(
    last_pos: &BTreeMap<u32, (u32, Vec3)>,
    last_yaw: &BTreeMap<u32, Heading>,
    springs: &BTreeMap<u32, Springs>,
    figures: &BTreeMap<u32, (u32, Text, Figure)>,
    hangs: &BTreeMap<u32, (u32, Hang)>,
    beasts: &BTreeMap<u32, (u32, Large)>,
) -> Vec<u8> {
    let mut b = Vec::from(*STATE_MAGIC);
    b.extend_from_slice(&(last_pos.len() as u32).to_le_bytes());
    for (&idx, &(gen, p)) in last_pos {
        b.extend_from_slice(&idx.to_le_bytes());
        b.extend_from_slice(&gen.to_le_bytes());
        for v in [p.x, p.y, p.z] { b.extend_from_slice(&v.to_le_bytes()); }
    }
    b.extend_from_slice(&(last_yaw.len() as u32).to_le_bytes());
    for (&idx, h) in last_yaw {
        b.extend_from_slice(&idx.to_le_bytes());
        b.extend_from_slice(&h.generation.to_le_bytes());
        for v in [h.yaw, h.pace[0], h.pace[1], h.pace[2], h.pace[3]] { b.extend_from_slice(&v.to_le_bytes()); }
        b.extend_from_slice(&h.crouch.to_le_bytes());
        for v in [h.gaze.eyes, h.gaze.head] {
            v.to_array().iter().for_each(|n| b.extend_from_slice(&n.to_le_bytes()));
        }
    }
    b.extend_from_slice(&(springs.len() as u32).to_le_bytes());
    for (&idx, one) in springs {
        b.extend_from_slice(&idx.to_le_bytes());
        one.save(&mut b);
    }
    b.extend_from_slice(&(figures.len() as u32).to_le_bytes());
    for (&idx, (gen, style, figure)) in figures {
        for v in [idx, *gen, style.0] { b.extend_from_slice(&v.to_le_bytes()); }
        figure.save(&mut b);
    }
    b.extend_from_slice(&(hangs.len() as u32).to_le_bytes());
    for (&idx, (gen, hang)) in hangs {
        for v in [idx, *gen] { b.extend_from_slice(&v.to_le_bytes()); }
        hang.save(&mut b);
    }
    b.extend_from_slice(&(beasts.len() as u32).to_le_bytes());
    for (&idx, (gen, large)) in beasts {
        for v in [idx, *gen] { b.extend_from_slice(&v.to_le_bytes()); }
        for bones in large {
            b.extend_from_slice(&(bones.len() as u32).to_le_bytes());
            for (q, p) in bones {
                for v in [q.x, q.y, q.z, q.w, p.x, p.y, p.z] { b.extend_from_slice(&v.to_le_bytes()); }
            }
        }
    }
    b
}

pub(crate) fn decode_state(
    bytes: &[u8],
    last_pos: &mut BTreeMap<u32, (u32, Vec3)>,
    last_yaw: &mut BTreeMap<u32, Heading>,
    springs: &mut BTreeMap<u32, Springs>,
    figures: &mut BTreeMap<u32, (u32, Text, Figure)>,
    hangs: &mut BTreeMap<u32, (u32, Hang)>,
    beasts: &mut BTreeMap<u32, (u32, Large)>,
) -> Result<(), String> {
    if bytes.is_empty() { return Ok(()); }
    // Saves from before heads turned, and from before there were several spring chains.
    let legacy = bytes.starts_with(b"AAN8");
    let has_old_springs = legacy || bytes.starts_with(b"AAN9");
    if !has_old_springs && !bytes.starts_with(STATE_MAGIC) {
        return Err("bad animation state header".into());
    }
    let mut at = 4usize;
    let r_u32 = |at: &mut usize| -> Result<u32, String> {
        let s = bytes.get(*at..*at + 4).ok_or("truncated animation state")?;
        *at += 4;
        Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
    };
    let r_f32 = |at: &mut usize| Ok::<f32, String>(f32::from_bits(r_u32(at)?));
    let np = r_u32(&mut at)?;
    if np > 100_000 { return Err("too many saved animation positions".into()); }
    for _ in 0..np {
        let (idx, gen) = (r_u32(&mut at)?, r_u32(&mut at)?);
        let p = Vec3::new(r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?);
        last_pos.insert(idx, (gen, p));
    }
    let ny = r_u32(&mut at)?;
    if ny > 100_000 { return Err("too many saved animation yaws".into()); }
    for _ in 0..ny {
        let (idx, generation, yaw) = (r_u32(&mut at)?, r_u32(&mut at)?, r_f32(&mut at)?);
        let pace = [r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?];
        let crouch = if legacy { 0.0 } else { r_f32(&mut at)? };
        if !(0.0..=1.0).contains(&crouch) { return Err("bad saved crouch".into()); }
        let mut gaze = Gaze::default();
        if !legacy {
            for v in [&mut gaze.eyes, &mut gaze.head] {
                *v = Vec3::new(r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?);
                if !v.is_finite() || !(0.0..=1.0).contains(&v.z) { return Err("bad saved gaze".into()); }
            }
        }
        last_yaw.insert(idx, Heading { generation, yaw, pace, gaze, crouch });
    }
    let ns = r_u32(&mut at)?;
    if ns > 100_000 { return Err("too many saved spring states".into()); }
    for _ in 0..ns {
        let idx = r_u32(&mut at)?;
        if has_old_springs {
            // They swing in again.
            let _generation = r_u32(&mut at)?;
            at = at.saturating_add(r_u32(&mut at)? as usize);
            let count = r_u32(&mut at)?;
            (0..count.min(65) * 6).try_for_each(|_| r_u32(&mut at).map(drop))?;
            continue;
        }
        springs.insert(idx, Springs::load(|| r_u32(&mut at))?);
    }
    let nf = r_u32(&mut at)?;
    if nf > 100_000 { return Err("too many saved figures".into()); }
    for _ in 0..nf {
        let (idx, gen, style) = (r_u32(&mut at)?, r_u32(&mut at)?, r_u32(&mut at)?);
        let figure = bytes.get(at..at + aero_anim::FIGURE_SAVED).and_then(Figure::load).ok_or("bad saved figure")?;
        at += aero_anim::FIGURE_SAVED;
        figures.insert(idx, (gen, Text(style), figure));
    }
    let nh = r_u32(&mut at)?;
    if nh > 100_000 { return Err("too much saved cloth".into()); }
    for _ in 0..nh {
        let (idx, gen) = (r_u32(&mut at)?, r_u32(&mut at)?);
        let (hang, long) = bytes.get(at..).and_then(Hang::load).ok_or("bad saved cloth")?;
        at += long;
        hangs.insert(idx, (gen, hang));
    }
    let nb = r_u32(&mut at)?;
    if nb > 100_000 { return Err("too many saved animals".into()); }
    for _ in 0..nb {
        let (idx, gen) = (r_u32(&mut at)?, r_u32(&mut at)?);
        let mut large = Large::default();
        for bones in &mut large {
            let count = r_u32(&mut at)?;
            if count > 64 { return Err("too many saved bones".into()); }
            for _ in 0..count {
                let turn = Quat::new(r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?);
                bones.push((turn, Vec3::new(r_f32(&mut at)?, r_f32(&mut at)?, r_f32(&mut at)?)));
            }
        }
        beasts.insert(idx, (gen, large));
    }
    Ok(())
}

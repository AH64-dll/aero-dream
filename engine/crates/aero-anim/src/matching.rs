//! Finds the moment of a recording that fits what a figure does and wants to do next, and goes on from there without a
//! jump. This is "motion matching": nobody says which recording follows which.
use crate::character::*;
use crate::hands::{Hand, HAND_WORDS};
use crate::motions::*;
use crate::skeleton::{Pose, Skeleton};
use crate::sway::Sway;
use aero_math::{atan2, cos, exp, sin, Affine, Quat, Vec3};

/// Feet (6), their speed (6), hips' speed (3), path (6), view (6), flight (1), travel (2), support (1) and lean (1).
const WIDTH: usize = 32;
const FEET: usize = 0;
const FEET_SPEED: usize = 6;
const HIPS_SPEED: usize = 12;
const AHEAD: usize = 15;
const VIEW: usize = 21;
const FLIGHT: usize = 27;
const TRAVEL: usize = 28;
const SUPPORT: usize = 30;
const LEAN: usize = 31;
type Traits = [f32; WIDTH];
/// How many moments ahead the path is compared.
const LATER: [usize; 3] = [10, 20, 30];
/// The last moments of a take are too near to its end to begin there: so many, or a quarter of a short take.
const TAIL: usize = 20;
const SMALL: usize = 16;
const LARGE: usize = 4;
/// Seconds between two searches of a figure.
const PATIENCE: f32 = 0.1;
/// Half of a jump between two recordings is gone after so many seconds.
const HALF_LIFE: f32 = 0.09;
/// The middle of a body is so high above its soles.
const MIDDLE: f32 = 0.9;

#[derive(Clone, Copy)]
struct Bounds {
    low: Traits,
    high: Traits,
}

struct Section {
    style: String,
    first: usize,
    /// Moments that may be chosen.
    count: usize,
    /// Its first block of `SMALL` moments, and its first one of `LARGE` of those.
    small: usize,
    large: usize,
}

/// Recordings that can be searched.
pub struct Finder {
    pub motions: Motions,
    traits: Vec<Traits>,
    middle: Traits,
    scale: Traits,
    small: Vec<Bounds>,
    large: Vec<Bounds>,
    sections: Vec<Section>,
    /// How high the pelvis of the common body is.
    pelvis: f32,
}

/// The part of a take's name before the first underscore.
pub fn style_of(take: &str) -> &str {
    take.split_once('_').map_or(take, |(style, _)| style)
}

fn local(v: Vec3, heading: f32) -> Vec3 {
    let (s, c) = (sin(heading), cos(heading));
    Vec3::new(c * v.x - s * v.z, v.y, s * v.x + c * v.z)
}

fn ahead(heading: f32) -> Vec3 {
    Vec3::new(-sin(heading), 0.0, -cos(heading))
}

#[inline]
fn apart(a: &Traits, b: &Traits) -> f32 {
    let mut lanes = [0.0f32; 8];
    for k in 0..WIDTH / 8 {
        for i in 0..8 {
            let d = a[k * 8 + i] - b[k * 8 + i];
            lanes[i] += d * d;
        }
    }
    lanes.iter().sum()
}

/// How near a box is at best.
#[inline]
fn apart_from(a: &Traits, b: &Bounds) -> f32 {
    let mut lanes = [0.0f32; 8];
    for k in 0..WIDTH / 8 {
        for i in 0..8 {
            let v = a[k * 8 + i];
            let d = (b.low[k * 8 + i] - v).max(v - b.high[k * 8 + i]).max(0.0);
            lanes[i] += d * d;
        }
    }
    lanes.iter().sum()
}

fn around(all: &[Traits]) -> Bounds {
    let mut out = Bounds { low: [f32::MAX; WIDTH], high: [f32::MIN; WIDTH] };
    for t in all {
        for i in 0..WIDTH {
            out.low[i] = out.low[i].min(t[i]);
            out.high[i] = out.high[i].max(t[i]);
        }
    }
    out
}

impl Finder {
    pub fn new(motions: Motions) -> Finder {
        let (skeleton, _) = humanoid_skeleton();
        let mut feet = Vec::with_capacity(motions.len());
        let mut lean = Vec::with_capacity(motions.len());
        for m in 0..motions.len() {
            let pelvis = Affine { position: motions.pelvis_at(m), rotation: motions.turn_at(m, H_PELVIS), scale: Vec3::ONE };
            let end_of = |bones: [usize; 3]| bones.iter().fold(pelvis, |above, bone| {
                above.child(&Affine { position: skeleton.bind_local[*bone].position, rotation: motions.turn_at(m, *bone), scale: Vec3::ONE })
            }).position;
            let neck = end_of([H_TORSO, H_CHEST, H_NECK]);
            let offset = neck - pelvis.position;
            lean.push(Vec3::new(offset.x, 0.0, offset.z).length());
            feet.push([end_of([H_THIGH_L, H_SHIN_L, H_FOOT_L]), end_of([H_THIGH_R, H_SHIN_R, H_FOOT_R])]);
        }
        let mut traits = vec![[0.0; WIDTH]; motions.len()];
        for take in &motions.takes {
            let (first, end) = (take.first as usize, (take.first + take.count) as usize);
            for m in first..end {
                let [x, z, heading] = motions.path_at(m);
                let at = Vec3::new(x, 0.0, z);
                // Where something is, seen from this moment.
                let seen = |other: usize, v: Vec3| {
                    let [x, z, h] = motions.path_at(other);
                    local(Vec3::new(x, 0.0, z) + local(v, -h) - at, heading)
                };
                let (a, b) = (m.max(first + 1) - 1, (m + 1).min(end - 1));
                let speed = RATE / (b - a).max(1) as f32;
                let t = &mut traits[m];
                for side in 0..2 {
                    put(t, FEET + side * 3, feet[m][side]);
                    put(t, FEET_SPEED + side * 3, (seen(b, feet[b][side]) - seen(a, feet[a][side])) * speed);
                }
                put(t, HIPS_SPEED, (seen(b, motions.pelvis_at(b)) - seen(a, motions.pelvis_at(a))) * speed);
                // A sprint start and a walk can cover the same distance. Look at support
                // throughout a step, including just before the candidate frame.
                let (lo, hi) = (m.max(first + 10) - 10, (m + 14).min(end - 1));
                let mut air = 0;
                let mut both = 0;
                for frame in lo..=hi {
                    match motions.stands_at(frame) & 3 {
                        0 => air += 1,
                        3 => both += 1,
                        _ => {}
                    }
                }
                t[LEAN] = lean[m..=hi].iter().copied().fold(0.0, f32::max);
                let count = (hi - lo + 1) as f32;
                t[FLIGHT] = (air as f32 * 6.0 / count).min(1.0);
                t[SUPPORT] = both as f32 / count;
                let v = (seen(hi, Vec3::ZERO) - seen(lo, Vec3::ZERO)) * (RATE / (hi - lo).max(1) as f32);
                (t[TRAVEL], t[TRAVEL + 1]) = (v.x, v.z);
                for (k, later) in LATER.iter().enumerate() {
                    // Beyond the end it is taken to go on as it did there.
                    let l = (m + later).min(end - 1);
                    let before = l.max(first + 6) - 6;
                    let to = seen(l, Vec3::ZERO);
                    let to = to + (to - seen(before, Vec3::ZERO)) * ((m + later - l) as f32 / (l - before).max(1) as f32);
                    let view = ahead(motions.path_at(l)[2] - heading);
                    (t[AHEAD + k * 2], t[AHEAD + k * 2 + 1]) = (to.x, to.z);
                    (t[VIEW + k * 2], t[VIEW + k * 2 + 1]) = (view.x, view.z);
                }
            }
        }
        // Each kind of thing gets one scale, so that its parts keep their proportions.
        let count = traits.len().max(1) as f32;
        let (mut middle, mut scale) = ([0.0; WIDTH], [0.0; WIDTH]);
        let kinds: [(usize, usize, f32); 11] = [
            (0, 3, 0.75), (3, 3, 0.75), (6, 3, 1.0), (9, 3, 1.0), (12, 3, 1.0),
            (15, 2, 1.0), (17, 2, 1.0), (19, 2, 1.0), (21, 2, 1.5), (23, 2, 1.5), (25, 2, 1.5),
        ];
        for (first, long, weight) in kinds {
            let mut spread = 0.0;
            for i in first..first + long {
                middle[i] = traits.iter().map(|t| t[i]).sum::<f32>() / count;
                spread += (traits.iter().map(|t| (t[i] - middle[i]) * (t[i] - middle[i])).sum::<f32>() / count).sqrt();
            }
            scale[first..first + long].fill(weight / (spread / long as f32).max(1e-3));
        }
        scale[LEAN] = 24.0;
        scale[FLIGHT] = 4.0;
        scale[SUPPORT] = 3.0;
        scale[TRAVEL..TRAVEL + 2].fill(2.0);
        for t in &mut traits {
            for i in 0..WIDTH {
                t[i] = (t[i] - middle[i]) * scale[i];
            }
        }
        let (mut small, mut large, mut sections) = (Vec::new(), Vec::new(), Vec::new());
        for take in &motions.takes {
            let (first, count) = (take.first as usize, (take.count as usize - TAIL.min(take.count as usize / 4)).max(1));
            sections.push(Section { style: style_of(&take.name).to_string(), first, count, small: small.len(), large: large.len() });
            for block in traits[first..first + count].chunks(SMALL * LARGE) {
                large.push(around(block));
                small.extend(block.chunks(SMALL).map(around));
            }
        }
        let pelvis = skeleton.bind_model[H_PELVIS].position.y;
        Finder { motions, traits, middle, scale, small, large, sections, pelvis }
    }

    /// One recorded pose, for a body with legs of another length.
    pub fn pose(&self, moment: usize, part: f32, skeleton: &Skeleton, pose: &mut Pose) {
        self.motions.sample(moment, part, pose);
        let legs = (skeleton.bind_model[H_PELVIS].position.y + MIDDLE) / (self.pelvis + MIDDLE);
        pose.px[H_PELVIS] *= legs;
        pose.py[H_PELVIS] = (pose.py[H_PELVIS] + MIDDLE) * legs - MIDDLE;
        pose.pz[H_PELVIS] *= legs;
    }

    pub fn has_style(&self, style: &str) -> bool {
        self.sections.iter().any(|s| s.style == style)
    }

    /// The moment nearest to what is asked for, if it is nearer than `limit`.
    fn nearest(&self, asked: &Traits, style: &str, limit: f32) -> Option<(usize, f32)> {
        let (mut best, mut found) = (limit, None);
        for s in self.sections.iter().filter(|s| s.style == style) {
            for l in 0..s.count.div_ceil(SMALL * LARGE) {
                if apart_from(asked, &self.large[s.large + l]) >= best {
                    continue;
                }
                for b in l * LARGE..((l + 1) * LARGE).min(s.count.div_ceil(SMALL)) {
                    if apart_from(asked, &self.small[s.small + b]) >= best {
                        continue;
                    }
                    for m in s.first + b * SMALL..s.first + ((b + 1) * SMALL).min(s.count) {
                        let cost = apart(asked, &self.traits[m]);
                        if cost < best {
                            (best, found) = (cost, Some((m, cost)));
                        }
                    }
                }
            }
        }
        found
    }

    /// Metres in a second along the path, seen from the body.
    pub fn speed_at(&self, moment: usize) -> Vec3 {
        let Some(take) = self.motions.take_of(moment) else { return Vec3::ZERO };
        let (first, last) = (take.first as usize, (take.first + take.count) as usize - 1);
        let (a, b) = (moment.max(first + 3) - 3, (moment + 3).min(last));
        let ([ax, az, _], [bx, bz, _]) = (self.motions.path_at(a), self.motions.path_at(b));
        local(Vec3::new(bx - ax, 0.0, bz - az), self.motions.path_at(moment)[2]) * (RATE / (b - a).max(1) as f32)
    }

    fn scaled(&self, traits: &mut Traits, first: usize) {
        for i in first..WIDTH {
            traits[i] = (traits[i] - self.middle[i]) * self.scale[i];
        }
    }
}

fn put(t: &mut Traits, at: usize, v: Vec3) {
    (t[at], t[at + 1], t[at + 2]) = (v.x, v.y, v.z);
}

/// What a figure does in a tick, in the world.
#[derive(Clone, Copy, Debug, Default)]
pub struct Want {
    pub at: Vec3,
    pub velocity: Vec3,
    /// The velocity that it is about to have.
    pub wish: Vec3,
    pub heading: f32,
    /// Radians in a second.
    pub turning: f32,
    /// How high and how steep the ground is under each foot, against the ground under the body.
    pub ground: Option<[(f32, Vec3); 2]>,
    /// It stands, instead of being in the air.
    pub grounded: bool,
    /// Metres that it sinks into its knees.
    pub dip: f32,
    pub dt: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Foot {
    /// Where the ball of the foot is.
    ball: Vec3,
    /// Where it stands, as long as it does.
    held: Option<Vec3>,
    /// How far it is from where the recording would have it.
    off: Vec3,
    lift: f32,
    slope: Vec3,
    /// Which way it points in the world while it stands.
    way: f32,
    /// How far it is turned from where the recording would have it.
    turned: f32,
    /// How much of a step is done that no recording has. 0 while there is none.
    step: f32,
}

/// Seconds of a step that no recording has.
const STEP: f32 = 0.26;

/// A moving figure: what of the recordings it does, and the rest of the last jump between two of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Figure {
    /// 0 for none. Another number than before means that poses come from elsewhere now.
    source: u32,
    moment: u32,
    part: f32,
    wait: f32,
    /// How fast the recording runs.
    rate: f32,
    /// The last two poses, the newer one first.
    was: [([[u16; 3]; MOVED], Vec3); 2],
    known: u32,
    /// What has to be added to the pose, and how fast that changes.
    off: [(Vec3, Vec3); MOVED],
    off_pelvis: (Vec3, Vec3),
    is_settled: bool,
    /// Half of a jump is gone after so many seconds.
    half: f32,
    /// How far the hips are turned out of the way of the chest, because the recording goes in another direction.
    slant: f32,
    /// How high the body is, as if it went up a step gradually.
    high: f32,
    feet: [Foot; 2],
    /// What its hands are on.
    pub hands: [Hand; 2],
    /// By how much its steps are longer than recorded.
    stretch: f32,
    /// How far up it swims, in radians.
    pub climb: f32,
    /// How it gives way to blows. `stand` lowers the body by its `sink`.
    pub sway: Sway,
}

impl Default for Figure {
    fn default() -> Figure {
        Figure {
            source: 0, moment: 0, part: 0.0, wait: 0.0, rate: 1.0, was: [([[0; 3]; MOVED], Vec3::ZERO); 2], known: 0,
            off: [(Vec3::ZERO, Vec3::ZERO); MOVED], off_pelvis: (Vec3::ZERO, Vec3::ZERO), is_settled: true, half: HALF_LIFE, slant: 0.0, high: f32::NAN,
            feet: [Foot::default(); 2], hands: [Hand::default(); 2], stretch: 0.0, climb: 0.0, sway: Sway::default(),
        }
    }
}

/// A turn as an axis times an angle, the short way around.
fn log(q: Quat) -> Vec3 {
    let q = if q.w < 0.0 { Quat::new(-q.x, -q.y, -q.z, -q.w) } else { q };
    let v = q.vector();
    let long = v.length();
    if long < 1e-4 { v * 2.0 } else { v * (2.0 * atan2(long, q.w) / long) }
}

fn turn_by(v: Vec3) -> Quat {
    let angle = v.length();
    if angle < 1e-4 {
        return Quat::new(v.x * 0.5, v.y * 0.5, v.z * 0.5, 1.0).normalize();
    }
    let s = sin(angle * 0.5) / angle;
    Quat::new(v.x * s, v.y * s, v.z * s, cos(angle * 0.5))
}

/// Goes back to nothing without a jerk.
fn fade(v: &mut (Vec3, Vec3), rate: f32, left: f32, dt: f32) {
    let j = v.1 + v.0 * rate;
    *v = ((v.0 + j * dt) * left, (v.1 - j * (rate * dt)) * left);
}

fn turn(pose: &Pose, bone: usize) -> Quat {
    Quat::new(pose.rx[bone], pose.ry[bone], pose.rz[bone], pose.rw[bone])
}

fn set_turn(pose: &mut Pose, bone: usize, q: Quat) {
    (pose.rx[bone], pose.ry[bone], pose.rz[bone], pose.rw[bone]) = (q.x, q.y, q.z, q.w);
}

const RECORDED: u32 = 1;
/// The last pose is that of a body that physics had moved.
const FALLEN: u32 = u32::MAX - 1;
const SLOW: f32 = 0.2;


impl Figure {
    /// Which feet stand still on the ground.
    pub fn planted(&self) -> [bool; 2] {
        [self.feet[0].held.is_some(), self.feet[1].held.is_some()]
    }

    /// Where on the ground its feet are, for whoever looks how high it is there.
    pub fn balls(&self) -> Option<[Vec3; 2]> {
        (self.known > 0).then(|| [self.feet[0].ball, self.feet[1].ball])
    }

    /// From now on its recordings are other ones.
    pub fn elsewhere(&mut self) {
        self.source = u32::MAX;
    }

    /// Goes on from where physics left the body: `bones` are turns and places in the world, as `body_from_ragdoll` gives
    /// them, and `body` is where the body is now.
    pub fn take_over(&mut self, bones: &[(Quat, Vec3)], body: &Affine, skeleton: &Skeleton) {
        if bones.len() < MOVED {
            return;
        }
        let back = body.rotation.conjugate();
        let mut turns = [[0; 3]; MOVED];
        for bone in 0..MOVED {
            let above = skeleton.parents[bone] as usize;
            let own = if above < MOVED { bones[above].0.conjugate() * bones[bone].0 } else { back * bones[bone].0 };
            turns[bone] = pack_turn(own.normalize());
        }
        let (turn, at) = bones[H_PELVIS];
        let pelvis = back * (turn * skeleton.bind_model[H_PELVIS].position + at - body.position);
        *self = Figure { source: FALLEN, was: [(turns, pelvis); 2], known: 1, ..Figure::default() };
    }

    /// The 11 bones that physics moves, in the last pose or the one before it: how each is turned and shifted in the world.
    pub fn large_bones(&self, before: bool, body: &Affine, skeleton: &Skeleton) -> Option<[(Quat, Vec3); RAGDOLL_BONES.len()]> {
        if self.known < 1 + before as u32 {
            return None;
        }
        let (turns, pelvis) = &self.was[before as usize];
        let mut model = [Affine::IDENTITY; MOVED];
        for bone in 0..MOVED {
            let above = skeleton.parents[bone] as usize;
            let rotation = unpack_turn(turns[bone]);
            model[bone] = if above < MOVED {
                model[above].child(&Affine { position: skeleton.bind_local[bone].position, rotation, scale: Vec3::ONE })
            } else {
                Affine { position: body.position + body.rotation * *pelvis, rotation: body.rotation * rotation, scale: Vec3::ONE }
            };
        }
        Some(RAGDOLL_BONES.map(|b| (model[b].rotation, model[b].position - model[b].rotation * skeleton.bind_model[b].position)))
    }

    /// How fast it goes through the recording, against how fast that was.
    pub fn rate(&self) -> f32 {
        self.rate
    }

    /// The moment of the recordings that it shows, if it does.
    pub fn moment(&self) -> Option<usize> {
        (self.source == RECORDED).then_some(self.moment as usize)
    }

    /// Goes on in the recordings, or to a better place there. False if there are none of this style.
    pub fn go(&mut self, finder: &Finder, style: &str, want: &Want, skeleton: &Skeleton) -> bool {
        let was_recorded = self.source == RECORDED && (self.moment as usize) < finder.motions.len();
        let legs = (skeleton.bind_model[H_PELVIS].position.y + MIDDLE) / (finder.pelvis + MIDDLE);
        let mut must = !was_recorded || !finder.motions.take_of(self.moment as usize).is_some_and(|t| style_of(&t.name) == style);
        let speed = Vec3::new(want.velocity.x, 0.0, want.velocity.z).length();
        if was_recorded {
            let recorded = finder.speed_at(self.moment as usize).length() * legs;
            let rate = if recorded > 0.3 && speed > 0.2 { (speed / recorded).clamp(0.8, 1.38) } else { 1.0 };
            self.rate += (rate - self.rate) * (want.dt * 8.0).min(1.0);
            self.part += want.dt * RATE * self.rate;
            while self.part >= 1.0 {
                self.part -= 1.0;
                let next = finder.motions.next(self.moment as usize) as u32;
                must |= next == self.moment;
                self.moment = next;
            }
        }
        self.wait -= want.dt;
        let slant = if was_recorded { self.slant_for(finder, want) } else { 0.0 };
        self.slant += (slant - self.slant) * (want.dt * 8.0).min(1.0);
        // Don't wait out the search interval with both feet locked behind a moving body.
        let leaving = was_recorded && speed > 0.35 && self.feet.iter().all(|foot| foot.held.is_some())
            && finder.speed_at(self.moment as usize).length() * legs < 0.15;
        if !must && !leaving && self.wait > 0.0 {
            return true;
        }
        self.wait = PATIENCE;
        let mut asked = if was_recorded { finder.traits[self.moment as usize] } else { self.stance(want, finder, skeleton) };
        // It nears the wished velocity like a person does. A game may be quicker than that.
        let (now, wish) = (local(want.velocity, want.heading) * (1.0 / legs), local(want.wish, want.heading) * (1.0 / legs));
        if was_recorded {
            // What is seen is as fast as the game wants it, not as the recording was.
            let own = finder.speed_at(self.moment as usize).length();
            let faster = if own > 0.3 { (now.length() / own).clamp(0.5, 3.0) } else { 1.0 };
            for i in FEET_SPEED..HIPS_SPEED {
                let raw = asked[i] / finder.scale[i] + finder.middle[i];
                asked[i] = (raw * faster - finder.middle[i]) * finder.scale[i];
            }
            for (i, v) in [(HIPS_SPEED, now.x), (HIPS_SPEED + 2, now.z)] {
                asked[i] = (v - finder.middle[i]) * finder.scale[i];
            }
        }
        if leaving {
            // Choose a frame already swinging one leg. Let inertia bring the other from idle.
            let side = if (self.feet[0].ball - self.feet[1].ball).dot(want.velocity) < 0.0 { 0 } else { 1 };
            for (axis, v) in [(0, now.x), (2, now.z)] {
                let i = FEET_SPEED + side * 3 + axis;
                asked[i] = (1.6 * v - finder.middle[i]) * finder.scale[i];
            }
        }
        if now.length().max(wish.length()) < 0.05 {
            // Recordings also stop in the middle of a stride. Whoever stays there stands at ease.
            for (side, bone) in [H_FOOT_L, H_FOOT_R].into_iter().enumerate() {
                let mut ease = [0.0; WIDTH];
                put(&mut ease, FEET + side * 3, skeleton.bind_model[bone].position);
                for i in FEET + side * 3..FEET + side * 3 + 3 {
                    asked[i] = (ease[i] - finder.middle[i]) * finder.scale[i];
                }
            }
        }
        // Up to a brisk walk there should always be a supporting foot. A faster
        // recording has a flight phase. Smooth the preference across the change.
        let pace = Vec3::new(now.x, 0.0, now.z).length();
        let running = ((pace - 1.65) / 0.65).clamp(0.0, 1.0);
        asked[LEAN] = 0.04 + 0.06 * running;
        asked[FLIGHT] = running;
        asked[SUPPORT] = (1.0 - pace * 2.0).max(0.13 * (1.0 - running));
        (asked[TRAVEL], asked[TRAVEL + 1]) = (now.x, now.z);
        // Nobody was recorded who turns on the spot: `stand` makes the steps for it.
        let spot = (now.length().max(wish.length()) * 2.0).min(1.0);
        for (k, later) in LATER.iter().enumerate() {
            let t = *later as f32 / RATE;
            let (left, turned) = (1.0 - exp(-6.0 * t), (1.0 - exp(-5.0 * t)) / 5.0);
            let to = wish * t + (now - wish) * (left / 6.0);
            let view = ahead(want.turning * turned * spot);
            (asked[AHEAD + k * 2], asked[AHEAD + k * 2 + 1]) = (to.x, to.z);
            (asked[VIEW + k * 2], asked[VIEW + k * 2 + 1]) = (view.x, view.z);
        }
        finder.scaled(&mut asked, AHEAD);
        // To go on as it is costs nothing, so something else has to be clearly better.
        let limit = if must { f32::MAX } else { apart(&asked, &finder.traits[self.moment as usize]) * 0.8 - 0.45 };
        let Some((moment, _)) = finder.nearest(&asked, style, limit) else { return !must };
        if !must && moment.abs_diff(self.moment as usize) < 6 {
            return true;
        }
        (self.moment, self.part) = (moment as u32, 0.0);
        self.source = u32::MAX;
        self.slant = self.slant_for(finder, want);
        // On a cut, the old offsets are finished. Supply the incoming velocities
        // for follow() so it doesn't add two swings together for the first tick.
        if self.known > 0 {
            let m = &finder.motions;
            let next = m.next(moment);
            let per = RATE * self.rate;
            for bone in 0..MOVED {
                let delta = m.turn_at(next, bone) * m.turn_at(moment, bone).conjugate();
                self.off[bone].1 = log(delta) * per;
            }
            let travel = (m.pelvis_at(next) - m.pelvis_at(moment)) * (legs * per);
            self.off_pelvis.1 = heading_turn(self.slant) * travel;
        }
        true
    }

    /// How far the way of a figure is from that of its recording, if they can be brought together.
    fn slant_for(&self, finder: &Finder, want: &Want) -> f32 {
        let (own, asked) = (finder.speed_at(self.moment as usize), local(want.velocity, want.heading));
        if Vec3::new(asked.x, 0.0, asked.z).length() < 0.4 || own.length() < 0.4 {
            return 0.0;
        }
        let off = angle_to(atan2(-own.x, -own.z), atan2(-asked.x, -asked.z));
        // Ease out on a near-reversal instead of snapping from a radian to zero.
        off * (1.0 - aero_math::smoothstep(0.85, 1.35, off.abs()))
    }

    /// The first traits, from the last two poses.
    fn stance(&self, want: &Want, finder: &Finder, skeleton: &Skeleton) -> Traits {
        let mut t = [0.0; WIDTH];
        let now = local(want.velocity, want.heading);
        if self.known < 2 || want.dt <= 0.0 {
            for side in 0..2 {
                put(&mut t, FEET + side * 3, skeleton.bind_model[[H_FOOT_L, H_FOOT_R][side]].position);
                put(&mut t, FEET_SPEED + side * 3, now);
            }
            put(&mut t, HIPS_SPEED, now);
        } else {
            let foot = |pose: usize, bones: [usize; 3]| {
                let (turns, pelvis) = &self.was[pose];
                let start = Affine { position: *pelvis, rotation: unpack_turn(turns[H_PELVIS]), scale: Vec3::ONE };
                bones.iter().fold(start, |above, bone| {
                    above.child(&Affine { position: skeleton.bind_local[*bone].position, rotation: unpack_turn(turns[*bone]), scale: Vec3::ONE })
                }).position
            };
            for (side, bones) in [[H_THIGH_L, H_SHIN_L, H_FOOT_L], [H_THIGH_R, H_SHIN_R, H_FOOT_R]].into_iter().enumerate() {
                let (a, b) = (foot(1, bones), foot(0, bones));
                put(&mut t, FEET + side * 3, b);
                put(&mut t, FEET_SPEED + side * 3, (b - a) * (1.0 / want.dt) + now);
            }
            put(&mut t, HIPS_SPEED, (self.was[0].1 - self.was[1].1) * (1.0 / want.dt) + now);
        }
        let end = AHEAD;
        for i in 0..end {
            t[i] = (t[i] - finder.middle[i]) * finder.scale[i];
        }
        t
    }

    /// Writes the recorded pose. Bones that recordings don't move stay as they are.
    pub fn write(&self, finder: &Finder, skeleton: &Skeleton, pose: &mut Pose) {
        finder.pose(self.moment as usize, self.part, skeleton, pose);
        if self.slant.abs() > 1e-3 {
            // The hips and legs go where the figure goes, and the back turns the chest to where it looks.
            let (whole, half) = (heading_turn(self.slant), heading_turn(self.slant * 0.5));
            let hips = turn(pose, H_PELVIS);
            let back = hips * turn(pose, H_TORSO);
            let chest = back * turn(pose, H_CHEST);
            let at = whole * Vec3::new(pose.px[H_PELVIS], pose.py[H_PELVIS], pose.pz[H_PELVIS]);
            (pose.px[H_PELVIS], pose.pz[H_PELVIS]) = (at.x, at.z);
            let (hips, back) = (whole * hips, half * back);
            set_turn(pose, H_PELVIS, hips.normalize());
            set_turn(pose, H_TORSO, (hips.conjugate() * back).normalize());
            set_turn(pose, H_CHEST, (back.conjugate() * chest).normalize());
        }
    }

    /// Lets a pose follow the last one without a jump. `source` says where it comes from: `None` for the recordings,
    /// else a number of the caller. Whenever that changes, the difference is kept and fades away.
    pub fn follow(&mut self, source: Option<u32>, dt: f32, pose: &mut Pose) {
        let source = source.map_or(RECORDED, |s| s.wrapping_add(2).max(2).min(u32::MAX - 1));
        let pelvis = Vec3::new(pose.px[H_PELVIS], pose.py[H_PELVIS], pose.pz[H_PELVIS]);
        if source != self.source && self.known > 0 {
            let along = if self.known > 1 && dt > 0.0 { 1.0 } else { 0.0 };
            let per = along / dt.max(1e-4);
            let velocity = |step: Vec3, incoming: Vec3| {
                if source == RECORDED && self.source == u32::MAX {
                    (step * per - incoming) * 0.85
                } else {
                    step * (per * 0.5)
                }
            };
            for bone in 0..MOVED {
                let (now, before) = (unpack_turn(self.was[0].0[bone]), unpack_turn(self.was[1].0[bone]));
                // Extrapolate the old pose for this tick, then decay the difference.
                let step = log(now * before.conjugate()) * along;
                let change = velocity(step, self.off[bone].1);
                self.off[bone] = (log(turn_by(step) * now * turn(pose, bone).conjugate()), change);
            }
            let step = (self.was[0].1 - self.was[1].1) * along;
            self.off_pelvis = (self.was[0].1 + step - pelvis, velocity(step, self.off_pelvis.1));
            self.is_settled = false;
            self.half = if self.source == FALLEN { SLOW } else { HALF_LIFE };
        } else if !self.is_settled {
            let rate = 2.0 * std::f32::consts::LN_2 / self.half;
            let left = exp(-rate * dt);
            let mut most = 0.0f32;
            for off in &mut self.off {
                fade(off, rate, left, dt);
                most = most.max(off.0.length_squared()).max(off.1.length_squared() * 0.01);
            }
            fade(&mut self.off_pelvis, rate, left, dt);
            most = most.max(self.off_pelvis.0.length_squared()).max(self.off_pelvis.1.length_squared() * 0.01);
            self.is_settled = most < 1e-6;
        }
        self.source = source;
        if !self.is_settled {
            for bone in 0..MOVED {
                set_turn(pose, bone, (turn_by(self.off[bone].0) * turn(pose, bone)).normalize());
            }
            let p = pelvis + self.off_pelvis.0;
            (pose.px[H_PELVIS], pose.py[H_PELVIS], pose.pz[H_PELVIS]) = (p.x, p.y, p.z);
        }
        self.was[1] = self.was[0];
        for bone in 0..MOVED {
            self.was[0].0[bone] = pack_turn(turn(pose, bone));
        }
        self.was[0].1 = Vec3::new(pose.px[H_PELVIS], pose.py[H_PELVIS], pose.pz[H_PELVIS]);
        self.known = (self.known + 1).min(2);
    }

    /// Lets the change that goes on now take its time, as in water.
    pub fn soften(&mut self) {
        self.half = SLOW;
    }

    /// Fits the legs to the world: steps as long as the figure is fast, standing feet that stay where they are, and
    /// feet on the ground that is there. `finder` is for poses that come from recordings.
    pub fn stand(&mut self, finder: Option<&Finder>, want: &Want, skeleton: &Skeleton, pose: &mut Pose, model: &mut [Affine]) {
        const LEGS: [[usize; 4]; 2] = [[H_THIGH_L, H_SHIN_L, H_FOOT_L, H_TOE_L], [H_THIGH_R, H_SHIN_R, H_FOOT_R, H_TOE_R]];
        skeleton.compute_model(pose, model);
        let (facing, dt) = (heading_turn(want.heading), want.dt);
        let velocity = local(Vec3::new(want.velocity.x, 0.0, want.velocity.z), want.heading);
        let recorded = finder.filter(|_| self.source == RECORDED);
        let mut stretch = 0.0;
        let mut stands = 0;
        if let Some(finder) = recorded {
            let legs = (skeleton.bind_model[H_PELVIS].position.y + MIDDLE) / (finder.pelvis + MIDDLE);
            let own = finder.speed_at(self.moment as usize).length() * legs * self.rate;
            if own > 0.4 && velocity.length() > 0.4 {
                stretch = (velocity.length() / own).clamp(0.6, 1.5) - 1.0;
            }
            stands = finder.motions.stands_at(self.moment as usize);
        }
        // A foot in the air must not jump with it from one recording to another.
        self.stretch += ((stretch - self.stretch) * (dt * 10.0).min(1.0)).clamp(-1.8 * dt, 1.8 * dt);
        let stretch = self.stretch;
        let (way, speed) = (velocity.normalize_or(Vec3::ZERO), velocity.length());
        // An oblique stride or a turn loads the knee across its usual hinge.
        // Keep the original sagittal and pure strafe fit for those gaits.
        let cross = (2.0 * way.x * way.z).abs().max(want.turning.abs());
        let flex = if recorded.is_some() {
            aero_math::smoothstep(0.1, 0.85, cross) * aero_math::smoothstep(0.15, 0.75, speed)
                * (1.0 - aero_math::smoothstep(2.1, 3.25, speed))
        } else { 0.0 };
        let hips = (model[H_THIGH_L].position + model[H_THIGH_R].position) * 0.5;
        // Further than so from the hips a foot doesn't stay behind.
        let reach = (hips.y - model[H_FOOT_L].position.y.min(model[H_FOOT_R].position.y)).max(0.1) * 0.62;
        // How far each shoe is above the ground, by its heel or its ball.
        let gap_of = |side: usize| {
            let (sole, ball) = (model[[H_SOLE_L, H_SOLE_R][side]].position, model[LEGS[side][3]].position);
            MIDDLE + sole.y.min(ball.y - skeleton.bind_model[LEGS[side][3]].position.y - MIDDLE)
        };
        // Between the end of a run and standing, the mixed pose can have both feet in the air. Only running lifts both.
        let hovers = if want.grounded && recorded.is_some() {
            // The faster, the higher somebody may fly between two steps.
            let flies = 0.10 * aero_math::smoothstep(1.4, 4.0, speed) + (speed - 4.0).max(0.0);
            (gap_of(0).min(gap_of(1)) - flies).clamp(0.0, 0.15)
        } else { 0.0 };
        let mut to = [Vec3::ZERO; 2];
        let mut is_same = hovers < 1e-3;
        // Whoever turns on the spot sets a foot down where it will be right in a moment.
        let lead = (want.turning * 0.25).clamp(-0.45, 0.45) * (1.0 - speed * 2.0).max(0.0);
        for (side, bones) in LEGS.iter().enumerate() {
            // Whoever stopped with a foot in the air waits for it before the other one steps, or both would hang there.
            let is_other_up = self.feet[1 - side].step > 0.0 || speed < 0.3 && recorded.is_some() && gap_of(1 - side) > 0.03;
            let foot = &mut self.feet[side];
            let (ankle, ball) = (model[bones[2]].position, model[bones[3]].position);
            let shift = way * ((ankle - hips).dot(way) * stretch);
            let free = want.at + facing * (ball + shift);
            let (left, soon) = (exp(-9.0 * dt), 1.0 - exp(-16.0 * dt));
            foot.off = foot.off * left;
            foot.turned *= left;
            let point = Vec3::new(ball.x - ankle.x, 0.0, ball.z - ankle.z);
            let own = want.heading + atan2(-point.x, -point.z);
            let middle = want.at + facing * Vec3::new(hips.x, 0.0, hips.z);
            if foot.step > 0.0 {
                foot.held = None;
                let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
                let done = smooth(foot.step);
                foot.step = (foot.step + dt / STEP).min(1.0);
                let part = ((smooth(foot.step) - done) / (1.0 - done).max(1e-4)).min(1.0);
                // `left` was taken off already.
                let (goal, was) = (middle + heading_turn(lead) * (free - middle) - free, foot.off * (1.0 / left));
                foot.off = was + (Vec3::new(goal.x, 0.0, goal.z) - was) * part;
                let was = foot.turned / left;
                foot.turned = was + (lead - was) * part;
                if foot.step >= 1.0 {
                    foot.step = 0.0;
                }
            }
            // While two movements mix, a foot can be told to stand that is still up there.
            let is_down = foot.held.is_some() || gap_of(side) - hovers < 0.04;
            if stands & (1 << side) != 0 && is_down && foot.step == 0.0 {
                if foot.held.is_none() {
                    foot.way = own + foot.turned;
                }
                let at = foot.held.unwrap_or_else(|| {
                    // A contact tag can arrive a tick after the sole reaches
                    // the floor. Keep a low toe in place through a turning stride,
                    // but let an airborne one travel until it touches down.
                    let end = free + foot.off;
                    let moved = foot.ball - end;
                    let gap = foot.ball.y - want.at.y - skeleton.bind_model[bones[3]].position.y;
                    if self.known == 2 && moved.length_squared() < 0.10 * 0.10 {
                        end + moved * (1.0 - aero_math::smoothstep(0.005, 0.060, gap))
                    } else {
                        end
                    }
                });
                let off = Vec3::new(at.x - free.x, 0.0, at.z - free.z);
                // Seen from above, a foot on its toes points anywhere. It keeps its way until it is flat enough to tell.
                let turned = if point.length() > 0.085 {
                    let turned = angle_to(own, foot.way);
                    foot.turned + (turned - foot.turned).clamp(-12.0 * dt, 12.0 * dt)
                } else {
                    foot.way = own + foot.turned;
                    foot.turned
                };
                // Whoever is pushed or turns on the spot has to lift the foot at some point. Who walks does so anyway.
                let from = |p: Vec3| Vec3::new(p.x - middle.x, 0.0, p.z - middle.z).length();
                let most = if is_other_up { 2.0 } else { 1.0 };
                // Whoever came to rest closes the last stride.
                let loose = if speed < 0.05 && !is_other_up { 0.09 } else { 0.2 + speed * 0.02 };
                let is_near = off.length() < loose * most && from(at) < reach.max(from(free) + 0.08) * most;
                (foot.held, foot.off, foot.turned) = (Some(at), off, turned.clamp(-1.2, 1.2));
                if !is_near || turned.abs() > (0.55 + speed * 0.5) * most {
                    (foot.held, foot.step) = (None, 1e-3);
                }
            } else if let Some(at) = foot.held.take() {
                // Ease out of contact. Let the heel roll up while the toe
                // starts its swing from rest, especially on a turning stride.
                let delta = at - (free + foot.off);
                let drift = Vec3::new(delta.x, 0.0, delta.z);
                if recorded.is_some() && drift.length_squared() < 0.10 * 0.10 {
                    foot.off += drift * (0.5 - 0.1 * flex);
                }
            }
            let hop = if foot.step > 0.0 { sin(foot.step * std::f32::consts::PI) * 0.055 } else { 0.0 };
            // The recording's shoe and this body's shoe need not have the same
            // depth. Roll from heel to ball without pinning the swinging leg.
            let mut sole_adjust = 0.0;
            if want.grounded && recorded.is_some() {
                let gap = gap_of(side) - hovers;
                // Blend out above the ground, even when a contact tag lingers.
                let t = ((gap - 0.008) / 0.028).clamp(0.0, 1.0);
                sole_adjust = -gap.max(-0.08) * (1.0 - t * t * (3.0 - 2.0 * t));
            }
            let (lift, slope) = want.ground.map_or((0.0, Vec3::Y), |g| g[side]);
            foot.lift += (lift.clamp(-0.4, 0.4) - foot.lift) * soon;
            let slope = facing.conjugate() * slope;
            foot.slope = (foot.slope + (slope - foot.slope) * soon).normalize_or(Vec3::Y);
            foot.ball = free + foot.off;
            // It turns around its ball.
            let arm = ankle - ball;
            to[side] = ball + heading_turn(foot.turned) * arm + shift + facing.conjugate() * foot.off + Vec3::Y * (foot.lift + hop + sole_adjust - hovers);
            is_same &= (to[side] - ankle).length_squared() < 1e-6 && foot.slope.y > 0.9999 && foot.turned.abs() < 1e-3;
        }
        // A step lifts the body at once. What is seen of it rises like a person does.
        let gap = self.high - want.at.y;
        self.high = if want.grounded && gap.abs() < 0.6 { want.at.y + gap * exp(-14.0 * dt) } else { want.at.y };
        let rise = (self.high - want.at.y).clamp(-0.35, 0.35);
        // The body comes down as far as the lower foot needs it.
        let lower = self.feet[0].lift.min(self.feet[1].lift).min(0.0);
        let mut down = Vec3::Y * (if rise < 0.0 { rise.min(lower) } else { rise + lower } - want.dip - self.sway.sink - hovers);
        let unstrained = down.y;
        // A planted leg must stay on the same IK solution as it settles.
        if recorded.is_none() && is_same && down.y.abs() < 1e-3 {
            return;
        }
        for (side, [thigh, shin, foot, _]) in LEGS.into_iter().enumerate() {
            let hip = model[thigh].position + down;
            let long = (model[shin].position - model[thigh].position).length() + (model[foot].position - model[shin].position).length();
            let was = (model[foot].position - model[thigh].position).length();
            let flat = Vec3::new(to[side].x - hip.x, 0.0, to[side].z - hip.z).length_squared();
            // A leg is never more stretched than recorded, or nearly straight.
            // Leave enough flex for the knee when changing direction. This
            // lets the hips absorb a long reach without loosening the toe.
            let most = was.clamp(long * (0.985 - 0.011 * flex), long * (0.992 - 0.001 * flex));
            let high = hip.y - to[side].y;
            if flat + high * high > most * most && flat < most * most {
                down.y -= (high - (most * most - flat).sqrt()).clamp(0.0, 0.05 + self.feet[side].lift.abs());
            }
        }
        // When a trailing leg releases, ease the hips back up just as on
        // a step. Otherwise a long planted stride can pop them up in one tick.
        if want.grounded && rise <= 0.0 {
            self.high += down.y - unstrained;
        }
        pose.py[H_PELVIS] += down.y;
        for (side, bones) in LEGS.iter().enumerate() {
            let tilt = Quat::from_to(Vec3::Y, self.feet[side].slope) * heading_turn(self.feet[side].turned);
            bend(skeleton, pose, model, *bones, down, to[side], tilt, self.feet[side].turned, Vec3::ZERO);
        }
    }

    pub fn save(&self, out: &mut Vec<u8>) {
        let mut word = |v: u32| out.extend_from_slice(&v.to_le_bytes());
        for v in [self.source, self.moment, self.part.to_bits(), self.wait.to_bits(), self.rate.to_bits(), self.known, self.high.to_bits(), self.slant.to_bits()] {
            word(v);
        }
        for foot in &self.feet {
            word(foot.held.is_some() as u32);
            for v in [foot.ball, foot.held.unwrap_or(Vec3::ZERO), foot.off, foot.slope] {
                v.to_array().iter().for_each(|v| word(v.to_bits()));
            }
            [foot.lift, foot.way, foot.turned, foot.step].iter().for_each(|v| word(v.to_bits()));
        }
        for (turns, pelvis) in &self.was {
            pelvis.to_array().iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
            turns.iter().flatten().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        }
        self.sway.words().iter().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        for (off, change) in self.off.iter().chain([&self.off_pelvis]) {
            let still = self.is_settled;
            for v in [off, change] {
                v.to_array().iter().for_each(|v| out.extend_from_slice(&if still { 0.0 } else { *v }.to_le_bytes()));
            }
        }
        out.extend_from_slice(&self.half.to_le_bytes());
        self.hands.iter().flat_map(|h| h.words()).chain([self.climb, self.stretch]).for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
    }

    /// What `save` wrote.
    pub fn load(bytes: &[u8]) -> Option<Figure> {
        if bytes.len() != SAVED {
            return None;
        }
        let word = |i: usize| u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        let float = |i: usize| Some(f32::from_bits(word(i))).filter(|v| v.is_finite());
        let vector = |i: usize| Some(Vec3::new(float(i)?, float(i + 4)?, float(i + 8)?));
        let mut out = Figure {
            source: word(0), moment: word(4), part: float(8)?.clamp(0.0, 1.0), wait: float(12)?, rate: float(16)?.clamp(0.5, 2.0),
            known: word(20).min(2), high: f32::from_bits(word(24)), slant: float(28)?, ..Figure::default()
        };
        for side in 0..2 {
            let i = 32 + side * 68;
            let held = if word(i) == 1 { Some(vector(i + 16)?) } else { None };
            out.feet[side] = Foot { ball: vector(i + 4)?, held, off: vector(i + 28)?, slope: vector(i + 40)?, lift: float(i + 52)?, way: float(i + 56)?, turned: float(i + 60)?, step: float(i + 64)?.clamp(0.0, 1.0) };
        }
        for pose in 0..2 {
            let i = 168 + pose * (12 + MOVED * 6);
            out.was[pose].1 = vector(i)?;
            for (k, v) in out.was[pose].0.iter_mut().flatten().enumerate() {
                *v = u16::from_le_bytes([bytes[i + 12 + k * 2], bytes[i + 13 + k * 2]]);
            }
        }
        let i = 168 + 2 * (12 + MOVED * 6);
        let mut words = [0; crate::sway::WORDS];
        words.iter_mut().enumerate().for_each(|(k, w)| *w = word(i + k * 4));
        out.sway = Sway::from_words(words)?;
        let i = i + crate::sway::WORDS * 4;
        let mut offs = [Vec3::ZERO; MOVED * 2 + 2];
        for (k, v) in offs.iter_mut().enumerate() {
            *v = vector(i + k * 12)?;
        }
        (0..MOVED).for_each(|b| out.off[b] = (offs[b * 2], offs[b * 2 + 1]));
        out.off_pelvis = (offs[MOVED * 2], offs[MOVED * 2 + 1]);
        let i = i + (MOVED * 2 + 2) * 12;
        out.half = float(i)?.clamp(0.01, 2.0);
        for side in 0..2 {
            let mut words = [0.0; HAND_WORDS];
            words.iter_mut().enumerate().for_each(|(k, w)| *w = f32::from_bits(word(i + 4 + (side * HAND_WORDS + k) * 4)));
            out.hands[side] = Hand::from_words(words)?;
        }
        out.climb = float(i + 4 + 2 * HAND_WORDS * 4)?;
        out.stretch = float(i + 8 + 2 * HAND_WORDS * 4)?;
        out.is_settled = offs.iter().all(|v| *v == Vec3::ZERO);
        Some(out)
    }
}

/// How many bytes `Figure::save` writes.
pub const SAVED: usize = 168 + 2 * (12 + MOVED * 6) + crate::sway::WORDS * 4 + (MOVED * 2 + 2) * 12 + 12 + 2 * HAND_WORDS * 4;

/// Brings the hands to places of the model, by how much of the way each is to go. `model` is the pose's, and is again afterwards.
pub fn reach_out(skeleton: &Skeleton, pose: &mut Pose, model: &mut [Affine], to: [(Vec3, f32); 2]) {
    let arms = [[H_UPPER_ARM_L, H_FOREARM_L, H_HAND_L, H_FINGERS_L], [H_UPPER_ARM_R, H_FOREARM_R, H_HAND_R, H_FINGERS_R]];
    for (arm, (to, weight)) in arms.into_iter().zip(to) {
        if weight > 1e-3 {
            let to = model[arm[2]].position.lerp(to, weight);
            bend(skeleton, pose, model, arm, Vec3::ZERO, to, Quat::IDENTITY, 0.0, Vec3::ZERO);
        }
    }
    skeleton.compute_model(pose, model);
}

/// Brings wrists and ankles to places of the model, left before right, as somebody on a ladder does it: fists closed,
/// elbows down and knees out. `model` is the pose's, and is again afterwards.
pub fn hold_on(skeleton: &Skeleton, pose: &mut Pose, model: &mut [Affine], hands: [Vec3; 2], feet: [Vec3; 2], part: f32) {
    for (side, out) in [(0, -1.0), (1, 1.0)] {
        let arm = [[H_UPPER_ARM_L, H_FOREARM_L, H_HAND_L, H_FINGERS_L], [H_UPPER_ARM_R, H_FOREARM_R, H_HAND_R, H_FINGERS_R]][side];
        let leg = [[H_THIGH_L, H_SHIN_L, H_FOOT_L, H_TOE_L], [H_THIGH_R, H_SHIN_R, H_FOOT_R, H_TOE_R]][side];
        // The hand goes over the rung, with its back up, and the sole lies level on another.
        let own = model[arm[2]].rotation;
        let bind = |bone: usize| skeleton.bind_model[bone].position;
        let along = skeleton.bind_model[arm[2]].rotation.conjugate() * (bind(arm[3]) - bind(arm[2])).normalize_or(-Vec3::Y);
        let over = Quat::from_to(own * along, Vec3::new(0.0, 0.55, -0.83));
        let wrist = model[arm[2]].position.lerp(hands[side], part);
        bend(skeleton, pose, model, arm, Vec3::ZERO, wrist, Quat::IDENTITY.slerp(over, part), 0.0, Vec3::new(out * 0.05, -0.12, 0.03) * part);
        let level = skeleton.bind_model[leg[2]].rotation * model[leg[2]].rotation.conjugate();
        let ankle = model[leg[2]].position.lerp(feet[side], part);
        bend(skeleton, pose, model, leg, Vec3::ZERO, ankle, Quat::IDENTITY.slerp(level, part), 0.0, Vec3::new(out * 0.12, 0.0, -0.1) * part);
    }
    close_hands(pose, part, part);
    skeleton.compute_model(pose, model);
}

/// Puts an ankle somewhere. The knee stays on its side, and the foot keeps its turn, but for `tilt`. The leg
/// goes along with a part of what that turns it `aside`. `pole` pulls the knee to its side.
#[allow(clippy::too_many_arguments)]
pub(crate) fn bend(skeleton: &Skeleton, pose: &mut Pose, model: &[Affine], [thigh, shin, foot, _]: [usize; 4], down: Vec3, to: Vec3, tilt: Quat, aside: f32, pole: Vec3) {
    let (hip, knee, ankle) = (model[thigh].position + down, model[shin].position + down, model[foot].position + down);
    let (upper, lower) = ((knee - hip).length(), (ankle - knee).length());
    if upper < 1e-4 || lower < 1e-4 {
        return;
    }
    let way = (to - hip).normalize_or(-Vec3::Y);
    let mut far = (to - hip).length().max((upper - lower).abs() + 1e-3);
    let leg = thigh == H_THIGH_L || thigh == H_THIGH_R;
    let reach = upper + lower;
    // Ease the last centimetre of extension. At a hard clamp the knee can
    // jump several centimetres when the ankle moves only a few millimetres.
    let soft = reach * 0.010;
    if leg && far > reach - soft {
        far = reach - soft * exp(-(far - (reach - soft)) / soft);
    }
    far = far.min(reach - 1e-4);
    // Which way the knee points. A straight leg doesn't say, so the shin's front does.
    let before = (ankle - hip).normalize_or(-Vec3::Y);
    let front = model[shin].rotation * -Vec3::Z;
    let mut side = (knee - hip) - before * (knee - hip).dot(before);
    if leg {
        // Near full extension a few millimetres of mocap noise can reverse
        // the bend plane. Keep it in the forward half of the knee's hinge.
        let axis = (model[thigh].rotation * Vec3::X + model[shin].rotation * Vec3::X)
            .normalize_or(Vec3::X);
        let forward = axis.cross(before).normalize_or(front);
        side += forward * (0.045 - side.dot(forward)).max(0.0);
    } else {
        side += front * 0.02;
    }
    let side = (heading_turn(aside * 0.5) * (Quat::from_to(before, way) * side) + pole).normalize_or(-Vec3::Z);
    let side = (side - way * side.dot(way)).normalize_or(-Vec3::Z);
    let along = (upper * upper - lower * lower + far * far) / (2.0 * far);
    let knee_to = hip + way * along + side * (upper * upper - along * along).max(0.0).sqrt();
    let ankle_to = hip + way * far;
    let thigh_turn = Quat::from_to((knee - hip) * (1.0 / upper), (knee_to - hip) * (1.0 / upper)) * model[thigh].rotation;
    let shin_turn = Quat::from_to((ankle - knee) * (1.0 / lower), (ankle_to - knee_to).normalize_or(-Vec3::Y)) * model[shin].rotation;
    // Skin and trousers are twisted a bit everywhere instead of all in the ankle.
    let twist = |turn: Quat, axis: Vec3, part: f32| if aside.abs() < 1e-3 { turn } else { Quat::from_axis_angle(axis, aside * part) * turn };
    let thigh_turn = twist(thigh_turn, (hip - knee_to).normalize_or(Vec3::Y), 0.3);
    let shin_turn = twist(shin_turn, (knee_to - ankle_to).normalize_or(Vec3::Y), 0.65);
    let foot_turn = tilt * model[foot].rotation;
    let above = model[skeleton.parents[thigh] as usize].rotation;
    set_turn(pose, thigh, (above.conjugate() * thigh_turn).normalize());
    set_turn(pose, shin, (thigh_turn.conjugate() * shin_turn).normalize());
    set_turn(pose, foot, (shin_turn.conjugate() * foot_turn).normalize());
}

#[cfg(test)]
#[path = "tests_matching.rs"]
mod tests;

//! Recorded movement, fitted to our bodies and packed small. Thirty moments a second. The path over the ground is kept
//! apart from the pose, so that a pose can be put wherever the figure of a game is.
use crate::bvh::Bvh;
use crate::character::*;
use crate::skeleton::{AnimError, Pose, Skeleton};
use aero_math::{asin, atan2, cos, exp, sin, Quat, Vec3, TAU};

/// The bones that recordings move: the first ones of a body, from the pelvis to the toes.
pub const MOVED: usize = H_TOE_R + 1;
/// Moments in a second.
pub const RATE: f32 = 30.0;
const MAX_MOMENTS: usize = 1 << 20;
const MAGIC: &[u8; 4] = b"AMOV";
const VERSION: u32 = 2;
/// Metres in one step of a packed pelvis.
const FINE: f32 = 1e-4;

/// Marks the moments of a take that goes round: after its last moment it goes on after its first, which is the same.
const ROUND: u8 = 16;

/// Moments that follow each other.
#[derive(Clone, Debug, PartialEq)]
pub struct Take {
    pub name: String,
    pub first: u32,
    pub count: u32,
}

#[derive(Clone, Debug, Default)]
pub struct Motions {
    pub takes: Vec<Take>,
    /// For each moment `MOVED` turns against the parent bone.
    turns: Vec<[u16; 3]>,
    /// The pelvis from the path, in steps of `FINE`. Its height is from the middle of a standing body.
    pelvis: Vec<[i16; 3]>,
    /// Where the body is: X, how high it is off the floor, Z, and its heading as an angle about Y. Heading 0 looks along -Z.
    path: Vec<[f32; 4]>,
    /// Radians by which recordings that are added from now on look up more than the person did. People in recordings
    /// often look at the floor. Who then still looks down does so less.
    pub look_up: f32,
    /// Recordings that are added from now on leave the floor: the path rises with the lower foot. Without that it stays
    /// on the floor and only the pose rises.
    pub rises: bool,
    /// Recordings that are added from now on are of somebody who stays where they are: all swaying and stepping is in
    /// the pose, seen from where they began.
    pub stays: bool,
    /// Recordings that are added from now on are of somebody who swims: no foot stands, and the hips are on the whole
    /// where the middle of the body is.
    pub afloat: bool,
    /// Radians by which recordings that stay are turned to the left. Whoever begins looks ahead, but strikes elsewhere.
    pub facing: f32,
    /// 1 left foot stands, 2 right foot stands, 4 left hand holds something, 8 right hand does. `ROUND` is for the whole take.
    stands: Vec<u8>,
}

/// The largest part is left out, since the others say what it is.
pub(crate) fn pack_turn(q: Quat) -> [u16; 3] {
    let v = [q.x, q.y, q.z, q.w];
    let mut most = 0;
    for i in 1..4 {
        if v[i].abs() > v[most].abs() {
            most = i;
        }
    }
    let sign = if v[most] < 0.0 { -1.0 } else { 1.0 };
    let mut out = [0u16; 3];
    let mut at = 0;
    for (i, v) in v.iter().enumerate() {
        if i != most {
            out[at] = ((v * sign * std::f32::consts::SQRT_2 * 0.5 + 0.5) * 32767.0 + 0.5).clamp(0.0, 32767.0) as u16;
            at += 1;
        }
    }
    out[0] |= ((most & 1) as u16) << 15;
    out[1] |= ((most >> 1) as u16) << 15;
    out
}

#[inline]
pub(crate) fn unpack_turn(p: [u16; 3]) -> Quat {
    let most = ((p[0] >> 15) | ((p[1] >> 15) << 1)) as usize;
    let part = |v: u16| ((v & 0x7fff) as f32 / 32767.0 - 0.5) * std::f32::consts::SQRT_2;
    let (a, b, c) = (part(p[0]), part(p[1]), part(p[2]));
    let d = (1.0 - a * a - b * b - c * c).max(0.0).sqrt();
    match most {
        0 => Quat::new(d, a, b, c),
        1 => Quat::new(a, d, b, c),
        2 => Quat::new(a, b, d, c),
        _ => Quat::new(a, b, c, d),
    }
}

#[inline]
pub(crate) fn heading_turn(heading: f32) -> Quat {
    Quat::new(0.0, sin(heading * 0.5), 0.0, cos(heading * 0.5))
}

/// The way from one angle to another, the short way around.
#[inline]
pub(crate) fn angle_to(from: f32, to: f32) -> f32 {
    let d = (to - from) / TAU;
    (d - (d + 0.5).floor()) * TAU
}

/// Which joint of a recording moves which bone. The names are those that motion capture suits commonly write.
const FITS: [(usize, &[&str]); MOVED] = [
    (H_PELVIS, &["Hips"]),
    (H_TORSO, &["Chest2", "Spine"]),
    (H_CHEST, &["Chest4", "Spine2", "Spine1"]),
    (H_NECK, &["Neck"]),
    (H_HEAD, &["Head"]),
    (H_COLLAR_L, &["LeftCollar", "LeftShoulder"]),
    (H_UPPER_ARM_L, &["LeftArm", "LeftShoulder"]),
    (H_FOREARM_L, &["LeftElbow", "LeftForeArm"]),
    (H_HAND_L, &["LeftWrist", "LeftHand"]),
    (H_COLLAR_R, &["RightCollar", "RightShoulder"]),
    (H_UPPER_ARM_R, &["RightArm", "RightShoulder"]),
    (H_FOREARM_R, &["RightElbow", "RightForeArm"]),
    (H_HAND_R, &["RightWrist", "RightHand"]),
    (H_THIGH_L, &["LeftHip", "LeftUpLeg"]),
    (H_SHIN_L, &["LeftKnee", "LeftLeg"]),
    (H_FOOT_L, &["LeftAnkle", "LeftFoot"]),
    (H_TOE_L, &["LeftToe", "LeftToeBase"]),
    (H_THIGH_R, &["RightHip", "RightUpLeg"]),
    (H_SHIN_R, &["RightKnee", "RightLeg"]),
    (H_FOOT_R, &["RightAnkle", "RightFoot"]),
    (H_TOE_R, &["RightToe", "RightToeBase"]),
];

/// The bone at the other end of each limb, for bones that rest in another direction than those of a recording.
const LIMBS: [(usize, usize); 13] = [
    (H_COLLAR_L, H_UPPER_ARM_L), (H_COLLAR_R, H_UPPER_ARM_R), (H_UPPER_ARM_L, H_FOREARM_L), (H_UPPER_ARM_R, H_FOREARM_R),
    (H_FOREARM_L, H_HAND_L), (H_FOREARM_R, H_HAND_R), (H_THIGH_L, H_SHIN_L), (H_THIGH_R, H_SHIN_R),
    (H_SHIN_L, H_FOOT_L), (H_SHIN_R, H_FOOT_R), (H_TORSO, H_CHEST), (H_CHEST, H_NECK), (H_NECK, H_HEAD),
];

fn smooth(values: &[f32], reach: f32) -> Vec<f32> {
    let half = (reach * 3.0).ceil() as usize;
    let weights: Vec<f32> = (0..=half).map(|i| exp(-(i as f32 * i as f32) / (2.0 * reach * reach))).collect();
    let last = values.len().max(1) - 1;
    let mut out = Vec::with_capacity(values.len());
    for i in 0..values.len() {
        // Beyond the ends the line goes on as it was, instead of standing still.
        let get = |k: isize| {
            let c = k.clamp(0, last as isize) as usize;
            if k as usize == c && k >= 0 { values[c] } else { 2.0 * values[c] - values[(2 * c as isize - k).clamp(0, last as isize) as usize] }
        };
        let (mut sum, mut total) = (values[i] * weights[0], weights[0]);
        for (d, w) in weights.iter().enumerate().skip(1) {
            sum += w * (get(i as isize - d as isize) + get(i as isize + d as isize));
            total += 2.0 * w;
        }
        out.push(sum / total);
    }
    out
}

impl Motions {
    pub fn len(&self) -> usize {
        self.stands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.stands.is_empty()
    }

    /// Which take a moment belongs to.
    pub fn take_of(&self, moment: usize) -> Option<&Take> {
        let i = self.takes.partition_point(|t| t.first as usize <= moment);
        self.takes.get(i.wrapping_sub(1))
    }

    /// Adds frames of a recording. `skeleton` is the body of common size that all recordings are fitted to.
    pub fn add(&mut self, name: &str, bvh: &Bvh, from: usize, to: usize, skeleton: &Skeleton) -> Result<(), AnimError> {
        let to = to.min(bvh.frame_count);
        let every = ((1.0 / RATE) / bvh.frame_time + 0.5).floor().max(1.0) as usize;
        if ((1.0 / RATE) / bvh.frame_time - every as f32).abs() > 0.05 {
            return Err(AnimError::new(format!("a recording needs a multiple of {RATE} frames each second")));
        }
        if name.is_empty() || name.len() > 64 || from >= to || (to - from) / every < 12 {
            return Err(AnimError::new("a recording needs a name of at most 64 letters, and half a second or more"));
        }
        if self.len() + (to - from) / every + 1 > MAX_MOMENTS {
            return Err(AnimError::new("too many recordings"));
        }
        let mut fits = [0usize; MOVED];
        for (bone, names) in &FITS {
            fits[*bone] = match names.iter().find_map(|n| bvh.find(n)) {
                Some(j) => j,
                None => return Err(AnimError::new(format!("no joint named {}", names.join(" or ")))),
            };
        }
        // Theirs look along +Z, ours along -Z.
        let half = Quat::new(0.0, 1.0, 0.0, 0.0);
        let turned = |v: Vec3| Vec3::new(-v.x, v.y, -v.z);
        // How each bone has to be turned to lie as theirs does at rest.
        let mut rest = vec![Vec3::ZERO; bvh.names.len()];
        for j in 0..rest.len() {
            rest[j] = bvh.offsets[j] + if bvh.parents[j] == usize::MAX { Vec3::ZERO } else { rest[bvh.parents[j]] };
        }
        let mut aligned = [Quat::IDENTITY; MOVED];
        for (bone, end) in &LIMBS {
            let theirs = turned(rest[fits[*end]] - rest[fits[*bone]]).normalize_or(Vec3::Y);
            let ours = (skeleton.bind_model[*end].position - skeleton.bind_model[*bone].position).normalize_or(Vec3::Y);
            // Some recordings hang the collarbones low on the spine, so that they point up at the shoulders. Ours start beside
            // the neck: pointing up from there would be a shrug.
            let theirs = if matches!(*bone, H_COLLAR_L | H_COLLAR_R) && theirs.y > 0.1 {
                Vec3::new(ours.x, -0.2 * ours.x.abs(), ours.z).normalize_or(ours)
            } else {
                theirs
            };
            aligned[*bone] = Quat::from_to(ours, theirs);
        }
        aligned[H_HAND_L] = aligned[H_FOREARM_L];
        aligned[H_HAND_R] = aligned[H_FOREARM_R];

        let length = |a: usize, b: usize| (skeleton.bind_model[a].position - skeleton.bind_model[b].position).length();
        let their_length = |a: usize, b: usize| (rest[fits[a]] - rest[fits[b]]).length();
        let ours = length(H_THIGH_L, H_SHIN_L) + length(H_SHIN_L, H_FOOT_L);
        let theirs = their_length(H_THIGH_L, H_SHIN_L) + their_length(H_SHIN_L, H_FOOT_L);
        if !(theirs > 1e-3) {
            return Err(AnimError::new("the legs of the recording have no length"));
        }
        let scale = ours / theirs;
        let hip = (skeleton.bind_model[H_THIGH_L].position + skeleton.bind_model[H_THIGH_R].position) * 0.5 - skeleton.bind_model[H_PELVIS].position;

        let count = to - from;
        let mut globals: Vec<[Quat; MOVED]> = Vec::with_capacity(count);
        let (mut hips, mut heading) = (Vec::with_capacity(count), Vec::<f32>::with_capacity(count));
        let mut toes: [Vec<Vec3>; 2] = [Vec::with_capacity(count), Vec::with_capacity(count)];
        let mut ankles: [Vec<f32>; 2] = [Vec::with_capacity(count), Vec::with_capacity(count)];
        let mut hands: [Vec<Vec3>; 2] = [Vec::with_capacity(count), Vec::with_capacity(count)];
        let mut placed = Vec::new();
        let offset = |bone: usize| skeleton.bind_local[bone].position;
        for frame in from..to {
            bvh.place(frame, &mut placed);
            let mut g = [Quat::IDENTITY; MOVED];
            for bone in 0..MOVED {
                g[bone] = (half * placed[fits[bone]].1 * half.conjugate() * aligned[bone]).normalize();
            }
            if self.look_up != 0.0 {
                let ahead = g[H_HEAD] * -Vec3::Z;
                let pitch = asin(ahead.y.clamp(-1.0, 1.0));
                let mut to = pitch + self.look_up;
                if to < -0.25 {
                    to = -0.25 + (to + 0.25) * 0.4;
                }
                let side = ahead.cross(Vec3::Y).normalize_or(g[H_HEAD] * Vec3::X);
                g[H_HEAD] = (Quat::from_axis_angle(side, to - pitch) * g[H_HEAD]).normalize();
            }
            let at = |bone: usize| turned(placed[fits[bone]].0) * scale;
            hips.push((at(H_THIGH_L) + at(H_THIGH_R)) * 0.5);
            let across = (at(H_THIGH_R) - at(H_THIGH_L)).normalize_or(Vec3::X) + (at(H_UPPER_ARM_R) - at(H_UPPER_ARM_L)).normalize_or(Vec3::X);
            let raw = atan2(-across.z, across.x);
            heading.push(heading.last().map_or(raw, |last| last + angle_to(*last, raw)));
            toes[0].push(at(H_TOE_L));
            toes[1].push(at(H_TOE_R));
            hands[0].push(at(H_HAND_L));
            hands[1].push(at(H_HAND_R));
            globals.push(g);
            // The ankles of our own body, with its hips where theirs are.
            let hips = hips[hips.len() - 1];
            for (side, [thigh, shin, foot]) in [[H_THIGH_L, H_SHIN_L, H_FOOT_L], [H_THIGH_R, H_SHIN_R, H_FOOT_R]].into_iter().enumerate() {
                let ankle = hips + g[H_PELVIS] * (offset(thigh) - hip) + g[thigh] * offset(shin) + g[shin] * offset(foot);
                ankles[side].push(ankle.y);
            }
        }
        // Where the ground is: standing feet are the most common low ones.
        let common = if self.rises { count / 33 } else { count / 5 };
        let mut low: Vec<f32> = ankles[0].iter().zip(&ankles[1]).map(|(a, b)| a.min(*b)).collect();
        low.sort_by(|a, b| a.total_cmp(b));
        let lift = skeleton.bind_model[H_FOOT_L].position.y - low[common];
        let mut low: Vec<f32> = toes[0].iter().zip(&toes[1]).map(|(a, b)| a.y.min(b.y)).collect();
        low.sort_by(|a, b| a.total_cmp(b));
        let floor = low[common];

        let second = 1.0 / bvh.frame_time;
        let mut path_x = smooth(&hips.iter().map(|h| h.x).collect::<Vec<_>>(), second * 0.12);
        let mut path_z = smooth(&hips.iter().map(|h| h.z).collect::<Vec<_>>(), second * 0.12);
        let mut heading = smooth(&heading, second * 0.2);
        if self.stays {
            let (x, z, h) = (path_x[0], path_z[0], heading[0] - self.facing);
            path_x.fill(x);
            path_z.fill(z);
            heading.fill(h);
        }
        let base = skeleton.bind_model[H_FOOT_L].position.y - lift;
        let rise = if self.rises {
            smooth(&ankles[0].iter().zip(&ankles[1]).map(|(a, b)| (a.min(*b) - base - 0.05).max(0.0)).collect::<Vec<_>>(), second * 0.05)
        } else {
            vec![0.0; count]
        };
        // A hand that rests while the body moves holds something.
        let holds = |hand: &[Vec3], i: usize| {
            let (a, b) = (i.max(3) - 3, (i + 3).min(count - 1));
            let per = second / (b - a).max(1) as f32;
            let body = Vec3::new(path_x[b] - path_x[a], hips[b].y - hips[a].y, path_z[b] - path_z[a]).length() * per;
            (hand[b] - hand[a]).length() * per < (body * 0.5).min(0.4)
        };
        let mut stands = [stands_on(&toes[0], floor, second), stands_on(&toes[1], floor, second)];
        if self.afloat {
            stands.iter_mut().for_each(|s| s.fill(false));
        }

        // A foot that stands is flat, whatever its joints say.
        for (side, bones) in [[H_FOOT_L, H_TOE_L], [H_FOOT_R, H_TOE_R]].into_iter().enumerate() {
            for bone in bones {
                let mut up = Vec3::ZERO;
                for i in (0..count).filter(|i| stands[side][*i]) {
                    up += globals[i][bone].conjugate() * Vec3::Y;
                }
                let up = up.normalize_or(Vec3::Y);
                if up.y > 0.6 {
                    let flat = Quat::from_to(Vec3::Y, up);
                    globals.iter_mut().for_each(|g| g[bone] = (g[bone] * flat).normalize());
                }
            }
        }

        let first = self.len();
        let lift = if self.afloat { -(0..count).map(|i| (hips[i] - globals[i][H_PELVIS] * hip).y).sum::<f32>() / count as f32 } else { lift };
        for i in (0..count).step_by(every) {
            let g = &globals[i];
            let away = heading_turn(-heading[i]);
            for bone in 0..MOVED {
                let above = skeleton.parents[bone] as usize;
                let local = if above < MOVED { g[above].conjugate() * g[bone] } else { away * g[bone] };
                self.turns.push(pack_turn(local.normalize()));
            }
            let pelvis = hips[i] - g[H_PELVIS] * hip - Vec3::new(path_x[i], rise[i], path_z[i]);
            let pelvis = away * pelvis + Vec3::Y * lift;
            self.pelvis.push(pelvis.to_array().map(|v| (v / FINE).clamp(-32767.0, 32767.0) as i16));
            self.path.push([path_x[i], rise[i], path_z[i], heading[i]]);
            let held = if self.afloat { 0 } else { (holds(&hands[0], i) as u8) << 2 | (holds(&hands[1], i) as u8) << 3 };
            self.stands.push(stands[0][i] as u8 | (stands[1][i] as u8) << 1 | held);
        }
        self.takes.push(Take { name: name.to_string(), first: first as u32, count: (self.len() - first) as u32 });
        Ok(())
    }

    /// Turns a take around in time: who climbs down climbs up then.
    pub fn reverse(&mut self, take: usize) {
        let Some(t) = self.takes.get(take) else { return };
        let (first, end) = (t.first as usize, (t.first + t.count) as usize);
        self.turns[first * MOVED..end * MOVED].reverse();
        self.turns[first * MOVED..end * MOVED].chunks_mut(MOVED).for_each(|m| m.reverse());
        self.pelvis[first..end].reverse();
        self.path[first..end].reverse();
        self.stands[first..end].reverse();
    }

    /// Makes several takes out of the last one: the first of them has `counts[0]` moments, and the last one the rest.
    pub fn split(&mut self, names: &[&str], counts: &[usize]) -> Result<(), AnimError> {
        let whole = self.takes.last().cloned().ok_or(AnimError::new("no take"))?;
        let used: usize = counts.iter().sum();
        if names.len() != counts.len() + 1 || counts.contains(&0) || used >= whole.count as usize {
            return Err(AnimError::new("a take can't be split like that"));
        }
        self.takes.pop();
        let mut first = whole.first;
        for (i, name) in names.iter().enumerate() {
            let count = counts.get(i).map_or(whole.count - used as u32, |c| *c as u32);
            self.takes.push(Take { name: name.to_string(), first, count });
            first += count;
        }
        Ok(())
    }

    /// Lets a take go round: its end becomes, over `lead` moments, what came before its beginning. So those have to be
    /// there, in the take before it.
    pub fn close(&mut self, take: usize, lead: usize) -> Result<(), AnimError> {
        let Some(t) = self.takes.get(take).cloned() else { return Err(AnimError::new("no such take")) };
        let (first, end) = (t.first as usize, (t.first + t.count) as usize);
        let before = take.checked_sub(1).map_or(0, |b| self.takes[b].count as usize);
        if lead == 0 || lead > before + 1 || lead * 2 > t.count as usize {
            return Err(AnimError::new("too little to close a take with"));
        }
        for i in 0..lead {
            let (to, from) = (end - lead + i, first + 1 + i - lead);
            let part = (i + 1) as f32 / lead as f32;
            let part = part * part * (3.0 - 2.0 * part);
            for bone in 0..MOVED {
                self.turns[to * MOVED + bone] = pack_turn(self.turn_at(to, bone).slerp(self.turn_at(from, bone), part));
            }
            for axis in 0..3 {
                let (a, b) = (self.pelvis[to][axis] as f32, self.pelvis[from][axis] as f32);
                self.pelvis[to][axis] = (a + (b - a) * part) as i16;
            }
            self.path[to][1] += (self.path[from][1] - self.path[to][1]) * part;
            if part > 0.5 {
                self.stands[to] = self.stands[from];
            }
        }
        self.stands[first..end].iter_mut().for_each(|s| *s |= ROUND);
        Ok(())
    }

    /// Whether a take goes round.
    pub fn is_round(&self, take: &Take) -> bool {
        self.stands.get(take.first as usize).is_some_and(|s| s & ROUND != 0)
    }

    /// Lets the last take go round, with its first `lead` moments used up for that.
    pub fn round(&mut self, lead: usize) -> Result<(), AnimError> {
        let name = self.takes.last().map_or(String::new(), |t| t.name.clone());
        self.split(&["lead", &name], &[lead])?;
        self.close(self.takes.len() - 1, lead)?;
        self.remove(self.takes.len() - 2);
        Ok(())
    }

    /// Takes over all of the others. Theirs replace those of the same name.
    pub fn append(&mut self, others: &Motions) {
        for t in &others.takes {
            while let Some(old) = self.takes.iter().position(|own| own.name == t.name) {
                self.remove(old);
            }
            let first = self.len() as u32;
            let all = t.first as usize..(t.first + t.count) as usize;
            self.turns.extend_from_slice(&others.turns[all.start * MOVED..all.end * MOVED]);
            self.pelvis.extend_from_slice(&others.pelvis[all.clone()]);
            self.path.extend_from_slice(&others.path[all.clone()]);
            self.stands.extend_from_slice(&others.stands[all]);
            self.takes.push(Take { name: t.name.clone(), first, count: t.count });
        }
    }

    pub fn remove(&mut self, take: usize) {
        if take >= self.takes.len() {
            return;
        }
        let t = self.takes.remove(take);
        let (first, end) = (t.first as usize, (t.first + t.count) as usize);
        self.turns.drain(first * MOVED..end * MOVED);
        self.pelvis.drain(first..end);
        self.path.drain(first..end);
        self.stands.drain(first..end);
        self.takes[take..].iter_mut().for_each(|later| later.first -= t.count);
    }

    /// Takes some of the lean of the whole body out of the last take.
    pub fn straighten(&mut self, part: f32) {
        let Some(t) = self.takes.last().cloned() else { return };
        for m in t.first as usize..(t.first + t.count) as usize {
            let q = self.turn_at(m, H_PELVIS);
            let back = Quat::IDENTITY.slerp(Quat::from_to(q * Vec3::Y, Vec3::Y), part);
            self.turns[m * MOVED + H_PELVIS] = pack_turn((back * q).normalize());
        }
    }

    /// Makes the last take last `seconds`. Where the person hardly moves it is shortened most.
    pub fn quicken(&mut self, seconds: f32) {
        let Some(t) = self.takes.last().cloned() else { return };
        let (first, count, new) = (t.first as usize, t.count as usize, (seconds * RATE) as usize + 1);
        if first + count != self.len() || new < 12 || new >= count {
            return;
        }
        let spot = |m: usize| Vec3::new(self.path[m][0], self.path[m][1], self.path[m][2]) + self.pelvis_at(m);
        let mut moved = vec![0.0f32; count];
        for i in 1..count {
            let (a, b) = (first + i - 1, first + i);
            let turned: f32 = (0..MOVED).map(|bone| 1.0 - self.turn_at(a, bone).dot(self.turn_at(b, bone)).abs().min(1.0)).map(|v| v.sqrt()).sum();
            moved[i] = moved[i - 1] + turned * 0.1 + (spot(b) - spot(a)).length() * 2.0 + 0.002;
        }
        // Nobody starts and stops within a moment.
        let mut at: Vec<f32> = (0..new).map(|k| {
            let share = moved[count - 1] * k as f32 / (new - 1) as f32;
            let i = moved.partition_point(|m| *m < share).clamp(1, count - 1);
            (i - 1) as f32 + ((share - moved[i - 1]) / (moved[i] - moved[i - 1])).clamp(0.0, 1.0)
        }).collect();
        for _ in 0..4 {
            for k in 1..new - 1 {
                at[k] = (at[k - 1] + at[k] * 2.0 + at[k + 1]) * 0.25;
            }
        }
        let (mut turns, mut pelvis, mut path, mut stands) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for at in at {
            let (a, part) = (first + at as usize, at - at.floor());
            let b = (a + 1).min(first + count - 1);
            turns.extend((0..MOVED).map(|bone| pack_turn(self.turn_at(a, bone).nlerp(self.turn_at(b, bone), part))));
            pelvis.push([0, 1, 2].map(|i| (self.pelvis[a][i] as f32 + (self.pelvis[b][i] as f32 - self.pelvis[a][i] as f32) * part) as i16));
            let [ax, ay, az, ah] = self.path[a];
            let [bx, by, bz, bh] = self.path[b];
            path.push([ax + (bx - ax) * part, ay + (by - ay) * part, az + (bz - az) * part, ah + angle_to(ah, bh) * part]);
            stands.push(self.stands[if part < 0.5 { a } else { b }]);
        }
        self.turns.truncate(first * MOVED);
        self.pelvis.truncate(first);
        self.path.truncate(first);
        self.stands.truncate(first);
        self.turns.extend(turns);
        self.pelvis.extend(pelvis);
        self.path.extend(path);
        self.stands.extend(stands);
        if let Some(t) = self.takes.last_mut() {
            t.count = new as u32;
        }
    }

    /// Adds a take once more, as in a mirror.
    pub fn add_mirrored(&mut self, take: usize, name: &str) -> Result<(), AnimError> {
        let Some(t) = self.takes.get(take).cloned() else { return Err(AnimError::new("no such take")) };
        if self.len() + t.count as usize > MAX_MOMENTS || name.is_empty() || name.len() > 64 {
            return Err(AnimError::new("too many recordings, or a name that is too long"));
        }
        let first = self.len() as u32;
        for m in t.first as usize..(t.first + t.count) as usize {
            for bone in 0..MOVED {
                let other = match bone {
                    H_COLLAR_L..=H_HAND_L => bone + 4,
                    H_COLLAR_R..=H_HAND_R => bone - 4,
                    H_THIGH_L..=H_TOE_L => bone + 4,
                    H_THIGH_R..=H_TOE_R => bone - 4,
                    _ => bone,
                };
                let q = self.turn_at(m, other);
                self.turns.push(pack_turn(Quat::new(q.x, -q.y, -q.z, q.w)));
            }
            let [x, y, z] = self.pelvis[m];
            self.pelvis.push([-x, y, z]);
            let [x, y, z, heading] = self.path[m];
            self.path.push([-x, y, z, -heading]);
            let s = self.stands[m];
            self.stands.push((s & 5) << 1 | s >> 1 & 5 | s & ROUND);
        }
        self.takes.push(Take { name: name.to_string(), first, count: t.count });
        Ok(())
    }

    /// The pose between two moments of a take, with the pelvis seen from the path. Only bones that recordings move change.
    pub fn sample(&self, moment: usize, part: f32, to: &mut Pose) {
        let next = self.next(moment);
        for bone in 0..MOVED {
            let a = unpack_turn(self.turns[moment * MOVED + bone]);
            let q = if part > 0.0 { a.nlerp(unpack_turn(self.turns[next * MOVED + bone]), part) } else { a };
            (to.rx[bone], to.ry[bone], to.rz[bone], to.rw[bone]) = (q.x, q.y, q.z, q.w);
        }
        let p = self.pelvis_at(moment).lerp(self.pelvis_at(next), part);
        (to.px[H_PELVIS], to.py[H_PELVIS], to.pz[H_PELVIS]) = (p.x, p.y, p.z);
    }

    /// The moment after this one, or the same at the end of its take.
    pub fn next(&self, moment: usize) -> usize {
        let end = self.take_of(moment).map_or(moment, |t| (t.first + t.count) as usize - 1);
        (moment + 1).min(end)
    }

    pub(crate) fn turn_at(&self, moment: usize, bone: usize) -> Quat {
        unpack_turn(self.turns[moment * MOVED + bone])
    }

    pub(crate) fn pelvis_at(&self, moment: usize) -> Vec3 {
        let p = self.pelvis[moment];
        Vec3::new(p[0] as f32, p[1] as f32, p[2] as f32) * FINE
    }

    /// X and Z on the ground and the heading.
    pub fn path_at(&self, moment: usize) -> [f32; 3] {
        let [x, _, z, heading] = self.path[moment];
        [x, z, heading]
    }

    /// How high the path is off the floor.
    pub fn rise_at(&self, moment: usize) -> f32 {
        self.path[moment][1]
    }

    pub fn find(&self, take: &str) -> Option<&Take> {
        self.takes.iter().find(|t| t.name == take)
    }

    /// Which feet stand and which hands hold: 1 left foot, 2 right foot, 4 left hand, 8 right hand.
    pub fn stands_at(&self, moment: usize) -> u8 {
        self.stands[moment]
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = MAGIC.to_vec();
        for v in [VERSION, MOVED as u32, self.takes.len() as u32, self.len() as u32] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for t in &self.takes {
            out.push(t.name.len() as u8);
            out.extend_from_slice(t.name.as_bytes());
            out.extend_from_slice(&t.count.to_le_bytes());
        }
        self.turns.iter().flatten().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        self.pelvis.iter().flatten().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        self.path.iter().flatten().for_each(|v| out.extend_from_slice(&v.to_le_bytes()));
        out.extend_from_slice(&self.stands);
        out
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Motions, AnimError> {
        let bad = |what: &str| AnimError::new(format!("this isn't a file of movements: {what}"));
        let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
        if bytes.get(..4) != Some(&MAGIC[..]) {
            return Err(bad("wrong beginning"));
        }
        let (Some(version), Some(moved), Some(takes), Some(count)) = (word(4), word(8), word(12), word(16)) else { return Err(bad("too short")) };
        if version != VERSION || moved as usize != MOVED {
            return Err(AnimError::new("these movements are for another version of the engine. Import the recordings again"));
        }
        let count = count as usize;
        if count > MAX_MOMENTS || takes > 4096 {
            return Err(bad("too many"));
        }
        let mut out = Motions::default();
        let (mut at, mut first) = (20, 0u32);
        for _ in 0..takes {
            let long = bytes.get(at).map_or(0, |b| *b as usize);
            let name = bytes.get(at + 1..at + 1 + long).and_then(|b| std::str::from_utf8(b).ok());
            let (Some(name), Some(n)) = (name, word(at + 1 + long)) else { return Err(bad("a name")) };
            if n == 0 || n as usize > count {
                return Err(bad("a length"));
            }
            out.takes.push(Take { name: name.to_string(), first, count: n });
            first += n;
            at += 5 + long;
        }
        if first as usize != count || bytes.len() != at + count * (MOVED * 6 + 6 + 16 + 1) {
            return Err(bad("the parts don't fit"));
        }
        let (turns, rest) = bytes[at..].split_at(count * MOVED * 6);
        let (pelvis, rest) = rest.split_at(count * 6);
        let (path, stands) = rest.split_at(count * 16);
        out.turns = turns.chunks_exact(6).map(|c| [u16::from_le_bytes([c[0], c[1]]), u16::from_le_bytes([c[2], c[3]]), u16::from_le_bytes([c[4], c[5]])]).collect();
        out.pelvis = pelvis.chunks_exact(6).map(|c| [i16::from_le_bytes([c[0], c[1]]), i16::from_le_bytes([c[2], c[3]]), i16::from_le_bytes([c[4], c[5]])]).collect();
        let float = |c: &[u8]| f32::from_le_bytes([c[0], c[1], c[2], c[3]]);
        out.path = path.chunks_exact(16).map(|c| [float(c), float(&c[4..]), float(&c[8..]), float(&c[12..])]).collect();
        if !out.path.iter().flatten().all(|v| v.is_finite() && v.abs() < 1e5) {
            return Err(bad("a path"));
        }
        out.stands = stands.to_vec();
        Ok(out)
    }
}

/// When a foot stands: its ball is low and hardly moves. Single frames that say otherwise don't count.
fn stands_on(ball: &[Vec3], floor: f32, second: f32) -> Vec<bool> {
    let n = ball.len();
    let is_still = |i: usize| {
        let (a, b) = (ball[i.max(1) - 1], ball[(i + 1).min(n - 1)]);
        (b - a).length() * second * 0.5 < 0.35 && ball[i].y - floor < 0.05
    };
    let raw: Vec<bool> = (0..n).map(is_still).collect();
    let reach = (second * 0.05) as usize;
    (0..n).map(|i| {
        let part = &raw[i.max(reach) - reach..(i + reach + 1).min(n)];
        part.iter().filter(|s| **s).count() * 2 > part.len()
    }).collect()
}

#[cfg(test)]
#[path = "tests_motions.rs"]
pub(crate) mod tests;


//! What hangs loosely on a person: skirts, the lower part of coats, capes and long hair. Each is a net of knots for
//! `aero_anim::worn` and a fine surface whose corners go with the four knots around them.
use crate::people::anatomy::{y_at, BodyAnchors, BodyMeasures};
use crate::people::human::{eval_arm_sdf, eval_leg_sdf, eval_torso_sdf};
use crate::people::human_details::*;
use crate::people::skin::SkinnedBody;
use crate::people::spec::{HairStyle, HumanoidSpec};
use aero_math::{atan2, cos, sin, Vec2, Vec3, Vec4, PI, TAU};

/// What a net is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Garment {
    Skirt,
    Coat,
    Cape,
    Hair,
    Tail,
}

/// A net of knots. Knot (row, column) is `first + row * across + column`, and moves bone `HUMANOID_BONE_COUNT + knot`.
#[derive(Clone, Copy, Debug)]
pub struct Net {
    pub garment: Garment,
    pub first: usize,
    pub across: usize,
    pub down: usize,
    pub is_round: bool,
    /// Rows from the top that are sewn to the body, and rows that are buttoned up in front.
    pub held: usize,
    pub buttons: usize,
    /// A bit for each limb it bumps into.
    pub touches: u32,
    /// Which way it is off the body, or zero if that is around the body.
    pub faces: Vec3,
    pub stiff: f32,
    pub air: f32,
    pub along: f32,
}

/// A part of the body that cloth lies on: its bone, both ends, and how thick it is there.
#[derive(Clone, Copy, Debug)]
pub struct BodyLimb {
    pub bone: u16,
    pub ends: [Vec3; 2],
    pub thick: [f32; 2],
}

#[derive(Clone, Default, Debug)]
pub struct Hanging {
    pub nets: Vec<Net>,
    pub rest: Vec<Vec3>,
    /// The bones each knot goes with, as far as it does.
    pub holds: Vec<[(u16, f32); 2]>,
    pub limbs: Vec<BodyLimb>,
}

const HIPS: u32 = 1;
const LEGS: u32 = 0b11110;
const TRUNK: u32 = 0b1100000;
const HEAD: u32 = 0b10000000;
const ARMS: u32 = 0b1111_0000_0000;

fn limbs_of(spec: &HumanoidSpec, m: &BodyMeasures, a: &BodyAnchors) -> Vec<BodyLimb> {
    let k = m.height / 1.75;
    // What is worn below makes the trunk thicker.
    let trunk = if spec.armour.is_some() || spec.coat.is_some() { 0.045 } else if spec.belt.is_some() { 0.030 } else { 0.012 } * k;
    let limb = |bone, from, to, r0, r1| BodyLimb { bone, ends: [from, to], thick: [r0, r1] };
    let across = |y: f32, z: f32, wide: f32, deep: f32| {
        let x = (wide - deep).max(0.0) * 0.5;
        (Vec3::new(-x, y, z), Vec3::new(x, y, z), deep * 0.5 + trunk)
    };
    let hips = across(y_at(m.h_hip), 0.016, m.hip_w, m.hip_d);
    let belly = across(y_at(m.h_waist), -0.004, m.waist_w, m.waist_d);
    let chest = across(y_at(m.h_chest), 0.006, m.chest_w * 1.04, m.chest_d);
    let (thigh, knee, calf) = (m.thigh_w.max(m.thigh_d) * 0.5, m.knee_w * 0.52, m.calf_w.max(m.calf_d) * 0.48);
    let head = Vec3::new(0.0, y_at(m.h_chin + m.head_h * 0.52), 0.012);
    vec![
        limb(B_PELVIS, hips.0, hips.1, hips.2, hips.2),
        limb(B_THIGH_L, a.hip_l, a.knee_l, thigh, knee),
        limb(B_THIGH_R, a.hip_r, a.knee_r, thigh, knee),
        limb(B_SHIN_L, a.knee_l, a.ankle_l, calf, calf * 0.8),
        limb(B_SHIN_R, a.knee_r, a.ankle_r, calf, calf * 0.8),
        limb(B_TORSO, belly.0, belly.1, belly.2, belly.2),
        limb(B_CHEST, chest.0, chest.1, chest.2, chest.2),
        limb(B_HEAD, head, head + Vec3::Y * 0.01, m.head_d * 0.47, m.head_d * 0.47),
        limb(B_UPPER_ARM_L, a.shoulder_l, a.elbow_l, m.upper_arm_w * 0.52, m.elbow_w * 0.52),
        limb(B_UPPER_ARM_R, a.shoulder_r, a.elbow_r, m.upper_arm_w * 0.52, m.elbow_w * 0.52),
        limb(B_FOREARM_L, a.elbow_l, a.wrist_l, m.forearm_w * 0.52, m.wrist_w * 0.6),
        limb(B_FOREARM_R, a.elbow_r, a.wrist_r, m.forearm_w * 0.52, m.wrist_w * 0.6),
    ]
}

/// Around the body from the front over its right side, at angle `th`.
fn way(th: f32) -> Vec3 {
    Vec3::new(sin(th), 0.0, -cos(th))
}

/// The surface of something worn: a table of points, `u` around and `t` down.
struct Cut {
    wide: usize,
    long: usize,
    points: Vec<Vec3>,
    is_round: bool,
}

impl Cut {
    fn new(wide: usize, long: usize, is_round: bool, f: impl Fn(f32, f32) -> Vec3) -> Cut {
        let mut points = Vec::with_capacity((wide + 1) * (long + 1));
        for row in 0..=long {
            for column in 0..=wide {
                points.push(f(column as f32 / wide as f32, row as f32 / long as f32));
            }
        }
        Cut { wide, long, points, is_round }
    }

    fn at(&self, u: f32, t: f32) -> Vec3 {
        let u = if self.is_round { u - u.floor() } else { u.clamp(0.0, 1.0) };
        let (x, y) = (u * self.wide as f32, t.clamp(0.0, 1.0) * self.long as f32);
        let (c, r) = ((x as usize).min(self.wide - 1), (y as usize).min(self.long - 1));
        let of = |r: usize, c: usize| self.points[r * (self.wide + 1) + c];
        let (fx, fy) = (x - c as f32, y - r as f32);
        of(r, c).lerp(of(r, c + 1), fx).lerp(of(r + 1, c).lerp(of(r + 1, c + 1), fx), fy)
    }

    /// Hangs down from `top` to `hem` around what `solid` tells, never narrower than above it. `opens` is how much
    /// wider it gets.
    fn around(from: f32, to: f32, wide: usize, long: usize, is_round: bool, (top, hem): (f32, f32), opens: f32, solid: impl Fn(Vec3) -> f32) -> Cut {
        let mut far = vec![0.0f32; (wide + 1) * (long + 1)];
        for row in 0..=long {
            let y = top + (hem - top) * row as f32 / long as f32;
            for column in 0..=wide {
                let dir = way(from + (to - from) * column as f32 / wide as f32);
                let mut r = 0.75;
                for _ in 0..60 {
                    let d = solid(dir * r + Vec3::Y * y);
                    if d < 0.0008 || r < 0.03 {
                        break;
                    }
                    r -= (d * 0.85).max(0.0012);
                }
                far[row * (wide + 1) + column] = r.max(0.03);
            }
        }
        // Cloth is tight from side to side, and hangs from the widest place.
        for row in 0..=long {
            let of = row * (wide + 1);
            for _ in 0..3 {
                let old = far[of..of + wide + 1].to_vec();
                for c in 0..=wide {
                    let (l, r) = match (is_round, c) {
                        (true, 0) => (old[wide - 1], old[1]),
                        (true, c) if c == wide => (old[wide - 1], old[1]),
                        (false, 0) => (old[0], old[1]),
                        (false, c) if c == wide => (old[wide - 1], old[wide]),
                        _ => (old[c - 1], old[c + 1]),
                    };
                    let smooth = old[c] * 0.5 + (l + r) * 0.25;
                    far[of + c] = if row == 0 { old[c] * 0.6 + smooth * 0.4 } else { smooth.max(old[c]) };
                }
            }
            if row > 0 {
                for c in 0..=wide {
                    far[of + c] = far[of + c].max(far[of - wide - 1 + c]) + opens / long as f32;
                }
            }
        }
        Cut::new(wide, long, is_round, |u, t| {
            let (c, r) = ((u * wide as f32).round() as usize, (t * long as f32).round() as usize);
            way(from + (to - from) * u) * far[r * (wide + 1) + c] + Vec3::Y * (top + (hem - top) * t)
        })
    }
}

/// Everything of a person that hangs loosely, with its surface.
struct Sewing {
    hanging: Hanging,
    cuts: Vec<Cut>,
}

impl Sewing {
    fn add(&mut self, garment: Garment, cut: Cut, (across, down): (usize, usize), hold: impl Fn(f32) -> [(u16, f32); 2], net: impl FnOnce(&mut Net)) {
        let mut new = Net {
            garment, first: self.hanging.rest.len(), across, down, is_round: cut.is_round, held: 1, buttons: 0,
            touches: 0, faces: Vec3::ZERO, stiff: 0.3, air: 1.0, along: 0.35,
        };
        net(&mut new);
        for row in 0..down {
            let t = row as f32 / (down - 1) as f32;
            for column in 0..across {
                let u = if across == 1 { 0.5 } else { column as f32 / if cut.is_round { across } else { across - 1 } as f32 };
                self.hanging.rest.push(cut.at(u, t));
                self.hanging.holds.push(hold(t));
            }
        }
        self.hanging.nets.push(new);
        self.cuts.push(cut);
    }
}

/// Where the lower part of a coat is sewn on.
pub(crate) fn coat_seam(m: &BodyMeasures) -> f32 {
    y_at(m.h_waist) + 0.004
}

/// How far down a hem is: 0 for the usual, 1 for down to the feet.
fn hem(m: &BodyMeasures, usual: f32, long: f32) -> f32 {
    usual + (y_at(m.h_ankle) + 0.015 - usual) * long.clamp(0.0, 1.0)
}

/// Down to where long hair and a tail hang.
fn hair_end(m: &BodyMeasures, style: HairStyle) -> f32 {
    y_at(m.h_chin) - m.head_h * if style == HairStyle::Long { 0.62 } else { 0.66 }
}

fn sew(spec: &HumanoidSpec, m: &BodyMeasures, a: &BodyAnchors) -> Sewing {
    let k = m.height / 1.75;
    let mut all = Sewing { hanging: Hanging { limbs: limbs_of(spec, m, a), ..Default::default() }, cuts: Vec::new() };
    let legs = |p: Vec3| eval_leg_sdf(p, -1.0, m, a).min(eval_leg_sdf(p, 1.0, m, a));
    let waist = [(B_PELVIS, 0.72), (B_TORSO, 0.28)];
    let below = |t: f32| if t <= 0.0 { waist } else { [(B_PELVIS, 1.0), (B_TORSO, 0.0)] };
    if spec.skirt.is_some() {
        let (top, hem) = (y_at(m.h_waist - 0.015), hem(m, y_at(m.h_knee - m.head_h * 0.28), spec.skirt_long));
        let opens = (0.075 + 0.05 * spec.skirt_long) * k;
        let cut = Cut::around(PI, PI + TAU, 40, 14, true, (top, hem), opens, |p| eval_torso_sdf(p, m, a).min(legs(p) - 0.004) - 0.012 * k);
        let rows = if spec.skirt_long > 0.5 { 8 } else { 6 };
        all.add(Garment::Skirt, cut, (14, rows), below, |n| {
            (n.touches, n.stiff, n.air) = (HIPS | LEGS, 0.16, 1.1);
        });
    }
    if spec.coat.is_some() {
        let usual = y_at(m.h_crotch) - 0.10 * k;
        let hem = hem(m, usual, spec.coat_long);
        // Over a skirt it needs room.
        let ease = if spec.skirt.is_some() { 0.040 } else { 0.0215 } * k;
        let cut = Cut::around(0.0, TAU, 40, 14, false, (coat_seam(m), hem), (0.030 + 0.03 * spec.coat_long) * k, |p| eval_torso_sdf(p, m, a).min(legs(p) - 0.012) - ease);
        let long = coat_seam(m) - hem;
        let rows = ((long / 0.085).round() as usize + 1).clamp(4, 9);
        let closed = ((coat_seam(m) - y_at(m.h_hip) + 0.02) / long * (rows - 1) as f32).round() as usize;
        all.add(Garment::Coat, cut, (15, rows), below, |n| {
            n.buttons = closed + 1;
            (n.touches, n.stiff, n.air, n.along) = (HIPS | LEGS, 0.45, 0.6, 0.4);
        });
    }
    if spec.cape.is_some() {
        let half = 1.36;
        let shoulder = a.shoulder_l.y - 0.06 * k;
        let neck = y_at(m.h_neck_base) + 0.004 * k;
        let hem = y_at(m.h_knee) - 0.20 * k;
        let ease = if spec.coat.is_some() || spec.armour.is_some() { 0.060 } else { 0.042 } * k;
        let body = |p: Vec3| {
            // The arms count only near the shoulder: they come down beside it.
            let arms = eval_arm_sdf(p, -1.0, m, a, 0.2).min(eval_arm_sdf(p, 1.0, m, a, 0.2)).max(shoulder - 0.03 * k - p.y) + 0.018 * k;
            eval_torso_sdf(p, m, a).min(legs(p)).min(arms) - ease
        };
        let fall = Cut::around(PI - half, PI + half, 30, 12, false, (shoulder, hem), 0.10 * k, body);
        // Over the shoulders from the neck, then down.
        let over = 0.16;
        let cut = Cut::new(30, 24, false, |u, t| {
            let low = fall.at(u, ((t - over) / (1.0 - over)).max(0.0));
            if t >= over {
                return low;
            }
            let dir = way(PI - half + 2.0 * half * u);
            let start = Vec3::new(dir.x * (m.neck_w * 0.60 + 0.016 * k), neck, dir.z * (m.neck_d * 0.62 + 0.016 * k) + 0.008);
            let s = t / over * PI * 0.5;
            let (out, down) = (sin(s), 1.0 - cos(s));
            let mut p = Vec3::new(start.x + (low.x - start.x) * out, start.y + (low.y - start.y) * down, start.z + (low.z - start.z) * out);
            for _ in 0..12 {
                p.y += (-body(p)).max(0.0);
            }
            p
        });
        all.add(Garment::Cape, cut, (11, 11), |_| [(B_CHEST, 1.0), (B_TORSO, 0.0)], |n| {
            (n.held, n.faces) = (3, Vec3::Z);
            (n.touches, n.stiff, n.air, n.along) = (HIPS | LEGS | TRUNK | ARMS, 0.10, 1.0, 0.45);
        });
    }
    let covered = spec.helmet.is_some() || spec.hat.is_some();
    if matches!(spec.hair, HairStyle::Long | HairStyle::Tail) && !covered {
        let (chin, hh, hd) = (y_at(m.h_chin), m.head_h, m.head_d * 0.5);
        let end = hair_end(m, spec.hair);
        if spec.hair == HairStyle::Long {
            let half = 1.9;
            let cut = Cut::new(24, 12, false, |u, t| {
                let dir = way(PI - half + 2.0 * half * u);
                let (rx, rz) = (m.head_w * 0.5 * (1.12 - 0.12 * t), hd * (1.12 - 0.22 * t));
                Vec3::new(dir.x * rx, chin + hh * 0.42 + (end - chin - hh * 0.42) * t, dir.z * rz + 0.012 + 0.016 * t)
            });
            all.add(Garment::Hair, cut, (7, 6), |_| [(B_HEAD, 1.0), (B_NECK, 0.0)], |n| {
                n.held = 2;
                (n.touches, n.stiff, n.air, n.along) = (TRUNK | HEAD, 0.30, 0.45, 0.35);
            });
        } else {
            let cut = Cut::new(1, 12, false, |_, t| tail_line(m, t));
            all.add(Garment::Tail, cut, (1, 7), |_| [(B_HEAD, 1.0), (B_NECK, 0.0)], |n| {
                (n.held, n.faces) = (2, Vec3::Z);
                (n.touches, n.stiff, n.air, n.along) = (TRUNK | HEAD, 0.16, 0.35, 0.3);
            });
        }
    }
    all
}

/// The middle of a tail of hair, from where it is bound to its tip.
pub(crate) fn tail_line(m: &BodyMeasures, t: f32) -> Vec3 {
    let (chin, hh, hd) = (y_at(m.h_chin), m.head_h, m.head_d * 0.5);
    let (top, end) = (chin + hh * 0.60, hair_end(m, HairStyle::Tail));
    let out = hd + 0.010 + 0.046 * sin((t * 1.6).min(1.0) * PI * 0.5) - 0.014 * t;
    Vec3::new(0.0, top + (end - top) * t, out)
}

/// The nets of what a person wears.
pub fn hanging_of(spec: &HumanoidSpec, m: &BodyMeasures, a: &BodyAnchors) -> Hanging {
    sew(spec, m, a).hanging
}

/// The bones and weights of a point of a net.
fn sewn(net: &Net, u: f32, t: f32) -> ([u16; 4], Vec4) {
    let bone = |row: usize, column: usize| HUMANOID_BONE_COUNT + (net.first + row * net.across + column) as u16;
    let y = t.clamp(0.0, 1.0) * (net.down - 1) as f32;
    let row = (y as usize).min(net.down - 2);
    let fy = y - row as f32;
    if net.across == 1 {
        return ([bone(row, 0), bone(row + 1, 0), 0, 0], Vec4::new(1.0 - fy, fy, 0.0, 0.0));
    }
    let columns = if net.is_round { net.across } else { net.across - 1 };
    let x = if net.is_round { u - u.floor() } else { u.clamp(0.0, 1.0) } * columns as f32;
    let c = (x as usize).min(columns - 1);
    let (fx, next) = (x - c as f32, (c + 1) % net.across);
    let w = Vec4::new((1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy);
    ([bone(row, c), bone(row, next), bone(row + 1, c), bone(row + 1, next)], w)
}

/// The knots that a point of hair goes with, or none if it stays with the head.
pub(crate) fn hair_knots(net: &Net, m: &BodyMeasures, p: Vec3) -> Option<([u16; 4], Vec4)> {
    let (chin, hh) = (y_at(m.h_chin), m.head_h);
    if net.garment == Garment::Tail {
        let (top, end) = (tail_line(m, 0.0), tail_line(m, 1.0));
        let t = (top.y - p.y) / (top.y - end.y);
        return (p.z > m.head_d * 0.5 + 0.006 && t > 0.0 || t > 0.45).then(|| sewn(net, 0.5, t));
    }
    let top = chin + hh * 0.42;
    let t = (top - p.y) / (top - hair_end(m, HairStyle::Long));
    let angle = atan2(p.x, p.z);
    (t > 0.0).then(|| sewn(net, 0.5 - angle / 3.8, t))
}

/// Folds that a cloth has when it hangs still, in metres off its surface.
fn folds(garment: Garment, u: f32, t: f32, k: f32) -> f32 {
    let deep = t * t * (3.0 - 2.0 * t);
    match garment {
        Garment::Skirt => {
            // Pleats: steep on one side, flat on the other.
            let x = u * 22.0;
            let x = x - x.floor();
            let saw = if x < 0.75 { x / 0.75 } else { (1.0 - x) / 0.25 };
            (saw - 0.5) * 0.017 * k * (0.12 + 0.88 * t)
        }
        Garment::Coat => (sin(u * TAU * 5.0 + 0.7) * 0.6 + sin(u * TAU * 9.0 + 2.0 + t) * 0.4) * 0.009 * k * deep,
        Garment::Cape => (sin(u * TAU * 4.5 + 0.4) * 0.65 + sin(u * TAU * 8.0 + 1.3 + t * 1.5) * 0.35) * 0.024 * k * deep.max(t * 0.35),
        _ => 0.0,
    }
}

/// Adds the surfaces of all that hangs, but hair, which is made with the rest of the hair.
pub(crate) fn append_hanging(body: &mut SkinnedBody, spec: &HumanoidSpec, m: &BodyMeasures, a: &BodyAnchors, lod: u8) -> Hanging {
    let all = sew(spec, m, a);
    let k = m.height / 1.75;
    for (net, cut) in all.hanging.nets.iter().zip(&all.cuts) {
        let (part, tag, color, thick) = match net.garment {
            Garment::Skirt => (PMAT_SKIRT, REG_SKIRT, spec.skirt, 0.003),
            Garment::Coat => (PMAT_COAT, REG_COAT, spec.coat, 0.006),
            Garment::Cape => (PMAT_CAPE, REG_CAPE, spec.cape, 0.004),
            Garment::Hair | Garment::Tail => continue,
        };
        let (wide, long) = match (net.garment, lod) {
            (Garment::Skirt, 0) => (132, 12),
            (Garment::Skirt, _) => (44, 6),
            (_, 0) => (72, 16),
            _ => (32, 8),
        };
        cloth(body, net, cut, (wide, long), (part, tag, color.unwrap_or(spec.skin_color)), thick * k, k);
    }
    all.hanging
}

fn cloth(body: &mut SkinnedBody, net: &Net, cut: &Cut, (wide, long): (usize, usize), (part, tag, color): (u8, u8, Vec3), thick: f32, k: f32) {
    let row_of = wide + 1;
    let surface = |u: f32, t: f32| {
        let e = 0.01;
        let (l, r) = if net.is_round { (u - e, u + e) } else { ((u - e).max(0.0), (u + e).min(1.0)) };
        let aside = cut.at(r, t) - cut.at(l, t);
        let down = cut.at(u, (t + e).min(1.0)) - cut.at(u, (t - e).max(0.0));
        cut.at(u, t) + aside.cross(down).normalize_or(Vec3::Z) * folds(net.garment, u, t, k)
    };
    let mut at = Vec::with_capacity(row_of * (long + 1));
    for row in 0..=long {
        for column in 0..=wide {
            at.push(surface(column as f32 / wide as f32, row as f32 / long as f32));
        }
    }
    let of = |row: usize, column: usize| at[row * row_of + column];
    let size = (of(long, wide / 2) - of(0, wide / 2)).length();
    let put = |body: &mut SkinnedBody, p: Vec3, n: Vec3, along: Vec3, u: f32, t: f32, shade: f32| {
        let (joints, weights) = sewn(net, u, t);
        body.mesh.positions.push(p);
        body.mesh.normals.push(n);
        body.mesh.uvs.push(Vec2::new(u * 2.6, t * size * 1.8));
        body.mesh.tangents.push(along.normalize_or(Vec3::X).extend(1.0));
        body.colors.push((color * shade).extend(1.0));
        body.joints.push(joints);
        body.weights.push(weights);
        body.region_tags.push(tag);
        body.ao.push(shade);
        body.mesh.positions.len() as u32 - 1
    };
    let face = |body: &mut SkinnedBody, a: u32, b: u32, c: u32| {
        body.mesh.indices.extend_from_slice(&[a, b, c]);
        body.part_ids.push(part as u32);
    };
    let mut sides = [Vec::new(), Vec::new()];
    for row in 0..=long {
        for column in 0..=wide {
            let (l, r) = match (net.is_round, column) {
                (true, 0) => (wide - 1, 1),
                (true, c) if c == wide => (wide - 1, 1),
                (_, c) => (c.saturating_sub(1), (c + 1).min(wide)),
            };
            let aside = of(row, r) - of(row, l);
            let n = aside.cross(of((row + 1).min(long), column) - of(row.saturating_sub(1), column)).normalize_or(Vec3::Z);
            let (u, t) = (column as f32 / wide as f32, row as f32 / long as f32);
            // The valleys of the folds are darker.
            let hollow = folds(net.garment, u, t, k) / (0.012 * k);
            let shade = (0.93 + 0.07 * hollow).clamp(0.78, 1.0);
            let p = of(row, column);
            sides[0].push(put(body, p, n, aside, u, t, shade));
            sides[1].push(put(body, p - n * thick, -n, aside, u, t, 0.7));
        }
    }
    for row in 0..long {
        for column in 0..wide {
            let i = row * row_of + column;
            let quad = [i, i + 1, i + row_of, i + row_of + 1];
            let [a, b, c, d] = quad.map(|i| sides[0][i]);
            face(body, a, b, c);
            face(body, b, d, c);
            let [a, b, c, d] = quad.map(|i| sides[1][i]);
            face(body, a, c, b);
            face(body, b, c, d);
        }
    }
    // The edges are as thick as the cloth.
    let edge = |body: &mut SkinnedBody, i: usize, j: usize, n: Vec3| {
        let of_side = |s: usize, i: usize| sides[s][i] as usize;
        let mut four = [0u32; 4];
        for (slot, (s, i)) in [(0, i), (0, j), (1, i), (1, j)].into_iter().enumerate() {
            let v = of_side(s, i);
            let (p, along) = (body.mesh.positions[v], body.mesh.tangents[v].xyz());
            let (column, row) = (i % row_of, i / row_of);
            four[slot] = put(body, p, n, along, column as f32 / wide as f32, row as f32 / long as f32, 0.9);
        }
        face(body, four[0], four[1], four[2]);
        face(body, four[1], four[3], four[2]);
    };
    for column in 0..wide {
        edge(body, long * row_of + column, long * row_of + column + 1, -Vec3::Y);
    }
    if !net.is_round {
        for row in 0..long {
            let (first, last) = (row * row_of, row * row_of + wide);
            let out = (at[first] - at[first + 1]).normalize_or(Vec3::X);
            edge(body, first + row_of, first, out);
            let out = (at[last] - at[last - 1]).normalize_or(Vec3::X);
            edge(body, last, last + row_of, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::people::anatomy::SOLE_Y;
    use crate::people::{anchors_for, build_body_from_words, measures_for, parse_body_spec, BodySpec};

    fn worn(words: &str) -> (Hanging, SkinnedBody, BodyMeasures) {
        let Ok(BodySpec::Human(spec)) = parse_body_spec(words) else { panic!("{words}") };
        let m = measures_for(&spec);
        (hanging_of(&spec, &m, &anchors_for(&m)), build_body_from_words(words, 0).unwrap(), m)
    }

    #[test]
    fn what_hangs_has_knots_that_its_surface_follows() {
        for (words, nets) in [
            ("humanoid", 0), ("humanoid female skirt=red hair=short", 1), ("humanoid longcoat=brown", 1),
            ("humanoid cape=red", 1), ("humanoid female gown=blue", 2), ("humanoid female hair=tail coat=grey", 2),
        ] {
            let (hanging, body, m) = worn(words);
            assert_eq!(hanging.nets.len(), nets, "{words}");
            assert_eq!(body.bone_count as usize, HUMANOID_BONE_COUNT as usize + hanging.rest.len(), "{words}");
            assert!(hanging.rest.iter().all(|p| p.is_finite() && p.y > SOLE_Y && p.y < SOLE_Y + m.height), "{words}");
            let mut used = vec![false; hanging.rest.len()];
            for ((p, joints), weights) in body.mesh.positions.iter().zip(&body.joints).zip(&body.weights) {
                assert!((weights.x + weights.y + weights.z + weights.w - 1.0).abs() < 1e-3, "{words}");
                for (j, w) in joints.iter().zip(weights.to_array()) {
                    if *j >= HUMANOID_BONE_COUNT && w > 0.0 {
                        let knot = (*j - HUMANOID_BONE_COUNT) as usize;
                        used[knot] = true;
                        assert!(p.distance(hanging.rest[knot]) < 0.30, "{words}: {p:?} goes with {:?}", hanging.rest[knot]);
                    }
                }
            }
            for net in &hanging.nets {
                let hem = net.first + (net.down - 1) * net.across;
                assert!(used[hem..hem + net.across].iter().all(|u| *u), "{words}: {:?}", net.garment);
            }
        }
    }
}

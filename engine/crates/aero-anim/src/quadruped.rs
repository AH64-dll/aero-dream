//! How four-legged animals stand, walk, trot, gallop and jump. Feet that carry stay where they stand on the
//! ground, and how long a step is follows from the size of the animal.
use crate::skeleton::{JointDesc, Pose, Skeleton, NO_PARENT};
use aero_math::{atan2, cos, powf, sin, Affine, Quat, Vec3, PI, TAU};

/// The first of the four legs, which have `upper lower cannon paw`. Legs: front left and right, hind left and right.
pub const Q_PELVIS: usize = 0;
pub const Q_SPINE: usize = 1;
pub const Q_CHEST: usize = 2;
pub const Q_NECK: usize = 3;
pub const Q_NECK_2: usize = 4;
pub const Q_HEAD: usize = 5;
pub const Q_TAIL: usize = 6;
pub const Q_LEGS: usize = 9;
pub const QUADRUPED_BONES: usize = Q_LEGS + 16;

/// Strides grow with speed: from walk to trot, and from trot to gallop, at these Froude numbers.
const TROT: (f32, f32) = (0.40, 0.62);
const GALLOP: (f32, f32) = (2.3, 3.2);

/// The bones of one animal in rest, and where its toes end.
#[derive(Clone, Debug)]
pub struct Quadruped {
    pub rest: [Vec3; QUADRUPED_BONES],
    pub toes: [Vec3; 4],
    /// Dogs bend their backs, wag, and curl their paws. Horses hardly do.
    pub limber: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct QuadrupedGait {
    pub forward_speed: f32,
    /// To the right.
    pub side_speed: f32,
    pub turn_rate: f32,
    pub phase: f32,
    pub time: f32,
    /// Everybody looks around in their own time.
    pub seed: u32,
    /// How far below its place it stands.
    pub below: f32,
    /// How high the ground is under each foot, from where it stands.
    pub ground: [f32; 4],
    /// From 0 on the ground to 1 in a jump, and how fast it rises.
    pub air: f32,
    pub climb: f32,
}

fn ramp(range: (f32, f32), x: f32) -> f32 {
    let t = ((x - range.0) / (range.1 - range.0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// `y` and `z` turned around `X`.
fn turned(v: [f32; 2], a: f32) -> [f32; 2] {
    let (s, c) = (sin(a), cos(a));
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

fn angle(v: [f32; 2]) -> f32 {
    atan2(v[1], v[0])
}

fn length(v: [f32; 2]) -> f32 {
    (v[0] * v[0] + v[1] * v[1]).sqrt()
}

fn wrapped(a: f32) -> f32 {
    a - TAU * ((a + PI) / TAU).floor()
}

impl Quadruped {
    pub fn skeleton(&self) -> Skeleton {
        const BODY: [(&str, u32); Q_LEGS] =
            [("pelvis", NO_PARENT), ("spine", 0), ("chest", 1), ("neck", 2), ("neck_2", 3), ("head", 4), ("tail_0", 0), ("tail_1", 6), ("tail_2", 7)];
        let mut names: Vec<(String, u32)> = BODY.iter().map(|(n, p)| (n.to_string(), *p)).collect();
        for (leg, name) in ["fl", "fr", "bl", "br"].into_iter().enumerate() {
            let root = if leg < 2 { Q_CHEST } else { Q_PELVIS };
            for (k, part) in ["upper", "lower", "cannon", "paw"].into_iter().enumerate() {
                names.push((format!("{name}_{part}"), if k == 0 { root } else { Q_LEGS + leg * 4 + k - 1 } as u32));
            }
        }
        let joints: Vec<JointDesc> = names.into_iter().enumerate().map(|(i, (name, parent))| {
            let from = if parent == NO_PARENT { Vec3::ZERO } else { self.rest[parent as usize] };
            JointDesc { name, parent, bind_local: Affine::at(self.rest[i] - from) }
        }).collect();
        Skeleton::new(&joints, Vec::new()).expect("the bones of an animal")
    }

    /// How long its legs are.
    fn leg(&self) -> f32 {
        self.rest[Q_LEGS + 8].y
    }

    /// Everything that the feet have to follow, as one speed.
    fn pace(&self, forward: f32, side: f32, turn: f32) -> f32 {
        let around = turn * 0.5 * self.leg();
        (forward * forward + side * side + around * around).sqrt()
    }

    /// Whole strides in a second.
    pub fn strides(&self, forward: f32, side: f32, turn: f32) -> f32 {
        let pace = self.pace(forward, side, turn);
        if pace < 0.03 {
            return 0.0;
        }
        let froude = pace * pace / (9.81 * self.leg());
        pace / (2.3 * powf(froude, 0.3) * self.leg()).max(0.25 * self.leg())
    }

    pub fn evaluate(&self, skel: &Skeleton, g: &QuadrupedGait, model: &mut Vec<Affine>, out: &mut Pose) {
        out.reset_from(&skel.rest_soa);
        let h = self.leg() / 0.76;
        let pace = self.pace(g.forward_speed, g.side_speed, g.turn_rate);
        let froude = pace * pace / (9.81 * self.leg());
        let (trot, gallop) = (ramp(TROT, froude), ramp(GALLOP, froude));
        let walk = 1.0 - trot;
        let goes = ramp((0.03, 0.35), pace) * (1.0 - g.air);
        let duty = (0.46 * powf(froude.max(0.02), -0.25)).clamp(0.22, 0.70);
        let strides = self.strides(g.forward_speed, g.side_speed, g.turn_rate);
        let standing = if strides > 0.0 { duty / strides } else { 0.0 };
        // When each foot comes down: one after the other, then crosswise in pairs, then hind and front.
        let starts: [f32; 4] = std::array::from_fn(|i| {
            let (w, t, l) = ([0.25, 0.75, 0.0, 0.5][i], [0.5, 1.0, 0.0, 0.5][i], [0.42, 0.55, 0.0, 0.13][i]);
            w * walk + (trot - gallop) * t + gallop * l
        });
        let wave = |cycles: f32, at: f32| cos(TAU * cycles * (g.phase - at));
        let middle = |a: usize, b: usize| (starts[a] + starts[b]) * 0.5 + duty * 0.5;

        // The body rises over straight legs in a walk, sinks into them in a trot, and rocks in a gallop.
        let rise = |first: usize, second: usize| {
            goes * h * (0.008 * walk * wave(2.0, starts[first] + duty * 0.5) - 0.020 * (trot - gallop) * wave(2.0, starts[2] + duty * 0.5)
                - 0.040 * gallop * wave(1.0, middle(first, second)))
        };
        let on = |a: usize, b: usize| ((g.ground[a] + g.ground[b]) * 0.5).clamp(-0.5 * h, 0.4 * h);
        let sink = -h * (0.012 * goes + 0.025 * gallop);
        let breath = sin(g.time * (2.8 - 1.4 * (1.0 - self.limber)) + g.seed as f32);
        let hips = rise(2, 3) + on(2, 3) + sink + breath * h * 0.0015;
        let shoulders = rise(0, 1) + on(0, 1) + sink + breath * h * 0.002;
        let long = (self.rest[Q_PELVIS].z - self.rest[Q_CHEST].z).max(0.1);
        let pitch = ((shoulders - hips) / long).clamp(-0.7, 0.7) + g.air * (g.climb * 0.10).clamp(-0.35, 0.35);
        // Before the hind feet come down the back is round and they reach far forward.
        let gather = goes * gallop * (0.06 + 0.16 * self.limber) * wave(1.0, -0.10);
        let lean = -(g.forward_speed * g.turn_rate / 9.81 * 0.6).clamp(-0.30, 0.30);
        let bend = (g.turn_rate * 0.10).clamp(-0.22, 0.22);
        let sway = goes * walk * 0.025 * wave(1.0, starts[2] + duty * 0.5);
        let x = |a: f32| Quat::from_axis_angle(Vec3::X, a);
        let y = |a: f32| Quat::from_axis_angle(Vec3::Y, a);
        let mut set = |j: usize, q: Quat| {
            let q = q.normalize();
            (out.rx[j], out.ry[j], out.rz[j], out.rw[j]) = (q.x, q.y, q.z, q.w);
        };
        set(Q_PELVIS, y(-bend * 0.6) * x(pitch + gather) * Quat::from_axis_angle(Vec3::Z, lean + sway));
        set(Q_SPINE, y(bend) * x(-1.5 * gather) * Quat::from_axis_angle(Vec3::Z, -sway));
        set(Q_CHEST, y(bend * 0.6) * x(0.5 * gather));

        // It looks around while it stands, nods while it walks, and stretches its neck out when it runs.
        let own = g.seed as f32 * 1.7;
        let calm = 1.0 - goes;
        let drift = |speed: f32, at: f32| sin(g.time * speed + own + at) * sin(g.time * speed * 0.37 + own * 2.0 + at);
        let nod = goes * (0.045 * walk * wave(2.0, starts[0] + 0.1) + 0.02 * trot * wave(2.0, 0.1) + 0.12 * gallop * wave(1.0, middle(0, 1) + 0.12));
        let stretch = -goes * (0.05 * trot + 0.28 * gallop) + 0.10 * calm * drift(0.45, 0.0);
        let turn = calm * 0.32 * drift(0.6, 2.0) + bend * 0.9;
        set(Q_NECK, y(turn * 0.5) * x(stretch * 0.7 + nod - pitch * 0.35));
        set(Q_NECK_2, y(turn * 0.4) * x(stretch * 0.3 + nod * 0.4 - pitch * 0.25));
        set(Q_HEAD, y(turn * 0.4) * x(-stretch * 0.65 - nod * 1.1 - pitch * 0.25 - gather * 0.5));

        // Tails swing after the hips, stream when it runs, and wag when it has time for that.
        let wag = self.limber * 0.36 * sin(g.time * 15.0) * calm * ramp((0.1, 0.5), drift(0.21, 1.0));
        let swish = (1.0 - self.limber) * 0.30 * drift(1.7, 0.5) + goes * 0.10 * wave(1.0, 0.2);
        let stream = -goes * (0.10 * trot + (0.25 + 0.55 * (1.0 - self.limber)) * gallop) - g.air * 0.3;
        for (k, share) in [(0, 1.0), (1, 0.8), (2, 0.6)] {
            let late = sin(g.time * 15.0 - k as f32 * 0.7) * wag.abs();
            set(Q_TAIL + k, y((late + swish) * share - bend * 0.5) * x(stream * share * 0.6 + goes * gallop * 0.08 * wave(1.0, 0.3 + 0.1 * k as f32)));
        }
        out.py[Q_PELVIS] += hips - g.below;

        model.clear();
        model.resize(skel.joint_count(), Affine::IDENTITY);
        skel.compute_model(out, model);
        for leg in 0..4 {
            let is_hind = leg >= 2;
            let u = g.phase - starts[leg] + 2.0;
            let u = u - u.floor();
            let rest = &self.rest[Q_LEGS + leg * 4..Q_LEGS + leg * 4 + 4];
            let toe = self.toes[leg];
            // Whatever the body does over this foot, the foot does the other way.
            let speed = Vec3::new(g.side_speed + g.turn_rate * toe.z, 0.0, -g.forward_speed - g.turn_rate * toe.x) * (standing * goes);
            let (mut at, mut lift, mut fold) = (0.5 - u / duty, 0.0, 0.0);
            let mut curl;
            if u < duty {
                // It rolls over the toe at the end.
                curl = -0.55 * ramp((0.72, 1.0), u / duty);
            } else {
                let w = (u - duty) / (1.0 - duty);
                at = -0.5 + w * w * (3.0 - 2.0 * w);
                let bell = sin(PI * powf(w, 0.8));
                lift = bell * h * (0.055 + 0.055 * trot + 0.07 * gallop);
                curl = -0.55 * (1.0 - ramp((0.0, 0.25), w)) - (0.75 + 0.45 * trot) * bell * bell + 0.12 * ramp((0.8, 1.0), w);
                fold = bell * (0.55 + 0.50 * trot + 0.25 * gallop);
            }
            let mut to = toe + speed * at;
            to.y += lift * goes + g.ground[leg].clamp(-0.6 * h, 0.5 * h);
            curl *= goes;
            fold *= goes;
            if g.air > 0.0 {
                // In the air the front legs are drawn up and the hind legs trail, until it falls.
                let up = ramp((-3.0, 1.0), g.climb);
                let free = toe + if is_hind { Vec3::new(0.0, 0.10 + 0.05 * up, 0.18 * up - 0.10 * (1.0 - up)) } else { Vec3::new(0.0, 0.10 + 0.20 * up, -0.10) } * h;
                to = to.lerp(free + Vec3::Y * hips, g.air);
                curl += (-0.8 * up - curl) * g.air;
                fold += (if is_hind { 0.1 } else { 0.9 * up } - fold) * g.air;
            }
            self.reach(out, model, leg, rest, toe, to - Vec3::Y * g.below, curl, fold, h);
        }
    }

    /// Bends one leg so that its toe is `to`.
    fn reach(&self, out: &mut Pose, model: &[Affine], leg: usize, rest: &[Vec3], toe: Vec3, to: Vec3, curl: f32, fold: f32, h: f32) {
        let is_hind = leg >= 2;
        let first = Q_LEGS + leg * 4;
        let parent = &model[if is_hind { Q_PELVIS } else { Q_CHEST }];
        let root = model[first].position;
        let flat = |v: Vec3| [v.y, v.z];
        let (a, b, c) = (flat(rest[1] - rest[0]), flat(rest[2] - rest[1]), flat(rest[3] - rest[2]));
        let paw = turned(flat(toe - rest[3]), curl);
        // The leg swings out to the side as a whole.
        let away = to - root;
        let out_by = atan2(away.x - (toe.x - rest[0].x), -away.y.min(-0.1 * h));
        let down = -((away.y * away.y) + (away.x - (toe.x - rest[0].x)) * (away.x - (toe.x - rest[0].x))).sqrt();
        let mut t = [down - paw[0], away.z - paw[1]];
        let whole = flat(rest[3] - rest[0]);
        let swing = wrapped(angle(t) - angle(whole));
        let mut low = if is_hind { swing * 0.55 + fold * 0.45 } else { swing * 0.95 - fold * 1.25 };
        let (la, lb) = (length(a), length(b));
        let most = (la + lb) * 0.998;
        let mut slip = [0.0f32; 2];
        let left = |t: [f32; 2], low: f32| {
            let c = turned(c, low);
            [t[0] - c[0], t[1] - c[1]]
        };
        let mut heel = left(t, low);
        if length(heel) > most {
            // The lowest bone points where the foot is, and the shoulder blade glides along the ribs.
            low = low + 0.8 * (wrapped(angle(t) - angle(c)) - low);
            heel = left(t, low);
            let over = (length(heel) - most).max(0.0).min(h * if is_hind { 0.05 } else { 0.09 });
            let far = length(heel).max(1e-4);
            slip = [heel[0] / far * over, heel[1] / far * over];
            t = [t[0] - slip[0], t[1] - slip[1]];
            heel = left(t, low);
        }
        let far = length(heel).clamp((la - lb).abs() + 1e-3, most);
        let open = ((la * la + far * far - lb * lb) / (2.0 * la * far)).clamp(-1.0, 1.0);
        let straight = [a[0] + b[0], a[1] + b[1]];
        let side = if wrapped(angle(a) - angle(straight)) >= 0.0 { 1.0 } else { -1.0 };
        let way = angle(heel) + side * aero_math::acos(open);
        let knee = [cos(way) * la, sin(way) * la];
        let end = [cos(angle(heel)) * far, sin(angle(heel)) * far];
        let angles = [wrapped(way - angle(a)), wrapped(angle([end[0] - knee[0], end[1] - knee[1]]) - angle(b)), low, curl];
        let mut before = parent.rotation;
        for (k, a) in angles.into_iter().enumerate() {
            let now = Quat::from_axis_angle(Vec3::Z, if k == 3 { 0.0 } else { out_by }) * Quat::from_axis_angle(Vec3::X, a);
            let q = (before.conjugate() * now).normalize();
            let j = first + k;
            (out.rx[j], out.ry[j], out.rz[j], out.rw[j]) = (q.x, q.y, q.z, q.w);
            before = now;
        }
        let glide = parent.rotation.conjugate() * Vec3::new(0.0, slip[0], slip[1]);
        out.px[first] += glide.x;
        out.py[first] += glide.y;
        out.pz[first] += glide.z;
    }

    /// The bones that the 17 bodies of a fallen animal move: rump, ribs, neck, head, three of each leg, tail.
    pub const LARGE: [usize; 17] = [
        Q_PELVIS, Q_CHEST, Q_NECK, Q_HEAD, Q_LEGS, Q_LEGS + 1, Q_LEGS + 2, Q_LEGS + 4, Q_LEGS + 5, Q_LEGS + 6, Q_LEGS + 8, Q_LEGS + 9,
        Q_LEGS + 10, Q_LEGS + 12, Q_LEGS + 13, Q_LEGS + 14, Q_TAIL,
    ];

    /// All bones, from how physics has the large ones: how each is turned and shifted from its rest. Only the first says
    /// where it is. From there on every joint stays together.
    pub fn fallen(&self, large: &[(Quat, Vec3)]) -> Vec<(Quat, Vec3)> {
        if large.len() != Self::LARGE.len() {
            return large.to_vec();
        }
        let mut out: Vec<(Quat, Vec3)> = Vec::with_capacity(QUADRUPED_BONES);
        for bone in 0..QUADRUPED_BONES {
            let (body, above) = match bone {
                Q_PELVIS => {
                    out.push(large[0]);
                    continue;
                }
                Q_SPINE | Q_CHEST => (1, bone - 1),
                Q_NECK | Q_NECK_2 => (2, bone - 1),
                Q_HEAD => (3, Q_NECK_2),
                Q_TAIL => (16, Q_PELVIS),
                _ if bone < Q_LEGS => (16, bone - 1),
                _ => {
                    let (leg, k) = ((bone - Q_LEGS) / 4, (bone - Q_LEGS) % 4);
                    (4 + leg * 3 + k.min(2), if k > 0 { bone - 1 } else if leg < 2 { Q_CHEST } else { Q_PELVIS })
                }
            };
            let turn = large[body].0;
            let joint = out[above].0 * self.rest[bone] + out[above].1;
            out.push((turn, joint - turn * self.rest[bone]));
        }
        out
    }

    /// How far every bone has moved from its rest.
    pub fn moved(&self, skel: &Skeleton, pose: &Pose, model: &mut [Affine], out: &mut Vec<Affine>) {
        skel.compute_model(pose, model);
        out.clear();
        out.extend(model.iter().zip(&self.rest).map(|(m, rest)| Affine { position: m.position - m.rotation * (m.scale * *rest), rotation: m.rotation, scale: m.scale }));
    }
}

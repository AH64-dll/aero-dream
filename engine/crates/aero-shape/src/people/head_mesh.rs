//! The head, sculpted from measured profiles.
//!
//! Everything is told in head heights: `x` to the side, `t` upwards (0 = chin, 1 = crown), `f` forwards. A skull with
//! a front, a side and a back profile carries the face, which is a sum of small shapes over (`x`, `t`). The painter
//! in `tex_head.rs` asks the same functions where the features are, so paint and shape always agree.
use crate::people::anatomy::{y_at, BodyMeasures};
use crate::people::human_details::{B_HEAD, B_CHEST, B_JAW, B_NECK, PMAT_HEAD, REG_SKIN};
use crate::people::skin::SkinnedBody;
use crate::people::spec::{BeardStyle, HumanoidSpec};
use aero_math::{asin, atan2, cos, exp, ln, powf, sin, Vec2, Vec3, Vec4, PI, TAU};

pub const T_EYE: f32 = 0.500;
pub const T_BROW: f32 = 0.578;
pub const T_NOSE_FOOT: f32 = 0.296;
pub const T_MOUTH: f32 = 0.198;
/// The middle of an eye to the side of the nose's ridge, the radius of its ball, and how far in front of the head's
/// axis its middle lies.
pub const EYE_X: f32 = 0.139;
pub const EYE_R: f32 = 0.0525;
pub const EYE_F: f32 = 0.283;
/// Half of the width of the eye's opening, and how far it opens up and down.
pub const LID_X: f32 = 0.0645;
pub const LID_UP: f32 = 0.0195;
pub const LID_DOWN: f32 = 0.0232;
/// Half of the width of the mouth.
pub const MOUTH_X: f32 = 0.106;

/// In the picture `v` below this belongs to the ears, up to `V_CHIN` to the neck, above it to the head.
pub const V_EAR: f32 = 0.056;
pub const V_NECK: f32 = 0.066;
pub const V_CHIN: f32 = 0.220;
/// How far below the chin the neck's lowest row lies.
const NECK_LOW: f32 = 0.474;
/// The front half of the head gets three quarters of the picture.
const WARP: f32 = 2.2;
const WARP_ALL: f32 = 0.889_196_8;

/// 1 in the middle, falling off like a bell of width `s`, and exactly 0 from four widths on. Eight times quicker than
/// the real one.
#[inline]
pub fn bell(x: f32, s: f32) -> f32 {
    let q = x / s;
    let a = (1.0 - q * q * 0.0625).max(0.0);
    let b = a * a;
    let c = b * b;
    c * c
}

#[inline]
fn step(a: f32, b: f32, x: f32) -> f32 {
    let q = ((x - a) / (b - a)).clamp(0.0, 1.0);
    q * q * (3.0 - 2.0 * q)
}

/// The larger of two, with a round corner of about `k`.
#[inline]
fn soft_max(a: f32, b: f32, k: f32) -> f32 {
    let h = (0.5 + 0.5 * (a - b) / k).clamp(0.0, 1.0);
    b + (a - b) * h + k * h * (1.0 - h)
}

/// A smooth curve through points that are sorted by their first number.
fn curve(points: &[(f32, f32)], x: f32) -> f32 {
    let n = points.len();
    if x <= points[0].0 {
        return points[0].1;
    }
    if x >= points[n - 1].0 {
        return points[n - 1].1;
    }
    let mut i = 0;
    while x > points[i + 1].0 {
        i += 1;
    }
    let slope = |a: usize, b: usize| (points[b].1 - points[a].1) / (points[b].0 - points[a].0);
    let (p, q) = (points[i], points[i + 1]);
    let m0 = if i == 0 { slope(0, 1) } else { slope(i - 1, i + 1) };
    let m1 = if i + 2 >= n { slope(n - 2, n - 1) } else { slope(i, i + 2) };
    let w = q.0 - p.0;
    let s = (x - p.0) / w;
    let (s2, s3) = (s * s, s * s * s);
    p.1 * (2.0 * s3 - 3.0 * s2 + 1.0) + m0 * w * (s3 - 2.0 * s2 + s) + q.1 * (3.0 * s2 - 2.0 * s3) + m1 * w * (s3 - s2)
}

/// Where a place on the picture lies: the angle around the head, 0 in front.
#[inline]
pub fn turn_from_u(u: f32) -> f32 {
    let d = (u - 0.5) * 2.0;
    let p = -ln((1.0 - d.abs().min(1.0) * WARP_ALL).max(1e-6)) / WARP;
    p.min(1.0) * PI * if d < 0.0 { -1.0 } else { 1.0 }
}

#[inline]
pub fn u_from_turn(turn: f32) -> f32 {
    let w = (1.0 - exp(-WARP * (turn.abs() / PI))) / WARP_ALL;
    0.5 + 0.5 * w.min(1.0) * if turn < 0.0 { -1.0 } else { 1.0 }
}

/// One person's head, ready to be asked.
pub struct Sculpt {
    female: f32,
    child: f32,
    adult_man: f32,
    age: f32,
    jaw: f32,
    cheek: f32,
    chin: f32,
    nose_w: f32,
    nose_l: f32,
    pub lip: f32,
    pub mouth_x: f32,
    pub eye: f32,
    pub tilt: f32,
    beard: f32,
    side: f32,
    deep: f32,
    neck_side: f32,
    neck_deep: f32,
    /// One head height in metres, and where the chin is.
    size: f32,
    chin_y: f32,
    /// Half width, and 2 divided by the squareness, from chin to crown.
    slices: Vec<(f32, f32)>,
}

const STEPS: usize = 256;

/// What all places above each other on the picture share.
pub struct Column {
    log: f32,
    edge: f32,
    near: f32,
    sign: f32,
}

impl Sculpt {
    pub fn new(spec: &HumanoidSpec, m: &BodyMeasures) -> Self {
        let fp = spec.face_params();
        let female = if spec.female { 1.0 } else { 0.0 };
        let child = if spec.is_child { 1.0 } else { 0.0 };
        let near_one = |x: f32, by: f32| 1.0 + (x - 1.0) * by;
        let mut out = Self {
            female,
            child,
            adult_man: (1.0 - female) * (1.0 - child),
            age: fp.wrinkle.min(1.2),
            jaw: near_one(fp.jaw_width, 0.55) * (1.0 - female * 0.05) * (1.0 + (spec.build - 0.45) * 0.14 + child * 0.03),
            cheek: fp.cheek_width,
            chin: near_one(fp.chin_len, 0.8),
            nose_w: near_one(fp.nose_width, 0.9) * (1.0 - child * 0.12),
            nose_l: near_one(fp.nose_len, 0.8) * (1.0 - female * 0.08) * (1.0 - child * 0.36),
            lip: fp.lip_full,
            mouth_x: MOUTH_X * near_one(fp.lip_width, 0.8) * (1.0 - child * 0.10 - female * 0.04),
            eye: near_one(fp.eye_size, 0.55) * (1.0 + child * 0.09),
            tilt: fp.eye_tilt * 0.10,
            beard: match spec.beard {
                BeardStyle::Full => 0.052,
                BeardStyle::Short => 0.012,
                _ => 0.0,
            },
            side: m.head_w / m.head_h / 0.70,
            deep: m.head_d / m.head_h / 0.86,
            neck_side: m.neck_w * 0.49 / m.head_h,
            neck_deep: m.neck_d * 0.49 / m.head_h,
            size: m.head_h,
            chin_y: y_at(m.h_chin),
            slices: Vec::new(),
        };
        out.slices = (0..STEPS).map(|i| { let t = i as f32 / (STEPS - 1) as f32; (out.wide(t), 2.0 / out.square(t)) }).collect();
        out
    }

    /// Half of the head's width at height `t`.
    fn wide(&self, t: f32) -> f32 {
        let w = if t > 0.62 {
            0.350 * (1.0 - powf(((t - 0.62) / 0.38).min(1.0), 2.25)).max(0.0).sqrt()
        } else {
            curve(&[(0.0, 0.100), (0.03, 0.156), (0.08, 0.216), (0.14, 0.260), (0.22, 0.294), (0.32, 0.315), (0.42, 0.329), (0.52, 0.342), (0.62, 0.350)], t)
        };
        let low = step(0.44, 0.14, t);
        w * (1.0 + (self.jaw - 1.0 - self.female * 0.055) * low) * self.side
    }

    /// How far the face reaches forwards at height `t`, without nose and lips.
    fn front(&self, t: f32) -> f32 {
        let f = if t > 0.62 {
            0.424 * (1.0 - powf(((t - 0.62) / 0.38).min(1.0), 2.5)).max(0.0).sqrt()
        } else {
            curve(&[(0.0, 0.318), (0.02, 0.350), (0.06, 0.376), (0.12, 0.384), (0.20, 0.394), (0.30, 0.396), (0.40, 0.390), (0.50, 0.392), (0.56, 0.412), (0.62, 0.424)], t)
        };
        f * self.deep
    }

    fn back(&self, t: f32) -> f32 {
        let b = if t > 0.60 {
            0.446 * (1.0 - powf(((t - 0.60) / 0.40).min(1.0), 2.3)).max(0.0).sqrt()
        } else {
            curve(&[(0.0, 0.292), (0.12, 0.296), (0.24, 0.328), (0.36, 0.388), (0.48, 0.432), (0.60, 0.446)], t)
        };
        b * self.deep
    }

    /// How square the outline of a slice is: 2 is an ellipse.
    fn square(&self, t: f32) -> f32 {
        2.0 + 0.42 * step(0.02, 0.16, t) * step(0.86, 0.55, t)
    }

    /// The height of the jaw's edge: the chin in front, below the ear at the side.
    fn jaw_edge(&self, turn: f32) -> f32 {
        0.215 * step(0.18, 1.42, turn.abs())
    }

    /// The height of a place on the picture, and how far it is on the way from the neck (0) to the jaw's edge (1).
    fn row(&self, edge: f32, near: f32, v: f32) -> (f32, f32) {
        if v >= V_CHIN {
            return (edge + (v - V_CHIN) / (1.0 - V_CHIN) * (1.0 - edge), 1.0);
        }
        let s = ((v - V_NECK) / (V_CHIN - V_NECK)).clamp(0.0, 1.0);
        let throat = edge - 0.050 - 0.030 * near;
        if s < 0.5 {
            (-NECK_LOW + (throat + NECK_LOW) * (s / 0.5), 0.0)
        } else {
            let q = (s - 0.5) / 0.5;
            (throat + (edge - throat) * q, q)
        }
    }

    /// The angle at which the slice at height `t` is `x` wide.
    pub fn turn_at(&self, x: f32, t: f32) -> f32 {
        let q = (x.abs() / self.wide(t)).clamp(0.0, 0.9999);
        asin(powf(q, self.square(t) * 0.5)) * if x < 0.0 { -1.0 } else { 1.0 }
    }

    pub fn v_at(&self, turn: f32, t: f32) -> f32 {
        let edge = self.jaw_edge(turn);
        V_CHIN + (t - edge) / (1.0 - edge) * (1.0 - V_CHIN)
    }

    /// Where a place on the picture lies on the face: to the side, upwards, and how far it is on the way to the jaw.
    pub fn place_quick(&self, of: &Column, v: f32) -> (f32, f32, f32) {
        let (t, jaw) = self.row(of.edge, of.near, v);
        let at = (if jaw < 1.0 { of.edge } else { t }).clamp(0.0, 1.0) * (STEPS - 1) as f32;
        let i = (at as usize).min(STEPS - 2);
        let (a, b, part) = (self.slices[i], self.slices[i + 1], at - i as f32);
        let y = of.log * (a.1 + (b.1 - a.1) * part);
        // e to the power of y, for y from -8 to 0.
        let mut e = (1.0 + y / 256.0).max(0.0);
        for _ in 0..8 {
            e *= e;
        }
        ((a.0 + (b.0 - a.0) * part) * e * of.sign, t, jaw)
    }

    pub fn column(&self, turn: f32) -> Column {
        Column { log: ln(sin(turn).abs().max(1e-4)), edge: self.jaw_edge(turn), near: step(1.2, 0.3, turn.abs()), sign: if turn < 0.0 { -1.0 } else { 1.0 } }
    }

    pub fn place(&self, turn: f32, v: f32) -> (f32, f32, f32) {
        let (t, jaw) = self.row(self.jaw_edge(turn), step(1.2, 0.3, turn.abs()), v);
        let w = self.wide(if jaw < 1.0 { self.jaw_edge(turn) } else { t });
        (w * powf(sin(turn).abs(), 2.0 / self.square(t)) * if turn < 0.0 { -1.0 } else { 1.0 }, t, jaw)
    }

    /// The upper and the lower edge of the eye's opening at `q` from -1 (nose) to 1 (temple), from the eye's middle.
    pub fn lids(&self, q: f32) -> (f32, f32) {
        let a = q.abs().min(1.0);
        let lift = self.tilt * q + 0.004 * q;
        let droop = self.age * 0.0030 * step(-0.2, 0.9, q);
        // The upper lid is highest a little towards the nose, the lower one lowest towards the temple.
        let up = powf((1.0 - powf(a, if q < 0.0 { 2.6 } else { 2.0 })).max(0.0), 0.80) * LID_UP * self.eye - droop;
        let down = powf((1.0 - powf(a, if q < 0.0 { 1.7 } else { 2.5 })).max(0.0), 0.85) * LID_DOWN * self.eye;
        (lift + up.max(0.0), lift - down)
    }

    /// The line between the lips.
    pub fn mouth_line(&self, x: f32) -> f32 {
        let q = (x.abs() / self.mouth_x).min(1.3);
        T_MOUTH + 0.0045 * q * q - 0.0030 * bell(q, 0.20) + 0.0022 * bell(q - 0.42, 0.18)
    }

    /// The upper edge of the upper lip and the lower edge of the lower lip.
    pub fn lip_edges(&self, x: f32) -> (f32, f32) {
        let q = (x.abs() / self.mouth_x).min(1.0);
        let line = self.mouth_line(x);
        let full = 0.75 + 0.25 * self.lip;
        let bow = -0.0060 * bell(q, 0.10) + 0.0035 * bell(q - 0.26, 0.13);
        let up = (0.0260 * powf(1.0 - powf(q, 1.7), 0.85) + bow * (1.0 - q)) * full;
        let down = 0.0370 * powf(1.0 - powf(q, 2.4), 0.80) * full;
        (line + up.max(0.0), line - down)
    }

    /// How much of the beard's ground a place is, 0 to 1.
    pub fn beard_ground(&self, x: f32, t: f32) -> f32 {
        let ax = x.abs();
        if t > 0.46 {
            return 0.0;
        }
        // Cheeks: from the corner of the mouth up to the ear.
        let edge = curve(&[(0.0, 0.158), (0.07, 0.160), (0.12, 0.200), (0.18, 0.232), (0.25, 0.300), (0.31, 0.44)], ax);
        let cheeks = step(edge + 0.018, edge - 0.018, t);
        if ax > (self.mouth_x * 1.16 + 0.057).max(self.mouth_x * 1.31) {
            return cheeks;
        }
        let (lip_top, lip_low) = self.lip_edges(x);
        let fall = (ax / self.mouth_x).min(1.4);
        let moustache = step(lip_top - 0.004 - 0.012 * fall * fall, lip_top + 0.006 - 0.012 * fall * fall, t) * step(0.290, 0.268, t + 0.036 * powf(fall, 1.6)) * step(1.30, 0.98, fall);
        let beside = bell(ax - self.mouth_x * 1.16, 0.014) * step(0.236, 0.196, t);
        let soul = step(0.020, 0.010, ax) * step(0.164, 0.158, t);
        let mouth = step(1.0, 0.86, ax / (self.mouth_x * 1.05)) * step(lip_low - 0.012, lip_low - 0.002, t) * step(lip_top + 0.004, lip_top - 0.002, t);
        cheeks.max(moustache).max(beside).max(soul) * (1.0 - mouth)
    }

    /// What the face adds to the skull at (`x`, `t`), forwards.
    pub fn face(&self, x: f32, t: f32) -> f32 {
        let ax = x.abs();
        let (fem, man, child) = (self.female, self.adult_man, self.child);
        let mut f = 0.0;
        // Brow, temples, sockets.
        f += (0.010 + 0.013 * man) * bell(t - 0.583, 0.027) * exp(-powf(ax / 0.225, 4.0)) * (1.0 - 0.45 * bell(ax, 0.030));
        f += (0.004 + 0.006 * fem + 0.010 * child) * bell(t - 0.73, 0.075) * bell(ax, 0.17);
        f -= 0.012 * bell(ax - 0.31, 0.05) * bell(t - 0.60, 0.07);
        f -= 0.050 * exp(-powf((ax - 0.148).abs() / 0.078, 3.0)) * bell(t - 0.512, 0.040);
        f -= 0.014 * bell(ax - 0.066, 0.022) * bell(t - 0.522, 0.034);
        // Cheekbones, the hollow below them, the soft cheek.
        f += (0.019 + 0.006 * fem + 0.004 * man) * self.cheek * bell(ax - 0.205, 0.055) * bell(t - 0.405, 0.050);
        f -= (0.012 - 0.008 * child) * bell(ax - 0.215, 0.050) * bell(t - 0.235, 0.060) * (2.0 - self.jaw).max(0.0);
        f += (0.008 + 0.018 * child + 0.004 * fem) * bell(ax - 0.140, 0.055) * bell(t - 0.315, 0.055);
        f -= (0.0016 + 0.0062 * self.age) * bell(ax - curve(&[(0.18, 0.130), (0.24, 0.112), (0.32, 0.080)], t), 0.0095) * step(0.17, 0.21, t) * step(0.335, 0.30, t);
        // Nose: a ridge that grows down to the tip, turns under and ends above the lip; wings at its sides.
        let w = self.nose_w;
        let ridge = curve(&[(0.288, 0.0), (0.298, 0.022), (0.308, 0.058), (0.322, 0.082), (0.340, 0.0895), (0.362, 0.083), (0.40, 0.066), (0.45, 0.044), (0.50, 0.021), (0.535, 0.008), (0.565, 0.0)], t);
        let half = curve(&[(0.29, 0.040), (0.33, 0.045), (0.37, 0.040), (0.42, 0.036), (0.50, 0.031), (0.56, 0.034)], t) * w;
        f += ridge * self.nose_l * exp(-powf(ax / half, 2.3));
        f += 0.0065 * man * bell(ax, 0.022) * bell(t - 0.455, 0.022);
        let wing = exp(-powf((ax - 0.054 * w).abs() / 0.0215, 2.6)) * exp(-powf((t - 0.3235).abs() / 0.0235, 2.8));
        f += 0.040 * wing * (1.0 - child * 0.25);
        f -= 0.0035 * bell(ax - 0.082 * w, 0.0065) * bell(t - 0.325, 0.020);
        f -= 0.016 * bell(ax - 0.027 * w, 0.0085) * bell(t - 0.302, 0.0060);
        // The teeth carry the lips; the groove above, the fold below them.
        f += 0.012 * bell(ax, 0.095) * bell(t - 0.205, 0.050);
        f -= 0.0045 * bell(ax, 0.0095) * step(0.224, 0.240, t) * step(0.296, 0.276, t);
        let line = self.mouth_line(x);
        let (up, down) = self.lip_edges(x);
        let q = (ax / self.mouth_x).min(1.0);
        let round = powf(1.0 - powf(q, 2.2), 0.7);
        let full = self.lip.clamp(0.6, 1.4);
        if t > line {
            let s = ((t - line) / (up - line).max(0.002)).min(3.0);
            f += 0.0165 * full * round * if s < 1.0 { (s * (2.0 - s)).max(0.0).sqrt() * (1.0 - 0.35 * s) } else { 0.65 * exp(-1.6 * (s - 1.0)) };
        } else {
            let s = ((line - t) / (line - down).max(0.002)).min(3.0);
            f += 0.0190 * full * round * if s < 1.0 { (s * (2.0 - s)).max(0.0).sqrt() * (1.0 - 0.45 * s * s) } else { 0.55 * exp(-1.9 * (s - 1.0)) };
        }
        f -= 0.0060 * bell(ax - self.mouth_x * 1.03, 0.010) * bell(t - line, 0.010);
        f -= 0.0115 * bell(t - 0.132, 0.016) * bell(ax, 0.062);
        f += (0.012 + 0.007 * man) * self.chin * bell(t - 0.068, 0.036) * bell(ax, 0.056 + 0.022 * man);
        f -= 0.004 * man * bell(ax, 0.008) * bell(t - 0.055, 0.024);
        f
    }

    /// The skin around an eye: whichever is further in front, the socket or the lid over the ball.
    fn with_lid(&self, ax: f32, t: f32, f: f32) -> f32 {
        let (dx, dt) = (ax - EYE_X, t - T_EYE);
        let r = (dx / 0.086) * (dx / 0.086) + (dt / 0.0635) * (dt / 0.0635);
        if r >= 1.0 {
            return f;
        }
        soft_max(f, EYE_F + (EYE_R + 0.0075) * (1.0 - r).sqrt(), 0.007)
    }

    /// A place on the head in metres, in the figure's space.
    pub fn point(&self, turn: f32, v: f32) -> Vec3 {
        let (x, t, jaw) = self.place(turn, v);
        let ahead = cos(turn);
        let n = self.square(t);
        let flat = powf(ahead.abs(), 2.0 / n);
        let top = if jaw < 1.0 { self.jaw_edge(turn) } else { t };
        let mut f = flat * if ahead >= 0.0 { self.front(top) } else { -self.back(top) };
        let ax = x.abs();
        let mut side = x;
        if ahead > 0.0 {
            let near = step(0.02, 0.30, ahead);
            f = self.with_lid(ax, t, f + self.face(x, top) * near);
            if self.beard > 0.0 {
                let b = self.beard * self.beard_ground(x, top) * step(1.62, 1.25, turn.abs());
                let long = b * (1.0 + 0.7 * bell(ax, 0.10) * step(0.12, 0.0, t));
                f += long * ahead;
                side += long * sin(turn);
            }
        }
        // Below the jaw's edge the skin runs back to the neck.
        if jaw < 1.0 {
            let neck_f = cos(turn) * self.neck_deep - 0.050;
            let neck_x = sin(turn) * self.neck_side;
            let q = powf(jaw, 1.4);
            f = neck_f + (f - neck_f) * q;
            side = neck_x + (side - neck_x) * q;
        }
        Vec3::new(side * self.size, self.chin_y + t * self.size, -f * self.size)
    }

    /// How much a place goes with the jaw when the mouth opens.
    fn with_jaw(&self, turn: f32, v: f32) -> f32 {
        let (x, t, jaw) = self.place(turn, v);
        if turn.abs() > 1.3 {
            return 0.0;
        }
        let line = self.mouth_line(x);
        let inside = step(self.mouth_x * 1.02, self.mouth_x * 0.90, x.abs());
        let sharp = if t < line - 0.0015 { 1.0 } else { 0.0 };
        let gentle = step(line + 0.05, line - 0.05, t);
        (gentle + (sharp - gentle) * inside) * step(1.3, 0.7, turn.abs()) * step(0.0, 0.8, jaw)
    }
}

/// The middle of an eye's ball in the figure's space; the eye's bone sits there.
pub fn eye_center(side: f32, m: &BodyMeasures) -> Vec3 {
    Vec3::new(side * EYE_X * m.head_h, y_at(m.h_chin) + T_EYE * m.head_h, -EYE_F * m.head_h)
}

fn push(body: &mut SkinnedBody, m: &BodyMeasures, p: Vec3, uv: Vec2, turn: f32, jaw: f32) -> u32 {
    let i = body.mesh.positions.len() as u32;
    body.mesh.positions.push(p);
    body.mesh.normals.push(Vec3::ZERO);
    body.mesh.uvs.push(uv);
    body.mesh.tangents.push(Vec4::new(cos(turn), 0.0, sin(turn), 1.0));
    body.colors.push(Vec4::ONE);
    let [chest, neck, head] = crate::people::human::neck_shares(p.y, m);
    let jaw = if jaw > 0.01 { jaw * head } else { 0.0 };
    body.joints.push(if jaw > 0.0 { [B_JAW, B_HEAD, B_NECK, B_CHEST] } else { [B_HEAD, B_NECK, B_CHEST, 0] });
    body.weights.push(if jaw > 0.0 { Vec4::new(jaw, head - jaw, neck, chest) } else { Vec4::new(head, neck, chest, 0.0) });
    body.region_tags.push(REG_SKIN);
    body.ao.push(1.0);
    i
}

fn triangle(body: &mut SkinnedBody, a: u32, b: u32, c: u32) {
    let at = |i: u32| body.mesh.positions[i as usize];
    let n = (at(b) - at(a)).cross(at(c) - at(a));
    if n.length_squared() < 1e-18 {
        return;
    }
    for i in [a, b, c] {
        body.mesh.normals[i as usize] += n;
    }
    body.mesh.indices.extend_from_slice(&[a, b, c]);
    body.part_ids.push(PMAT_HEAD as u32);
}

/// Points between marks; each stretch has its own number of steps, halved with each coarser level.
fn stretches(start: f32, list: &[(f32, usize)], lod: u8) -> Vec<f32> {
    let mut out = vec![start];
    let mut from = start;
    for &(to, steps) in list {
        let n = (steps >> lod).max(1);
        for i in 1..=n {
            out.push(from + (to - from) * i as f32 / n as f32);
        }
        from = to;
    }
    out
}

/// Adds the head's skin with real openings for the eyes.
pub fn append_parametric_head(body: &mut SkinnedBody, spec: &HumanoidSpec, m: &BodyMeasures, lod: u8) {
    let sc = Sculpt::new(spec, m);
    let first = body.mesh.positions.len();
    // Columns: angles, given at the height of the eyes; rows: heights, closer where the face has small things.
    let mut half: Vec<f32> = stretches(0.0, &[(0.048, 6), (EYE_X, 7), (0.230, 6), (0.315, 5)], lod).iter().map(|x| sc.turn_at(*x, T_EYE)).collect();
    let (from, nose_side) = (half[half.len() - 1], (6usize >> lod).max(1));
    let eye_cols = (7usize >> lod).max(1) + (6usize >> lod).max(1);
    half.extend(stretches(from, &[(1.75, 5), (PI, 10)], lod).into_iter().skip(1));
    let n = half.len() - 1;
    let turns: Vec<f32> = (0..=2 * n).map(|i| if i < n { -half[n - i] } else { half[i - n] }).collect();
    let mut rows = stretches(V_NECK, &[(V_NECK + (V_CHIN - V_NECK) * 0.5, 3), (V_CHIN, 8)], lod);
    let heights = stretches(0.0, &[(0.05, 5), (0.15, 7), (0.186, 5), (0.210, 9), (0.245, 5), (0.286, 4), (0.350, 13), (0.432, 6), (T_EYE, 5), (0.568, 5), (0.64, 5), (0.82, 8), (0.94, 7), (1.0, 6)], lod);
    let eye_row = rows.len() - 1 + heights.iter().position(|t| (*t - 0.432).abs() < 1e-5).unwrap_or(0);
    let eye_rows = 2 * (5usize >> lod).max(1);
    rows.extend(heights.iter().skip(1).map(|t| sc.v_at(0.0, *t)));
    let wide = turns.len();
    let (mut col_l, mut col_r) = (n - nose_side - eye_cols, n + nose_side);
    if col_l > col_r {
        core::mem::swap(&mut col_l, &mut col_r);
    }
    for v in &rows {
        for turn in &turns {
            push(body, m, sc.point(*turn, *v), Vec2::new(u_from_turn(*turn), 1.0 - v), *turn, sc.with_jaw(*turn, *v));
        }
    }
    let at = |row: usize, col: usize| (first + row * wide + col) as u32;
    for row in 0..rows.len() - 1 {
        for col in 0..wide - 1 {
            let eye = row >= eye_row && row < eye_row + eye_rows && [col_l, col_r].iter().any(|c| col >= *c && col < c + eye_cols);
            if eye {
                continue;
            }
            let (a, b, c, d) = (at(row, col), at(row, col + 1), at(row + 1, col), at(row + 1, col + 1));
            // The shorter diagonal keeps nose and lips smooth.
            let p = |i: u32| body.mesh.positions[i as usize];
            if (p(a) - p(d)).length_squared() < (p(b) - p(c)).length_squared() {
                triangle(body, a, d, b);
                triangle(body, a, c, d);
            } else {
                triangle(body, a, c, b);
                triangle(body, b, c, d);
            }
        }
    }
    // Around each eye: rings from the square hole in the net to the edge of the lids, then over the edge to the ball.
    for (side, col0) in [(-1.0f32, col_l), (1.0, col_r)] {
        let mut ring: Vec<(usize, usize)> = Vec::new();
        ring.extend((0..eye_cols).map(|i| (eye_row, col0 + i)));
        ring.extend((0..eye_rows).map(|i| (eye_row + i, col0 + eye_cols)));
        ring.extend((0..eye_cols).map(|i| (eye_row + eye_rows, col0 + eye_cols - i)));
        ring.extend((0..eye_rows).map(|i| (eye_row + eye_rows - i, col0)));
        let k = ring.len();
        let mut outer: Vec<u32> = ring.iter().map(|(r, c)| at(*r, *c)).collect();
        let start: Vec<(f32, f32)> = ring.iter().map(|(r, c)| { let (x, t, _) = sc.place(turns[*c], rows[*r]); (x.abs() - EYE_X, t - T_EYE) }).collect();
        let edge: Vec<(f32, f32)> = start.iter().map(|(dx, dt)| {
            let a = atan2(dt / 0.068, dx / 0.091);
            let q = cos(a);
            let (up, down) = sc.lids(q);
            let mid = sc.lids(q.signum()).0;
            (q * LID_X * sc.eye, if dt.abs() < 1e-4 { mid } else if *dt > 0.0 { up } else { down })
        }).collect();
        let rings = (7usize >> lod).max(2);
        for r in 1..=rings {
            let s = r as f32 / rings as f32;
            // Closer together at the edge, where the lid turns over.
            let s = 1.0 - (1.0 - s) * (1.0 - s) * 0.55 - (1.0 - s) * 0.45;
            let inner: Vec<u32> = (0..k).map(|i| {
                let (x, t) = (EYE_X + start[i].0 + (edge[i].0 - start[i].0) * s, T_EYE + start[i].1 + (edge[i].1 - start[i].1) * s);
                let turn = sc.turn_at(x * side, t);
                let v = sc.v_at(turn, t);
                push(body, m, sc.point(turn, v), Vec2::new(u_from_turn(turn), 1.0 - v), turn, 0.0)
            }).collect();
            band(body, &outer, &inner);
            outer = inner;
        }
        // The lid's edge, a millimetre and a half thick, and the wet corner behind it.
        for (deep, shrink) in [(0.0062f32, 0.965f32), (0.030, 0.80)] {
            let inner: Vec<u32> = (0..k).map(|i| {
                let (dx, dt) = (edge[i].0 * shrink, edge[i].1 * if deep > 0.01 { 0.93 } else { 0.965 });
                let turn = sc.turn_at((EYE_X + dx) * side, T_EYE + dt);
                let v = sc.v_at(turn, T_EYE + dt);
                let rim = sc.point(turn, v);
                let ball = (EYE_R * EYE_R - dx * dx - dt * dt).max(0.0).sqrt() + EYE_F;
                let f = if deep > 0.01 { ball - 0.004 } else { (-rim.z / sc.size - deep).max(ball - 0.001) };
                push(body, m, Vec3::new((EYE_X + dx) * side * sc.size, rim.y, -f * sc.size), Vec2::new(u_from_turn(turn), 1.0 - v), turn, 0.0)
            }).collect();
            band(body, &outer, &inner);
            outer = inner;
        }
    }
    // The seam at the back of the head and the crown are one skin.
    for row in 0..rows.len() {
        let (a, b) = (first + row * wide, first + row * wide + wide - 1);
        let sum = body.mesh.normals[a] + body.mesh.normals[b];
        body.mesh.normals[a] = sum;
        body.mesh.normals[b] = sum;
    }
    for col in 0..wide {
        body.mesh.normals[first + (rows.len() - 1) * wide + col] = Vec3::Y;
    }
    for normal in &mut body.mesh.normals[first..] {
        *normal = normal.normalize_or(-Vec3::Z);
    }
}

/// Joins two rings with the same number of points; the outer one runs towards larger `x` below and back above it.
fn band(body: &mut SkinnedBody, outer: &[u32], inner: &[u32]) {
    let k = outer.len();
    for i in 0..k {
        let j = (i + 1) % k;
        // Rings are walked so that columns grow along the bottom: the skin's outside is on their left.
        triangle(body, outer[i], inner[i], outer[j]);
        triangle(body, outer[j], inner[i], inner[j]);
    }
}

/// Adds two ears with rim, fold and hollow, from brow to nose. They have their own strip at the bottom of the picture.
pub fn append_ears(body: &mut SkinnedBody, _spec: &HumanoidSpec, m: &BodyMeasures, lod: u8) {
    let size = m.head_h;
    let segs = if lod == 0 { 26usize } else { 10 };
    let rings: &[(f32, f32)] = &[
        // How far from the middle, how far off the head.
        (0.0, 0.006), (0.18, 0.004), (0.34, 0.009), (0.46, 0.026), (0.56, 0.036), (0.68, 0.032), (0.78, 0.030), (0.87, 0.040), (0.95, 0.042), (1.0, 0.034), (0.97, 0.020), (0.80, 0.004), (0.60, -0.030),
    ];
    let coarse: &[(f32, f32)] = &[(0.0, 0.008), (0.5, 0.030), (0.90, 0.040), (1.0, 0.030), (0.70, -0.020)];
    let rings = if lod == 0 { rings } else { coarse };
    let middle_y = y_at(m.h_chin) + 0.425 * size;
    let wide = m.head_w * 0.5 / size;
    for side in [-1.0f32, 1.0] {
        let first = body.mesh.positions.len();
        for (ri, (r, off)) in rings.iter().enumerate() {
            for si in 0..=segs {
                let a = si as f32 / segs as f32 * TAU;
                // Egg-shaped, wide above, with a lobe below; leans back a little.
                let (c, s) = (cos(a), sin(a));
                let blunt = powf(powf(c.abs(), 3.2) + powf(s.abs(), 3.2), -0.55 / 3.2);
                let up = s * blunt * 0.128 * r;
                let across = c * blunt * r * (0.066 + 0.016 * s) + 0.010 * r * step(-0.3, -1.0, s);
                let back = across + up * 0.20;
                // The rim runs from the front above over the top to the lobe; the front lies on the cheek.
                let ahead = step(0.30, 0.95, -c);
                let lobe = step(-0.55, -0.95, s);
                let lift = off * (1.0 - 0.75 * ahead) * (1.0 - 0.35 * lobe) + if *off > 0.0 { (back + 0.075).max(0.0) * 0.27 } else { 0.0 };
                let p = Vec3::new(side * (wide * 0.955 - 0.004 + lift) * size, middle_y + up * size, (0.044 + back) * size);
                let v = (0.004 + (V_EAR - 0.008) * ri as f32 / (rings.len() - 1) as f32).min(V_EAR);
                let i = push(body, m, p, Vec2::new(si as f32 / segs as f32, 1.0 - v), 0.0, 0.0);
                body.mesh.tangents[i as usize] = Vec4::new(0.0, 0.0, 1.0, side);
            }
        }
        let row = segs + 1;
        for ri in 0..rings.len() - 1 {
            for si in 0..segs {
                let a = (first + ri * row + si) as u32;
                let (b, c) = (a + 1, a + row as u32);
                let d = c + 1;
                if side > 0.0 {
                    triangle(body, a, b, c);
                    triangle(body, b, d, c);
                } else {
                    triangle(body, a, c, b);
                    triangle(body, b, c, d);
                }
            }
        }
        for ri in 0..rings.len() {
            let (a, b) = (first + ri * row, first + ri * row + segs);
            let sum = body.mesh.normals[a] + body.mesh.normals[b];
            body.mesh.normals[a] = sum;
            body.mesh.normals[b] = sum;
        }
        let mut hub = Vec3::ZERO;
        for si in 0..row {
            hub += body.mesh.normals[first + row + si];
        }
        for si in 0..row {
            body.mesh.normals[first + si] = hub;
        }
        for normal in &mut body.mesh.normals[first..] {
            *normal = normal.normalize_or(Vec3::X * side);
        }
    }
}

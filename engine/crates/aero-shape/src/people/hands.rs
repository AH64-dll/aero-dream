//! Hands: one skin over palm, thumb and fingers, from a distance field.
//!
//! A hand is made once, 18 cm long, in a room of its own: x towards the thumb, y towards the fingertips, z out of the
//! palm. Both hands of a body are that one, laid on its wrists.
use crate::mesh::ShapeMesh;
use crate::people::anatomy::{BodyAnchors, BodyMeasures};
use crate::people::human_details::*;
use crate::people::sdf::{sd_round_cone, slope, smin, surface_nets, SdfGrid};
use crate::people::skin::SkinnedBody;
use crate::people::spec::HumanoidSpec;
use aero_math::{cos, sin, Vec2, Vec3, Vec4};

const LENGTH: f32 = 0.18;

/// The joints of a finger or thumb with their half widths, root first.
type Finger = [(Vec3, f32); 4];

fn fingers() -> [Finger; 4] {
    // Where its knuckle is, how long, how far it leans to the thumb, how much it bends more than the first, how thick.
    let all = [
        (Vec3::new(0.0300, 0.086, 0.000), 0.081, 0.050, 0.00, 1.00),
        (Vec3::new(0.0100, 0.089, -0.001), 0.090, 0.012, 0.03, 1.03),
        (Vec3::new(-0.0100, 0.085, 0.000), 0.083, -0.030, 0.08, 0.98),
        (Vec3::new(-0.0285, 0.077, 0.002), 0.066, -0.085, 0.13, 0.86),
    ];
    all.map(|(root, long, lean, bent, thick)| {
        let mut at = root;
        let mut joints = [(root, 0.0095 * thick); 4];
        for (i, (share, bend, half)) in [(0.46, 0.20, 0.0086), (0.29, 0.52, 0.0078), (0.25, 0.70, 0.0066)].into_iter().enumerate() {
            let bend = bend + bent * (1.0 + i as f32);
            at += Vec3::new(sin(lean), cos(lean) * cos(bend), cos(lean) * sin(bend)) * (long * share);
            joints[i + 1] = (at, half * thick);
        }
        joints
    })
}

fn thumb() -> Finger {
    [
        (Vec3::new(0.018, 0.024, 0.006), 0.0130),
        (Vec3::new(0.043, 0.056, 0.012), 0.0108),
        (Vec3::new(0.053, 0.084, 0.016), 0.0096),
        (Vec3::new(0.055, 0.105, 0.019), 0.0076),
    ]
}

fn along(p: Vec3, finger: &Finger, soft: f32) -> f32 {
    let bone = |i: usize| sd_round_cone(p, finger[i].0, finger[i + 1].0, finger[i].1, finger[i + 1].1);
    smin(smin(bone(0), bone(1), soft), bone(2), soft)
}

/// How far `p` is from the thumb, and from all the rest. `wrist` is half the width of the forearm where it ends.
fn hand(p: Vec3, fingers: &[Finger; 4], thumb: &Finger, wrist: f32) -> (f32, f32) {
    let round = |ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32, ra: f32, rb: f32| {
        sd_round_cone(p, Vec3::new(ax, ay, az), Vec3::new(bx, by, bz), ra, rb)
    };
    let mut palm = round(0.0, -0.030, 0.0, 0.0, 0.004, 0.0, wrist, wrist * 0.86);
    for (i, finger) in fingers.iter().enumerate() {
        let x = 0.012 - 0.008 * i as f32;
        let bone = sd_round_cone(p, Vec3::new(x, 0.012, 0.0), finger[0].0 + Vec3::Z * 0.0015, 0.0125, 0.0108);
        palm = smin(palm, bone, 0.008);
    }
    palm = smin(palm, round(0.016, 0.020, 0.007, 0.030, 0.050, 0.010, 0.0130, 0.0100), 0.012);
    palm = smin(palm, round(-0.016, 0.020, 0.006, -0.025, 0.058, 0.007, 0.0115, 0.0095), 0.012);
    // The skin between the fingers.
    palm = smin(palm, round(0.027, 0.098, 0.003, -0.024, 0.090, 0.004, 0.0062, 0.0056), 0.007);
    for finger in fingers {
        palm = smin(palm, (p - finger[0].0 + Vec3::Z * 0.0030).length() - finger[0].1 * 0.95, 0.005);
    }
    let apart = fingers.iter().map(|f| along(p, f, 0.002)).fold(f32::MAX, |a, d| smin(a, d, 0.0015));
    (along(p, thumb, 0.005), smin(palm, apart, 0.006))
}

fn step(from: f32, to: f32, v: f32) -> f32 {
    let t = ((v - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// A nail lies round the last bone of `finger`. Its middle, the way out of it and half its width come back.
fn nail(mesh: &mut ShapeMesh, finger: &Finger, back: Vec3) -> (Vec3, Vec3, f32) {
    const WIDE: u32 = 4;
    const LONG: u32 = 3;
    let ((from, wide), (to, thin)) = (finger[2], finger[3]);
    let way = (to - from).normalize();
    let back = (back - way * back.dot(way)).normalize();
    let side = way.cross(back);
    let first = mesh.positions.len() as u32;
    for l in 0..=LONG {
        let t = 0.36 + 0.72 * l as f32 / LONG as f32;
        for w in 0..=WIDE {
            // Its root is round, its end nearly straight.
            let turn = (w as f32 / WIDE as f32 * 2.0 - 1.0) * if l == 0 { 0.55 } else { 0.80 };
            let out = back * cos(turn) + side * sin(turn);
            let far = (wide + (thin - wide) * t) * if l == 0 { 0.985 } else { 1.035 };
            mesh.positions.push(from.lerp(to, t) + out * far - way * (0.0016 * turn * turn));
            mesh.normals.push(out);
        }
    }
    for l in 0..LONG {
        for w in 0..WIDE {
            let a = first + l * (WIDE + 1) + w;
            let (b, c, d) = (a + 1, a + WIDE + 1, a + WIDE + 2);
            mesh.indices.extend([a, b, d, a, d, c]);
        }
    }
    (from.lerp(to, 0.72) + back * thin, back, thin)
}

/// Puts both hands on the wrists of `body`.
pub fn append_hands(body: &mut SkinnedBody, spec: &HumanoidSpec, m: &BodyMeasures, a: &BodyAnchors, lod: u8) {
    let scale = m.hand_len / LENGTH;
    // A millimetre more than the forearm, whose end is then in it.
    let wrist = 0.25 * (m.wrist_w + m.wrist_d) * 0.98 / scale + 0.001;
    let (fingers, thumb) = (fingers(), thumb());
    let both = |p: Vec3| hand(p, &fingers, &thumb, wrist);
    let sdf = |p: Vec3| {
        let (thumb, rest) = both(p);
        smin(thumb, rest, 0.008)
    };
    let coarse = [1.0, 1.5, 2.1][usize::from(lod.min(2))];
    let axis = |lo: f32, hi: f32, step: f32| {
        let count = ((hi - lo) / (step * coarse)) as usize + 1;
        (0..=count).map(|i| lo + (hi - lo) * i as f32 / count as f32).collect()
    };
    let grid = SdfGrid { xs: axis(-0.055, 0.075, 0.0040), ys: axis(-0.066, 0.196, 0.0070), zs: axis(-0.036, 0.088, 0.0046) };
    let mut mesh = surface_nets(&grid, sdf);
    for p in &mut mesh.positions {
        for _ in 0..2 {
            let (way, far) = slope(&sdf, *p, 0.0008);
            *p -= way * far.clamp(-0.002, 0.002);
        }
    }
    mesh.normals = mesh.positions.iter().map(|p| slope(&sdf, *p, 0.0012).0.normalize_or(Vec3::Y)).collect();
    let skin = mesh.positions.len();
    let mut nails = Vec::new();
    if lod == 0 {
        nails.extend(fingers.iter().map(|f| nail(&mut mesh, f, -Vec3::Z)));
        nails.push(nail(&mut mesh, &thumb, Vec3::new(0.55, 0.0, -0.83)));
    }

    let mut colors = Vec::with_capacity(mesh.positions.len());
    let mut shares = Vec::with_capacity(mesh.positions.len());
    let mut occ = Vec::with_capacity(mesh.positions.len());
    for (i, (p, n)) in mesh.positions.iter().zip(&mesh.normals).enumerate() {
        let (to_thumb, to_rest) = both(*p);
        let of_thumb = step(-0.005, 0.005, to_rest - to_thumb) * step(0.030, 0.062, p.y);
        let of_fingers = (1.0 - of_thumb) * step(0.080, 0.100, p.y + p.x.abs() * 0.12);
        let of_arm = step(0.004, -0.028, p.y);
        shares.push(Vec4::new(1.0 - of_thumb - of_fingers - of_arm, of_fingers, of_thumb, of_arm));
        let open = if i < skin {
            // A fold runs round each nail.
            let fold = |(at, out, r): &(Vec3, Vec3, f32)| {
                let from = *p - *at;
                let far = (from - *out * from.dot(*out)).length();
                step(-0.2, 0.5, n.dot(*out)) * (1.0 - step(0.0, 0.0030, (far - r * 1.02).abs()))
            };
            (sdf(*p + *n * 0.010) / 0.010).clamp(0.72, 1.0) * (1.0 - 0.22 * nails.iter().map(fold).fold(0.0, f32::max))
        } else {
            1.0
        };
        occ.push(open);
        // Blood shows at the knuckles, in the palm and under the nails.
        let knuckle = fingers.iter().flat_map(|f| [f[0], f[1]]).map(|(at, r)| 1.0 - step(r * 0.9, r * 1.7, (*p - at).length())).fold(0.0, f32::max);
        let red = if i < skin { f32::max(knuckle * 0.8, step(0.2, 0.9, n.z)) } else { 2.0 };
        let c = spec.skin_color * open * Vec3::new(1.0, 1.0 - 0.09 * red, 1.0 - 0.10 * red);
        colors.push(Vec4::new(c.x, c.y, c.z, 1.0));
    }

    let sides = [
        (-1.0f32, [B_HAND_L, B_FINGERS_L, B_THUMB_L, B_FOREARM_L], a.wrist_l, a.hand_tip_l),
        (1.0, [B_HAND_R, B_FINGERS_R, B_THUMB_R, B_FOREARM_R], a.wrist_r, a.hand_tip_r),
    ];
    for (side, bones, wrist, tip) in sides {
        let y = (tip - wrist).normalize_or(-Vec3::Y);
        let x = -Vec3::Z;
        let z = x.cross(y) * side;
        let turned = |v: Vec3| x * v.x + y * v.y + z * v.z;
        let is_mirrored = side < 0.0;
        let mut one = ShapeMesh::new();
        one.positions = mesh.positions.iter().map(|p| wrist + turned(*p * scale)).collect();
        one.normals = mesh.normals.iter().map(|n| turned(*n)).collect();
        one.uvs = mesh.positions.iter().map(|p| Vec2::new((p.x + p.z) * 7.0, p.y * 7.0)).collect();
        one.tangents = one.normals.iter().map(|n| (x - *n * n.dot(x)).normalize_or(y).extend(if is_mirrored { -1.0 } else { 1.0 })).collect();
        one.indices = mesh.indices.clone();
        if is_mirrored {
            one.indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        }
        body.mesh.merge(&one);
        body.colors.extend(&colors);
        body.joints.extend(colors.iter().map(|_| bones));
        body.weights.extend(&shares);
        body.region_tags.extend(colors.iter().map(|_| REG_SKIN));
        body.ao.extend(&occ);
        body.part_ids.resize(body.mesh.indices.len() / 3, u32::from(PMAT_SKIN));
    }
}

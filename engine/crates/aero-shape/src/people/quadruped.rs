//! Builds the skin of four-legged animals from the tubes in `beasts.rs`: one smooth coat, with hooves, hair, nose
//! and eyes as parts of their own.
use crate::people::beasts::{beast, Beast, Ring, BONES, CHEST, HEAD, LEGS, NECK, NECK_2, PELVIS, SPINE, TAIL};
use crate::people::sdf::{sd_ellipsoid, sd_sphere, slope, smax, smin, surface_nets, SdfGrid};
use crate::people::skin::{compute_bone_weights, smooth_weights_surface, BoneSeg, SkinnedBody};
use crate::people::spec::{srgb_hex, QuadKind, QuadrupedSpec};
use crate::primitives::icosphere;
use crate::ShapeMesh;
use aero_math::{powf, sin, Vec2, Vec3, Vec4};

/// What the triangles of an animal are made of, as in `SkinnedBody::part_ids`.
pub const COAT: u8 = 0;
pub const HAIR: u8 = 1;
pub const HORN: u8 = 2;
pub const NOSE: u8 = 3;
pub const EYE: u8 = 4;
pub const QUAD_PARTS: usize = 5;

/// A smooth tube through rings that stand across its way in the plane from nose to tail.
struct Tube {
    rings: Vec<Ring>,
    /// The middle of each piece between two rings, half its length, its least and its greatest radius.
    balls: Vec<(Vec3, f32, f32, f32)>,
    lo: Vec3,
    hi: Vec3,
}

/// Where a point is beside a tube.
struct Beside {
    distance: f32,
    /// From 0 to 1 along it.
    along: f32,
    /// How far it is above the middle, and how high the tube is there.
    up: f32,
    deep: f32,
}

impl Tube {
    fn new(rings: &[Ring]) -> Self {
        const PARTS: usize = 4;
        let at = |i: isize| rings[i.clamp(0, rings.len() as isize - 1) as usize];
        let mut fine = Vec::with_capacity(rings.len() * PARTS);
        for i in 0..rings.len().max(1) - 1 {
            let i = i as isize;
            for k in 0..PARTS {
                let t = k as f32 / PARTS as f32;
                let mut ring = [0.0; 5];
                for (n, v) in ring.iter_mut().enumerate() {
                    let (a, b, c, d) = (at(i - 1)[n], at(i)[n], at(i + 1)[n], at(i + 2)[n]);
                    *v = b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
                }
                ring[3] = ring[3].max(0.002);
                ring[4] = ring[4].max(0.002);
                fine.push(ring);
            }
        }
        fine.extend(rings.last());
        let (mut lo, mut hi) = (Vec3::splat(1e6), Vec3::splat(-1e6));
        for r in &fine {
            let (c, most) = (Vec3::new(r[0], r[1], r[2]), r[3].max(r[4]));
            lo = lo.min(c - Vec3::splat(most));
            hi = hi.max(c + Vec3::splat(most));
        }
        let balls = fine.windows(2).map(|w| {
            let (a, b) = (Vec3::new(w[0][0], w[0][1], w[0][2]), Vec3::new(w[1][0], w[1][1], w[1][2]));
            let radii = [w[0][3], w[0][4], w[1][3], w[1][4]];
            ((a + b) * 0.5, a.distance(b) * 0.5, radii.into_iter().fold(1e6, f32::min), radii.into_iter().fold(0.0, f32::max))
        }).collect();
        Tube { rings: fine, balls, lo, hi }
    }

    /// At least this far away.
    fn at_least(&self, p: Vec3) -> f32 {
        (self.lo - p).max(p - self.hi).max(Vec3::ZERO).length()
    }

    fn beside(&self, p: Vec3) -> Beside {
        let mut best = Beside { distance: 1e6, along: 0.0, up: 0.0, deep: 1.0 };
        let last = (self.rings.len() - 1) as f32;
        // The nearest piece first: most others can't be nearer than that, and aren't asked.
        let away = |i: usize| (self.balls[i].0 - p).length_squared();
        let first = (0..self.balls.len()).fold((f32::MAX, 0), |best, i| { let d = away(i); if d < best.0 { (d, i) } else { best } }).1;
        for i in std::iter::once(first).chain((0..self.balls.len()).filter(|i| *i != first)) {
            let (_, half, least, most) = self.balls[i];
            // `k0` below is at least what this says, and the distance at least `k0 - 1` of the radius that makes it less.
            let reach = half + most * (1.0 + best.distance / if best.distance > 0.0 { least } else { most }).max(0.0);
            if away(i) > reach * reach {
                continue;
            }
            let (a, b) = (&self.rings[i], &self.rings[i + 1]);
            let (dy, dz) = (b[1] - a[1], b[2] - a[2]);
            let long = (dy * dy + dz * dz).sqrt().max(1e-5);
            let (uy, uz) = (dy / long, dz / long);
            let t = (((p.y - a[1]) * uy + (p.z - a[2]) * uz) / long).clamp(0.0, 1.0);
            let mix = |k: usize| a[k] + (b[k] - a[k]) * t;
            let (deep, wide) = (mix(3), mix(4));
            let (y, z) = (p.y - mix(1), p.z - mix(2));
            let (up, on, side) = (uy * z - uz * y, uy * y + uz * z, p.x - mix(0));
            let end = deep.min(wide);
            let share = Vec3::new(up / deep, side / wide, on / end);
            let k0 = share.length();
            let distance = if k0 < 1e-4 {
                -end
            } else {
                k0 * (k0 - 1.0) / Vec3::new(share.x / deep, share.y / wide, share.z / end).length()
            };
            if distance < best.distance {
                best = Beside { distance, along: (i as f32 + t) / last, up, deep };
            }
        }
        best
    }

    fn join(&self, so_far: f32, p: Vec3, round: f32) -> f32 {
        if self.at_least(p) > so_far + round { so_far } else { smin(so_far, self.beside(p).distance, round) }
    }
}

/// All tubes of one animal, ready to ask.
pub struct Form {
    beast: &'static Beast,
    torso: Tube,
    neck: Tube,
    head: Tube,
    jaw: Tube,
    ear: Tube,
    /// Front and hind.
    legs: [Tube; 2],
    paws: [Tube; 2],
    tail: Tube,
    horns: Vec<Tube>,
    eye: Vec3,
}

/// Bumps like strands that lie beside each other.
fn strands(across: f32, along: f32) -> f32 {
    let wave = across + 0.35 * sin(along * 9.0 + across * 0.6);
    0.6 * sin(wave) + 0.4 * sin(wave * 2.3 + 1.0 + 0.8 * sin(along * 14.0))
}

impl Form {
    pub fn new(spec: &QuadrupedSpec) -> Form {
        let b = beast(spec.kind);
        let more = (spec.build.clamp(0.0, 1.0) - 0.5) * 0.36;
        let torso: Vec<Ring> = b.torso.iter().map(|&[z, top, bottom, wide]| {
            let bottom = bottom - more * 0.16 * (1.0 - 4.0 * z * z).max(0.0);
            [0.0, (top + bottom) * 0.5, z, (top - bottom) * 0.5, wide * (1.0 + more)]
        }).collect();
        let thick = |rings: &[Ring], share: f32| Tube::new(&rings.iter().map(|r| [r[0], r[1], r[2], r[3] * (1.0 + more * share), r[4] * (1.0 + more * share)]).collect::<Vec<_>>());
        let mut form = Form {
            eye: Vec3::ZERO,
            beast: b,
            torso: Tube::new(&torso),
            neck: thick(b.neck, 0.8),
            head: Tube::new(b.head),
            jaw: Tube::new(b.jaw),
            ear: Tube::new(b.ear),
            legs: [thick(b.front, 0.4), thick(b.hind, 0.4)],
            paws: [Tube::new(b.paw_front), Tube::new(b.paw_hind)],
            tail: Tube::new(b.tail),
            horns: b.horns.iter().map(|h| Tube::new(h)).collect(),
        };
        form.eye = form.eye_at();
        form
    }

    /// The skin with ears and eyelids, which are made more finely than the rest.
    fn all(&self, p: Vec3) -> f32 {
        let half = Vec3::new(p.x.abs(), p.y, p.z);
        self.with_lids(self.with_ear(self.coat(p), half), half)
    }

    fn with_ear(&self, d: f32, half: Vec3) -> f32 {
        if self.ear.at_least(half) > d + 0.02 {
            return d;
        }
        let mut ear = self.ear.beside(half);
        let scoop = self.beast.scoop;
        if scoop > 0.0 {
            // Hollow in front, and a bit outward.
            let hollow = self.ear.beside(half + Vec3::new(-0.35, 0.0, 1.0) * scoop).distance + scoop * 0.62;
            let tip = 0.05 * (ear.along - 0.70).max(0.0);
            ear.distance = smax(ear.distance, -hollow - tip, 0.003);
        }
        smin(d, ear.distance, 0.012)
    }

    fn with_lids(&self, d: f32, half: Vec3) -> f32 {
        let (_, way, r) = self.eye_line();
        let q = half - self.eye;
        if q.length() > r * 2.2 {
            return d;
        }
        let long = Vec3::Y.cross(way).normalize();
        let long = (long - Vec3::Y * 0.16).normalize();
        let high = way.cross(long);
        let (x, y, out) = (q.dot(long) / r, q.dot(high) / r, q.dot(way) / r);
        let d = smin(d, q.length() - r * 1.12, r * 0.45);
        // Pointed at both ends, and flatter below.
        let half_open = (if y > 0.0 { 0.74 } else { 0.60 }) * (1.0 - x * x * 0.92);
        let slit = (y.abs() - half_open).max(x.abs() - 1.02) * 0.75;
        smax(d, -smax(slit, 0.2 - out, 0.1) * r, r * 0.16)
    }

    /// How far the front of the face is at this height.
    fn front_at(&self, y: f32) -> f32 {
        let mut z = -1.6;
        for _ in 0..24 {
            z += self.coat(Vec3::new(0.0, y, z));
        }
        z
    }

    /// The round upper lip of a cat, with the line of its mouth. `front` is the middle of the nose.
    fn with_lip(&self, d: f32, half: Vec3, front: Vec3) -> f32 {
        let q = half - front;
        if q.length() > LIP {
            return d;
        }
        let puff = sd_ellipsoid(q, Vec3::new(0.021, -0.030, 0.012), Vec3::new(0.030, 0.023, 0.026));
        let chin = sd_ellipsoid(q, Vec3::new(0.0, -0.062, 0.020), Vec3::new(0.022, 0.016, 0.022));
        smax(smin(smin(d, puff, 0.012), chin, 0.008), 0.0045 - mouth(q), 0.004)
    }

    fn coat(&self, p: Vec3) -> f32 {
        let b = self.beast;
        let half = Vec3::new(p.x.abs(), p.y, p.z);
        let mut d = self.torso.at_least(p) + 0.001;
        if d < 0.12 {
            d = self.torso.beside(p).distance;
        }
        d = self.neck.join(d, p, 0.05);
        for leg in &self.legs {
            d = leg.join(d, half, 0.035);
        }
        d = self.head.join(d, p, 0.022);
        d = self.jaw.join(d, p, 0.008);
        if let Some(r) = b.toes {
            for (paw, rings) in self.paws.iter().zip([b.paw_front, b.paw_hind]) {
                if paw.at_least(half) > d + 0.05 {
                    continue;
                }
                d = paw.join(d, half, 0.02);
                let end = rings[rings.len() - 1];
                for (i, back) in [0.014, 0.0, 0.0, 0.014].into_iter().enumerate() {
                    let x = end[0] + (i as f32 - 1.5) * end[4] * 0.56;
                    d = smin(d, sd_ellipsoid(half, Vec3::new(x, r * 0.72, end[2] + back), Vec3::new(r * 0.82, r, r * 1.35)), 0.007);
                }
            }
            d = smax(d, -p.y, 0.003);
        }
        if !b.is_tail_hair {
            d = self.tail.join(d, p, 0.025);
        }
        // Eyes lie in hollows.
        let r = b.eye.2;
        if (half - self.eye).length() < r * 2.0 {
            d = smax(d, r * 0.98 - (half - self.eye).length(), r * 0.4);
        }
        // Nostrils of those without a nose of its own.
        if b.nose[3] == 0.0 {
            let tip = b.head[b.head.len() - 2];
            let hole = Vec3::new(tip[4] * 0.78, tip[1] + 0.018, tip[2] - 0.004);
            d = smax(d, -sd_ellipsoid(half, hole, Vec3::new(0.012, 0.013, 0.009)), 0.008);
        }
        d
    }

    fn eye_line(&self) -> (Vec3, Vec3, f32) {
        let (from, way, r) = self.beast.eye;
        (Vec3::from_array(from), Vec3::from_array(way).normalize(), r)
    }

    /// The middle of the right eye, a bit under the skin.
    fn eye_at(&self) -> Vec3 {
        let (from, way, r) = self.eye_line();
        let mut t = 0.0;
        for _ in 0..12 {
            t -= self.head.beside(from + way * t).distance;
        }
        from + way * (t - r * if self.beast.scoop > 0.0 && self.beast.nose[3] > 0.0 { 0.80 } else { 0.62 })
    }

    fn hair(&self, p: Vec3) -> f32 {
        let b = self.beast;
        let mut d = 1e6f32;
        if b.is_tail_hair && self.tail.at_least(p) < 0.1 {
            let on = self.tail.beside(p);
            let angle = aero_math::atan2(p.x, on.up);
            d = on.distance + 0.007 * strands(angle * 6.0, on.along * 2.0) * (on.along * 3.0).min(1.0);
        }
        if b.mane > 0.0 && self.neck.at_least(p) < 0.1 {
            let on = self.neck.beside(p);
            let down = on.deep - on.up;
            let tuft = 0.5 * sin(on.along * 47.0) + 0.3 * sin(on.along * 101.0 + 1.0) + 0.2 * sin(on.along * 211.0);
            let long = b.mane * (0.35 + 0.65 * (on.along * 4.0).min(1.0)) * (0.90 + 0.13 * tuft);
            // Strands lean back a bit while they fall.
            let ripple = 0.0034 * strands(on.along * 125.0 + down * 26.0, down * 3.0) + 0.0008 * tuft;
            // It lies on the right side of the neck, and only starts on the left.
            let over = if p.x > -0.008 { down - long } else { down - 0.022 };
            let sheet = (on.distance - 0.006).abs() - 0.013 * (1.0 - 0.5 * (down / long).clamp(0.0, 1.0)) + ripple;
            d = d.min(smax(smax(sheet, over, 0.012), 0.06 - on.along, 0.01));
            // The forelock falls over the brow.
            let brow = self.head.beside(p);
            let lock = smax((brow.distance - 0.006).abs() - 0.010 + 0.004 * strands(p.x * 160.0, brow.along * 4.0), p.x.abs() - 0.030 + brow.along * 0.05, 0.008);
            d = d.min(smax(smax(lock, brow.along - 0.40, 0.01), -brow.up, 0.01));
        }
        d
    }

    fn hooves(&self, p: Vec3) -> f32 {
        let half = Vec3::new(p.x.abs(), p.y, p.z);
        let d = self.paws.iter().fold(1e6f32, |d, paw| d.min(paw.beside(half).distance));
        smax(smax(d, -p.y, 0.004), p.y - 0.052, 0.008)
    }

    fn antlers(&self, p: Vec3) -> f32 {
        let half = Vec3::new(p.x.abs(), p.y, p.z);
        self.horns.iter().fold(1e6, |d, h| smin(d, h.beside(half).distance, 0.008))
    }
}

/// How far around the nose the lip reaches.
const LIP: f32 = 0.085;

/// How far the line of a cat's mouth is, seen from the front.
fn mouth(q: Vec3) -> f32 {
    let line = [Vec2::new(0.0, -0.012), Vec2::new(0.0, -0.036), Vec2::new(0.014, -0.049), Vec2::new(0.034, -0.050), Vec2::new(0.052, -0.040)];
    line.windows(2).fold(1.0, |far, w| {
        let (p, way) = (Vec2::new(q.x, q.y) - w[0], w[1] - w[0]);
        f32::min(far, (p - way * (p.dot(way) / way.length_squared()).clamp(0.0, 1.0)).length())
    })
}

/// How finely it is made, as a share of its height.
fn step_of(lod: u8) -> f32 {
    match lod {
        0 => 0.024,
        1 => 0.036,
        _ => 0.055,
    }
}

fn mesh_of(sdf: impl Fn(Vec3) -> f32, grid: SdfGrid, normal: f32) -> ShapeMesh {
    let mut mesh = surface_nets(&grid, &sdf);
    for p in &mut mesh.positions {
        let (way, far) = slope(&sdf, *p, 0.002);
        *p -= way * (far / way.length_squared().max(0.05)).clamp(-0.006, 0.006);
    }
    mesh.normals = mesh.positions.iter().map(|p| slope(&sdf, *p, normal).0.normalize_or(Vec3::Y)).collect();
    mesh
}

/// Cells of this size between two corners, with room around them.
fn even(lo: Vec3, hi: Vec3, step: f32) -> SdfGrid {
    let edge = Vec3::splat(step * 2.0);
    SdfGrid::uniform(lo - edge, hi + edge, step)
}

/// Builds a complete skinned animal that stands on `y = 0`.
pub fn build_quadruped_body(spec: &QuadrupedSpec, lod: u8) -> SkinnedBody {
    let mut form = Form::new(spec);
    let b = form.beast;
    let step = step_of(lod);
    // Nothing is thinner than the cells it is made of.
    for ring in form.horns.iter_mut().flat_map(|h| &mut h.rings) {
        (ring[3], ring[4]) = (ring[3].max(step * 0.27), ring[4].max(step * 0.27));
    }
    let all = [&form.torso, &form.neck, &form.head, &form.ear, &form.tail, &form.legs[0], &form.legs[1], &form.paws[0], &form.paws[1]];
    let (mut lo, mut hi) = (Vec3::splat(1e6), Vec3::splat(-1e6));
    for t in all.into_iter().chain(&form.horns) {
        lo = lo.min(t.lo);
        hi = hi.max(t.hi);
    }
    lo = Vec3::new(-hi.x, 0.0, lo.z);

    let mut mesh = ShapeMesh::new();
    let (mut region_tags, mut part_ids, mut ao) = (Vec::new(), Vec::new(), Vec::new());
    let mut add = |part: ShapeMesh, what: u8, shade: &dyn Fn(Vec3, Vec3) -> f32| {
        region_tags.extend(part.positions.iter().map(|_| what));
        part_ids.extend((0..part.indices.len() / 3).map(|_| what as u32));
        ao.extend(part.positions.iter().zip(&part.normals).map(|(p, n)| shade(*p, *n)));
        mesh.merge(&part);
    };
    let coat = |p: Vec3| form.coat(p);
    // Whatever is near closes off the light.
    let shade = |p: Vec3, n: Vec3| {
        let open = |far: f32| (form.all(p + n * far) / far).clamp(0.0, 1.0);
        (0.35 + 0.65 * (0.5 * open(0.03) + 0.5 * open(0.09))).clamp(0.0, 1.0)
    };
    // Heads and feet have small things on them.
    let (from, to, fine) = (lo - Vec3::splat(step * 2.0), hi + Vec3::splat(step * 2.0), step * 0.62);
    let grid = SdfGrid {
        xs: SdfGrid::adaptive_axis(from.x, to.x, step * 0.9, &[(-0.15, 0.15, step * 0.72)]),
        ys: SdfGrid::adaptive_axis(from.y, to.y, step, &[(-1.0, 0.09, fine), (b.back[HEAD][0] - 0.12, 3.0, step * 0.72)]),
        zs: SdfGrid::adaptive_axis(from.z, to.z, step, &[(-3.0, b.back[HEAD][1] + 0.06, fine)]),
    };
    add(mesh_of(coat, grid, 0.010), COAT, &shade);
    // Both sides are the same, so one is enough to know the other.
    let mut pair = |sdf: &dyn Fn(Vec3) -> f32, lo: Vec3, hi: Vec3, step: f32, normal: f32| {
        let one = mesh_of(sdf, even(lo, hi, step), normal);
        let mut other = one.clone();
        for v in other.positions.iter_mut().chain(&mut other.normals) {
            v.x = -v.x;
        }
        other.indices.chunks_exact_mut(3).for_each(|t| t.swap(1, 2));
        add(one, COAT, &shade);
        add(other, COAT, &shade);
    };
    let ear = |p: Vec3| smax(form.with_ear(coat(p), p), form.ear.beside(p).distance - 0.014, 0.001);
    pair(&ear, form.ear.lo - Vec3::splat(0.014), form.ear.hi + Vec3::splat(0.014), step * 0.36, 0.004);
    let r = b.eye.2;
    if lod < 2 {
        let lids = |p: Vec3| smax(form.with_lids(coat(p), p), (p - form.eye).length() - r * 1.9, 0.001);
        pair(&lids, form.eye - Vec3::splat(r * 1.9), form.eye + Vec3::splat(r * 1.9), r * if lod == 0 { 0.2 } else { 0.32 }, r * 0.1);
    }
    let worn = |p: Vec3, _: Vec3| (0.6 + p.y * 6.0).clamp(0.6, 1.0);
    if b.toes.is_none() {
        add(mesh_of(|p| form.hooves(p), even(Vec3::new(lo.x, -0.01, lo.z), Vec3::new(hi.x, 0.06, hi.z), step * 0.55), 0.004), HORN, &worn);
    }
    if !form.horns.is_empty() {
        let (mut from, mut to) = (Vec3::splat(1e6), Vec3::splat(-1e6));
        for h in &form.horns {
            (from, to) = (from.min(h.lo), to.max(h.hi));
        }
        from.x = -to.x;
        add(mesh_of(|p| form.antlers(p), even(from, to, step * 0.34), 0.003), HORN, &worn);
    }
    if b.is_tail_hair || b.mane > 0.0 {
        let hair = mesh_of(|p| form.hair(p), even(Vec3::new(-0.16, 0.2, lo.z), Vec3::new(0.16, hi.y, hi.z), step * 0.5), 0.004);
        add(hair, HAIR, &|p, n| (0.62 + 60.0 * form.hair(p + n * 0.006)).clamp(0.45, 1.0));
    }
    let [_, y, mut z, r, wide] = b.nose;
    if spec.kind == QuadKind::Cat {
        z = form.front_at(y);
        let front = Vec3::new(0.0, y, z);
        let lip = |p: Vec3| {
            let half = Vec3::new(p.x.abs(), p.y, p.z);
            smax(form.with_lip(coat(p), half, front), (p - front).length() - LIP * 0.96, 0.001)
        };
        if lod < 2 {
            let far = Vec3::splat(LIP);
            add(mesh_of(lip, even(front - far, front + far, step * 0.34), 0.003), COAT, &shade);
        }
    }
    if r > 0.0 {
        let mut nose = icosphere(1.0, 3);
        for p in &mut nose.positions {
            // Flat in front and narrow below.
            let q = Vec3::new(p.x * wide * (1.0 + 0.25 * p.y), p.y * r, p.z * r * if p.z < 0.0 { 0.75 } else { 1.1 });
            let hole = [-1.0f32, 1.0].map(|s| sd_sphere(q, Vec3::new(s * wide * 0.45, -r * 0.1, -r * 0.8), r * 0.34)).into_iter().fold(1.0, f32::min);
            *p = q + Vec3::new(0.0, y, z + if hole < 0.0 { -hole * 1.2 } else { 0.0 });
        }
        nose.recompute_normals();
        add(nose, NOSE, &|_, _| 1.0);
    }
    let (_, way, r) = form.eye_line();
    let on = form.eye;
    for side in [-1.0f32, 1.0] {
        let mut eye = icosphere(r, if lod == 0 { 3 } else { 2 });
        // Nobody sees the back of it.
        let out = Vec3::new(way.x * side, way.y, way.z);
        eye.indices = eye.indices.chunks_exact(3).filter(|t| t.iter().any(|v| eye.positions[*v as usize].dot(out) > -0.1 * r)).flatten().copied().collect();
        for p in &mut eye.positions {
            *p += Vec3::new(on.x * side, on.y, on.z);
        }
        add(eye, EYE, &|_, _| 1.0);
    }

    let (joints, weights) = skin(b, &mesh, &region_tags);
    mesh.apply_box_uvs(0.45);
    mesh.recompute_tangents();
    let mut body = SkinnedBody { mesh, colors: Vec::new(), joints, weights, bone_count: BONES as u16, region_tags, ao, part_ids };
    paint(&mut body, spec);
    for p in &mut body.mesh.positions {
        *p = *p * spec.height;
    }
    body
}

fn skin(b: &Beast, mesh: &ShapeMesh, parts: &[u8]) -> (Vec<[u16; 4]>, Vec<Vec4>) {
    let (at, tips) = b.bones(1.0);
    let end = Vec3::new(0.0, b.back[9][0], b.back[9][1]);
    let mut segs = Vec::new();
    let mut seg = |bone: usize, a: Vec3, to: Vec3, scale: f32| segs.push(BoneSeg { bone: bone as u16, a, b: to, scale: scale * 5.0 });
    // The middle of the body is lower than its spine.
    let low = |p: Vec3| p - Vec3::Y * 0.06;
    seg(PELVIS, low(at[PELVIS]), low(at[PELVIS].lerp(at[SPINE], 0.7)), 0.20);
    seg(SPINE, low(at[SPINE]), low(at[SPINE].lerp(at[CHEST], 0.7)), 0.21);
    seg(CHEST, low(at[CHEST]), low(at[NECK]), 0.20);
    seg(NECK, at[NECK], at[NECK_2], 0.14);
    seg(NECK_2, at[NECK_2], at[HEAD], 0.10);
    let face = b.head[b.head.len() - 1];
    seg(HEAD, at[HEAD], Vec3::new(0.0, face[1], face[2]), 0.11);
    for (k, thick) in [(0, 0.055), (1, 0.05), (2, 0.05)] {
        seg(TAIL + k, at[TAIL + k], if k < 2 { at[TAIL + k + 1] } else { end }, thick);
    }
    for leg in 0..4 {
        for (k, thick) in [(0, 0.085), (1, 0.055), (2, 0.036), (3, 0.040)] {
            let i = LEGS + leg * 4 + k;
            seg(i, at[i], if k < 3 { at[i + 1] } else { tips[leg] }, thick);
        }
    }
    let (mut joints, mut weights) = (Vec::new(), Vec::new());
    compute_bone_weights(&mesh.positions, &segs, 3.0, &mut joints, &mut weights);
    let is_rigid = |part: u8, y: f32| part == EYE || part == NOSE || (part == HORN && y > 0.5);
    let locked: Vec<bool> = parts.iter().zip(&mesh.positions).map(|(&part, p)| is_rigid(part, p.y)).collect();
    for (i, _) in locked.iter().enumerate().filter(|l| *l.1) {
        joints[i] = [HEAD as u16, 0, 0, 0];
        weights[i] = Vec4::new(1.0, 0.0, 0.0, 0.0);
    }
    smooth_weights_surface(&mesh.indices, &mut joints, &mut weights, &locked, BONES, 4, 0.5);
    (joints, weights)
}

fn ramp(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Gives every corner its colour. Its positions have to be in shares of the height.
fn paint(body: &mut SkinnedBody, spec: &QuadrupedSpec) {
    let b = beast(spec.kind);
    let horn = srgb_hex(0x2a, 0x25, 0x20);
    let dark = srgb_hex(0x1c, 0x16, 0x14);
    let blaze = spec.seed % 3;
    let tip = b.head[b.head.len() - 1];
    let nostrils = Vec3::new(0.0, tip[1], tip[2]);
    let coat = |p: Vec3, n: Vec3| -> Vec3 {
        // Large soft patches keep it from looking like plastic.
        let cloudy = 1.0 + 0.10 * sin(p.z * 9.0 + 2.0 * sin(p.y * 7.0)) * sin(p.y * 11.0 + p.x * 5.0) + 0.05 * sin(p.z * 31.0 + p.y * 23.0);
        let below = ramp(0.25, -0.75, n.y) * ramp(0.35, 0.55, p.y);
        match spec.kind {
            QuadKind::Horse => {
                let mut c = spec.coat * cloudy;
                c = c.lerp(spec.coat * 1.25, below * 0.6);
                // Dark lower legs and muzzle, like bays have.
                c = c.lerp(spec.mane, 0.88 * ramp(0.50, 0.26, p.y));
                let far = (p - nostrils).length();
                c = c.lerp(dark, 0.75 * ramp(0.13, 0.04, far));
                if blaze == 1 && p.z < b.back[5][1] - 0.02 {
                    let on_face = ramp(0.020, 0.012, p.x.abs() - 0.004 * sin(p.y * 60.0)) * ramp(-0.1, 0.4, n.y) * ramp(0.05, 0.09, far);
                    c = c.lerp(Vec3::splat(0.72), on_face);
                }
                c
            }
            QuadKind::Cow => {
                // Large dark patches with clear edges.
                let own = spec.seed as f32 * 1.9;
                let patch = sin(p.z * 5.2 + own + 1.4 * sin(p.y * 4.1 + own)) + sin(p.y * 6.3 - own + 1.7 * sin(p.z * 3.7 + p.x * 4.0)) + 0.25 * sin(p.z * 23.0 + p.y * 19.0);
                let c = (spec.coat * cloudy).lerp(spec.mane, ramp(0.10, 0.22, patch) * ramp(0.10, 0.30, p.y));
                let far = (p - nostrils).length();
                c.lerp(srgb_hex(0xb0, 0x84, 0x76), 0.8 * ramp(0.13, 0.07, far))
            }
            QuadKind::Deer => {
                let mut c = spec.coat * cloudy;
                let light = spec.coat.lerp(Vec3::new(0.80, 0.70, 0.56), 0.75);
                let rump = ramp(0.40, 0.48, p.z) * ramp(0.62, 0.72, p.y);
                let throat = ramp(0.2, -0.5, n.y) * ramp(0.95, 1.05, p.y);
                c = c.lerp(light, below.max(rump).max(throat * 0.8));
                c = c.lerp(spec.mane, 0.6 * ramp(0.42, 0.20, p.y));
                c.lerp(spec.mane, 0.5 * ramp(0.12, 0.05, (p - nostrils).length()))
            }
            QuadKind::Cat => {
                let mut c = spec.coat * cloudy;
                // Stripes around the body, rings around legs and tail.
                let around = if p.y < 0.45 { p.y * 52.0 } else if p.z > 0.62 { p.z * 34.0 + p.y * 20.0 } else { p.z * 30.0 + 2.2 * sin(p.y * 9.0) + 1.2 * sin(p.y * 21.0 + p.z * 6.0) };
                let stripe = ramp(0.25, 0.75, sin(around)) * ramp(-0.35, 0.15, n.y + if p.y < 0.45 || p.z > 0.6 { 0.6 } else { 0.0 });
                c = c.lerp(spec.mane, 0.72 * stripe);
                let light = spec.coat.lerp(Vec3::splat(0.82), 0.75);
                let muzzle = ramp(0.16, 0.09, (p - nostrils).length());
                c = c.lerp(light, below.max(muzzle).max(ramp(0.13, 0.06, p.y)));
                let line = mouth(Vec3::new(p.x.abs(), p.y - b.nose[1], 0.0));
                c.lerp(dark, 0.8 * ramp(0.007, 0.003, line) * ramp(-0.86, -0.90, p.z))
            }
            QuadKind::Wolf => {
                let mut c = spec.coat * cloudy;
                let light = spec.coat.lerp(Vec3::new(0.80, 0.76, 0.70), 0.7);
                let cheek = ramp(-0.80, -0.90, p.z) * ramp(0.25, -0.2, n.y);
                c = c.lerp(light, below.max(cheek).max(ramp(0.50, 0.30, p.y) * 0.7));
                let ticks = 0.75 + 0.25 * sin(p.z * 47.0 + 3.0 * sin(p.y * 31.0));
                c.lerp(spec.mane, 0.75 * ticks * ramp(0.15, 0.85, n.y) * ramp(0.62, 0.85, p.y) + 0.5 * ramp(0.54, 0.46, p.y) * ramp(0.60, 0.66, p.z))
            }
            QuadKind::Dog => {
                let mut c = spec.coat * cloudy;
                let light = spec.coat.lerp(Vec3::new(0.78, 0.66, 0.50), 0.62);
                let chest = ramp(-0.42, -0.50, p.z) * ramp(0.95, 0.80, p.y);
                c = c.lerp(light, (below.max(chest) + ramp(0.16, 0.05, p.y) * 0.8).min(1.0));
                // Darker along the back, on the ears and around the muzzle.
                c = c.lerp(spec.mane, 0.55 * ramp(0.35, 0.95, n.y) * ramp(0.70, 0.85, p.y) * ramp(-0.75, -0.5, p.z));
                let ear = Vec3::new(b.ear[1][0], b.ear[2][1], b.ear[1][2]);
                let q = Vec3::new(p.x.abs(), p.y, p.z);
                c = c.lerp(spec.mane, 0.65 * ramp(0.12, 0.08, (q - ear).length()) * ramp(0.085, 0.105, q.x));
                c.lerp(spec.mane, 0.45 * ramp(0.16, 0.06, (p - nostrils).length()))
            }
        }
    };
    body.colors = body.mesh.positions.iter().zip(&body.mesh.normals).zip(body.region_tags.iter().zip(&body.ao)).map(|((p, n), (part, ao))| {
        let c = match *part {
            HAIR => spec.mane * (0.85 + 0.3 * powf(*ao, 2.0)),
            HORN if p.y > 0.5 => Vec3::new(0.26, 0.17, 0.095) * (0.75 + 0.35 * sin(p.y * 90.0 + p.x * 60.0).abs()),
            HORN => horn * (0.8 + 0.4 * sin(p.y * 190.0).abs()),
            NOSE => dark * 0.8,
            EYE => {
                // Its normals point away from its middle. Cats have slits.
                let looks = Vec3::new(n.x.abs(), n.y, n.z);
                let way = Vec3::from_array(b.eye.1).normalize();
                let side = way.cross(Vec3::Y).normalize();
                let (across, up) = (looks.dot(side), looks.dot(side.cross(way)));
                let slit = if spec.kind == QuadKind::Cat { 2.6 } else { 1.0 };
                let r = (across * across * slit * slit + up * up).sqrt();
                let rim = (across * across + up * up).sqrt();
                spec.eye_color.lerp(Vec3::splat(0.004), (1.0 - ramp(0.40, 0.52, r)).max(ramp(0.74, 0.86, rim)))
            }
            _ => coat(*p, *n),
        };
        (c * *ao).extend(1.0)
    }).collect();
}

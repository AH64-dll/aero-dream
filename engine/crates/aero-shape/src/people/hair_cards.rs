//! Layered curved hair strips (300-760 cards at LOD 0) following the exact `Sculpt` skull,
//! crown whorl, parting, temples, sideburns, and nape, over a tight scalp-tinted under-layer.
//! Long hair & tails bind cleanly to the `worn.rs` cloth nets; short styles follow the head.
use crate::people::anatomy::{y_at, BodyMeasures};
use crate::people::head_mesh::{Sculpt, V_CHIN};
use crate::people::human_details::{B_HEAD, PMAT_HAIR};
use crate::people::skin::SkinnedBody;
use crate::people::spec::{HairStyle, HumanoidSpec};
use crate::people::worn::{hair_knots, tail_line, Garment, Hanging};
use aero_math::{cos, sin, Vec2, Vec3, Vec4, PI, TAU};

#[inline]
fn hash_u(mut x: u32) -> f32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7feb_352d);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846c_a68b);
    x ^= x >> 16;
    (x & 0x00ff_ffff) as f32 * (1.0 / 16_777_216.0)
}

#[inline]
fn rng_s(seed: u32, i: u32, salt: u32) -> f32 {
    hash_u(seed.wrapping_mul(977).wrapping_add(i.wrapping_mul(2654_4357)).wrapping_add(salt.wrapping_mul(1013_9042)))
}

#[inline]
fn v_from_t(t: f32) -> f32 {
    V_CHIN + t * (1.0 - V_CHIN)
}

/// Minimum scalp hairline `t` (0=chin, 1=crown) at azimuth `turn` (0=front, ±PI=back).
fn hairline_t(style: HairStyle, turn: f32, part_x: f32, seed: u32) -> f32 {
    let at = turn.abs();
    let rec = if style == HairStyle::Thinning {
        let m_bay = (1.0 - ((at - 0.68) / 0.42).abs()).clamp(0.0, 1.0);
        0.10 + 0.14 * m_bay * m_bay
    } else {
        0.0
    };
    let wave = sin(turn * 3.0 + part_x * 4.0) * 0.015 + (rng_s(seed, (at * 40.0) as u32, 3) - 0.5) * 0.012;
    let base = if at < 0.72 {
        // Forehead front line dipping gracefully toward temples.
        0.72 - 0.06 * (at / 0.72).powf(2.0) + rec
    } else if at < 1.25 {
        // Temple & sideburn drop in front of ear.
        let q = (at - 0.72) / (1.25 - 0.72);
        0.66 - 0.34 * q + rec * (1.0 - q * 0.5)
    } else if at < 1.78 {
        // Curve cleanly above & around the ear!
        let q = (at - 1.25) / (1.78 - 1.25);
        0.32 + 0.12 * sin(q * PI) - 0.06 * q
    } else {
        // Back of head down to the nape.
        let q = ((at - 1.78) / (PI - 1.78)).clamp(0.0, 1.0);
        0.26 - 0.22 * q
    };
    (base + wave).clamp(0.02, 0.96)
}

/// Evaluates a point & outward normal on the exact sculpted skull surface plus radial lift `lift`.
#[inline]
fn scalp_at(sc: &Sculpt, turn: f32, t: f32, lift: f32) -> (Vec3, Vec3) {
    let v = v_from_t(t.clamp(0.0, 0.998));
    let p = sc.point(turn, v);
    let e = 0.04;
    let pu = sc.point(turn + e, v);
    let pv = sc.point(turn, (v + 0.015).min(0.999));
    let n = (pv - p).cross(pu - p).normalize_or(Vec3::new(sin(turn), 0.2, -cos(turn)).normalize());
    let n = if n.dot(Vec3::new(sin(turn), (t - 0.52).max(-0.2), -cos(turn))) < 0.0 { -n } else { n };
    (p + n * lift, n)
}

/// Appends the thin matte closed scalp under-layer hugging the skull so no bare skin shines through.
fn append_scalp_underlayer(
    body: &mut SkinnedBody,
    sc: &Sculpt,
    spec: &HumanoidSpec,
    m: &BodyMeasures,
    lod: u8,
) {
    let su = if lod == 0 { 36usize } else if lod == 1 { 24 } else { 16 };
    let sv = if lod == 0 { 16usize } else { 10 };
    let lift = if spec.hair == HairStyle::Buzz { 0.0022 } else { 0.0052 } * (m.height / 1.75);
    let part_x = spec.face_params().hair_part;
    let base_v = body.mesh.positions.len() as u32;
    let shade = if spec.hair == HairStyle::Thinning { 0.80 } else if spec.hair == HairStyle::Buzz { 0.72 } else { 0.52 };
    let col = Vec4::new(shade, shade * 0.98, shade * 0.96, 1.0);

    for vi in 0..=sv {
        let f = vi as f32 / sv as f32;
        for ui in 0..=su {
            let u = ui as f32 / su as f32;
            let turn = -PI + u * TAU;
            let t_min = hairline_t(spec.hair, turn, part_x, spec.seed) + 0.015;
            let t = t_min + f * (0.996 - t_min);
            let (p, n) = scalp_at(sc, turn, t, lift);
            body.mesh.positions.push(p);
            body.mesh.normals.push(n);
            // Sample solid root area of column 0 (`u = 0.125`, `v = 0.18..0.44`).
            body.mesh.uvs.push(Vec2::new(0.06 + (u * 0.13), 0.16 + f * 0.24));
            let tan = Vec3::new(cos(turn), 0.0, sin(turn));
            body.mesh.tangents.push(Vec4::new(tan.x, tan.y, tan.z, 1.0));
            body.colors.push(col);
            body.joints.push([B_HEAD, 0, 0, 0]);
            body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
            body.region_tags.push(PMAT_HAIR);
            body.ao.push(shade);
        }
    }
    let st = (su + 1) as u32;
    for vi in 0..sv as u32 {
        for ui in 0..su as u32 {
            let a = base_v + vi * st + ui;
            let b = a + 1;
            let c = a + st;
            let d = c + 1;
            body.mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
            body.part_ids.push(PMAT_HAIR as u32);
            body.part_ids.push(PMAT_HAIR as u32);
        }
    }
}

/// Emits one curved V-profile hair card strip along `pts` with outward normals `nrms`.
/// Tangent points root -> tip for anisotropic dual-band strand highlights!
fn push_strip(
    body: &mut SkinnedBody,
    pts: &[Vec3],
    nrms: &[Vec3],
    width: f32,
    col_idx: u32,
    shade: f32,
    tint_r: f32,
    bone_fn: &impl Fn(Vec3) -> ([u16; 4], Vec4),
) {
    let segs = pts.len();
    if segs < 2 {
        return;
    }
    let base = body.mesh.positions.len() as u32;
    let u0 = (col_idx % 4) as f32 * 0.25;
    let u_mid = u0 + 0.125;
    let u1 = u0 + 0.25;
    let k_tint = Vec3::new(shade * (1.0 + tint_r), shade, shade * (1.0 - tint_r * 0.6));

    for i in 0..segs {
        let f = i as f32 / (segs - 1) as f32;
        let flow = if i == 0 {
            pts[1] - pts[0]
        } else if i + 1 == segs {
            pts[i] - pts[i - 1]
        } else {
            pts[i + 1] - pts[i - 1]
        }
        .normalize_or(-Vec3::Y);
        let n = nrms[i].normalize_or(Vec3::Z);
        let side = flow.cross(n).normalize_or(Vec3::X);
        let w_cur = width * (0.95 + 0.22 * sin(f * PI * 0.7)) * (1.0 - f * 0.22);
        let crown_bump = w_cur * 0.06;
        let (j, wt) = bone_fn(pts[i]);
        let ao_f = 0.92 + 0.08 * f;
        let vc = Vec4::new((k_tint.x * ao_f).min(1.0), (k_tint.y * ao_f).min(1.0), (k_tint.z * ao_f).min(1.0), 1.0);

        for &(sx, uvx, lift, tilt) in &[(-0.5f32, u0, 0.0f32, -0.11f32), (0.0, u_mid, crown_bump, 0.0), (0.5, u1, 0.0, 0.11)] {
            let p = pts[i] + side * (sx * w_cur) + n * lift;
            let vn = (n + side * tilt).normalize_or(n);
            body.mesh.positions.push(p);
            body.mesh.normals.push(vn);
            body.mesh.uvs.push(Vec2::new(uvx, f.clamp(0.02, 0.99)));
            // Tangent points along strand growth (root -> tip)!
            body.mesh.tangents.push(Vec4::new(flow.x, flow.y, flow.z, 1.0));
            body.colors.push(vc);
            body.joints.push(j);
            body.weights.push(wt);
            body.region_tags.push(PMAT_HAIR);
            body.ao.push(shade * ao_f);
        }
    }
    for i in 0..(segs - 1) as u32 {
        let r0 = base + i * 3;
        let r1 = r0 + 3;
        body.mesh.indices.extend_from_slice(&[
            r0, r0 + 1, r1, r0 + 1, r1 + 1, r1,
            r0 + 1, r0 + 2, r1 + 1, r0 + 2, r1 + 2, r1 + 1,
        ]);
        for _ in 0..4 {
            body.part_ids.push(PMAT_HAIR as u32);
        }
    }
}

/// Builds a tight coiled 3D ringlet strip spiraling down along a local growth axis.
fn push_curl_strip(
    body: &mut SkinnedBody,
    root: Vec3,
    n_out: Vec3,
    flow: Vec3,
    radius: f32,
    width: f32,
    turns: f32,
    length: f32,
    col_idx: u32,
    shade: f32,
    tint_r: f32,
    bone_fn: &impl Fn(Vec3) -> ([u16; 4], Vec4),
) {
    let steps = 10usize;
    let side = flow.cross(n_out).normalize_or(Vec3::X);
    let mut pts = Vec::with_capacity(steps);
    let mut nrms = Vec::with_capacity(steps);
    for i in 0..steps {
        let f = i as f32 / (steps - 1) as f32;
        let ang = f * turns * TAU;
        let env = 0.45 + 0.55 * sin(f * PI);
        let radial = side * cos(ang) + n_out * (sin(ang) * 0.65 + 0.35);
        let p = root + flow * (f * length) + radial * (radius * env);
        pts.push(p);
        nrms.push((n_out * 0.78 + radial * 0.52).normalize_or(n_out));
    }
    push_strip(body, &pts, &nrms, width, col_idx, shade, tint_r, bone_fn);
}

/// Traces one flowing strip over the `Sculpt` skull from `(turn0, t0)` following growth direction,
/// optionally falling freely below the skull edge (for `Long`, `Bob`, `Short2` fringes).
fn trace_scalp_strip(
    sc: &Sculpt,
    turn0: f32,
    t0: f32,
    d_turn: f32,
    len_m: f32,
    lift0: f32,
    lift1: f32,
    flare_out: f32,
    curl_in: f32,
    edge: impl Fn(f32) -> f32,
    segs: usize,
) -> (Vec<Vec3>, Vec<Vec3>) {
    let mut pts = Vec::with_capacity(segs);
    let mut nrms = Vec::with_capacity(segs);
    let (mut p, mut n) = scalp_at(sc, turn0, t0, lift0);
    pts.push(p);
    nrms.push(n);
    let step = len_m / (segs - 1).max(1) as f32;
    let mut turn = turn0;
    let mut t = t0;
    for i in 1..segs {
        let f = i as f32 / (segs - 1) as f32;
        // Bury root slightly inside scalp then smoothly arch outward like shingled hair!
        let arch = sin(f * PI * 0.72).max(0.0);
        let lift = lift0 * (1.0 - f * 0.6) + (lift1 - lift0) * arch + flare_out * sin(f * PI * 0.75);
        // A lock lies on the head as far as hair grows there, and hangs from the edge.
        if t > edge(turn).max(0.14) {
            turn += d_turn * (1.0 - f * 0.45);
            t = (t - step * 3.1).max(0.06);
            let (np, nn) = scalp_at(sc, turn, t, lift);
            p = np;
            n = nn;
        } else {
            // Leave skull & drape gracefully under gravity (with optional inward bob curl!).
            let out_dir = Vec3::new(n.x, 0.0, n.z).normalize_or(Vec3::Z);
            let fall = (Vec3::new(0.0, -1.0, 0.0) + out_dir * (flare_out * 3.0 - curl_in * f * f)).normalize();
            p = p + fall * step;
            n = (n * 0.84 + out_dir * 0.22).normalize_or(out_dir);
        }
        pts.push(p);
        nrms.push(n);
    }
    (pts, nrms)
}

/// Appends layered curved hair strips (300-760 cards at LOD 0), scalp under-layer, bangs,
/// sideburns, nape wisps, and bound nets for long hair & ponytails.
pub fn append_hair_and_beard(
    body: &mut SkinnedBody,
    spec: &HumanoidSpec,
    m: &BodyMeasures,
    hanging: &Hanging,
    lod: u8,
) {
    if spec.helmet.is_some() || spec.hat.is_some() || spec.hair == HairStyle::Bald {
        return;
    }
    let sc = Sculpt::new(spec, m);
    let net = hanging.nets.iter().find(|n| matches!(n.garment, Garment::Hair | Garment::Tail));
    let head_only = |_: Vec3| ([B_HEAD, 0, 0, 0], Vec4::new(1.0, 0.0, 0.0, 0.0));
    let goes = |p: Vec3| net.and_then(|n| hair_knots(n, m, p)).unwrap_or_else(|| head_only(p));
    let k = m.height / 1.75;
    let fp = spec.face_params();
    let part_x = fp.hair_part.clamp(-0.6, 0.6);
    let style = spec.hair;
    let seed = spec.seed;

    // 1. Matte scalp-tinted under-layer strictly beneath cards so no skin shows in wrong places!
    append_scalp_underlayer(body, &sc, spec, m, lod);

    // Strip count targets: 300-760 at LOD 0 (rich layered volume!), compact at LOD 1/2 (>15 m).
    let (layers, per_layer, card_w, base_len, lift_base, lift_step, segs) = match (style, lod) {
        (HairStyle::Buzz, 0) => (4usize, 96usize, 0.017 * k, 0.020 * k, 0.001 * k, 0.0006 * k, 3usize),
        (HairStyle::Buzz, 1) => (2, 48, 0.026 * k, 0.026 * k, 0.002 * k, 0.0012 * k, 2),
        (HairStyle::Buzz, _) => (1, 36, 0.032 * k, 0.028 * k, 0.002 * k, 0.0010 * k, 2),
        (HairStyle::Short, 0) => (5, 74, 0.025 * k, 0.092 * k, 0.001 * k, 0.0028 * k, 6usize),
        (HairStyle::Short, 1) => (3, 48, 0.032 * k, 0.092 * k, 0.001 * k, 0.0032 * k, 4),
        (HairStyle::Short, _) => (2, 28, 0.044 * k, 0.088 * k, 0.001 * k, 0.0035 * k, 3),
        (HairStyle::Short2, 0) => (5, 80, 0.026 * k, 0.110 * k, 0.001 * k, 0.0034 * k, 6),
        (HairStyle::Short2, 1) => (3, 50, 0.034 * k, 0.105 * k, 0.001 * k, 0.0038 * k, 4),
        (HairStyle::Short2, _) => (2, 30, 0.044 * k, 0.105 * k, 0.001 * k, 0.0040 * k, 3),
        (HairStyle::Part, 0) => (5, 84, 0.025 * k, 0.105 * k, 0.001 * k, 0.0030 * k, 6),
        (HairStyle::Part, 1) => (3, 52, 0.033 * k, 0.100 * k, 0.001 * k, 0.0035 * k, 4),
        (HairStyle::Part, _) => (2, 30, 0.044 * k, 0.095 * k, 0.001 * k, 0.0038 * k, 3),
        (HairStyle::Curly, 0) => (7, 96, 0.022 * k, 0.054 * k, 0.003 * k, 0.0032 * k, 6),
        (HairStyle::Curly, 1) => (3, 44, 0.028 * k, 0.052 * k, 0.003 * k, 0.0036 * k, 5),
        (HairStyle::Curly, _) => (2, 26, 0.038 * k, 0.048 * k, 0.003 * k, 0.0038 * k, 4),
        (HairStyle::Bob, 0) => (5, 88, 0.028 * k, 0.195 * k, 0.001 * k, 0.0032 * k, 8),
        (HairStyle::Bob, 1) => (3, 54, 0.036 * k, 0.185 * k, 0.001 * k, 0.0036 * k, 5),
        (HairStyle::Bob, _) => (2, 32, 0.048 * k, 0.175 * k, 0.001 * k, 0.0040 * k, 4),
        (HairStyle::Long, 0) => (6, 92, 0.029 * k, 0.285 * k, 0.001 * k, 0.0032 * k, 8),
        (HairStyle::Long, 1) => (3, 56, 0.038 * k, 0.275 * k, 0.001 * k, 0.0038 * k, 5),
        (HairStyle::Long, _) => (2, 32, 0.052 * k, 0.260 * k, 0.001 * k, 0.0040 * k, 4),
        (HairStyle::Tail | HairStyle::Bun, 0) => (4, 80, 0.025 * k, 0.088 * k, 0.001 * k, 0.0024 * k, 6),
        (HairStyle::Tail | HairStyle::Bun, 1) => (2, 48, 0.034 * k, 0.085 * k, 0.001 * k, 0.0028 * k, 4),
        (HairStyle::Tail | HairStyle::Bun, _) => (1, 32, 0.046 * k, 0.082 * k, 0.001 * k, 0.0028 * k, 3),
        (HairStyle::Thinning, 0) => (4, 54, 0.022 * k, 0.048 * k, 0.003 * k, 0.0022 * k, 4),
        (HairStyle::Thinning, 1) => (2, 34, 0.030 * k, 0.046 * k, 0.003 * k, 0.0026 * k, 3),
        (HairStyle::Thinning, _) => (1, 24, 0.040 * k, 0.044 * k, 0.003 * k, 0.0026 * k, 2),
        (HairStyle::Bald, _) => unreachable!(),
    };

    let mut idx = 0u32;
    let part_turn = if matches!(style, HairStyle::Part | HairStyle::Bob | HairStyle::Long | HairStyle::Short2) {
        part_x * 0.55
    } else {
        0.0
    };

    // 2. Layered scalp strips following crown whorl, parting, temples, and nape!
    for li in 0..layers {
        let lf = if layers > 1 { li as f32 / (layers - 1) as f32 } else { 0.5 };
        for si in 0..per_layer {
            idx += 1;
            // Spread over the whole height, or the tips lie in rows like shingles.
            let lf = if layers > 1 { (lf + (rng_s(seed, idx, 3) - 0.5) / (layers - 1) as f32).clamp(0.0, 1.0) } else { lf };
            let u = (si as f32 + rng_s(seed, idx, 1) * 0.85) / per_layer as f32;
            let turn = -PI + u * TAU;
            let at = turn.abs();
            // Thinning leaves forehead/temples sparser while keeping sides & back.
            if style == HairStyle::Thinning && at < 1.15 && lf > 0.45 && rng_s(seed, idx, 19) < 0.42 {
                continue;
            }
            // Open face front for Long/Bob/Tail/Bun while leaving soft bangs on Short/Part/Bob.
            let t_min = hairline_t(style, turn, part_x, seed);
            let jitter = (rng_s(seed, idx, 2) - 0.5) * 0.08;
            let t0 = t_min + 0.03 + lf * (0.95 - t_min - 0.03) * (0.88 + jitter);
            let t0 = t0.clamp(t_min, 0.985);
            let col_idx = (rng_s(seed, idx, 5) * 4.0) as u32;
            let shade = (0.80 + lf * 0.16 + (rng_s(seed, idx, 7) - 0.5) * 0.14).clamp(0.55, 1.12);
            let tint = (rng_s(seed, idx, 9) - 0.5) * 0.14;
            let lift = lift_base + lf * lift_step * layers as f32;

            if style == HairStyle::Curly {
                // Smooth loose coiled ringlets keeping eyebrows & eyes clear!
                let t0_c = if at < 0.72 { t0.max(0.76) } else { t0 };
                let (root, n_out) = scalp_at(&sc, turn, t0_c, lift);
                let flow_side = if turn < 0.0 { -0.14 } else { 0.14 };
                let flow = (Vec3::new(sin(turn) * 0.35 + flow_side * 0.3, -0.82, -cos(turn) * 0.20) + n_out * 0.35).normalize();
                let rad = (0.0065 + rng_s(seed, idx, 11) * 0.004) * k;
                let turns = 1.3 + rng_s(seed, idx, 13) * 0.7;
                push_curl_strip(body, root, n_out, flow, rad, card_w * 0.62, turns, base_len * (0.62 + rng_s(seed, idx, 15) * 0.45), col_idx, shade, tint, &head_only);
                continue;
            }

            // Natural smooth shingled growth flow: gentle sweep without abrupt plank cross-hatching!
            let mut d_turn = if matches!(style, HairStyle::Part | HairStyle::Short2) {
                if turn >= part_turn { 0.042 } else { -0.042 }
            } else if matches!(style, HairStyle::Tail | HairStyle::Bun) {
                let back = if turn >= 0.0 { PI - turn } else { -PI - turn };
                back * 0.075
            } else if style == HairStyle::Long || style == HairStyle::Bob {
                if at < 0.85 {
                    if turn >= part_turn { 0.036 } else { -0.036 }
                } else {
                    (rng_s(seed, idx, 17) - 0.5) * 0.015
                }
            } else {
                0.018 * sin(turn * 1.5 + part_x * 2.0) + (rng_s(seed, idx, 17) - 0.5) * 0.02
            };

            let len_var = 0.78 + rng_s(seed, idx, 11) * 0.40;
            let len_m = match style {
                HairStyle::Long if at < 0.85 => (base_len * 0.26).max(0.045 * k) * len_var,
                HairStyle::Long => base_len * len_var,
                HairStyle::Bob if at < 0.72 => (base_len * 0.22).max(0.042 * k) * len_var,
                HairStyle::Part if at < 0.72 => (base_len * 0.52).max(0.032 * k) * len_var,
                HairStyle::Short2 if at < 0.85 => base_len * 0.90 * len_var,
                _ => base_len * len_var,
            };
            // Over the face hair ends above the eyes.
            let len_m = if at < 0.95 {
                let hang = if style == HairStyle::Short2 { 0.028 } else { 0.018 } + 0.030 * (at / 0.95) * (at / 0.95) + 0.012 * len_var;
                len_m.min((t0 - t_min).max(0.0) / 3.1 + hang * k)
            } else {
                len_m
            };
            let flare = match style {
                HairStyle::Long => 0.010 * k,
                HairStyle::Short2 if at < 0.8 => 0.012 * k,
                _ => 0.002 * k,
            };
            let curl_in = if style == HairStyle::Bob { 1.15 } else { 0.0 };
            if style == HairStyle::Short && spec.female {
                d_turn *= 1.4;
            }
            let rise = if style == HairStyle::Buzz { 0.001 } else { 0.005 };
            let (pts, nrms) = trace_scalp_strip(&sc, turn, t0, d_turn, len_m, lift, lift + rise * k, flare, curl_in, |turn| hairline_t(style, turn, part_x, seed) - 0.02, segs);
            if style == HairStyle::Long {
                push_strip(body, &pts, &nrms, card_w, col_idx, shade, tint, &goes);
            } else {
                push_strip(body, &pts, &nrms, card_w, col_idx, shade, tint, &head_only);
            }
        }
    }

    // 3. Broken hairline wisps: single delicate strands across forehead, wispy sideburns & nape!
    let wisp_count = if lod == 0 { 48usize } else if lod == 1 { 24 } else { 10 };
    if style != HairStyle::Buzz && style != HairStyle::Thinning {
        for wi in 0..wisp_count {
            idx += 1;
            let is_sideburn = wi < wisp_count / 3;
            let is_nape = wi >= (wisp_count * 2) / 3;
            let (turn, t0, len_m, d_turn) = if is_sideburn {
                let sx = if wi % 2 == 0 { 1.0f32 } else { -1.0f32 };
                (sx * (1.12 + rng_s(seed, idx, 21) * 0.20), 0.44 + rng_s(seed, idx, 23) * 0.14, 0.048 * k, sx * 0.01)
            } else if is_nape {
                let tn = PI - (rng_s(seed, idx, 21) - 0.5) * 1.4;
                (if tn > PI { tn - TAU } else { tn }, 0.18 + rng_s(seed, idx, 23) * 0.14, 0.045 * k, 0.0)
            } else {
                // Organic forehead wisps breaking up the hairline edge!
                let tn = -0.82 + rng_s(seed, idx, 21) * 1.64;
                let sweep = if matches!(style, HairStyle::Part | HairStyle::Short2) {
                    if tn >= part_turn { 0.08 } else { -0.08 }
                } else {
                    (rng_s(seed, idx, 25) - 0.5) * 0.08
                };
                let ln = match style {
                    HairStyle::Tail | HairStyle::Bun => 0.032 * k,
                    HairStyle::Long | HairStyle::Bob => 0.052 * k,
                    _ => 0.044 * k,
                };
                (tn, hairline_t(style, tn, part_x, seed) + 0.02, ln, sweep)
            };
            let (pts, nrms) = trace_scalp_strip(&sc, turn, t0, d_turn, len_m, 0.005 * k, 0.009 * k, 0.003 * k, 0.0, |_| 0.14, 4);
            let shade = (0.78 + rng_s(seed, idx, 29) * 0.30).clamp(0.65, 1.12);
            push_strip(body, &pts, &nrms, 0.014 * k, idx % 4, shade, (rng_s(seed, idx, 31) - 0.5) * 0.12, &head_only);
        }
    }

    // 4. Sculpted layered ponytail bound cleanly to `worn.rs` `tail_line` net!
    if style == HairStyle::Tail {
        let count = if lod == 0 { 64usize } else if lod == 1 { 32 } else { 14 };
        let base_p = tail_line(m, 0.0);
        for ti in 0..count {
            idx += 1;
            let a = (ti as f32 / count as f32) * TAU + rng_s(seed, idx, 41) * 0.35;
            let ring_r = (0.010 + rng_s(seed, idx, 43) * 0.016) * k;
            let spread = (0.018 + rng_s(seed, idx, 45) * 0.024) * k;
            let seg_n = if lod == 0 { 8usize } else { 5 };
            let mut pts = Vec::with_capacity(seg_n);
            let mut nrms = Vec::with_capacity(seg_n);
            for si in 0..seg_n {
                let f = si as f32 / (seg_n - 1) as f32;
                let spine = tail_line(m, f);
                let env = sin(f * PI * 0.85).max(0.18);
                let rad = Vec3::new(cos(a) * (ring_r + spread * env), sin(a) * ring_r * 0.65, sin(a) * spread * 0.45 * env);
                let _ = base_p;
                pts.push(spine + rad);
                nrms.push((rad.normalize_or(Vec3::Z) + Vec3::Z * 0.4).normalize());
            }
            let shade = (0.72 + rng_s(seed, idx, 47) * 0.36).clamp(0.58, 1.12);
            push_strip(body, &pts, &nrms, 0.022 * k, ti as u32 % 4, shade, (rng_s(seed, idx, 49) - 0.5) * 0.14, &goes);
        }
    }

    // 5. Sculpted coiled braided bun high on the occiput with matte inner core so no sky shows through!
    if style == HairStyle::Bun {
        let count = if lod == 0 { 80usize } else if lod == 1 { 40 } else { 16 };
        let center = Vec3::new(0.0, y_at(m.h_chin + m.head_h * 0.76), m.head_d * 0.48 + 0.028 * k);
        let bun_r = 0.054 * k;
        let core_r = 0.044 * k;
        let c_base = body.mesh.positions.len() as u32;
        let (cr, cs) = (8usize, 12usize);
        for ri in 0..=cr {
            let phi = -PI * 0.5 + PI * (ri as f32 / cr as f32);
            for si in 0..=cs {
                let th = (si as f32 / cs as f32) * TAU;
                let n = Vec3::new(sin(th) * cos(phi), sin(phi), cos(th) * cos(phi));
                body.mesh.positions.push(center + n * core_r);
                body.mesh.normals.push(n);
                body.mesh.uvs.push(Vec2::new(0.08 + (si as f32 / cs as f32) * 0.10, 0.20 + (ri as f32 / cr as f32) * 0.22));
                body.mesh.tangents.push(Vec4::new(cos(th), 0.0, -sin(th), 1.0));
                body.colors.push(Vec4::new(0.45, 0.43, 0.42, 1.0));
                body.joints.push([B_HEAD, 0, 0, 0]);
                body.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
                body.region_tags.push(PMAT_HAIR);
                body.ao.push(0.45);
            }
        }
        let st = (cs + 1) as u32;
        for ri in 0..cr as u32 {
            for si in 0..cs as u32 {
                let a = c_base + ri * st + si;
                let b = a + 1;
                let c = a + st;
                let d = c + 1;
                body.mesh.indices.extend_from_slice(&[a, b, c, b, d, c]);
                body.part_ids.extend_from_slice(&[PMAT_HAIR as u32, PMAT_HAIR as u32]);
            }
        }
        for bi in 0..count {
            idx += 1;
            let phi0 = (bi as f32 / count as f32) * TAU;
            let r_layer = bun_r * (0.42 + 0.58 * rng_s(seed, idx, 51));
            let seg_n = if lod == 0 { 7usize } else { 4 };
            let mut pts = Vec::with_capacity(seg_n);
            let mut nrms = Vec::with_capacity(seg_n);
            for si in 0..seg_n {
                let f = si as f32 / (seg_n - 1) as f32;
                let ang = phi0 + f * 2.2;
                let z_off = cos(f * PI) * 0.018 * k + (rng_s(seed, idx, 53) - 0.5) * 0.010 * k;
                let n = Vec3::new(cos(ang), sin(ang), 0.72).normalize();
                pts.push(center + Vec3::new(cos(ang) * r_layer, sin(ang) * r_layer * 0.92, z_off + sin(f * PI) * 0.014 * k));
                nrms.push(n);
            }
            let shade = (0.72 + rng_s(seed, idx, 55) * 0.36).clamp(0.58, 1.12);
            push_strip(body, &pts, &nrms, 0.022 * k, bi as u32 % 4, shade, (rng_s(seed, idx, 57) - 0.5) * 0.14, &head_only);
        }
    }
}

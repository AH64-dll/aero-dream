//! Detailed visual geometry and linear vertex colors for fractured pieces (`Brick`, `Stone`,
//! `Wood`, `Glass`, `Metal`). Physics keeps simple convex/box hulls; each rendered cell picks one
//! of 32 deterministic variants so thousands of bricks/chunks draw as rich instanced shapes.
use aero_math::{Vec2, Vec3, Vec4};
use aero_mech::{Pattern, PatternKind};
use aero_assets::{cook_shape, CookedModelData};
use aero_jobs::Pool;
use aero_render::{Library, Shape};
use std::collections::BTreeSet;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

const VARIANTS: u32 = 32;

/// Makes the shapes of what can break before it does, away from the game's thread.
#[derive(Default)]
pub(crate) struct Ahead {
    worker: Option<(Sender<(String, Arc<Pattern>)>, Receiver<Done>)>,
    asked: BTreeSet<String>,
}

type Done = (String, Result<CookedModelData, String>);

fn cooked(pattern: &Pattern, pool: &Pool) -> Result<CookedModelData, String> {
    cook_shape(&build_broken_shape(pattern), pool).map_err(|e| e.to_string())
}

pub(crate) fn broken_name(pattern: &Pattern) -> String {
    let c = &pattern.cut;
    format!("broken {:?} {} {} {} {} {}", c.kind, c.half.x, c.half.y, c.half.z, c.size, c.seed)
}

fn put(library: &Library, name: &str, shape: Result<CookedModelData, String>) {
    if let Err(why) = shape.and_then(|s| library.put_cooked(name, s, Vec::new()).map_err(|e| e.to_string())) {
        eprintln!("pieces of {name}: {why}");
    }
}

impl Ahead {
    /// Asks for whatever is missing.
    pub fn ask(&mut self, patterns: &[Arc<Pattern>], library: &Library) {
        for pattern in patterns {
            let name = broken_name(pattern);
            if library.has(&name) || !self.asked.insert(name.clone()) {
                continue;
            }
            let (to, _) = self.worker.get_or_insert_with(|| {
                let (to, asks) = channel::<(String, Arc<Pattern>)>();
                let (done, from) = channel();
                std::thread::spawn(move || {
                    let pool = Pool::new(1);
                    while let Ok((name, pattern)) = asks.recv() {
                        let shape = cooked(&pattern, &pool);
                        if done.send((name, shape)).is_err() {
                            break;
                        }
                    }
                });
                (to, from)
            });
            let _ = to.send((name, pattern.clone()));
        }
    }

    /// Takes what is done.
    pub fn take(&mut self, library: &Library) {
        let Some((_, from)) = &self.worker else { return };
        while let Ok((name, shape)) = from.try_recv() {
            self.asked.remove(&name);
            if !library.has(&name) {
                put(library, &name, shape);
            }
        }
    }

    /// This one is needed now.
    pub fn need(&mut self, pattern: &Pattern, name: &str, library: &Library) {
        if !library.has(name) {
            put(library, name, cooked(pattern, &Pool::new(1)));
        }
    }
}

/// Cheap deterministic hash matching Rattle's strict wrapping arithmetic.
fn hash_u32(mut x: u32) -> u32 {
    x = x.wrapping_add(0x9e37_79b9);
    x = (x ^ (x >> 16)).wrapping_mul(0x85eb_ca6b);
    x = (x ^ (x >> 13)).wrapping_mul(0xc2b2_ae35);
    x ^ (x >> 16)
}

fn rand01(seed: u32, salt: u32) -> f32 {
    let h = hash_u32(seed ^ salt.wrapping_mul(0x27d4_eb2d));
    (h & 0x00ff_ffff) as f32 / 16_777_216.0
}

fn rand_range(seed: u32, salt: u32, lo: f32, hi: f32) -> f32 {
    lo + (hi - lo) * rand01(seed, salt)
}

fn lerp3(a: Vec3, b: Vec3, t: f32) -> Vec3 {
    a + (b - a) * t
}

fn clamp3(v: Vec3, lo: f32, hi: f32) -> Vec3 {
    Vec3::new(v.x.clamp(lo, hi), v.y.clamp(lo, hi), v.z.clamp(lo, hi))
}

fn add_tri(
    out: &mut Shape,
    a: Vec3,
    b: Vec3,
    c: Vec3,
    uv_a: Vec2,
    uv_b: Vec2,
    uv_c: Vec2,
    col_a: Vec3,
    col_b: Vec3,
    col_c: Vec3,
    cell: u16,
) {
    let n = (b - a).cross(c - a);
    let len = n.length();
    if len < 1e-8 {
        return;
    }
    let normal = n / len;
    let first = out.positions.len() as u32;
    let ps = [a, b, c];
    let uvs = [uv_a, uv_b, uv_c];
    let cs = [col_a, col_b, col_c];
    for i in 0..3 {
        out.positions.push(ps[i]);
        out.normals.push(normal);
        out.uvs.push(uvs[i]);
        let col = clamp3(cs[i], 0.0, 1.0);
        // An alpha of 0 says that this is the whole colour, whatever the wall looked like.
        out.colors.push(Vec4::new(col.x, col.y, col.z, 0.0));
        out.joints.push([cell, 0, 0, 0]);
        out.weights.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
    }
    out.triangles.push([first, first + 1, first + 2]);
}

/// Makes the last `count` corners look like the wall did, times `tone`, with the wall's picture where they were on it.
fn like_the_wall(out: &mut Shape, count: usize, normal: Vec3, half: Vec3, tone: f32) {
    let first = out.positions.len() - count;
    for i in first..out.positions.len() {
        let p = out.positions[i];
        let q = Vec3::new(p.x / half.x, p.y / half.y, p.z / half.z) * 0.5;
        out.uvs[i] = if normal.x.abs() > 0.9 {
            Vec2::new(0.5 - q.z * normal.x, 0.5 - q.y)
        } else if normal.y.abs() > 0.9 {
            Vec2::new(0.5 + q.x, 0.5 + q.z * normal.y)
        } else {
            Vec2::new(0.5 + q.x * normal.z, 0.5 - q.y)
        };
        out.colors[i] = Vec4::new(tone, tone, tone, 1.0);
    }
}

fn add_quad(
    out: &mut Shape,
    p: [Vec3; 4],
    col: Vec3,
    cell: u16,
) {
    add_tri(out, p[0], p[1], p[2], Vec2::ZERO, Vec2::X, Vec2::ONE, col, col, col, cell);
    add_tri(out, p[0], p[2], p[3], Vec2::ZERO, Vec2::ONE, Vec2::Y, col, col, col, cell);
}

fn add_box_oriented(
    out: &mut Shape,
    center: Vec3,
    half: Vec3,
    axis_x: Vec3,
    axis_y: Vec3,
    axis_z: Vec3,
    col_top: Vec3,
    col_side: Vec3,
    cell: u16,
) {
    let corner = |sx: f32, sy: f32, sz: f32| {
        center + axis_x * (sx * half.x) + axis_y * (sy * half.y) + axis_z * (sz * half.z)
    };
    let c = [
        corner(-1.0, -1.0, -1.0),
        corner(1.0, -1.0, -1.0),
        corner(1.0, 1.0, -1.0),
        corner(-1.0, 1.0, -1.0),
        corner(-1.0, -1.0, 1.0),
        corner(1.0, -1.0, 1.0),
        corner(1.0, 1.0, 1.0),
        corner(-1.0, 1.0, 1.0),
    ];
    add_quad(out, [c[4], c[5], c[6], c[7]], col_side, cell);
    add_quad(out, [c[1], c[0], c[3], c[2]], col_side * 0.92, cell);
    add_quad(out, [c[5], c[1], c[2], c[6]], col_side * 0.95, cell);
    add_quad(out, [c[0], c[4], c[7], c[3]], col_side * 0.95, cell);
    add_quad(out, [c[7], c[6], c[2], c[3]], col_top, cell);
    add_quad(out, [c[0], c[1], c[5], c[4]], col_side * 0.85, cell);
}

fn brick_palette(variant: u32) -> (Vec3, Vec3) {
    // Wide kiln-fired clay variety in linear RGB: dark clinker, smoky umber, deep terracotta,
    // muted rust, warm ochre, pale dusty clay (never one uniform bright orange-red!).
    const EXTERIOR: [[f32; 3]; 16] = [
        [0.24, 0.036, 0.017], // deep kiln terracotta
        [0.31, 0.056, 0.024], // classic red brick
        [0.145, 0.036, 0.022], // smoky umber brick
        [0.33, 0.086, 0.034], // warm burnt sienna
        [0.19, 0.056, 0.028], // dusty clay brown
        [0.26, 0.062, 0.024], // muted rust brick
        [0.115, 0.034, 0.023], // dark over-fired clinker
        [0.31, 0.115, 0.046], // ochre-red fired brick
        [0.21, 0.044, 0.024], // weathered dark rose clay
        [0.17, 0.050, 0.027], // iron-flecked brick
        [0.28, 0.072, 0.028], // bright terracotta
        [0.125, 0.040, 0.027], // soot-dusted clinker
        [0.27, 0.135, 0.068], // pale sand-ochre brick
        [0.17, 0.038, 0.024], // aged plum-brown brick
        [0.23, 0.095, 0.048], // weathered buff-red
        [0.105, 0.034, 0.024], // charred dark brick
    ];
    let idx = (variant % 16) as usize;
    let ext = Vec3::from_array(EXTERIOR[idx]);
    // Freshly snapped clay brick interior is warmer, sandier, and visibly lighter than weathered face.
    let inner = clamp3(
        lerp3(ext * 1.65 + Vec3::new(0.08, 0.055, 0.035), Vec3::new(0.42, 0.22, 0.12), 0.52),
        0.0,
        0.52,
    );
    (ext, inner)
}

/// Builds a beveled, randomly chipped brick with optional
/// mortar pads on bed joints. Sides that were outside keep the look of the wall.
fn append_brick_cell(
    out: &mut Shape,
    cell: u32,
    center: Vec3,
    half: Vec3,
    whole: Vec3,
    seed: u32,
) {
    let ci = cell as u16;
    let h = hash_u32(seed ^ cell.wrapping_mul(0x517c_c1b7));
    let variant = h % VARIANTS;
    let (ext_base, inner) = brick_palette(variant);
    let shade = rand_range(h, 3, 0.78, 1.18);
    // Bricks lower in the wall sit closer to ground blasts and carry smoky soot darkening.
    let low_soot = (1.0 - ((center.y + whole.y) / (2.0 * whole.y.max(0.5))).clamp(0.0, 1.0)) * rand_range(h, 4, 0.16, 0.42);
    let ext = clamp3(lerp3(ext_base * shade, Vec3::new(0.055, 0.046, 0.040), low_soot), 0.05, 0.46);
    let mortar = Vec3::new(0.24, 0.22, 0.185) * rand_range(h, 5, 0.80, 1.20);
    let dust_film = Vec3::new(0.32, 0.27, 0.21) * rand_range(h, 6, 0.85, 1.15);

    // Rich broken-brick mix: whole bricks, chipped ends, snapped halves, and stub quarters.
    let long_x = half.x >= half.z;
    let (mut min_l, mut max_l) = if long_x { (-half.x, half.x) } else { (-half.z, half.z) };
    let roll = rand01(h, 11);
    let (fractured_pos, fractured_neg) = if roll < 0.14 {
        min_l += (max_l - min_l) * rand_range(h, 17, 0.14, 0.34);
        (false, true)
    } else if roll > 0.86 {
        max_l -= (max_l - min_l) * rand_range(h, 17, 0.14, 0.34);
        (true, false)
    } else if roll > 0.42 && roll < 0.56 {
        max_l -= (max_l - min_l) * rand_range(h, 17, 0.03, 0.09);
        (true, false)
    } else {
        (false, false)
    };

    let (mut min_v, mut max_v) = (
        Vec3::new(if long_x { min_l } else { -half.x }, -half.y, if long_x { -half.z } else { min_l }),
        Vec3::new(if long_x { max_l } else { half.x }, half.y, if long_x { half.z } else { max_l }),
    );
    // Slight mortar gap trim so resting piles never fuse into flat sheets.
    let shrink = Vec3::splat(rand_range(h, 27, 0.0012, 0.0035)).min(half * 0.06);
    min_v += shrink;
    max_v -= shrink;

    // Build 8 corners using explicit ring order (matches `add_box_oriented`, zero bowtie quads):
    // 0=(-,-,-), 1=(+,-,-), 2=(+,+,-), 3=(-,+,-), 4=(-,-,+), 5=(+,-,+), 6=(+,+,+), 7=(-,+,+).
    let corner_signs: [(f32, f32, f32); 8] = [
        (-1.0, -1.0, -1.0),
        (1.0, -1.0, -1.0),
        (1.0, 1.0, -1.0),
        (-1.0, 1.0, -1.0),
        (-1.0, -1.0, 1.0),
        (1.0, -1.0, 1.0),
        (1.0, 1.0, 1.0),
        (-1.0, 1.0, 1.0),
    ];
    let mut corners = [Vec3::ZERO; 8];
    for i in 0..8usize {
        let (sx, sy, sz) = corner_signs[i];
        let mut p = Vec3::new(
            if sx < 0.0 { min_v.x } else { max_v.x },
            if sy < 0.0 { min_v.y } else { max_v.y },
            if sz < 0.0 { min_v.z } else { max_v.z },
        );
        let on_break = (long_x && ((sx < 0.0 && fractured_neg) || (sx > 0.0 && fractured_pos)))
            || (!long_x && ((sz < 0.0 && fractured_neg) || (sz > 0.0 && fractured_pos)));
        let chip_chance = if on_break { 0.85 } else { 0.36 };
        if rand01(h, 40 + i as u32) < chip_chance {
            let amt = if on_break {
                rand_range(h, 60 + i as u32, 0.04, 0.11)
            } else {
                rand_range(h, 60 + i as u32, 0.015, 0.05)
            };
            let d = (max_v - min_v) * amt;
            p += Vec3::new(
                -sx * d.x * rand_range(h, 80 + i as u32, 0.4, 1.0),
                -sy * d.y * rand_range(h, 100 + i as u32, 0.4, 1.0),
                -sz * d.z * rand_range(h, 120 + i as u32, 0.3, 0.85),
            );
        }
        corners[i] = center + p;
    }

    let faces = [
        ([4, 5, 6, 7], Vec3::Z),
        ([1, 0, 3, 2], -Vec3::Z),
        ([5, 1, 2, 6], Vec3::X),
        ([0, 4, 7, 3], -Vec3::X),
        ([7, 6, 2, 3], Vec3::Y),
        ([0, 1, 5, 4], -Vec3::Y),
    ];
    for (idx, nrm) in faces {
        // How far this side of the brick is below the outside of the wall.
        let below = (nrm * whole).dot(nrm) - (center + (nrm * half).dot(nrm) * nrm).dot(nrm);
        // Dust settles heavily on upward faces; mortar clings lightly to bed joints.
        let fc = if nrm.y > 0.55 {
            lerp3(ext, dust_film, rand_range(h, 130, 0.28, 0.55))
        } else if nrm.y < -0.55 {
            lerp3(ext, mortar, rand_range(h, 131, 0.18, 0.42))
        } else {
            ext
        };
        let quad = [corners[idx[0]], corners[idx[1]], corners[idx[2]], corners[idx[3]]];
        // Broken ends get a stepped/jagged mid-vertex so snaps look fractured rather than sawed.
        let is_break_end = (long_x && ((nrm.x > 0.9 && fractured_pos) || (nrm.x < -0.9 && fractured_neg)))
            || (!long_x && ((nrm.z > 0.9 && fractured_pos) || (nrm.z < -0.9 && fractured_neg)));
        if is_break_end {
            let mid = (quad[0] + quad[1] + quad[2] + quad[3]) * 0.25
                + nrm * rand_range(h, 140 + idx[0] as u32, 0.015, 0.038) * half.min_element().max(0.08) * 3.0;
            let c_hi = lerp3(inner, dust_film, 0.18);
            let c_lo = inner * 0.84;
            for k in 0..4usize {
                let a = quad[k];
                let b = quad[(k + 1) % 4];
                let c = if k % 2 == 0 { c_hi } else { c_lo };
                add_tri(out, a, b, mid, Vec2::ZERO, Vec2::X, Vec2::splat(0.5), c, c * 0.95, c_hi, ci);
            }
        } else {
            // Subtle per-corner tint avoids flat plastic without creating diagonal quad creases.
            let c0 = fc * rand_range(h, 160 + idx[0] as u32, 0.94, 1.05);
            let c1 = fc * rand_range(h, 160 + idx[1] as u32, 0.94, 1.05);
            let c2 = fc * rand_range(h, 160 + idx[2] as u32, 0.94, 1.05);
            let c3 = fc * rand_range(h, 160 + idx[3] as u32, 0.94, 1.05);
            add_tri(out, quad[0], quad[1], quad[2], Vec2::ZERO, Vec2::X, Vec2::ONE, c0, c1, c2, ci);
            let count = out.positions.len();
            add_tri(out, quad[0], quad[2], quad[3], Vec2::ZERO, Vec2::ONE, Vec2::Y, c0, c2, c3, ci);
            // Keep rich per-brick kiln colors on ~78% of outer faces; sample the wall's own color/texture on ~22%
            // with strong tone variation so no brick wall collapses back into identical plastic red blocks.
            if below < 0.06 && (cell == 0 || rand01(h, 171 + idx[0] as u32) < 0.22) {
                let count = out.positions.len() - count + 3;
                let tone = rand_range(h, 170, 0.36, 1.04) * (1.0 - low_soot * 0.65);
                like_the_wall(out, count, nrm, whole, tone.clamp(0.18, 1.04));
            }
        }
    }

    // Irregular tapered cement mortar crust clinging near an edge/corner (never a neat Lego tile).
    if rand01(h, 201) < 0.34 {
        let on_top = rand01(h, 203) > 0.35;
        let thick = rand_range(h, 205, 0.006, 0.014);
        let hx = (max_v.x - min_v.x) * rand_range(h, 207, 0.20, 0.38);
        let hz = (max_v.z - min_v.z) * rand_range(h, 209, 0.22, 0.40);
        let px = rand_range(h, 211, -0.24, 0.24) * (max_v.x - min_v.x);
        let pz = rand_range(h, 213, -0.20, 0.20) * (max_v.z - min_v.z);
        let base_y = if on_top { max_v.y - 0.002 } else { min_v.y + 0.002 };
        let sgn_y = if on_top { 1.0 } else { -1.0 };
        let mid = center + Vec3::new(px + (min_v.x + max_v.x) * 0.5, base_y, pz + (min_v.z + max_v.z) * 0.5);
        // Tapered low crust pyramid/cap blends organically into the brick bed joint.
        let apex = mid + Vec3::new(
            rand_range(h, 215, -0.35, 0.35) * hx,
            sgn_y * thick,
            rand_range(h, 217, -0.35, 0.35) * hz,
        );
        let ring = [
            mid + Vec3::new(-hx * rand_range(h, 219, 0.65, 1.15), 0.0, -hz * rand_range(h, 221, 0.65, 1.15)),
            mid + Vec3::new(hx * rand_range(h, 223, 0.65, 1.15), 0.0, -hz * rand_range(h, 225, 0.65, 1.15)),
            mid + Vec3::new(hx * rand_range(h, 227, 0.65, 1.15), 0.0, hz * rand_range(h, 229, 0.65, 1.15)),
            mid + Vec3::new(-hx * rand_range(h, 231, 0.65, 1.15), 0.0, hz * rand_range(h, 233, 0.65, 1.15)),
        ];
        for k in 0..4usize {
            let (a, b) = if on_top { (ring[(k + 1) % 4], ring[k]) } else { (ring[k], ring[(k + 1) % 4]) };
            let c0 = mortar * rand_range(h, 240 + k as u32, 0.86, 1.12);
            add_tri(out, a, b, apex, Vec2::ZERO, Vec2::X, Vec2::splat(0.5), c0, c0 * 0.94, mortar * 1.08, ci);
        }
    }
}

fn append_concrete_details(
    out: &mut Shape,
    cell: u32,
    center: Vec3,
    half: Vec3,
    seed: u32,
    break_pos: Option<Vec3>,
    break_nrm: Vec3,
) {
    let Some(bp) = break_pos else { return };
    let ci = cell as u16;
    let h = hash_u32(seed ^ cell.wrapping_mul(0x9e37_79b9));
    let up = if break_nrm.y.abs() < 0.8 { Vec3::Y } else { Vec3::X };
    let tan_u = break_nrm.cross(up).normalize();
    let tan_v = break_nrm.cross(tan_u).normalize();
    let scale = half.min_element().clamp(0.06, 0.45);

    // Embedded aggregate pebbles on broken concrete faces.
    if rand01(h, 301) < 0.62 {
        let count = 2 + (h % 3) as usize;
        for k in 0..count {
            let off_u = rand_range(h, 310 + k as u32, -0.45, 0.45) * scale;
            let off_v = rand_range(h, 320 + k as u32, -0.45, 0.45) * scale;
            let r = rand_range(h, 330 + k as u32, 0.015, 0.038).min(scale * 0.35);
            let peb_col = match (h.wrapping_add(k as u32)) % 3 {
                0 => Vec3::new(0.14, 0.14, 0.15), // dark basalt
                1 => Vec3::new(0.46, 0.38, 0.28), // warm river stone
                _ => Vec3::new(0.62, 0.60, 0.56), // pale quartz
            };
            add_box_oriented(
                out,
                bp + tan_u * off_u + tan_v * off_v + break_nrm * (r * 0.35),
                Vec3::new(r, r * 0.75, r * 0.9),
                tan_u,
                break_nrm,
                tan_v,
                peb_col * 1.08,
                peb_col * 0.85,
                ci,
            );
        }
    }

    // Bent rusty steel rebar rods protruding prominently from broken concrete chunks/walls.
    if half.max_element() > 0.14 && rand01(h, 350) < 0.56 {
        let rods = if rand01(h, 351) > 0.45 { 2 } else { 1 };
        let rebar_col = Vec3::new(0.14, 0.056, 0.028);
        for k in 0..rods {
            let off_u = rand_range(h, 360 + k as u32, -0.34, 0.34) * scale;
            let off_v = rand_range(h, 370 + k as u32, -0.34, 0.34) * scale;
            let len = rand_range(h, 380 + k as u32, 0.26, 0.54).min(half.max_element() * 1.55);
            let bend = tan_u * rand_range(h, 390 + k as u32, -0.32, 0.32)
                + tan_v * rand_range(h, 400 + k as u32, -0.32, 0.32);
            let dir = (break_nrm + bend).normalize();
            let side1 = dir.cross(if dir.y.abs() < 0.8 { Vec3::Y } else { Vec3::X }).normalize();
            let side2 = dir.cross(side1).normalize();
            let base = bp + tan_u * off_u + tan_v * off_v;
            add_box_oriented(
                out,
                base + dir * (len * 0.5),
                Vec3::new(0.017, 0.017, len * 0.5),
                side1,
                side2,
                dir,
                rebar_col * 1.18,
                rebar_col * 0.82,
                ci,
            );
        }
    }
    let _ = center;
}

/// Builds a rich multi-variant visual `Shape` from a physics `Pattern`.
pub(crate) fn build_broken_shape(pattern: &Pattern) -> Shape {
    let m = &pattern.mesh;
    let c = &pattern.cut;
    let mut out = Shape { has_morphs: true, ..Shape::default() };

    if c.kind == PatternKind::Brick {
        // Chipped bricks with mortar on their beds.
        let half_box = c.half;
        for (cell_idx, cell) in pattern.cells.iter().enumerate() {
            let p = cell.at;
            let h = cell.half;
            append_brick_cell(
                &mut out,
                cell_idx as u32,
                p,
                h,
                half_box,
                c.seed,
            );
        }
        add_crumbs(&mut out, c.kind, c.half, pattern.cells.len() as u16);
        return out;
    }

    // Track one representative break face per cell for concrete aggregate/rebar decoration.
    let mut cell_break: Vec<Option<(Vec3, Vec3)>> = vec![None; pattern.cells.len()];

    for tri in &m.triangles {
        let [i0, i1, i2] = *tri;
        let (cell0, brk0) = m.cells[i0 as usize];
        let (_, brk1) = m.cells[i1 as usize];
        let (_, brk2) = m.cells[i2 as usize];
        let is_break = brk0 || brk1 || brk2;
        let cell = cell0;
        let h = hash_u32(c.seed ^ cell.wrapping_mul(0x517c_c1b7));
        let center = pattern.cells[cell as usize].at;
        let chalf = pattern.cells[cell as usize].half;

        let mut p0 = m.positions[i0 as usize];
        let mut p1 = m.positions[i1 as usize];
        let mut p2 = m.positions[i2 as usize];

        let n_raw = (p1 - p0).cross(p2 - p0);
        let n_len = n_raw.length();
        if n_len < 1e-8 {
            continue;
        }
        let n = n_raw / n_len;

        if is_break && (cell as usize) < cell_break.len() && cell_break[cell as usize].is_none() {
            cell_break[cell as usize] = Some(((p0 + p1 + p2) * (1.0 / 3.0), n));
        }

        // Watertight position-only vertex warping (zero hairline seams between adjacent faces).
        let distort = |p: Vec3| -> Vec3 {
            let rel = p - center;
            let qx = (rel.x * 200.0).round() as i32;
            let qy = (rel.y * 200.0).round() as i32;
            let qz = (rel.z * 200.0).round() as i32;
            let ph = hash_u32(
                h ^ (qx as u32).wrapping_mul(73_856_093)
                    ^ (qy as u32).wrapping_mul(19_349_663)
                    ^ (qz as u32).wrapping_mul(83_492_791),
            );
            match c.kind {
                PatternKind::Stone => {
                    let rlen = rel.length();
                    let dir = if rlen > 1e-4 { rel / rlen } else { Vec3::Y };
                    let j = rand_range(ph, 1, -0.045, 0.035) * chalf.min_element().clamp(0.08, 0.45) * 1.6;
                    p + dir * j
                }
                PatternKind::Wood => {
                    let long_axis = if chalf.x >= chalf.y && chalf.x >= chalf.z {
                        Vec3::X
                    } else if chalf.y >= chalf.z {
                        Vec3::Y
                    } else {
                        Vec3::Z
                    };
                    let along = rel.dot(long_axis);
                    let end_mask = if along.abs() > chalf.dot(long_axis) * 0.45 { 1.0 } else { 0.0 };
                    let spike = rand_range(ph, 2, -0.04, 0.14) * chalf.max_element().clamp(0.15, 0.9) * end_mask;
                    p + long_axis * spike * along.signum()
                }
                PatternKind::Metal => {
                    // Sheet bend/twist along the thinnest axis (stays 100% watertight!).
                    let thin = if chalf.x <= chalf.y && chalf.x <= chalf.z {
                        Vec3::X
                    } else if chalf.y <= chalf.z {
                        Vec3::Y
                    } else {
                        Vec3::Z
                    };
                    let span = rel.length_squared();
                    let curl = (rand01(h, 9) - 0.5) * 0.65;
                    let tear = rand_range(ph, 5, -0.015, 0.025);
                    p + thin * (span * curl + tear).clamp(-0.09, 0.09)
                }
                _ => p,
            }
        };
        p0 = distort(p0);
        p1 = distort(p1);
        p2 = distort(p2);

        let shade = rand_range(h, 19, 0.80, 1.18);
        let base_col = match c.kind {
            PatternKind::Stone => {
                let outer = Vec3::new(0.24, 0.23, 0.21) * shade;
                let inner = Vec3::new(0.36, 0.34, 0.30) * rand_range(h, 23, 0.88, 1.10);
                if is_break { inner } else { lerp3(outer, Vec3::new(0.31, 0.29, 0.26), if n.y > 0.5 { 0.26 } else { 0.0 }) }
            }
            PatternKind::Wood => {
                let grain_key = ((p0.x + 100.0).max(0.0) * 18.0) as u32 ^ ((p0.z + 100.0).max(0.0) * 7.0) as u32;
                let grain = 0.86 + 0.24 * rand01(h ^ grain_key, 29);
                let outer = Vec3::new(0.18, 0.10, 0.052) * shade * grain;
                let inner = Vec3::new(0.38, 0.26, 0.14) * rand_range(h, 31, 0.90, 1.10);
                if is_break { inner } else { outer }
            }
            PatternKind::Glass => {
                if is_break {
                    Vec3::new(0.84, 0.95, 1.0)
                } else {
                    Vec3::new(0.58, 0.78, 0.86) * rand_range(h, 37, 0.88, 1.12)
                }
            }
            PatternKind::Metal => {
                let sheet = Vec3::new(0.40, 0.42, 0.45) * rand_range(h, 41, 0.72, 1.18);
                if is_break { Vec3::new(0.16, 0.11, 0.08) } else { sheet }
            }
            PatternKind::Brick => Vec3::ONE,
        };

        let uv0 = m.uvs[i0 as usize];
        let uv1 = m.uvs[i1 as usize];
        let uv2 = m.uvs[i2 as usize];
        add_tri(&mut out, p0, p1, p2, uv0, uv1, uv2, base_col, base_col * 0.97, base_col * 1.03, cell as u16);
        if !is_break {
            // Coherent spalled plaster patches hashed from cell region (never random isolated triangles!).
            let patch_key = hash_u32(
                c.seed
                    ^ ((center.x * 0.9 + 50.0).max(0.0) as u32).wrapping_mul(73_856_093)
                    ^ ((center.y * 0.9 + 50.0).max(0.0) as u32).wrapping_mul(19_349_663)
                    ^ ((center.z * 0.9 + 50.0).max(0.0) as u32).wrapping_mul(83_492_791),
            );
            let is_spalled_patch = c.kind == PatternKind::Stone && rand01(patch_key, 47) < 0.28;
            let low_soot = if c.kind == PatternKind::Stone {
                (1.0 - ((center.y + c.half.y) / (2.0 * c.half.y.max(0.5))).clamp(0.0, 1.0)) * 0.42
            } else {
                0.0
            };
            if is_spalled_patch {
                let under = if rand01(patch_key, 49) < 0.34 {
                    Vec3::new(0.24, 0.072, 0.038) * rand_range(h, 51, 0.80, 1.12) // exposed brick beneath plaster
                } else {
                    Vec3::new(0.20, 0.19, 0.175) * rand_range(h, 51, 0.82, 1.10) // raw rough concrete
                };
                let scorched = lerp3(under, Vec3::new(0.05, 0.045, 0.042), low_soot);
                for color in out.colors.iter_mut().rev().take(3) {
                    *color = Vec4::new(scorched.x, scorched.y, scorched.z, 0.0);
                }
            } else if c.kind == PatternKind::Stone && low_soot > 0.20 && rand01(patch_key, 53) < 0.50 {
                let soot = lerp3(Vec3::new(0.32, 0.30, 0.27), Vec3::new(0.075, 0.068, 0.062), low_soot * 1.25);
                for color in out.colors.iter_mut().rev().take(3) {
                    *color = Vec4::new(soot.x, soot.y, soot.z, 0.0);
                }
            } else {
                let tone = rand_range(h, 43, 0.80, 1.02) * (1.0 - low_soot * 0.30);
                for color in out.colors.iter_mut().rev().take(3) {
                    *color = Vec4::new(tone, tone, tone, 1.0);
                }
            }
        }
    }

    if c.kind == PatternKind::Stone {
        for (cell_idx, info) in cell_break.iter().enumerate() {
            if let Some((bp, bn)) = *info {
                append_concrete_details(
                    &mut out,
                    cell_idx as u32,
                    pattern.cells[cell_idx].at,
                    pattern.cells[cell_idx].half,
                    c.seed,
                    Some(bp),
                    bn,
                );
            }
        }
    }
    add_crumbs(&mut out, c.kind, c.half, pattern.cells.len() as u16);
    out
}

/// Small bits around the foot of what broke: heaps that follow the joints behind those of the pieces.
fn add_crumbs(out: &mut Shape, kind: PatternKind, half: Vec3, first: u16) {
    let base = match kind {
        PatternKind::Brick => Vec3::new(0.24, 0.052, 0.024),
        PatternKind::Stone => Vec3::new(0.27, 0.255, 0.225),
        PatternKind::Wood => Vec3::new(0.25, 0.155, 0.080),
        PatternKind::Glass => Vec3::new(0.56, 0.74, 0.82),
        PatternKind::Metal => Vec3::new(0.20, 0.19, 0.18),
    };
    let wide = half.x.max(half.z);
    let reach = (wide * 0.55).clamp(0.12, 1.9);
    // As coarse as the wall was thick, and never more than what a wall of its size can lose.
    let grain = (half.min_element() * 0.42).clamp(0.006, 0.075);
    for heap in 0..crate::ruins::HEAPS as u32 {
        // Dense skirt of unsimulated halves, quarters, mortar chunks, and dust-coated crumbs.
        for i in 0..34u32 {
            let h = hash_u32(0x5112_1000 ^ (heap * 64 + i).wrapping_mul(0x517c_c1b7));
            let around = rand01(h, 1) * std::f32::consts::TAU;
            // Dense in the middle, wide feathered skirt of halves and crumbs out past fallen bricks.
            let far = rand01(h, 2) * rand01(h, 8).sqrt() * reach * 1.48;
            let is_half = kind == PatternKind::Brick && i % 6 == 0;
            let size = grain * if is_half {
                rand_range(h, 12, 1.15, 1.65)
            } else {
                0.28 + 1.05 * rand01(h, 3) * rand01(h, 9)
            };
            let half = match kind {
                PatternKind::Wood => Vec3::new(size * 2.6, size * 0.28, size * 0.45),
                PatternKind::Glass => Vec3::new(size * 1.3, size * 0.14, size),
                _ if is_half => Vec3::new(size * 1.4, size * 0.62, size * 0.92),
                _ => Vec3::new(size * rand_range(h, 4, 0.75, 1.55), size * rand_range(h, 5, 0.42, 0.92), size),
            };
            let (sy, cy) = aero_math::sin_cos(rand01(h, 6) * std::f32::consts::TAU);
            let (sp, cp) = aero_math::sin_cos(rand_range(h, 7, -0.45, 0.45));
            let x = Vec3::new(cy * cp, sp, sy * cp);
            let z = Vec3::new(-sy, 0.0, cy);
            let center = Vec3::new(aero_math::cos(around) * far, half.y * 0.68, aero_math::sin(around) * far);
            let raw_col = if kind == PatternKind::Brick {
                match i % 5 {
                    0 => Vec3::new(0.26, 0.23, 0.19), // mortar chunk
                    1 => Vec3::new(0.11, 0.028, 0.018), // dark clinker shard
                    2 => Vec3::new(0.32, 0.12, 0.058), // sandy broken clay interior
                    _ => base,
                }
            } else {
                base
            };
            let color = raw_col * rand_range(h, 11, 0.68, 1.32);
            let dusty_top = lerp3(color * 1.12, Vec3::new(0.30, 0.25, 0.20), 0.34);
            add_box_oriented(out, center, half, x, z.cross(x), z, dusty_top, color, first + heap as u16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_mech::Cut;

    #[test]
    fn builds_rich_variants_for_all_kinds() {
        for kind in [
            PatternKind::Brick,
            PatternKind::Stone,
            PatternKind::Wood,
            PatternKind::Glass,
            PatternKind::Metal,
        ] {
            let pat = Pattern::new(Cut {
                kind,
                half: Vec3::new(1.0, 1.0, 0.15),
                size: 0.4,
                seed: 7,
            });
            let shape = build_broken_shape(&pat);
            assert!(!shape.positions.is_empty(), "{kind:?} empty");
            assert_eq!(shape.positions.len(), shape.colors.len());
            assert_eq!(shape.positions.len(), shape.joints.len());
            assert!(shape.triangles.len() >= pat.cells.len() * 12, "{kind:?} too simple");
            assert!(shape.colors.iter().any(|c| c.w == 1.0) && shape.colors.iter().any(|c| c.w == 0.0), "{kind:?}: outside like the wall, inside like its stuff");
            assert_eq!(shape.joints.iter().map(|j| j[0] as usize).max(), Some(pat.cells.len() + crate::ruins::HEAPS - 1));
            assert!(shape.colors.iter().all(|c| c.x.is_finite() && c.y.is_finite() && c.z.is_finite()));
            if kind == PatternKind::Brick {
                // Verify outward winding / positive signed volume (prevents bowtie/inverted brick quads).
                let mut vol = 0.0f32;
                for tri in &shape.triangles {
                    let a = shape.positions[tri[0] as usize];
                    let b = shape.positions[tri[1] as usize];
                    let c = shape.positions[tri[2] as usize];
                    vol += a.dot(b.cross(c)) / 6.0;
                }
                assert!(vol > 0.05, "brick signed volume non-positive: {vol}");
            }
        }
    }
}

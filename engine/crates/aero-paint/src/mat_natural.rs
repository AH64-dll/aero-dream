//! Things that grow, crystallise or lie about, and cloth of thick yarn: grass, earth, stone, ice, wool. Each is put together from what it is made of,
//! such as blades and crystals, in the size that these have in nature. One picture is 1.5 m wide, and of cloth half a metre.
use crate::mat::{MatKind, MaterialParams, Sample};
use crate::noise::{clamp01, hash01, hash2, lerp, mix3, p_fbm, p_noise, p_warp, p_worley, scale3, smoothstep, wrap_i};

/// The topmost of many blades that lie across each other.
struct Blade {
    /// How high it is here, from 0 to 1. 0: there is none.
    high: f32,
    /// 0 at its root and 1 at its tip.
    along: f32,
    /// Its own number, for its colour.
    own: f32,
}

/// One blade starts in each of `cells` by `cells` squares and is up to `long` of them long. `wide` is half its width there.
fn blades(u: f32, v: f32, cells: i32, long: f32, wide: f32, seed: u32) -> Blade {
    let (x, y) = (u * cells as f32, v * cells as f32);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let mut top = Blade { high: 0.0, along: 0.0, own: 0.0 };
    for oy in -1..=1 {
        for ox in -1..=1 {
            let h = hash2(wrap_i(ix + ox, cells), wrap_i(iy + oy, cells), seed);
            let part = |shift: u32| ((h >> shift) & 0xff) as f32 / 255.0;
            // From the root, with a bend to one side.
            let (dx, dy) = (x - (ix + ox) as f32 - part(0), y - (iy + oy) as f32 - part(8));
            let (ax, ay) = (part(16) * 2.0 - 1.0, part(24) * 2.0 - 1.0);
            let size = (ax * ax + ay * ay).sqrt().max(0.05);
            let (ax, ay) = (ax / size, ay / size);
            let long = long * (0.55 + 0.45 * part(4));
            let t = (dx * ax + dy * ay) / long;
            if !(0.0..1.0).contains(&t) {
                continue;
            }
            let side = dy * ax - dx * ay - (part(12) - 0.5) * 0.7 * long * t * t;
            let wide = wide * (1.0 - t * t * 0.85);
            let off = side.abs() / wide;
            if off >= 1.0 {
                continue;
            }
            // A keel along the middle, and tips that stand above roots.
            let high = 0.35 + 0.3 * part(20) + 0.25 * t + 0.1 * (1.0 - off);
            if high > top.high {
                top = Blade { high, along: t, own: part(6) };
            }
        }
    }
    top
}

/// The higher of two.
fn over(a: Blade, b: Blade) -> Blade {
    if b.high > a.high { b } else { a }
}

/// Lines where a smooth field is halfway, from 1 on them to 0 at `wide` beside them. They branch and close as veins do.
fn veins(a: f32, b: f32, pa: i32, pb: i32, octaves: u32, wide: f32, seed: u32) -> f32 {
    let far = (p_fbm(a, b, pa, pb, octaves, seed) * 2.0 - 1.0).abs();
    1.0 - smoothstep(0.0, wide, far)
}

/// Round things that are strewn about, in `share` of all squares: how high the nearest stands, from 0 at its edge to 1, and its number.
/// They are up to `large` squares wide, and most are much smaller.
pub fn strewn(u: f32, v: f32, cells: i32, share: f32, large: f32, seed: u32) -> (f32, u32) {
    let (x, y) = (u * cells as f32, v * cells as f32);
    let (ix, iy) = (x.floor() as i32, y.floor() as i32);
    let mut best = (0.0f32, 0);
    for oy in -1..=1 {
        for ox in -1..=1 {
            let (cx, cy) = (wrap_i(ix + ox, cells), wrap_i(iy + oy, cells));
            let h = hash2(cx, cy, seed);
            if hash01(cx, cy, seed.wrapping_add(1)) >= share {
                continue;
            }
            let part = |shift: u32| ((h >> shift) & 0xff) as f32 / 255.0;
            let (dx, dy) = (x - (ix + ox) as f32 - part(0), y - (iy + oy) as f32 - part(8));
            // Long in one direction, with a dent somewhere.
            let (ax, ay) = (part(16) * 2.0 - 1.0, part(20) * 2.0 - 1.0);
            let lean = (dx * ax + dy * ay) * 0.9;
            let size = large * 0.5 * (0.25 + 0.75 * part(24) * part(24));
            let far = (dx * dx + dy * dy + lean * lean).sqrt() / size;
            let high = 1.0 - far * far;
            if high > best.0 {
                best = (high, h);
            }
        }
    }
    best
}

fn mud(u: f32, v: f32, s: u32) -> Sample {
    let (wu, wv) = p_warp(u, v, 6, 0.030, s);
    let lumps = p_fbm(wu, wv, 5, 5, 6, s.wrapping_add(47));
    let ruts = p_fbm(wu, wv, 2, 9, 4, s.wrapping_add(97));
    let grit = p_fbm(u, v, 90, 90, 2, s.wrapping_add(131));
    let (stone, own) = strewn(u, v, 26, 0.18, 0.8, s.wrapping_add(151));
    let land = clamp01((lumps * 0.65 + ruts * 0.35 - 0.24) * 1.9);
    // Water stands in what is low, and what is just above it shines.
    let pool = 1.0 - smoothstep(0.27, 0.33, land);
    let damp = 1.0 - smoothstep(0.30, 0.72, land);
    let mut albedo = mix3([0.128, 0.086, 0.052], [0.215, 0.155, 0.100], land * 0.6 + grit * 0.4);
    albedo = mix3(albedo, scale3(albedo, 0.42), damp);
    let is_stone = smoothstep(0.0, 0.15, stone) * (1.0 - pool);
    albedo = mix3(albedo, mix3([0.13, 0.115, 0.10], [0.27, 0.25, 0.22], (own & 0xff) as f32 / 255.0), is_stone);
    let high = lerp(land + 0.05 * grit + 0.10 * stone * (1.0 - pool), 0.30, pool);
    Sample { albedo: mix3(albedo, [0.040, 0.029, 0.018], pool * 0.8), height: clamp01(high), rough: lerp(lerp(0.86, 0.40, damp), 0.05, pool), metal: 0.0, emit: 0.0 }
}

fn dirt(u: f32, v: f32, s: u32) -> Sample {
    let (wu, wv) = p_warp(u, v, 7, 0.016, s);
    let land = p_fbm(wu, wv, 4, 4, 5, s.wrapping_add(53));
    let grit = p_fbm(u, v, 120, 120, 2, s.wrapping_add(131));
    let mut albedo = mix3([0.120, 0.080, 0.048], [0.250, 0.178, 0.114], clamp01(land * 1.25 - 0.12) * 0.65 + grit * 0.35);
    let mut high = 0.25 + 0.35 * land + 0.10 * grit;
    // Crumbs of itself, then a few stones.
    for (cells, share, lift, is_stone) in [(95, 0.55, 0.10, false), (52, 0.38, 0.14, false), (30, 0.16, 0.22, true), (13, 0.07, 0.34, true)] {
        let (round, own) = strewn(wu, wv, cells, share, 0.95, s.wrapping_add(cells as u32 * 7));
        if round <= 0.0 {
            continue;
        }
        let tone = (own & 0xff) as f32 / 255.0;
        let color = if is_stone { mix3([0.17, 0.155, 0.135], [0.36, 0.335, 0.30], tone) } else { scale3(albedo, lerp(0.72, 1.30, tone)) };
        albedo = mix3(albedo, scale3(color, lerp(0.7, 1.0, grit)), smoothstep(0.0, 0.2, round));
        high += lift * round.sqrt();
    }
    // Bits of straw and root.
    let straw = blades(u, v, 9, 1.0, 0.018, s.wrapping_add(191));
    if straw.high > 0.0 && straw.own > 0.55 {
        albedo = mix3([0.16, 0.115, 0.065], [0.36, 0.29, 0.17], straw.own);
        high += 0.10;
    }
    Sample { albedo, height: clamp01(high), rough: 0.93, metal: 0.0, emit: 0.0 }
}

fn snow(u: f32, v: f32, s: u32) -> Sample {
    // The wind draws it out into long low waves with a soft crust of grains.
    let (wu, wv) = p_warp(u, v, 3, 0.07, s);
    let (a, b) = (wu + wv, wv - wu);
    let drift = p_fbm(a, b, 1, 4, 3, s.wrapping_add(61));
    let crust = p_fbm(wu, wv, 14, 14, 3, s.wrapping_add(83));
    let grain = p_noise(u, v, 210, 210, s.wrapping_add(149));
    let shine = smoothstep(0.965, 1.0, hash01((u * 512.0) as i32, (v * 512.0) as i32, s.wrapping_add(271)));
    let high = clamp01(0.10 + drift * 0.66 + crust * 0.16 + grain * 0.05);
    let albedo = scale3(mix3([0.70, 0.76, 0.85], [0.90, 0.91, 0.925], clamp01(high * 1.1)), lerp(0.96, 1.02, grain));
    Sample { albedo, height: high, rough: lerp(0.78, 0.22, shine), metal: 0.0, emit: 0.0 }
}

fn concrete(u: f32, v: f32, s: u32) -> Sample {
    let (wu, wv) = p_warp(u, v, 5, 0.05, s);
    let cloud = p_fbm(wu, wv, 3, 3, 6, s.wrapping_add(11));
    // Water that ran down while it set left long faint stains.
    let run = p_fbm(wu, v, 16, 2, 3, s.wrapping_add(29));
    let sand = p_noise(u, v, 240, 240, s.wrapping_add(73)) * 0.6 + p_noise(u, v, 120, 120, s.wrapping_add(79)) * 0.4;
    // Bubbles of air that stayed at the mould: many tiny ones and a few as large as a pea.
    let (tiny, large) = (strewn(u, v, 74, 0.16, 0.7, s.wrapping_add(137)).0, strewn(u, v, 24, 0.12, 0.42, s.wrapping_add(139)).0);
    let hole = smoothstep(0.0, 0.5, tiny) * 0.6 + smoothstep(0.0, 0.4, large);
    // Large floors show the same picture many times, so nothing in it may catch the eye.
    let tone = clamp01((cloud - 0.5) * 0.65 + (run - 0.5) * 0.25 + 0.5);
    let albedo = scale3(mix3([0.300, 0.298, 0.288], [0.462, 0.456, 0.436], tone), lerp(0.93, 1.06, sand));
    Sample {
        albedo: mix3(albedo, [0.150, 0.148, 0.142], clamp01(hole) * 0.75),
        height: clamp01(0.62 + 0.10 * (cloud - 0.5) + 0.06 * (sand - 0.5) - 0.30 * hole.min(1.0)),
        rough: clamp01(0.76 + 0.12 * sand - 0.10 * tone),
        metal: 0.0,
        emit: 0.0,
    }
}

fn wool(u: f32, v: f32, s: u32) -> Sample {
    // Knitted: columns of stitches, each of two strands that lean to each other and vanish under the row below.
    const COLUMNS: f32 = 34.0;
    const ROWS: f32 = 44.0;
    let (wu, wv) = p_warp(u, v, 8, 0.004, s);
    let (x, y) = (wu * COLUMNS, wv * ROWS);
    let side = x - x.floor() - 0.5;
    let left = if side < 0.0 { -1.0 } else { 1.0 };
    let mut best = (0.0f32, 0.0f32, 0.0f32);
    for row in -1..=1 {
        let (dx, dy) = (side.abs() - 0.25, y - y.floor() - 0.5 - row as f32);
        // Across the strand and along it.
        let (across, along) = ((dx - dy * 0.24) / 0.27, (dy + dx * 0.24) / 0.98);
        let round = 1.0 - across * across - along * along;
        // Lower rows lie on top of higher ones.
        let high = round.max(0.0).sqrt() * (0.82 - 0.22 * along);
        if high > best.0 {
            best = (high, across, along + (y.floor() as i32 + row) as f32);
        }
    }
    let (high, across, along) = best;
    // The strand is twisted out of thin threads, and loose hairs stand off.
    let twist = ((along * 2.6 + across * 0.55 * left) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
    let hair = blades(u, v, 30, 1.0, 0.035, s.wrapping_add(79));
    let fluff = p_fbm(u, v, 90, 90, 2, s.wrapping_add(83));
    let light = lerp(0.30, 1.0, smoothstep(0.05, 0.75, high)) * lerp(0.86, 1.06, twist) * lerp(0.88, 1.1, fluff);
    let mut albedo = scale3([0.505, 0.490, 0.455], light);
    if hair.high > 0.72 {
        albedo = mix3(albedo, [0.56, 0.545, 0.51], 0.45);
    }
    Sample { albedo, height: clamp01(0.12 + 0.70 * high + 0.06 * twist + 0.08 * fluff), rough: 0.95, metal: 0.0, emit: 0.0 }
}

fn carpet(u: f32, v: f32, s: u32) -> Sample {
    // Cut pile: short thick threads that lean every way.
    let mut top = blades(u, v, 58, 0.8, 0.20, s.wrapping_add(113));
    top = over(top, blades(u, v, 66, 0.8, 0.19, s.wrapping_add(127)));
    for (i, cells) in [71, 75, 81, 86].into_iter().enumerate() {
        top = over(top, blades(u, v, cells, 0.8, 0.19, s.wrapping_add(139 + i as u32 * 31)));
    }
    let trodden = p_fbm(u, v, 4, 4, 4, s.wrapping_add(151));
    let tone = mix3([0.170, 0.122, 0.104], [0.285, 0.215, 0.185], top.own * 0.6 + trodden * 0.4);
    let light = lerp(0.60, 1.08, smoothstep(0.30, 0.92, top.high)) * lerp(0.86, 1.12, trodden);
    Sample { albedo: scale3(tone, light), height: clamp01(0.10 + 0.72 * top.high + 0.14 * trodden), rough: 0.96, metal: 0.0, emit: 0.0 }
}

fn grass(u: f32, v: f32, s: u32) -> Sample {
    let patch = p_fbm(u, v, 3, 3, 3, s);
    let mut top = blades(u, v, 13, 1.0, 0.062, s.wrapping_add(37));
    for (i, cells) in [14, 15, 16, 17, 18, 19, 20, 22, 24].into_iter().enumerate() {
        top = over(top, blades(u, v, cells, 1.0, 0.07, s.wrapping_add(89 + i as u32 * 53)));
    }
    let below = p_fbm(u, v, 40, 40, 2, s.wrapping_add(11));
    if top.high <= 0.0 {
        // Shade between them, with old leaves in it.
        let albedo = mix3([0.026, 0.046, 0.010], [0.066, 0.076, 0.024], below);
        return Sample { albedo, height: 0.05 + 0.15 * below, rough: 0.95, metal: 0.0, emit: 0.0 };
    }
    let lush = mix3([0.040, 0.092, 0.014], [0.120, 0.215, 0.036], top.own);
    // Few are dry, and more of them where all of it is.
    let is_dry = smoothstep(0.80 - 0.25 * patch, 1.0, hash01((top.own * 255.0) as i32, 7, s));
    let leaf = mix3(lush, [0.265, 0.225, 0.085], is_dry * 0.8);
    let light = lerp(0.40, 1.25, smoothstep(0.35, 0.95, top.high)) * lerp(0.8, 1.15, top.along) * lerp(0.85, 1.12, patch);
    Sample { albedo: scale3(leaf, light), height: clamp01(top.high), rough: 0.72, metal: 0.0, emit: 0.0 }
}

fn moss(u: f32, v: f32, s: u32) -> Sample {
    let mound = p_fbm(u, v, 5, 5, 3, s);
    let (wu, wv) = p_warp(u, v, 9, 0.02, s.wrapping_add(5));
    let clump = p_worley(wu, wv, 11, 11, 0.95, s.wrapping_add(73));
    let round = clamp01(1.0 - clump.f1 * clump.f1 * 1.5);
    // Little stems with leaves all around them.
    let mut top = blades(u, v, 62, 0.75, 0.16, s.wrapping_add(163));
    top = over(top, blades(u, v, 71, 0.75, 0.15, s.wrapping_add(211)));
    top = over(top, blades(u, v, 83, 0.8, 0.15, s.wrapping_add(307)));
    let high = clamp01(0.10 + 0.34 * round + 0.22 * mound + 0.34 * top.high);
    let own = (clump.id & 0xff) as f32 / 255.0;
    let tone = mix3([0.105, 0.170, 0.022], [0.190, 0.215, 0.030], own * 0.6 + mound * 0.4);
    let light = lerp(0.22, 1.05, smoothstep(0.15, 0.85, high)) * lerp(0.75, 1.2, top.along);
    let brown = smoothstep(0.72, 0.9, p_fbm(u, v, 7, 7, 3, s.wrapping_add(239)));
    Sample { albedo: scale3(mix3(tone, [0.16, 0.11, 0.04], brown * 0.7), light), height: high, rough: 0.95, metal: 0.0, emit: 0.0 }
}

fn granite(u: f32, v: f32, s: u32) -> Sample {
    // Crystals that grew into each other have no straight sides.
    let (wu, wv) = p_warp(u, v, 110, 0.0045, s);
    let large = p_worley(wu, wv, 62, 62, 1.0, s.wrapping_add(41));
    let small = p_worley(wu, wv, 118, 118, 1.0, s.wrapping_add(97));
    let part = |id: u32, shift: u32| ((id >> shift) & 0xff) as f32 / 255.0;
    let (kind, tone) = (part(large.id, 3), part(large.id, 13));
    let cloud = p_fbm(u, v, 4, 4, 4, s.wrapping_add(7));
    // Feldspar, white to a little pink, and quartz, which is grey and clearer.
    let mut albedo = if kind < 0.62 {
        mix3([0.50, 0.47, 0.44], [0.66, 0.62, 0.58], tone)
    } else {
        mix3([0.24, 0.24, 0.25], [0.38, 0.38, 0.385], tone)
    };
    let (mut rough, mut high) = (if kind < 0.62 { 0.52 } else { 0.30 }, 0.55 + 0.12 * (tone - 0.5));
    // Mica in small black flakes that keep together.
    if part(small.id, 5) < 0.15 + 0.12 * smoothstep(0.40, 0.75, cloud) {
        albedo = mix3([0.022, 0.022, 0.024], [0.075, 0.070, 0.066], part(small.id, 15));
        (rough, high) = (0.34, 0.47);
    }
    let grain = p_noise(u, v, 230, 230, s.wrapping_add(19));
    let light = lerp(0.88, 1.08, grain) * lerp(0.92, 1.06, cloud);
    Sample { albedo: scale3(albedo, light), height: clamp01(high + 0.05 * grain), rough, metal: 0.0, emit: 0.0 }
}

fn marble(u: f32, v: f32, s: u32) -> Sample {
    // Everything in it was drawn out the same way. Whole sums of `u` and `v` still repeat with the picture.
    let (wu, wv) = p_warp(u, v, 3, 0.10, s);
    let (wu, wv) = p_warp(wu, wv, 13, 0.012, s.wrapping_add(59));
    let (a, b) = (wu + wv, wv - wu);
    let cloud = p_fbm(a, b, 1, 4, 5, s.wrapping_add(211));
    let strong = smoothstep(0.40, 0.72, p_fbm(u, v, 3, 3, 3, s.wrapping_add(17)));
    let weak = smoothstep(0.35, 0.75, p_fbm(u, v, 5, 5, 2, s.wrapping_add(23)));
    let main = veins(a, b, 1, 2, 5, 0.035, s.wrapping_add(163)) * lerp(0.15, 1.0, strong);
    let halo = veins(a, b, 1, 2, 5, 0.30, s.wrapping_add(163));
    let fine = veins(a, b, 2, 5, 5, 0.030, s.wrapping_add(307)) * weak;
    let mut albedo = mix3([0.62, 0.63, 0.645], [0.82, 0.815, 0.80], smoothstep(0.25, 0.72, cloud));
    albedo = mix3(albedo, [0.47, 0.485, 0.51], halo * halo * 0.55 * lerp(0.3, 1.0, strong));
    albedo = mix3(albedo, [0.25, 0.26, 0.285], clamp01(main * 0.75 + fine * 0.38));
    // It was cut and polished, so only its shine tells veins by touch.
    Sample { albedo, height: clamp01(0.6 - main * 0.05), rough: lerp(0.12, 0.26, clamp01(main + fine * 0.5)), metal: 0.0, emit: 0.0 }
}

fn slate(u: f32, v: f32, s: u32) -> Sample {
    // It splits into thin sheets, and each broke off along a ragged line.
    let (wu, wv) = p_warp(u, v, 5, 0.035, s);
    let field = p_fbm(wu, wv, 2, 3, 6, s.wrapping_add(19)) * 9.0;
    let sheet = field.floor();
    let step = smoothstep(0.0, 0.10, field - sheet);
    let own = hash01(sheet as i32, 3, s.wrapping_add(29));
    let before = hash01(sheet as i32 - 1, 3, s.wrapping_add(29));
    let grain = p_fbm(u, v, 24, 110, 2, s.wrapping_add(167));
    let wave = p_fbm(wu, wv, 6, 14, 3, s.wrapping_add(89));
    let high = clamp01((sheet + step) / 9.0 * 0.62 + 0.16 * wave + 0.10 * grain + 0.04);
    let mut albedo = mix3([0.070, 0.080, 0.095], [0.150, 0.162, 0.178], lerp(before, own, step) * 0.55 + wave * 0.45);
    // Iron in it rusts here and there.
    let rust = smoothstep(0.60, 0.82, p_fbm(wu, wv, 4, 4, 4, s.wrapping_add(311)));
    albedo = mix3(albedo, [0.170, 0.110, 0.066], rust * 0.55);
    Sample { albedo: scale3(albedo, lerp(0.82, 1.14, grain)), height: high, rough: clamp01(0.46 + 0.22 * grain + 0.15 * rust), metal: 0.0, emit: 0.0 }
}

fn ice(u: f32, v: f32, s: u32) -> Sample {
    let (wu, wv) = p_warp(u, v, 7, 0.030, s);
    let (wu, wv) = p_warp(wu, wv, 40, 0.0035, s.wrapping_add(3));
    // Few long cracks, and finer ones that end somewhere.
    let (large, small) = (p_worley(wu, wv, 3, 3, 1.0, s.wrapping_add(19)), p_worley(wu, wv, 9, 9, 1.0, s.wrapping_add(67)));
    let ends = smoothstep(0.45, 0.68, p_fbm(u, v, 5, 5, 3, s.wrapping_add(43)));
    let crack = (1.0 - smoothstep(0.0, 0.028, large.edge)).max((1.0 - smoothstep(0.0, 0.035, small.edge)) * ends * 0.7);
    // Each is a wall that goes down, which one sees as a pale veil on one side of it.
    let veil = (1.0 - smoothstep(0.0, 0.30, large.edge)) * smoothstep(-0.1, 0.5, large.dx) * 0.45;
    let frost = p_fbm(wu, wv, 4, 4, 6, s.wrapping_add(149));
    let bubble = p_worley(u, v, 58, 58, 1.0, s.wrapping_add(223));
    let air = (1.0 - smoothstep(0.06, 0.16, bubble.f1)) * smoothstep(0.52, 0.72, frost);
    let white = clamp01(smoothstep(0.42, 0.85, frost) * 0.55 + veil + air * 0.6);
    let deep = mix3([0.055, 0.215, 0.330], [0.160, 0.400, 0.510], p_fbm(u, v, 3, 3, 3, s.wrapping_add(5)));
    let albedo = mix3(mix3(deep, [0.62, 0.76, 0.82], white), [0.86, 0.91, 0.94], crack * 0.85);
    Sample { albedo, height: clamp01(0.75 + 0.06 * frost - crack * 0.10), rough: clamp01(0.05 + 0.20 * white + 0.35 * crack), metal: 0.0, emit: 0.0 }
}

pub fn eval(kind: MatKind, u: f32, v: f32, p: &MaterialParams) -> Sample {
    let s = p.seed.wrapping_mul(257).wrapping_add(31);
    match kind {
        MatKind::Moss => moss(u, v, s),
        MatKind::Granite => granite(u, v, s),
        MatKind::Marble => marble(u, v, s),
        MatKind::Slate => slate(u, v, s),
        MatKind::Ice => ice(u, v, s),
        MatKind::Mud => mud(u, v, s),
        MatKind::Dirt => dirt(u, v, s),
        MatKind::Snow => snow(u, v, s),
        MatKind::Concrete => concrete(u, v, s),
        MatKind::Wool => wool(u, v, s),
        MatKind::Carpet => carpet(u, v, s),
        _ => grass(u, v, s),
    }
}

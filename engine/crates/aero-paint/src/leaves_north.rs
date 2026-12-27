//! Leaves of the forests: oak, birch, pine, spruce, palm, hazel, fern and juniper, which share one picture.
use crate::leaves::{Rng, SlotCanvas};
use aero_math::{atan2, cos, sin};

const UP: f32 = std::f32::consts::FRAC_PI_2;
const BARK: [f32; 3] = [0.15, 0.10, 0.065];

pub(crate) fn paint(slot: usize, c: &mut SlotCanvas, rng: &mut Rng) {
    match slot {
        0 => oak(c, rng),
        1 => birch(c, rng),
        2 => pine(c, rng),
        3 => spruce(c, rng),
        4 => palm(c, rng),
        5 => hazel(c, rng),
        6 => fern(c, rng),
        _ => juniper(c, rng),
    }
}

fn shade(color: [f32; 3], by: f32) -> [f32; 3] {
    color.map(|v| v * by)
}

fn between(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t)
}

/// A twig with needles all around it, old and dark at its foot, young and light at its end.
struct Brush {
    from: [f32; 2],
    way: f32,
    long: f32,
    needle: f32,
    old: [f32; 3],
    young: [f32; 3],
}

fn brush(c: &mut SlotCanvas, rng: &mut Rng, b: &Brush) {
    let [x0, y0] = b.from;
    let (dx, dy) = (cos(b.way) * b.long, sin(b.way) * b.long);
    c.twig(x0, y0, x0 + dx, y0 + dy, 0.0030, 0.0018, BARK, 0.5);
    let light = rng.r(0.55, 1.45);
    let count = (b.long / 0.0052).ceil() as usize;
    for n in 0..count {
        let t = (n as f32 + rng.f()) / count as f32;
        for side in [-1.0f32, 1.0] {
            let a = b.way + side * rng.r(0.45, 1.05) * (1.0 - 0.35 * t);
            let long = b.needle * rng.r(0.75, 1.2) * (1.0 - 0.45 * t * t);
            let color = shade(between(b.old, b.young, t * t), light * rng.r(0.55, 1.45));
            let (x, y) = (x0 + dx * t, y0 + dy * t);
            c.twig(x, y, x + cos(a) * long, y + sin(a) * long, 0.0024, 0.0013, color, 0.5 + 0.45 * t);
        }
    }
}

/// A whole branch from above: a rib, long twigs on both sides, and short ones close to those.
fn spruce(c: &mut SlotCanvas, rng: &mut Rng) {
    let (old, young) = ([0.022, 0.050, 0.015], [0.062, 0.112, 0.028]);
    c.twig(0.5, 0.0, 0.5, 0.95, 0.0085, 0.002, BARK, 0.45);
    let twigs = 34;
    for n in 0..twigs {
        let t = n as f32 / (twigs - 1) as f32;
        let side = if n % 2 == 0 { 1.0 } else { -1.0 };
        let y0 = 0.03 + 0.84 * t + rng.r(-0.012, 0.012);
        // Widest after a third of it.
        let reach = 0.62 * aero_math::powf((t + 0.16).min(1.0), 0.35) * (1.0 - 0.80 * aero_math::powf(t, 1.35)) * rng.r(0.66, 1.08);
        let way = UP - side * (1.10 - 0.45 * t + rng.r(-0.16, 0.16));
        let reach = reach.min(0.47 / cos(way).abs().max(0.3));
        brush(c, rng, &Brush { from: [0.5, y0], way, long: reach, needle: 0.022, old, young });
        let subs = (reach / 0.030) as usize;
        for k in 1..subs {
            let at = (k as f32 + rng.r(-0.35, 0.35)) / subs as f32;
            let turn = if k % 2 == 0 { rng.r(0.35, 0.68) } else { -rng.r(0.35, 0.68) };
            let from = [0.5 + cos(way) * reach * at, y0 + sin(way) * reach * at];
            let long = 0.105 * (1.0 - 0.60 * at) * rng.r(0.45, 1.2);
            brush(c, rng, &Brush { from, way: way + turn, long, needle: 0.019, old, young });
        }
    }
    brush(c, rng, &Brush { from: [0.5, 0.10], way: UP, long: 0.86, needle: 0.023, old, young });
}

/// Twigs that end in thick brushes of long needles.
fn pine(c: &mut SlotCanvas, rng: &mut Rng) {
    let (old, young) = ([0.030, 0.062, 0.020], [0.088, 0.138, 0.040]);
    c.twig(0.5, 0.0, 0.5, 0.62, 0.012, 0.005, [0.24, 0.13, 0.07], 0.45);
    let ends = [
        (0.06, -0.95, 0.24), (0.10, 0.95, 0.26), (0.20, -0.80, 0.34), (0.24, 0.84, 0.34), (0.36, -0.62, 0.36), (0.38, 0.60, 0.36),
        (0.48, -0.34, 0.34), (0.50, 0.32, 0.34), (0.52, 0.0, 0.32), (0.30, -0.25, 0.26), (0.28, 0.28, 0.26),
    ];
    for (y0, turn, long) in ends {
        let way = UP - turn + rng.r(-0.08, 0.08);
        let (x1, y1) = (0.5 + cos(way) * long, y0 + sin(way) * long);
        c.twig(0.5, y0, x1, y1, 0.0065, 0.0040, [0.22, 0.125, 0.07], 0.55);
        let light = rng.r(0.8, 1.15);
        // The needles of the last years sit on the outer half and look forwards.
        for n in 0..135 {
            let t = 0.42 + 0.58 * (n as f32 / 134.0);
            let side = if n % 2 == 0 { 1.0 } else { -1.0 };
            let a = way + side * rng.r(0.05, 1.25) * (1.15 - 0.55 * t);
            let needle = rng.r(0.075, 0.125);
            let (x, y) = (0.5 + (x1 - 0.5) * t, y0 + (y1 - y0) * t);
            let color = shade(between(old, young, rng.r(0.0, 0.5) + 0.5 * t), light * rng.r(0.45, 1.5));
            c.twig(x, y, x + cos(a) * needle, y + sin(a) * needle, 0.0026, 0.0014, color, 0.45 + 0.5 * t);
        }
    }
}

/// How a twig with leaves is made.
struct Leafy {
    old: [f32; 3],
    young: [f32; 3],
    long: [f32; 2],
    /// Its width for its length.
    wide: f32,
    lobes: f32,
    teeth: f32,
    /// Metres of the picture from one leaf to the next.
    step: f32,
}

/// Leaves on both sides of a line, each held by its foot.
fn leaves_on(c: &mut SlotCanvas, rng: &mut Rng, line: [f32; 4], from: f32, l: &Leafy) {
    let [x0, y0, x1, y1] = line;
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (way, long) = (atan2(dy, dx), (dx * dx + dy * dy).sqrt());
    let count = (long * (1.0 - from) / l.step).ceil().max(1.0) as usize;
    for n in 0..=count {
        let t = from + (1.0 - from) * n as f32 / count as f32;
        let side = if n % 2 == 0 { 1.0 } else { -1.0 };
        let a = if n == count { way } else { way + side * rng.r(0.45, 1.15) };
        let size = rng.r(l.long[0], l.long[1]);
        let light = rng.r(0.68, 1.25);
        let warm = rng.f() * rng.f() * 0.5;
        let (old, young) = (between(l.old, l.young, warm), between(l.young, [l.young[0] * 1.35, l.young[1] * 1.1, l.young[2]], warm));
        c.leaf(x0 + dx * t, y0 + dy * t, a, size, size * l.wide * rng.r(0.85, 1.12), l.lobes, l.teeth, shade(old, light), shade(young, light), 0.45 + 0.35 * t, 0.88);
    }
}

/// A bough that forks: `forks` says where on it, how far to the side and how long.
fn bough(c: &mut SlotCanvas, rng: &mut Rng, thick: f32, forks: usize, rise: f32, l: &Leafy) {
    let bark = [0.17, 0.12, 0.08];
    c.twig(0.5, 0.0, 0.5, 0.86, thick, 0.003, bark, 0.5);
    for n in 0..forks {
        let t = n as f32 / (forks - 1) as f32;
        let side = if n % 2 == 0 { 1.0 } else { -1.0 };
        let y0 = 0.09 + 0.59 * t;
        let long = (0.41 - 0.14 * t) * rng.r(0.88, 1.04);
        let way = UP - side * (1.15 - rise * t + rng.r(-0.1, 0.1));
        let (x1, y1) = (0.5 + cos(way) * long, (y0 + sin(way) * long).min(0.95));
        c.twig(0.5, y0, x1, y1, thick * 0.48, 0.0022, bark, 0.55);
        for k in 1..4 {
            let at = 0.22 * k as f32 + rng.r(0.0, 0.06);
            let turn = way + if (k + n) % 2 == 0 { 0.75 } else { -0.75 };
            let far = long * (0.46 - 0.09 * k as f32);
            let (x, y) = (0.5 + (x1 - 0.5) * at, y0 + (y1 - y0) * at);
            let end = [x, y, x + cos(turn) * far, y + sin(turn) * far];
            c.twig(end[0], end[1], end[2], end[3], thick * 0.28, 0.0018, bark, 0.6);
            leaves_on(c, rng, end, 0.25, l);
        }
        leaves_on(c, rng, [0.5, y0, x1, y1], 0.30, l);
    }
    leaves_on(c, rng, [0.5, 0.45, 0.5, 0.88], 0.0, l);
}

fn oak(c: &mut SlotCanvas, rng: &mut Rng) {
    let l = Leafy { old: [0.040, 0.088, 0.016], young: [0.088, 0.155, 0.028], long: [0.080, 0.115], wide: 0.50, lobes: 3.5, teeth: 0.0, step: 0.036 };
    bough(c, rng, 0.010, 9, 0.55, &l);
}

fn birch(c: &mut SlotCanvas, rng: &mut Rng) {
    let l = Leafy { old: [0.060, 0.115, 0.020], young: [0.125, 0.195, 0.034], long: [0.050, 0.075], wide: 0.72, lobes: 0.0, teeth: 0.16, step: 0.034 };
    bough(c, rng, 0.0065, 11, 0.70, &l);
}

fn hazel(c: &mut SlotCanvas, rng: &mut Rng) {
    let l = Leafy { old: [0.045, 0.098, 0.018], young: [0.095, 0.165, 0.030], long: [0.062, 0.090], wide: 0.76, lobes: 0.0, teeth: 0.12, step: 0.037 };
    bough(c, rng, 0.0085, 8, 0.50, &l);
}

/// Low and prickly: short brushes close together that all look forwards.
fn juniper(c: &mut SlotCanvas, rng: &mut Rng) {
    let (old, young) = ([0.045, 0.075, 0.045], [0.120, 0.165, 0.100]);
    c.twig(0.5, 0.0, 0.5, 0.80, 0.009, 0.003, BARK, 0.45);
    for n in 0..18 {
        let t = n as f32 / 17.0;
        let side = if n % 2 == 0 { 1.0 } else { -1.0 };
        let y0 = 0.04 + 0.66 * t;
        let long = (0.45 - 0.22 * t) * rng.r(0.8, 1.05);
        let way = UP - side * (0.92 - 0.45 * t + rng.r(-0.12, 0.12));
        brush(c, rng, &Brush { from: [0.5, y0], way, long, needle: 0.026, old, young });
        for k in 1..7 {
            let at = 0.12 * k as f32 + 0.08;
            let turn = way + if k % 2 == 0 { 0.55 } else { -0.55 };
            let from = [0.5 + cos(way) * long * at, y0 + sin(way) * long * at];
            let long = 0.13 * (1.15 - at) * rng.r(0.8, 1.2);
            brush(c, rng, &Brush { from, way: turn, long, needle: 0.024, old, young });
        }
    }
    brush(c, rng, &Brush { from: [0.5, 0.3], way: UP, long: 0.62, needle: 0.026, old, young });
}

fn palm(c: &mut SlotCanvas, rng: &mut Rng) {
    // Clean arched tropical palm frond with slim, long symmetric leaflets (no jagged stubs).
    c.twig(0.50, 0.04, 0.50, 0.95, 0.010, 0.0022, [0.24, 0.32, 0.12], 0.58);
    for n in 0..36 {
        let t = 0.05 + n as f32 / 35.0 * 0.88;
        let leaflet = 0.42 * sin((t * 0.88 + 0.10).min(1.0) * std::f32::consts::PI) * (1.10 - 0.32 * t);
        for side in [-1.0f32, 1.0] {
            let ang = UP - side * (0.94 - t * 0.28) + rng.r(-0.02, 0.02);
            c.leaf(0.50, t, ang, leaflet, 0.018, 0.0, 0.0, [0.082, 0.235, 0.054], [0.205, 0.40, 0.104], 0.68 + 0.25 * t, 0.62);
        }
    }
}

/// A frond whose leaflets are small fronds themselves.
fn fern(c: &mut SlotCanvas, rng: &mut Rng) {
    c.twig(0.5, 0.0, 0.5, 0.97, 0.0075, 0.002, [0.16, 0.17, 0.06], 0.6);
    for n in 0..25 {
        let t = n as f32 / 24.0;
        let y0 = 0.09 + 0.86 * t;
        let reach = 0.455 * aero_math::powf((t + 0.10).min(1.0), 0.40) * (1.0 - 0.93 * aero_math::powf(t, 1.6));
        for side in [-1.0f32, 1.0] {
            let way = UP - side * (1.28 - 0.42 * t) + rng.r(-0.05, 0.05);
            let long = reach * rng.r(0.92, 1.03);
            let light = rng.r(0.8, 1.18);
            let (old, young) = (shade([0.060, 0.115, 0.028], light), shade([0.125, 0.205, 0.050], light));
            c.twig(0.5, y0, 0.5 + cos(way) * long, y0 + sin(way) * long, 0.0024, 0.0012, [0.13, 0.17, 0.06], 0.6);
            let count = (long / 0.0145) as usize;
            for k in 0..count {
                let at = (k as f32 + 0.7) / count.max(1) as f32;
                for s in [-1.0f32, 1.0] {
                    let size = 0.036 * (1.0 - 0.75 * at) * (1.0 - 0.3 * t) + 0.006;
                    c.leaf(0.5 + cos(way) * long * at, y0 + sin(way) * long * at, way + s * 1.12, size, size * 0.52, 0.0, 0.0, old, young, 0.55 + 0.35 * at, 0.88);
                }
            }
        }
    }
}

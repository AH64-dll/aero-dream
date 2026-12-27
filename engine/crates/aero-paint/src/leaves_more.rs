//! Leaves of the warm south: live oaks with their hanging moss, cypresses, palms, reeds and flowers.
use crate::leaves::{Rng, SlotCanvas};
use aero_math::{atan2, cos, sin, TAU};

const UP: f32 = std::f32::consts::FRAC_PI_2;

pub(crate) fn paint(slot: usize, c: &mut SlotCanvas, rng: &mut Rng) {
    match slot {
        8 => live_oak(c, rng),
        9 => moss(c, rng),
        10 => cypress(c, rng),
        11 => coconut(c, rng),
        12 => fan(c, rng),
        13 => reed(c, rng),
        14 => broad(c, rng),
        15 => flowers(c, rng),
        16 => grass(c, rng),
        _ => ivy(c, rng),
    }
}

fn shade(color: [f32; 3], by: f32) -> [f32; 3] {
    color.map(|v| v * by)
}

/// A twig that forks, with small narrow leaves that stand close together.
fn live_oak(c: &mut SlotCanvas, rng: &mut Rng) {
    let bark = [0.17, 0.13, 0.09];
    c.twig(0.5, 0.02, 0.5, 0.62, 0.011, 0.004, bark, 0.5);
    let mut ends = vec![(0.5, 0.28, 0.5, 0.94)];
    for (y, side, reach, rise) in [
        (0.12, -1.0, 0.36, 0.10), (0.16, 1.0, 0.38, 0.14), (0.26, -1.0, 0.42, 0.22), (0.32, 1.0, 0.42, 0.24),
        (0.42, -1.0, 0.36, 0.32), (0.46, 1.0, 0.36, 0.32), (0.56, -1.0, 0.22, 0.36), (0.58, 1.0, 0.22, 0.34),
    ] {
        ends.push((0.5, y, 0.5 + side * reach * rng.r(0.85, 1.08), y + rise * rng.r(0.8, 1.2)));
    }
    for (x0, y0, x1, y1) in ends {
        c.twig(x0, y0, x1, y1, 0.0055, 0.002, bark, 0.6);
        let way = atan2(y1 - y0, x1 - x0);
        for k in 0..30 {
            let t = 0.10 + k as f32 * 0.031;
            let side = if k % 2 == 0 { 1.0 } else { -1.0 };
            let (x, y) = (x0 + (x1 - x0) * t + rng.r(-0.012, 0.012), y0 + (y1 - y0) * t + rng.r(-0.012, 0.012));
            let light = rng.r(0.62, 1.30);
            let olive = rng.r(0.0, 1.0);
            let base = [0.075 + 0.03 * olive, 0.165 + 0.02 * olive, 0.035];
            let tip = [0.17 + 0.07 * olive, 0.31 + 0.02 * olive, 0.055];
            c.leaf(x, y, way + side * rng.r(0.5, 1.3), rng.r(0.052, 0.082), rng.r(0.019, 0.028), 0.0, 0.0, shade(base, light), shade(tip, light), 0.5 + 0.4 * t, 0.5);
        }
    }
}

/// Four curtains of grey threads next to each other. They are tied at the lower edge and hang towards the upper one.
fn moss(c: &mut SlotCanvas, rng: &mut Rng) {
    for column in 0..4 {
        let middle = 0.125 + column as f32 * 0.25;
        let longest = rng.r(0.80, 0.97);
        for thread in 0..46 {
            // Those in the middle are the longest.
            let off = rng.r(-1.0, 1.0);
            let end = longest * (1.0 - 0.70 * off.abs()) * rng.r(0.40, 1.0);
            let (mut x, mut y) = (middle + off * 0.100, 0.0);
            let lean = rng.r(-0.25, 0.25) - off * 0.30;
            let (turn, pace) = (rng.r(0.0, TAU), rng.r(16.0, 34.0));
            let light = rng.r(0.55, 1.35);
            let green = rng.r(0.0, 1.0);
            let color = shade([0.330 - 0.06 * green, 0.350, 0.225 - 0.05 * green], light);
            let steps = 22;
            for k in 0..steps {
                let t = k as f32 / steps as f32;
                let ny = y + end / steps as f32;
                let nx = (x + (lean * 0.09 + 0.10 * sin(turn + ny * pace)) * end / steps as f32 * 1.6).clamp(middle - 0.112, middle + 0.112);
                c.twig(x, y, nx, ny, 0.0032 * (1.0 - 0.5 * t), 0.0029 * (1.0 - 0.5 * t), color, 0.55 + 0.4 * t);
                if thread % 2 == 0 {
                    let a = rng.r(0.3, 1.1) * if k % 2 == 0 { 1.0 } else { -1.0 };
                    let long = rng.r(0.012, 0.028);
                    c.twig(nx, ny, (nx + sin(a) * long).clamp(middle - 0.118, middle + 0.118), ny + cos(a) * long, 0.0024, 0.0012, shade(color, 1.12), 0.8);
                }
                (x, y) = (nx, ny);
            }
        }
    }
}

/// Soft sprays like feathers.
fn cypress(c: &mut SlotCanvas, rng: &mut Rng) {
    let bark = [0.22, 0.15, 0.10];
    c.twig(0.5, 0.02, 0.5, 0.92, 0.008, 0.002, bark, 0.5);
    for k in 0..15 {
        let y0 = 0.07 + k as f32 * 0.057;
        let side = if k % 2 == 0 { 1.0 } else { -1.0 };
        let reach = (0.43 - 0.022 * k as f32) * rng.r(0.85, 1.1);
        let (x1, y1) = (0.5 + side * reach, y0 + reach * rng.r(0.25, 0.5));
        c.twig(0.5, y0, x1, y1, 0.0036, 0.0015, bark, 0.6);
        let way = atan2(y1 - y0, x1 - 0.5);
        for n in 0..36 {
            let t = 0.06 + n as f32 * 0.027;
            let light = rng.r(0.7, 1.3);
            for s in [-1.0f32, 1.0] {
                let a = way + s * rng.r(0.7, 1.15);
                let long = 0.052 * (1.0 - 0.45 * t) * rng.r(0.7, 1.15);
                let (x, y) = (0.5 + (x1 - 0.5) * t, y0 + (y1 - y0) * t);
                c.twig(x, y, x + cos(a) * long, y + sin(a) * long, 0.0030, 0.0014, shade([0.12, 0.25, 0.055], light), 0.55 + 0.4 * t);
            }
        }
    }
}

/// One whole leaf: a rib from below to above, and narrow leaflets close together on both sides.
fn coconut(c: &mut SlotCanvas, rng: &mut Rng) {
    for n in 0..48 {
        let t = 0.05 + n as f32 * 0.0189;
        let reach = 0.47 * (0.32 + 0.68 * sin((t * 1.02).min(1.0) * std::f32::consts::PI * 0.86 + 0.32)).min(1.0);
        for side in [-1.0f32, 1.0] {
            // The tip is narrow, and leaflets there look forwards.
            let ang = UP - side * (1.22 - t * 0.72) + rng.r(-0.05, 0.05);
            let light = rng.r(0.72, 1.22);
            let dry = if rng.f() > 0.93 { 0.6 } else { 0.0 };
            let base = [0.11 + 0.18 * dry, 0.235, 0.040];
            let tip = [0.25 + 0.20 * dry, 0.42, 0.075];
            c.leaf(0.5, t, ang, reach * rng.r(0.90, 1.0), 0.0150, 0.0, 0.0, shade(base, light), shade(tip, light), 0.55 + 0.3 * t, 0.38);
        }
    }
    c.twig(0.5, 0.0, 0.5, 0.97, 0.013, 0.003, [0.36, 0.38, 0.12], 0.8);
}

/// A leaf like a hand: a stalk, and blades from its end in all directions but down.
fn fan(c: &mut SlotCanvas, rng: &mut Rng) {
    let (x, y) = (0.5, 0.40);
    for n in 0..36 {
        let t = n as f32 / 35.0;
        let ang = -0.62 + t * (std::f32::consts::PI + 1.24);
        let reach = (0.46 + 0.08 * sin(t * std::f32::consts::PI)) * rng.r(0.90, 1.0);
        let reach = reach.min(0.47 / cos(ang).abs().max(0.80));
        let light = rng.r(0.70, 1.20);
        c.leaf(x, y, ang, reach, 0.046, 0.0, 0.0, shade([0.090, 0.21, 0.045], light), shade([0.22, 0.38, 0.080], light), 0.62, 0.40);
        // A fold runs along each blade.
        c.twig(x, y, x + cos(ang) * reach * 0.86, y + sin(ang) * reach * 0.86, 0.0022, 0.0012, shade([0.26, 0.40, 0.11], light), 0.9);
    }
    c.twig(0.5, 0.0, x, y + 0.02, 0.011, 0.009, [0.26, 0.33, 0.10], 0.8);
}

/// Long narrow blades side by side from below, a few with brown heads.
fn reed(c: &mut SlotCanvas, rng: &mut Rng) {
    for n in 0..34 {
        let x = 0.12 + 0.76 * (n as f32 + rng.f()) / 34.0;
        let high = rng.r(0.55, 0.97);
        let lean = rng.r(-0.14, 0.14);
        let light = rng.r(0.65, 1.25);
        let dry = rng.f() * rng.f();
        let color = shade([0.13 + 0.17 * dry, 0.26 + 0.02 * dry, 0.050 + 0.03 * dry], light);
        let (mut px, mut py) = (x, 0.0);
        for k in 1..=10 {
            let t = k as f32 / 10.0;
            let (nx, ny) = ((x + lean * t * t).clamp(0.02, 0.98), high * t);
            c.twig(px, py, nx, ny, 0.0066 * (1.08 - t), 0.0066 * (1.02 - t), color, 0.45 + 0.5 * t);
            (px, py) = (nx, ny);
        }
        if n % 9 == 4 {
            let top = (x - lean * 0.4).clamp(0.05, 0.95);
            c.twig(x, 0.0, top, high * 0.92, 0.0030, 0.0026, [0.24, 0.28, 0.09], 0.8);
            c.twig(top, high * 0.74, top, high * 0.90, 0.0125, 0.0115, [0.13, 0.060, 0.025], 0.9);
        }
    }
}

/// One large leaf with a clear rib.
fn broad(c: &mut SlotCanvas, rng: &mut Rng) {
    c.twig(0.5, 0.0, 0.5, 0.14, 0.012, 0.010, [0.22, 0.32, 0.09], 0.8);
    c.leaf(0.5, 0.10, UP, 0.87, 0.60, 0.0, 0.05, [0.065, 0.19, 0.035], [0.16, 0.36, 0.060], 0.66, 0.34);
    for n in 0..11 {
        let t = 0.18 + n as f32 * 0.066;
        let reach = 0.27 * sin((t - 0.08) * 3.3).max(0.1);
        for side in [-1.0f32, 1.0] {
            let up = rng.r(0.06, 0.09);
            c.twig(0.5, t, 0.5 + side * reach, t + up, 0.0026, 0.0010, [0.21, 0.40, 0.10], 0.95);
        }
    }
    c.twig(0.5, 0.10, 0.5, 0.93, 0.0085, 0.002, [0.27, 0.43, 0.13], 0.95);
}

/// A leafy branch with five-petalled flowers. They are white, so the material's colour is theirs and leaves are dark.
fn flowers(c: &mut SlotCanvas, rng: &mut Rng) {
    for _ in 0..70 {
        let (a, r) = (rng.r(0.0, TAU), rng.r(0.02, 0.36));
        let light = rng.r(0.7, 1.25);
        c.leaf(0.5 + cos(a) * r, 0.5 + sin(a) * r, a + rng.r(-0.8, 0.8), rng.r(0.08, 0.13), rng.r(0.045, 0.07), 0.0, 0.10, shade([0.06, 0.17, 0.035], light), shade([0.14, 0.32, 0.06], light), 0.6, 0.45);
    }
    for (x, y) in [(0.30, 0.34), (0.66, 0.28), (0.48, 0.58), (0.24, 0.70), (0.75, 0.66)] {
        let turn = rng.r(0.0, TAU);
        for petal in 0..5 {
            let a = turn + petal as f32 * TAU / 5.0;
            let light = rng.r(0.86, 1.08);
            c.leaf(x, y, a, rng.r(0.095, 0.115), 0.098, 0.0, 0.05, shade([0.62, 0.035, 0.10], light), shade([0.88, 0.14, 0.26], light), 0.85, 0.5);
        }
        c.twig(x, y, x + 0.035, y + 0.035, 0.0065, 0.0055, [0.92, 0.66, 0.12], 1.0);
    }
}

fn grass(c: &mut SlotCanvas, rng: &mut Rng) {
    for n in 0..64 {
        let x = 0.5 + 0.34 * (n as f32 / 32.0 - 1.0) + rng.r(-0.02, 0.02);
        let high = rng.r(0.35, 0.96);
        let lean = (x - 0.5) * rng.r(0.0, 0.9) + rng.r(-0.14, 0.14);
        let light = rng.r(0.62, 1.30);
        let color = shade([0.13 + 0.05 * rng.f(), 0.27, 0.050], light);
        let (mut px, mut py) = (x, 0.0);
        for k in 1..=9 {
            let t = k as f32 / 9.0;
            let (nx, ny) = ((x + lean * t * t).clamp(0.02, 0.98), high * (t - 0.12 * t * t));
            c.twig(px, py, nx, ny, 0.0052 * (1.08 - t), 0.0052 * (1.02 - t), color, 0.40 + 0.55 * t);
            (px, py) = (nx, ny);
        }
    }
}

fn ivy(c: &mut SlotCanvas, rng: &mut Rng) {
    for vine in 0..5 {
        let (mut x, mut y) = (0.14 + vine as f32 * 0.18, 0.0);
        let phase = rng.r(0.0, TAU);
        for k in 0..26 {
            let (nx, ny) = ((x + 0.018 * sin(phase + k as f32 * 0.6)).clamp(0.04, 0.96), y + 0.036);
            c.twig(x, y, nx, ny, 0.004, 0.004, [0.17, 0.13, 0.07], 0.6);
            for side in [-1.0f32, 1.0] {
                let light = rng.r(0.65, 1.25);
                c.leaf(nx, ny, UP + side * rng.r(0.6, 1.4), rng.r(0.06, 0.095), rng.r(0.05, 0.075), 2.0, 0.0, shade([0.055, 0.17, 0.035], light), shade([0.13, 0.32, 0.06], light), 0.7, 0.42);
            }
            (x, y) = (nx, ny);
        }
    }
}

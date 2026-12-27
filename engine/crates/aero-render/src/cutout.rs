//! Cuts leaves out of the triangles that carry their pictures, for rays.
use aero_cluster::Vertex;
use aero_math::{Vec2, Vec3};
use std::collections::BTreeMap;

/// Pieces of one mesh. More of them are cut coarser.
const MOST_PIECES: usize = 50_000;
/// Each triangle becomes up to 4 of these many times.
const FINEST: u32 = 3;

/// Which picture is on them: one of `aero_paint::LEAVES`, or the one with eight of them that forests share.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum LeafKind {
    One(usize),
    Shared,
}

impl LeafKind {
    /// From the words of a material such as `leaves=oak sway 1`.
    pub fn of(words: &str) -> Option<LeafKind> {
        let name = words.split_whitespace().find_map(|w| w.strip_prefix("leaves="))?.split('/').next()?;
        aero_paint::LEAVES.iter().position(|l| *l == name).map(LeafKind::One)
    }

    fn is_at(self, p: Vec2) -> bool {
        match self {
            LeafKind::One(kind) => aero_paint::is_leaf(kind, p.x, p.y),
            LeafKind::Shared => {
                let (u, v) = (p.x.clamp(0.0, 0.9999) * 4.0, p.y.clamp(0.0, 0.9999) * 2.0);
                aero_paint::is_leaf(v as usize * 4 + u as usize, u, v)
            }
        }
    }
}

type Shares = [Vec3; 3];
const WHOLE: Shares = [Vec3::X, Vec3::Y, Vec3::Z];

/// One of the four quarters of a triangle. Matches `whole_leaf` in trace.glsl.
fn quarter(t: Shares, k: u32) -> Shares {
    let [ab, bc, ca] = [(t[0] + t[1]) * 0.5, (t[1] + t[2]) * 0.5, (t[2] + t[0]) * 0.5];
    match k {
        0 => [t[0], ab, ca],
        1 => [ab, t[1], bc],
        2 => [ca, bc, t[2]],
        _ => [bc, ca, ab],
    }
}

/// `code` is how often it was cut, over 2 bits for each time, the first ones lowest.
fn shares(code: u32) -> Shares {
    (0..code >> 6).fold(WHOLE, |t, i| quarter(t, code >> (2 * i) & 3))
}

fn mix(at: Vec3, all: [Vec2; 3]) -> Vec2 {
    all[0] * at.x + all[1] * at.y + all[2] * at.z
}

/// The pieces of one triangle that have as much area together as the leaves on it.
fn pieces(kind: LeafKind, uv: [Vec2; 3], times: u32) -> Vec<u32> {
    let count = 1usize << (2 * times);
    let mut covers: Vec<(u32, u32)> = (0..count as u32)
        .map(|path| {
            let t = shares(times << 6 | path);
            let mut hits = 0;
            for a in 0..4 {
                for b in 0..4 - a {
                    let w = Vec3::new(a as f32 + 1.0 / 3.0, b as f32 + 1.0 / 3.0, (3 - a - b) as f32 + 1.0 / 3.0) * 0.25;
                    hits += kind.is_at(mix(t[0] * w.x + t[1] * w.y + t[2] * w.z, uv)) as u32;
                }
            }
            (hits, path)
        })
        .collect();
    let area = (covers.iter().map(|c| c.0).sum::<u32>() + 5) / 10;
    covers.sort_unstable_by_key(|c| (u32::MAX - c.0, c.1));
    let mut solid = vec![false; count];
    covers.iter().take(area as usize).for_each(|c| solid[c.1 as usize] = true);
    let mut out = Vec::new();
    join(&solid, times, 0, 0, &mut out);
    out
}

/// Four solid quarters are one piece.
fn join(solid: &[bool], times: u32, path: u32, depth: u32, out: &mut Vec<u32>) {
    let step = 1usize << (2 * depth);
    if solid.iter().skip(path as usize).step_by(step).all(|s| *s) {
        out.push(depth << 6 | path);
    } else if depth < times {
        (0..4).for_each(|k| join(solid, times, path | k << (2 * depth), depth + 1, out));
    }
}

/// A third of the light goes through leaves. That a third of them isn't there looks the same under a tree. Matches
/// `lets_light_by` in trace.glsl.
fn is_left_out(triangle: usize) -> bool {
    let seed = (triangle as u32 >> 1).wrapping_mul(2654435761);
    (seed ^ seed >> 15) % 100 < 36
}

/// Corners of the pieces, and for each piece the number of its triangle below its code.
pub(crate) fn cut(all: &[Vertex], rays: &[[u32; 3]], kind: LeafKind, is_waxy: bool) -> (Vec<Vec3>, Vec<u32>) {
    let (mut corners, mut codes) = (Vec::new(), Vec::new());
    for times in (1..=FINEST).rev() {
        (corners.clear(), codes.clear());
        // Most leaves have the same few places on the picture.
        let mut known: BTreeMap<[i32; 6], Vec<u32>> = BTreeMap::new();
        for (i, t) in rays.iter().enumerate() {
            if is_waxy && is_left_out(i) {
                continue;
            }
            let v = t.map(|c| &all[c as usize]);
            let uv = v.map(|v| v.uv);
            let key = [uv[0].x, uv[0].y, uv[1].x, uv[1].y, uv[2].x, uv[2].y].map(|x| (x * 256.0).round() as i32);
            for &code in known.entry(key).or_insert_with(|| pieces(kind, uv, times)).iter() {
                codes.push(i as u32 | code << 20);
                corners.extend(shares(code).map(|s| v[0].position * s.x + v[1].position * s.y + v[2].position * s.z));
            }
            if codes.len() > MOST_PIECES && times > 1 {
                break;
            }
        }
        if codes.len() <= MOST_PIECES {
            break;
        }
    }
    (corners, codes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_cover_as_much_as_the_leaves() {
        let uv = [Vec2::new(0.02, 0.98), Vec2::new(0.98, 0.98), Vec2::new(0.98, 0.02)];
        for (kind, name) in aero_paint::LEAVES.iter().enumerate() {
            let all = pieces(LeafKind::One(kind), uv, 3);
            let area: f32 = all.iter().map(|c| 0.25f32.powi((c >> 6) as i32)).sum();
            let (mut hits, mut count) = (0, 0);
            for i in 0..100 {
                for j in 0..=i {
                    let at = Vec3::new(1.0 - i as f32 / 99.0, (i - j) as f32 / 99.0, j as f32 / 99.0);
                    (hits, count) = (hits + LeafKind::One(kind).is_at(mix(at, uv)) as u32, count + 1);
                }
            }
            let leaf = hits as f32 / count as f32;
            assert!((area - leaf).abs() < 0.04 && leaf > 0.02, "{name}: {area} of {leaf} in {} pieces", all.len());
        }
        assert!(LeafKind::of("leaves=moss sway 1.6") == Some(LeafKind::One(9)) && LeafKind::of("oak").is_none());
    }
}

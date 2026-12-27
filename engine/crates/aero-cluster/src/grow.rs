//! Cuts triangles into clusters that are round and full: each grows from triangle to touching triangle, and takes
//! first what needs the fewest new corners. Fewer and rounder clusters have shorter borders, and only what isn't a
//! border can become coarser.
use crate::types::{MOST_TRIANGLES, MOST_VERTICES};
use aero_math::Vec3;

/// Gives `each` the numbers of the triangles of one cluster after the other. `triangles` are sorted so that near ones
/// are near in the list.
pub(crate) fn grow(at: impl Fn(u32) -> Vec3, triangles: &[[u32; 3]], mut each: impl FnMut(&[u32])) {
    let count = triangles.len();
    // The vertices from 0 on, and which of them are at the same place.
    let mut ids: Vec<u32> = triangles.iter().flatten().copied().collect();
    ids.sort_unstable();
    ids.dedup();
    if count <= MOST_TRIANGLES && ids.len() <= MOST_VERTICES {
        let all: Vec<u32> = (0..count as u32).collect();
        return each(&all);
    }
    let mut by_place: Vec<([u32; 3], u32)> = ids.iter().enumerate().map(|(i, v)| ((at(*v) + Vec3::ZERO).to_array().map(f32::to_bits), i as u32)).collect();
    by_place.sort_unstable();
    let mut place_of = vec![0u32; ids.len()];
    let mut places = 0u32;
    for same in by_place.chunk_by(|a, b| a.0 == b.0) {
        same.iter().for_each(|(_, v)| place_of[*v as usize] = places);
        places += 1;
    }
    let corners: Vec<[u32; 3]> = triangles.iter().map(|t| t.map(|v| ids.partition_point(|i| *i < v) as u32)).collect();
    let middle: Vec<Vec3> = triangles.iter().map(|t| (at(t[0]) + at(t[1]) + at(t[2])) * (1.0 / 3.0)).collect();
    // The triangles around each place, side by side.
    let mut first = vec![0u32; places as usize + 1];
    corners.iter().flatten().for_each(|v| first[place_of[*v as usize] as usize + 1] += 1);
    (0..places as usize).for_each(|p| first[p + 1] += first[p]);
    let mut fill = first.clone();
    let mut around = vec![0u32; count * 3];
    for (t, three) in corners.iter().enumerate() {
        for v in three {
            let slot = &mut fill[place_of[*v as usize] as usize];
            around[*slot as usize] = t as u32;
            *slot += 1;
        }
    }
    // How many triangles of each place aren't in a cluster yet.
    let mut left: Vec<u32> = (0..places as usize).map(|p| first[p + 1] - first[p]).collect();

    const FREE: u32 = u32::MAX;
    let mut taken = vec![false; count];
    let mut in_cluster = vec![FREE; ids.len()];
    let mut in_front = vec![FREE; count];
    let mut front: Vec<u32> = Vec::new();
    let mut own: Vec<u32> = Vec::with_capacity(MOST_TRIANGLES);
    let (mut next, mut number) = (0usize, 0u32);
    let mut seed: Option<u32> = None;
    loop {
        while next < count && taken[next] {
            next += 1;
        }
        if next == count {
            break;
        }
        own.clear();
        front.clear();
        let mut vertices = 0;
        let mut sum = Vec3::ZERO;
        let mut now = seed.take().unwrap_or(next as u32);
        loop {
            // It joins.
            let three = corners[now as usize];
            taken[now as usize] = true;
            own.push(now);
            sum += middle[now as usize];
            for v in three {
                if in_cluster[v as usize] != number {
                    in_cluster[v as usize] = number;
                    vertices += 1;
                }
                let place = place_of[v as usize] as usize;
                left[place] -= 1;
                for t in &around[first[place] as usize..first[place + 1] as usize] {
                    if !taken[*t as usize] && in_front[*t as usize] != number {
                        in_front[*t as usize] = number;
                        front.push(*t);
                    }
                }
            }
            if own.len() == MOST_TRIANGLES {
                break;
            }
            // And the next one is what costs least, and then what is nearest.
            let center = sum * (1.0 / own.len() as f32);
            let mut best: Option<(u32, f32, usize)> = None;
            front.retain(|t| !taken[*t as usize]);
            for (i, t) in front.iter().enumerate() {
                let three = corners[*t as usize];
                let new = three.iter().filter(|v| in_cluster[**v as usize] != number).count() as u32;
                if vertices + new > MOST_VERTICES as u32 {
                    continue;
                }
                // The last triangle of a corner would be left alone.
                let is_last = three.iter().any(|v| left[place_of[*v as usize] as usize] == 1);
                let cost = if is_last { 0 } else { new };
                let away = (middle[*t as usize] - center).length_squared();
                if best.is_none_or(|b| (cost, away) < (b.0, b.1)) {
                    best = Some((cost, away, i));
                }
            }
            now = match best {
                Some((_, _, i)) => front[i],
                // Nothing touches it any more. Things of many small parts go on with the next one.
                None if front.is_empty() => {
                    while next < count && taken[next] {
                        next += 1;
                    }
                    if next == count || vertices + 3 > MOST_VERTICES as u32 {
                        break;
                    }
                    next as u32
                }
                None => break,
            };
        }
        each(&own);
        // The next cluster starts beside this one, where the fewest others are left.
        let lonely = |t: &u32| corners[*t as usize].iter().map(|v| left[place_of[*v as usize] as usize]).sum::<u32>();
        seed = front.iter().copied().filter(|t| !taken[*t as usize]).min_by_key(|t| (lonely(t), *t));
        number += 1;
    }
}

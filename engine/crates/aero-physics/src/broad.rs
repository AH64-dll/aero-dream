//! Finds the pairs of bodies whose boxes overlap: a table of cells for bodies of every size, on all threads.
//!
//! A body lies in the cell of its lowest corner, seen from above, in a grid whose cells are just larger than it is.
//! So whatever overlaps it from its own grid lies at most one cell away, and there are few cells to look at in the
//! coarser ones. In each cell the bodies are sorted by height, which keeps tall piles cheap.
//!
//! What rests stays in a table of its own. When a few bodies fall asleep or wake up, only those change.
use crate::world_step::SyncMutPtr;
use aero_jobs::Pool;
use aero_math::Aabb;

/// Cells of half a metre, of one metre and so on up to 64 metres. What is larger is compared with everything.
const LEVELS: u32 = 8;
const FINEST: f32 = 0.5;
/// How much of its cell a body may fill. The rest is for rounding.
const FILL: f32 = 0.99;
const NOWHERE: u32 = u32::MAX;
const HUGE: u32 = u32::MAX;

/// What may touch what.
#[derive(Clone, Copy)]
pub(crate) struct PairFilter<'a> {
    pub alive: &'a [bool],
    pub kind: &'a [u8],
    pub flags: &'a [u8],
    pub layer: &'a [u32],
    pub mask: &'a [u32],
    pub ignore_group: &'a [u32],
    pub weld_root: &'a [u32],
}

impl PairFilter<'_> {
    #[inline(always)]
    pub(crate) fn allow(&self, a: u32, b: u32) -> bool {
        let (ai, bi) = (a as usize, b as usize);
        if !self.alive[ai] || !self.alive[bi] { return false; }
        let (ka, kb) = (self.kind[ai], self.kind[bi]);
        if ka != 2 && kb != 2 { return false; }
        let sa = (self.flags[ai] & crate::body::FLAG_ASLEEP) != 0;
        let sb = (self.flags[bi] & crate::body::FLAG_ASLEEP) != 0;
        // What sleeps is woken only by what moves: that is 1, a kinematic body, or one that is awake.
        let rests = |kind: u8, sleeps: bool| kind == 0 || kind == 2 && sleeps;
        if rests(ka, sa) && rests(kb, sb) { return false; }
        if (self.layer[ai] & self.mask[bi]) == 0 || (self.layer[bi] & self.mask[ai]) == 0 {
            return false;
        }
        let ga = self.ignore_group[ai];
        if ga != 0 && ga == self.ignore_group[bi] { return false; }
        let wa = self.weld_root.get(ai).copied().unwrap_or(0);
        if wa != 0 && wa == self.weld_root.get(bi).copied().unwrap_or(0) { return false; }
        true
    }
}

#[derive(Clone, Copy)]
#[repr(C, align(32))]
struct Item {
    min: [f32; 3],
    /// Its grid and its cell there.
    key: u32,
    max: [f32; 3],
    body: u32,
}

impl Item {
    fn new(body: u32, bb: &Aabb) -> Item {
        let mut item = Item { min: bb.min.to_array(), key: HUGE, max: bb.max.to_array(), body };
        let level = item.level();
        if level < LEVELS {
            let (x, z) = item.cell(level);
            item.key = key(level, x, z);
        }
        item
    }

    /// The finest grid whose cells are larger than this.
    #[inline]
    fn level(&self) -> u32 {
        let span = (self.max[0] - self.min[0]).max(self.max[2] - self.min[2]) * (1.0 / (FINEST * FILL));
        if span <= 1.0 { 0 } else { 32 - (span.min(1e6).ceil() as u32 - 1).leading_zeros() }
    }

    #[inline]
    fn cell(&self, level: u32) -> (i32, i32) {
        (cell(self.min[0], level), cell(self.min[2], level))
    }

    #[inline]
    fn overlaps(&self, o: &Item) -> bool {
        (0..3).all(|i| self.max[i] >= o.min[i] && o.max[i] >= self.min[i])
    }
}

#[inline]
fn cell(at: f32, level: u32) -> i32 {
    (at * (1.0 / FINEST) / (1u32 << level) as f32).floor() as i32
}

/// Cells that are more than 16,000 apart may share a key. Their bodies don't overlap, so it doesn't matter.
#[inline]
fn key(level: u32, x: i32, z: i32) -> u32 {
    level << 28 | (x as u32 & 0x3fff) << 14 | (z as u32 & 0x3fff)
}

/// Bodies side by side in memory by their cells.
#[derive(Default)]
struct Table {
    items: Vec<Item>,
    /// Where the bodies of each bucket start.
    starts: Vec<u32>,
    shift: u32,
    /// One bit for each grid that has bodies.
    levels: u32,
    huge: Vec<Item>,
}

impl Table {
    fn build(&mut self, pool: &Pool, from: &[Item]) {
        self.huge.clear();
        self.levels = 0;
        let buckets = (from.len() * 2).next_power_of_two().max(64);
        self.shift = 32 - buckets.trailing_zeros();
        self.starts.clear();
        self.starts.resize(buckets + 1, 0);
        for item in from {
            if item.key == HUGE {
                self.huge.push(*item);
            } else {
                self.levels |= 1 << (item.key >> 28);
                let bucket = self.bucket(item.key);
                self.starts[bucket + 1] += 1;
            }
        }
        (0..buckets).for_each(|b| self.starts[b + 1] += self.starts[b]);
        self.items.clear();
        self.items.resize(from.len() - self.huge.len(), Item { min: [0.0; 3], key: 0, max: [0.0; 3], body: 0 });
        // `starts` moves along while it is filled, and then is one bucket further than it was.
        for item in from.iter().filter(|i| i.key != HUGE) {
            let bucket = self.bucket(item.key);
            let to = &mut self.starts[bucket];
            self.items[*to as usize] = *item;
            *to += 1;
        }
        self.starts.rotate_right(1);
        self.starts[0] = 0;
        let (starts, items) = (&self.starts, SyncMutPtr(self.items.as_mut_ptr()));
        pool.run(buckets, 1024, &|some| {
            for b in some {
                let (a, b) = (starts[b] as usize, starts[b + 1] as usize);
                if b - a > 1 {
                    // Sound because buckets don't share bodies.
                    let own = unsafe { std::slice::from_raw_parts_mut(items.get().add(a), b - a) };
                    own.sort_unstable_by(|a, b| a.min[1].total_cmp(&b.min[1]).then(a.body.cmp(&b.body)));
                }
            }
        });
    }

    #[inline]
    fn bucket(&self, key: u32) -> usize {
        (key.wrapping_mul(0x9e37_79b1) >> self.shift) as usize
    }

    /// All in one cell that overlap `of`.
    #[inline]
    fn in_cell(&self, of: &Item, key: u32, found: &mut impl FnMut(usize, u32)) {
        let b = self.bucket(key);
        let first = self.starts[b] as usize;
        for (i, o) in self.items[first..self.starts[b + 1] as usize].iter().enumerate() {
            if o.min[1] > of.max[1] {
                break;
            }
            if o.key == key && of.overlaps(o) {
                found(first + i, o.body);
            }
        }
    }

    /// All in the grids `levels` that overlap `of`.
    #[inline]
    fn in_grids(&self, of: &Item, levels: u32, found: &mut impl FnMut(usize, u32)) {
        let mut left = self.levels & levels;
        while left != 0 {
            let level = left.trailing_zeros();
            left &= left - 1;
            let (x0, z0) = of.cell(level);
            let (x1, z1) = (cell(of.max[0], level), cell(of.max[2], level));
            if (x1 - x0 + 2) as usize * (z1 - z0 + 2) as usize > self.items.len() {
                self.items.iter().enumerate().filter(|(_, o)| o.key >> 28 == level && of.overlaps(o)).for_each(|(i, o)| found(i, o.body));
                continue;
            }
            for z in z0 - 1..=z1 {
                for x in x0 - 1..=x1 {
                    self.in_cell(of, key(level, x, z), found);
                }
            }
        }
    }
}

/// Everything the search needs from step to step.
#[derive(Default)]
pub(crate) struct Broad {
    raw: Vec<Item>,
    moving: Table,
    /// What rested when the table was made, and what came to rest since.
    still: Table,
    late: Table,
    late_bodies: Vec<u32>,
    /// Where each body is in `still`: `LATE` if it is in `late`, or `NOWHERE`.
    place: Vec<u32>,
    /// How many of `still` are somewhere else by now.
    gone: usize,
    found: Vec<Vec<(u32, u32)>>,
    sorter: Sorter,
}

const LATE: u32 = u32::MAX - 1;

impl Broad {
    /// All pairs `(a, b)` with `a < b` where at least one body is in `active`, sorted. `changed` are the bodies that came,
    /// went, fell asleep, woke up or were put elsewhere since the last time; `None` stands for all.
    #[allow(clippy::too_many_arguments)]
    pub fn pairs(
        &mut self, pool: &Pool, filter: PairFilter<'_>, is_active: &[bool], active: &[u32], bounds: &[Aabb], changed: Option<&mut Vec<u32>>, out: &mut Vec<(u32, u32)>,
    ) {
        out.clear();
        self.rest(pool, filter.alive, is_active, bounds, changed);
        if active.is_empty() {
            return;
        }
        let is_good = |bb: &Aabb| bb.min.is_finite() && bb.max.is_finite();
        self.raw.clear();
        self.raw.extend(active.iter().map(|i| (*i, &bounds[*i as usize])).filter(|(i, bb)| filter.alive[*i as usize] && is_good(bb)).map(|(i, bb)| Item::new(i, bb)));
        self.moving.build(pool, &self.raw);

        const PIECE: usize = 128;
        let (moving, still, late, place) = (&self.moving, &self.still, &self.late, &self.place);
        let pieces = moving.items.len().div_ceil(PIECE);
        if self.found.len() < pieces + 1 {
            self.found.resize_with(pieces + 1, Vec::new);
        }
        let ordered = |a: u32, b: u32| if a < b { (a, b) } else { (b, a) };
        pool.slices(&mut self.found[..pieces], 1, |first, lists| {
            for (piece, list) in (first..).zip(lists) {
                list.clear();
                let from = piece * PIECE;
                for (i, own) in moving.items.iter().enumerate().skip(from).take(PIECE) {
                    let mut add = |other: u32| {
                        if filter.allow(own.body, other) {
                            list.push(ordered(own.body, other));
                        }
                    };
                    // Those in the same cell that are higher, and half of the cells around: the others find this one.
                    for o in &moving.items[i + 1..moving.starts[moving.bucket(own.key) + 1] as usize] {
                        if o.min[1] > own.max[1] {
                            break;
                        }
                        if o.key == own.key && own.overlaps(o) {
                            add(o.body);
                        }
                    }
                    let level = own.key >> 28;
                    let (x, z) = own.cell(level);
                    let is_wide = cell(own.max[0], level) > x;
                    if is_wide {
                        moving.in_cell(own, key(level, x + 1, z), &mut |_, b| add(b));
                    }
                    if cell(own.max[2], level) > z {
                        for x in x - 1..=x + is_wide as i32 {
                            moving.in_cell(own, key(level, x, z + 1), &mut |_, b| add(b));
                        }
                    }
                    moving.in_grids(own, u32::MAX << (level + 1), &mut |_, b| add(b));
                    still.in_grids(own, u32::MAX, &mut |i, b| if place[b as usize] == i as u32 { add(b) });
                    late.in_grids(own, u32::MAX, &mut |_, b| add(b));
                    let is_there = |o: &&Item| place[o.body as usize] == HUGE_PLACE;
                    let huge = moving.huge.iter().chain(still.huge.iter().filter(is_there)).chain(&late.huge);
                    huge.filter(|o| own.overlaps(o)).for_each(|o| add(o.body));
                }
            }
        });
        // Those of more than 60 metres that move are few.
        let list = &mut self.found[pieces];
        list.clear();
        for (i, own) in moving.huge.iter().enumerate() {
            let resting = still.items.iter().enumerate().filter(|(i, o)| place[o.body as usize] == *i as u32).map(|(_, o)| o);
            let huge = still.huge.iter().filter(|o| place[o.body as usize] == HUGE_PLACE);
            for o in moving.huge[i + 1..].iter().chain(resting).chain(huge).chain(&late.items).chain(&late.huge) {
                if own.overlaps(o) && filter.allow(own.body, o.body) {
                    list.push(ordered(own.body, o.body));
                }
            }
        }
        self.found[..=pieces].iter().for_each(|l| out.extend_from_slice(l));
        self.sorter.sort(pool, out);
    }

    /// Brings the tables of what rests up to date.
    fn rest(&mut self, pool: &Pool, alive: &[bool], is_active: &[bool], bounds: &[Aabb], changed: Option<&mut Vec<u32>>) {
        let is_resting = |i: usize| alive[i] && !is_active[i] && bounds[i].min.is_finite() && bounds[i].max.is_finite();
        self.place.resize(alive.len(), NOWHERE);
        if let Some(changed) = changed {
            if changed.is_empty() {
                return;
            }
            for i in changed.drain(..).map(|i| i as usize).filter(|i| *i < alive.len()) {
                if self.place[i] < LATE {
                    self.gone += 1;
                }
                if is_resting(i) {
                    if self.place[i] != LATE {
                        self.late_bodies.push(i as u32);
                    }
                    self.place[i] = LATE;
                } else {
                    self.place[i] = NOWHERE;
                }
            }
            let place = &self.place;
            self.late_bodies.retain(|i| place[*i as usize] == LATE);
            // A body that left and came back is there twice.
            self.late_bodies.sort_unstable();
            self.late_bodies.dedup();
            if (self.late_bodies.len() + self.gone) * 4 <= self.still.items.len() + self.still.huge.len() + 256 {
                self.raw.clear();
                self.raw.extend(self.late_bodies.iter().map(|i| Item::new(*i, &bounds[*i as usize])));
                self.late.build(pool, &self.raw);
                return;
            }
        }
        self.gone = 0;
        self.late_bodies.clear();
        self.late.build(pool, &[]);
        self.raw.clear();
        self.raw.extend((0..alive.len()).filter(|i| is_resting(*i)).map(|i| Item::new(i as u32, &bounds[i])));
        self.still.build(pool, &self.raw);
        self.place.fill(NOWHERE);
        self.still.items.iter().zip(0..).for_each(|(item, i)| self.place[item.body as usize] = i);
        self.still.huge.iter().for_each(|item| self.place[item.body as usize] = HUGE_PLACE);
    }
}

/// The place of what rests and is too large for any grid.
const HUGE_PLACE: u32 = u32::MAX - 2;

/// Sorts pairs by counting how many there are for each first body.
#[derive(Default)]
struct Sorter {
    counts: Vec<Vec<u32>>,
    starts: Vec<u32>,
    to: Vec<(u32, u32)>,
}

impl Sorter {
    fn sort(&mut self, pool: &Pool, pairs: &mut Vec<(u32, u32)>) {
        let most = pairs.iter().map(|p| p.0).max().map_or(0, |a| a as usize + 1);
        if pairs.len() < 256 || pairs.len() < most / 16 {
            return pairs.sort_unstable();
        }
        let threads = if pairs.len() < 4096 { 1 } else { pool.threads().clamp(1, 8) };
        let piece = pairs.len().div_ceil(threads);
        let from: &[(u32, u32)] = pairs;
        self.counts.resize_with(threads.max(self.counts.len()), Vec::new);
        let counts = &mut self.counts[..from.len().div_ceil(piece)];
        let part = |i: usize| &from[i * piece..((i + 1) * piece).min(from.len())];
        pool.slices(counts, 1, |first, some| {
            for (i, counts) in (first..).zip(some) {
                counts.clear();
                counts.resize(most, 0);
                part(i).iter().for_each(|p| counts[p.0 as usize] += 1);
            }
        });
        self.starts.clear();
        let mut sum = 0;
        for a in 0..most {
            self.starts.push(sum);
            for counts in counts.iter_mut() {
                sum += std::mem::replace(&mut counts[a], sum);
            }
        }
        self.starts.push(sum);
        self.to.clear();
        self.to.resize(from.len(), (0, 0));
        let to = SyncMutPtr(self.to.as_mut_ptr());
        pool.slices(counts, 1, |first, some| {
            for (i, next) in (first..).zip(some) {
                for p in part(i) {
                    let at = &mut next[p.0 as usize];
                    // Sound because each pair has a place of its own.
                    unsafe { *to.get().add(*at as usize) = *p };
                    *at += 1;
                }
            }
        });
        let starts = &self.starts;
        pool.run(most, most.div_ceil(threads * 2).max(64), &|some| {
            for a in some {
                let (first, end) = (starts[a] as usize, starts[a + 1] as usize);
                if end - first > 1 {
                    // Sound because no two bodies share pairs here.
                    unsafe { std::slice::from_raw_parts_mut(to.get().add(first), end - first) }.sort_unstable();
                }
            }
        });
        std::mem::swap(pairs, &mut self.to);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Vec3;

    /// Against looking at every pair, while bodies of all sizes move, sleep, wake and disappear.
    #[test]
    fn finds_exactly_what_overlaps() {
        let mut seed = 7u32;
        let mut random = move || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32
        };
        const COUNT: usize = 700;
        let mut bounds: Vec<Aabb> = Vec::new();
        for i in 0..COUNT {
            let size = if i < 3 { 90.0 } else { 0.05 * 400f32.powf(random() * random()) };
            let at = Vec3::new(random() - 0.5, random() * 0.3, random() - 0.5) * 30.0;
            bounds.push(Aabb { min: at, max: at + Vec3::new(size, size * random(), size * (0.2 + random())) });
        }
        let (mut alive, mut is_active) = (vec![true; COUNT], vec![false; COUNT]);
        (0..COUNT).for_each(|i| is_active[i] = i % 3 == 0);
        let (kind, zero, one) = (vec![2u8; COUNT], vec![0u32; COUNT], vec![1u32; COUNT]);
        let (mut broad, mut out, pool) = (Broad::default(), Vec::new(), Pool::new(3));
        let mut changed: Option<Vec<u32>> = None;
        for step in 0..60 {
            let flags: Vec<u8> = is_active.iter().map(|a| if *a { 0 } else { crate::body::FLAG_ASLEEP }).collect();
            let filter = PairFilter { alive: &alive, kind: &kind, flags: &flags, layer: &one, mask: &one, ignore_group: &zero, weld_root: &zero };
            let active: Vec<u32> = (0..COUNT as u32).filter(|i| is_active[*i as usize]).collect();
            broad.pairs(&pool, filter, &is_active, &active, &bounds, changed.as_mut(), &mut out);
            let mut all = Vec::new();
            for a in 0..COUNT {
                all.extend((a + 1..COUNT).filter(|b| bounds[a].overlaps(&bounds[*b]) && filter.allow(a as u32, *b as u32)).map(|b| (a as u32, b as u32)));
            }
            assert!(out == all, "step {step}: {} pairs instead of {}", out.len(), all.len());
            let mut new = Vec::new();
            for i in 0..COUNT {
                if is_active[i] {
                    let way = Vec3::new(random() - 0.5, random() - 0.5, random() - 0.5);
                    bounds[i] = Aabb { min: bounds[i].min + way, max: bounds[i].max + way };
                }
                if random() < 0.03 {
                    match (random() * 3.0) as u32 {
                        0 => alive[i] = !alive[i],
                        _ => is_active[i] = !is_active[i],
                    }
                    new.push(i as u32);
                }
            }
            changed = Some(new);
        }
    }
}

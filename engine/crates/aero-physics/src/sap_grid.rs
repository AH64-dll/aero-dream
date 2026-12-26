//! Deterministic 2D XZ uniform-grid broadphase for large counts of small debris bodies.
//!
//! Bodies whose X and Z spans are both `<= CELL * 0.99` hash by their minimum corner cell
//! `(floor(min_x / CELL), floor(min_z / CELL))`. Two such bodies overlap only if their cells
//! differ by at most 1 on both axes, so querying the forward half of the 3x3 neighbourhood
//! visits every overlapping active-active pair exactly once without deduplication or sorting.

use aero_jobs::Pool;
use aero_math::Aabb;

pub(crate) const CELL: f32 = 1.5;
pub(crate) const GRID_MAX_SPAN: f32 = CELL * 0.99;
const INV_CELL: f32 = 1.0 / CELL;
const EMPTY: u32 = u32::MAX;

/// Immutable filter view matching `World::pair_allowed` so grid workers cull pairs in parallel.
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
struct GridItem {
    cx: i32,
    cz: i32,
    min_x: f32, max_x: f32,
    min_y: f32, max_y: f32,
    min_z: f32, max_z: f32,
    body: u32,
}

#[inline(always)]
fn cell_bucket(cx: i32, cz: i32, mask: usize) -> usize {
    let h = (cx as u32).wrapping_mul(73_856_093) ^ (cz as u32).wrapping_mul(19_349_663);
    (h as usize) & mask
}

#[derive(Default)]
struct GridTable {
    items: Vec<GridItem>,
    heads: Vec<u32>,
    next: Vec<u32>,
    mask: usize,
}

impl GridTable {
    fn build(&mut self, bodies: &[(u32, Aabb)]) {
        let m = bodies.len();
        self.items.clear();
        self.next.clear();
        if m == 0 {
            self.heads.clear();
            self.mask = 0;
            return;
        }
        let cap = (m * 2).next_power_of_two().max(64);
        if self.heads.len() != cap {
            self.heads.clear();
            self.heads.resize(cap, EMPTY);
        } else {
            self.heads.fill(EMPTY);
        }
        self.mask = cap - 1;
        self.items.reserve(m);
        self.next.reserve(m);
        for &(body, bb) in bodies {
            let cx = (bb.min.x * INV_CELL).floor().clamp(-1.0e6, 1.0e6) as i32;
            let cz = (bb.min.z * INV_CELL).floor().clamp(-1.0e6, 1.0e6) as i32;
            let idx = self.items.len() as u32;
            let b = cell_bucket(cx, cz, self.mask);
            self.next.push(self.heads[b]);
            self.heads[b] = idx;
            self.items.push(GridItem {
                cx, cz,
                min_x: bb.min.x, max_x: bb.max.x,
                min_y: bb.min.y, max_y: bb.max.y,
                min_z: bb.min.z, max_z: bb.max.z,
                body,
            });
        }
    }

    #[inline(always)]
    fn overlaps(a: &GridItem, b: &GridItem) -> bool {
        a.max_x >= b.min_x && b.max_x >= a.min_x
            && a.max_y >= b.min_y && b.max_y >= a.min_y
            && a.max_z >= b.min_z && b.max_z >= a.min_z
    }
}

/// Reusable grid broadphase handling small (`<= GRID_MAX_SPAN` in XZ) active & static bodies.
#[derive(Default)]
pub(crate) struct SpatialGridXZ {
    active_raw: Vec<(u32, Aabb)>,
    static_raw: Vec<(u32, Aabb)>,
    large_active: Vec<(u32, Aabb)>,
    large_static: Vec<(u32, Aabb)>,
    active: GridTable,
    statics: GridTable,
    chunk_pairs: Vec<Vec<(u32, u32)>>,
}

impl SpatialGridXZ {
    pub(crate) fn clear_static(&mut self) {
        self.static_raw.clear();
        self.large_static.clear();
    }

    pub(crate) fn push_static(&mut self, body: u32, bb: Aabb) {
        if bb.max.x - bb.min.x <= GRID_MAX_SPAN && bb.max.z - bb.min.z <= GRID_MAX_SPAN {
            self.static_raw.push((body, bb));
        } else {
            self.large_static.push((body, bb));
        }
    }

    pub(crate) fn finalize_static(&mut self) {
        let raw = std::mem::take(&mut self.static_raw);
        self.statics.build(&raw);
        self.static_raw = raw;
    }

    pub(crate) fn begin_active(&mut self) {
        self.active_raw.clear();
        self.large_active.clear();
    }

    pub(crate) fn push_active(&mut self, body: u32, bb: Aabb) {
        if bb.max.x - bb.min.x <= GRID_MAX_SPAN && bb.max.z - bb.min.z <= GRID_MAX_SPAN {
            self.active_raw.push((body, bb));
        } else {
            self.large_active.push((body, bb));
        }
    }

    /// Queries all exact unique allowed pairs involving active bodies into `out`.
    pub(crate) fn query(&mut self, pool: &Pool, filter: PairFilter<'_>, out: &mut Vec<(u32, u32)>) {
        let raw = std::mem::take(&mut self.active_raw);
        self.active.build(&raw);
        self.active_raw = raw;

        let ma = self.active.items.len();
        let chunk_sz = 256usize;
        let num_chunks = if ma == 0 { 0 } else { (ma + chunk_sz - 1) / chunk_sz };
        if self.chunk_pairs.len() < num_chunks {
            self.chunk_pairs.resize_with(num_chunks, Vec::new);
        }
        let act = &self.active;
        let sta = &self.statics;
        let ls = &self.large_static;
        let has_sta = !sta.items.is_empty();
        let has_small_ls = !ls.is_empty() && ls.len() <= 8;
        const FWD: [(i32, i32); 4] = [(1, 0), (-1, 1), (0, 1), (1, 1)];
        const ALL: [(i32, i32); 9] = [
            (-1, -1), (0, -1), (1, -1),
            (-1, 0), (0, 0), (1, 0),
            (-1, 1), (0, 1), (1, 1),
        ];
        pool.slices(&mut self.chunk_pairs[..num_chunks], 1, |sc, slice| {
            for (k, pairs) in slice.iter_mut().enumerate() {
                pairs.clear();
                let lo = (sc + k) * chunk_sz;
                let hi = (lo + chunk_sz).min(ma);
                for i in lo..hi {
                    let ei = act.items[i];
                    if has_small_ls {
                        for &(sb, sbb) in ls {
                            if ei.max_x >= sbb.min.x && sbb.max.x >= ei.min_x
                                && ei.max_y >= sbb.min.y && sbb.max.y >= ei.min_y
                                && ei.max_z >= sbb.min.z && sbb.max.z >= ei.min_z
                                && filter.allow(sb, ei.body)
                            {
                                pairs.push(if sb < ei.body { (sb, ei.body) } else { (ei.body, sb) });
                            }
                        }
                    }
                    let mut j = act.heads[cell_bucket(ei.cx, ei.cz, act.mask)];
                    while j != EMPTY {
                        let ju = j as usize;
                        if ju > i {
                            let ej = act.items[ju];
                            if ej.cx == ei.cx && ej.cz == ei.cz
                                && GridTable::overlaps(&ei, &ej)
                                && filter.allow(ei.body, ej.body)
                            {
                                let p = if ei.body < ej.body {
                                    (ei.body, ej.body)
                                } else {
                                    (ej.body, ei.body)
                                };
                                pairs.push(p);
                            }
                        }
                        j = act.next[ju];
                    }
                    for &(dx, dz) in &FWD {
                        let (ncx, ncz) = (ei.cx + dx, ei.cz + dz);
                        let mut j = act.heads[cell_bucket(ncx, ncz, act.mask)];
                        while j != EMPTY {
                            let ju = j as usize;
                            let ej = act.items[ju];
                            if ej.cx == ncx && ej.cz == ncz
                                && GridTable::overlaps(&ei, &ej)
                                && filter.allow(ei.body, ej.body)
                            {
                                let p = if ei.body < ej.body {
                                    (ei.body, ej.body)
                                } else {
                                    (ej.body, ei.body)
                                };
                                pairs.push(p);
                            }
                            j = act.next[ju];
                        }
                    }
                    if has_sta {
                        for &(dx, dz) in &ALL {
                            let (ncx, ncz) = (ei.cx + dx, ei.cz + dz);
                            let mut j = sta.heads[cell_bucket(ncx, ncz, sta.mask)];
                            while j != EMPTY {
                                let ju = j as usize;
                                let ej = sta.items[ju];
                                if ej.cx == ncx && ej.cz == ncz
                                    && GridTable::overlaps(&ei, &ej)
                                    && filter.allow(ei.body, ej.body)
                                {
                                    let p = if ei.body < ej.body {
                                        (ei.body, ej.body)
                                    } else {
                                        (ej.body, ei.body)
                                    };
                                    pairs.push(p);
                                }
                                j = sta.next[ju];
                            }
                        }
                    }
                }
            }
        });
        let mut total = 0usize;
        for c in &self.chunk_pairs[..num_chunks] { total += c.len(); }
        out.reserve(total);
        for c in &self.chunk_pairs[..num_chunks] { out.extend_from_slice(c); }
        let la = &self.large_active;
        let ls = &self.large_static;
        for i in 0..la.len() {
            let (bi, bbi) = la[i];
            for j in (i + 1)..la.len() {
                let (bj, bbj) = la[j];
                if bbi.overlaps(&bbj) && filter.allow(bi, bj) {
                    out.push(if bi < bj { (bi, bj) } else { (bj, bi) });
                }
            }
            for &(bj, bbj) in ls {
                if bbi.overlaps(&bbj) && filter.allow(bi, bj) {
                    out.push(if bi < bj { (bi, bj) } else { (bj, bi) });
                }
            }
            Self::test_box_vs_table(bi, &bbi, &self.active, filter, out);
            Self::test_box_vs_table(bi, &bbi, &self.statics, filter, out);
        }
        if !has_small_ls {
            for &(bi, bbi) in ls {
                Self::test_box_vs_table(bi, &bbi, &self.active, filter, out);
            }
        }
    }

    /// Queries a box against `table` using its overlapping cell range (O(cells) for medium debris).
    fn test_box_vs_table(
        bi: u32, bb: &Aabb, table: &GridTable, filter: PairFilter<'_>, out: &mut Vec<(u32, u32)>,
    ) {
        if table.items.is_empty() { return; }
        let cx0 = (bb.min.x * INV_CELL).floor() as i32 - 1;
        let cx1 = (bb.max.x * INV_CELL).floor() as i32;
        let cz0 = (bb.min.z * INV_CELL).floor() as i32 - 1;
        let cz1 = (bb.max.z * INV_CELL).floor() as i32;
        if (cx1 - cx0) > 16 || (cz1 - cz0) > 16 {
            for e in &table.items {
                if e.max_x < bb.min.x || e.min_x > bb.max.x { continue; }
                if e.max_y < bb.min.y || e.min_y > bb.max.y { continue; }
                if e.max_z < bb.min.z || e.min_z > bb.max.z { continue; }
                if !filter.allow(bi, e.body) { continue; }
                out.push(if bi < e.body { (bi, e.body) } else { (e.body, bi) });
            }
            return;
        }
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                let mut j = table.heads[cell_bucket(cx, cz, table.mask)];
                while j != EMPTY {
                    let ju = j as usize;
                    let e = table.items[ju];
                    if e.cx == cx && e.cz == cz
                        && e.max_x >= bb.min.x && bb.max.x >= e.min_x
                        && e.max_y >= bb.min.y && bb.max.y >= e.min_y
                        && e.max_z >= bb.min.z && bb.max.z >= e.min_z
                        && filter.allow(bi, e.body)
                    {
                        out.push(if bi < e.body { (bi, e.body) } else { (e.body, bi) });
                    }
                    j = table.next[ju];
                }
            }
        }
    }
}

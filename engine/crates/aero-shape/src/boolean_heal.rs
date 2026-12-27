//! Fast O(N) open-addressed vertex welding, local spatial-grid T-junction healing, and cleanup.
use crate::boolean::{DVec3, Poly};
use crate::mesh::ShapeMesh;
use std::cmp::Ordering;

const QUANT: f64 = 1e4;
const EMPTY: u32 = u32::MAX;

/// Fast splitmix64-hashed open-addressed map from quantized 3D grid coord to `u32` (no `HashMap`).
pub(crate) struct Int3Map {
    keys: Vec<(i64, i64, i64)>,
    vals: Vec<u32>,
    mask: usize,
    len: usize,
}

impl Int3Map {
    pub fn with_capacity(cap: usize) -> Self {
        let size = (cap.max(16) * 2).next_power_of_two();
        Self { keys: vec![(0, 0, 0); size], vals: vec![EMPTY; size], mask: size - 1, len: 0 }
    }

    #[inline]
    fn hash(k: (i64, i64, i64)) -> usize {
        let mut h = (k.0 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
            ^ (k.1 as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)
            ^ (k.2 as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
        h ^= h >> 30;
        h = h.wrapping_mul(0xBF58_476D_1CE4_E5B9);
        h ^= h >> 27;
        h as usize
    }

    fn grow(&mut self) {
        let new_size = (self.mask + 1) * 2;
        let mut n = Self {
            keys: vec![(0, 0, 0); new_size],
            vals: vec![EMPTY; new_size],
            mask: new_size - 1,
            len: 0,
        };
        for i in 0..self.vals.len() {
            if self.vals[i] != EMPTY { n.insert(self.keys[i], self.vals[i]); }
        }
        *self = n;
    }

    #[inline]
    pub fn get(&self, k: (i64, i64, i64)) -> Option<u32> {
        let mut idx = Self::hash(k) & self.mask;
        loop {
            let v = self.vals[idx];
            if v == EMPTY { return None; }
            if self.keys[idx] == k { return Some(v); }
            idx = (idx + 1) & self.mask;
        }
    }

    #[inline]
    pub fn insert(&mut self, k: (i64, i64, i64), val: u32) {
        if (self.len + 1) * 2 > self.vals.len() { self.grow(); }
        let mut idx = Self::hash(k) & self.mask;
        loop {
            if self.vals[idx] == EMPTY {
                self.keys[idx] = k;
                self.vals[idx] = val;
                self.len += 1;
                return;
            }
            if self.keys[idx] == k { self.vals[idx] = val; return; }
            idx = (idx + 1) & self.mask;
        }
    }
}

#[inline]
pub(crate) fn qkey(p: DVec3) -> (i64, i64, i64) {
    ((p.x * QUANT).round() as i64, (p.y * QUANT).round() as i64, (p.z * QUANT).round() as i64)
}

/// The corner that is already here. Two that are the same but for the last digit may be on either side of a rounding.
fn corner_at(map: &Int3Map, p: DVec3) -> Option<u32> {
    const EDGE: f64 = 0.02;
    let ways = |v: f64| {
        let at = v * QUANT;
        let near = at.round();
        let off = at - near;
        (near as i64, if off > 0.5 - EDGE { 1 } else if off < EDGE - 0.5 { -1 } else { 0 })
    };
    let (x, y, z) = (ways(p.x), ways(p.y), ways(p.z));
    (0..8u8).filter(|n| (n & 1 == 0 || x.1 != 0) && (n & 2 == 0 || y.1 != 0) && (n & 4 == 0 || z.1 != 0)).find_map(|n| {
        let on = |bit: u8, w: (i64, i64)| w.0 + if n & bit != 0 { w.1 } else { 0 };
        map.get((on(1, x), on(2, y), on(4, z)))
    })
}

/// Fast spatial hash storing candidate touching vertices inside uniform cells for T-junction lookup.
struct VertGrid {
    inv_cell: f64,
    heads: Int3Map,
    next: Vec<u32>,
    vids: Vec<u32>,
}

impl VertGrid {
    fn build(pos: &[DVec3], touch_verts: &[u32], cell_size: f64) -> Self {
        let inv = 1.0 / cell_size.max(1e-3);
        let mut g = Self {
            inv_cell: inv,
            heads: Int3Map::with_capacity(touch_verts.len() + 16),
            next: Vec::with_capacity(touch_verts.len()),
            vids: Vec::with_capacity(touch_verts.len()),
        };
        for &vid in touch_verts {
            let p = pos[vid as usize];
            let k = (
                (p.x * inv).floor() as i64,
                (p.y * inv).floor() as i64,
                (p.z * inv).floor() as i64,
            );
            let slot = g.vids.len() as u32;
            let prev = g.heads.get(k).unwrap_or(EMPTY);
            g.heads.insert(k, slot);
            g.next.push(prev);
            g.vids.push(vid);
        }
        g
    }

    fn query_segment(&self, a: DVec3, b: DVec3, out: &mut Vec<u32>) {
        let mn = DVec3 { x: a.x.min(b.x), y: a.y.min(b.y), z: a.z.min(b.z) };
        let mx = DVec3 { x: a.x.max(b.x), y: a.y.max(b.y), z: a.z.max(b.z) };
        let pad = 2e-4;
        let x0 = ((mn.x - pad) * self.inv_cell).floor() as i64;
        let x1 = ((mx.x + pad) * self.inv_cell).floor() as i64;
        let y0 = ((mn.y - pad) * self.inv_cell).floor() as i64;
        let y1 = ((mx.y + pad) * self.inv_cell).floor() as i64;
        let z0 = ((mn.z - pad) * self.inv_cell).floor() as i64;
        let z1 = ((mx.z + pad) * self.inv_cell).floor() as i64;
        if (x1 - x0 + 1) * (y1 - y0 + 1) * (z1 - z0 + 1) > 128 { return; }
        for z in z0..=z1 {
            for y in y0..=y1 {
                for x in x0..=x1 {
                    let mut cur = self.heads.get((x, y, z)).unwrap_or(EMPTY);
                    while cur != EMPTY {
                        out.push(self.vids[cur as usize]);
                        cur = self.next[cur as usize];
                    }
                }
            }
        }
    }
}

/// Welds polygons, heals T-junctions on touching rings only, cancels duplicate faces, builds mesh.
pub(crate) fn build_healed_mesh_fast(polys: &[Poly], touch_flags: &[bool]) -> ShapeMesh {
    let mut map = Int3Map::with_capacity(polys.len() * 2 + 16);
    let mut pos: Vec<DVec3> = Vec::with_capacity(polys.len());
    let mut is_touch_v: Vec<bool> = Vec::with_capacity(polys.len());
    let mut rings: Vec<(Vec<u32>, bool)> = Vec::with_capacity(polys.len());
    for (pi, p) in polys.iter().enumerate() {
        let tf = touch_flags.get(pi).copied().unwrap_or(true);
        let mut ring = Vec::with_capacity(p.verts.len());
        for &v in &p.verts {
            let k = qkey(v);
            let id = match corner_at(&map, v) {
                Some(existing) => existing,
                None => {
                    let nid = pos.len() as u32;
                    pos.push(v);
                    is_touch_v.push(false);
                    map.insert(k, nid);
                    nid
                }
            };
            if tf { is_touch_v[id as usize] = true; }
            if ring.last().copied() != Some(id) { ring.push(id); }
        }
        while ring.len() >= 2 && ring.first() == ring.last() { ring.pop(); }
        if ring.len() < 3 { continue; }
        let p0 = pos[ring[0] as usize];
        let mut area_v = DVec3 { x: 0.0, y: 0.0, z: 0.0 };
        for i in 1..ring.len() - 1 {
            let e1 = pos[ring[i] as usize].sub(p0);
            let e2 = pos[ring[i + 1] as usize].sub(p0);
            area_v = area_v.add(e1.cross(e2));
        }
        if area_v.len_sq() > 1e-18 { rings.push((ring, tf)); }
    }

    let mut touch_verts: Vec<u32> = Vec::new();
    let mut edge_sum = 0.0f64;
    let mut edge_cnt = 0usize;
    for (vi, &tv) in is_touch_v.iter().enumerate() {
        if tv { touch_verts.push(vi as u32); }
    }
    for (ring, tf) in &rings {
        if !*tf { continue; }
        let rn = ring.len();
        for i in 0..rn {
            edge_sum += pos[ring[i] as usize].sub(pos[ring[(i + 1) % rn] as usize]).len();
            edge_cnt += 1;
        }
    }
    let avg_edge = if edge_cnt > 0 { (edge_sum / edge_cnt as f64).clamp(0.02, 2.0) } else { 0.25 };
    let grid = if !touch_verts.is_empty() {
        Some(VertGrid::build(&pos, &touch_verts, avg_edge))
    } else { None };

    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(rings.len() * 2);
    let mut splits: Vec<(f64, u32)> = Vec::new();
    let mut cands: Vec<u32> = Vec::new();
    for (ring, tf) in &rings {
        let rn = ring.len();
        // Skip T-junction scan on untouched triangles that have zero touching vertices.
        let near_touch = *tf || ring.iter().any(|&vi| is_touch_v[vi as usize]);
        if !near_touch || grid.is_none() {
            fan_triangulate(ring, &mut tris);
            continue;
        }
        let g = grid.as_ref().unwrap();
        let mut refined = Vec::with_capacity(rn + 4);
        for i in 0..rn {
            let ia = ring[i];
            let ib = ring[(i + 1) % rn];
            if refined.last().copied() != Some(ia) { refined.push(ia); }
            let a = pos[ia as usize];
            let b = pos[ib as usize];
            let ab = b.sub(a);
            let len_sq = ab.len_sq();
            if len_sq < 1e-10 { continue; }
            cands.clear();
            g.query_segment(a, b, &mut cands);
            splits.clear();
            let edge_len = len_sq.sqrt();
            for &v in &cands {
                if v == ia || v == ib || ring.contains(&v) { continue; }
                let p = pos[v as usize];
                let t = p.sub(a).dot(ab) / len_sq;
                if t * edge_len <= 1e-4 || (1.0 - t) * edge_len <= 1e-4 { continue; }
                let proj = a.add(ab.mul(t));
                if p.sub(proj).len() < 3e-5 { splits.push((t, v)); }
            }
            if splits.len() > 1 {
                splits.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(Ordering::Equal));
            }
            for &(_, v) in &splits {
                if refined.last().copied() != Some(v) { refined.push(v); }
            }
        }
        while refined.len() >= 2 && refined.first() == refined.last() { refined.pop(); }
        let m = refined.len();
        if m > rn {
            let mut sum = DVec3 { x: 0.0, y: 0.0, z: 0.0 };
            for &vi in &refined { sum = sum.add(pos[vi as usize]); }
            let c = sum.mul(1.0 / m as f64);
            let ck = qkey(c);
            let clear = map.get(ck).is_none()
                && refined.iter().all(|&vi| pos[vi as usize].sub(c).len() > 2e-4);
            if clear {
                let cid = pos.len() as u32;
                pos.push(c);
                map.insert(ck, cid);
                for i in 0..m {
                    let (va, vb) = (refined[i], refined[(i + 1) % m]);
                    if va != vb { tris.push([cid, va, vb]); }
                }
            } else {
                fan_triangulate(&refined, &mut tris);
            }
        } else {
            fan_triangulate(&refined, &mut tris);
        }
    }

    // Cancel exact duplicate or opposite-winding triangles using sorted triple key.
    let mut final_tris = cancel_opposing_tris(tris);
    let mut m = ShapeMesh::new();
    m.positions.reserve(pos.len());
    let mut fmap = Int3Map::with_capacity(pos.len() + 16);
    let mut remap = Vec::with_capacity(pos.len());
    for p in pos {
        let v = p.to_v();
        let k = (
            (v.x as f64 * QUANT).round() as i64,
            (v.y as f64 * QUANT).round() as i64,
            (v.z as f64 * QUANT).round() as i64,
        );
        let id = match fmap.get(k) {
            Some(ex) => ex,
            None => {
                let next = m.positions.len() as u32;
                m.positions.push(v);
                fmap.insert(k, next);
                next
            }
        };
        remap.push(id);
    }
    m.indices.reserve(final_tris.len() * 3);
    let mut remapped: Vec<[u32; 3]> = Vec::with_capacity(final_tris.len());
    for [a, b, c] in final_tris.drain(..) {
        let (ra, rb, rc) = (remap[a as usize], remap[b as usize], remap[c as usize]);
        if ra != rb && rb != rc && rc != ra {
            remapped.push([ra, rb, rc]);
        }
    }
    for [ra, rb, rc] in cancel_opposing_tris(remapped) {
        m.indices.extend_from_slice(&[ra, rb, rc]);
    }
    m.recompute_normals_crease(0.7);
    m.apply_box_uvs(1.0);
    m.recompute_tangents();
    m
}

fn cancel_opposing_tris(mut tris: Vec<[u32; 3]>) -> Vec<[u32; 3]> {
    if tris.is_empty() { return tris; }
    let mut keyed: Vec<([u32; 3], [u32; 3])> = tris
        .drain(..)
        .map(|t| {
            let mut s = t;
            s.sort_unstable();
            (s, t)
        })
        .collect();
    keyed.sort_unstable_by_key(|k| k.0);
    let mut out = Vec::with_capacity(keyed.len());
    let mut i = 0;
    while i < keyed.len() {
        let key = keyed[i].0;
        let first = keyed[i].1;
        let mut net = 1i32;
        let mut j = i + 1;
        while j < keyed.len() && keyed[j].0 == key {
            let g = keyed[j].1;
            let same = g == first
                || g == [first[1], first[2], first[0]]
                || g == [first[2], first[0], first[1]];
            net += if same { 1 } else { -1 };
            j += 1;
        }
        if net > 0 { out.push(first); }
        else if net < 0 { out.push([first[0], first[2], first[1]]); }
        i = j;
    }
    out
}

fn fan_triangulate(ring: &[u32], tris: &mut Vec<[u32; 3]>) {
    let m = ring.len();
    for i in 1..m.saturating_sub(1) {
        let (v0, v1, v2) = (ring[0], ring[i], ring[i + 1]);
        if v0 != v1 && v1 != v2 && v2 != v0 { tris.push([v0, v1, v2]); }
    }
}

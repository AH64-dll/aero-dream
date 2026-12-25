//! Secondary vertex-welding, T-junction healing, and opposing-triangle cancellation for CSG.
use crate::boolean::{DVec3, Poly};
use crate::mesh::ShapeMesh;
use aero_math::Vec3;
use std::collections::BTreeMap;

pub(crate) fn build_healed_mesh(polys: &[Poly]) -> ShapeMesh {
    const QUANT: f64 = 1e4;
    let mut map: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
    let mut pos: Vec<DVec3> = Vec::new();
    let mut add = |p: DVec3| -> u32 {
        let key = (
            (p.x * QUANT).round() as i64,
            (p.y * QUANT).round() as i64,
            (p.z * QUANT).round() as i64,
        );
        *map.entry(key).or_insert_with(|| {
            let id = pos.len() as u32;
            pos.push(p);
            id
        })
    };

    let mut rings: Vec<Vec<u32>> = Vec::with_capacity(polys.len());
    for p in polys {
        let mut ring = Vec::with_capacity(p.verts.len());
        for &v in &p.verts {
            let id = add(v);
            if ring.last().copied() != Some(id) {
                ring.push(id);
            }
        }
        while ring.len() >= 2 && ring.first() == ring.last() {
            ring.pop();
        }
        if ring.len() >= 3 {
            rings.push(ring);
        }
    }
    drop(add);
    // Discard zero-area collinear sliver rings so they cannot emit unsplit/duplicate edges.
    rings.retain(|ring| {
        let p0 = pos[ring[0] as usize];
        let mut area_vec = DVec3 { x: 0.0, y: 0.0, z: 0.0 };
        for i in 1..ring.len() - 1 {
            let e1 = pos[ring[i] as usize].sub(p0);
            let e2 = pos[ring[i + 1] as usize].sub(p0);
            area_vec = area_vec.add(e1.cross(e2));
        }
        area_vec.len_sq() > 1e-12
    });

    let orig_pos_len = pos.len();
    let mut tris: Vec<[u32; 3]> = Vec::new();
    let mut splits: Vec<(f64, u32)> = Vec::new();
    for ring in &rings {
        let mut refined = Vec::with_capacity(ring.len() + 4);
        let rn = ring.len();
        for i in 0..rn {
            let ia = ring[i];
            let ib = ring[(i + 1) % rn];
            if refined.last().copied() != Some(ia) {
                refined.push(ia);
            }
            let a = pos[ia as usize];
            let b = pos[ib as usize];
            let ab = b.sub(a);
            let len_sq = ab.len_sq();
            if len_sq < 1e-10 {
                continue;
            }
            splits.clear();
            for (vi, &p) in pos[..orig_pos_len].iter().enumerate() {
                let v = vi as u32;
                if v == ia || v == ib || ring.contains(&v) {
                    continue;
                }
                let t = p.sub(a).dot(ab) / len_sq;
                if t <= 1e-4 || t >= 1.0 - 1e-4 {
                    continue;
                }
                let proj = a.add(ab.mul(t));
                if p.sub(proj).len() < 1e-4 {
                    splits.push((t, v));
                }
            }
            splits.sort_by(|x, y| x.0.partial_cmp(&y.0).unwrap_or(std::cmp::Ordering::Equal));
            for &(_, v) in &splits {
                if refined.last().copied() != Some(v) {
                    refined.push(v);
                }
            }
        }
        while refined.len() >= 2 && refined.first() == refined.last() {
            refined.pop();
        }
        let m = refined.len();
        if m > rn {
            let mut sum = DVec3 { x: 0.0, y: 0.0, z: 0.0 };
            for &vi in &refined {
                sum = sum.add(pos[vi as usize]);
            }
            let c = sum.mul(1.0 / m as f64);
            let ckey = (
                (c.x * QUANT).round() as i64,
                (c.y * QUANT).round() as i64,
                (c.z * QUANT).round() as i64,
            );
            let c_clear = !map.contains_key(&ckey)
                && refined.iter().all(|&vi| pos[vi as usize].sub(c).len() > 2e-4);
            if c_clear {
                let cid = pos.len() as u32;
                pos.push(c);
                map.insert(ckey, cid);
                for i in 0..m {
                    let (a, b) = (refined[i], refined[(i + 1) % m]);
                    if a != b {
                        tris.push([cid, a, b]);
                    }
                }
            } else {
                fan_triangulate(&refined, &mut tris);
            }
        } else {
            fan_triangulate(&refined, &mut tris);
        }
    }

    // Cancel exact duplicate or opposite-winding triangle pairs.
    let mut seen: BTreeMap<[u32; 3], Vec<[u32; 3]>> = BTreeMap::new();
    for tri in tris {
        let mut s = tri;
        s.sort_unstable();
        seen.entry(s).or_default().push(tri);
    }
    let mut final_tris = Vec::with_capacity(seen.len());
    for (_, group) in seen {
        if group.len() == 1 {
            final_tris.push(group[0]);
        } else {
            let first = group[0];
            let mut net = 0i32;
            for &g in &group {
                let same = g == first
                    || g == [first[1], first[2], first[0]]
                    || g == [first[2], first[0], first[1]];
                net += if same { 1 } else { -1 };
            }
            if net > 0 {
                final_tris.push(first);
            } else if net < 0 {
                final_tris.push([first[0], first[2], first[1]]);
            }
        }
    }

    let mut m = ShapeMesh::new();
    let pos_f32: Vec<Vec3> = pos.into_iter().map(|p| p.to_v()).collect();
    let mut fmap: BTreeMap<(i64, i64, i64), u32> = BTreeMap::new();
    let mut remap = Vec::with_capacity(pos_f32.len());
    for p in pos_f32 {
        let key = (
            (p.x * 1e4).round() as i64,
            (p.y * 1e4).round() as i64,
            (p.z * 1e4).round() as i64,
        );
        let id = *fmap.entry(key).or_insert_with(|| {
            let next = m.positions.len() as u32;
            m.positions.push(p);
            next
        });
        remap.push(id);
    }
    for [a, b, c] in final_tris {
        let (ra, rb, rc) = (remap[a as usize], remap[b as usize], remap[c as usize]);
        if ra != rb && rb != rc && rc != ra {
            m.indices.extend_from_slice(&[ra, rb, rc]);
        }
    }
    m.recompute_normals_crease(0.7);
    m.apply_box_uvs(1.0);
    m.recompute_tangents();
    m
}

fn fan_triangulate(ring: &[u32], tris: &mut Vec<[u32; 3]>) {
    let m = ring.len();
    for i in 1..m.saturating_sub(1) {
        let (v0, v1, v2) = (ring[0], ring[i], ring[i + 1]);
        if v0 != v1 && v1 != v2 && v2 != v0 {
            tris.push([v0, v1, v2]);
        }
    }
}

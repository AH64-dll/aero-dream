//! Fast deterministic parallel Morton sorting and cluster cutting.
use crate::topology::SyncPtr;
pub use crate::topology::{compute_places, is_closed_mesh};
use crate::types::{Cluster, Cut, MOST_TRIANGLES, MOST_VERTICES};
use aero_jobs::Pool;
use aero_math::{Aabb, Vec3, Vec4};

const BUCKETS: usize = 256;
const CHUNK_TRIS: usize = 16_384;

pub(crate) struct ChunkOut {
    pub clusters: Vec<Cluster>,
    pub corners: Vec<u32>,
    pub triangles: Vec<u32>,
    pub materials: Vec<u32>,
}

/// Sorts triangles by `(material_id, morton30)` in parallel and cuts them into clusters.
pub(crate) fn cut_initial(
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    materials: &[u32],
    cone_works: bool,
    out: &mut Cut,
    pool: &Pool,
) -> Vec<u32> {
    let nt = triangles.len();
    let bounds = out.bounds;
    let inv_size = 1.0 / (bounds.half().max_element().max(1e-9) * 2.0);
    let bmin = bounds.min;
    let mut keys = vec![(0u32, 0u32, 0u32); nt];
    let use_dir = nt <= 24;
    pool.slices(&mut keys, 16_384, |start, slice| {
        for (i, slot) in slice.iter_mut().enumerate() {
            let ti = start + i;
            let t = triangles[ti];
            let (a, b, c) = (positions[t[0] as usize], positions[t[1] as usize], positions[t[2] as usize]);
            let mid = ((a + b + c) * (1.0 / 3.0) - bmin) * inv_size;
            let m = spread10(mid.x) | (spread10(mid.y) << 1) | (spread10(mid.z) << 2);
            let way = if use_dir {
                let n = (b - a).cross(c - a);
                let side = n.abs().max_element();
                let axis = if n.x.abs() == side { 0 } else if n.y.abs() == side { 2 } else { 4 };
                ((axis + (n.x + n.y + n.z < 0.0) as u32) << 30) >> 1
            } else {
                0
            };
            *slot = (materials[ti], way | m, ti as u32);
        }
    });
    parallel_sort_keys(&mut keys, pool);

    let mut ranges: Vec<(u32, usize, usize)> = Vec::new();
    let mut pos = 0usize;
    while pos < nt {
        let mat = keys[pos].0;
        let mut end = pos + 1;
        while end < nt && keys[end].0 == mat && (end - pos) < CHUNK_TRIS {
            end += 1;
        }
        ranges.push((mat, pos, end));
        pos = end;
    }

    let mut chunk_outs: Vec<ChunkOut> = ranges
        .iter()
        .map(|_| ChunkOut {
            clusters: Vec::new(),
            corners: Vec::new(),
            triangles: Vec::new(),
            materials: Vec::new(),
        })
        .collect();

    let nv = positions.len();
    let keys_ref = &keys;
    pool.slices(&mut chunk_outs, 1, |start, out_slice| {
        let (mat, s, e) = ranges[start];
        let co = &mut out_slice[0];
        let mut local = vec![0u32; nv];
        let mut stamp = vec![0u32; nv];
        let mut gen = 1u32;
        let mut corners: Vec<u32> = Vec::with_capacity(MOST_VERTICES);
        let mut tris: Vec<[u32; 3]> = Vec::with_capacity(MOST_TRIANGLES);
        let mut pts: Vec<Vec3> = Vec::with_capacity(MOST_VERTICES);
        for &(_, _, ti) in &keys_ref[s..e] {
            push_tri(
                positions, triangles[ti as usize], mat, cone_works,
                &mut local, &mut stamp, &mut gen, &mut corners, &mut tris, &mut pts, co,
            );
        }
        flush_cluster(positions, mat, cone_works, &mut corners, &mut tris, &mut pts, co);
    });

    let mut cluster_mats = Vec::new();
    for co in chunk_outs {
        let cv = out.corners.len() as u32;
        let ct = out.triangles.len() as u32;
        for mut c in co.clusters {
            c.first_vertex += cv;
            c.first_triangle += ct;
            out.clusters.push(c);
        }
        out.corners.extend_from_slice(&co.corners);
        out.triangles.extend_from_slice(&co.triangles);
        cluster_mats.extend_from_slice(&co.materials);
    }
    cluster_mats
}

/// Cuts a small group's triangle list into clusters with a shared stamp buffer.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cut_group_triangles(
    positions: &[Vec3],
    triangles: &[[u32; 3]],
    material: u32,
    cone_works: bool,
    own: Vec4,
    own_error: f32,
    local_remap: &mut Vec<u32>,
    stamp: &mut Vec<u32>,
    stamp_gen: &mut u32,
    co: &mut ChunkOut,
) {
    if triangles.is_empty() {
        return;
    }
    let mut bb = Aabb::EMPTY;
    for t in triangles {
        for &v in t {
            let p = positions[v as usize];
            bb.min = bb.min.min(p);
            bb.max = bb.max.max(p);
        }
    }
    let inv = 1.0 / (bb.half().max_element().max(1e-9) * 2.0);
    let mut order: Vec<(u32, u32)> = Vec::with_capacity(triangles.len());
    for (i, t) in triangles.iter().enumerate() {
        let (a, b, c) = (positions[t[0] as usize], positions[t[1] as usize], positions[t[2] as usize]);
        let mid = ((a + b + c) * (1.0 / 3.0) - bb.min) * inv;
        order.push((spread10(mid.x) | (spread10(mid.y) << 1) | (spread10(mid.z) << 2), i as u32));
    }
    order.sort_unstable();

    let mut corners: Vec<u32> = Vec::with_capacity(MOST_VERTICES);
    let mut tris: Vec<[u32; 3]> = Vec::with_capacity(MOST_TRIANGLES);
    let mut pts: Vec<Vec3> = Vec::with_capacity(MOST_VERTICES);
    let start_cl = co.clusters.len();
    *stamp_gen = stamp_gen.wrapping_add(1);
    if *stamp_gen == 0 {
        stamp.fill(0);
        *stamp_gen = 1;
    }
    for (_, ti) in order {
        let three = triangles[ti as usize];
        let max_v = three[0].max(three[1]).max(three[2]) as usize;
        if max_v >= stamp.len() {
            stamp.resize(max_v + 1, 0);
            local_remap.resize(max_v + 1, 0);
        }
        push_tri(
            positions, three, material, cone_works,
            local_remap, stamp, stamp_gen, &mut corners, &mut tris, &mut pts, co,
        );
    }
    flush_cluster(positions, material, cone_works, &mut corners, &mut tris, &mut pts, co);
    for c in &mut co.clusters[start_cl..] {
        c.own = own;
        c.own_error = own_error;
    }
}

#[allow(clippy::too_many_arguments)]
fn push_tri(
    positions: &[Vec3],
    three: [u32; 3],
    mat: u32,
    cone_works: bool,
    local: &mut [u32],
    stamp: &mut [u32],
    gen: &mut u32,
    corners: &mut Vec<u32>,
    tris: &mut Vec<[u32; 3]>,
    pts: &mut Vec<Vec3>,
    co: &mut ChunkOut,
) {
    let mut new_cnt = 0usize;
    for k in 0..3 {
        let v = three[k];
        if !(0..k).any(|j| three[j] == v) && stamp[v as usize] != *gen {
            new_cnt += 1;
        }
    }
    if corners.len() + new_cnt > MOST_VERTICES || tris.len() == MOST_TRIANGLES {
        flush_cluster(positions, mat, cone_works, corners, tris, pts, co);
        *gen = gen.wrapping_add(1);
        if *gen == 0 {
            stamp.fill(0);
            *gen = 1;
        }
    }
    let mut loc = [0u32; 3];
    for k in 0..3 {
        let v = three[k] as usize;
        if stamp[v] != *gen {
            stamp[v] = *gen;
            local[v] = corners.len() as u32;
            corners.push(three[k]);
        }
        loc[k] = local[v];
    }
    tris.push(loc);
}

fn flush_cluster(
    positions: &[Vec3],
    material: u32,
    cone_works: bool,
    corners: &mut Vec<u32>,
    tris: &mut Vec<[u32; 3]>,
    pts: &mut Vec<Vec3>,
    co: &mut ChunkOut,
) {
    if tris.is_empty() {
        return;
    }
    pts.clear();
    let mut bb = Aabb::EMPTY;
    for &v in corners.iter() {
        let p = positions[v as usize];
        pts.push(p);
        bb.min = bb.min.min(p);
        bb.max = bb.max.max(p);
    }
    let center = bb.center();
    let mut max_d2 = 0.0f32;
    for &p in pts.iter() {
        max_d2 = max_d2.max((p - center).length_squared());
    }
    let radius = max_d2.sqrt() * 1.0001;
    let mut nsum = Vec3::ZERO;
    for t in tris.iter() {
        let n = (pts[t[1] as usize] - pts[t[0] as usize]).cross(pts[t[2] as usize] - pts[t[0] as usize]);
        let l2 = n.length_squared();
        if l2 > 0.0 && l2.is_finite() {
            nsum += n / l2.sqrt();
        }
    }
    let axis = nsum.normalize_or(Vec3::Y);
    let mut least = 1.0f32;
    if cone_works {
        for t in tris.iter() {
            let n = (pts[t[1] as usize] - pts[t[0] as usize]).cross(pts[t[2] as usize] - pts[t[0] as usize]);
            let l2 = n.length_squared();
            if l2 > 0.0 && l2.is_finite() {
                least = least.min((n / l2.sqrt()).dot(axis));
            }
        }
    }
    let sine = if cone_works && least > 0.1 { (1.0 - least * least).max(0.0).sqrt() } else { 1.0 };
    co.clusters.push(Cluster {
        sphere: center.extend(radius),
        cone: axis.extend(sine),
        first_vertex: co.corners.len() as u32,
        first_triangle: co.triangles.len() as u32,
        vertices: corners.len() as u32,
        triangles: tris.len() as u32,
        own: center.extend(radius),
        above: Vec4::ZERO,
        own_error: 0.0,
        above_error: f32::MAX,
    });
    co.materials.push(material);
    co.corners.append(corners);
    for [a, b, c] in tris.drain(..) {
        co.triangles.push(a | (b << 8) | (c << 16));
    }
}

fn parallel_sort_keys(keys: &mut [(u32, u32, u32)], pool: &Pool) {
    let n = keys.len();
    if n <= 4096 {
        keys.sort_unstable();
        return;
    }
    let first_mat = keys[0].0;
    let single_mat = keys.iter().all(|k| k.0 == first_mat);
    if !single_mat {
        // Bucket deterministically by material id, then sort each material slice in parallel.
        let mut mats: Vec<u32> = keys.iter().map(|k| k.0).collect();
        mats.sort_unstable();
        mats.dedup();
        if mats.len() <= 256 {
            let mut counts = vec![0usize; mats.len()];
            for &k in keys.iter() {
                if let Ok(mi) = mats.binary_search(&k.0) {
                    counts[mi] += 1;
                }
            }
            let mut offsets = vec![0usize; mats.len() + 1];
            for i in 0..mats.len() {
                offsets[i + 1] = offsets[i] + counts[i];
            }
            let mut wp = offsets.clone();
            let mut buf = vec![(0u32, 0u32, 0u32); n];
            for &k in keys.iter() {
                if let Ok(mi) = mats.binary_search(&k.0) {
                    buf[wp[mi]] = k;
                    wp[mi] += 1;
                }
            }
            let bptr = SyncPtr(buf.as_mut_ptr());
            pool.run(mats.len(), 1, &|range| {
                for m in range {
                    let (s, e) = (offsets[m], offsets[m + 1]);
                    if e - s > 1 {
                        let slice = unsafe { std::slice::from_raw_parts_mut(bptr.get().add(s), e - s) };
                        slice.sort_unstable();
                    }
                }
            });
            keys.copy_from_slice(&buf);
            return;
        }
        keys.sort_unstable();
        return;
    }
    let mut counts = [0usize; BUCKETS];
    let bkt = |k: (u32, u32, u32)| (k.1 >> 22) as usize & 255;
    for &k in keys.iter() {
        counts[bkt(k)] += 1;
    }
    let mut offsets = [0usize; BUCKETS + 1];
    for i in 0..BUCKETS {
        offsets[i + 1] = offsets[i] + counts[i];
    }
    let mut write_pos = offsets;
    let mut buf = vec![(0u32, 0u32, 0u32); n];
    for &k in keys.iter() {
        let bi = bkt(k);
        buf[write_pos[bi]] = k;
        write_pos[bi] += 1;
    }
    let bptr = SyncPtr(buf.as_mut_ptr());
    pool.run(BUCKETS, 1, &|range| {
        for b in range {
            let (s, e) = (offsets[b], offsets[b + 1]);
            if e - s > 1 {
                let slice = unsafe { std::slice::from_raw_parts_mut(bptr.get().add(s), e - s) };
                slice.sort_unstable();
            }
        }
    });
    keys.copy_from_slice(&buf);
}

#[inline]
fn spread10(v: f32) -> u32 {
    let mut n = (v.clamp(0.0, 1.0) * 1023.0) as u32;
    n = (n | (n << 16)) & 0x0300_00ff;
    n = (n | (n << 8)) & 0x0300_f00f;
    n = (n | (n << 4)) & 0x030c_30c3;
    (n | (n << 2)) & 0x0924_9249
}

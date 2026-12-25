//! Repeatable, parallel thermal and hydraulic erosion operating on `TerrainTile`.
use crate::heightfield::TerrainTile;
use aero_jobs::Pool;
use aero_math::Rng;

/// Parallel, thread-count-invariant thermal talus slip erosion (Jacobi double-buffered).
pub fn thermal_erosion(tile: &mut TerrainTile, iterations: usize, talus: f32, rate: f32, pool: &Pool) {
    let s = tile.size;
    if s < 3 || iterations == 0 {
        return;
    }
    let tal = talus.max(0.0);
    let rt = rate.clamp(0.0, 0.5);
    let mut delta = vec![0.0f32; s * s];
    let mut snap = vec![0.0f32; s * s];
    let src = &mut tile.heights;

    for _ in 0..iterations {
        snap.copy_from_slice(src);
        let snap_ref = &snap;
        pool.slices(&mut delta, (s * 8).max(1), |start, piece| {
            for (k, slot) in piece.iter_mut().enumerate() {
                let idx = start + k;
                let ix = idx % s;
                let iz = idx / s;
                let h = snap_ref[idx];
                let mut acc = 0.0f32;
                // Push downhill material out and pull uphill excess in so mass is conserved.
                for (dx, dz) in [(-1isize, 0isize), (1, 0), (0, -1), (0, 1)] {
                    let nx = ix as isize + dx;
                    let nz = iz as isize + dz;
                    if nx < 0 || nz < 0 || nx >= s as isize || nz >= s as isize {
                        continue;
                    }
                    let nh = snap_ref[nz as usize * s + nx as usize];
                    let diff = h - nh;
                    if diff > tal {
                        acc -= (diff - tal) * 0.25 * rt;
                    } else if -diff > tal {
                        acc += (-diff - tal) * 0.25 * rt;
                    }
                }
                *slot = acc;
            }
        });
        for i in 0..src.len() {
            src[i] += delta[i];
        }
    }
}

/// Deterministic hydraulic droplet erosion that carves channels and records wetness.
/// Splits droplets into fixed chunks accumulated deterministically so thread count never changes bits.
pub fn hydraulic_erosion(tile: &mut TerrainTile, droplets: usize, seed: u64, pool: &Pool) {
    let s = tile.size;
    if s < 4 || droplets == 0 {
        return;
    }
    const CHUNK: usize = 256;
    let num_chunks = droplets.div_ceil(CHUNK);
    let base_h = tile.heights.clone();
    let max_coord = (s - 2) as f32;
    // Pack mutable chunk delta buffers into one slice per chunk for `pool.slices`.
    let n = s * s;
    let mut dh_all = vec![0.0f32; num_chunks * n];

    // Parallelize over chunks with identical independent initial snapshot `base_h`.
    pool.slices(&mut dh_all, n, |start, dh| {
        let ci = start / n;
        let first_d = ci * CHUNK;
        let count_d = (droplets - first_d).min(CHUNK);
        for k in 0..count_d {
            let mut rng = Rng::new(seed ^ ((first_d + k) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
            let mut px = rng.range(1.0, max_coord);
            let mut pz = rng.range(1.0, max_coord);
            let mut dir_x = 0.0f32;
            let mut dir_z = 0.0f32;
            let mut speed = 1.0f32;
            let mut water = 1.0f32;
            let mut sed = 0.0f32;

            for _ in 0..32 {
                let ix = px.floor() as usize;
                let iz = pz.floor() as usize;
                if ix >= s - 1 || iz >= s - 1 {
                    break;
                }
                let fx = px - ix as f32;
                let fz = pz - iz as f32;
                let i00 = iz * s + ix;
                let h00 = base_h[i00] + dh[i00];
                let h10 = base_h[i00 + 1] + dh[i00 + 1];
                let h01 = base_h[i00 + s] + dh[i00 + s];
                let h11 = base_h[i00 + s + 1] + dh[i00 + s + 1];
                let gx = (h10 - h00) * (1.0 - fz) + (h11 - h01) * fz;
                let gz = (h01 - h00) * (1.0 - fx) + (h11 - h10) * fx;
                let old_h = (h00 * (1.0 - fx) + h10 * fx) * (1.0 - fz) + (h01 * (1.0 - fx) + h11 * fx) * fz;

                dir_x = dir_x * 0.25 - gx * 0.75;
                dir_z = dir_z * 0.25 - gz * 0.75;
                let len = (dir_x * dir_x + dir_z * dir_z).sqrt();
                if len < 1e-6 {
                    break;
                }
                dir_x /= len;
                dir_z /= len;
                px += dir_x;
                pz += dir_z;
                if px < 1.0 || pz < 1.0 || px >= max_coord || pz >= max_coord {
                    break;
                }
                let nix = px.floor() as usize;
                let niz = pz.floor() as usize;
                let nfx = px - nix as f32;
                let nfz = pz - niz as f32;
                let ni = niz * s + nix;
                let nh = ((base_h[ni] + dh[ni]) * (1.0 - nfx) + (base_h[ni + 1] + dh[ni + 1]) * nfx)
                    * (1.0 - nfz)
                    + ((base_h[ni + s] + dh[ni + s]) * (1.0 - nfx)
                        + (base_h[ni + s + 1] + dh[ni + s + 1]) * nfx)
                        * nfz;
                let delta_h = nh - old_h;
                let cap = ((-delta_h).max(0.02)) * speed * water * 4.0;
                if sed > cap || delta_h > 0.0 {
                    let dep = if delta_h > 0.0 {
                        delta_h.min(sed)
                    } else {
                        (sed - cap) * 0.3
                    };
                    sed -= dep;
                    dh[i00] += dep * (1.0 - fx) * (1.0 - fz);
                    dh[i00 + 1] += dep * fx * (1.0 - fz);
                    dh[i00 + s] += dep * (1.0 - fx) * fz;
                    dh[i00 + s + 1] += dep * fx * fz;
                } else {
                    let ero = ((cap - sed) * 0.3).min(-delta_h.min(0.0) + 0.02);
                    sed += ero;
                    dh[i00] -= ero * (1.0 - fx) * (1.0 - fz);
                    dh[i00 + 1] -= ero * fx * (1.0 - fz);
                    dh[i00 + s] -= ero * (1.0 - fx) * fz;
                    dh[i00 + s + 1] -= ero * fx * fz;
                }
                speed = (speed * speed + (-delta_h).max(0.0) * 4.0).sqrt().clamp(0.1, 8.0);
                water *= 0.96;
            }
        }
    });

    // Reduce chunk height deltas in fixed chunk order for exact bit-level repeatability.
    let inv = 1.0 / (num_chunks.max(1) as f32).sqrt();
    for ci in 0..num_chunks {
        let base = ci * n;
        for i in 0..n {
            let d = dh_all[base + i] * inv;
            tile.heights[i] += d;
            if d < 0.0 {
                tile.wetness[i] = (tile.wetness[i] + (-d) * 2.0).clamp(0.0, 1.0);
            }
        }
    }
}

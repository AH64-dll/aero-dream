//! Built-in `TerrainKind` heightfield generator using the cached coarse drainage map and 4 m macro lattice.
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::landforms::{fine_detail, macro_base};
use crate::macro_map::MacroMap;
use aero_jobs::Pool;

impl TerrainTile {
    /// Generates a deterministic tile using a built-in [`TerrainKind`] preset and cached macro drainage map.
    pub fn generate_kind(
        tx: i32,
        tz: i32,
        size: usize,
        cell_size: f32,
        margin: usize,
        kind: TerrainKind,
        max_height: f32,
        seed: u32,
        pool: &Pool,
    ) -> Self {
        let s = size.clamp(5, 1025) + 2 * margin;
        let cs = cell_size.max(0.05);
        let spans = (s - 2 * margin - 1) as i64;
        let base_wx = tx as i64 * spans - margin as i64;
        let base_wz = tz as i64 * spans - margin as i64;
        let total = s * s;
        if matches!(kind, TerrainKind::Flat) {
            return Self {
                tx, tz, size: s, cell_size: cs, margin,
                heights: vec![0.0; total], wetness: vec![0.0; total],
                flow: vec![0.0; total], deposit: vec![0.0; total],
                paint_layer: vec![0; total], paint_amount: vec![0.0; total],
            };
        }
        let macro_map = MacroMap::get(kind, seed, max_height);
        // Evaluate low-frequency `macro_base` on a global 4 m lattice and interpolate bilinearly when `cs < 4.0`.
        // Lattice indices depend only on world coords, keeping tile borders bit-identical at every LOD.
        const BASE_STEP: f32 = 4.0;
        let use_lattice = cs < BASE_STEP * 0.99;
        let min_wx = base_wx as f32 * cs;
        let min_wz = base_wz as f32 * cs;
        let max_wx = (base_wx + (s - 1) as i64) as f32 * cs;
        let max_wz = (base_wz + (s - 1) as i64) as f32 * cs;
        let gx0 = (min_wx / BASE_STEP).floor() as i32;
        let gz0 = (min_wz / BASE_STEP).floor() as i32;
        let gw = ((max_wx / BASE_STEP).ceil() as i32 - gx0 + 1).max(2) as usize;
        let gh = ((max_wz / BASE_STEP).ceil() as i32 - gz0 + 1).max(2) as usize;
        let mut lat_h = Vec::new();
        let mut lat_w = Vec::new();
        let mut lat_d = Vec::new();
        if use_lattice {
            lat_h.resize(gw * gh, 0.0f32);
            lat_w.resize(gw * gh, 0.0f32);
            lat_d.resize(gw * gh, 0.0f32);
            for lz in 0..gh {
                let wz = (gz0 + lz as i32) as f32 * BASE_STEP;
                for lx in 0..gw {
                    let wx = (gx0 + lx as i32) as f32 * BASE_STEP;
                    let mb = macro_base(kind, wx, wz, max_height, seed);
                    let li = lz * gw + lx;
                    lat_h[li] = mb.height;
                    lat_w[li] = mb.wet_hint;
                    lat_d[li] = mb.scree_hint;
                }
            }
        }
        let mut heights = vec![0.0f32; total];
        let mut wetness = vec![0.0f32; total];
        let mut flow = vec![0.0f32; total];
        let mut deposit = vec![0.0f32; total];
        let threads = pool.threads().max(1);
        let grain = (total / threads).max(s);
        let mut rows: Vec<(usize, &mut [f32], &mut [f32], &mut [f32], &mut [f32])> = Vec::new();
        let (mut hr, mut wr, mut fr, mut dr) = (&mut heights[..], &mut wetness[..], &mut flow[..], &mut deposit[..]);
        let mut off = 0usize;
        while !hr.is_empty() {
            let take = grain.min(hr.len());
            let (hc, hrest) = hr.split_at_mut(take);
            let (wc, wrest) = wr.split_at_mut(take);
            let (fc, frest) = fr.split_at_mut(take);
            let (dc, drest) = dr.split_at_mut(take);
            rows.push((off, hc, wc, fc, dc));
            (hr, wr, fr, dr) = (hrest, wrest, frest, drest);
            off += take;
        }
        let (lh_ref, lw_ref, ld_ref) = (&lat_h, &lat_w, &lat_d);
        let bilerp = |grid: &[f32], wx: f32, wz: f32| -> f32 {
            let fx = (wx / BASE_STEP) - gx0 as f32;
            let fz = (wz / BASE_STEP) - gz0 as f32;
            let x0 = (fx.floor() as isize).clamp(0, gw as isize - 2) as usize;
            let z0 = (fz.floor() as isize).clamp(0, gh as isize - 2) as usize;
            let u = (fx - x0 as f32).clamp(0.0, 1.0);
            let v = (fz - z0 as f32).clamp(0.0, 1.0);
            let r0 = z0 * gw + x0;
            let r1 = r0 + gw;
            let a = grid[r0] + (grid[r0 + 1] - grid[r0]) * u;
            let b = grid[r1] + (grid[r1 + 1] - grid[r1]) * u;
            a + (b - a) * v
        };
        pool.slices(&mut rows, 1, |_, chunks| {
            for (start, hc, wc, fc, dc) in chunks.iter_mut() {
                for k in 0..hc.len() {
                    let idx = *start + k;
                    let ix = idx % s;
                    let iz = idx / s;
                    let wx = (base_wx + ix as i64) as f32 * cs;
                    let wz = (base_wz + iz as i64) as f32 * cs;
                    let (bh, bw, bd) = if use_lattice {
                        (bilerp(lh_ref, wx, wz), bilerp(lw_ref, wx, wz), bilerp(ld_ref, wx, wz))
                    } else {
                        let b = macro_base(kind, wx, wz, max_height, seed);
                        (b.height, b.wet_hint, b.scree_hint)
                    };
                    let m = macro_map.sample(wx, wz);
                    let detail = fine_detail(kind, wx, wz, max_height, seed, m.slope, m.flow, m.deposit);
                    let h = bh + m.delta_h + detail;
                    hc[k] = if h.is_finite() { h } else { 0.0 };
                    let mut w = bw.max(m.wetness);
                    if matches!(kind, TerrainKind::Islands) && hc[k] < 0.5 {
                        w = w.max(((0.5 - hc[k]) / 2.0 + 0.5).clamp(0.0, 1.0));
                    }
                    wc[k] = w.clamp(0.0, 1.0);
                    fc[k] = m.flow;
                    dc[k] = bd.max(m.deposit).clamp(0.0, 1.0);
                }
            }
        });
        Self {
            tx, tz, size: s, cell_size: cs, margin,
            heights, wetness, flow, deposit,
            paint_layer: vec![0; total], paint_amount: vec![0.0; total],
        }
    }
}

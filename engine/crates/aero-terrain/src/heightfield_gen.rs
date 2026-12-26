//! Built-in `TerrainKind` heightfield generator reading the 1024x1024 eroded `MacroMap`
//! via C2 bicubic B-spline (seamless non-repeating transition beyond 1.75 km) plus smooth
//! slope-, flow-, and deposit-driven surface detail.
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::landforms::{fine_detail, macro_base};
use crate::macro_map::MacroMap;
use aero_jobs::Pool;

impl TerrainTile {
    /// Generates a deterministic tile from a built-in [`TerrainKind`] and its cached eroded field.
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
                curvature: vec![0.0; total],
                paint_layer: vec![0; total], paint_amount: vec![0.0; total],
            };
        }
        let macro_map = MacroMap::get(kind, seed, max_height);
        let mut heights = vec![0.0f32; total];
        let mut wetness = vec![0.0f32; total];
        let mut flow = vec![0.0f32; total];
        let mut deposit = vec![0.0f32; total];
        let mut curvature = vec![0.0f32; total];
        let threads = pool.threads().max(1);
        let grain = (total / threads).max(s);
        let mut rows: Vec<(usize, &mut [f32], &mut [f32], &mut [f32], &mut [f32], &mut [f32])> = Vec::new();
        let (mut hr, mut wr, mut fr, mut dr, mut cr) = (
            &mut heights[..], &mut wetness[..], &mut flow[..], &mut deposit[..], &mut curvature[..],
        );
        let mut off = 0usize;
        while !hr.is_empty() {
            let take = grain.min(hr.len());
            let (hc, hrest) = hr.split_at_mut(take);
            let (wc, wrest) = wr.split_at_mut(take);
            let (fc, frest) = fr.split_at_mut(take);
            let (dc, drest) = dr.split_at_mut(take);
            let (cc, crest) = cr.split_at_mut(take);
            rows.push((off, hc, wc, fc, dc, cc));
            (hr, wr, fr, dr, cr) = (hrest, wrest, frest, drest, crest);
            off += take;
        }
        pool.slices(&mut rows, 1, |_, chunks| {
            for (start, hc, wc, fc, dc, cc) in chunks.iter_mut() {
                for k in 0..hc.len() {
                    let idx = *start + k;
                    let ix = idx % s;
                    let iz = idx / s;
                    let wx = (base_wx + ix as i64) as f32 * cs;
                    let wz = (base_wz + iz as i64) as f32 * cs;
                    let m = macro_map.sample(wx, wz);
                    // Inside the 4.096 km eroded field, use its C2 B-spline height directly;
                    // beyond ~1.76 km crossfade smoothly to endless non-repeating `macro_base`.
                    let (bh, bw, bd) = if m.inside >= 0.999 {
                        (m.height, 0.0, 0.0)
                    } else {
                        let b = macro_base(kind, wx, wz, max_height, seed);
                        let t = m.inside;
                        (b.height + (m.height - b.height) * t, b.wet_hint * (1.0 - t), b.scree_hint * (1.0 - t))
                    };
                    let detail = fine_detail(kind, wx, wz, max_height, seed, m.slope, m.flow, m.deposit);
                    let h = bh + detail;
                    hc[k] = if h.is_finite() { h } else { 0.0 };
                    let mut w = bw.max(m.wetness);
                    if matches!(kind, TerrainKind::Islands) && hc[k] < 0.5 {
                        w = w.max(((0.5 - hc[k]) / 2.0 + 0.5).clamp(0.0, 1.0));
                    }
                    wc[k] = w.clamp(0.0, 1.0);
                    fc[k] = m.flow;
                    dc[k] = bd.max(m.deposit).clamp(0.0, 1.0);
                    cc[k] = m.curvature.clamp(-1.0, 1.0);
                }
            }
        });
        Self {
            tx, tz, size: s, cell_size: cs, margin,
            heights, wetness, flow, deposit, curvature,
            paint_layer: vec![0; total], paint_amount: vec![0.0; total],
        }
    }
}

//! What no longer stands over its supports tips over.
use aero_math::{Aabb, Vec3};
use aero_world::Entity;

impl crate::Mechanics {
    /// Releases ungrounded resting slabs/walls whose loaded CoM falls outside their supports,
    /// AND tips isolated slender brick/stone chimneys left standing after a blast.
    pub(crate) fn release_unstable(&mut self, broke: &mut Vec<(Entity, Entity, Vec3)>) {
        let gravity = self.last_gravity.abs().max(0.1);
        let mut tip_list: Vec<(u32, Entity, Vec3, Option<Vec<u32>>)> = Vec::new();
        let mut weighed: Vec<u32> = Vec::new();
        for (&idx, r) in &self.rubble {
            if !r.is_fixed || r.is_weighed { continue; }
            if r.grounded.iter().any(|&g| g) {
                // Only inspect opened, unsettled walls for orphaned slender chimneys/overhanging stubs.
                if !r.is_open || r.stress.is_calm { continue; }
                weighed.push(idx);
                let standing: Vec<u32> = (0..r.stands.len() as u32)
                    .filter(|&c| r.stands[c as usize]).collect();
                if standing.len() < 2 { continue; }
                let min_wall_t = r.pattern.cut.half.x.min(r.pattern.cut.half.z) * 2.0;
                for island in r.pattern.islands(&standing, &r.health) {
                    if island.len() < 2 { continue; }
                    let g_cells: Vec<u32> = island.iter().copied()
                        .filter(|&c| r.grounded.get(c as usize).copied().unwrap_or(false)).collect();
                    if g_cells.is_empty() { continue; }
                    // Skip islands braced perpendicularly by another surviving wall corner.
                    let mut is_min = Vec3::splat(f32::MAX);
                    let mut is_max = Vec3::splat(-f32::MAX);
                    let mut b_min = Vec3::splat(f32::MAX);
                    let mut b_max = Vec3::splat(-f32::MAX);
                    let mut com = Vec3::ZERO;
                    let mut tw = 0.0f32;
                    for &c in &island {
                        let cell = &r.pattern.cells[c as usize];
                        let bb = cell.shape.world_bounds(r.to_world(cell.at), r.turn);
                        is_min = is_min.min(bb.min);
                        is_max = is_max.max(bb.max);
                        let w = r.weight(c as usize, gravity) + r.burden[c as usize];
                        com += bb.center() * w;
                        tw += w;
                    }
                    for &c in &g_cells {
                        let cell = &r.pattern.cells[c as usize];
                        let bb = cell.shape.world_bounds(r.to_world(cell.at), r.turn);
                        b_min = b_min.min(bb.min);
                        b_max = b_max.max(bb.max);
                    }
                    if tw <= 1e-4 { continue; }
                    com /= tw;
                    let height = is_max.y - is_min.y;
                    let base_span = (b_max.x - b_min.x).max(b_max.z - b_min.z);
                    let base_min = (b_max.x - b_min.x).min(b_max.z - b_min.z).max(min_wall_t);
                    let is_chimney = (g_cells.len() <= 2 && height > 1.25)
                        || (base_span < 0.95 && height > base_span.max(base_min) * 2.4 && height > 1.5);
                    if !is_chimney { continue; }
                    let mut sup_pts = vec![
                        [b_min.x, b_min.z], [b_max.x, b_min.z],
                        [b_min.x, b_max.z], [b_max.x, b_max.z],
                    ];
                    let (_out, near_xz) = outside_convex_hull_xz([com.x, com.z], &mut sup_pts);
                    let ibb = Aabb { min: is_min, max: is_max }.grow(0.35);
                    let braced = self.rubble.iter().any(|(&oid, o)| {
                        oid != idx && o.is_fixed && o.world_bounds.overlaps(&ibb)
                            && o.stands.iter().enumerate().any(|(oc, &st)| {
                                st && {
                                    let cell = &o.pattern.cells[oc];
                                    let obb = cell.shape.world_bounds(o.to_world(cell.at), o.turn);
                                    obb.overlaps(&ibb) && obb.max.y > is_min.y + height * 0.45
                                }
                            })
                    });
                    if !braced {
                        // Tip sideways away from the wall center along the chimney's broad face.
                        let away = (com - r.place).normalize_or(Vec3::X);
                        let pivot = Vec3::new(
                            if near_xz[0].is_finite() { near_xz[0] + away.x * 0.08 } else { com.x },
                            b_min.y,
                            if near_xz[1].is_finite() { near_xz[1] + away.z * 0.08 } else { com.z },
                        );
                        tip_list.push((idx, r.entity, pivot, Some(g_cells)));
                    }
                }
                continue;
            }
            weighed.push(idx);
            if r.links.is_empty() { continue; }
            let mut total_w = 0.0f32;
            let mut com = Vec3::ZERO;
            let mut sup_pts: Vec<[f32; 2]> = Vec::new();
            let mut sup_y = 0.0f32;
            for (c, cell) in r.pattern.cells.iter().enumerate() {
                if !r.stands[c] { continue; }
                let w = r.weight(c, gravity) + r.burden[c];
                if w > 0.0 {
                    let wp = r.to_world(cell.at);
                    com += wp * w;
                    total_w += w;
                }
            }
            if total_w <= 1e-4 { continue; }
            com /= total_w;
            for l in &r.links {
                let ci = l.cell as usize;
                if !r.stands.get(ci).copied().unwrap_or(false) { continue; }
                let (sup_c, sup_h) = if let Some(below) = self.rubble.get(&l.below.index) {
                    let bc = l.below_cell as usize;
                    if !below.stands.get(bc).copied().unwrap_or(false) { continue; }
                    let bcell = &below.pattern.cells[bc];
                    let bbb = bcell.shape.world_bounds(below.to_world(bcell.at), below.turn);
                    (bbb.center(), bbb.half())
                } else {
                    let cell = &r.pattern.cells[ci];
                    let cbb = cell.shape.world_bounds(r.to_world(cell.at), r.turn);
                    (cbb.center(), cbb.half())
                };
                // Intersect horizontally with the cell itself so the support point never extends
                // past the actual bearing face of the piece below.
                let cell = &r.pattern.cells[ci];
                let cbb = cell.shape.world_bounds(r.to_world(cell.at), r.turn);
                let x0 = sup_c.x - sup_h.x;
                let x1 = sup_c.x + sup_h.x;
                let z0 = sup_c.z - sup_h.z;
                let z1 = sup_c.z + sup_h.z;
                let ox0 = x0.max(cbb.min.x);
                let ox1 = x1.min(cbb.max.x);
                let oz0 = z0.max(cbb.min.z);
                let oz1 = z1.min(cbb.max.z);
                let (px0, px1) = if ox0 <= ox1 { (ox0, ox1) } else { (sup_c.x, sup_c.x) };
                let (pz0, pz1) = if oz0 <= oz1 { (oz0, oz1) } else { (sup_c.z, sup_c.z) };
                sup_pts.push([px0, pz0]);
                sup_pts.push([px1, pz0]);
                sup_pts.push([px0, pz1]);
                sup_pts.push([px1, pz1]);
                sup_y += cbb.min.y;
            }
            if sup_pts.is_empty() { continue; }
            sup_y /= (sup_pts.len() / 4) as f32;
            let (out_dist, near_xz) = outside_convex_hull_xz([com.x, com.z], &mut sup_pts);
            if out_dist > 0.08 {
                tip_list.push((idx, r.entity, Vec3::new(near_xz[0], sup_y, near_xz[1]), None));
            }
        }
        for idx in weighed {
            if let Some(r) = self.rubble.get_mut(&idx) { r.is_weighed = true; }
        }
        for (idx, ent, pivot_w, unground) in tip_list {
            if let Some(r) = self.rubble.get_mut(&idx) {
                if let Some(gcells) = unground {
                    for ci in gcells {
                        if let Some(g) = r.grounded.get_mut(ci as usize) { *g = false; }
                    }
                } else {
                    r.links.clear();
                }
                r.tip_pivot = Some(r.to_local(pivot_w));
                r.stir();
                broke.push((ent, ent, pivot_w));
            }
        }
    }
}

/// Returns `(distance_outside, closest_point_on_hull)` for `pt` against the 2D convex hull of `pts`.
fn outside_convex_hull_xz(pt: [f32; 2], pts: &mut Vec<[f32; 2]>) -> (f32, [f32; 2]) {
    let cross = |o: [f32; 2], a: [f32; 2], b: [f32; 2]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-4 && (a[1] - b[1]).abs() < 1e-4);
    if pts.len() == 1 {
        let d = ((pt[0] - pts[0][0]).powi(2) + (pt[1] - pts[0][1]).powi(2)).sqrt();
        return (d, pts[0]);
    }
    let mut hull: Vec<[f32; 2]> = Vec::with_capacity(pts.len() * 2);
    for &p in pts.iter() {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    let lower = hull.len() + 1;
    for &p in pts.iter().rev() {
        while hull.len() >= lower && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
    if hull.len() < 3 {
        let a = hull[0];
        let b = hull[hull.len() - 1];
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dz * dz;
        let t = if l2 > 1e-8 { (((pt[0] - a[0]) * dx + (pt[1] - a[1]) * dz) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + dx * t, a[1] + dz * t];
        return (((pt[0] - q[0]).powi(2) + (pt[1] - q[1]).powi(2)).sqrt(), q);
    }
    // Check if inside CCW convex hull.
    let mut inside = true;
    let mut best_d2 = f32::MAX;
    let mut best_q = hull[0];
    for i in 0..hull.len() {
        let a = hull[i];
        let b = hull[(i + 1) % hull.len()];
        if cross(a, b, pt) < 0.0 {
            inside = false;
        }
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l2 = dx * dx + dz * dz;
        let t = if l2 > 1e-8 { (((pt[0] - a[0]) * dx + (pt[1] - a[1]) * dz) / l2).clamp(0.0, 1.0) } else { 0.0 };
        let q = [a[0] + dx * t, a[1] + dz * t];
        let d2 = (pt[0] - q[0]).powi(2) + (pt[1] - q[1]).powi(2);
        if d2 < best_d2 {
            best_d2 = d2;
            best_q = q;
        }
    }
    if inside { (0.0, pt) } else { (best_d2.sqrt(), best_q) }
}

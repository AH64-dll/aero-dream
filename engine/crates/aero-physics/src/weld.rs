//! Dynamic still-neighbour welding: joins touching bodies that stay still for 20 ticks
//! into one rigid cluster until an impact or external mutation breaks the cluster apart.

use crate::body::BodyStore;
use crate::world::World;
use aero_math::{Quat, Vec3};

/// Number of consecutive still ticks required before two touching dynamic bodies weld.
pub(crate) const WELD_STILL_TICKS: u16 = 20;
/// Maximum number of bodies merged into a single rigid cluster.
pub(crate) const WELD_MAX_MEMBERS: usize = 32;
/// Relative closing speed (m/s) that breaks a welded cluster back into individual bodies.
pub(crate) const WELD_BREAK_SPEED: f32 = 0.6;
/// Linear/angular squared speed limits below which a body counts as still for welding.
const STILL_V2: f32 = 0.12 * 0.12;
const STILL_W2: f32 = 0.25 * 0.25;
/// Maximum squared speed of a welded cluster before it breaks automatically.
const CLUSTER_MAX_V2: f32 = 0.6 * 0.6;
const CLUSTER_MAX_W2: f32 = 1.2 * 1.2;

/// Combined rigid-body state for a welded group of still dynamic neighbours.
#[derive(Clone, Debug)]
pub(crate) struct WeldCluster {
    /// Smallest member body index; represents the cluster in colouring and solving.
    pub root: u32,
    pub members: Vec<u32>,
    pub local_pos: Vec<Vec3>,
    pub local_rot: Vec<Quat>,
    pub orig_inv_mass: Vec<f32>,
    pub orig_inv_i: Vec<Vec3>,
    pub com: Vec3,
    pub rot: Quat,
    pub vel: Vec3,
    pub ang_vel: Vec3,
    pub inv_mass: f32,
    pub inv_i_local: Vec3,
    /// Saved root body state while swapped into the solver.
    pub saved_root_pos: Vec3,
    pub saved_root_rot: Quat,
    pub saved_root_inv_m: f32,
    pub saved_root_inv_i: Vec3,
    pub saved_root_world_i: [f32; 6],
}

impl WeldCluster {
    pub(crate) fn from_members(bodies: &BodyStore, mut members: Vec<u32>) -> Option<Self> {
        members.sort_unstable();
        members.dedup();
        if members.len() < 2 {
            return None;
        }
        let mut total_m = 0.0f32;
        let mut com = Vec3::ZERO;
        let mut orig_inv_mass = Vec::with_capacity(members.len());
        let mut orig_inv_i = Vec::with_capacity(members.len());
        for &bi in &members {
            let i = bi as usize;
            let im = bodies.inv_mass[i];
            if im <= 0.0 || !bodies.alive[i] || !bodies.is_dynamic(i) {
                return None;
            }
            let m = 1.0 / im;
            total_m += m;
            com += bodies.pos(i) * m;
            orig_inv_mass.push(im);
            orig_inv_i.push(Vec3::new(bodies.inv_ix[i], bodies.inv_iy[i], bodies.inv_iz[i]));
        }
        if total_m <= 1e-6 || !total_m.is_finite() {
            return None;
        }
        com /= total_m;
        let root = members[0];
        let rot = bodies.rot(root as usize);
        let rot_inv = rot.conjugate();
        let mut local_pos = Vec::with_capacity(members.len());
        let mut local_rot = Vec::with_capacity(members.len());
        let mut ix = 0.0f32;
        let mut iy = 0.0f32;
        let mut iz = 0.0f32;
        for (k, &bi) in members.iter().enumerate() {
            let i = bi as usize;
            let lp = rot_inv * (bodies.pos(i) - com);
            let lq = (rot_inv * bodies.rot(i)).normalize();
            local_pos.push(lp);
            local_rot.push(lq);
            let m = 1.0 / orig_inv_mass[k];
            let oi = orig_inv_i[k];
            let ii_x = if oi.x > 1e-9 { 1.0 / oi.x } else { m * 0.1 };
            let ii_y = if oi.y > 1e-9 { 1.0 / oi.y } else { m * 0.1 };
            let ii_z = if oi.z > 1e-9 { 1.0 / oi.z } else { m * 0.1 };
            let avg_i = (ii_x + ii_y + ii_z) * (1.0 / 3.0);
            // Parallel-axis theorem in the cluster's local frame (guaranteed SPD diagonal).
            ix += avg_i + m * (lp.y * lp.y + lp.z * lp.z);
            iy += avg_i + m * (lp.x * lp.x + lp.z * lp.z);
            iz += avg_i + m * (lp.x * lp.x + lp.y * lp.y);
        }
        let inv_i_local = Vec3::new(
            if ix > 1e-6 { 1.0 / ix } else { 0.0 },
            if iy > 1e-6 { 1.0 / iy } else { 0.0 },
            if iz > 1e-6 { 1.0 / iz } else { 0.0 },
        );
        let ri = root as usize;
        Some(Self {
            root,
            members,
            local_pos,
            local_rot,
            orig_inv_mass,
            orig_inv_i,
            com,
            rot,
            vel: Vec3::ZERO,
            ang_vel: Vec3::ZERO,
            inv_mass: 1.0 / total_m,
            inv_i_local,
            saved_root_pos: bodies.pos(ri),
            saved_root_rot: bodies.rot(ri),
            saved_root_inv_m: bodies.inv_mass[ri],
            saved_root_inv_i: Vec3::new(bodies.inv_ix[ri], bodies.inv_iy[ri], bodies.inv_iz[ri]),
            saved_root_world_i: [
                bodies.ixx[ri], bodies.iyy[ri], bodies.izz[ri],
                bodies.ixy[ri], bodies.ixz[ri], bodies.iyz[ri],
            ],
        })
    }

    pub(crate) fn rebuild_world_inertia(&self) -> [f32; 6] {
        let m = crate::types::rotate_inertia_inv(self.rot, self.inv_i_local);
        [m.x.x, m.y.y, m.z.z, m.x.y, m.x.z, m.y.z]
    }
}

impl World {
    /// Returns `(cluster_count, total_welded_bodies)` currently joined by still-neighbour welding.
    pub fn weld_stats(&self) -> (usize, usize) {
        let bodies = self.weld_clusters.iter().map(|c| c.members.len()).sum();
        (self.weld_clusters.len(), bodies)
    }

    #[inline]
    pub(crate) fn weld_eff_body(&self, bi: u32) -> u32 {
        let wr = self.weld_root.get(bi as usize).copied().unwrap_or(0);
        if wr != 0 { wr - 1 } else { bi }
    }

    #[inline]
    pub(crate) fn weld_cluster_of(&self, bi: u32) -> Option<&WeldCluster> {
        let wr = self.weld_root.get(bi as usize).copied().unwrap_or(0);
        if wr == 0 { return None; }
        let slot = self.weld_slot.get((wr - 1) as usize).copied().unwrap_or(u32::MAX);
        self.weld_clusters.get(slot as usize)
    }

    #[inline]
    pub(crate) fn weld_ensure_len(&mut self, n: usize) {
        if self.weld_root.len() < n {
            self.weld_root.resize(n, 0);
        }
        if self.weld_slot.len() < n {
            self.weld_slot.resize(n, u32::MAX);
        }
        if self.still_ticks.len() < n {
            self.still_ticks.resize(n, 0);
        }
    }

    pub(crate) fn weld_rebuild_index(&mut self) {
        let n = self.bodies.len();
        self.weld_ensure_len(n);
        self.weld_root.fill(0);
        self.weld_slot.fill(u32::MAX);
        for (ci, c) in self.weld_clusters.iter().enumerate() {
            let tag = c.root + 1;
            self.weld_slot[c.root as usize] = ci as u32;
            for &m in &c.members {
                if (m as usize) < n {
                    self.weld_root[m as usize] = tag;
                }
            }
        }
    }

    /// Breaks the weld cluster containing `body_idx`, if any, leaving all members independent.
    pub(crate) fn break_weld_of(&mut self, body_idx: usize) {
        let wr = self.weld_root.get(body_idx).copied().unwrap_or(0);
        if wr == 0 {
            if let Some(st) = self.still_ticks.get_mut(body_idx) { *st = 0; }
            return;
        }
        let root = (wr - 1) as usize;
        let slot = self.weld_slot.get(root).copied().unwrap_or(u32::MAX);
        if slot == u32::MAX || slot as usize >= self.weld_clusters.len() {
            self.weld_root[body_idx] = 0;
            return;
        }
        let c = self.weld_clusters.swap_remove(slot as usize);
        if (slot as usize) < self.weld_clusters.len() {
            let moved_root = self.weld_clusters[slot as usize].root as usize;
            self.weld_slot[moved_root] = slot;
        }
        self.weld_slot[root] = u32::MAX;
        for (k, &m) in c.members.iter().enumerate() {
            let mi = m as usize;
            if mi >= self.bodies.len() { continue; }
            self.weld_root[mi] = 0;
            self.still_ticks[mi] = 0;
            let im = c.orig_inv_mass[k];
            let oi = c.orig_inv_i[k];
            self.bodies.inv_mass[mi] = im;
            self.bodies.inv_ix[mi] = oi.x;
            self.bodies.inv_iy[mi] = oi.y;
            self.bodies.inv_iz[mi] = oi.z;
            self.bodies.update_world_inertia(mi);
            let arm = self.bodies.pos(mi) - c.com;
            let mv = c.vel + c.ang_vel.cross(arm);
            self.bodies.vx[mi] = mv.x;
            self.bodies.vy[mi] = mv.y;
            self.bodies.vz[mi] = mv.z;
            self.bodies.wx[mi] = c.ang_vel.x;
            self.bodies.wy[mi] = c.ang_vel.y;
            self.bodies.wz[mi] = c.ang_vel.z;
            if self.bodies.alive[mi] && self.bodies.is_dynamic(mi) {
                self.bodies.wake(mi);
            }
        }
    }

    /// Breaks any cluster whose speed exceeded the quiet limit before a step runs.
    pub(crate) fn break_fast_welds(&mut self) {
        let mut to_break = Vec::new();
        for c in &self.weld_clusters {
            let ri = c.root as usize;
            if !self.bodies.alive[ri] || !self.bodies.is_dynamic(ri)
                || c.vel.length_squared() > CLUSTER_MAX_V2
                || c.ang_vel.length_squared() > CLUSTER_MAX_W2
            {
                to_break.push(ri);
            }
        }
        for ri in to_break {
            self.break_weld_of(ri);
        }
    }

    /// Swaps each active cluster's combined rigid state into its `root` body slot for solving.
    pub(crate) fn weld_enter_solve(&mut self) {
        for c in &mut self.weld_clusters {
            let ri = c.root as usize;
            // Those who are awake touch a sleeping one where it really is.
            c.saved_root_pos = self.bodies.pos(ri);
            c.saved_root_rot = self.bodies.rot(ri);
            if self.bodies.is_asleep(ri) { continue; }
            c.saved_root_inv_m = self.bodies.inv_mass[ri];
            c.saved_root_inv_i = Vec3::new(
                self.bodies.inv_ix[ri], self.bodies.inv_iy[ri], self.bodies.inv_iz[ri],
            );
            c.saved_root_world_i = [
                self.bodies.ixx[ri], self.bodies.iyy[ri], self.bodies.izz[ri],
                self.bodies.ixy[ri], self.bodies.ixz[ri], self.bodies.iyz[ri],
            ];
            let wi = c.rebuild_world_inertia();
            self.bodies.px[ri] = c.com.x; self.bodies.py[ri] = c.com.y; self.bodies.pz[ri] = c.com.z;
            self.bodies.qx[ri] = c.rot.x; self.bodies.qy[ri] = c.rot.y;
            self.bodies.qz[ri] = c.rot.z; self.bodies.qw[ri] = c.rot.w;
            self.bodies.vx[ri] = c.vel.x; self.bodies.vy[ri] = c.vel.y; self.bodies.vz[ri] = c.vel.z;
            self.bodies.wx[ri] = c.ang_vel.x; self.bodies.wy[ri] = c.ang_vel.y; self.bodies.wz[ri] = c.ang_vel.z;
            self.bodies.inv_mass[ri] = c.inv_mass;
            self.bodies.inv_ix[ri] = c.inv_i_local.x;
            self.bodies.inv_iy[ri] = c.inv_i_local.y;
            self.bodies.inv_iz[ri] = c.inv_i_local.z;
            [
                self.bodies.ixx[ri], self.bodies.iyy[ri], self.bodies.izz[ri],
                self.bodies.ixy[ri], self.bodies.ixz[ri], self.bodies.iyz[ri],
            ] = wi;
        }
    }

    /// Reads solved cluster states back from `root` slots and updates every member's world pose.
    pub(crate) fn weld_exit_solve(&mut self) {
        for c in &mut self.weld_clusters {
            let ri = c.root as usize;
            if self.bodies.is_asleep(ri) { continue; }
            c.com = self.bodies.pos(ri);
            c.rot = self.bodies.rot(ri).normalize();
            c.vel = self.bodies.vel(ri);
            c.ang_vel = self.bodies.ang_vel(ri);
            self.bodies.inv_mass[ri] = c.saved_root_inv_m;
            self.bodies.inv_ix[ri] = c.saved_root_inv_i.x;
            self.bodies.inv_iy[ri] = c.saved_root_inv_i.y;
            self.bodies.inv_iz[ri] = c.saved_root_inv_i.z;
            [
                self.bodies.ixx[ri], self.bodies.iyy[ri], self.bodies.izz[ri],
                self.bodies.ixy[ri], self.bodies.ixz[ri], self.bodies.iyz[ri],
            ] = c.saved_root_world_i;
            for (k, &m) in c.members.iter().enumerate() {
                let mi = m as usize;
                let wp = c.com + c.rot * c.local_pos[k];
                let wq = (c.rot * c.local_rot[k]).normalize();
                let arm = wp - c.com;
                let mv = c.vel + c.ang_vel.cross(arm);
                self.bodies.px[mi] = wp.x; self.bodies.py[mi] = wp.y; self.bodies.pz[mi] = wp.z;
                self.bodies.qx[mi] = wq.x; self.bodies.qy[mi] = wq.y;
                self.bodies.qz[mi] = wq.z; self.bodies.qw[mi] = wq.w;
                self.bodies.vx[mi] = mv.x; self.bodies.vy[mi] = mv.y; self.bodies.vz[mi] = mv.z;
                self.bodies.wx[mi] = c.ang_vel.x;
                self.bodies.wy[mi] = c.ang_vel.y;
                self.bodies.wz[mi] = c.ang_vel.z;
                // As a body that was just restored has it.
                self.bodies.update_world_inertia(mi);
            }
        }
    }

    /// Breaks welded clusters involved in hard hits (`speed > WELD_BREAK_SPEED`).
    pub(crate) fn break_welds_from_hits(&mut self) {
        let mut to_break = Vec::new();
        for ev in &self.hit_events_scratch {
            if ev.is_sensor || ev.speed < WELD_BREAK_SPEED { continue; }
            let ai = ev.a.index as usize;
            let bi = ev.b.index as usize;
            if self.weld_root.get(ai).copied().unwrap_or(0) != 0 {
                to_break.push(ai);
            }
            if self.weld_root.get(bi).copied().unwrap_or(0) != 0 {
                to_break.push(bi);
            }
        }
        to_break.sort_unstable();
        to_break.dedup();
        for idx in to_break {
            self.break_weld_of(idx);
        }
    }

    /// Propagates sleep state from each cluster root to all of its members.
    pub(crate) fn sync_weld_sleep(&mut self) {
        for c in &self.weld_clusters {
            let ri = c.root as usize;
            if self.bodies.is_asleep(ri) {
                for &m in &c.members {
                    let mi = m as usize;
                    if !self.bodies.is_asleep(mi) {
                        self.bodies.sleep(mi);
                    }
                }
            }
        }
    }

    /// Advances `still_ticks` and welds touching still dynamic neighbours into clusters.
    pub(crate) fn update_welds(&mut self) {
        let n = self.bodies.len();
        self.weld_ensure_len(n);
        if self.active_bodies.is_empty() {
            return;
        }
        // Track jointed bodies so ragdolls, hinges, and chains never weld.
        let mut has_joint = vec![false; n];
        for &(a, b) in &self.joint_edges {
            if (a as usize) < n { has_joint[a as usize] = true; }
            if (b as usize) < n { has_joint[b as usize] = true; }
        }
        for &bi in &self.active_bodies {
            let i = bi as usize;
            let eligible = i < n
                && self.bodies.alive[i]
                && self.bodies.is_dynamic(i)
                && !self.bodies.is_asleep(i)
                && self.bodies.allow_sleep[i]
                && !self.bodies.is_sensor(i)
                && !has_joint[i];
            if !eligible {
                if i < n { self.still_ticks[i] = 0; }
                continue;
            }
            let v2 = self.bodies.vel(i).length_squared();
            let w2 = self.bodies.ang_vel(i).length_squared();
            if v2 <= STILL_V2 && w2 <= STILL_W2 {
                self.still_ticks[i] = self.still_ticks[i].saturating_add(1);
            } else {
                self.still_ticks[i] = 0;
            }
        }

        // Collect candidate touching still pairs in sorted order for determinism.
        let mut merges: Vec<(u32, u32)> = Vec::new();
        for p in &self.pair_cache {
            if !p.was_touching { continue; }
            let (ai, bi) = (p.a as usize, p.b as usize);
            if ai >= n || bi >= n { continue; }
            if self.still_ticks[ai] < WELD_STILL_TICKS || self.still_ticks[bi] < WELD_STILL_TICKS {
                continue;
            }
            if !self.bodies.is_dynamic(ai) || !self.bodies.is_dynamic(bi) { continue; }
            if self.bodies.is_asleep(ai) || self.bodies.is_asleep(bi) { continue; }
            if !self.bodies.allow_sleep[ai] || !self.bodies.allow_sleep[bi] { continue; }
            if self.bodies.is_sensor(ai) || self.bodies.is_sensor(bi) { continue; }
            if has_joint[ai] || has_joint[bi] { continue; }
            let wa = self.weld_root[ai];
            let wb = self.weld_root[bi];
            if wa != 0 && wa == wb { continue; }
            merges.push((p.a, p.b));
        }
        if merges.is_empty() {
            return;
        }

        // Union-find over candidate bodies capped at `WELD_MAX_MEMBERS`.
        for (a, b) in merges {
            let (ai, bi) = (a as usize, b as usize);
            let wa = self.weld_root[ai];
            let wb = self.weld_root[bi];
            if wa != 0 && wa == wb { continue; }
            let mut members = Vec::new();
            let sa = if wa != 0 {
                let s = self.weld_slot[(wa - 1) as usize];
                if s != u32::MAX { members.extend_from_slice(&self.weld_clusters[s as usize].members); }
                Some(s)
            } else {
                members.push(a);
                None
            };
            let sb = if wb != 0 {
                let s = self.weld_slot[(wb - 1) as usize];
                if s != u32::MAX { members.extend_from_slice(&self.weld_clusters[s as usize].members); }
                Some(s)
            } else {
                members.push(b);
                None
            };
            if members.len() > WELD_MAX_MEMBERS {
                continue;
            }
            let Some(new_c) = WeldCluster::from_members(&self.bodies, members) else { continue };
            // Remove old clusters (higher index first so lower slot stays valid).
            let mut rm = [sa, sb].into_iter().flatten().collect::<Vec<_>>();
            rm.sort_unstable_by(|x, y| y.cmp(x));
            rm.dedup();
            for s in rm {
                let old = self.weld_clusters.swap_remove(s as usize);
                if (s as usize) < self.weld_clusters.len() {
                    let mv = self.weld_clusters[s as usize].root as usize;
                    self.weld_slot[mv] = s;
                }
                self.weld_slot[old.root as usize] = u32::MAX;
            }
            let new_slot = self.weld_clusters.len() as u32;
            let tag = new_c.root + 1;
            self.weld_slot[new_c.root as usize] = new_slot;
            for &m in &new_c.members {
                self.weld_root[m as usize] = tag;
            }
            self.weld_clusters.push(new_c);
        }
    }
}

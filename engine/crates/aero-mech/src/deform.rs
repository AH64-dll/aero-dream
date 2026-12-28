//! Ragdolls from animated poses/velocities, plus XPBD cloth and ropes with readable points.

use crate::components::{Cloth, RagdollRig, Rope};
use crate::rising::{Limb, Rise, RISING};
use crate::Mechanics;
use aero_math::{Quat, Ray, Vec3};
use aero_physics::{Frame, PbdSystem, QueryFilter, Ragdoll, RagdollBone};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Value, World};

#[derive(Clone, Debug)]
pub(crate) struct RagdollSlot {
    pub entity: Entity,
    pub ragdoll: Ragdoll,
    pub scale: f32,
    pub poses: Vec<(Vec3, Quat)>,
    pub seen: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct StandUpSlot {
    pub entity: Entity,
    pub from: Vec<(Vec3, Quat)>,
    pub to: Vec<(Vec3, Quat)>,
    /// Only animals have some.
    pub limbs: Vec<Limb>,
    pub poses: Vec<(Vec3, Quat)>,
    pub root_pos: Vec3,
    pub root_rot: Quat,
    pub elapsed: f32,
    pub duration: f32,
}

#[derive(Clone, Debug)]
pub(crate) struct PbdSlot {
    pub entity: Entity,
    pub sys: PbdSystem,
    pub seen: u32,
}

/// The 11 bodies of a figure as animation has them, and how fast they move against the whole of it.
#[derive(Clone, Debug)]
pub struct FigureNow {
    pub entity: Entity,
    pub poses: Vec<(Vec3, Quat)>,
    pub speeds: Vec<(Vec3, Vec3)>,
}

/// Somebody who lies on the ground and is about to get up.
#[derive(Clone, Debug)]
pub struct Fallen {
    pub entity: Entity,
    /// The ground below its pelvis.
    pub feet: Vec3,
    /// The middle of its walker is so high above its feet.
    pub half: f32,
    pub poses: Vec<(Vec3, Quat)>,
}

/// How somebody of these words is built.
pub type BuildOf = Option<fn(&str) -> Option<Frame>>;

/// The bodies that somebody falls with.
pub(crate) fn limbs_of(build_of: BuildOf, world: &World, index: u32, scale: f32) -> Vec<RagdollBone> {
    let words = row_of::<aero_script::Model>(world, index).map_or("", |m| world.texts.get(m.shape));
    build_of.and_then(|of| of(words)).unwrap_or_default().bodies(scale)
}

impl Mechanics {
    /// Queues an animated pose and optional bone velocities to seed a ragdoll on activation.
    pub fn set_ragdoll_pose(
        &mut self,
        entity: Entity,
        poses: Vec<(Vec3, Quat)>,
        vels: Option<Vec<(Vec3, Vec3)>>,
    ) {
        self.pending_ragdoll_poses.retain(|(e, _, _)| *e != entity);
        self.pending_ragdoll_poses.push((entity, poses, vels));
    }

    /// Reads current physics world poses `(pos, rot)` for every bone of an active or standing ragdoll.
    pub fn ragdoll_bone_poses(&self, entity: Entity) -> Option<&[(Vec3, Quat)]> {
        if let Some(s) = self.ragdoll_slots.iter().find(|s| s.entity == entity) {
            return Some(s.poses.as_slice());
        }
        self.standup_slots.iter().find(|s| s.entity == entity).map(|s| s.poses.as_slice())
    }

    /// Iterates every active or standing-up ragdoll with its world-space bone poses `(pos, rot)`.
    pub fn ragdoll_views(&self) -> impl Iterator<Item = (Entity, &[(Vec3, Quat)])> {
        self.ragdoll_slots.iter().map(|s| (s.entity, s.poses.as_slice()))
            .chain(self.standup_slots.iter().map(|s| (s.entity, s.poses.as_slice())))
    }

    /// True while a ragdoll is actively blending from its lying pose back to standing upright.
    pub fn is_standing_up(&self, entity: Entity) -> bool {
        self.standup_slots.iter().any(|s| s.entity == entity)
    }

    fn begin_stand_up(&mut self, world: &World, slot: RagdollSlot, duration: f32) {
        let tmpl = limbs_of(self.build_of, world, slot.entity.index, slot.scale);
        let pelvis = slot.poses.first().copied().unwrap_or((Vec3::ZERO, Quat::IDENTITY));
        let torso = slot.poses.get(1).copied().unwrap_or(pelvis);
        let turned = |i: usize, now: Quat| now * tmpl.get(i).map_or(Quat::IDENTITY, |b| b.rotation.conjugate());
        let fwd_raw = turned(1, torso.1) * -Vec3::Z;
        let flat = Vec3::new(fwd_raw.x, 0.0, fwd_raw.z);
        let yaw = if flat.length_squared() > 1e-4 {
            aero_math::atan2(-flat.x, -flat.z)
        } else {
            let pf = turned(0, pelvis.1) * -Vec3::Z;
            aero_math::atan2(-pf.x, -pf.z)
        };
        let root_rot = Quat::from_axis_angle(Vec3::Y, yaw);
        let ignore_group = slot.ragdoll.ignore_group;
        for b in slot.ragdoll.bodies { self.phys.remove_body(b); }
        for j in slot.ragdoll.joints { self.phys.remove_joint(j); }
        let mut filter = QueryFilter::default();
        filter.include_dynamic = false;
        let ground_y = self.phys.raycast(
            &Ray { origin: Vec3::new(pelvis.0.x, pelvis.0.y + 1.0, pelvis.0.z), direction: -Vec3::Y },
            4.0,
            &filter,
        ).map_or((pelvis.0.y - 0.1 * slot.scale).max(0.0), |h| h.point.y);
        let _ = ignore_group;
        let root_pos = Vec3::new(pelvis.0.x, ground_y, pelvis.0.z);
        let to: Vec<(Vec3, Quat)> = tmpl.iter()
            .map(|b| (root_pos + root_rot * b.position, (root_rot * b.rotation).normalize()))
            .collect();
        let is_beast = tmpl.len() == aero_physics::BEAST_BODIES;
        let limbs = if is_beast { tmpl.iter().map(Limb::of).collect() } else { Vec::new() };
        let poses = slot.poses.clone();
        self.standup_slots.retain(|s| s.entity != slot.entity);
        self.standup_slots.push(StandUpSlot {
            entity: slot.entity, from: slot.poses, to, limbs, poses, root_pos, root_rot,
            elapsed: 0.0, duration,
        });
    }

    /// Those who begin to get up in this tick, if `hands_over`: physics lets go of them where they lie.
    pub fn fallen(&self) -> &[Fallen] {
        &self.fallen
    }

    /// Reads current XPBD cloth particle positions in world space for rendering.
    pub fn cloth_points(&self, entity: Entity) -> Option<&[Vec3]> {
        self.cloth_slots.iter().find(|s| s.entity == entity).map(|s| s.sys.positions.as_slice())
    }

    /// Reads current XPBD rope particle positions in world space for rendering.
    pub fn rope_points(&self, entity: Entity) -> Option<&[Vec3]> {
        self.rope_slots.iter().find(|s| s.entity == entity).map(|s| s.sys.positions.as_slice())
    }

    /// Reports how many constraints in a cloth entity have torn.
    pub fn cloth_torn(&self, entity: Entity) -> Option<usize> {
        self.cloth_slots.iter().find(|s| s.entity == entity).map(|s| s.sys.torn_count())
    }

    /// Reports how many constraints in a rope entity have torn.
    pub fn rope_torn(&self, entity: Entity) -> Option<usize> {
        self.rope_slots.iter().find(|s| s.entity == entity).map(|s| s.sys.torn_count())
    }

    pub(crate) fn spawn_new_ragdolls(&mut self, world: &World, stamp: u32) {
        if world.table(RagdollRig::NAME).is_err() { return; }
        let (ents, list) = rows::<RagdollRig>(world);
        for (row, rg) in list.iter().enumerate() {
            if rg.active == 0 { continue; }
            let Some(ea) = world.entity(ents[row]) else { continue };
            let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
            if let Some(p) = self.ragdoll_slots.iter().position(|s| s.entity == ea) {
                self.ragdoll_slots[p].seen = stamp;
                continue;
            }
            let scale = if rg.scale.is_finite() { rg.scale.clamp(0.1, 20.0) } else { 1.0 };
            let tmpl = limbs_of(self.build_of, world, ea.index, scale);
            let ig = (ea.index + 1) | 0x4000_0000;
            let walker_info = self.walker_slots.get(ea.index as usize)
                .filter(|w| w.active && w.entity_gen == ea.generation);
            let foot_offset = walker_info
                .map(|w| w.ctrl.settings.standing_half_height + w.ctrl.settings.radius)
                .unwrap_or(0.0);
            let spawn_pos = place.position - Vec3::Y * foot_offset;
            let Ok(rag) = Ragdoll::build(&mut self.phys, &tmpl, spawn_pos, place.rotation, ig)
            else { continue };
            self.standup_slots.retain(|s| s.entity != ea);
            let pending_pos = self.pending_ragdoll_poses.iter().position(|(e, _, _)| *e == ea);
            let pending = pending_pos.map(|pi| self.pending_ragdoll_poses.swap_remove(pi));
            let walker_vel = walker_info
                .map(|w| w.ctrl.velocity + w.shove)
                .unwrap_or(Vec3::ZERO);
            let base_vel = crate::sync::clamp_vec(
                if rg.velocity != Vec3::ZERO { rg.velocity } else { walker_vel },
                500.0,
            );
            let mut base_spin = crate::sync::clamp_vec(rg.spin, 100.0);
            if tmpl.len() == aero_physics::BEAST_BODIES && base_spin == Vec3::ZERO {
                // Nobody falls straight down on four legs, but to one side.
                base_spin = place.rotation * Vec3::Z * if (ea.index ^ stamp) & 1 == 0 { 3.2 } else { -3.2 };
            }
            let now = self.figures_now.get(&ea.index).filter(|n| n.entity == ea && scale == 1.0 && n.poses.len() == rag.bodies.len());
            for (bi, &bid) in rag.bodies.iter().enumerate() {
                if let Some(&(at, turn)) = now.map(|n| &n.poses[bi]) {
                    self.phys.set_transform(bid, at, turn);
                }
                if let Some((_, ref poses, ref vels)) = pending {
                    if let Some(&(bp, br)) = poses.get(bi) {
                        self.phys.set_transform(bid, bp, br);
                    }
                    if let Some(&(bv, bw)) = vels.as_ref().and_then(|vs| vs.get(bi)) {
                        self.phys.set_velocity(
                            bid,
                            crate::sync::clamp_vec(bv, 500.0),
                            crate::sync::clamp_vec(bw, 100.0),
                        );
                    } else {
                        self.phys.set_velocity(bid, base_vel, base_spin);
                    }
                } else {
                    // What its limbs were doing goes on.
                    let (moves, spins) = now.map_or((Vec3::ZERO, Vec3::ZERO), |n| n.speeds[bi]);
                    self.phys.set_velocity(bid, base_vel + moves, base_spin + spins);
                }
            }
            rag.bodies.iter().for_each(|b| self.phys.bodies.mat_kind[b.index as usize] = aero_physics::MAT_FLESH);
            let poses = rag.bodies.iter().map(|&bid| (
                self.phys.position(bid).unwrap_or(place.position),
                self.phys.rotation(bid).unwrap_or(place.rotation),
            )).collect();
            self.ragdoll_slots.push(RagdollSlot { entity: ea, ragdoll: rag, scale, poses, seen: stamp });
        }
    }

    pub(crate) fn update_ragdolls(&mut self, world: &mut World, stamp: u32, dt: f32) {
        self.fallen.clear();
        let mut rises: Vec<(Entity, f32, bool)> = Vec::new();
        if world.table(RagdollRig::NAME).is_err() {
            for s in self.ragdoll_slots.drain(..) {
                for b in s.ragdoll.bodies { self.phys.remove_body(b); }
                for j in s.ragdoll.joints { self.phys.remove_joint(j); }
            }
            self.standup_slots.clear();
            return;
        }
        let mut updates: Vec<(Entity, u32, u32, Option<(Vec3, Quat)>)> = Vec::new();
        {
            let (ents, list) = rows::<RagdollRig>(world);
            for (row, rg) in list.iter().enumerate() {
                if rg.active == 0 { continue; }
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
                let Some(idx) = self.ragdoll_slots.iter().position(|s| s.entity == ea) else {
                    continue;
                };
                let slot = &mut self.ragdoll_slots[idx];
                slot.seen = stamp;
                let mut all_asleep = true;
                for (bi, &bid) in slot.ragdoll.bodies.iter().enumerate() {
                    let p = self.phys.position(bid).unwrap_or(place.position);
                    let q = self.phys.rotation(bid).unwrap_or(place.rotation);
                    slot.poses[bi] = (p, q);
                    if self.phys.is_asleep(bid) != Some(true) {
                        all_asleep = false;
                    }
                }
                let root = slot.poses.first().copied();
                if rg.rises > 0.0 {
                    let is_calm = slot.ragdoll.bodies.first().is_some_and(|b| self.phys.bodies.vel(b.index as usize).length() < 0.35);
                    let lying = if is_calm { rg.lying + dt } else { 0.0 };
                    rises.push((ea, lying, lying >= rg.rises));
                }
                updates.push((ea, 1, all_asleep as u32, root));
            }
        }
        for (e, lying, is_time) in rises {
            let _ = world.set(e, RagdollRig::NAME, "lying", &Value::F32(if is_time { 0.0 } else { lying }));
            if is_time {
                // Physics lets go of it in the next tick.
                let _ = world.set(e, RagdollRig::NAME, "active", &Value::U32(0));
            }
        }
        let mut i = 0;
        let mut stand_ups = Vec::new();
        while i < self.ragdoll_slots.len() {
            if self.ragdoll_slots[i].seen != stamp {
                let s = self.ragdoll_slots.swap_remove(i);
                if world.entity(s.entity.index) == Some(s.entity) {
                    stand_ups.push(s);
                } else {
                    for b in s.ragdoll.bodies { self.phys.remove_body(b); }
                    for j in s.ragdoll.joints { self.phys.remove_joint(j); }
                }
            } else { i += 1; }
        }
        for s in stand_ups {
            let e = s.entity;
            let is_person = row_of::<aero_script::Locomotion>(world, e.index).is_some()
                && row_of::<aero_script::Model>(world, e.index).is_some_and(|m| is_person(world.texts.get(m.shape)));
            let half = row_of::<aero_script::Walker>(world, e.index).map(|w| w.height.max(w.radius * 2.0 + 0.1) * 0.5);
            let Some(half) = half.filter(|_| self.hands_over && is_person && s.scale == 1.0) else {
                // An animal takes its time.
                let seconds = if s.poses.len() == aero_physics::BEAST_BODIES { RISING } else { 0.35 };
                self.begin_stand_up(world, s, seconds);
                continue;
            };
            if let Some(w) = self.walker_slots.get_mut(e.index as usize) {
                (w.ctrl.velocity, w.shove) = (Vec3::ZERO, Vec3::ZERO);
            }
            let _ = world.set(e, "walker", "velocity", &Value::Vec3(Vec3::ZERO));
            for b in s.ragdoll.bodies { self.phys.remove_body(b); }
            for j in s.ragdoll.joints { self.phys.remove_joint(j); }
            let pelvis = s.poses.first().map_or(Vec3::ZERO, |p| p.0);
            let mut filter = QueryFilter::default();
            filter.include_dynamic = false;
            let ray = Ray { origin: pelvis + Vec3::Y * 0.3, direction: -Vec3::Y };
            let ground = self.phys.raycast(&ray, 4.0, &filter).map_or(pelvis.y - 0.1, |h| h.point.y);
            self.fallen.push(Fallen { entity: e, feet: Vec3::new(pelvis.x, ground, pelvis.z), half, poses: s.poses });
            for f in ["spawned", "asleep"] {
                let _ = world.set(e, RagdollRig::NAME, f, &Value::U32(0));
            }
        }
        for (e, spawned, asleep, root) in updates {
            let _ = world.set(e, RagdollRig::NAME, "spawned", &Value::U32(spawned));
            let _ = world.set(e, RagdollRig::NAME, "asleep", &Value::U32(asleep));
            if let Some((rp, rq)) = root {
                let _ = world.set(e, "place", "position", &Value::Vec3(rp));
                let _ = world.set(e, "place", "rotation", &Value::Quat(rq));
            }
        }
        // Advance stand-up bone blends and snap entity upright on ground.
        let mut si = 0;
        while si < self.standup_slots.len() {
            let (done, entity, root_pos, root_rot) = {
                let st = &mut self.standup_slots[si];
                st.elapsed = (st.elapsed + dt).min(st.duration);
                let t = (st.elapsed / st.duration).clamp(0.0, 1.0);
                let k = t * t * (3.0 - 2.0 * t);
                let rise = Rise { from: &st.from, to: &st.to, limbs: &st.limbs, ground: st.root_pos, turn: st.root_rot };
                let is_beast = rise.fits();
                if is_beast {
                    rise.at(t, &mut st.poses);
                }
                let n = if is_beast { 0 } else { st.from.len().min(st.to.len()).min(st.poses.len()) };
                for bi in 0..n {
                    let (fp, fq) = st.from[bi];
                    let (tp, tq) = st.to[bi];
                    st.poses[bi] = (fp.lerp(tp, k), fq.slerp(tq, k).normalize());
                }
                (t >= 1.0, st.entity, st.root_pos, st.root_rot)
            };
            let place_y = self.walker_slots.get(entity.index as usize)
                .filter(|w| w.active && w.entity_gen == entity.generation)
                .map(|w| root_pos.y + w.ctrl.settings.standing_half_height + w.ctrl.settings.radius)
                .unwrap_or(root_pos.y);
            let upright_pos = Vec3::new(root_pos.x, place_y, root_pos.z);
            let _ = world.set(entity, "place", "position", &Value::Vec3(upright_pos));
            let _ = world.set(entity, "place", "rotation", &Value::Quat(root_rot));
            if let Some(w) = self.walker_slots.get_mut(entity.index as usize)
                .filter(|w| w.active && w.entity_gen == entity.generation)
            {
                w.ctrl.position = upright_pos;
                w.ctrl.velocity = Vec3::ZERO;
                w.shove = Vec3::ZERO;
            }
            if done {
                let _ = world.set(entity, RagdollRig::NAME, "spawned", &Value::U32(0));
                let _ = world.set(entity, RagdollRig::NAME, "asleep", &Value::U32(0));
                self.standup_slots.swap_remove(si);
            } else {
                si += 1;
            }
        }
    }

    pub(crate) fn step_cloth_and_ropes(
        &mut self,
        world: &mut World,
        pool: &aero_jobs::Pool,
        dt: f32,
        gravity: f32,
        wind: Vec3,
        stamp: u32,
    ) {
        self.advance_burning(dt);
        let walker_caps: Vec<(Vec3, Vec3, f32)> = self.walker_slots.iter()
            .filter(|w| w.active)
            .map(|w| {
                let hh = w.ctrl.settings.standing_half_height;
                let r = w.ctrl.settings.radius;
                (w.ctrl.position - Vec3::Y * hh, w.ctrl.position + Vec3::Y * hh, r)
            })
            .collect();
        let mut cloth_torn: Vec<(Entity, u32)> = Vec::new();
        let mut cloth_moved: Vec<(u32, f32)> = Vec::new();
        if world.table(Cloth::NAME).is_ok() {
            let (ents, list) = rows::<Cloth>(world);
            for (row, cl) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(place) = aero_script::placed(world, ents[row]) else { continue };
                let idx = if let Some(p) = self.cloth_slots.iter().position(|s| s.entity == ea) {
                    self.cloth_slots[p].seen = stamp;
                    p
                } else {
                    let cols = cl.cols.clamp(2, 64) as usize;
                    let rows_c = cl.rows.clamp(2, 64) as usize;
                    let right = place.rotation * Vec3::X;
                    let down = place.rotation * -Vec3::Y;
                    let spacing = if cl.spacing.is_finite() { cl.spacing.clamp(0.02, 10.0) } else { 0.25 };
                    let nmass = if cl.node_mass.is_finite() { cl.node_mass.clamp(0.001, 1000.0) } else { 0.2 };
                    let tear = if cl.tear_ratio.is_finite() { cl.tear_ratio.clamp(0.0, 100.0) } else { 0.0 };
                    let mut sys = PbdSystem::cloth(
                        place.position, right, down, cols, rows_c, spacing, nmass, tear,
                    );
                    if cl.pin_top == 2 {
                        // Flag mode: pin the hoist (left edge) so cloth streams horizontally in wind.
                        let pin_b = self.body_of(cl.pin_body);
                        for r_i in 0..rows_c {
                            let pi = r_i * cols;
                            if let Some(bid) = pin_b {
                                let bp = self.phys.position(bid).unwrap_or(place.position);
                                let br = self.phys.rotation(bid).unwrap_or(Quat::IDENTITY);
                                let off = br.conjugate() * (sys.positions[pi] - bp);
                                sys.pin_to_body(pi, bid, off);
                            } else {
                                sys.pin_world(pi);
                            }
                        }
                    } else if cl.pin_top != 0 {
                        let pin_b = self.body_of(cl.pin_body);
                        for c in 0..cols {
                            if let Some(bid) = pin_b {
                                let bp = self.phys.position(bid).unwrap_or(place.position);
                                let br = self.phys.rotation(bid).unwrap_or(Quat::IDENTITY);
                                let off = br.conjugate() * (sys.positions[c] - bp);
                                sys.pin_to_body(c, bid, off);
                            } else {
                                sys.pin_world(c);
                            }
                        }
                        if self.cloth_styles.get(&ea.index).is_some_and(|st| st.pin_mode == 2) {
                            // Sail mode: also pin the two bottom clew corners so wind billows the belly.
                            sys.pin_world((rows_c - 1) * cols);
                            sys.pin_world(rows_c * cols - 1);
                        }
                    } else if self.cloth_styles.get(&ea.index).is_some_and(|st| st.pin_mode == 1) {
                        for ci in [0, cols - 1, (rows_c - 1) * cols, rows_c * cols - 1] {
                            sys.pin_world(ci);
                        }
                    }
                    self.cloth_slots.push(PbdSlot { entity: ea, sys, seen: stamp });
                    self.cloth_slots.len() - 1
                };
                // Support capes pinned to walkers or parented entities with no rigid body.
                let pin_is_body = self.body_of(cl.pin_body).is_some();
                let slot = &mut self.cloth_slots[idx];
                slot.sys.gravity = Vec3::new(0.0, -gravity, 0.0);
                slot.sys.wind = wind;
                slot.sys.wind_drag = cl.wind_drag.max(0.0);
                if cl.pin_top == 1 && !cl.pin_body.is_none() && !pin_is_body {
                    if let Some(wp) = row_of::<Place>(world, cl.pin_body.index) {
                        let cols = slot.sys.cols as usize;
                        let sp = if cl.spacing.is_finite() { cl.spacing.clamp(0.02, 10.0) } else { 0.25 };
                        let half_w = (cols.saturating_sub(1) as f32) * sp * 0.5;
                        let anchor = wp.position + wp.rotation * Vec3::new(0.0, 0.52, 0.22);
                        let right = wp.rotation * Vec3::X;
                        for c in 0..cols {
                            slot.sys.pin_world_at(c, anchor + right * (c as f32 * sp - half_w));
                        }
                    }
                } else if cl.pin_top != 0 && cl.pin_body.is_none() {
                    // It hangs where its place is now, also on something that moves.
                    let (cols, rows_c) = (slot.sys.cols as usize, slot.sys.rows as usize);
                    let sp = if cl.spacing.is_finite() { cl.spacing.clamp(0.02, 10.0) } else { 0.25 };
                    let (right, down) = (place.rotation * Vec3::X, place.rotation * -Vec3::Y);
                    slot.sys.carry_to(0, place.position);
                    if cl.pin_top == 2 {
                        for r_i in 0..rows_c {
                            slot.sys.pin_world_at(r_i * cols, place.position + down * (r_i as f32 * sp));
                        }
                    } else {
                        for c in 0..cols {
                            slot.sys.pin_world_at(c, place.position + right * (c as f32 * sp));
                        }
                    }
                }
                cloth_moved.push((idx as u32, cl.wind_drag.max(0.0)));
            }
            let phys = &self.phys;
            let time = self.sim_time;
            let caps = &walker_caps;
            if self.cloth_slots.len() >= 4 && pool.threads() > 1 {
                pool.slices(&mut self.cloth_slots, 2, |_, chunk| {
                    for s in chunk {
                        if s.seen == stamp {
                            s.sys.step_with_capsules(phys, dt, time, caps);
                        }
                    }
                });
            } else {
                for s in &mut self.cloth_slots {
                    if s.seen == stamp {
                        s.sys.step_with_capsules(phys, dt, time, caps);
                    }
                }
            }
            self.cloth_slots.retain(|s| s.seen == stamp);
            self.cloth_styles.retain(|idx, _| self.cloth_slots.iter().any(|s| s.entity.index == *idx));
            for s in &self.cloth_slots {
                cloth_torn.push((s.entity, s.sys.torn_count() as u32));
            }
            let _ = cloth_moved;
        } else {
            self.cloth_slots.clear();
            self.cloth_styles.clear();
        }
        for (e, t) in cloth_torn {
            if !matches!(world.get(e, Cloth::NAME, "torn"), Ok(Value::U32(prev)) if prev == t) {
                let _ = world.set(e, Cloth::NAME, "torn", &Value::U32(t));
            }
        }

        let mut rope_torn: Vec<(Entity, u32)> = Vec::new();
        let mut tethers: Vec<(aero_physics::BodyId, Vec3, f32)> = Vec::new();
        if world.table(Rope::NAME).is_ok() {
            let (ents, list) = rows::<Rope>(world);
            let mut active_rp: Vec<(usize, Rope)> = Vec::with_capacity(list.len());
            for (row, rp) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(place) = aero_script::placed(world, ents[row]) else { continue };
                let idx = if let Some(p) = self.rope_slots.iter().position(|s| s.entity == ea) {
                    self.rope_slots[p].seen = stamp;
                    p
                } else {
                    let segs = rp.segments.clamp(1, 128) as usize;
                    let start = crate::sync::clean_pos(place.position, Vec3::ZERO);
                    let off = crate::sync::clamp_vec(rp.end_offset, 200.0);
                    let end = start + place.rotation * off;
                    let nmass = if rp.node_mass.is_finite() { rp.node_mass.clamp(0.001, 1000.0) } else { 0.2 };
                    let tear = if rp.tear_ratio.is_finite() { rp.tear_ratio.clamp(0.0, 100.0) } else { 0.0 };
                    let mut sys = PbdSystem::rope(start, end, segs, nmass, tear);
                    if rp.pin_start != 0 {
                        if let Some(bid) = self.body_of(rp.start_body) {
                            let bp = self.phys.position(bid).unwrap_or(start);
                            let br = self.phys.rotation(bid).unwrap_or(Quat::IDENTITY);
                            sys.pin_to_body(0, bid, br.conjugate() * (start - bp));
                        } else {
                            sys.pin_world(0);
                        }
                    }
                    if rp.pin_end != 0 {
                        if let Some(bid) = self.body_of(rp.end_body) {
                            let bp = self.phys.position(bid).unwrap_or(end);
                            let br = self.phys.rotation(bid).unwrap_or(Quat::IDENTITY);
                            sys.pin_to_body(segs, bid, br.conjugate() * (end - bp));
                        } else {
                            sys.pin_world(segs);
                        }
                    }
                    self.rope_slots.push(PbdSlot { entity: ea, sys, seen: stamp });
                    self.rope_slots.len() - 1
                };
                let sys = &mut self.rope_slots[idx].sys;
                if rp.pin_start != 0 && rp.start_body.is_none() {
                    sys.carry_to(0, place.position);
                    sys.pin_world_at(0, place.position);
                }
                if rp.pin_end != 0 && rp.end_body.is_none() {
                    sys.pin_world_at(sys.positions.len() - 1, place.position + place.rotation * crate::sync::clamp_vec(rp.end_offset, 200.0));
                }
                self.rope_slots[idx].sys.gravity = Vec3::new(0.0, -gravity, 0.0);
                self.rope_slots[idx].sys.wind = wind;
                active_rp.push((idx, *rp));
            }
            let phys = &self.phys;
            let time = self.sim_time;
            let caps = &walker_caps;
            if self.rope_slots.len() >= 8 && pool.threads() > 1 {
                pool.slices(&mut self.rope_slots, 4, |_, chunk| {
                    for s in chunk {
                        if s.seen == stamp {
                            s.sys.step_with_capsules(phys, dt, time, caps);
                        }
                    }
                });
            } else {
                for s in &mut self.rope_slots {
                    if s.seen == stamp {
                        s.sys.step_with_capsules(phys, dt, time, caps);
                    }
                }
            }
            for (idx, rp) in active_rp {
                let slot = &self.rope_slots[idx];
                let torn_n = slot.sys.torn_count() as u32;
                let tether_info = if rp.pin_start != 0 && rp.pin_end != 0 && torn_n == 0 {
                    let rest = slot.sys.total_rope_length();
                    let last = slot.sys.positions.len() - 1;
                    (rest > 0.01).then_some((slot.sys.positions[0], slot.sys.positions[last], rest))
                } else {
                    None
                };
                // Two-way tether: if one end is anchored and the other holds a dynamic body
                // (e.g., a tyre on a rope or wrecking ball), keep the body swinging within length.
                if let Some((p0, p_last, rest)) = tether_info {
                    if let Some(eb) = self.body_of(rp.end_body) {
                        if self.phys.is_valid(eb) && self.phys.bodies.is_dynamic(eb.index as usize) {
                            tethers.push((eb, p0, rest));
                        }
                    } else if let Some(sb) = self.body_of(rp.start_body) {
                        if self.phys.is_valid(sb) && self.phys.bodies.is_dynamic(sb.index as usize) {
                            tethers.push((sb, p_last, rest));
                        }
                    }
                }
                rope_torn.push((slot.entity, torn_n));
            }
            self.rope_slots.retain(|s| s.seen == stamp);
            self.rope_styles.retain(|idx, _| self.rope_slots.iter().any(|s| s.entity.index == *idx));
        } else {
            self.rope_slots.clear();
            self.rope_styles.clear();
        }
        for (bid, anchor, max_len) in tethers {
            let (Some(pos), Some(vel), Some(mass)) = (
                self.phys.position(bid), self.phys.linear_velocity(bid), self.phys.mass(bid),
            ) else { continue };
            let delta = pos - anchor;
            let dist = delta.length();
            if dist > max_len && dist > 1e-4 {
                let dir = delta / dist;
                let radial = vel.dot(dir);
                if radial > 0.0 {
                    let imp = -dir * (radial * mass);
                    self.phys.apply_impulse(bid, imp);
                }
                let excess = dist - max_len;
                let pull_v = (excess / dt.max(1e-4)).min(15.0);
                self.phys.apply_impulse(bid, -dir * (pull_v * mass * 0.25));
            }
        }
        for (e, t) in rope_torn {
            if !matches!(world.get(e, Rope::NAME, "torn"), Ok(Value::U32(prev)) if prev == t) {
                let _ = world.set(e, Rope::NAME, "torn", &Value::U32(t));
            }
        }
        self.step_soft_bodies(world, dt, gravity, wind, &walker_caps);
    }
}

/// As `aero_shape::people::is_person_shape`.
fn is_person(shape: &str) -> bool {
    let first = shape.split(' ').next().unwrap_or("");
    matches!(first, "humanoid" | "person" | "human" | "man" | "woman" | "child" | "boy" | "girl")
}

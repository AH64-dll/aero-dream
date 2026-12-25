//! Ragdolls from animated poses/velocities, plus XPBD cloth and ropes with readable points.

use crate::components::{Cloth, RagdollRig, Rope};
use crate::Mechanics;
use aero_math::{Quat, Vec3};
use aero_physics::{DistanceLink, PbdSystem, Ragdoll};
use aero_script::{row_of, rows, Component, Place};
use aero_world::{Entity, Value, World};

#[derive(Clone, Debug)]
pub(crate) struct RagdollSlot {
    pub entity: Entity,
    pub ragdoll: Ragdoll,
    pub poses: Vec<(Vec3, Quat)>,
    pub seen: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct PbdSlot {
    pub entity: Entity,
    pub sys: PbdSystem,
    pub seen: u32,
}

/// Cloth or a rope as it is now.
pub struct SoftView<'a> {
    pub entity: Entity,
    /// In the world. Those of cloth go row by row from its top.
    pub points: &'a [Vec3],
    links: &'a [DistanceLink],
}

impl SoftView<'_> {
    /// Pairs of points between which something tore.
    pub fn torn(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        self.links.iter().filter(|l| l.torn).map(|l| (l.a, l.b))
    }
}

impl PbdSlot {
    fn view(&self) -> SoftView<'_> {
        SoftView { entity: self.entity, points: &self.sys.positions, links: &self.sys.links }
    }
}

impl Mechanics {
    pub fn cloths(&self) -> impl Iterator<Item = SoftView<'_>> {
        self.cloth_slots.iter().map(PbdSlot::view)
    }

    pub fn ropes(&self) -> impl Iterator<Item = SoftView<'_>> {
        self.rope_slots.iter().map(PbdSlot::view)
    }

    /// Everybody whose ragdoll is active, and where its bodies are.
    pub fn ragdolls(&self) -> impl Iterator<Item = (Entity, &[(Vec3, Quat)])> {
        self.ragdoll_slots.iter().map(|s| (s.entity, s.poses.as_slice()))
    }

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

    /// Reads current physics world poses `(pos, rot)` for every bone of an active ragdoll.
    pub fn ragdoll_bone_poses(&self, entity: Entity) -> Option<&[(Vec3, Quat)]> {
        self.ragdoll_slots.iter().find(|s| s.entity == entity).map(|s| s.poses.as_slice())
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
            let tmpl = Ragdoll::humanoid_template(rg.scale.max(0.1));
            let ig = (ea.index + 1) | 0x4000_0000;
            let Ok(rag) = Ragdoll::build(&mut self.phys, &tmpl, place.position, place.rotation, ig)
            else { continue };
            let pending_pos = self.pending_ragdoll_poses.iter().position(|(e, _, _)| *e == ea);
            let pending = pending_pos.map(|pi| self.pending_ragdoll_poses.swap_remove(pi));
            for (bi, &bid) in rag.bodies.iter().enumerate() {
                if let Some((_, ref poses, ref vels)) = pending {
                    if let Some(&(bp, br)) = poses.get(bi) {
                        self.phys.set_transform(bid, bp, br);
                    }
                    if let Some(Some(&(bv, bw))) = vels.as_ref().map(|vs| vs.get(bi)) {
                        self.phys.set_velocity(bid, bv, bw);
                    } else {
                        self.phys.set_velocity(bid, rg.velocity, rg.spin);
                    }
                } else {
                    self.phys.set_velocity(bid, rg.velocity, rg.spin);
                }
            }
            let poses = rag.bodies.iter().map(|&bid| (
                self.phys.position(bid).unwrap_or(place.position),
                self.phys.rotation(bid).unwrap_or(place.rotation),
            )).collect();
            self.ragdoll_slots.push(RagdollSlot { entity: ea, ragdoll: rag, poses, seen: stamp });
        }
    }

    pub(crate) fn update_ragdolls(&mut self, world: &mut World, stamp: u32) {
        if world.table(RagdollRig::NAME).is_err() {
            for s in self.ragdoll_slots.drain(..) {
                for b in s.ragdoll.bodies { self.phys.remove_body(b); }
                for j in s.ragdoll.joints { self.phys.remove_joint(j); }
            }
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
                updates.push((ea, 1, all_asleep as u32, root));
            }
        }
        let mut i = 0;
        while i < self.ragdoll_slots.len() {
            if self.ragdoll_slots[i].seen != stamp {
                let s = self.ragdoll_slots.swap_remove(i);
                for b in s.ragdoll.bodies { self.phys.remove_body(b); }
                for j in s.ragdoll.joints { self.phys.remove_joint(j); }
            } else { i += 1; }
        }
        for (e, spawned, asleep, root) in updates {
            let _ = world.set(e, RagdollRig::NAME, "spawned", &Value::U32(spawned));
            let _ = world.set(e, RagdollRig::NAME, "asleep", &Value::U32(asleep));
            if let Some((rp, rq)) = root {
                let _ = world.set(e, "place", "position", &Value::Vec3(rp));
                let _ = world.set(e, "place", "rotation", &Value::Quat(rq));
            }
        }
    }

    pub(crate) fn step_cloth_and_ropes(
        &mut self,
        world: &mut World,
        dt: f32,
        gravity: f32,
        wind: Vec3,
        stamp: u32,
    ) {
        let mut cloth_torn: Vec<(Entity, u32)> = Vec::new();
        if world.table(Cloth::NAME).is_ok() {
            let (ents, list) = rows::<Cloth>(world);
            for (row, cl) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
                let count = (cl.cols.clamp(2, 64) * cl.rows.clamp(2, 64)) as usize;
                // Another number of threads is another piece of cloth.
                self.cloth_slots.retain(|s| s.entity != ea || s.sys.positions.len() == count);
                let idx = if let Some(p) = self.cloth_slots.iter().position(|s| s.entity == ea) {
                    self.cloth_slots[p].seen = stamp;
                    p
                } else {
                    let cols = cl.cols.clamp(2, 64) as usize;
                    let rows_c = cl.rows.clamp(2, 64) as usize;
                    let right = place.rotation * Vec3::X;
                    let down = place.rotation * -Vec3::Y;
                    let mut sys = PbdSystem::cloth(
                        place.position, right, down, cols, rows_c,
                        cl.spacing.max(0.02), cl.node_mass.max(0.001), cl.tear_ratio.max(0.0),
                    );
                    if cl.pin_top != 0 {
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
                    }
                    self.cloth_slots.push(PbdSlot { entity: ea, sys, seen: stamp });
                    self.cloth_slots.len() - 1
                };
                let slot = &mut self.cloth_slots[idx];
                slot.sys.gravity = Vec3::new(0.0, -gravity, 0.0);
                slot.sys.wind = wind;
                slot.sys.wind_drag = cl.wind_drag.max(0.0);
                slot.sys.step(&self.phys, dt, self.sim_time);
                cloth_torn.push((ea, slot.sys.torn_count() as u32));
            }
            self.cloth_slots.retain(|s| s.seen == stamp);
        } else {
            self.cloth_slots.clear();
        }
        for (e, t) in cloth_torn {
            let _ = world.set(e, Cloth::NAME, "torn", &Value::U32(t));
        }

        let mut rope_torn: Vec<(Entity, u32)> = Vec::new();
        if world.table(Rope::NAME).is_ok() {
            let (ents, list) = rows::<Rope>(world);
            for (row, rp) in list.iter().enumerate() {
                let Some(ea) = world.entity(ents[row]) else { continue };
                let Some(place) = row_of::<Place>(world, ents[row]) else { continue };
                let count = rp.segments.clamp(1, 128) as usize + 1;
                self.rope_slots.retain(|s| s.entity != ea || s.sys.positions.len() == count);
                let idx = if let Some(p) = self.rope_slots.iter().position(|s| s.entity == ea) {
                    self.rope_slots[p].seen = stamp;
                    p
                } else {
                    let segs = rp.segments.clamp(1, 128) as usize;
                    let start = place.position;
                    let end = place.position + place.rotation * rp.end_offset;
                    let mut sys = PbdSystem::rope(
                        start, end, segs, rp.node_mass.max(0.001), rp.tear_ratio.max(0.0),
                    );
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
                let slot = &mut self.rope_slots[idx];
                slot.sys.gravity = Vec3::new(0.0, -gravity, 0.0);
                slot.sys.wind = wind;
                slot.sys.step(&self.phys, dt, self.sim_time);
                rope_torn.push((ea, slot.sys.torn_count() as u32));
            }
            self.rope_slots.retain(|s| s.seen == stamp);
        } else {
            self.rope_slots.clear();
        }
        for (e, t) in rope_torn {
            let _ = world.set(e, Rope::NAME, "torn", &Value::U32(t));
        }
    }
}

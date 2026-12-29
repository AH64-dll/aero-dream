//! Goal steering with pathfinding, door/jump links, parallel ORCA avoidance, and Walker output.

use crate::components::Goal;
use crate::drive::{drive, fast_enough, widen};
use crate::Minds;
use aero_jobs::Pool;
use aero_math::{Quat, Vec2, Vec3};
use aero_nav::{find_path, LinkKind, OrcaAgent, QueryFilter};
use aero_script::{row_of, rows, Car, Component, Place, Walker};
use aero_world::{Entity, Event, Text, World};

pub const STATE_IDLE: u32 = 0;
pub const STATE_MOVING: u32 = 1;
pub const STATE_LINK: u32 = 2;
pub const STATE_ARRIVED: u32 = 3;
pub const STATE_STUCK: u32 = 4;

#[derive(Clone, Debug)]
pub(crate) struct GoalSlot {
    pub entity: Entity,
    pub state: u32,
    pub target_pos: Vec3,
    pub target_entity: Entity,
    pub waypoints: Vec<Vec3>,
    pub wp_index: usize,
    pub used_links: Vec<u32>,
    pub link_start: Vec3,
    pub link_end: Vec3,
    pub link_progress: f32,
    pub link_is_jump: bool,
    pub nav_version: u64,
    pub stuck_timer: f32,
    pub last_pos: Vec3,
    pub vel: Vec2,
    pub seen: u32,
    pub reported_state: u32,
    /// The way ends before the goal.
    pub partial: bool,
    /// Seconds that a car still goes backwards.
    pub back: f32,
}

/// How much of the speed that it wants somebody on foot gains in a second: who strolls sets off gently, who runs doesn't.
/// Metres per second squared at which who walks slows down before a goal, and how fast the last step still is.
const BRAKES: f32 = 5.0;
const SLOWEST: f32 = 0.6;

const GAINS: f32 = 1.4;

impl Minds {
    pub(crate) fn step_goals(&mut self, world: &mut World, pool: &Pool, dt: f32, stamp: u32) {
        if world.table(Goal::NAME).map(|t| t.is_empty()).unwrap_or(true) {
            self.goal_slots.clear();
            self.goal_slot_map.clear();
            return;
        }
        let has_walkers = world.table(Walker::NAME).is_ok();
        let mut repath_budget = self.max_repaths_per_tick;
        let filter = QueryFilter::default();
        let for_cars = QueryFilter { allow_links: false, wide: 1.8, ..QueryFilter::default() };
        let mut ev_arrived: Vec<(Entity, Entity, f32, Vec3)> = Vec::new();
        let mut ev_stuck: Vec<(Entity, Entity, f32, Vec3)> = Vec::new();
        let mut goal_meta: Vec<(u32, usize, bool, f32, f32, f32, f32)> = Vec::new();
        self.orca_buf.clear();

        // Read Goal rows, update paths/links, and populate parallel ORCA input buffer.
        {
            let (ents, goals) = rows::<Goal>(world);
            for (r, g) in goals.iter().enumerate() {
                let e_idx = ents[r];
                let Some(ea) = world.entity(e_idx) else { continue };
                let Some(place) = row_of::<Place>(world, e_idx) else { continue };
                let pos = if place.position.is_finite() { place.position } else { Vec3::ZERO };
                // The place of who walks is their middle, and the floor above may be nearer to that.
                let tall = row_of::<Walker>(world, e_idx).map_or(0.0, |w| w.height.clamp(0.0, 10.0));
                let feet = pos - Vec3::Y * (tall * 0.5);
                let speed = if g.speed.is_finite() { g.speed.clamp(0.0, 50.0) } else { 0.0 };
                let radius = if g.radius.is_finite() { g.radius.clamp(0.1, 5.0) } else { 0.4 };
                let car = row_of::<Car>(world, e_idx);
                let radius = car.map_or(radius, |c| radius.max(c.track_width));
                let stop_d = if g.stop_dist.is_finite() {
                    g.stop_dist.clamp(0.05, 20.0)
                } else { 0.6 };
                let stop_d = if car.is_some() { stop_d.max(1.5) } else { stop_d };
                let jump_spd = if g.jump_speed.is_finite() {
                    g.jump_speed.clamp(0.0, 50.0)
                } else { 5.0 };
                let dest = if !g.target.is_none() {
                    aero_script::placed(world, g.target.index)
                        .map(|tp| tp.position)
                        .unwrap_or(g.position)
                } else {
                    g.position
                };
                let dest = if dest.is_finite() { dest } else { pos };

                let ei = e_idx as usize;
                if ei >= self.goal_slot_map.len() {
                    self.goal_slot_map.resize(ei + 1, u32::MAX);
                }
                let mapped = self.goal_slot_map[ei];
                let idx = if self.goal_slots.get(mapped as usize).is_some_and(|s| s.entity == ea) {
                    self.goal_slots[mapped as usize].seen = stamp;
                    mapped as usize
                } else {
                    let ni = self.goal_slots.len();
                    self.goal_slot_map[ei] = ni as u32;
                    self.goal_slots.push(GoalSlot {
                        entity: ea, state: STATE_IDLE, target_pos: dest, target_entity: g.target,
                        waypoints: Vec::new(), wp_index: 0, used_links: Vec::new(),
                        link_start: pos, link_end: pos, link_progress: 0.0, link_is_jump: false,
                        nav_version: u64::MAX, stuck_timer: 0.0, last_pos: pos,
                        vel: Vec2::ZERO, seen: stamp, reported_state: u32::MAX, partial: false, back: 0.0,
                    });
                    ni
                };
                let slot = &mut self.goal_slots[idx];
                let mut jump_trigger = 0.0f32;
                let mut pref = Vec2::ZERO;

                if g.active == 0 {
                    slot.state = STATE_IDLE;
                    slot.waypoints.clear();
                    slot.vel = Vec2::ZERO;
                    slot.stuck_timer = 0.0;
                } else if slot.state == STATE_LINK {
                    let dist = (slot.link_end - slot.link_start).length().max(0.1);
                    let dir = (slot.link_end - slot.link_start).xz().normalize_or(Vec2::ZERO);
                    pref = dir * speed;
                    slot.link_progress += (speed * dt) / dist;
                    if slot.link_progress >= 1.0 {
                        slot.state = STATE_MOVING;
                        slot.nav_version = u64::MAX;
                    }
                } else {
                    let dist_to_dest = (dest.xz() - pos.xz()).length();
                    if dist_to_dest <= stop_d && (dest.y - pos.y).abs() <= 2.0 {
                        if slot.state != STATE_ARRIVED {
                            let tgt = if g.target.is_none() { ea } else { g.target };
                            ev_arrived.push((ea, tgt, dist_to_dest, pos));
                        }
                        slot.state = STATE_ARRIVED;
                        slot.waypoints.clear();
                        slot.stuck_timer = 0.0;
                    } else {
                        let moved_goal = (dest - slot.target_pos).length_squared() > 0.25;
                        let door_closed = slot.used_links.iter().any(|&lid| {
                            self.nav.links.iter().find(|l| l.id == lid).map(|l| !l.enabled).unwrap_or(true)
                        });
                        let need_path = g.repath != 0
                            || slot.waypoints.is_empty()
                            || moved_goal
                            || door_closed
                            || slot.nav_version != self.nav_version;
                        if need_path && repath_budget > 0 && !self.nav.tiles.is_empty() {
                            repath_budget -= 1;
                            slot.target_pos = dest;
                            slot.target_entity = g.target;
                            slot.nav_version = self.nav_version;
                            if let Some(res) = find_path(&self.nav, feet, dest - Vec3::Y * (tall * 0.25), car.map_or(&filter, |_| &for_cars)) {
                                slot.waypoints = res.waypoints;
                                if car.is_some() {
                                    let nav = &self.nav;
                                    widen(&mut slot.waypoints, 2.6, |a, b| nav.raycast(a, b).is_none_or(|r| r.t >= 1.0));
                                }
                                slot.used_links = res.used_links;
                                // Below or above the goal is not there either.
                                slot.partial = res.partial || slot.waypoints.last().is_some_and(|p| (p.y - dest.y).abs() > 2.0);
                                slot.wp_index = if slot.waypoints.len() > 1 { 1 } else { 0 };
                                if res.partial && slot.waypoints.len() <= 1 && !self.dirty_tiles.is_empty() {
                                    // Corridor ahead is still building: advance toward the frontier.
                                    let flat_dir = (dest - pos).xz().normalize_or(Vec2::ZERO);
                                    let ahead = pos + Vec3::new(flat_dir.x, 0.0, flat_dir.y)
                                        * self.nav.tile_world_size.max(2.0);
                                    slot.waypoints = vec![pos, ahead];
                                    slot.wp_index = 1;
                                    slot.state = STATE_MOVING;
                                } else {
                                    slot.state = if res.partial && slot.waypoints.len() <= 1 {
                                        STATE_STUCK
                                    } else {
                                        STATE_MOVING
                                    };
                                }
                            } else if !self.dirty_tiles.is_empty() {
                                let flat_dir = (dest - pos).xz().normalize_or(Vec2::ZERO);
                                let ahead = pos + Vec3::new(flat_dir.x, 0.0, flat_dir.y)
                                    * self.nav.tile_world_size.max(2.0);
                                slot.waypoints = vec![pos, ahead];
                                slot.wp_index = 1;
                                slot.state = STATE_MOVING;
                            } else {
                                slot.waypoints.clear();
                                slot.used_links.clear();
                                slot.state = STATE_STUCK;
                            }
                        } else if self.nav.tiles.is_empty() && need_path {
                            // No navmesh yet: steer straight toward destination.
                            slot.target_pos = dest;
                            slot.partial = false;
                            slot.waypoints = vec![pos, dest];
                            slot.wp_index = 1;
                            slot.state = STATE_MOVING;
                        }

                        if slot.state == STATE_MOVING {
                            while slot.wp_index < slot.waypoints.len() {
                                let wp = slot.waypoints[slot.wp_index];
                                let reach = if car.is_some() { 2.8 } else { (radius * 1.1).max(0.35) };
                                if (wp.xz() - pos.xz()).length() <= reach {
                                    slot.wp_index += 1;
                                } else {
                                    break;
                                }
                            }
                            if slot.wp_index >= slot.waypoints.len() {
                                let tgt = if g.target.is_none() { ea } else { g.target };
                                if slot.partial {
                                    // As near as one gets, which is not there.
                                    slot.state = STATE_STUCK;
                                    ev_stuck.push((ea, tgt, 0.0, pos));
                                } else {
                                    slot.state = STATE_ARRIVED;
                                    ev_arrived.push((ea, tgt, dist_to_dest, pos));
                                }
                            } else {
                                let mut entered = None;
                                for &lid in &slot.used_links {
                                    let lopt = self.nav.links.iter()
                                        .find(|l| l.id == lid && l.enabled);
                                    if let Some(l) = lopt {
                                        if (l.start.xz() - pos.xz()).length() < radius + 0.6
                                            && (l.start.y - pos.y).abs() < 1.5
                                        {
                                            entered = Some((lid, l.start, l.end, l.kind == LinkKind::Jump));
                                            break;
                                        } else if l.bidirectional
                                            && (l.end.xz() - pos.xz()).length() < radius + 0.6
                                            && (l.end.y - pos.y).abs() < 1.5
                                        {
                                            entered = Some((lid, l.end, l.start, l.kind == LinkKind::Jump));
                                            break;
                                        }
                                    }
                                }
                                if let Some((lid, ls, le, is_jump)) = entered {
                                    slot.used_links.retain(|&x| x != lid);
                                    slot.state = STATE_LINK;
                                    slot.link_start = ls;
                                    slot.link_end = le;
                                    slot.link_progress = 0.0;
                                    slot.link_is_jump = is_jump;
                                    if is_jump { jump_trigger = jump_spd; }
                                    pref = (le - ls).xz().normalize_or(Vec2::ZERO) * speed;
                                } else {
                                    let wp = slot.waypoints[slot.wp_index];
                                    let d = wp.xz() - pos.xz();
                                    let dist = d.length();
                                    if dist > 1e-4 {
                                        let spd = match car {
                                            Some(_) => fast_enough(pos, &slot.waypoints[slot.wp_index..], speed),
                                            // People slow down before they stand. Whoever is after somebody doesn't.
                                            None if g.target.is_none() && slot.wp_index + 1 == slot.waypoints.len() => {
                                                let left = (dist_to_dest - stop_d).max(0.0);
                                                speed.min((BRAKES * 2.0 * left + SLOWEST * SLOWEST).sqrt()).min(dist / dt.max(0.01))
                                            }
                                            None => speed.min(dist / dt.max(0.01)),
                                        };
                                        pref = (d / dist) * spd;
                                    }
                                }
                            }
                            if (pos.xz() - slot.last_pos.xz()).length() < 0.05 * dt {
                                slot.stuck_timer += dt;
                                if slot.stuck_timer > 1.0 {
                                    slot.state = STATE_STUCK;
                                    ev_stuck.push((
                                        ea,
                                        if g.target.is_none() { ea } else { g.target },
                                        slot.stuck_timer, pos,
                                    ));
                                    slot.stuck_timer = 0.0;
                                    slot.nav_version = u64::MAX;
                                }
                            } else {
                                slot.stuck_timer = 0.0;
                                slot.last_pos = pos;
                            }
                        } else if slot.state == STATE_STUCK && slot.reported_state != STATE_STUCK {
                            let tgt = if g.target.is_none() { ea } else { g.target };
                            ev_stuck.push((ea, tgt, slot.stuck_timer, pos));
                        }
                    }
                }
                self.orca_buf.push(OrcaAgent {
                    id: ea.index,
                    pos: pos.xz(),
                    vel: slot.vel,
                    pref_vel: pref,
                    radius,
                    max_speed: if g.active == 0 { 0.0 } else { speed },
                });
                goal_meta.push((e_idx, idx, g.repath != 0, jump_trigger, pos.y, tall * 0.5, if g.turns.is_finite() { g.turns * dt } else { 0.0 }));
            }
        }
        // Only sweep/swap_remove dead goal slots when at least one slot went unseen (O(1) steady state).
        if self.goal_slots.len() != goal_meta.len() {
            let mut gi = 0;
            while gi < self.goal_slots.len() {
                if self.goal_slots[gi].seen != stamp {
                    let dead_ei = self.goal_slots[gi].entity.index as usize;
                    // Somebody new may already have its number.
                    if self.goal_slot_map.get(dead_ei) == Some(&(gi as u32)) {
                        self.goal_slot_map[dead_ei] = u32::MAX;
                    }
                    self.goal_slots.swap_remove(gi);
                    if gi < self.goal_slots.len() {
                        let moved_ei = self.goal_slots[gi].entity.index as usize;
                        if moved_ei < self.goal_slot_map.len() {
                            self.goal_slot_map[moved_ei] = gi as u32;
                        }
                    }
                } else {
                    gi += 1;
                }
            }
            for gm in &mut goal_meta {
                let ei = gm.0 as usize;
                if ei < self.goal_slot_map.len() {
                    gm.1 = self.goal_slot_map[ei] as usize;
                }
            }
        }

        // Single parallel deterministic ORCA pass over all active walkers.
        self.orca.step(pool, &mut self.orca_buf, &[], dt);

        // Write `Walker.wish` (and `jump`), or advance `Place.position` directly if no `Walker`.
        let p_tbl = world.table_number(Place::NAME).ok();
        let w_tbl = if has_walkers { world.table_number(Walker::NAME).ok() } else { None };
        let g_tbl = world.table_number(Goal::NAME).ok();
        let (Some(pt_idx), Some(gt_idx)) = (p_tbl, g_tbl) else { return };
        let wish_off = w_tbl.and_then(|wi| {
            world.tables()[wi].schema().fields.iter()
                .find(|f| f.name == "wish").map(|f| f.offset as usize / 4)
        });
        let jump_off = w_tbl.and_then(|wi| {
            world.tables()[wi].schema().fields.iter()
                .find(|f| f.name == "jump").map(|f| f.offset as usize / 4)
        });
        let pos_off = world.tables()[pt_idx].schema().fields.iter()
            .find(|f| f.name == "position").map(|f| f.offset as usize / 4);
        let rot_off = world.tables()[pt_idx].schema().fields.iter()
            .find(|f| f.name == "rotation").map(|f| f.offset as usize / 4);
        let state_off = world.tables()[gt_idx].schema().fields.iter()
            .find(|f| f.name == "state").map(|f| f.offset as usize / 4);
        let repath_off = world.tables()[gt_idx].schema().fields.iter()
            .find(|f| f.name == "repath").map(|f| f.offset as usize / 4);

        for (i, &(e_idx, slot_idx, clear_repath, jump_spd, cur_y, half, turns)) in goal_meta.iter().enumerate() {
            let mut oa = self.orca_buf[i];
            let slot = &mut self.goal_slots[slot_idx];
            let is_car = row_of::<Car>(world, e_idx).is_some();
            // Others may push one aside, but not off the stairs. Where nothing is built yet there is no edge.
            if slot.state == STATE_MOVING && !is_car && !(slot.partial && !self.dirty_tiles.is_empty()) {
                let before = oa.pos - oa.vel * dt;
                oa.vel = self.nav.stay_on(Vec3::new(before.x, cur_y - half, before.y), oa.vel, 0.25);
                oa.pos = before + oa.vel * dt;
            }
            slot.vel = oa.vel;
            let state = slot.state;
            let state_changed = slot.reported_state != state;
            slot.reported_state = state;
            let is_link = slot.state == STATE_LINK;
            let link_p = slot.link_start.lerp(slot.link_end, slot.link_progress.clamp(0.0, 1.0));
            if let Some(e) = world.entity(e_idx).filter(|_| is_car) {
                let goes = state == STATE_MOVING || is_link;
                drive(world, e, goes.then_some(oa.vel), &mut slot.back, dt);
            }
            let wrote_walker = is_car || if let (Some(wi), Some(wo), Some(jo)) = (w_tbl, wish_off, jump_off) {
                let wt = &mut world.tables_mut()[wi];
                if let Some(wr) = wt.row_of(e_idx) {
                    let ws = wt.stride();
                    let wb = wr * ws;
                    let words = wt.words_mut();
                    // Nobody is at full speed with the first step. Slowing down and turns are as they were asked for.
                    let before = f32::from_bits(words[wb + wo]).hypot(f32::from_bits(words[wb + wo + 2]));
                    let most = if before.is_finite() { before + oa.vel.length() * GAINS * dt } else { f32::MAX };
                    let part = (most / oa.vel.length().max(1e-6)).min(1.0);
                    let wish = Vec3::new(oa.vel.x, 0.0, oa.vel.y) * part;
                    words[wb + wo] = wish.x.to_bits();
                    words[wb + wo + 1] = 0.0f32.to_bits();
                    words[wb + wo + 2] = wish.z.to_bits();
                    if jump_spd > 0.0 {
                        words[wb + jo] = jump_spd.to_bits();
                    }
                    true
                } else { false }
            } else { false };
            if !wrote_walker && (state == STATE_MOVING || is_link) {
                if let Some(po) = pos_off {
                    let next = if is_link {
                        link_p
                    } else {
                        Vec3::new(oa.pos.x, cur_y, oa.pos.y)
                    };
                    let pt = &mut world.tables_mut()[pt_idx];
                    if let Some(pr) = pt.row_of(e_idx) {
                        let pb = pr * pt.stride();
                        let words = pt.words_mut();
                        words[pb + po] = next.x.to_bits();
                        words[pb + po + 1] = next.y.to_bits();
                        words[pb + po + 2] = next.z.to_bits();
                    }
                }
            }
            if let (Some(ro), true) = (rot_off, turns > 0.0 && !is_car && oa.vel.length_squared() > 0.04 && (state == STATE_MOVING || is_link)) {
                let pt = &mut world.tables_mut()[pt_idx];
                if let Some(pr) = pt.row_of(e_idx) {
                    let at = pr * pt.stride() + ro;
                    let words = &pt.words()[at..at + 4];
                    let [x, y, z, w] = [words[0], words[1], words[2], words[3]].map(f32::from_bits);
                    let ahead = Quat::new(x, y, z, w) * -Vec3::Z;
                    let (now, to) = (aero_math::atan2(-ahead.x, -ahead.z), aero_math::atan2(-oa.vel.x, -oa.vel.y));
                    let left = to - now - aero_math::TAU * ((to - now) / aero_math::TAU).round();
                    if left.abs() > 0.01 {
                        let turned = Quat::from_axis_angle(Vec3::Y, now + left.clamp(-turns, turns));
                        for (word, v) in pt.words_mut()[at..at + 4].iter_mut().zip([turned.x, turned.y, turned.z, turned.w]) {
                            *word = v.to_bits();
                        }
                    }
                }
            }
            if state_changed || clear_repath {
                let gt = &mut world.tables_mut()[gt_idx];
                if let Some(gr) = gt.row_of(e_idx) {
                    let gb = gr * gt.stride();
                    let words = gt.words_mut();
                    if let Some(so) = state_off { words[gb + so] = state; }
                    if clear_repath {
                        if let Some(ro) = repath_off { words[gb + ro] = 0; }
                    }
                }
            }
        }

        if !ev_arrived.is_empty() || !ev_stuck.is_empty() {
            if self.ev_arrived == 0 {
                self.ev_arrived = world.texts.put("arrived").0;
                self.ev_stuck = world.texts.put("stuck").0;
            }
            for (src, tgt, dist, at) in ev_arrived {
                let kind = Text(self.ev_arrived);
                world.events.send(Event { kind, source: src, target: tgt, value: dist, at });
            }
            for (src, tgt, secs, at) in ev_stuck {
                let kind = Text(self.ev_stuck);
                world.events.send(Event { kind, source: src, target: tgt, value: secs, at });
            }
        }
    }
}

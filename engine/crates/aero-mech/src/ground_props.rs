//! Solid tree trunks and boulders kept by ground square and stamp, materialized only near
//! moving bodies, walkers, vehicles, or active blasts. Strong blasts or heavy impacts fell trees
//! into dynamic trunks that break into logs on hard ground impact.
use crate::snapshot::{R, W};
use crate::Mechanics;
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{
    BodyDesc, BodyId, Material, Shape, ShapeId, World as PhysWorld, MAT_STONE, MAT_WOOD,
};
use aero_world::Entity;
use std::collections::BTreeMap;

/// Tag bit in `BodyStore::user_data` distinguishing standing solid props from ordinary bodies.
pub(crate) const PROP_USER_TAG: u64 = 0x5052_0000_0000_0000;
/// Active radius around moving bodies, walkers, vehicles, or blasts where props get physics bodies.
const PROP_ACTIVE_RADIUS: f32 = 20.0;
/// Hysteresis unload radius so props don't thrash at the edge of the active bubble.
const PROP_UNLOAD_RADIUS: f32 = 34.0;
/// Minimum blast push (Pa*s equivalent from `Boom::push_at`) required to fell a tree.
pub(crate) const TREE_FELL_PUSH: f32 = 140.0;
/// Minimum collision impulse (N*s) required for a car or heavy body to fell a standing tree.
const TREE_FELL_IMPULSE: f32 = 1800.0;
/// A blast this many times stronger than what fells a tree breaks one that lies.
const TRUNK_BREAK_PUSH: f32 = 3.0;
/// A hit that would change the speed of a whole trunk this much (m/s) breaks it. The ground that it falls on does not.
const TRUNK_BREAK_SPEED: f32 = 14.0;
/// Wood density in kg/m^3 for falling tree trunks and logs.
const WOOD_DENSITY: f32 = 550.0;

/// One solid tree trunk or boulder standing on a ground square.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SolidProp {
    /// Deterministic ID derived from standing position (matches `prop_id(position)`).
    pub id: u64,
    pub position: Vec3,
    pub radius: f32,
    pub height: f32,
    pub is_tree: bool,
}

impl SolidProp {
    /// Builds a `SolidProp` with a stable quantized-XZ ID matching `Library` tree hiding.
    pub fn new(position: Vec3, radius: f32, height: f32, is_tree: bool) -> Self {
        Self { id: prop_id(position), position, radius, height, is_tree }
    }
}

/// Deterministic 48-bit ID derived from quantized `(x, z)` so props match across reloads.
pub fn prop_id(pos: Vec3) -> u64 {
    let qx = (pos.x * 16.0).round() as i32 as u32;
    let qz = (pos.z * 16.0).round() as i32 as u32;
    let mut h = (qx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (qz as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (h ^ (h >> 31)) & 0x0000_FFFF_FFFF_FFFF
}

/// Read-only view of a felled tree (unbroken falling trunk or split logs) for rendering.
#[derive(Clone, Debug, PartialEq)]
pub struct FelledTreeView {
    pub id: u64,
    pub standing_pos: Vec3,
    pub broken: bool,
    /// Each part is `(world_center, world_rot, radius, half_height)`.
    pub parts: Vec<(Vec3, Quat, f32, f32)>,
}

#[derive(Clone, Debug)]
pub(crate) struct SquareProps {
    pub stamp: u64,
    pub entity: Entity,
    pub bounds: Aabb,
    pub props: Vec<SolidProp>,
    /// Materialized static cylinder bodies keyed by `SolidProp::id`.
    pub live: BTreeMap<u64, (BodyId, ShapeId)>,
}

#[derive(Clone, Debug)]
pub(crate) struct FelledTree {
    pub id: u64,
    pub standing_pos: Vec3,
    pub radius: f32,
    pub height: f32,
    pub broken: bool,
    pub age: f32,
    /// `(body, shape, radius, half_height)` for the falling trunk or its broken logs.
    pub parts: Vec<(BodyId, ShapeId, f32, f32)>,
}

impl Mechanics {
    /// Registers solid tree/boulder props by square key and stamp. Unchanged stamps are skipped.
    /// Static cylinder bodies are only materialized near moving bodies, walkers, or blasts.
    pub fn set_ground_props<'a>(
        &mut self,
        entity: Entity,
        squares: impl Iterator<Item = ([i32; 2], u64, &'a [SolidProp])>,
    ) {
        let mut old = std::mem::take(&mut self.ground_props);
        let mut removed_bodies = Vec::new();
        let mut removed_shapes = Vec::new();
        for (key, stamp, props) in squares {
            if let Some(sq) = old.remove(&key) {
                if sq.stamp == stamp && sq.entity == entity {
                    self.ground_props.insert(key, sq);
                    continue;
                }
                for (_, (b, s)) in sq.live {
                    removed_bodies.push(b);
                    removed_shapes.push(s);
                }
            }
            if props.is_empty() {
                continue;
            }
            let mut bounds = Aabb::EMPTY;
            let mut sorted = props.to_vec();
            sorted.sort_by_key(|p| p.id);
            for p in &sorted {
                let r = p.radius.max(0.05);
                let h = p.height.max(0.2);
                bounds = bounds.join(Aabb {
                    min: p.position - Vec3::new(r, 0.0, r),
                    max: p.position + Vec3::new(r, h, r),
                });
            }
            self.ground_props.insert(
                key,
                SquareProps { stamp, entity, bounds, props: sorted, live: BTreeMap::new() },
            );
        }
        for (_, sq) in old {
            for (_, (b, s)) in sq.live {
                removed_bodies.push(b);
                removed_shapes.push(s);
            }
        }
        if !removed_bodies.is_empty() {
            self.phys.remove_bodies(&removed_bodies);
            for s in removed_shapes {
                self.phys.remove_shape(s);
            }
        }
    }

    /// Standing world positions of all felled trees so `Library` can hide them.
    pub fn felled_tree_positions(&self) -> &[Vec3] {
        &self.felled_hidden
    }

    /// Monotonically bumped when a tree is felled or any felled trunk/log moves.
    pub fn felled_trees_version(&self) -> u64 {
        self.felled_version
    }

    /// Current world poses for every felled tree trunk or its broken log segments.
    pub fn felled_tree_views(&self) -> Vec<FelledTreeView> {
        let mut out = Vec::with_capacity(self.felled_trees.len());
        for ft in self.felled_trees.values() {
            let mut parts = Vec::with_capacity(ft.parts.len());
            for &(b, _, r, hh) in &ft.parts {
                if let (Some(p), Some(q)) = (self.phys.position(b), self.phys.rotation(b)) {
                    parts.push((p, q, r, hh));
                }
            }
            out.push(FelledTreeView {
                id: ft.id,
                standing_pos: ft.standing_pos,
                broken: ft.broken,
                parts,
            });
        }
        out
    }

    /// Collects active focus points (awake dynamic/kinematic bodies, walkers, vehicles, waves).
    fn active_prop_centers(&self) -> Vec<Vec3> {
        let mut centers: Vec<Vec3> = Vec::new();
        let b = &self.phys.bodies;
        for &bi in self.phys.awake_indices() {
            let i = bi as usize;
            if b.alive[i] && !b.is_asleep(i) && (b.user_data[i] & 0xFFFF_0000_0000_0000) != PROP_USER_TAG {
                let p = b.pos(i);
                // Grid-snap to 4 m buckets to keep the list tiny in large explosions.
                let snap = Vec3::new((p.x * 0.25).round() * 4.0, p.y, (p.z * 0.25).round() * 4.0);
                if !centers.iter().any(|c| (c.x - snap.x).abs() < 0.1 && (c.z - snap.z).abs() < 0.1) {
                    centers.push(snap);
                }
            }
        }
        for w in &self.walker_slots {
            if w.active {
                centers.push(w.ctrl.position);
            }
        }
        for v in &self.vehicle_slots {
            if let Some(p) = self.phys.position(v.vehicle.chassis) {
                centers.push(p);
            }
        }
        for w in &self.waves {
            centers.push(w.boom.at);
        }
        centers
    }

    /// Materializes static cylinders for props near moving entities and unloads distant ones.
    pub(crate) fn update_ground_props_near_active(&mut self) {
        if self.ground_props.is_empty() {
            return;
        }
        let centers = self.active_prop_centers();
        if centers.is_empty() {
            return;
        }
        let add_r2 = PROP_ACTIVE_RADIUS * PROP_ACTIVE_RADIUS;
        let rem_r2 = PROP_UNLOAD_RADIUS * PROP_UNLOAD_RADIUS;
        let mut to_add: Vec<([i32; 2], Entity, SolidProp)> = Vec::new();
        let mut to_rem_bodies = Vec::new();
        let mut to_rem_shapes = Vec::new();
        for (&key, sq) in &mut self.ground_props {
            let near_sq = centers.iter().any(|c| {
                let dx = c.x.clamp(sq.bounds.min.x, sq.bounds.max.x) - c.x;
                let dz = c.z.clamp(sq.bounds.min.z, sq.bounds.max.z) - c.z;
                dx * dx + dz * dz <= rem_r2
            });
            if !near_sq && sq.live.is_empty() {
                continue;
            }
            if !sq.live.is_empty() {
                let mut drop_ids = Vec::new();
                for (&id, _) in &sq.live {
                    if self.felled_trees.contains_key(&id) {
                        drop_ids.push(id);
                        continue;
                    }
                    if let Some(p) = sq.props.iter().find(|p| p.id == id) {
                        let keep = centers.iter().any(|c| {
                            let (dx, dz) = (c.x - p.position.x, c.z - p.position.z);
                            dx * dx + dz * dz <= rem_r2
                        });
                        if !keep {
                            drop_ids.push(id);
                        }
                    } else {
                        drop_ids.push(id);
                    }
                }
                for id in drop_ids {
                    if let Some((body, shape)) = sq.live.remove(&id) {
                        to_rem_bodies.push(body);
                        to_rem_shapes.push(shape);
                    }
                }
            }
            if near_sq {
                for &p in &sq.props {
                    if self.felled_trees.contains_key(&p.id) || sq.live.contains_key(&p.id) {
                        continue;
                    }
                    let want = centers.iter().any(|c| {
                        let (dx, dz) = (c.x - p.position.x, c.z - p.position.z);
                        dx * dx + dz * dz <= add_r2
                    });
                    if want {
                        to_add.push((key, sq.entity, p));
                    }
                }
            }
        }
        if !to_rem_bodies.is_empty() {
            self.phys.remove_bodies(&to_rem_bodies);
            for s in to_rem_shapes {
                self.phys.remove_shape(s);
            }
        }
        for (key, entity, p) in to_add {
            let r = p.radius.max(0.05);
            let hh = (p.height * 0.5).max(0.2);
            let shape = self.phys.add_shape(Shape::Cylinder { radius: r, half_height: hh });
            let mut desc = BodyDesc::static_body(shape, p.position + Vec3::Y * hh);
            desc.material = Material {
                friction: if p.is_tree { 0.65 } else { 0.8 },
                kind: if p.is_tree { MAT_WOOD } else { MAT_STONE },
                ..Material::default()
            };
            let Ok(body) = self.phys.add_body(desc) else {
                self.phys.remove_shape(shape);
                continue;
            };
            let bi = body.index as usize;
            self.phys.bodies.user_data[bi] = PROP_USER_TAG | p.id;
            if self.body_to_entity.len() <= bi {
                self.body_to_entity.resize(bi + 1, Entity::NONE);
            }
            self.body_to_entity[bi] = entity;
            if let Some(sq) = self.ground_props.get_mut(&key) {
                sq.live.insert(p.id, (body, shape));
            }
        }
    }

    /// Fells standing trees hit by strong active blast waves.
    pub(crate) fn fell_trees_from_blasts(&mut self) {
        if self.ground_props.is_empty() || self.waves.is_empty() {
            return;
        }
        let mut hits: Vec<(u64, Vec3, Vec3)> = Vec::new();
        for sq in self.ground_props.values() {
            for &p in &sq.props {
                if !p.is_tree || self.felled_trees.contains_key(&p.id) {
                    continue;
                }
                let mid = p.position + Vec3::Y * (p.height * 0.5);
                let mut best_push = 0.0f32;
                let mut best_dir = Vec3::X;
                for w in &self.waves {
                    if !w.reach_box.contains(mid) && w.boom.at.distance(mid) > w.boom.reach() + p.height {
                        continue;
                    }
                    let dist = (mid - w.boom.at).length();
                    let push = w.boom.push_at(dist);
                    if push >= TREE_FELL_PUSH && push > best_push {
                        best_push = push;
                        let flat = Vec3::new(mid.x - w.boom.at.x, 0.0, mid.z - w.boom.at.z);
                        best_dir = flat.normalize_or(Vec3::X);
                    }
                }
                if best_push >= TREE_FELL_PUSH {
                    let speed = (best_push * 0.025).clamp(2.5, 10.0);
                    hits.push((p.id, best_dir * speed, mid));
                }
            }
        }
        hits.sort_by_key(|h| h.0);
        for (id, vel, hit_at) in hits {
            self.fell_tree(id, vel, hit_at);
        }
        let is_hit = |t: &FelledTree| {
            let Some(at) = self.phys.position(t.parts.first()?.0).filter(|_| !t.broken && t.age > 0.5) else { return None };
            self.waves.iter().any(|w| w.boom.push_at((at - w.boom.at).length()) >= TREE_FELL_PUSH * TRUNK_BREAK_PUSH).then_some(t.id)
        };
        let broken: Vec<u64> = self.felled_trees.values().filter_map(is_hit).collect();
        for id in broken {
            self.break_felled_tree(id);
        }
    }

    /// Checks ranked collision impacts for tree-felling hits and falling-trunk snapping.
    pub(crate) fn step_felled_trees(&mut self, dt: f32) {
        if self.ground_props.is_empty() && self.felled_trees.is_empty() {
            return;
        }
        let mut to_fell: Vec<(u64, Vec3, Vec3)> = Vec::new();
        let mut to_break: Vec<u64> = Vec::new();
        let impacts = &self.phys.impacts;
        for imp in impacts {
            for (me, other, n_sign) in [(imp.body_a, imp.body_b, -1.0f32), (imp.body_b, imp.body_a, 1.0f32)] {
                if !self.phys.is_valid(me) {
                    continue;
                }
                let tag = self.phys.bodies.user_data[me.index as usize];
                if (tag & 0xFFFF_0000_0000_0000) != PROP_USER_TAG {
                    continue;
                }
                let id = tag & 0x0000_FFFF_FFFF_FFFF;
                if !self.felled_trees.contains_key(&id) {
                    if imp.impulse >= TREE_FELL_IMPULSE && self.is_tree_prop(id) {
                        let push_dir = (imp.normal * n_sign)
                            .normalize_or(self.phys.linear_velocity(other).unwrap_or(Vec3::X));
                        let flat = Vec3::new(push_dir.x, 0.0, push_dir.z).normalize_or(Vec3::X);
                        let speed = (imp.impulse / 700.0).clamp(2.5, 9.0);
                        to_fell.push((id, flat * speed, imp.point));
                    }
                } else if let Some(ft) = self.felled_trees.get(&id) {
                    if !ft.broken && ft.age > 0.15 {
                        let mass = self.phys.mass(me).unwrap_or(f32::MAX);
                        if imp.impulse >= mass * TRUNK_BREAK_SPEED {
                            to_break.push(id);
                        }
                    }
                }
            }
        }
        to_fell.sort_by_key(|x| x.0);
        to_fell.dedup_by_key(|x| x.0);
        for (id, vel, hit_at) in to_fell {
            self.fell_tree(id, vel, hit_at);
        }
        to_break.sort_unstable();
        to_break.dedup();
        for id in to_break {
            self.break_felled_tree(id);
        }
        self.hold_felled_trees();
        let mut any_awake = false;
        for ft in self.felled_trees.values_mut() {
            ft.age += dt;
            for &(b, _, _, _) in &ft.parts {
                if self.phys.is_asleep(b) == Some(false) {
                    any_awake = true;
                }
            }
        }
        if any_awake {
            self.felled_version = self.felled_version.wrapping_add(1);
        }
    }

    /// Felled trees wait where they are while there is no ground below them, because nobody is near.
    fn hold_felled_trees(&mut self) {
        let side = self.ground_side;
        if side <= 0.0 {
            return;
        }
        for &(body, ..) in self.felled_trees.values().flat_map(|t| &t.parts) {
            let Some(at) = self.phys.position(body) else { continue };
            let key = [at.x, at.z].map(|v| (v / side).floor() as i32);
            if !self.ground.contains_key(&key) && self.phys.is_asleep(body) == Some(false) {
                self.phys.set_velocity(body, Vec3::ZERO, Vec3::ZERO);
                self.phys.sleep_body(body);
            }
        }
    }

    fn is_tree_prop(&self, id: u64) -> bool {
        for sq in self.ground_props.values() {
            if let Ok(i) = sq.props.binary_search_by_key(&id, |p| p.id) {
                return sq.props[i].is_tree;
            }
        }
        false
    }

    /// Removes a standing tree collider and spawns a dynamic falling trunk cylinder.
    pub fn fell_tree(&mut self, id: u64, push_vel: Vec3, hit_at: Vec3) -> bool {
        if self.felled_trees.contains_key(&id) {
            return false;
        }
        let mut found: Option<(Entity, SolidProp, Option<(BodyId, ShapeId)>)> = None;
        for sq in self.ground_props.values_mut() {
            if let Ok(i) = sq.props.binary_search_by_key(&id, |p| p.id) {
                let p = sq.props[i];
                if !p.is_tree {
                    return false;
                }
                let live = sq.live.remove(&id);
                found = Some((sq.entity, p, live));
                break;
            }
        }
        let Some((entity, prop, live)) = found else { return false };
        if let Some((b, s)) = live {
            self.phys.remove_body(b);
            self.phys.remove_shape(s);
        }
        let r = prop.radius.max(0.08);
        let hh = (prop.height * 0.5).max(0.6);
        let center = prop.position + Vec3::Y * hh;
        let shape = self.phys.add_shape(Shape::Cylinder { radius: r, half_height: hh });
        let mut desc = BodyDesc::dynamic(shape, center);
        desc.density = WOOD_DENSITY;
        desc.linear_damping = 0.08;
        desc.angular_damping = 0.15;
        desc.material = Material {
            friction: 0.65,
            restitution: 0.05,
            rolling_resistance: 0.08,
            kind: MAT_WOOD,
            ..Material::default()
        };
        let Ok(body) = self.phys.add_body(desc) else {
            self.phys.remove_shape(shape);
            return false;
        };
        let bi = body.index as usize;
        self.phys.bodies.user_data[bi] = PROP_USER_TAG | id;
        if self.body_to_entity.len() <= bi {
            self.body_to_entity.resize(bi + 1, Entity::NONE);
        }
        self.body_to_entity[bi] = entity;
        // Apply a tipping impulse above the base so the trunk falls over convincingly.
        let dir = Vec3::new(push_vel.x, 0.0, push_vel.z).normalize_or(Vec3::X);
        let tip_point = Vec3::new(center.x, (hit_at.y).clamp(prop.position.y + hh * 0.5, prop.position.y + hh * 1.8), center.z);
        let mass = self.phys.mass(body).unwrap_or(100.0);
        self.phys.apply_impulse_at(body, dir * (push_vel.length().clamp(1.5, 10.0) * mass * 0.45), tip_point);
        self.felled_trees.insert(
            id,
            FelledTree {
                id,
                standing_pos: prop.position,
                radius: r,
                height: prop.height,
                broken: false,
                age: 0.0,
                parts: vec![(body, shape, r, hh)],
            },
        );
        self.felled_hidden.push(prop.position);
        self.felled_version = self.felled_version.wrapping_add(1);
        true
    }

    fn break_felled_tree(&mut self, id: u64) {
        let Some(ft) = self.felled_trees.get_mut(&id) else { return };
        if ft.broken || ft.parts.is_empty() {
            return;
        }
        let (old_body, old_shape, r, hh) = ft.parts[0];
        let (Some(pos), Some(rot)) = (self.phys.position(old_body), self.phys.rotation(old_body)) else {
            return;
        };
        let vel = self.phys.linear_velocity(old_body).unwrap_or(Vec3::ZERO);
        let spin = self.phys.angular_velocity(old_body).unwrap_or(Vec3::ZERO);
        let entity = self.body_to_entity.get(old_body.index as usize).copied().unwrap_or(Entity::NONE);
        self.phys.remove_body(old_body);
        self.phys.remove_shape(old_shape);
        let seg_count = 3usize;
        let seg_hh = (hh / seg_count as f32).max(0.25);
        let axis = rot * Vec3::Y;
        let side = rot * Vec3::X;
        let mut parts = Vec::with_capacity(seg_count);
        for k in 0..seg_count {
            let offset_y = (k as f32 - 1.0) * (seg_hh * 2.02);
            let seg_pos = pos + axis * offset_y;
            let seg_r = (r * (1.0 - 0.12 * k as f32)).max(0.06);
            let shape = self.phys.add_shape(Shape::Cylinder { radius: seg_r, half_height: seg_hh });
            let mut desc = BodyDesc::dynamic(shape, seg_pos);
            desc.rotation = rot;
            desc.density = WOOD_DENSITY;
            desc.linear_damping = 0.1;
            desc.angular_damping = 0.2;
            let scatter = ((k as f32) - 1.0) * 0.6;
            desc.linear_velocity = vel + side * scatter + Vec3::Y * 0.6;
            desc.angular_velocity = spin + axis.cross(side) * (scatter * 0.8);
            desc.material = Material {
                friction: 0.7,
                restitution: 0.05,
                rolling_resistance: 0.12,
                kind: MAT_WOOD,
                ..Material::default()
            };
            if let Ok(b) = self.phys.add_body(desc) {
                let bi = b.index as usize;
                self.phys.bodies.user_data[bi] = PROP_USER_TAG | id;
                if self.body_to_entity.len() <= bi {
                    self.body_to_entity.resize(bi + 1, Entity::NONE);
                }
                self.body_to_entity[bi] = entity;
                parts.push((b, shape, seg_r, seg_hh));
            } else {
                self.phys.remove_shape(shape);
            }
        }
        ft.broken = true;
        ft.parts = parts;
        self.felled_version = self.felled_version.wrapping_add(1);
    }

    pub(crate) fn save_ground_props(&self, w: &mut W) {
        w.u32(self.ground_props.len() as u32);
        for (key, sq) in &self.ground_props {
            w.i32(key[0]);
            w.i32(key[1]);
            w.u64(sq.stamp);
            w.u32(sq.entity.index);
            w.u32(sq.entity.generation);
            w.vec3(sq.bounds.min);
            w.vec3(sq.bounds.max);
            w.u32(sq.props.len() as u32);
            for p in &sq.props {
                w.u64(p.id);
                w.vec3(p.position);
                w.f32(p.radius);
                w.f32(p.height);
                w.bool(p.is_tree);
            }
            w.u32(sq.live.len() as u32);
            for (&id, &(b, s)) in &sq.live {
                w.u64(id);
                for v in [b.index, b.gen, s.index, s.gen] {
                    w.u32(v);
                }
            }
        }
        w.u32(self.felled_trees.len() as u32);
        for ft in self.felled_trees.values() {
            w.u64(ft.id);
            w.vec3(ft.standing_pos);
            w.f32(ft.radius);
            w.f32(ft.height);
            w.bool(ft.broken);
            w.f32(ft.age);
            w.u32(ft.parts.len() as u32);
            for &(b, s, r, hh) in &ft.parts {
                for v in [b.index, b.gen, s.index, s.gen] {
                    w.u32(v);
                }
                w.f32(r);
                w.f32(hh);
            }
        }
        w.u64(self.felled_version);
    }
}

pub(crate) fn load_ground_props(
    r: &mut R<'_>,
    phys: &PhysWorld,
) -> Result<(BTreeMap<[i32; 2], SquareProps>, BTreeMap<u64, FelledTree>, Vec<Vec3>, u64), String> {
    let mut props_map = BTreeMap::new();
    for _ in 0..r.count()? {
        let key = [r.i32()?, r.i32()?];
        let stamp = r.u64()?;
        let entity = Entity { index: r.u32()?, generation: r.u32()? };
        let bounds = Aabb { min: r.vec3()?, max: r.vec3()? };
        let pn = r.count()?;
        let mut props = Vec::with_capacity(pn);
        for _ in 0..pn {
            props.push(SolidProp {
                id: r.u64()?,
                position: r.vec3()?,
                radius: r.f32()?,
                height: r.f32()?,
                is_tree: r.bool()?,
            });
        }
        let mut live = BTreeMap::new();
        for _ in 0..r.count()? {
            let id = r.u64()?;
            let body = BodyId { index: r.u32()?, gen: r.u32()? };
            let shape = ShapeId { index: r.u32()?, gen: r.u32()? };
            if !phys.is_valid(body) || phys.shape(shape).is_none() {
                return Err("ground prop without a body in mech snapshot".into());
            }
            live.insert(id, (body, shape));
        }
        props_map.insert(key, SquareProps { stamp, entity, bounds, props, live });
    }
    let mut felled = BTreeMap::new();
    let mut hidden = Vec::new();
    for _ in 0..r.count()? {
        let id = r.u64()?;
        let standing_pos = r.vec3()?;
        let radius = r.f32()?;
        let height = r.f32()?;
        let broken = r.bool()?;
        let age = r.f32()?;
        let ptn = r.count()?;
        let mut parts = Vec::with_capacity(ptn);
        for _ in 0..ptn {
            let body = BodyId { index: r.u32()?, gen: r.u32()? };
            let shape = ShapeId { index: r.u32()?, gen: r.u32()? };
            let pr = r.f32()?;
            let phh = r.f32()?;
            if !phys.is_valid(body) || phys.shape(shape).is_none() {
                return Err("felled tree part without a body in mech snapshot".into());
            }
            parts.push((body, shape, pr, phh));
        }
        hidden.push(standing_pos);
        felled.insert(id, FelledTree { id, standing_pos, radius, height, broken, age, parts });
    }
    let ver = r.u64()?;
    Ok((props_map, felled, hidden, ver))
}

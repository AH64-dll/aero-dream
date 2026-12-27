//! Things that break: `breakable` bodies losing pieces where hit, falling when unsupported,
//! culling below the world, and crumbling oldest/least-visible loose pieces to dust at budget.
use crate::components::Breakable;
use crate::Mechanics;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{
    BodyDesc, BodyId, BodyKind, CompoundChild, ContactEventKind, Cut, Pattern, PatternKind,
    QueryFilter, Shape, ShapeId, Stress,
};
use aero_script::{row_of, rows, Body, Component};
use aero_world::{Entity, Event, Text, Value, World};
use std::collections::BTreeMap;
use std::sync::Arc;

/// Material properties for a `breakable` body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stuff {
    pub kind: PatternKind,
    /// Pascals that a bond holds.
    pub holds: f32,
    /// Joules to break one square metre of bond.
    pub costs: f32,
    pub friction: f32,
}

pub(crate) fn mat_kind_of(kind: PatternKind) -> u8 {
    match kind {
        PatternKind::Brick => aero_physics::MAT_BRICK,
        PatternKind::Wood => aero_physics::MAT_WOOD,
        PatternKind::Glass => aero_physics::MAT_GLASS,
        PatternKind::Metal => aero_physics::MAT_METAL,
        PatternKind::Stone | PatternKind::Concrete => aero_physics::MAT_STONE,
    }
}

pub(crate) fn stuff(name: &str) -> Stuff {
    match name {
        "brick" => Stuff { kind: PatternKind::Brick, holds: 0.3e6, costs: 700.0, friction: 0.7 },
        "wood" => Stuff { kind: PatternKind::Wood, holds: 6.0e6, costs: 5000.0, friction: 0.5 },
        "glass" => Stuff { kind: PatternKind::Glass, holds: 3.0e6, costs: 40.0, friction: 0.35 },
        "metal" => Stuff { kind: PatternKind::Metal, holds: 18.0e6, costs: 24_000.0, friction: 0.45 },
        "concrete" => Stuff { kind: PatternKind::Concrete, holds: 0.8e6, costs: 2000.0, friction: 0.75 },
        _ => Stuff { kind: PatternKind::Stone, holds: 0.8e6, costs: 2000.0, friction: 0.75 },
    }
}

/// What something breakable is. Stone that looks like concrete is concrete.
fn made_of(world: &World, entity: Entity, b: &Breakable) -> Stuff {
    let kind = world.texts.get(b.kind);
    let looks_so = || matches!(world.get(entity, "material", "look"), Ok(Value::Text(t)) if world.texts.get(t).starts_with("concrete"));
    stuff(if kind == "stone" && looks_so() { "concrete" } else { kind })
}

/// Loose body formed from one or more connected cells that broke off.
#[derive(Clone, Debug)]
pub(crate) struct Piece {
    pub body: BodyId,
    pub shape: ShapeId,
    /// True when `shape` is owned by `Mechanics::pattern_shapes` (do not remove on drop).
    pub shared_shape: bool,
    pub born_tick: u64,
    /// Body center relative to the original whole entity origin.
    pub origin: Vec3,
    pub cells: Vec<u32>,
}

/// A cell resting on a cell of another breakable thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Link {
    pub cell: u32,
    pub below: Entity,
    pub below_cell: u32,
}

#[derive(Clone, Debug)]
pub(crate) struct Rubble {
    pub entity: Entity,
    pub stuff: Stuff,
    pub pattern: Arc<Pattern>,
    pub strength: f32,
    pub density: f32,
    /// Where it stood when whole.
    pub place: Vec3,
    pub turn: Quat,
    pub world_bounds: Aabb,
    pub is_fixed: bool,
    pub is_open: bool,
    /// First impact location (local space) for radial glass fracture reproduction on load.
    pub impact: Option<Vec3>,
    /// Bond health from 1 down to 0 (broken).
    pub health: Vec<f32>,
    /// Plastic bend accumulator for ductile materials (`metal`) before tearing.
    pub bend: Vec<f32>,
    pub stands: Vec<bool>,
    pub posts: Vec<(BodyId, ShapeId)>,
    pub grounded: Vec<bool>,
    pub links: Vec<Link>,
    pub burden: Vec<f32>,
    pub pieces: Vec<Piece>,
    pub stress: Stress,
    /// Temporary support pivot set by `release_unstable` so a tipping slab pivots over its edge.
    pub tip_pivot: Option<Vec3>,
}

/// The shift of what is no more.
pub const GONE: Vec3 = Vec3::new(0.0, -1e6, 0.0);

/// How a broken thing is drawn now.
pub struct RubbleView<'a> {
    pub entity: Entity,
    pub pattern: &'a Arc<Pattern>,
    /// For each cell, turn and shift taking it from the whole thing to the world. `GONE` for those that are no more.
    pub cells: Vec<(Quat, Vec3)>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct BlastSlot {
    pub entity: Entity,
    pub fired: u32,
}

struct Broke {
    entity: Entity,
    other: Entity,
    at: Vec3,
    count: usize,
}

const STRESS_WORK: usize = 60_000;

impl Rubble {
    pub(crate) fn to_world(&self, local: Vec3) -> Vec3 {
        self.place + self.turn * local
    }

    pub(crate) fn to_local(&self, world: Vec3) -> Vec3 {
        self.turn.conjugate() * (world - self.place)
    }

    fn held(&self) -> Vec<bool> {
        let mut out = self.grounded.clone();
        self.links.iter().for_each(|l| out[l.cell as usize] = true);
        out
    }

    /// Breaks nearest bonds among `cells` until energy runs out; returns leftover energy.
    fn crack(&mut self, at: Vec3, energy: f32, reach: f32, cells: &[u32]) -> f32 {
        let p = &self.pattern;
        let mut near: Vec<(f32, u32)> = Vec::new();
        for cell in cells {
            for bond in p.bonds_of(*cell) {
                let b = &p.bonds[*bond as usize];
                if (b.a.min(b.b) == *cell || !cells.contains(&b.a.min(b.b)))
                    && self.health[*bond as usize] > 0.0
                {
                    near.push(((b.at - at).length(), *bond));
                }
            }
        }
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        let cost = self.stuff.costs * self.strength;
        let Some(first) = near.first() else { return energy };
        if energy < cost * p.bonds[first.1 as usize].area * 0.25 {
            return 0.0;
        }
        let is_metal = self.stuff.kind == PatternKind::Metal;
        let is_brick = self.stuff.kind == PatternKind::Brick;
        let mut left = energy;
        for (distance, bond) in near {
            let far = (distance / reach).max(1.0);
            if far > 2.0 { break; }
            let bi = bond as usize;
            let cost = cost * (far * far) * (far * far);
            // Brick walls tear preferentially along vertical mortar head joints, creating
            // stair-stepped breaks instead of straight horizontal slices.
            let mortar = if is_brick {
                if p.bonds[bi].normal.y.abs() < 0.5 { 0.62 } else { 0.88 }
            } else {
                1.0
            };
            let area = p.bonds[bi].area;
            let health = &mut self.health[bi];
            let all = cost * area * mortar * *health;
            if is_metal && self.bend[bi] < 1.0 && left < all * 1.5 {
                // Ductile metal absorbs energy into plastic bending before tearing apart.
                let gain = (left / (all * 0.8).max(1e-6)).min(1.0);
                self.bend[bi] = (self.bend[bi] + gain).min(1.0);
                *health = (*health - gain * 0.25).max(0.1);
                return 0.0;
            }
            if left < all {
                *health -= *health * left / all;
                return 0.0;
            }
            left -= all;
            *health = 0.0;
        }
        left
    }

    fn weight(&self, cell: usize, gravity: f32) -> f32 {
        self.pattern.cells[cell].volume * self.density * gravity
    }
}

impl Mechanics {
    /// Monotonic counter bumped whenever open rubble changes (add/split/remove/crumble).
    pub fn rubble_version(&self) -> u64 { self.rubble_ver }

    /// True if any open broken object has at least one awake loose piece (O(min(awake, rubble))).
    pub fn has_awake_rubble(&self) -> bool {
        if self.phys.awake_indices().is_empty() || self.rubble.is_empty() {
            return false;
        }
        let awake = self.phys.awake_indices();
        if awake.len() <= self.last_piece_count.max(64) {
            return awake.iter().any(|&bi| {
                let i = bi as usize;
                self.phys.bodies.is_dynamic(i)
                    && self.body_to_entity.get(i).is_some_and(|e| {
                        !e.is_none() && self.rubble.get(&e.index).is_some_and(|r| r.is_open)
                    })
            });
        }
        self.rubble.values().any(|r| {
            r.is_open && r.pieces.iter().any(|p| {
                self.phys.is_valid(p.body) && !self.phys.bodies.is_asleep(p.body.index as usize)
            })
        })
    }

    /// Everything that has lost a piece.
    pub fn rubble(&self) -> Vec<RubbleView<'_>> {
        self.rubble.values().filter(|r| r.is_open).map(|r| {
            // What fell out of the world or crumbled is neither in the wall nor a piece.
            let mut cells: Vec<_> = r.stands.iter().map(|s| (r.turn, if *s { r.place } else { GONE })).collect();
            for piece in &r.pieces {
                if let (Some(at), Some(turn)) =
                    (self.phys.position(piece.body), self.phys.rotation(piece.body))
                {
                    piece.cells.iter().for_each(|c| {
                        cells[*c as usize] = (turn, at - turn * piece.origin);
                    });
                }
            }
            RubbleView { entity: r.entity, pattern: &r.pattern, cells }
        }).collect()
    }

    /// How everything breakable would fall apart, whether it has or not.
    pub fn patterns(&self) -> &[Arc<Pattern>] {
        &self.patterns
    }

    /// Precomputes a closed-mesh fracture pattern (suitable for cooking/background work).
    pub fn precompute_mesh_pattern(
        &mut self,
        vertices: &[Vec3],
        indices: &[[u32; 3]],
        kind: PatternKind,
        target_pieces: usize,
        seed: u32,
        impact: Option<Vec3>,
    ) -> Result<Arc<Pattern>, String> {
        let p = aero_physics::fracture_closed_mesh(vertices, indices, kind, target_pieces, seed, impact)
            .map_err(|e| e.to_string())?;
        let arc = Arc::new(p);
        self.patterns.push(arc.clone());
        Ok(arc)
    }

    /// Monotonic counter bumped whenever breakable geometry changes (for `aero-minds` nav sync).
    pub fn nav_version(&self) -> u64 { self.nav_geo_ver }

    /// Drains world boxes changed by recent rubble breaks (feed to `aero_minds::NavGeometry`).
    pub fn take_nav_dirty(&mut self) -> Vec<Aabb> {
        std::mem::take(&mut self.nav_dirty_boxes)
    }

    pub(crate) fn mark_nav_dirty(&mut self, bb: Aabb) {
        self.nav_geo_ver = self.nav_geo_ver.wrapping_add(1);
        self.nav_dirty_boxes.push(bb);
    }

    /// Drops what no wall is made of any more. Other threads may hold a pattern for a moment, which must not change
    /// what the physics does, so its shapes go by the walls alone.
    fn forget_patterns(&mut self) {
        let mut used: Vec<*const Pattern> = self.rubble.values().map(|r| Arc::as_ptr(&r.pattern)).collect();
        used.sort_unstable();
        let phys = &mut self.phys;
        self.pattern_shapes.retain(|(p, shapes)| {
            let is_used = used.binary_search(&Arc::as_ptr(p)).is_ok();
            if !is_used {
                shapes.iter().for_each(|s| phys.remove_shape(*s));
            }
            is_used
        });
        self.patterns.retain(|p| Arc::strong_count(p) > 1);
    }

    fn pattern(&mut self, cut: Cut) -> Arc<Pattern> {
        if let Some(old) = self.patterns.iter().find(|p| p.cut == cut) {
            return old.clone();
        }
        let new = Arc::new(Pattern::new(cut));
        self.patterns.push(new.clone());
        new
    }

    /// Returns cached shared `ShapeId` per cell for `pattern`, creating them once.
    pub(crate) fn shared_cell_shapes(&mut self, pattern: &Arc<Pattern>) -> Vec<ShapeId> {
        if let Some((_, shapes)) = self.pattern_shapes.iter().find(|(p, _)| Arc::ptr_eq(p, pattern)) {
            return shapes.clone();
        }
        let shapes: Vec<ShapeId> = pattern.cells.iter()
            .map(|c| self.phys.add_shape(c.shape.clone()))
            .collect();
        self.pattern_shapes.push((pattern.clone(), shapes.clone()));
        shapes
    }

    pub(crate) fn sync_rubble(&mut self, world: &World, pool: &Pool) {
        let Ok(table) = world.table(Breakable::NAME) else { return };
        let version = table.version;
        let is_new = version != self.last_breakable_ver;
        if !is_new && !self.rubble_waits { return; }
        self.last_breakable_ver = version;
        self.rubble_waits = false;
        let (entities, list) = rows::<Breakable>(world);
        let gone: Vec<u32> = self.rubble.iter()
            .filter(|(i, r)| world.entity(**i) != Some(r.entity) || !entities.contains(i))
            .map(|(i, _)| *i).collect();
        let mut removed_entities: Vec<Entity> = Vec::new();
        for index in gone {
            let Some(old) = self.rubble.remove(&index) else { continue };
            removed_entities.push(old.entity);
            self.clear_rubble(&old);
            if old.is_open {
                if let Some(slot) = self.body_slots.get_mut(index as usize)
                    .filter(|s| s.entity_gen == old.entity.generation)
                {
                    slot.active = false;
                    self.last_body_ver = u64::MAX;
                }
            }
        }
        let mut unlinked = false;
        if !removed_entities.is_empty() {
            for (i, r) in &mut self.rubble {
                let before = r.links.len();
                r.links.retain(|l| !removed_entities.contains(&l.below));
                if r.links.len() < before {
                    r.stress.wake();
                    self.pending_breaks.push((*i, removed_entities[0], r.place));
                    unlinked = true;
                }
            }
        }
        self.forget_patterns();
        // Prebuild all unique missing box fracture patterns in parallel to cut first-tick spikes.
        let mut missing_cuts: Vec<Cut> = Vec::new();
        for (row, b) in list.iter().enumerate() {
            let Some(entity) = world.entity(entities[row]) else { continue };
            let made_of = made_of(world, entity, b);
            if let Some(old) = self.rubble.get(&entity.index) {
                if old.is_open || (old.stuff == made_of && old.strength == b.strength
                    && old.pattern.cut.size == b.piece && old.pattern.cut.seed == b.seed)
                {
                    continue;
                }
            }
            let Some(body) = self.body_of(entity).filter(|b| self.phys.is_valid(*b)) else { continue };
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[body.index as usize]) else { continue };
            if !matches!(shape, Shape::Box { .. }) { continue; }
            let cut = Cut { kind: made_of.kind, half: shape.local_bounds().half(), size: b.piece, seed: b.seed };
            if !self.patterns.iter().any(|p| p.cut == cut) && !missing_cuts.contains(&cut) {
                missing_cuts.push(cut);
            }
        }
        if missing_cuts.len() >= 2 && pool.threads() > 1 {
            let mut built: Vec<Option<Arc<Pattern>>> = vec![None; missing_cuts.len()];
            pool.slices(&mut built, 1, |start, chunk| {
                for (k, slot) in chunk.iter_mut().enumerate() {
                    *slot = Some(Arc::new(Pattern::new(missing_cuts[start + k])));
                }
            });
            for pat in built.into_iter().flatten() {
                self.patterns.push(pat);
            }
        }
        let mut fresh = Vec::new();
        for (row, b) in list.iter().enumerate() {
            let Some(entity) = world.entity(entities[row]) else { continue };
            let made_of = made_of(world, entity, b);
            let old = self.rubble.get(&entity.index);
            if let Some(old) = old {
                if old.is_open || (old.stuff == made_of && old.strength == b.strength
                    && old.pattern.cut.size == b.piece && old.pattern.cut.seed == b.seed)
                {
                    continue;
                }
            }
            let Some(body) = self.body_of(entity).filter(|b| self.phys.is_valid(*b)) else {
                self.rubble_waits = true;
                continue;
            };
            let i = body.index as usize;
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[i]) else { continue };
            let half = shape.local_bounds().half();
            let place = self.phys.bodies.pos(i);
            let turn = self.phys.bodies.rot(i);
            let world_bounds = Shape::Box { half }.world_bounds(place, turn);
            let cut = Cut { kind: made_of.kind, half, size: b.piece, seed: b.seed };
            let mesh_pat = crate::rubble_mesh::pattern_from_shape(shape, cut.kind, cut.half, cut.size, cut.seed, None);
            let pattern = if let Some(p) = mesh_pat {
                self.patterns.push(p.clone());
                p
            } else {
                self.pattern(cut)
            };
            let count = pattern.cells.len();
            let bn = pattern.bonds.len();
            self.rubble.insert(entity.index, Rubble {
                entity,
                stuff: made_of,
                strength: b.strength.max(1e-4),
                density: row_of::<Body>(world, entity.index)
                    .map_or(400.0, |bd| bd.density.clamp(0.1, 30_000.0)),
                place, turn, world_bounds,
                is_fixed: self.phys.bodies.kind[i] != BodyKind::Dynamic as u8,
                is_open: false,
                impact: None,
                health: vec![1.0; bn],
                bend: vec![0.0; bn],
                stands: vec![true; count],
                posts: Vec::new(),
                grounded: vec![false; count],
                links: Vec::new(),
                burden: vec![0.0; count],
                pieces: Vec::new(),
                stress: Stress { is_calm: true, ..Stress::default() },
                tip_pivot: None,
                pattern,
            });
            fresh.push(entity.index);
        }
        for index in &fresh {
            self.find_ground(*index);
        }
        if !fresh.is_empty() || unlinked {
            self.share_burdens();
        }
    }

    fn clear_rubble(&mut self, old: &Rubble) {
        let bodies: Vec<BodyId> = old.posts.iter().map(|p| p.0)
            .chain(old.pieces.iter().map(|p| p.body)).collect();
        self.drop_bodies(&bodies);
        for p in &old.pieces {
            if !p.shared_shape && p.shape.index != u32::MAX {
                self.phys.remove_shape(p.shape);
            }
        }
    }

    pub(crate) fn drop_bodies(&mut self, bodies: &[BodyId]) {
        self.phys.remove_bodies(bodies);
        for b in bodies {
            if let Some(e) = self.body_to_entity.get_mut(b.index as usize) {
                *e = Entity::NONE;
            }
        }
    }

    fn find_ground(&mut self, index: u32) {
        let Some(r) = self.rubble.get(&index).filter(|r| r.is_fixed) else { return };
        let own = self.body_of(r.entity);
        let mut filter = QueryFilter::default();
        filter.include_dynamic = false;
        let bounds = r.world_bounds.grow(0.03);
        let mut touching = Vec::new();
        self.phys.overlap_aabb(&bounds, &filter, &mut touching);
        let (mut grounded, mut links) = (vec![false; r.stands.len()], Vec::new());
        for body in touching {
            if Some(body) == own || self.phys.bodies.is_sensor(body.index as usize) { continue; }
            let i = body.index as usize;
            let (place, turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[i]) else { continue };
            let other_bounds = shape.world_bounds(place, turn);
            let other = self.body_to_entity.get(i).and_then(|e| self.rubble.get(&e.index));
            for (c, cell) in r.pattern.cells.iter().enumerate() {
                let at = r.to_world(cell.at);
                let around = cell.shape.world_bounds(at, r.turn)
                    .grow(0.03 + cell.half.min_element() * 0.05);
                if !around.overlaps(&other_bounds) { continue; }
                match other {
                    Some(other) => {
                        let pad = 0.04 + cell.half.min_element() * 0.06;
                        let near = other.pattern.cells.iter().enumerate()
                            .filter(|(oi, oc)| {
                                if !other.stands[*oi] { return false; }
                                let o_at = other.to_world(oc.at);
                                if o_at.y >= at.y - 0.01 { return false; }
                                let o_bb = oc.shape.world_bounds(o_at, other.turn).grow(pad);
                                around.overlaps(&o_bb)
                            })
                            .map(|(oi, oc)| ((other.to_world(oc.at) - at).length_squared(), oi))
                            .min_by(|a, b| a.0.total_cmp(&b.0));
                        if let Some((_, k)) = near {
                            links.push(Link { cell: c as u32, below: other.entity, below_cell: k as u32 });
                        }
                    }
                    None => grounded[c] |= touches(&cell.shape, at, r.turn, shape, place, turn),
                }
            }
        }
        if links.is_empty() && !grounded.contains(&true) {
            let lowest_w = r.pattern.cells.iter()
                .map(|c| r.to_world(c.at).y - c.half.y).fold(f32::MAX, f32::min);
            // Only auto-ground objects actually resting near the floor so missing-support
            // lintels/roofs never glue themselves to mid-air.
            if lowest_w < 0.25 {
                let lowest = r.pattern.cells.iter()
                    .map(|c| (r.turn * c.at).y).fold(f32::MAX, f32::min);
                grounded = r.pattern.cells.iter()
                    .map(|c| (r.turn * c.at).y < lowest + r.pattern.cut.size * 0.5).collect();
            }
        }
        if let Some(r) = self.rubble.get_mut(&index) {
            (r.grounded, r.links) = (grounded, links);
        }
    }

    /// Something has other cells than before: it finds out anew what it stands on, and what stands on it holds on to
    /// the closest of the new ones.
    fn stand_again(&mut self, index: u32) {
        self.find_ground(index);
        let Some(below) = self.rubble.get(&index) else { return };
        let (entity, cells): (Entity, Vec<Vec3>) = (below.entity, below.pattern.cells.iter().map(|c| below.to_world(c.at)).collect());
        for above in self.rubble.values_mut() {
            for i in 0..above.links.len() {
                if above.links[i].below != entity { continue; }
                let at = above.to_world(above.pattern.cells[above.links[i].cell as usize].at);
                let far = |c: &usize| (cells[*c] - at).length_squared();
                let closest = (0..cells.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
                above.links[i].below_cell = closest.unwrap_or(0) as u32;
            }
        }
    }

    fn share_burdens(&mut self) {
        let gravity = self.last_gravity.abs();
        let mut order: Vec<(f32, u32)> = self.rubble.values()
            .filter(|r| r.is_fixed).map(|r| (r.place.y, r.entity.index)).collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        let mut new: BTreeMap<u32, Vec<f32>> = order.iter()
            .map(|(_, i)| (*i, vec![0.0; self.rubble[i].stands.len()])).collect();
        for (_, index) in &order {
            let r = &self.rubble[index];
            let supports = r.links.len() + r.grounded.iter().filter(|g| **g).count();
            if r.links.is_empty() || supports == 0 { continue; }
            let all: f32 = (0..r.stands.len()).filter(|c| r.stands[*c])
                .map(|c| r.weight(c, gravity) + new[index][c]).sum();
            for link in &r.links {
                if let Some(cell) = new.get_mut(&link.below.index)
                    .and_then(|b| b.get_mut(link.below_cell as usize))
                {
                    *cell += all / supports as f32;
                }
            }
        }
        for (index, burden) in new {
            if let Some(r) = self.rubble.get_mut(&index).filter(|r| r.burden != burden) {
                r.burden = burden;
                // Any load change wakes stress so floors/roofs react when pillars disappear.
                r.stress.wake();
            }
        }
    }

    /// Per-bond normalized stress ratios (`>= 1.0` overloaded) for a `breakable` entity.
    pub fn bond_stresses(&self, entity: Entity) -> Option<&[f32]> {
        self.rubble.get(&entity.index)
            .filter(|r| r.entity == entity)
            .map(|r| r.stress.bond_stress.as_slice())
    }

    /// World positions and stress ratios of visibly cracked or strained joints (`stress >= 0.65` or damaged).
    pub fn cracked_joints(&self, entity: Entity) -> Vec<(Vec3, f32)> {
        let Some(r) = self.rubble.get(&entity.index).filter(|r| r.entity == entity) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (i, b) in r.pattern.bonds.iter().enumerate() {
            let h = r.health.get(i).copied().unwrap_or(1.0);
            let s = r.stress.bond_stress.get(i).copied().unwrap_or(0.0);
            if h > 0.0 && (h < 0.99 || s >= 0.65) {
                out.push((r.to_world(b.at), s.max(1.0 - h)));
            }
        }
        out
    }

    /// After bodies moved: knock cracking, structural stress, regrouping, and piece culling.
    pub(crate) fn step_rubble(&mut self, world: &mut World, pool: &Pool) {
        if self.rubble.is_empty() { return; }
        struct Knock {
            index: u32, other: BodyId, at: Vec3, way: Vec3,
            speed: f32, energy: f32, size: f32, body: BodyId,
        }
        let mut knocks: Vec<Knock> = Vec::new();
        for e in self.phys.events.iter().filter(|e| e.kind == ContactEventKind::Hit && !e.is_sensor) {
            for (body, other, way) in [(e.a, e.b, -e.normal), (e.b, e.a, e.normal)] {
                let Some(entity) = self.body_to_entity.get(body.index as usize)
                    .filter(|e| !e.is_none()) else { continue };
                if !self.rubble.contains_key(&entity.index) { continue; }
                let weigh = |b: BodyId| {
                    if self.phys.is_valid(b) && self.phys.bodies.is_dynamic(b.index as usize) {
                        1.0 / self.phys.mass(b).unwrap_or(1.0).max(1e-6)
                    } else { 0.0 }
                };
                let both = weigh(body) + weigh(other);
                if both > 0.0 {
                    let size = self.phys.is_valid(other)
                        .then(|| self.phys.shape(self.phys.bodies.shape[other.index as usize]))
                        .flatten()
                        .map_or(0.1, |s| s.local_bounds().half().min_element());
                    knocks.push(Knock {
                        index: entity.index, other, at: e.point, way, speed: e.speed,
                        energy: 0.5 * e.speed * e.speed / both, size, body,
                    });
                }
            }
        }
        knocks.sort_by(|a, b| {
            b.energy.total_cmp(&a.energy).then(a.index.cmp(&b.index))
                .then(a.body.cmp(&b.body)).then(a.other.cmp(&b.other))
        });
        knocks.truncate(256);
        let mut broke = Vec::new();
        let mut through: Vec<(BodyId, Vec3, f32)> = Vec::new();
        for k in knocks {
            let Some(r) = self.rubble.get_mut(&k.index) else { continue };
            let (local, cells) = if !r.is_open {
                let (Some(place), Some(turn)) =
                    (self.phys.position(k.body), self.phys.rotation(k.body)) else { continue };
                let loc = turn.conjugate() * (k.at - place);
                if r.stuff.kind == PatternKind::Glass && r.impact.is_none() && r.health.iter().all(|&h| h >= 1.0) {
                    if let Some(rad) = crate::rubble_mesh::glass_box_impact_pattern(r.pattern.cut, loc) {
                        let bn = rad.bonds.len();
                        let cn = rad.cells.len();
                        r.pattern = rad.clone();
                        r.health = vec![1.0; bn];
                        r.bend = vec![0.0; bn];
                        r.stands = vec![true; cn];
                        r.grounded = vec![false; cn];
                        r.burden = vec![0.0; cn];
                        r.impact = Some(loc);
                        r.links.clear();
                        self.patterns.push(rad);
                        self.stand_again(k.index);
                    }
                }
                let Some(r) = self.rubble.get(&k.index) else { continue };
                (loc, (0..r.stands.len() as u32).collect::<Vec<_>>())
            } else if let Some(piece) = r.pieces.iter().find(|p| p.body == k.body) {
                if piece.cells.len() < 2 { continue; }
                let (Some(place), Some(turn)) =
                    (self.phys.position(k.body), self.phys.rotation(k.body)) else { continue };
                (turn.conjugate() * (k.at - place) + piece.origin, piece.cells.clone())
            } else {
                let standing = (0..r.stands.len() as u32)
                    .filter(|c| r.stands[*c as usize]).collect();
                (r.to_local(k.at), standing)
            };
            let Some(r) = self.rubble.get_mut(&k.index) else { continue };
            let before = r.health.iter().filter(|h| **h > 0.0).count();
            let crack_k = if r.stuff.kind == PatternKind::Brick && cells.len() < r.stands.len() {
                0.95
            } else {
                0.5
            };
            let left = r.crack(local, k.energy * crack_k, k.size + r.pattern.cut.size, &cells);
            if r.health.iter().filter(|h| **h > 0.0).count() < before {
                let other = self.body_to_entity.get(k.other.index as usize)
                    .copied().unwrap_or(Entity::NONE);
                broke.push((r.entity, other, k.at));
                r.stress.wake();
                let keeps = (left * 2.0 / k.energy).clamp(0.0, 1.0).sqrt() * 0.8 + 0.1;
                through.push((k.other, k.way, k.speed * keeps));
            }
        }
        self.strain(pool, &mut broke);
        self.release_unstable(&mut broke);
        if !broke.is_empty() || !self.pending_breaks.is_empty() {
            self.come_off(world, &broke);
        }
        for (body, way, speed) in through {
            if self.phys.is_valid(body) && self.phys.bodies.is_dynamic(body.index as usize) {
                let i = body.index as usize;
                let (v, w) = (self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i));
                let missing = speed - v.dot(way);
                if missing > 0.0 {
                    self.phys.set_velocity(body, v + way * missing, w);
                }
            }
        }
        self.cull_and_crumble_pieces(world);
    }

    fn strain(&mut self, pool: &Pool, broke: &mut Vec<(Entity, Entity, Vec3)>) {
        let gravity = self.last_gravity;
        let mut busy: Vec<(&mut Rubble, Vec<u32>)> = self.rubble.values_mut()
            .filter(|r| r.is_fixed && !r.stress.is_calm).map(|r| (r, Vec::new())).collect();
        if busy.is_empty() { return; }
        let bonds: usize = busy.iter().map(|b| b.0.pattern.bonds.len()).sum();
        let rounds = (STRESS_WORK / bonds.max(1)).clamp(4, 48);
        pool.slices(&mut busy, 1, |_, some| {
            for (r, over) in some {
                let down = r.turn.conjugate() * Vec3::new(0.0, -1.0, 0.0);
                let load: Vec<Vec3> = (0..r.stands.len())
                    .map(|c| down * (r.weight(c, gravity) + r.burden[c])).collect();
                let held = r.held();
                let holds = r.stuff.holds * r.strength;
                *over = r.stress.step(&r.pattern, &r.stands, &held, &r.health, &load, holds, rounds);
                // Gradual cracking before collapse: bonds weaken proportionally to overload first.
                let mut broken_now = Vec::new();
                for &b in over.iter() {
                    let bi = b as usize;
                    let ratio = r.stress.bond_stress.get(bi).copied().unwrap_or(1.5);
                    if ratio > 2.6 || r.health[bi] <= 0.35 {
                        r.health[bi] = 0.0;
                        broken_now.push(b);
                    } else {
                        let dmg = ((ratio - 0.85) * 0.45).clamp(0.18, 0.72);
                        r.health[bi] = (r.health[bi] - dmg).max(0.0);
                        if r.health[bi] <= 0.0 {
                            broken_now.push(b);
                        }
                    }
                }
                if !over.is_empty() {
                    r.stress.wake();
                }
                *over = broken_now;
            }
        });
        for (r, over) in &busy {
            if let Some(first) = over.first() {
                broke.push((r.entity, r.entity, r.to_world(r.pattern.bonds[*first as usize].at)));
            }
        }
    }

    /// Releases ungrounded resting slabs/walls whose loaded CoM falls outside their supports,
    /// AND tips isolated slender brick/stone chimneys left standing after a blast.
    fn release_unstable(&mut self, broke: &mut Vec<(Entity, Entity, Vec3)>) {
        let gravity = self.last_gravity.abs().max(0.1);
        let mut tip_list: Vec<(u32, Entity, Vec3, Option<Vec<u32>>)> = Vec::new();
        for (&idx, r) in &self.rubble {
            if !r.is_fixed {
                continue;
            }
            if r.grounded.iter().any(|&g| g) {
                // Only inspect opened, unsettled walls for orphaned slender chimneys/overhanging stubs.
                if !r.is_open || r.stress.is_calm { continue; }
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
            if r.links.is_empty() {
                continue;
            }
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
                r.stress.wake();
                broke.push((ent, ent, pivot_w));
            }
        }
    }

    pub(crate) fn come_off(&mut self, world: &mut World, broke: &[(Entity, Entity, Vec3)]) {
        if broke.is_empty() && self.pending_breaks.is_empty() { return; }
        // Spread large multi-house detonations deterministically across ticks to stay under 8 ms.
        const MAX_NEW_BODIES_PER_TICK: usize = 180;
        let mut done: Vec<Broke> = Vec::new();
        let mut open: Vec<(u32, Entity, Vec3)> = std::mem::take(&mut self.pending_breaks);
        open.extend(broke.iter().map(|b| (b.0.index, b.1, b.2)));
        open.sort_by_key(|o| o.0);
        open.dedup_by_key(|o| o.0);
        let mut shifted = false;
        let tick = world.tick;
        let mut all_gone: Vec<BodyId> = Vec::new();
        let mut all_drop_shapes: Vec<ShapeId> = Vec::new();
        let mut dirty_boxes: Vec<Aabb> = Vec::new();
        let mut spawned_total = 0usize;
        while !open.is_empty() {
            let mut next: Vec<(u32, Entity, Vec3)> = Vec::new();
            let mut deferred: Vec<(u32, Entity, Vec3)> = Vec::new();
            for (index, other, at) in open {
                if spawned_total >= MAX_NEW_BODIES_PER_TICK {
                    deferred.push((index, other, at));
                    continue;
                }
                let (mut lost, spawned) = self.regroup(index, tick, &mut all_gone, &mut all_drop_shapes);
                spawned_total += spawned;
                lost.sort_unstable();
                let Some(r) = self.rubble.get(&index) else { continue };
                if lost.is_empty() { continue; }
                let entity = r.entity;
                dirty_boxes.push(r.world_bounds);
                done.push(Broke { entity, other, at, count: lost.len() });
                for (i, above) in &mut self.rubble {
                    let before = above.links.len();
                    above.links.retain(|l| l.below != entity || lost.binary_search(&l.below_cell).is_err());
                    if above.links.len() < before {
                        above.stress.wake();
                        shifted = true;
                        next.push((*i, entity, at));
                    }
                }
            }
            if !deferred.is_empty() || !next.is_empty() {
                deferred.extend(next);
                deferred.sort_by_key(|o| o.0);
                deferred.dedup_by_key(|o| o.0);
                self.pending_breaks = deferred;
                break;
            }
            open = next;
        }
        if !all_gone.is_empty() {
            self.drop_bodies(&all_gone);
            all_drop_shapes.into_iter().for_each(|s| self.phys.remove_shape(s));
        }
        if shifted { self.share_burdens(); }
        for bb in dirty_boxes { self.mark_nav_dirty(bb); }
        if done.is_empty() { return; }
        self.rubble_ver = self.rubble_ver.wrapping_add(1);
        let kind = world.texts.put("shatter");
        for b in done {
            world.events.send(Event {
                kind, source: b.entity, target: b.other, value: b.count as f32, at: b.at,
            });
            let loose = self.rubble.get(&b.entity.index)
                .map_or(0, |r| r.stands.iter().filter(|s| !**s).count());
            let _ = world.set(b.entity, Breakable::NAME, "loose", &Value::U32(loose as u32));
        }
        self.last_breakable_ver = world.table(Breakable::NAME).map_or(0, |t| t.version);
    }

    fn regroup(
        &mut self,
        index: u32,
        tick: u64,
        all_gone: &mut Vec<BodyId>,
        all_drop_shapes: &mut Vec<ShapeId>,
    ) -> (Vec<u32>, usize) {
        let Some(mut r) = self.rubble.remove(&index) else { return (Vec::new(), 0) };
        let pattern = r.pattern.clone();
        let cell_shapes = self.shared_cell_shapes(&pattern);
        let mut spawned = 0usize;
        let mut lost: Vec<u32> = Vec::new();
        let mut is_lost = vec![false; pattern.cells.len()];
        let mut new: Vec<(Vec<u32>, Quat, Vec3, Vec3, Vec3, Vec3)> = Vec::new();
        let standing: Vec<u32> = (0..pattern.cells.len() as u32)
            .filter(|c| r.stands[*c as usize]).collect();
        if r.is_fixed {
            let held = r.held();
            for island in pattern.islands(&standing, &r.health) {
                if island.iter().any(|c| held[*c as usize]) { continue; }
                lost.extend(&island);
                new.push((island, r.turn, r.place, Vec3::ZERO, Vec3::ZERO, Vec3::ZERO));
            }
        } else if !r.is_open {
            let islands = pattern.islands(&standing, &r.health);
            let body = self.body_of(r.entity).filter(|b| self.phys.is_valid(*b));
            if let (true, Some(body)) = (islands.len() > 1, body) {
                let i = body.index as usize;
                (r.place, r.turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
                lost = standing.clone();
                let (v, w) = (self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i));
                new.extend(islands.into_iter().map(|c| (c, r.turn, r.place, Vec3::ZERO, v, w)));
            }
        }
        lost.iter().for_each(|c| is_lost[*c as usize] = true);
        if !lost.is_empty() && !r.is_open {
            r.is_open = true;
            if let Some(slot) = self.body_slots.get_mut(r.entity.index as usize) {
                all_gone.push(std::mem::replace(&mut slot.body_id, BodyId::INVALID));
            }
            if r.is_fixed {
                r.posts = vec![(BodyId::INVALID, ShapeId::INVALID); pattern.cells.len()];
                let mut post_descs = Vec::new();
                let mut post_meta = Vec::new();
                for (c, cell) in pattern.cells.iter().enumerate() {
                    if is_lost[c] { continue; }
                    let shape = cell_shapes[c];
                    let mut desc = BodyDesc::static_body(shape, r.to_world(cell.at));
                    desc.rotation = r.turn;
                    desc.material.friction = r.stuff.friction;
                    desc.material.kind = mat_kind_of(r.stuff.kind);
                    post_descs.push(desc);
                    post_meta.push((c, shape));
                }
                if !post_descs.is_empty() {
                    if let Ok(ids) = self.phys.add_bodies(&post_descs) {
                        for ((c, shape), body) in post_meta.into_iter().zip(ids) {
                            r.posts[c] = (body, shape);
                            self.own(body, r.entity);
                            spawned += 1;
                        }
                    }
                }
            }
        }
        for cell in &lost {
            r.stands[*cell as usize] = false;
            if let Some(post) = r.posts.get_mut(*cell as usize) {
                all_gone.push(std::mem::replace(&mut post.0, BodyId::INVALID));
                post.1 = ShapeId::INVALID;
            }
        }
        let mut kept = Vec::with_capacity(r.pieces.len() + new.len());
        for piece in std::mem::take(&mut r.pieces) {
            let islands = if piece.cells.len() < 2 {
                Vec::new()
            } else {
                pattern.islands(&piece.cells, &r.health)
            };
            if islands.len() < 2 || !self.phys.is_valid(piece.body) {
                kept.push(piece);
                continue;
            }
            let i = piece.body.index as usize;
            let (place, turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
            let (v, w) = (self.phys.bodies.vel(i), self.phys.bodies.ang_vel(i));
            new.extend(islands.into_iter().map(|c| (c, turn, place, piece.origin, v, w)));
            all_gone.push(piece.body);
            if !piece.shared_shape { all_drop_shapes.push(piece.shape); }
        }
        r.pieces = kept;
        let mut piece_descs = Vec::with_capacity(new.len());
        let mut piece_meta = Vec::with_capacity(new.len());
        let mut rebar_hints: Vec<(usize, Vec3, f32)> = Vec::new();
        for (cells, turn, place, origin, v, w) in new {
            let volume: f32 = cells.iter().map(|c| pattern.cells[*c as usize].volume).sum();
            let middle = cells.iter().fold(Vec3::ZERO, |s, c| {
                s + pattern.cells[*c as usize].at * pattern.cells[*c as usize].volume
            }) / volume.max(1e-12);
            let mut tip_w = w;
            let saved_pivot = r.tip_pivot;
            if r.is_fixed && (cells.len() >= 4 || saved_pivot.is_some()) {
                // Find the last connecting corner bond to standing cells/ground (or hull pivot)
                // so detached upper sections sag and tilt toward their unsupported side.
                let mut pivot = Vec3::ZERO;
                let mut p_w = 0.0f32;
                let mut min_y_pt = middle;
                for &ci in &cells {
                    let cp = pattern.cells[ci as usize].at;
                    if cp.y < min_y_pt.y { min_y_pt = cp; }
                    for &bi in pattern.bonds_of(ci) {
                        let b = &pattern.bonds[bi as usize];
                        let other = if b.a == ci { b.b } else { b.a };
                        if !is_lost[other as usize] && r.stands[other as usize] {
                            pivot += b.at;
                            p_w += 1.0;
                        }
                    }
                }
                if let Some(tp) = saved_pivot {
                    pivot = tp;
                    p_w = 1.0;
                } else if p_w > 0.0 {
                    pivot /= p_w;
                } else {
                    pivot = min_y_pt;
                }
                let arm_local = middle - pivot;
                let arm_w = turn * arm_local;
                let tip_axis = Vec3::Y.cross(arm_w);
                let tip_len = tip_axis.length();
                if tip_len > 0.05 {
                    let gain = if saved_pivot.is_some() { 1.4 } else { 0.65 };
                    tip_w += (tip_axis / tip_len) * (gain / (cells.len() as f32).sqrt().max(1.0));
                }
                if saved_pivot.is_none() && r.stuff.kind == PatternKind::Concrete && cells.len() >= 4 && p_w > 0.0 && arm_local.y > -0.25 {
                    rebar_hints.push((piece_descs.len(), place + turn * (pivot - origin), volume * r.density));
                }
            }
            let (shape, shared_shape) = match cells.as_slice() {
                [one] => {
                    let cell = &pattern.cells[*one as usize];
                    let far_small = self.view_origin.is_some_and(|eye| {
                        volume < 0.08 && (place + turn * (middle - origin) - eye).length_squared() > 28.0 * 28.0
                    });
                    if far_small {
                        let rad = cell.shape.local_bounds().half().length().clamp(0.04, 0.5);
                        (self.phys.add_shape(Shape::Sphere { radius: rad }), false)
                    } else {
                        (cell_shapes[*one as usize], true)
                    }
                }
                _ => {
                    let s = Shape::Compound(cells.iter().map(|c| {
                        let cell = &pattern.cells[*c as usize];
                        CompoundChild {
                            shape: cell.shape.clone(),
                            offset: cell.at - middle,
                            rotation: Quat::IDENTITY,
                        }
                    }).collect());
                    (self.phys.add_shape(s), false)
                }
            };
            let arm = turn * (middle - origin);
            let mut desc = BodyDesc::dynamic(shape, place + arm);
            desc.rotation = turn;
            desc.linear_velocity = v + tip_w.cross(arm);
            desc.angular_velocity = tip_w;
            // Floor tiny rubble mass so thin fragments never receive extreme inverse inertia.
            desc.mass_override = (volume * r.density).max(1.0);
            desc.density = r.density;
            desc.material.friction = match r.stuff.kind {
                PatternKind::Stone | PatternKind::Concrete => 0.90,
                PatternKind::Brick => 0.86,
                PatternKind::Wood => 0.65,
                _ => r.stuff.friction,
            };
            // Rely on friction + angular damping for rubble heap stability so resting piles
            // stay on the wide SIMD fast path without triggering scalar rolling-resistance sweeps.
            desc.material.rolling_resistance = 0.0;
            desc.linear_damping = 0.08;
            desc.angular_damping = 0.42;
            desc.material.kind = mat_kind_of(r.stuff.kind);
            piece_descs.push(desc);
            piece_meta.push((shape, shared_shape, middle, cells));
        }
        if !piece_descs.is_empty() {
            match self.phys.add_bodies(&piece_descs) {
                Ok(ids) => {
                    // Briefly hang large concrete slabs on a breakable rebar hinge to a nearby post.
                    for (pidx, anchor_w, mass) in rebar_hints {
                        let Some(&slab_id) = ids.get(pidx) else { continue };
                        let Some((post_id, _, _)) = r.posts.iter()
                            .filter(|p| p.0.is_valid() && self.phys.is_valid(p.0))
                            .filter_map(|p| {
                                let pp = self.phys.position(p.0)?;
                                let d2 = (pp - anchor_w).length_squared();
                                (d2 < 1.6 * 1.6).then_some((p.0, pp, d2))
                            })
                            .min_by(|a, b| a.2.total_cmp(&b.2)) else { continue };
                        let (Some(pa), Some(ra), Some(pb), Some(rb)) = (
                            self.phys.position(post_id), self.phys.rotation(post_id),
                            self.phys.position(slab_id), self.phys.rotation(slab_id),
                        ) else { continue };
                        let mut jd = aero_physics::JointDesc::simple(
                            post_id, slab_id,
                            ra.conjugate() * (anchor_w - pa),
                            rb.conjugate() * (anchor_w - pb),
                            aero_physics::JointKind::Ball { cone_limit: 1.4, twist_limit: 0.8, side_limit: aero_math::PI },
                        );
                        let wt = (mass * self.last_gravity.abs()).max(50.0);
                        jd.break_force = wt * 2.2;
                        jd.break_torque = wt * 1.4;
                        let _ = self.phys.add_joint(jd);
                    }
                    for ((shape, shared_shape, origin, cells), body) in piece_meta.into_iter().zip(ids) {
                        self.own(body, r.entity);
                        r.pieces.push(Piece { body, shape, shared_shape, born_tick: tick, origin, cells });
                        spawned += 1;
                    }
                }
                Err(_) => {
                    for (shape, shared_shape, _, _) in piece_meta {
                        if !shared_shape { self.phys.remove_shape(shape); }
                    }
                }
            }
        }
        if !lost.is_empty() { r.stress.wake(); }
        r.tip_pivot = None;
        self.rubble.insert(index, r);
        (lost, spawned)
    }

    /// Drops loose pieces below `fall_limit_y` and crumbles oldest/least-visible over budget.
    fn cull_and_crumble_pieces(&mut self, world: &mut World) {
        if self.rubble.is_empty() {
            self.last_piece_count = 0;
            return;
        }
        if self.phys.awake_indices().is_empty() && self.last_piece_count <= self.max_loose_pieces {
            return;
        }
        let fall_y = self.fall_limit_y;
        let max_p = self.max_loose_pieces;
        let eye = self.view_origin;
        let mut total = 0usize;
        let mut fallen: Vec<(u32, usize, Entity, Vec3, f32)> = Vec::new();
        for (&ridx, r) in &self.rubble {
            for (pi, p) in r.pieces.iter().enumerate() {
                total += 1;
                let pos = self.phys.position(p.body).unwrap_or(Vec3::ZERO);
                if !pos.is_finite() || pos.y < fall_y {
                    let vol: f32 = p.cells.iter().map(|c| r.pattern.cells[*c as usize].volume).sum();
                    fallen.push((ridx, pi, r.entity, pos, vol));
                }
            }
        }
        let mut drop_bodies: Vec<BodyId> = Vec::new();
        let mut drop_shapes: Vec<ShapeId> = Vec::new();
        let mut events: Vec<(Entity, f32, Vec3)> = Vec::new();
        if !fallen.is_empty() {
            let mut by_r: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
            for (ridx, pi, ent, pos, vol) in fallen {
                by_r.entry(ridx).or_default().push(pi);
                events.push((ent, vol, if pos.is_finite() { pos } else { Vec3::ZERO }));
            }
            for (ridx, mut pis) in by_r {
                pis.sort_unstable_by(|a, b| b.cmp(a));
                if let Some(r) = self.rubble.get_mut(&ridx) {
                    for pi in pis {
                        let p = r.pieces.swap_remove(pi);
                        drop_bodies.push(p.body);
                        if !p.shared_shape { drop_shapes.push(p.shape); }
                        total -= 1;
                    }
                }
            }
        }
        if total > max_p {
            let excess = total - max_p;
            let mut ranked: Vec<(f32, u64, u32, usize)> = Vec::with_capacity(total);
            for (&ridx, r) in &self.rubble {
                for (pi, p) in r.pieces.iter().enumerate() {
                    let vol: f32 = p.cells.iter()
                        .map(|c| r.pattern.cells[*c as usize].volume).sum::<f32>().max(1e-4);
                    // Lower score crumbles first: smaller volume, older tick, farther from viewer.
                    let vis = match eye {
                        Some(e) => {
                            let d = self.phys.position(p.body).unwrap_or(e).distance(e).max(1.0);
                            vol / d
                        }
                        None => vol,
                    };
                    ranked.push((vis, p.born_tick, ridx, pi));
                }
            }
            // Oldest first, then least visible.
            ranked.sort_by(|a, b| {
                a.1.cmp(&b.1).then(a.0.total_cmp(&b.0)).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3))
            });
            let mut by_r: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
            for &(_, _, ridx, pi) in &ranked[..excess] {
                by_r.entry(ridx).or_default().push(pi);
            }
            for (ridx, mut pis) in by_r {
                pis.sort_unstable_by(|a, b| b.cmp(a));
                if let Some(r) = self.rubble.get_mut(&ridx) {
                    for pi in pis {
                        let p = r.pieces.swap_remove(pi);
                        let pos = self.phys.position(p.body).unwrap_or(r.place);
                        let vol: f32 = p.cells.iter()
                            .map(|c| r.pattern.cells[*c as usize].volume).sum();
                        events.push((r.entity, vol, pos));
                        drop_bodies.push(p.body);
                        if !p.shared_shape { drop_shapes.push(p.shape); }
                    }
                }
            }
        }
        if !drop_bodies.is_empty() {
            self.drop_bodies(&drop_bodies);
            drop_shapes.into_iter().for_each(|s| self.phys.remove_shape(s));
            self.rubble_ver = self.rubble_ver.wrapping_add(1);
        }
        self.last_piece_count = total.saturating_sub(drop_bodies.len());
        if !events.is_empty() {
            if self.ev_crumble == 0 {
                self.ev_crumble = world.texts.put("crumble").0;
            }
            let kind = Text(self.ev_crumble);
            for (ent, vol, at) in events {
                world.events.send(Event { kind, source: ent, target: ent, value: vol, at });
            }
        }
    }

    pub(crate) fn own(&mut self, body: BodyId, entity: Entity) {
        let i = body.index as usize;
        if i >= self.body_to_entity.len() {
            self.body_to_entity.resize(i + 1, Entity::NONE);
        }
        self.body_to_entity[i] = entity;
    }
}

fn touches(a: &Shape, place_a: Vec3, turn_a: Quat, b: &Shape, place_b: Vec3, turn_b: Quat) -> bool {
    let mut out = Vec::new();
    aero_physics::collide::collide_shapes(a, place_a, turn_a, b, place_b, turn_b, 0.05, &mut out);
    out.iter().any(|m| m.count > 0)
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

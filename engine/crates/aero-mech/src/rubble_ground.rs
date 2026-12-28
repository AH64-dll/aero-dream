//! What the cells of something breakable stand on: the ground, or cells of other breakable things.
use crate::rubble::{Link, Rubble};
use crate::Mechanics;
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_physics::{BodyId, QueryFilter, Shape};
use aero_world::Entity;
use std::collections::BTreeMap;

/// Which cells stand on something that doesn't break, and which on whose cells.
type Ground = (Vec<bool>, Vec<Link>);

/// What is needed to find that out, and what several threads may read at once.
struct Around<'a> {
    phys: &'a aero_physics::World,
    rubble: &'a BTreeMap<u32, Rubble>,
    owners: &'a [Entity],
}

impl Mechanics {
    /// For many at once, as when a town is built in one tick. None of them needs to know what another one stands on.
    pub(crate) fn find_grounds(&mut self, all: &[u32], pool: &Pool) {
        let mut found: Vec<Option<Ground>> = vec![None; all.len()];
        let own: Vec<Option<BodyId>> = all.iter().map(|i| self.own_body(*i)).collect();
        let around = self.around();
        pool.slices(&mut found, 1, |start, some| {
            for (k, out) in some.iter_mut().enumerate() {
                *out = around.ground_of(all[start + k], own[start + k]);
            }
        });
        for (index, ground) in all.iter().zip(found) {
            self.stand_on(*index, ground);
        }
    }

    pub(crate) fn find_ground(&mut self, index: u32) {
        let ground = self.around().ground_of(index, self.own_body(index));
        self.stand_on(index, ground);
    }

    fn stand_on(&mut self, index: u32, ground: Option<Ground>) {
        if let (Some(r), Some((grounded, links))) = (self.rubble.get_mut(&index), ground) {
            (r.grounded, r.links, r.is_weighed) = (grounded, links, false);
        }
    }

    /// The body of something that is still whole.
    fn own_body(&self, index: u32) -> Option<BodyId> {
        self.rubble.get(&index).and_then(|r| self.body_of(r.entity))
    }

    fn around(&self) -> Around<'_> {
        Around { phys: &self.phys, rubble: &self.rubble, owners: &self.body_to_entity }
    }

    /// Something has other cells than before: it finds out anew what it stands on, and what stands on it holds on to
    /// the closest of the new ones.
    pub(crate) fn stand_again(&mut self, index: u32) {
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
                above.is_weighed = false;
            }
        }
    }
}

impl Around<'_> {
    fn ground_of(&self, index: u32, own: Option<BodyId>) -> Option<Ground> {
        let r = self.rubble.get(&index).filter(|r| r.is_fixed)?;
        let mut filter = QueryFilter::default();
        filter.include_dynamic = false;
        let mut touching = Vec::new();
        self.phys.overlap_aabb(&r.world_bounds.grow(0.03), &filter, &mut touching);
        // Where each cell is, and how far around it something may be to hold it.
        let cells: Vec<(Vec3, Aabb)> = r.pattern.cells.iter().map(|cell| {
            let at = r.to_world(cell.at);
            (at, cell.shape.world_bounds(at, r.turn).grow(0.03 + cell.half.min_element() * 0.05))
        }).collect();
        let (mut grounded, mut links) = (vec![false; r.stands.len()], Vec::new());
        for body in touching {
            if Some(body) == own || self.phys.bodies.is_sensor(body.index as usize) { continue; }
            let i = body.index as usize;
            let (place, turn) = (self.phys.bodies.pos(i), self.phys.bodies.rot(i));
            let Some(shape) = self.phys.shape(self.phys.bodies.shape[i]) else { continue };
            let other_bounds = shape.world_bounds(place, turn);
            let near: Vec<usize> = (0..cells.len()).filter(|c| cells[*c].1.overlaps(&other_bounds)).collect();
            if near.is_empty() { continue; }
            match self.owners.get(i).and_then(|e| self.rubble.get(&e.index)) {
                Some(other) => link(r, &cells, &near, other, &mut links),
                None => near.iter().for_each(|c| {
                    grounded[*c] = grounded[*c]
                        || touches(&r.pattern.cells[*c].shape, cells[*c].0, r.turn, shape, place, turn);
                }),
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
        Some((grounded, links))
    }
}

/// Hangs each of the `near` cells on the closest cell of `other` that is lower and touches it.
fn link(r: &Rubble, cells: &[(Vec3, Aabb)], near: &[usize], other: &Rubble, links: &mut Vec<Link>) {
    let pad = |c: usize| 0.04 + r.pattern.cells[c].half.min_element() * 0.06;
    let widest = near.iter().map(|c| pad(*c)).fold(0.0, f32::max);
    let all = near.iter().fold(cells[near[0]].1, |sum, c| sum.join(cells[*c].1));
    // Most cells of a wall are far from any one neighbour, so those are left out once and not for each cell.
    let below: Vec<(usize, Vec3, Aabb)> = other.pattern.cells.iter().enumerate()
        .filter(|(i, _)| other.stands[*i])
        .map(|(i, cell)| {
            let at = other.to_world(cell.at);
            (i, at, cell.shape.world_bounds(at, other.turn))
        })
        .filter(|(_, _, bounds)| bounds.grow(widest).overlaps(&all))
        .collect();
    for c in near {
        let (at, around) = &cells[*c];
        let pad = pad(*c);
        let closest = below.iter()
            .filter(|(_, o_at, bounds)| o_at.y < at.y - 0.01 && around.overlaps(&bounds.grow(pad)))
            .map(|(i, o_at, _)| ((*o_at - *at).length_squared(), *i))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, k)) = closest {
            links.push(Link { cell: *c as u32, below: other.entity, below_cell: k as u32 });
        }
    }
}

fn touches(a: &Shape, place_a: Vec3, turn_a: Quat, b: &Shape, place_b: Vec3, turn_b: Quat) -> bool {
    let mut out = Vec::new();
    aero_physics::collide::collide_shapes(a, place_a, turn_a, b, place_b, turn_b, 0.05, &mut out);
    out.iter().any(|m| m.count > 0)
}

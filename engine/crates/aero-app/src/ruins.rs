//! What a broken wall leaves behind for eyes only: crumbs around its foot, a film of dust, and dust from falling pieces.
//!
//! Nothing here is part of the world, so saves, replays and guests in a network game never depend on it. After a load it
//! is made again from what is broken.
use aero_math::{sin_cos, Quat, Vec3};
use aero_mech::{Mechanics, PatternKind, RubbleView};
use aero_render::{DustFilm, ImpactDust, Library};
use aero_script::components::{Body, Breakable};
use aero_script::abi::RayAsk;
use aero_script::row_of;
use aero_world::{Entity, World};
use std::collections::BTreeMap;

/// Heaps of crumbs that belong to each broken thing, as joints behind those of its pieces.
pub(crate) const HEAPS: usize = 6;
/// So many films of dust stay. Then the oldest goes.
const MOST_FILMS: usize = 64;
const MOST_DUST: usize = 16;
/// Ticks until the crumbs have come up through the dust, and how deep they start.
const RISE: u32 = 60;
const DEEP: f32 = 0.16;
/// One piece in so many is looked at in each tick.
const SHARE: usize = 19;

struct Site {
    entity: Entity,
    /// Where each heap lies, if there is ground.
    heaps: [Option<(Quat, Vec3)>; HEAPS],
    age: u32,
    /// Where some pieces were at the last tick.
    watched: Vec<(usize, Vec3)>,
}

#[derive(Default)]
pub(crate) struct Ruins {
    sites: BTreeMap<u32, Site>,
    films: Vec<DustFilm>,
    ticks: u32,
}

/// The dust that a stuff breaks into.
fn dust_color(kind: PatternKind) -> Vec3 {
    match kind {
        PatternKind::Brick => Vec3::new(0.52, 0.42, 0.35),
        PatternKind::Stone | PatternKind::Concrete => Vec3::new(0.54, 0.52, 0.48),
        PatternKind::Wood => Vec3::new(0.50, 0.40, 0.29),
        PatternKind::Glass => Vec3::new(0.70, 0.74, 0.76),
        PatternKind::Metal => Vec3::new(0.40, 0.37, 0.34),
    }
}

/// Ground, floors and whatever else stays where it is, straight below. Looks through pieces and walls.
fn ground_below(mechanics: &Mechanics, world: &World, from: Vec3) -> Option<(Vec3, Vec3)> {
    let mut from = from;
    for _ in 0..8 {
        let hit = mechanics.ray(&RayAsk { from, direction: -Vec3::Y, reach: 12.0, ignore: Entity::NONE })?;
        let index = hit.entity.index;
        let stays = row_of::<Body>(world, index).is_none_or(|b| b.kind == 0) && row_of::<Breakable>(world, index).is_none();
        if stays && hit.normal.y > 0.6 {
            return Some((hit.point, hit.normal));
        }
        from = hit.point - Vec3::Y * 0.25;
    }
    None
}

impl Ruins {
    pub fn clear(&mut self, library: &Library) {
        self.sites.clear();
        self.films.clear();
        library.set_dust(&self.films);
    }

    /// Crumbs are still on their way up.
    pub fn is_busy(&self) -> bool {
        self.sites.values().any(|s| s.age < RISE)
    }

    /// Finds what broke since the last call. `is_old` says that it broke long ago, as after a load.
    pub fn look(&mut self, world: &World, mechanics: &Mechanics, library: &Library, rubble: &[RubbleView], is_old: bool) -> Vec<ImpactDust> {
        let mut dust = Vec::new();
        let much = aero_script::own::<aero_script::Look>(world).map_or(1.0, |l| l.dust);
        // The same share of all puffs, spread over places and time.
        let raises = |a: u32, b: u32| (a.wrapping_mul(0x9e37_79b9) ^ b.wrapping_mul(0x85eb_ca6b)) >> 16 < (much * 65536.0) as u32;
        let ticks = self.ticks;
        self.ticks = self.ticks.wrapping_add(1);
        let count = self.sites.len();
        self.sites.retain(|_, s| rubble.iter().any(|v| v.entity == s.entity));
        let mut is_new = self.sites.len() != count;
        for view in rubble {
            let index = view.entity.index;
            let color = dust_color(view.pattern.cut.kind);
            let rgb = [color.x, color.y, color.z];
            if self.sites.get(&index).is_none_or(|s| s.entity != view.entity) {
                let Some(place) = aero_script::placed(world, index) else { continue };
                let half = view.pattern.cut.half;
                let ground = ground_below(mechanics, world, place.position);
                let mut heaps = [None; HEAPS];
                for (i, heap) in heaps.iter_mut().enumerate() {
                    // Three along each side of a wall, or around what is as deep as it is wide.
                    let (along, across) = if half.x >= half.z { (Vec3::X * half.x, Vec3::Z * half.z) } else { (Vec3::Z * half.z, Vec3::X * half.x) };
                    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
                    let off = along * ((i / 2) as f32 - 1.0) * 0.78 + across * side + across.normalize_or(Vec3::Z) * side * 0.45;
                    let turn = place.rotation * off;
                    let from = place.position + Vec3::new(turn.x, 0.0, turn.z);
                    *heap = ground_below(mechanics, world, from).map(|(at, normal)| {
                        let (s, c) = sin_cos((index as f32 * 1.7 + i as f32 * 2.3) * 0.5);
                        (Quat::from_to(Vec3::Y, normal) * Quat::new(0.0, s, 0.0, c), at)
                    });
                }
                let age = if is_old { RISE } else { 0 };
                self.sites.insert(index, Site { entity: view.entity, heaps, age, watched: Vec::new() });
                if let Some((foot, normal)) = ground {
                    if self.films.len() >= MOST_FILMS {
                        self.films.remove(0);
                    }
                    let wide = half.x.max(half.z);
                    self.films.push(DustFilm { at: foot, up: normal, size: (wide * 3.4).clamp(1.2, 14.0), color, strength: 0.58, seed: index.wrapping_mul(0x9e37_79b9) ^ view.entity.generation });
                    is_new = true;
                    // Push a rolling dust cloud out from three points along the foot of a collapsing wall.
                    if !is_old {
                        let along = if half.x >= half.z { Vec3::X * half.x } else { Vec3::Z * half.z };
                        for k in [-0.72f32, 0.0, 0.72] {
                            if dust.len() >= MOST_DUST {
                                break;
                            }
                            if !raises(index, (k * 100.0) as i32 as u32) {
                                continue;
                            }
                            let off = place.rotation * (along * k);
                            let puff_at = foot + Vec3::new(off.x, 0.28, off.z);
                            dust.push(ImpactDust { at: puff_at, speed: (6.0 + wide.clamp(0.5, 4.5) * 2.4).clamp(5.0, 15.0), color: rgb });
                        }
                    }
                }
                continue;
            }
            let Some(site) = self.sites.get_mut(&index) else { continue };
            site.age = (site.age + 1).min(RISE);
            // Quick pieces leave dust. A few are looked at for two ticks each.
            for (i, was) in site.watched.drain(..) {
                if dust.len() >= MOST_DUST {
                    break;
                }
                let Some((turn, base)) = view.cells.get(i) else { continue };
                let now = *base + *turn * view.pattern.cells[i].at;
                let speed = (now - was).length() * 60.0;
                if speed > 3.6 && speed < 80.0 && now.is_finite() && raises(index ^ i as u32, ticks) {
                    let is_low = site.heaps[0].is_some_and(|h| now.y < h.1.y + 1.8);
                    let speed = if is_low { (speed * 0.65).clamp(3.6, 12.5) } else { (speed * 0.34).clamp(2.8, 7.0) };
                    dust.push(ImpactDust { at: now, speed, color: rgb });
                }
            }
            if self.ticks % 2 == 0 {
                let first = (self.ticks as usize / 2 + index as usize * 7) % SHARE;
                site.watched.extend((first..view.cells.len()).step_by(SHARE).map(|i| (i, view.cells[i].1 + view.cells[i].0 * view.pattern.cells[i].at)));
            }
        }
        if is_new {
            library.set_dust(&self.films);
        }
        dust
    }

    /// Where the heaps of a broken thing are now.
    pub fn heaps(&self, entity: Entity) -> [(Quat, Vec3); HEAPS] {
        let away = (Quat::IDENTITY, Vec3::new(0.0, -1.0e4, 0.0));
        let Some(site) = self.sites.get(&entity.index).filter(|s| s.entity == entity) else { return [away; HEAPS] };
        let left = 1.0 - site.age as f32 / RISE as f32;
        site.heaps.map(|h| h.map_or(away, |(turn, at)| (turn, at - turn * Vec3::Y * (DEEP * left))))
    }
}

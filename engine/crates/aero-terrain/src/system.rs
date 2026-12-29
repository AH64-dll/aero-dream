//! The `terrain` component as a system driven by `earth` entities inside the world.
//! Only the square(s) directly under actors build synchronously on tick 1 (< 10 ms); distant
//! horizon squares stream in from a 3-worker background pool ordered closest-first.
use crate::edits::{
    decode_header, edit_to_command, encode_empty_header, parse_ground_command, with_heights,
    GroundCmd, TerrainEdit,
};
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::plants::{
    build_grass_patches, scatter_impostors, scatter_plants_styled, GrassPatch, ImpostorTree,
    PlantInstance, TreeCollider,
};
use crate::splat::{looks_for_kind, material_name};
use crate::system_jobs::{
    apply_from_base, cell, collect_earth_rows, dirty_boxes, heights_of, hits_box, make, next_order, side,
    spawn_workers, table_versions, Done, EarthRow, Job, Kept,
};
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_render::{GroundKey, GroundMesh};
use aero_script::components::{Body, Camera, Place, Terrain, Walker, Water};
use aero_script::{row_of, rows};
use aero_world::{Entity, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;

/// Metres around bodies and walkers where ground is guaranteed solid synchronously.
const SOLID: f32 = 16.0;
/// Maximum reach accepted from a single water/body entity when picking solid squares.
const MAX_SOLID_REACH: f32 = 96.0;
/// Hard caps preventing runaway allocations from huge `view_dist`, dozens of actors, or extreme positions.
const MAX_SOLID_SQUARES: usize = 64;
const MAX_SEEN_SQUARES: usize = 128;
/// Maximum concurrent worker jobs queued at once (nearest first).
const MAX_IN_FLIGHT: usize = 12;
/// Beyond this world coordinate magnitude (metres), terrain generates no squares.
const MAX_TERRAIN_DIST: f32 = 500_000.0;
/// Maximum time `catch_up` blocks waiting for workers before answering with whatever is ready.
const MAX_WAIT_MS: u64 = 1500;
/// How often cells may double.
const MOST_LEVELS: u32 = 7;

/// Heights for physics.
#[derive(Clone)]
pub struct SolidSquare {
    pub key: GroundKey,
    pub stamp: u64,
    pub tile: Arc<TerrainTile>,
}

pub struct TerrainSystem {
    ground: Option<Terrain>,
    simple: bool,
    pub entity: Entity,
    kept: BTreeMap<GroundKey, Kept>,
    waiting: BTreeSet<GroundKey>,
    /// The heights of solid squares that a worker still has to finish.
    early: BTreeMap<GroundKey, SolidSquare>,
    applied_rows: Vec<EarthRow>,
    edits: Arc<Vec<TerrainEdit>>,
    edit_stamp: u64,
    last_versions: Option<(u64, u64)>,
    pub(crate) solid: Vec<GroundKey>,
    seen: Vec<GroundKey>,
    wanted: Vec<GroundKey>,
    seen_from: Option<[i32; 2]>,
    is_whole: bool,
    round: u64,
    version: u64,
    ask: Sender<Job>,
    answers: Receiver<Done>,
}

impl Default for TerrainSystem {
    fn default() -> Self {
        let (ask, answers) = spawn_workers();
        TerrainSystem {
            ground: None,
            simple: false,
            entity: Entity::NONE,
            kept: BTreeMap::new(),
            waiting: BTreeSet::new(),
            early: BTreeMap::new(),
            applied_rows: Vec::new(),
            edits: Default::default(),
            edit_stamp: 0,
            last_versions: None,
            solid: Vec::new(),
            seen: Vec::new(),
            wanted: Vec::new(),
            seen_from: None,
            is_whole: false,
            round: 0,
            version: 0,
            ask,
            answers,
        }
    }
}

impl TerrainSystem {
    pub fn new() -> Self { Self::default() }

    pub fn solid(&self) -> impl Iterator<Item = SolidSquare> + '_ {
        self.solid.iter().filter_map(|key| {
            let kept = self.kept.get(key).map(|k| SolidSquare { key: *key, stamp: k.stamp, tile: k.tile.clone() });
            kept.or_else(|| self.early.get(key).cloned())
        })
    }

    pub fn seen(&self) -> impl Iterator<Item = (GroundKey, Arc<GroundMesh>)> + '_ {
        self.seen.iter().filter_map(|key| self.kept.get(key).map(|k| (*key, k.mesh.clone())))
    }

    pub fn edits_arc(&self) -> Arc<Vec<TerrainEdit>> { self.edits.clone() }
    pub fn edit_stamp(&self) -> u64 { self.edit_stamp }
    pub fn edit_count(&self) -> usize { self.edits.len() }
    pub fn version(&self) -> u64 { self.version }
    pub fn kind(&self) -> u32 { self.ground.map_or(0, |g| g.kind) }
    pub fn max_height(&self) -> f32 { self.ground.map_or(32.0, |g| g.height) }
    /// How far around the eye there is land for sure, in metres. 0 without any.
    pub fn reach(&self) -> f32 { self.ground.map_or(0.0, |g| g.view_dist.clamp(0.0, 6000.0)) }
    pub fn style_simple(&self) -> bool { self.simple }

    pub fn plants(&self) -> impl Iterator<Item = &PlantInstance> + '_ {
        self.seen.iter().filter_map(|k| self.kept.get(k)).flat_map(|k| k.plants.iter())
    }

    /// Compact far forest impostors across all currently visible squares (up to horizon).
    pub fn impostors(&self) -> impl Iterator<Item = &ImpostorTree> + '_ {
        self.seen.iter().filter_map(|k| self.kept.get(k)).flat_map(|k| k.impostors.iter())
    }

    pub fn grass_patches(&self) -> impl Iterator<Item = &GrassPatch> + '_ {
        self.seen.iter().filter_map(|k| self.kept.get(k)).flat_map(|k| k.grass.iter())
    }

    /// How many solid squares a worker has finished, so that `solid_plants` knows them.
    pub fn whole_squares(&self) -> usize {
        self.solid.iter().filter(|k| self.kept.contains_key(k)).count()
    }

    /// The trees and boulders on each solid square, with the stamp of the square.
    pub fn solid_plants(&self) -> impl Iterator<Item = (GroundKey, u64, Vec<TreeCollider>)> + '_ {
        self.solid.iter().filter_map(|key| {
            let kept = self.kept.get(key)?;
            let all = kept.plants.iter().filter_map(|p| {
                let radius = p.solid_radius()?;
                Some(TreeCollider { position: p.position, radius, height: p.solid_height(), is_tree: p.impostor_species().is_some() })
            });
            Some((*key, kept.stamp, all.collect()))
        })
    }

    /// Waits for all queued ground in sight (up to `MAX_WAIT_MS` in `catch_up` via `wait_ms`).
    pub fn finish_waiting(&mut self) {
        self.finish_waiting_for(std::time::Duration::from_secs(30));
    }

    fn finish_waiting_for(&mut self, budget: std::time::Duration) {
        let deadline = std::time::Instant::now() + budget;
        while self.solid.iter().chain(&self.wanted).any(|k| !self.kept.contains_key(k)) {
            if let Some(ground) = self.ground {
                for i in 0..self.solid.len() {
                    self.order(self.solid[i], &ground);
                }
                for i in 0..self.wanted.len() {
                    self.order(self.wanted[i], &ground);
                }
            }
            if self.waiting.is_empty() { break; }
            let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) else { break };
            match self.answers.recv_timeout(left) {
                Ok(done) => self.take(done),
                Err(_) => break,
            }
        }
        self.publish_ready_seen();
    }

    fn publish_ready_seen(&mut self) {
        if self.wanted.is_empty() {
            return;
        }
        let mut ready = in_sight(&self.seen, &self.wanted, |k| self.kept.contains_key(k));
        if ready.is_empty() {
            ready = self.solid.iter().copied().filter(|k| self.kept.contains_key(k)).collect();
        }
        ready.sort_unstable();
        ready.dedup();
        if ready != self.seen {
            self.seen = ready;
            self.version = self.version.wrapping_add(1);
        }
    }

    fn sync_edits(&mut self, world: &World, pool: &Pool) {
        let versions = table_versions(world);
        if self.last_versions == Some(versions) { return; }
        self.last_versions = Some(versions);
        let new_rows = collect_earth_rows(world);
        if new_rows == self.applied_rows { return; }
        let (dirty, dirty_plants) = dirty_boxes(&self.applied_rows, &new_rows);
        let new_edits: Arc<Vec<TerrainEdit>> = Arc::new(new_rows.iter().map(|r| r.3.clone()).collect());
        self.applied_rows = new_rows;
        self.edits = new_edits;
        self.edit_stamp = self.edit_stamp.wrapping_add(1);
        let Some(ground) = self.ground else { return };
        let simple = self.simple;
        if dirty.is_empty() {
            if !dirty_plants.is_empty() {
                let kind = TerrainKind::from_u32(ground.kind);
                let edits = &self.edits;
                for kept in self.kept.values_mut() {
                    if dirty_plants.iter().any(|&(a, b)| hits_box(&kept.tile, a, b)) {
                        kept.plants = scatter_plants_styled(&kept.tile, &kept.looks, kind, ground.height, ground.seed, edits, simple);
                        kept.impostors = if !simple && !matches!(kind, TerrainKind::Flat) && kept.tile.cell_size <= 17.0 {
                            scatter_impostors(&kept.tile, &kept.looks, kind, ground.height, ground.seed, edits)
                        } else { Vec::new() };
                        kept.grass = build_grass_patches(&kept.tile, &kept.looks, kind, ground.seed, edits);
                    }
                }
                self.version = self.version.wrapping_add(1);
            }
            return;
        }
        self.early.clear();
        let mut stale_waiting = false;
        for key in &self.waiting {
            let sq = cell(&ground, key.level) * (ground.size - 1) as f32;
            let least = Vec2::new(key.x as f32 * sq, key.z as f32 * sq);
            let most = least + Vec2::splat(sq);
            if dirty.iter().any(|&(a, b)| b.x >= least.x && b.y >= least.y && a.x <= most.x && a.y <= most.y) {
                stale_waiting = true;
                break;
            }
        }
        if stale_waiting {
            self.round += 1;
            self.waiting.clear();
            self.is_whole = false;
        }
        let edits = self.edits.clone();
        let mut hit: Vec<&mut Kept> = self.kept.values_mut()
            .filter(|k| dirty.iter().any(|&(a, b)| hits_box(&k.wide, a, b)))
            .collect();
        if !hit.is_empty() {
            if hit.len() >= 2 {
                pool.slices(&mut hit, 1, |_, all| {
                    for kept in all {
                        let base = kept.base_wide.clone();
                        **kept = apply_from_base(&ground, base, &edits, simple);
                    }
                });
            } else {
                let base = hit[0].base_wide.clone();
                *hit[0] = apply_from_base(&ground, base, &edits, simple);
            }
            self.version = self.version.wrapping_add(1);
        }
    }

    fn key_at(&self, at: Vec2) -> GroundKey {
        let s = self.ground.as_ref().map_or(1.0, side);
        GroundKey { level: 0, x: (at.x / s).floor() as i32, z: (at.y / s).floor() as i32 }
    }

    fn at(&mut self, at: Vec2, pool: &Pool) -> Option<&Kept> {
        let (ground, key, simple) = (self.ground?, self.key_at(at), self.simple);
        let edits = &self.edits;
        if !self.kept.contains_key(&key) {
            let kept = make(&ground, key, edits, simple, pool);
            self.kept.insert(key, kept);
            self.version = self.version.wrapping_add(1);
        }
        self.kept.get(&key)
    }

    fn height(&mut self, at: Vec2, pool: &Pool) -> f32 {
        self.at(at, pool).map_or(0.0, |k| k.tile.height_at_world(at.x, at.y))
    }

    // Sample the same edited height field used by navigation. A margin on
    // both sides of each tile keeps central differences valid at boundaries.
    // Never retain distant tiles or schedule foliage for a diagnostic query.
    fn survey(&self, world: &World, args: &[String], pool: &Pool) -> Result<Said, String> {
        use aero_game::survey::{points, report, Hit};
        let at = points(args)?;
        let ground = self.ground.ok_or("no terrain component. Use support for collision surfaces")?;
        let mut groups = BTreeMap::<GroundKey, Vec<usize>>::new();
        for (i, &p) in at.iter().enumerate() {
            groups.entry(self.key_at(p)).or_default().push(i);
        }
        let mut hits: Vec<Option<Hit>> = (0..at.len()).map(|_| None).collect();
        for (key, indices) in groups {
            let (mut generated, weights);
            let (tile, looks) = if let Some(k) = self.kept.get(&key) {
                (&k.wide, &k.looks)
            } else {
                generated = crate::system_jobs::based(&ground, key, pool);
                for edit in self.edits.iter().filter(|e| e.affects_heights()) {
                    crate::apply_edit_to_tile(&mut generated, edit);
                }
                weights = looks_for_kind(&generated, ground.height, TerrainKind::from_u32(ground.kind));
                (&generated, &weights)
            };
            let from = tile.world_origin();
            let width = ground.size as usize;
            let near = |v: f32| ((v / tile.cell_size).round() as usize).saturating_sub(tile.margin).min(width-1);
            for i in indices {
                let (x, z) = (at[i].x - from.x, at[i].y - from.z);
                let parts = looks[near(z)*width + near(x)];
                let most = (0..parts.len()).max_by_key(|j| (parts[*j], usize::MAX - *j)).unwrap_or(0);
                hits[i] = Some(Hit {
                    height: tile.height_at_local(x, z),
                    normal: tile.normal_at_local(x, z),
                    entity: world.name(self.entity).to_string(),
                    material: Some(material_name(most)),
                });
            }
        }
        report(world.tick, "terrain", &at, &hits).map(Said::Words)
    }

    pub fn query_at(&mut self, at: Vec2, pool: &Pool) -> Result<(f32, f32, &'static str), String> {
        let (height, kind) = self.ground.map_or((1.0, TerrainKind::Hills), |g| (g.height, TerrainKind::from_u32(g.kind)));
        let kept = self.at(at, pool).ok_or("there is no terrain. Give an entity the component 'terrain'")?;
        let tile = &kept.tile;
        let from = tile.world_origin();
        let (x, z) = (at.x - from.x, at.y - from.z);
        let slope = (1.0 - tile.normal_at_local(x, z).y).clamp(0.0, 1.0);
        let near = |v: f32| ((v / tile.cell_size).round() as usize).min(tile.size - 1);
        let parts = looks_for_kind(&kept.wide, height, kind)[near(z) * tile.size + near(x)];
        let most = (0..parts.len()).max_by_key(|i| (parts[*i], usize::MAX - i)).unwrap_or(0);
        Ok((tile.height_at_local(x, z), slope, material_name(most)))
    }

    fn take(&mut self, done: Done) {
        if done.round != self.round || !self.waiting.remove(&done.key) { return; }
        self.kept.entry(done.key).or_insert(done.kept);
        self.version = self.version.wrapping_add(1);
    }

    fn choose_solid(&self, world: &World, ground: &Terrain) -> Vec<GroundKey> {
        let s = side(ground);
        if !s.is_finite() || s <= 0.0 {
            return Vec::new();
        }
        let mut out = BTreeSet::new();
        let mut last = None;
        let mut add = |at: Vec3, reach: f32| -> bool {
            if out.len() >= MAX_SOLID_SQUARES { return true; }
            if !at.is_finite() || at.x.abs() > MAX_TERRAIN_DIST || at.z.abs() > MAX_TERRAIN_DIST {
                return false;
            }
            let r = reach.clamp(0.0, MAX_SOLID_REACH);
            let num = |v: f32| (v / s).floor().clamp(i32::MIN as f32 * 0.5, i32::MAX as f32 * 0.5) as i32;
            let area = [num(at.x - r), num(at.x + r), num(at.z - r), num(at.z + r)];
            if last.replace(area) != Some(area) {
                let x_hi = area[1].min(area[0].saturating_add(16));
                let z_hi = area[3].min(area[2].saturating_add(16));
                for z in area[2]..=z_hi {
                    for x in area[0]..=x_hi {
                        out.insert(GroundKey { level: 0, x, z });
                        if out.len() >= MAX_SOLID_SQUARES { return true; }
                    }
                }
            }
            false
        };
        'actors: for entities in [rows::<Camera>(world).0, rows::<Walker>(world).0, rows::<Body>(world).0] {
            for index in entities {
                if let Some(place) = aero_script::placed(world, *index) {
                    if add(place.position, SOLID) { break 'actors; }
                }
            }
        }
        let (entities, waters) = rows::<Water>(world);
        for (index, water) in entities.iter().zip(waters) {
            if let Some(place) = aero_script::placed(world, *index) {
                if add(place.position, water.half.x.max(water.half.z)) { break; }
            }
        }
        out.into_iter().collect()
    }

    fn choose_seen(ground: &Terrain, eye: Vec2) -> Vec<GroundKey> {
        if !eye.is_finite() || eye.x.abs() > MAX_TERRAIN_DIST || eye.y.abs() > MAX_TERRAIN_DIST {
            return Vec::new();
        }
        let finest = side(ground);
        let view = ground.view_dist.clamp(0.0, 6000.0);
        if !finest.is_finite() || finest <= 0.0 || view <= 0.0 {
            return Vec::new();
        }
        let top = (0..MOST_LEVELS).find(|l| finest * (1u32 << l) as f32 >= view).unwrap_or(MOST_LEVELS);
        let far = |key: &GroundKey| {
            let sz = finest * (1u32 << key.level) as f32;
            let off = |at: f32, n: i32| ((at - (n as f32 + 0.5) * sz).abs() - sz * 0.5).max(0.0);
            Vec2::new(off(eye.x, key.x), off(eye.y, key.z)).length()
        };
        let sz = finest * (1u32 << top) as f32;
        let ix = (eye.x / sz).floor() as i64;
        let iz = (eye.y / sz).floor() as i64;
        if ix.abs() > (i32::MAX / 4) as i64 || iz.abs() > (i32::MAX / 4) as i64 {
            return Vec::new();
        }
        let [x, z] = [ix as i32, iz as i32];
        let mut out = Vec::new();
        let mut open: Vec<GroundKey> = (-1..=1)
            .flat_map(|i| (-1..=1).map(move |j| GroundKey { level: top, x: x + i, z: z + j }))
            .collect();
        while let Some(key) = open.pop() {
            let distance = far(&key);
            if distance > view { continue; }
            if key.level == 0 || distance > finest * (1u32 << key.level) as f32 * 0.9 || open.len() + out.len() >= MAX_SEEN_SQUARES * 4 {
                out.push(key);
            } else {
                open.extend([[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| GroundKey {
                    level: key.level - 1,
                    x: key.x.saturating_mul(2).saturating_add(i),
                    z: key.z.saturating_mul(2).saturating_add(j),
                }));
            }
        }
        out.sort_unstable_by(|a, b| far(a).total_cmp(&far(b)).then_with(|| a.cmp(b)));
        out.truncate(MAX_SEEN_SQUARES);
        out
    }

    fn read(&mut self, world: &World) -> Option<Terrain> {
        let (entities, all) = rows::<Terrain>(world);
        let found = entities.first().zip(all.first()).and_then(|(i, t)| {
            let ent = world.entity(*i)?;
            // A terrain shifted to absurd world coordinates (e.g. `position-=1e30`) produces no squares.
            if let Some(place) = row_of::<Place>(world, *i) {
                let p = place.position;
                if !p.is_finite() || p.x.abs() > MAX_TERRAIN_DIST || p.y.abs() > MAX_TERRAIN_DIST || p.z.abs() > MAX_TERRAIN_DIST {
                    return None;
                }
            }
            Some((ent, *t))
        });
        self.entity = found.map_or(Entity::NONE, |f| f.0);
        let ground = found.map(|(_, t)| {
            let cell_size = if t.cell_size.is_finite() { t.cell_size.clamp(0.25, 32.0) } else { 1.0 };
            let height = if t.height.is_finite() { t.height.clamp(1.0, 2000.0) } else { 32.0 };
            let view_dist = if t.view_dist.is_finite() { t.view_dist.clamp(0.0, 6000.0) } else { 1500.0 };
            Terrain { size: GroundMesh::fitting(t.size as usize) as u32, cell_size, height, view_dist, ..t }
        });
        let simple = ground.is_some_and(|g| world.texts.get(g.style).trim().eq_ignore_ascii_case("simple"));
        if self.ground != ground || self.simple != simple {
            self.clear();
            self.ground = ground;
            self.simple = simple;
        }
        ground
    }

    fn clear(&mut self) {
        self.kept.clear();
        self.early.clear();
        self.waiting.clear();
        self.solid.clear();
        self.seen.clear();
        self.wanted.clear();
        self.seen_from = None;
        self.last_versions = None;
        self.round += 1;
        self.version = self.version.wrapping_add(1);
    }

    /// Chooses the ground in sight of the camera and orders what is missing, the closest first.
    fn look_around(&mut self, world: &World, ground: &Terrain) {
        let eye = aero_script::view_of(world, world.me).and_then(|e| aero_script::placed(world, e.index));
        let eye = eye.map_or(Vec2::ZERO, |p| Vec2::new(p.position.x, p.position.z));
        let quarter = side(ground) * 0.25;
        let from = [(eye.x / quarter).floor() as i32, (eye.y / quarter).floor() as i32];
        if self.seen_from != Some(from) || !self.is_whole {
            let middle = Vec2::new((from[0] as f32 + 0.5) * quarter, (from[1] as f32 + 0.5) * quarter);
            self.wanted = Self::choose_seen(ground, middle);
            self.seen_from = Some(from);
        }
        self.is_whole = true;
        for i in 0..self.wanted.len() {
            self.is_whole &= self.kept.contains_key(&self.wanted[i]);
            self.order(self.wanted[i], ground);
        }
    }

    /// There is ground in the same tick wherever something stands, however long the workers take: nothing falls through,
    /// and each run goes the same way.
    fn hold(&mut self, ground: &Terrain, pool: &Pool) {
        let (kept, solid) = (&self.kept, &self.solid);
        self.early.retain(|key, _| !kept.contains_key(key) && solid.contains(key));
        let missing: Vec<GroundKey> = solid.iter().filter(|k| !kept.contains_key(k) && !self.early.contains_key(k)).copied().collect();
        if missing.is_empty() {
            return;
        }
        let mut made: Vec<Option<SolidSquare>> = vec![None; missing.len()];
        let edits = &self.edits;
        pool.slices(&mut made, 1, |start, all| {
            for (i, to) in all.iter_mut().enumerate() {
                *to = Some(heights_of(ground, missing[start + i], edits));
            }
        });
        self.early.extend(made.into_iter().flatten().map(|s| (s.key, s)));
        self.version = self.version.wrapping_add(1);
    }

    /// Lets a worker make a square, unless it is there, on its way, or the in-flight queue is full.
    fn order(&mut self, key: GroundKey, ground: &Terrain) {
        if self.waiting.len() >= MAX_IN_FLIGHT {
            return;
        }
        if !self.kept.contains_key(&key) && self.waiting.insert(key) {
            let _ = self.ask.send(Job { key, ground: *ground, simple: self.simple, edits: self.edits.clone(), round: self.round });
        }
    }
}

/// What to show while not all of `wanted` is there: an old square stays until everything in its place is ready,
/// so that the ground never has holes and never lies there twice.
fn in_sight(old: &[GroundKey], wanted: &[GroundKey], is_ready: impl Fn(&GroundKey) -> bool) -> Vec<GroundKey> {
    let missing: Vec<&GroundKey> = wanted.iter().filter(|k| !is_ready(k)).collect();
    let ready = wanted.iter().filter(|k| is_ready(k));
    if missing.is_empty() {
        return ready.copied().collect();
    }
    let stay: Vec<GroundKey> = old.iter().filter(|o| is_ready(o) && missing.iter().any(|m| overlaps(o, m))).copied().collect();
    ready.filter(|w| !stay.iter().any(|o| overlaps(o, w))).copied().chain(stay.iter().copied()).collect()
}

fn overlaps(a: &GroundKey, b: &GroundKey) -> bool {
    let (fine, wide) = if a.level <= b.level { (a, b) } else { (b, a) };
    let by = wide.level - fine.level;
    (fine.x >> by, fine.z >> by) == (wide.x, wide.z)
}

impl System for TerrainSystem {
    fn name(&self) -> &'static str { "terrain" }

    fn step(&mut self, world: &mut World, around: &Around) {
        let Some(ground) = self.read(world) else { return };
        self.sync_edits(world, around.pool);
        while let Ok(done) = self.answers.try_recv() {
            self.take(done);
        }

        let new_solid = self.choose_solid(world, &ground);
        if new_solid != self.solid {
            self.solid = new_solid;
            self.version = self.version.wrapping_add(1);
        }
        self.hold(&ground, around.pool);
        // Workers make the rest of them, how they look and what grows there, so adding a land never stalls a live tick.
        for i in 0..self.solid.len() {
            self.order(self.solid[i], &ground);
        }

        self.look_around(world, &ground);
        // Prefetch the 1-square ring around active solid squares on workers.
        for i in 0..self.solid.len() {
            let key = self.solid[i];
            for (dx, dz) in (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (dx, dz))) {
                self.order(GroundKey { level: 0, x: key.x + dx, z: key.z + dz }, &ground);
            }
        }
        self.publish_ready_seen();
        if self.is_whole {
            let used: BTreeSet<GroundKey> = self.seen.iter().chain(&self.solid).copied().collect();
            if self.kept.len() > used.len() * 2 + 16 {
                self.kept.retain(|k, _| used.contains(k));
            }
        }
    }

    fn catch_up(&mut self, world: &mut World, around: &Around) {
        let Some(ground) = self.read(world) else { return };
        self.sync_edits(world, around.pool);
        let new_solid = self.choose_solid(world, &ground);
        if new_solid != self.solid {
            self.solid = new_solid;
            self.version = self.version.wrapping_add(1);
        }
        for i in 0..self.solid.len() {
            self.order(self.solid[i], &ground);
        }
        self.look_around(world, &ground);
        self.finish_waiting_for(std::time::Duration::from_millis(MAX_WAIT_MS));
    }

    fn save(&self) -> Vec<u8> { encode_empty_header() }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        decode_header(bytes)?;
        self.clear();
        self.ground = None;
        self.applied_rows.clear();
        self.edits = Default::default();
        self.edit_stamp = self.edit_stamp.wrapping_add(1);
        Ok(())
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said, String>> {
        if verb != "ground" { return None; }
        self.read(world);
        self.sync_edits(world, pool);
        if args.first().is_some_and(|s| s == "sample") {
            return Some(self.survey(world, &args[1..], pool));
        }
        Some(parse_ground_command(args).and_then(|command| match command {
            GroundCmd::Edit(edit) if self.ground.is_some() => {
                let edit = with_heights(edit, |at| self.height(at, pool));
                Ok(Said::Edit(edit_to_command(&edit, next_order(world), |at| self.height(at, pool))))
            }
            GroundCmd::At(at) => self.query_at(at, pool).map(|(h, slope, look)| {
                Said::Words(format!("height {h:.2}, slope {slope:.2}, {look}"))
            }),
            GroundCmd::Edit(_) => Err("there is no terrain. Give an entity the component 'terrain'".into()),
        }))
    }
}

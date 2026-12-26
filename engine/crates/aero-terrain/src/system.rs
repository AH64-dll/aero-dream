//! The `terrain` component as a system driven by `earth` entities inside the world.
//! Squares near bodies are built synchronously; distant squares build in the background by LOD.
use crate::edits::{
    apply_edit_to_tile, bounds, decode_header, edit_from_earth, edit_to_command,
    encode_empty_header, parse_ground_command, with_heights, GroundCmd, TerrainEdit,
};
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::plants::{build_grass_patches, scatter_plants, GrassPatch, PlantInstance, TreeCollider};
use crate::splat::{looks_for_kind, material_name, MAX_MATERIALS};
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_render::{GroundKey, GroundMesh, GroundSquare};
use aero_script::components::{Body, Camera, Earth, Place, Terrain, Walker, Water};
use aero_script::{row_of, rows, Component};
use aero_world::{Entity, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// More heights on every side, so that brushes and normals agree with neighbours.
const MARGIN: usize = 4;
/// Metres around bodies, walkers and cameras where the ground is solid.
const SOLID: f32 = 24.0;
/// How often cells may double.
const MOST_LEVELS: u32 = 7;

/// Heights for physics.
#[derive(Clone)]
pub struct SolidSquare {
    pub key: GroundKey,
    /// The same for the same heights, on every run.
    pub stamp: u64,
    pub tile: Arc<TerrainTile>,
}

/// Cached tile storing base heights, edited output, splat looks, and scattered plants/grass.
struct Kept {
    base_wide: Arc<TerrainTile>,
    wide: TerrainTile,
    tile: Arc<TerrainTile>,
    looks: Vec<[u8; MAX_MATERIALS]>,
    plants: Vec<PlantInstance>,
    grass: Vec<GrassPatch>,
    stamp: u64,
    mesh: Arc<GroundMesh>,
}

struct Job {
    key: GroundKey,
    ground: Terrain,
    edits: Arc<Vec<TerrainEdit>>,
    round: u64,
}

struct Done {
    key: GroundKey,
    round: u64,
    kept: Kept,
}

type EarthRow = (u32, u32, u32, TerrainEdit);

pub struct TerrainSystem {
    ground: Option<Terrain>,
    pub entity: Entity,
    kept: BTreeMap<GroundKey, Kept>,
    waiting: BTreeSet<GroundKey>,
    applied_rows: Vec<EarthRow>,
    edits: Arc<Vec<TerrainEdit>>,
    edit_stamp: u64,
    last_versions: Option<(u64, u64)>,
    solid: Vec<GroundKey>,
    seen: Vec<GroundKey>,
    seen_from: Option<[i32; 2]>,
    is_whole: bool,
    round: u64,
    version: u64,
    ask: Sender<Job>,
    answers: Receiver<Done>,
}

impl Default for TerrainSystem {
    fn default() -> Self {
        let (ask, asked) = channel::<Job>();
        let (answer, answers) = channel();
        std::thread::spawn(move || {
            let pool = Pool::new(1);
            while let Ok(job) = asked.recv() {
                let kept = make(&job.ground, job.key, &job.edits, &pool);
                if answer.send(Done { key: job.key, round: job.round, kept }).is_err() {
                    break;
                }
            }
        });
        TerrainSystem {
            ground: None,
            entity: Entity::NONE,
            kept: BTreeMap::new(),
            waiting: BTreeSet::new(),
            applied_rows: Vec::new(),
            edits: Default::default(),
            edit_stamp: 0,
            last_versions: None,
            solid: Vec::new(),
            seen: Vec::new(),
            seen_from: None,
            is_whole: false,
            round: 0,
            version: 0,
            ask,
            answers,
        }
    }
}

fn cell(ground: &Terrain, level: u32) -> f32 {
    ground.cell_size * (1u32 << level) as f32
}

fn side(ground: &Terrain) -> f32 {
    (ground.size - 1) as f32 * ground.cell_size
}

fn apply_from_base(ground: &Terrain, base_wide: Arc<TerrainTile>, edits: &[TerrainEdit]) -> Kept {
    let mut wide = (*base_wide).clone();
    for e in edits {
        if e.affects_heights() {
            apply_edit_to_tile(&mut wide, e);
        }
    }
    finish(ground, base_wide, wide, edits)
}

fn make(ground: &Terrain, key: GroundKey, edits: &[TerrainEdit], pool: &Pool) -> Kept {
    let kind = TerrainKind::from_u32(ground.kind);
    let base_wide = Arc::new(TerrainTile::generate_kind(
        key.x, key.z, ground.size as usize, cell(ground, key.level),
        MARGIN, kind, ground.height, ground.seed, pool,
    ));
    apply_from_base(ground, base_wide, edits)
}

fn finish(ground: &Terrain, base_wide: Arc<TerrainTile>, wide: TerrainTile, edits: &[TerrainEdit]) -> Kept {
    let size = ground.size as usize;
    let kind = TerrainKind::from_u32(ground.kind);
    let (skip, row) = (MARGIN - 1, size + 2);
    let heights: Vec<f32> = wide.heights.chunks(wide.size)
        .skip(skip).take(row)
        .flat_map(|r| &r[skip..skip + row])
        .copied()
        .collect();
    let looks = looks_for_kind(&wide, ground.height, kind);
    let tile = Arc::new(wide.cropped());
    let (plants, grass) = if tile.cell_size <= 2.5 && !matches!(kind, TerrainKind::Flat) {
        (
            scatter_plants(&tile, &looks, kind, ground.height, ground.seed, edits),
            build_grass_patches(&tile, &looks, kind, ground.seed, edits),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let square = GroundSquare {
        corner: tile.world_origin(), cell: tile.cell_size, size, heights: &heights, looks: &looks,
    };
    let mesh = Arc::new(GroundMesh::make(&square).unwrap_or_else(|why| unreachable!("{why}")));
    let stamp = tile.heights.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| {
        (h ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3)
    });
    Kept { base_wide, wide, tile, looks, plants, grass, stamp, mesh }
}

fn hits_box(tile: &TerrainTile, least: Vec2, most: Vec2) -> bool {
    let (corner, span) = (tile.world_origin(), tile.tile_span());
    most.x >= corner.x && most.y >= corner.z && least.x <= corner.x + span && least.y <= corner.z + span
}

fn table_versions(world: &World) -> (u64, u64) {
    let ver = |name: &str| world.table(name).map_or(0, |t| t.version);
    (ver(Earth::NAME), ver(Place::NAME))
}

fn collect_earth_rows(world: &World) -> Vec<EarthRow> {
    let (entities, earths) = rows::<Earth>(world);
    let mut out = Vec::with_capacity(entities.len());
    for (index, earth) in entities.iter().zip(earths) {
        let Some(entity) = world.entity(*index) else { continue };
        let Some(place) = row_of::<Place>(world, *index) else { continue };
        let how = world.texts.get(earth.how);
        let look = world.texts.get(earth.look);
        let points = world.texts.get(earth.points);
        if let Some(edit) = edit_from_earth(
            place.position, how, earth.radius, earth.amount, look, earth.width, points,
        ) {
            out.push((earth.order, entity.index, entity.generation, edit));
        }
    }
    out.sort_unstable_by(|a, b| (a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)));
    out
}

fn next_order(world: &World) -> u32 {
    rows::<Earth>(world).1.iter().map(|e| e.order).max().map_or(1, |m| m.saturating_add(1))
}

fn dirty_boxes(old: &[EarthRow], new: &[EarthRow]) -> (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) {
    let mut height_boxes = Vec::new();
    let mut plant_boxes = Vec::new();
    let max_len = old.len().max(new.len());
    for i in 0..max_len {
        match (old.get(i), new.get(i)) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                let (ba, bb) = (bounds(&a.3), bounds(&b.3));
                if a.3.affects_heights() { height_boxes.push(ba); }
                if b.3.affects_heights() { height_boxes.push(bb); }
                plant_boxes.push(ba);
                plant_boxes.push(bb);
            }
            (Some(a), None) => {
                let ba = bounds(&a.3);
                if a.3.affects_heights() { height_boxes.push(ba); }
                plant_boxes.push(ba);
            }
            (None, Some(b)) => {
                let bb = bounds(&b.3);
                if b.3.affects_heights() { height_boxes.push(bb); }
                plant_boxes.push(bb);
            }
            (None, None) => {}
        }
    }
    (height_boxes, plant_boxes)
}

impl TerrainSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// The squares that things can stand on now.
    pub fn solid(&self) -> impl Iterator<Item = SolidSquare> + '_ {
        self.solid.iter().filter_map(|key| {
            self.kept.get(key).map(|k| SolidSquare { key: *key, stamp: k.stamp, tile: k.tile.clone() })
        })
    }

    /// The squares to draw. They cover everything within sight once.
    pub fn seen(&self) -> impl Iterator<Item = (GroundKey, Arc<GroundMesh>)> + '_ {
        self.seen.iter().filter_map(|key| self.kept.get(key).map(|k| (*key, k.mesh.clone())))
    }

    /// Active sorted edits read from the world's `earth` entities.
    pub fn edits_arc(&self) -> Arc<Vec<TerrainEdit>> {
        self.edits.clone()
    }

    /// Monotonic counter incremented whenever the sorted `earth` edit list changes.
    pub fn edit_stamp(&self) -> u64 {
        self.edit_stamp
    }

    pub fn edit_count(&self) -> usize {
        self.edits.len()
    }

    /// Monotonic counter incremented whenever solid squares, seen squares, edits, or terrain config change.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Active terrain kind (0 hills, 1 mountains, 2 islands, 3 canyon, 4 dunes, 5 flat).
    pub fn kind(&self) -> u32 {
        self.ground.map_or(0, |g| g.kind)
    }

    /// Scattered plants and stones across all currently visible squares.
    pub fn plants(&self) -> impl Iterator<Item = &PlantInstance> + '_ {
        self.seen.iter().filter_map(|k| self.kept.get(k)).flat_map(|k| k.plants.iter())
    }

    /// Tightly bounded grass patches across all currently visible fine squares.
    pub fn grass_patches(&self) -> impl Iterator<Item = &GrassPatch> + '_ {
        self.seen.iter().filter_map(|k| self.kept.get(k)).flat_map(|k| k.grass.iter())
    }

    /// Solid tree trunks and boulders near `center` for physics (`aero-mech`).
    pub fn tree_colliders(&self, center: Vec3, radius: f32) -> Vec<TreeCollider> {
        let r2 = radius.max(0.0) * radius.max(0.0);
        let mut out = Vec::new();
        for key in &self.solid {
            let Some(kept) = self.kept.get(key) else { continue };
            for p in &kept.plants {
                let Some(tr) = p.solid_radius() else { continue };
                let (dx, dz) = (p.position.x - center.x, p.position.z - center.z);
                if dx * dx + dz * dz <= r2 + tr * tr + 4.0 {
                    out.push(TreeCollider { position: p.position, radius: tr, height: p.solid_height() });
                }
            }
        }
        out
    }

    /// Waits until everything that is asked for in the background is there.
    pub fn finish_waiting(&mut self) {
        while !self.waiting.is_empty() {
            match self.answers.recv() {
                Ok(done) => self.take(done),
                Err(_) => return,
            }
        }
    }

    /// Diffs `earth` rows against the last tick and rebuilds only squares touching changed height bounds.
    fn sync_edits(&mut self, world: &World, pool: &Pool) {
        let versions = table_versions(world);
        if self.last_versions == Some(versions) {
            return;
        }
        self.last_versions = Some(versions);
        let new_rows = collect_earth_rows(world);
        if new_rows == self.applied_rows {
            return;
        }
        let (dirty, dirty_plants) = dirty_boxes(&self.applied_rows, &new_rows);
        let new_edits: Arc<Vec<TerrainEdit>> = Arc::new(new_rows.iter().map(|r| r.3.clone()).collect());
        self.applied_rows = new_rows;
        self.edits = new_edits;
        self.edit_stamp = self.edit_stamp.wrapping_add(1);
        let Some(ground) = self.ground else { return };
        if dirty.is_empty() {
            if !dirty_plants.is_empty() {
                let kind = TerrainKind::from_u32(ground.kind);
                let edits = &self.edits;
                for kept in self.kept.values_mut() {
                    if dirty_plants.iter().any(|&(a, b)| hits_box(&kept.tile, a, b)) {
                        kept.plants = scatter_plants(&kept.tile, &kept.looks, kind, ground.height, ground.seed, edits);
                        kept.grass = build_grass_patches(&kept.tile, &kept.looks, kind, ground.seed, edits);
                    }
                }
                self.version = self.version.wrapping_add(1);
            }
            return;
        }
        // Invalidate background jobs whose squares may overlap the changed region.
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
                        **kept = apply_from_base(&ground, base, &edits);
                    }
                });
            } else {
                let base = hit[0].base_wide.clone();
                *hit[0] = apply_from_base(&ground, base, &edits);
            }
            self.version = self.version.wrapping_add(1);
        }
    }

    fn key_at(&self, at: Vec2) -> GroundKey {
        let s = self.ground.as_ref().map_or(1.0, side);
        GroundKey { level: 0, x: (at.x / s).floor() as i32, z: (at.y / s).floor() as i32 }
    }

    /// Makes the finest square there if it isn't there.
    fn at(&mut self, at: Vec2, pool: &Pool) -> Option<&Kept> {
        let (ground, key) = (self.ground?, self.key_at(at));
        let edits = &self.edits;
        if !self.kept.contains_key(&key) {
            let kept = make(&ground, key, edits, pool);
            self.kept.insert(key, kept);
            self.version = self.version.wrapping_add(1);
        }
        self.kept.get(&key)
    }

    fn height(&mut self, at: Vec2, pool: &Pool) -> f32 {
        self.at(at, pool).map_or(0.0, |k| k.tile.height_at_world(at.x, at.y))
    }

    /// Height, slope from 0 to 1, and what is there.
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
        if done.round != self.round || !self.waiting.remove(&done.key) {
            return;
        }
        self.kept.entry(done.key).or_insert(done.kept);
        self.version = self.version.wrapping_add(1);
    }

    fn choose_solid(&self, world: &World, ground: &Terrain) -> Vec<GroundKey> {
        let s = side(ground);
        let mut out = BTreeSet::new();
        let mut last = None;
        let mut add = |at: Vec3, reach: f32| {
            if !at.is_finite() {
                return;
            }
            let num = |v: f32| (v / s).floor() as i32;
            let area = [num(at.x - reach), num(at.x + reach), num(at.z - reach), num(at.z + reach)];
            if last.replace(area) != Some(area) {
                for z in area[2]..=area[3].min(area[2] + 32) {
                    out.extend((area[0]..=area[1].min(area[0] + 32)).map(|x| GroundKey { level: 0, x, z }));
                }
            }
        };
        for entities in [rows::<Body>(world).0, rows::<Walker>(world).0, rows::<Camera>(world).0] {
            for index in entities {
                if let Some(place) = row_of::<Place>(world, *index) {
                    add(place.position, SOLID);
                }
            }
        }
        let (entities, waters) = rows::<Water>(world);
        for (index, water) in entities.iter().zip(waters) {
            if let Some(place) = row_of::<Place>(world, *index) {
                add(place.position, water.half.x.max(water.half.z));
            }
        }
        out.into_iter().collect()
    }

    fn choose_seen(ground: &Terrain, eye: Vec2) -> Vec<GroundKey> {
        let finest = side(ground);
        let top = (0..MOST_LEVELS)
            .find(|l| finest * (1u32 << l) as f32 >= ground.view_dist)
            .unwrap_or(MOST_LEVELS);
        let far = |key: &GroundKey| {
            let sz = finest * (1u32 << key.level) as f32;
            let off = |at: f32, n: i32| ((at - (n as f32 + 0.5) * sz).abs() - sz * 0.5).max(0.0);
            Vec2::new(off(eye.x, key.x), off(eye.y, key.z)).length()
        };
        let mut out = Vec::new();
        let sz = finest * (1u32 << top) as f32;
        let [x, z] = [eye.x, eye.y].map(|v| (v / sz).floor() as i32);
        let mut open: Vec<GroundKey> = (-1..=1)
            .flat_map(|i| (-1..=1).map(move |j| GroundKey { level: top, x: x + i, z: z + j }))
            .collect();
        while let Some(key) = open.pop() {
            let distance = far(&key);
            if distance > ground.view_dist {
                continue;
            }
            if key.level == 0 || distance > finest * (1u32 << key.level) as f32 * 0.9 {
                out.push(key);
            } else {
                open.extend([[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| {
                    GroundKey { level: key.level - 1, x: key.x * 2 + i, z: key.z * 2 + j }
                }));
            }
        }
        out.sort_unstable();
        out
    }

    fn read(&mut self, world: &World) -> Option<Terrain> {
        let (entities, all) = rows::<Terrain>(world);
        let found = entities.first().zip(all.first()).and_then(|(i, t)| Some((world.entity(*i)?, *t)));
        self.entity = found.map_or(Entity::NONE, |f| f.0);
        let ground = found.map(|(_, t)| Terrain { size: GroundMesh::fitting(t.size as usize) as u32, ..t });
        if self.ground != ground {
            self.clear();
            self.ground = ground;
        }
        ground
    }

    fn clear(&mut self) {
        self.kept.clear();
        self.waiting.clear();
        self.solid.clear();
        self.seen.clear();
        self.seen_from = None;
        self.last_versions = None;
        self.round += 1;
        self.version = self.version.wrapping_add(1);
    }
}

impl System for TerrainSystem {
    fn name(&self) -> &'static str {
        "terrain"
    }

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
        let mut missing: Vec<GroundKey> =
            self.solid.iter().filter(|k| !self.kept.contains_key(k)).copied().collect();
        let camera = rows::<Camera>(world).0.iter().filter_map(|i| {
            Some((row_of::<Camera>(world, *i)?.rank, row_of::<Place>(world, *i)?.position))
        });
        let eye = camera.fold(None, |best: Option<(i32, Vec3)>, c| {
            if best.is_some_and(|b| b.0 >= c.0) { best } else { Some(c) }
        });
        let eye = eye.map_or(Vec2::ZERO, |(_, p)| Vec2::new(p.x, p.z));
        let quarter = side(&ground) * 0.25;
        let from = [(eye.x / quarter).floor() as i32, (eye.y / quarter).floor() as i32];
        let mut wanted = Vec::new();
        if self.seen_from != Some(from) || !self.is_whole {
            let middle = Vec2::new((from[0] as f32 + 0.5) * quarter, (from[1] as f32 + 0.5) * quarter);
            wanted = Self::choose_seen(&ground, middle);
            if self.seen.is_empty() {
                missing.extend(wanted.iter().filter(|k| !self.kept.contains_key(k)));
                missing.sort_unstable();
                missing.dedup();
            }
            self.seen_from = Some(from);
        }
        if !missing.is_empty() {
            let mut made: Vec<(GroundKey, Option<Kept>)> = missing.into_iter().map(|k| (k, None)).collect();
            let edits = &self.edits;
            around.pool.slices(&mut made, 1, |_, all| {
                all.iter_mut().for_each(|(key, to)| *to = Some(make(&ground, *key, edits, &Pool::new(1))))
            });
            self.kept.extend(made.into_iter().filter_map(|(k, m)| Some((k, m?))));
            self.version = self.version.wrapping_add(1);
        }

        // Prefetch the 1-square ring around active solid squares on the background thread
        // so moving actors never trigger synchronous tile builds.
        for &key in &self.solid {
            for dz in -1..=1 {
                for dx in -1..=1 {
                    if dx == 0 && dz == 0 {
                        continue;
                    }
                    let nk = GroundKey { level: 0, x: key.x + dx, z: key.z + dz };
                    if !self.kept.contains_key(&nk) && self.waiting.insert(nk) {
                        let job = Job { key: nk, ground, edits: self.edits.clone(), round: self.round };
                        let _ = self.ask.send(job);
                    }
                }
            }
        }

        if !wanted.is_empty() {
            self.is_whole = true;
            for key in &wanted {
                if self.kept.contains_key(key) {
                    continue;
                }
                self.is_whole = false;
                if self.waiting.insert(*key) {
                    let job = Job { key: *key, ground, edits: self.edits.clone(), round: self.round };
                    let _ = self.ask.send(job);
                }
            }
            if self.is_whole {
                if self.seen != wanted {
                    self.seen = wanted;
                    self.version = self.version.wrapping_add(1);
                }
                self.waiting.clear();
                let used: BTreeSet<GroundKey> = self.seen.iter().chain(&self.solid).copied().collect();
                if self.kept.len() > used.len() * 2 + 16 {
                    self.kept.retain(|k, _| used.contains(k));
                }
            }
        }
    }

    fn save(&self) -> Vec<u8> {
        encode_empty_header()
    }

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
        if verb != "ground" {
            return None;
        }
        self.read(world);
        self.sync_edits(world, pool);
        Some(parse_ground_command(args).and_then(|command| match command {
            GroundCmd::Edit(edit) if self.ground.is_some() => {
                let edit = with_heights(edit, |at| self.height(at, pool));
                let order = next_order(world);
                Ok(Said::Edit(edit_to_command(&edit, order, |at| self.height(at, pool))))
            }
            GroundCmd::At(at) => self.query_at(at, pool).map(|(h, slope, look)| {
                Said::Words(format!("height {h:.2}, slope {slope:.2}, {look}"))
            }),
            GroundCmd::Edit(_) => Err("there is no terrain. Give an entity the component 'terrain'".into()),
        }))
    }
}

//! `Terrain` component and `TerrainSystem` implementing `aero_game::System`.
//!
//! Tiles generate on a background thread while small edits apply live within a single frame.
//! Edits are logged, saved, undone, and deterministically replayed. Empty `load(&[])` resets.
use crate::caves::CaveVolume;
use crate::edits::{
    apply_edit_to_tile, decode_edits, encode_edits, parse_ground_command, GroundCmd, TerrainEdit,
};
use crate::heightfield::{HeightFieldExport, NavGroundExport, TerrainKind, TerrainTile};
use crate::quadtree::{build_tile_render_arrays, TerrainRenderArrays};
use crate::splat::{compute_splat_weights, default_material_rules, material_name};
use aero_game::{Around, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_render::Shape;
use aero_script::abi::{RayAsk, RayHit};
use aero_script::components::{Camera, Place};
use aero_script::{component, Component};
use aero_world::{Entity, Value, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::{self, JoinHandle};

component! {
    /// World terrain generator component (`size` tiles samples, `height` metres, `kind` preset).
    pub struct Terrain("terrain") {
        size: u32 = 65, 9.0..=513.0;
        height: f32 = 32.0, 1.0..=500.0;
        seed: u32 = 1;
        /// 0=hills, 1=mountains, 2=islands, 3=canyon, 4=dunes.
        kind: u32 = 0, 0.0..=4.0;
        cell_size: f32 = 1.0, 0.25..=16.0;
        view_dist: f32 = 256.0, 32.0..=4096.0;
        caves: u32 = 0, 0.0..=1.0;
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct TerrainCfg {
    size: usize,
    height: f32,
    seed: u32,
    kind: TerrainKind,
    cell_size: f32,
    view_dist: f32,
    caves: bool,
}

impl Default for TerrainCfg {
    fn default() -> Self {
        Self {
            size: 65, height: 32.0, seed: 1, kind: TerrainKind::Hills,
            cell_size: 1.0, view_dist: 128.0, caves: false,
        }
    }
}

struct TileJob {
    tx: i32,
    tz: i32,
    cfg: TerrainCfg,
    edits: Vec<TerrainEdit>,
    edit_len: usize,
    gen_epoch: u64,
}

struct TileResult {
    tx: i32,
    tz: i32,
    edit_len: usize,
    gen_epoch: u64,
    tile: TerrainTile,
}

enum WorkerMsg {
    Build(TileJob),
    Stop,
}

/// Live terrain simulation system with async tile streaming, 1-frame edits, undo, and rays.
pub struct TerrainSystem {
    cfg: TerrainCfg,
    entity: Entity,
    tiles: BTreeMap<(i32, i32), TerrainTile>,
    pending: BTreeSet<(i32, i32)>,
    edits: Vec<TerrainEdit>,
    caves: Option<CaveVolume>,
    epoch: u64,
    tx_job: Option<Sender<WorkerMsg>>,
    rx_res: Option<Receiver<TileResult>>,
    worker: Option<JoinHandle<()>>,
}

impl Default for TerrainSystem {
    fn default() -> Self {
        Self::new()
    }
}

impl TerrainSystem {
    pub fn new() -> Self {
        let (tx_job, rx_job) = mpsc::channel::<WorkerMsg>();
        let (tx_res, rx_res) = mpsc::channel::<TileResult>();
        let worker = thread::Builder::new()
            .name("aero-terrain-gen".into())
            .spawn(move || worker_loop(rx_job, tx_res))
            .ok();
        Self {
            cfg: TerrainCfg::default(),
            entity: Entity::NONE,
            tiles: BTreeMap::new(),
            pending: BTreeSet::new(),
            edits: Vec::new(),
            caves: None,
            epoch: 1,
            tx_job: Some(tx_job),
            rx_res: Some(rx_res),
            worker,
        }
    }

    pub fn tile(&self, tx: i32, tz: i32) -> Option<&TerrainTile> {
        self.tiles.get(&(tx, tz))
    }

    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    pub fn edit_count(&self) -> usize {
        self.edits.len()
    }

    /// Blocks until every currently queued background tile finishes (useful in tests/bake).
    pub fn flush_pending(&mut self) {
        let mut safety = 0usize;
        while !self.pending.is_empty() && safety < 2000 {
            self.drain_ready();
            if !self.pending.is_empty() {
                thread::sleep(std::time::Duration::from_millis(2));
            }
            safety += 1;
        }
    }

    /// Applies an edit immediately (<1 frame) to loaded tiles and appends it to the replay log.
    pub fn apply_edit(&mut self, edit: TerrainEdit) {
        for tile in self.tiles.values_mut() {
            apply_edit_to_tile(tile, &edit);
        }
        self.edits.push(edit);
    }

    /// Undoes the last edit by deterministically regenerating affected tiles and replaying edits.
    pub fn undo(&mut self) -> bool {
        if self.edits.pop().is_none() { return false; }
        let pool = Pool::new(2);
        let keys: Vec<(i32, i32)> = self.tiles.keys().copied().collect();
        for (tx, tz) in keys {
            let mut tile = TerrainTile::generate_kind(
                tx, tz, self.cfg.size, self.cfg.cell_size,
                self.cfg.kind, self.cfg.height, self.cfg.seed, &pool,
            );
            for e in &self.edits {
                apply_edit_to_tile(&mut tile, e);
            }
            self.tiles.insert((tx, tz), tile);
        }
        true
    }

    /// Handles live-link `ground ...` verbs; returns `None` for unrelated verbs.
    pub fn handle_command(&mut self, verb: &str, args: &[String]) -> Option<Result<String, String>> {
        if verb != "ground" { return None; }
        Some(match parse_ground_command(args) {
            Ok(GroundCmd::Edit(edit)) => {
                self.apply_edit(edit);
                Ok(format!("ground edited (edits={})", self.edits.len()))
            }
            Ok(GroundCmd::Undo) => {
                if self.undo() {
                    Ok(format!("ground undone (edits={})", self.edits.len()))
                } else {
                    Err("nothing to undo".into())
                }
            }
            Ok(GroundCmd::At(xz)) => self
                .query_at(xz)
                .map(|(h, slope, mat)| format!("height={h:.3} slope={slope:.3} material={mat}")),
            Err(e) => Err(e),
        })
    }

    /// Queries `(height, slope, material_name)` at world XZ, returning `Err` if tile unloaded.
    pub fn query_at(&self, xz: Vec2) -> Result<(f32, f32, &'static str), String> {
        let span = (self.cfg.size - 1) as f32 * self.cfg.cell_size;
        let tx = (xz.x / span).floor() as i32;
        let tz = (xz.y / span).floor() as i32;
        let tile = self.tiles.get(&(tx, tz)).ok_or("terrain tile not loaded at point")?;
        let o = tile.world_origin();
        let lx = xz.x - o.x;
        let lz = xz.y - o.z;
        let h = tile.height_at_local(lx, lz);
        let slope = (1.0 - tile.normal_at_local(lx, lz).y).clamp(0.0, 1.0);
        let rules = default_material_rules(self.cfg.height);
        let splat = compute_splat_weights(tile, &rules);
        let ix = ((lx / tile.cell_size).round() as usize).min(tile.size - 1);
        let iz = ((lz / tile.cell_size).round() as usize).min(tile.size - 1);
        let row = splat[iz * tile.size + ix];
        let mut best_i = 0usize;
        for i in 1..row.len() {
            if row[i] > row[best_i] { best_i = i; }
        }
        Ok((h, slope, material_name(best_i)))
    }

    pub fn export_tile_physics(&self, tx: i32, tz: i32) -> Option<HeightFieldExport> {
        self.tiles.get(&(tx, tz)).map(TerrainTile::export_heights)
    }

    pub fn export_tile_nav(&self, tx: i32, tz: i32, max_slope: f32) -> Option<NavGroundExport> {
        self.tiles.get(&(tx, tz)).map(|t| t.export_nav_ground(max_slope))
    }

    pub fn tile_render_arrays(
        &self, tx: i32, tz: i32, lod: usize, nbrs: [usize; 4],
    ) -> Option<TerrainRenderArrays> {
        let tile = self.tiles.get(&(tx, tz))?;
        let rules = default_material_rules(self.cfg.height);
        Some(build_tile_render_arrays(tile, lod, nbrs, 2.0, &rules))
    }

    pub fn set_cave_volume(&mut self, vol: Option<CaveVolume>) {
        self.caves = vol;
    }

    pub fn cave_mesh(&self) -> Option<Shape> {
        self.caves.as_ref().map(CaveVolume::mesh_surface_nets)
    }

    fn drain_ready(&mut self) {
        let Some(rx) = self.rx_res.as_ref() else { return };
        while let Ok(res) = rx.try_recv() {
            self.pending.remove(&(res.tx, res.tz));
            if res.gen_epoch == self.epoch {
                let mut tile = res.tile;
                for e in self.edits.iter().skip(res.edit_len) {
                    apply_edit_to_tile(&mut tile, e);
                }
                self.tiles.insert((res.tx, res.tz), tile);
            }
        }
    }

    fn read_cfg(&self, world: &World) -> Option<(Entity, TerrainCfg)> {
        let tbl = world.table(Terrain::NAME).ok()?;
        let &id = tbl.entities().first()?;
        let e = world.entity(id)?;
        let size = match world.get(e, Terrain::NAME, "size") {
            Ok(Value::U32(v)) => (v as usize).clamp(9, 513), _ => 65,
        };
        let height = match world.get(e, Terrain::NAME, "height") {
            Ok(Value::F32(v)) => v.clamp(1.0, 500.0), _ => 32.0,
        };
        let seed = match world.get(e, Terrain::NAME, "seed") {
            Ok(Value::U32(v)) => v, _ => 1,
        };
        let kind = match world.get(e, Terrain::NAME, "kind") {
            Ok(Value::U32(v)) => TerrainKind::from_u32(v), _ => TerrainKind::Hills,
        };
        let cell_size = match world.get(e, Terrain::NAME, "cell_size") {
            Ok(Value::F32(v)) => v.clamp(0.25, 16.0), _ => 1.0,
        };
        let view_dist = match world.get(e, Terrain::NAME, "view_dist") {
            Ok(Value::F32(v)) => v.clamp(32.0, 4096.0), _ => 256.0,
        };
        let caves = matches!(world.get(e, Terrain::NAME, "caves"), Ok(Value::U32(1)));
        Some((e, TerrainCfg { size, height, seed, kind, cell_size, view_dist, caves }))
    }

    fn cam_pos(&self, world: &World) -> Vec2 {
        let Ok(tbl) = world.table(Camera::NAME) else { return Vec2::ZERO };
        let Some(&id) = tbl.entities().first() else { return Vec2::ZERO };
        let Some(e) = world.entity(id) else { return Vec2::ZERO };
        match world.get(e, Place::NAME, "position") {
            Ok(Value::Vec3(p)) => Vec2::new(p.x, p.z),
            _ => Vec2::ZERO,
        }
    }

    fn reset_all(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.tiles.clear();
        self.pending.clear();
        self.edits.clear();
        self.caves = None;
        self.entity = Entity::NONE;
        self.cfg = TerrainCfg::default();
    }
}

impl Drop for TerrainSystem {
    fn drop(&mut self) {
        if let Some(tx) = self.tx_job.take() { let _ = tx.send(WorkerMsg::Stop); }
        if let Some(w) = self.worker.take() { let _ = w.join(); }
    }
}

impl System for TerrainSystem {
    fn name(&self) -> &'static str { "terrain" }

    fn step(&mut self, world: &mut World, _around: &Around) {
        self.drain_ready();
        let Some((ent, cfg)) = self.read_cfg(world) else { return };
        if ent != self.entity || cfg != self.cfg {
            self.entity = ent;
            self.cfg = cfg;
            self.epoch = self.epoch.wrapping_add(1);
            self.tiles.clear();
            self.pending.clear();
            if cfg.caves && self.caves.is_none() {
                let mut cv = CaveVolume::new_solid(Vec3::new(-8.0, -6.0, -8.0), 1.0, [17, 13, 17]);
                cv.carve_capsule(Vec3::new(-6.0, 0.0, 0.0), Vec3::new(6.0, 0.0, 0.0), 3.0);
                self.caves = Some(cv);
            }
        }
        let cam = self.cam_pos(world);
        let span = (cfg.size - 1) as f32 * cfg.cell_size;
        let radius_tiles = ((cfg.view_dist / span).ceil() as i32).clamp(1, 3);
        let cx = (cam.x / span).floor() as i32;
        let cz = (cam.y / span).floor() as i32;
        for dz in -radius_tiles..=radius_tiles {
            for dx in -radius_tiles..=radius_tiles {
                let key = (cx + dx, cz + dz);
                if self.tiles.contains_key(&key) || self.pending.contains(&key) { continue; }
                if let Some(tx) = self.tx_job.as_ref() {
                    let job = TileJob {
                        tx: key.0, tz: key.1, cfg, edits: self.edits.clone(),
                        edit_len: self.edits.len(), gen_epoch: self.epoch,
                    };
                    if tx.send(WorkerMsg::Build(job)).is_ok() {
                        self.pending.insert(key);
                    }
                }
            }
        }
    }

    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        let mut best: Option<RayHit> = None;
        for tile in self.tiles.values() {
            if let Some((dist, normal)) = tile.raycast(ask.from, ask.direction, ask.reach) {
                if best.is_none_or(|b| dist < b.distance) {
                    let point = ask.from + ask.direction.normalize_or(-Vec3::Y) * dist;
                    best = Some(RayHit { entity: self.entity, distance: dist, point, normal });
                }
            }
        }
        best
    }

    fn save(&self) -> Vec<u8> {
        encode_edits(&self.edits)
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        if bytes.is_empty() {
            self.reset_all();
            return Ok(());
        }
        let edits = decode_edits(bytes)?;
        self.epoch = self.epoch.wrapping_add(1);
        self.tiles.clear();
        self.pending.clear();
        self.edits = edits;
        Ok(())
    }
}

fn worker_loop(rx: Receiver<WorkerMsg>, tx: Sender<TileResult>) {
    let pool = Pool::new(2);
    while let Ok(msg) = rx.recv() {
        match msg {
            WorkerMsg::Stop => break,
            WorkerMsg::Build(job) => {
                let mut tile = TerrainTile::generate_kind(
                    job.tx, job.tz, job.cfg.size, job.cfg.cell_size,
                    job.cfg.kind, job.cfg.height, job.cfg.seed, &pool,
                );
                for e in &job.edits {
                    apply_edit_to_tile(&mut tile, e);
                }
                if tx.send(TileResult {
                    tx: job.tx, tz: job.tz, edit_len: job.edit_len,
                    gen_epoch: job.gen_epoch, tile,
                }).is_err() {
                    break;
                }
            }
        }
    }
}

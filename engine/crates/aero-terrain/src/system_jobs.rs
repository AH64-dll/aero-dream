//! Background tile worker pool, edit diffing, and mesh/plant/impostor assembly for `TerrainSystem`.
use crate::edits::{apply_edit_to_tile, bounds, edit_from_earth, TerrainEdit};
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::plants::{
    build_grass_patches, scatter_impostors, scatter_plants_styled, GrassPatch, ImpostorTree,
    PlantInstance,
};
use crate::splat::{looks_for_kind, MAX_MATERIALS};
use crate::system::SolidSquare;
use aero_jobs::Pool;
use aero_math::Vec2;
use aero_render::{GroundKey, GroundMesh, GroundSquare};
use aero_script::components::{Earth, Place, Terrain};
use aero_script::{rows, Component};
use aero_world::World;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};

/// More heights on every side, so that brushes and normals agree with neighbours.
pub(crate) const MARGIN: usize = 4;
const WORKERS: usize = 2;

pub(crate) type EarthRow = (u32, u32, u32, TerrainEdit);

/// Cached tile storing base heights, edited output, splat looks, near plants, grass, and far impostors.
pub(crate) struct Kept {
    pub base_wide: Arc<TerrainTile>,
    pub wide: TerrainTile,
    pub tile: Arc<TerrainTile>,
    pub looks: Vec<[u8; MAX_MATERIALS]>,
    pub plants: Vec<PlantInstance>,
    pub impostors: Vec<ImpostorTree>,
    pub grass: Vec<GrassPatch>,
    pub stamp: u64,
    pub mesh: Arc<GroundMesh>,
}

pub(crate) struct Job {
    pub key: GroundKey,
    pub ground: Terrain,
    pub simple: bool,
    pub edits: Arc<Vec<TerrainEdit>>,
    pub round: u64,
}

pub(crate) struct Done {
    pub key: GroundKey,
    pub round: u64,
    pub kept: Kept,
}

pub(crate) fn spawn_workers() -> (Sender<Job>, Receiver<Done>) {
    let (ask, asked) = channel::<Job>();
    let (answer, answers) = channel();
    let shared_rx = Arc::new(Mutex::new(asked));
    for _ in 0..WORKERS {
        let rx = shared_rx.clone();
        let tx = answer.clone();
        std::thread::spawn(move || {
            let pool = Pool::new(1);
            loop {
                let job = {
                    let Ok(guard) = rx.lock() else { break };
                    guard.recv()
                };
                let Ok(job) = job else { break };
                let kept = make(&job.ground, job.key, &job.edits, job.simple, &pool);
                if tx.send(Done { key: job.key, round: job.round, kept }).is_err() {
                    break;
                }
            }
        });
    }
    (ask, answers)
}

pub(crate) fn cell(ground: &Terrain, level: u32) -> f32 {
    ground.cell_size * (1u32 << level) as f32
}

pub(crate) fn side(ground: &Terrain) -> f32 {
    (ground.size - 1) as f32 * ground.cell_size
}

pub(crate) fn apply_from_base(
    ground: &Terrain,
    base_wide: Arc<TerrainTile>,
    edits: &[TerrainEdit],
    simple: bool,
) -> Kept {
    let mut wide = (*base_wide).clone();
    for e in edits {
        if e.affects_heights() {
            apply_edit_to_tile(&mut wide, e);
        }
    }
    finish(ground, base_wide, wide, edits, simple)
}

/// The heights that a square is going to have, without anything else: what stands there can't wait for a worker.
pub(crate) fn heights_of(ground: &Terrain, key: GroundKey, edits: &[TerrainEdit]) -> SolidSquare {
    let mut wide = based(ground, key, &Pool::new(1));
    for e in edits.iter().filter(|e| e.affects_heights()) {
        apply_edit_to_tile(&mut wide, e);
    }
    let tile = wide.cropped();
    SolidSquare { key, stamp: stamp_of(&tile), tile: Arc::new(tile) }
}

pub(crate) fn based(ground: &Terrain, key: GroundKey, pool: &Pool) -> TerrainTile {
    TerrainTile::generate_kind(
        key.x, key.z, ground.size as usize, cell(ground, key.level),
        MARGIN, TerrainKind::from_u32(ground.kind), ground.height, ground.seed, pool,
    )
}

fn stamp_of(tile: &TerrainTile) -> u64 {
    tile.heights.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3))
}

pub(crate) fn make(
    ground: &Terrain,
    key: GroundKey,
    edits: &[TerrainEdit],
    simple: bool,
    pool: &Pool,
) -> Kept {
    let base_wide = Arc::new(based(ground, key, pool));
    apply_from_base(ground, base_wide, edits, simple)
}

fn finish(
    ground: &Terrain,
    base_wide: Arc<TerrainTile>,
    wide: TerrainTile,
    edits: &[TerrainEdit],
    simple: bool,
) -> Kept {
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
            scatter_plants_styled(&tile, &looks, kind, ground.height, ground.seed, edits, simple),
            build_grass_patches(&tile, &looks, kind, ground.seed, edits),
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let impostors = if simple || matches!(kind, TerrainKind::Flat) || tile.cell_size > 17.0 {
        Vec::new()
    } else if tile.cell_size <= 2.5 {
        // Reuse near tree scatter directly instead of re-evaluating noise/normals a second time.
        plants.iter().filter_map(|p| {
            let sp = p.impostor_species()?;
            let tint = (aero_math::sin(p.position.x * 13.7 + p.position.z * 29.3) * 0.5 + 0.5).clamp(0.0, 1.0);
            Some(ImpostorTree::pack(p.position, sp, p.scale, p.yaw, tint))
        }).collect()
    } else {
        scatter_impostors(&tile, &looks, kind, ground.height, ground.seed, edits)
    };
    let square = GroundSquare {
        corner: tile.world_origin(), cell: tile.cell_size, size, heights: &heights, looks: &looks,
    };
    let mesh = Arc::new(GroundMesh::make(&square).unwrap_or_else(|why| unreachable!("{why}")));
    let stamp = stamp_of(&tile);
    Kept { base_wide, wide, tile, looks, plants, impostors, grass, stamp, mesh }
}

pub(crate) fn hits_box(tile: &TerrainTile, least: Vec2, most: Vec2) -> bool {
    let (corner, span) = (tile.world_origin(), tile.tile_span());
    most.x >= corner.x && most.y >= corner.z && least.x <= corner.x + span && least.y <= corner.z + span
}

pub(crate) fn table_versions(world: &World) -> (u64, u64) {
    let ver = |name: &str| world.table(name).map_or(0, |t| t.version);
    (ver(Earth::NAME), ver(Place::NAME))
}

pub(crate) fn collect_earth_rows(world: &World) -> Vec<EarthRow> {
    let (entities, earths) = rows::<Earth>(world);
    let mut out = Vec::with_capacity(entities.len());
    for (index, earth) in entities.iter().zip(earths) {
        let Some(entity) = world.entity(*index) else { continue };
        let Some(place) = aero_script::placed(world, *index) else { continue };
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

pub(crate) fn next_order(world: &World) -> u32 {
    rows::<Earth>(world).1.iter().map(|e| e.order).max().map_or(1, |m| m.saturating_add(1))
}

pub(crate) fn dirty_boxes(old: &[EarthRow], new: &[EarthRow]) -> (Vec<(Vec2, Vec2)>, Vec<(Vec2, Vec2)>) {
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

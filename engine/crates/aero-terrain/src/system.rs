//! The `terrain` component as a system. Squares near anything that can stand on them are there in the same tick on every
//! run. Those that are only seen are made in the background, with larger cells the further away they are.
use crate::edits::{apply_edit_to_tile, bounds, decode_edits, encode_edits, parse_ground_command, with_heights, GroundCmd, TerrainEdit};
use crate::heightfield::{TerrainKind, TerrainTile};
use crate::splat::{looks, material_name};
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Vec2, Vec3};
use aero_render::{GroundKey, GroundMesh, GroundSquare};
use aero_script::components::{Body, Camera, Place, Terrain, Walker, Water};
use aero_script::{row_of, rows};
use aero_world::{Entity, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

/// More heights on every side, so that brushes and normals agree with the neighbours.
const MARGIN: usize = 4;
/// Metres around bodies, walkers and cameras where the ground is solid. Splinters fly that far.
const SOLID: f32 = 24.0;
/// How often cells may double.
const MOST_LEVELS: u32 = 7;
/// Undone and changed squares beyond this many are made again in the background.
const EDITS: usize = 16_384;

/// Heights for physics.
#[derive(Clone)]
pub struct SolidSquare {
    pub key: GroundKey,
    /// The same for the same heights, on every run.
    pub stamp: u64,
    pub tile: Arc<TerrainTile>,
}

struct Kept {
    /// With its margin.
    wide: TerrainTile,
    /// Without it.
    tile: Arc<TerrainTile>,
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
    /// How many edits it has.
    edits: usize,
    kept: Kept,
}

pub struct TerrainSystem {
    ground: Option<Terrain>,
    pub entity: Entity,
    kept: BTreeMap<GroundKey, Kept>,
    waiting: BTreeSet<GroundKey>,
    edits: Arc<Vec<TerrainEdit>>,
    solid: Vec<GroundKey>,
    seen: Vec<GroundKey>,
    /// What `seen` was chosen for: the place, in quarters of the smallest square.
    seen_from: Option<[i32; 2]>,
    /// Whether `seen` is what should be seen, or something older.
    is_whole: bool,
    /// Goes up when everything has to be made again.
    round: u64,
    ask: Sender<Job>,
    answers: Receiver<Done>,
}

impl Default for TerrainSystem {
    fn default() -> Self {
        let (ask, asked) = channel::<Job>();
        let (answer, answers) = channel();
        // It ends when `ask` does.
        std::thread::spawn(move || {
            let pool = Pool::new(1);
            while let Ok(job) = asked.recv() {
                let kept = make(&job.ground, job.key, &job.edits, &pool);
                if answer.send(Done { key: job.key, round: job.round, edits: job.edits.len(), kept }).is_err() {
                    break;
                }
            }
        });
        TerrainSystem {
            ground: None, entity: Entity::NONE, kept: BTreeMap::new(), waiting: BTreeSet::new(), edits: Default::default(),
            solid: Vec::new(), seen: Vec::new(), seen_from: None, is_whole: false, round: 0, ask, answers,
        }
    }
}

fn cell(ground: &Terrain, level: u32) -> f32 {
    ground.cell_size * (1u32 << level) as f32
}

fn side(ground: &Terrain) -> f32 {
    (ground.size - 1) as f32 * ground.cell_size
}

fn make(ground: &Terrain, key: GroundKey, edits: &[TerrainEdit], pool: &Pool) -> Kept {
    let kind = TerrainKind::from_u32(ground.kind);
    let mut wide = TerrainTile::generate_kind(key.x, key.z, ground.size as usize, cell(ground, key.level), MARGIN, kind, ground.height, ground.seed, pool);
    edits.iter().for_each(|e| { apply_edit_to_tile(&mut wide, e); });
    finish(ground, wide)
}

fn finish(ground: &Terrain, wide: TerrainTile) -> Kept {
    let size = ground.size as usize;
    // One more on every side for the normals.
    let (skip, row) = (MARGIN - 1, size + 2);
    let heights: Vec<f32> = wide.heights.chunks(wide.size).skip(skip).take(row).flat_map(|r| &r[skip..skip + row]).copied().collect();
    let looks = looks(&wide, ground.height);
    let tile = Arc::new(wide.cropped());
    let square = GroundSquare { corner: tile.world_origin(), cell: tile.cell_size, size, heights: &heights, looks: &looks };
    // Its sizes were made to fit just above.
    let mesh = Arc::new(GroundMesh::make(&square).unwrap_or_else(|why| unreachable!("{why}")));
    let stamp = tile.heights.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, v| (h ^ v.to_bits() as u64).wrapping_mul(0x100_0000_01b3));
    Kept { wide, tile, stamp, mesh }
}

fn touches(tile: &TerrainTile, edit: &TerrainEdit) -> bool {
    let (corner, side) = (tile.world_origin(), tile.tile_span());
    let (least, most) = bounds(edit);
    most.x >= corner.x && most.y >= corner.z && least.x <= corner.x + side && least.y <= corner.z + side
}

impl TerrainSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// The squares that things can stand on now.
    pub fn solid(&self) -> impl Iterator<Item = SolidSquare> + '_ {
        self.solid.iter().filter_map(|key| self.kept.get(key).map(|k| SolidSquare { key: *key, stamp: k.stamp, tile: k.tile.clone() }))
    }

    /// The squares to draw. They cover everything within sight once.
    pub fn seen(&self) -> impl Iterator<Item = (GroundKey, Arc<GroundMesh>)> + '_ {
        self.seen.iter().filter_map(|key| self.kept.get(key).map(|k| (*key, k.mesh.clone())))
    }

    pub fn edit_count(&self) -> usize {
        self.edits.len()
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

    /// Changes all squares that there are at once, and those that come later.
    pub fn apply_edit(&mut self, edit: TerrainEdit, pool: &Pool) -> Result<(), String> {
        if self.edits.len() >= EDITS {
            return Err(format!("the ground has {EDITS} changes already"));
        }
        // Roads keep to the ground as it is now, also where no square is there yet.
        let edit = with_heights(edit, |at| self.height(at, pool));
        Arc::make_mut(&mut self.edits).push(edit.clone());
        let Some(ground) = self.ground else { return Ok(()) };
        let mut hit: Vec<&mut Kept> = self.kept.values_mut().filter(|k| touches(&k.wide, &edit)).collect();
        pool.slices(&mut hit, 1, |_, all| {
            for kept in all {
                let mut wide = kept.wide.clone();
                apply_edit_to_tile(&mut wide, &edit);
                **kept = finish(&ground, wide);
            }
        });
        Ok(())
    }

    /// Takes back the last change.
    pub fn undo(&mut self, pool: &Pool) -> bool {
        let Some(last) = Arc::make_mut(&mut self.edits).pop() else { return false };
        // What is on its way has it still.
        self.round += 1;
        self.waiting.clear();
        self.is_whole = false;
        let Some(ground) = self.ground else { return true };
        let edits = self.edits.clone();
        let mut hit: Vec<(&GroundKey, &mut Kept)> = self.kept.iter_mut().filter(|(_, k)| touches(&k.wide, &last)).collect();
        pool.slices(&mut hit, 1, |_, all| {
            for (key, kept) in all {
                **kept = make(&ground, **key, &edits, &Pool::new(1));
            }
        });
        true
    }

    fn key_at(&self, at: Vec2) -> GroundKey {
        let side = self.ground.as_ref().map_or(1.0, side);
        GroundKey { level: 0, x: (at.x / side).floor() as i32, z: (at.y / side).floor() as i32 }
    }

    /// Makes the finest square there if it isn't there.
    fn at(&mut self, at: Vec2, pool: &Pool) -> Option<&Kept> {
        let (ground, key) = (self.ground?, self.key_at(at));
        let edits = &self.edits;
        Some(self.kept.entry(key).or_insert_with(|| make(&ground, key, edits, pool)))
    }

    fn height(&mut self, at: Vec2, pool: &Pool) -> f32 {
        self.at(at, pool).map_or(0.0, |k| k.tile.height_at_world(at.x, at.y))
    }

    /// Height, slope from 0 to 1, and what is there.
    pub fn query_at(&mut self, at: Vec2, pool: &Pool) -> Result<(f32, f32, &'static str), String> {
        let height = self.ground.map_or(1.0, |g| g.height);
        let kept = self.at(at, pool).ok_or("there is no terrain. Give an entity the component 'terrain'")?;
        let tile = &kept.tile;
        let from = tile.world_origin();
        let (x, z) = (at.x - from.x, at.y - from.z);
        let slope = (1.0 - tile.normal_at_local(x, z).y).clamp(0.0, 1.0);
        let near = |v: f32| ((v / tile.cell_size).round() as usize).min(tile.size - 1);
        let parts = looks(&kept.wide, height)[near(z) * tile.size + near(x)];
        let most = (0..parts.len()).max_by_key(|i| (parts[*i], usize::MAX - i)).unwrap_or(0);
        Ok((tile.height_at_local(x, z), slope, material_name(most)))
    }

    fn take(&mut self, done: Done) {
        if done.round != self.round || !self.waiting.remove(&done.key) {
            return;
        }
        let mut kept = done.kept;
        let late: Vec<&TerrainEdit> = self.edits.iter().skip(done.edits).filter(|e| touches(&kept.wide, e)).collect();
        if let (Some(ground), false) = (self.ground, late.is_empty()) {
            late.into_iter().for_each(|e| { apply_edit_to_tile(&mut kept.wide, e); });
            kept = finish(&ground, kept.wide);
        }
        // Physics may have needed it before.
        self.kept.entry(done.key).or_insert(kept);
    }

    /// Where something may stand on the ground: a function of the world alone, so that every run is the same.
    fn choose_solid(&self, world: &World, ground: &Terrain) -> Vec<GroundKey> {
        let side = side(ground);
        let mut out = BTreeSet::new();
        let mut last = None;
        let mut add = |at: Vec3, reach: f32| {
            if !at.is_finite() {
                return;
            }
            let number = |v: f32| (v / side).floor() as i32;
            let area = [number(at.x - reach), number(at.x + reach), number(at.z - reach), number(at.z + reach)];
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

    /// Small squares near the eye and larger ones further away, each place once.
    fn choose_seen(ground: &Terrain, eye: Vec2) -> Vec<GroundKey> {
        let finest = side(ground);
        let top = (0..MOST_LEVELS).find(|l| finest * (1u32 << l) as f32 >= ground.view_dist).unwrap_or(MOST_LEVELS);
        let far = |key: &GroundKey| {
            let size = finest * (1u32 << key.level) as f32;
            let off = |at: f32, n: i32| ((at - (n as f32 + 0.5) * size).abs() - size * 0.5).max(0.0);
            Vec2::new(off(eye.x, key.x), off(eye.y, key.z)).length()
        };
        let mut out = Vec::new();
        let size = finest * (1u32 << top) as f32;
        let [x, z] = [eye.x, eye.y].map(|v| (v / size).floor() as i32);
        let mut open: Vec<GroundKey> = (-1..=1).flat_map(|i| (-1..=1).map(move |j| GroundKey { level: top, x: x + i, z: z + j })).collect();
        while let Some(key) = open.pop() {
            let distance = far(&key);
            if distance > ground.view_dist {
                continue;
            }
            if key.level == 0 || distance > finest * (1u32 << key.level) as f32 * 0.9 {
                out.push(key);
            } else {
                open.extend([[0, 0], [1, 0], [0, 1], [1, 1]].map(|[i, j]| GroundKey { level: key.level - 1, x: key.x * 2 + i, z: key.z * 2 + j }));
            }
        }
        out.sort_unstable();
        out
    }

    /// What the world says about the ground now.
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
        self.round += 1;
    }
}

impl System for TerrainSystem {
    fn name(&self) -> &'static str {
        "terrain"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let Some(ground) = self.read(world) else { return };
        while let Ok(done) = self.answers.try_recv() {
            self.take(done);
        }

        self.solid = self.choose_solid(world, &ground);
        let mut missing: Vec<GroundKey> = self.solid.iter().filter(|k| !self.kept.contains_key(k)).copied().collect();
        let camera = rows::<Camera>(world).0.iter().filter_map(|i| Some((row_of::<Camera>(world, *i)?.rank, row_of::<Place>(world, *i)?.position)));
        // The first of the highest rank, as the picture has it.
        let eye = camera.fold(None, |best: Option<(i32, Vec3)>, c| if best.is_some_and(|b| b.0 >= c.0) { best } else { Some(c) });
        let eye = eye.map_or(Vec2::ZERO, |(_, p)| Vec2::new(p.x, p.z));
        let quarter = side(&ground) * 0.25;
        let from = [(eye.x / quarter).floor() as i32, (eye.y / quarter).floor() as i32];
        let mut wanted = Vec::new();
        if self.seen_from != Some(from) || !self.is_whole {
            let middle = Vec2::new((from[0] as f32 + 0.5) * quarter, (from[1] as f32 + 0.5) * quarter);
            wanted = Self::choose_seen(&ground, middle);
            if self.seen.is_empty() {
                // Nothing is there yet that could be shown meanwhile.
                missing.extend(wanted.iter().filter(|k| !self.kept.contains_key(k)));
                missing.sort_unstable();
                missing.dedup();
            }
            self.seen_from = Some(from);
        }
        let mut made: Vec<(GroundKey, Option<Kept>)> = missing.into_iter().map(|k| (k, None)).collect();
        let edits = &self.edits;
        around.pool.slices(&mut made, 1, |_, all| all.iter_mut().for_each(|(key, to)| *to = Some(make(&ground, *key, edits, &Pool::new(1)))));
        self.kept.extend(made.into_iter().filter_map(|(k, m)| Some((k, m?))));

        if !wanted.is_empty() {
            self.is_whole = true;
            for key in &wanted {
                if self.kept.contains_key(key) {
                    continue;
                }
                self.is_whole = false;
                if self.waiting.insert(*key) {
                    let _ = self.ask.send(Job { key: *key, ground, edits: self.edits.clone(), round: self.round });
                }
            }
            if self.is_whole {
                self.seen = wanted;
                self.waiting.clear();
                let used: BTreeSet<GroundKey> = self.seen.iter().chain(&self.solid).copied().collect();
                // Some that are not needed now are soon needed again.
                if self.kept.len() > used.len() * 2 {
                    self.kept.retain(|k, _| used.contains(k));
                }
            }
        }
    }

    fn save(&self) -> Vec<u8> {
        encode_edits(&self.edits)
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        let edits = decode_edits(bytes)?;
        self.clear();
        self.ground = None;
        self.edits = Arc::new(edits);
        Ok(())
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], pool: &Pool) -> Option<Result<Said, String>> {
        if verb != "ground" {
            return None;
        }
        // The first tick may still have to come.
        self.read(world);
        let changes = |n: usize| if n == 1 { "1 change".to_string() } else { format!("{n} changes") };
        Some(parse_ground_command(args).and_then(|command| match command {
            GroundCmd::Edit(edit) if self.ground.is_some() => {
                self.apply_edit(edit, pool)?;
                Ok(format!("done, the ground has {}", changes(self.edits.len())))
            }
            GroundCmd::Undo if self.undo(pool) => Ok(format!("undone, the ground has {}", changes(self.edits.len()))),
            GroundCmd::Undo => Err("nothing to undo".into()),
            GroundCmd::At(at) => self.query_at(at, pool).map(|(h, slope, look)| format!("height {h:.2}, slope {slope:.2}, {look}")),
            GroundCmd::Edit(_) => Err("there is no terrain. Give an entity the component 'terrain'".into()),
        }).map(Said::Words))
    }
}

//! Bodies in 3D and 2D, and creatures that find their way and notice others.
use crate::broken_looks::{broken_name, Ahead};
use crate::ground::Floor;
use aero_game::{Around, System};
use aero_jobs::Pool;
use aero_math::{sin_cos, Aabb, Quat, Vec3, PI, TAU};
use aero_mech::{
    GroundSquare, Mechanics, MeshData, MeshSource, SolidKind, SolidNear, StillNow, StillSolids,
};
use aero_mech2d::{is_flat_world, Mechanics2D};
use aero_minds::{Minds, NavGeometry};
use aero_render::{Felled, GroundMesh, Library, Log, Shape, ShowBoom, Solid, WaterGridRef};
use aero_script::abi::{RayAsk, RayHit};
use aero_script::{row_of, rows, Body, Controls, Effect, Model, Mover, Place, Smoke, Terrain, Walker};
use aero_terrain::{apply_edit_to_tile, SolidSquare, TerrainEdit, TerrainKind, TerrainTile};
use aero_world::{Entity, World};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

type Result<T> = crate::Result<T>;


/// What creatures walk on and around, as physics has it in this tick.
struct WaysNow<'a> {
    still: StillNow<'a>,
    ways: &'a Ways,
    squares: &'a [SolidSquare],
    terrain: Option<Terrain>,
    edits: &'a [TerrainEdit],
}

/// What creatures were told last, to tell them only what changed. A loaded game goes on with the same.
#[derive(Default)]
struct Ways {
    /// Somebody looks for ways at all.
    is_on: bool,
    is_new: bool,
    still: StillSolids,
    changed: Vec<Aabb>,
    /// The form of the land and each edit of it as numbers, with the place that the edit changes.
    land: u64,
    edits: Vec<(u64, Aabb)>,
    /// From what `edits` was made.
    from: Arc<Vec<TerrainEdit>>,
    /// Land that is out of reach of physics.
    far: Mutex<BTreeMap<(i32, i32), Arc<TerrainTile>>>,
}

/// After what the mechanics saved.
const WAYS_MARK: &[u8; 8] = b"WAYS0001";

impl Ways {
    fn look(&mut self, mechanics: &Mechanics, world: &World, floor: &crate::ground::Solid, mut changed: Vec<Aabb>) {
        let is_on = ["goal", "mind", "eyes", "ears", "nav_door", "nav_jump"].iter().any(|n| world.table(n).is_ok_and(|t| !t.is_empty()));
        self.is_new = is_on && !self.is_on;
        self.is_on = is_on;
        self.changed.clear();
        if !is_on {
            return;
        }
        changed.extend(self.still.look(mechanics, world));
        let land = floor.terrain.map_or(0, |t| hash(&format!("{:?}", (t.kind, t.size, t.cell_size, t.height, t.seed))));
        let is_other = land != self.land;
        self.is_new |= is_other;
        self.land = land;
        if !Arc::ptr_eq(&floor.edits, &self.from) {
            self.from = floor.edits.clone();
            let edits: Vec<(u64, Aabb)> = floor.edits.iter().filter(|e| e.affects_heights()).map(|e| {
                let (least, most) = aero_terrain::edits::bounds(e);
                (hash(&format!("{e:?}")), Aabb { min: Vec3::new(least.x, -1e5, least.y), max: Vec3::new(most.x, 1e5, most.y) })
            }).collect();
            for i in 0..edits.len().max(self.edits.len()) {
                let (old, new) = (self.edits.get(i), edits.get(i));
                if old.map(|e| e.0) != new.map(|e| e.0) {
                    changed.extend([old, new].into_iter().flatten().map(|e| e.1));
                }
            }
            self.edits = edits;
            self.far.get_mut().unwrap_or_else(|e| e.into_inner()).clear();
        }
        let far = self.far.get_mut().unwrap_or_else(|e| e.into_inner());
        if is_other || far.len() > 64 {
            far.clear();
        }
        self.changed = changed;
    }

    fn save(&self, to: &mut Vec<u8>) {
        let from = to.len();
        to.push(self.is_on as u8);
        to.extend(self.land.to_le_bytes());
        for (hash, bounds) in &self.edits {
            to.extend(hash.to_le_bytes());
            for v in [bounds.min.x, bounds.min.z, bounds.max.x, bounds.max.z] {
                to.extend(v.to_le_bytes());
            }
        }
        to.extend(((to.len() - from) as u32).to_le_bytes());
        to.extend(WAYS_MARK);
    }

    /// Takes its part off the end. Games saved by older engines have none, and there everything is new.
    fn load<'a>(&mut self, bytes: &'a [u8]) -> &'a [u8] {
        *self = Ways::default();
        let Some(rest) = bytes.strip_suffix(WAYS_MARK) else { return bytes };
        let Some((rest, len)) = rest.split_last_chunk::<4>() else { return bytes };
        let Some(at) = rest.len().checked_sub(u32::from_le_bytes(*len) as usize) else { return bytes };
        let (rest, own) = rest.split_at(at);
        let Some(([is_on, land @ ..], edits)) = own.split_first_chunk::<9>() else { return bytes };
        self.is_on = *is_on != 0;
        self.land = u64::from_le_bytes(*land);
        self.edits = edits.chunks_exact(24).map(|c| {
            let v = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
            let hash = u64::from_le_bytes([c[0], c[1], c[2], c[3], c[4], c[5], c[6], c[7]]);
            (hash, Aabb { min: Vec3::new(v(8), -1e5, v(12)), max: Vec3::new(v(16), 1e5, v(20)) })
        }).collect();
        rest
    }
}

fn hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

impl WaysNow<'_> {
    fn sample_ground(&self, x: f32, z: f32) -> Option<f32> {
        for sq in self.squares {
            let o = sq.tile.world_origin();
            let sp = sq.tile.tile_span();
            if x >= o.x && x <= o.x + sp && z >= o.z && z <= o.z + sp {
                return Some(sq.tile.height_at_world(x, z));
            }
        }
        let t = self.terrain?;
        let size = GroundMesh::fitting(t.size as usize);
        let side = (size.saturating_sub(1)) as f32 * t.cell_size;
        if side <= 0.0 || !side.is_finite() {
            return None;
        }
        let (tx, tz) = ((x / side).floor() as i32, (z / side).floor() as i32);
        let tile = {
            let mut cache = self.ways.far.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(cached) = cache.get(&(tx, tz)) {
                cached.clone()
            } else {
                let mut wide = TerrainTile::generate_kind(
                    tx, tz, size, t.cell_size, 4,
                    TerrainKind::from_u32(t.kind), t.height, t.seed, &Pool::new(1),
                );
                for edit in self.edits.iter() {
                    apply_edit_to_tile(&mut wide, edit);
                }
                let tile = Arc::new(wide.cropped());
                cache.insert((tx, tz), tile.clone());
                tile
            }
        };
        Some(tile.height_at_world(x, z))
    }

    fn write_ground(&self, tb: Aabb, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
        if self.squares.is_empty() && self.terrain.is_none() {
            return;
        }
        let step = self.terrain.map_or(1.0, |t| t.cell_size.clamp(0.5, 2.0));
        let x0 = (tb.min.x / step).floor() as i32;
        let x1 = (tb.max.x / step).ceil() as i32;
        let z0 = (tb.min.z / step).floor() as i32;
        let z1 = (tb.max.z / step).ceil() as i32;
        let cols = (x1 - x0 + 1).max(0) as usize;
        let rows_n = (z1 - z0 + 1).max(0) as usize;
        if cols < 2 || rows_n < 2 || cols * rows_n > 16_384 {
            return;
        }
        let mut grid = Vec::with_capacity(cols * rows_n);
        let mut any = false;
        for iz in z0..=z1 {
            let z = iz as f32 * step;
            for ix in x0..=x1 {
                let x = ix as f32 * step;
                let y = self.sample_ground(x, z);
                any |= y.is_some();
                grid.push(y);
            }
        }
        if !any {
            return;
        }
        for iz in 0..rows_n - 1 {
            let z = (z0 + iz as i32) as f32 * step;
            for ix in 0..cols - 1 {
                let x = (x0 + ix as i32) as f32 * step;
                let (Some(y00), Some(y10), Some(y01), Some(y11)) = (
                    grid[iz * cols + ix],
                    grid[iz * cols + ix + 1],
                    grid[(iz + 1) * cols + ix],
                    grid[(iz + 1) * cols + ix + 1],
                ) else {
                    continue;
                };
                let p00 = Vec3::new(x, y00, z);
                let p10 = Vec3::new(x + step, y10, z);
                let p01 = Vec3::new(x, y01, z + step);
                let p11 = Vec3::new(x + step, y11, z + step);
                let base = verts.len() as u32;
                verts.extend_from_slice(&[p00, p01, p10, p11]);
                indices.extend_from_slice(&[base, base + 1, base + 2, base + 2, base + 1, base + 3]);
                areas.push(0);
                areas.push(0);
            }
        }
    }
}

impl NavGeometry for WaysNow<'_> {
    fn dirty_bounds(&self) -> &[Aabb] {
        &self.ways.changed
    }

    fn is_new(&self) -> bool {
        self.ways.is_new
    }

    fn replaces_bodies(&self) -> bool {
        true
    }

    fn write_triangles(&self, tb: Aabb, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
        self.write_ground(tb, verts, indices, areas);
        for s in &self.still.within(&tb) {
            push_solid_tris(s, verts, indices, areas);
        }
    }
}

fn push_tri(a: Vec3, b: Vec3, c: Vec3, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
    let base = verts.len() as u32;
    verts.extend_from_slice(&[a, b, c]);
    indices.extend_from_slice(&[base, base + 1, base + 2]);
    areas.push(0);
}

fn push_quad(a: Vec3, b: Vec3, c: Vec3, d: Vec3, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
    let base = verts.len() as u32;
    verts.extend_from_slice(&[a, b, c, d]);
    indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    areas.push(0);
    areas.push(0);
}

fn push_solid_tris(s: &SolidNear, verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>) {
    match s.kind {
        SolidKind::Triangle => push_tri(s.at, s.half, s.velocity, verts, indices, areas),
        SolidKind::Box => {
            let h = s.half;
            let pts = [
                Vec3::new(-h.x, -h.y, -h.z), Vec3::new(h.x, -h.y, -h.z),
                Vec3::new(h.x, -h.y, h.z), Vec3::new(-h.x, -h.y, h.z),
                Vec3::new(-h.x, h.y, -h.z), Vec3::new(h.x, h.y, -h.z),
                Vec3::new(h.x, h.y, h.z), Vec3::new(-h.x, h.y, h.z),
            ];
            let base = verts.len() as u32;
            for p in pts {
                verts.push(s.at + s.turn * p);
            }
            for t in [
                [4, 7, 6], [4, 6, 5], [0, 1, 2], [0, 2, 3],
                [0, 4, 5], [0, 5, 1], [2, 6, 7], [2, 7, 3],
                [1, 5, 6], [1, 6, 2], [3, 7, 4], [3, 4, 0],
            ] {
                indices.extend_from_slice(&[base + t[0], base + t[1], base + t[2]]);
                areas.push(0);
            }
            // Floors inside keep walkers out: closer to each other than a walker is tall, but never very many.
            let apart = (h.y / 100.0).max(0.5);
            for i in 1..((h.y * 2.0 - 0.1) / apart).ceil().max(1.0) as u32 {
                let y = -h.y + i as f32 * apart;
                let a = s.at + s.turn * Vec3::new(-h.x, y, -h.z);
                let b = s.at + s.turn * Vec3::new(-h.x, y, h.z);
                let c = s.at + s.turn * Vec3::new(h.x, y, h.z);
                let d = s.at + s.turn * Vec3::new(h.x, y, -h.z);
                push_quad(a, b, c, d, verts, indices, areas);
            }
        }
        SolidKind::Cylinder | SolidKind::Capsule => {
            let (r, hh) = (s.half.x, if s.kind == SolidKind::Capsule { (s.half.y - s.half.x).max(0.0) } else { s.half.y });
            const SEG: usize = 10;
            let mut rb = [Vec3::ZERO; SEG];
            let mut rt = [Vec3::ZERO; SEG];
            for i in 0..SEG {
                let (sn, cs) = sin_cos(i as f32 * (TAU / SEG as f32));
                rb[i] = s.at + s.turn * Vec3::new(cs * r, -hh, sn * r);
                rt[i] = s.at + s.turn * Vec3::new(cs * r, hh, sn * r);
            }
            let bc = s.at + s.turn * Vec3::new(0.0, -hh, 0.0);
            let tc = s.at + s.turn * Vec3::new(0.0, hh, 0.0);
            for i in 0..SEG {
                let j = (i + 1) % SEG;
                push_tri(tc, rt[j], rt[i], verts, indices, areas);
                push_tri(bc, rb[i], rb[j], verts, indices, areas);
                push_quad(rb[i], rt[i], rt[j], rb[j], verts, indices, areas);
            }
        }
        SolidKind::Sphere => {
            let r = s.half.x;
            const SL: usize = 8;
            const ST: usize = 4;
            for st in 0..ST {
                let p0 = -PI * 0.5 + st as f32 * (PI / ST as f32);
                let p1 = -PI * 0.5 + (st + 1) as f32 * (PI / ST as f32);
                let (y0, r0) = (sin_cos(p0).0 * r, sin_cos(p0).1 * r);
                let (y1, r1) = (sin_cos(p1).0 * r, sin_cos(p1).1 * r);
                for sl in 0..SL {
                    let (s0, c0) = sin_cos(sl as f32 * (TAU / SL as f32));
                    let (s1, c1) = sin_cos((sl + 1) as f32 * (TAU / SL as f32));
                    let a = s.at + Vec3::new(c0 * r0, y0, s0 * r0);
                    let b = s.at + Vec3::new(c1 * r0, y0, s1 * r0);
                    let c = s.at + Vec3::new(c1 * r1, y1, s1 * r1);
                    let d = s.at + Vec3::new(c0 * r1, y1, s0 * r1);
                    if st == 0 {
                        push_tri(a, c, d, verts, indices, areas);
                    } else if st + 1 == ST {
                        push_tri(a, b, d, verts, indices, areas);
                    } else {
                        push_quad(a, b, c, d, verts, indices, areas);
                    }
                }
            }
        }
    }
}

/// The triangles that things look like, for bodies that take their shape from them.
struct Shapes {
    library: Library,
    /// Of files, and of people, whom animation makes.
    known: BTreeMap<String, Known>,
    used: std::rc::Rc<std::cell::RefCell<BTreeMap<String, u32>>>,
    made: crate::early::Made,
}

enum Known {
    None,
    File(Arc<aero_render::Loaded>),
    Person(Box<(Aabb, Shape)>),
}

impl MeshSource for Shapes {
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>> {
        let version = self.note(name);
        if matches!(self.known.get(name), Some(Known::File(m)) if m.version != version) || matches!(self.known.get(name), Some(Known::None) if version > 0) {
            self.known.remove(name);
        }
        let kept = self.known.entry(name.into()).or_insert_with(|| {
            // People and animals are made by who moves them, later in the tick.
            if aero_shape::people::is_body_shape(name) {
                return crate::anim_rig::body_to_shape(name, 2).map_or(Known::None, |s| Known::Person(Box::new((Aabb::of(&s.positions), s))));
            }
            // The renderer tells about files that don't work.
            self.library.rest(name).map_or(Known::None, Known::File)
        });
        match kept {
            Known::None => None,
            Known::File(model) => Some(crate::early::data(model.rest())),
            Known::Person(all) => Some(crate::early::data(all)),
        }
    }

    fn ready(&mut self, name: &str, fit: &aero_mech::Fit) -> Option<aero_mech::SolidShape> {
        let version = self.note(name);
        self.made.take(name, fit, version)
    }
}

impl Shapes {
    /// The version of a file, now that something is made of it.
    fn note(&self, name: &str) -> u32 {
        if aero_shape::people::is_body_shape(name) {
            return 0;
        }
        let _ = self.library.rest(name);
        let version = self.library.version(name);
        self.used.borrow_mut().insert(name.into(), version);
        version
    }
}

/// Works in worlds with depth.
pub(crate) struct Physics {
    mechanics: Mechanics,
    is_on: bool,
    library: Library,
    floor: Floor,
    ways: Ways,
    hits: aero_game::Hits,
    impacts: crate::interface::SharedImpacts,
    ruins: crate::ruins::Ruins,
    ahead: Ahead,
    last_rubble_ver: u64,
    last_rubble_awake: bool,
    /// How many patterns there were, and which was the last one.
    last_patterns: (usize, usize),
    last_had_ragdolls: bool,
    /// Where the bones are of each kind of person that fell.
    builds: crate::anim_rig::AllLimbs,
    last_felled_ver: u64,
    felled_quiet: u32,
    pending_props: Vec<crate::soft::PendingProp>,
    early: crate::early::Early,
    /// How many changes of models the bodies know, and which version of each file they were made from, if not the first.
    seen_changes: u32,
    newer: crate::early::Newer,
    figures: Figures,
    hands_over: bool,
    habits: crate::habits::Habits,
}

/// How the figures of animation are right now, for physics, in case they fall.
pub(crate) type Figures = std::rc::Rc<std::cell::RefCell<BTreeMap<u32, aero_mech::FigureNow>>>;

/// Bodies that something else moves and that hang on a joint of a figure, such as a sword in a hand, or on something that
/// does.
fn held(world: &World) -> Vec<(Entity, Vec3, Quat, Vec3)> {
    let (entities, bodies) = rows::<Body>(world);
    let on_joint = |(index, body): (&u32, &Body)| {
        let place = row_of::<Place>(world, *index).filter(|p| body.kind == 1 && p.parent != Entity::NONE && aero_script::hangs_on_joint(world, p))?;
        let entity = world.entity(*index)?;
        let at = aero_script::in_world(world, place);
        Some((entity, at.position, at.rotation, place.scale))
    };
    entities.iter().zip(bodies).filter_map(on_joint).collect()
}

impl Physics {
    pub fn new(library: Library, floor: Floor, hits: aero_game::Hits, impacts: crate::interface::SharedImpacts) -> Physics {
        let mut out = Physics {
            mechanics: Mechanics::new(),
            is_on: false,
            library,
            floor,
            ways: Ways::default(),
            hits,
            impacts,
            ruins: crate::ruins::Ruins::default(),
            ahead: Ahead::default(),
            last_rubble_ver: u64::MAX,
            last_rubble_awake: false,
            last_patterns: (0, 0),
            last_had_ragdolls: false,
            builds: Default::default(),
            last_felled_ver: u64::MAX,
            felled_quiet: 0,
            pending_props: Vec::new(),
            early: crate::early::Early::new(Default::default()),
            seen_changes: 0,
            newer: Default::default(),
            figures: Figures::default(),
            hands_over: false,
            habits: Default::default(),
        };
        out.clear();
        out
    }

    /// Whoever falls does so out of its pose, and gets up from how it lies.
    pub fn with_figures(mut self, figures: Figures) -> Physics {
        (self.figures, self.hands_over) = (figures, true);
        self
    }

    /// Begins early with what will be needed soon.
    pub fn hearing(mut self, coming: aero_groups::Coming) -> Physics {
        self.early.coming = coming;
        self
    }

    /// Bodies follow the files of their models. `is_old`: the bodies are from before, so all that ever changed counts.
    fn renew_models(&mut self, world: &World, is_old: bool) {
        let changed = self.newer.look(&self.library, is_old);
        if !changed.is_empty() {
            self.mechanics.forget_models(world, &|name| changed.contains(name));
        }
    }

    /// Those who begin to get up in this tick.
    pub fn fallen(&self) -> &[aero_mech::Fallen] {
        self.mechanics.fallen()
    }

    fn clear(&mut self) {
        self.early.clear();
        let shapes = Shapes { library: self.library.clone(), known: BTreeMap::new(), used: self.newer.used.clone(), made: self.early.made.clone() };
        self.mechanics = Mechanics::with_meshes(Box::new(shapes));
        self.show_felled(false);
        self.library.set_broken(std::iter::empty(), false);
        self.library.set_ragdolls(std::iter::empty(), false);
        self.library.air(|air| air.clear());
        self.library.water(|water| water.clear());
        self.library.soft(|soft| soft.clear());
        self.pending_props.clear();
        self.ruins.clear(&self.library);
        self.ways = Ways::default();
        self.last_rubble_ver = u64::MAX;
        self.last_rubble_awake = false;
        self.last_patterns = (0, 0);
        self.last_had_ragdolls = false;
    }

    /// Hands what is broken to the renderer (zero allocations when nothing changed or moved).
    fn show_broken(&mut self, world: &World, pool: Option<&Pool>, follows: bool) {
        let patterns = self.mechanics.patterns();
        let last = (patterns.len(), patterns.last().map_or(0, |p| std::sync::Arc::as_ptr(p) as usize));
        if last != self.last_patterns {
            self.ahead.ask(patterns, &self.library);
            self.last_patterns = last;
        }
        self.ahead.take(&self.library);
        let ver = self.mechanics.rubble_version();
        let awake = self.mechanics.has_awake_rubble();
        if ver == self.last_rubble_ver && !self.last_rubble_awake && !awake && !self.ruins.is_busy() {
            return;
        }
        let rubble = self.mechanics.rubble();
        let dust = self.ruins.look(world, &self.mechanics, &self.library, &rubble, !follows);
        let mut blows = self.impacts.borrow_mut();
        let room = 18usize.saturating_sub(blows.dust.len());
        blows.dust.extend(dust.into_iter().take(room));
        self.ahead.need(rubble.iter().map(|r| r.pattern), &self.library, pool);
        let ruins = &self.ruins;
        self.library.set_broken(rubble.into_iter().map(|mut r| {
            r.cells.extend(ruins.heaps(r.entity));
            (r.entity, broken_name(r.pattern), r.cells)
        }), follows);
        self.last_rubble_ver = ver;
        self.last_rubble_awake = awake;
    }

    /// Hands trees that were felled to the renderer. While nothing moves for three ticks there is nothing to tell.
    fn show_felled(&mut self, follows: bool) {
        let version = self.mechanics.felled_trees_version();
        self.felled_quiet = if follows && version == self.last_felled_ver { self.felled_quiet + 1 } else { 0 };
        self.last_felled_ver = version;
        if self.felled_quiet > 3 {
            return;
        }
        let views = self.mechanics.felled_tree_views();
        self.library.plants(|plan| {
            let old: BTreeMap<[u32; 3], Felled> = std::mem::take(&mut plan.felled).into_iter().map(|f| (f.stood.to_array().map(f32::to_bits), f)).collect();
            plan.felled = views.into_iter().map(|v| {
                let known = old.get(&v.standing_pos.to_array().map(f32::to_bits)).filter(|o| follows && o.is_broken == v.broken);
                let parts = v.parts.iter().enumerate().map(|(i, &(at, turn, radius, half))| {
                    let now = (at, turn);
                    let past = known.and_then(|k| k.parts.get(i)).map_or((now, now), |l| (l.now, l.before));
                    Log { now, before: past.0, earlier: past.1, radius, half }
                });
                Felled { stood: v.standing_pos, is_broken: v.broken, parts: parts.collect() }
            }).collect();
        });
    }

    /// Hands active and standing-up ragdoll bone poses to the renderer.
    fn show_ragdolls(&mut self, world: &World, follows: bool) {
        let mut views = self.mechanics.ragdoll_views().peekable();
        if views.peek().is_none() {
            if self.last_had_ragdolls {
                self.library.set_ragdolls(std::iter::empty(), false);
                self.last_had_ragdolls = false;
            }
            return;
        }
        self.last_had_ragdolls = true;
        let builds = &mut self.builds;
        self.library.set_ragdolls(
            views.map(|(entity, poses)| {
                let shape = row_of::<Model>(world, entity.index).map_or("", |m| world.texts.get(m.shape));
                let limbs = aero_shape::people::is_body_shape(shape).then(|| builds.get(shape)).filter(|l| l.bodies.len() == poses.len());
                let bones: Vec<(Quat, Vec3)> = match limbs {
                    Some(limbs) => limbs.bones_of(poses),
                    None => poses.iter().map(|&(p, q)| (q, p)).collect(),
                };
                (entity, bones)
            }),
            follows,
        );
    }

    /// Calls `f` with what creatures walk on. Nothing in flat worlds.
    fn with_ways(&self, f: impl FnOnce(Option<&dyn NavGeometry>)) {
        if !self.is_on || !self.ways.is_on {
            return f(None);
        }
        let floor = self.floor.borrow();
        f(Some(&WaysNow { still: self.ways.still.now(&self.mechanics), ways: &self.ways, squares: &floor.squares, terrain: floor.terrain, edits: &floor.edits }));
    }

    /// Tells the smoke what happened in this tick. Without physics it flows too, but through everything.
    fn show_air(&self, world: &World, dt: f32) {
        let (entities, all) = rows::<Smoke>(world);
        let smokes: Vec<_> = entities.iter().zip(all).filter_map(|(i, s)| Some((world.entity(*i)?, *s, aero_script::placed(world, *i)?.position))).collect();
        let booms: &[_] = if self.is_on { &self.mechanics.booms } else { &[] };
        let (entities, all) = rows::<Effect>(world);
        let shows: Vec<_> = entities.iter().zip(all).filter(|(_, e)| e.on != 0 && world.texts.get(e.kind) == "explosion").filter_map(|(i, e)| {
            Some(ShowBoom { entity: world.entity(*i)?, burst: e.burst, at: aero_script::placed(world, *i)?.position, size: e.size })
        }).collect();
        let less = 1.0 - aero_script::own::<aero_script::Look>(world).map_or(1.0, |l| l.dust);
        self.library.air(|air| air.less = less);
        self.library.air(|air| air.tick(&smokes, &shows, world.tick as f64 * dt as f64, booms.iter().copied(), |bounds| {
            if !self.is_on {
                return Default::default();
            }
            let (still, moving) = self.mechanics.solids_near(bounds);
            (still.iter().map(solid).collect(), moving.iter().map(solid).collect())
        }));
    }

    /// Hands simulated water surfaces and splashes to the renderer.
    fn show_water(&self, world: &World, dt: f32, with_splashes: bool) {
        let now = world.tick as f64 * dt as f64;
        if !self.is_on {
            self.library.water(|water| water.clear());
            return;
        }
        let splashes = if with_splashes { &self.mechanics.splashes[..] } else { &[] };
        self.library.water(|water| {
            water.tick(
                self.mechanics.waters().map(|v| WaterGridRef {
                    entity: v.entity,
                    corner: v.grid.corner,
                    cell: v.grid.cell,
                    size: v.grid.size,
                    ground: &v.grid.ground,
                    depth: &v.grid.depth,
                    along_x: &v.grid.along_x,
                    along_z: &v.grid.along_z,
                    rise: &v.grid.rise,
                    foam: &v.grid.foam,
                    wet: &v.grid.wet,
                    flying: v.grid.flying.iter().map(|d| [d.at.x, d.at.y, d.at.z, d.speed.x, d.speed.y, d.speed.z, d.volume, d.age]).collect(),
                    edge: v.grid.edge(),
                    is_still: v.grid.is_still,
                    sim_time: v.time,
                }),
                splashes.iter().map(|s| (s.at, s.size, s.speed)),
                now,
            );
        });
    }
}

fn solid(s: &SolidNear) -> Solid {
    let kind = match s.kind {
        SolidKind::Box => 0,
        SolidKind::Sphere => 1,
        SolidKind::Capsule => 2,
        SolidKind::Cylinder => 3,
        SolidKind::Triangle => 4,
    };
    Solid { turn: s.turn, at: s.at, kind, half: s.half, pad: 0.0, velocity: s.velocity, pad2: 0.0, spin: s.spin, pad3: 0.0 }
}

impl System for Physics {
    fn name(&self) -> &'static str {
        "physics"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.is_on = !is_flat_world(world);
        self.early.look(&self.library);
        if self.seen_changes != self.library.changes() {
            self.seen_changes = self.library.changes();
            self.renew_models(world, false);
        }
        if self.is_on {
            self.habits.watch(world);
            let floor = self.floor.borrow();
            self.mechanics.set_ground(floor.entity, floor.squares.iter().map(|s| GroundSquare {
                key: [s.key.x, s.key.z],
                stamp: s.stamp,
                corner: s.tile.world_origin(),
                cell: s.tile.cell_size,
                size: s.tile.size,
                heights: &s.tile.heights,
            }));
            self.mechanics.set_ground_props(floor.entity, floor.plants.iter().map(|(key, stamp, all)| (*key, *stamp, &all[..])));
            drop(floor);
            self.mechanics.set_held(held(world).into_iter());
            if !self.pending_props.is_empty() {
                crate::soft::flush_spawns(&mut self.pending_props, world, &mut self.mechanics);
            }
            std::mem::swap(&mut self.mechanics.figures_now, &mut self.figures.borrow_mut());
            self.mechanics.hands_over = self.hands_over;
            self.mechanics.build_of = Some(crate::anim_rig::build_of);
            self.mechanics.step(world, around.pool, around.dt);
            crate::hits::list(&mut self.hits.borrow_mut(), &self.mechanics, self.floor.borrow().entity, world);
            self.show_felled(true);
            self.show_broken(world, Some(around.pool), true);
            self.show_ragdolls(world, true);
            crate::soft::push(&self.mechanics, world, &self.library, true);
        }
        let changed = self.mechanics.take_nav_dirty();
        if self.is_on {
            self.ways.look(&self.mechanics, world, &self.floor.borrow(), changed);
        }
        self.show_air(world, around.dt);
        self.show_water(world, around.dt, true);
    }

    fn save(&self) -> Vec<u8> {
        let mut all = Vec::new();
        self.save_to(&mut all);
        all
    }

    fn save_to(&self, to: &mut Vec<u8>) {
        self.mechanics.save_to(to);
        self.ways.save(to);
        crate::soft::save_pending(&self.pending_props, to);
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.clear();
            return Ok(());
        }
        self.is_on = !is_flat_world(world);
        let bytes = crate::soft::load_pending(&mut self.pending_props, bytes);
        let bytes = self.ways.load(bytes);
        self.mechanics.load(world, bytes)?;
        self.renew_models(world, true);
        if self.ways.is_on {
            self.ways.still.look(&self.mechanics, world);
        }
        self.last_rubble_ver = u64::MAX;
        self.last_rubble_awake = false;
        self.last_patterns = (0, 0);
        self.last_had_ragdolls = false;
        self.show_felled(false);
        self.show_broken(world, None, false);
        self.show_ragdolls(world, false);
        self.library.air(|air| air.clear());
        self.show_water(world, 1.0 / 60.0, false);
        crate::soft::push(&self.mechanics, world, &self.library, false);
        Ok(())
    }

    fn troubles(&mut self, _: &World) -> Vec<String> {
        self.mechanics.take_simpler()
    }

    fn remarks(&self, entity: Entity) -> Vec<String> {
        self.mechanics.simpler_of(entity)
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        crate::soft::COMMANDS
    }

    fn command(&mut self, world: &World, verb: &str, args: &[String], _pool: &Pool) -> Option<Result<aero_game::Said>> {
        if verb == "places" {
            let floor = self.floor.borrow();
            // Of its own, since the other one only knows about edits while somebody looks for ways.
            let ways = Ways::default();
            let now = WaysNow { still: self.ways.still.now(&self.mechanics), ways: &ways, squares: &floor.squares, terrain: floor.terrain, edits: &floor.edits };
            return Some(crate::places::places(world, &self.library, &|x, z| now.sample_ground(x, z), args).map(aero_game::Said::Words));
        }
        crate::soft::command(&mut self.mechanics, &mut self.pending_props, world, verb, args)
    }

    fn as_any(&self) -> Option<&dyn std::any::Any> {
        Some(self)
    }

    /// For those that `mover` steers. What a script does with its player is guessed from what it did before.
    fn foresee(&self, world: &World, figure: Entity, inputs: &[Controls], dt: f32) -> Option<Vec<Vec3>> {
        if !self.is_on {
            return None;
        }
        let mut walker = *row_of::<Walker>(world, figure.index)?;
        let mut coming = inputs.iter();
        let Some(mut mover) = row_of::<Mover>(world, figure.index).copied() else {
            let mut habit = self.habits.of(figure)?;
            return self.mechanics.foresee(world, figure, inputs.len(), dt, |stands| {
                coming.next().map_or((walker.wish, 0.0), |controls| habit.guess(controls, &walker, stands))
            });
        };
        let mut turn = row_of::<Place>(world, figure.index)?.rotation;
        self.mechanics.foresee(world, figure, inputs.len(), dt, |stands| {
            let Some(controls) = coming.next() else { return (walker.wish, 0.0) };
            walker.grounded = stands as u32;
            let steps = crate::mover::steer(&mut mover, controls, &walker, turn, false, dt);
            walker.wish = steps.wish;
            turn = steps.facing.unwrap_or(turn);
            (steps.wish, steps.jump.unwrap_or(0.0))
        })
    }

    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        if self.is_on { self.mechanics.ray(ask) } else { None }
    }
}

/// Works in flat worlds, where only x and y count.
#[derive(Default)]
pub(crate) struct Physics2D(Mechanics2D, bool);

impl System for Physics2D {
    fn name(&self) -> &'static str {
        "physics 2D"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        self.1 = is_flat_world(world);
        if self.1 {
            self.0.step(world, around.pool, around.dt);
        }
    }

    fn save(&self) -> Vec<u8> {
        self.0.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.0 = Mechanics2D::new();
            return Ok(());
        }
        self.1 = is_flat_world(world);
        self.0.load(world, bytes)
    }

    fn ray(&self, ask: &RayAsk) -> Option<RayHit> {
        if self.1 { self.0.ray(ask) } else { None }
    }
}

#[derive(Default)]
pub(crate) struct Creatures(Minds);

impl System for Creatures {
    fn name(&self) -> &'static str {
        "minds"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let sees = |who, whom, from: Vec3, to: Vec3| {
            let way = to - from;
            let reach = way.length();
            if reach < 1e-4 {
                return true;
            }
            let ask = RayAsk { from, direction: way / reach, reach, ignore: who };
            around.ray(&ask).is_none_or(|hit| hit.entity == whom)
        };
        let mut step = |ways: Option<&dyn NavGeometry>| self.0.step_with_geo(world, around.pool, around.dt, Some(&sees), ways);
        match around.find::<Physics>() {
            Some(physics) => physics.with_ways(step),
            None => step(None),
        }
    }

    fn save(&self) -> Vec<u8> {
        self.0.save()
    }

    fn load(&mut self, world: &World, bytes: &[u8]) -> Result<()> {
        if bytes.is_empty() {
            self.0 = Minds::new();
            return Ok(());
        }
        self.0.load(world, bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_things_have_a_part_for_each_piece() {
        use aero_mech::{Cut, Pattern, PatternKind};
        for kind in [PatternKind::Stone, PatternKind::Brick] {
            let pattern = Pattern::new(Cut { kind, half: aero_math::Vec3::new(2.0, 1.0, 0.15), size: 0.4, seed: 1 });
            let library = Library::default();
            library.put("wall", &crate::broken_looks::build_broken_shape(&pattern)).unwrap();
            let model = library.get("wall", true).unwrap().unwrap();
            assert_eq!(model.cooked.nodes().len(), pattern.cells.len() + crate::ruins::HEAPS + 1);
            assert_eq!(model.cooked.parts().len(), pattern.cells.len() + crate::ruins::HEAPS);
            // Piece `i` moves with node `i + 1`.
            assert!(model.cooked.parts().iter().enumerate().all(|(i, p)| p.cluster_count > 0 && p.node_index as usize == i + 1));
        }
    }

    #[test]
    fn ways_reach_far_land() {
        let (mechanics, ways) = (Mechanics::new(), Ways::default());
        let snap = WaysNow {
            still: ways.still.now(&mechanics),
            ways: &ways,
            squares: &[],
            terrain: Some(Terrain { kind: 1, height: 140.0, seed: 4, cell_size: 1.0, size: 33, ..Terrain::default() }),
            edits: &[],
        };
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        let mut areas = Vec::new();
        snap.write_triangles(
            Aabb { min: Vec3::new(60.0, -1000.0, 60.0), max: Vec3::new(68.0, 1000.0, 68.0) },
            &mut verts, &mut indices, &mut areas,
        );
        assert!(!indices.is_empty(), "far terrain > 24 m must emit nav triangles");
        assert!(verts.iter().all(|v| v.y.is_finite()));
    }

    #[test]
    fn steps_are_foreseen_as_they_come() {
        use aero_math::Vec2;
        use aero_world::Value;
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().chain(aero_mech::mech_schemas()).for_each(|s| drop(world.define(s)));
        let mut add = |parts: &[&str], at: Vec3| {
            let e = world.spawn(None);
            for part in parts {
                let table = world.table_number(part).unwrap();
                world.add(e, table).unwrap();
            }
            world.set(e, "place", "position", &Value::Vec3(at)).unwrap();
            e
        };
        let (floor, step) = (add(&["place", "body"], Vec3::new(0.0, -0.5, 0.0)), add(&["place", "body"], Vec3::new(0.0, 0.1, -3.0)));
        let player = add(&["place", "walker", "controls", "mover"], Vec3::new(0.0, 1.0, 0.0));
        world.set(floor, "body", "half", &Value::Vec3(Vec3::new(20.0, 0.5, 20.0))).unwrap();
        world.set(step, "body", "half", &Value::Vec3(Vec3::new(2.0, 0.1, 0.5))).unwrap();
        for e in [floor, step] {
            world.set(e, "body", "shape", &Value::U32(1)).unwrap();
            world.set(e, "body", "kind", &Value::U32(0)).unwrap();
        }
        let (pool, dt) = (Pool::new(1), 1.0 / 60.0);
        let mut physics = Physics::new(Library::default(), Floor::default(), aero_game::Hits::default(), crate::interface::SharedImpacts::default());
        // Ahead and turning, with two jumps, one of them on the way over the step.
        let inputs: Vec<Controls> = (0..150).map(|i| {
            let held = |i: i32| if (30..34).contains(&i) || (90..95).contains(&i) { Controls::JUMP } else { 0 };
            let (now, before) = (held(i), held(i - 1));
            let walk = if i > 5 { Vec2::new(0.1, 1.0) } else { Vec2::ZERO };
            Controls { walk, look: Vec2::new(0.002, 0.0), held: now, pressed: now & !before, released: before & !now, down: now, ..Controls::default() }
        }).collect();
        let mut foreseen: Vec<Vec<Vec3>> = Vec::new();
        for (i, now) in inputs.iter().enumerate() {
            if i > 0 {
                foreseen.push(physics.foresee(&world, player, &inputs[i..inputs.len().min(i + 9)], dt).unwrap());
            }
            for (field, value) in [("walk", Value::Vec2(now.walk)), ("look", Value::Vec2(now.look)), ("held", Value::U32(now.held)), ("pressed", Value::U32(now.pressed))] {
                world.set(player, "controls", field, &value).unwrap();
            }
            crate::mover::Steer.step(&mut world, &Around::alone(&pool, dt));
            physics.step(&mut world, &Around::alone(&pool, dt));
            let at = row_of::<Place>(&world, player.index).unwrap().position;
            for (back, all) in foreseen.iter().rev().enumerate().take(9) {
                assert!(all[back].distance(at) < 1e-4, "tick {i}, {} ticks before: {:?} and then {at:?}", back + 1, all[back]);
            }
        }
        let end = row_of::<Place>(&world, player.index).unwrap().position;
        assert!(end.z < -7.0, "{end:?}");
    }
}

//! Ground on the GPU: squares of heights, each a grid of clusters with all their coarser versions. It takes the same
//! way as every other shape through culling, shadows and rays, but only its heights are made when it changes.
use crate::data::{Instance, MaterialData, MeshData, GROUND};
use crate::rays::Rays;
use crate::Result;
use aero_cluster::{fold, Cluster, Vertex};
use aero_gpu::{Buffer, Commands, Geometry, Gpu, Memory, Structure};
use aero_math::{Aabb, Vec2, Vec3, Vec4};
use aero_world::Entity;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

/// Cells along one side of a cluster. Its 64 vertices are as many as one may have.
const CELLS: usize = 7;
const CORNERS: usize = CELLS + 1;
/// Triangles of a cluster's surface, and of the walls that hang down from its four sides.
const TOP: usize = CELLS * CELLS * 2;
const WALL: usize = CELLS * 8;

/// How many different looks ground can have.
pub const LAYERS: usize = 8;

/// Which square: how often its cells are doubled, then its number along X and Z.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GroundKey {
    pub level: u32,
    pub x: i32,
    pub z: i32,
}

/// Heights to make a square from.
pub struct GroundSquare<'a> {
    /// Where its first height is. Its Y counts for all heights.
    pub corner: Vec3,
    /// Metres between two heights.
    pub cell: f32,
    /// Heights along one side: 7 times a power of two, and one more.
    pub size: usize,
    /// Rows along X, with one more height on every side than `size` says.
    pub heights: &'a [f32],
    /// How much of each look, of 255. Without the heights beyond the sides.
    pub looks: &'a [[u8; LAYERS]],
}

/// What the GPU gets of one square.
pub struct GroundMesh {
    pub corner: Vec3,
    pub bounds: Aabb,
    size: usize,
    vertices: Vec<Vertex>,
    looks: Vec<[u8; LAYERS]>,
    clusters: Vec<Cluster>,
}

/// What all squares of one size share.
struct Grid {
    /// For each version, from the finest.
    levels: Vec<Level>,
    /// Vertices at the lower end of walls: the one above it, and its version.
    low: Vec<(u32, u32)>,
    corners: Vec<u32>,
    triangles: Vec<u32>,
    rays: Vec<[u32; 3]>,
}

struct Level {
    step: usize,
    /// Clusters along one side.
    side: usize,
}

/// Once around the four sides, so that walls look outwards.
fn rim() -> impl Iterator<Item = [usize; 2]> {
    let side = |f: fn(usize) -> [usize; 2]| (0..CELLS).map(f);
    side(|i| [CELLS - i, 0]).chain(side(|i| [0, i])).chain(side(|i| [i, CELLS])).chain(side(|i| [CELLS, CELLS - i]))
}

impl Grid {
    fn of(size: usize) -> Result<Arc<Grid>> {
        static KNOWN: OnceLock<Mutex<BTreeMap<usize, Arc<Grid>>>> = OnceLock::new();
        let mut known = KNOWN.get_or_init(Default::default).lock().map_err(|_| "no grids")?;
        if let Some(grid) = known.get(&size) {
            return Ok(grid.clone());
        }
        let across = size.saturating_sub(1) / CELLS;
        if !across.is_power_of_two() || across * CELLS + 1 != size {
            return Err(format!("a square of ground can't have {size} heights along its side"));
        }
        let grid = Arc::new(Grid::new(size, across));
        known.insert(size, grid.clone());
        Ok(grid)
    }

    fn new(size: usize, across: usize) -> Grid {
        let mut out = Grid { levels: Vec::new(), low: Vec::new(), corners: Vec::new(), triangles: Vec::new(), rays: Vec::new() };
        let mut side = across;
        while side > 0 {
            let step = across / side;
            // Neighbours share the lower ends of their walls.
            let mut low = vec![u32::MAX; size * size];
            for z in 0..side {
                for x in 0..side {
                    let at = |[i, j]: [usize; 2]| (z * CELLS + j) * step * size + (x * CELLS + i) * step;
                    out.corners.extend((0..CORNERS * CORNERS).map(|n| at([n % CORNERS, n / CORNERS]) as u32));
                    let around: Vec<usize> = rim().map(at).collect();
                    out.corners.extend(around.iter().map(|i| *i as u32));
                    for i in around {
                        if low[i] == u32::MAX {
                            low[i] = (size * size + out.low.len()) as u32;
                            out.low.push((i as u32, out.levels.len() as u32));
                        }
                        out.corners.push(low[i]);
                    }
                }
            }
            if step == 1 {
                for z in 0..size - 1 {
                    for x in 0..size - 1 {
                        let i = z * size + x;
                        let [a, b, c, d] = [i, i + 1, i + size, i + size + 1].map(|i| i as u32);
                        out.rays.extend([[a, c, b], [b, c, d]]);
                    }
                }
                for i in 0..size - 1 {
                    let last = size * (size - 1);
                    for [a, b] in [[i + 1, i], [i * size, (i + 1) * size], [last + i, last + i + 1], [(i + 2) * size - 1, (i + 1) * size - 1]] {
                        let [a, b, c, d] = [a as u32, b as u32, low[a], low[b]];
                        out.rays.extend([[a, c, b], [b, c, d]]);
                    }
                }
            }
            out.levels.push(Level { step, side });
            side /= 2;
        }
        let three = |a: usize, b: usize, c: usize| (a | b << 8 | c << 16) as u32;
        for z in 0..CELLS {
            for x in 0..CELLS {
                let i = z * CORNERS + x;
                out.triangles.extend([three(i, i + CORNERS, i + 1), three(i + 1, i + CORNERS, i + CORNERS + 1)]);
            }
        }
        let count = CELLS * 4;
        for i in 0..count {
            let next = (i + 1) % count;
            out.triangles.extend([three(i, i + count, next), three(next, i + count, next + count)]);
        }
        out
    }
}

impl GroundMesh {
    /// Whether squares may have this many heights along a side, or the next number that may.
    pub fn fitting(size: usize) -> usize {
        (size.saturating_sub(1).div_ceil(CELLS)).next_power_of_two().clamp(2, 64) * CELLS + 1
    }

    pub fn make(square: &GroundSquare) -> Result<GroundMesh> {
        let (size, cell) = (square.size, square.cell);
        let grid = Grid::of(size)?;
        let wide = size + 2;
        if square.heights.len() != wide * wide || square.looks.len() != size * size {
            return Err("a square of ground has the wrong number of heights".into());
        }
        let height = |x: usize, z: usize| square.heights[(z + 1) * wide + x + 1];
        let mut vertices = Vec::with_capacity(size * size + grid.low.len());
        for z in 0..size {
            let row = &square.heights[(z + 1) * wide..(z + 2) * wide];
            let (up, down) = (&square.heights[z * wide..], &square.heights[(z + 2) * wide..]);
            for x in 0..size {
                let normal = Vec3::new(row[x] - row[x + 2], 2.0 * cell, up[x + 1] - down[x + 1]).normalize();
                let position = Vec3::new(x as f32 * cell, row[x + 1], z as f32 * cell);
                vertices.push(Vertex { position, normal: fold(normal), uv: Vec2::ZERO });
            }
        }
        let mut looks = square.looks.to_vec();
        looks.extend(grid.low.iter().map(|(i, _)| square.looks[*i as usize]));

        // From the finest version up, so that a coarser one is never more exact than what it stands for.
        struct Part {
            sphere: Vec4,
            cone: Vec4,
            error: f32,
        }
        let mut versions: Vec<Vec<Part>> = Vec::with_capacity(grid.levels.len());
        for level in &grid.levels {
            let (step, reach) = (level.step, level.step * CELLS);
            let mut parts = Vec::with_capacity(level.side * level.side);
            for z in 0..level.side {
                for x in 0..level.side {
                    let (from_x, from_z) = (x * reach, z * reach);
                    let (mut least, mut most, mut error) = (f32::MAX, f32::MIN, 0.0f32);
                    let mut sum = Vec3::ZERO;
                    for j in 0..=reach {
                        for i in 0..=reach {
                            let h = height(from_x + i, from_z + j);
                            (least, most) = (least.min(h), most.max(h));
                        }
                    }
                    let mut normals = [Vec3::ZERO; TOP];
                    for j in 0..CELLS {
                        for i in 0..CELLS {
                            let (x, z) = (from_x + i * step, from_z + j * step);
                            let [a, b, c, d] = [height(x, z), height(x + step, z), height(x, z + step), height(x + step, z + step)];
                            let size = cell * step as f32;
                            let two = [Vec3::new(a - b, size, a - c).normalize(), Vec3::new(c - d, size, b - d).normalize()];
                            sum += two[0] + two[1];
                            normals[(j * CELLS + i) * 2] = two[0];
                            normals[(j * CELLS + i) * 2 + 1] = two[1];
                            let part = 1.0 / step as f32;
                            for v in 0..step * (step > 1) as usize {
                                for u in 0..step {
                                    let (p, q) = (u as f32 * part, v as f32 * part);
                                    let flat = if p + q <= 1.0 { a + (b - a) * p + (c - a) * q } else { d + (c - d) * (1.0 - p) + (b - d) * (1.0 - q) };
                                    error = error.max((flat - height(x + u, z + v)).abs());
                                }
                            }
                        }
                    }
                    let axis = sum.normalize();
                    let turn = normals.iter().fold(1.0f32, |t, n| t.min(n.dot(axis)));
                    let half = Vec3::new(reach as f32 * cell * 0.5, (most - least) * 0.5, reach as f32 * cell * 0.5);
                    let center = Vec3::new(from_x as f32 * cell, least, from_z as f32 * cell) + half;
                    let mut radius = half.length();
                    if let Some(finer) = versions.last() {
                        for [i, j] in [[0, 0], [1, 0], [0, 1], [1, 1]] {
                            let own = &finer[(z * 2 + j) * level.side * 2 + x * 2 + i];
                            radius = radius.max((own.sphere.xyz() - center).length() + own.sphere.w);
                            error = error.max(own.error);
                        }
                    }
                    parts.push(Part { sphere: center.extend(radius), cone: axis.extend(if turn > 0.1 { (1.0 - turn * turn).max(0.0).sqrt() } else { 1.0 }), error });
                }
            }
            versions.push(parts);
        }

        // Walls are as deep as the step to the next version, and to the neighbour with cells twice as large.
        let mut depths: Vec<f32> = grid.levels.iter().map(|l| l.step as f32 * cell * 0.5).collect();
        for (depth, parts) in depths.iter_mut().zip(versions.iter().skip(1).chain(versions.last())) {
            *depth += parts.iter().fold(0.0f32, |m, p| m.max(p.error));
        }
        for (above, level) in &grid.low {
            let mut v = vertices[*above as usize];
            v.position.y -= depths[*level as usize];
            vertices.push(v);
        }
        let mut clusters = Vec::with_capacity(versions.iter().map(Vec::len).sum::<usize>() * 2);
        let mut first = 0u32;
        for (number, level) in grid.levels.iter().enumerate() {
            for (i, part) in versions[number].iter().enumerate() {
                let above = versions.get(number + 1).map(|v| &v[i / level.side / 2 * (level.side / 2) + i % level.side / 2]);
                let top = Cluster {
                    sphere: part.sphere,
                    cone: part.cone,
                    first_vertex: first,
                    first_triangle: 0,
                    vertices: (CORNERS * CORNERS) as u32,
                    triangles: TOP as u32,
                    own: part.sphere,
                    above: above.map_or(part.sphere, |a| a.sphere),
                    own_error: part.error,
                    above_error: above.map_or(f32::MAX, |a| a.error.max(part.error * 1.01 + 1e-6)),
                };
                let mut deep = part.sphere;
                deep.w += depths[number];
                let wall = Cluster { sphere: deep, cone: Vec4::ONE, first_vertex: first + top.vertices, first_triangle: TOP as u32, vertices: (CELLS * 8) as u32, triangles: WALL as u32, ..top };
                clusters.extend([top, wall]);
                first += top.vertices + wall.vertices;
            }
        }
        let bounds = vertices.iter().fold(Aabb::EMPTY, |b, v| Aabb { min: b.min.min(v.position), max: b.max.max(v.position) });
        let bounds = Aabb { min: bounds.min + square.corner, max: bounds.max + square.corner };
        Ok(GroundMesh { corner: square.corner, bounds, size, vertices, looks, clusters })
    }
}

/// What ground there is. Whoever makes it tells it here, and the picture shows it.
#[derive(Default)]
pub struct GroundPlan {
    pub entity: Entity,
    pub kind: u32,
    pub squares: BTreeMap<GroundKey, Arc<GroundMesh>>,
}

struct Shared {
    buffer: Buffer,
    corners: u64,
    triangles: u64,
    rays: u64,
    ray_count: u32,
}

struct Kept {
    mesh: Arc<GroundMesh>,
    data: MeshData,
    buffer: Buffer,
    structure: Option<Structure>,
}

/// The squares on the GPU.
#[derive(Default)]
pub(crate) struct Grounds {
    shared: BTreeMap<usize, Shared>,
    kept: BTreeMap<GroundKey, Kept>,
}

/// One square to draw.
pub(crate) struct GroundPart {
    pub data: MeshData,
    pub instance: Instance,
    pub clusters: u32,
}

fn bytes<T>(all: &[T]) -> u64 {
    (all.len() * std::mem::size_of::<T>()) as u64
}

impl Grounds {
    /// Sends what is new, and gives everything that there is to draw.
    pub fn step(&mut self, c: &mut Commands, plan: &GroundPlan) -> Result<Vec<GroundPart>> {
        let gone: Vec<GroundKey> = self.kept.iter().filter(|(k, old)| plan.squares.get(k).is_none_or(|new| !Arc::ptr_eq(new, &old.mesh))).map(|(k, _)| *k).collect();
        for key in gone {
            if let Some(old) = self.kept.remove(&key) {
                old.destroy(c.gpu);
            }
        }
        let mut fresh = Vec::new();
        for (key, mesh) in &plan.squares {
            if self.kept.contains_key(key) {
                continue;
            }
            self.share(c, mesh.size)?;
            let shared = &self.shared[&mesh.size];
            let starts = [0, bytes(&mesh.vertices).next_multiple_of(16)];
            let last = starts[1] + bytes(&mesh.looks).next_multiple_of(16);
            let size = last + bytes(&mesh.clusters);
            let buffer = c.gpu.buffer(size, Memory::Gpu)?;
            let room = c.room(size)?;
            room.write(0, &mesh.vertices);
            room.write(starts[1], &mesh.looks);
            room.write(last, &mesh.clusters);
            c.copy(&room, &buffer, 0);
            let data = MeshData {
                vertices: buffer.address,
                before: buffer.address,
                clusters: buffer.address + last,
                corners: shared.corners,
                triangles: shared.triangles,
                rays: shared.rays,
                colors: buffer.address + starts[1],
                unit: 1.0,
                top: u32::MAX,
                ..Default::default()
            };
            self.kept.insert(*key, Kept { mesh: mesh.clone(), data, buffer, structure: None });
            fresh.push(*key);
        }
        if !fresh.is_empty() {
            c.barrier(Commands::COPY, Commands::ALL);
        }
        if !fresh.is_empty() && c.gpu.has_ray_query {
            let mut jobs: Vec<_> = fresh.iter().map(|key| {
                let (kept, stride) = (&self.kept[key], std::mem::size_of::<Vertex>() as u32);
                let count = self.shared[&kept.mesh.size].ray_count;
                (Geometry::Triangles { vertices: kept.data.vertices, stride, vertex_count: kept.mesh.vertices.len() as u32, corners: kept.data.rays, count }, None)
            }).collect();
            c.build(&mut jobs, false)?;
            for (key, (_, structure)) in fresh.iter().zip(jobs) {
                if let Some(kept) = self.kept.get_mut(key) {
                    kept.structure = structure;
                }
            }
        }
        Ok(self.kept.values().map(|k| {
            let at = k.mesh.corner;
            let rows = [Vec4::new(1.0, 0.0, 0.0, at.x), Vec4::new(0.0, 1.0, 0.0, at.y), Vec4::new(0.0, 0.0, 1.0, at.z)];
            GroundPart { data: k.data, instance: Instance { rows, before: rows, size: 1.0, entity: plan.entity.index, flags: crate::data::STILL, ..Default::default() }, clusters: k.mesh.clusters.len() as u32 }
        }).collect())
    }

    /// Tells what rays can hit. `first` is the number of the first square among all instances.
    pub fn trace(&self, rays: &mut Rays, first: u32, parts: &[GroundPart]) {
        for (i, (kept, part)) in self.kept.values().zip(parts).enumerate() {
            if let Some(structure) = kept.structure {
                rays.add_still(structure, part.instance.rows, first + i as u32);
            }
        }
    }

    fn share(&mut self, c: &mut Commands, size: usize) -> Result<()> {
        if self.shared.contains_key(&size) {
            return Ok(());
        }
        let grid = Grid::of(size)?;
        let second = bytes(&grid.corners);
        let third = second + bytes(&grid.triangles);
        let buffer = c.gpu.buffer(third + bytes(&grid.rays), Memory::Gpu)?;
        let room = c.room(third + bytes(&grid.rays))?;
        room.write(0, &grid.corners);
        room.write(second, &grid.triangles);
        room.write(third, &grid.rays);
        c.copy(&room, &buffer, 0);
        let at = buffer.address;
        self.shared.insert(size, Shared { buffer, corners: at, triangles: at + second, rays: at + third, ray_count: grid.rays.len() as u32 });
        Ok(())
    }

    pub fn destroy(self, gpu: &mut Gpu) {
        self.kept.into_values().for_each(|k| k.destroy(gpu));
        self.shared.into_values().for_each(|s| gpu.destroy_buffer(&s.buffer));
    }
}

impl Kept {
    fn destroy(self, gpu: &mut Gpu) {
        self.structure.into_iter().for_each(|s| gpu.destroy_structure(s));
        gpu.destroy_buffer(&self.buffer);
    }
}

/// The looks in the order that `GroundSquare::looks` has them. An entity called `ground-NAME` with a material
/// replaces one.
pub const LOOKS: [(&str, Vec3, f32); LAYERS] = [
    ("grass", Vec3::new(0.068, 0.118, 0.028), 0.92),
    ("dirt", Vec3::new(0.165, 0.112, 0.068), 0.95),
    ("rock", Vec3::new(0.195, 0.185, 0.172), 0.84),
    ("sand", Vec3::new(0.460, 0.365, 0.225), 0.93),
    ("snow", Vec3::new(0.790, 0.830, 0.895), 0.62),
    ("mud", Vec3::new(0.080, 0.056, 0.036), 0.56),
    ("road", Vec3::new(0.125, 0.115, 0.105), 0.85),
    ("river", Vec3::new(0.105, 0.098, 0.085), 0.50),
];

/// Biome-tuned albedo/roughness palette matching `TerrainKind` (0 hills, 1 mountains, 2 islands,
/// 3 canyon, 4 dunes, 5 flat).
pub fn looks_for(kind: u32) -> [(&'static str, Vec3, f32); LAYERS] {
    match kind {
        1 => [
            ("grass", Vec3::new(0.055, 0.098, 0.026), 0.93),
            ("dirt", Vec3::new(0.138, 0.108, 0.080), 0.94),
            ("rock", Vec3::new(0.145, 0.148, 0.158), 0.82),
            ("sand", Vec3::new(0.320, 0.285, 0.230), 0.92),
            ("snow", Vec3::new(0.810, 0.845, 0.905), 0.60),
            ("mud", Vec3::new(0.072, 0.058, 0.044), 0.58),
            ("road", Vec3::new(0.120, 0.112, 0.104), 0.86),
            ("river", Vec3::new(0.095, 0.092, 0.088), 0.48),
        ],
        2 => [
            ("grass", Vec3::new(0.058, 0.128, 0.028), 0.90),
            ("dirt", Vec3::new(0.145, 0.102, 0.062), 0.94),
            ("rock", Vec3::new(0.140, 0.132, 0.125), 0.82),
            ("sand", Vec3::new(0.510, 0.415, 0.265), 0.92),
            ("snow", Vec3::new(0.800, 0.835, 0.895), 0.62),
            ("mud", Vec3::new(0.115, 0.092, 0.065), 0.56),
            ("road", Vec3::new(0.125, 0.115, 0.105), 0.85),
            ("river", Vec3::new(0.095, 0.105, 0.098), 0.48),
        ],
        3 => [
            ("grass", Vec3::new(0.140, 0.122, 0.055), 0.94),
            ("dirt", Vec3::new(0.320, 0.145, 0.072), 0.95),
            ("rock", Vec3::new(0.245, 0.105, 0.058), 0.85),
            ("sand", Vec3::new(0.455, 0.255, 0.128), 0.93),
            ("snow", Vec3::new(0.680, 0.600, 0.520), 0.78),
            ("mud", Vec3::new(0.145, 0.088, 0.055), 0.58),
            ("road", Vec3::new(0.210, 0.135, 0.095), 0.86),
            ("river", Vec3::new(0.115, 0.105, 0.095), 0.45),
        ],
        4 => [
            ("grass", Vec3::new(0.455, 0.355, 0.195), 0.94),
            ("dirt", Vec3::new(0.365, 0.268, 0.145), 0.95),
            ("rock", Vec3::new(0.320, 0.240, 0.150), 0.88),
            ("sand", Vec3::new(0.565, 0.425, 0.235), 0.90),
            ("snow", Vec3::new(0.680, 0.580, 0.400), 0.85),
            ("mud", Vec3::new(0.280, 0.205, 0.125), 0.80),
            ("road", Vec3::new(0.320, 0.250, 0.165), 0.88),
            ("river", Vec3::new(0.240, 0.195, 0.140), 0.70),
        ],
        _ => LOOKS,
    }
}

/// Color multiplier tinting default painted PBR ground textures to match the biome `kind`.
pub fn biome_tint(kind: u32, layer: usize) -> Vec3 {
    let base = LOOKS[layer].1;
    let target = looks_for(kind)[layer].1;
    if kind == 0 || kind == 5 {
        return Vec3::ONE;
    }
    Vec3::new(
        (target.x / base.x.max(0.01)).clamp(0.35, 3.2),
        (target.y / base.y.max(0.01)).clamp(0.35, 3.2),
        (target.z / base.z.max(0.01)).clamp(0.35, 3.2),
    )
}

/// The material that says where the eight looks begin among all materials.
pub(crate) fn whole_material(first_look: u32) -> MaterialData {
    MaterialData { color: Vec4::ONE, roughness: 1.0, repeat: Vec2::ONE, flags: GROUND, pad: first_look, ..Default::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(size: usize, height: impl Fn(f32, f32) -> f32) -> GroundMesh {
        let wide = size + 2;
        let heights: Vec<f32> = (0..wide * wide).map(|i| height((i % wide) as f32 - 1.0, (i / wide) as f32 - 1.0)).collect();
        let looks = vec![[255, 0, 0, 0, 0, 0, 0, 0]; size * size];
        GroundMesh::make(&GroundSquare { corner: Vec3::ZERO, cell: 1.0, size, heights: &heights, looks: &looks }).unwrap()
    }

    fn wavy(x: f32, z: f32) -> f32 {
        aero_math::sin(x * 0.31) * 2.0 + aero_math::cos(z * 0.17 + x * 0.05) * 3.0
    }

    #[test]
    fn versions_cover_the_square_and_get_coarser() {
        let mesh = make(57, wavy);
        // 8 x 8, 4 x 4, 2 x 2 and one, each with its walls.
        assert_eq!(mesh.clusters.len(), (64 + 16 + 4 + 1) * 2);
        assert!(mesh.clusters.iter().all(|c| c.above_error > c.own_error));
        let grid = Grid::of(57).unwrap();
        for bound in [0.0, 0.05, 0.3, 1.0, 100.0] {
            let drawn = mesh.clusters.iter().filter(|c| c.first_triangle == 0 && c.own_error <= bound && c.above_error > bound);
            let area: u32 = drawn.map(|c| {
                let [a, b] = [0, 63].map(|i| grid.corners[c.first_vertex as usize + i]);
                (b % 57 - a % 57) * (b / 57 - a / 57)
            }).sum();
            assert_eq!(area, 56 * 56, "at {bound}");
        }
    }

    #[test]
    fn tops_look_up_and_walls_look_out() {
        let mesh = make(15, wavy);
        let grid = Grid::of(15).unwrap();
        for c in &mesh.clusters {
            let middle = c.sphere.xyz();
            for t in 0..c.triangles {
                let three = grid.triangles[(c.first_triangle + t) as usize];
                let [a, b, d] = [0, 8, 16].map(|s| mesh.vertices[grid.corners[(c.first_vertex + (three >> s & 255)) as usize] as usize].position);
                let normal = (b - a).cross(d - a);
                if c.first_triangle == 0 {
                    assert!(normal.y > 0.0);
                } else {
                    let mut out = (a + b + d) * (1.0 / 3.0) - middle;
                    out.y = 0.0;
                    assert!(normal.dot(out) > 0.0, "a wall looks inwards: {a:?} {b:?} {d:?}");
                }
            }
        }
    }

    #[test]
    fn a_coarser_one_contains_the_finer_ones() {
        let mesh = make(29, wavy);
        for c in mesh.clusters.iter().filter(|c| c.above_error < f32::MAX) {
            assert!((c.own.xyz() - c.above.xyz()).length() + c.own.w <= c.above.w + 1e-3);
        }
    }

    #[test]
    fn wrong_sizes_are_refused() {
        let square = GroundSquare { corner: Vec3::ZERO, cell: 1.0, size: 65, heights: &[], looks: &[] };
        assert!(GroundMesh::make(&square).is_err());
        assert_eq!([2, 65, 113, 114, 9999].map(GroundMesh::fitting), [15, 113, 113, 225, 449]);
    }
}

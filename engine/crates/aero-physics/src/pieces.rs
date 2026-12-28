//! How a thing falls apart: the pieces that it is made of, and what holds each of them to its neighbours.
//!
//! Every cell is cut only by its nearest neighbours, so the time grows with the count of cells and not with its square.
use crate::hull::ConvexHull;
use crate::shape::Shape;
use aero_math::{Rng, Vec2, Vec3};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum PatternKind {
    /// Rough lumps of about the same size in every direction.
    Stone,
    /// Rows of bricks, each row half a brick further.
    Brick,
    /// Long splinters along the longest side.
    Wood,
    /// Shards that go through the whole pane.
    Glass,
    /// Ductile sheets and beams that yield before tearing.
    Metal,
    /// Lumps like stone, with steel bars in them.
    Concrete,
}

/// What a pattern follows from. The same one always gives the same pieces.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub kind: PatternKind,
    /// The box to cut, around zero.
    pub half: Vec3,
    /// About how long a piece is.
    pub size: f32,
    pub seed: u32,
}

#[derive(Clone, Debug)]
pub struct PatternCell {
    /// Its centre of mass.
    pub at: Vec3,
    pub volume: f32,
    /// How much of it wind or a blast from any side meets.
    pub face: f32,
    /// Around `at`, and a little smaller than the piece, so that loose ones don't get stuck.
    pub shape: Shape,
    pub half: Vec3,
}

#[derive(Clone, Copy, Debug)]
pub struct PatternBond {
    pub a: u32,
    pub b: u32,
    pub area: f32,
    pub at: Vec3,
    /// From `a` to `b`.
    pub normal: Vec3,
}

/// The same pieces as triangles, for eyes.
#[derive(Clone, Default, Debug)]
pub struct PatternMesh {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub triangles: Vec<[u32; 3]>,
    /// The cell of each vertex, and whether it lies on a break.
    pub cells: Vec<(u32, bool)>,
}

#[derive(Clone, Debug)]
pub struct Pattern {
    pub cut: Cut,
    pub cells: Vec<PatternCell>,
    pub bonds: Vec<PatternBond>,
    /// The bonds of cell `i` are `links[starts[i]..starts[i + 1]]`.
    pub starts: Vec<u32>,
    pub links: Vec<u32>,
    pub mesh: PatternMesh,
    /// `cut` alone makes the same one again: it is a box, and nothing hit it before it was cut.
    pub is_plain: bool,
}

/// Joints of a skinned mesh have 16 bits, and more pieces than this from one thing look no better.
pub const MOST_CELLS: usize = 1200;
/// Faces of the outer box carry these numbers, and the others that of the neighbour.
const OUTSIDE: u32 = u32::MAX - 6;

struct Face {
    other: u32,
    corners: Vec<u32>,
}

/// A convex body as faces, so that a cut knows which neighbour made it.
#[derive(Default)]
struct Lump {
    points: Vec<Vec3>,
    faces: Vec<Face>,
}

impl Lump {
    fn block(min: Vec3, max: Vec3) -> Lump {
        let points = (0..8).map(|i| Vec3::new(if i & 1 == 0 { min.x } else { max.x }, if i & 2 == 0 { min.y } else { max.y }, if i & 4 == 0 { min.z } else { max.z })).collect();
        let sides: [[u32; 4]; 6] = [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]];
        let faces = sides.iter().enumerate().map(|(i, c)| Face { other: OUTSIDE + i as u32, corners: c.to_vec() }).collect();
        Lump { points, faces }
    }

    /// Takes away what lies in front of the plane. The new face remembers who made it.
    fn clip(&mut self, normal: Vec3, distance: f32, other: u32) -> bool {
        let side: Vec<f32> = self.points.iter().map(|p| p.dot(normal) - distance).collect();
        if side.iter().all(|d| *d <= 1e-6) {
            return false;
        }
        let mut made: Vec<((u32, u32), u32)> = Vec::new();
        let mut rim: Vec<u32> = Vec::new();
        for face in &mut self.faces {
            let mut kept = Vec::with_capacity(face.corners.len() + 1);
            for k in 0..face.corners.len() {
                let (a, b) = (face.corners[k], face.corners[(k + 1) % face.corners.len()]);
                let (da, db) = (side[a as usize], side[b as usize]);
                if da <= 1e-6 {
                    kept.push(a);
                    if da > -1e-6 && !rim.contains(&a) {
                        rim.push(a);
                    }
                }
                if da < -1e-6 && db > 1e-6 || da > 1e-6 && db < -1e-6 {
                    let key = (a.min(b), a.max(b));
                    let number = match made.iter().find(|m| m.0 == key) {
                        Some(old) => old.1,
                        None => {
                            // Always from the lower corner, so that both faces get the same point.
                            let (p, q) = (self.points[key.0 as usize], self.points[key.1 as usize]);
                            let (dp, dq) = (side[key.0 as usize], side[key.1 as usize]);
                            self.points.push(p + (q - p) * (dp / (dp - dq)));
                            let number = self.points.len() as u32 - 1;
                            made.push((key, number));
                            rim.push(number);
                            number
                        }
                    };
                    kept.push(number);
                }
            }
            face.corners = kept;
        }
        self.faces.retain(|f| f.corners.len() > 2);
        if rim.len() > 2 {
            let middle = rim.iter().fold(Vec3::ZERO, |s, i| s + self.points[*i as usize]) / rim.len() as f32;
            let side = across(normal);
            let up = normal.cross(side);
            let mut turned: Vec<(f32, u32)> = rim.iter().map(|i| {
                let d = self.points[*i as usize] - middle;
                (aero_math::atan2(d.dot(up), d.dot(side)), *i)
            }).collect();
            turned.sort_by(|a, b| a.0.total_cmp(&b.0));
            self.faces.push(Face { other, corners: turned.into_iter().map(|t| t.1).collect() });
        }
        true
    }

    /// The area as a vector along the normal, and the middle.
    fn measure(&self, face: &Face) -> (Vec3, Vec3) {
        let first = self.points[face.corners[0] as usize];
        let (mut area, mut middle, mut sum) = (Vec3::ZERO, Vec3::ZERO, 0.0);
        for w in face.corners[1..].windows(2) {
            let (b, c) = (self.points[w[0] as usize], self.points[w[1] as usize]);
            let part = (b - first).cross(c - first) * 0.5;
            let size = part.length();
            area += part;
            middle += (first + b + c) * (size / 3.0);
            sum += size;
        }
        (area, if sum > 0.0 { middle / sum } else { first })
    }

    /// Its volume and centre of mass.
    fn weigh(&self) -> (f32, Vec3) {
        let Some(inside) = self.faces.first().map(|f| self.points[f.corners[0] as usize]) else { return (0.0, Vec3::ZERO) };
        let (mut volume, mut middle) = (0.0, Vec3::ZERO);
        for face in &self.faces {
            let first = self.points[face.corners[0] as usize];
            for w in face.corners[1..].windows(2) {
                let (b, c) = (self.points[w[0] as usize], self.points[w[1] as usize]);
                let part = (first - inside).dot((b - inside).cross(c - inside)) / 6.0;
                volume += part;
                middle += (inside + first + b + c) * (part * 0.25);
            }
        }
        (volume, if volume > 0.0 { middle / volume } else { inside })
    }
}

/// Points spread over a grid of boxes one unit wide, each somewhere in its own box of the grid.
/// `multiscale` merges some neighbours into slabs and splits others into clustered small rubble.
struct Grid {
    counts: [i32; 3],
    points: Vec<Vec3>,
    cell_lists: Vec<Vec<u32>>,
}

impl Grid {
    fn new(counts: [i32; 3], half: Vec3, wild: f32, multiscale: bool, rng: &mut Rng) -> Grid {
        let total = (counts[0] * counts[1] * counts[2]) as usize;
        let mut points = Vec::with_capacity(total);
        let mut cell_lists = vec![Vec::new(); total];
        let allow_multi = multiscale && total >= 8;
        for z in 0..counts[2] {
            for y in 0..counts[1] {
                for x in 0..counts[0] {
                    let ci = (x + counts[0] * (y + counts[1] * z)) as usize;
                    let mut spot = |i: i32, n: i32| {
                        i as f32 + 0.5 + if n > 1 { rng.range(-wild, wild) } else { 0.0 }
                    };
                    let base = Vec3::new(spot(x, counts[0]), spot(y, counts[1]), spot(z, counts[2])) - half;
                    if allow_multi {
                        let roll = rng.range(0.0, 1.0);
                        // Drop ~16% of seeds so neighbours expand into large slabs; split ~28% into
                        // clusters of small rubble while keeping varied medium lumps between them.
                        if roll < 0.16 && !points.is_empty() {
                            continue;
                        }
                        let pid = points.len() as u32;
                        points.push(base);
                        cell_lists[ci].push(pid);
                        if roll > 0.72 && points.len() + 2 <= MOST_CELLS {
                            let extra = if roll > 0.88 { 2 } else { 1 };
                            for _ in 0..extra {
                                let jitter = Vec3::new(
                                    if counts[0] > 1 { rng.range(-0.42, 0.42) } else { 0.0 },
                                    if counts[1] > 1 { rng.range(-0.42, 0.42) } else { 0.0 },
                                    if counts[2] > 1 { rng.range(-0.42, 0.42) } else { 0.0 },
                                );
                                let lo = -half + Vec3::splat(0.08);
                                let hi = half - Vec3::splat(0.08);
                                let p2 = (base + jitter).max(lo).min(hi);
                                // Keep extra rubble seeds well spaced so no microscopic sliver
                                // forms (which would get extreme inverse inertia and launch fast).
                                let far_enough = cell_lists[ci].iter()
                                    .all(|&id| (p2 - points[id as usize]).length_squared() > 0.28);
                                if far_enough {
                                    let pid2 = points.len() as u32;
                                    points.push(p2);
                                    cell_lists[ci].push(pid2);
                                }
                            }
                        }
                    } else {
                        let pid = points.len() as u32;
                        points.push(base);
                        cell_lists[ci].push(pid);
                    }
                }
            }
        }
        Grid { counts, points, cell_lists }
    }

    /// Those whose cells may touch that of point `i`, nearest first.
    fn near(&self, i: usize, half: Vec3, multiscale: bool) -> Vec<(f32, u32)> {
        let [nx, ny, nz] = self.counts;
        let p = self.points[i];
        let coord = |v: f32, h: f32, n: i32| ((v + h).floor() as i32).clamp(0, n - 1);
        let at = [coord(p.x, half.x, nx), coord(p.y, half.y, ny), coord(p.z, half.z, nz)];
        let r = if multiscale { 3 } else { 2 };
        let mut out = Vec::with_capacity(64);
        for z in (at[2] - r).max(0)..(at[2] + r + 1).min(nz) {
            for y in (at[1] - r).max(0)..(at[1] + r + 1).min(ny) {
                for x in (at[0] - r).max(0)..(at[0] + r + 1).min(nx) {
                    let ci = (x + nx * (y + ny * z)) as usize;
                    for &j in &self.cell_lists[ci] {
                        if j as usize != i {
                            out.push((p.distance(self.points[j as usize]), j));
                        }
                    }
                }
            }
        }
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out
    }
}

/// The parts of Voronoi's diagram inside the box. It is made in a space where pieces are as wide as high, and then stretched.
fn lumps(half: Vec3, sizes: Vec3, wild: f32, multiscale: bool, seed: u32) -> Vec<Lump> {
    let counts = [(half.x, sizes.x), (half.y, sizes.y), (half.z, sizes.z)]
        .map(|(h, s)| ((h * 2.0 / s).round() as i32).clamp(1, 256));
    let box_half = Vec3::new(counts[0] as f32, counts[1] as f32, counts[2] as f32) * 0.5;
    let stretch = Vec3::new(half.x / box_half.x, half.y / box_half.y, half.z / box_half.z);
    let grid = Grid::new(counts, box_half, wild, multiscale, &mut Rng::new(seed as u64 + 1));
    let reach = Vec3::splat(if multiscale { 4.0 } else { 3.0 });
    (0..grid.points.len()).map(|i| {
        let p = grid.points[i];
        let mut lump = Lump::block((p - reach).max(-box_half), (p + reach).min(box_half));
        let mut furthest = lump.faces.iter().flat_map(|f| &f.corners)
            .map(|c| lump.points[*c as usize].distance(p)).fold(0.0f32, f32::max);
        for (distance, j) in grid.near(i, box_half, multiscale) {
            // Whoever is further than twice the furthest corner can't cut anything any more.
            if distance > furthest * 2.0 {
                break;
            }
            let q = grid.points[j as usize];
            let normal = (q - p) / distance.max(1e-9);
            if lump.clip(normal, normal.dot((p + q) * 0.5), j) {
                furthest = lump.faces.iter().flat_map(|f| &f.corners)
                    .map(|c| lump.points[*c as usize].distance(p)).fold(0.0f32, f32::max);
            }
        }
        lump.points.iter_mut().for_each(|p| *p = *p * stretch);
        lump
    }).collect()
}

/// Rows along the longer flat side, each moved by half a brick.
fn bricks(half: Vec3, size: f32) -> Vec<Lump> {
    let long_x = half.x >= half.z;
    let (long, deep) = if long_x { (half.x, half.z) } else { (half.z, half.x) };
    let rows = ((half.y * 2.0 / (size * 0.5)).round() as i32).max(1);
    let layers = ((deep * 2.0 / size).round() as i32).max(1);
    let across = ((long * 2.0 / size).round() as i32).max(1);
    let (high, wide, thick) = (half.y * 2.0 / rows as f32, long * 2.0 / across as f32, deep * 2.0 / layers as f32);
    let mut out = Vec::new();
    for row in 0..rows {
        for layer in 0..layers {
            let shift = if (row + layer) % 2 == 0 { 0.0 } else { -0.5 };
            for i in 0..across + (shift < 0.0) as i32 {
                let from = ((i as f32 + shift) * wide - long).max(-long);
                let to = ((i as f32 + 1.0 + shift) * wide - long).min(long);
                let (y, z) = (row as f32 * high - half.y, layer as f32 * thick - deep);
                let place = |l: f32, y: f32, d: f32| if long_x { Vec3::new(l, y, d) } else { Vec3::new(d, y, l) };
                out.push(Lump::block(place(from, y, z), place(to, y + high, z + thick)));
            }
        }
    }
    out
}

/// Bonds of blocks that lie side by side.
fn touching(lumps: &[Lump]) -> Vec<PatternBond> {
    let bounds: Vec<(Vec3, Vec3)> = lumps.iter().map(|l| (l.points[0], l.points[7])).collect();
    // Along x, each needs to look only at those that begin before it ends.
    let mut order: Vec<u32> = (0..lumps.len() as u32).collect();
    order.sort_by(|a, b| bounds[*a as usize].0.x.total_cmp(&bounds[*b as usize].0.x).then(a.cmp(b)));
    let mut out = Vec::new();
    for (k, i) in order.iter().enumerate() {
        let (min, max) = bounds[*i as usize];
        for j in &order[k + 1..] {
            let (other_min, other_max) = bounds[*j as usize];
            if other_min.x > max.x + 1e-4 {
                break;
            }
            let (from, to) = (min.max(other_min), max.min(other_max));
            let size = (to - from).to_array();
            let Some(axis) = (0..3).find(|a| size[*a].abs() < 1e-4) else { continue };
            let area = size[(axis + 1) % 3] * size[(axis + 2) % 3];
            if size[(axis + 1) % 3] < 1e-3 || size[(axis + 2) % 3] < 1e-3 {
                continue;
            }
            let way = ((other_min + other_max) - (min + max)).to_array()[axis];
            let mut normal = [0.0; 3];
            normal[axis] = if way >= 0.0 { 1.0 } else { -1.0 };
            out.push(PatternBond { a: *i, b: *j, area, at: (from + to) * 0.5, normal: Vec3::from_array(normal) });
        }
    }
    out
}

impl Pattern {
    pub fn new(cut: Cut) -> Pattern {
        let lo = Vec3::splat(0.005);
        let hi = Vec3::splat(500.0);
        let half = Vec3::new(
            if cut.half.x.is_finite() { cut.half.x.clamp(lo.x, hi.x) } else { 0.5 },
            if cut.half.y.is_finite() { cut.half.y.clamp(lo.y, hi.y) } else { 0.5 },
            if cut.half.z.is_finite() { cut.half.z.clamp(lo.z, hi.z) } else { 0.5 },
        );
        let volume = half.x * half.y * half.z * 8.0;
        let longest = half.x.max(half.y).max(half.z);
        // Larger pieces rather than too many of them. A thin thing has only one layer.
        let mut size = if cut.size.is_finite() { cut.size.clamp(0.02, longest.max(0.02)) } else { longest * 0.25 };
        let many = |size: f32| [half.x, half.y, half.z].iter().map(|h| (h * 2.0 / size).round().max(1.0)).product::<f32>();
        let mut guard = 0u32;
        while size < longest && guard < 256
            && many(size) * if cut.kind == PatternKind::Brick { 2.2 } else { 1.0 } > MOST_CELLS as f32
        {
            size = (size * 1.15).min(longest);
            guard += 1;
        }
        let thinnest = half.x.min(half.y).min(half.z);
        let lumps = match cut.kind {
            PatternKind::Brick => bricks(half, size),
            PatternKind::Stone | PatternKind::Concrete => lumps(half, Vec3::splat(size), 0.46, true, cut.seed),
            PatternKind::Glass => {
                let sizes = [half.x, half.y, half.z].map(|h| if h == thinnest { h * 4.0 } else { size });
                lumps(half, Vec3::from_array(sizes), 0.48, false, cut.seed)
            }
            PatternKind::Wood => {
                let sizes = [half.x, half.y, half.z].map(|h| if h == longest { size * 3.0 } else { size * 0.5 });
                lumps(half, Vec3::from_array(sizes), 0.4, false, cut.seed)
            }
            PatternKind::Metal => {
                let sizes = [half.x, half.y, half.z].map(|h| if h == thinnest { h * 3.5 } else { size * 1.15 });
                lumps(half, Vec3::from_array(sizes), 0.3, false, cut.seed)
            }
        };
        let least = volume / lumps.len().max(1) as f32 * 1e-3;
        let mut numbers = vec![u32::MAX; lumps.len()];
        let (mut cells, mut mesh) = (Vec::new(), PatternMesh::default());
        for (lump, number) in lumps.iter().zip(&mut numbers) {
            let (volume, at) = lump.weigh();
            if volume < least {
                continue;
            }
            let mut points: Vec<Vec3> = Vec::new();
            for corner in lump.faces.iter().flat_map(|f| &f.corners) {
                let p = lump.points[*corner as usize] - at;
                if !points.iter().any(|q| (*q - p).length_squared() < 1e-10) {
                    points.push(p);
                }
            }
            let bounds = aero_math::Aabb::of(&points);
            let slim = 0.985;
            let shape = if cut.kind == PatternKind::Brick {
                Shape::Box { half: bounds.half() * slim }
            } else {
                points.iter_mut().for_each(|p| *p = *p * slim);
                match ConvexHull::from_points(&points) {
                    Ok(hull) => Shape::ConvexHull(hull.into()),
                    Err(_) => continue,
                }
            };
            *number = cells.len() as u32;
            let face = lump.faces.iter().map(|f| lump.measure(f).0.length()).sum::<f32>() * 0.25;
            show(&mut mesh, lump, *number, half, size);
            cells.push(PatternCell { at, volume, face, shape, half: bounds.half() });
        }
        let mut bonds = Vec::new();
        if cut.kind == PatternKind::Brick {
            bonds = touching(&lumps);
        } else {
            for (i, lump) in lumps.iter().enumerate() {
                for face in lump.faces.iter().filter(|f| f.other < OUTSIDE && f.other as usize > i) {
                    let (area, at) = lump.measure(face);
                    let size = area.length();
                    bonds.push(PatternBond { a: i as u32, b: face.other, area: size, at, normal: area / size.max(1e-12) });
                }
            }
        }
        let small = size * size * 0.002;
        bonds.retain_mut(|b| {
            (b.a, b.b) = (numbers[b.a as usize], numbers[b.b as usize]);
            b.a != u32::MAX && b.b != u32::MAX && b.area > small.min(thinnest * size * 0.05)
        });
        let mut starts = vec![0u32; cells.len() + 1];
        for b in &bonds {
            starts[b.a as usize + 1] += 1;
            starts[b.b as usize + 1] += 1;
        }
        for i in 1..starts.len() {
            starts[i] += starts[i - 1];
        }
        let mut next = starts.clone();
        let mut links = vec![0; bonds.len() * 2];
        for (i, b) in bonds.iter().enumerate() {
            for cell in [b.a, b.b] {
                links[next[cell as usize] as usize] = i as u32;
                next[cell as usize] += 1;
            }
        }
        Pattern { cut, cells, bonds, starts, links, mesh, is_plain: true }
    }

    /// The numbers of the bonds that a cell has.
    pub fn bonds_of(&self, cell: u32) -> &[u32] {
        &self.links[self.starts[cell as usize] as usize..self.starts[cell as usize + 1] as usize]
    }

    /// Groups the cells of `list` that still hang together. `health` is above 0 for bonds that hold.
    pub fn islands(&self, list: &[u32], health: &[f32]) -> Vec<Vec<u32>> {
        let mut open = vec![false; self.cells.len()];
        list.iter().for_each(|c| open[*c as usize] = true);
        let mut out = Vec::new();
        for first in list {
            if !std::mem::replace(&mut open[*first as usize], false) {
                continue;
            }
            let (mut island, mut at) = (vec![*first], 0);
            while at < island.len() {
                let cell = island[at];
                at += 1;
                for bond in self.bonds_of(cell) {
                    let b = &self.bonds[*bond as usize];
                    let other = if b.a == cell { b.b } else { b.a };
                    if health[*bond as usize] > 0.0 && std::mem::replace(&mut open[other as usize], false) {
                        island.push(other);
                    }
                }
            }
            island.sort_unstable();
            out.push(island);
        }
        out
    }
}

/// Outer faces keep the picture of the whole thing, and new ones get their own.
fn show(mesh: &mut PatternMesh, lump: &Lump, cell: u32, half: Vec3, size: f32) {
    for face in &lump.faces {
        let area = lump.measure(face).0;
        if area.length_squared() < 1e-14 {
            continue;
        }
        let normal = area.normalize();
        let first = mesh.positions.len() as u32;
        // A brick's inner sides are blocks' sides too.
        let outer = face.corners.iter().all(|c| {
            let p = lump.points[*c as usize];
            (normal * half).dot(normal) - p.dot(normal) < 1e-4 && [normal.x, normal.y, normal.z].iter().any(|n| n.abs() > 0.999)
        });
        for corner in &face.corners {
            let p = lump.points[*corner as usize];
            let uv = if outer {
                let q = Vec3::new(p.x / half.x, p.y / half.y, p.z / half.z) * 0.5;
                if normal.x.abs() > 0.9 {
                    Vec2::new(0.5 - q.z * normal.x, 0.5 - q.y)
                } else if normal.y.abs() > 0.9 {
                    Vec2::new(0.5 + q.x, 0.5 + q.z * normal.y)
                } else {
                    Vec2::new(0.5 + q.x * normal.z, 0.5 - q.y)
                }
            } else {
                let side = across(normal);
                Vec2::new(p.dot(side), p.dot(normal.cross(side))) / (size * 4.0)
            };
            mesh.positions.push(p);
            mesh.normals.push(normal);
            mesh.uvs.push(uv);
            mesh.cells.push((cell, !outer));
        }
        for k in 1..face.corners.len() as u32 - 1 {
            mesh.triangles.push([first, first + k, first + k + 1]);
        }
    }
}

/// Any direction along a face.
fn across(normal: Vec3) -> Vec3 {
    let other = if normal.x.abs() < 0.6 { Vec3::X } else { Vec3::Y };
    normal.cross(other).normalize()
}

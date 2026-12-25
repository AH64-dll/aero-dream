//! Triangles, cut into clusters that the GPU can cull one by one.
use crate::data::{fold, Cluster, MeshData, Vertex};
use crate::Result;
use aero_gpu::{Buffer, Commands, Geometry, Memory, Structure};
use aero_math::{Aabb, Vec2, Vec3, Vec4};
use std::collections::BTreeMap;

/// Triangles before they are cut.
#[derive(Clone, Default, Debug)]
pub struct Shape {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub triangles: Vec<[u32; 3]>,
}

pub const MOST_VERTICES: usize = 64;
pub const MOST_TRIANGLES: usize = 124;

#[derive(Default, Debug)]
pub struct Cut {
    pub vertices: Vec<Vertex>,
    pub clusters: Vec<Cluster>,
    pub corners: Vec<u32>,
    pub triangles: Vec<u32>,
    pub bounds: Aabb,
}

/// Rays need fewer triangles than eyes.
const MOST_RAY_TRIANGLES: usize = 20_000;

impl Cut {
    /// The triangles of the finest version that has no more than `most`, or of the coarsest there is, and its error.
    pub fn for_rays(&self, most: usize) -> (Vec<[u32; 3]>, f32) {
        let mut errors: Vec<f32> = self.clusters.iter().map(|c| c.own_error).collect();
        errors.sort_unstable_by(f32::total_cmp);
        errors.dedup();
        let has = |c: &Cluster, e: f32| c.own_error <= e && c.above_error > e;
        let count = |e: f32| self.clusters.iter().filter(|c| has(c, e)).map(|c| c.triangles as usize).sum::<usize>();
        let first = errors.partition_point(|e| count(*e) > most).min(errors.len().saturating_sub(1));
        let error = errors.get(first).copied().unwrap_or(0.0);
        let mut out = Vec::new();
        for c in self.clusters.iter().filter(|c| has(c, error)) {
            for t in 0..c.triangles {
                let packed = self.triangles[(c.first_triangle + t) as usize];
                out.push([0, 8, 16].map(|shift| self.corners[(c.first_vertex + (packed >> shift & 255)) as usize]));
            }
        }
        (out, error)
    }
}

/// A mesh on the GPU.
pub struct Mesh {
    pub data: MeshData,
    pub cluster_count: u32,
    pub bounds: Aabb,
    pub vertex_count: u32,
    /// Triangles that rays hit.
    pub ray_count: u32,
    pub structure: Option<Structure>,
    buffer: Buffer,
}

impl Shape {
    /// Cuts it. Neighbours stay together, so that clusters are small and can be hidden.
    pub fn cut(&self) -> Result<Cut> {
        let count = self.positions.len();
        if count == 0 || self.triangles.is_empty() {
            return Err("a shape without triangles".into());
        }
        if self.normals.len() != count || self.uvs.len() != count {
            return Err("a shape needs a normal and a uv for each vertex".into());
        }
        if self.triangles.iter().flatten().any(|i| *i as usize >= count) {
            return Err("a triangle uses a vertex that doesn't exist".into());
        }
        if !self.positions.iter().all(|p| p.is_finite()) {
            return Err("a vertex isn't at a finite place".into());
        }
        let mut vertices = Vec::with_capacity(count);
        for i in 0..count {
            let normal = self.normals[i].normalize_or(Vec3::Y);
            vertices.push(Vertex { position: self.positions[i], normal: fold(normal), uv: self.uvs[i] });
        }
        Ok(self.cut_packed(vertices))
    }

    /// Inputs already validated by the shape or model loader.
    pub(crate) fn cut_packed(&self, vertices: Vec<Vertex>) -> Cut {
        let bounds = Aabb::of(&self.positions);
        let mut out = Cut { vertices, bounds, ..Cut::default() };
        let places = self.places();
        let cone_works = self.is_closed(&places);
        self.cut_into(&mut out, &self.triangles, cone_works);
        self.add_levels(&mut out, &places, cone_works);
        out
    }

    /// Adds clusters of these triangles. They are drawn at any distance until something says otherwise.
    pub(crate) fn cut_into(&self, out: &mut Cut, all: &[[u32; 3]], cone_works: bool) {
        let order = self.order(all);
        let mut local: BTreeMap<u32, u32> = BTreeMap::new();
        let mut corners: Vec<u32> = Vec::new();
        let mut triangles: Vec<[u32; 3]> = Vec::new();
        for t in order {
            let three = all[t as usize];
            let new = (0..3).filter(|i| !local.contains_key(&three[*i]) && !three[..*i].contains(&three[*i])).count();
            if corners.len() + new > MOST_VERTICES || triangles.len() == MOST_TRIANGLES {
                self.close(out, &mut corners, &mut triangles, cone_works);
                local.clear();
            }
            let mut add = |v: u32| {
                *local.entry(v).or_insert_with(|| {
                    corners.push(v);
                    corners.len() as u32 - 1
                })
            };
            triangles.push([add(three[0]), add(three[1]), add(three[2])]);
        }
        self.close(out, &mut corners, &mut triangles, cone_works);
    }

    /// Triangles along a curve that visits near places one after another, and different directions apart.
    fn order(&self, triangles: &[[u32; 3]]) -> Vec<u32> {
        let bounds = triangles.iter().flatten().fold(Aabb::EMPTY, |b, v| {
            let p = self.positions[*v as usize];
            Aabb { min: b.min.min(p), max: b.max.max(p) }
        });
        let size = bounds.half().max_element().max(1e-9) * 2.0;
        let spread = |v: f32| {
            let mut n = (v.clamp(0.0, 1.0) * 1023.0) as u32;
            n = (n | n << 16) & 0x30000ff;
            n = (n | n << 8) & 0x300f00f;
            n = (n | n << 4) & 0x30c30c3;
            (n | n << 2) & 0x9249249
        };
        let mut keys: Vec<(u32, u32)> = Vec::with_capacity(triangles.len());
        for (i, t) in triangles.iter().enumerate() {
            let [a, b, c] = t.map(|v| self.positions[v as usize]);
            let middle = ((a + b + c) / 3.0 - bounds.min) / size;
            let n = (b - a).cross(c - a);
            let side = n.abs().max_element();
            let axis = if n.x.abs() == side { 0 } else if n.y.abs() == side { 2 } else { 4 };
            let negative = n.x + n.y + n.z < 0.0;
            // The direction comes first only for simple things. Rounder ones would fall apart.
            let way = if triangles.len() <= 12 * 2 { (axis + negative as u32) << 30 >> 1 } else { 0 };
            keys.push((way | spread(middle.x) | spread(middle.y) << 1 | spread(middle.z) << 2, i as u32));
        }
        keys.sort_unstable();
        keys.into_iter().map(|k| k.1).collect()
    }

    /// The first vertex at the place of each one. Vertices are split where normals or uvs differ.
    fn places(&self) -> Vec<u32> {
        let mut first: BTreeMap<[u32; 3], u32> = BTreeMap::new();
        let key = |p: &Vec3| [p.x + 0.0, p.y + 0.0, p.z + 0.0].map(f32::to_bits);
        let all = self.positions.iter().enumerate();
        all.map(|(i, p)| *first.entry(key(p)).or_insert(i as u32)).collect()
    }

    /// Whether every edge has a triangle on both sides, so that no back can be seen.
    fn is_closed(&self, places: &[u32]) -> bool {
        let mut edges: BTreeMap<(u32, u32), i32> = BTreeMap::new();
        for t in &self.triangles {
            let [a, b, c] = t.map(|v| places[v as usize]);
            for (a, b) in [(a, b), (b, c), (c, a)] {
                if a != b {
                    *edges.entry((a.min(b), a.max(b))).or_insert(0) += if a < b { 1 } else { -1 };
                }
            }
        }
        edges.values().all(|n| *n == 0)
    }

    fn close(&self, out: &mut Cut, corners: &mut Vec<u32>, triangles: &mut Vec<[u32; 3]>, cone_works: bool) {
        if triangles.is_empty() {
            return;
        }
        let points: Vec<Vec3> = corners.iter().map(|v| self.positions[*v as usize]).collect();
        let center = Aabb::of(&points).center();
        let radius = points.iter().map(|p| p.distance(center)).fold(0.0, f32::max) * 1.0001;
        let normals: Vec<Vec3> = triangles
            .iter()
            .map(|t| t.map(|i| points[i as usize]))
            .map(|[a, b, c]| (b - a).cross(c - a))
            .filter(|n| n.length_squared() > 0.0)
            .map(|n| n.normalize())
            .collect();
        let axis = normals.iter().fold(Vec3::ZERO, |sum, n| sum + *n).normalize_or(Vec3::Y);
        let least = normals.iter().map(|n| n.dot(axis)).fold(1.0, f32::min);
        let sine = if cone_works && least > 0.1 { (1.0 - least * least).max(0.0).sqrt() } else { 1.0 };
        out.clusters.push(Cluster {
            sphere: center.extend(radius),
            cone: axis.extend(sine),
            first_vertex: out.corners.len() as u32,
            first_triangle: out.triangles.len() as u32,
            vertices: corners.len() as u32,
            triangles: triangles.len() as u32,
            own: center.extend(radius),
            above: Vec4::ZERO,
            own_error: 0.0,
            above_error: f32::MAX,
        });
        out.corners.append(corners);
        out.triangles.extend(triangles.drain(..).map(|[a, b, c]| a | b << 8 | c << 16));
    }
}

impl Mesh {
    pub fn upload(c: &mut Commands, cut: &Cut) -> Result<Mesh> {
        fn bytes<T>(all: &[T]) -> u64 {
            (all.len() * std::mem::size_of::<T>()) as u64
        }
        let (rays, ray_error) = cut.for_rays(MOST_RAY_TRIANGLES);
        let sizes = [bytes(&cut.vertices), bytes(&cut.clusters), bytes(&cut.corners), bytes(&cut.triangles), bytes(&rays)];
        let mut starts = [0u64; 5];
        let mut size = 0u64;
        for (start, bytes) in starts.iter_mut().zip(sizes) {
            *start = size.next_multiple_of(16);
            size = *start + bytes;
        }
        let buffer = c.gpu.buffer(size, Memory::Gpu)?;
        let room = c.room(size)?;
        room.write(starts[0], &cut.vertices);
        room.write(starts[1], &cut.clusters);
        room.write(starts[2], &cut.corners);
        room.write(starts[3], &cut.triangles);
        room.write(starts[4], &rays);
        c.copy(&room, &buffer, 0);
        c.barrier(Commands::COPY, Commands::ALL);
        let [vertices, clusters, corners, triangles, ray_corners] = starts.map(|s| buffer.address + s);
        let data = MeshData { vertices, clusters, corners, triangles, rays: ray_corners, ray_error, pad: 0.0 };
        let (vertex_count, ray_count) = (cut.vertices.len() as u32, rays.len() as u32);
        let mut mesh = Mesh { data, cluster_count: cut.clusters.len() as u32, bounds: cut.bounds, vertex_count, ray_count, structure: None, buffer };
        if c.gpu.has_ray_query {
            let mut list = [(mesh.geometry(data.vertices), None)];
            c.build(&mut list, false)?;
            mesh.structure = list[0].1;
        }
        Ok(mesh)
    }

    /// Its triangles for rays, with these vertices.
    pub fn geometry(&self, vertices: u64) -> Geometry {
        let stride = std::mem::size_of::<Vertex>() as u32;
        Geometry::Triangles { vertices, stride, vertex_count: self.vertex_count, corners: self.data.rays, count: self.ray_count }
    }

    pub fn destroy(self, gpu: &mut aero_gpu::Gpu) {
        if let Some(structure) = self.structure {
            gpu.destroy_structure(structure);
        }
        gpu.destroy_buffer(&self.buffer);
    }
}

#[cfg(test)]
mod tests {
    use crate::shapes::{make, BUILT_IN};

    #[test]
    fn cuts_keep_every_triangle() {
        for name in BUILT_IN {
            let shape = make(name).unwrap();
            let cut = shape.cut().unwrap();
            let mut all: Vec<[u32; 3]> = Vec::new();
            for c in &cut.clusters {
                if all.len() == shape.triangles.len() {
                    break;
                }
                assert!(c.vertices <= 64 && c.triangles <= 124 && c.vertices >= 3, "{name}");
                for t in 0..c.triangles {
                    let packed = cut.triangles[(c.first_triangle + t) as usize];
                    let corner = |i: u32| {
                        let local = packed >> (8 * i) & 255;
                        assert!(local < c.vertices);
                        cut.corners[(c.first_vertex + local) as usize]
                    };
                    let three = [corner(0), corner(1), corner(2)];
                    for v in three {
                        let p = cut.vertices[v as usize].position;
                        assert!(p.distance(c.sphere.xyz()) <= c.sphere.w + 1e-4, "{name}");
                    }
                    all.push(three);
                }
            }
            let mut wanted = shape.triangles.clone();
            wanted.sort_unstable();
            all.sort_unstable();
            assert_eq!(all, wanted, "{name}");
            // Normals point the same way as the triangles do.
            for t in &shape.triangles {
                let [a, b, c] = t.map(|v| shape.positions[v as usize]);
                let n = (b - a).cross(c - a);
                let mean = t.iter().fold(aero_math::Vec3::ZERO, |s, v| s + shape.normals[*v as usize]);
                assert!(n.dot(mean) > 0.0, "{name}: {t:?}");
            }
            assert_eq!(shape.is_closed(&shape.places()), name != "plane", "{name}");
        }
    }

    /// From any distance: no holes, everything still the right way out, and less to draw.
    #[test]
    fn levels_have_no_holes() {
        for name in ["sphere", "capsule", "cylinder", "cone"] {
            let shape = make(name).unwrap();
            let cut = shape.cut().unwrap();
            let places = shape.places();
            let mut counts = Vec::new();
            let mut volumes = Vec::new();
            for step in 0..40 {
                // An eye that also gets inside of some spheres but not of others.
                let eye = aero_math::Vec3::new(0.3, 0.2, 1.0) * (0.3 * 1.25f32.powi(step));
                let is_fine = |s: aero_math::Vec4, error: f32| error * 300.0 <= (s.xyz().distance(eye) - s.w).max(0.05);
                let mut edges = std::collections::BTreeMap::new();
                let (mut count, mut volume) = (0, 0.0);
                for c in &cut.clusters {
                    if !is_fine(c.own, c.own_error) || is_fine(c.above, c.above_error) {
                        continue;
                    }
                    for t in 0..c.triangles {
                        let packed = cut.triangles[(c.first_triangle + t) as usize];
                        let corner = |i: u32| cut.corners[(c.first_vertex + (packed >> (8 * i) & 255)) as usize];
                        let three = [corner(0), corner(1), corner(2)];
                        let p = three.map(|v| cut.vertices[v as usize].position);
                        volume += p[0].dot(p[1].cross(p[2])) / 6.0;
                        count += 1;
                        for i in 0..3 {
                            let edge = (places[three[i] as usize], places[three[(i + 1) % 3] as usize]);
                            *edges.entry(edge).or_insert(0) += 1;
                        }
                    }
                }
                for (edge, n) in &edges {
                    assert_eq!(edges.get(&(edge.1, edge.0)), Some(n), "{name} has a hole at step {step}");
                }
                counts.push(count);
                volumes.push(volume);
            }
            println!("{name}: {counts:?}, volume {} to {}", volumes[0], volumes[39]);
            assert!(counts[39] * 4 <= counts[0], "{name}: {counts:?}");
            assert!((volumes[39] / volumes[0] - 1.0).abs() < 0.25, "{name}: {volumes:?}");
        }
    }
}

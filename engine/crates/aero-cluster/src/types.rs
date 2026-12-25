//! Shader-matching vertex/cluster structs, input `Shape`, and output `Cut`.
use aero_math::{Aabb, Vec2, Vec3, Vec4};
use std::fmt;

/// Maximum unique vertices in one GPU cluster.
pub const MOST_VERTICES: usize = 64;
/// Maximum triangles in one GPU cluster (local indices fit in 8 bits).
pub const MOST_TRIANGLES: usize = 124;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClusterError {
    pub message: String,
}

impl ClusterError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into() }
    }
}

impl fmt::Display for ClusterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ClusterError {}

pub type Result<T> = std::result::Result<T, ClusterError>;

/// Shader vertex layout (24 bytes): matches `shaders/render/frame.glsl` field for field.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vertex {
    pub position: Vec3,
    pub normal: u32,
    pub uv: Vec2,
}

/// Shader cluster layout (88 bytes): matches `shaders/render/frame.glsl` field for field.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cluster {
    pub sphere: Vec4,
    pub cone: Vec4,
    pub first_vertex: u32,
    pub first_triangle: u32,
    pub vertices: u32,
    pub triangles: u32,
    pub own: Vec4,
    pub above: Vec4,
    pub own_error: f32,
    pub above_error: f32,
}

/// A unit vector packed as two signed 16-bit octahedral coordinates.
#[inline]
pub fn fold(n: Vec3) -> u32 {
    let k = 1.0 / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-20);
    let (mut x, mut y) = (n.x * k, n.y * k);
    if n.z < 0.0 {
        let sx = if x >= 0.0 { 1.0 } else { -1.0 };
        let sy = if y >= 0.0 { 1.0 } else { -1.0 };
        (x, y) = ((1.0 - y.abs()) * sx, (1.0 - x.abs()) * sy);
    }
    let q = |v: f32| (v.clamp(-1.0, 1.0) * 32767.0).round() as i32 as u32 & 0xffff;
    q(x) | (q(y) << 16)
}

/// Unpacks an octahedral normal encoded by [`fold`].
#[inline]
pub fn unfold(packed: u32) -> Vec3 {
    let x = ((packed & 0xffff) as u16 as i16) as f32 / 32767.0;
    let y = (((packed >> 16) & 0xffff) as u16 as i16) as f32 / 32767.0;
    let z = 1.0 - x.abs() - y.abs();
    let (mut rx, mut ry) = (x, y);
    if z < 0.0 {
        let sx = if rx >= 0.0 { 1.0 } else { -1.0 };
        let sy = if ry >= 0.0 { 1.0 } else { -1.0 };
        (rx, ry) = ((1.0 - y.abs()) * sx, (1.0 - x.abs()) * sy);
    }
    Vec3::new(rx, ry, z).normalize_or(Vec3::Y)
}

/// Triangles and optional per-vertex/per-triangle attributes before cutting.
#[derive(Clone, Default, Debug)]
pub struct Shape {
    pub positions: Vec<Vec3>,
    pub normals: Vec<Vec3>,
    pub uvs: Vec<Vec2>,
    pub triangles: Vec<[u32; 3]>,
    /// Optional per-vertex linear RGBA colors (length 0 or `positions.len()`).
    pub colors: Vec<Vec4>,
    /// Optional per-triangle material id (length 0 or `triangles.len()`).
    pub materials: Vec<u32>,
    /// Optional per-vertex skin joint indices (length 0 or `positions.len()`).
    pub joints: Vec<[u16; 4]>,
    /// Optional per-vertex skin weights (length 0 or `positions.len()`).
    pub weights: Vec<Vec4>,
    /// When true, only level 0 is emitted so morph target deltas stay valid.
    pub has_morphs: bool,
    /// When true, disconnected foliage cards are thinned and widened to keep coverage.
    pub is_foliage: bool,
}

impl Shape {
    pub fn new(
        positions: Vec<Vec3>,
        normals: Vec<Vec3>,
        uvs: Vec<Vec2>,
        triangles: Vec<[u32; 3]>,
    ) -> Self {
        Self { positions, normals, uvs, triangles, ..Self::default() }
    }

    pub fn validate(&self) -> Result<()> {
        let count = self.positions.len();
        if count == 0 || self.triangles.is_empty() {
            return Err(ClusterError::new("a shape without triangles"));
        }
        if self.normals.len() != count || self.uvs.len() != count {
            return Err(ClusterError::new("a shape needs a normal and a uv for each vertex"));
        }
        if !self.colors.is_empty() && self.colors.len() != count {
            return Err(ClusterError::new("vertex color count does not match positions"));
        }
        if !self.materials.is_empty() && self.materials.len() != self.triangles.len() {
            return Err(ClusterError::new("triangle material count does not match triangles"));
        }
        if !self.joints.is_empty() || !self.weights.is_empty() {
            if self.joints.len() != count || self.weights.len() != count {
                return Err(ClusterError::new("skin joints and weights must match vertex count"));
            }
        }
        for p in &self.positions {
            if !p.is_finite() {
                return Err(ClusterError::new("a vertex isn't at a finite place"));
            }
        }
        let max_v = count as u32;
        for t in &self.triangles {
            if t[0] >= max_v || t[1] >= max_v || t[2] >= max_v {
                return Err(ClusterError::new("a triangle uses a vertex that doesn't exist"));
            }
        }
        Ok(())
    }

    /// Cuts and simplifies on a single thread (deterministic).
    pub fn cut(&self) -> Result<Cut> {
        let pool = aero_jobs::Pool::new(1);
        self.cut_parallel(&pool)
    }

    /// Cuts and simplifies in parallel on `pool`; output is bit-identical for any thread count.
    pub fn cut_parallel(&self, pool: &aero_jobs::Pool) -> Result<Cut> {
        self.validate()?;
        let count = self.positions.len();
        let mut vertices = Vec::with_capacity(count);
        let mut norm_clean = Vec::with_capacity(count);
        let mut uv_clean = Vec::with_capacity(count);
        for i in 0..count {
            let n_raw = self.normals[i];
            let n = if n_raw.is_finite() { n_raw.normalize_or(Vec3::Y) } else { Vec3::Y };
            let uv_raw = self.uvs[i];
            let uv = if uv_raw.is_finite() { uv_raw } else { Vec2::ZERO };
            norm_clean.push(n);
            uv_clean.push(uv);
            vertices.push(Vertex { position: self.positions[i], normal: fold(n), uv });
        }
        let colors: Vec<Vec4> = self
            .colors
            .iter()
            .map(|c| {
                if c.is_finite() {
                    Vec4::new(
                        c.x.clamp(0.0, 1.0),
                        c.y.clamp(0.0, 1.0),
                        c.z.clamp(0.0, 1.0),
                        c.w.clamp(0.0, 1.0),
                    )
                } else {
                    Vec4::ONE
                }
            })
            .collect();
        let (joints, weights) = clean_skin(&self.joints, &self.weights);
        let mats = if self.materials.is_empty() {
            vec![0u32; self.triangles.len()]
        } else {
            self.materials.clone()
        };
        Ok(self.cut_clean(vertices, norm_clean, uv_clean, colors, joints, weights, mats, pool))
    }

    #[allow(clippy::too_many_arguments)]
    fn cut_clean(
        &self,
        vertices: Vec<Vertex>,
        normals: Vec<Vec3>,
        uvs: Vec<Vec2>,
        colors: Vec<Vec4>,
        joints: Vec<[u16; 4]>,
        weights: Vec<Vec4>,
        mats: Vec<u32>,
        pool: &aero_jobs::Pool,
    ) -> Cut {
        let bounds = Aabb::of(&self.positions);
        let mut out = Cut {
            vertices,
            bounds,
            colors,
            joints,
            weights,
            morph_level0_only: self.has_morphs,
            levels: 1,
            ..Cut::default()
        };
        let places = crate::cut::compute_places(&self.positions, pool);
        let cone_works = crate::cut::is_closed_mesh(&self.triangles, &places, pool);
        let level0_mats = crate::cut::cut_initial(
            &self.positions,
            &self.triangles,
            &mats,
            cone_works,
            &mut out,
            pool,
        );
        out.cluster_materials = level0_mats;
        if !self.has_morphs {
            let mut work = crate::levels::WorkMesh {
                positions: self.positions.clone(),
                normals,
                uvs,
                colors: out.colors.clone(),
                joints: out.joints.clone(),
                weights: out.weights.clone(),
                places,
                is_seam: Vec::new(),
                is_foliage: self.is_foliage,
                cone_works,
            };
            work.mark_seams();
            let lvls = crate::levels::add_levels(&mut work, &mut out, pool);
            out.levels = lvls;
        }
        out
    }
}

fn clean_skin(joints: &[[u16; 4]], weights: &[Vec4]) -> (Vec<[u16; 4]>, Vec<Vec4>) {
    if joints.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let mut wout = Vec::with_capacity(weights.len());
    for &w in weights {
        let arr = w.to_array();
        let mut c = [0.0f32; 4];
        let mut sum = 0.0f32;
        for i in 0..4 {
            if arr[i].is_finite() && arr[i] > 0.0 {
                c[i] = arr[i];
                sum += arr[i];
            }
        }
        if sum > 0.0 {
            wout.push(Vec4::new(c[0] / sum, c[1] / sum, c[2] / sum, c[3] / sum));
        } else {
            wout.push(Vec4::new(1.0, 0.0, 0.0, 0.0));
        }
    }
    (joints.to_vec(), wout)
}

/// Output clusters and packed word buffers ready for direct GPU upload.
#[derive(Clone, Default, Debug)]
pub struct Cut {
    pub vertices: Vec<Vertex>,
    pub clusters: Vec<Cluster>,
    pub corners: Vec<u32>,
    pub triangles: Vec<u32>,
    pub bounds: Aabb,
    /// One material id per cluster (parallel to `clusters`).
    pub cluster_materials: Vec<u32>,
    /// Kept per-vertex colors when the input shape provided them (parallel to `vertices`).
    pub colors: Vec<Vec4>,
    /// Kept per-vertex skin joints when the input shape was skinned (parallel to `vertices`).
    pub joints: Vec<[u16; 4]>,
    /// Kept per-vertex skin weights when the input shape was skinned (parallel to `vertices`).
    pub weights: Vec<Vec4>,
    /// Number of LOD levels generated (`1` when `morph_level0_only` is true or mesh is tiny).
    pub levels: u32,
    /// True when morph targets restricted this mesh to level 0 only.
    pub morph_level0_only: bool,
}

impl Cut {
    /// Returns the three global vertex indices for triangle `tri` inside `cluster`.
    #[inline]
    pub fn triangle_vertices(&self, cluster: &Cluster, tri: u32) -> [u32; 3] {
        let packed = self.triangles[(cluster.first_triangle + tri) as usize];
        let base = cluster.first_vertex as usize;
        [
            self.corners[base + (packed & 255) as usize],
            self.corners[base + ((packed >> 8) & 255) as usize],
            self.corners[base + ((packed >> 16) & 255) as usize],
        ]
    }

    /// Selects the active cluster indices matching `is_fine(sphere, error)`.
    pub fn select_clusters(&self, is_fine: impl Fn(Vec4, f32) -> bool) -> Vec<usize> {
        let mut out = Vec::new();
        for (i, c) in self.clusters.iter().enumerate() {
            if is_fine(c.own, c.own_error) && !is_fine(c.above, c.above_error) {
                out.push(i);
            }
        }
        out
    }

    /// Checks whether clusters chosen by `is_fine` form a closed oriented surface by exact position.
    pub fn is_watertight_at(&self, is_fine: impl Fn(Vec4, f32) -> bool) -> bool {
        let mut edges: std::collections::BTreeMap<([u32; 3], [u32; 3]), i32> =
            std::collections::BTreeMap::new();
        let pos_key = |v: u32| {
            let p = self.vertices[v as usize].position;
            [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits(), (p.z + 0.0).to_bits()]
        };
        for c in &self.clusters {
            if !is_fine(c.own, c.own_error) || is_fine(c.above, c.above_error) {
                continue;
            }
            for t in 0..c.triangles {
                let tri = self.triangle_vertices(c, t);
                let k = [pos_key(tri[0]), pos_key(tri[1]), pos_key(tri[2])];
                for i in 0..3 {
                    let a = k[i];
                    let b = k[(i + 1) % 3];
                    if a == b {
                        continue;
                    }
                    if a < b {
                        *edges.entry((a, b)).or_insert(0) += 1;
                    } else {
                        *edges.entry((b, a)).or_insert(0) -= 1;
                    }
                }
            }
        }
        edges.values().all(|&n| n == 0)
    }

    /// Updates cluster bounding spheres in place from newly skinned vertex positions.
    pub fn update_cluster_bounds(&mut self, posed_positions: &[Vec3]) {
        for c in &mut self.clusters {
            let base = c.first_vertex as usize;
            let count = c.vertices as usize;
            let mut bb = Aabb::EMPTY;
            for &v in &self.corners[base..base + count] {
                if let Some(&p) = posed_positions.get(v as usize) {
                    bb.min = bb.min.min(p);
                    bb.max = bb.max.max(p);
                }
            }
            let center = bb.center();
            let mut r2 = 0.0f32;
            for &v in &self.corners[base..base + count] {
                if let Some(&p) = posed_positions.get(v as usize) {
                    r2 = r2.max((p - center).length_squared());
                }
            }
            c.sphere = center.extend(r2.sqrt() * 1.0001);
            c.cone = Vec4::ONE;
        }
    }
}

/// Deterministic 3-element canonical position key (`-0.0` normalized to `+0.0`).
#[inline]
pub(crate) fn pos_bits(p: Vec3) -> [u32; 3] {
    [(p.x + 0.0).to_bits(), (p.y + 0.0).to_bits(), (p.z + 0.0).to_bits()]
}

#[inline]
pub(crate) fn hash_pos_key(k: [u32; 3]) -> u64 {
    let mut h = (k[0] as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    h ^= (k[1] as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h ^= (k[2] as u64).wrapping_mul(0x94D0_49BB_1331_11EB);
    h ^ (h >> 30)
}

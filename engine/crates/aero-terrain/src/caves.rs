//! Optional SDF cave and overhang volume extracted via smooth dual-vertex Surface Nets.
use aero_math::{Vec2, Vec3};
use aero_render::Shape;

/// 3D signed distance field (`< 0` = solid rock, `> 0` = open air).
#[derive(Clone, Debug)]
pub struct CaveVolume {
    pub origin: Vec3,
    pub voxel: f32,
    pub dims: [usize; 3],
    pub sdf: Vec<f32>,
}

const CUBE_CORNERS: [[usize; 3]; 8] = [
    [0, 0, 0], [1, 0, 0], [0, 1, 0], [1, 1, 0],
    [0, 0, 1], [1, 0, 1], [0, 1, 1], [1, 1, 1],
];

const CUBE_EDGES: [[usize; 2]; 12] = [
    [0, 1], [2, 3], [4, 5], [6, 7],
    [0, 2], [1, 3], [4, 6], [5, 7],
    [0, 4], [1, 5], [2, 6], [3, 7],
];

impl CaveVolume {
    /// Creates a volume filled with solid rock (`sdf = -10.0`).
    pub fn new_solid(origin: Vec3, voxel: f32, dims: [usize; 3]) -> Self {
        let d = [dims[0].clamp(4, 128), dims[1].clamp(4, 128), dims[2].clamp(4, 128)];
        Self { origin, voxel: voxel.max(0.05), dims: d, sdf: vec![-10.0; d[0] * d[1] * d[2]] }
    }

    /// Creates a volume filled with air (`sdf = +10.0`).
    pub fn new_air(origin: Vec3, voxel: f32, dims: [usize; 3]) -> Self {
        let d = [dims[0].clamp(4, 128), dims[1].clamp(4, 128), dims[2].clamp(4, 128)];
        Self { origin, voxel: voxel.max(0.05), dims: d, sdf: vec![10.0; d[0] * d[1] * d[2]] }
    }

    #[inline]
    pub fn idx(&self, x: usize, y: usize, z: usize) -> usize {
        (z * self.dims[1] + y) * self.dims[0] + x
    }

    #[inline]
    fn world_pos(&self, x: usize, y: usize, z: usize) -> Vec3 {
        self.origin + Vec3::new(x as f32, y as f32, z as f32) * self.voxel
    }

    /// Unions a solid rock box (`min..=max`) for overhangs/arches.
    pub fn add_solid_box(&mut self, mn: Vec3, mx: Vec3) {
        let c = (mn + mx) * 0.5;
        let h = (mx - mn) * 0.5;
        for z in 0..self.dims[2] {
            for y in 0..self.dims[1] {
                for x in 0..self.dims[0] {
                    let p = self.world_pos(x, y, z) - c;
                    let q = p.abs() - h;
                    let out = Vec3::new(q.x.max(0.0), q.y.max(0.0), q.z.max(0.0)).length();
                    let d = out + q.x.max(q.y.max(q.z)).min(0.0);
                    let i = self.idx(x, y, z);
                    self.sdf[i] = self.sdf[i].min(d);
                }
            }
        }
    }

    /// Carves an air sphere (positive SDF) out of rock.
    pub fn carve_sphere(&mut self, center: Vec3, radius: f32) {
        let r = radius.max(0.1);
        for z in 0..self.dims[2] {
            for y in 0..self.dims[1] {
                for x in 0..self.dims[0] {
                    let air_d = r - (self.world_pos(x, y, z) - center).length();
                    let i = self.idx(x, y, z);
                    self.sdf[i] = self.sdf[i].max(air_d);
                }
            }
        }
    }

    /// Carves a capsule tunnel between `a` and `b` with radius `radius`.
    pub fn carve_capsule(&mut self, a: Vec3, b: Vec3, radius: f32) {
        let ab = b - a;
        let len_sq = ab.length_squared().max(1e-6);
        let r = radius.max(0.1);
        for z in 0..self.dims[2] {
            for y in 0..self.dims[1] {
                for x in 0..self.dims[0] {
                    let p = self.world_pos(x, y, z);
                    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
                    let air_d = r - (p - (a + ab * t)).length();
                    let i = self.idx(x, y, z);
                    self.sdf[i] = self.sdf[i].max(air_d);
                }
            }
        }
    }

    /// Adds a solid sphere (negative SDF) for boulders/pillars.
    pub fn add_solid_sphere(&mut self, center: Vec3, radius: f32) {
        let r = radius.max(0.1);
        for z in 0..self.dims[2] {
            for y in 0..self.dims[1] {
                for x in 0..self.dims[0] {
                    let d = (self.world_pos(x, y, z) - center).length() - r;
                    let i = self.idx(x, y, z);
                    self.sdf[i] = self.sdf[i].min(d);
                }
            }
        }
    }

    pub fn sample_trilinear(&self, p: Vec3) -> f32 {
        let [nx, ny, nz] = self.dims;
        let gx = ((p.x - self.origin.x) / self.voxel).clamp(0.0, (nx - 1) as f32);
        let gy = ((p.y - self.origin.y) / self.voxel).clamp(0.0, (ny - 1) as f32);
        let gz = ((p.z - self.origin.z) / self.voxel).clamp(0.0, (nz - 1) as f32);
        let x0 = (gx.floor() as usize).min(nx - 2);
        let y0 = (gy.floor() as usize).min(ny - 2);
        let z0 = (gz.floor() as usize).min(nz - 2);
        let (fx, fy, fz) = (gx - x0 as f32, gy - y0 as f32, gz - z0 as f32);
        let s = |dx, dy, dz| self.sdf[self.idx(x0 + dx, y0 + dy, z0 + dz)];
        let c00 = s(0, 0, 0) + (s(1, 0, 0) - s(0, 0, 0)) * fx;
        let c10 = s(0, 1, 0) + (s(1, 1, 0) - s(0, 1, 0)) * fx;
        let c01 = s(0, 0, 1) + (s(1, 0, 1) - s(0, 0, 1)) * fx;
        let c11 = s(0, 1, 1) + (s(1, 1, 1) - s(0, 1, 1)) * fx;
        let c0 = c00 + (c10 - c00) * fy;
        let c1 = c01 + (c11 - c01) * fy;
        c0 + (c1 - c0) * fz
    }

    pub fn normal_at(&self, p: Vec3) -> Vec3 {
        let e = self.voxel * 0.5;
        Vec3::new(
            self.sample_trilinear(p + Vec3::X * e) - self.sample_trilinear(p - Vec3::X * e),
            self.sample_trilinear(p + Vec3::Y * e) - self.sample_trilinear(p - Vec3::Y * e),
            self.sample_trilinear(p + Vec3::Z * e) - self.sample_trilinear(p - Vec3::Z * e),
        )
        .normalize_or(Vec3::Y)
    }

    /// Extracts a smooth manifold triangle mesh via dual-vertex Surface Nets.
    pub fn mesh_surface_nets(&self) -> Shape {
        let [nx, ny, nz] = self.dims;
        let (cx, cy, cz) = (nx - 1, ny - 1, nz - 1);
        let mut cell_vert = vec![u32::MAX; cx * cy * cz];
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();

        for z in 0..cz {
            for y in 0..cy {
                for x in 0..cx {
                    let mut vals = [0.0f32; 8];
                    let mut neg = 0u32;
                    for (k, o) in CUBE_CORNERS.iter().enumerate() {
                        vals[k] = self.sdf[self.idx(x + o[0], y + o[1], z + o[2])];
                        if vals[k] < 0.0 { neg += 1; }
                    }
                    if neg == 0 || neg == 8 { continue; }
                    let mut acc = Vec3::ZERO;
                    let mut cnt = 0.0f32;
                    for &[a, b] in &CUBE_EDGES {
                        if (vals[a] < 0.0) != (vals[b] < 0.0) {
                            let denom = (vals[a] - vals[b]).abs().max(1e-6);
                            let t = (vals[a].abs() / denom).clamp(0.0, 1.0);
                            let pa = CUBE_CORNERS[a];
                            let pb = CUBE_CORNERS[b];
                            acc += Vec3::new(
                                pa[0] as f32 + (pb[0] as f32 - pa[0] as f32) * t,
                                pa[1] as f32 + (pb[1] as f32 - pa[1] as f32) * t,
                                pa[2] as f32 + (pb[2] as f32 - pa[2] as f32) * t,
                            );
                            cnt += 1.0;
                        }
                    }
                    let local = (acc / cnt.max(1.0)) + Vec3::new(x as f32, y as f32, z as f32);
                    let pos = self.origin + local * self.voxel;
                    let id = positions.len() as u32;
                    cell_vert[(z * cy + y) * cx + x] = id;
                    positions.push(pos);
                    normals.push(self.normal_at(pos));
                    uvs.push(Vec2::new(pos.x * 0.25, pos.z * 0.25));
                }
            }
        }

        let mut triangles = Vec::new();
        let mut emit = |a: u32, b: u32, c: u32, d: u32, flip: bool| {
            if a == u32::MAX || b == u32::MAX || c == u32::MAX || d == u32::MAX { return; }
            if flip {
                triangles.push([a, c, b]);
                triangles.push([a, d, c]);
            } else {
                triangles.push([a, b, c]);
                triangles.push([a, c, d]);
            }
        };
        let cv = |x: usize, y: usize, z: usize| cell_vert[(z * cy + y) * cx + x];

        // Emit one quad per sign-changing interior grid edge.
        for z in 1..cz {
            for y in 1..cy {
                for x in 0..cx {
                    let s0 = self.sdf[self.idx(x, y, z)] < 0.0;
                    let s1 = self.sdf[self.idx(x + 1, y, z)] < 0.0;
                    if s0 != s1 {
                        emit(cv(x, y - 1, z - 1), cv(x, y, z - 1), cv(x, y, z), cv(x, y - 1, z), !s0);
                    }
                }
            }
        }
        for z in 1..cz {
            for y in 0..cy {
                for x in 1..cx {
                    let s0 = self.sdf[self.idx(x, y, z)] < 0.0;
                    let s1 = self.sdf[self.idx(x, y + 1, z)] < 0.0;
                    if s0 != s1 {
                        emit(cv(x - 1, y, z - 1), cv(x - 1, y, z), cv(x, y, z), cv(x, y, z - 1), !s0);
                    }
                }
            }
        }
        for z in 0..cz {
            for y in 1..cy {
                for x in 1..cx {
                    let s0 = self.sdf[self.idx(x, y, z)] < 0.0;
                    let s1 = self.sdf[self.idx(x, y, z + 1)] < 0.0;
                    if s0 != s1 {
                        emit(cv(x - 1, y - 1, z), cv(x, y - 1, z), cv(x, y, z), cv(x - 1, y, z), !s0);
                    }
                }
            }
        }
        Shape { positions, normals, uvs, triangles, ..Default::default() }
    }
}

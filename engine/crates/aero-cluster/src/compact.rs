//! Quantized, cluster-local GPU geometry packing (12 B vertex, 112 B cluster, 3 B/triangle).
//!
//! Eliminates the separate `corners` index indirection buffer for static meshes so a
//! 10 million triangle scene fits well under 250 MB on the GPU.
use crate::types::{unfold, Cluster, Cut, Vertex};
use aero_math::{Aabb, Vec2, Vec3, Vec4};

/// Quantized cluster-local vertex (12 bytes):
/// - `pos`: 16-bit per axis inside the owning cluster's AABB (6 B)
/// - `normal`: signed 8-bit octahedral coordinates `snorm8x2` (2 B)
/// - `uv`: 16-bit per axis inside the owning cluster's UV box (4 B)
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompactVertex {
    pub pos: [u16; 3],
    pub normal: [i8; 2],
    pub uv: [u16; 2],
}

/// Compact cluster descriptor (112 bytes, 16-byte aligned scalar layout).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CompactCluster {
    pub sphere: Vec4,
    pub own: Vec4,
    pub above: Vec4,
    pub pos_min: [f32; 3],
    pub own_error: f32,
    pub pos_scale: [f32; 3],
    pub above_error: f32,
    pub uv_min: [f32; 2],
    pub uv_scale: [f32; 2],
    pub first_vertex: u32,
    pub first_tri_byte: u32,
    /// Octahedral cone axis XYZ and sine limit packed as `snorm8x4`.
    pub cone_packed: u32,
    /// `vertices | (triangles << 8)`.
    pub counts: u32,
}

impl CompactCluster {
    #[inline]
    pub fn vertex_count(self) -> u32 {
        self.counts & 0xFF
    }
    #[inline]
    pub fn triangle_count(self) -> u32 {
        (self.counts >> 8) & 0xFF
    }
}

/// Memory breakdown in bytes for a packed `CompactCut`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompactBytes {
    pub vertices: usize,
    pub clusters: usize,
    pub triangles: usize,
    pub colors: usize,
    pub joints: usize,
    pub weights: usize,
    pub total: usize,
}

/// Self-contained quantized cluster representation with zero `corners` buffer.
#[derive(Clone, Debug, Default)]
pub struct CompactCut {
    pub vertices: Vec<CompactVertex>,
    pub clusters: Vec<CompactCluster>,
    /// Packed 3-byte triangles (`[u8; 3]` per tri) stored in `u32` words with 1 trailing pad word.
    pub triangles: Vec<u32>,
    pub cluster_materials: Vec<u32>,
    /// Optional per-cluster-vertex RGBA8 colors (length 0 or `vertices.len()`).
    pub colors: Vec<[u8; 4]>,
    /// Optional per-cluster-vertex skin joints (length 0 or `vertices.len()`).
    pub joints: Vec<[u16; 4]>,
    /// Optional per-cluster-vertex normalized skin weights (length 0 or `vertices.len()`).
    pub weights: Vec<[u16; 4]>,
    pub bounds: Aabb,
    pub levels: u32,
    pub morph_level0_only: bool,
    pub triangle_count: u32,
}

/// Packs a unit normal into signed 8-bit octahedral coordinates (`snorm8x2`).
#[inline]
pub fn fold_oct8(n: Vec3) -> [i8; 2] {
    let k = 1.0 / (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-20);
    let (mut x, mut y) = (n.x * k, n.y * k);
    if n.z < 0.0 {
        let sx = if x >= 0.0 { 1.0 } else { -1.0 };
        let sy = if y >= 0.0 { 1.0 } else { -1.0 };
        (x, y) = ((1.0 - y.abs()) * sx, (1.0 - x.abs()) * sy);
    }
    [
        (x.clamp(-1.0, 1.0) * 127.0).round() as i8,
        (y.clamp(-1.0, 1.0) * 127.0).round() as i8,
    ]
}

/// Unpacks a signed 8-bit octahedral normal encoded by [`fold_oct8`].
#[inline]
pub fn unfold_oct8(e: [i8; 2]) -> Vec3 {
    let x = (e[0] as f32 / 127.0).clamp(-1.0, 1.0);
    let y = (e[1] as f32 / 127.0).clamp(-1.0, 1.0);
    let z = 1.0 - x.abs() - y.abs();
    let (mut rx, mut ry) = (x, y);
    if z < 0.0 {
        let sx = if rx >= 0.0 { 1.0 } else { -1.0 };
        let sy = if ry >= 0.0 { 1.0 } else { -1.0 };
        (rx, ry) = ((1.0 - y.abs()) * sx, (1.0 - x.abs()) * sy);
    }
    Vec3::new(rx, ry, z).normalize_or(Vec3::Y)
}

#[inline]
pub fn pack_cone8(c: Vec4) -> u32 {
    let q = |v: f32| (v.clamp(-1.0, 1.0) * 127.0).round() as i8 as u8 as u32;
    q(c.x) | (q(c.y) << 8) | (q(c.z) << 16) | (q(c.w) << 24)
}

#[inline]
pub fn unpack_cone8(packed: u32) -> Vec4 {
    let q = |sh: u32| (((packed >> sh) & 0xFF) as u8 as i8) as f32 / 127.0;
    Vec4::new(q(0), q(8), q(16), q(24))
}

#[inline]
fn quant_u16(v: f32, min: f32, scale: f32) -> u16 {
    if scale <= 0.0 {
        0
    } else {
        (((v - min) / scale).clamp(0.0, 1.0) * 65535.0).round() as u16
    }
}

/// Reads triangle `tri` (3 local `u8` vertex indices) from a packed 3-byte word slice.
#[inline]
pub fn unpack_triangle_3b(words: &[u32], first_tri_byte: u32, tri: u32) -> [u8; 3] {
    let bo = (first_tri_byte + tri * 3) as usize;
    let wi = bo >> 2;
    let sh = (bo & 3) * 8;
    let w0 = words[wi];
    let three = if sh <= 8 {
        w0 >> sh
    } else {
        (w0 >> sh) | (words[wi + 1] << (32 - sh))
    };
    [
        (three & 0xFF) as u8,
        ((three >> 8) & 0xFF) as u8,
        ((three >> 16) & 0xFF) as u8,
    ]
}

fn push_tri_bytes(bytes: &mut Vec<u8>, tri: [u8; 3]) {
    bytes.extend_from_slice(&tri);
}

impl CompactCut {
    /// Packs a standard [`Cut`] into quantized cluster-local buffers (zero `corners` array).
    pub fn from_cut(cut: &Cut) -> Self {
        let mut vertices = Vec::with_capacity(cut.corners.len());
        let mut clusters = Vec::with_capacity(cut.clusters.len());
        let mut tri_bytes: Vec<u8> = Vec::with_capacity(cut.triangles.len() * 3 + 4);
        let has_colors = !cut.colors.is_empty();
        let has_skin = !cut.joints.is_empty();
        let mut colors = if has_colors { Vec::with_capacity(cut.corners.len()) } else { Vec::new() };
        let mut joints = if has_skin { Vec::with_capacity(cut.corners.len()) } else { Vec::new() };
        let mut weights = if has_skin { Vec::with_capacity(cut.corners.len()) } else { Vec::new() };
        let mut total_tris = 0u32;

        for c in &cut.clusters {
            let fv = c.first_vertex as usize;
            let nv = c.vertices as usize;
            let first_out_v = vertices.len() as u32;
            let first_tri_byte = tri_bytes.len() as u32;

            let mut pmin = Vec3::splat(f32::MAX);
            let mut pmax = Vec3::splat(f32::MIN);
            let mut umin = Vec2::splat(f32::MAX);
            let mut umax = Vec2::splat(f32::MIN);
            for &vi in &cut.corners[fv..fv + nv] {
                let v = cut.vertices[vi as usize];
                pmin = pmin.min(v.position);
                pmax = pmax.max(v.position);
                umin = umin.min(v.uv);
                umax = umax.max(v.uv);
            }
            if nv == 0 {
                pmin = Vec3::ZERO;
                pmax = Vec3::ZERO;
                umin = Vec2::ZERO;
                umax = Vec2::ZERO;
            }
            let pscale = (pmax - pmin).max(Vec3::ZERO);
            let uscale = (umax - umin).max(Vec2::ZERO);

            for &vi in &cut.corners[fv..fv + nv] {
                let v = cut.vertices[vi as usize];
                let n = unfold(v.normal);
                vertices.push(CompactVertex {
                    pos: [
                        quant_u16(v.position.x, pmin.x, pscale.x),
                        quant_u16(v.position.y, pmin.y, pscale.y),
                        quant_u16(v.position.z, pmin.z, pscale.z),
                    ],
                    normal: fold_oct8(n),
                    uv: [
                        quant_u16(v.uv.x, umin.x, uscale.x),
                        quant_u16(v.uv.y, umin.y, uscale.y),
                    ],
                });
                if has_colors {
                    let col = cut.colors[vi as usize];
                    colors.push([
                        (col.x.clamp(0.0, 1.0) * 255.0).round() as u8,
                        (col.y.clamp(0.0, 1.0) * 255.0).round() as u8,
                        (col.z.clamp(0.0, 1.0) * 255.0).round() as u8,
                        (col.w.clamp(0.0, 1.0) * 255.0).round() as u8,
                    ]);
                }
                if has_skin {
                    joints.push(cut.joints[vi as usize]);
                    let w = cut.weights[vi as usize].to_array();
                    weights.push(w.map(|x| (x.clamp(0.0, 1.0) * 65535.0).round() as u16));
                }
            }

            let ft = c.first_triangle as usize;
            let nt = c.triangles as usize;
            for t in 0..nt {
                let pk = cut.triangles[ft + t];
                push_tri_bytes(
                    &mut tri_bytes,
                    [
                        (pk & 0xFF) as u8,
                        ((pk >> 8) & 0xFF) as u8,
                        ((pk >> 16) & 0xFF) as u8,
                    ],
                );
            }
            total_tris += c.triangles;
            clusters.push(CompactCluster {
                sphere: c.sphere,
                own: c.own,
                above: c.above,
                pos_min: pmin.to_array(),
                own_error: c.own_error,
                pos_scale: pscale.to_array(),
                above_error: c.above_error,
                uv_min: umin.to_array(),
                uv_scale: uscale.to_array(),
                first_vertex: first_out_v,
                first_tri_byte,
                cone_packed: pack_cone8(c.cone),
                counts: (c.vertices & 0xFF) | ((c.triangles & 0xFF) << 8),
            });
        }

        // Pad with 1 extra u32 word so unaligned GLSL reads at the tail never overrun.
        let word_count = (tri_bytes.len() + 3) / 4 + 1;
        let mut triangles = vec![0u32; word_count];
        for (i, chunk) in tri_bytes.chunks(4).enumerate() {
            let mut b = [0u8; 4];
            b[..chunk.len()].copy_from_slice(chunk);
            triangles[i] = u32::from_le_bytes(b);
        }

        Self {
            vertices,
            clusters,
            triangles,
            cluster_materials: cut.cluster_materials.clone(),
            colors,
            joints,
            weights,
            bounds: cut.bounds,
            levels: cut.levels,
            morph_level0_only: cut.morph_level0_only,
            triangle_count: total_tris,
        }
    }

    /// Reconstructs exact vertex position for cluster `ci` and local vertex `li`.
    #[inline]
    pub fn decode_position(&self, ci: usize, li: usize) -> Vec3 {
        let c = self.clusters[ci];
        let v = self.vertices[c.first_vertex as usize + li];
        Vec3::new(
            c.pos_min[0] + c.pos_scale[0] * (v.pos[0] as f32 / 65535.0),
            c.pos_min[1] + c.pos_scale[1] * (v.pos[1] as f32 / 65535.0),
            c.pos_min[2] + c.pos_scale[2] * (v.pos[2] as f32 / 65535.0),
        )
    }

    /// Reconstructs UV for cluster `ci` and local vertex `li`.
    #[inline]
    pub fn decode_uv(&self, ci: usize, li: usize) -> Vec2 {
        let c = self.clusters[ci];
        let v = self.vertices[c.first_vertex as usize + li];
        Vec2::new(
            c.uv_min[0] + c.uv_scale[0] * (v.uv[0] as f32 / 65535.0),
            c.uv_min[1] + c.uv_scale[1] * (v.uv[1] as f32 / 65535.0),
        )
    }

    /// Reconstructs unit normal for cluster `ci` and local vertex `li`.
    #[inline]
    pub fn decode_normal(&self, ci: usize, li: usize) -> Vec3 {
        let c = self.clusters[ci];
        unfold_oct8(self.vertices[c.first_vertex as usize + li].normal)
    }

    /// Expands back to standard [`Cut`] buffers (useful for validation and unpatched callers).
    pub fn to_cut(&self) -> Cut {
        let mut vertices = Vec::with_capacity(self.vertices.len());
        let mut clusters = Vec::with_capacity(self.clusters.len());
        let mut corners = Vec::with_capacity(self.vertices.len());
        let mut triangles = Vec::with_capacity(self.triangle_count as usize);
        let mut colors = if self.colors.is_empty() {
            Vec::new()
        } else {
            Vec::with_capacity(self.colors.len())
        };
        let mut weights = if self.weights.is_empty() {
            Vec::new()
        } else {
            Vec::with_capacity(self.weights.len())
        };
        for (ci, cc) in self.clusters.iter().enumerate() {
            let nv = cc.vertex_count();
            let nt = cc.triangle_count();
            let fv = corners.len() as u32;
            let ft = triangles.len() as u32;
            for li in 0..nv as usize {
                let gi = vertices.len() as u32;
                vertices.push(Vertex {
                    position: self.decode_position(ci, li),
                    normal: crate::types::fold(self.decode_normal(ci, li)),
                    uv: self.decode_uv(ci, li),
                });
                corners.push(gi);
                if !self.colors.is_empty() {
                    let c = self.colors[cc.first_vertex as usize + li];
                    colors.push(Vec4::new(
                        c[0] as f32 / 255.0,
                        c[1] as f32 / 255.0,
                        c[2] as f32 / 255.0,
                        c[3] as f32 / 255.0,
                    ));
                }
                if !self.weights.is_empty() {
                    let w = self.weights[cc.first_vertex as usize + li];
                    weights.push(Vec4::new(
                        w[0] as f32 / 65535.0,
                        w[1] as f32 / 65535.0,
                        w[2] as f32 / 65535.0,
                        w[3] as f32 / 65535.0,
                    ));
                }
            }
            for t in 0..nt {
                let [a, b, c] = unpack_triangle_3b(&self.triangles, cc.first_tri_byte, t);
                triangles.push(a as u32 | ((b as u32) << 8) | ((c as u32) << 16));
            }
            clusters.push(Cluster {
                sphere: cc.sphere,
                cone: unpack_cone8(cc.cone_packed),
                first_vertex: fv,
                first_triangle: ft,
                vertices: nv,
                triangles: nt,
                own: cc.own,
                above: cc.above,
                own_error: cc.own_error,
                above_error: cc.above_error,
            });
        }
        Cut {
            vertices,
            clusters,
            corners,
            triangles,
            bounds: self.bounds,
            cluster_materials: self.cluster_materials.clone(),
            colors,
            joints: self.joints.clone(),
            weights,
            levels: self.levels,
            morph_level0_only: self.morph_level0_only,
        }
    }

    /// Computes exact GPU buffer byte counts for each section and total.
    pub fn gpu_bytes(&self) -> CompactBytes {
        let vertices = self.vertices.len() * std::mem::size_of::<CompactVertex>();
        let clusters = self.clusters.len() * std::mem::size_of::<CompactCluster>();
        let triangles = self.triangles.len() * 4;
        let colors = self.colors.len() * 4;
        let joints = self.joints.len() * 8;
        let weights = self.weights.len() * 8;
        CompactBytes {
            vertices,
            clusters,
            triangles,
            colors,
            joints,
            weights,
            total: vertices + clusters + triangles + colors + joints + weights,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shapes;

    #[test]
    fn compact_layouts_and_roundtrip_quality() {
        assert_eq!(std::mem::size_of::<CompactVertex>(), 12);
        assert_eq!(std::mem::size_of::<CompactCluster>(), 112);

        for (name, shape) in [
            ("rock", shapes::noise_rock(48, 72)),
            ("blob", shapes::implicit_blob(48, 72)),
            ("building", shapes::multipart_building()),
            ("skinned_tube", shapes::skinned_tube(48, 48)),
            ("foliage_cards", shapes::foliage_cards(320)),
        ] {
            let cut = shape.cut().unwrap();
            let cc = CompactCut::from_cut(&cut);
            let mut max_pos_err = 0.0f32;
            let mut max_norm_deg = 0.0f32;
            let mut max_uv_err = 0.0f32;
            for (ci, c) in cut.clusters.iter().enumerate() {
                let fv = c.first_vertex as usize;
                for li in 0..c.vertices as usize {
                    let v = cut.vertices[cut.corners[fv + li] as usize];
                    let dp = cc.decode_position(ci, li).distance(v.position);
                    max_pos_err = max_pos_err.max(dp);
                    let dn = cc.decode_normal(ci, li).dot(unfold(v.normal)).clamp(-1.0, 1.0);
                    max_norm_deg = max_norm_deg.max(aero_math::acos(dn).to_degrees());
                    let du = cc.decode_uv(ci, li).distance(v.uv);
                    max_uv_err = max_uv_err.max(du);
                }
                for t in 0..c.triangles {
                    let pk = cut.triangles[(c.first_triangle + t) as usize];
                    let want = [(pk & 255) as u8, ((pk >> 8) & 255) as u8, ((pk >> 16) & 255) as u8];
                    let got = unpack_triangle_3b(&cc.triangles, cc.clusters[ci].first_tri_byte, t);
                    assert_eq!(got, want, "{name} c={ci} t={t}");
                }
            }
            assert!(max_pos_err < 1e-3, "{name} pos err={max_pos_err}");
            assert!(max_norm_deg < 2.0, "{name} norm err={max_norm_deg} deg");
            assert!(max_uv_err < 1e-3, "{name} uv err={max_uv_err}");

            let uncomp_bytes = cut.vertices.len() * 24
                + cut.clusters.len() * 88
                + cut.corners.len() * 4
                + cut.triangles.len() * 4;
            let cb = cc.gpu_bytes();
            let comp_base = cb.vertices + cb.clusters + cb.triangles;
            assert!(comp_base < uncomp_bytes, "{name}: {comp_base} vs {uncomp_bytes}");
        }
    }

    #[test]
    fn color_border_preserved_and_10m_tri_gpu_budget_math() {
        // High-contrast color stripe plane: check border edges resist collapsing.
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uvs = Vec::new();
        let mut colors = Vec::new();
        let mut tris = Vec::new();
        let n = 16usize;
        for z in 0..=n {
            for x in 0..=n {
                positions.push(Vec3::new(x as f32 * 0.25, 0.0, z as f32 * 0.25));
                normals.push(Vec3::Y);
                uvs.push(Vec2::new(x as f32 / n as f32, z as f32 / n as f32));
                let c = if x < n / 2 { Vec4::new(1.0, 0.0, 0.0, 1.0) } else { Vec4::new(0.0, 0.0, 1.0, 1.0) };
                colors.push(c);
            }
        }
        let stride = n + 1;
        for z in 0..n {
            for x in 0..n {
                let a = (z * stride + x) as u32;
                tris.push([a, a + stride as u32, a + 1]);
                tris.push([a + 1, a + stride as u32, a + stride as u32 + 1]);
            }
        }
        let mut s = crate::types::Shape::new(positions, normals, uvs, tris);
        s.colors = colors;
        let cut = s.cut().unwrap();
        let cc = CompactCut::from_cut(&cut);
        assert_eq!(cc.colors.len(), cc.vertices.len());
        // Verify coarsest level keeps both red and blue vertices (border did not vanish).
        let max_err = cut.clusters.iter().map(|c| c.own_error).fold(0.0f32, f32::max);
        let coarse = cut.select_clusters(|_, e| e <= max_err);
        let mut has_r = false;
        let mut has_b = false;
        for ci in coarse {
            let c = cut.clusters[ci];
            for li in 0..c.vertices as usize {
                let col = cc.colors[cc.clusters[ci].first_vertex as usize + li];
                if col[0] > 200 && col[2] < 50 { has_r = true; }
                if col[2] > 200 && col[0] < 50 { has_b = true; }
            }
        }
        assert!(has_r && has_b, "color border colors lost at coarsest LOD");

        // Extrapolate 10M-triangle GPU budget from `rock` cluster vertex/triangle ratio.
        let rock = shapes::noise_rock(48, 72).cut().unwrap();
        let rc = CompactCut::from_cut(&rock);
        let rcb = rc.gpu_bytes();
        let r_uncomp = rock.vertices.len() * 24
            + rock.clusters.len() * 88
            + rock.corners.len() * 4
            + rock.triangles.len() * 4;
        let b_per_tri = rcb.total as f64 / rc.triangle_count as f64;
        let est_10m_mb = b_per_tri * 10_000_000.0 / (1024.0 * 1024.0);
        let u_per_tri = r_uncomp as f64 / rock.triangles.len() as f64;
        let u_10m_mb = u_per_tri * 10_000_000.0 / (1024.0 * 1024.0);
        println!(
            "rock compact={:.2} B/tri (10M={est_10m_mb:.1} MB) vs uncomp={:.2} B/tri (10M={u_10m_mb:.1} MB)",
            b_per_tri, u_per_tri
        );
        assert!(est_10m_mb < 250.0, "10M est {est_10m_mb:.1} MB >= 250 MB");
    }
}

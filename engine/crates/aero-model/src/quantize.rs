//! Compact mesh quantization: `i16x3` positions, octahedral `snorm16x2` normals/tangents, `u16x2` UVs.
use crate::MeshData;
use aero_math::{Vec2, Vec3, Vec4};

fn oct_encode(v: Vec3) -> [i16; 2] {
    let n = v.normalize_or(Vec3::Y);
    let denom = (n.x.abs() + n.y.abs() + n.z.abs()).max(1e-8);
    let (mut x, mut y) = (n.x / denom, n.y / denom);
    if n.z < 0.0 {
        let ox = (1.0 - y.abs()) * if x >= 0.0 { 1.0 } else { -1.0 };
        let oy = (1.0 - x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 };
        x = ox;
        y = oy;
    }
    [
        (x.clamp(-1.0, 1.0) * 32767.0).round() as i16,
        (y.clamp(-1.0, 1.0) * 32767.0).round() as i16,
    ]
}

fn oct_decode(q: [i16; 2]) -> Vec3 {
    let (x, y) = (q[0] as f32 / 32767.0, q[1] as f32 / 32767.0);
    let z = 1.0 - x.abs() - y.abs();
    let v = if z < 0.0 {
        Vec3::new(
            (1.0 - y.abs()) * if x >= 0.0 { 1.0 } else { -1.0 },
            (1.0 - x.abs()) * if y >= 0.0 { 1.0 } else { -1.0 },
            z,
        )
    } else {
        Vec3::new(x, y, z)
    };
    v.normalize_or(Vec3::Y)
}

fn quant_uv(uvs: &[Vec2]) -> (Vec2, Vec2, Vec<[u16; 2]>) {
    if uvs.is_empty() {
        return (Vec2::ZERO, Vec2::ZERO, Vec::new());
    }
    let (mut mn, mut mx) = (uvs[0], uvs[0]);
    for &u in uvs {
        mn = mn.min(u);
        mx = mx.max(u);
    }
    let span = mx - mn;
    let q = |v: f32, s: f32| {
        if s > 0.0 {
            ((v / s) * 65535.0).round().clamp(0.0, 65535.0) as u16
        } else {
            0
        }
    };
    let out = uvs.iter().map(|&u| [q(u.x - mn.x, span.x), q(u.y - mn.y, span.y)]).collect();
    (mn, span, out)
}

/// Compact quantized mesh: `i16x3` positions, octahedral `snorm16x2` normals/tangents, `u16x2` UVs.
pub struct QuantizedMesh {
    pub origin: Vec3,
    pub half: Vec3,
    pub positions: Vec<[i16; 3]>,
    pub normals: Vec<[i16; 2]>,
    pub tangents: Vec<[i16; 2]>,
    pub tangent_signs: Vec<i8>,
    pub uv0_min: Vec2,
    pub uv0_span: Vec2,
    pub uv0: Vec<[u16; 2]>,
    pub uv1_min: Vec2,
    pub uv1_span: Vec2,
    pub uv1: Vec<[u16; 2]>,
    pub colors: Vec<[u8; 4]>,
    pub joints: Vec<[u16; 4]>,
    pub weights: Vec<Vec4>,
    pub indices: Vec<u32>,
}

pub fn quantize_mesh(m: &MeshData) -> QuantizedMesh {
    let mut mn = m.positions.first().copied().unwrap_or(Vec3::ZERO);
    let mut mx = mn;
    for &p in &m.positions {
        mn = mn.min(p);
        mx = mx.max(p);
    }
    let origin = (mn + mx) * 0.5;
    let half = (mx - mn) * 0.5;
    let qi = |v: f32, h: f32| {
        if h > 0.0 {
            ((v / h) * 32767.0).round().clamp(-32767.0, 32767.0) as i16
        } else {
            0
        }
    };
    let positions = m
        .positions
        .iter()
        .map(|&p| [qi(p.x - origin.x, half.x), qi(p.y - origin.y, half.y), qi(p.z - origin.z, half.z)])
        .collect();
    let normals = m.normals.iter().map(|&n| oct_encode(n)).collect();
    let tangents = m.tangents.iter().map(|&t| oct_encode(t.xyz())).collect();
    let tangent_signs = m.tangents.iter().map(|&t| if t.w < 0.0 { -1 } else { 1 }).collect();
    let (uv0_min, uv0_span, uv0) = quant_uv(&m.uv0);
    let (uv1_min, uv1_span, uv1) = quant_uv(&m.uv1);
    let colors = m
        .colors
        .iter()
        .map(|c| {
            let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            [b(c.x), b(c.y), b(c.z), b(c.w)]
        })
        .collect();
    QuantizedMesh {
        origin,
        half,
        positions,
        normals,
        tangents,
        tangent_signs,
        uv0_min,
        uv0_span,
        uv0,
        uv1_min,
        uv1_span,
        uv1,
        colors,
        joints: m.joints.clone(),
        weights: m.weights.clone(),
        indices: m.indices.clone(),
    }
}

impl QuantizedMesh {
    /// Approximate byte size of the quantized vertex and index streams.
    pub fn byte_size(&self) -> usize {
        self.positions.len() * 6
            + self.normals.len() * 4
            + self.tangents.len() * 4
            + self.tangent_signs.len()
            + self.uv0.len() * 4
            + self.uv1.len() * 4
            + self.colors.len() * 4
            + self.joints.len() * 8
            + self.weights.len() * 16
            + self.indices.len() * 4
    }

    pub fn dequantize(&self) -> MeshData {
        let s = 1.0 / 32767.0;
        let positions = self
            .positions
            .iter()
            .map(|p| self.origin + self.half * Vec3::new(p[0] as f32 * s, p[1] as f32 * s, p[2] as f32 * s))
            .collect();
        let normals = self.normals.iter().map(|&n| oct_decode(n)).collect();
        let tangents = self
            .tangents
            .iter()
            .zip(self.tangent_signs.iter())
            .map(|(&t, &w)| oct_decode(t).extend(w as f32))
            .collect();
        let su = 1.0 / 65535.0;
        let uv0 = self
            .uv0
            .iter()
            .map(|u| self.uv0_min + self.uv0_span * Vec2::new(u[0] as f32 * su, u[1] as f32 * su))
            .collect();
        let uv1 = self
            .uv1
            .iter()
            .map(|u| self.uv1_min + self.uv1_span * Vec2::new(u[0] as f32 * su, u[1] as f32 * su))
            .collect();
        let colors = self
            .colors
            .iter()
            .map(|c| {
                Vec4::new(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, c[3] as f32 / 255.0)
            })
            .collect();
        MeshData {
            positions,
            normals,
            tangents,
            uv0,
            uv1,
            colors,
            joints: self.joints.clone(),
            weights: self.weights.clone(),
            indices: self.indices.clone(),
        }
    }
}

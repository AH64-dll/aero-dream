//! Deterministic versioned binary format (`ACOK`) for cooked models and textures.
//!
//! Layout: 64-byte header (magic, version, kind, flags, payload_len, hash64, sha256)
//! followed by 16-byte aligned little-endian sections accessible without per-element parsing.
use crate::cluster::{Cluster, ClusterHierarchy};
use crate::types::{MeshData, ModelError, Result};
use aero_codec::{hash64, lz_compress, lz_decompress, sha256, BcFormat};
use aero_math::{Vec2, Vec3, Vec4};

const MAGIC: &[u8; 4] = b"ACOK";
const VERSION: u32 = 1;
const KIND_MODEL: u32 = 1;
const KIND_TEXTURE: u32 = 2;
const FLAG_ALZ1: u32 = 1;
const HEADER_LEN: usize = 64;

#[inline]
fn norm_f32(v: f32) -> f32 {
    if v == 0.0 { 0.0 } else { v }
}

fn align16(buf: &mut Vec<u8>) {
    let pad = (16 - (buf.len() & 15)) & 15;
    buf.resize(buf.len() + pad, 0);
}

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_f32(buf: &mut Vec<u8>, v: f32) {
    buf.extend_from_slice(&norm_f32(v).to_le_bytes());
}

fn wrap_acok(kind: u32, payload: &[u8], compress: bool) -> Vec<u8> {
    let (flags, body) = if compress {
        let c = lz_compress(payload);
        if c.len() < payload.len() { (FLAG_ALZ1, c) } else { (0, payload.to_vec()) }
    } else {
        (0, payload.to_vec())
    };
    let h64 = hash64(&body);
    let h256 = sha256(&body);
    let mut out = Vec::with_capacity(HEADER_LEN + body.len());
    out.extend_from_slice(MAGIC);
    push_u32(&mut out, VERSION);
    push_u32(&mut out, kind);
    push_u32(&mut out, flags);
    out.extend_from_slice(&(body.len() as u64).to_le_bytes());
    out.extend_from_slice(&h64.to_le_bytes());
    out.extend_from_slice(&h256);
    out.extend_from_slice(&body);
    out
}

fn unwrap_acok(bytes: &[u8], expect_kind: u32, max_bytes: usize) -> Result<Vec<u8>> {
    if bytes.len() < HEADER_LEN || &bytes[0..4] != MAGIC {
        return Err(ModelError::new("bad ACOK magic or truncated header"));
    }
    let ver = read_u32(bytes, 4)?;
    let kind = read_u32(bytes, 8)?;
    let flags = read_u32(bytes, 12)?;
    if ver != VERSION {
        return Err(ModelError::new(format!("unsupported ACOK version {ver}")));
    }
    if kind != expect_kind {
        return Err(ModelError::new("ACOK asset kind mismatch"));
    }
    if flags & !FLAG_ALZ1 != 0 {
        return Err(ModelError::new("unknown ACOK flags"));
    }
    let plen = read_u64(bytes, 16)? as usize;
    let body = bytes.get(HEADER_LEN..HEADER_LEN + plen)
        .ok_or_else(|| ModelError::new("ACOK payload truncated"))?;
    let want64 = read_u64(bytes, 24)?;
    if hash64(body) != want64 {
        return Err(ModelError::new("ACOK hash64 mismatch"));
    }
    if sha256(body) != bytes[32..64] {
        return Err(ModelError::new("ACOK SHA-256 mismatch"));
    }
    if flags & FLAG_ALZ1 != 0 {
        lz_decompress(body, max_bytes).map_err(|e| ModelError::new(format!("ACOK LZ: {e}")))
    } else if body.len() > max_bytes {
        Err(ModelError::new("ACOK payload exceeds size limit"))
    } else {
        Ok(body.to_vec())
    }
}

/// Serializes a mesh and its cluster hierarchy deterministically into `ACOK` bytes.
pub fn cook_model(h: &ClusterHierarchy, compress: bool) -> Vec<u8> {
    let m = &h.mesh;
    let mut payload = Vec::new();
    // Directory header placeholder (64 bytes).
    payload.resize(64, 0);

    align16(&mut payload);
    let pos_off = payload.len() as u32;
    for &p in &m.positions {
        push_f32(&mut payload, p.x);
        push_f32(&mut payload, p.y);
        push_f32(&mut payload, p.z);
    }

    align16(&mut payload);
    let norm_off = payload.len() as u32;
    for &n in &m.normals {
        push_f32(&mut payload, n.x);
        push_f32(&mut payload, n.y);
        push_f32(&mut payload, n.z);
    }

    align16(&mut payload);
    let tan_off = payload.len() as u32;
    for &t in &m.tangents {
        push_f32(&mut payload, t.x);
        push_f32(&mut payload, t.y);
        push_f32(&mut payload, t.z);
        push_f32(&mut payload, t.w);
    }

    align16(&mut payload);
    let uv_off = payload.len() as u32;
    for &u in &m.uv0 {
        push_f32(&mut payload, u.x);
        push_f32(&mut payload, u.y);
    }

    align16(&mut payload);
    let idx_off = payload.len() as u32;
    for &i in &m.indices {
        push_u32(&mut payload, i);
    }

    align16(&mut payload);
    let cl_off = payload.len() as u32;
    let mut cl_verts = Vec::new();
    let mut cl_tris = Vec::new();
    for c in &h.clusters {
        let vo = cl_verts.len() as u32;
        let to = cl_tris.len() as u32;
        cl_verts.extend_from_slice(&c.vertices);
        cl_tris.extend_from_slice(&c.local_indices);
        push_u32(&mut payload, vo);
        push_u32(&mut payload, c.vertices.len() as u32);
        push_u32(&mut payload, to);
        push_u32(&mut payload, c.local_indices.len() as u32);
        push_f32(&mut payload, c.sphere.center.x);
        push_f32(&mut payload, c.sphere.center.y);
        push_f32(&mut payload, c.sphere.center.z);
        push_f32(&mut payload, c.sphere.radius);
        push_f32(&mut payload, c.aabb.min.x);
        push_f32(&mut payload, c.aabb.min.y);
        push_f32(&mut payload, c.aabb.min.z);
        push_f32(&mut payload, c.aabb.max.x);
        push_f32(&mut payload, c.aabb.max.y);
        push_f32(&mut payload, c.aabb.max.z);
        push_f32(&mut payload, c.cone_axis.x);
        push_f32(&mut payload, c.cone_axis.y);
        push_f32(&mut payload, c.cone_axis.z);
        push_f32(&mut payload, c.cone_cutoff);
        push_u32(&mut payload, c.lod_level);
        push_u32(&mut payload, c.group_id);
        push_f32(&mut payload, c.error);
        push_f32(&mut payload, c.parent_error);
    }

    align16(&mut payload);
    let clv_off = payload.len() as u32;
    for &v in &cl_verts {
        push_u32(&mut payload, v);
    }

    align16(&mut payload);
    let clt_off = payload.len() as u32;
    payload.extend_from_slice(&cl_tris);

    let header_words = [
        m.positions.len() as u32,
        m.normals.len() as u32,
        m.tangents.len() as u32,
        m.uv0.len() as u32,
        m.indices.len() as u32,
        h.clusters.len() as u32,
        cl_verts.len() as u32,
        cl_tris.len() as u32,
        pos_off,
        norm_off,
        tan_off,
        uv_off,
        idx_off,
        cl_off,
        clv_off,
        clt_off,
    ];
    for (i, &w) in header_words.iter().enumerate() {
        payload[i * 4..i * 4 + 4].copy_from_slice(&w.to_le_bytes());
    }
    wrap_acok(KIND_MODEL, &payload, compress)
}

/// Validated zero-copy cooked model buffer (no per-element parsing on field reads).
pub struct CookedModel {
    bytes: Vec<u8>,
    pub vert_count: usize,
    pub norm_count: usize,
    pub tan_count: usize,
    pub uv_count: usize,
    pub index_count: usize,
    pub cluster_count: usize,
    clv_count: usize,
    clt_count: usize,
    pos_off: usize,
    norm_off: usize,
    tan_off: usize,
    uv_off: usize,
    idx_off: usize,
    cl_off: usize,
    clv_off: usize,
    clt_off: usize,
}

const CLUSTER_REC_LEN: usize = 88; // 22 * 4 bytes

impl CookedModel {
    /// Verifies magic, version, checksums, and section bounds once on load.
    pub fn load(bytes: &[u8], max_bytes: usize) -> Result<Self> {
        let data = unwrap_acok(bytes, KIND_MODEL, max_bytes)?;
        if data.len() < 64 {
            return Err(ModelError::new("ACOK model directory truncated"));
        }
        let w = |i: usize| read_u32(&data, i * 4).map(|x| x as usize);
        let cm = Self {
            vert_count: w(0)?, norm_count: w(1)?, tan_count: w(2)?, uv_count: w(3)?,
            index_count: w(4)?, cluster_count: w(5)?, clv_count: w(6)?, clt_count: w(7)?,
            pos_off: w(8)?, norm_off: w(9)?, tan_off: w(10)?, uv_off: w(11)?,
            idx_off: w(12)?, cl_off: w(13)?, clv_off: w(14)?, clt_off: w(15)?,
            bytes: data,
        };
        check_span(&cm.bytes, cm.pos_off, cm.vert_count, 12)?;
        check_span(&cm.bytes, cm.norm_off, cm.norm_count, 12)?;
        check_span(&cm.bytes, cm.tan_off, cm.tan_count, 16)?;
        check_span(&cm.bytes, cm.uv_off, cm.uv_count, 8)?;
        check_span(&cm.bytes, cm.idx_off, cm.index_count, 4)?;
        check_span(&cm.bytes, cm.cl_off, cm.cluster_count, CLUSTER_REC_LEN)?;
        check_span(&cm.bytes, cm.clv_off, cm.clv_count, 4)?;
        check_span(&cm.bytes, cm.clt_off, cm.clt_count, 1)?;
        Ok(cm)
    }

    pub fn position(&self, i: usize) -> Vec3 {
        let o = self.pos_off + i * 12;
        Vec3::new(rf(&self.bytes, o), rf(&self.bytes, o + 4), rf(&self.bytes, o + 8))
    }

    pub fn index(&self, i: usize) -> u32 {
        let o = self.idx_off + i * 4;
        u32::from_le_bytes([self.bytes[o], self.bytes[o + 1], self.bytes[o + 2], self.bytes[o + 3]])
    }

    /// Raw packed bytes for direct GPU buffer upload without per-element conversion.
    pub fn positions_bytes(&self) -> &[u8] {
        &self.bytes[self.pos_off..self.pos_off + self.vert_count * 12]
    }
    pub fn indices_bytes(&self) -> &[u8] {
        &self.bytes[self.idx_off..self.idx_off + self.index_count * 4]
    }
    pub fn clusters_bytes(&self) -> &[u8] {
        &self.bytes[self.cl_off..self.cl_off + self.cluster_count * CLUSTER_REC_LEN]
    }

    pub fn unpack_hierarchy(&self) -> Result<ClusterHierarchy> {
        let mut positions = Vec::with_capacity(self.vert_count);
        for i in 0..self.vert_count {
            positions.push(self.position(i));
        }
        let mut normals = Vec::with_capacity(self.norm_count);
        for i in 0..self.norm_count {
            let o = self.norm_off + i * 12;
            normals.push(Vec3::new(rf(&self.bytes, o), rf(&self.bytes, o + 4), rf(&self.bytes, o + 8)));
        }
        let mut tangents = Vec::with_capacity(self.tan_count);
        for i in 0..self.tan_count {
            let o = self.tan_off + i * 16;
            tangents.push(Vec4::new(
                rf(&self.bytes, o), rf(&self.bytes, o + 4), rf(&self.bytes, o + 8), rf(&self.bytes, o + 12),
            ));
        }
        let mut uv0 = Vec::with_capacity(self.uv_count);
        for i in 0..self.uv_count {
            let o = self.uv_off + i * 8;
            uv0.push(Vec2::new(rf(&self.bytes, o), rf(&self.bytes, o + 4)));
        }
        let mut indices = Vec::with_capacity(self.index_count);
        for i in 0..self.index_count {
            indices.push(self.index(i));
        }
        let mut clusters = Vec::with_capacity(self.cluster_count);
        let mut max_lvl = 0u32;
        for i in 0..self.cluster_count {
            let o = self.cl_off + i * CLUSTER_REC_LEN;
            let vo = read_u32(&self.bytes, o)? as usize;
            let vc = read_u32(&self.bytes, o + 4)? as usize;
            let to = read_u32(&self.bytes, o + 8)? as usize;
            let tc = read_u32(&self.bytes, o + 12)? as usize;
            if vo + vc > self.clv_count || to + tc > self.clt_count {
                return Err(ModelError::new("ACOK cluster sub-slice out of bounds"));
            }
            let mut vertices = Vec::with_capacity(vc);
            for k in 0..vc {
                vertices.push(read_u32(&self.bytes, self.clv_off + (vo + k) * 4)?);
            }
            let local_indices = self.bytes[self.clt_off + to..self.clt_off + to + tc].to_vec();
            let lod_level = read_u32(&self.bytes, o + 72)?;
            max_lvl = max_lvl.max(lod_level + 1);
            clusters.push(Cluster {
                vertices,
                local_indices,
                sphere: aero_math::Sphere {
                    center: Vec3::new(
                        rf(&self.bytes, o + 16), rf(&self.bytes, o + 20), rf(&self.bytes, o + 24),
                    ),
                    radius: rf(&self.bytes, o + 28),
                },
                aabb: aero_math::Aabb {
                    min: Vec3::new(rf(&self.bytes, o + 32), rf(&self.bytes, o + 36), rf(&self.bytes, o + 40)),
                    max: Vec3::new(rf(&self.bytes, o + 44), rf(&self.bytes, o + 48), rf(&self.bytes, o + 52)),
                },
                cone_axis: Vec3::new(
                    rf(&self.bytes, o + 56), rf(&self.bytes, o + 60), rf(&self.bytes, o + 64),
                ),
                cone_cutoff: rf(&self.bytes, o + 68),
                lod_level,
                group_id: read_u32(&self.bytes, o + 76)?,
                error: rf(&self.bytes, o + 80),
                parent_error: rf(&self.bytes, o + 84),
            });
        }
        Ok(ClusterHierarchy {
            mesh: MeshData { positions, normals, tangents, uv0, indices, ..MeshData::default() },
            clusters,
            levels: max_lvl,
        })
    }
}

/// Serializes mip-chained compressed or RGBA8 texture bytes deterministically into `ACOK`.
pub fn cook_texture(
    width: u32,
    height: u32,
    format: Option<BcFormat>,
    srgb: bool,
    mips: &[Vec<u8>],
    compress: bool,
) -> Vec<u8> {
    let fmt_code = match format {
        None => 0u32,
        Some(BcFormat::Bc1) => 1,
        Some(BcFormat::Bc3) => 2,
        Some(BcFormat::Bc4) => 3,
        Some(BcFormat::Bc5) => 4,
        Some(BcFormat::Bc7) => 5,
    };
    let mut payload = Vec::new();
    push_u32(&mut payload, width);
    push_u32(&mut payload, height);
    push_u32(&mut payload, fmt_code);
    push_u32(&mut payload, if srgb { 1 } else { 0 });
    push_u32(&mut payload, mips.len() as u32);
    let table_pos = payload.len();
    payload.resize(table_pos + mips.len() * 8, 0);
    for (i, mip) in mips.iter().enumerate() {
        align16(&mut payload);
        let off = payload.len() as u32;
        payload.extend_from_slice(mip);
        let len = mip.len() as u32;
        payload[table_pos + i * 8..table_pos + i * 8 + 4].copy_from_slice(&off.to_le_bytes());
        payload[table_pos + i * 8 + 4..table_pos + i * 8 + 8].copy_from_slice(&len.to_le_bytes());
    }
    wrap_acok(KIND_TEXTURE, &payload, compress)
}

/// Validated zero-copy cooked texture buffer.
pub struct CookedTexture {
    bytes: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub format: Option<BcFormat>,
    pub srgb: bool,
    mips: Vec<(usize, usize)>,
}

impl CookedTexture {
    pub fn load(bytes: &[u8], max_bytes: usize) -> Result<Self> {
        let data = unwrap_acok(bytes, KIND_TEXTURE, max_bytes)?;
        if data.len() < 20 {
            return Err(ModelError::new("ACOK texture header truncated"));
        }
        let width = read_u32(&data, 0)?;
        let height = read_u32(&data, 4)?;
        let format = match read_u32(&data, 8)? {
            0 => None,
            1 => Some(BcFormat::Bc1),
            2 => Some(BcFormat::Bc3),
            3 => Some(BcFormat::Bc4),
            4 => Some(BcFormat::Bc5),
            5 => Some(BcFormat::Bc7),
            f => return Err(ModelError::new(format!("unknown ACOK texture format {f}"))),
        };
        let srgb = read_u32(&data, 12)? != 0;
        let mip_count = read_u32(&data, 16)? as usize;
        check_span(&data, 20, mip_count, 8)?;
        let mut mips = Vec::with_capacity(mip_count);
        for i in 0..mip_count {
            let off = read_u32(&data, 20 + i * 8)? as usize;
            let len = read_u32(&data, 24 + i * 8)? as usize;
            check_span(&data, off, len, 1)?;
            mips.push((off, len));
        }
        Ok(Self { bytes: data, width, height, format, srgb, mips })
    }

    pub fn mip_count(&self) -> usize {
        self.mips.len()
    }

    pub fn mip_bytes(&self, level: usize) -> Option<&[u8]> {
        let &(off, len) = self.mips.get(level)?;
        Some(&self.bytes[off..off + len])
    }
}

fn check_span(buf: &[u8], off: usize, count: usize, elem: usize) -> Result<()> {
    let bytes = count.checked_mul(elem).ok_or_else(|| ModelError::new("ACOK span overflow"))?;
    let end = off.checked_add(bytes).ok_or_else(|| ModelError::new("ACOK offset overflow"))?;
    if end > buf.len() {
        return Err(ModelError::new("ACOK section exceeds payload"));
    }
    Ok(())
}

fn read_u32(b: &[u8], off: usize) -> Result<u32> {
    let s = b.get(off..off + 4).ok_or_else(|| ModelError::new("ACOK read truncated"))?;
    Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(b: &[u8], off: usize) -> Result<u64> {
    let s = b.get(off..off + 8).ok_or_else(|| ModelError::new("ACOK read truncated"))?;
    Ok(u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]))
}

#[inline]
fn rf(b: &[u8], off: usize) -> f32 {
    f32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

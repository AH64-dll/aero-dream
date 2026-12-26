//! Binary reader/writer primitives and recursive shape codec for snapshots.

use crate::heightfield::HeightField;
use crate::hull::hull_of;
use crate::shape::{CompoundChild, Shape};
use crate::snapshot::{MAGIC, MAX_ITEMS, MAX_SNAPSHOT_BYTES, VERSION};
use crate::trimesh::TriMesh;
use crate::types::PhysicsError;
use aero_math::{Quat, Vec3};

/// Writes behind what is in the list already.
pub(crate) struct Writer<'a> {
    buf: &'a mut Vec<u8>,
    from: usize,
}

impl<'a> Writer<'a> {
    pub fn new(buf: &'a mut Vec<u8>) -> Self {
        let from = buf.len();
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        Self { buf, from }
    }
    pub fn u8(&mut self, v: u8) { self.buf.push(v); }
    pub fn bool(&mut self, v: bool) { self.buf.push(if v { 1 } else { 0 }); }
    pub fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn u64(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    pub fn f32(&mut self, v: f32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    /// Many at once, since each call looks for room once.
    pub fn f32s<const N: usize>(&mut self, all: [f32; N]) { self.buf.extend_from_slice(all.map(f32::to_le_bytes).as_flattened()); }
    pub fn u32s<const N: usize>(&mut self, all: [u32; N]) { self.buf.extend_from_slice(all.map(u32::to_le_bytes).as_flattened()); }
    pub fn vec3(&mut self, v: Vec3) { self.f32s([v.x, v.y, v.z]); }
    pub fn quat(&mut self, q: Quat) { self.f32s([q.x, q.y, q.z, q.w]); }

    pub fn finish(self) {
        let sum = aero_math::checksum(&self.buf[self.from..]);
        self.buf.extend_from_slice(&sum.to_le_bytes());
    }
}

pub(crate) struct Reader<'a> {
    pub data: &'a [u8],
    pub pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Result<Self, PhysicsError> {
        if data.len() > MAX_SNAPSHOT_BYTES {
            return Err(PhysicsError::new("snapshot exceeds maximum size"));
        }
        if data.len() < 8 + 4 + 8 {
            return Err(PhysicsError::new("snapshot too short"));
        }
        if &data[0..8] != MAGIC {
            return Err(PhysicsError::new("invalid snapshot magic"));
        }
        let body_end = data.len() - 8;
        let mut expected_bytes = [0u8; 8];
        expected_bytes.copy_from_slice(&data[body_end..]);
        let expected = u64::from_le_bytes(expected_bytes);
        if !aero_math::is_sound(&data[..body_end], expected) {
            return Err(PhysicsError::new("snapshot checksum mismatch"));
        }
        let mut r = Self { data: &data[..body_end], pos: 8 };
        if r.u32()? != VERSION {
            return Err(PhysicsError::new("unsupported snapshot version"));
        }
        Ok(r)
    }

    pub fn take(&mut self, n: usize) -> Result<&'a [u8], PhysicsError> {
        let end = self.pos.checked_add(n)
            .ok_or_else(|| PhysicsError::new("snapshot offset overflow"))?;
        if end > self.data.len() {
            return Err(PhysicsError::new("unexpected end of snapshot"));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
    pub fn u8(&mut self) -> Result<u8, PhysicsError> { Ok(self.take(1)?[0]) }
    pub fn bool(&mut self) -> Result<bool, PhysicsError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(PhysicsError::new("invalid bool byte in snapshot")),
        }
    }
    pub fn u32(&mut self) -> Result<u32, PhysicsError> {
        let mut b = [0u8; 4];
        b.copy_from_slice(self.take(4)?);
        Ok(u32::from_le_bytes(b))
    }
    pub fn count(&mut self) -> Result<usize, PhysicsError> {
        let n = self.u32()?;
        if n > MAX_ITEMS {
            return Err(PhysicsError::new("snapshot item count exceeds limit"));
        }
        Ok(n as usize)
    }
    pub fn u64(&mut self) -> Result<u64, PhysicsError> {
        let mut b = [0u8; 8];
        b.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(b))
    }
    pub fn f32(&mut self) -> Result<f32, PhysicsError> {
        let mut b = [0u8; 4];
        b.copy_from_slice(self.take(4)?);
        let v = f32::from_le_bytes(b);
        if !v.is_finite() {
            return Err(PhysicsError::new("non-finite float in snapshot"));
        }
        Ok(v)
    }
    pub fn vec3(&mut self) -> Result<Vec3, PhysicsError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    pub fn quat(&mut self) -> Result<Quat, PhysicsError> {
        let q = Quat::new(self.f32()?, self.f32()?, self.f32()?, self.f32()?);
        let len2 = q.dot(q);
        if len2 < 1e-6 {
            return Err(PhysicsError::new("degenerate quaternion in snapshot"));
        }
        // Preserve exact IEEE-754 bits for already-normalized quaternions.
        if (len2 - 1.0).abs() <= 1e-4 { Ok(q) } else { Ok(q.normalize()) }
    }
}

pub(crate) fn write_shape(w: &mut Writer<'_>, s: &Shape) {
    match *s {
        Shape::Sphere { radius } => { w.u8(1); w.f32(radius); }
        Shape::Capsule { half_height, radius } => { w.u8(2); w.f32(half_height); w.f32(radius); }
        Shape::Box { half } => { w.u8(3); w.vec3(half); }
        Shape::Cylinder { half_height, radius } => { w.u8(4); w.f32(half_height); w.f32(radius); }
        Shape::ConvexHull(ref h) => {
            w.u8(5);
            w.u32(h.vertices.len() as u32);
            for &v in &h.vertices { w.vec3(v); }
            w.u32(h.faces.len() as u32);
            for f in &h.faces { w.u32s(*f); }
        }
        Shape::TriMesh(ref m) => {
            w.u8(6);
            w.u32(m.vertices.len() as u32);
            for &v in &m.vertices { w.vec3(v); }
            w.u32(m.indices.len() as u32);
            for &t in &m.indices { w.u32s(t); }
        }
        Shape::HeightField(ref hf) => {
            w.u8(7);
            w.u32(hf.cols as u32);
            w.u32(hf.rows as u32);
            w.f32(hf.cell_x);
            w.f32(hf.cell_z);
            for &h in &hf.heights { w.f32(h); }
        }
        Shape::Compound(ref children) => {
            w.u8(8);
            w.u32(children.len() as u32);
            for c in children {
                w.vec3(c.offset);
                w.quat(c.rotation);
                write_shape(w, &c.shape);
            }
        }
    }
}

pub(crate) fn read_shape(r: &mut Reader<'_>, depth: usize) -> Result<Shape, PhysicsError> {
    if depth > 8 {
        return Err(PhysicsError::new("compound shape nesting too deep"));
    }
    match r.u8()? {
        1 => Shape::sphere(r.f32()?),
        2 => Shape::capsule(r.f32()?, r.f32()?),
        3 => Shape::cuboid(r.vec3()?),
        4 => Shape::cylinder(r.f32()?, r.f32()?),
        5 => {
            let n = r.count()?;
            if n < 4 || n > 65_536 {
                return Err(PhysicsError::new("invalid hull vertex count"));
            }
            let mut pts = Vec::with_capacity(n);
            for _ in 0..n { pts.push(r.vec3()?); }
            let n = r.count()?;
            if n > 262_144 { return Err(PhysicsError::new("invalid hull face count")); }
            let mut faces = Vec::with_capacity(n);
            for _ in 0..n { faces.push([r.u32()?, r.u32()?, r.u32()?]); }
            Ok(Shape::ConvexHull(hull_of(pts, faces)?.into()))
        }
        6 => {
            let nv = r.count()?;
            if nv > 500_000 { return Err(PhysicsError::new("too many mesh vertices")); }
            let mut verts = Vec::with_capacity(nv);
            for _ in 0..nv { verts.push(r.vec3()?); }
            let ni = r.count()?;
            if ni > 500_000 { return Err(PhysicsError::new("too many mesh indices")); }
            let mut tris = Vec::with_capacity(ni);
            for _ in 0..ni { tris.push([r.u32()?, r.u32()?, r.u32()?]); }
            Ok(Shape::TriMesh(TriMesh::new(verts, tris)?))
        }
        7 => {
            let cols = r.count()?;
            let rows = r.count()?;
            let cx = r.f32()?;
            let cz = r.f32()?;
            let total = cols.checked_mul(rows)
                .ok_or_else(|| PhysicsError::new("height field count overflow"))?;
            if total > 1_000_000 { return Err(PhysicsError::new("height field too large")); }
            let mut h = Vec::with_capacity(total);
            for _ in 0..total { h.push(r.f32()?); }
            Ok(Shape::HeightField(HeightField::new(cols, rows, cx, cz, h)?))
        }
        8 => {
            let n = r.count()?;
            if n == 0 || n > 1024 { return Err(PhysicsError::new("invalid compound count")); }
            let mut children = Vec::with_capacity(n);
            for _ in 0..n {
                let offset = r.vec3()?;
                let rotation = r.quat()?;
                let shape = read_shape(r, depth + 1)?;
                children.push(CompoundChild { shape, offset, rotation });
            }
            Shape::compound(children)
        }
        _ => Err(PhysicsError::new("unknown shape tag in snapshot")),
    }
}

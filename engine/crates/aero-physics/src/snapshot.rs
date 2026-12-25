//! Snapshot serialization and safe, bounds-checked byte deserialization for `World`.

use crate::body::{BodyStore, FLAG_ASLEEP, FLAG_CCD, FLAG_SENSOR};
use crate::heightfield::HeightField;
use crate::hull::ConvexHull;
use crate::shape::{CompoundChild, Shape};
use crate::trimesh::TriMesh;
use crate::types::{
    BodyKind, JointId, PhysicsError, ShapeId, WorldSettings,
};
use crate::world::{CachedContact, CachedPair, ShapeSlot, World};
use aero_math::{Quat, Vec3};

const MAGIC: &[u8; 8] = b"AEROPH3D";
const VERSION: u32 = 1;
const MAX_ITEMS: u32 = 2_000_000;
const MAX_SNAPSHOT_BYTES: usize = 256 * 1024 * 1024;

struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    fn new() -> Self {
        let mut buf = Vec::with_capacity(1024);
        buf.extend_from_slice(MAGIC);
        buf.extend_from_slice(&VERSION.to_le_bytes());
        Self { buf }
    }
    fn u8(&mut self, v: u8) { self.buf.push(v); }
    fn bool(&mut self, v: bool) { self.buf.push(if v { 1 } else { 0 }); }
    fn u32(&mut self, v: u32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn f32(&mut self, v: f32) { self.buf.extend_from_slice(&v.to_le_bytes()); }
    fn vec3(&mut self, v: Vec3) { self.f32(v.x); self.f32(v.y); self.f32(v.z); }
    fn quat(&mut self, q: Quat) { self.f32(q.x); self.f32(q.y); self.f32(q.z); self.f32(q.w); }

    fn finish(mut self) -> Vec<u8> {
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &b in &self.buf {
            sum ^= b as u64;
            sum = sum.wrapping_mul(0x100_0000_01b3);
        }
        self.buf.extend_from_slice(&sum.to_le_bytes());
        self.buf
    }
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn new(data: &'a [u8]) -> Result<Self, PhysicsError> {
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
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &b in &data[..body_end] {
            sum ^= b as u64;
            sum = sum.wrapping_mul(0x100_0000_01b3);
        }
        if sum != expected {
            return Err(PhysicsError::new("snapshot checksum mismatch"));
        }
        let mut r = Self { data: &data[..body_end], pos: 8 };
        let ver = r.u32()?;
        if ver != VERSION {
            return Err(PhysicsError::new("unsupported snapshot version"));
        }
        Ok(r)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], PhysicsError> {
        let end = self.pos.checked_add(n)
            .ok_or_else(|| PhysicsError::new("snapshot offset overflow"))?;
        if end > self.data.len() {
            return Err(PhysicsError::new("unexpected end of snapshot"));
        }
        let slice = &self.data[self.pos..end];
        self.pos = end;
        Ok(slice)
    }
    fn u8(&mut self) -> Result<u8, PhysicsError> { Ok(self.take(1)?[0]) }
    fn bool(&mut self) -> Result<bool, PhysicsError> {
        match self.u8()? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(PhysicsError::new("invalid bool byte in snapshot")),
        }
    }
    fn u32(&mut self) -> Result<u32, PhysicsError> {
        let mut b = [0u8; 4];
        b.copy_from_slice(self.take(4)?);
        Ok(u32::from_le_bytes(b))
    }
    fn count(&mut self) -> Result<usize, PhysicsError> {
        let n = self.u32()?;
        if n > MAX_ITEMS {
            return Err(PhysicsError::new("snapshot item count exceeds limit"));
        }
        Ok(n as usize)
    }
    fn u64(&mut self) -> Result<u64, PhysicsError> {
        let mut b = [0u8; 8];
        b.copy_from_slice(self.take(8)?);
        Ok(u64::from_le_bytes(b))
    }
    fn f32(&mut self) -> Result<f32, PhysicsError> {
        let mut b = [0u8; 4];
        b.copy_from_slice(self.take(4)?);
        let v = f32::from_le_bytes(b);
        if !v.is_finite() {
            return Err(PhysicsError::new("non-finite float in snapshot"));
        }
        Ok(v)
    }
    fn vec3(&mut self) -> Result<Vec3, PhysicsError> {
        Ok(Vec3::new(self.f32()?, self.f32()?, self.f32()?))
    }
    fn quat(&mut self) -> Result<Quat, PhysicsError> {
        let q = Quat::new(self.f32()?, self.f32()?, self.f32()?, self.f32()?);
        if q.dot(q) < 1e-6 {
            return Err(PhysicsError::new("degenerate quaternion in snapshot"));
        }
        Ok(q.normalize())
    }
}

fn write_shape(w: &mut Writer, s: &Shape) {
    match *s {
        Shape::Sphere { radius } => { w.u8(1); w.f32(radius); }
        Shape::Capsule { half_height, radius } => { w.u8(2); w.f32(half_height); w.f32(radius); }
        Shape::Box { half } => { w.u8(3); w.vec3(half); }
        Shape::Cylinder { half_height, radius } => { w.u8(4); w.f32(half_height); w.f32(radius); }
        Shape::ConvexHull(ref h) => {
            w.u8(5);
            w.u32(h.vertices.len() as u32);
            for &v in &h.vertices { w.vec3(v); }
        }
        Shape::TriMesh(ref m) => {
            w.u8(6);
            w.u32(m.vertices.len() as u32);
            for &v in &m.vertices { w.vec3(v); }
            w.u32(m.indices.len() as u32);
            for &t in &m.indices { w.u32(t[0]); w.u32(t[1]); w.u32(t[2]); }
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

fn read_shape(r: &mut Reader<'_>, depth: usize) -> Result<Shape, PhysicsError> {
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
            Ok(Shape::ConvexHull(ConvexHull::from_points(&pts)?))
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

pub fn save_world(world: &World) -> Vec<u8> {
    let mut w = Writer::new();
    let s = &world.settings;
    w.vec3(s.gravity);
    w.u32(s.sub_steps);
    w.f32(s.contact_hertz);
    w.f32(s.contact_damping);
    w.f32(s.restitution_threshold);
    w.f32(s.max_depenetration_speed);
    w.f32(s.speculative_distance);
    w.bool(s.enable_sleeping);
    w.f32(s.sleep_linear_speed);
    w.f32(s.sleep_angular_speed);
    w.f32(s.sleep_time);
    w.bool(s.enable_ccd);
    w.f32(s.ccd_speed_threshold);
    w.u64(world.step_count);

    w.u32(world.shapes.len() as u32);
    for slot in &world.shapes {
        w.u32(slot.gen);
        w.bool(slot.shape.is_some());
        if let Some(ref shape) = slot.shape {
            write_shape(&mut w, shape);
        }
    }

    let b = &world.bodies;
    w.u32(b.len() as u32);
    for i in 0..b.len() {
        w.bool(b.alive[i]);
        w.u32(b.gen[i]);
        w.u8(b.kind[i]);
        w.u8(b.flags[i]);
        w.bool(b.allow_sleep[i]);
        w.vec3(Vec3::new(b.px[i], b.py[i], b.pz[i]));
        w.quat(Quat::new(b.qx[i], b.qy[i], b.qz[i], b.qw[i]));
        w.vec3(Vec3::new(b.vx[i], b.vy[i], b.vz[i]));
        w.vec3(Vec3::new(b.wx[i], b.wy[i], b.wz[i]));
        w.vec3(Vec3::new(b.fx[i], b.fy[i], b.fz[i]));
        w.vec3(Vec3::new(b.tx[i], b.ty[i], b.tz[i]));
        w.vec3(Vec3::new(b.lcx[i], b.lcy[i], b.lcz[i]));
        w.f32(b.inv_mass[i]);
        w.vec3(Vec3::new(b.inv_ix[i], b.inv_iy[i], b.inv_iz[i]));
        w.f32(b.linear_damping[i]);
        w.f32(b.angular_damping[i]);
        w.f32(b.gravity_scale[i]);
        w.f32(b.friction[i]);
        w.f32(b.restitution[i]);
        w.f32(b.rolling_res[i]);
        w.vec3(Vec3::new(b.svx[i], b.svy[i], b.svz[i]));
        w.u32(b.layer[i]);
        w.u32(b.mask[i]);
        w.u32(b.ignore_group[i]);
        w.u32(b.shape[i].index);
        w.u32(b.shape[i].gen);
        w.f32(b.sleep_timer[i]);
        w.u64(b.user_data[i]);
    }

    w.u32(world.pair_cache.len() as u32);
    for p in &world.pair_cache {
        w.u32(p.a);
        w.u32(p.b);
        w.bool(p.was_touching);
        w.u8(p.count);
        for c in &p.points[..p.count as usize] {
            w.u32(c.id);
            w.f32(c.normal_impulse);
            w.f32(c.t1_impulse);
            w.f32(c.t2_impulse);
            w.f32(c.roll_impulse);
        }
    }

    // Joints placeholder count (0 when empty; extended by joints module).
    w.u32(world.joints.len() as u32);
    let mut jfs = Vec::new();
    let mut jbs = Vec::new();
    for j in &world.joints {
        w.bool(j.alive);
        w.u32(j.gen);
        if j.alive {
            w.u32(j.a.index); w.u32(j.a.gen);
            w.u32(j.b.index); w.u32(j.b.gen);
            w.vec3(j.anchor_a); w.vec3(j.anchor_b);
            w.quat(j.frame_a); w.quat(j.frame_b);
            w.f32(j.break_force); w.f32(j.break_torque);
            w.bool(j.broken);
            w.u8(j.kind_tag());
            j.write_params(&mut jfs, &mut jbs);
            for &v in &jfs { w.f32(v); }
            for &v in &jbs { w.bool(v); }
        }
    }
    w.finish()
}

pub fn load_world(world: &mut World, data: &[u8]) -> Result<(), PhysicsError> {
    let mut r = Reader::new(data)?;
    let settings = WorldSettings {
        gravity: r.vec3()?,
        sub_steps: r.u32()?,
        contact_hertz: r.f32()?,
        contact_damping: r.f32()?,
        restitution_threshold: r.f32()?,
        max_depenetration_speed: r.f32()?,
        speculative_distance: r.f32()?,
        enable_sleeping: r.bool()?,
        sleep_linear_speed: r.f32()?,
        sleep_angular_speed: r.f32()?,
        sleep_time: r.f32()?,
        enable_ccd: r.bool()?,
        ccd_speed_threshold: r.f32()?,
    }.sanitize();
    let step_count = r.u64()?;

    let shape_count = r.count()?;
    let mut shapes = Vec::with_capacity(shape_count);
    for _ in 0..shape_count {
        let gen = r.u32()?;
        let present = r.bool()?;
        let shape = if present { Some(read_shape(&mut r, 0)?) } else { None };
        shapes.push(ShapeSlot { gen, shape });
    }

    let body_count = r.count()?;
    let mut bodies = BodyStore::default();
    let mut free_bodies = Vec::new();
    for i in 0..body_count {
        let alive = r.bool()?;
        let gen = r.u32()?;
        let kind_u8 = r.u8()?;
        if BodyKind::from_u8(kind_u8).is_none() {
            return Err(PhysicsError::new("invalid body kind in snapshot"));
        }
        let flags = r.u8()? & (FLAG_SENSOR | FLAG_CCD | FLAG_ASLEEP);
        let allow_sleep = r.bool()?;
        let p = r.vec3()?;
        let q = r.quat()?;
        let v = r.vec3()?;
        let w = r.vec3()?;
        let f = r.vec3()?;
        let t = r.vec3()?;
        let lc = r.vec3()?;
        let inv_mass = r.f32()?.max(0.0);
        let inv_i = r.vec3()?;
        let ld = r.f32()?.max(0.0);
        let ad = r.f32()?.max(0.0);
        let gs = r.f32()?;
        let fr = r.f32()?.clamp(0.0, 10.0);
        let re = r.f32()?.clamp(0.0, 1.0);
        let rr = r.f32()?.clamp(0.0, 10.0);
        let sv = r.vec3()?;
        let layer = r.u32()?;
        let mask = r.u32()?;
        let ignore_group = r.u32()?;
        let shape_id = ShapeId { index: r.u32()?, gen: r.u32()? };
        let sleep_timer = r.f32()?.max(0.0);
        let user_data = r.u64()?;
        if alive {
            let si = shape_id.index as usize;
            if si >= shapes.len() || shapes[si].gen != shape_id.gen || shapes[si].shape.is_none() {
                return Err(PhysicsError::new("body references invalid shape in snapshot"));
            }
        } else {
            free_bodies.push(i as u32);
        }
        bodies.alive.push(alive); bodies.gen.push(gen);
        bodies.kind.push(kind_u8); bodies.flags.push(flags); bodies.allow_sleep.push(allow_sleep);
        bodies.px.push(p.x); bodies.py.push(p.y); bodies.pz.push(p.z);
        bodies.qx.push(q.x); bodies.qy.push(q.y); bodies.qz.push(q.z); bodies.qw.push(q.w);
        bodies.vx.push(v.x); bodies.vy.push(v.y); bodies.vz.push(v.z);
        bodies.wx.push(w.x); bodies.wy.push(w.y); bodies.wz.push(w.z);
        bodies.fx.push(f.x); bodies.fy.push(f.y); bodies.fz.push(f.z);
        bodies.tx.push(t.x); bodies.ty.push(t.y); bodies.tz.push(t.z);
        bodies.dpx.push(0.0); bodies.dpy.push(0.0); bodies.dpz.push(0.0);
        bodies.dqx.push(0.0); bodies.dqy.push(0.0); bodies.dqz.push(0.0);
        bodies.lcx.push(lc.x); bodies.lcy.push(lc.y); bodies.lcz.push(lc.z);
        bodies.inv_mass.push(inv_mass);
        bodies.inv_ix.push(inv_i.x.max(0.0));
        bodies.inv_iy.push(inv_i.y.max(0.0));
        bodies.inv_iz.push(inv_i.z.max(0.0));
        bodies.ixx.push(0.0); bodies.iyy.push(0.0); bodies.izz.push(0.0);
        bodies.ixy.push(0.0); bodies.ixz.push(0.0); bodies.iyz.push(0.0);
        bodies.linear_damping.push(ld); bodies.angular_damping.push(ad);
        bodies.gravity_scale.push(gs);
        bodies.friction.push(fr); bodies.restitution.push(re); bodies.rolling_res.push(rr);
        bodies.svx.push(sv.x); bodies.svy.push(sv.y); bodies.svz.push(sv.z);
        bodies.layer.push(layer); bodies.mask.push(mask); bodies.ignore_group.push(ignore_group);
        bodies.shape.push(shape_id); bodies.proxy.push(crate::tree::NULL_NODE);
        bodies.sleep_timer.push(sleep_timer); bodies.island.push(u32::MAX);
        bodies.user_data.push(user_data);
    }
    bodies.free_list = free_bodies;

    let pair_count = r.count()?;
    let mut pair_cache = Vec::with_capacity(pair_count);
    for _ in 0..pair_count {
        let a = r.u32()?;
        let b = r.u32()?;
        if a as usize >= body_count || b as usize >= body_count {
            return Err(PhysicsError::new("pair cache index out of range"));
        }
        let was_touching = r.bool()?;
        let count = r.u8()?;
        if count > 4 {
            return Err(PhysicsError::new("pair contact count exceeds 4"));
        }
        let mut points = [CachedContact::default(); 4];
        for k in 0..count as usize {
            points[k] = CachedContact {
                id: r.u32()?,
                normal_impulse: r.f32()?.max(0.0),
                t1_impulse: r.f32()?,
                t2_impulse: r.f32()?,
                roll_impulse: r.f32()?,
            };
        }
        pair_cache.push(CachedPair { a, b, was_touching, count, points });
    }
    pair_cache.sort_unstable_by_key(|p| (p.a, p.b));

    let joint_count = r.count()?;
    let mut joints = Vec::with_capacity(joint_count);
    for _ in 0..joint_count {
        let alive = r.bool()?;
        let gen = r.u32()?;
        if !alive {
            joints.push(crate::joint::JointSlot::dead(gen));
            continue;
        }
        let a = crate::types::BodyId { index: r.u32()?, gen: r.u32()? };
        let b = crate::types::BodyId { index: r.u32()?, gen: r.u32()? };
        let anchor_a = r.vec3()?;
        let anchor_b = r.vec3()?;
        let frame_a = r.quat()?;
        let frame_b = r.quat()?;
        let break_force = r.f32()?.max(0.0);
        let break_torque = r.f32()?.max(0.0);
        let broken = r.bool()?;
        let tag = r.u8()?;
        let (nf, nb) = crate::joint::JointSlot::param_counts(tag)
            .ok_or_else(|| PhysicsError::new("unknown joint kind in snapshot"))?;
        let mut fs = Vec::with_capacity(nf);
        let mut bs = Vec::with_capacity(nb);
        for _ in 0..nf { fs.push(r.f32()?); }
        for _ in 0..nb { bs.push(r.bool()?); }
        let mut slot = crate::joint::JointSlot::read_params(
            tag, gen, a, b, anchor_a, anchor_b, frame_a, frame_b, break_force, break_torque, broken,
            &fs, &bs,
        )?;
        let _ = JointId::INVALID;
        if (a.index as usize) >= body_count || (b.index as usize) >= body_count {
            return Err(PhysicsError::new("joint body out of range"));
        }
        slot.alive = true;
        joints.push(slot);
    }

    if r.pos != r.data.len() {
        return Err(PhysicsError::new("trailing bytes in snapshot"));
    }

    // Commit only after complete validation succeeds so failed restores leave world intact.
    world.settings = settings;
    world.step_count = step_count;
    world.shapes = shapes;
    world.bodies = bodies;
    world.pair_cache = pair_cache;
    world.joints = joints;
    world.rebuild_tree();
    world.events.clear();
    world.broken_joints.clear();
    Ok(())
}

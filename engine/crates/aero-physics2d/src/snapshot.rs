//! Exact byte snapshots for `World2D` that validate checksums and reject bad bytes safely.

use crate::body::{BodyStore2D, FLAG_ASLEEP, FLAG_CCD, FLAG_SENSOR};
use crate::joint::JointSlot2D;
use crate::shape::{ChainSegment2D, CompoundChild2D, Polygon2D, Shape2D};
use crate::types::{BodyId2D, BodyKind2D, PhysicsError2D, ShapeId2D, WorldSettings2D};
use crate::world::{CachedContact2D, CachedPair2D, ShapeSlot2D, World2D};
use aero_math::{sin_cos, Vec2};

const MAGIC: &[u8; 8] = b"AEROPH2D";
const VERSION: u32 = 1;
const MAX_ITEMS: u32 = 2_000_000;
const MAX_BYTES: usize = 256 * 1024 * 1024;

struct W(Vec<u8>);
impl W {
    fn new() -> Self {
        let mut v = Vec::with_capacity(512);
        v.extend_from_slice(MAGIC); v.extend_from_slice(&VERSION.to_le_bytes());
        Self(v)
    }
    fn u8(&mut self, x: u8) { self.0.push(x); }
    fn bool(&mut self, x: bool) { self.u8(if x { 1 } else { 0 }); }
    fn u32(&mut self, x: u32) { self.0.extend_from_slice(&x.to_le_bytes()); }
    fn u64(&mut self, x: u64) { self.0.extend_from_slice(&x.to_le_bytes()); }
    fn f32(&mut self, x: f32) { self.0.extend_from_slice(&x.to_le_bytes()); }
    fn vec2(&mut self, v: Vec2) { self.f32(v.x); self.f32(v.y); }
    fn finish(mut self) -> Vec<u8> {
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &b in &self.0 { sum ^= b as u64; sum = sum.wrapping_mul(0x100_0000_01b3); }
        self.0.extend_from_slice(&sum.to_le_bytes());
        self.0
    }
}

struct R<'a> { d: &'a [u8], pos: usize }
impl<'a> R<'a> {
    fn new(data: &'a [u8]) -> Result<Self, PhysicsError2D> {
        if data.len() > MAX_BYTES || data.len() < 20 {
            return Err(PhysicsError2D::new("bad 2d snapshot len"));
        }
        if &data[0..8] != MAGIC { return Err(PhysicsError2D::new("bad 2d snapshot magic")); }
        let end = data.len() - 8;
        let mut eb = [0u8; 8]; eb.copy_from_slice(&data[end..]);
        let mut sum = 0xcbf2_9ce4_8422_2325u64;
        for &b in &data[..end] { sum ^= b as u64; sum = sum.wrapping_mul(0x100_0000_01b3); }
        if sum != u64::from_le_bytes(eb) { return Err(PhysicsError2D::new("2d snapshot checksum mismatch")); }
        let mut r = Self { d: &data[..end], pos: 8 };
        if r.u32()? != VERSION { return Err(PhysicsError2D::new("unsupported 2d snapshot version")); }
        Ok(r)
    }
    fn take(&mut self, n: usize) -> Result<&'a [u8], PhysicsError2D> {
        let end = self.pos.checked_add(n).ok_or_else(|| PhysicsError2D::new("overflow"))?;
        if end > self.d.len() { return Err(PhysicsError2D::new("truncated 2d snapshot")); }
        let s = &self.d[self.pos..end]; self.pos = end; Ok(s)
    }
    fn u8(&mut self) -> Result<u8, PhysicsError2D> { Ok(self.take(1)?[0]) }
    fn bool(&mut self) -> Result<bool, PhysicsError2D> {
        match self.u8()? { 0 => Ok(false), 1 => Ok(true), _ => Err(PhysicsError2D::new("bad bool")) }
    }
    fn u32(&mut self) -> Result<u32, PhysicsError2D> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?); Ok(u32::from_le_bytes(b))
    }
    fn count(&mut self) -> Result<usize, PhysicsError2D> {
        let n = self.u32()?;
        if n > MAX_ITEMS { return Err(PhysicsError2D::new("count too large")); }
        Ok(n as usize)
    }
    fn u64(&mut self) -> Result<u64, PhysicsError2D> {
        let mut b = [0u8; 8]; b.copy_from_slice(self.take(8)?); Ok(u64::from_le_bytes(b))
    }
    fn f32(&mut self) -> Result<f32, PhysicsError2D> {
        let mut b = [0u8; 4]; b.copy_from_slice(self.take(4)?);
        let v = f32::from_le_bytes(b);
        if !v.is_finite() { return Err(PhysicsError2D::new("non-finite float")); }
        Ok(v)
    }
    fn vec2(&mut self) -> Result<Vec2, PhysicsError2D> { Ok(Vec2::new(self.f32()?, self.f32()?)) }
}

fn write_shape(w: &mut W, s: &Shape2D) {
    match *s {
        Shape2D::Circle { radius } => { w.u8(1); w.f32(radius); }
        Shape2D::Capsule { half_height, radius } => { w.u8(2); w.f32(half_height); w.f32(radius); }
        Shape2D::Polygon(ref p) => {
            w.u8(3);
            w.u32(p.vertices.len() as u32);
            for &v in &p.vertices { w.vec2(v); }
        }
        Shape2D::Segment { a, b } => { w.u8(4); w.vec2(a); w.vec2(b); }
        Shape2D::Chain { ref segments, one_sided } => {
            w.u8(5); w.bool(one_sided); w.u32(segments.len() as u32);
            for sg in segments { w.vec2(sg.ghost_prev); w.vec2(sg.p1); w.vec2(sg.p2); w.vec2(sg.ghost_next); }
        }
        Shape2D::OneWayPlatform { a, b, normal } => { w.u8(6); w.vec2(a); w.vec2(b); w.vec2(normal); }
        Shape2D::Compound(ref ch) => {
            w.u8(7); w.u32(ch.len() as u32);
            for c in ch { w.vec2(c.offset); w.f32(c.angle); write_shape(w, &c.shape); }
        }
    }
}

fn read_shape(r: &mut R<'_>, depth: usize) -> Result<Shape2D, PhysicsError2D> {
    if depth > 8 { return Err(PhysicsError2D::new("compound too deep")); }
    match r.u8()? {
        1 => Shape2D::circle(r.f32()?),
        2 => Shape2D::capsule(r.f32()?, r.f32()?),
        3 => {
            let n = r.count()?;
            if n < 3 || n > 1024 { return Err(PhysicsError2D::new("bad polygon len")); }
            let mut v = Vec::with_capacity(n);
            for _ in 0..n { v.push(r.vec2()?); }
            Ok(Shape2D::Polygon(Polygon2D::from_points(&v)?))
        }
        4 => Ok(Shape2D::Segment { a: r.vec2()?, b: r.vec2()? }),
        5 => {
            let one_sided = r.bool()?;
            let n = r.count()?;
            if n > 100_000 { return Err(PhysicsError2D::new("chain too long")); }
            let mut segs = Vec::with_capacity(n);
            for _ in 0..n {
                segs.push(ChainSegment2D {
                    ghost_prev: r.vec2()?, p1: r.vec2()?, p2: r.vec2()?, ghost_next: r.vec2()?,
                });
            }
            Ok(Shape2D::Chain { segments: segs, one_sided })
        }
        6 => Ok(Shape2D::OneWayPlatform {
            a: r.vec2()?, b: r.vec2()?, normal: r.vec2()?.normalize_or(Vec2::Y),
        }),
        7 => {
            let n = r.count()?;
            if n == 0 || n > 1024 { return Err(PhysicsError2D::new("bad compound len")); }
            let mut ch = Vec::with_capacity(n);
            for _ in 0..n {
                ch.push(CompoundChild2D {
                    offset: r.vec2()?, angle: r.f32()?, shape: read_shape(r, depth + 1)?,
                });
            }
            Ok(Shape2D::Compound(ch))
        }
        _ => Err(PhysicsError2D::new("unknown 2d shape tag")),
    }
}

pub fn save_world_2d(world: &World2D) -> Vec<u8> {
    let mut w = W::new();
    let s = &world.settings;
    w.vec2(s.gravity); w.u32(s.sub_steps); w.f32(s.contact_hertz); w.f32(s.contact_damping);
    w.f32(s.restitution_threshold); w.f32(s.max_depenetration_speed); w.f32(s.speculative_distance);
    w.bool(s.enable_sleeping); w.f32(s.sleep_linear_speed); w.f32(s.sleep_angular_speed);
    w.f32(s.sleep_time); w.bool(s.enable_ccd); w.u64(world.step_count);

    w.u32(world.shapes.len() as u32);
    for sl in &world.shapes {
        w.u32(sl.gen);
        w.bool(sl.shape.is_some());
        if let Some(ref sh) = sl.shape { write_shape(&mut w, sh); }
    }

    let b = &world.bodies;
    w.u32(b.len() as u32);
    for i in 0..b.len() {
        w.bool(b.alive[i]); w.u32(b.gen[i]); w.u8(b.kind[i]); w.u8(b.flags[i]); w.bool(b.allow_sleep[i]);
        w.f32(b.px[i]); w.f32(b.py[i]); w.f32(b.angle[i]);
        w.f32(b.vx[i]); w.f32(b.vy[i]); w.f32(b.w[i]);
        w.f32(b.fx[i]); w.f32(b.fy[i]); w.f32(b.torque[i]);
        w.f32(b.inv_mass[i]); w.f32(b.inv_inertia[i]);
        w.f32(b.linear_damping[i]); w.f32(b.angular_damping[i]); w.f32(b.gravity_scale[i]);
        w.f32(b.friction[i]); w.f32(b.restitution[i]); w.f32(b.rolling_res[i]); w.f32(b.surface_speed[i]);
        w.u32(b.layer[i]); w.u32(b.mask[i]); w.u32(b.ignore_group[i]);
        w.u32(b.shape[i].index); w.u32(b.shape[i].gen); w.f32(b.sleep_timer[i]);
    }

    w.u32(world.pair_cache.len() as u32);
    for p in &world.pair_cache {
        w.u32(p.a); w.u32(p.b); w.bool(p.was_touching); w.u8(p.count);
        for c in &p.points[..p.count as usize] { w.u32(c.id); w.f32(c.n_imp); w.f32(c.t_imp); }
    }

    let (mut fs, mut bs) = (Vec::new(), Vec::new());
    w.u32(world.joints.len() as u32);
    for j in &world.joints {
        w.bool(j.alive); w.u32(j.gen);
        if j.alive {
            w.u32(j.a.index); w.u32(j.a.gen); w.u32(j.b.index); w.u32(j.b.gen);
            w.vec2(j.anchor_a); w.vec2(j.anchor_b);
            w.f32(j.break_force); w.f32(j.break_torque); w.bool(j.broken);
            w.u8(j.tag());
            j.write_params(&mut fs, &mut bs);
            for &v in &fs { w.f32(v); }
            for &v in &bs { w.bool(v); }
        }
    }
    w.finish()
}

pub fn load_world_2d(world: &mut World2D, data: &[u8]) -> Result<(), PhysicsError2D> {
    let mut r = R::new(data)?;
    let settings = WorldSettings2D {
        gravity: r.vec2()?, sub_steps: r.u32()?, contact_hertz: r.f32()?, contact_damping: r.f32()?,
        restitution_threshold: r.f32()?, max_depenetration_speed: r.f32()?, speculative_distance: r.f32()?,
        enable_sleeping: r.bool()?, sleep_linear_speed: r.f32()?, sleep_angular_speed: r.f32()?,
        sleep_time: r.f32()?, enable_ccd: r.bool()?,
    }.sanitize();
    let step_count = r.u64()?;
    let sc = r.count()?;
    let mut shapes = Vec::with_capacity(sc);
    for _ in 0..sc {
        let gen = r.u32()?;
        let present = r.bool()?;
        let shape = if present { Some(read_shape(&mut r, 0)?) } else { None };
        shapes.push(ShapeSlot2D { gen, shape });
    }
    let bc = r.count()?;
    let mut b = BodyStore2D::default();
    for i in 0..bc {
        let alive = r.bool()?; let gen = r.u32()?; let k = r.u8()?;
        if BodyKind2D::from_u8(k).is_none() { return Err(PhysicsError2D::new("bad body kind")); }
        let flags = r.u8()? & (FLAG_SENSOR | FLAG_CCD | FLAG_ASLEEP);
        let allow_sleep = r.bool()?;
        let (px, py, angle) = (r.f32()?, r.f32()?, r.f32()?);
        let (sn, cs) = sin_cos(angle);
        let (vx, vy, w) = (r.f32()?, r.f32()?, r.f32()?);
        let (fx, fy, tq) = (r.f32()?, r.f32()?, r.f32()?);
        let (im, ii) = (r.f32()?.max(0.0), r.f32()?.max(0.0));
        let (ld, ad, gs) = (r.f32()?.max(0.0), r.f32()?.max(0.0), r.f32()?);
        let (fr, re, rr, ss) = (
            r.f32()?.clamp(0.0, 10.0), r.f32()?.clamp(0.0, 1.0),
            r.f32()?.clamp(0.0, 10.0), r.f32()?,
        );
        let (layer, mask, ig) = (r.u32()?, r.u32()?, r.u32()?);
        let sid = ShapeId2D { index: r.u32()?, gen: r.u32()? };
        let st = r.f32()?.max(0.0);
        if alive {
            let si = sid.index as usize;
            if si >= shapes.len() || shapes[si].gen != sid.gen || shapes[si].shape.is_none() {
                return Err(PhysicsError2D::new("invalid shape reference"));
            }
        } else { b.free_list.push(i as u32); }
        b.alive.push(alive); b.gen.push(gen); b.kind.push(k);
        b.flags.push(flags); b.allow_sleep.push(allow_sleep);
        b.px.push(px); b.py.push(py); b.angle.push(angle); b.cos.push(cs); b.sin.push(sn);
        b.vx.push(vx); b.vy.push(vy); b.w.push(w);
        b.fx.push(fx); b.fy.push(fy); b.torque.push(tq);
        b.dpx.push(0.0); b.dpy.push(0.0); b.da.push(0.0);
        b.inv_mass.push(im); b.inv_inertia.push(ii);
        b.linear_damping.push(ld); b.angular_damping.push(ad); b.gravity_scale.push(gs);
        b.friction.push(fr); b.restitution.push(re); b.rolling_res.push(rr); b.surface_speed.push(ss);
        b.layer.push(layer); b.mask.push(mask); b.ignore_group.push(ig);
        b.shape.push(sid); b.proxy.push(crate::tree::NULL_NODE);
        b.sleep_timer.push(st); b.island.push(u32::MAX);
    }
    let pc = r.count()?;
    let mut cache = Vec::with_capacity(pc);
    for _ in 0..pc {
        let a = r.u32()?; let b_i = r.u32()?;
        if a as usize >= bc || b_i as usize >= bc {
            return Err(PhysicsError2D::new("pair index out of range"));
        }
        let wt = r.bool()?; let cnt = r.u8()?;
        if cnt > 2 { return Err(PhysicsError2D::new("2d pair count > 2")); }
        let mut pts = [CachedContact2D::default(); 2];
        for k in 0..cnt as usize {
            pts[k] = CachedContact2D {
                id: r.u32()?, n_imp: r.f32()?.max(0.0), t_imp: r.f32()?,
            };
        }
        cache.push(CachedPair2D { a, b: b_i, was_touching: wt, count: cnt, points: pts });
    }
    let jc = r.count()?;
    let mut joints = Vec::with_capacity(jc);
    for _ in 0..jc {
        let alive = r.bool()?; let gen = r.u32()?;
        if !alive { joints.push(JointSlot2D::dead(gen)); continue; }
        let a = BodyId2D { index: r.u32()?, gen: r.u32()? };
        let b_i = BodyId2D { index: r.u32()?, gen: r.u32()? };
        let (aa, ab, bf, bt, brk, tag) = (
            r.vec2()?, r.vec2()?, r.f32()?.max(0.0), r.f32()?.max(0.0), r.bool()?, r.u8()?,
        );
        let (nf, nb) = JointSlot2D::param_counts(tag).ok_or_else(|| PhysicsError2D::new("bad 2d joint tag"))?;
        let mut fs = Vec::with_capacity(nf); for _ in 0..nf { fs.push(r.f32()?); }
        let mut bs = Vec::with_capacity(nb); for _ in 0..nb { bs.push(r.bool()?); }
        joints.push(JointSlot2D::read_params(tag, gen, a, b_i, aa, ab, bf, bt, brk, &fs, &bs)?);
    }
    if r.pos != r.d.len() { return Err(PhysicsError2D::new("trailing bytes")); }
    world.settings = settings; world.step_count = step_count; world.shapes = shapes;
    world.bodies = b; world.pair_cache = cache; world.joints = joints;
    world.rebuild_tree(); world.events.clear(); world.broken_joints.clear();
    Ok(())
}

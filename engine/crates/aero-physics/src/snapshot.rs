//! Snapshot serialization and safe, bounds-checked byte deserialization for `World`.

use crate::body::{BodyStore, FLAG_ASLEEP, FLAG_CCD, FLAG_SENSOR};
use crate::joint::JointSlot;
use crate::snapshot_shape::{read_shape, write_shape, Reader, Writer};
use crate::types::{BodyId, BodyKind, PhysicsError, ShapeId, WorldSettings};
use crate::world::{CachedContact, CachedPair, CachedPairPose, ShapeSlot, World};
use aero_math::{Quat, Vec3};

pub(crate) const MAGIC: &[u8; 8] = b"AEROPH3D";
pub(crate) const VERSION: u32 = 7;
pub(crate) const MAX_ITEMS: u32 = 2_000_000;
pub(crate) const MAX_SNAPSHOT_BYTES: usize = 256 * 1024 * 1024;

pub fn save_world(world: &World, out: &mut Vec<u8>) {
    let est = 256 + world.bodies.len() * 192 + world.pair_cache.len() * 256 + world.joints.len() * 128;
    out.reserve(est.min(64 * 1024 * 1024));
    let mut w = Writer::new(out);
    let s = &world.settings;
    w.vec3(s.gravity);
    w.u32(s.sub_steps);
    w.u32(s.velocity_iterations);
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

    // New things take the places that were left last, so the order counts.
    for free in [&world.shape_free, &world.bodies.free_list] {
        w.u32(free.len() as u32);
        for i in free { w.u32(*i); }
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
        w.f32s([b.linear_damping[i], b.angular_damping[i], b.gravity_scale[i]]);
        w.f32s([b.friction[i], b.restitution[i], b.rolling_res[i]]);
        w.u8(b.mat_kind[i]);
        w.vec3(Vec3::new(b.svx[i], b.svy[i], b.svz[i]));
        w.u32s([b.layer[i], b.mask[i], b.ignore_group[i], b.shape[i].index, b.shape[i].gen]);
        w.f32(b.sleep_timer[i]);
        w.f32s(b.still[i]);
        w.u64(b.user_data[i]);
    }

    w.u32(world.pair_cache.len() as u32);
    for (pi, p) in world.pair_cache.iter().enumerate() {
        w.u32(p.a);
        w.u32(p.b);
        w.bool(p.was_touching);
        w.u8(p.count);
        w.u8(p.color);
        for c in &p.points[..p.count as usize] {
            w.u32(c.id);
            w.f32s([c.normal_impulse, c.t1_impulse, c.t2_impulse, c.roll_impulse]);
        }
        let pose = world.pair_poses.get(pi).copied().unwrap_or_default();
        w.vec3(pose.rel_p);
        w.quat(pose.rel_q);
        w.vec3(pose.local_normal);
        w.u8(pose.age);
        let con_slot = pose.con_slot as usize;
        let has_con = con_slot < world.narrow_cons.len();
        w.bool(has_con);
        for k in 0..p.count as usize {
            w.vec3(pose.local_a[k]);
            w.vec3(pose.local_b[k]);
            w.f32(pose.sep[k]);
            if has_con {
                let c = &world.narrow_cons[con_slot][k];
                w.f32s([c.t1x, c.t1y, c.t1z, c.t2x, c.t2y, c.t2z, c.normal_mass, c.t1_mass, c.t2_mass]);
                w.f32s([c.friction, c.restitution, c.rolling_res, c.sv_t1, c.sv_t2, c.anchor_radius, c.inv_masses]);
            }
        }
    }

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
    w.u32(world.still_ticks.len() as u32);
    for &st in &world.still_ticks {
        w.u32(st as u32);
    }
    w.u32(world.weld_clusters.len() as u32);
    for c in &world.weld_clusters {
        w.u32(c.root);
        w.u32(c.members.len() as u32);
        for k in 0..c.members.len() {
            w.u32(c.members[k]);
            w.vec3(c.local_pos[k]);
            w.quat(c.local_rot[k]);
            w.f32(c.orig_inv_mass[k]);
            w.vec3(c.orig_inv_i[k]);
        }
        w.vec3(c.com);
        w.quat(c.rot);
        w.vec3(c.vel);
        w.vec3(c.ang_vel);
        w.f32(c.inv_mass);
        w.vec3(c.inv_i_local);
    }
    w.finish();
}

pub fn load_world(world: &mut World, data: &[u8]) -> Result<(), PhysicsError> {
    let mut r = Reader::new(data)?;
    let settings = WorldSettings {
        gravity: r.vec3()?,
        sub_steps: r.u32()?,
        velocity_iterations: r.u32()?,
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
        let min_half = shape.as_ref().map_or(0.0, |s| s.local_bounds().half().min_element().max(0.0));
        shapes.push(ShapeSlot { gen, shape, min_half });
    }

    let mut free = [Vec::new(), Vec::new()];
    for list in &mut free {
        for _ in 0..r.count()? { list.push(r.u32()?); }
    }
    let [shape_free, free_bodies] = free;
    if shape_free.iter().any(|i| shapes.get(*i as usize).is_none_or(|s| s.shape.is_some())) {
        return Err(PhysicsError::new("free shape in use in snapshot"));
    }

    let body_count = r.count()?;
    let mut bodies = BodyStore::default();
    let mut dead = 0;
    for _ in 0..body_count {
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
        let mat_kind = r.u8()?.min(crate::types::MAT_WATER);
        let sv = r.vec3()?;
        let layer = r.u32()?;
        let mask = r.u32()?;
        let ignore_group = r.u32()?;
        let shape_id = ShapeId { index: r.u32()?, gen: r.u32()? };
        let sleep_timer = r.f32()?.max(0.0);
        let mut still = [0.0; 8];
        for x in &mut still { *x = r.f32()?; }
        let user_data = r.u64()?;
        if alive {
            let si = shape_id.index as usize;
            if si >= shapes.len() || shapes[si].gen != shape_id.gen || shapes[si].shape.is_none() {
                return Err(PhysicsError::new("body references invalid shape in snapshot"));
            }
        } else {
            dead += 1;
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
        bodies.pvx.push(0.0); bodies.pvy.push(0.0); bodies.pvz.push(0.0);
        bodies.pwx.push(0.0); bodies.pwy.push(0.0); bodies.pwz.push(0.0);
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
        bodies.mat_kind.push(mat_kind);
        bodies.svx.push(sv.x); bodies.svy.push(sv.y); bodies.svz.push(sv.z);
        bodies.layer.push(layer); bodies.mask.push(mask); bodies.ignore_group.push(ignore_group);
        bodies.shape.push(shape_id); bodies.proxy.push(crate::tree::NULL_NODE);
        bodies.sleep_timer.push(sleep_timer); bodies.still.push(still); bodies.island.push(u32::MAX);
        bodies.user_data.push(user_data);
    }
    if free_bodies.len() != dead || free_bodies.iter().any(|i| bodies.alive.get(*i as usize) != Some(&false)) {
        return Err(PhysicsError::new("free body in use in snapshot"));
    }
    bodies.free_list = free_bodies;

    let pair_count = r.count()?;
    let mut pairs_all = Vec::with_capacity(pair_count);
    let mut narrow_cons = Vec::new();
    for _ in 0..pair_count {
        let a = r.u32()?;
        let b = r.u32()?;
        if a as usize >= body_count || b as usize >= body_count {
            return Err(PhysicsError::new("pair cache index out of range"));
        }
        let was_touching = r.bool()?;
        let count = r.u8()?;
        let color = r.u8()?;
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
        let rel_p = r.vec3()?;
        let rel_q = r.quat()?;
        let local_normal = r.vec3()?;
        let age = r.u8()?;
        let has_con = r.bool()?;
        let mut pose = CachedPairPose {
            rel_p,
            rel_q,
            local_normal,
            age,
            con_slot: u32::MAX,
            ..CachedPairPose::default()
        };
        let mut con_arr = [crate::solver_wide::ContactConstraint::default(); 4];
        for k in 0..count as usize {
            pose.local_a[k] = r.vec3()?;
            pose.local_b[k] = r.vec3()?;
            pose.sep[k] = r.f32()?;
            if has_con {
                let t1 = r.vec3()?;
                let t2 = r.vec3()?;
                let mut c = crate::solver_wide::ContactConstraint::default();
                c.a = a; c.b = b;
                c.t1x = t1.x; c.t1y = t1.y; c.t1z = t1.z;
                c.t2x = t2.x; c.t2y = t2.y; c.t2z = t2.z;
                c.normal_mass = r.f32()?;
                c.t1_mass = r.f32()?;
                c.t2_mass = r.f32()?;
                c.friction = r.f32()?;
                c.restitution = r.f32()?;
                c.rolling_res = r.f32()?;
                c.sv_t1 = r.f32()?;
                c.sv_t2 = r.f32()?;
                c.anchor_radius = r.f32()?;
                c.inv_masses = r.f32()?;
                con_arr[k] = c;
            }
        }
        if has_con {
            pose.con_slot = narrow_cons.len() as u32;
            narrow_cons.push(con_arr);
        }
        pairs_all.push((CachedPair { a, b, was_touching, count, color, points }, pose));
    }
    pairs_all.sort_by_key(|(p, _)| (p.a, p.b));
    let mut pair_cache = Vec::with_capacity(pair_count);
    let mut pair_poses = Vec::with_capacity(pair_count);
    for (p, pose) in pairs_all {
        pair_cache.push(p);
        pair_poses.push(pose);
    }

    let joint_count = r.count()?;
    let mut joints = Vec::with_capacity(joint_count);
    for _ in 0..joint_count {
        let alive = r.bool()?;
        let gen = r.u32()?;
        if !alive {
            joints.push(JointSlot::dead(gen));
            continue;
        }
        let a = BodyId { index: r.u32()?, gen: r.u32()? };
        let b = BodyId { index: r.u32()?, gen: r.u32()? };
        let anchor_a = r.vec3()?;
        let anchor_b = r.vec3()?;
        let frame_a = r.quat()?;
        let frame_b = r.quat()?;
        let break_force = r.f32()?.max(0.0);
        let break_torque = r.f32()?.max(0.0);
        let broken = r.bool()?;
        let tag = r.u8()?;
        let (nf, nb) = JointSlot::param_counts(tag)
            .ok_or_else(|| PhysicsError::new("unknown joint kind in snapshot"))?;
        let mut fs = Vec::with_capacity(nf);
        let mut bs = Vec::with_capacity(nb);
        for _ in 0..nf { fs.push(r.f32()?); }
        for _ in 0..nb { bs.push(r.bool()?); }
        let slot = JointSlot::read_params(
            tag, gen, a, b, anchor_a, anchor_b, frame_a, frame_b,
            break_force, break_torque, broken, &fs, &bs,
        )?;
        if (a.index as usize) >= body_count || (b.index as usize) >= body_count {
            return Err(PhysicsError::new("joint body out of range"));
        }
        joints.push(slot);
    }

    let still_len = r.count()?;
    let mut still_ticks = Vec::with_capacity(still_len);
    for _ in 0..still_len {
        still_ticks.push(r.u32()?.min(u16::MAX as u32) as u16);
    }
    let cluster_len = r.count()?;
    let mut weld_clusters = Vec::with_capacity(cluster_len);
    for _ in 0..cluster_len {
        let root = r.u32()?;
        let mc = r.count()?;
        let mut members = Vec::with_capacity(mc);
        let mut local_pos = Vec::with_capacity(mc);
        let mut local_rot = Vec::with_capacity(mc);
        let mut orig_inv_mass = Vec::with_capacity(mc);
        let mut orig_inv_i = Vec::with_capacity(mc);
        for _ in 0..mc {
            let m = r.u32()?;
            if m as usize >= body_count {
                return Err(PhysicsError::new("weld member out of range"));
            }
            members.push(m);
            local_pos.push(r.vec3()?);
            local_rot.push(r.quat()?);
            orig_inv_mass.push(r.f32()?.max(0.0));
            orig_inv_i.push(r.vec3()?);
        }
        let com = r.vec3()?;
        let rot = r.quat()?;
        let vel = r.vec3()?;
        let ang_vel = r.vec3()?;
        let inv_mass = r.f32()?.max(0.0);
        let inv_i_local = r.vec3()?;
        if root as usize >= body_count || mc < 2 {
            return Err(PhysicsError::new("invalid weld cluster in snapshot"));
        }
        let ri = root as usize;
        weld_clusters.push(crate::weld::WeldCluster {
            root, members, local_pos, local_rot, orig_inv_mass, orig_inv_i,
            com, rot, vel, ang_vel, inv_mass, inv_i_local,
            saved_root_pos: bodies.pos(ri),
            saved_root_rot: bodies.rot(ri),
            saved_root_inv_m: bodies.inv_mass[ri],
            saved_root_inv_i: Vec3::new(bodies.inv_ix[ri], bodies.inv_iy[ri], bodies.inv_iz[ri]),
            saved_root_world_i: [0.0; 6],
        });
    }

    if r.pos != r.data.len() {
        return Err(PhysicsError::new("trailing bytes in snapshot"));
    }

    world.settings = settings;
    world.step_count = step_count;
    world.shapes = shapes;
    world.shape_free = shape_free;
    world.bodies = bodies;
    world.pair_cache = pair_cache;
    world.pair_poses = pair_poses;
    world.narrow_cons = narrow_cons;
    world.joints = joints;
    world.still_ticks = still_ticks;
    world.weld_clusters = weld_clusters;
    world.weld_rebuild_index();
    world.rebuild_tree();
    world.events.clear();
    world.broken_joints.clear();
    Ok(())
}

//! Serialization of `aero-mech` Part B state (joints, doors, lifts, cars, ragdolls, PBD, sweeps).

use crate::deform::{PbdSlot, RagdollSlot, StandUpSlot};
use crate::extras::{SweepSlot, VehicleSlot};
use crate::joints::{DoorSlot, JointSlot, LiftSlot};
use crate::rubble::{stuff, BlastSlot, Link, Piece, Rubble};
use crate::rubble_blast::{Boom, Wave};
use crate::rubble_mesh::Solid;
use crate::snapshot::{R, W};
use crate::water::WaterSlot;
use crate::Mechanics;
use aero_math::Vec3;
use aero_physics::water::WaterGrid;
use aero_physics::{
    stress::Six, BodyId, Cut, DistanceLink, Drivetrain, JointId, PbdSystem, ParticlePin, Pattern,
    PatternKind, QueryFilter, Ragdoll, ShapeId, Stress, Vehicle, WheelDesc, WheelState,
};
use aero_world::Entity;
use std::collections::BTreeMap;
use std::sync::Arc;

fn write_entity(w: &mut W, e: Entity) { w.u32(e.index); w.u32(e.generation); }
fn read_entity(r: &mut R<'_>) -> Result<Entity, String> {
    Ok(Entity { index: r.u32()?, generation: r.u32()? })
}

fn write_pbd(w: &mut W, s: &PbdSlot) {
    write_entity(w, s.entity);
    w.u32(s.seen);
    w.f32(s.sys.particle_radius); w.f32(s.sys.damping);
    w.vec3(s.sys.gravity); w.vec3(s.sys.wind); w.f32(s.sys.wind_drag);
    w.u32(s.sys.iterations as u32);
    w.u32(((s.sys.cols as u32) << 16) | (s.sys.rows as u32));
    w.u32(s.sys.positions.len() as u32);
    for i in 0..s.sys.positions.len() {
        w.vec3(s.sys.positions[i]);
        w.vec3(s.sys.prev_positions[i]);
        w.vec3(s.sys.velocities[i]);
        w.f32(s.sys.inv_mass[i]);
    }
    w.u32(s.sys.links.len() as u32);
    for l in &s.sys.links {
        w.u32(l.a as u32); w.u32(l.b as u32);
        w.f32(l.rest_length); w.f32(l.compliance); w.f32(l.tear_ratio); w.bool(l.torn);
    }
    w.u32(s.sys.pins.len() as u32);
    for p in &s.sys.pins {
        w.u32(p.particle as u32);
        w.u32(p.body.index); w.u32(p.body.gen);
        w.vec3(p.local_offset);
    }
}

fn read_pbd(r: &mut R<'_>) -> Result<PbdSlot, String> {
    let entity = read_entity(r)?;
    let seen = r.u32()?;
    let particle_radius = r.f32()?;
    let damping = r.f32()?;
    let gravity = r.vec3()?;
    let wind = r.vec3()?;
    let wind_drag = r.f32()?;
    let iterations = r.u32()? as usize;
    let dims = r.u32()?;
    let (cols, rows) = ((dims >> 16) as u16, (dims & 0xffff) as u16);
    let np = r.count()?;
    let mut positions = Vec::with_capacity(np);
    let mut prev_positions = Vec::with_capacity(np);
    let mut velocities = Vec::with_capacity(np);
    let mut inv_mass = Vec::with_capacity(np);
    for _ in 0..np {
        positions.push(r.vec3()?);
        prev_positions.push(r.vec3()?);
        velocities.push(r.vec3()?);
        inv_mass.push(r.f32()?);
    }
    let nl = r.count()?;
    let mut links = Vec::with_capacity(nl);
    for _ in 0..nl {
        let a = r.u32()? as usize;
        let b = r.u32()? as usize;
        if a >= np || b >= np { return Err("pbd link index out of range".into()); }
        links.push(DistanceLink {
            a, b, rest_length: r.f32()?, compliance: r.f32()?, tear_ratio: r.f32()?, torn: r.bool()?,
        });
    }
    let npi = r.count()?;
    let mut pins = Vec::with_capacity(npi);
    for _ in 0..npi {
        let particle = r.u32()? as usize;
        if particle >= np { return Err("pbd pin index out of range".into()); }
        pins.push(ParticlePin {
            particle, body: BodyId { index: r.u32()?, gen: r.u32()? }, local_offset: r.vec3()?,
        });
    }
    Ok(PbdSlot {
        entity, seen,
        sys: PbdSystem {
            positions, prev_positions, velocities, inv_mass, links, pins,
            particle_radius, damping, gravity, wind, wind_drag, iterations,
            cols, rows,
            filter: QueryFilter::default(),
        },
    })
}

pub(crate) fn save_extras(m: &Mechanics, w: &mut W) {
    w.f32(m.sim_time);
    w.vec3(m.last_wind);
    write_waters(w, &m.water_slots);
    w.u32(m.joint_slots.len() as u32);
    for s in &m.joint_slots {
        write_entity(w, s.entity); write_entity(w, s.target);
        w.u32(s.joint_id.index); w.u32(s.joint_id.gen);
        w.u64(s.config_hash); w.u32(s.seen); w.bool(s.broken_reported);
    }
    w.u32(m.door_slots.len() as u32);
    for s in &m.door_slots {
        write_entity(w, s.entity); write_entity(w, s.frame);
        w.u32(s.joint_id.index); w.u32(s.joint_id.gen);
        w.quat(s.base_rot); w.u32(s.seen); w.f32(s.lets);
    }
    w.u32(m.lift_slots.len() as u32);
    for s in &m.lift_slots {
        write_entity(w, s.entity); write_entity(w, s.rail);
        w.u32(s.joint_id.index); w.u32(s.joint_id.gen);
        w.vec3(s.base_pos); w.vec3(s.axis); w.u32(s.seen);
    }
    w.u32(m.vehicle_slots.len() as u32);
    for s in &m.vehicle_slots {
        write_entity(w, s.entity); w.u32(s.seen); w.f32(s.flood);
        let v = &s.vehicle;
        w.u32(v.chassis.index); w.u32(v.chassis.gen);
        w.u32(v.kind as u32);
        w.i32(v.gear); w.f32(v.rpm); w.f32(v.max_steer_angle); w.f32(v.steer_speed_falloff);
        w.f32(v.max_brake_force);
        w.bool(v.water_level.is_some());
        w.f32(v.water_level.unwrap_or(0.0));
        let d = &v.drivetrain;
        w.f32(d.max_engine_torque); w.f32(d.idle_rpm); w.f32(d.redline_rpm);
        w.f32(d.final_drive); w.u32(d.gear_count as u32); w.f32(d.reverse_ratio);
        for &gr in &d.gear_ratios { w.f32(gr); }
        w.f32(d.shift_up_rpm); w.f32(d.shift_down_rpm); w.bool(d.automatic);
        w.f32(d.anti_roll_stiffness);
        w.u32(v.wheels.len() as u32);
        for wh in &v.wheels {
            w.vec3(wh.anchor_local); w.vec3(wh.suspension_dir_local);
            w.f32(wh.rest_length); w.f32(wh.radius);
            w.f32(wh.spring_stiffness); w.f32(wh.damper_compression);
            w.f32(wh.damper_rebound); w.f32(wh.max_suspension_force);
            w.f32(wh.grip_lateral); w.f32(wh.grip_longitudinal);
            w.bool(wh.steered); w.bool(wh.driven); w.bool(wh.handbrake);
            w.u32(wh.axle_pair.map(|x| x as u32 + 1).unwrap_or(0));
        }
        for st in &v.states {
            w.bool(st.grounded); w.vec3(st.contact_point); w.vec3(st.contact_normal);
            w.u32(st.ground_body.index); w.u32(st.ground_body.gen);
            w.f32(st.compression); w.f32(st.prev_compression);
            w.f32(st.suspension_force); w.f32(st.steer_angle);
            w.f32(st.spin_angle); w.f32(st.spin_speed);
        }
    }
    w.u32(m.sweep_slots.len() as u32);
    for s in &m.sweep_slots {
        write_entity(w, s.entity); w.u32(s.last_trigger); w.u32(s.seen);
        w.u32(s.hit_entities.len() as u32);
        for &e in &s.hit_entities { write_entity(w, e); }
    }
    w.u32(m.ragdoll_slots.len() as u32);
    for s in &m.ragdoll_slots {
        write_entity(w, s.entity); w.u32(s.seen); w.f32(s.scale); w.u32(s.ragdoll.ignore_group);
        w.u32(s.ragdoll.bodies.len() as u32);
        for b in &s.ragdoll.bodies { w.u32(b.index); w.u32(b.gen); }
        w.u32(s.ragdoll.joints.len() as u32);
        for j in &s.ragdoll.joints { w.u32(j.index); w.u32(j.gen); }
        w.u32(s.poses.len() as u32);
        for &(p, q) in &s.poses { w.vec3(p); w.quat(q); }
    }
    w.u32(m.standup_slots.len() as u32);
    for s in &m.standup_slots {
        write_entity(w, s.entity);
        w.vec3(s.root_pos); w.quat(s.root_rot); w.f32(s.elapsed); w.f32(s.duration);
        w.u32(s.from.len() as u32);
        for &(p, q) in &s.from { w.vec3(p); w.quat(q); }
        w.u32(s.to.len() as u32);
        for &(p, q) in &s.to { w.vec3(p); w.quat(q); }
        w.u32(s.limbs.len() as u32);
        for l in &s.limbs { w.vec3(l.joint); w.f32(l.half); w.f32(l.radius); }
        w.u32(s.poses.len() as u32);
        for &(p, q) in &s.poses { w.vec3(p); w.quat(q); }
    }
    w.u32(m.cloth_slots.len() as u32);
    for s in &m.cloth_slots { write_pbd(w, s); }
    w.u32(m.rope_slots.len() as u32);
    for s in &m.rope_slots { write_pbd(w, s); }
    write_rubble(m, w);
}

fn write_rubble(m: &Mechanics, w: &mut W) {
    let bits = |w: &mut W, all: &[bool]| {
        let mut packed = Vec::with_capacity((all.len() + 7) / 8);
        for chunk in all.chunks(8) {
            let mut b = 0u8;
            for (k, &v) in chunk.iter().enumerate() {
                if v { b |= 1u8 << k; }
            }
            packed.push(b);
        }
        w.bytes(&packed);
    };
    let six = |w: &mut W, all: &[Six]| {
        w.u32(all.len() as u32);
        all.iter().for_each(|s| { w.vec3(s.0); w.vec3(s.1); });
    };
    w.reserve(m.rubble.len() * 2048);
    w.u32(m.blast_slots.len() as u32);
    for s in &m.blast_slots { write_entity(w, s.entity); w.u32(s.fired); }
    w.u32(m.waves.len() as u32);
    for v in &m.waves {
        let b = &v.boom;
        write_entity(w, b.entity); w.vec3(b.at); w.f32(b.power); w.f32(b.throws); w.f32(b.push);
        w.u32(v.age); w.u32(v.left.len() as u32);
        v.left.iter().for_each(|i| w.u32(*i));
    }
    w.bool(m.rubble_waits);
    w.u32(m.mended.len() as u32);
    m.mended.iter().for_each(|i| w.u32(*i));
    w.u32(m.rubble.len() as u32);
    for r in m.rubble.values() {
        write_entity(w, r.entity);
        let cut = r.pattern.cut;
        w.u32(cut.kind as u32); w.vec3(cut.half); w.f32(cut.size); w.u32(cut.seed);
        w.f32(r.strength); w.f32(r.density); w.vec3(r.place); w.quat(r.turn);
        w.bool(r.is_fixed); w.bool(r.is_open);
        match r.impact {
            Some(p) => { w.bool(true); w.vec3(p); }
            None => w.bool(false),
        }
        w.bool(r.solid.is_some());
        if let Some(solid) = &r.solid {
            w.u32(solid.vertices.len() as u32); solid.vertices.iter().for_each(|v| w.vec3(*v));
            w.u32(solid.triangles.len() as u32); solid.triangles.iter().flatten().for_each(|i| w.u32(*i));
        }
        w.u32(r.pattern.cells.len() as u32); w.u32(r.health.len() as u32);
        w.f32_slice(&r.health);
        let has_bend = cut.kind == PatternKind::Metal && r.bend.iter().any(|&b| b != 0.0);
        w.bool(has_bend);
        if has_bend { w.f32_slice(&r.bend); }
        bits(w, &r.stands); bits(w, &r.grounded);
        let has_burden = r.burden.iter().any(|&b| b != 0.0);
        w.bool(has_burden);
        if has_burden { w.f32_slice(&r.burden); }
        w.bool(r.tip_pivot.is_some());
        if let Some(tp) = r.tip_pivot { w.vec3(tp); }
        w.bool(r.mend.is_some());
        if let Some([left, all]) = r.mend { w.f32(left); w.f32(all); }
        w.u32(r.posts.len() as u32);
        for (b, s) in &r.posts { w.u32(b.index); w.u32(b.gen); w.u32(s.index); w.u32(s.gen); }
        w.u32(r.links.len() as u32);
        for l in &r.links { w.u32(l.cell); write_entity(w, l.below); w.u32(l.below_cell); }
        w.u32(r.pieces.len() as u32);
        for p in &r.pieces {
            w.u32(p.body.index); w.u32(p.body.gen); w.u32(p.shape.index); w.u32(p.shape.gen);
            w.bool(p.shared_shape); w.u32(p.born_tick as u32); w.u32((p.born_tick >> 32) as u32);
            w.vec3(p.origin); w.u32(p.cells.len() as u32);
            p.cells.iter().for_each(|c| w.u32(*c));
        }
        w.bool(r.stress.is_calm);
        if !r.stress.is_calm {
            six(w, &r.stress.moved); six(w, &r.stress.way); six(w, &r.stress.left);
        } else {
            six(w, &r.stress.moved);
        }
        w.u32(r.stress.bond_stress.len() as u32);
        w.f32_slice(&r.stress.bond_stress);
    }
    w.u32(m.pending_breaks.len() as u32);
    for &(idx, ent, at) in &m.pending_breaks {
        w.u32(idx);
        write_entity(w, ent);
        w.vec3(at);
    }
    write_soft_extras(m, w);
}

fn write_soft_extras(m: &Mechanics, w: &mut W) {
    w.u32(m.cloth_styles.len() as u32);
    for (&k, st) in &m.cloth_styles {
        w.u32(k); w.f32(st.hem); w.bool(st.burning); w.f32(st.burn_progress); w.u32(st.pin_mode as u32);
    }
    w.u32(m.rope_styles.len() as u32);
    for (&k, st) in &m.rope_styles {
        w.u32(k); w.u32(st.kind as u32); w.f32(st.radius); w.f32(st.twist);
    }
    w.u32(m.soft_slots.len() as u32);
    for s in &m.soft_slots {
        write_entity(w, s.entity); w.u32(s.seen);
        w.vec3(s.half); w.f32(s.radius); w.f32(s.minor);
        let sb = &s.sys;
        w.u32(sb.kind as u32);
        w.f32(sb.edge_compliance); w.f32(sb.volume_compliance); w.f32(sb.shape_stiffness);
        w.vec3(sb.gravity); w.f32(sb.gravity_scale); w.vec3(sb.wind);
        w.f32(sb.damping); w.u32(sb.iterations as u32); w.f32(sb.particle_radius);
        w.u32(sb.positions.len() as u32);
        for i in 0..sb.positions.len() {
            w.vec3(sb.positions[i]); w.vec3(sb.prev_positions[i]);
            w.vec3(sb.velocities[i]); w.f32(sb.inv_mass[i]); w.vec3(sb.rest_offsets[i]);
        }
        w.u32(sb.edges.len() as u32);
        for &(a, b, rest) in &sb.edges { w.u32(a as u32); w.u32(b as u32); w.f32(rest); }
        w.u32(sb.tets.len() as u32);
        for t in &sb.tets {
            for k in 0..4 { w.u32(t.v[k] as u32); }
            w.f32(t.rest_volume);
        }
    }
}

fn read_soft_extras(m: &mut Mechanics, r: &mut R<'_>) -> Result<(), String> {
    let mut cloth_styles = BTreeMap::new();
    for _ in 0..r.count()? {
        cloth_styles.insert(r.u32()?, crate::soft::ClothStyle {
            hem: r.f32()?, burning: r.bool()?, burn_progress: r.f32()?, pin_mode: r.u32()? as u8,
        });
    }
    let mut rope_styles = BTreeMap::new();
    for _ in 0..r.count()? {
        rope_styles.insert(r.u32()?, crate::soft::RopeStyle {
            kind: r.u32()? as u8, radius: r.f32()?, twist: r.f32()?,
        });
    }
    let mut soft_slots = Vec::new();
    for _ in 0..r.count()? {
        let entity = read_entity(r)?;
        let seen = r.u32()?;
        let half = r.vec3()?; let radius = r.f32()?; let minor = r.f32()?;
        let kind = aero_physics::SoftKind::from_u8(r.u32()? as u8);
        let edge_compliance = r.f32()?; let volume_compliance = r.f32()?;
        let shape_stiffness = r.f32()?;
        let gravity = r.vec3()?; let gravity_scale = r.f32()?; let wind = r.vec3()?;
        let damping = r.f32()?; let iterations = r.u32()? as usize;
        let particle_radius = r.f32()?;
        let np = r.count()?;
        let (mut positions, mut prev_positions, mut velocities, mut inv_mass, mut rest_offsets) = (
            Vec::with_capacity(np), Vec::with_capacity(np), Vec::with_capacity(np),
            Vec::with_capacity(np), Vec::with_capacity(np),
        );
        for _ in 0..np {
            positions.push(r.vec3()?); prev_positions.push(r.vec3()?);
            velocities.push(r.vec3()?); inv_mass.push(r.f32()?); rest_offsets.push(r.vec3()?);
        }
        let ne = r.count()?;
        let mut edges = Vec::with_capacity(ne);
        for _ in 0..ne {
            let a = r.u32()? as usize; let b = r.u32()? as usize;
            if a >= np || b >= np { return Err("soft edge out of range".into()); }
            edges.push((a, b, r.f32()?));
        }
        let nt = r.count()?;
        let mut tets = Vec::with_capacity(nt);
        for _ in 0..nt {
            let v = [r.u32()? as usize, r.u32()? as usize, r.u32()? as usize, r.u32()? as usize];
            if v.iter().any(|&i| i >= np) { return Err("soft tet out of range".into()); }
            tets.push(aero_physics::TetCell { v, rest_volume: r.f32()? });
        }
        soft_slots.push(crate::soft::SoftSlot {
            entity, seen, half, radius, minor,
            sys: aero_physics::SoftBody {
                kind, positions, prev_positions, velocities, inv_mass, rest_offsets,
                edges, tets, edge_compliance, volume_compliance, shape_stiffness,
                gravity, gravity_scale, wind, damping, iterations, particle_radius,
                filter: QueryFilter::default(),
            },
        });
    }
    m.cloth_styles = cloth_styles;
    m.rope_styles = rope_styles;
    m.soft_slots = soft_slots;
    Ok(())
}

fn write_waters(w: &mut W, slots: &[WaterSlot]) {
    w.u32(slots.len() as u32);
    for s in slots {
        write_entity(w, s.entity);
        w.vec3(s.made_for.0); w.vec3(s.made_for.1); w.f32(s.made_for.2);
        w.f32(s.grid.corner[0]); w.f32(s.grid.corner[1]); w.f32(s.grid.cell);
        w.u32(s.grid.size[0] as u32); w.u32(s.grid.size[1] as u32);
        w.u64(s.ground_key); w.bool(s.grid.is_open); w.bool(s.grid.is_still);
        w.u32(s.wet.len() as u32);
        s.wet.iter().for_each(|b| { w.u32(b.index); w.u32(b.gen); });
        s.grid.state().for_each(|v| w.f32(v));
    }
}

fn read_waters(r: &mut R<'_>) -> Result<Vec<WaterSlot>, String> {
    let mut all = Vec::new();
    for _ in 0..r.count()? {
        let entity = read_entity(r)?;
        let made_for = (r.vec3()?, r.vec3()?, r.f32()?);
        let (corner, cell) = ([r.f32()?, r.f32()?], r.f32()?);
        let size = [r.u32()? as usize, r.u32()? as usize];
        if !size.iter().all(|n| (4..=1024).contains(n)) || !(cell > 0.0) || (r.data.len() - r.pos) / 32 < size[0] * size[1] {
            return Err("water of an impossible size".into());
        }
        let mut grid = WaterGrid::new([0.0; 2], [size[0] as f32, size[1] as f32], (size[0] * size[1]) as f32, 0.0);
        if grid.size != size {
            return Err("water of an impossible size".into());
        }
        (grid.corner, grid.cell) = (corner, cell);
        let ground_key = r.u64()?;
        (grid.is_open, grid.is_still) = (r.bool()?, r.bool()?);
        let wet = (0..r.count()?).map(|_| Ok(BodyId { index: r.u32()?, gen: r.u32()? })).collect::<Result<Vec<_>, String>>()?;
        if !grid.set_state(std::iter::from_fn(|| r.f32().ok())) {
            return Err("water is cut off".into());
        }
        all.push(WaterSlot { entity, grid, made_for, ground_key, wet });
    }
    Ok(all)
}

fn read_rubble(r: &mut R<'_>, before: &BTreeMap<u32, Rubble>) -> Result<(Vec<BlastSlot>, Vec<Wave>, bool, Vec<u32>, BTreeMap<u32, Rubble>, Vec<Arc<Pattern>>), String> {
    fn six(r: &mut R<'_>) -> Result<Vec<Six>, String> {
        (0..r.count()?).map(|_| Ok(Six(r.vec3()?, r.vec3()?))).collect()
    }
    let blasts = (0..r.count()?).map(|_| Ok(BlastSlot { entity: read_entity(r)?, fired: r.u32()? })).collect::<Result<Vec<_>, String>>()?;
    let mut waves = Vec::new();
    for _ in 0..r.count()? {
        let boom = Boom { entity: read_entity(r)?, at: r.vec3()?, power: r.f32()?, throws: r.f32()?, push: r.f32()? };
        let age = r.u32()?;
        let left = (0..r.count()?).map(|_| r.u32()).collect::<Result<Vec<_>, _>>()?;
        waves.push(Wave::new(boom, age, left));
    }
    let waits = r.bool()?;
    let mended = (0..r.count()?).map(|_| r.u32()).collect::<Result<Vec<_>, _>>()?;
    let mut patterns: Vec<Arc<Pattern>> = Vec::new();
    let mut all: BTreeMap<u32, Rubble> = BTreeMap::new();
    for _ in 0..r.count()? {
        let entity = read_entity(r)?;
        let name = ["stone", "brick", "wood", "glass", "metal", "concrete"]
            .get(r.u32()? as usize).ok_or("unknown kind of rubble")?;
        let stuff = stuff(name);
        let cut = Cut { kind: stuff.kind, half: r.vec3()?, size: r.f32()?, seed: r.u32()? };
        let (strength, density, place, turn) = (r.f32()?, r.f32()?, r.vec3()?, r.quat()?);
        let world_bounds = aero_physics::Shape::Box { half: cut.half }.world_bounds(place, turn);
        let (is_fixed, is_open) = (r.bool()?, r.bool()?);
        let impact = if r.bool()? { Some(r.vec3()?) } else { None };
        let solid = if r.bool()? {
            let vertices = (0..r.count()?).map(|_| r.vec3()).collect::<Result<Vec<_>, _>>()?;
            let triangles = (0..r.count()?).map(|_| Ok([r.u32()?, r.u32()?, r.u32()?])).collect::<Result<Vec<_>, String>>()?;
            Some(Arc::new(Solid { vertices, triangles }))
        } else {
            None
        };
        // Cutting takes time, and most of it is what this game has already.
        let same = |r: &&Rubble| r.pattern.cut == cut && r.solid == solid && r.impact == impact;
        let known = if solid.is_none() && impact.is_none() {
            patterns.iter().find(|p| p.is_plain && p.cut == cut).cloned()
        } else {
            all.values().find(same).map(|r| r.pattern.clone())
        };
        let known = known.or_else(|| before.get(&entity.index).filter(same).map(|r| r.pattern.clone()));
        let pattern = match (known, &solid, impact) {
            (Some(known), ..) => known,
            (None, Some(solid), _) => solid.pattern(cut).map_err(|_| "rubble of a solid that isn't closed")?,
            (None, None, Some(hit)) => crate::rubble_mesh::glass_box_impact_pattern(cut, hit).ok_or("glass that can't be hit there")?,
            (None, None, None) => Arc::new(Pattern::new(cut)),
        };
        if !patterns.iter().any(|p| Arc::ptr_eq(p, &pattern)) {
            patterns.push(pattern.clone());
        }
        let count = pattern.cells.len();
        if r.count()? != count || r.count()? != pattern.bonds.len() {
            return Err("rubble doesn't fit its pattern".into());
        }
        let read_bits = |r: &mut R<'_>, n: usize| -> Result<Vec<bool>, String> {
            let bytes = r.take((n + 7) / 8)?;
            let mut out = Vec::with_capacity(n);
            for i in 0..n {
                out.push(((bytes[i >> 3] >> (i & 7)) & 1) != 0);
            }
            Ok(out)
        };
        let inside = |c: u32| if (c as usize) < count { Ok(c) } else { Err(String::from("rubble cell out of range")) };
        let health = r.f32_vec(pattern.bonds.len())?;
        let has_bend = r.bool()?;
        let bend = if has_bend { r.f32_vec(pattern.bonds.len())? } else { vec![0.0; pattern.bonds.len()] };
        let stands = read_bits(r, count)?;
        let grounded = read_bits(r, count)?;
        let has_burden = r.bool()?;
        let burden = if has_burden { r.f32_vec(count)? } else { vec![0.0; count] };
        let has_pivot = r.bool()?;
        let pivot = if has_pivot { r.vec3()? } else { Vec3::ZERO };
        let mend = if r.bool()? { Some([r.f32()?, r.f32()?]) } else { None };
        let mut posts = Vec::new();
        for _ in 0..r.count()? {
            posts.push((BodyId { index: r.u32()?, gen: r.u32()? }, ShapeId { index: r.u32()?, gen: r.u32()? }));
        }
        if !posts.is_empty() && posts.len() != count {
            return Err("rubble doesn't fit its pattern".into());
        }
        let mut links = Vec::new();
        for _ in 0..r.count()? {
            links.push(Link { cell: inside(r.u32()?)?, below: read_entity(r)?, below_cell: r.u32()? });
        }
        let mut pieces = Vec::new();
        for _ in 0..r.count()? {
            let body = BodyId { index: r.u32()?, gen: r.u32()? };
            let shape = ShapeId { index: r.u32()?, gen: r.u32()? };
            let shared_shape = r.bool()?;
            let born_lo = r.u32()? as u64;
            let born_hi = r.u32()? as u64;
            let born_tick = born_lo | (born_hi << 32);
            let origin = r.vec3()?;
            let cells = (0..r.count()?).map(|_| inside(r.u32()?)).collect::<Result<Vec<_>, String>>()?;
            pieces.push(Piece { body, shape, shared_shape, born_tick, origin, cells });
        }
        let is_calm = r.bool()?;
        let moved = six(r)?;
        let (way, left) = if !is_calm { (six(r)?, six(r)?) } else { (Vec::new(), Vec::new()) };
        let bsn = r.count()?;
        let bond_stress = r.f32_vec(bsn)?;
        let stress = Stress { is_calm, moved, way, left, bond_stress };
        all.insert(entity.index, Rubble {
            entity, stuff, pattern, solid, strength, density, place, turn, world_bounds,
            is_fixed, is_open, impact, health, bend, stands, posts, grounded, links, burden, pieces, stress,
            is_weighed: false,
            tip_pivot: has_pivot.then_some(pivot),
            mend,
        });
    }
    Ok((blasts, waves, waits, mended, all, patterns))
}


pub(crate) fn load_extras(m: &mut Mechanics, r: &mut R<'_>) -> Result<(), String> {
    let sim_time = r.f32()?;
    let last_wind = r.vec3()?;
    let waters = read_waters(r)?;
    let jn = r.count()?;
    let mut joint_slots = Vec::with_capacity(jn);
    for _ in 0..jn {
        joint_slots.push(JointSlot {
            entity: read_entity(r)?, target: read_entity(r)?,
            joint_id: JointId { index: r.u32()?, gen: r.u32()? },
            config_hash: r.u64()?, seen: r.u32()?, broken_reported: r.bool()?,
        });
    }
    let dn = r.count()?;
    let mut door_slots = Vec::with_capacity(dn);
    for _ in 0..dn {
        door_slots.push(DoorSlot {
            entity: read_entity(r)?, frame: read_entity(r)?,
            joint_id: JointId { index: r.u32()?, gen: r.u32()? },
            base_rot: r.quat()?, seen: r.u32()?, lets: r.f32()?,
        });
    }
    let ln = r.count()?;
    let mut lift_slots = Vec::with_capacity(ln);
    for _ in 0..ln {
        lift_slots.push(LiftSlot {
            entity: read_entity(r)?, rail: read_entity(r)?,
            joint_id: JointId { index: r.u32()?, gen: r.u32()? },
            base_pos: r.vec3()?, axis: r.vec3()?, seen: r.u32()?,
        });
    }
    let vn = r.count()?;
    let mut vehicle_slots = Vec::with_capacity(vn);
    for _ in 0..vn {
        let entity = read_entity(r)?;
        let seen = r.u32()?;
        let flood = r.f32()?.clamp(0.0, 1.0);
        let chassis = BodyId { index: r.u32()?, gen: r.u32()? };
        let kind = aero_physics::VehicleKind::from_u32(r.u32()?);
        let gear = r.i32()?;
        let rpm = r.f32()?;
        let max_steer_angle = r.f32()?;
        let steer_speed_falloff = r.f32()?;
        let max_brake_force = r.f32()?;
        let has_wl = r.bool()?;
        let wl_val = r.f32()?;
        let water_level = has_wl.then_some(wl_val);
        let max_engine_torque = r.f32()?;
        let idle_rpm = r.f32()?;
        let redline_rpm = r.f32()?;
        let final_drive = r.f32()?;
        let gear_count = r.u32()? as usize;
        let reverse_ratio = r.f32()?;
        let mut gear_ratios = [1.0f32; 6];
        for gr in &mut gear_ratios { *gr = r.f32()?; }
        let shift_up_rpm = r.f32()?;
        let shift_down_rpm = r.f32()?;
        let automatic = r.bool()?;
        let anti_roll_stiffness = r.f32()?;
        let wn = r.count()?;
        let mut wheels = Vec::with_capacity(wn);
        for _ in 0..wn {
            let anchor_local = r.vec3()?;
            let suspension_dir_local = r.vec3()?;
            let rest_length = r.f32()?;
            let radius = r.f32()?;
            let spring_stiffness = r.f32()?;
            let damper_compression = r.f32()?;
            let damper_rebound = r.f32()?;
            let max_suspension_force = r.f32()?;
            let grip_lateral = r.f32()?;
            let grip_longitudinal = r.f32()?;
            let steered = r.bool()?;
            let driven = r.bool()?;
            let handbrake = r.bool()?;
            let ap = r.u32()?;
            wheels.push(WheelDesc {
                anchor_local, suspension_dir_local, rest_length, radius, spring_stiffness,
                damper_compression, damper_rebound, max_suspension_force, grip_lateral,
                grip_longitudinal, steered, driven, handbrake,
                axle_pair: if ap == 0 { None } else { Some(ap as usize - 1) },
            });
        }
        let mut states = Vec::with_capacity(wn);
        for _ in 0..wn {
            states.push(WheelState {
                grounded: r.bool()?, contact_point: r.vec3()?, contact_normal: r.vec3()?,
                ground_body: BodyId { index: r.u32()?, gen: r.u32()? },
                compression: r.f32()?, prev_compression: r.f32()?,
                suspension_force: r.f32()?, steer_angle: r.f32()?,
                spin_angle: r.f32()?, spin_speed: r.f32()?,
            });
        }
        let mut filter = QueryFilter::default();
        filter.ignore_body = chassis;
        let drivetrain = Drivetrain {
            max_engine_torque, idle_rpm, redline_rpm, final_drive, gear_ratios,
            gear_count: gear_count.min(6), reverse_ratio, shift_up_rpm, shift_down_rpm,
            automatic, anti_roll_stiffness,
        };
        vehicle_slots.push(VehicleSlot {
            entity, seen, flood,
            vehicle: Vehicle {
                chassis, kind, drivetrain, wheels, states, gear, rpm,
                max_steer_angle, steer_speed_falloff, max_brake_force, water_level, filter,
            },
        });
    }
    let swn = r.count()?;
    let mut sweep_slots = Vec::with_capacity(swn);
    for _ in 0..swn {
        let entity = read_entity(r)?;
        let last_trigger = r.u32()?;
        let seen = r.u32()?;
        let hn = r.count()?;
        let mut hit_entities = Vec::with_capacity(hn);
        for _ in 0..hn { hit_entities.push(read_entity(r)?); }
        sweep_slots.push(SweepSlot { entity, last_trigger, hit_entities, seen });
    }
    let rgn = r.count()?;
    let mut ragdoll_slots = Vec::with_capacity(rgn);
    for _ in 0..rgn {
        let entity = read_entity(r)?;
        let seen = r.u32()?;
        let scale = r.f32()?;
        let ignore_group = r.u32()?;
        let bn = r.count()?;
        let mut bodies = Vec::with_capacity(bn);
        for _ in 0..bn { bodies.push(BodyId { index: r.u32()?, gen: r.u32()? }); }
        let jnc = r.count()?;
        let mut joints = Vec::with_capacity(jnc);
        for _ in 0..jnc { joints.push(JointId { index: r.u32()?, gen: r.u32()? }); }
        let pn = r.count()?;
        let mut poses = Vec::with_capacity(pn);
        for _ in 0..pn { poses.push((r.vec3()?, r.quat()?)); }
        ragdoll_slots.push(RagdollSlot {
            entity, ragdoll: Ragdoll { bodies, joints, ignore_group }, scale, poses, seen,
        });
    }
    let sun = r.count()?;
    let mut standup_slots = Vec::with_capacity(sun);
    for _ in 0..sun {
        let entity = read_entity(r)?;
        let root_pos = r.vec3()?; let root_rot = r.quat()?;
        let elapsed = r.f32()?; let duration = r.f32()?;
        let fn_ = r.count()?;
        let mut from = Vec::with_capacity(fn_);
        for _ in 0..fn_ { from.push((r.vec3()?, r.quat()?)); }
        let tn = r.count()?;
        let mut to = Vec::with_capacity(tn);
        for _ in 0..tn { to.push((r.vec3()?, r.quat()?)); }
        let limbs = r.count()?;
        let limbs = (0..limbs).map(|_| Ok::<_, String>(crate::rising::Limb { joint: r.vec3()?, half: r.f32()?, radius: r.f32()? })).collect::<Result<_, _>>()?;
        let pn = r.count()?;
        let mut poses = Vec::with_capacity(pn);
        for _ in 0..pn { poses.push((r.vec3()?, r.quat()?)); }
        standup_slots.push(StandUpSlot { entity, from, to, limbs, poses, root_pos, root_rot, elapsed, duration });
    }
    let cln = r.count()?;
    let mut cloth_slots = Vec::with_capacity(cln);
    for _ in 0..cln { cloth_slots.push(read_pbd(r)?); }
    let rpn = r.count()?;
    let mut rope_slots = Vec::with_capacity(rpn);
    for _ in 0..rpn { rope_slots.push(read_pbd(r)?); }

    let (blast_slots, waves, rubble_waits, mended, rubble, patterns) = read_rubble(r, &m.rubble)?;
    let pbn = r.count()?;
    let mut pending_breaks = Vec::with_capacity(pbn);
    for _ in 0..pbn {
        pending_breaks.push((r.u32()?, read_entity(r)?, r.vec3()?));
    }
    read_soft_extras(m, r)?;

    m.blast_slots = blast_slots;
    m.waves = waves;
    m.pending_breaks = pending_breaks;
    m.rubble_waits = rubble_waits;
    m.mended = mended;
    m.rubble = rubble;
    m.patterns = patterns;
    m.pattern_shapes.clear();
    m.last_breakable_ver = u64::MAX;
    m.water_slots = waters;
    m.sim_time = sim_time;
    m.last_wind = last_wind;
    m.joint_slots = joint_slots;
    m.door_slots = door_slots;
    m.lift_slots = lift_slots;
    m.vehicle_slots = vehicle_slots;
    m.sweep_slots = sweep_slots;
    m.ragdoll_slots = ragdoll_slots;
    m.standup_slots = standup_slots;
    m.cloth_slots = cloth_slots;
    m.rope_slots = rope_slots;
    Ok(())
}

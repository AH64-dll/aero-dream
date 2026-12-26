//! Fixed-tick character animation: clip transitions, locomotion, foot IK, layers, springs, and sockets.
#[path = "anim_eval.rs"]
mod eval;
use eval::{
    advance, advance_time, commit_animator, decode_state, encode_state, eval_base_pose,
    select_clip, Job, JobOut, LocoInput, SpringInput, WorkerScratch,
};

use crate::anim_rig::{eval_humanoid_action, norm, RigData};
use aero_anim::{
    apply_foot_ik_and_hip_drop, apply_look_at_chain, blend_additive, blend_masked,
    find_joint_chain, humanoid_stride, HumanoidGait, Pose, SpringBoneChain, HUMANOID_BONES,
};
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_math::{Affine, Vec3};
use aero_render::Library;
use aero_script::abi::RayAsk;
use aero_script::{
    row_of, rows, Animator, Body, Camera, Locomotion, Model, Place, Sky, SpringBone, Walker,
};
use aero_world::{Entity, Text, Value, World};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

type LodEntry = (u32, bool, Vec<Affine>, Vec<f32>, Vec<(String, Affine)>);

pub(crate) struct Playback {
    pub library: Library,
    checked: BTreeSet<Text>,
    rigs: BTreeMap<String, Arc<RigData>>,
    last_pos: BTreeMap<u32, (u32, Vec3)>,
    last_yaw: BTreeMap<u32, (u32, f32)>,
    springs: BTreeMap<u32, (u32, String, SpringBoneChain)>,
    saved_springs: BTreeMap<u32, (u32, Vec<Vec3>, Vec<Vec3>)>,
    lod_cache: BTreeMap<u32, LodEntry>,
    last_tick: Option<u64>,
    results: Vec<JobOut>,
}

impl Playback {
    pub fn new(library: Library) -> Playback {
        Playback {
            library,
            checked: BTreeSet::new(),
            rigs: BTreeMap::new(),
            last_pos: BTreeMap::new(),
            last_yaw: BTreeMap::new(),
            springs: BTreeMap::new(),
            saved_springs: BTreeMap::new(),
            lod_cache: BTreeMap::new(),
            last_tick: None,
            results: Vec::new(),
        }
    }

    fn rig_for(&mut self, shape: &str) -> Option<(Arc<RigData>, Arc<aero_assets::CookedModelData>)> {
        let loaded = self.library.get(shape, true).ok().flatten()?;
        let cached = self.rigs.get(shape).filter(|r| r.version == loaded.version).cloned();
        let rig = match cached {
            Some(r) => r,
            None => {
                let r = RigData::build(shape, &loaded)?;
                self.rigs.insert(shape.to_string(), r.clone());
                r
            }
        };
        Some((rig, loaded.cooked.clone()))
    }
}

impl System for Playback {
    fn name(&self) -> &'static str { "animation" }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("shape", crate::models::SHAPE_HELP)]
    }

    fn troubles(&mut self, world: &World) -> Vec<String> {
        let all: BTreeSet<Text> =
            rows::<Model>(world).1.iter().map(|m| m.shape).filter(|t| t.0 != 0).collect();
        let wrong = all
            .difference(&self.checked)
            .filter_map(|t| self.library.get(world.texts.get(*t), false).err())
            .collect();
        self.checked = all;
        wrong
    }

    fn command(&mut self, _: &World, verb: &str, args: &[String], _: &Pool) -> Option<Result<Said, String>> {
        self.library.poll();
        (verb == "shape").then(|| crate::models::shape(&self.library, &args.join(" ")).map(Said::Words))
    }

    fn save(&self) -> Vec<u8> {
        encode_state(&self.last_pos, &self.last_yaw, &self.springs)
    }

    fn load(&mut self, _world: &World, bytes: &[u8]) -> Result<(), String> {
        self.last_pos.clear();
        self.last_yaw.clear();
        self.springs.clear();
        self.saved_springs.clear();
        self.lod_cache.clear();
        self.last_tick = None;
        decode_state(bytes, &mut self.last_pos, &mut self.last_yaw, &mut self.saved_springs)
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let dt = around.dt;
        self.library.poll();
        let follows = self.last_tick.is_some_and(|t| world.tick == t + 1);
        self.last_tick = Some(world.tick);
        self.step_animators(world, dt);
        let jobs = self.build_jobs(world, around, dt);
        self.eval_and_commit(world, around, dt, follows, jobs);
    }
}

impl Playback {
    fn step_animators(&mut self, world: &mut World, dt: f32) {
        for i in 0..rows::<Animator>(world).0.len() {
            let (ids, anims) = rows::<Animator>(world);
            let (index, a) = (ids[i], anims[i]);
            let Some(entity) = world.entity(index) else { continue };
            let Some(model) = row_of::<Model>(world, index) else { continue };
            let shape_name = world.texts.get(model.shape).to_string();

            if a.clip.0 == 0 {
                if a.active.0 != 0 {
                    for f in ["active", "previous", "active_shape"] {
                        let _ = world.set(entity, "animator", f, &Value::Text(Text(0)));
                    }
                    for f in ["time", "previous_time", "blend_elapsed"] {
                        let _ = world.set(entity, "animator", f, &Value::F32(0.0));
                    }
                    let _ = world.set(entity, "animator", "ended", &Value::U32(0));
                }
            } else if let Ok(req_dur) = self.library.duration(&shape_name, world.texts.get(a.clip)) {
                let mut next = a;
                select_clip(&mut next, model.shape, req_dur);
                let dur = if next.active == a.clip {
                    req_dur
                } else if let Ok(cur) = self.library.duration(&shape_name, world.texts.get(next.active)) {
                    cur
                } else {
                    next.active = a.clip;
                    next.previous = Text(0);
                    next.time = if a.speed < 0.0 { req_dur } else { 0.0 };
                    req_dur
                };
                let (time, ended) = advance(&next, dur, dt);
                if next.previous.0 != 0 {
                    next.blend_elapsed += dt;
                    if next.blend_elapsed + dt * 0.0001 >= a.blend {
                        next.previous = Text(0);
                    } else if let Ok(d) = self.library.duration(&shape_name, world.texts.get(next.previous)) {
                        let mut old = a;
                        old.time = next.previous_time;
                        next.previous_time = advance(&old, d, dt).0;
                    } else {
                        next.previous = Text(0);
                    }
                }
                if next.previous.0 == 0 {
                    next.previous_time = 0.0;
                    next.blend_elapsed = 0.0;
                }
                commit_animator(world, entity, &a, &next, time, ended);
            }
            if a.layer_clip.0 != 0 {
                let dur = self.library.duration(&shape_name, world.texts.get(a.layer_clip)).unwrap_or(0.0);
                let nt = advance_time(a.layer_time, a.layer_speed, a.layer_looping != 0, dur, dt);
                if nt != a.layer_time {
                    let _ = world.set(entity, "animator", "layer_time", &Value::F32(nt));
                }
            }
            if a.additive_clip.0 != 0 {
                let dur = self.library.duration(&shape_name, world.texts.get(a.additive_clip)).unwrap_or(0.0);
                let nt = advance_time(a.additive_time, a.additive_speed, a.additive_looping != 0, dur, dt);
                if nt != a.additive_time {
                    let _ = world.set(entity, "animator", "additive_time", &Value::F32(nt));
                }
            }
        }
    }

    fn build_jobs(&mut self, world: &mut World, around: &Around, dt: f32) -> Vec<(Job, Option<String>)> {
        let mut wanted = BTreeSet::new();
        for &i in rows::<Locomotion>(world).0 { wanted.insert(i); }
        for &i in rows::<SpringBone>(world).0 { wanted.insert(i); }
        for (&i, a) in rows::<Animator>(world).0.iter().zip(rows::<Animator>(world).1) {
            if a.layer_clip.0 != 0 || a.additive_clip.0 != 0 { wanted.insert(i); }
        }
        let sky_wind = rows::<Sky>(world).1.first().map_or(Vec3::ZERO, |s| s.wind);
        let eye_pos = rows::<Camera>(world).0.iter().zip(rows::<Camera>(world).1)
            .max_by_key(|(i, c)| (c.rank, u32::MAX - **i))
            .and_then(|(i, _)| row_of::<Place>(world, *i).map(|p| p.position))
            .unwrap_or(Vec3::ZERO);

        let mut jobs = Vec::with_capacity(wanted.len());
        let mut phase_updates = Vec::new();
        for index in wanted {
            let Some(entity) = world.entity(index) else { continue };
            let Some(model) = row_of::<Model>(world, index) else { continue };
            let Some(place_c) = row_of::<Place>(world, index) else { continue };
            let shape_name = world.texts.get(model.shape).to_string();
            let Some((rig, cooked)) = self.rig_for(&shape_name) else { continue };
            let place = place_c.affine();

            let dist = place.position.distance(eye_pos);
            let lod_far = row_of::<Locomotion>(world, index).map_or(35.0, |l| l.lod_far);
            let lod_skip = if dist >= lod_far * 2.0 {
                (world.tick + index as u64) % 4 != 0
            } else if dist >= lod_far {
                (world.tick + index as u64) % 2 != 0
            } else {
                false
            };

            let forward_w = place.rotation * -Vec3::Z;
            let right_w = place.rotation * Vec3::X;
            let yaw = aero_math::atan2(-forward_w.x, -forward_w.z);
            let prev_yaw = self.last_yaw.get(&index).filter(|y| y.0 == entity.generation).map_or(yaw, |y| y.1);
            let mut dyaw = yaw - prev_yaw;
            while dyaw > aero_math::PI { dyaw -= aero_math::TAU; }
            while dyaw < -aero_math::PI { dyaw += aero_math::TAU; }
            let turn_rate = if dt > 1e-6 { dyaw / dt } else { 0.0 };
            self.last_yaw.insert(index, (entity.generation, yaw));

            let walker = row_of::<Walker>(world, index);
            let body = row_of::<Body>(world, index);
            let vel = if let Some(w) = walker { w.velocity }
                else if let Some(b) = body { b.velocity }
                else if let Some(&(g, p)) = self.last_pos.get(&index) {
                    if g == entity.generation && dt > 1e-6 { (place.position - p) / dt } else { Vec3::ZERO }
                } else { Vec3::ZERO };
            self.last_pos.insert(index, (entity.generation, place.position));

            let (mut loco_in, mut foot_deltas, mut look_target) = (None, None, None);
            if let Some(l) = row_of::<Locomotion>(world, index) {
                let grounded = walker.map_or(true, |w| w.grounded != 0);
                let fwd = Vec3::new(vel.x, 0.0, vel.z).dot(forward_w);
                let side = Vec3::new(vel.x, 0.0, vel.z).dot(right_w);
                let spd = (fwd * fwd + side * side).sqrt();
                let air_time = if grounded { 0.0 } else { l.air_time + dt };
                let land_time = if grounded && l.air_time > 0.15 { 0.25 } else { (l.land_time - dt).max(0.0) };
                let stride = humanoid_stride(spd, l.walk_speed, l.run_speed);
                let phase = if spd > 0.08 { (l.phase + dt * spd / stride).rem_euclid(1.0) } else { l.phase };
                if (phase - l.phase).abs() > 1e-6 || (air_time - l.air_time).abs() > 1e-6 || (land_time - l.land_time).abs() > 1e-6 {
                    phase_updates.push((entity, phase, air_time, land_time));
                }
                let pick = |t: Text, fb: Option<usize>| if t.0 != 0 { rig.clip_index(world.texts.get(t)) } else { fb };
                loco_in = Some(LocoInput {
                    gait: HumanoidGait {
                        forward_speed: fwd, side_speed: side, turn_rate,
                        walk_speed: l.walk_speed, run_speed: l.run_speed, phase,
                        grounded, air_time, land_time, crouching: l.crouching != 0,
                        time: world.tick as f32 * dt,
                    },
                    idle: pick(l.idle, rig.auto.idle), walk: pick(l.walk, rig.auto.walk),
                    run: pick(l.run, rig.auto.run), strafe_l: pick(l.strafe_left, rig.auto.strafe_left),
                    strafe_r: pick(l.strafe_right, rig.auto.strafe_right), back: pick(l.back, rig.auto.back),
                    jump: pick(l.jump, rig.auto.jump), fall: pick(l.fall, rig.auto.fall),
                    land: pick(l.land, rig.auto.land), crouch: pick(l.crouch, rig.auto.crouch),
                });
                if !lod_skip && l.foot_ik != 0 && grounded && rig.leg_bones.is_some() {
                    let foot_y = place.position.y - if rig.is_humanoid { 0.9 } else { 0.0 };
                    let cast = |ox: f32| {
                        let xz = place.position + place.rotation * Vec3::new(ox, 0.0, 0.0);
                        let ask = RayAsk { from: Vec3::new(xz.x, foot_y + 0.55, xz.z), direction: -Vec3::Y, reach: 1.2, ignore: entity };
                        around.ray(&ask).map_or(0.0, |hit| (hit.point.y - foot_y).clamp(-0.35, 0.35))
                    };
                    foot_deltas = Some((cast(-0.1), cast(0.1)));
                }
                if !l.look_at.is_none() && world.is_alive(l.look_at) {
                    if let Some(tp) = row_of::<Place>(world, l.look_at.index) {
                        look_target = Some(place.rotation.conjugate() * (tp.position - place.position));
                    }
                }
            }

            let (mut base_clip, mut prev_clip, mut layer, mut additive, mut mask_name) = (None, None, None, None, None);
            if let Some(a) = row_of::<Animator>(world, index) {
                let active_t = if a.active.0 != 0 { a.active } else { a.clip };
                if active_t.0 != 0 {
                    if let Some(ci) = rig.clip_index(world.texts.get(active_t)) {
                        base_clip = Some((ci, a.time, a.looping != 0));
                        if a.previous.0 != 0 && a.blend > 0.0 {
                            if let Some(pi) = rig.clip_index(world.texts.get(a.previous)) {
                                prev_clip = Some((pi, a.previous_time, a.looping != 0, (a.blend_elapsed / a.blend).clamp(0.0, 1.0)));
                            }
                        }
                    }
                }
                if a.layer_clip.0 != 0 && a.layer_weight > 0.0 {
                    let cname = world.texts.get(a.layer_clip).to_string();
                    mask_name = (a.layer_mask.0 != 0).then(|| world.texts.get(a.layer_mask).to_string());
                    layer = Some((rig.clip_index(&cname), cname, a.layer_time, a.layer_weight, a.layer_looping != 0));
                }
                if a.additive_clip.0 != 0 && a.additive_weight > 0.0 {
                    let cname = world.texts.get(a.additive_clip).to_string();
                    additive = Some((rig.clip_index(&cname), cname, a.additive_time, a.additive_weight, a.additive_looping != 0));
                }
            }

            let spring = row_of::<SpringBone>(world, index).and_then(|s| {
                let jname = world.texts.get(s.joint);
                if jname.is_empty() { return None; }
                let force_w = Vec3::new(0.0, -s.gravity, 0.0) + sky_wind * s.wind;
                Some(SpringInput {
                    joint_name: jname.to_string(), count: s.count as usize,
                    stiffness: s.stiffness, damping: s.damping,
                    force_model: place.rotation.conjugate() * force_w, radius: s.radius,
                })
            });
            let spring_prev = self.springs.get(&index).filter(|s| s.0 == entity.generation)
                .map(|s| (s.2.positions.clone(), s.2.previous_positions().to_vec()))
                .or_else(|| self.saved_springs.remove(&index).filter(|s| s.0 == entity.generation).map(|s| (s.1, s.2)));
            jobs.push((Job { entity, rig, cooked, lod_skip, base_clip, prev_clip, layer, additive, loco: loco_in, foot_deltas, look_target, spring, spring_prev }, mask_name));
        }

        for (e, phase, air_time, land_time) in phase_updates {
            let _ = world.set(e, "locomotion", "phase", &Value::F32(phase));
            let _ = world.set(e, "locomotion", "air_time", &Value::F32(air_time));
            let _ = world.set(e, "locomotion", "land_time", &Value::F32(land_time));
        }
        jobs
    }

    fn eval_and_commit(&mut self, world: &World, around: &Around, dt: f32, follows: bool, jobs: Vec<(Job, Option<String>)>) {
        self.results.resize_with(jobs.len(), JobOut::default);
        let grain = (jobs.len() / around.pool.threads().max(1)).max(4);
        around.pool.slices(&mut self.results[..jobs.len()], grain, |start, chunk| {
            let mut ws = WorkerScratch {
                pose: Pose::new(HUMANOID_BONES + 4, 0), other: Pose::new(HUMANOID_BONES + 4, 0),
                third: Pose::new(HUMANOID_BONES + 4, 0), out: Pose::new(HUMANOID_BONES + 4, 0),
                model: vec![Affine::IDENTITY; HUMANOID_BONES + 4],
            };
            for (k, out) in chunk.iter_mut().enumerate() {
                let (job, mask_name) = &jobs[start + k];
                out.entity = job.entity;
                out.has_pose = false;
                out.socket_joints.clear();
                out.spring_state = None;
                if job.lod_skip { continue; }
                eval_base_pose(job, &mut ws);
                let (rig, skel) = (&job.rig, &job.rig.skeleton);
                if let Some((clip_opt, ref cname, ltime, lweight, lloop)) = job.layer {
                    ws.other.reset_from(&skel.rest_soa);
                    let ok = match clip_opt {
                        Some(ci) => { rig.clips[ci].sample_into(skel, ltime, lloop, &mut ws.other); true }
                        None if rig.is_humanoid => eval_humanoid_action(cname, ltime, &mut ws.other),
                        None => false,
                    };
                    if ok && lweight > 0.0 {
                        let mask = mask_name.as_deref().map_or_else(
                            || aero_anim::BoneMask::filled(skel.joint_count(), 1.0),
                            |m| rig.mask_for(m),
                        );
                        ws.pose.reset_from(&ws.out);
                        blend_masked(&ws.pose, &ws.other, &mask, lweight, &mut ws.out);
                    }
                }
                if let Some((clip_opt, ref cname, atime, aweight, aloop)) = job.additive {
                    ws.other.reset_from(&skel.rest_soa);
                    ws.third.reset_from(&skel.rest_soa);
                    let ok = match clip_opt {
                        Some(ci) => {
                            rig.clips[ci].sample_into(skel, atime, aloop, &mut ws.other);
                            rig.clips[ci].sample_into(skel, 0.0, false, &mut ws.third);
                            true
                        }
                        None if rig.is_humanoid => eval_humanoid_action(cname, atime, &mut ws.other),
                        None => false,
                    };
                    if ok && aweight > 0.0 {
                        ws.pose.reset_from(&ws.out);
                        blend_additive(&ws.pose, &ws.other, &ws.third, None, aweight, &mut ws.out);
                    }
                }
                if let (Some((dl, dr)), Some([tl, sl, fl, tr, sr, fr])) = (job.foot_deltas, rig.leg_bones) {
                    apply_foot_ik_and_hip_drop(skel, &mut ws.out, rig.root_bone, tl, sl, fl, tr, sr, fr, dl, dr, -Vec3::Z * 0.5, &mut ws.model);
                }
                if let (Some(target), Some(head)) = (job.look_target, rig.head_bone) {
                    apply_look_at_chain(skel, &mut ws.out, head, rig.torso_bone, target, 1.1, 0.7, &mut ws.model);
                }
                if let Some(sp) = &job.spring {
                    let chain = find_joint_chain(skel, &sp.joint_name, sp.count);
                    if chain.len() >= 2 {
                        let mut sb = SpringBoneChain::new(skel, chain.clone(), sp.stiffness, sp.damping);
                        if let Some((prev_pos, prev_old)) = &job.spring_prev { sb.restore_positions(prev_pos, prev_old); }
                        let spheres = [aero_anim::SphereCollider { center: Vec3::new(0.0, 0.35, 0.0), radius: sp.radius }];
                        sb.step(skel, &mut ws.out, dt, sp.force_model, if sp.radius > 0.0 { &spheres } else { &[] }, &mut ws.model);
                        let prev_out = sb.previous_positions().to_vec();
                        out.spring_state = Some((chain, sb.positions.clone(), prev_out, sp.stiffness, sp.damping));
                    }
                }
                skel.compute_model(&ws.out, &mut ws.model);
                for (j, name) in skel.names.iter().enumerate() {
                    if !name.is_empty() { out.socket_joints.push((norm(name), ws.model[j])); }
                }
                rig.write_node_transforms(&ws.out, &job.cooked, &mut ws.model, &mut out.transforms, &mut out.weights);
                out.is_world = rig.is_humanoid;
                out.has_pose = true;
            }
        });

        let mut poses_out = Vec::with_capacity(jobs.len());
        let mut sockets: BTreeMap<u32, (Entity, BTreeMap<String, Affine>)> = BTreeMap::new();
        for (idx, out) in self.results[..jobs.len()].iter().enumerate() {
            let e = out.entity;
            if out.has_pose {
                let sock_map: BTreeMap<String, Affine> = out.socket_joints.iter().cloned().collect();
                self.lod_cache.insert(e.index, (e.generation, out.is_world, out.transforms.clone(), out.weights.clone(), out.socket_joints.clone()));
                poses_out.push((e, out.transforms.clone(), out.weights.clone(), out.is_world));
                sockets.insert(e.index, (e, sock_map));
                if let Some((chain, pos, prev, stiff, damp)) = &out.spring_state {
                    let mut sb = SpringBoneChain::new(&jobs[idx].0.rig.skeleton, chain.clone(), *stiff, *damp);
                    sb.restore_positions(pos, prev);
                    self.springs.insert(e.index, (e.generation, String::new(), sb));
                }
            } else if let Some((gen, is_w, trs, wts, sjs)) = self.lod_cache.get(&e.index) {
                if *gen == e.generation {
                    poses_out.push((e, trs.clone(), wts.clone(), *is_w));
                    sockets.insert(e.index, (e, sjs.iter().cloned().collect()));
                }
            }
        }
        self.library.set_poses(poses_out.into_iter(), follows);

        let mut attached_out = Vec::new();
        let (pids, places) = rows::<Place>(world);
        for (&idx, p) in pids.iter().zip(places) {
            if p.parent.is_none() || p.joint.0 == 0 || !world.is_alive(p.parent) { continue; }
            let Some(child) = world.entity(idx) else { continue };
            let Some(parent_place) = row_of::<Place>(world, p.parent.index) else { continue };
            let jname = norm(world.texts.get(p.joint));
            let joint_model = sockets.get(&p.parent.index).filter(|(pe, _)| *pe == p.parent)
                .and_then(|(_, m)| m.get(&jname).copied()).unwrap_or(Affine::IDENTITY);
            attached_out.push((child, parent_place.affine().child(&joint_model).child(&p.affine())));
        }
        self.library.set_attached(attached_out.into_iter(), follows);
    }
}

#[cfg(test)]
#[path = "animation_tests.rs"]
mod motion_tests;

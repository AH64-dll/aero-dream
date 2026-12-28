//! `blend`: several clips at once, more of one or the other by how fast something goes or by what a script says. All of them
//! are at the same part of their cycle, so that the feet of a walk and a run come down together.
use crate::animation::eval::{Job, Move, WorkerScratch};
use crate::animation::Playback;
use aero_anim::{blend_three, crossfade, BlendSpace1D, BlendSpace2D, Pose};
use aero_math::{Vec2, Vec3};
use aero_script::{row_of, rows, Animator, Blending, Body, Component, Model, Place, Walker};
use aero_world::{Entity, Text, Value, World};
use std::collections::BTreeMap;
use std::rc::Rc;

enum Space {
    Line(BlendSpace1D),
    Plane(BlendSpace2D),
}

/// `idle=0 walk=1.6 run=4.5`, or `idle=0,0 walk=0,1.6 left=-1.6,0`.
pub(crate) struct Plan {
    names: Vec<String>,
    space: Space,
}

impl Plan {
    fn read(words: &str) -> Result<Plan, String> {
        let help = |word: &str| format!("blend: '{word}' has to be CLIP=NUMBER, as in idle=0 walk=1.6 run=4.5, or CLIP=SIDE,AHEAD");
        let (mut names, mut at) = (Vec::new(), Vec::new());
        for word in words.split_whitespace() {
            let (name, to) = word.split_once('=').ok_or_else(|| help(word))?;
            let numbers: Result<Vec<f32>, _> = to.split(',').map(str::parse::<f32>).collect();
            let numbers = numbers.ok().filter(|n| n.iter().all(|v| v.is_finite())).ok_or_else(|| help(word))?;
            names.push(name.to_string());
            at.push(match numbers[..] {
                [x] => (Vec2::new(x, 0.0), false),
                [x, y] => (Vec2::new(x, y), true),
                _ => return Err(help(word)),
            });
        }
        if at.is_empty() || names.len() > 32 {
            return Err("blend: write 1 to 32 clips, as in idle=0 walk=1.6 run=4.5".into());
        }
        let is_plane = at[0].1;
        if at.iter().any(|a| a.1 != is_plane) {
            return Err("blend: either all clips have one number, or all have two".into());
        }
        let space = if is_plane {
            Space::Plane(BlendSpace2D::new(at.iter().enumerate().map(|(i, a)| (a.0, i)).collect()).map_err(|e| e.to_string())?)
        } else {
            Space::Line(BlendSpace1D::new(at.iter().enumerate().map(|(i, a)| (a.0.x, i)).collect()).map_err(|e| e.to_string())?)
        };
        Ok(Plan { names, space })
    }

    fn weights(&self, now: Vec2) -> [(usize, f32); 3] {
        match &self.space {
            Space::Line(line) => {
                let [a, b] = line.weights(now.x);
                [a, b, (b.0, 0.0)]
            }
            Space::Plane(plane) => plane.weights(now),
        }
    }
}

/// By their words.
pub(crate) type Plans = BTreeMap<String, Option<Rc<Plan>>>;

/// One of the clips, at a moment of it.
pub(crate) enum Shown {
    Clip(usize, f32),
    Move(Move),
}

pub(crate) struct Mix {
    parts: [Option<(Shown, f32)>; 3],
    /// How much of it is seen. The rest is what `animator` plays.
    share: f32,
}

impl Mix {
    /// Over what is in `ws.out`. False if nothing of it is seen.
    pub fn lay_over(&self, job: &Job, ws: &mut WorkerScratch) -> bool {
        let (rig, skel) = (&job.rig, &job.rig.skeleton);
        let mut shares = [0.0; 3];
        let show = |part: &Option<(Shown, f32)>, to: &mut Pose| -> f32 {
            let Some((shown, share)) = part else { return 0.0 };
            to.reset_from(&skel.rest_soa);
            let is_there = match shown {
                Shown::Clip(clip, time) => {
                    rig.clips[*clip].sample_into(skel, *time, true, to);
                    true
                }
                Shown::Move(one) => one.write(skel, to),
            };
            if is_there { *share } else { 0.0 }
        };
        for (i, to) in [&mut ws.pose, &mut ws.other, &mut ws.third].into_iter().enumerate() {
            shares[i] = show(&self.parts[i], to);
        }
        if shares.iter().sum::<f32>() < 1e-6 || self.share <= 0.0 {
            return false;
        }
        blend_three(&ws.pose, &ws.other, &ws.third, shares[0], shares[1], shares[2], &mut ws.mixed);
        if self.share >= 1.0 {
            ws.out.reset_from(&ws.mixed);
        } else {
            ws.pose.reset_from(&ws.out);
            crossfade(&ws.pose, &ws.mixed, self.share, &mut ws.out);
        }
        true
    }
}

impl Playback {
    fn plan(&mut self, world: &World, clips: Text) -> Option<Rc<Plan>> {
        let words = world.texts.get(clips);
        if let Some(known) = self.blends.get(words) {
            return known.clone();
        }
        if self.blends.len() > 1000 {
            self.blends.clear();
        }
        let plan = match Plan::read(words) {
            Ok(plan) => Some(Rc::new(plan)),
            Err(why) => {
                self.tell(why);
                None
            }
        };
        self.blends.insert(words.to_string(), plan.clone());
        plan
    }

    /// Moves `blend` on by a tick: where it is between its clips, how far in their cycle, and how much of it is seen.
    pub(crate) fn step_blends(&mut self, world: &mut World, dt: f32) {
        for i in 0..rows::<Blending>(world).0.len() {
            let (ids, all) = rows::<Blending>(world);
            let (index, b) = (ids[i], all[i]);
            let (Some(entity), Some(plan)) = (world.entity(index), self.plan(world, b.clips)) else { continue };
            let Some(shape) = row_of::<Model>(world, index).map(|m| world.texts.get(m.shape).to_string()) else { continue };
            let mut next = b;
            let goal = if b.follows == 0 { b.at } else { speed_of(world, index, matches!(plan.space, Space::Plane(_))) };
            next.now = b.now + (goal - b.now) * (1.0 - aero_math::exp(-dt / b.smooth.max(1e-4)));
            if (goal - next.now).length() < 1e-3 {
                next.now = goal;
            }
            let mut long = 0.0;
            for (clip, share) in plan.weights(next.now).into_iter().filter(|w| w.1 > 0.0) {
                match self.clip_duration(&shape, &plan.names[clip]) {
                    Ok(seconds) => long += seconds * share,
                    // One that still loads says nothing yet.
                    Err(why) if why.contains("has no clip") => self.tell(why),
                    Err(_) => {}
                }
            }
            if long > 1e-4 {
                next.phase = (b.phase + b.speed * dt / long).rem_euclid(1.0);
            }
            let is_free = row_of::<Animator>(world, index).is_none_or(|a| a.clip.0 == 0);
            let step = dt / b.fade.max(1e-4);
            next.share = (b.share + if is_free { step } else { -step }).clamp(0.0, 1.0);
            for (field, old, new) in [("phase", b.phase, next.phase), ("share", b.share, next.share)] {
                if old != new {
                    let _ = world.set(entity, Blending::NAME, field, &Value::F32(new));
                }
            }
            if b.now != next.now {
                let _ = world.set(entity, Blending::NAME, "now", &Value::Vec2(next.now));
            }
        }
    }

    /// What `blend` shows of this entity.
    pub(crate) fn mix_of(&mut self, world: &World, entity: Entity, rig: &crate::anim_rig::RigData) -> Option<Mix> {
        let b = *row_of::<Blending>(world, entity.index).filter(|b| b.share > 0.0)?;
        let plan = self.plan(world, b.clips)?;
        let parts = plan.weights(b.now).map(|(clip, share)| {
            let name = plan.names.get(clip).filter(|_| share > 0.0)?;
            if let Some(i) = rig.clip_index(name) {
                return Some((Shown::Clip(i, b.phase * rig.clips[i].duration().max(0.0)), share));
            }
            let seconds = if rig.is_humanoid { self.recorded_seconds(name).or_else(|| aero_anim::move_info(name).map(|m| m.0))? } else { return None };
            Some((Shown::Move(self.move_at(name, b.phase * seconds)?), share))
        });
        Some(Mix { parts, share: b.share })
    }
}

/// How fast it goes over the ground: X is all of it, or to the right with Y ahead.
fn speed_of(world: &World, index: u32, is_plane: bool) -> Vec2 {
    let velocity = row_of::<Walker>(world, index).map(|w| w.velocity).or_else(|| row_of::<Body>(world, index).map(|b| b.velocity));
    let flat = velocity.map_or(Vec3::ZERO, |v| Vec3::new(v.x, 0.0, v.z));
    if !is_plane {
        return Vec2::new(flat.length(), 0.0);
    }
    let turn = row_of::<Place>(world, index).map_or(aero_math::Quat::IDENTITY, |p| p.rotation);
    Vec2::new(flat.dot(turn * Vec3::X), flat.dot(turn * -Vec3::Z))
}

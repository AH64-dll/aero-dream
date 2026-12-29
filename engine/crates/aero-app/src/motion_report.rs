//! Watches how somebody moves, tick by tick, and tells where it goes wrong: feet that slide while they stand, joints
//! that jump, knees that turn over and hips that drop. In numbers, since one picture shows none of that.
use crate::explain::number;
use aero_codec::JsonValue as Json;
use aero_anim::{Skeleton, H_FOOT_L, H_FOOT_R, H_PELVIS, H_SHIN_L, H_SHIN_R, H_THIGH_L, H_THIGH_R, H_TOE_L, H_TOE_R};
use aero_math::{Affine, Vec3};
use aero_world::{Entity, World};
use std::collections::BTreeMap;

/// Two minutes. Whoever is watched for longer loses the beginning.
const MOST: usize = 7200;
/// So many can be watched at once.
const WATCHED: usize = 16;

struct Tick {
    tick: u64,
    joints: Vec<Vec3>,
    /// Which feet stand, for people who walk by themselves.
    stands: Option<[bool; 2]>,
    /// How far each foot is above where it is when somebody just stands there.
    lifts: [f32; 2],
    body: Vec3,
}

struct Seen {
    entity: Entity,
    names: Vec<String>,
    is_person: bool,
    ticks: Vec<Tick>,
}

#[derive(Default)]
pub(crate) struct Motions(BTreeMap<u32, Seen>);

impl Motions {
    /// Everyone who is watched and still there.
    pub fn watched(&mut self, world: &World) -> Vec<Entity> {
        self.0.retain(|_, s| world.is_alive(s.entity));
        self.0.values().map(|s| s.entity).collect()
    }

    /// `moved` is how each joint is moved from where it is at rest.
    pub fn note(&mut self, tick: u64, entity: Entity, body: &Affine, skeleton: &Skeleton, moved: &[Affine], stands: Option<[bool; 2]>) {
        let Some(seen) = self.0.get_mut(&entity.index) else { return };
        if seen.names != skeleton.names {
            // Another body has other joints.
            seen.names.clone_from(&skeleton.names);
            seen.is_person = aero_anim::humanoid_skeleton().0.names.iter().zip(&skeleton.names).take(H_TOE_R + 1).all(|(a, b)| a == b);
            seen.ticks.clear();
        }
        if seen.ticks.last().is_some_and(|t| t.tick >= tick) {
            // The game was loaded or started again.
            seen.ticks.clear();
        }
        if seen.ticks.len() >= MOST {
            seen.ticks.drain(..MOST / 8);
        }
        let joints = skeleton.bind_model.iter().zip(moved).map(|(rest, by)| body.point(by.point(rest.position))).collect();
        let lift = |feet: [usize; 2]| feet.iter().map(|j| {
            let (rest, by) = (skeleton.bind_model[*j].position, moved[*j]);
            body.point(by.point(rest)).y - body.point(rest).y
        }).fold(f32::MAX, f32::min);
        let lifts = if seen.is_person && moved.len() > H_TOE_R { [lift([H_FOOT_L, H_TOE_L]), lift([H_FOOT_R, H_TOE_R])] } else { [0.0; 2] };
        seen.ticks.push(Tick { tick, joints, stands, lifts, body: body.position });
    }

    /// The command `motion NAME [start|stop]`.
    pub fn command(&mut self, world: &World, args: &[String], dt: f32) -> crate::Result<String> {
        let (name, what) = match args {
            [name] => (name, ""),
            [name, what] if what == "start" || what == "stop" => (name, what.as_str()),
            _ => return Err("motion NAME start, then step 5s, then motion NAME".into()),
        };
        let entity = world.find(name)?;
        let is_known = self.0.get(&entity.index).is_some_and(|s| s.entity == entity);
        match what {
            "stop" => {
                self.0.remove(&entity.index);
                return Ok(format!("{name} isn't watched any more"));
            }
            "" if is_known => {}
            "" => return Err(format!("nobody watched {name}. First: motion {name} start, then step 5s")),
            _ => {
                if !is_known && self.0.len() >= WATCHED {
                    return Err(format!("{WATCHED} are watched already. End one with motion NAME stop"));
                }
                if world.table("model").ok().and_then(|t| t.row_of(entity.index)).is_none() {
                    return Err(format!("{name} has no model that could move"));
                }
                self.0.insert(entity.index, Seen { entity, names: Vec::new(), is_person: false, ticks: Vec::new() });
                return Ok(format!("watching {name} from now on. After some steps `motion {name}` tells how it moved"));
            }
        }
        Ok(aero_codec::write_json(&self.0[&entity.index].report(name, dt), false))
    }
}

/// The largest of something, and when and where it was.
#[derive(Default, Clone, Copy)]
struct Peak {
    much: f32,
    tick: u64,
    joint: usize,
}

impl Peak {
    fn see(&mut self, much: f32, tick: u64, joint: usize) {
        if much > self.much {
            *self = Peak { much, tick, joint };
        }
    }

    fn row(&self, unit: &str, names: &[String]) -> Json {
        let mut row = vec![(unit.to_string(), number(self.much)), ("tick".into(), Json::Number(self.tick as f64))];
        if let Some(name) = names.get(self.joint) {
            row.push(("joint".into(), Json::String(name.clone())));
        }
        Json::Object(row)
    }
}

impl Seen {
    fn report(&self, name: &str, dt: f32) -> Json {
        let mut row = vec![("name".to_string(), Json::String(name.into())), ("ticks".into(), Json::Number(self.ticks.len() as f64))];
        let mut notes: Vec<String> = Vec::new();
        let (Some(first), Some(last)) = (self.ticks.first(), self.ticks.last()) else {
            row.push(("notes".into(), Json::Array(vec![Json::String("nothing was seen. Either no tick passed, or nothing moves its joints".into())])));
            return Json::Object(row);
        };
        row.push(("from_tick".into(), Json::Number(first.tick as f64)));
        row.push(("to_tick".into(), Json::Number(last.tick as f64)));
        let per_second = 1.0 / dt.max(1e-6);
        let (mut way, mut fastest) = (0.0, Peak::default());
        let (mut jump, mut speed, mut drop, mut knee) = (Peak::default(), Peak::default(), Peak::default(), Peak::default());
        let mut all_jumps = Vec::new();
        let mut feet = [(0u32, 0.0f32, Peak::default()); 2];
        let mut in_air = 0u32;
        let mut hover = Peak::default();
        let mut was: [Option<Vec3>; 2] = [None; 2];
        for (i, now) in self.ticks.iter().enumerate() {
            let lowest = now.lifts[0].min(now.lifts[1]);
            in_air += (lowest > 0.03) as u32;
            hover.see(lowest, now.tick, usize::MAX);
            let before = i.checked_sub(1).map(|b| &self.ticks[b]).filter(|b| b.tick + 1 == now.tick);
            let older = i.checked_sub(2).map(|b| &self.ticks[b]).filter(|b| b.tick + 2 == now.tick);
            if self.is_person {
                for (side, [thigh, shin, foot]) in [[H_THIGH_L, H_SHIN_L, H_FOOT_L], [H_THIGH_R, H_SHIN_R, H_FOOT_R]].into_iter().enumerate() {
                    let (a, b) = (now.joints[shin] - now.joints[thigh], now.joints[foot] - now.joints[shin]);
                    let bends = a.cross(b);
                    // A straight leg bends to no side.
                    let is_bent = bends.length() > 0.15 * a.length() * b.length();
                    let to = is_bent.then(|| bends.normalize());
                    if let (Some(old), Some(to), Some(_)) = (was[side], to, before) {
                        let turn = aero_math::atan2(old.cross(to).length(), old.dot(to)).to_degrees();
                        knee.see(turn, now.tick, shin);
                    }
                    was[side] = to;
                }
            }
            let Some(before) = before else { continue };
            let step = now.body - before.body;
            way += Vec3::new(step.x, 0.0, step.z).length();
            fastest.see(step.length() * per_second, now.tick, usize::MAX);
            for (j, (a, b)) in before.joints.iter().zip(&now.joints).enumerate() {
                speed.see((*b - *a).length() * per_second, now.tick, j);
            }
            if self.is_person {
                // Of the hips against the body, or stairs would count.
                let high = |t: &Tick| t.joints[H_PELVIS].y - t.body.y;
                drop.see((high(now) - high(before)).abs(), now.tick, H_PELVIS);
                for (side, ball) in [H_TOE_L, H_TOE_R].into_iter().enumerate() {
                    if now.stands.is_some_and(|s| s[side]) && before.stands.is_some_and(|s| s[side]) {
                        let slid = now.joints[ball] - before.joints[ball];
                        let slid = Vec3::new(slid.x, 0.0, slid.z).length() * per_second;
                        feet[side].0 += 1;
                        feet[side].1 += slid;
                        feet[side].2.see(slid, now.tick, ball);
                    }
                }
            }
            if let Some(older) = older {
                let mut most = 0.0f32;
                // Fingers and faces are small and quick.
                let count = if self.is_person { H_TOE_R + 1 } else { now.joints.len() };
                for j in 0..count.min(now.joints.len()) {
                    let change = ((now.joints[j] - before.joints[j]) - (before.joints[j] - older.joints[j])).length() * per_second;
                    jump.see(change, now.tick, j);
                    most = most.max(change);
                }
                all_jumps.push(most);
            }
        }
        let seconds = (last.tick - first.tick) as f32 * dt;
        row.push(("body".into(), Json::Object(vec![
            ("metres".into(), number(way)),
            ("metres_per_second".into(), number(way / seconds.max(dt))),
            ("fastest".into(), fastest.row("metres_per_second", &[])),
        ])));
        row.push(("fastest_joint".into(), speed.row("metres_per_second", &self.names)));
        all_jumps.sort_by(f32::total_cmp);
        let usual = all_jumps.get(all_jumps.len() / 2).copied().unwrap_or(0.0);
        row.push(("largest_jump".into(), jump.row("change_of_speed_m_s_in_one_tick", &self.names)));
        row.push(("usual_jump_m_s".into(), number(usual)));
        if jump.much > 1.5 && jump.much > usual * 8.0 {
            notes.push(format!("{} jumps at tick {}: its speed changes by {:.1} m/s in one tick, and usually by {usual:.2}", self.names.get(jump.joint).map_or("a joint", |n| n), jump.tick, jump.much));
        }
        if self.is_person {
            row.push(("knee_turns".into(), knee.row("degrees_in_one_tick", &self.names)));
            if knee.much > 35.0 {
                notes.push(format!("{} turns over at tick {}: by {:.0} degrees in one tick", self.names[knee.joint], knee.tick, knee.much));
            }
            row.push(("hips_drop".into(), drop.row("metres_in_one_tick", &self.names)));
            if drop.much > 0.03 {
                notes.push(format!("the hips jump by {:.0} cm at tick {}", drop.much * 100.0, drop.tick));
            }
            let coverage: u32 = feet.iter().map(|f| f.0).sum();
            for ((count, sum, worst), side) in feet.iter().zip(["left_foot", "right_foot"]) {
                let mut foot = vec![("stands_for_ticks".to_string(), Json::Number(*count as f64))];
                if *count > 0 {
                    foot.push(("slides_m_s".into(), number(sum / *count as f32)));
                    foot.push(("worst".into(), worst.row("metres_per_second", &[])));
                    if sum / *count as f32 > 0.08 {
                        notes.push(format!("the {} slides at {:.2} m/s while it stands", side.replace('_', " "), sum / *count as f32));
                    }
                }
                row.push((side.into(), Json::Object(foot)));
            }
            row.push(("both_feet_off_ticks".into(), Json::Number(in_air as f64)));
            row.push(("lowest_foot_at_most".into(), hover.row("metres_above_ground", &[])));
            if coverage < 20 {
                notes.push("too few ticks with a foot on the ground to say if feet slide".into());
            }
        }
        if self.ticks.len() < 30 {
            notes.push("less than half a second was seen".into());
        }
        row.push(("notes".into(), Json::Array(notes.into_iter().map(Json::String).collect())));
        Json::Object(row)
    }
}

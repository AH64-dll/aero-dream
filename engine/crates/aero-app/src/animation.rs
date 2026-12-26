//! The fixed simulation tick owns clip time, including during headless replays.
use aero_game::{Around, Said, System};
use aero_jobs::Pool;
use aero_render::Library;
use aero_script::{row_of, rows, Animator, Model};
use aero_world::{Text, Value, World};
use std::collections::BTreeSet;

pub(crate) struct Playback {
    pub library: Library,
    /// The models that agents' edits were looked at with.
    checked: BTreeSet<Text>,
}

impl Playback {
    pub fn new(library: Library) -> Playback {
        Playback { library, checked: BTreeSet::new() }
    }
}

fn advance(a: &Animator, duration: f32, dt: f32) -> (f32, u32) {
    if duration <= 0.0 {
        return (0.0, (a.looping == 0) as u32);
    }
    // Repeated f32 additions can land a few ULPs short of the last key.
    let delta = a.speed * dt;
    let mut next = a.time + delta;
    let epsilon = (8.0 * f32::EPSILON * duration).min(delta.abs() * 0.001);
    if delta > 0.0 && (duration - next).abs() <= epsilon {
        next = duration;
    }
    if delta < 0.0 && next.abs() <= epsilon {
        next = 0.0;
    }
    if a.looping != 0 {
        let t = next.rem_euclid(duration);
        (if t >= duration { 0.0 } else { t }, 0)
    } else {
        let done = if a.speed < 0.0 {
            next <= 0.0
        } else {
            next >= duration
        };
        (next.clamp(0.0, duration), done as u32)
    }
}

/// Keep at most two cursors. The requested clip itself is the latest pending request.
fn select_clip(a: &mut Animator, shape: Text, duration: f32) {
    let same_model = a.active_shape == shape;
    if same_model && a.active == a.clip {
        return;
    }
    if same_model && a.previous.0 != 0 && a.blend > 0.0 && a.blend_elapsed < a.blend {
        if a.clip == a.previous {
            // Reverse the blend without restarting either sampler or changing the visible pose.
            std::mem::swap(&mut a.active, &mut a.previous);
            std::mem::swap(&mut a.time, &mut a.previous_time);
            a.blend_elapsed = a.blend - a.blend_elapsed;
        }
        return;
    }
    a.previous = if same_model { a.active } else { Text(0) };
    a.previous_time = a.time;
    a.blend_elapsed = 0.0;
    // Respect initial authored offsets. Later switches start at the playback boundary.
    if a.active.0 != 0 {
        a.time = if a.speed < 0.0 { duration } else { 0.0 };
    }
    a.active = a.clip;
    a.active_shape = shape;
}

impl System for Playback {
    fn name(&self) -> &'static str {
        "animation"
    }

    fn commands(&self) -> &'static [(&'static str, &'static str)] {
        &[("shape", crate::models::SHAPE_HELP)]
    }

    fn troubles(&mut self, world: &World) -> Vec<String> {
        let all: BTreeSet<Text> = rows::<Model>(world).1.iter().map(|m| m.shape).filter(|t| t.0 != 0).collect();
        let wrong = all.difference(&self.checked).filter_map(|t| self.library.get(world.texts.get(*t), false).err()).collect();
        self.checked = all;
        wrong
    }

    fn command(&mut self, _: &World, verb: &str, args: &[String], _: &Pool) -> Option<Result<Said, String>> {
        self.library.poll();
        (verb == "shape").then(|| crate::models::shape(&self.library, &args.join(" ")).map(Said::Words))
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let dt = around.dt;
        // Without a picture nobody else takes in files that were saved again.
        self.library.poll();
        for i in 0..rows::<Animator>(world).0.len() {
            let (ids, rows) = rows::<Animator>(world);
            let index = ids[i];
            let a = rows[i];
            let Some(entity) = world.entity(index) else {
                continue;
            };
            if a.clip.0 == 0 {
                if a.active.0 != 0 {
                    for field in ["active", "previous", "active_shape"] {
                        let _ = world.set(entity, "animator", field, &Value::Text(Text(0)));
                    }
                    for field in ["time", "previous_time", "blend_elapsed"] {
                        let _ = world.set(entity, "animator", field, &Value::F32(0.0));
                    }
                    let _ = world.set(entity, "animator", "ended", &Value::U32(0));
                }
                continue;
            }
            let Some(model) = row_of::<Model>(world, index) else {
                continue;
            };
            let shape = model.shape;
            let name = world.texts.get(shape);
            let duration_of = |id| self.library.duration(name, world.texts.get(id));
            // A missing clip can be repaired live. Leave the last valid cursor intact.
            let Ok(requested_duration) = duration_of(a.clip) else {
                continue;
            };
            let mut next = a;
            select_clip(&mut next, shape, requested_duration);
            let duration = if next.active == a.clip {
                requested_duration
            } else if let Ok(current) = duration_of(next.active) {
                current
            } else {
                // The asset changed while a request was pending.
                next.active = a.clip;
                next.previous = Text(0);
                next.time = if a.speed < 0.0 { requested_duration } else { 0.0 };
                requested_duration
            };
            let (time, ended) = advance(&next, duration, dt);
            if next.previous.0 != 0 {
                next.blend_elapsed += dt;
                if next.blend_elapsed + dt * 0.0001 >= a.blend {
                    next.previous = Text(0);
                } else if let Ok(d) = duration_of(next.previous) {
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
            for (field, before, after) in [
                ("active", a.active, next.active),
                ("active_shape", a.active_shape, next.active_shape),
                ("previous", a.previous, next.previous),
            ] {
                if before != after {
                    let _ = world.set(entity, "animator", field, &Value::Text(after));
                }
            }
            for (field, before, after) in [
                ("previous_time", a.previous_time, next.previous_time),
                ("blend_elapsed", a.blend_elapsed, next.blend_elapsed),
            ] {
                if before != after {
                    let _ = world.set(entity, "animator", field, &Value::F32(after));
                }
            }
            if time != a.time {
                let _ = world.set(entity, "animator", "time", &Value::F32(time));
            }
            if ended != a.ended {
                let _ = world.set(entity, "animator", "ended", &Value::U32(ended));
            }
        }
    }
}

#[test]
fn reverse_wrap_pause_and_finish() {
    use aero_script::Component;
    let mut a = Animator::start();
    a.speed = -1.0;
    assert_eq!(advance(&a, 1.0, 0.25), (0.75, 0));
    a.looping = 0;
    assert_eq!(advance(&a, 1.0, 0.25), (0.0, 1));
    a.time = 0.75;
    a.speed = 0.0;
    assert_eq!(advance(&a, 1.0, 1.0), (0.75, 0));
    a.speed = 2.0;
    assert_eq!(advance(&a, 1.0, 0.25), (1.0, 1));
}

#[test]
fn reverse_keeps_both_cursors_and_complements_the_weight() {
    use aero_script::Component;
    let mut a = Animator::start();
    a.active_shape = Text(10);
    a.active = Text(1);
    a.previous = Text(2);
    a.clip = Text(2);
    a.time = 0.25;
    a.previous_time = 1.5;
    a.blend = 2.0;
    a.blend_elapsed = 0.5;
    select_clip(&mut a, Text(10), 3.0);
    assert_eq!((a.active, a.previous), (Text(2), Text(1)));
    assert_eq!((a.time, a.previous_time, a.blend_elapsed), (1.5, 0.25, 1.5));
    a.clip = Text(1);
    select_clip(&mut a, Text(10), 0.75);
    assert_eq!((a.time, a.previous_time, a.blend_elapsed), (0.25, 1.5, 0.5));
}

#[test]
fn pending_switch_can_be_replaced_cancelled_or_cut() {
    use aero_script::Component;
    let mut a = Animator::start();
    a.active_shape = Text(10);
    a.active = Text(1);
    a.previous = Text(2);
    a.blend_elapsed = 0.05;
    a.time = 0.75;
    for id in [3, 4, 1, 5] {
        a.clip = Text(id);
        select_clip(&mut a, Text(10), 2.0);
        assert_eq!((a.active, a.previous, a.time), (Text(1), Text(2), 0.75));
    }
    a.blend = 0.0;
    select_clip(&mut a, Text(10), 2.0);
    assert_eq!((a.active, a.time), (Text(5), 0.0));
    a.blend = 1.0;
    a.speed = -1.0;
    select_clip(&mut a, Text(11), 3.5);
    assert_eq!((a.previous, a.active_shape, a.time), (Text(0), Text(11), 3.5));
}

//! The fixed simulation tick owns clip time, including during headless replays.
use aero_game::System;
use aero_jobs::Pool;
use aero_render::Models;
use aero_script::{row_of, rows, Animator, Model};
use aero_world::{Text, Value, World};
use std::path::PathBuf;

pub(crate) struct Playback {
    pub models: Models,
    pub folder: PathBuf,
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

impl System for Playback {
    fn name(&self) -> &'static str {
        "animation"
    }

    fn step(&mut self, world: &mut World, _pool: &Pool, dt: f32) {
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
            let duration_of = |id| self.models.duration(&self.folder, name, world.texts.get(id));
            // A missing clip can be repaired live. Leave the last valid cursor intact.
            let Ok(duration) = duration_of(a.clip) else {
                continue;
            };
            let mut next = a;
            if a.active != a.clip || a.active_shape != shape {
                next.previous = if a.active_shape == shape {
                    a.active
                } else {
                    Text(0)
                };
                next.previous_time = a.time;
                next.blend_elapsed = 0.0;
                next.active = a.clip;
                next.active_shape = shape;
                // Respect initial authored offsets. Later switches start at the playback boundary.
                if a.active.0 != 0 {
                    next.time = if a.speed < 0.0 { duration } else { 0.0 };
                }
            }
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

//! The fixed simulation tick owns clip time, including during headless replays.
use aero_game::System;
use aero_jobs::Pool;
use aero_render::Models;
use aero_script::{row_of, rows, Animator, Model};
use aero_world::{Value, World};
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
            if a.clip.0 == 0 {
                continue;
            }
            let Some(model) = row_of::<Model>(world, index) else {
                continue;
            };
            let Some(entity) = world.entity(index) else {
                continue;
            };
            let name = world.texts.get(model.shape);
            let clip = world.texts.get(a.clip);
            // The renderer reports invalid files. Keep the cursor intact until the reference is repaired.
            let Ok(duration) = self.models.duration(&self.folder, name, clip) else {
                continue;
            };
            let (time, ended) = advance(&a, duration, dt);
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

//! `mover`: a player that walks, jumps and looks around without a line of script.
use aero_game::{Around, System};
use aero_math::{Quat, Vec3};
use aero_script::abi::RayAsk;
use aero_script::{row_of, rows, Camera, Component, Controls, Mover, Place, Walker};
use aero_world::{Entity, Value, World};

/// How soon it has the speed that is asked for, on the ground and in the air.
const GRIP: [f32; 2] = [14.0, 3.0];
/// A jump still counts so many seconds after an edge, and so many before the ground.
const LATE: f32 = 0.1;
const EARLY: f32 = 0.12;
const EYES: u32 = 0;
const BEHIND: u32 = 1;
const SIDE: u32 = 2;

/// Turns controls into a wish, before anything moves.
pub(crate) struct Steer;
/// Puts the camera where it belongs, after everything has moved.
pub(crate) struct Follow;

fn players(world: &World) -> Vec<(Entity, Mover)> {
    let (ids, movers) = rows::<Mover>(world);
    ids.iter().zip(movers).filter_map(|(i, m)| Some((world.entity(*i)?, *m))).collect()
}

fn set(world: &mut World, e: Entity, component: &str, field: &str, value: Value) {
    // It fails only if a script took the component away in the meantime.
    let _ = world.set(e, component, field, &value);
}

/// The shorter way around from one angle to another.
fn towards(from: f32, to: f32, part: f32) -> f32 {
    let way = (to - from + aero_math::PI).rem_euclid(aero_math::TAU) - aero_math::PI;
    from + way * part
}

fn yaw(q: Quat) -> f32 {
    let ahead = q * -Vec3::Z;
    aero_math::atan2(-ahead.x, -ahead.z)
}

/// What somebody who is steered wants in a tick.
pub(crate) struct Steps {
    pub wish: Vec3,
    pub jump: Option<f32>,
    pub facing: Option<Quat>,
}

pub(crate) fn steer(m: &mut Mover, controls: &Controls, walker: &Walker, rotation: Quat, is_flat: bool, dt: f32) -> Steps {
    if m.kept.x == 0.0 {
        (m.kept, m.turn) = (Vec3::ONE, m.turn + yaw(rotation));
    }
    m.kept.y = if walker.grounded == 1 { 0.0 } else { m.kept.y + dt };
    m.kept.z = if controls.presses(Controls::JUMP) { 0.0 } else { m.kept.z + dt };
    if m.view == EYES || m.view == BEHIND {
        m.turn = (m.turn - controls.look.x).rem_euclid(aero_math::TAU);
        m.tilt = (m.tilt + controls.look.y).clamp(-1.45, 1.45);
    }
    let speed = m.speed * if controls.holds(Controls::SPRINT) { m.sprint } else { 1.0 };
    let walk = controls.walk;
    let wish = match m.view {
        EYES | BEHIND => Quat::from_axis_angle(Vec3::Y, m.turn) * Vec3::new(walk.x, 0.0, -walk.y),
        SIDE => Vec3::X * walk.x,
        _ if is_flat => Vec3::new(walk.x, walk.y, 0.0),
        _ => Vec3::new(walk.x, 0.0, -walk.y),
    } * speed;
    let part = (GRIP[(walker.grounded == 0) as usize] * dt).min(1.0);
    // Vertical speed belongs to whoever flies.
    let mut now = walker.wish + (wish - walker.wish) * part;
    if (now - wish).length() < 0.01 {
        now = wish;
    }
    let jumps = m.jump > 0.0 && m.kept.z < EARLY && m.kept.y < LATE;
    if jumps {
        (m.kept.y, m.kept.z) = (1.0, 1.0);
    }
    // Until it matters again, so that a player who stands still changes nothing.
    m.kept.z = m.kept.z.min(1.0);
    m.kept.y = m.kept.y.min(1.0);
    let facing = match m.view {
        EYES => Some(Quat::from_axis_angle(Vec3::Y, m.turn)),
        _ if wish.length() < 0.1 || is_flat => None,
        _ => {
            let to = aero_math::atan2(-wish.x, -wish.z);
            Some(Quat::from_axis_angle(Vec3::Y, towards(yaw(rotation), to, (12.0 * dt).min(1.0))))
        }
    };
    Steps { wish: now, jump: jumps.then_some(m.jump), facing }
}

impl System for Steer {
    fn name(&self) -> &'static str {
        "mover"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        let all = players(world);
        if all.is_empty() {
            return;
        }
        let is_flat = aero_mech2d::is_flat_world(world);
        for (e, mut m) in all {
            let (Some(controls), Some(walker), Some(place)) =
                (row_of::<Controls>(world, e.index).copied(), row_of::<Walker>(world, e.index).copied(), row_of::<Place>(world, e.index).copied())
            else {
                continue;
            };
            let Steps { wish, jump, facing } = steer(&mut m, &controls, &walker, place.rotation, is_flat, around.dt);
            set(world, e, Walker::NAME, "wish", Value::Vec3(wish));
            if let Some(jump) = jump {
                set(world, e, Walker::NAME, "jump", Value::F32(jump));
            }
            if let Some(facing) = facing.filter(|f| *f != place.rotation) {
                set(world, e, Place::NAME, "rotation", Value::Quat(facing));
            }
            if let Some(old) = row_of::<Mover>(world, e.index).filter(|o| **o != m).copied() {
                for (field, value, was) in [("turn", m.turn, old.turn), ("tilt", m.tilt, old.tilt)] {
                    if value != was {
                        set(world, e, Mover::NAME, field, Value::F32(value));
                    }
                }
                set(world, e, Mover::NAME, "kept", Value::Vec3(m.kept));
            }
        }
    }
}

impl System for Follow {
    fn name(&self) -> &'static str {
        "mover camera"
    }

    fn step(&mut self, world: &mut World, around: &Around) {
        for (e, m) in players(world).into_iter().filter(|p| p.1.view <= BEHIND) {
            let (ids, _) = rows::<Camera>(world);
            let own = ids.iter().find_map(|i| Some((world.entity(*i)?, *row_of::<Place>(world, *i)?)).filter(|c| c.1.parent == e));
            let (Some((camera, mut at)), Some(place)) = (own, row_of::<Place>(world, e.index).copied()) else { continue };
            let before = at;
            if m.view == EYES {
                at.rotation = Quat::from_axis_angle(Vec3::X, m.tilt);
            } else {
                // Over the shoulder of who stands there, never behind a wall.
                let turn = Quat::from_axis_angle(Vec3::Y, m.turn) * Quat::from_axis_angle(Vec3::X, m.tilt);
                let height = row_of::<Walker>(world, e.index).map_or(0.6, |w| w.height * 0.35);
                let (pivot, back) = (place.position + Vec3::Y * height, turn * Vec3::Z);
                let hit = around.ray(&RayAsk { from: pivot, direction: back, reach: m.back + 0.25, ignore: e });
                let room = hit.map_or(m.back, |h| (h.distance - 0.25).clamp(0.2, m.back));
                let was = (before.position - Vec3::Y * height).length().min(m.back);
                // In at once, and out again slowly.
                let far = if room < was { room } else { was + (room - was) * (5.0 * around.dt).min(1.0) };
                let inside = place.rotation.conjugate();
                at.position = inside * (back * far) + Vec3::Y * height;
                at.rotation = (inside * turn).normalize();
            }
            if at.position != before.position {
                set(world, camera, Place::NAME, "position", Value::Vec3(at.position));
            }
            if at.rotation != before.rotation {
                set(world, camera, Place::NAME, "rotation", Value::Quat(at.rotation));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::Vec2;

    #[test]
    fn walks_turns_and_jumps_in_time() {
        let mut world = World::new();
        aero_script::engine_schemas().into_iter().for_each(|s| assert!(world.define(s).is_ok()));
        let e = world.spawn(Some("player"));
        for name in ["place", "walker", "controls", "mover"] {
            let table = world.table_number(name).unwrap();
            world.add(e, table).unwrap();
        }
        world.set(e, "place", "rotation", &Value::Quat(Quat::from_axis_angle(Vec3::Y, 0.5))).unwrap();
        let pool = Pool::new(1);
        let step = |world: &mut World, walk: Vec2, pressed: u32, grounded: u32| {
            world.set(e, "controls", "walk", &Value::Vec2(walk)).unwrap();
            world.set(e, "controls", "pressed", &Value::U32(pressed)).unwrap();
            world.set(e, "walker", "grounded", &Value::U32(grounded)).unwrap();
            world.set(e, "walker", "jump", &Value::F32(0.0)).unwrap();
            Steer.step(world, &Around::alone(&pool, 1.0 / 60.0));
            let w = *row_of::<Walker>(world, e.index).unwrap();
            (w.wish, w.jump)
        };
        for _ in 0..60 {
            step(&mut world, Vec2::new(0.0, 1.0), 0, 1);
        }
        // Forwards is where it looked at the start.
        let (wish, _) = step(&mut world, Vec2::new(0.0, 1.0), 0, 1);
        assert!((wish - Quat::from_axis_angle(Vec3::Y, 0.5) * -Vec3::Z * 4.0).length() < 0.02, "{wish:?}");
        // Just after an edge it still jumps, but only once.
        assert_eq!(step(&mut world, Vec2::ZERO, 0, 0).1, 0.0);
        assert_eq!(step(&mut world, Vec2::ZERO, Controls::JUMP, 0).1, 5.0);
        assert_eq!(step(&mut world, Vec2::ZERO, Controls::JUMP, 0).1, 0.0);
        // Pressed just before the ground, it jumps when it is there.
        assert_eq!(step(&mut world, Vec2::ZERO, 0, 1).1, 5.0);
        for _ in 0..90 {
            step(&mut world, Vec2::ZERO, 0, 1);
        }
        // Standing still changes nothing.
        let place = world.table("place").unwrap().version;
        step(&mut world, Vec2::ZERO, 0, 1);
        assert_eq!(world.table("place").unwrap().version, place);
    }
}

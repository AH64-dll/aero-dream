//! Drivers that nobody plays: a `goal` on a `car` steers it along its path.
use aero_math::{Vec2, Vec3};
use aero_script::{row_of, Body, Car, Component, Place};
use aero_world::{Entity, Value, World};

/// How hard it brakes for corners and for the end, in metres per second for each second.
const BRAKES: f32 = 4.0;
/// Seconds that it goes backwards when it is stuck or its goal is behind it.
const BACK: f32 = 1.3;

/// How fast it may be now, to be only as fast as the next corners allow when it is there.
pub(crate) fn fast_enough(from: Vec3, way: &[Vec3], most: f32) -> f32 {
    let (mut fast, mut gone, mut at) = (most, 0.0f32, from.xz());
    for (i, to) in way.iter().enumerate().take(4) {
        let leg = to.xz() - at;
        gone += leg.length();
        let there = way.get(i + 1).map_or(0.0, |next| {
            let turn = leg.normalize_or(Vec2::ZERO).dot((next.xz() - to.xz()).normalize_or(Vec2::ZERO)).clamp(-1.0, 1.0);
            // Straight on is no corner at all, around a right angle it goes at 4 m/s.
            2.5 + most * (turn * turn * turn).max(0.0) + 1.5 * (1.0 + turn.min(0.0))
        });
        fast = fast.min((there * there + 2.0 * BRAKES * (gone - 1.0).max(0.0)).sqrt());
        at = to.xz();
    }
    fast.max(1.2)
}

/// The corners of a path are for people. A car goes around them in a wider curve, where there is room.
pub(crate) fn widen(way: &mut Vec<Vec3>, by: f32, is_free: impl Fn(Vec3, Vec3) -> bool) {
    // Several corners of one wall are one curve.
    let mut kept: Vec<Vec3> = Vec::with_capacity(way.len());
    let mut i = 0;
    while i < way.len() {
        let is_inner = |k: usize| k > 0 && k + 1 < way.len();
        let mut end = i + 1;
        while is_inner(i) && is_inner(end) && (way[end].xz() - way[i].xz()).length() < 3.0 {
            end += 1;
        }
        kept.push(way[i..end].iter().fold(Vec3::ZERO, |sum, p| sum + *p) * (1.0 / (end - i) as f32));
        i = end;
    }
    *way = kept;
    for i in 1..way.len().saturating_sub(1) {
        let (come, go) = ((way[i].xz() - way[i - 1].xz()).normalize_or(Vec2::ZERO), (way[i + 1].xz() - way[i].xz()).normalize_or(Vec2::ZERO));
        let out = come - go;
        if out.length() < 0.01 {
            continue;
        }
        let out = out.normalize() * by;
        for part in [1.0, 0.7, 0.4] {
            let to = way[i] + Vec3::new(out.x, 0.0, out.y) * part;
            if is_free(way[i], to) {
                way[i] = to;
                break;
            }
        }
    }
}

/// `wish` is the velocity that it should have. None: it stops here. `back` is above 0 while it goes backwards.
pub(crate) fn drive(world: &mut World, e: Entity, wish: Option<Vec2>, back: &mut f32, dt: f32) -> Option<()> {
    let (car, place, body) = (*row_of::<Car>(world, e.index)?, *row_of::<Place>(world, e.index)?, *row_of::<Body>(world, e.index)?);
    let ahead = (place.rotation * -Vec3::Z).xz().normalize_or(Vec2::ZERO);
    let speed = body.velocity.xz().dot(ahead);
    let (mut throttle, mut steer, mut brake) = (0.0, 0.0, 0.0);
    // Two that block each other don't do the same thing for equally long.
    let long = BACK * (1.0 + (e.index % 5) as f32 * 0.3);
    match wish.filter(|w| w.length() > 0.05) {
        None => {
            brake = 1.0;
            *back = 0.0;
        }
        Some(wish) => {
            let to = wish.normalize_or(ahead);
            // To the right is more than 0.
            let off = aero_math::atan2(ahead.x * to.y - ahead.y * to.x, ahead.dot(to));
            if off.abs() > 2.0 && *back <= 0.0 && speed < 3.0 {
                *back = long;
            }
            if *back > 0.0 {
                *back -= dt;
                (throttle, steer) = (((-3.0 - speed) * 0.6).clamp(-1.0, 1.0), -off.signum());
            } else {
                let want = wish.length() * (1.0 - 0.6 * (off.abs() / 1.2).min(1.0));
                (throttle, steer) = (((want - speed) * 0.5).clamp(-1.0, 1.0), (off * 2.2).clamp(-1.0, 1.0));
                // Below 0 it counts how long something has kept it from going.
                *back = if throttle > 0.3 && speed.abs() < 0.5 { *back - dt } else { 0.0 };
                if *back < -0.8 {
                    *back = long;
                }
            }
        }
    }
    let steer = car.steer + (steer - car.steer).clamp(-4.0 * dt, 4.0 * dt);
    let handbrake = (wish.is_none() && speed.abs() < 1.0) as u32;
    for (field, value, is_new) in [
        ("throttle", Value::F32(throttle), throttle != car.throttle), ("steer", Value::F32(steer), steer != car.steer),
        ("brake", Value::F32(brake), brake != car.brake), ("handbrake", Value::U32(handbrake), handbrake != car.handbrake),
    ] {
        if is_new {
            world.set(e, Car::NAME, field, &value).ok()?;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_car_brakes_for_corners_and_goes_wide_around_them() {
        let (a, b) = (Vec3::new(0.0, 0.0, -40.0), Vec3::new(40.0, 0.0, -40.0));
        let straight = [a, Vec3::new(0.0, 0.0, -80.0)];
        assert_eq!(fast_enough(Vec3::ZERO, &straight, 12.0), 12.0);
        let near = Vec3::new(0.0, 0.0, -39.0);
        assert!(fast_enough(near, &[a, b], 12.0) < 4.5, "slow in the corner");
        assert!(fast_enough(Vec3::ZERO, &[a, b], 12.0) > 11.0, "still fast far from it");
        // The wall is on the right hand side of the corner: the way leads left of it, away from the wall.
        let mut way = vec![Vec3::ZERO, a, a + Vec3::new(1.0, 0.0, -1.0), b];
        widen(&mut way, 2.0, |_, _| true);
        assert_eq!(way.len(), 3);
        assert!(way[1].x < 0.0 && way[1].z < -41.0, "{:?}", way[1]);
    }
}

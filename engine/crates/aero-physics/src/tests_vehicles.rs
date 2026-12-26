//! Tests for upgraded vehicles: Pacejka curve, stairs, parked sleeping, bike, boat, hovercraft, plane.
use crate::body::BodyDesc;
use crate::shape::Shape;
use crate::types::{BodyId, WorldSettings};
use crate::vehicle::{pacejka, Drivetrain, Vehicle, VehicleInput, WheelDesc};
use crate::vehicle_kinds::VehicleKind;
use crate::world::World;
use aero_jobs::Pool;
use aero_math::Vec3;

fn car_wheels() -> Vec<WheelDesc> {
    let mk = |x: f32, z: f32, steered: bool, pair: usize| WheelDesc {
        anchor_local: Vec3::new(x, 0.0, z),
        suspension_dir_local: -Vec3::Y,
        rest_length: 0.35,
        radius: 0.4,
        spring_stiffness: 35_000.0,
        damper_compression: 4_500.0,
        damper_rebound: 4_000.0,
        max_suspension_force: 24_500.0,
        grip_lateral: 2.2,
        grip_longitudinal: 2.0,
        steered,
        driven: true,
        handbrake: !steered,
        axle_pair: Some(pair),
    };
    vec![mk(-0.8, -1.3, true, 1), mk(0.8, -1.3, true, 0), mk(-0.8, 1.3, false, 3), mk(0.8, 1.3, false, 2)]
}

fn bike_wheels() -> Vec<WheelDesc> {
    let mk = |z: f32, steered: bool| WheelDesc {
        anchor_local: Vec3::new(0.0, 0.0, z),
        suspension_dir_local: -Vec3::Y,
        rest_length: 0.3,
        radius: 0.35,
        spring_stiffness: 18_000.0,
        damper_compression: 2_600.0,
        damper_rebound: 2_200.0,
        max_suspension_force: 12_000.0,
        grip_lateral: 2.4,
        grip_longitudinal: 2.2,
        steered,
        driven: !steered,
        handbrake: !steered,
        axle_pair: None,
    };
    vec![mk(-0.9, true), mk(0.9, false)]
}

fn flat_world() -> (World, Pool) {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(200.0, 0.5, 200.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    (w, pool)
}

fn spawn_chassis(w: &mut World, half: Vec3, pos: Vec3, mass: f32) -> BodyId {
    let sh = w.add_shape(Shape::cuboid(half).unwrap());
    let mut bd = BodyDesc::dynamic(sh, pos);
    bd.mass_override = mass;
    w.add_body(bd).unwrap()
}

#[test]
fn pacejka_curve_is_odd_bounded_and_peaks_smoothly() {
    assert!((pacejka(0.0, 8.5, 1.4, 1.0, 0.92)).abs() < 1e-5);
    let pos = pacejka(0.18, 8.5, 1.4, 1.0, 0.92);
    let neg = pacejka(-0.18, 8.5, 1.4, 1.0, 0.92);
    assert!((pos + neg).abs() < 1e-5);
    assert!(pos > 0.7 && pos <= 1.0001);
}

#[test]
fn car_drives_climbs_stairs_and_parked_car_sleeps_within_2s() {
    let (mut w, pool) = flat_world();
    // Place low stair steps ahead of the car along -Z.
    for s in 0..4 {
        let step_h = 0.08;
        let sh = w.add_shape(Shape::cuboid(Vec3::new(4.0, step_h * 0.5 * (s + 1) as f32, 0.6)).unwrap());
        let y = step_h * 0.5 * (s + 1) as f32;
        w.add_body(BodyDesc::static_body(sh, Vec3::new(0.0, y, -6.0 - s as f32 * 1.2))).unwrap();
    }
    let ch = spawn_chassis(&mut w, Vec3::new(0.9, 0.45, 2.0), Vec3::new(0.0, 0.75, 0.0), 1200.0);
    let mut car = Vehicle::new(ch, Drivetrain::default(), car_wheels());
    for _ in 0..120 {
        car.step(&mut w, VehicleInput { throttle: 0.9, ..Default::default() }, 1.0 / 60.0);
        w.step(&pool, 1.0 / 60.0);
    }
    let p_after = w.position(ch).unwrap();
    assert!(p_after.z < -8.0, "car should drive forward over stairs, z={}", p_after.z);
    assert!(p_after.y > 0.6, "car should stay on top of stairs, y={}", p_after.y);

    // Park a fresh car on flat ground with zero input; it must sleep within 2 s (120 ticks).
    let (mut wp, poolp) = flat_world();
    let chp = spawn_chassis(&mut wp, Vec3::new(0.9, 0.45, 2.0), Vec3::new(0.0, 0.7, 0.0), 1200.0);
    let mut parked = Vehicle::new(chp, Drivetrain::default(), car_wheels());
    let mut slept = false;
    for _ in 0..120 {
        parked.step(&mut wp, VehicleInput::default(), 1.0 / 60.0);
        wp.step(&poolp, 1.0 / 60.0);
        if wp.is_asleep(chp) == Some(true) {
            slept = true;
            break;
        }
    }
    assert!(slept, "parked car must sleep within 2s (vel={:?}, w={:?})", wp.linear_velocity(chp), wp.angular_velocity(chp));
}

#[test]
fn motorbike_balances_boat_floats_hovercraft_hovers_and_plane_flies() {
    // Motorbike
    let (mut wb, pb) = flat_world();
    let bike_id = spawn_chassis(&mut wb, Vec3::new(0.3, 0.45, 1.0), Vec3::new(0.0, 0.7, 0.0), 220.0);
    let mut bike = Vehicle::new(bike_id, Drivetrain::default(), bike_wheels());
    bike.kind = VehicleKind::Bike;
    for _ in 0..90 {
        bike.step(&mut wb, VehicleInput { throttle: 0.7, steer: 0.3, ..Default::default() }, 1.0 / 60.0);
        wb.step(&pb, 1.0 / 60.0);
    }
    let bike_up = wb.rotation(bike_id).unwrap() * Vec3::Y;
    assert!(bike_up.y > 0.7, "motorbike must balance upright while turning, up.y={}", bike_up.y);
    assert!(wb.position(bike_id).unwrap().z < -2.0);

    // Boat
    let (mut ws, ps) = flat_world();
    let boat_id = spawn_chassis(&mut ws, Vec3::new(1.0, 0.4, 2.0), Vec3::new(0.0, 4.0, 0.0), 900.0);
    let mut boat = Vehicle::new(boat_id, Drivetrain::default(), Vec::new());
    boat.kind = VehicleKind::Boat;
    boat.water_level = Some(4.0);
    for _ in 0..90 {
        boat.step(&mut ws, VehicleInput { throttle: 0.8, ..Default::default() }, 1.0 / 60.0);
        ws.step(&ps, 1.0 / 60.0);
    }
    let bp = ws.position(boat_id).unwrap();
    assert!(bp.y > 3.2 && bp.y < 5.0, "boat must float near water level 4.0, y={}", bp.y);
    assert!(bp.z < -2.0, "boat must propel forward, z={}", bp.z);

    // Hovercraft
    let (mut wh, ph) = flat_world();
    let hov_id = spawn_chassis(&mut wh, Vec3::new(1.0, 0.3, 1.6), Vec3::new(0.0, 1.2, 0.0), 600.0);
    let mut hov = Vehicle::new(hov_id, Drivetrain::default(), Vec::new());
    hov.kind = VehicleKind::Hovercraft;
    for _ in 0..90 {
        hov.step(&mut wh, VehicleInput { throttle: 0.8, ..Default::default() }, 1.0 / 60.0);
        wh.step(&ph, 1.0 / 60.0);
    }
    let hp = wh.position(hov_id).unwrap();
    assert!(hp.y > 0.3 && hp.z < -2.0, "hovercraft must hover and move forward, pos={:?}", hp);

    // Simple plane
    let (mut wa, pa) = flat_world();
    let pl_id = spawn_chassis(&mut wa, Vec3::new(1.5, 0.35, 2.0), Vec3::new(0.0, 1.0, 0.0), 800.0);
    let mut plane = Vehicle::new(pl_id, Drivetrain::default(), car_wheels());
    plane.kind = VehicleKind::Plane;
    for t in 0..240 {
        let pitch = if t > 60 { 0.35 } else { 0.0 };
        plane.step_with_pitch(&mut wa, VehicleInput { throttle: 1.0, ..Default::default() }, pitch, 1.0 / 60.0);
        wa.step(&pa, 1.0 / 60.0);
    }
    let pp = wa.position(pl_id).unwrap();
    assert!(pp.y > 4.0 && pp.z < -20.0, "plane must take off and climb, pos={:?}", pp);
}

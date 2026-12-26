//! Physical truth, stability, CCD, ghost-edge, and cross-compiler determinism tests.

use crate::*;
use aero_jobs::Pool;
use aero_math::{Quat, Rng, Vec3};

fn make_box_world() -> (World, ShapeId) {
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(40.0, 0.5, 40.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
    (w, bx)
}

#[test]
fn box_slides_at_friction_angle() {
    let pool = Pool::new(1);
    let mu = 0.5f32;
    let run_angle = |angle: f32| -> f32 {
        let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
        let ramp = w.add_shape(Shape::cuboid(Vec3::new(20.0, 0.5, 5.0)).unwrap());
        let rot = Quat::from_axis_angle(Vec3::Z, -angle);
        let mut rd = BodyDesc::static_body(ramp, Vec3::ZERO);
        rd.rotation = rot; rd.material.friction = mu;
        w.add_body(rd).unwrap();
        let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.4)).unwrap());
        let mut bd = BodyDesc::dynamic(bx, rot * Vec3::new(-4.0, 0.901, 0.0));
        bd.rotation = rot; bd.material.friction = mu; bd.linear_damping = 0.0;
        let b = w.add_body(bd).unwrap();
        let p0 = w.position(b).unwrap();
        for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
        (w.position(b).unwrap() - p0).length()
    };
    let d_hold = run_angle(0.32);
    let d_slide = run_angle(0.65);
    assert!(d_hold < 0.08, "box slipped below friction angle: moved {d_hold}");
    assert!(d_slide > 1.5, "box failed to slide above friction angle: moved {d_slide}");
}

#[test]
fn energy_never_grows_and_momentum_is_kept() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let floor = w.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
    let ball_s = w.add_shape(Shape::sphere(0.5).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let mut bd = BodyDesc::dynamic(ball_s, Vec3::new(0.0, 5.0, 0.0));
    bd.linear_damping = 0.0; bd.angular_damping = 0.0; bd.material.restitution = 0.85;
    let ball = w.add_body(bd).unwrap();
    let m = w.mass(ball).unwrap();
    let e0 = m * 9.81 * 5.0;
    for step in 0..300 {
        w.step(&pool, 1.0 / 60.0);
        let p = w.position(ball).unwrap();
        let v = w.linear_velocity(ball).unwrap();
        let e = 0.5 * m * v.length_squared() + m * 9.81 * p.y;
        assert!(e <= e0 * 1.06, "energy grew at step {step}: {e} > {e0}");
    }

    let mut wz = World::new(WorldSettings {
        gravity: Vec3::ZERO, enable_sleeping: false, ..WorldSettings::default()
    });
    let sp = wz.add_shape(Shape::sphere(0.5).unwrap());
    let mut a_d = BodyDesc::dynamic(sp, Vec3::new(-2.0, 0.0, 0.0));
    a_d.linear_velocity = Vec3::new(4.0, 0.0, 0.0);
    a_d.linear_damping = 0.0; a_d.material.restitution = 1.0; a_d.material.friction = 0.0;
    let mut b_d = BodyDesc::dynamic(sp, Vec3::new(2.0, 0.0, 0.0));
    b_d.linear_velocity = Vec3::new(-1.0, 0.0, 0.0);
    b_d.linear_damping = 0.0; b_d.density = 2000.0;
    b_d.material.restitution = 1.0; b_d.material.friction = 0.0;
    let a = wz.add_body(a_d).unwrap();
    let b = wz.add_body(b_d).unwrap();
    let (ma, mb) = (wz.mass(a).unwrap(), wz.mass(b).unwrap());
    let p0 = wz.linear_velocity(a).unwrap() * ma + wz.linear_velocity(b).unwrap() * mb;
    for _ in 0..90 { wz.step(&pool, 1.0 / 60.0); }
    let p1 = wz.linear_velocity(a).unwrap() * ma + wz.linear_velocity(b).unwrap() * mb;
    assert!((p1 - p0).length() < 0.05, "momentum drifted: {p0:?} -> {p1:?}");
}

#[test]
fn bullet_200ms_cannot_tunnel_1cm_wall() {
    let pool = Pool::new(1);
    let mut w = World::new(WorldSettings::default());
    let wall_s = w.add_shape(Shape::cuboid(Vec3::new(0.005, 5.0, 5.0)).unwrap());
    w.add_body(BodyDesc::static_body(wall_s, Vec3::new(2.0, 2.0, 0.0))).unwrap();
    let bullet_s = w.add_shape(Shape::sphere(0.05).unwrap());
    let mut bd = BodyDesc::dynamic(bullet_s, Vec3::new(0.0, 2.0, 0.0));
    bd.linear_velocity = Vec3::new(200.0, 0.0, 0.0);
    bd.gravity_scale = 0.0; bd.is_ccd = true; bd.material.restitution = 0.5;
    let b = w.add_body(bd).unwrap();
    for _ in 0..5 { w.step(&pool, 1.0 / 60.0); }
    let x = w.position(b).unwrap().x;
    assert!(x < 2.0, "200 m/s bullet tunneled through 1 cm wall to x={x}");
}

#[test]
fn ghost_edges_smooth_on_trimesh_and_heightfield() {
    let pool = Pool::new(1);
    let (nx, nz) = (12usize, 4usize);
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    for z in 0..nz {
        for x in 0..nx { verts.push(Vec3::new(x as f32 * 1.5 - 4.0, 0.0, z as f32 * 1.5 - 2.25)); }
    }
    for z in 0..(nz - 1) {
        for x in 0..(nx - 1) {
            let i00 = (z * nx + x) as u32;
            let i10 = i00 + 1; let i01 = i00 + nx as u32; let i11 = i01 + 1;
            tris.push([i00, i01, i10]); tris.push([i10, i01, i11]);
        }
    }
    let mesh = Shape::TriMesh(crate::trimesh::TriMesh::new(verts, tris).unwrap());
    let mut wm = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let ms = wm.add_shape(mesh);
    wm.add_body(BodyDesc::static_body(ms, Vec3::ZERO)).unwrap();
    let sp = wm.add_shape(Shape::sphere(0.4).unwrap());
    let mut bd = BodyDesc::dynamic(sp, Vec3::new(-2.0, 0.4, 0.0));
    bd.linear_velocity = Vec3::new(8.0, 0.0, 0.0); bd.material.friction = 0.0;
    let b = wm.add_body(bd).unwrap();
    let mut max_vy = 0.0f32;
    for _ in 0..60 {
        wm.step(&pool, 1.0 / 60.0);
        let vy = wm.linear_velocity(b).unwrap().y;
        if vy > max_vy { max_vy = vy; }
    }
    assert!(max_vy < 0.2, "sphere bumped on TriMesh seam: vy={max_vy}");

    let hf = Shape::HeightField(HeightField::new(10, 4, 1.5, 1.5, vec![0.0; 40]).unwrap());
    let mut wh = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
    let hs = wh.add_shape(hf);
    wh.add_body(BodyDesc::static_body(hs, Vec3::ZERO)).unwrap();
    let bxs = wh.add_shape(Shape::cuboid(Vec3::splat(0.4)).unwrap());
    let mut bhd = BodyDesc::dynamic(bxs, Vec3::new(-4.0, 0.41, 0.0));
    bhd.linear_velocity = Vec3::new(8.0, 0.0, 0.0); bhd.material.friction = 0.0;
    let bh = wh.add_body(bhd).unwrap();
    let mut max_vy_h = 0.0f32;
    for _ in 0..50 {
        wh.step(&pool, 1.0 / 60.0);
        let vy = wh.linear_velocity(bh).unwrap().y;
        if vy > max_vy_h { max_vy_h = vy; }
    }
    assert!(max_vy_h < 0.2, "box bumped on HeightField seam: vy={max_vy_h}");
}

#[test]
fn stack_15_boxes_stands_60s() {
    let pool = Pool::new(2);
    let (mut w, bx) = make_box_world();
    let mut ids = Vec::new();
    for i in 0..15 {
        let mut bd = BodyDesc::dynamic(bx, Vec3::new(0.0, 0.5 + i as f32 * 1.0, 0.0));
        bd.material.friction = 0.8;
        ids.push(w.add_body(bd).unwrap());
    }
    for _ in 0..3600 { w.step(&pool, 1.0 / 60.0); }
    let top_y = w.position(*ids.last().unwrap()).unwrap().y;
    assert!(top_y > 13.8 && top_y < 15.2, "15-box stack collapsed or drifted: top_y={top_y}");
}

#[test]
fn pyramid_20_rows_stands_60s() {
    let pool = Pool::new(4);
    let (mut w, bx) = make_box_world();
    let mut top = BodyId::INVALID;
    let rows = 20usize;
    for r in 0..rows {
        let count = rows - r;
        let y = 0.5 + r as f32 * 1.0;
        let start_x = -(count as f32 - 1.0) * 0.525;
        for c in 0..count {
            let mut bd = BodyDesc::dynamic(bx, Vec3::new(start_x + c as f32 * 1.05, y, 0.0));
            bd.material.friction = 0.85;
            top = w.add_body(bd).unwrap();
        }
    }
    for _ in 0..3600 { w.step(&pool, 1.0 / 60.0); }
    let top_y = w.position(top).unwrap().y;
    assert!(top_y > 17.5, "20-row pyramid collapsed: top_y={top_y}");
}

#[test]
fn card_house_stands() {
    let pool = Pool::new(2);
    let mut w = World::new(WorldSettings::default());
    let floor = w.add_shape(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap());
    w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
    let card = w.add_shape(Shape::cuboid(Vec3::new(0.05, 0.6, 0.5)).unwrap());
    let lean = 0.35f32;
    let y0 = 0.6 * aero_math::cos(lean);
    let dx = 0.6 * aero_math::sin(lean) + 0.04;
    for i in 0..2 {
        let cx = (i as f32 - 0.5) * 1.1;
        let mut l = BodyDesc::dynamic(card, Vec3::new(cx - dx, y0, 0.0));
        l.rotation = Quat::from_axis_angle(Vec3::Z, -lean); l.material.friction = 0.95;
        w.add_body(l).unwrap();
        let mut r = BodyDesc::dynamic(card, Vec3::new(cx + dx, y0, 0.0));
        r.rotation = Quat::from_axis_angle(Vec3::Z, lean); r.material.friction = 0.95;
        w.add_body(r).unwrap();
    }
    let mut cap = BodyDesc::dynamic(card, Vec3::new(0.0, y0 * 2.0 + 0.06, 0.0));
    cap.rotation = Quat::from_axis_angle(Vec3::Z, aero_math::PI * 0.5);
    cap.material.friction = 0.95;
    let roof = w.add_body(cap).unwrap();
    for _ in 0..240 { w.step(&pool, 1.0 / 60.0); }
    assert!(w.position(roof).unwrap().y > 0.9, "card house fell: roof y={}", w.position(roof).unwrap().y);
}

#[test]
fn random_scenes_1000_no_nan_no_sinking() {
    let pool = Pool::new(2);
    let mut rng = Rng::new(0xDEAD_BEEF_1234_5678);
    for scene in 0..1000 {
        let mut w = World::new(WorldSettings { enable_sleeping: false, ..WorldSettings::default() });
        let floor = w.add_shape(Shape::cuboid(Vec3::new(30.0, 0.5, 30.0)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let n = 2 + (rng.below(5) as usize);
        let mut ids = Vec::with_capacity(n);
        for _ in 0..n {
            let sh = match rng.below(4) {
                0 => Shape::sphere(rng.range(0.2, 0.6)).unwrap(),
                1 => Shape::cuboid(Vec3::new(
                    rng.range(0.2, 0.6), rng.range(0.2, 0.6), rng.range(0.2, 0.6),
                )).unwrap(),
                2 => Shape::capsule(rng.range(0.15, 0.5), rng.range(0.15, 0.35)).unwrap(),
                _ => Shape::cylinder(rng.range(0.2, 0.5), rng.range(0.2, 0.45)).unwrap(),
            };
            let sid = w.add_shape(sh);
            let p = Vec3::new(rng.range(-2.0, 2.0), rng.range(0.8, 3.0), rng.range(-2.0, 2.0));
            let mut bd = BodyDesc::dynamic(sid, p);
            bd.rotation = Quat::from_euler(rng.range(-3.0, 3.0), rng.range(-3.0, 3.0), rng.range(-3.0, 3.0));
            bd.linear_velocity = Vec3::new(rng.range(-2.0, 2.0), rng.range(-2.0, 2.0), rng.range(-2.0, 2.0));
            ids.push(w.add_body(bd).unwrap());
        }
        for _ in 0..12 { w.step(&pool, 1.0 / 60.0); }
        for id in ids {
            let p = w.position(id).unwrap();
            let v = w.linear_velocity(id).unwrap();
            assert!(p.is_finite() && v.is_finite(), "NaN in scene {scene}");
            assert!(p.y > -2.0, "sank in scene {scene}: y={}", p.y);
        }
    }
}

#[test]
fn determinism_1000_steps_threads_and_fixed_hash() {
    let run = |threads: usize| -> u64 {
        let pool = Pool::new(threads);
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap());
        let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
        let sp = w.add_shape(Shape::sphere(0.45).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let mut rng = Rng::new(42);
        for i in 0..24 {
            let sid = if i % 2 == 0 { bx } else { sp };
            let p = Vec3::new(rng.range(-3.0, 3.0), 1.0 + i as f32 * 0.9, rng.range(-3.0, 3.0));
            let mut bd = BodyDesc::dynamic(sid, p);
            bd.rotation = Quat::from_euler(rng.range(-0.5, 0.5), rng.range(-0.5, 0.5), rng.range(-0.5, 0.5));
            w.add_body(bd).unwrap();
        }
        for _ in 0..1000 { w.step(&pool, 1.0 / 60.0); }
        w.hash()
    };
    let h1 = run(1);
    let h2 = run(2);
    let h6 = run(6);
    assert_eq!(h1, h2);
    assert_eq!(h1, h6);
    assert_eq!(h1, 0x5301_e61f_b97b_8456, "FIXED_HASH_3D={h1:#x}");
}

/// Whoever joins a game gets its state as bytes, and must go on exactly as everybody else.
#[test]
fn a_restored_pile_goes_on_the_same() {
    (1..=4).for_each(restored_pile);
}

fn restored_pile(seed: u64) {
    let pool = Pool::new(2);
    let (mut w, _) = make_box_world();
    let mut rng = Rng::new(seed);
    let kinds: Vec<ShapeId> = (0..4)
        .map(|i| w.add_shape(Shape::cuboid(Vec3::new(0.2 + 0.1 * i as f32, 0.25, 0.4 - 0.05 * i as f32)).unwrap()))
        .collect();
    let mut all = Vec::new();
    for i in 0..140 {
        let at = Vec3::new(rng.range(-1.6, 1.6), 0.5 + i as f32 * 0.09, rng.range(-1.6, 1.6));
        let mut b = BodyDesc::dynamic(kinds[i % 4], at);
        b.rotation = Quat::from_axis_angle(Vec3::Y, rng.range(0.0, 6.0));
        all.push(w.add_body(b).unwrap());
    }
    let mut others: Vec<(u32, World)> = Vec::new();
    let mut most = 0;
    for tick in 0..420u32 {
        if tick % 60 == 59 {
            w.apply_impulse(all[(tick / 7) as usize], Vec3::new(40.0, 60.0, 10.0));
            others.iter_mut().for_each(|(_, o)| o.apply_impulse(all[(tick / 7) as usize], Vec3::new(40.0, 60.0, 10.0)));
        }
        w.step(&pool, 1.0 / 60.0);
        others.iter_mut().for_each(|(_, o)| {
            o.step(&pool, 1.0 / 60.0);
        });
        most = most.max(w.weld_stats().1);
        let now = w.snapshot();
        for (from, o) in &others {
            for b in &all {
                assert_eq!(w.position(*b), o.position(*b), "restored at {from}, another at {tick}: body {}", b.index);
            }
            assert!(now == o.snapshot(), "restored at {from}, its bytes differ at {tick}");
        }
        others.retain(|(from, _)| tick < from + 60);
        if tick % 13 == 5 {
            let mut o = World::new(WorldSettings::default());
            o.restore(&now).unwrap();
            assert!(now == o.snapshot(), "restoring changes bytes at {tick}");
            others.push((tick, o));
        }
    }
    assert!(most > 20, "nothing was ever joined: {most}");
}

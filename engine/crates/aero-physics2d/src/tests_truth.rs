//! Physical truth, stress, fuzzing, and cross-compiler determinism tests for `aero-physics2d`.

use crate::*;
use aero_jobs::Pool;
use aero_math::{Rng, Vec2};

#[test]
fn slope_friction_and_momentum_2d() {
    let pool = Pool::new(1);
    let mu = 0.5f32;
    let run = |angle: f32| -> f32 {
        let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
        let ramp = w.add_shape(Shape2D::box_shape(Vec2::new(15.0, 0.5)).unwrap());
        let mut rd = BodyDesc2D::static_body(ramp, Vec2::ZERO);
        rd.angle = -angle; rd.material.friction = mu;
        w.add_body(rd).unwrap();
        let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
        let (s, c) = aero_math::sin_cos(-angle);
        let p_start = Vec2::new(-4.0 * c - 0.901 * s, -4.0 * s + 0.901 * c);
        let mut bd = BodyDesc2D::dynamic(bx, p_start);
        bd.angle = -angle; bd.material.friction = mu; bd.linear_damping = 0.0;
        let b = w.add_body(bd).unwrap();
        for _ in 0..90 { w.step(&pool, 1.0 / 60.0); }
        (w.position(b).unwrap() - p_start).length()
    };
    assert!(run(0.32) < 0.08, "slipped below friction angle");
    assert!(run(0.65) > 1.5, "failed to slide above friction angle");
}

#[test]
fn bullet_ccd_and_stack_2d() {
    let pool = Pool::new(2);
    let mut wc = World2D::new(WorldSettings2D::default());
    let wall = wc.add_shape(Shape2D::box_shape(Vec2::new(0.005, 5.0)).unwrap());
    wc.add_body(BodyDesc2D::static_body(wall, Vec2::new(2.0, 2.0))).unwrap();
    let bullet = wc.add_shape(Shape2D::circle(0.05).unwrap());
    let mut bd = BodyDesc2D::dynamic(bullet, Vec2::new(0.0, 2.0));
    bd.linear_velocity = Vec2::new(200.0, 0.0);
    bd.gravity_scale = 0.0; bd.is_ccd = true;
    let b = wc.add_body(bd).unwrap();
    for _ in 0..5 { wc.step(&pool, 1.0 / 60.0); }
    assert!(wc.position(b).unwrap().x < 2.0, "2d bullet tunneled through 1cm wall");

    let mut ws = World2D::new(WorldSettings2D::default());
    let fl = ws.add_shape(Shape2D::box_shape(Vec2::new(20.0, 0.5)).unwrap());
    ws.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
    let bx = ws.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
    let mut top = BodyId2D::INVALID;
    for i in 0..10 {
        top = ws.add_body(BodyDesc2D::dynamic(bx, Vec2::new(0.0, 0.4 + i as f32 * 0.8))).unwrap();
    }
    for _ in 0..600 { ws.step(&pool, 1.0 / 60.0); }
    assert!(ws.position(top).unwrap().y > 7.0, "2d stack collapsed: {}", ws.position(top).unwrap().y);
}

#[test]
fn random_200_scenes_and_fuzz_2d() {
    let pool = Pool::new(2);
    let mut rng = Rng::new(0xCAFE_BABE);
    for s in 0..200 {
        let mut w = World2D::new(WorldSettings2D { enable_sleeping: false, ..WorldSettings2D::default() });
        let fl = w.add_shape(Shape2D::box_shape(Vec2::new(25.0, 0.5)).unwrap());
        w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
        let mut ids = Vec::new();
        for _ in 0..4 {
            let sh = match rng.below(3) {
                0 => Shape2D::circle(rng.range(0.2, 0.6)).unwrap(),
                1 => Shape2D::box_shape(Vec2::new(rng.range(0.2, 0.6), rng.range(0.2, 0.6))).unwrap(),
                _ => Shape2D::capsule(rng.range(0.15, 0.4), rng.range(0.15, 0.35)).unwrap(),
            };
            let sid = w.add_shape(sh);
            let mut bd = BodyDesc2D::dynamic(sid, Vec2::new(rng.range(-2.0, 2.0), rng.range(0.8, 3.0)));
            bd.angle = rng.range(-3.0, 3.0);
            ids.push(w.add_body(bd).unwrap());
        }
        for _ in 0..15 { w.step(&pool, 1.0 / 60.0); }
        for id in ids {
            let p = w.position(id).unwrap();
            assert!(p.is_finite() && p.y > -2.0, "bad 2d scene {s}: {p:?}");
        }
    }
    let mut wf = World2D::new(WorldSettings2D::default());
    let snap = wf.snapshot();
    for _ in 0..300 {
        let len = rng.below((snap.len() + 12) as u32) as usize;
        let mut buf = vec![0u8; len];
        let copy = len.min(snap.len());
        buf[..copy].copy_from_slice(&snap[..copy]);
        if len > 0 { buf[rng.below(len as u32) as usize] ^= 0xA5; }
        let _ = wf.restore(&buf);
    }
}

#[test]
fn determinism_1000_steps_2d_fixed_hash() {
    let run = |threads: usize| -> u64 {
        let pool = Pool::new(threads);
        let mut w = World2D::new(WorldSettings2D::default());
        let fl = w.add_shape(Shape2D::box_shape(Vec2::new(20.0, 0.5)).unwrap());
        let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
        let cir = w.add_shape(Shape2D::circle(0.35).unwrap());
        w.add_body(BodyDesc2D::static_body(fl, Vec2::new(0.0, -0.5))).unwrap();
        let mut rng = Rng::new(12345);
        for i in 0..20 {
            let sid = if i % 2 == 0 { bx } else { cir };
            let mut bd = BodyDesc2D::dynamic(sid, Vec2::new(rng.range(-3.0, 3.0), 1.0 + i as f32 * 0.9));
            bd.angle = rng.range(-0.4, 0.4);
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
    assert_eq!(h1, 0x7ccc_8dff_01ce_e510, "FIXED_HASH_2D={h1:#x}");
}

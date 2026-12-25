//! Compact deterministic 2D rigid-body physics engine with smooth chains and wide solving.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_math::Vec2;
//! use aero_physics2d::{BodyDesc2D, Shape2D, World2D, WorldSettings2D};
//!
//! let pool = Pool::new(1);
//! let mut w = World2D::new(WorldSettings2D::default());
//! let floor = w.add_shape(Shape2D::box_shape(Vec2::new(10.0, 0.5)).unwrap());
//! let ball = w.add_shape(Shape2D::circle(0.5).unwrap());
//! w.add_body(BodyDesc2D::static_body(floor, Vec2::new(0.0, -0.5))).unwrap();
//! let b = w.add_body(BodyDesc2D::dynamic(ball, Vec2::new(0.0, 3.0))).unwrap();
//! w.step(&pool, 1.0 / 60.0);
//! assert!(w.position(b).unwrap().y < 3.0);
//! ```

pub mod body;
pub mod character;
pub mod collide;
mod collide_seg;
pub mod color;
pub mod island;
pub mod joint;
mod joint_par;
pub mod queries;
pub mod shape;
pub mod snapshot;
pub mod solver_wide;
pub mod tree;
pub mod types;
pub mod world;
mod world_solve;
mod world_step;

pub use body::BodyDesc2D;
pub use character::{PlatformerController2D, PlatformerResult2D, PlatformerSettings2D};
pub use joint::{JointDesc2D, JointKind2D};
pub use queries::{CastHit2D, ClosestPointHit2D};
pub use shape::{ChainSegment2D, CompoundChild2D, MassProps2D, Polygon2D, Shape2D};
pub use types::{
    Aabb2, BodyId2D, BodyKind2D, ContactEvent2D, ContactEventKind2D, JointId2D, Material2D,
    PhysicsError2D, QueryFilter2D, ShapeId2D, WorldSettings2D,
};
pub use world::World2D;

#[cfg(test)]
mod tests_more;
#[cfg(test)]
mod tests_shapes;
#[cfg(test)]
mod tests_truth;

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::Vec2;

    #[test]
    fn chain_has_no_ghost_bumps() {
        let pool = Pool::new(1);
        let mut w = World2D::new(WorldSettings2D::default());
        let mut pts = Vec::new();
        for i in 0..=20 { pts.push(Vec2::new(i as f32 * 1.0, 0.0)); }
        let chain = w.add_shape(Shape2D::chain(&pts, false, true).unwrap());
        w.add_body(BodyDesc2D::static_body(chain, Vec2::ZERO)).unwrap();
        let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
        let mut bd = BodyDesc2D::dynamic(bx, Vec2::new(1.0, 0.4));
        bd.material.friction = 0.0;
        bd.linear_velocity = Vec2::new(10.0, 0.0);
        let b = w.add_body(bd).unwrap();
        let mut max_vy = 0.0f32;
        for _ in 0..90 {
            w.step(&pool, 1.0 / 60.0);
            let vy = w.linear_velocity(b).unwrap().y;
            if vy > max_vy { max_vy = vy; }
        }
        assert!(max_vy < 0.15, "ghost bump lifted sliding box: {max_vy}");
        assert!(w.position(b).unwrap().x > 12.0, "box snagged on chain seam");
    }

    #[test]
    fn one_way_platform_lets_jump_up_and_catches_fall() {
        let pool = Pool::new(1);
        let mut w = World2D::new(WorldSettings2D::default());
        let plat = w.add_shape(Shape2D::one_way(Vec2::new(-5.0, 2.0), Vec2::new(5.0, 2.0)).unwrap());
        w.add_body(BodyDesc2D::static_body(plat, Vec2::ZERO)).unwrap();
        let ball = w.add_shape(Shape2D::circle(0.3).unwrap());
        let mut bd = BodyDesc2D::dynamic(ball, Vec2::new(0.0, 0.5));
        bd.linear_velocity = Vec2::new(0.0, 9.0);
        let b = w.add_body(bd).unwrap();
        let mut peak = 0.0f32;
        for _ in 0..180 {
            w.step(&pool, 1.0 / 60.0);
            let y = w.position(b).unwrap().y;
            if y > peak { peak = y; }
        }
        assert!(peak > 3.5, "ball blocked from below: {peak}");
        let end_y = w.position(b).unwrap().y;
        assert!(end_y > 2.2 && end_y < 2.6, "ball did not land on one-way platform: {end_y}");
    }

    #[test]
    fn platformer_coyote_time_and_slopes() {
        let pool = Pool::new(1);
        let mut w = World2D::new(WorldSettings2D::default());
        let floor = w.add_shape(Shape2D::box_shape(Vec2::new(2.0, 0.5)).unwrap());
        w.add_body(BodyDesc2D::static_body(floor, Vec2::new(0.0, -0.5))).unwrap();
        let _ = pool;
        let mut ctrl = PlatformerController2D::new(PlatformerSettings2D::default(), Vec2::new(0.0, 0.85));
        let r0 = ctrl.move_character(&mut w, Vec2::new(0.0, -2.0), 0.0, 1.0 / 60.0);
        assert!(r0.grounded);
        // Walk off ledge and verify coyote window permits jumping for 0.12 s.
        ctrl.position = Vec2::new(4.0, 0.85);
        ctrl.move_character(&mut w, Vec2::new(2.0, -1.0), 0.0, 0.05);
        assert!(!ctrl.grounded && ctrl.can_jump());
        ctrl.press_jump();
        let rj = ctrl.move_character(&mut w, Vec2::new(2.0, -1.0), 8.0, 0.02);
        assert!(rj.jump_consumed && rj.velocity.y > 7.0);
    }

    #[test]
    fn determinism_and_snapshot_2d() {
        let run = |threads: usize| -> (u64, Vec<u8>) {
            let pool = Pool::new(threads);
            let mut w = World2D::new(WorldSettings2D::default());
            let floor = w.add_shape(Shape2D::box_shape(Vec2::new(20.0, 0.5)).unwrap());
            let bx = w.add_shape(Shape2D::box_shape(Vec2::splat(0.4)).unwrap());
            w.add_body(BodyDesc2D::static_body(floor, Vec2::new(0.0, -0.5))).unwrap();
            for row in 0..8 {
                for col in 0..(8 - row) {
                    let x = col as f32 * 0.9 - (7 - row) as f32 * 0.45;
                    w.add_body(BodyDesc2D::dynamic(bx, Vec2::new(x, 0.45 + row as f32 * 0.85))).unwrap();
                }
            }
            for _ in 0..120 { w.step(&pool, 1.0 / 60.0); }
            (w.hash(), w.snapshot())
        };
        let (h1, snap) = run(1);
        let (h2, _) = run(2);
        let (h6, _) = run(6);
        assert_eq!(h1, h2);
        assert_eq!(h1, h6);
        let mut w2 = World2D::new(WorldSettings2D::default());
        w2.restore(&snap).unwrap();
        assert_eq!(w2.hash(), h1);
        assert!(w2.restore(&snap[..10]).is_err());
        assert!(w2.restore(&[]).is_err());
    }
}

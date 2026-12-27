//! Deterministic 3D rigid-body physics with wide graph-coloured TGS soft solving.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_math::Vec3;
//! use aero_physics::{BodyDesc, Shape, World, WorldSettings};
//!
//! let pool = Pool::new(1);
//! let mut world = World::new(WorldSettings::default());
//! let floor = world.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
//! let ball = world.add_shape(Shape::sphere(0.5).unwrap());
//! world.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
//! let b = world.add_body(BodyDesc::dynamic(ball, Vec3::new(0.0, 3.0, 0.0))).unwrap();
//! world.step(&pool, 1.0 / 60.0);
//! assert!(world.position(b).unwrap().y < 3.0);
//! ```

pub mod body;
mod broad;
pub mod flying;
pub mod water;
mod water_step;
pub mod character;
pub mod collide;
mod solids;
mod collide_extra;
mod collide_mesh;
mod collide_round;
pub mod color;
pub mod explosion;
pub mod fracture;
pub mod gjk;
pub mod heightfield;
pub mod hull;
pub mod island;
pub mod joint;
mod joint_ball;
mod joint_solve;
pub mod mass;
pub mod pbd;
pub mod queries;
mod queries_geom;
pub mod ragdoll;
mod ragdoll_beast;
mod ray_bvh;
pub mod shape;
pub mod snapshot;
mod snapshot_shape;
pub mod softbody;
mod solver_scalar;
pub mod pieces;
mod pieces_cap;
mod pieces_mesh;
pub mod stress;
pub mod solver_wide;
pub mod tree;
mod tree_rebuild;
pub mod trimesh;
pub mod types;
pub mod vehicle;
mod vehicle_kinds;
mod weld;
pub mod world;
mod world_pairs;
mod world_solve;
mod world_step;

pub use body::BodyDesc;
pub use character::{CharacterController, CharacterMoveResult, CharacterSettings, SwimState};
pub use explosion::{apply_explosion, ExplosionDesc, ExplosionFalloff};
pub use fracture::{fracture_voronoi, random_seeds_in_hull, spawn_fracture_chunks, FractureChunk};
pub use heightfield::HeightField;
pub use hull::ConvexHull;
pub use ragdoll_beast::{BeastBuild, Frame, BEAST_BODIES};
pub use joint::{JointDesc, JointKind};
pub use mass::MassProps;
pub use pieces::{Cut, Pattern, PatternBond, PatternCell, PatternKind};
pub use pieces_mesh::fracture_closed_mesh;
pub use stress::Stress;
pub use pbd::{DistanceLink, ParticlePin, PbdSystem};
pub use queries::{CastHit, ClosestPointHit};
pub use ragdoll::{Build, Ragdoll, RagdollBone};
pub use shape::{CompoundChild, Shape};
pub use softbody::{SoftBody, SoftKind, TetCell};
pub use types::{
    material_kind_from_name, material_name, BodyId, BodyKind, ContactEvent, ContactEventKind,
    Impact, JointId, Material, PhysicsError, QueryFilter, ShapeId, StepTimings, WorldSettings,
    MAT_BRICK, MAT_DIRT, MAT_FLESH, MAT_GLASS, MAT_METAL, MAT_STONE, MAT_WATER, MAT_WOOD,
    MAX_IMPACTS,
};
pub use vehicle::{pacejka, Drivetrain, Vehicle, VehicleInput, WheelDesc, WheelState};
pub use vehicle_kinds::VehicleKind;
pub use world::World;

#[cfg(test)]
mod tests_extras;
#[cfg(test)]
mod tests_mesh_fracture;
#[cfg(test)]
mod tests_pieces;
#[cfg(test)]
mod tests_ragdolls;
#[cfg(test)]
mod tests_more;
#[cfg(test)]
mod tests_shapes;
#[cfg(test)]
mod tests_truth;
#[cfg(test)]
mod tests_vehicles;

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::{Quat, Vec3};

    #[test]
    fn ball_drops_and_bounces_on_floor() {
        let pool = Pool::new(1);
        let mut world = World::new(WorldSettings::default());
        let floor_s = world.add_shape(Shape::cuboid(Vec3::new(10.0, 0.5, 10.0)).unwrap());
        let ball_s = world.add_shape(Shape::sphere(0.5).unwrap());
        world.add_body(BodyDesc::static_body(floor_s, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let mut bd = BodyDesc::dynamic(ball_s, Vec3::new(0.0, 3.0, 0.0));
        bd.material.restitution = 0.7;
        let ball = world.add_body(bd).unwrap();
        let mut min_y = 10.0f32;
        let mut max_after = 0.0f32;
        let mut hit = false;
        for _ in 0..180 {
            world.step(&pool, 1.0 / 60.0);
            let y = world.position(ball).unwrap().y;
            if y < min_y { min_y = y; }
            if y < 0.55 { hit = true; }
            if hit && y > max_after { max_after = y; }
        }
        assert!(min_y > 0.42, "ball sank too far: {min_y}");
        assert!(max_after > 1.2 && max_after < 2.95, "bad bounce height: {max_after}");
    }

    #[test]
    fn determinism_across_thread_counts() {
        let run = |threads: usize| -> u64 {
            let pool = Pool::new(threads);
            let mut w = World::new(WorldSettings::default());
            let floor = w.add_shape(Shape::cuboid(Vec3::new(20.0, 0.5, 20.0)).unwrap());
            let box_s = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
            w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
            for row in 0..5 {
                for x in 0..5 {
                    for z in 0..5 {
                        let p = Vec3::new(
                            x as f32 * 1.1 - 2.2,
                            0.6 + row as f32 * 1.05,
                            z as f32 * 1.1 - 2.2,
                        );
                        let mut bd = BodyDesc::dynamic(box_s, p);
                        bd.rotation = Quat::from_euler(row as f32 * 0.05, 0.0, x as f32 * 0.02);
                        w.add_body(bd).unwrap();
                    }
                }
            }
            for _ in 0..120 {
                w.step(&pool, 1.0 / 60.0);
            }
            w.hash()
        };
        let h1 = run(1);
        let h2 = run(2);
        let h6 = run(6);
        assert_eq!(h1, h2);
        assert_eq!(h1, h6);
    }

    #[test]
    fn snapshot_exact_and_rejects_bad_bytes() {
        let pool = Pool::new(1);
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(5.0, 0.5, 5.0)).unwrap());
        let bx = w.add_shape(Shape::cuboid(Vec3::splat(0.5)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        w.add_body(BodyDesc::dynamic(bx, Vec3::new(0.0, 2.0, 0.0))).unwrap();
        for _ in 0..30 { w.step(&pool, 1.0 / 60.0); }
        let snap = w.snapshot();
        let mut w2 = World::new(WorldSettings::default());
        w2.restore(&snap).unwrap();
        assert_eq!(w.hash(), w2.hash());
        for _ in 0..60 {
            w.step(&pool, 1.0 / 60.0);
            w2.step(&pool, 1.0 / 60.0);
        }
        assert_eq!(w.hash(), w2.hash());
        // Corrupt & truncated inputs must return Err, never panic.
        assert!(w2.restore(&[]).is_err());
        assert!(w2.restore(&snap[..snap.len() / 2]).is_err());
        let mut bad = snap.clone();
        bad[20] ^= 0x55;
        assert!(w2.restore(&bad).is_err());
        assert_eq!(w2.hash(), w.hash());
    }
}

//! Navigation meshes, pathfinding, crowds, grids, and AI decision tools with deterministic threading.
//!
//! ```
//! use aero_jobs::Pool;
//! use aero_math::Vec3;
//! use aero_nav::{build_navmesh, find_path, NavBuildInput, NavConfig, QueryFilter};
//! let verts = [
//!     Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 8.0),
//!     Vec3::new(8.0, 0.0, 8.0), Vec3::new(8.0, 0.0, 0.0),
//! ];
//! let indices = [0u32, 1, 2, 0, 2, 3];
//! let areas = [0u8, 0];
//! let input = NavBuildInput { vertices: &verts, indices: &indices, areas: &areas };
//! let mesh = build_navmesh(&Pool::new(2), &input, &NavConfig::default()).unwrap();
//! let path = find_path(&mesh, Vec3::new(1.0, 0.0, 1.0), Vec3::new(7.0, 0.0, 7.0), &QueryFilter::default());
//! assert!(path.is_some());
//! ```
pub mod bt;
pub mod build;
pub mod contour;
pub mod crowd;
pub mod flow;
pub mod grid;
pub mod navmesh;
pub mod obstacles;
pub mod orca;
pub mod planner;
pub mod poly;
pub mod query;
pub mod senses;
pub mod utility;
pub mod voxel;

pub use bt::{Blackboard, BtInstance, BtNode, BtOp, BtStatus, BtTree, BtValue};
pub use build::{build_navmesh, build_single_tile, NavBuildInput};
pub use contour::extract_region_polys;
pub use crowd::{AgentState, Crowd, CrowdAgent};
pub use flow::FlowField;
pub use grid::{Grid2D, HexGrid};
pub use navmesh::{
    LinkKind, NavError, NavLink, NavMesh, NavPoly, NavTile, PolyNeighbor, PolyRef, RaycastHit,
    MAX_AREAS, MAX_VERTS_PER_POLY,
};
pub use obstacles::{ObstacleId, ObstacleShape};
pub use orca::{OrcaAgent, OrcaObstacle, OrcaSim};
pub use planner::{plan_goal, PlanAction, WorldState};
pub use query::{find_path, string_pull, PathResult, QueryFilter, QueryStatus, SlicedQuery};
pub use senses::{can_see, hear_intensity, MemoryEntry, SenseKind, SenseMemory, SightConfig, SoundStimulus};
pub use utility::{choose_utility_action, CombineMode, Consideration, ResponseCurve, UtilityAction};
pub use voxel::{
    CompactCell, CompactHeightfield, CompactSpan, Heightfield, NavConfig, OpenCell, Span,
    NO_SPAN, SPAN_ERODED, SPAN_LEDGE,
};

#[cfg(test)]
mod tests_edge;
#[cfg(test)]
mod tests_extra2;
#[cfg(test)]
mod tests_hard;

#[cfg(test)]
mod tests {
    use super::*;
    use aero_jobs::Pool;
    use aero_math::{Rng, Vec3};

    fn floor_with_wall() -> (Vec<Vec3>, Vec<u32>, Vec<u8>) {
        // 16x16 floor with a blocking tall wall across the middle leaving a gap near Z=13..15.
        let verts = vec![
            Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 16.0),
            Vec3::new(16.0, 0.0, 16.0), Vec3::new(16.0, 0.0, 0.0),
            // Wall slab spanning X=7..9, Z=0..11, Y=0..3.
            Vec3::new(7.0, 3.0, 0.0), Vec3::new(7.0, 3.0, 11.0),
            Vec3::new(9.0, 3.0, 11.0), Vec3::new(9.0, 3.0, 0.0),
        ];
        let indices = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        let areas = vec![0, 0, 1, 1];
        (verts, indices, areas)
    }

    #[test]
    fn navmesh_threads_match_and_path_queries_work() {
        let (verts, indices, areas) = floor_with_wall();
        let input = NavBuildInput { vertices: &verts, indices: &indices, areas: &areas };
        let cfg = NavConfig { tile_cells: 16, ..NavConfig::default() };
        let m1 = build_navmesh(&Pool::new(1), &input, &cfg).unwrap();
        let m4 = build_navmesh(&Pool::new(4), &input, &cfg).unwrap();
        assert_eq!(m1.tiles.len(), m4.tiles.len());
        assert_eq!(m1.poly_count(), m4.poly_count());
        assert!(m1.poly_count() > 0);

        let p = find_path(&m1, Vec3::new(2.0, 0.0, 2.0), Vec3::new(14.0, 0.0, 2.0), &QueryFilter::default());
        assert!(p.is_some());
        let path = p.unwrap();
        assert!(path.waypoints.len() >= 2 && !path.partial);

        let mut sq = SlicedQuery::new();
        assert_eq!(
            sq.begin(&m1, Vec3::new(2.0, 0.0, 2.0), Vec3::new(14.0, 0.0, 14.0), QueryFilter::default()),
            QueryStatus::InProgress
        );
        while sq.step(&m1, 2) == QueryStatus::InProgress {}
        assert_eq!(sq.status, QueryStatus::Complete);
        assert!(sq.finish(&m1).is_some());

        let mut rng = Rng::new(9);
        assert!(m1.random_point(&mut rng).is_some());
        assert!(m1.raycast(Vec3::new(1.0, 0.0, 1.0), Vec3::new(3.0, 0.0, 1.0)).is_some());
    }

    #[test]
    fn off_mesh_door_link_toggles_path() {
        let verts = vec![
            Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0),
            Vec3::new(4.0, 0.0, 4.0), Vec3::new(4.0, 0.0, 0.0),
            Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 4.0),
            Vec3::new(14.0, 0.0, 4.0), Vec3::new(14.0, 0.0, 0.0),
        ];
        let indices = vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7];
        let areas = vec![0, 0];
        let input = NavBuildInput { vertices: &verts, indices: &indices, areas: &areas };
        let mut mesh = build_navmesh(&Pool::new(1), &input, &NavConfig::default()).unwrap();
        let door = mesh.add_link(NavLink {
            id: 0, start: Vec3::new(3.5, 0.0, 2.0), end: Vec3::new(10.5, 0.0, 2.0),
            kind: LinkKind::Door, area: 0, cost: 2.0, bidirectional: true, enabled: true,
            start_poly: None, end_poly: None,
        });
        let open_path = find_path(
            &mesh, Vec3::new(1.0, 0.0, 2.0), Vec3::new(13.0, 0.0, 2.0), &QueryFilter::default(),
        ).unwrap();
        assert!(!open_path.partial && open_path.used_links == vec![door]);
        mesh.set_link_enabled(door, false);
        let closed = find_path(
            &mesh, Vec3::new(1.0, 0.0, 2.0), Vec3::new(13.0, 0.0, 2.0), &QueryFilter::default(),
        ).unwrap();
        assert!(closed.partial);
    }

    #[test]
    fn flow_orca_determinism_and_grids() {
        let mut ff = FlowField::new(16, 16, aero_math::Vec2::ZERO, 1.0);
        ff.set_cost(8, 8, 0.0);
        ff.compute(&[(15, 15)]);
        assert!(ff.sample_direction(Vec3::new(1.0, 0.0, 1.0)).length() > 0.9);

        let base: Vec<OrcaAgent> = (0..32)
            .map(|i| OrcaAgent {
                id: i,
                pos: aero_math::Vec2::new((i % 8) as f32 * 2.0, (i / 8) as f32 * 2.0),
                vel: aero_math::Vec2::ZERO,
                pref_vel: aero_math::Vec2::new(1.0, 0.0),
                radius: 0.4,
                max_speed: 2.0,
            })
            .collect();
        let (mut a1, mut a4) = (base.clone(), base);
        let (mut s1, mut s4) = (OrcaSim::new(4.0, 2.0), OrcaSim::new(4.0, 2.0));
        s1.step(&Pool::new(1), &mut a1, &[], 0.05);
        s4.step(&Pool::new(4), &mut a4, &[], 0.05);
        for i in 0..32 {
            assert_eq!(a1[i].pos, a4[i].pos);
            assert_eq!(a1[i].vel, a4[i].vel);
        }

        let mut g = Grid2D::new(20, 20);
        for y in 2..15 { g.set_blocked(10, y, true); }
        let s = aero_math::IVec2::new(2, 5);
        let goal = aero_math::IVec2::new(17, 5);
        let (_, cost_jps) = g.find_path_jps(s, goal).unwrap();
        let (_, cost_a) = g.find_path_astar(s, goal).unwrap();
        assert!((cost_jps - cost_a).abs() < 1e-4, "jps={cost_jps} astar={cost_a}");

        let mut hex = HexGrid::new(10, 10);
        hex.set_cost(3, 2, 0.0);
        assert!(hex.find_path(aero_math::IVec2::new(1, 2), aero_math::IVec2::new(6, 2)).is_some());
    }

    #[test]
    fn bt_utility_planner_and_senses() {
        let tree = BtTree::new(0, vec![
            BtNode::MemSequence(vec![1, 2]),
            BtNode::Action(1),
            BtNode::Action(2),
        ]).unwrap();
        let mut inst = BtInstance::new(&tree);
        let mut bb = Blackboard::default();
        let mut calls = Vec::new();
        let s1 = inst.tick(&tree, &mut bb, 0.1, &mut |id, _| {
            calls.push(id);
            if id == 2 { BtStatus::Running } else { BtStatus::Success }
        });
        assert_eq!((s1, calls.clone()), (BtStatus::Running, vec![1, 2]));
        calls.clear();
        let s2 = inst.tick(&tree, &mut bb, 0.1, &mut |id, _| { calls.push(id); BtStatus::Success });
        assert_eq!((s2, calls), (BtStatus::Success, vec![2]));

        let acts = vec![
            UtilityAction {
                id: 1, combine: CombineMode::WeightedSum, bias: 0.0,
                considerations: vec![Consideration {
                    input_index: 0,
                    curve: ResponseCurve::Linear { slope: 1.0, offset: 0.0 },
                    weight: 1.0,
                }],
            },
            UtilityAction {
                id: 2, combine: CombineMode::WeightedSum, bias: 0.0,
                considerations: vec![Consideration {
                    input_index: 0,
                    curve: ResponseCurve::Inverse,
                    weight: 1.0,
                }],
            },
        ];
        assert_eq!(choose_utility_action(&acts, &[0.8], None, 0.0).unwrap().0, 1);
        assert_eq!(choose_utility_action(&acts, &[0.1], None, 0.0).unwrap().0, 2);

        let plan_acts = vec![
            PlanAction {
                name: "get_key".into(), cost: 1.0, req_mask: 0, req_val: 0, eff_mask: 1, eff_val: 1,
            },
            PlanAction {
                name: "open_door".into(), cost: 1.0, req_mask: 1, req_val: 1, eff_mask: 2, eff_val: 2,
            },
        ];
        assert_eq!(plan_goal(WorldState(0), 2, 2, &plan_acts, 100), Some(vec![0, 1]));

        let f = -Vec3::Z;
        assert!(can_see(Vec3::ZERO, f, &SightConfig::default(), Vec3::new(0.0, 0.0, -5.0), |_, _| true));
        assert!(!can_see(Vec3::ZERO, f, &SightConfig::default(), Vec3::new(0.0, 0.0, 5.0), |_, _| true));
        let mut mem = SenseMemory::new(1.0, 0.1);
        mem.observe(7, Vec3::X, 1.0, SenseKind::Sight);
        mem.update(3.0);
        assert!(mem.best().is_none());
    }
}

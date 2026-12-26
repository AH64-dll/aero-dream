use super::*;
use aero_jobs::Pool;
use aero_math::{IVec2, Vec2, Vec3};

fn quad(v: &mut Vec<Vec3>, idx: &mut Vec<u32>, a: &mut Vec<u8>, pts: [Vec3; 4]) {
    let b = v.len() as u32;
    v.extend_from_slice(&pts);
    idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    a.extend_from_slice(&[0, 0]);
}

#[test]
fn crowd_traverses_door_link_and_repaths_when_closed() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0),
        Vec3::new(4.0, 0.0, 4.0), Vec3::new(4.0, 0.0, 0.0),
    ]);
    quad(&mut v, &mut i, &mut a, [
        Vec3::new(8.0, 0.0, 0.0), Vec3::new(8.0, 0.0, 4.0),
        Vec3::new(12.0, 0.0, 4.0), Vec3::new(12.0, 0.0, 0.0),
    ]);
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, ..NavConfig::default() };
    let mut mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    let door = mesh.add_link(NavLink {
        id: 0, start: Vec3::new(3.5, 0.0, 2.0), end: Vec3::new(8.5, 0.0, 2.0),
        kind: LinkKind::Door, area: 0, cost: 1.0, bidirectional: true, enabled: true,
        start_poly: None, end_poly: None,
    });
    let mut crowd = Crowd::new(3.0, 1.0);
    let ag = crowd.add_agent(Vec3::new(1.0, 0.0, 2.0), 0.3, 4.0);
    assert!(crowd.set_target(&mesh, ag, Vec3::new(11.0, 0.0, 2.0)));
    let pool = Pool::new(2);
    for _ in 0..100 { crowd.step(&pool, &mesh, 0.05); }
    assert!(crowd.agents[ag].pos.x > 7.5, "x={}", crowd.agents[ag].pos.x);
    mesh.set_link_enabled(door, false);
    assert!(crowd.set_target(&mesh, ag, Vec3::new(1.0, 0.0, 2.0)));
}

#[test]
fn remove_tile_clears_portals_cleanly() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 16.0),
        Vec3::new(16.0, 0.0, 16.0), Vec3::new(16.0, 0.0, 0.0),
    ]);
    let cfg = NavConfig { cell_size: 0.5, tile_cells: 16, agent_radius: 0.0, ..NavConfig::default() };
    let mut mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    let count_before = mesh.tiles.len();
    mesh.remove_tile(0, 0);
    assert_eq!(mesh.tiles.len(), count_before - 1);
    assert!(mesh.nearest_point(Vec3::new(2.0, 0.0, 2.0), 1.0).is_none());
}

#[test]
fn navmesh_raycast_hits_wall_edge() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0),
        Vec3::new(4.0, 0.0, 4.0), Vec3::new(4.0, 0.0, 0.0),
    ]);
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    let hit = mesh.raycast(Vec3::new(2.0, 0.0, 2.0), Vec3::new(10.0, 0.0, 2.0)).unwrap();
    assert!(hit.t < 0.6 && hit.position.x <= 4.1, "hit={hit:?}");
}

#[test]
fn sliced_query_handles_unreachable_partial_and_failed() {
    let empty = NavMesh::new(8.0, 0.5);
    let mut sq = SlicedQuery::new();
    assert_eq!(sq.begin(&empty, Vec3::ZERO, Vec3::X, QueryFilter::default()), QueryStatus::Failed);
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0),
        Vec3::new(4.0, 0.0, 4.0), Vec3::new(4.0, 0.0, 0.0),
    ]);
    quad(&mut v, &mut i, &mut a, [
        Vec3::new(12.0, 0.0, 0.0), Vec3::new(12.0, 0.0, 4.0),
        Vec3::new(16.0, 0.0, 4.0), Vec3::new(16.0, 0.0, 0.0),
    ]);
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    sq.begin(&mesh, Vec3::new(1.0, 0.0, 2.0), Vec3::new(14.0, 0.0, 2.0), QueryFilter::default());
    while sq.step(&mesh, 1) == QueryStatus::InProgress {}
    assert_eq!(sq.status, QueryStatus::Partial);
    assert!(sq.finish(&mesh).unwrap().partial);
}

#[test]
fn grid_jps_handles_blocked_start_and_unreachable() {
    let mut g = Grid2D::new(8, 8);
    g.set_blocked(0, 0, true);
    assert!(g.find_path_jps(IVec2::new(0, 0), IVec2::new(5, 5)).is_none());
    g.set_blocked(0, 0, false);
    for k in 0..8 { g.set_blocked(4, k, true); }
    assert!(g.find_path_jps(IVec2::new(1, 1), IVec2::new(6, 6)).is_none());
    assert!(g.find_path_astar(IVec2::new(1, 1), IVec2::new(6, 6)).is_none());
}

#[test]
fn bt_mem_selector_and_parallel_nodes() {
    let tree = BtTree::new(0, vec![
        BtNode::MemSelector(vec![1, 2]),
        BtNode::Action(1),
        BtNode::Parallel { children: vec![3, 4], required: 2 },
        BtNode::Action(2),
        BtNode::Action(3),
    ]).unwrap();
    let mut inst = BtInstance::new(&tree);
    let mut bb = Blackboard::default();
    let s1 = inst.tick(&tree, &mut bb, 0.1, &mut |id, _| {
        if id == 1 { BtStatus::Failure } else if id == 2 { BtStatus::Running } else { BtStatus::Success }
    });
    assert_eq!(s1, BtStatus::Running);
    let s2 = inst.tick(&tree, &mut bb, 0.1, &mut |id, _| {
        if id == 1 { panic!("MemSelector must resume child 1") } else { BtStatus::Success }
    });
    assert_eq!(s2, BtStatus::Success);
}

#[test]
fn planner_respects_expansion_limit_and_already_satisfied() {
    assert_eq!(plan_goal(WorldState(3), 3, 3, &[], 10), Some(vec![]));
    let acts = vec![PlanAction {
        name: "noop".into(), cost: 1.0, req_mask: 0, req_val: 0, eff_mask: 1, eff_val: 1,
    }];
    assert_eq!(plan_goal(WorldState(0), 2, 2, &acts, 20), None);
}

#[test]
fn sight_cone_vertical_and_callback_occlusion() {
    let cfg = SightConfig { range: 10.0, half_fov_h: 0.8, half_fov_v: 0.3 };
    assert!(can_see(Vec3::ZERO, -Vec3::Z, &cfg, Vec3::new(0.0, 0.0, -5.0), |_, _| true));
    assert!(!can_see(Vec3::ZERO, -Vec3::Z, &cfg, Vec3::new(0.0, 5.0, -5.0), |_, _| true));
    assert!(!can_see(Vec3::ZERO, -Vec3::Z, &cfg, Vec3::new(0.0, 0.0, -5.0), |_, _| false));
    assert!(!can_see(Vec3::ZERO, -Vec3::Z, &cfg, Vec3::new(0.0, 0.0, -15.0), |_, _| true));
}

#[test]
fn sense_memory_deterministic_tie_break_and_refresh() {
    let mut mem = SenseMemory::new(0.5, 0.05);
    mem.observe(5, Vec3::X, 0.8, SenseKind::Hearing);
    mem.observe(2, Vec3::Y, 0.8, SenseKind::Sight);
    assert_eq!(mem.best().unwrap().id, 2);
    mem.update(1.0);
    assert!(mem.best().unwrap().confidence < 0.8);
    mem.observe(5, Vec3::Z, 0.95, SenseKind::Sight);
    assert_eq!(mem.best().unwrap().id, 5);
}

#[test]
fn orca_respects_static_wall_segment() {
    let pool = Pool::new(1);
    let mut sim = OrcaSim::new(3.0, 1.5);
    let obs = [OrcaObstacle { a: Vec2::new(-10.0, 2.0), b: Vec2::new(10.0, 2.0) }];
    let mut agents = vec![OrcaAgent {
        id: 0, pos: Vec2::new(0.0, 0.0), vel: Vec2::ZERO,
        pref_vel: Vec2::new(0.0, 2.0), radius: 0.4, max_speed: 2.0,
    }];
    for _ in 0..80 { sim.step(&pool, &mut agents, &obs, 0.05); }
    assert!(agents[0].pos.y <= 1.75, "agent crossed wall: {:?}", agents[0].pos);
}

#[test]
fn a_loaded_tile_can_be_built_again() {
    // A saved state brings its tiles back without the list of what is blocked.
    let tile = || crate::NavTile { tx: 0, tz: 0, bounds: aero_math::Aabb { min: Vec3::ZERO, max: Vec3::ONE }, polys: Vec::new() };
    let mut mesh = NavMesh::new(8.0, 0.5);
    mesh.tiles.push(tile());
    mesh.set_tile(tile());
    assert_eq!(mesh.tiles.len(), 1);
}

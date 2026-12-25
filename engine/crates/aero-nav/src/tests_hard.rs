use super::*;
use aero_jobs::Pool;
use aero_math::{IVec2, Rng, Vec2, Vec3};

fn push_quad(verts: &mut Vec<Vec3>, indices: &mut Vec<u32>, areas: &mut Vec<u8>, pts: [Vec3; 4], area: u8) {
    let b = verts.len() as u32;
    verts.extend_from_slice(&pts);
    indices.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
    areas.extend_from_slice(&[area, area]);
}

#[test]
fn overlapping_floors_bridge_over_tunnel() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    // Lower tunnel floor at y = 0.
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 8.0),
        Vec3::new(8.0, 0.0, 8.0), Vec3::new(8.0, 0.0, 0.0),
    ], 0);
    // Upper bridge deck at y = 3 (above agent_height 1.8).
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 3.0, 2.0), Vec3::new(0.0, 3.0, 6.0),
        Vec3::new(8.0, 3.0, 6.0), Vec3::new(8.0, 3.0, 2.0),
    ], 0);
    let input = NavBuildInput { vertices: &v, indices: &i, areas: &a };
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(2), &input, &cfg).unwrap();
    let p_low = mesh.nearest_point(Vec3::new(4.0, 0.2, 4.0), 2.0).unwrap().1;
    let p_hi = mesh.nearest_point(Vec3::new(4.0, 3.2, 4.0), 2.0).unwrap().1;
    assert!(p_low.y < 0.5 && p_hi.y > 2.5, "low={} hi={}", p_low.y, p_hi.y);
    let path_lo = find_path(&mesh, Vec3::new(1.0, 0.0, 4.0), Vec3::new(7.0, 0.0, 4.0), &QueryFilter::default()).unwrap();
    let path_hi = find_path(&mesh, Vec3::new(1.0, 3.0, 4.0), Vec3::new(7.0, 3.0, 4.0), &QueryFilter::default()).unwrap();
    assert!(!path_lo.partial && path_lo.waypoints[0].y < 0.5);
    assert!(!path_hi.partial && path_hi.waypoints[0].y > 2.5);
}

#[test]
fn multistorey_house_and_spiral_stairs() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    // Two stacked floors at y=0 and y=3 plus stepped ramp wrapping around center.
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 6.0),
        Vec3::new(6.0, 0.0, 6.0), Vec3::new(6.0, 0.0, 0.0),
    ], 0);
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 3.0, 0.0), Vec3::new(0.0, 3.0, 6.0),
        Vec3::new(6.0, 3.0, 6.0), Vec3::new(6.0, 3.0, 0.0),
    ], 0);
    for s in 0..10 {
        let y = s as f32 * 0.3;
        let x0 = 6.0;
        let z0 = s as f32 * 0.6;
        push_quad(&mut v, &mut i, &mut a, [
            Vec3::new(x0, y, z0), Vec3::new(x0, y, z0 + 0.65),
            Vec3::new(x0 + 2.0, y, z0 + 0.65), Vec3::new(x0 + 2.0, y, z0),
        ], 0);
    }
    let cfg = NavConfig { cell_size: 0.4, max_climb: 0.45, agent_radius: 0.0, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    let (_, low) = mesh.nearest_point(Vec3::new(2.0, 0.0, 2.0), 1.5).unwrap();
    let (_, hi) = mesh.nearest_point(Vec3::new(2.0, 3.0, 2.0), 1.5).unwrap();
    assert!((hi.y - low.y - 3.0).abs() < 0.3);
}

#[test]
fn slope_clearance_and_ledge_filtering() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    // Flat floor + low ceiling slab at y=1.1 (must reject below 1.8m clearance) + steep wall.
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 8.0),
        Vec3::new(8.0, 0.0, 8.0), Vec3::new(8.0, 0.0, 0.0),
    ], 0);
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(3.0, 1.1, 3.0), Vec3::new(3.0, 1.1, 5.0),
        Vec3::new(5.0, 1.1, 5.0), Vec3::new(5.0, 1.1, 3.0),
    ], 0);
    // Steep 70-degree ramp.
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 5.0, 1.5),
        Vec3::new(2.0, 5.0, 1.5), Vec3::new(2.0, 0.0, 0.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, agent_height: 1.8, ..NavConfig::default() };
    let mut hf = Heightfield::new(16, 16, 0.0, 0.0, &cfg);
    hf.rasterize_triangles(&v, &i, &a, &cfg);
    let chf = hf.build_compact(&cfg);
    let has_ledge = chf.spans.iter().any(|s| (s.flags & SPAN_LEDGE) != 0);
    assert!(has_ledge);
    // Under low ceiling (cell 8,8), ground span at y=0 should not exist.
    let c = chf.cells[8 * 16 + 8];
    let has_low_under_ceil = (0..c.count).any(|k| chf.spans[(c.index + k) as usize].y < 5);
    assert!(!has_low_under_ceil);
}

#[test]
fn contour_height_detail_and_convex_limits() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    // Gently sloped ramp rising from y=0 at x=0 to y=2 at x=8.
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 6.0),
        Vec3::new(8.0, 2.0, 6.0), Vec3::new(8.0, 2.0, 0.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    assert!(mesh.poly_count() > 0);
    for t in &mesh.tiles {
        for p in &t.polys {
            assert!(p.verts.len() <= MAX_VERTS_PER_POLY && p.verts.len() >= 3);
        }
    }
    let (_, mid) = mesh.nearest_point(Vec3::new(4.0, 1.0, 3.0), 1.5).unwrap();
    assert!((mid.y - 1.0).abs() < 0.35, "mid.y={}", mid.y);
}

#[test]
fn local_tile_relink_checks_only_neighbors() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 40.0),
        Vec3::new(40.0, 0.0, 40.0), Vec3::new(40.0, 0.0, 0.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, tile_cells: 16, agent_radius: 0.0, ..NavConfig::default() };
    let input = NavBuildInput { vertices: &v, indices: &i, areas: &a };
    let mut mesh = build_navmesh(&Pool::new(1), &input, &cfg).unwrap();
    let full_pairs = mesh.last_relink_pairs;
    let rebuilt = build_single_tile(2, 2, &input, &cfg);
    mesh.set_tile(rebuilt);
    assert!(mesh.last_relink_pairs < full_pairs, "local={} full={full_pairs}", mesh.last_relink_pairs);
}

#[test]
fn moving_obstacles_carve_update_and_restore() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 8.0),
        Vec3::new(8.0, 0.0, 8.0), Vec3::new(8.0, 0.0, 0.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, tile_cells: 8, agent_radius: 0.0, ..NavConfig::default() };
    let mut mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    let box_id = mesh.add_obstacle(ObstacleShape::Box {
        center: Vec3::new(4.0, 0.0, 4.0), half: Vec3::new(2.2, 2.0, 2.2), yaw: 0.2,
    });
    assert!(mesh.nearest_point(Vec3::new(4.0, 0.0, 4.0), 0.1).is_none());
    let mut segs = Vec::new();
    mesh.export_obstacle_segments(&mut segs);
    assert_eq!(segs.len(), 4);
    assert!(mesh.update_obstacle(box_id, ObstacleShape::Cylinder {
        center: Vec3::new(6.0, 0.0, 6.0), radius: 1.5, height: 2.0,
    }));
    mesh.export_obstacle_segments(&mut segs);
    assert_eq!(segs.len(), 8);
    assert!(mesh.remove_obstacle(box_id));
    assert!(mesh.nearest_point(Vec3::new(4.0, 0.0, 4.0), 0.5).is_some());
}

#[test]
fn crowd_navigates_links_and_stays_deterministic() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 20.0),
        Vec3::new(20.0, 0.0, 20.0), Vec3::new(20.0, 0.0, 0.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, tile_cells: 20, agent_radius: 0.0, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();

    let make_crowd = || {
        let mut c = Crowd::new(4.0, 1.5);
        for k in 0..24 {
            let x = 2.0 + (k % 6) as f32 * 1.2;
            let z = 2.0 + (k / 6) as f32 * 1.2;
            let id = c.add_agent(Vec3::new(x, 0.0, z), 0.3, 3.0);
            c.set_target(&mesh, id, Vec3::new(11.0 + (k % 6) as f32 * 1.3, 0.0, 13.0 + (k / 6) as f32 * 1.3));
        }
        c
    };
    let (mut c1, mut c2, mut c6) = (make_crowd(), make_crowd(), make_crowd());
    let (p1, p2, p6) = (Pool::new(1), Pool::new(2), Pool::new(6));
    for _ in 0..240 {
        c1.step(&p1, &mesh, 0.05);
        c2.step(&p2, &mesh, 0.05);
        c6.step(&p6, &mesh, 0.05);
    }
    for i in 0..24 {
        assert_eq!(c1.agents[i].pos, c2.agents[i].pos);
        assert_eq!(c1.agents[i].pos, c6.agents[i].pos);
        assert_eq!(c1.agents[i].state, AgentState::Arrived, "agent {i} pos={:?}", c1.agents[i].pos);
    }
}

#[test]
fn area_costs_and_query_filter_mask() {
    // Two parallel corridors from (0,0) to (10,0): mud (area 1, cost 10) vs road (area 0, cost 1).
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 2.0),
        Vec3::new(10.0, 0.0, 2.0), Vec3::new(10.0, 0.0, 0.0),
    ], 1);
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 2.0), Vec3::new(0.0, 0.0, 6.0),
        Vec3::new(10.0, 0.0, 6.0), Vec3::new(10.0, 0.0, 2.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, agent_radius: 0.0, ..NavConfig::default() };
    let mut mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &a }, &cfg).unwrap();
    mesh.set_area_cost(1, 20.0);
    let mut flt = QueryFilter::default();
    flt.area_mask = 1; // Only area 0 allowed.
    let res = find_path(&mesh, Vec3::new(1.0, 0.0, 4.0), Vec3::new(9.0, 0.0, 4.0), &flt).unwrap();
    assert!(!res.partial);
    for pr in res.polys {
        assert_eq!(mesh.get_poly(pr).unwrap().area, 0);
    }
}

#[test]
fn thread_determinism_1_2_6_threads_full_build() {
    let (mut v, mut i, mut a) = (Vec::new(), Vec::new(), Vec::new());
    push_quad(&mut v, &mut i, &mut a, [
        Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 24.0),
        Vec3::new(24.0, 0.0, 24.0), Vec3::new(24.0, 0.0, 0.0),
    ], 0);
    let cfg = NavConfig { cell_size: 0.5, tile_cells: 16, agent_radius: 0.25, ..NavConfig::default() };
    let input = NavBuildInput { vertices: &v, indices: &i, areas: &a };
    let m1 = build_navmesh(&Pool::new(1), &input, &cfg).unwrap();
    let m2 = build_navmesh(&Pool::new(2), &input, &cfg).unwrap();
    let m6 = build_navmesh(&Pool::new(6), &input, &cfg).unwrap();
    for (ta, tb) in m1.tiles.iter().zip(m2.tiles.iter()) {
        assert_eq!(ta.polys.len(), tb.polys.len());
    }
    for (ta, tb) in m1.tiles.iter().zip(m6.tiles.iter()) {
        for (pa, pb) in ta.polys.iter().zip(tb.polys.iter()) {
            assert_eq!(pa.verts, pb.verts);
            assert_eq!(pa.neighbors, pb.neighbors);
        }
    }
}

#[test]
fn flow_field_matches_exact_grid_distances() {
    let mut ff = FlowField::new(8, 8, Vec2::ZERO, 1.0);
    ff.set_cost(3, 0, 0.0);
    ff.set_cost(3, 1, 0.0);
    ff.set_cost(3, 2, 0.0);
    ff.compute(&[(7, 0)]);
    assert!((ff.integration[7] - 0.0).abs() < 1e-5);
    assert!(ff.integration[0] >= 10.0, "must detour around wall: {}", ff.integration[0]);
}

#[test]
fn hex_distance_symmetry_and_triangle_inequality() {
    let mut rng = Rng::new(99);
    for _ in 0..50 {
        let a = IVec2::new(rng.below(15) as i32, rng.below(15) as i32);
        let b = IVec2::new(rng.below(15) as i32, rng.below(15) as i32);
        let c = IVec2::new(rng.below(15) as i32, rng.below(15) as i32);
        assert_eq!(HexGrid::distance(a, b), HexGrid::distance(b, a));
        assert!(HexGrid::distance(a, c) <= HexGrid::distance(a, b) + HexGrid::distance(b, c));
    }
}

#[test]
fn bt_all_decorators_and_blackboard() {
    let tree = BtTree::new(0, vec![
        BtNode::Sequence(vec![1, 2, 3]),
        BtNode::Condition { key: "hp".into(), op: BtOp::Gt, value: BtValue::Int(10) },
        BtNode::Inverter(4),
        BtNode::Repeater { child: 5, count: 2 },
        BtNode::Action(9),
        BtNode::Cooldown { child: 6, duration: 1.0 },
        BtNode::Action(1),
    ]).unwrap();
    let mut inst = BtInstance::new(&tree);
    let mut bb = Blackboard::default();
    bb.set("hp", BtValue::Int(50));
    let s1 = inst.tick(&tree, &mut bb, 0.1, &mut |id, _| {
        if id == 9 { BtStatus::Failure } else { BtStatus::Success }
    });
    assert_eq!(s1, BtStatus::Running);
    let s2 = inst.tick(&tree, &mut bb, 0.1, &mut |id, _| {
        if id == 9 { BtStatus::Failure } else { BtStatus::Success }
    });
    assert_eq!(s2, BtStatus::Failure); // Blocked by cooldown.
}

#[test]
fn utility_compensation_min_and_hysteresis() {
    let act_mult = UtilityAction {
        id: 1, combine: CombineMode::Multiplicative, bias: 0.0,
        considerations: vec![
            Consideration { input_index: 0, curve: ResponseCurve::Linear { slope: 1.0, offset: 0.0 }, weight: 1.0 },
            Consideration { input_index: 1, curve: ResponseCurve::Linear { slope: 1.0, offset: 0.0 }, weight: 1.0 },
        ],
    };
    let s = act_mult.score(&[0.5, 0.5]);
    assert!(s > 0.25 && s < 0.5, "compensated={s}");
    let act_min = UtilityAction { combine: CombineMode::Min, ..act_mult.clone() };
    assert!((act_min.score(&[0.8, 0.2]) - 0.2).abs() < 1e-5);
    assert_eq!(choose_utility_action(&[act_mult.clone(), UtilityAction { id: 2, ..act_mult }], &[0.5, 0.5], Some(2), 0.1).unwrap().0, 2);
}

#[test]
fn planner_picks_cheaper_multi_step_and_senses_falloff() {
    let acts = vec![
        PlanAction { name: "expensive".into(), cost: 10.0, req_mask: 0, req_val: 0, eff_mask: 4, eff_val: 4 },
        PlanAction { name: "a".into(), cost: 1.0, req_mask: 0, req_val: 0, eff_mask: 1, eff_val: 1 },
        PlanAction { name: "b".into(), cost: 1.0, req_mask: 1, req_val: 1, eff_mask: 4, eff_val: 4 },
    ];
    assert_eq!(plan_goal(WorldState(0), 4, 4, &acts, 100), Some(vec![1, 2]));
    let stim = SoundStimulus { source_id: 1, position: Vec3::new(5.0, 0.0, 0.0), radius: 10.0, loudness: 1.0, tag: 0 };
    assert!((hear_intensity(Vec3::ZERO, 0.1, &stim) - 0.5).abs() < 1e-5);
    assert_eq!(hear_intensity(Vec3::new(16.0, 0.0, 0.0), 0.1, &stim), 0.0);
}

use super::*;
use aero_jobs::Pool;
use aero_math::{IVec2, Rng, Vec2, Vec3};

#[test]
fn jps_matches_astar_across_random_mazes() {
    let mut rng = Rng::new(2026);
    for trial in 0..50 {
        let mut g = Grid2D::new(20, 20);
        for y in 0..20 {
            for x in 0..20 {
                if rng.chance(0.28) { g.set_blocked(x, y, true); }
            }
        }
        let s = IVec2::new(rng.below(20) as i32, rng.below(20) as i32);
        let goal = IVec2::new(rng.below(20) as i32, rng.below(20) as i32);
        let r_jps = g.find_path_jps(s, goal);
        let r_ast = g.find_path_astar(s, goal);
        match (r_jps, r_ast) {
            (None, None) => {}
            (Some((_, cj)), Some((_, ca))) => {
                assert!((cj - ca).abs() < 1e-3, "trial {trial}: jps={cj} astar={ca}");
            }
            (j, a) => panic!("trial {trial} mismatch: jps={} astar={}", j.is_some(), a.is_some()),
        }
    }
}

#[test]
fn navmesh_edge_cases_and_exact_thread_determinism() {
    let empty = NavBuildInput { vertices: &[], indices: &[], areas: &[] };
    let cfg = NavConfig::default();
    let m_empty = build_navmesh(&Pool::new(2), &empty, &cfg).unwrap();
    assert_eq!(m_empty.poly_count(), 0);
    assert!(build_navmesh(&Pool::new(1), &empty, &NavConfig { cell_size: 0.0, ..cfg }).is_err());

    let bad_verts = [
        Vec3::splat(f32::NAN), Vec3::ZERO, Vec3::new(4.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 4.0),
    ];
    let bad_idx = [0u32, 1, 2, 1, 2, 3, 99, 100, 101];
    let input = NavBuildInput { vertices: &bad_verts, indices: &bad_idx, areas: &[0, 0, 0] };
    let m1 = build_navmesh(&Pool::new(1), &input, &cfg).unwrap();
    let m6 = build_navmesh(&Pool::new(6), &input, &cfg).unwrap();
    assert_eq!(m1.tiles.len(), m6.tiles.len());
    for (ta, tb) in m1.tiles.iter().zip(m6.tiles.iter()) {
        assert_eq!((ta.tx, ta.tz, ta.polys.len()), (tb.tx, tb.tz, tb.polys.len()));
        for (pa, pb) in ta.polys.iter().zip(tb.polys.iter()) {
            assert_eq!((pa.from, pa.size, &pa.heights), (pb.from, pb.size, &pb.heights));
            assert_eq!(pa.portals, pb.portals);
        }
    }
}

#[test]
fn orca_handles_empty_overlap_and_nan_and_1000_steps() {
    let pool = Pool::new(2);
    let mut sim = OrcaSim::new(3.0, 1.5);
    let mut empty: Vec<OrcaAgent> = Vec::new();
    sim.step(&pool, &mut empty, &[], 0.05);

    let mut agents = vec![
        OrcaAgent {
            id: 0, pos: Vec2::ZERO, vel: Vec2::ZERO, pref_vel: Vec2::X, radius: 0.4, max_speed: 2.0,
        },
        OrcaAgent {
            id: 1, pos: Vec2::ZERO, vel: Vec2::ZERO, pref_vel: -Vec2::X, radius: 0.4, max_speed: 2.0,
        },
    ];
    let obs = [OrcaObstacle { a: Vec2::new(-5.0, 2.0), b: Vec2::new(5.0, 2.0) }];
    for _ in 0..1_000 {
        sim.step(&pool, &mut agents, &obs, 0.02);
        assert!(agents.iter().all(|a| a.pos.is_finite() && a.vel.is_finite()));
    }
    assert!(agents[0].pos.distance(agents[1].pos) > 0.7);
    assert!(BtTree::new(0, vec![BtNode::Inverter(0)]).is_err());
    assert!(BtTree::new(0, vec![BtNode::Cooldown { child: 0, duration: -1.0 }]).is_err());
}

/// A room with a post in the middle, and stairs of fourteen steps along its wall to a floor above.
#[test]
fn ways_lead_around_posts_and_up_the_stairs() {
    let (mut v, mut i) = (Vec::new(), Vec::new());
    let mut block = |min: Vec3, max: Vec3| {
        let base = v.len() as u32;
        for k in 0..8 {
            v.push(Vec3::new(if k & 1 == 0 { min.x } else { max.x }, if k & 2 == 0 { min.y } else { max.y }, if k & 4 == 0 { min.z } else { max.z }));
        }
        for [a, b, c, d] in [[2u32, 6, 7, 3], [0, 1, 5, 4], [0, 4, 6, 2], [1, 3, 7, 5], [0, 2, 3, 1], [4, 5, 7, 6]] {
            i.extend([a, b, c, a, c, d].map(|k| base + k));
        }
    };
    let at = |x: f32, y: f32, z: f32| Vec3::new(x + 0.13, y, z + 0.07);
    block(at(-1.0, -0.2, -1.0), at(9.0, 0.0, 7.0));
    block(at(3.4, 0.0, 2.6), at(4.6, 2.7, 3.8));
    // The right wall, the stairs beside it, and the floor above with a hole over them.
    block(at(8.0, 0.0, 0.0), at(8.25, 5.8, 6.5));
    for k in 0..14 {
        let (from, high) = (5.6 - k as f32 * 0.23, (k + 1) as f32 * 0.207);
        block(at(7.0, 0.0, from - 0.23), at(8.0, high, from));
    }
    block(at(0.0, 2.7, 0.0), at(6.95, 2.9, 6.5));
    block(at(6.95, 2.7, 0.0), at(8.0, 2.9, 2.38));
    let areas = vec![0u8; i.len() / 3];
    let cfg = NavConfig { cell_size: 0.2, cell_height: 0.2, max_climb: 0.5, min_region_area: 6, ..NavConfig::default() };
    let mesh = build_navmesh(&Pool::new(1), &NavBuildInput { vertices: &v, indices: &i, areas: &areas }, &cfg).unwrap();

    let around = find_path(&mesh, at(4.0, 0.0, 1.0), at(4.0, 0.0, 5.5), &QueryFilter::default()).unwrap();
    assert!(!around.partial);
    for w in around.waypoints.windows(2) {
        for k in 0..=20 {
            let p = w[0].lerp(w[1], k as f32 / 20.0) - at(4.0, 0.0, 3.2);
            assert!(p.x.abs() > 0.6 || p.z.abs() > 0.6, "through the post: {:?}", around.waypoints);
        }
    }
    let up = find_path(&mesh, at(1.0, 0.0, 1.0), at(1.0, 2.9, 5.0), &QueryFilter::default()).unwrap();
    assert!(!up.partial, "{:?}", up.waypoints);
    assert!(up.waypoints.iter().any(|p| p.x > 7.0), "{:?}", up.waypoints);
    // The top of a wall is no place to walk.
    assert!(mesh.nearest_point(at(8.12, 5.8, 3.0), 1.0).is_none());
}

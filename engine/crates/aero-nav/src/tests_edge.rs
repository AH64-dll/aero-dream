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
            assert_eq!(pa.verts, pb.verts);
            assert_eq!(pa.neighbors, pb.neighbors);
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

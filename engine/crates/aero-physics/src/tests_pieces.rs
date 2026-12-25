use crate::*;
use aero_math::Vec3;

fn wall(kind: PatternKind) -> Pattern {
    Pattern::new(Cut { kind, half: Vec3::new(3.0, 1.5, 0.15), size: 0.4, seed: 5 })
}

#[test]
fn pieces_fill_the_whole_and_hang_together() {
    for kind in [PatternKind::Stone, PatternKind::Brick, PatternKind::Wood, PatternKind::Glass] {
        let start = std::time::Instant::now();
        let p = wall(kind);
        let volume: f32 = p.cells.iter().map(|c| c.volume).sum();
        println!("{kind:?}: {} cells, {} bonds, {} triangles, {:.2} ms", p.cells.len(), p.bonds.len(), p.mesh.triangles.len(), start.elapsed().as_secs_f32() * 1e3);
        assert!((volume - 5.4).abs() < 0.01, "{kind:?} {volume}");
        let all: Vec<u32> = (0..p.cells.len() as u32).collect();
        assert_eq!(p.islands(&all, &vec![1.0; p.bonds.len()]).len(), 1, "{kind:?}");
        for b in &p.bonds {
            assert!(b.normal.dot(p.cells[b.b as usize].at - p.cells[b.a as usize].at) > 0.0, "{kind:?}");
        }
        for t in &p.mesh.triangles {
            let [a, b, c] = t.map(|i| p.mesh.positions[i as usize]);
            assert!((b - a).cross(c - a).dot(p.mesh.normals[t[0] as usize]) > -1e-6);
        }
    }
}

/// Runs the solver until nothing more happens. Gives how many cells still stand.
fn settle(p: &Pattern, held: &[bool], health: &mut [f32], strength: f32) -> (usize, usize) {
    let mut stands = vec![true; p.cells.len()];
    let load: Vec<Vec3> = p.cells.iter().map(|c| Vec3::new(0.0, -c.volume * 2400.0 * 9.81, 0.0)).collect();
    let mut stress = Stress::default();
    for step in 0..2000 {
        for bond in stress.step(p, &stands, held, health, &load, strength, 16) {
            health[bond as usize] = 0.0;
        }
        let list: Vec<u32> = (0..p.cells.len() as u32).filter(|i| stands[*i as usize]).collect();
        for island in p.islands(&list, health) {
            if !island.iter().any(|c| held[*c as usize]) {
                island.iter().for_each(|c| stands[*c as usize] = false);
            }
        }
        if stress.is_calm {
            return (stands.iter().filter(|s| **s).count(), step);
        }
    }
    panic!("it never settles");
}

#[test]
fn walls_stand_and_what_sticks_out_too_far_falls() {
    let p = wall(PatternKind::Stone);
    let held: Vec<bool> = p.cells.iter().map(|c| c.at.y - c.half.y < -1.45).collect();
    let mut health = vec![1.0; p.bonds.len()];
    let start = std::time::Instant::now();
    let (stands, steps) = settle(&p, &held, &mut health, 1e6);
    println!("whole wall: {stands} stand after {steps} steps, {:.2} ms", start.elapsed().as_secs_f32() * 1e3);
    assert_eq!(stands, p.cells.len());
    // By hand: 10 tonnes on one end of 0.6 m, 2.7 m from their middle, make about 15 MPa there.
    // A gap over the whole width but for one end leaves nearly all of its weight on that end.
    let mut health = vec![1.0; p.bonds.len()];
    for (h, b) in health.iter_mut().zip(&p.bonds) {
        if (p.cells[b.a as usize].at.y + 0.8) * (p.cells[b.b as usize].at.y + 0.8) < 0.0 && b.at.x > -2.4 {
            *h = 0.0;
        }
    }
    let mut weak = health.clone();
    let (strong, _) = settle(&p, &held, &mut health, 3e7);
    let (weak, _) = settle(&p, &held, &mut weak, 1e7);
    println!("undercut: strong {strong}, weak {weak} of {}", p.cells.len());
    assert_eq!(strong, p.cells.len());
    assert!(weak < p.cells.len() / 2, "{weak}");
}

/// Every loose piece has to come to rest on the floor.
#[test]
fn no_piece_falls_through_the_floor() {
    let pool = aero_jobs::Pool::new(4);
    for kind in [PatternKind::Stone, PatternKind::Brick, PatternKind::Wood, PatternKind::Glass] {
        let p = wall(kind);
        let mut w = World::new(WorldSettings::default());
        let floor = w.add_shape(Shape::cuboid(Vec3::new(40.0, 0.5, 40.0)).unwrap());
        w.add_body(BodyDesc::static_body(floor, Vec3::new(0.0, -0.5, 0.0))).unwrap();
        let ids: Vec<BodyId> = p.cells.iter().enumerate().map(|(i, c)| {
            let shape = w.add_shape(c.shape.clone());
            w.add_body(BodyDesc::dynamic(shape, Vec3::new((i % 16) as f32 * 1.5 - 12.0, 1.0, (i / 16) as f32 * 1.5 - 12.0))).unwrap()
        }).collect();
        for _ in 0..400 {
            w.step(&pool, 1.0 / 60.0);
        }
        let low: Vec<usize> = (0..ids.len()).filter(|i| w.position(ids[*i]).unwrap().y < 0.0).collect();
        let awake = ids.iter().filter(|i| w.is_asleep(**i) == Some(false)).count();
        println!("{kind:?}: {} of {} fell through, {awake} never rest", low.len(), ids.len());
        assert!(low.is_empty() && awake == 0, "{kind:?}");
    }
}

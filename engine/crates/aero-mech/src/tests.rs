//! Integration tests verifying `aero-mech` against every world-bridge contract.

use crate::{Mechanics, MeshData, MeshSource};
use aero_jobs::Pool;
use aero_math::{Aabb, Quat, Vec3};
use aero_script::abi::RayAsk;
use aero_script::components::engine_schemas;
use aero_world::{Entity, Value, World};

struct TestMeshes {
    verts: Vec<Vec3>,
    tris: Vec<[u32; 3]>,
    bounds: Aabb,
}

impl TestMeshes {
    fn prism() -> Self {
        let verts = vec![
            Vec3::new(-1.0, -0.5, -2.0), Vec3::new(1.0, -0.5, -2.0),
            Vec3::new(1.0, -0.5, 2.0), Vec3::new(-1.0, -0.5, 2.0),
            Vec3::new(-1.0, 0.5, -2.0), Vec3::new(1.0, 0.5, -2.0),
            Vec3::new(1.0, 0.5, 2.0), Vec3::new(-1.0, 0.5, 2.0),
        ];
        let tris = vec![
            [0, 2, 1], [0, 3, 2], [4, 5, 6], [4, 6, 7],
            [0, 1, 5], [0, 5, 4], [2, 3, 7], [2, 7, 6],
            [0, 4, 7], [0, 7, 3], [1, 2, 6], [1, 6, 5],
        ];
        let bounds = Aabb { min: Vec3::new(-1.0, -0.5, -2.0), max: Vec3::new(1.0, 0.5, 2.0) };
        Self { verts, tris, bounds }
    }
}

impl MeshSource for TestMeshes {
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>> {
        if name == "prism.glb" {
            Some(MeshData { bounds: self.bounds, vertices: &self.verts, indices: &self.tris })
        } else {
            None
        }
    }
}

fn new_world() -> World {
    let mut w = World::new();
    for s in engine_schemas() {
        w.define(s).unwrap();
    }
    w
}

fn add_place_body(w: &mut World, pos: Vec3, kind: u32, shape: u32, half: Vec3) -> Entity {
    let e = w.spawn(None);
    let pt = w.table_number("place").unwrap();
    let bt = w.table_number("body").unwrap();
    w.add(e, pt).unwrap();
    w.add(e, bt).unwrap();
    w.set(e, "place", "position", &Value::Vec3(pos)).unwrap();
    w.set(e, "body", "kind", &Value::U32(kind)).unwrap();
    w.set(e, "body", "shape", &Value::U32(shape)).unwrap();
    w.set(e, "body", "half", &Value::Vec3(half)).unwrap();
    e
}

fn get_pos(w: &World, e: Entity) -> Vec3 {
    match w.get(e, "place", "position").unwrap() {
        Value::Vec3(v) => v,
        _ => panic!("expected Vec3"),
    }
}

fn get_vel(w: &World, e: Entity) -> Vec3 {
    match w.get(e, "body", "velocity").unwrap() {
        Value::Vec3(v) => v,
        _ => panic!("expected Vec3"),
    }
}

#[test]
fn add_update_remove_and_writeback_not_script_edit() {
    let pool = Pool::new(2);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let floor = add_place_body(&mut w, Vec3::new(0.0, -0.5, 0.0), 0, 1, Vec3::new(10.0, 0.5, 10.0));
    let bx = add_place_body(&mut w, Vec3::new(0.0, 3.0, 0.0), 2, 1, Vec3::splat(0.5));
    let dt = 1.0 / 60.0;

    for _ in 0..30 {
        m.step(&mut w, &pool, dt);
    }
    let y_fall = get_pos(&w, bx).y;
    assert!(y_fall < 2.0, "box did not fall: {y_fall}");

    // Script overrides position and velocity; physics must obey both immediately.
    w.set(bx, "place", "position", &Value::Vec3(Vec3::new(2.0, 5.0, 0.0))).unwrap();
    w.set(bx, "body", "velocity", &Value::Vec3(Vec3::new(3.0, 0.0, 0.0))).unwrap();
    m.step(&mut w, &pool, dt);
    let p1 = get_pos(&w, bx);
    let v1 = get_vel(&w, bx);
    assert!(p1.x > 2.04 && p1.y > 4.9, "script pos/vel ignored: {p1:?}");
    assert!(v1.x > 2.8, "script velocity lost: {v1:?}");

    // Let box settle and verify writeback never keeps waking it or re-triggering sync.
    w.set(bx, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.5, 0.0))).unwrap();
    w.set(bx, "body", "velocity", &Value::Vec3(Vec3::ZERO)).unwrap();
    for _ in 0..120 {
        m.step(&mut w, &pool, dt);
    }
    let pt = w.table_number("place").unwrap();
    let bt = w.table_number("body").unwrap();
    let pv = w.tables()[pt].version;
    let bv = w.tables()[bt].version;
    for _ in 0..20 {
        m.step(&mut w, &pool, dt);
    }
    assert_eq!(w.tables()[pt].version, pv, "resting writeback dirtied place table");
    assert_eq!(w.tables()[bt].version, bv, "resting writeback dirtied body table");

    // Removing the entity removes its physics body so rays no longer hit it.
    let ask = RayAsk {
        from: Vec3::new(0.0, 4.0, 0.0), direction: -Vec3::Y, reach: 10.0, ignore: Entity::NONE,
    };
    let h1 = m.ray(&ask).unwrap();
    assert_eq!(h1.entity, bx);
    let bt_num = w.table_number("body").unwrap();
    w.remove(bx, bt_num);
    m.step(&mut w, &pool, dt);
    let h2 = m.ray(&ask).unwrap();
    assert_eq!(h2.entity, floor);
}

#[test]
fn ray_without_world_and_ignore_entity() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let a = add_place_body(&mut w, Vec3::new(0.0, 0.0, 0.0), 0, 2, Vec3::new(0.5, 0.0, 0.0));
    let b = add_place_body(&mut w, Vec3::new(0.0, 0.0, -5.0), 0, 2, Vec3::new(0.5, 0.0, 0.0));
    m.step(&mut w, &pool, 1.0 / 60.0);

    let ask_a = RayAsk {
        from: Vec3::new(0.0, 0.0, 5.0), direction: -Vec3::Z, reach: 20.0, ignore: Entity::NONE,
    };
    let ha = m.ray(&ask_a).unwrap();
    assert_eq!(ha.entity, a);
    assert!((ha.distance - 4.5).abs() < 0.02);

    let ask_b = RayAsk { ignore: a, ..ask_a };
    let hb = m.ray(&ask_b).unwrap();
    assert_eq!(hb.entity, b);
    assert!((hb.distance - 9.5).abs() < 0.02);

    // Non-finite or negative reach rays safely return None.
    let bad = RayAsk {
        from: Vec3::new(f32::NAN, 0.0, 0.0),
        direction: -Vec3::Z,
        reach: 5.0,
        ignore: Entity::NONE,
    };
    assert!(m.ray(&bad).is_none());
    let neg = RayAsk { reach: -1.0, ..ask_a };
    assert!(m.ray(&neg).is_none());
}

#[test]
fn a_moved_body_on_a_parent_keeps_its_own_place_when_the_parent_jumps() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let parent = w.spawn(Some("train"));
    w.add(parent, w.table_number("place").unwrap()).unwrap();
    w.set(parent, "place", "position", &Value::Vec3(Vec3::new(-40.0, -109.0, -780.0))).unwrap();
    let own = Vec3::new(1.0, 2.0, 0.0);
    let car = add_place_body(&mut w, own, 1, 1, Vec3::ZERO);
    w.set(car, "place", "parent", &Value::Entity(parent)).unwrap();
    for _ in 0..5 {
        m.step(&mut w, &pool, 1.0 / 60.0);
    }
    for x in [0.0, 0.1, 300.0, 300.2] {
        w.set(parent, "place", "position", &Value::Vec3(Vec3::new(x, 5.0, 0.0))).unwrap();
        for _ in 0..3 {
            m.step(&mut w, &pool, 1.0 / 60.0);
            assert_eq!(get_pos(&w, car), own, "the parent went to {x}");
        }
        let hit = m.ray(&RayAsk { from: Vec3::new(x + 1.0, 20.0, 0.0), direction: -Vec3::Y, reach: 30.0, ignore: Entity::NONE });
        assert_eq!(hit.map(|h| h.entity), Some(car), "its body is with it at {x}");
    }
}

#[test]
fn parent_detach_for_dynamic_and_scale_applies_to_shapes() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let pt = w.table_number("place").unwrap();
    let parent = w.spawn(Some("parent"));
    w.add(parent, pt).unwrap();
    w.set(parent, "place", "position", &Value::Vec3(Vec3::new(10.0, 2.0, 0.0))).unwrap();
    w.set(parent, "place", "scale", &Value::Vec3(Vec3::new(2.0, 2.0, 2.0))).unwrap();

    // Dynamic body attached to a scaled parent detaches to world space and inherits world scale.
    let child = add_place_body(&mut w, Vec3::new(1.0, 0.0, 0.0), 2, 1, Vec3::ZERO);
    w.set(child, "place", "parent", &Value::Entity(parent)).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    let p_after = get_pos(&w, child);
    assert!((p_after.x - 12.0).abs() < 0.05, "expected world x=12, got {}", p_after.x);
    let par = match w.get(child, "place", "parent").unwrap() {
        Value::Entity(e) => e,
        _ => panic!(),
    };
    assert!(par.is_none(), "dynamic body failed to detach from parent");
    // Ray along X hits the scaled box (half.x = 0.5 * 2 = 1.0) at x ~ 13.0.
    let h = m.ray(&RayAsk {
        from: Vec3::new(15.0, p_after.y, 0.0), direction: -Vec3::X, reach: 10.0, ignore: Entity::NONE,
    }).unwrap();
    assert_eq!(h.entity, child);
    assert!((h.distance - 2.0).abs() < 0.1, "scale not applied: dist={}", h.distance);

    // Static child follows moving parent without dynamic detachment.
    let kin_child = add_place_body(&mut w, Vec3::new(0.0, 1.0, 0.0), 0, 1, Vec3::splat(0.5));
    w.set(kin_child, "place", "parent", &Value::Entity(parent)).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    w.set(parent, "place", "position", &Value::Vec3(Vec3::new(14.0, 2.0, 0.0))).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);
    let hk = m.ray(&RayAsk {
        from: Vec3::new(14.0, 10.0, 0.0), direction: -Vec3::Y, reach: 20.0, ignore: Entity::NONE,
    }).unwrap();
    assert_eq!(hk.entity, kin_child, "static child did not follow moved parent");
}

#[test]
fn mesh_source_for_shapes_0_5_6_and_unit_box_fallback() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::with_meshes(Box::new(TestMeshes::prism()));
    let mt = w.table_number("model").unwrap();

    let add_mesh = |w: &mut World, pos: Vec3, kind: u32, shape: u32, name: &str| -> Entity {
        let e = add_place_body(w, pos, kind, shape, Vec3::ZERO);
        w.add(e, mt).unwrap();
        let tid = w.texts.put(name);
        w.set(e, "model", "shape", &Value::Text(tid)).unwrap();
        e
    };

    let b0 = add_mesh(&mut w, Vec3::new(0.0, 0.0, 0.0), 0, 0, "prism.glb");
    let h5 = add_mesh(&mut w, Vec3::new(5.0, 0.0, 0.0), 0, 5, "prism.glb");
    let t6 = add_mesh(&mut w, Vec3::new(10.0, 0.0, 0.0), 0, 6, "prism.glb");
    let d6 = add_mesh(&mut w, Vec3::new(15.0, 0.0, 0.0), 2, 6, "prism.glb");
    let miss = add_mesh(&mut w, Vec3::new(20.0, 0.0, 0.0), 0, 6, "missing.glb");
    w.set(d6, "body", "gravity", &Value::F32(0.0)).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);

    // All three prism entities extend to z = +2.0, while missing.glb falls back to unit box (z = +0.5).
    for (e, x) in [(b0, 0.0), (h5, 5.0), (t6, 10.0), (d6, 15.0)] {
        let hit = m.ray(&RayAsk {
            from: Vec3::new(x, 0.0, 5.0), direction: -Vec3::Z, reach: 10.0, ignore: Entity::NONE,
        }).unwrap();
        assert_eq!(hit.entity, e);
        assert!((hit.distance - 3.0).abs() < 0.05, "prism depth mismatch at x={x}: {}", hit.distance);
    }
    let hm = m.ray(&RayAsk {
        from: Vec3::new(20.0, 0.0, 5.0), direction: -Vec3::Z, reach: 10.0, ignore: Entity::NONE,
    }).unwrap();
    assert_eq!(hm.entity, miss);
    assert!((hm.distance - 4.5).abs() < 0.05, "unit box fallback mismatch: {}", hm.distance);
}

#[test]
fn walker_moves_and_rides_moving_platform() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let plat = add_place_body(&mut w, Vec3::new(0.0, -0.5, 0.0), 1, 1, Vec3::new(4.0, 0.5, 4.0));
    let wt = w.table_number("walker").unwrap();
    let pt = w.table_number("place").unwrap();
    let walker = w.spawn(Some("hero"));
    w.add(walker, pt).unwrap();
    w.add(walker, wt).unwrap();
    w.set(walker, "place", "position", &Value::Vec3(Vec3::new(0.0, 0.92, 0.0))).unwrap();

    let dt = 1.0 / 60.0;
    for _ in 0..10 { m.step(&mut w, &pool, dt); }
    let grounded = match w.get(walker, "walker", "grounded").unwrap() {
        Value::U32(v) => v,
        _ => panic!(),
    };
    assert_eq!(grounded, 1, "walker did not ground on platform");

    // Move kinematic platform smoothly along +X by 0.05 m per tick for 20 ticks (+1.0 m).
    let x0 = get_pos(&w, walker).x;
    for i in 1..=20 {
        w.set(plat, "place", "position", &Value::Vec3(Vec3::new(i as f32 * 0.05, -0.5, 0.0))).unwrap();
        m.step(&mut w, &pool, dt);
    }
    let x1 = get_pos(&w, walker).x;
    assert!((x1 - x0 - 1.0).abs() < 0.12, "walker was not carried by platform: {x0} -> {x1}");

    // Stop moving platform; platform must stay stopped instead of drifting forward.
    for _ in 0..20 { m.step(&mut w, &pool, dt); }
    let x2 = get_pos(&w, walker).x;
    assert!((x2 - x1).abs() < 0.05, "stopped platform kept sliding: {x1} -> {x2}");

    // Jump clears wo.jump back to 0 and raises walker.
    w.set(walker, "walker", "jump", &Value::F32(6.0)).unwrap();
    m.step(&mut w, &pool, dt);
    let j_after = match w.get(walker, "walker", "jump").unwrap() {
        Value::F32(v) => v,
        _ => panic!(),
    };
    assert_eq!(j_after, 0.0, "jump was not cleared");
    assert!(get_pos(&w, walker).y > 0.95, "walker did not jump");
}

#[test]
fn events_hit_enter_leave_and_sky_gravity_and_body_gravity_scale() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let st = w.table_number("sky").unwrap();
    let sky = w.spawn(Some("sky"));
    w.add(sky, st).unwrap();
    w.set(sky, "sky", "gravity", &Value::F32(20.0)).unwrap();

    let _floor = add_place_body(&mut w, Vec3::new(0.0, -0.5, 0.0), 0, 1, Vec3::new(10.0, 0.5, 10.0));
    let sens = add_place_body(&mut w, Vec3::new(0.0, 1.5, 0.0), 0, 1, Vec3::new(2.0, 0.4, 2.0));
    w.set(sens, "body", "sensor", &Value::U32(1)).unwrap();
    let ball = add_place_body(&mut w, Vec3::new(0.0, 4.0, 0.0), 2, 2, Vec3::new(0.3, 0.0, 0.0));
    let floater = add_place_body(&mut w, Vec3::new(3.0, 4.0, 0.0), 2, 2, Vec3::new(0.3, 0.0, 0.0));
    w.set(floater, "body", "gravity", &Value::F32(0.0)).unwrap();

    let (mut saw_hit, mut saw_enter, mut saw_leave) = (false, false, false);
    for _ in 0..90 {
        m.step(&mut w, &pool, 1.0 / 60.0);
        for ev in w.events.now() {
            let name = w.texts.get(ev.kind);
            if name == "hit" && (ev.source == ball || ev.target == ball) && ev.value > 0.5 {
                saw_hit = true;
            }
            if name == "enter" && ev.source == sens && ev.target == ball {
                saw_enter = true;
            }
            if name == "leave" && ev.source == sens && ev.target == ball {
                saw_leave = true;
            }
        }
    }
    assert!(saw_hit, "missing hit event");
    assert!(saw_enter && saw_leave, "missing sensor enter/leave: {saw_enter}/{saw_leave}");
    assert!((get_pos(&w, floater).y - 4.0).abs() < 0.02, "gravity scale 0 ignored");

    // Flip Body.gravity to 1.0 on floater and verify it starts falling under Sky.gravity = 20.
    w.set(floater, "body", "gravity", &Value::F32(1.0)).unwrap();
    for _ in 0..30 { m.step(&mut w, &pool, 1.0 / 60.0); }
    assert!(get_pos(&w, floater).y < 2.0, "gravity scale update ignored: {}", get_pos(&w, floater).y);
}

#[test]
fn save_load_and_500_ticks_exact_world_hash() {
    let pool = Pool::new(2);
    let mut w1 = new_world();
    let mut m1 = Mechanics::new();
    let _floor = add_place_body(&mut w1, Vec3::new(0.0, -0.5, 0.0), 0, 1, Vec3::new(20.0, 0.5, 20.0));
    let plat = add_place_body(&mut w1, Vec3::new(0.0, 0.25, -4.0), 1, 1, Vec3::new(2.0, 0.25, 2.0));
    for i in 0..12 {
        let bx = add_place_body(
            &mut w1,
            Vec3::new((i % 3) as f32 * 0.9 - 0.9, 1.0 + (i / 3) as f32 * 1.1, 0.0),
            2, 1, Vec3::splat(0.4),
        );
        w1.set(bx, "place", "rotation", &Value::Quat(Quat::from_euler(0.1, i as f32 * 0.2, 0.0))).unwrap();
    }
    let wt = w1.table_number("walker").unwrap();
    let pt = w1.table_number("place").unwrap();
    let hero = w1.spawn(Some("hero"));
    w1.add(hero, pt).unwrap();
    w1.add(hero, wt).unwrap();
    w1.set(hero, "place", "position", &Value::Vec3(Vec3::new(0.0, 1.42, -4.0))).unwrap();

    let dt = 1.0 / 60.0;
    for t in 0..40 {
        w1.set(plat, "place", "position", &Value::Vec3(Vec3::new(t as f32 * 0.02, 0.25, -4.0))).unwrap();
        m1.step(&mut w1, &pool, dt);
    }

    let w_bytes = w1.save();
    let m_bytes = m1.save();
    let mut w2 = World::load(&w_bytes).unwrap();
    let mut m2 = Mechanics::new();
    m2.load(&w2, &m_bytes).unwrap();
    assert_eq!(w1.hash(), w2.hash(), "World::hash mismatch immediately after load");
    if m1.phys.hash() != m2.phys.hash() {
        for (i, s) in m1.body_slots.iter().enumerate() {
            if !s.active { continue; }
            let id = s.body_id;
            let r1 = m1.phys.rotation(id).unwrap();
            let r2 = m2.phys.rotation(id).unwrap();
            let p1 = m1.phys.position(id).unwrap();
            let p2 = m2.phys.position(id).unwrap();
            if r1 != r2 || p1 != p2 {
                eprintln!(
                    "slot {i}: p_eq={} r1=({:#x},{:#x},{:#x},{:#x}) r2=({:#x},{:#x},{:#x},{:#x})",
                    p1 == p2,
                    r1.x.to_bits(), r1.y.to_bits(), r1.z.to_bits(), r1.w.to_bits(),
                    r2.x.to_bits(), r2.y.to_bits(), r2.z.to_bits(), r2.w.to_bits(),
                );
                break;
            }
        }
        panic!("phys.hash mismatch after load: {:#x} vs {:#x}", m1.phys.hash(), m2.phys.hash());
    }
    // Corrupt bytes must fail cleanly without touching m2.
    let mut bad = m_bytes.clone();
    bad[15] ^= 0x5A;
    assert!(m2.load(&w2, &bad).is_err());

    for t in 40..540 {
        let px = aero_math::sin(t as f32 * 0.05) * 2.0;
        w1.set(plat, "place", "position", &Value::Vec3(Vec3::new(px, 0.25, -4.0))).unwrap();
        w2.set(plat, "place", "position", &Value::Vec3(Vec3::new(px, 0.25, -4.0))).unwrap();
        m1.step(&mut w1, &pool, dt);
        m2.step(&mut w2, &pool, dt);
        if w1.hash() != w2.hash() {
            panic!(
                "diverged at tick {t}: phys_eq={} w1={:#x} w2={:#x} p1={:?} p2={:?} h1={:?} h2={:?}",
                m1.phys.hash() == m2.phys.hash(),
                w1.hash(), w2.hash(),
                get_pos(&w1, plat), get_pos(&w2, plat),
                get_pos(&w1, hero), get_pos(&w2, hero),
            );
        }
    }
    assert_eq!(w1.hash(), w2.hash(), "World::hash diverged after save/load + 500 ticks");
}

#[test]
fn hostile_nan_inf_inputs_refused_and_upright_sleeps() {
    let pool = Pool::new(1);
    let mut w = new_world();
    let mut m = Mechanics::new();
    let _floor = add_place_body(&mut w, Vec3::new(0.0, -0.5, 0.0), 0, 1, Vec3::new(10.0, 0.5, 10.0));
    let bx = add_place_body(&mut w, Vec3::new(0.0, 1.0, 0.0), 2, 1, Vec3::splat(0.4));
    w.set(bx, "body", "upright", &Value::U32(1)).unwrap();
    m.step(&mut w, &pool, 1.0 / 60.0);

    // Inject raw NaN/Inf velocity, position, rotation directly into table words (like a script).
    let pt = w.table_number("place").unwrap();
    let bt = w.table_number("body").unwrap();
    {
        let p_t = &mut w.tables_mut()[pt];
        let p_row = p_t.row_of(bx.index).unwrap();
        let p_base = p_row * p_t.stride();
        let p_words = p_t.words_mut();
        p_words[p_base] = f32::NAN.to_bits();
        p_words[p_base + 1] = f32::INFINITY.to_bits();
        p_words[p_base + 3] = 0;
        p_words[p_base + 4] = 0;
        p_words[p_base + 5] = 0;
        p_words[p_base + 6] = 0;
    }
    {
        let b_t = &mut w.tables_mut()[bt];
        let b_row = b_t.row_of(bx.index).unwrap();
        let b_base = b_row * b_t.stride();
        let sc = b_t.schema();
        let v_off = sc.fields.iter().find(|f| f.name == "velocity").unwrap().offset as usize / 4;
        let s_off = sc.fields.iter().find(|f| f.name == "spin").unwrap().offset as usize / 4;
        let b_words = b_t.words_mut();
        b_words[b_base + v_off] = f32::INFINITY.to_bits();
        b_words[b_base + v_off + 2] = f32::NAN.to_bits();
        b_words[b_base + s_off] = f32::NAN.to_bits();
    }
    m.step(&mut w, &pool, f32::NAN);
    m.step(&mut w, &pool, -1.0);
    for _ in 0..120 {
        m.step(&mut w, &pool, 1.0 / 60.0);
    }
    let bid = m.body_slots[bx.index as usize].body_id;
    assert!(m.phys.position(bid).unwrap().is_finite());
    assert_eq!(
        m.phys.is_asleep(bid),
        Some(true),
        "upright resting body failed to sleep: pos={:?} vel={:?} w={:?}",
        m.phys.position(bid), m.phys.linear_velocity(bid), m.phys.angular_velocity(bid),
    );
}

/// `cup.glb` is a cube, and `line.glb` has triangles without any area, which no hull can be made of.
struct Odd(Vec<Vec3>, Vec<Vec3>, Vec<[u32; 3]>);

impl MeshSource for Odd {
    fn mesh(&mut self, name: &str) -> Option<MeshData<'_>> {
        let vertices = if name == "cup.glb" { &self.0 } else { &self.1 };
        Some(MeshData { bounds: Aabb { min: Vec3::splat(-0.5), max: Vec3::splat(0.5) }, vertices, indices: &self.2 })
    }
}

#[test]
fn what_became_simpler_is_told_once_for_each_model_and_asked_for_each_thing() {
    let cube = TestMeshes::prism();
    let line = (0..8).map(|i| Vec3::new(i as f32 * 0.1, 0.0, 0.0)).collect();
    let mut m = Mechanics::new();
    m.set_meshes(Some(Box::new(Odd(cube.verts, line, cube.tris))));
    let mut w = new_world();
    let mut add = |w: &mut World, model: &str, kind: u32, breaks: bool| {
        let e = add_place_body(w, Vec3::new(0.0, 5.0, 0.0), kind, 6, Vec3::ZERO);
        w.add(e, w.table_number("model").unwrap()).unwrap();
        let name = w.texts.put(model);
        w.set(e, "model", "shape", &Value::Text(name)).unwrap();
        if breaks {
            w.add(e, w.table_number("breakable").unwrap()).unwrap();
        }
        e
    };
    let (still, flies, other) = (add(&mut w, "cup.glb", 0, false), add(&mut w, "cup.glb", 2, false), add(&mut w, "cup.glb", 2, false));
    let line = add(&mut w, "line.glb", 0, true);
    m.step(&mut w, &Pool::new(1), 1.0 / 60.0);
    let told = m.take_simpler();
    assert!(told.iter().filter(|t| t.contains("solid as its hull")).count() == 1, "{told:?}");
    assert!(m.simpler_of(still).is_empty() && m.simpler_of(flies).len() == 1 && m.simpler_of(other).len() == 1);
    assert!(told.iter().any(|t| t.contains("line.glb") && t.contains("solid as a box")), "{told:?}");
    assert!(m.simpler_of(line).len() == 1 && m.take_simpler().is_empty());
    // A body that is right can still break in the wrong way.
    let sliver = crate::rubble_mesh::Solid { vertices: vec![Vec3::ZERO; 4], triangles: vec![[0, 1, 2]; 4] };
    let cut = aero_physics::Cut { kind: aero_physics::PatternKind::Glass, half: Vec3::ONE, size: 0.5, seed: 1 };
    let name = w.texts.put("cup.glb");
    m.check_pieces(&w, still, name, sliver.pattern(cut).err());
    assert!(m.simpler_of(still)[0].contains("pieces of a box") && m.take_simpler().len() == 1);
}

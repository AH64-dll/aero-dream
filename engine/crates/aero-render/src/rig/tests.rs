
use super::*;
fn lamp() -> Model {
    let root = Path::new("../../fixtures/lamp");
    assert!(crate::assets::bytes(root, "%2e%2e/drop/start.aero").is_err());
    let data = crate::assets::bytes(root, "signal-lamp.glb").unwrap();
    aero_model::load_gltf(&data, &mut |_| unreachable!()).unwrap()
}

#[test]
fn lamp_geometry_and_transform() {
    let mut model = lamp();
    model.nodes[1].skin = None;
    let mut original = Rig::new(model.clone()).unwrap();
    let cut = original.cut().unwrap();
    assert_eq!((cut.vertices.len(), cut.triangles.len()), (24, 36));
    assert!(!cut.clusters.is_empty());
    model.nodes[0].transform.position.x = 3.0;
    model.nodes[1].transform.scale.x = -1.0;
    let moved = Rig::new(model.clone()).unwrap().cut().unwrap();
    assert_eq!(moved.vertices[0].position.x, 3.0 - cut.vertices[0].position.x);
    // Recover the original indices from the packed cluster, independent of centroid ordering.
    let triangles = |c: &Cut, flip: bool| {
        let mut tris = Vec::new();
        for &tri in &c.triangles {
            let at = |shift: u32| c.corners[((tri >> shift) & 255) as usize];
            let mut t = [at(0), at(8), at(16)];
            if flip {
                t.swap(1, 2);
            }
            tris.push(t);
        }
        tris.sort();
        tris
    };
    assert_eq!(triangles(&cut, false), triangles(&moved, true));
    model.nodes[1].children.push(0);
    assert!(Rig::new(model).is_err());
}

#[test]
fn pulse_moves_exactly_the_top_two_rings() {
    let mut rig = Rig::new(lamp()).unwrap();
    let rest = rig.cut().unwrap();
    for t in [0.5, 0.0, 0.25, 1.0, 0.5] {
        rig.evaluate(Some(("pulse", t))).unwrap();
        for (i, v) in rig.vertices.iter().enumerate() {
            let delta = v.position - rest.vertices[i].position;
            let y = if i < 12 { 0.0 } else { 0.38 * t.min(1.0 - t) };
            assert!(delta.distance(Vec3::Y * y) < 1e-6, "vertex {i} at {t}: {delta:?}");
        }
    }
    assert!(rig.evaluate(Some(("missing", 0.0))).is_err());
}

#[test]
fn inverse_bind_and_joint_errors() {
    let mut model = lamp();
    model.skins[0].inverse_bind_matrices = vec![Mat4::IDENTITY, Affine::at(-Vec3::Y * 0.19).matrix()];
    let expected = model.meshes[0].primitives[0].mesh.positions[20];
    let mut rig = Rig::new(model.clone()).unwrap();
    rig.evaluate(Some(("pulse", 0.5))).unwrap();
    assert!(rig.vertices[20].position.distance(expected) < 1e-6);
    model.meshes[0].primitives[0].mesh.joints[0][0] = 65535;
    assert!(Rig::new(model.clone()).unwrap().cut().is_err());
    model.skins[0].joints.push(99);
    assert!(Rig::new(model).is_err());
}

#[test]
fn transition_samples_distinct_channels_without_leaking_between_draws() {
    use aero_model::AnimValues;
    let mut model = lamp();
    let mut lower = model.animations[0].clone();
    lower.name = "lower".into();
    let AnimValues::Vec3(keys) = &mut lower.channels[0].values else {
        panic!()
    };
    for key in keys {
        key.y -= 0.4;
    }
    model.animations.push(lower);
    let mut rig = Rig::new(model).unwrap();
    rig.evaluate(Some(("pulse", 0.5))).unwrap();
    let high = rig.vertices[20].position;
    for w in [0.25, 0.75, 0.0, 1.0] {
        rig.evaluate_transition(Some(("lower", 0.5)), Some(("pulse", 0.5, w)))
            .unwrap();
        assert!(rig.vertices[20].position.distance(high - Vec3::Y * (0.4 * w)) < 1e-6);
        rig.evaluate(Some(("pulse", 0.5))).unwrap();
        assert_eq!(rig.vertices[20].position, high);
    }
}

#[test]
fn missing_morph_track_uses_mesh_default_in_either_direction() {
    let mut model = lamp();
    model.meshes[0].morph_weights = vec![0.2];
    let mut fade = Fade::new(model.nodes.len());
    let mut destination = Pose::default();
    for pose in [&mut fade.old, &mut destination] {
        model.animations[0]
            .sample(&model.nodes, 0.0, &mut pose.local, &mut pose.weights)
            .unwrap();
    }
    fade.old.weights[1] = vec![1.0];
    fade.apply(&model, &mut destination, 0.25).unwrap();
    assert!((destination.weights[1][0] - 0.8).abs() < 1e-6);
    fade.old.weights[1].clear();
    destination.weights[1] = vec![1.0];
    fade.apply(&model, &mut destination, 0.25).unwrap();
    assert!((destination.weights[1][0] - 0.4).abs() < 1e-6);
}

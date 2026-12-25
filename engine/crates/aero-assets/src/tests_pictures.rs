//! Pictures of a model's materials, and clips of every kind.
use crate::*;
use aero_codec::{encode_png, PngColor};
use aero_math::{Affine, Quat, Vec3};
use aero_model::*;
use std::time::Duration;

fn png(w: u32, h: u32, pixel: impl Fn(u32, u32) -> [u8; 4]) -> Vec<u8> {
    let all: Vec<u8> = (0..h).flat_map(|y| (0..w).map(move |x| (x, y))).flat_map(|(x, y)| pixel(x, y)).collect();
    encode_png(w, h, PngColor::Rgba, &all).unwrap()
}

#[test]
fn pictures_of_a_model_follow_its_geometry() {
    let dir = std::env::temp_dir().join(format!("aero-pictures-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("c.png"), png(32, 32, |x, _| [200, x as u8 * 8, 10, 255])).unwrap();
    std::fs::write(dir.join("n.png"), png(64, 64, |x, _| if x % 2 == 0 { [200, 128, 200, 255] } else { [56, 128, 200, 255] })).unwrap();
    std::fs::write(dir.join("r.png"), png(16, 16, |_, _| [0, 40, 90, 255])).unwrap();
    std::fs::write(dir.join("m.mtl"), "newmtl a\nmap_Kd c.png\nmap_Bump n.png\nmap_Pr r.png\n").unwrap();
    std::fs::write(dir.join("m.obj"), "mtllib m.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nvt 0 0\nvt 1 0\nvt 0 1\nvn 0 0 1\nusemtl a\nf 1/1/1 2/2/1 3/3/1\n").unwrap();
    let mut assets = Assets::new(&dir, dir.join(".cache"));
    let h = assets.get("m.obj");
    assert!(assets.wait(h, Duration::from_secs(20)));
    let version = assets.version(h);
    assert_eq!(version, 1, "{:?}", assets.error(h));
    let wait = |assets: &mut Assets| loop {
        let all = assets.material_pictures(h, 0);
        if !all.contains(&PictureFile::Waiting) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(2));
        assets.poll();
    };
    let first = wait(&mut assets);
    let PictureFile::Ready(color) = &first[0] else { panic!("{first:?}") };
    let (header, _) = AtexHeader::read_base_from_file(color).unwrap();
    assert!(header.srgb() && header.width == 32);
    if let PictureFile::Ready(surface) = &first[2] {
        let (header, _) = AtexHeader::read_base_from_file(surface).unwrap();
        assert!(header.is_orm() && header.width >= 16);
    }
    // Another picture under the same name gives the material another file.
    std::thread::sleep(Duration::from_millis(20));
    std::fs::write(dir.join("c.png"), png(8, 8, |_, _| [1, 2, 3, 255])).unwrap();
    std::fs::write(dir.join("m.obj"), std::fs::read(dir.join("m.obj")).unwrap()).unwrap();
    let start = std::time::Instant::now();
    while assets.version(h) == version && start.elapsed() < Duration::from_secs(20) {
        std::thread::sleep(Duration::from_millis(5));
        assets.poll();
    }
    let second = wait(&mut assets);
    assert_ne!(first[0], second[0]);
    drop(assets);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn clips_step_curve_and_drive_many_weights() {
    let pool = aero_jobs::Pool::new(1);
    let mut model = Model::default();
    let node = Node { name: "n".into(), transform: Affine::IDENTITY, raw_matrix: None, children: vec![], mesh: None, skin: None, camera: None, light: None };
    model.nodes.push(node);
    let channel = |path, interp, times: &[f32], values| AnimChannel { target_node: 0, path, interp, times: times.to_vec(), values };
    let turn = |a: f32| Quat::from_axis_angle(Vec3::Y, a);
    let still = Quat { x: 0.0, y: 0.0, z: 0.0, w: 0.0 };
    model.animations.push(Animation {
        name: "all".into(),
        channels: vec![
            channel(AnimPath::Translation, AnimInterp::Step, &[0.0, 1.0], AnimValues::Vec3(vec![Vec3::ZERO, Vec3::X])),
            // Leaves with 3 metres each second and arrives without any.
            channel(AnimPath::Translation, AnimInterp::CubicSpline, &[0.0, 1.0], AnimValues::Vec3(vec![Vec3::ZERO, Vec3::ZERO, Vec3::X * 3.0, Vec3::ZERO, Vec3::X, Vec3::ZERO])),
            channel(AnimPath::Weights, AnimInterp::Linear, &[0.0, 1.0], AnimValues::Scalars(vec![0.0, 1.0, 0.5, 1.0, 0.0, 0.5])),
            channel(AnimPath::Rotation, AnimInterp::CubicSpline, &[0.0, 1.0], AnimValues::Quat(vec![still, turn(0.0), still, still, turn(1.0), still])),
        ],
    });
    let cooked = cook_full_model(&model, &[], &[], &pool).unwrap();
    let mut out = Vec::new();
    assert_eq!(cooked.sample_channel(0, 0, 0.9).unwrap().x, 0.0);
    assert_eq!(cooked.sample_channel(0, 0, 1.0).unwrap().x, 1.0);
    let x = cooked.sample_channel(0, 1, 0.5).unwrap().x;
    assert!((x - 0.875).abs() < 1e-3, "{x}");
    assert_eq!(cooked.sample_channel_into(0, 2, 0.25, &mut out), Some(3));
    assert!((out[0] - 0.25).abs() < 1e-3 && (out[1] - 0.75).abs() < 1e-3 && (out[2] - 0.5).abs() < 1e-3, "{out:?}");
    let q = cooked.sample_channel(0, 3, 0.5).unwrap();
    assert!((q.y - (0.25f32).sin()).abs() < 0.01, "{q:?}");
}

#[test]
fn a_step_starts_at_its_key() {
    let pool = aero_jobs::Pool::new(1);
    // Half of 65535 isn't a whole number, and neither are most ticks.
    let keys = [0.5, 1.0 / 60.0, 0.1, 0.7, 59.0 / 60.0];
    let mut model = Model::default();
    let node = Node { name: "n".into(), transform: Affine::IDENTITY, raw_matrix: None, children: vec![], mesh: None, skin: None, camera: None, light: None };
    model.nodes.push(node);
    let channel = |key: f32| AnimChannel {
        target_node: 0,
        path: AnimPath::Translation,
        interp: AnimInterp::Step,
        times: vec![0.0, key, 1.0],
        values: AnimValues::Vec3(vec![Vec3::ZERO, Vec3::X, Vec3::X]),
    };
    model.animations.push(Animation { name: "steps".into(), channels: keys.map(channel).into() });
    let cooked = cook_full_model(&model, &[], &[], &pool).unwrap();
    for (i, key) in keys.into_iter().enumerate() {
        assert_eq!(cooked.sample_channel(0, i, key).unwrap().x, 1.0, "at {key}");
        assert_eq!(cooked.sample_channel(0, i, key - 1e-3).unwrap().x, 0.0, "before {key}");
    }
}

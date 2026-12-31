use super::*;
use crate::data::STILL;
use crate::plain_mesh::Version;

/// A flat square of two triangles, and a coarser version that is wrong by a tenth of a metre.
fn square() -> Arc<Lean> {
    let pad = |v: [f32; 4]| {
        let mut out = v.to_vec();
        out.resize(crate::wide::LANES, 0.0);
        out
    };
    let version = |error: f32, corners: Vec<u32>| Version { error, vertices: 4, corners, closed: 0 };
    Arc::new(Lean {
        at: [pad([-1.0, 1.0, -1.0, 1.0]), pad([-1.0, -1.0, 1.0, 1.0]), pad([0.0; 4])],
        normal: [pad([0.0; 4]), pad([0.0; 4]), pad([1.0; 4])],
        uv: vec![Vec2::ZERO; 4],
        versions: vec![version(0.0, vec![0, 1, 2, 2, 1, 3]), version(0.1, vec![0, 1, 2])],
        sphere: Vec4::new(0.0, 0.0, 0.0, 1.5),
        ..Lean::default()
    })
}

fn at(p: Vec3, material: u32) -> Instance {
    let rows = [Vec4::new(1.0, 0.0, 0.0, p.x), Vec4::new(0.0, 1.0, 0.0, p.y), Vec4::new(0.0, 0.0, 1.0, p.z)];
    Instance { rows, before: rows, material, size: 1.0, flags: STILL, ..Instance::default() }
}

/// An eye at the middle that looks along -Z, 90 degrees wide and high, at 360 rows of pixels.
fn sight() -> Sight {
    let k = std::f32::consts::FRAC_1_SQRT_2;
    let planes = [Vec4::new(k, 0.0, -k, 0.0), Vec4::new(-k, 0.0, -k, 0.0), Vec4::new(0.0, k, -k, 0.0), Vec4::new(0.0, -k, -k, 0.0), Vec4::new(0.0, 0.0, -1.0, -0.1)];
    Sight { eye: Vec3::ZERO, detail: 180.0, is_flat: false, near: 0.1, planes, texel: None }
}

fn stuff() -> Vec<MaterialData> {
    let one = |alpha: f32, image: u32, flags: u32| MaterialData { color: Vec4::new(1.0, 1.0, 1.0, alpha), images: [image, 0, 0, 0], flags, roughness: 1.0, ..MaterialData::default() };
    vec![one(1.0, 0, 0), one(1.0, 7, 0), one(0.5, 0, 0), one(1.0, 7, HOLES), one(0.0, 0, 0)]
}

/// Numbers of the things that are listed, in this order, and their versions.
fn seen(instances: &[Instance], lights: &[LightData]) -> Vec<(u32, u32, Kind, u8)> {
    let (leans, materials) = ([Shape::still(&square())], stuff());
    let mut work = Work::default();
    let items = work.seen_items(&Things { instances, leans: &leans, materials: &materials, lights, sheets: &[] }, &sight());
    items.iter().map(|i| (i.instance, i.version, i.look.kind, i.lamp_count)).collect()
}

#[test]
fn only_what_is_in_the_picture_is_listed() {
    let ahead = |x: f32, z: f32| at(Vec3::new(x, 0.0, z), 0);
    let all = [ahead(0.0, -5.0), ahead(0.0, 5.0), ahead(30.0, -5.0), ahead(6.2, -5.0), ahead(0.0, -600.0), at(Vec3::new(0.0, 0.0, -5.0), 4)];
    let listed: Vec<u32> = seen(&all, &[]).iter().map(|s| s.0).collect();
    // Behind the eye, far to the side, smaller than a pixel, and what nobody could see aren't there. The one at the
    // border is.
    assert_eq!(listed, [0, 3]);
}

#[test]
fn solid_things_come_first_and_glass_last() {
    let put = |z: f32, material: u32| at(Vec3::new(0.0, 0.0, z), material);
    let all = [put(-3.0, 2), put(-9.0, 0), put(-4.0, 1), put(-8.0, 2), put(-2.0, 0), put(-6.0, 3)];
    let listed = seen(&all, &[]);
    // Near ones hide what is behind them, but one looks through the far glass first.
    assert_eq!(listed.iter().map(|s| s.0).collect::<Vec<_>>(), [4, 1, 2, 3, 5, 0]);
    use Kind::*;
    assert_eq!(listed.iter().map(|s| s.2).collect::<Vec<_>>(), [Solid, Solid, Pictured, Clear, Clear, Clear]);
}

#[test]
fn far_things_are_drawn_with_fewer_triangles() {
    let versions = |z: f32| seen(&[at(Vec3::new(0.0, 0.0, -z), 0)], &[])[0].1;
    // A tenth of a metre is 0.7 pixels about 26 metres away.
    assert_eq!((versions(5.0), versions(20.0), versions(40.0)), (0, 0, 1));
}

#[test]
fn lamps_count_where_they_reach() {
    let lamp = |x: f32, power: f32| LightData { position: Vec3::new(x, 0.0, -4.0), reach: 4.0, color: Vec3::splat(power), size: 0.1, forward: Vec3::Y, cone: -1.0 };
    let lights: Vec<LightData> = (0..6).map(|i| lamp(i as f32 * 0.1, 1.0 + i as f32)).chain([lamp(50.0, 1000.0)]).collect();
    let thing = [at(Vec3::new(0.0, 0.0, -5.0), 0)];
    assert_eq!(seen(&thing, &lights[6..])[0].3, 0);
    assert_eq!(seen(&thing, &lights[4..])[0].3, 2);
    assert_eq!(seen(&thing, &lights)[0].3, 4, "four at most");
    let near = nearest_lamps(&lights, Vec3::new(0.0, 0.0, -5.0), 1.5);
    assert_eq!(near.0, [5, 4, 3, 2], "the strongest");
}

#[test]
fn shadows_leave_out_glass_and_what_is_smaller_than_a_texel() {
    let (leans, materials) = ([Shape::still(&square())], stuff());
    let all = [at(Vec3::ZERO, 0), at(Vec3::X, 2), at(Vec3::Y, 1), at(Vec3::Z, 0)];
    let things = Things { instances: &all, leans: &leans, materials: &materials, lights: &[], sheets: &[] };
    let mut work = Work::default();
    let first = &all[0] as *const Instance;
    let mut listed = |texel: f32| work.dark_items(&things, &[], texel, &|i| !std::ptr::eq(i, first)).iter().map(|i| i.instance).collect::<Vec<_>>();
    assert_eq!(listed(0.05), [1, 2, 3], "half solid things throw one too");
    assert!(listed(4.0).is_empty());
}

#[test]
fn what_shines_throws_no_shadow() {
    let (leans, mut materials) = ([Shape::still(&square())], stuff());
    let all = [at(Vec3::ZERO, 0)];
    for (glow, count) in [(0.0, 1), (5.0, 0)] {
        materials[0].glow = glow;
        let things = Things { instances: &all, leans: &leans, materials: &materials, lights: &[], sheets: &[] };
        assert_eq!(Work::default().dark_items(&things, &[], 0.05, &|_| true).len(), count);
    }
}

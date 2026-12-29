//! Cloth that hangs on a body.
use crate::worn::*;
use aero_math::{Affine, Quat, Vec3};

/// A skirt of 12 by 6 knots around two legs.
fn skirt() -> Worn {
    let (across, down) = (12, 6);
    let (mut rest, mut holds) = (Vec::new(), Vec::new());
    for row in 0..down {
        for c in 0..across {
            let turn = c as f32 / across as f32 * aero_math::TAU;
            let r = 0.15 + 0.02 * row as f32;
            rest.push(Vec3::new(aero_math::sin(turn) * r, -0.09 * row as f32, -aero_math::cos(turn) * r));
            holds.push([(0, 1.0), (0, 0.0)]);
        }
    }
    let leg = |bone, x: f32| Limb { bone, ends: [Vec3::new(x, -0.05, 0.0), Vec3::new(x, -0.6, 0.0)], thick: [0.08, 0.06] };
    let sheet = Sheet { first: 0, across, down, is_round: true, held: 1, buttons: 0, touches: 3, faces: Vec3::ZERO, feel: Feel { stiff: 0.2, air: 1.0, along: 0.3 } };
    Worn::new(vec![sheet], rest, holds, vec![leg(1, -0.08), leg(2, 0.08)])
}

fn bones(at: Vec3, swing: f32) -> [Affine; 3] {
    let leg = |angle: f32| Affine { position: at, rotation: Quat::from_axis_angle(Vec3::X, angle), scale: Vec3::ONE };
    [Affine::at(at), leg(swing), leg(-swing)]
}

fn weather() -> Weather {
    Weather { dt: 1.0 / 60.0, steps: STEPS, ..Default::default() }
}

#[test]
fn a_skirt_hangs_calmly_and_keeps_its_length() {
    let worn = skirt();
    let (mut hang, mut room) = (Hang::default(), Vec::new());
    for _ in 0..240 {
        worn.step(&bones(Vec3::Y, 0.0), &weather(), &mut hang, &mut room);
    }
    let fastest = hang.speed.iter().map(|v| v.length()).fold(0.0, f32::max);
    assert!(fastest < 0.03, "still {fastest} m/s");
    let hem = &hang.at[60..];
    let (low, high) = hem.iter().fold((9.0f32, -9.0f32), |a, p| (a.0.min(p.y), a.1.max(p.y)));
    assert!(low > 1.0 - 0.48 && high < 1.0 - 0.42, "its hem is from {low} to {high}");
}

#[test]
fn legs_push_a_skirt_and_stay_inside() {
    let worn = skirt();
    let (mut hang, mut room) = (Hang::default(), Vec::new());
    let mut longest = 0.0f32;
    for tick in 0..300 {
        let t = tick as f32 / 60.0;
        let now = bones(Vec3::new(0.0, 1.0, -2.5 * t), aero_math::sin(t * 9.0) * 0.6);
        worn.step(&now, &weather(), &mut hang, &mut room);
        for (k, p) in hang.at.iter().enumerate().skip(12) {
            longest = longest.max((*p - hang.at[k - 12]).length() / (worn.rest[k] - worn.rest[k - 12]).length());
            for leg in &worn.limbs {
                let ends = leg.ends.map(|e| now[leg.bone].point(e));
                let way = ends[1] - ends[0];
                let t = ((*p - ends[0]).dot(way) / way.length_squared()).clamp(0.0, 1.0);
                let thick = leg.thick[0] + (leg.thick[1] - leg.thick[0]) * t;
                let off = (*p - ends[0] - way * t).length();
                assert!(off > thick - 0.004, "tick {tick}: knot {k} is {off} from the middle of a leg {thick} thick");
            }
        }
    }
    assert!(longest < 1.12, "stretched to {longest}");
    // It trails behind.
    let middle = hang.at[60..].iter().fold(Vec3::ZERO, |a, b| a + *b) / 12.0;
    assert!(middle.z > hang.at[0].z + 0.1, "{middle:?} {:?}", hang.at[0]);
}

#[test]
fn a_sharp_turn_keeps_the_hem_below_the_knees() {
    let worn = skirt();
    let (mut hang, mut room) = (Hang::default(), Vec::new());
    let pivot = Vec3::new(4.0, 1.0, -8.0);
    let dt = weather().dt;
    worn.step(&bones(pivot, 0.0), &weather(), &mut hang, &mut room);
    let original = hang.clone();
    hang.turn_with_body(pivot, 1.5 * dt, dt);
    assert_eq!(hang, original);
    for tick in 1..60 {
        let turn = aero_math::PI / 15.0;
        let yaw = Quat::from_axis_angle(Vec3::Y, turn * tick.min(15) as f32);
        if tick <= 15 {
            hang.turn_with_body(pivot, turn, dt);
        }
        let mut now = bones(pivot, 0.0);
        for bone in &mut now { bone.rotation = yaw * bone.rotation; }
        worn.step(&now, &weather(), &mut hang, &mut room);
        assert!(hang.at[60..].iter().all(|p| p.y < pivot.y - 0.33), "hem flipped at tick {tick}");
    }
}

#[test]
fn saved_cloth_goes_on_as_if_nothing_had_been() {
    let worn = skirt();
    let (mut hang, mut room) = (Hang::default(), Vec::new());
    let at = |tick: usize| bones(Vec3::new(tick as f32 * 0.03, 1.0, 0.0), aero_math::sin(tick as f32 * 0.2) * 0.4);
    for tick in 0..50 {
        worn.step(&at(tick), &weather(), &mut hang, &mut room);
    }
    let mut bytes = Vec::new();
    hang.save(&mut bytes);
    let (mut other, long) = Hang::load(&bytes).unwrap();
    assert_eq!(long, bytes.len());
    for tick in 50..80 {
        worn.step(&at(tick), &weather(), &mut hang, &mut room);
        worn.step(&at(tick), &weather(), &mut other, &mut room);
    }
    assert_eq!(hang, other);
    for cut in 0..bytes.len() {
        assert!(Hang::load(&bytes[..cut]).is_none());
    }
}

#[test]
fn whoever_is_put_elsewhere_wears_it_there() {
    let worn = skirt();
    let (mut hang, mut room) = (Hang::default(), Vec::new());
    worn.step(&bones(Vec3::Y, 0.0), &weather(), &mut hang, &mut room);
    worn.step(&bones(Vec3::new(50.0, 1.0, 0.0), 0.0), &weather(), &mut hang, &mut room);
    assert!(hang.at.iter().all(|p| (p.x - 50.0).abs() < 0.4));
    // It hangs there as on somebody who was always there, and near to how it was cut.
    let now = bones(Vec3::new(50.0, 1.0, 0.0), 0.0);
    let mut fresh = Hang::default();
    worn.step(&now, &weather(), &mut fresh, &mut room);
    assert_eq!(hang, fresh);
    let (mut moves, mut cut) = (Vec::new(), Vec::new());
    worn.moves(&now, Some(&hang), &mut moves);
    worn.moves(&now, None, &mut cut);
    for ((a, b), p) in moves.iter().zip(&cut).zip(&worn.rest) {
        assert!(a.point(*p).distance(b.point(*p)) < 0.15);
    }
}

/// How long cloth takes. `cargo test --release -p aero-anim worn_speed -- --ignored --nocapture`
#[test]
#[ignore]
fn worn_speed() {
    let worn = skirt();
    let (mut hang, mut room, mut moves) = (Hang::default(), Vec::new(), Vec::new());
    let mut spent = [std::time::Duration::ZERO; 2];
    for tick in 0..20000 {
        let t = tick as f32 / 60.0;
        let now = bones(Vec3::new(0.0, 1.0, -2.5 * t), aero_math::sin(t * 9.0) * 0.6);
        let start = std::time::Instant::now();
        worn.step(&now, &weather(), &mut hang, &mut room);
        spent[0] += start.elapsed();
        let start = std::time::Instant::now();
        moves.clear();
        worn.moves(&now, Some(&hang), &mut moves);
        spent[1] += start.elapsed();
    }
    println!("{:.2} us and {:.2} us for {} knots", spent[0].as_secs_f64() * 50.0, spent[1].as_secs_f64() * 50.0, worn.knots());
}

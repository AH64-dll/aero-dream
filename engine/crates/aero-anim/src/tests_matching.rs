use super::*;
use crate::motions::tests::walker;

fn finder() -> Finder {
    let (skeleton, _) = humanoid_skeleton();
    let mut motions = Motions::default();
    for (from, to) in [(0.0, 0.0), (0.0, 2.0), (1.0, 1.0), (1.0, 3.0), (2.0, 2.0), (2.0, 0.0)] {
        motions.add(&format!("test_{from}-{to}"), &walker(from, to), 0, 121, &skeleton).unwrap();
    }
    Finder::new(motions)
}

#[test]
fn the_nearest_moment_is_the_nearest_of_all() {
    let finder = finder();
    let mut rng = aero_math::Rng::new(3);
    for _ in 0..200 {
        let mut asked = [0.0; WIDTH];
        asked[..27].iter_mut().for_each(|v| *v = rng.range(-2.0, 2.0));
        let (_, cost) = finder.nearest(&asked, "test", f32::MAX).unwrap();
        let all = finder.sections.iter().flat_map(|s| s.first..s.first + s.count).map(|m| apart(&asked, &finder.traits[m]));
        assert_eq!(cost, all.fold(f32::MAX, f32::min));
        assert!(finder.nearest(&asked, "other", f32::MAX).is_none());
    }
}

#[test]
fn a_figure_takes_the_recording_of_its_speed_and_goes_there_without_a_jump() {
    let finder = finder();
    let (skeleton, _) = humanoid_skeleton();
    let mut pose = skeleton.rest_soa.clone();
    let mut model = vec![Affine::IDENTITY; skeleton.joint_count()];
    let mut figure = Figure::default();
    let mut want = Want { dt: 1.0 / 60.0, ..Want::default() };
    let mut last: Option<Vec3> = None;
    for tick in 0..240 {
        let speed = if tick < 60 { 0.0 } else if tick < 150 { 2.0 } else { 1.0 };
        want.wish = Vec3::new(0.0, 0.0, -speed);
        want.velocity = want.velocity + (want.wish - want.velocity) * 0.1;
        want.at += want.velocity * want.dt;
        assert!(figure.go(&finder, "test", &want, &skeleton));
        figure.write(&finder, &skeleton, &mut pose);
        figure.follow(None, want.dt, &mut pose);
        figure.stand(Some(&finder), &want, &skeleton, &mut pose, &mut model);
        skeleton.compute_model(&pose, &mut model);
        let hand = model[H_HAND_L].position;
        assert!(last.is_none_or(|l| (l - hand).length() < 0.03), "{tick}");
        last = Some(hand);
        if matches!(tick, 50 | 140 | 235) {
            let real = finder.speed_at(figure.moment as usize).length();
            assert!((real - speed).abs() < 0.5, "{tick}: {real} instead of {speed}");
        }
        if tick == 70 {
            let mut bytes = Vec::new();
            figure.save(&mut bytes);
            let back = Figure::load(&bytes).unwrap();
            assert_eq!((back.moment, back.part, back.was, back.feet), (figure.moment, figure.part, figure.was, figure.feet));
            figure = back;
            assert!(Figure::load(&bytes[1..]).is_none());
        }
    }
}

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
        asked.iter_mut().for_each(|v| *v = rng.range(-2.0, 2.0));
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

#[test]
fn ordinary_walks_keep_support_and_do_not_start_with_a_sprint() {
    let bytes = std::fs::read("../../motions/neutral.amov").unwrap();
    let finder = Finder::new(Motions::from_bytes(&bytes).unwrap());
    let (skel, _) = humanoid_skeleton();
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    for speed in [0.7, 1.2, 1.4, 1.5, 1.6, 4.5] {
        let mut figure = Figure::default();
        let mut pose = skel.rest_soa.clone();
        let mut want = Want { dt: 1.0 / 60.0, at: Vec3::Y * MIDDLE, grounded: true, ..Want::default() };
        let (mut airborne, mut peak_lean, mut steps) = (0, 0.0_f32, 0);
        let mut was_left = false;
        for tick in 0..405 {
            want.velocity = if tick < 45 { Vec3::ZERO } else { -Vec3::Z * speed };
            want.wish = want.velocity;
            want.at += want.velocity * want.dt;
            assert!(figure.go(&finder, "neutral", &want, &skel));
            figure.write(&finder, &skel, &mut pose);
            figure.follow(None, want.dt, &mut pose);
            figure.stand(Some(&finder), &want, &skel, &mut pose, &mut model);
            skel.compute_model(&pose, &mut model);
            let at = |j: usize| model[j].position;
            peak_lean = peak_lean.max((at(H_HEAD).z - at(H_PELVIS).z).abs());
            if tick >= 105 {
                let lowest = |heel, ball| at(heel).y.min(at(ball).y - 0.028) + MIDDLE;
                let ground = lowest(H_SOLE_L, H_TOE_L).min(lowest(H_SOLE_R, H_TOE_R));
                airborne += (ground > 0.025) as usize;
                let left = at(H_FOOT_L).z < at(H_FOOT_R).z;
                steps += (left != was_left) as usize;
                was_left = left;
            }
        }
        assert!(steps >= 5, "feet barely move at {speed} m/s");
        if speed <= 1.6 {
            assert!(peak_lean < 0.16, "{speed} m/s: head {peak_lean} m ahead of hips");
            assert!(airborne < 10, "{speed} m/s: {airborne} ticks without support");
        } else {
            assert!(airborne > 25, "lost the flight phase of running");
        }
    }
}

#[test]
fn diagonal_walk_keeps_the_knee_bend_continuous() {
    let bytes = std::fs::read("../../motions/neutral.amov").unwrap();
    let finder = Finder::new(Motions::from_bytes(&bytes).unwrap());
    let (skel, _) = humanoid_skeleton();
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    let mut pose = skel.rest_soa.clone();
    for direction in [Vec3::new(1.0, 0.0, -1.0), -Vec3::X * 1.2, Vec3::X * 1.2] {
        let mut want = Want { dt: 1.0 / 60.0, wish: direction, grounded: true, ..Want::default() };
        let mut figure = Figure::default();
        let mut previous = [Vec3::ZERO; 2];
        let mut delta = [Vec3::ZERO; 2];
        for tick in 0..480 {
            want.velocity += (want.wish - want.velocity) * 0.2;
            want.at += want.velocity * want.dt;
            assert!(figure.go(&finder, "neutral", &want, &skel));
            figure.write(&finder, &skel, &mut pose);
            figure.follow(None, want.dt, &mut pose);
            figure.stand(Some(&finder), &want, &skel, &mut pose, &mut model);
            skel.compute_model(&pose, &mut model);
            for (i, knee) in [H_SHIN_L, H_SHIN_R].into_iter().enumerate() {
                let next = model[knee].position;
                let step = next - previous[i];
                if tick >= 60 {
                    assert!((step - delta[i]).length() < 0.08, "knee snapped at {tick} in {direction:?}");
                }
                previous[i] = next;
                delta[i] = step;
            }
        }
    }
}

#[test]
fn planted_toes_stay_in_place_on_curves() {
    let bytes = std::fs::read("../../motions/neutral.amov").unwrap();
    let finder = Finder::new(Motions::from_bytes(&bytes).unwrap());
    let (skel, _) = humanoid_skeleton();
    let mut model = vec![Affine::IDENTITY; skel.joint_count()];
    for (speed, turning) in [(1.4, 0.0), (1.4, 1.0), (3.5, 1.5), (3.5, -1.5)] {
        let mut figure = Figure::default();
        let mut pose = skel.rest_soa.clone();
        let mut want = Want { dt: 1.0 / 60.0, at: Vec3::Y * MIDDLE, grounded: true, turning, ..Want::default() };
        let mut last = [Vec3::ZERO; 2];
        let (mut travel, mut samples) = (0.0, 0);
        for tick in 0..480 {
            want.heading += turning * want.dt;
            let facing = heading_turn(want.heading);
            want.wish = facing * (-Vec3::Z * speed);
            want.velocity += (want.wish - want.velocity) * 0.2;
            want.at += want.velocity * want.dt;
            assert!(figure.go(&finder, "neutral", &want, &skel));
            figure.write(&finder, &skel, &mut pose);
            figure.follow(None, want.dt, &mut pose);
            figure.stand(Some(&finder), &want, &skel, &mut pose, &mut model);
            skel.compute_model(&pose, &mut model);
            for (side, toe) in [H_TOE_L, H_TOE_R].into_iter().enumerate() {
                let at = want.at + facing * model[toe].position;
                // Include the tick when the shoe first takes weight.
                if tick > 120 && figure.planted()[side] {
                    let delta = at - last[side];
                    travel += Vec3::new(delta.x, 0.0, delta.z).length();
                    samples += 1;
                }
                last[side] = at;
            }
        }
        let slide = travel / (want.dt * samples as f32);
        assert!(samples > 60 && slide < 0.025, "{speed} m/s, {turning} rad/s: slid {slide} m/s over {samples} samples");
    }
}

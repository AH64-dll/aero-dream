//! How well a file of movements covers what a game asks of a figure: `follow_motions FILE.amov STYLE [NAME]`
use aero_anim::*;
use aero_math::{Affine, Quat, Vec3};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.len()<2 {
        eprintln!("follow_motions FILE.amov STYLE [NAME]");
        std::process::exit(2);
    }
    let bytes = std::fs::read(&args[0]).expect("a file of movements");
    let finder = Finder::new(Motions::from_bytes(&bytes).expect("movements"));
    let (skeleton, _) = humanoid_skeleton();
    let mut model = vec![Affine::IDENTITY; skeleton.joint_count()];
    // Forward and to the right in metres a second, radians a second.
    let tries: [(&str, f32, f32, f32); 15] = [
        ("stand", 0.0, 0.0, 0.0), ("stroll", 0.7, 0.0, 0.0), ("walk", 1.4, 0.0, 0.0), ("fast walk", 2.0, 0.0, 0.0), ("jog", 3.0, 0.0, 0.0),
        ("run", 4.5, 0.0, 0.0), ("sprint", 6.5, 0.0, 0.0), ("walk a curve", 1.4, 0.0, 1.0), ("run a curve", 3.5, 0.0, 1.5), ("back", -1.2, 0.0, 0.0),
        ("run back", -2.5, 0.0, 0.0), ("left", 0.0, -1.2, 0.0), ("right", 0.0, 1.2, 0.0), ("slanted", 1.0, 1.0, 0.0), ("turn", 0.0, 0.0, 2.0),
    ];
    println!("# build {} | 60 Hz | speed, toe slide and peak change in joint velocity in m/s | switches count sample discontinuities, including loops",std::env::var("AERO_BUILD_ID").unwrap_or_else(|_|"local".into()));
    println!("{:14}{:>8}{:>8}{:>11}{:>9}{:>10}{:>10}{:>10}{:>9}  shows", "", "speed", "rate", "switches/s", "slide", "samples", "release/s", "peak_dv", "us/tick");
    let only = args.get(2);
    for (name, forward, right, turning) in tries.into_iter().filter(|t| only.is_none_or(|o| t.0 == o)) {
        let (mut figure, mut pose) = (Figure::default(), skeleton.rest_soa.clone());
        let mut want = Want { dt: 1.0 / 60.0, turning, ..Want::default() };
        let (mut switches, mut slide, mut standing, mut peak_dv, mut rates) = (0, 0.0, 0, 0.0f32, 0.0);
        let mut peak_joint=0;
        let mut peak_tick=0;
        let mut old: Vec<Vec<Vec3>> = Vec::new();
        let mut seen = std::collections::BTreeMap::new();
        let mut before = None;
        let (mut was, mut lifts) = ([false; 2], 0);

        let mut spent = 0.0;
        let ticks = 60 * 12;
        for tick in 0..ticks {
            want.heading += turning * want.dt;
            let turn = Quat::from_axis_angle(Vec3::Y, want.heading);
            want.wish = turn * Vec3::new(right, 0.0, -forward);
            want.velocity = want.velocity + (want.wish - want.velocity) * 0.2;
            want.at += want.velocity * want.dt;
            let t = Instant::now();
            assert!(figure.go(&finder, &args[1], &want, &skeleton), "no such style");
            figure.write(&finder, &skeleton, &mut pose);
            figure.follow(None, want.dt, &mut pose);
            figure.stand(Some(&finder), &want, &skeleton, &mut pose, &mut model);
            spent += t.elapsed().as_secs_f64();
            skeleton.compute_model(&pose, &mut model);
            let now: Vec<Vec3> = model.iter().map(|m| want.at + turn * m.position).collect();
            let moment = figure.moment().unwrap_or(0);
            if tick > 120 {
                if before.is_some_and(|b: usize| moment < b || moment > b + 1) {
                    switches += 1;
                }
                rates += figure.rate();
                *seen.entry(finder.motions.take_of(moment).map_or("", |t| &t.name)).or_insert(0) += 1;
                for (side, ball) in [H_TOE_L, H_TOE_R].into_iter().enumerate() {
                    let stands = finder.motions.stands_at(moment) & (1 << side) != 0;
                    lifts += (stands && was[side] && !figure.planted()[side]) as u32;
                    was[side] = figure.planted()[side];
                    if was[side] {
                        slide += Vec3::new(now[ball].x - old[1][ball].x, 0.0, now[ball].z - old[1][ball].z).length();
                        standing += 1;
                    }
                }
                for b in 0..H_TOE_R {
                    let change=((now[b] - old[1][b]) - (old[1][b] - old[0][b])).length() * 60.0;
                    if change > peak_dv { peak_dv=change; peak_joint=b; peak_tick=tick; }
                }
            }
            before = Some(moment);
            old.push(now);
            if old.len() > 2 {
                old.remove(0);
            }
        }
        let all = (ticks - 121) as f32;
        let mut shows: Vec<_> = seen.into_iter().collect();
        shows.sort_by_key(|s| -s.1);
        let shows: Vec<String> = shows.iter().take(3).map(|(n, c)| format!("{n} {:.0}%", *c as f32 * 100.0 / all)).collect();
        let slide = if standing==0 { "n/a".into() } else { format!("{:.3}",slide*60.0/standing as f32) };
        let note = if standing==0 {" | insufficient stance coverage"}else{""};
        println!("{name:14}{:8.2}{:8.2}{:11.2}{slide:>9}{standing:10}{:10.2}{peak_dv:10.2}{:9.2}  {} | joint {peak_joint}, tick {peak_tick}{note}",
            want.velocity.length(), rates / all, switches as f32 * 60.0 / all, lifts as f32 * 60.0 / all, spent * 1e6 / ticks as f64, shows.join(", "));
    }
}

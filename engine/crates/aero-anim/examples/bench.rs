use aero_anim::{
    evaluate_blended_batch, BlendJob3, Clip, CompressedClip, JointDesc, JointTrack, MotionDatabase,
    MotionFrame, Pose, QuatTrack, Skeleton, Vec3Track, MAX_FEATURES, NO_PARENT,
};
use aero_jobs::Pool;
use aero_math::{sin, Affine, Mat4, Quat, Vec3, TAU};
use std::time::Instant;

fn make_humanoid_60() -> Skeleton {
    let mut joints = Vec::with_capacity(60);
    for i in 0..60 {
        let parent = match i {
            0 => NO_PARENT,
            1..=5 => (i - 1) as u32,
            6 => 2,
            7..=17 => (i - 1) as u32,
            18 => 2,
            19..=29 => (i - 1) as u32,
            30 => 0,
            31..=44 => (i - 1) as u32,
            45 => 0,
            _ => (i - 1) as u32,
        };
        let offset = if i == 0 { Vec3::ZERO } else { Vec3::new(0.0, 0.12, 0.0) };
        joints.push(JointDesc { name: format!("b{i}"), parent, bind_local: Affine::at(offset) });
    }
    Skeleton::new(&joints, vec!["blink".into(), "smile".into()]).unwrap()
}

fn make_clip(skel: &Skeleton, name: &str, phase: f32) -> Clip {
    let frames = 61;
    let dur = 1.0f32;
    let mut tracks = Vec::new();
    for j in (0..skel.joint_count()).step_by(2) {
        let mut times = Vec::with_capacity(frames);
        let mut pos = Vec::with_capacity(frames);
        let mut rot = Vec::with_capacity(frames);
        for f in 0..frames {
            let t = dur * f as f32 / (frames - 1) as f32;
            times.push(t);
            let a = sin(t * TAU + phase + j as f32 * 0.2) * 0.35;
            pos.push(skel.bind_local[j].position + Vec3::new(0.0, a * 0.01, 0.0));
            rot.push(Quat::from_axis_angle(Vec3::Z, a));
        }
        tracks.push(JointTrack {
            joint: j as u32,
            translation: Vec3Track { times: times.clone(), values: pos },
            rotation: QuatTrack { times, values: rot },
            scale: Vec3Track { times: vec![], values: vec![] },
        });
    }
    Clip::new(name, dur, skel.joint_count(), skel.morph_count(), tracks, vec![], vec![], None).unwrap()
}

fn main() {
    let skel = make_humanoid_60();
    let names = [("idle", 0.0), ("walk", 1.1), ("run", 2.3)];
    let mut clips = Vec::new();
    println!("=== aero-anim compression (60 bones, 61 frames) ===");
    for (name, phase) in names {
        let raw = make_clip(&skel, name, phase);
        let mut comp = CompressedClip::compress(&raw, &skel, 2.0).unwrap();
        println!(
            "  {name}: raw={} B comp={} B ratio={:.2}x max_skin_err={:.3} mm",
            comp.stats.raw_bytes, comp.stats.compressed_bytes, comp.stats.ratio, comp.stats.max_skin_error_mm
        );
        comp.build_fast_soa(60.0);
        clips.push(comp);
    }
    // Report ratio on a realistic clip where half of joints are static (matching bind pose).
    {
        let mut tracks = Vec::new();
        for j in 0..60 {
            let mut times = Vec::with_capacity(61);
            let mut pos = Vec::with_capacity(61);
            let mut rot = Vec::with_capacity(61);
            let moves = j < 30;
            for f in 0..61 {
                let t = f as f32 / 60.0;
                times.push(t);
                pos.push(skel.bind_local[j].position);
                let a = if moves { sin(t * TAU + j as f32 * 0.2) * 0.3 } else { 0.0 };
                rot.push(Quat::from_axis_angle(Vec3::Z, a));
            }
            tracks.push(JointTrack {
                joint: j as u32,
                translation: Vec3Track { times: times.clone(), values: pos },
                rotation: QuatTrack { times, values: rot },
                scale: Vec3Track { times: vec![], values: vec![] },
            });
        }
        let half_raw = Clip::new("half_moving", 1.0, 60, 2, tracks, vec![], vec![], None).unwrap();
        let half_comp = CompressedClip::compress(&half_raw, &skel, 2.0).unwrap();
        println!(
            "  half_moving: raw={} B comp={} B ratio={:.2}x max_skin_err={:.3} mm",
            half_comp.stats.raw_bytes, half_comp.stats.compressed_bytes,
            half_comp.stats.ratio, half_comp.stats.max_skin_error_mm
        );
    }

    let chars = 1000usize;
    let jobs: Vec<BlendJob3> = (0..chars)
        .map(|i| BlendJob3 {
            clip_a: 0, clip_b: 1, clip_c: 2,
            time_a: (i as f32 * 0.013) % 1.0,
            time_b: (i as f32 * 0.019) % 1.0,
            time_c: (i as f32 * 0.023) % 1.0,
            weight_a: 0.3, weight_b: 0.45, weight_c: 0.25,
        })
        .collect();
    let mut out_poses: Vec<Pose> = (0..chars).map(|_| Pose::new(60, 2)).collect();
    let mut scratch: Vec<Pose> = (0..chars * 3).map(|_| Pose::new(60, 2)).collect();

    for threads in [1usize, 6] {
        let pool = Pool::new(threads);
        for _ in 0..5 {
            evaluate_blended_batch(&pool, &clips, &jobs, &mut out_poses, &mut scratch).unwrap();
        }
        let iters = 100;
        let t0 = Instant::now();
        for _ in 0..iters {
            evaluate_blended_batch(&pool, &clips, &jobs, &mut out_poses, &mut scratch).unwrap();
        }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;
        println!("1,000 chars x 60 bones x 3 clips ({threads} threads): {ms:.3} ms");
    }

    let mut model = vec![Mat4::IDENTITY; 60];
    let mut skin = vec![Mat4::IDENTITY; 60];
    let t0 = Instant::now();
    for p in &out_poses {
        skel.compute_skinning(p, &mut model, &mut skin);
    }
    println!("skinning matrices 1,000 chars (1 thread): {:.3} ms", t0.elapsed().as_secs_f64() * 1000.0);

    let frames: Vec<MotionFrame> = (0..10_000)
        .map(|i| {
            let mut f = [0.0f32; MAX_FEATURES];
            for d in 0..12 { f[d] = sin(i as f32 * 0.07 + d as f32); }
            MotionFrame { clip_index: 0, time: i as f32 * 0.016, features: f }
        })
        .collect();
    let db = MotionDatabase::new(12, &[1.0; 12], frames);
    let q = [0.2f32; 12];
    let t0 = Instant::now();
    let mut hits = 0usize;
    for _ in 0..1000 {
        if db.search(&q).is_some() { hits += 1; }
    }
    println!(
        "motion matching 10k frames x 12 dims ({hits} queries): {:.3} us/query",
        t0.elapsed().as_secs_f64() * 1_000_000.0 / 1000.0
    );

    let (hskel, hanchors) = aero_anim::humanoid_skeleton();
    let hchars = 200usize;
    let mut hdeltas: Vec<Vec<Affine>> = (0..hchars).map(|_| Vec::with_capacity(aero_anim::HUMANOID_BONES)).collect();
    for threads in [1usize, 2, 6] {
        let pool = Pool::new(threads);
        let grain = (hchars / threads).max(4);
        let run = |dst: &mut [Vec<Affine>]| {
            pool.slices(dst, grain, |start, chunk| {
                let mut pose = Pose::new(hskel.joint_count(), 0);
                let mut model = vec![Affine::IDENTITY; hskel.joint_count()];
                for (k, out) in chunk.iter_mut().enumerate() {
                    let i = start + k;
                    let g = aero_anim::HumanoidGait {
                        forward_speed: 1.6 + (i % 5) as f32 * 0.6,
                        walk_speed: 1.6,
                        run_speed: 4.5,
                        phase: (i as f32 * 0.037) % 1.0,
                        grounded: true,
                        time: i as f32 * 0.01,
                        ..Default::default()
                    };
                    aero_anim::evaluate_humanoid(&hskel, &g, &mut pose);
                    aero_anim::apply_foot_ik_and_hip_drop(
                        &hskel, &mut pose,
                        aero_anim::H_PELVIS, aero_anim::H_THIGH_L, aero_anim::H_SHIN_L, aero_anim::H_FOOT_L,
                        aero_anim::H_THIGH_R, aero_anim::H_SHIN_R, aero_anim::H_FOOT_R,
                        -0.08, 0.05, -Vec3::Z * 0.5, &mut model,
                    );
                    aero_anim::bone_deltas_from_pose(&hskel, &pose, &hanchors, &mut model, out);
                }
            });
        };
        for _ in 0..10 { run(&mut hdeltas); }
        let iters = 200;
        let t0 = Instant::now();
        for _ in 0..iters { run(&mut hdeltas); }
        let ms = t0.elapsed().as_secs_f64() * 1000.0 / iters as f64;
        println!("200 walking humanoids + foot IK ({threads} threads): {ms:.3} ms/tick");
    }
}

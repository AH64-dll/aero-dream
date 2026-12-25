use super::*;
use aero_math::{sin, Rng, Vec3, TAU};
use std::sync::Arc;

fn sine_rms(s: &[f32], stride: usize, off: usize) -> f32 {
    let (mut sum, mut n, mut i) = (0.0f32, 0usize, off);
    while i < s.len() { sum += s[i] * s[i]; n += 1; i += stride; }
    if n == 0 { 0.0 } else { (sum / n as f32).sqrt() }
}
fn measure_tone_gain(mut f: impl FnMut(f32) -> f32, sr: f32, freq: f32) -> f32 {
    let (mut sum_sq, mut count) = (0.0f32, 0usize);
    for i in 0..2400 {
        let y = f(sin(TAU * freq * i as f32 / sr));
        if i >= 1200 { sum_sq += y * y; count += 1; }
    }
    (sum_sq / count as f32).sqrt() * std::f32::consts::SQRT_2
}

#[test]
fn fft_matches_naive_dft_across_sizes() {
    let mut rng = Rng::new(77);
    for &n in &[8usize, 32, 64, 128] {
        let plan = FftPlan::new(n).unwrap();
        let in_re: Vec<f32> = (0..n).map(|_| rng.range(-1.0, 1.0)).collect();
        let in_im: Vec<f32> = (0..n).map(|_| rng.range(-1.0, 1.0)).collect();
        let (mut re, mut im) = (in_re.clone(), in_im.clone());
        plan.transform(&mut re, &mut im, false);
        for k in 0..n {
            let (mut dr, mut di) = (0.0f32, 0.0f32);
            for t in 0..n {
                let ang = -TAU * (k * t) as f32 / n as f32;
                let (s, c) = aero_math::sin_cos(ang);
                dr += in_re[t] * c - in_im[t] * s;
                di += in_re[t] * s + in_im[t] * c;
            }
            assert!((re[k] - dr).abs() < 1e-3 && (im[k] - di).abs() < 1e-3, "n={n} k={k}");
        }
    }
}

#[test]
fn biquad_all_shapes_match_measured_sine_response() {
    let sr = 48_000.0;
    let cases = [
        (FilterKind::LowPass, 1000.0, 0.707, 0.0, 200.0, 8000.0, true),
        (FilterKind::HighPass, 2000.0, 0.707, 0.0, 8000.0, 200.0, true),
        (FilterKind::Notch, 1000.0, 4.0, 0.0, 200.0, 1000.0, true),
        (FilterKind::BandPass, 1500.0, 3.0, 0.0, 1500.0, 200.0, true),
        (FilterKind::Peaking, 1000.0, 2.0, 12.0, 1000.0, 100.0, true),
        (FilterKind::LowShelf, 400.0, 0.707, 10.0, 80.0, 8000.0, true),
        (FilterKind::HighShelf, 4000.0, 0.707, 10.0, 10000.0, 200.0, true),
        (FilterKind::AllPass, 1000.0, 1.0, 0.0, 1000.0, 3000.0, false),
    ];
    for (kind, fc, q, gdb, f_hi, f_lo, check_gt) in cases {
        let mut b1 = Biquad::bypass();
        b1.configure(kind, sr, fc, q, gdb);
        let g_hi = measure_tone_gain(|x| b1.process(x), sr, f_hi);
        let mut b2 = Biquad::bypass();
        b2.configure(kind, sr, fc, q, gdb);
        let g_lo = measure_tone_gain(|x| b2.process(x), sr, f_lo);
        assert!((g_hi - b1.magnitude(sr, f_hi)).abs() < 0.06, "{kind:?} hi");
        assert!((g_lo - b2.magnitude(sr, f_lo)).abs() < 0.06, "{kind:?} lo");
        if check_gt {
            assert!(g_hi > g_lo * 1.5, "{kind:?}: {g_hi} vs {g_lo}");
        } else {
            assert!((g_hi - 1.0).abs() < 0.05 && (g_lo - 1.0).abs() < 0.05);
        }
    }
}

#[test]
fn sinc_passband_flat_across_ratios() {
    let table = SincTable::default();
    let sr = 48_000.0;
    let src: Vec<f32> = (0..1024).map(|i| sin(TAU * 1000.0 * i as f32 / sr)).collect();
    for &step in &[0.73f32, 1.0, 1.37] {
        let band = table.band_for_step(step);
        let mut sum_sq = 0.0f32;
        let mut n = 0usize;
        let mut cur = 64.0f64;
        while cur < 900.0 {
            let s = table.sample_mono(&src, cur, band, false, 0, src.len());
            sum_sq += s * s;
            n += 1;
            cur += step as f64;
        }
        let rms = (sum_sq / n as f32).sqrt();
        assert!((rms - std::f32::consts::FRAC_1_SQRT_2).abs() < 0.03, "step={step} rms={rms}");
    }
}

#[test]
fn master_default_limiter_prevents_clipping() {
    let sr = 48_000.0;
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 8, 128, &[]).unwrap();
    let sid = handle.register_sound(SoundBuffer::mono(vec![0.95; 4096], sr)).unwrap();
    for _ in 0..8 {
        handle.play(sid, PlayParams { gain: 1.0, ..PlayParams::default() }).unwrap();
    }
    let mut out = vec![0.0f32; 2048 * 2];
    mixer.render(&mut out);
    let ceil = db_to_amp(-0.5) + 1e-3;
    let peak = out.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
    assert!(peak > 0.5 && peak <= ceil, "peak={peak} ceil={ceil}");
}

#[test]
fn bus_meters_and_sidechain_ducking() {
    let sr = 48_000.0;
    let buses = [
        BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] },
        BusDesc { name: "speech".into(), parent: 0, gain: 1.0, sends: vec![] },
        BusDesc { name: "music".into(), parent: 0, gain: 1.0, sends: vec![] },
    ];
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 8, 128, &buses).unwrap();
    let tone: Vec<f32> = (0..4096).map(|i| 0.5 * sin(TAU * 440.0 * i as f32 / sr)).collect();
    let sid = handle.register_sound(SoundBuffer::mono(tone, sr).with_loop(0, 4096)).unwrap();
    handle.play(sid, PlayParams { bus: 2, gain: 1.0, looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 1024 * 2];
    mixer.render(&mut out);
    let (peak_dry, rms_dry) = handle.bus_meter(2);
    assert!(peak_dry > 0.3 && rms_dry > 0.2, "meter={peak_dry},{rms_dry}");

    // Sidechain compressor on music bus keyed by speech bus.
    let sc = EffectDesc::Compressor {
        threshold_db: -24.0, ratio: 12.0, attack_ms: 1.0, release_ms: 50.0,
        makeup_db: 0.0, sidechain_bus: Some(1),
    };
    handle.set_bus_effect(2, 0, &sc).unwrap();
    handle.play(sid, PlayParams { bus: 1, gain: 1.0, looping: true, ..PlayParams::default() }).unwrap();
    mixer.render(&mut out);
    let (_, rms_ducked) = handle.bus_meter(2);
    assert!(rms_ducked < rms_dry * 0.5, "dry={rms_dry} ducked={rms_ducked}");
}

#[test]
fn bus_fx_live_swap_no_click_and_gc() {
    let sr = 48_000.0;
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 4, 128, &[]).unwrap();
    let sine: Vec<f32> = (0..4096).map(|i| 0.4 * sin(TAU * 220.0 * i as f32 / sr)).collect();
    let sid = handle.register_sound(SoundBuffer::mono(sine, sr).with_loop(0, 4096)).unwrap();
    handle.play(sid, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    let mut buf = vec![0.0f32; 1024 * 2];
    mixer.render(&mut buf);
    let fx1 = EffectDesc::Filter { kind: FilterKind::LowPass, freq_hz: 1500.0, q: 0.707, gain_db: 0.0 };
    let fx2 = EffectDesc::Distortion { mode: DistortionMode::SoftClip, drive: 2.0, tone_hz: 4000.0, wet: 0.5 };
    handle.set_bus_effect(0, 1, &fx1).unwrap();
    mixer.render(&mut buf);
    handle.set_bus_effect(0, 1, &fx2).unwrap();
    mixer.render(&mut buf);
    let mut max_step = 0.0f32;
    for i in 1..1024 {
        max_step = max_step.max((buf[i * 2] - buf[(i - 1) * 2]).abs());
    }
    assert!(max_step < 0.12, "click during live FX swap: {max_step}");
    assert!(handle.collect_garbage() >= 1);
}

#[test]
fn multichannel_stereo_sinc_preserves_channels() {
    let sr = 48_000.0;
    let mut interleaved = Vec::with_capacity(2048 * 2);
    for i in 0..2048 {
        interleaved.push(0.6 * sin(TAU * 440.0 * i as f32 / sr));
        interleaved.push(0.0); // Right channel strictly silent.
    }
    let buf = SoundBuffer { samples: interleaved, channels: 2, sample_rate: sr, loop_start: 0, loop_end: 2048 };
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 4, 128, &[]).unwrap();
    let sid = handle.register_sound(buf).unwrap();
    handle.play(sid, PlayParams { pitch: 1.25, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 1024 * 2];
    mixer.render(&mut out);
    assert!(sine_rms(&out, 2, 0) > 0.25 && sine_rms(&out, 2, 1) < 1e-4);
}

#[test]
fn live_hrtf_music_and_synth_stream_in_mixer() {
    let sr = 48_000.0;
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 8, 128, &[]).unwrap();
    let patch = SynthPreset::UiConfirm.patch(9);
    let offline = patch.render_mono(sr);
    let sp = Voice3D { position: Vec3::new(3.0, 0.0, 0.0), ..Voice3D::default() };
    handle.play_stream(
        Box::new(patch.stream(sr)),
        PlayParams { hrtf: true, spatial: Some(sp), ..PlayParams::default() },
    ).unwrap();
    let mut out = vec![0.0f32; 2048 * 2];
    mixer.render(&mut out);
    assert!(sine_rms(&out, 2, 1) > sine_rms(&out, 2, 0) * 1.15);
    assert!(offline.len() > 100);

    // Attach MusicDirector and queue beat-quantized cue change inside Mixer.
    let mut dir = MusicDirector::new(sr, 120.0, 4);
    let cue_a = Arc::new(SoundBuffer::mono(vec![0.15; 48_000], sr));
    let cue_b = Arc::new(SoundBuffer::mono(vec![0.6; 48_000], sr));
    let c0 = dir.add_cue(MusicCue { layers: vec![MusicLayer::new(cue_a, 0.0, 0.5)] });
    let c1 = dir.add_cue(MusicCue { layers: vec![MusicLayer::new(cue_b, 0.0, 0.5)] });
    dir.intensity = 1.0;
    dir.queue_cue(c0, Quantize::Immediate, 0.0);
    handle.send(Command::AttachMusic { bus: 0, music: Box::new(dir) }).unwrap();
    let mut blk = vec![0.0f32; 24_000 * 2];
    mixer.render(&mut blk);
    let rms_a = sine_rms(&blk[12_000..], 2, 0);
    handle.send(Command::MusicQueueCue { cue: c1, quantize: Quantize::Immediate, fade_sec: 0.01 }).unwrap();
    mixer.render(&mut blk);
    let rms_b = sine_rms(&blk[12_000..], 2, 0);
    assert!(rms_b > rms_a * 2.0, "a={rms_a} b={rms_b}");
}

#[test]
fn spsc_ring_multithreaded_100k_messages() {
    let (mut tx, mut rx) = spsc_ring::<u32>(64);
    let count = 100_000u32;
    let prod = std::thread::spawn(move || {
        let mut i = 0u32;
        while i < count {
            if tx.push(i).is_ok() { i += 1; } else { std::thread::yield_now(); }
        }
    });
    let mut got = 0u32;
    while got < count {
        if let Some(v) = rx.pop() {
            assert_eq!(v, got);
            got += 1;
        } else {
            std::thread::yield_now();
        }
    }
    prod.join().unwrap();
}

#[test]
fn conv_reverb_matches_direct_fir_on_random_signal() {
    let mut rng = Rng::new(314);
    let ir: Vec<f32> = (0..180).map(|i| rng.range(-0.4, 0.4) * (1.0 - i as f32 / 180.0)).collect();
    let input: Vec<f32> = (0..256).map(|_| rng.range(-0.5, 0.5)).collect();
    let mut conv = ConvReverb::new(&ir, 64).unwrap();
    conv.wet = 1.0;
    let mut actual = input.clone();
    for blk in 0..4 {
        conv.process_block(&mut actual[blk * 64..(blk + 1) * 64]);
    }
    for n in 0..256 {
        let mut ref_s = 0.0f32;
        for k in 0..ir.len() {
            if n >= k { ref_s += input[n - k] * ir[k]; }
        }
        assert!((actual[n] - ref_s).abs() < 1e-3, "n={n}: {} vs {ref_s}", actual[n]);
    }
}

#[test]
fn delay_chorus_distortion_and_voice_priority_stealing() {
    let sr = 48_000.0;
    let mut delay = StereoDelay::new(sr, 0.2);
    delay.delay_samples = 100;
    delay.feedback = 0.5;
    delay.damping = 0.0;
    delay.wet = 1.0;
    let mut imp = vec![0.0f32; 250];
    for (i, slot) in imp.iter_mut().enumerate() {
        let x = if i == 0 { 1.0 } else { 0.0 };
        *slot = delay.process_stereo(x, 0.0).0;
    }
    assert!((imp[100] - 1.0).abs() < 1e-3 && (imp[200] - 0.0).abs() < 1e-3);

    let mut chorus = Chorus::new(sr);
    let mut diff = 0.0f32;
    for i in 0..4000 {
        let x = sin(TAU * 440.0 * i as f32 / sr);
        let (l, r) = chorus.process_stereo(x, x);
        if i > 2000 { diff += (l - r).abs(); }
    }
    assert!(diff > 50.0);

    for mode in [
        DistortionMode::SoftClip, DistortionMode::HardClip,
        DistortionMode::Wavefold, DistortionMode::BitCrush,
    ] {
        let mut d = Distortion::new(mode, 4.0, sr, 8000.0);
        let out = d.process(0.9);
        assert!(out.is_finite() && out.abs() <= 4.0);
    }

    // Priority protection: low-priority voice cannot steal slot from high-priority voice.
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 1, 64, &[]).unwrap();
    let s_hi = handle.register_sound(SoundBuffer::mono(vec![0.8; 2048], sr)).unwrap();
    let s_lo = handle.register_sound(SoundBuffer::mono(vec![0.05; 2048], sr)).unwrap();
    handle.play(s_hi, PlayParams { priority: 250, ..PlayParams::default() }).unwrap();
    handle.play(s_lo, PlayParams { priority: 10, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    mixer.render(&mut out);
    assert!(sine_rms(&out[256 * 2..], 2, 0) > 0.45);
}

#[test]
fn curves_cones_zones_adsr_svf_and_noise_tilt() {
    let lin = DistanceCurve::Linear { min_dist: 2.0, max_dist: 10.0 };
    assert!((lin.gain(6.0) - 0.5).abs() < 1e-5 && lin.gain(15.0) == 0.0);
    let inv = DistanceCurve::InverseClamped { min_dist: 1.0, max_dist: 20.0, rolloff: 1.0 };
    assert!((inv.gain(3.0) - 1.0 / 3.0).abs() < 1e-4);
    let exp_c = DistanceCurve::Exponential { min_dist: 1.0, rolloff: 2.0 };
    assert!((exp_c.gain(2.0) - 0.25).abs() < 1e-4);
    let cust = DistanceCurve::Custom(vec![(0.0, 1.0), (10.0, 0.0)]);
    assert!((cust.gain(5.0) - 0.5).abs() < 1e-4);

    let cone = SoundCone { inner_angle: 1.0, outer_angle: 2.0, outer_gain: 0.2, outer_lpf_hz: 1000.0 };
    assert_eq!(cone.evaluate(-Vec3::Z, -Vec3::Z).0, 1.0);
    assert!((cone.evaluate(-Vec3::Z, Vec3::Z).0 - 0.2).abs() < 1e-5);

    let z = ReverbZone {
        bounds: aero_math::Aabb::around(Vec3::ZERO, Vec3::ONE),
        fade_distance: 2.0, send_bus: 1, weight: 0.8, priority: 0,
    };
    assert!((z.blend_at(Vec3::ZERO) - 0.8).abs() < 1e-5);
    assert!((z.blend_at(Vec3::new(2.0, 0.0, 0.0)) - 0.4).abs() < 1e-5);
    assert_eq!(z.blend_at(Vec3::new(5.0, 0.0, 0.0)), 0.0);

    let mut env = Adsr::new(0.01, 0.02, 0.5, 0.02);
    env.trigger();
    let mut peak = 0.0f32;
    for _ in 0..800 { peak = peak.max(env.next(48_000.0)); }
    assert!(peak > 0.99);
    env.release_gate();
    let mid = env.next(48_000.0);
    env.trigger();
    assert!(env.next(48_000.0) >= mid);

    let mut svf_bp = Svf::default();
    let g_fc = measure_tone_gain(|x| svf_bp.process(x, SvfMode::BandPass, 1500.0, 4.0, 48_000.0), 48_000.0, 1500.0);
    let g_lo = measure_tone_gain(|x| svf_bp.process(x, SvfMode::BandPass, 1500.0, 4.0, 48_000.0), 48_000.0, 150.0);
    assert!(g_fc > g_lo * 5.0);

    // Pink and brown noise put more energy in low frequencies than white noise.
    let band_ratio = |kind: NoiseKind| {
        let mut ng = NoiseGen::new(11);
        let mut lp = Biquad::bypass();
        lp.configure(FilterKind::LowPass, 48_000.0, 1000.0, 0.707, 0.0);
        let (mut lo, mut all) = (0.0f32, 0.0f32);
        for _ in 0..8000 {
            let s = ng.next(kind);
            let ls = lp.process(s);
            lo += ls * ls;
            all += s * s;
        }
        lo / all.max(1e-6)
    };
    let (rw, rp, rb) = (band_ratio(NoiseKind::White), band_ratio(NoiseKind::Pink), band_ratio(NoiseKind::Brown));
    assert!(rp > rw * 1.5 && rb > rp * 1.3, "w={rw} p={rp} b={rb}");
}

#[test]
fn loop_points_and_seek_accuracy() {
    let sr = 48_000.0;
    let mut ramp = Vec::with_capacity(200);
    for i in 0..200 { ramp.push(i as f32 / 200.0); }
    let sid_buf = SoundBuffer::mono(ramp, sr).with_loop(100, 150);
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 2, 64, &[]).unwrap();
    let sid = handle.register_sound(sid_buf).unwrap();
    let vid = handle.play(sid, PlayParams { looping: true, start_frame: 110, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    mixer.render(&mut out);
    // Skip 96-sample master limiter lookahead + 64-sample start fade.
    for i in 180..512 {
        let s = out[i * 2];
        assert!(s >= 0.25 && s <= 0.9, "i={i} s={s}");
    }
    handle.send(Command::Seek { id: vid, frame: 100 }).unwrap();
    mixer.render(&mut out);
    assert!(out.iter().all(|s| s.is_finite()));
}

#[test]
fn long_run_2000_blocks_stress() {
    let sr = 48_000.0;
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 16, 64, &[]).unwrap();
    let pcm = SynthPreset::Wind.patch(3).render_mono(sr);
    let sid = handle.register_sound(SoundBuffer::mono(pcm, sr).with_loop(0, 8192)).unwrap();
    handle.play(sid, PlayParams { looping: true, gain: 0.3, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 64 * 2];
    for b in 0..2000 {
        if b % 250 == 0 {
            let fx = EffectDesc::Filter {
                kind: FilterKind::LowPass, freq_hz: 600.0 + b as f32, q: 0.9, gain_db: 0.0,
            };
            let _ = handle.set_bus_effect(0, 1, &fx);
            let _ = handle.collect_garbage();
        }
        mixer.render(&mut out);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.01));
    }
}

#[test]
fn surround_pan_gains_preserve_power() {
    for layout in [ChannelLayout::Stereo, ChannelLayout::Quad, ChannelLayout::Surround51, ChannelLayout::Surround71] {
        for k in 0..8 {
            let az = -aero_math::PI + k as f32 * (aero_math::TAU / 8.0);
            let g = pan_gains(layout, az, 0.0);
            let pwr: f32 = g.iter().map(|v| v * v).sum();
            assert!((pwr - 1.0).abs() < 0.05, "{layout:?} az={az} pwr={pwr}");
        }
    }
}

#[test]
fn doppler_approaching_and_receding_symmetry() {
    let app = compute_doppler(Vec3::new(0.0, 0.0, -10.0), Vec3::ZERO, Vec3::new(0.0, 0.0, 34.3), 343.0, 1.0);
    let rec = compute_doppler(Vec3::new(0.0, 0.0, -10.0), Vec3::ZERO, Vec3::new(0.0, 0.0, -34.3), 343.0, 1.0);
    assert!((app - 343.0 / (343.0 - 34.3)).abs() < 1e-3);
    assert!((rec - 343.0 / (343.0 + 34.3)).abs() < 1e-3);
    assert!((compute_doppler(Vec3::X, Vec3::ZERO, Vec3::X * 500.0, 343.0, 1.0) - (2.0 / 3.0)).abs() < 1e-3);
}

#[test]
fn spherical_hrtf_ir_symmetry_and_delay() {
    let hrtf = SphericalHrtf::new(64, 48_000.0);
    let (l_r, r_r) = hrtf.generate(aero_math::PI * 0.5, 0.0, 0.0875);
    let (l_l, r_l) = hrtf.generate(-aero_math::PI * 0.5, 0.0, 0.0875);
    for i in 0..64 {
        assert!((l_r[i] - r_l[i]).abs() < 1e-4 && (r_r[i] - l_l[i]).abs() < 1e-4);
    }
    let pk = |ir: &[f32]| ir.iter().enumerate().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap()).unwrap().0;
    assert!(pk(&l_r) > pk(&r_r));
}

#[test]
fn music_stinger_ducks_and_retires_cleanly() {
    let mut dir = MusicDirector::new(48_000.0, 120.0, 4);
    let bed = Arc::new(SoundBuffer::mono(vec![0.8; 48_000], 48_000.0));
    let sting = Arc::new(SoundBuffer::mono(vec![0.1; 1000], 48_000.0));
    let c0 = dir.add_cue(MusicCue { layers: vec![MusicLayer::new(bed, 0.0, 0.1)] });
    dir.intensity = 1.0;
    dir.queue_cue(c0, Quantize::Immediate, 0.0);
    dir.queue_stinger(sting, Quantize::Immediate, 0.25);
    let mut buf = vec![0.0f32; 2000 * 2];
    dir.render_stereo(&mut buf);
    assert!(buf[500 * 2].abs() < 0.45);
    assert_eq!(dir.collect_garbage(), 1);
}

#[test]
fn bus_mute_and_send_routing() {
    let sr = 48_000.0;
    let buses = [
        BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] },
        BusDesc { name: "aux".into(), parent: 0, gain: 1.0, sends: vec![] },
        BusDesc { name: "sfx".into(), parent: 0, gain: 1.0, sends: vec![(1, 0.5)] },
    ];
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &buses).unwrap();
    let sid = handle.register_sound(SoundBuffer::mono(vec![0.5; 2048], sr)).unwrap();
    handle.play(sid, PlayParams { bus: 2, gain: 0.8, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 256 * 2];
    mixer.render(&mut out);
    assert!(handle.bus_meter(1).1 > 0.05);
    handle.send(Command::SetBusMute { bus: 0, muted: true }).unwrap();
    mixer.render(&mut out);
    assert!(sine_rms(&out, 2, 0) < 0.2);
}

#[test]
fn limiter_clamps_sudden_impulse_under_ceiling() {
    let mut lim = Limiter::new(48_000.0, -6.0, 2.0, 30.0);
    let ceil = db_to_amp(-6.0) + 1e-4;
    for i in 0..500 {
        let x = if i == 100 { 8.0 } else { 0.1 };
        let (l, r) = lim.process_stereo(x, -x);
        assert!(l.abs() <= ceil && r.abs() <= ceil, "i={i} l={l} ceil={ceil}");
    }
}

#[test]
fn reverb_zone_blend_normalizes_overlap() {
    let z1 = ReverbZone {
        bounds: aero_math::Aabb::around(Vec3::ZERO, Vec3::ONE),
        fade_distance: 2.0, send_bus: 1, weight: 0.8, priority: 0,
    };
    let z2 = ReverbZone {
        bounds: aero_math::Aabb::around(Vec3::ZERO, Vec3::ONE),
        fade_distance: 2.0, send_bus: 2, weight: 0.8, priority: 1,
    };
    let mut out = Vec::new();
    blend_reverb_zones(&[z1, z2], Vec3::ZERO, &mut out);
    let sum: f32 = out.iter().map(|&(_, w)| w).sum();
    assert!((sum - 1.0).abs() < 1e-5 && out.len() == 2);
}

#[test]
fn synth_fm_modulation_adds_sidebands() {
    let mut base = SynthPreset::UiConfirm.patch(1);
    base.wave = Waveform::Sine;
    base.end_freq = base.base_freq;
    base.fm_index = 0.0;
    let pure = base.render_mono(48_000.0);
    base.fm_index = 3.0;
    let fm = base.render_mono(48_000.0);
    let mut diff = 0.0f32;
    for i in 0..pure.len().min(fm.len()) { diff += (pure[i] - fm[i]).abs(); }
    assert!(diff > 50.0);
}

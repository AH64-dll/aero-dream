//! Signal-measurement and reference-comparison tests for `aero-audio`.
use crate::*;
use aero_math::{cos, sin, Vec3, PI, TAU};

fn dft_reference(re_in: &[f32], im_in: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let n = re_in.len();
    let mut re = vec![0.0f32; n];
    let mut im = vec![0.0f32; n];
    for k in 0..n {
        let mut sr = 0.0f32;
        let mut si = 0.0f32;
        for t in 0..n {
            let ang = -TAU * (k * t) as f32 / n as f32;
            let (c, s) = (cos(ang), sin(ang));
            sr += re_in[t] * c - im_in[t] * s;
            si += re_in[t] * s + im_in[t] * c;
        }
        re[k] = sr;
        im[k] = si;
    }
    (re, im)
}

fn measure_gain(bq: &mut Biquad, sr: f32, freq: f32) -> f32 {
    bq.reset();
    let n = 4096;
    let mut out_sq = 0.0f32;
    let mut in_sq = 0.0f32;
    for i in 0..n {
        let x = sin(TAU * freq * i as f32 / sr);
        let y = bq.process(x);
        if i >= 1024 {
            in_sq += x * x;
            out_sq += y * y;
        }
    }
    (out_sq / in_sq.max(1e-8)).sqrt()
}

#[test]
fn fft_matches_slow_dft_on_random_input() {
    let mut rng = aero_math::Rng::new(0xBEEF);
    for size in [16, 32, 64, 128] {
        let re0: Vec<f32> = (0..size).map(|_| rng.range(-1.0, 1.0)).collect();
        let im0: Vec<f32> = (0..size).map(|_| rng.range(-1.0, 1.0)).collect();
        let (ref_re, ref_im) = dft_reference(&re0, &im0);
        let plan = FftPlan::new(size).unwrap();
        let (mut re, mut im) = (re0.clone(), im0.clone());
        plan.transform(&mut re, &mut im, false);
        for k in 0..size {
            assert!((re[k] - ref_re[k]).abs() < 1e-3, "re mismatch size={size} k={k}");
            assert!((im[k] - ref_im[k]).abs() < 1e-3, "im mismatch size={size} k={k}");
        }
    }
}

#[test]
fn fft_rejects_non_power_of_two() {
    assert!(FftPlan::new(0).is_none());
    assert!(FftPlan::new(1).is_none());
    assert!(FftPlan::new(12).is_none());
    assert!(FftPlan::new(100).is_none());
}

#[test]
fn all_eight_biquad_modes_match_measured_sine_response() {
    let sr = 48_000.0;
    let cases = [
        (FilterKind::LowPass, 1000.0, 0.707, 0.0, [100.0, 1000.0, 8000.0]),
        (FilterKind::HighPass, 1000.0, 0.707, 0.0, [100.0, 1000.0, 8000.0]),
        (FilterKind::BandPass, 1500.0, 2.0, 0.0, [200.0, 1500.0, 8000.0]),
        (FilterKind::Notch, 1500.0, 3.0, 0.0, [200.0, 1500.0, 8000.0]),
        (FilterKind::LowShelf, 400.0, 0.707, 6.0, [80.0, 400.0, 6000.0]),
        (FilterKind::HighShelf, 4000.0, 0.707, -6.0, [200.0, 4000.0, 12000.0]),
        (FilterKind::Peaking, 2000.0, 2.0, 9.0, [200.0, 2000.0, 10000.0]),
        (FilterKind::AllPass, 1000.0, 1.0, 0.0, [200.0, 1000.0, 8000.0]),
    ];
    for (kind, fc, q, gain, freqs) in cases {
        let mut bq = Biquad::bypass();
        bq.configure(kind, sr, fc, q, gain);
        for &f in &freqs {
            let expected = bq.magnitude(sr, f);
            let measured = measure_gain(&mut bq, sr, f);
            assert!(
                (measured - expected).abs() < 0.04,
                "{kind:?} @{f}Hz expected={expected:.3} measured={measured:.3}"
            );
        }
    }
}

#[test]
fn biquad_allpass_has_unity_gain_and_shifts_phase() {
    let sr = 48_000.0;
    let mut ap = Biquad::bypass();
    ap.configure(FilterKind::AllPass, sr, 1000.0, 0.707, 0.0);
    for f in [100.0, 500.0, 1000.0, 5000.0, 15000.0] {
        assert!((ap.magnitude(sr, f) - 1.0).abs() < 1e-4);
    }
    let mut max_diff = 0.0f32;
    for i in 0..2000 {
        let x = sin(TAU * 1000.0 * i as f32 / sr);
        let y = ap.process(x);
        if i > 500 { max_diff = max_diff.max((y - x).abs()); }
    }
    assert!(max_diff > 0.5, "allpass failed to shift phase: max_diff={max_diff}");
}

#[test]
fn sinc_passband_flat_and_rejects_alias_above_nyquist() {
    let sr = 48_000.0;
    let sinc = SincTable::default();
    let src: Vec<f32> = (0..4096).map(|i| sin(TAU * 1000.0 * i as f32 / sr)).collect();
    let mut sq = 0.0f32;
    let mut ref_sq = 0.0f32;
    for i in 200..2000 {
        let cur = i as f64 * 1.0;
        let y = sinc.sample_mono(&src, cur, 0, false, 0, src.len());
        sq += y * y;
        ref_sq += src[i] * src[i];
    }
    let ratio = (sq / ref_sq).sqrt();
    assert!((ratio - 1.0).abs() < 0.02, "passband ratio={ratio}");

    // High tone at 18 kHz resampled down by 4x (step = 4) must be strongly attenuated by band 2.
    let hi: Vec<f32> = (0..4096).map(|i| sin(TAU * 18_000.0 * i as f32 / sr)).collect();
    let band = sinc.band_for_step(4.0);
    let mut hi_sq = 0.0f32;
    for i in 64..512 {
        let y = sinc.sample_mono(&hi, i as f64 * 4.0, band, false, 0, hi.len());
        hi_sq += y * y;
    }
    let hi_rms = (hi_sq / 448.0).sqrt();
    assert!(hi_rms < 0.05, "alias tone leaked through sinc band {band}: rms={hi_rms}");
}

#[test]
fn db_amp_roundtrip_and_sanitize_extremes() {
    for db in [-60.0, -24.0, -6.0, 0.0, 6.0, 12.0] {
        let a = db_to_amp(db);
        assert!((amp_to_db(a) - db).abs() < 1e-3);
    }
    assert_eq!(sanitize(f32::NAN, 1.0), 0.0);
    assert_eq!(sanitize(f32::INFINITY, 1.0), 0.0);
    assert_eq!(sanitize(1e-30, 1.0), 0.0);
    assert_eq!(sanitize(9.0, 2.0), 2.0);
    assert_eq!(sanitize(-9.0, 2.0), -2.0);
}

#[test]
fn default_master_limiter_caps_sum_of_loud_voices() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 16, 128, &[]).unwrap();
    let sid = h.register_sound(SoundBuffer::mono(vec![0.9; 2048], sr).with_loop(0, 2048)).unwrap();
    for _ in 0..8 {
        h.play(sid, PlayParams { looping: true, gain: 1.0, ..PlayParams::default() }).unwrap();
    }
    let mut out = vec![0.0f32; 1024 * 2];
    m.render(&mut out);
    let ceil = db_to_amp(-0.5) + 1e-3;
    let peak = out.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(peak <= ceil && peak > 0.5, "default limiter failed: peak={peak} ceil={ceil}");
}

#[test]
fn limiter_lookahead_prevents_overshoot_and_recovers() {
    let sr = 48_000.0;
    let mut lim = Limiter::new(sr, -6.0, 2.0, 20.0);
    let ceil = db_to_amp(-6.0) + 1e-4;
    for i in 0..500 {
        let x = if i == 150 { 4.0 } else { 0.1 };
        let (l, r) = lim.process_stereo(x, -x);
        assert!(l.abs() <= ceil && r.abs() <= ceil, "overshoot at {i}: {l} {r}");
    }
    let mut steady = 0.0f32;
    for _ in 0..4000 {
        steady = lim.process_stereo(0.1, 0.1).0;
    }
    assert!((steady - 0.1).abs() < 0.01, "limiter did not recover: steady={steady}");
}

#[test]
fn conv_reverb_matches_direct_fir_convolution() {
    let mut rng = aero_math::Rng::new(77);
    let ir: Vec<f32> = (0..180).map(|_| rng.range(-0.2, 0.2)).collect();
    let input: Vec<f32> = (0..512).map(|_| rng.range(-0.5, 0.5)).collect();
    let mut expected = vec![0.0f32; input.len()];
    for n in 0..input.len() {
        let mut s = 0.0f32;
        for k in 0..ir.len() {
            if n >= k { s += input[n - k] * ir[k]; }
        }
        expected[n] = s;
    }
    let mut conv = ConvReverb::new(&ir, 64).unwrap();
    conv.wet = 1.0;
    let mut got = input.clone();
    conv.process_block(&mut got);
    for n in 0..input.len() {
        assert!((got[n] - expected[n]).abs() < 1e-3, "n={n}: got={} exp={}", got[n], expected[n]);
    }
}

#[test]
fn conv_reverb_rejects_bad_params() {
    assert!(ConvReverb::new(&[], 64).is_none());
    assert!(ConvReverb::new(&[1.0], 63).is_none());
    assert!(ConvReverb::new(&[1.0], 8).is_none());
}

#[test]
fn fdn_reverb_decays_near_target_rt60() {
    let sr = 48_000.0;
    let rt60 = 0.8f32;
    let mut rev = FdnReverb::new(sr, 1.0, rt60);
    rev.wet = 1.0;
    rev.set_damping(0.0);
    let n = (sr * 1.1) as usize;
    let mut e_early = 0.0f32;
    let mut e_late = 0.0f32;
    for i in 0..n {
        let x = if i == 0 { 1.0 } else { 0.0 };
        let (l, r) = rev.process_stereo(x, x);
        let p = l * l + r * r;
        if (4800..9600).contains(&i) { e_early += p; }
        if (43200..48000).contains(&i) { e_late += p; }
    }
    let db_drop = amp_to_db((e_late / e_early.max(1e-12)).sqrt());
    assert!(db_drop < -30.0 && db_drop > -85.0, "unexpected FDN decay db_drop={db_drop}");
}

#[test]
fn delay_places_echo_at_exact_tap_and_ping_pongs() {
    let sr = 1000.0;
    let mut d = StereoDelay::new(sr, 0.5);
    d.set_params(0.05, 0.08, 0.5, 1.0, true);
    let mut out_l = Vec::new();
    let mut out_r = Vec::new();
    for i in 0..200 {
        let x = if i == 0 { 1.0 } else { 0.0 };
        let (l, r) = d.process_stereo(x, 0.0);
        out_l.push(l);
        out_r.push(r);
    }
    assert!(out_l[50].abs() > 0.9, "first left tap missing");
    assert!(out_r[50 + 80].abs() > 0.1, "ping-pong right tap missing");
}

#[test]
fn chorus_produces_stereo_modulation_difference() {
    let sr = 48_000.0;
    let mut ch = Chorus::new(sr, 2.0, 3.0, 0.5);
    let mut diff_sq = 0.0f32;
    for i in 0..8000 {
        let x = sin(TAU * 440.0 * i as f32 / sr);
        let (l, r) = ch.process_stereo(x, x);
        if i > 2000 { diff_sq += (l - r) * (l - r); }
    }
    assert!(diff_sq > 10.0, "chorus did not decorrelate L/R: {diff_sq}");
}

#[test]
fn distortion_modes_stay_bounded_and_add_harmonics() {
    let sr = 48_000.0;
    for mode in [
        DistortionMode::SoftClip,
        DistortionMode::HardClip,
        DistortionMode::Wavefold,
        DistortionMode::BitCrush,
    ] {
        let mut d = Distortion::new(mode, 6.0, 1.0);
        let mut out = vec![0.0f32; 1024];
        for (i, s) in out.iter_mut().enumerate() {
            *s = d.process_sample(sin(TAU * 300.0 * i as f32 / sr) * 0.8);
            assert!(s.is_finite() && s.abs() <= 1.01, "{mode:?} out of bounds: {s}");
        }
    }
    let mut hard = Distortion::new(DistortionMode::HardClip, 5.0, 1.0);
    assert!((hard.process_sample(0.5) - 1.0).abs() < 1e-5);
}

#[test]
fn compressor_ratio_matches_gain_reduction_curve() {
    let sr = 48_000.0;
    let mut c = Compressor::new(sr, -20.0, 4.0, 0.5, 50.0);
    c.knee_db = 0.0;
    let inp = db_to_amp(-4.0); // 16 dB over threshold -> 12 dB GR at 4:1
    for _ in 0..2000 {
        let _ = c.process_sample(inp, inp);
    }
    let gr = c.current_gain_reduction_db();
    assert!((gr + 12.0).abs() < 0.8, "expected ~-12 dB GR, got {gr}");
}

#[test]
fn ducker_attenuates_when_key_present_only() {
    let sr = 48_000.0;
    let mut d = Ducker::new(sr, -20.0, 18.0, 1.0, 40.0);
    let mut out_no_key = 0.0f32;
    for _ in 0..500 { out_no_key = d.process_stereo(0.5, 0.5, 0.0, 0.0).0; }
    assert!((out_no_key - 0.5).abs() < 0.01);
    let mut out_key = 0.0f32;
    for _ in 0..2000 { out_key = d.process_stereo(0.5, 0.5, 0.9, 0.9).0; }
    assert!(out_key < 0.25, "ducker did not duck: {out_key}");
}

#[test]
fn doppler_symmetry_and_mach_clamp() {
    let approach = compute_doppler(Vec3::Z, Vec3::ZERO, Vec3::new(0.0, 0.0, -34.3), 343.0, 1.0);
    let recede = compute_doppler(Vec3::Z, Vec3::ZERO, Vec3::new(0.0, 0.0, 34.3), 343.0, 1.0);
    assert!((approach - 343.0 / (343.0 - 34.3)).abs() < 1e-4);
    assert!((recede - 343.0 / (343.0 + 34.3)).abs() < 1e-4);
    // Velocity clamped to 0.5*c -> max receding ratio is 1/1.5 = 2/3.
    let extreme = compute_doppler(Vec3::Z, Vec3::ZERO, Vec3::new(0.0, 0.0, 500.0), 343.0, 1.0);
    assert!((extreme - 2.0 / 3.0).abs() < 1e-4, "extreme={extreme}");
}

#[test]
fn surround_pan_conserves_equal_power() {
    for layout in [
        ChannelLayout::Stereo,
        ChannelLayout::Quad,
        ChannelLayout::Surround51,
        ChannelLayout::Surround71,
    ] {
        for i in 0..16 {
            let az = -PI + TAU * i as f32 / 16.0;
            let g = pan_gains(layout, az, 0.0);
            let pwr: f32 = g.iter().map(|x| x * x).sum();
            assert!((pwr - 1.0).abs() < 0.05, "{layout:?} az={az} pwr={pwr}");
        }
    }
}

#[test]
fn distance_curves_and_cone_attenuation() {
    let lin = DistanceCurve::Linear { min_dist: 2.0, max_dist: 10.0 };
    assert!((lin.gain(1.0) - 1.0).abs() < 1e-5);
    assert!((lin.gain(6.0) - 0.5).abs() < 1e-5);
    assert!((lin.gain(12.0) - 0.0).abs() < 1e-5);

    let inv = DistanceCurve::InverseClamped { min_dist: 1.0, max_dist: 20.0, rolloff: 1.0 };
    assert!((inv.gain(1.0) - 1.0).abs() < 1e-5);
    assert!((inv.gain(3.0) - 1.0 / 3.0).abs() < 1e-4);
    assert_eq!(inv.gain(20.0), 0.0);

    let cone = SoundCone { inner_angle: 0.5, outer_angle: 1.5, outer_gain: 0.2, outer_lpf_hz: 800.0 };
    let (gf, ff) = cone.evaluate(-Vec3::Z, -Vec3::Z);
    assert!((gf - 1.0).abs() < 1e-5 && ff > 19_000.0);
    let (gb, fb) = cone.evaluate(-Vec3::Z, Vec3::Z);
    assert!((gb - 0.2).abs() < 1e-5 && (fb - 800.0).abs() < 1.0);
}

#[test]
fn noise_spectral_tilt_white_pink_brown() {
    let n = 4096;
    let plan = FftPlan::new(n).unwrap();
    let tilt = |kind: NoiseKind| -> f32 {
        let mut g = NoiseGen::new(123);
        let mut re: Vec<f32> = (0..n).map(|_| g.next(kind)).collect();
        let mut im = vec![0.0; n];
        plan.transform(&mut re, &mut im, false);
        let lo: f32 = (4..40).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
        let hi: f32 = (600..1800).map(|k| re[k] * re[k] + im[k] * im[k]).sum();
        hi / lo.max(1e-8)
    };
    let (tw, tp, tb) = (tilt(NoiseKind::White), tilt(NoiseKind::Pink), tilt(NoiseKind::Brown));
    assert!(tw > tp * 2.0 && tp > tb * 2.0, "tilt order broken: w={tw} p={tp} b={tb}");
}

#[test]
fn adsr_reaches_peak_sustain_and_zero() {
    let sr = 1000.0;
    let mut env = Adsr::new(0.01, 0.05, 0.5, 0.05);
    env.trigger();
    let mut peak = 0.0f32;
    for _ in 0..20 { peak = peak.max(env.next(sr)); }
    assert!((peak - 1.0).abs() < 1e-4);
    for _ in 0..200 { env.next(sr); }
    assert!((env.next(sr) - 0.5).abs() < 0.02);
    env.release_gate();
    for _ in 0..400 { env.next(sr); }
    assert!(!env.is_active() && env.next(sr) == 0.0);
}

#[test]
fn svf_matches_low_band_high_frequency_selectivity() {
    let sr = 48_000.0;
    let rms_mode = |mode: SvfMode, freq: f32| -> f32 {
        let mut svf = Svf::default();
        let mut sq = 0.0f32;
        for i in 0..2048 {
            let y = svf.process(sin(TAU * freq * i as f32 / sr), mode, 1500.0, 2.0, sr);
            if i >= 512 { sq += y * y; }
        }
        (sq / 1536.0).sqrt()
    };
    assert!(rms_mode(SvfMode::LowPass, 200.0) > rms_mode(SvfMode::LowPass, 8000.0) * 5.0);
    assert!(rms_mode(SvfMode::HighPass, 8000.0) > rms_mode(SvfMode::HighPass, 200.0) * 5.0);
    assert!(rms_mode(SvfMode::BandPass, 1500.0) > rms_mode(SvfMode::BandPass, 200.0) * 3.0);
}

#[test]
fn music_clock_quantizes_strictly_forward_at_zero() {
    let clock = MusicClock::new(48_000.0, 120.0, 4);
    assert_eq!(clock.next_quantized_sample(0, Quantize::Immediate), 0);
    assert_eq!(clock.next_quantized_sample(0, Quantize::Beat), 24_000);
    assert_eq!(clock.next_quantized_sample(0, Quantize::Bar), 96_000);
    assert_eq!(clock.next_quantized_sample(24_001, Quantize::Beat), 48_000);
}

#[test]
fn synth_stream_matches_render_mono() {
    let sr = 48_000.0;
    let patch = SynthPreset::Impact.patch(99);
    let offline = patch.render_mono(sr);
    let mut stream = patch.stream(sr);
    let mut live = vec![0.0f32; offline.len() + 64];
    let n = stream.pull(&mut live);
    assert_eq!(n, offline.len());
    for i in 0..offline.len() {
        assert!((live[i] - offline[i]).abs() < 1e-6, "diff at {i}");
    }
}

#[test]
fn bus_meter_reports_exact_peak_and_rms_of_sine() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 256, &[]).unwrap();
    let pcm: Vec<f32> = (0..4096).map(|i| sin(TAU * 440.0 * i as f32 / sr) * 0.5).collect();
    let sid = h.register_sound(SoundBuffer::mono(pcm, sr).with_loop(0, 4096)).unwrap();
    h.play(sid, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 1024 * 2];
    m.render(&mut out);
    let (peak, rms) = h.bus_meter(0);
    // Mono centered with equal-power pan => L=R = 0.5 * sqrt(0.5) = 0.3536 peak, RMS = 0.25.
    assert!((peak - 0.3536).abs() < 0.03, "peak={peak}");
    assert!((rms - 0.25).abs() < 0.03, "rms={rms}");
}

#[test]
fn pitch_shift_looping_sine_matches_target_frequency() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 128, &[]).unwrap();
    let base = 480.0f32;
    let pcm: Vec<f32> = (0..1000).map(|i| sin(TAU * base * i as f32 / sr) * 0.3).collect();
    let sid = h.register_sound(SoundBuffer::mono(pcm, sr).with_loop(0, 1000)).unwrap();
    h.play(sid, PlayParams { looping: true, pitch: 2.0, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 2048 * 2];
    m.render(&mut out);
    // Count positive zero-crossings in left channel over last 1024 frames.
    let mut zc = 0usize;
    for f in 512..1536 {
        if out[(f - 1) * 2] <= 0.0 && out[f * 2] > 0.0 { zc += 1; }
    }
    let est_hz = zc as f32 * sr / 1024.0;
    assert!((est_hz - 960.0).abs() < 60.0, "expected ~960 Hz, got {est_hz}");
}

#[test]
fn hrtf_generate_produces_itd_lead_and_shadow() {
    let hrtf = SphericalHrtf::new(32, 48_000.0);
    let (l_ir, r_ir) = hrtf.generate(PI * 0.5, 0.0, 0.0875);
    let l_peak = l_ir.iter().enumerate().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap()).unwrap();
    let r_peak = r_ir.iter().enumerate().max_by(|a, b| a.1.abs().partial_cmp(&b.1.abs()).unwrap()).unwrap();
    assert!(l_peak.0 > r_peak.0, "far ear (L) must peak later than near ear (R)");
    assert!(r_peak.1.abs() > l_peak.1.abs(), "near ear (R) must be louder than far ear (L)");
}

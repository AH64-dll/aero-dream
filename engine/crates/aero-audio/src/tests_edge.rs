use super::*;
use aero_math::Vec3;

#[test]
fn click_free_start_stop_and_gain_jumps() {
    let sr = 48_000.0;
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 8, 64, &[]).unwrap();
    // Constant DC sound makes discontinuities obvious if micro-fades are broken.
    let sid = handle.register_sound(SoundBuffer::mono(vec![1.0; 2048], sr)).unwrap();
    let vid = handle.play(sid, PlayParams { gain: 0.8, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    mixer.render(&mut out);
    let mut max_step = 0.0f32;
    for i in 1..512 {
        max_step = max_step.max((out[i * 2] - out[(i - 1) * 2]).abs());
    }
    assert!(max_step < 0.05, "click on start: max_step={max_step}");

    handle.send(Command::SetGain { id: vid, gain: 0.0 }).unwrap();
    mixer.render(&mut out);
    for i in 1..512 {
        max_step = max_step.max((out[i * 2] - out[(i - 1) * 2]).abs());
    }
    assert!(max_step < 0.05, "click on gain change: max_step={max_step}");
}

#[test]
fn streams_virtual_voices_nan_and_ring_gc() {
    struct RampStream {
        pos: u32,
        limit: u32,
    }
    impl AudioStream for RampStream {
        fn pull(&mut self, out: &mut [f32]) -> usize {
            let mut n = 0;
            for s in out.iter_mut() {
                if self.pos >= self.limit { break; }
                *s = 0.25;
                self.pos += 1;
                n += 1;
            }
            n
        }
        fn sample_rate(&self) -> f32 { 48_000.0 }
    }

    let sr = 48_000.0;
    let buses = [
        BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] },
        BusDesc { name: "sfx".into(), parent: 0, gain: 0.8, sends: vec![] },
    ];
    assert!(Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[
        BusDesc { name: "bad".into(), parent: 0, gain: 1.0, sends: vec![] },
    ]).is_err());

    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &buses).unwrap();
    let stream = Box::new(RampStream { pos: 0, limit: 100 });
    handle.play_stream(stream, PlayParams { bus: 1, ..PlayParams::default() }).unwrap();
    let sid = handle.register_sound(SoundBuffer::mono(vec![0.5; 256], sr).with_loop(0, 256)).unwrap();
    let far = Voice3D { position: Vec3::new(1000.0, 0.0, 0.0), ..Voice3D::default() };
    let params = PlayParams { looping: true, spatial: Some(far), ..PlayParams::default() };
    let _vid = handle.play(sid, params).unwrap();
    let mut blk = vec![0.0f32; 64 * 2];
    for _ in 0..10 {
        mixer.render(&mut blk);
        assert!(blk.iter().all(|s| s.is_finite()));
    }
    assert!(handle.collect_garbage() >= 1);

    // Invalid NaN listener and empty sound buffer never panic or produce NaN.
    let empty_id = handle.register_sound(SoundBuffer::mono(vec![], sr)).unwrap();
    handle.play(empty_id, PlayParams::default()).unwrap();
    handle.send(Command::SetListener {
        listener: Listener {
            transform: aero_math::Affine::at(Vec3::splat(f32::NAN)),
            ..Listener::default()
        },
    }).unwrap();
    mixer.render(&mut blk);
    assert!(blk.iter().all(|s| s.is_finite()));
}

#[test]
fn sinc_resampler_preserves_dc_and_suppresses_high_freq_pitch_up() {
    let table = SincTable::default();
    let dc = vec![0.7f32; 128];
    let v = table.sample_mono(&dc, 64.37, 0, false, 0, 128);
    assert!((v - 0.7).abs() < 1e-4, "dc={v}");

    // Pitch-up 3x selects band >= 2, attenuating content above new Nyquist.
    let band = table.band_for_step(3.0);
    assert!(band >= 2);
    let hi: Vec<f32> = (0..256).map(|i| aero_math::sin(i as f32 * aero_math::PI * 0.85)).collect();
    let mut energy = 0.0f32;
    for i in 40..200 {
        let s = table.sample_mono(&hi, i as f64 + 0.25, band, false, 0, 256);
        energy += s * s;
    }
    let rms = (energy / 160.0).sqrt();
    assert!(rms < 0.15, "aliased rms too high: {rms}");
}

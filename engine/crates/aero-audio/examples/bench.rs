use aero_audio::{
    ChannelLayout, ConvReverb, DistanceCurve, FdnReverb, Mixer, PlayParams, SoundBuffer, SoundCone,
    SynthPreset, Voice3D,
};
use aero_math::{Quat, Vec3};
use std::time::Instant;

fn main() {
    let sr = 48_000.0;
    let (mut mixer, mut handle) = Mixer::new(sr, ChannelLayout::Stereo, 256, 256, &[]).unwrap();
    let pcm = SynthPreset::Impact.patch(7).render_mono(sr);
    let sid = handle.register_sound(SoundBuffer::mono(pcm, sr).with_loop(0, 16_000)).unwrap();
    for i in 0..256 {
        let ang = i as f32 * 0.0245;
        let sp = Voice3D {
            position: Vec3::new(aero_math::cos(ang) * 4.0, 0.0, aero_math::sin(ang) * 4.0),
            rotation: Quat::IDENTITY,
            velocity: Vec3::new(1.0, 0.0, 0.0),
            curve: DistanceCurve::default(),
            cone: SoundCone { inner_angle: 1.0, outer_angle: 2.5, outer_gain: 0.3, outer_lpf_hz: 2500.0 },
            spread: 0.1,
            occlusion: 0.3,
            obstruction: 0.1,
        };
        handle
            .play(sid, PlayParams { looping: true, gain: 0.05, pitch: 1.0 + (i % 5) as f32 * 0.03, spatial: Some(sp), ..PlayParams::default() })
            .unwrap();
    }

    // Warm up then render 1 second (48,000 stereo frames) and report % of one CPU core.
    let mut out = vec![0.0f32; 256 * 2];
    for _ in 0..4 { mixer.render(&mut out); }
    let blocks = 48_000 / 256;
    let t0 = Instant::now();
    for _ in 0..blocks {
        mixer.render(&mut out);
    }
    let elapsed = t0.elapsed().as_secs_f64();
    let audio_sec = (blocks * 256) as f64 / sr as f64;
    println!(
        "256 3D voices + occlusion/cone filters at 48 kHz: {:.2} ms for {:.2} s ({:.2}% of one core)",
        elapsed * 1000.0, audio_sec, (elapsed / audio_sec) * 100.0
    );

    let mut fdn = FdnReverb::new(sr, 1.2, 2.0);
    let t0 = Instant::now();
    for _ in 0..48_000 { let _ = fdn.process_stereo(0.1, -0.1); }
    println!("FDN reverb 1s stereo: {:.2} ms ({:.2}% core)", t0.elapsed().as_secs_f64() * 1000.0, t0.elapsed().as_secs_f64() * 100.0);

    let ir = vec![0.002f32; 4096];
    let mut conv = ConvReverb::new(&ir, 256).unwrap();
    let mut blk = vec![0.1f32; 256];
    let t0 = Instant::now();
    for _ in 0..blocks { conv.process_block(&mut blk); }
    println!("Partitioned FFT conv reverb (4096-tap IR) 1s mono: {:.2} ms ({:.2}% core)", t0.elapsed().as_secs_f64() * 1000.0, t0.elapsed().as_secs_f64() * 100.0);
}

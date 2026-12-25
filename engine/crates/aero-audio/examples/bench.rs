//! Benchmark: 256 active 3D voices with filters/limiter/meters, plus FDN and convolution reverb.
use aero_audio::{
    BusDesc, ChannelLayout, EffectDesc, Mixer, PlayParams, SoundBuffer, Voice3D,
};
use aero_math::{sin, Vec3, TAU};
use std::time::Instant;

fn main() {
    let sr = 48_000.0f32;
    let block = 256usize;
    let total_frames = 48_000usize; // 1.00 second of audio
    let (mut mixer, mut handle) = Mixer::new(
        sr,
        ChannelLayout::Stereo,
        256,
        block,
        &[BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] }],
    )
    .unwrap();
    let pcm: Vec<f32> = (0..48_000).map(|i| sin(TAU * 440.0 * i as f32 / sr) * 0.01).collect();
    let sid = handle.register_sound(SoundBuffer::mono(pcm, sr).with_loop(0, 48_000)).unwrap();
    for i in 0..256 {
        let ang = TAU * i as f32 / 256.0;
        let sp = Voice3D {
            position: Vec3::new(aero_math::cos(ang) * 6.0, 0.0, sin(ang) * 6.0),
            occlusion: if i % 2 == 0 { 0.3 } else { 0.0 },
            ..Voice3D::default()
        };
        handle
            .play(
                sid,
                PlayParams {
                    gain: 0.25,
                    pitch: 0.9 + (i % 5) as f32 * 0.05,
                    looping: true,
                    spatial: Some(sp),
                    ..PlayParams::default()
                },
            )
            .unwrap();
    }
    let mut out = vec![0.0f32; block * 2];
    mixer.render(&mut out); // warm up
    let t0 = Instant::now();
    let mut done = 0;
    while done < total_frames {
        mixer.render(&mut out);
        done += block;
    }
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let (peak, rms) = handle.bus_meter(0);
    println!(
        "256 3D voices + LPF + master limiter: {:.2} ms / 1000 ms ({:.2}% of 1 core), active={}, peak={:.3}, rms={:.3}",
        elapsed_ms, elapsed_ms * 0.1, mixer.active_voice_count(), peak, rms
    );

    // Measure FDN reverb alone.
    let (mut m2, mut h2) = Mixer::new(sr, ChannelLayout::Stereo, 16, block, &[]).unwrap();
    h2.set_bus_effect(0, 1, &EffectDesc::FdnReverb { size: 1.0, rt60_sec: 1.8, damping: 0.35, wet: 0.4 }).unwrap();
    let s2 = h2.register_sound(SoundBuffer::mono(vec![0.1; 4096], sr).with_loop(0, 4096)).unwrap();
    h2.play(s2, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    m2.render(&mut out);
    let t1 = Instant::now();
    let mut d = 0;
    while d < total_frames { m2.render(&mut out); d += block; }
    let fdn_ms = t1.elapsed().as_secs_f64() * 1000.0;
    println!("FDN reverb: {:.2} ms / 1000 ms ({:.2}% of 1 core)", fdn_ms, fdn_ms * 0.1);

    // Measure 4096-tap FFT convolution reverb alone.
    let (mut m3, mut h3) = Mixer::new(sr, ChannelLayout::Stereo, 16, block, &[]).unwrap();
    let ir: Vec<f32> = (0..4096).map(|i| aero_math::exp(-(i as f32) / 1000.0) * 0.05).collect();
    h3.set_bus_effect(0, 1, &EffectDesc::Convolution { ir, wet: 0.4 }).unwrap();
    let s3 = h3.register_sound(SoundBuffer::mono(vec![0.1; 4096], sr).with_loop(0, 4096)).unwrap();
    h3.play(s3, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    m3.render(&mut out);
    let t2 = Instant::now();
    let mut d3 = 0;
    while d3 < total_frames { m3.render(&mut out); d3 += block; }
    let conv_ms = t2.elapsed().as_secs_f64() * 1000.0;
    println!("ConvReverb 4096-tap: {:.2} ms / 1000 ms ({:.2}% of 1 core)", conv_ms, conv_ms * 0.1);
}

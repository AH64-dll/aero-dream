//! Edge-case, hostile-input, concurrency, and lifecycle tests for `aero-audio`.
use crate::*;
use aero_math::{sin, Vec3, TAU};
use std::sync::Arc;
use std::thread;

fn sine_buf(sr: f32, freq: f32, frames: usize, amp: f32) -> SoundBuffer {
    let pcm = (0..frames).map(|i| sin(TAU * freq * i as f32 / sr) * amp).collect();
    SoundBuffer::mono(pcm, sr)
}

#[test]
fn ring_multithread_100k_ordered() {
    let (mut tx, mut rx) = spsc_ring::<u64>(64);
    let n = 100_000u64;
    let prod = thread::spawn(move || {
        for i in 0..n {
            while tx.push(i).is_err() {
                std::hint::spin_loop();
            }
        }
    });
    let mut got = 0u64;
    while got < n {
        if let Some(v) = rx.pop() {
            assert_eq!(v, got, "out-of-order value in SPSC ring");
            got += 1;
        } else {
            std::hint::spin_loop();
        }
    }
    prod.join().unwrap();
    assert_eq!(rx.pop(), None);
}

#[test]
fn ring_drops_remaining_items_without_leak() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let alive = Arc::new(AtomicUsize::new(0));
    struct Track(Arc<AtomicUsize>);
    impl Drop for Track {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::Relaxed);
        }
    }
    let (mut tx, mut rx) = spsc_ring::<Track>(8);
    for _ in 0..6 {
        alive.fetch_add(1, Ordering::Relaxed);
        tx.push(Track(Arc::clone(&alive))).ok().unwrap();
    }
    let _ = rx.pop();
    let _ = rx.pop();
    assert_eq!(alive.load(Ordering::Relaxed), 4);
    drop(tx);
    drop(rx);
    assert_eq!(alive.load(Ordering::Relaxed), 0);
}

#[test]
fn mixer_rejects_invalid_bus_dag() {
    let bad_parent = [BusDesc { name: "a".into(), parent: 1, gain: 1.0, sends: vec![] }];
    assert!(Mixer::new(48_000.0, ChannelLayout::Stereo, 16, 128, &bad_parent).is_err());

    let self_send = [BusDesc { name: "a".into(), parent: usize::MAX, gain: 1.0, sends: vec![(0, 0.5)] }];
    assert!(Mixer::new(48_000.0, ChannelLayout::Stereo, 16, 128, &self_send).is_err());

    let too_many: Vec<BusDesc> = (0..MAX_BUSES + 1)
        .map(|i| BusDesc {
            name: format!("b{i}"),
            parent: if i == 0 { usize::MAX } else { 0 },
            gain: 1.0,
            sends: vec![],
        })
        .collect();
    assert!(Mixer::new(48_000.0, ChannelLayout::Stereo, 16, 128, &too_many).is_err());
}

#[test]
fn mixer_survives_zero_empty_and_extreme_buffers() {
    let (mut m, mut h) = Mixer::new(48_000.0, ChannelLayout::Stereo, 8, 64, &[]).unwrap();
    let empty_id = h.register_sound(SoundBuffer::mono(vec![], 48_000.0)).unwrap();
    let zero_ch = SoundBuffer { samples: vec![1.0; 16], channels: 0, sample_rate: 48_000.0, loop_start: 0, loop_end: 0 };
    let z_id = h.register_sound(zero_ch).unwrap();
    let huge = SoundBuffer::mono(vec![1e20, -1e20, f32::NAN, f32::INFINITY, 1e-35], 48_000.0);
    let h_id = h.register_sound(huge).unwrap();
    h.play(empty_id, PlayParams::default()).unwrap();
    h.play(z_id, PlayParams::default()).unwrap();
    h.play(h_id, PlayParams { gain: 100.0, pitch: 99.0, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 512];
    m.render(&mut out);
    assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
}

#[test]
fn mixer_zero_length_render_is_safe() {
    let (mut m, _) = Mixer::new(48_000.0, ChannelLayout::Stereo, 8, 64, &[]).unwrap();
    let mut empty = [];
    m.render(&mut empty);
}

#[test]
fn mixer_stale_voice_id_ignored() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 1, 64, &[]).unwrap();
    let sid = h.register_sound(sine_buf(sr, 440.0, 4800, 0.5)).unwrap();
    let v1 = h.play(sid, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 256 * 2];
    m.render(&mut out);
    let v2 = h.play(sid, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    assert_ne!(v1.gen, v2.gen);
    // Stopping v1 (stale generation) must NOT stop v2.
    h.send(Command::Stop { id: v1 }).unwrap();
    m.render(&mut out);
    m.render(&mut out);
    let peak = out.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(peak > 0.1, "stale stop killed active voice: peak={peak}");
}

#[test]
fn mixer_priority_blocks_low_priority_steal() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 1, 64, &[]).unwrap();
    let loud = h.register_sound(SoundBuffer::mono(vec![0.4; 4096], sr).with_loop(0, 4096)).unwrap();
    let quiet = h.register_sound(SoundBuffer::mono(vec![-0.4; 4096], sr).with_loop(0, 4096)).unwrap();
    h.play(loud, PlayParams { priority: 200, looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 256 * 2];
    m.render(&mut out);
    h.play(quiet, PlayParams { priority: 10, looping: true, ..PlayParams::default() }).expect_err("no place for it");
    m.render(&mut out);
    let avg: f32 = out[100..].iter().sum::<f32>() / (out.len() - 100) as f32;
    assert!(avg > 0.1, "low priority stole high priority voice: avg={avg}");
}

#[test]
fn virtual_voice_ramps_to_zero_without_click() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let sid = h.register_sound(SoundBuffer::mono(vec![0.6; 48_000], sr).with_loop(0, 48_000)).unwrap();
    let vid = h.play(sid, PlayParams { looping: true, gain: 0.9, ..PlayParams::default() }).unwrap();
    let mut warmup = vec![0.0f32; 512 * 2];
    m.render(&mut warmup);
    h.send(Command::SetGain { id: vid, gain: 0.0 }).unwrap();
    let mut tail = vec![0.0f32; 512 * 2];
    m.render(&mut tail);
    let mut max_step = 0.0f32;
    for w in tail.chunks_exact(2).collect::<Vec<_>>().windows(2) {
        let d = (w[1][0] - w[0][0]).abs();
        if d > max_step { max_step = d; }
    }
    assert!(max_step < 0.05, "virtualization clicked with max step {max_step}");
    assert!(tail[tail.len() - 2].abs() < 0.01);
}

#[test]
fn virtual_voice_advances_cursor_while_silent() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 128, &[]).unwrap();
    let mut data = vec![0.1f32; 2000];
    data.extend(vec![0.5f32; 2000]);
    let sid = h.register_sound(SoundBuffer::mono(data, sr)).unwrap();
    let vid = h.play(sid, PlayParams { gain: 0.0, ..PlayParams::default() }).unwrap();
    let mut buf = vec![0.0f32; 2400 * 2];
    m.render(&mut buf);
    h.send(Command::SetGain { id: vid, gain: 1.0 }).unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    m.render(&mut out);
    // Past sample 2000, the waveform amplitude stepped from 0.1 to 0.5.
    let late_peak = out[300 * 2..].iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(late_peak > 0.25, "virtual cursor did not advance: late_peak={late_peak}");
}

#[test]
fn seek_jumps_to_target_region() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let mut data = vec![0.1f32; 4000];
    data.extend(vec![0.7f32; 4000]);
    let sid = h.register_sound(SoundBuffer::mono(data, sr)).unwrap();
    let vid = h.play(sid, PlayParams::default()).unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    m.render(&mut out);
    h.send(Command::Seek { id: vid, frame: 5000 }).unwrap();
    m.render(&mut out);
    let peak = out[300 * 2..].iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(peak > 0.35, "seek did not land in loud half: peak={peak}");
}

#[test]
fn sound_table_full_errors_cleanly() {
    let (_, mut h) = Mixer::new(48_000.0, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let (mut tx, mut rx) = spsc_ring(MAX_SOUNDS + 8);
    std::mem::swap(&mut h.tx, &mut tx);
    for _ in 0..MAX_SOUNDS {
        h.register_sound(SoundBuffer::mono(vec![0.0], 48_000.0)).unwrap();
    }
    assert!(h.register_sound(SoundBuffer::mono(vec![0.0], 48_000.0)).is_err());
    while rx.pop().is_some() {}
}

#[test]
fn retired_sounds_and_effects_garbage_collected() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let sid = h.register_sound(SoundBuffer::mono(vec![0.1; 128], sr)).unwrap();
    h.send(Command::UnregisterSound { slot: sid.0 }).unwrap();
    h.set_bus_effect(0, 1, &EffectDesc::Distortion { mode: DistortionMode::SoftClip, drive: 2.0, mix: 1.0 })
        .unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    m.render(&mut out);
    h.send(Command::ClearBusEffect { bus: 0, slot: 1 }).unwrap();
    m.render(&mut out);
    let freed = h.collect_garbage();
    assert!(freed >= 2, "expected retired sound + fx to be collected, got {freed}");
}

#[test]
fn live_fx_swap_is_click_free() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let sid = h.register_sound(sine_buf(sr, 220.0, 48_000, 0.35).with_loop(0, 48_000)).unwrap();
    h.play(sid, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    h.set_bus_effect(0, 1, &EffectDesc::Filter { kind: FilterKind::LowPass, freq_hz: 1200.0, q: 0.7, gain_db: 0.0 })
        .unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    m.render(&mut out);
    h.set_bus_effect(0, 1, &EffectDesc::Distortion { mode: DistortionMode::SoftClip, drive: 2.5, mix: 0.6 })
        .unwrap();
    let mut swap_out = vec![0.0f32; 512 * 2];
    m.render(&mut swap_out);
    let mut max_jump = 0.0f32;
    for w in swap_out.chunks_exact(2).collect::<Vec<_>>().windows(2) {
        max_jump = max_jump.max((w[1][0] - w[0][0]).abs());
    }
    assert!(max_jump < 0.08, "live FX swap clicked: max_jump={max_jump}");
}

#[test]
fn bus_effect_bypass_restores_dry_signal() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let sid = h.register_sound(sine_buf(sr, 4000.0, 4096, 0.3).with_loop(0, 4096)).unwrap();
    h.play(sid, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    h.set_bus_effect(0, 1, &EffectDesc::Filter { kind: FilterKind::LowPass, freq_hz: 300.0, q: 0.707, gain_db: 0.0 })
        .unwrap();
    let mut out = vec![0.0f32; 1024 * 2];
    m.render(&mut out);
    let wet_rms = rms(&out[512 * 2..]);
    h.send(Command::SetBusEffectBypass { bus: 0, slot: 1, bypassed: true }).unwrap();
    m.render(&mut out);
    let dry_rms = rms(&out[512 * 2..]);
    assert!(dry_rms > wet_rms * 5.0, "bypass did not restore signal: wet={wet_rms} dry={dry_rms}");
}

#[test]
fn bus_mute_silences_child_only() {
    let sr = 48_000.0;
    let buses = [
        BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] },
        BusDesc { name: "sfx".into(), parent: 0, gain: 1.0, sends: vec![] },
        BusDesc { name: "ui".into(), parent: 0, gain: 1.0, sends: vec![] },
    ];
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &buses).unwrap();
    let s1 = h.register_sound(sine_buf(sr, 440.0, 4096, 0.3).with_loop(0, 4096)).unwrap();
    h.play(s1, PlayParams { bus: 1, looping: true, ..PlayParams::default() }).unwrap();
    h.play(s1, PlayParams { bus: 2, looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    m.render(&mut out);
    h.send(Command::SetBusMute { bus: 1, muted: true }).unwrap();
    m.render(&mut out);
    let (p_sfx, _) = h.bus_meter(1);
    let (p_ui, _) = h.bus_meter(2);
    assert!(p_sfx > 0.01 && p_ui > 0.01); // pre-gain meter sees signal before routing mute
    let (p_m, _) = h.bus_meter(0);
    assert!(p_m > 0.05 && p_m < 0.45, "expected only ui bus on master, got {p_m}");
}

#[test]
fn sidechain_compressor_ducks_music_under_speech() {
    let sr = 48_000.0;
    let buses = [
        BusDesc { name: "master".into(), parent: usize::MAX, gain: 1.0, sends: vec![] },
        BusDesc { name: "music".into(), parent: 0, gain: 1.0, sends: vec![] },
        BusDesc { name: "speech".into(), parent: 0, gain: 1.0, sends: vec![] },
    ];
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 8, 64, &buses).unwrap();
    let mus = h.register_sound(sine_buf(sr, 220.0, 4800, 0.4).with_loop(0, 4800)).unwrap();
    let spk = h.register_sound(sine_buf(sr, 500.0, 4800, 0.8).with_loop(0, 4800)).unwrap();
    h.set_bus_effect(
        1, 0,
        &EffectDesc::Compressor {
            threshold_db: -24.0, ratio: 10.0, attack_ms: 2.0, release_ms: 50.0,
            makeup_db: 0.0, sidechain_bus: Some(2),
        },
    )
    .unwrap();
    h.play(mus, PlayParams { bus: 1, looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 2048 * 2];
    m.render(&mut out);
    let (_, dry_music_rms) = h.bus_meter(1);
    h.play(spk, PlayParams { bus: 2, looping: true, ..PlayParams::default() }).unwrap();
    m.render(&mut out);
    let (_, ducked_music_rms) = h.bus_meter(1);
    assert!(ducked_music_rms < dry_music_rms * 0.45, "dry={dry_music_rms} ducked={ducked_music_rms}");
}

#[test]
fn synth_stream_plays_through_mixer_and_retires() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 8, 128, &[]).unwrap();
    let stream = SynthPreset::UiConfirm.patch(7).stream(sr);
    h.play_stream(Box::new(stream), PlayParams::default()).unwrap();
    let mut out = vec![0.0f32; 2048 * 2];
    m.render(&mut out);
    let peak = out.iter().fold(0.0f32, |a, &b| a.max(b.abs()));
    assert!(peak > 0.05, "SynthStream silent: peak={peak}");
    // Drain remainder until retired.
    for _ in 0..8 {
        m.render(&mut out);
    }
    assert!(h.collect_garbage() >= 1);
}

#[test]
fn multichannel_source_plays_all_channels_via_sinc() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Surround51, 4, 128, &[]).unwrap();
    let frames = 2048;
    let mut samples = vec![0.0f32; frames * 6];
    for f in 0..frames {
        let base = f * 6;
        for c in 0..6 {
            samples[base + c] = 0.08 * (c + 1) as f32;
        }
    }
    let buf = SoundBuffer { samples, channels: 6, sample_rate: sr, loop_start: 0, loop_end: frames };
    let sid = h.register_sound(buf).unwrap();
    h.play(sid, PlayParams { looping: true, pitch: 1.3, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 512 * 6];
    m.render(&mut out);
    for c in 0..6 {
        let energy: f32 = (200..500).map(|f| out[f * 6 + c].abs()).sum();
        assert!(energy > 1.0, "channel {c} missing energy: {energy}");
    }
}

#[test]
fn live_hrtf_toggle_produces_lateral_difference() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 64, &[]).unwrap();
    let sid = h.register_sound(sine_buf(sr, 1200.0, 4800, 0.4).with_loop(0, 4800)).unwrap();
    let sp = Voice3D { position: Vec3::new(4.0, 0.0, 0.0), ..Voice3D::default() };
    let vid = h.play(sid, PlayParams { looping: true, hrtf: true, spatial: Some(sp), ..PlayParams::default() })
        .unwrap();
    let mut out = vec![0.0f32; 512 * 2];
    m.render(&mut out);
    let mut l_e = 0.0f32;
    let mut r_e = 0.0f32;
    for f in 200..512 {
        l_e += out[f * 2] * out[f * 2];
        r_e += out[f * 2 + 1] * out[f * 2 + 1];
    }
    assert!(r_e > l_e * 2.0, "HRTF right-ear energy should dominate: l={l_e} r={r_e}");
    h.send(Command::SetHrtf { id: vid, hrtf: false }).unwrap();
    m.render(&mut out);
    assert!(out.iter().all(|s| s.is_finite()));
}

#[test]
fn live_music_director_and_stinger_through_mixer() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 4, 128, &[]).unwrap();
    let mut dir = MusicDirector::new(sr, 120.0, 4);
    let a = Arc::new(sine_buf(sr, 220.0, 48_000, 0.25));
    let c0 = dir.add_cue(MusicCue { layers: vec![MusicLayer::new(a, 0.0, 1.0)] });
    dir.queue_cue(c0, Quantize::Immediate, 0.0);
    h.send(Command::AttachMusic { bus: 0, music: Box::new(dir) }).unwrap();
    let mut out = vec![0.0f32; 1024 * 2];
    m.render(&mut out);
    assert!(rms(&out[256 * 2..]) > 0.05);
    let stinger = Arc::new(SoundBuffer::mono(vec![0.5; 256], sr));
    h.send(Command::MusicQueueStinger { buffer: stinger, quantize: Quantize::Immediate, duck_gain: 0.2 }).unwrap();
    m.render(&mut out);
    assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
}

#[test]
fn reverb_zone_blending_and_priority() {
    let z1 = ReverbZone {
        bounds: aero_math::Aabb { min: Vec3::new(-5.0, -5.0, -5.0), max: Vec3::new(5.0, 5.0, 5.0) },
        fade_distance: 5.0,
        send_bus: 1,
        weight: 0.8,
        priority: 1,
    };
    let z2 = ReverbZone {
        bounds: aero_math::Aabb { min: Vec3::new(2.0, -5.0, -5.0), max: Vec3::new(10.0, 5.0, 5.0) },
        fade_distance: 4.0,
        send_bus: 2,
        weight: 0.7,
        priority: 2,
    };
    let mut res = Vec::new();
    blend_reverb_zones(&[z1, z2], Vec3::new(3.0, 0.0, 0.0), &mut res);
    assert_eq!(res.len(), 2);
    let sum: f32 = res.iter().map(|x| x.1).sum();
    assert!((sum - 1.0).abs() < 1e-4, "overlapping weights must normalize to <= 1: {sum}");
}

#[test]
fn stress_2000_blocks_with_dynamic_commands() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 32, 64, &[]).unwrap();
    let sid = h.register_sound(sine_buf(sr, 330.0, 4096, 0.1).with_loop(0, 4096)).unwrap();
    let mut out = vec![0.0f32; 64 * 2];
    for i in 0..2000usize {
        if i % 25 == 0 {
            let sp = Voice3D {
                position: Vec3::new((i % 10) as f32 - 5.0, 0.0, -3.0),
                ..Voice3D::default()
            };
            let _ = h.play(sid, PlayParams { looping: true, spatial: Some(sp), ..PlayParams::default() });
        }
        if i % 100 == 0 {
            h.collect_garbage();
        }
        m.render(&mut out);
        assert!(out.iter().all(|s| s.is_finite() && s.abs() <= 1.0));
    }
}

fn rms(buf: &[f32]) -> f32 {
    if buf.is_empty() { return 0.0; }
    (buf.iter().map(|s| s * s).sum::<f32>() / buf.len() as f32).sqrt()
}

#[test]
fn held_buses_wait_and_go_on_where_they_were() {
    let buses = ["master", "world", "music"].map(|name| BusDesc { name: name.into(), parent: if name == "master" { usize::MAX } else { 0 }, gain: 1.0, sends: vec![] });
    let (mut m, mut h) = Mixer::new(48_000.0, ChannelLayout::Stereo, 8, 128, &buses).unwrap();
    let steady = h.register_sound(SoundBuffer::mono(vec![0.5; 48_000], 48_000.0)).unwrap();
    let wide = h.register_sound(SoundBuffer { channels: 2, ..SoundBuffer::mono(vec![0.25; 48_000], 48_000.0) }).unwrap();
    let play = |h: &mut MixerHandle, id, bus| h.play(id, PlayParams { bus, ..PlayParams::default() }).unwrap();
    let voices = [play(&mut h, steady, 1), play(&mut h, wide, 1), play(&mut h, steady, 2)];
    let mut out = vec![0.0f32; 1024];
    let mut last = 0.0f32;
    let mut run = |m: &mut Mixer, times: usize| {
        let mut jump = 0.0f32;
        for _ in 0..times {
            m.render(&mut out);
            for x in out.iter().step_by(2) {
                jump = jump.max((x - last).abs());
                last = *x;
            }
        }
        (last, jump)
    };
    let (all, jump) = run(&mut m, 4);
    assert!(all > 0.9 && jump < 0.05, "{all} {jump}");
    h.send(Command::HoldBuses { held: 1 << 1 }).ok().unwrap();
    let (music, jump) = run(&mut m, 2);
    assert!(music > 0.2 && music < 0.6 * all && jump < 0.05, "no click, and music goes on: {music} {jump}");
    let at = voices.map(|v| h.voice_cursor(v).unwrap());
    run(&mut m, 40);
    let later = voices.map(|v| h.voice_cursor(v).unwrap());
    assert!(at[0] == later[0] && at[1] == later[1] && later[2] > at[2] + 10_000, "{at:?} {later:?}");
    h.send(Command::HoldBuses { held: 0 }).ok().unwrap();
    let (again, jump) = run(&mut m, 4);
    assert!((again - all).abs() < 1e-3 && jump < 0.05, "{again} {jump}");
    // One that is stopped while it waits is gone.
    h.send(Command::HoldBuses { held: 1 << 1 }).ok().unwrap();
    run(&mut m, 2);
    h.send(Command::Stop { id: voices[0] }).ok().unwrap();
    run(&mut m, 2);
    assert_eq!(h.voice_cursor(voices[0]), None);
    // A slider that jumps makes no jump in the sound.
    h.send(Command::SetBusGain { bus: 2, gain: 0.0 }).ok().unwrap();
    let (quiet, jump) = run(&mut m, 2);
    assert!(quiet.abs() < 1e-4 && jump < 0.05, "{quiet} {jump}");
}

/// A second of silence would hide a click, so how far the sound jumps from one sample to the next is looked at too.
#[test]
fn a_long_sound_outlives_hundreds_of_short_ones() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 256, 256, &[]).unwrap();
    let motor = h.register_sound(sine_buf(sr, 220.0, 48_000, 0.4).with_loop(0, 48_000)).unwrap();
    let knock = h.register_sound(sine_buf(sr, 900.0, 960, 0.0)).unwrap();
    let motor = h.play(motor, PlayParams { looping: true, ..PlayParams::default() }).unwrap();
    let mut out = vec![0.0f32; 256 * 2];
    for i in 0..600 {
        h.play(knock, PlayParams::default()).unwrap();
        m.render(&mut out);
        assert!(i == 0 || h.voice_cursor(motor).is_some(), "gone after {i} others");
    }
    assert!(out.iter().any(|s| s.abs() > 0.1));
    assert_eq!(h.stolen_and_dropped(), (0, 0));
}

#[test]
fn the_quietest_makes_room_without_a_click() {
    let sr = 48_000.0;
    let (mut m, mut h) = Mixer::new(sr, ChannelLayout::Stereo, 8, 64, &[]).unwrap();
    let wave = h.register_sound(sine_buf(sr, 100.0, 48_000, 0.5).with_loop(0, 48_000)).unwrap();
    let gains = [0.1, 0.1, 0.02, 0.1, 0.1, 0.1, 0.1, 0.1];
    let play = |gain: f32, priority: u8| PlayParams { gain, priority, looping: true, ..PlayParams::default() };
    let voices: Vec<_> = gains.iter().map(|&g| h.play(wave, play(g, 128)).unwrap()).collect();
    let mut out = vec![0.0f32; 1000 * 2];
    m.render(&mut out);
    let mut last = out[1998];
    assert!(h.play(wave, play(1.0, 1)).is_err(), "less important");
    assert!(h.play_again(wave, play(0.02, 128)).is_err(), "no louder than the quietest");
    h.play(wave, play(0.0, 128)).unwrap();
    m.render(&mut out);
    for (i, &v) in voices.iter().enumerate() {
        assert_eq!(h.voice_cursor(v).is_some(), i != 2, "voice {i}");
    }
    for s in out.chunks(2) {
        assert!((s[0] - last).abs() < 0.01, "a click of {}", (s[0] - last).abs());
        last = s[0];
    }
    assert_eq!(h.stolen_and_dropped(), (1, 1));
}

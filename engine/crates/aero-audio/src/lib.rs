//! Real-time audio mixer: lock-free command ring, windowed-sinc resampling, 3D audio, and synth.
//!
//! ```
//! use aero_audio::{ChannelLayout, Mixer, PlayParams, SoundBuffer};
//! let (mut mixer, mut handle) = Mixer::new(48_000.0, ChannelLayout::Stereo, 64, 128, &[]).unwrap();
//! let id = handle.register_sound(SoundBuffer::mono(vec![0.5; 256], 48_000.0)).unwrap();
//! handle.play(id, PlayParams::default()).unwrap();
//! let mut out = vec![0.0; 256];
//! mixer.render(&mut out);
//! assert!(out.iter().all(|s| s.is_finite()));
//! ```
pub mod bus_fx;
pub mod dsp;
pub mod effects;
pub mod mixer;
pub mod mixer_types;
pub mod mixer_voice;
pub mod music;
pub mod reverb;
pub mod ring;
pub mod spatial;
pub mod synth;
pub mod synth_bank;
pub mod synth_bank_more;

pub use bus_fx::{BusFxInstance, BusFxSlot, BusMeter, EffectDesc, MAX_FX_PER_BUS};
pub use dsp::{amp_to_db, db_to_amp, sanitize, Biquad, FftPlan, FilterKind, SincTable};
pub use effects::{Chorus, Compressor, Distortion, DistortionMode, Ducker, Limiter, ParametricEq, StereoDelay};
pub use mixer::Mixer;
pub use mixer_types::{
    AudioError, AudioStream, BusDesc, Command, MixerHandle, PlayParams, Retired,
    SoundBuffer, SoundId, Voice3D, VoiceId, MAX_BUSES, MAX_SENDS, MAX_SOUNDS, MAX_VOICES,
};
pub use music::{MusicClock, MusicCue, MusicDirector, MusicLayer, Quantize};
pub use reverb::{ConvReverb, FdnReverb};
pub use ring::{spsc_ring, SpscConsumer, SpscProducer};
pub use spatial::{
    blend_reverb_zones, compute_doppler, pan_gains, ChannelLayout, DistanceCurve, Listener,
    ReverbZone, SoundCone, SpatialResult, SphericalHrtf, MAX_CHANNELS,
};
pub use synth::{
    Adsr, NoiseGen, NoiseKind, Oscillator, Svf, SvfMode, SynthPatch, SynthPreset, SynthStream, Waveform,
};

#[cfg(test)]
mod tests_edge;
#[cfg(test)]
mod tests_hard;

#[cfg(test)]
mod tests {
    use super::*;
    use aero_math::Vec3;

    #[test]
    fn silence_stays_silent_and_no_nan() {
        let (mut mixer, mut handle) = Mixer::new(48_000.0, ChannelLayout::Stereo, 16, 128, &[]).unwrap();
        let mut out = vec![0.0f32; 512];
        mixer.render(&mut out);
        assert!(out.iter().all(|&s| s == 0.0));
        let bad = SoundBuffer::mono(vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 0.5], 48_000.0);
        let sid = handle.register_sound(bad).unwrap();
        handle.play(sid, PlayParams::default()).unwrap();
        mixer.render(&mut out);
        assert!(out.iter().all(|s| s.is_finite()));
    }

    #[test]
    fn spsc_ring_orders_and_bounds() {
        let (mut tx, mut rx) = spsc_ring::<u32>(4);
        assert_eq!(tx.push(1), Ok(()));
        assert_eq!(tx.push(2), Ok(()));
        assert_eq!(tx.push(3), Ok(()));
        assert_eq!(tx.push(4), Ok(()));
        assert!(tx.push(5).is_err());
        assert_eq!(
            (rx.pop(), rx.pop(), rx.pop(), rx.pop(), rx.pop()),
            (Some(1), Some(2), Some(3), Some(4), None),
        );
    }

    #[test]
    fn biquad_response_and_fft_roundtrip() {
        let mut lp = Biquad::bypass();
        lp.configure(FilterKind::LowPass, 48_000.0, 1000.0, 0.707, 0.0);
        assert!(lp.magnitude(48_000.0, 50.0) > 0.99);
        assert!(lp.magnitude(48_000.0, 10_000.0) < 0.02);

        let plan = FftPlan::new(64).unwrap();
        let orig: Vec<f32> = (0..64).map(|i| aero_math::sin(i as f32 * 0.3)).collect();
        let mut re = orig.clone();
        let mut im = vec![0.0; 64];
        plan.transform(&mut re, &mut im, false);
        plan.transform(&mut re, &mut im, true);
        for i in 0..64 {
            assert!((re[i] - orig[i]).abs() < 1e-4 && im[i].abs() < 1e-4);
        }
    }

    #[test]
    fn spatial_itd_doppler_and_synth_presets() {
        let listener = Listener::default();
        let r = listener.spatialize(
            Vec3::new(5.0, 0.0, 0.0), aero_math::Quat::IDENTITY, Vec3::ZERO,
            &DistanceCurve::default(), &SoundCone::default(), 0.0, 0.0, 0.0,
            ChannelLayout::Stereo, 48_000.0,
        );
        assert!(r.gains[1] > r.gains[0] && r.itd_samples_left > r.itd_samples_right);
        assert!(r.shadow_lpf_left < r.shadow_lpf_right);
        assert!(compute_doppler(Vec3::Z, Vec3::ZERO, Vec3::new(0.0, 0.0, -30.0), 343.0, 1.0) > 1.0);

        for preset in [
            SynthPreset::Footstep, SynthPreset::Impact, SynthPreset::Whoosh, SynthPreset::Wind,
            SynthPreset::Rain, SynthPreset::Fire, SynthPreset::Engine, SynthPreset::UiClick,
            SynthPreset::UiConfirm, SynthPreset::UiError, SynthPreset::MagicCast, SynthPreset::MagicShimmer,
        ] {
            let pcm = preset.patch(42).render_mono(48_000.0);
            let peak = pcm.iter().fold(0.0f32, |m, &s| m.max(s.abs()));
            assert!(peak > 0.01 && pcm.iter().all(|s| s.is_finite()), "{}", preset.patch(42).name);
        }
    }

    #[test]
    fn polyblep_suppresses_aliasing() {
        let mut osc = Oscillator::default();
        let mut naive_energy = 0.0f32;
        let mut blep_energy = 0.0f32;
        let n = 1024;
        let sr = 48_000.0;
        let freq = 2000.0;
        let mut blep = vec![0.0f32; n];
        let mut naive = vec![0.0f32; n];
        let mut p = 0.0f32;
        for i in 0..n {
            blep[i] = osc.next(Waveform::Saw, freq, sr);
            naive[i] = 2.0 * p - 1.0;
            p = (p + freq / sr) % 1.0;
        }
        let plan = FftPlan::new(n).unwrap();
        let (mut r1, mut i1) = (blep, vec![0.0; n]);
        let (mut r2, mut i2) = (naive, vec![0.0; n]);
        plan.transform(&mut r1, &mut i1, false);
        plan.transform(&mut r2, &mut i2, false);
        // Measure high-band spurious energy (15..24 kHz) away from expected odd/even harmonics.
        for k in 320..512 {
            blep_energy += r1[k] * r1[k] + i1[k] * i1[k];
            naive_energy += r2[k] * r2[k] + i2[k] * i2[k];
        }
        assert!(blep_energy < naive_energy * 0.25, "blep={blep_energy} naive={naive_energy}");
    }

    #[test]
    fn effects_reverb_ducking_and_music() {
        let sr = 48_000.0;
        let mut eq = ParametricEq::new(sr);
        eq.set_mid(sr, 1, 1000.0, 2.0, 6.0);
        assert!(eq.magnitude(sr, 1000.0) > 1.8 && eq.magnitude(sr, 80.0) < 1.1);

        let mut comp = Compressor::new(sr, -12.0, 4.0, 1.0, 20.0);
        let mut out_s = 0.0;
        for _ in 0..500 { out_s = comp.process_sample(0.9, 0.9); }
        assert!(out_s < 0.7 && comp.current_gain_reduction_db() < -2.0);

        let mut lim = Limiter::new(sr, -3.0, 2.0, 20.0);
        let ceil = db_to_amp(-3.0) + 1e-4;
        for _ in 0..400 {
            let (l, r) = lim.process_stereo(3.0, -3.0);
            assert!(l.abs() <= ceil && r.abs() <= ceil);
        }

        let mut fdn = FdnReverb::new(sr, 1.0, 1.5);
        let mut energy = 0.0f32;
        for i in 0..8000 {
            let x = if i == 0 { 1.0 } else { 0.0 };
            let (l, r) = fdn.process_stereo(x, x);
            if i > 2000 { energy += l * l + r * r; }
        }
        assert!(energy > 0.001, "fdn tail too quiet: {energy}");

        // Partitioned convolution matches a simple impulse FIR.
        let mut ir = vec![0.0f32; 96];
        ir[0] = 0.5;
        ir[37] = 0.25;
        let mut conv = ConvReverb::new(&ir, 64).unwrap();
        conv.wet = 1.0;
        let mut blk = vec![0.0f32; 64];
        blk[5] = 1.0;
        conv.process_block(&mut blk);
        assert!((blk[5] - 0.5).abs() < 1e-4 && (blk[42] - 0.25).abs() < 1e-4);

        let mut dir = MusicDirector::new(48_000.0, 120.0, 4);
        let a = std::sync::Arc::new(SoundBuffer::mono(vec![0.2; 48_000], 48_000.0));
        let b = std::sync::Arc::new(SoundBuffer::mono(vec![0.8; 48_000], 48_000.0));
        let c0 = dir.add_cue(MusicCue { layers: vec![MusicLayer::new(a, 0.0, 0.5)] });
        let c1 = dir.add_cue(MusicCue { layers: vec![MusicLayer::new(b, 0.0, 0.5)] });
        dir.intensity = 1.0;
        dir.queue_cue(c0, Quantize::Immediate, 0.0);
        dir.queue_cue(c1, Quantize::Beat, 0.0);
        let mut buf = vec![0.0; 24_000 * 2];
        dir.render_stereo(&mut buf);
        assert_eq!(dir.active_cue(), Some(c0));
        dir.render_stereo(&mut buf);
        assert_eq!(dir.active_cue(), Some(c1));
    }
}

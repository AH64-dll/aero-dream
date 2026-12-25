//! Renders all 36 synthesized SFX + 4 adaptive music pieces to `$CARGO_TARGET_DIR/audio_bank/*.wav`.
use aero_audio::synth_bank::{
    max_sample_step, measure_centroid_hz, measure_lufs_mono, measure_peak_db,
    render_effect_by_name, EFFECT_NAMES,
};
use aero_audio::synth_bank_more::{build_music_piece, MUSIC_NAMES};
use aero_audio::MusicDirector;
use std::fs;
use std::path::Path;

fn write_wav_mono16(path: &Path, pcm: &[f32], sr: u32) -> std::io::Result<()> {
    let data_bytes = (pcm.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + data_bytes as usize);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&1u16.to_le_bytes()); // mono
    out.extend_from_slice(&sr.to_le_bytes());
    out.extend_from_slice(&(sr * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &s in pcm {
        let q = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        out.extend_from_slice(&q.to_le_bytes());
    }
    fs::write(path, out)
}

fn main() {
    let base = std::env::var("CARGO_TARGET_DIR").unwrap_or_else(|_| "target".into());
    let dir_buf = std::path::PathBuf::from(base).join("audio_bank");
    let dir = dir_buf.as_path();
    fs::create_dir_all(dir).unwrap();
    let sr = 48_000.0;
    for name in EFFECT_NAMES {
        let pcm = render_effect_by_name(name, sr, 42).unwrap();
        let lufs = measure_lufs_mono(&pcm, sr);
        let peak_db = measure_peak_db(&pcm);
        let cent = measure_centroid_hz(&pcm, sr);
        let step = max_sample_step(&pcm);
        write_wav_mono16(&dir.join(format!("{name}.wav")), &pcm, 48_000).unwrap();
        println!("{name:15} len={:5} lufs={lufs:6.1} peak={peak_db:5.1}dB cent={cent:6.0}Hz step={step:.3}", pcm.len());
    }
    for name in MUSIC_NAMES {
        let (bpm, cue) = build_music_piece(name, sr).unwrap();
        for (label, intensity) in [("low", 0.1f32), ("high", 0.95f32)] {
            let mut m = MusicDirector::new(sr, bpm, 4);
            let id = m.add_cue(cue.clone());
            m.intensity = intensity;
            m.queue_cue(id, aero_audio::Quantize::Immediate, 0.0);
            let mut stereo = vec![0.0f32; 48_000 * 4 * 2];
            m.render_stereo(&mut stereo);
            let mono: Vec<f32> = stereo.chunks_exact(2).map(|f| 0.5 * (f[0] + f[1])).collect();
            let lufs = measure_lufs_mono(&mono, sr);
            let peak_db = measure_peak_db(&mono);
            write_wav_mono16(&dir.join(format!("{name}_{label}.wav")), &mono, 48_000).unwrap();
            println!("{name}_{label:4} bpm={bpm:5.1} lufs={lufs:6.1} peak={peak_db:5.1}dB", );
        }
    }
}

//! The game's sounds, on the speakers or only as something that agents hear.
use crate::{Result, Setup};
use aero_game::System;
use aero_sound::{create_mixer, NextMixer, SoundSystem, DEFAULT_SAMPLE_RATE};
use aero_speaker::Speaker;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// What the person hears. A hidden game runs at any speed, and nobody wants to hear that.
pub(crate) struct Ears {
    next: NextMixer,
    /// Sounds stop when it goes.
    speaker: Option<Speaker>,
}

pub(crate) fn open(setup: &Setup, hits: aero_game::Hits) -> Result<(Box<dyn System>, Ears)> {
    let mut sound = SoundSystem::headless(DEFAULT_SAMPLE_RATE);
    sound.set_asset_folder(&setup.folder);
    sound.make_builtins();
    sound.set_hits(hits);
    let mut ears = Ears { next: sound.next_mixer(), speaker: None };
    ears.listen(!setup.hidden && !setup.mute)?;
    Ok((Box::new(sound), ears))
}

impl Ears {
    /// Opens the speakers or closes them. What plays goes on.
    pub fn listen(&mut self, wants: bool) -> Result<()> {
        if wants == self.speaker.is_some() {
            return Ok(());
        }
        self.listen_again(wants)
    }

    /// Also after somebody else had the sounds.
    pub fn listen_again(&mut self, wants: bool) -> Result<()> {
        self.speaker = None;
        let mut handle = None;
        if wants {
            let (own, fill) = create_mixer(DEFAULT_SAMPLE_RATE).map_err(|e| format!("sound: {e:?}"))?;
            (handle, self.speaker) = (Some(own), Some(Speaker::open(DEFAULT_SAMPLE_RATE as u32, fill)));
        }
        *self.next.borrow_mut() = Some(handle);
        Ok(())
    }

    /// A film hears what a person would, at the speed of its pictures. Meanwhile the speakers are silent.
    pub fn record(&mut self, path: &Path) -> Result<Tape> {
        let file = File::create(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let (handle, fill) = create_mixer(DEFAULT_SAMPLE_RATE).map_err(|e| format!("sound: {e:?}"))?;
        let mut tape = Tape { path: path.into(), file: BufWriter::new(file), fill, due: 0.0, frames: 0, peak: 0.0, power: 0.0 };
        tape.head()?;
        self.speaker = None;
        *self.next.borrow_mut() = Some(Some(handle));
        Ok(tape)
    }
}

/// A WAV file that grows with each tick.
pub(crate) struct Tape {
    pub path: PathBuf,
    file: BufWriter<File>,
    fill: Box<dyn FnMut(&mut [f32]) + Send>,
    /// Frames that the last tick left over, since few ticks last a whole number of them.
    due: f64,
    frames: u32,
    peak: f32,
    power: f64,
}

const RATE: u32 = DEFAULT_SAMPLE_RATE as u32;

impl Tape {
    /// As much sound as this many seconds have.
    pub fn go_on(&mut self, seconds: f32) -> Result<()> {
        self.due += seconds as f64 * RATE as f64;
        let count = self.due.floor();
        self.due -= count;
        let mut samples = vec![0.0; count as usize * 2];
        (self.fill)(&mut samples);
        self.frames += count as u32;
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for s in samples {
            self.peak = self.peak.max(s.abs());
            self.power += (s * s) as f64;
            bytes.extend(((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
        }
        self.file.write_all(&bytes).map_err(|e| self.failed(e))
    }

    /// Whoever can't hear it reads how loud it is.
    pub fn finish(mut self) -> Result<String> {
        self.head()?;
        self.file.flush().map_err(|e| self.failed(e))?;
        let level = |v: f64| 20.0 * v.max(1e-9).log10();
        let all = (self.power / (self.frames.max(1) as f64 * 2.0)).sqrt();
        Ok(if self.peak < 1e-4 { "nothing is heard in it".into() } else { format!("sound {:.0} dB at its loudest, {:.0} dB on average", level(self.peak as f64), level(all)) })
    }

    /// Written at the start to keep its place, and again when the length is known.
    fn head(&mut self) -> Result<()> {
        let long = self.frames * 4;
        let mut head = b"RIFF".to_vec();
        head.extend((36 + long).to_le_bytes());
        head.extend(b"WAVEfmt ");
        head.extend(16u32.to_le_bytes());
        // Plain samples, two channels of 16 bits.
        [1u16, 2].iter().for_each(|v| head.extend(v.to_le_bytes()));
        [RATE, RATE * 4].iter().for_each(|v| head.extend(v.to_le_bytes()));
        [4u16, 16].iter().for_each(|v| head.extend(v.to_le_bytes()));
        head.extend(b"data");
        head.extend(long.to_le_bytes());
        let done = self.file.seek(SeekFrom::Start(0)).and_then(|_| self.file.write_all(&head));
        done.map_err(|e| self.failed(e))
    }

    fn failed(&self, e: std::io::Error) -> String {
        format!("{}: {e}", self.path.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tape_is_as_long_as_its_ticks_and_says_how_loud_it_is() {
        let path = std::env::temp_dir().join(format!("aero-tape-{}.wav", std::process::id()));
        let mut ears = Ears { next: Default::default(), speaker: None };
        let mut tape = ears.record(&path).unwrap();
        assert!(ears.next.borrow().as_ref().is_some_and(|n| n.is_some()), "the sounds move there");
        tape.fill = Box::new(|out| out.fill(0.5));
        for _ in 0..100 {
            tape.go_on(1.0 / 70.0).unwrap();
        }
        assert_eq!(tape.finish().unwrap(), "sound -6 dB at its loudest, -6 dB on average");
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let frames = (bytes.len() - 44) / 4;
        assert!(frames.abs_diff(48_000 * 100 / 70) <= 1, "{frames}");
        assert_eq!(u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize, frames * 4);
        assert_eq!(i16::from_le_bytes(bytes[44..46].try_into().unwrap()), 16383);
    }
}

//! The game's sounds, on the speakers or only as something that agents hear.
use crate::{Result, Setup};
use aero_game::System;
use aero_sound::{create_mixer, NextMixer, SoundSystem, DEFAULT_SAMPLE_RATE};
use aero_speaker::Speaker;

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
        self.speaker = None;
        let mut handle = None;
        if wants {
            let (own, fill) = create_mixer(DEFAULT_SAMPLE_RATE).map_err(|e| format!("sound: {e:?}"))?;
            (handle, self.speaker) = (Some(own), Some(Speaker::open(DEFAULT_SAMPLE_RATE as u32, fill)));
        }
        *self.next.borrow_mut() = Some(handle);
        Ok(())
    }
}

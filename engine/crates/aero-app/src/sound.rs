//! The game's sounds, on the speakers or only as something that agents hear.
use crate::{Result, Setup};
use aero_game::System;
use aero_sound::{create_audio_pair, SoundSystem, DEFAULT_SAMPLE_RATE};
use aero_speaker::Speaker;

pub(crate) fn open(setup: &Setup, hits: aero_game::Hits) -> Result<(Box<dyn System>, Option<Speaker>)> {
    // A hidden game runs at any speed, and nobody wants to hear that.
    if setup.hidden || setup.mute {
        let mut sound = SoundSystem::headless(DEFAULT_SAMPLE_RATE);
        sound.set_asset_folder(&setup.folder);
        sound.make_builtins();
        sound.set_hits(hits);
        return Ok((Box::new(sound), None));
    }
    let (mut sound, fill) = create_audio_pair(DEFAULT_SAMPLE_RATE).map_err(|e| format!("sound: {e:?}"))?;
    sound.set_asset_folder(&setup.folder);
    sound.make_builtins();
    sound.set_hits(hits);
    let speaker = Speaker::open(DEFAULT_SAMPLE_RATE as u32, fill);
    Ok((Box::new(sound), Some(speaker)))
}

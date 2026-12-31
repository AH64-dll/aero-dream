//! How loud each kind of sound is, sounds that wait while a menu holds time, slow motion, and the click of buttons.
use crate::types::{BUS_AMBIENCE, BUS_MASTER, BUS_MUSIC, BUS_SFX, BUS_SPEECH, BUS_UI};
use crate::{default_buses, SoundSystem};
use aero_audio::{Command, PlayParams};
use aero_script::{rows, Loudness, Tempo};
use aero_world::{Event, World};

/// Music and buttons go on in a menu.
const OF_THE_WORLD: u32 = 1 << BUS_SFX | 1 << BUS_AMBIENCE | 1 << BUS_SPEECH;

pub(crate) struct Levels {
    sent: [f32; 6],
    is_held: bool,
    /// Clicks that were already heard while time stood still.
    clicked: usize,
    /// How much lower the world sounds, because time is slow.
    slow: f32,
    /// How much of the music is behind a wall right now, and how much of it the mixer knows.
    muffle: f32,
    muffled: f32,
}

/// Of the way from open to muffled in one tick.
const MUFFLE_STEP: f32 = 1.0 / 12.0;
/// The filter for this much muffling, in hertz: open is above what anybody hears, and 1 is only the bass.
fn cutoff(muffle: f32) -> f32 {
    20_000.0 * (250.0f32 / 20_000.0).powf(muffle.clamp(0.0, 1.0))
}

impl Default for Levels {
    fn default() -> Levels {
        Levels { sent: [1.0; 6], is_held: false, clicked: 0, slow: 1.0, muffle: 0.0, muffled: 0.0 }
    }
}

impl Levels {
    pub fn slow_of(&self, bus: usize) -> f32 {
        if OF_THE_WORLD >> bus & 1 != 0 { self.slow } else { 1.0 }
    }
}

impl SoundSystem {
    /// While time stands still.
    pub(crate) fn hold(&mut self, world: &World) {
        self.hold_buses(true);
        self.send_levels(world);
        self.send_muffle(world);
        self.heard.clear();
        let clicks = clicks(world, world.events.now());
        if clicks > self.levels.clicked {
            self.click();
        }
        self.levels.clicked = clicks;
    }

    /// While time goes on.
    pub(crate) fn go_on(&mut self, world: &World) {
        self.hold_buses(false);
        self.send_levels(world);
        self.send_muffle(world);
        let speed = rows::<Tempo>(world).1.iter().map(|t| t.speed).reduce(f32::min).unwrap_or(1.0);
        self.levels.slow = if speed.is_finite() { speed.clamp(0.1, 4.0).sqrt() } else { 1.0 };
        let clicks = clicks(world, world.events.last());
        if clicks > self.levels.clicked {
            self.click();
        }
        self.levels.clicked = self.levels.clicked.saturating_sub(clicks);
    }

    fn hold_buses(&mut self, is_held: bool) {
        if let (Some(h), true) = (&mut self.handle, self.levels.is_held != is_held) {
            if h.send(Command::HoldBuses { held: if is_held { OF_THE_WORLD } else { 0 } }).is_ok() {
                self.levels.is_held = is_held;
            }
        }
    }

    /// The bus of the music has its filter in the second place. The first one is what makes room for speech.
    fn send_muffle(&mut self, world: &World) {
        let goal = rows::<aero_script::Music>(world).1.iter().map(|m| m.muffle).filter(|m| m.is_finite()).fold(0.0, f32::max).min(1.0);
        let levels = &mut self.levels;
        levels.muffle += (goal - levels.muffle).clamp(-MUFFLE_STEP, MUFFLE_STEP);
        let is_there = levels.muffle == goal;
        if levels.muffle == levels.muffled || !is_there && (levels.muffle - levels.muffled).abs() < MUFFLE_STEP * 1.5 {
            return;
        }
        let Some(h) = &mut self.handle else { return };
        let sent = if levels.muffle <= 0.0 {
            h.send(aero_audio::Command::ClearBusEffect { bus: BUS_MUSIC, slot: 1 })
        } else {
            h.set_bus_effect(BUS_MUSIC, 1, &aero_audio::EffectDesc::Filter { kind: aero_audio::FilterKind::LowPass, freq_hz: cutoff(levels.muffle), q: 0.707, gain_db: 0.0 })
        };
        if sent.is_ok() {
            levels.muffled = levels.muffle;
        }
    }

    fn send_levels(&mut self, world: &World) {
        let l = aero_script::components::own::<Loudness>(world).unwrap_or_default();
        let mut all = [1.0; 6];
        all[BUS_MASTER] = l.all;
        all[BUS_MUSIC] = l.music;
        all[BUS_SFX] = l.effects;
        all[BUS_AMBIENCE] = l.nature;
        all[BUS_SPEECH] = l.voices;
        all[BUS_UI] = l.interface;
        if all == self.levels.sent {
            return;
        }
        let Some(h) = &mut self.handle else { return };
        for (bus, usual) in default_buses().iter().enumerate() {
            let level = if all[bus].is_finite() { all[bus].clamp(0.0, 2.0) } else { 1.0 };
            // Squared, since ears hear half the pressure as much more than half as loud.
            if level != self.levels.sent[bus] && h.send(Command::SetBusGain { bus, gain: usual.gain * level * level }).is_ok() {
                self.levels.sent[bus] = level;
            }
        }
    }

    fn click(&mut self) {
        let Some((sound, ..)) = self.resolve_sound("ui_click") else { return };
        if let Some(h) = &mut self.handle {
            let _ = h.play(sound, PlayParams { bus: BUS_UI, gain: 0.5, ..PlayParams::default() });
        }
    }
}

fn clicks(world: &World, events: &[Event]) -> usize {
    events.iter().filter(|e| world.texts.get(e.kind) == "click" && e.source.is_none()).count()
}

#[cfg(test)]
mod tests {
    use super::cutoff;

    #[test]
    fn muffled_music_keeps_only_its_bass() {
        assert!((cutoff(0.0) - 20_000.0).abs() < 1.0 && (cutoff(1.0) - 250.0).abs() < 1.0);
        assert!((2_000.0..2_500.0).contains(&cutoff(0.5)));
    }
}

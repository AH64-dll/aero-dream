//! Recordings: a saved game and the controls of every tick after it. Playing one again must give the same game.
use crate::{Game, Result, System};
use aero_script::Controls;
use aero_world::bytes::{put, put_text, put_words, Reader};

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Recording {
    pub start: Vec<u8>,
    /// Controls, and for how many ticks in a row they were the same.
    pub inputs: Vec<(Controls, u32)>,
    /// What the player did in menus: in which tick, in which system, and what it says about it.
    pub acts: Vec<(u32, String, Vec<u8>)>,
    /// The hash of the world at the end.
    pub end: u64,
}

pub(crate) struct Recorder {
    pub name: String,
    pub recording: Recording,
    ticks: u32,
}

impl Recorder {
    pub fn note(&mut self, controls: &Controls, systems: &[Box<dyn System>]) {
        for system in systems {
            let did = system.did();
            if !did.is_empty() {
                self.recording.acts.push((self.ticks, system.name().into(), did));
            }
        }
        self.ticks = self.ticks.saturating_add(1);
        match self.recording.inputs.last_mut() {
            Some((last, count)) if last == controls && *count < u32::MAX => *count += 1,
            _ => self.recording.inputs.push((*controls, 1)),
        }
    }
}

const MAGIC: u32 = u32::from_le_bytes(*b"AREC");

impl Recording {
    pub fn ticks(&self) -> u32 {
        self.inputs.iter().fold(0, |sum, i| sum.saturating_add(i.1))
    }

    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        put_words(&mut out, &[MAGIC, 2, self.end as u32, (self.end >> 32) as u32, self.start.len() as u32]);
        out.extend_from_slice(&self.start);
        put(&mut out, self.inputs.len() as u32);
        for (c, count) in &self.inputs {
            let (walk, look) = (c.walk, c.look);
            let floats = [walk.x, walk.y, look.x, look.y].map(f32::to_bits);
            put_words(&mut out, &floats);
            put_words(&mut out, &[c.held, c.pressed, c.released, *count]);
        }
        put(&mut out, self.acts.len() as u32);
        for (tick, name, did) in &self.acts {
            put_words(&mut out, &[*tick, did.len() as u32]);
            put_text(&mut out, name);
            out.extend_from_slice(did);
        }
        out
    }

    pub fn load(bytes: &[u8]) -> Result<Recording> {
        let mut r = Reader::new(bytes);
        if r.u32()? != MAGIC {
            return Err("this isn't a recording".into());
        }
        let version = r.u32()?;
        if !(1..=2).contains(&version) {
            return Err("this recording was made by another version of the engine".into());
        }
        let end = r.u64()?;
        let length = r.u32()? as usize;
        let start = r.take(length)?.to_vec();
        let mut inputs = Vec::new();
        for _ in 0..r.count(32)? {
            let w = r.words(8)?;
            let f = |i: usize| f32::from_bits(w[i]);
            let mut c = Controls { held: w[4], pressed: w[5], released: w[6], ..Controls::default() };
            (c.walk.x, c.walk.y, c.look.x, c.look.y) = (f(0), f(1), f(2), f(3));
            if ![c.walk.x, c.walk.y, c.look.x, c.look.y].iter().all(|v| v.is_finite()) {
                return Err("the recording holds broken numbers".into());
            }
            inputs.push((c, w[7]));
        }
        let mut acts = Vec::new();
        for _ in 0..if version > 1 { r.count(12)? } else { 0 } {
            let (tick, length) = (r.u32()?, r.u32()? as usize);
            let name = r.text()?.to_string();
            acts.push((tick, name, r.take(length)?.to_vec()));
        }
        Ok(Recording { start, inputs, acts, end })
    }
}

impl Game {
    pub fn start_recording(&mut self, name: &str) {
        let recording = Recording { start: self.save(), ..Recording::default() };
        self.recorder = Some(Recorder { name: name.into(), recording, ticks: 0 });
    }

    /// Ends it and gives it, with its name.
    pub fn end_recording(&mut self) -> Option<(String, Recording)> {
        let mut recorder = self.recorder.take()?;
        recorder.recording.end = self.world.hash();
        Some((recorder.name, recorder.recording))
    }

    /// An edit from outside can't be played again, so a recording ends before it.
    pub(crate) fn stop_recording(&mut self, why: &str) {
        self.tell_change();
        if let Some((name, recording)) = self.end_recording() {
            let ticks = recording.ticks();
            let done = self.folder.write(&format!("{name}.rec"), &recording.save());
            self.log.push(match done {
                Ok(()) => format!("recording {name} ended after {ticks} ticks, because {why}"),
                Err(e) => format!("recording {name} is lost: {e}"),
            });
        }
    }

    /// Plays it as fast as possible. True if the game came out the same.
    pub fn replay(&mut self, recording: &Recording) -> Result<bool> {
        self.load(&recording.start)?;
        let (mut tick, mut acts) = (0, recording.acts.iter().peekable());
        for (controls, count) in &recording.inputs {
            for _ in 0..*count {
                while let Some((_, name, did)) = acts.next_if(|a| a.0 <= tick) {
                    self.systems.iter_mut().filter(|s| s.name() == name).for_each(|s| s.redo(did));
                }
                tick += 1;
                self.folder.checkpoint(&self.world, &self.systems);
                self.pass(&[(0, *controls)]);
            }
        }
        Ok(self.world.hash() == recording.end)
    }
}

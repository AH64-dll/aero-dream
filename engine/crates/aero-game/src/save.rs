//! A whole game in bytes: the world, and what each system remembers.
use crate::{Game, Result};
use aero_world::bytes::{put, put_text, put_words, Reader};

pub(crate) const MAGIC: u32 = u32::from_le_bytes(*b"AGAM");

pub(crate) fn join(world: &[u8], systems: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::with_capacity(world.len() + 64);
    put_words(&mut out, &[MAGIC, 1, world.len() as u32]);
    out.extend_from_slice(world);
    put(&mut out, systems.len() as u32);
    for (name, bytes) in systems {
        put_text(&mut out, name);
        put(&mut out, bytes.len() as u32);
        out.extend_from_slice(bytes);
    }
    out
}

pub(crate) fn encode(out: &mut Vec<u8>, world: &aero_world::World, systems: &[Box<dyn crate::System>]) {
    out.clear();
    put_words(out, &[MAGIC, 1, 0]);
    world.append_save(out);
    let length = (out.len() - 12) as u32;
    out[8..12].copy_from_slice(&length.to_le_bytes());
    append_systems(out, systems);
}

pub(crate) fn append_systems(out: &mut Vec<u8>, systems: &[Box<dyn crate::System>]) {
    put(out, systems.len() as u32);
    for system in systems {
        let bytes = system.save();
        put_text(out, system.name());
        put(out, bytes.len() as u32);
        out.extend_from_slice(&bytes);
    }
}

impl Game {
    pub fn save(&self) -> Vec<u8> {
        let mut out = Vec::new();
        encode(&mut out, &self.world, &self.systems);
        out
    }

    /// If it fails, the game goes on as it was.
    pub fn load(&mut self, bytes: &[u8]) -> Result<()> {
        self.restore(bytes, false)?;
        self.tell_change();
        self.forget_slots();
        Ok(())
    }

    /// The same game as a moment ago, after something was tried. `keeps_own`: a guest gets the host's world, but its
    /// screen stays as it is.
    pub(crate) fn restore(&mut self, bytes: &[u8], keeps_own: bool) -> Result<()> {
        let mut r = Reader::new(bytes);
        if r.u32()? != MAGIC || r.u32()? != 1 {
            return Err("this isn't a saved game".into());
        }
        let length = r.u32()? as usize;
        let mut world = self.world.load_into(r.take(length)?)?;
        let mut parts = Vec::new();
        for _ in 0..r.count(8)? {
            let name = r.text()?;
            let length = r.u32()? as usize;
            parts.push((name, r.take(length)?));
        }
        self.scripts.attach(&mut world)?;
        let before: Vec<Vec<u8>> = self.systems.iter().map(|s| s.save()).collect();
        for i in 0..self.systems.len() {
            if keeps_own && self.systems[i].is_personal() {
                continue;
            }
            // A system that is new since the save starts with nothing.
            let bytes = parts.iter().find(|p| p.0 == self.systems[i].name()).map_or(&[][..], |p| p.1);
            let Err(why) = self.systems[i].load(&world, bytes) else { continue };
            // The game may be older than the system. The world matters more than what the system had in mind.
            let name = self.systems[i].name();
            let note = format!("WARNING {name} starts new in this game: {why}");
            if let Err(why) = self.systems[i].load(&world, &[]) {
                for (system, bytes) in self.systems.iter_mut().zip(&before) {
                    let _ = system.load(&self.world, bytes);
                }
                let _ = self.scripts.attach(&mut self.world);
                return Err(format!("{name}: {why}"));
            }
            self.log.push(note);
        }
        self.world = world;
        self.folder.invalidate();
        Ok(())
    }
}

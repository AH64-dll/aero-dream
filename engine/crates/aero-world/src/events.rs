use crate::{Entity, Text};
use aero_math::Vec3;

/// Something that happened, for scripts, sound, effects and agents to notice.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Event {
    pub kind: Text,
    pub source: Entity,
    pub target: Entity,
    pub value: f32,
    pub at: Vec3,
}

/// Events of the current tick, and those of the tick before, which systems read.
#[derive(Clone, Default)]
pub struct Events {
    pub(crate) now: Vec<Event>,
    pub(crate) last: Vec<Event>,
}

/// A script that sends events in an endless loop mustn't use up all memory.
const MOST: usize = 65_536;

impl Events {
    /// False if this tick already has too many.
    pub fn send(&mut self, event: Event) -> bool {
        let room = self.now.len() < MOST;
        if room {
            self.now.push(event);
        }
        room
    }
    /// From outside of a tick, such as an agent's command: the next one hears it, as if it had been sent in the last.
    pub fn tell(&mut self, event: Event) {
        self.last.push(event);
    }
    /// Those of the last finished tick, in the order they were sent.
    pub fn last(&self) -> &[Event] {
        &self.last
    }
    pub fn now(&self) -> &[Event] {
        &self.now
    }
    pub(crate) fn turn(&mut self) {
        std::mem::swap(&mut self.now, &mut self.last);
        self.now.clear();
    }
}

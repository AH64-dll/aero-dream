//! Memory that a game shares with its supervisor. The game publishes one slot at a time, and the supervisor reads
//! only after the game has ended. Linux hands an anonymous mapping down through fork. Windows hands down the
//! handle of one.
use std::io::{Error, Result};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[cfg_attr(unix, path = "memory_unix.rs")]
#[cfg_attr(windows, path = "memory_windows.rs")]
mod memory;

const MAX: usize = 256 * 1024 * 1024;
const HEADER: usize = 4096;
const TOTAL: usize = HEADER + 2 * MAX;

pub(crate) struct Checkpoint {
    memory: memory::Shared,
    /// How much of each slot was made usable.
    ready: [usize; 2],
}

// Ownership can move between threads. Writes require exclusive access, with the
// Folder mutex guarding clones in the same process. No references escape a call.
unsafe impl Send for Checkpoint {}

/// Counts how often scripts began and ended: odd while they run. It needs no lock, or a game would wait for whoever
/// copies a checkpoint.
#[derive(Clone)]
pub(crate) struct Turns {
    at: NonNull<AtomicUsize>,
    /// Keeps the memory there.
    _memory: Arc<Mutex<Checkpoint>>,
}

// Only atomic accesses go through the address, and the memory lives as long as this.
unsafe impl Send for Turns {}
unsafe impl Sync for Turns {}

impl Turns {
    pub fn of(memory: &Arc<Mutex<Checkpoint>>) -> Self {
        // Lies behind the first word of the page that begins the memory, which never moves.
        let first = memory.lock().unwrap_or_else(|e| e.into_inner()).memory.at().cast::<AtomicUsize>();
        Self { at: unsafe { first.add(1) }, _memory: memory.clone() }
    }

    fn count(&self) -> &AtomicUsize {
        unsafe { self.at.as_ref() }
    }

    /// The game says that its scripts begin or end.
    pub fn scripts_run(&self, run: bool) {
        let old = self.count().load(Ordering::Relaxed);
        self.count().store((old | 1) + !run as usize, Ordering::Release);
    }

    /// For the supervisor: the same number twice means that the same scripts still run.
    pub fn running_scripts(&self) -> Option<usize> {
        Some(self.count().load(Ordering::Acquire)).filter(|n| n % 2 == 1)
    }
}

/// The slot that is being filled. It becomes real memory only as far as it is used.
struct Slot<'a> {
    at: NonNull<u8>,
    ready: &'a mut usize,
}

impl Slot<'_> {
    /// The first `end` bytes. Fresh ones are zero.
    fn upto(&mut self, end: usize) -> Result<&mut [u8]> {
        if end > MAX {
            return Err(Error::other("checkpoint exceeds slot capacity"));
        }
        if end > *self.ready {
            let more = end.next_multiple_of(1 << 20).min(MAX);
            unsafe { memory::make_usable(self.at.as_ptr(), more)? };
            *self.ready = more;
        }
        // Usable pages are initialized, the slot is disjoint from the header and the published slot, and the
        // exclusive borrow prevents simultaneous writers.
        Ok(unsafe { std::slice::from_raw_parts_mut(self.at.as_ptr(), end) })
    }
}

impl Checkpoint {
    pub fn new() -> Result<Self> {
        Self::over(memory::Shared::new(TOTAL)?)
    }

    /// The supervisor's memory, in the game that it started.
    #[cfg(windows)]
    pub fn inherited(handle: usize) -> Result<Self> {
        Self::over(memory::Shared::open(handle, TOTAL)?)
    }

    /// What a game that this program starts needs to share the memory.
    #[cfg(windows)]
    pub fn handle(&self) -> usize {
        self.memory.handle()
    }

    fn over(memory: memory::Shared) -> Result<Self> {
        unsafe { memory::make_usable(memory.at().as_ptr(), HEADER)? };
        Ok(Self { memory, ready: [0; 2] })
    }

    fn tag(&self) -> &AtomicUsize {
        // The address starts a page. Only atomic accesses touch the first word.
        unsafe { &*self.memory.at().as_ptr().cast::<AtomicUsize>() }
    }

    fn slot(&self, index: usize) -> NonNull<u8> {
        debug_assert!(index < 2);
        // Both slots and the header fit in TOTAL.
        unsafe { self.memory.at().add(HEADER + index * MAX) }
    }

    /// Length and slot number are committed together. A crash before the release store
    /// leaves the previous slot active even if the inactive slot has been partially written.
    fn write(&mut self, fill: impl FnOnce(&mut Slot) -> Result<usize>) -> Result<()> {
        let next = (self.tag().load(Ordering::Acquire) & 1) ^ 1;
        let at = self.slot(next);
        let len = fill(&mut Slot { at, ready: &mut self.ready[next] })?;
        if len == 0 || len > self.ready[next] {
            return Err(Error::other("invalid checkpoint size"));
        }
        self.tag().store((len << 1) | next, Ordering::Release);
        Ok(())
    }

    pub fn publish(
        &mut self,
        world: &aero_world::World,
        systems: &[Box<dyn crate::System>],
        scratch: &mut Vec<u8>,
    ) -> Result<()> {
        use aero_world::bytes::{put, put_words};
        self.write(|slot| {
            scratch.clear();
            put_words(scratch, &[crate::save::MAGIC, 1]);
            put(scratch, 0);
            let mut used = 0;
            let mut failed = None;
            let mut emit = |bytes: &[u8]| {
                let end = used + bytes.len();
                match slot.upto(end) {
                    Ok(slot) => slot[used..end].copy_from_slice(bytes),
                    Err(why) => failed = Some(why),
                }
                used = end;
            };
            world.append_save_with(scratch, |prefix, words| {
                if cfg!(target_endian = "little") && words.len() >= 256 {
                    emit(prefix);
                    prefix.clear();
                    // u32 has no padding and all words are initialized and borrowed for this call.
                    let bytes =
                        unsafe { std::slice::from_raw_parts(words.as_ptr().cast::<u8>(), words.len() * 4) };
                    emit(bytes);
                } else {
                    put_words(prefix, words);
                }
            });
            emit(scratch);
            let world_length = used - 12;
            scratch.clear();
            crate::save::append_systems(scratch, systems);
            if let Some(why) = failed {
                return Err(why);
            }
            let end = used + scratch.len();
            let slot = slot.upto(end)?;
            slot[8..12].copy_from_slice(&(world_length as u32).to_le_bytes());
            slot[used..end].copy_from_slice(scratch);
            Ok(end)
        })
    }

    pub fn latest(&self) -> Result<Vec<u8>> {
        let tag = self.tag().load(Ordering::Acquire);
        let len = tag >> 1;
        if len == 0 || len > MAX {
            return Err(Error::other("no valid checkpoint"));
        }
        // The published prefix is initialized and the child has exited before recovery.
        Ok(unsafe { std::slice::from_raw_parts(self.slot(tag & 1).as_ptr(), len) }.to_vec())
    }
}

#[test]
fn partial_write_keeps_last_published_slot() {
    let mut data = Checkpoint::new().unwrap();
    assert!(data.latest().is_err());
    data.write(|slot| {
        slot.upto(5)?.copy_from_slice(b"first");
        Ok(5)
    })
    .unwrap();
    data.write(|slot| {
        slot.upto(6)?.copy_from_slice(b"second");
        Ok(6)
    })
    .unwrap();
    assert!(data
        .write(|slot| {
            slot.upto(32)?.fill(0xff);
            Err(Error::other("interrupted"))
        })
        .is_err());
    assert_eq!(data.latest().unwrap(), b"second");
    data.write(|slot| {
        slot.upto(2)?.copy_from_slice(b"ok");
        Ok(2)
    })
    .unwrap();
    assert_eq!(data.latest().unwrap(), b"ok");
}

#[test]
fn streamed_game_matches_normal_save_across_slot_reuse() {
    use aero_world::{Field, Kind, Schema, Value, World};
    struct State;
    impl crate::System for State {
        fn name(&self) -> &'static str {
            "counter"
        }
        fn step(&mut self, _: &mut World, _: &crate::Around) {}
        fn save(&self) -> Vec<u8> {
            vec![3, 1, 4, 1, 5]
        }
    }
    let systems: Vec<Box<dyn crate::System>> = vec![Box::new(State)];
    let mut scratch = Vec::new();
    let mut data = Checkpoint::new().unwrap();
    let mut world = World::new();
    let id = world
        .define(Schema::new("test", vec![Field::new("n", Kind::U32)]).unwrap())
        .unwrap();
    for count in [0, 255, 1, 2000, 3] {
        for i in 0..count {
            let e = world.spawn(None);
            world.add(e, id).unwrap();
            world.set(e, "test", "n", &Value::U32(i)).unwrap();
        }
        world.end_tick();
        let mut expected = Vec::new();
        crate::save::encode(&mut expected, &world, &systems);
        data.publish(&world, &systems, &mut scratch).unwrap();
        assert_eq!(data.latest().unwrap(), expected);
    }
}

#[test]
fn each_run_of_scripts_has_its_own_number() {
    let data = Turns::of(&Arc::new(Mutex::new(Checkpoint::new().unwrap())));
    assert_eq!(data.running_scripts(), None);
    data.scripts_run(true);
    let first = data.running_scripts();
    assert!(first.is_some());
    assert_eq!(data.running_scripts(), first);
    data.scripts_run(false);
    assert_eq!(data.running_scripts(), None);
    data.scripts_run(true);
    assert!(data.running_scripts() > first);
    // The next game begins in the middle of what the last one didn't end.
    data.scripts_run(true);
    data.scripts_run(false);
    assert_eq!(data.running_scripts(), None);
}

#[test]
fn a_slot_grows_and_stops_at_its_end() {
    let mut data = Checkpoint::new().unwrap();
    let long = (3 << 20) + 7;
    data.write(|slot| {
        slot.upto(1)?[0] = 9;
        slot.upto(long)?[long - 1] = 5;
        assert!(slot.upto(MAX + 1).is_err());
        Ok(long)
    })
    .unwrap();
    let read = data.latest().unwrap();
    assert_eq!((read.len(), read[0], read[1], read[long - 1]), (long, 9, 0, 5));
    // More than was ever made usable can't be published.
    assert!(data.write(|slot| slot.upto(1).map(|_| MAX)).is_err());
}

/// Windows tells the game a handle. Here both ends are in one program.
#[cfg(windows)]
#[test]
fn the_other_end_reads_what_was_published() {
    let supervisor = Checkpoint::new().unwrap();
    let mut game = Checkpoint::inherited(supervisor.handle()).unwrap();
    game.write(|slot| slot.upto(4).map(|s| s.copy_from_slice(b"tick")).map(|_| 4)).unwrap();
    assert_eq!(supervisor.latest().unwrap(), b"tick");
    // The game gives back only its own view.
    std::mem::forget(game);
    assert!(Checkpoint::inherited(0x7fff_fff0).is_err());
}

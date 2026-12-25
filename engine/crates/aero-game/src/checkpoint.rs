//! Linux shared anonymous mapping inherited across fork. The game publishes one slot
//! at a time. The supervisor reads only after waitpid has reaped the game.
use std::ffi::c_void;
use std::io::{Error, Result};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicUsize, Ordering};

#[cfg(unix)]
unsafe extern "C" {
    fn mmap(addr: *mut c_void, len: usize, prot: i32, flags: i32, fd: i32, offset: i64) -> *mut c_void;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(addr: *mut c_void, size: usize, alloc_type: u32, protect: u32) -> *mut c_void;
    fn VirtualFree(addr: *mut c_void, size: usize, free_type: u32) -> i32;
}

const MAX: usize = 256 * 1024 * 1024;
const HEADER: usize = 4096;
const TOTAL: usize = HEADER + 2 * MAX;
#[cfg(unix)]
const READ_WRITE: i32 = 3;
#[cfg(unix)]
const SHARED_ANONYMOUS: i32 = 1 | 0x20;
#[cfg(windows)]
const MEM_COMMIT_RESERVE: u32 = 0x3000;
#[cfg(windows)]
const PAGE_READWRITE: u32 = 0x04;
#[cfg(windows)]
const MEM_RELEASE: u32 = 0x8000;

pub(crate) struct Checkpoint(NonNull<u8>);

// Ownership can move between threads. Writes require exclusive access, with the
// Folder mutex guarding clones in the same process. No references escape a call.
unsafe impl Send for Checkpoint {}

impl Checkpoint {
    pub fn new() -> Result<Self> {
        // Only touched pages consume physical memory. Anonymous mappings start zeroed.
        #[cfg(unix)]
        let raw = unsafe { mmap(std::ptr::null_mut(), TOTAL, READ_WRITE, SHARED_ANONYMOUS, -1, 0) };
        #[cfg(windows)]
        let raw = unsafe { VirtualAlloc(std::ptr::null_mut(), TOTAL, MEM_COMMIT_RESERVE, PAGE_READWRITE) };
        if raw.is_null() || raw as isize == -1 {
            return Err(Error::other("no address space for checkpoints"));
        }
        let ptr = NonNull::new(raw.cast()).ok_or_else(|| Error::other("null rescue mapping"))?;
        Ok(Self(ptr))
    }

    fn tag(&self) -> &AtomicUsize {
        // mmap returns a page-aligned address. Only atomic accesses touch the first word.
        unsafe { &*self.0.as_ptr().cast::<AtomicUsize>() }
    }

    fn slot(&self, index: usize) -> *mut u8 {
        debug_assert!(index < 2);
        // Both slots and the header fit in TOTAL.
        unsafe { self.0.as_ptr().add(HEADER + index * MAX) }
    }

    /// Length and slot number are committed together. A crash before the release store
    /// leaves the previous slot active even if the inactive slot has been partially written.
    fn write(&mut self, fill: impl FnOnce(&mut [u8]) -> Result<usize>) -> Result<()> {
        let next = (self.tag().load(Ordering::Acquire) & 1) ^ 1;
        // Anonymous pages are initialized, the slot is disjoint from the header and
        // published slot, and the exclusive borrow prevents simultaneous writers.
        let slot = unsafe { std::slice::from_raw_parts_mut(self.slot(next), MAX) };
        let len = fill(slot)?;
        if len == 0 || len > MAX {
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
            let mut emit = |bytes: &[u8]| {
                let end = used + bytes.len();
                if end <= slot.len() {
                    slot[used..end].copy_from_slice(bytes);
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
            let end = used + scratch.len();
            if end > slot.len() {
                return Err(Error::other("checkpoint exceeds slot capacity"));
            }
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
        Ok(unsafe { std::slice::from_raw_parts(self.slot(tag & 1), len) }.to_vec())
    }
}

impl Drop for Checkpoint {
    fn drop(&mut self) {
        // This process's final owner releases exactly the mapping allocated in new.
        #[cfg(unix)]
        unsafe { munmap(self.0.as_ptr().cast(), TOTAL) };
        #[cfg(windows)]
        unsafe { VirtualFree(self.0.as_ptr().cast(), 0, MEM_RELEASE) };
    }
}

#[test]
fn partial_write_keeps_last_published_slot() {
    let mut data = Checkpoint::new().unwrap();
    assert!(data.latest().is_err());
    data.write(|slot| {
        slot[..5].copy_from_slice(b"first");
        Ok(5)
    })
    .unwrap();
    data.write(|slot| {
        slot[..6].copy_from_slice(b"second");
        Ok(6)
    })
    .unwrap();
    assert!(data
        .write(|slot| {
            slot[..32].fill(0xff);
            Err(Error::other("interrupted"))
        })
        .is_err());
    assert_eq!(data.latest().unwrap(), b"second");
    data.write(|slot| {
        slot[..2].copy_from_slice(b"ok");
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

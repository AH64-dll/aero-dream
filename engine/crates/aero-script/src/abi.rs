//! The border between the engine and a script module. Both sides may come from different compilers and have
//! different heaps, so only plain C values cross it, and each side frees what it made.
use aero_math::{Quat, Vec3};
use aero_world::{Entity, Event};
use std::ffi::c_void;

/// Goes up when anything in this file changes. A module with another number is refused.
pub const VERSION: u32 = 2;

/// Where a table is now. Valid until a component is added or removed.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct TableView {
    pub words: *mut u32,
    pub entities: *const u32,
    /// The row of each entity index, or `u32::MAX`.
    pub rows: *const u32,
    pub stride: u32,
    pub len: u32,
    pub rows_len: u32,
}

/// Bytes that belong to the other side, for the length of one call.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    pub at: *const u8,
    pub len: usize,
}

impl Bytes {
    pub fn of(bytes: &[u8]) -> Self {
        Self { at: bytes.as_ptr(), len: bytes.len() }
    }
    /// # Safety
    /// They are still there.
    pub unsafe fn get<'a>(self) -> &'a [u8] {
        if self.len == 0 || self.at.is_null() {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

/// What a script can ask of the engine. `user` goes back as the first argument.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    pub user: *mut c_void,
    pub table: extern "C" fn(*mut c_void, u32, *mut TableView),
    /// The generation of the entity with this index, or 0.
    pub generation: extern "C" fn(*mut c_void, u32) -> u32,
    pub spawn: extern "C" fn(*mut c_void, Bytes) -> Entity,
    pub despawn: extern "C" fn(*mut c_void, Entity),
    /// With this row of words, over what is there.
    pub add: extern "C" fn(*mut c_void, Entity, u32, *const u32),
    pub remove: extern "C" fn(*mut c_void, Entity, u32),
    pub find: extern "C" fn(*mut c_void, Bytes) -> Entity,
    pub put_text: extern "C" fn(*mut c_void, Bytes) -> u32,
    pub get_text: extern "C" fn(*mut c_void, u32, *mut Bytes),
    pub send: extern "C" fn(*mut c_void, *const Event),
    pub events: extern "C" fn(*mut c_void, *mut *const Event) -> usize,
    pub log: extern "C" fn(*mut c_void, Bytes),
    pub ray: extern "C" fn(*mut c_void, *const RayAsk, *mut RayHit) -> bool,
    /// Where an entity is in the world, or one of its joints if there is a name.
    pub placed: extern "C" fn(*mut c_void, Entity, Bytes, *mut Spot) -> bool,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Spot {
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RayAsk {
    pub from: Vec3,
    /// Of unit length.
    pub direction: Vec3,
    pub reach: f32,
    /// Not hit, so that a thing can look out from inside itself.
    pub ignore: Entity,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct RayHit {
    pub entity: Entity,
    pub point: Vec3,
    pub normal: Vec3,
    pub distance: f32,
}

/// One call of one system.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Call {
    pub host: *const Host,
    /// The host's table for each component that the module described, in that order.
    pub tables: *const u32,
    pub table_count: u32,
    pub system: u32,
    pub tick: u64,
    pub dt: f32,
    /// The same for the same world and tick, so random choices replay.
    pub seed: u32,
}

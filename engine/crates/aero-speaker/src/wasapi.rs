//! Windows' own sound output, WASAPI in shared mode, called through its COM tables without any crate.
//!
//! It has the same few functions as `alsa.rs`. The audio thread creates, uses and drops everything here.
use std::ffi::c_void;
use std::ptr::null_mut;

type Object = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid(u32, u16, u16, [u8; 8]);

const ENUMERATOR: Guid = Guid(0xbcde_0395, 0xe52f, 0x467c, [0x8e, 0x3d, 0xc4, 0x57, 0x92, 0x91, 0x69, 0x2e]);
const I_ENUMERATOR: Guid = Guid(0xa956_64d2, 0x9614, 0x4f35, [0xa7, 0x46, 0xde, 0x8d, 0xb6, 0x36, 0x17, 0xe6]);
const I_CLIENT: Guid = Guid(0x1cb9_ad4c, 0xdbfa, 0x4c32, [0xb1, 0x78, 0xc2, 0xf5, 0x68, 0xa7, 0x03, 0xb2]);
const I_RENDER: Guid = Guid(0xf294_acfc, 0x3146, 0x4483, [0xa7, 0xbf, 0xad, 0xdc, 0xa7, 0xc2, 0x60, 0xe2]);

/// `WAVEFORMATEX`, which has no gaps: 18 bytes.
#[repr(C, packed(2))]
struct WaveFormat {
    tag: u16,
    channels: u16,
    rate: u32,
    bytes_per_second: u32,
    bytes_per_frame: u16,
    bits: u16,
    more: u16,
}

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitializeEx(reserved: Object, how: u32) -> i32;
    fn CoUninitialize();
    fn CoCreateInstance(class: *const Guid, outer: Object, context: u32, kind: *const Guid, out: *mut Object) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateEventW(security: Object, manual: i32, on: i32, name: *const u16) -> Object;
    fn WaitForSingleObject(handle: Object, ms: u32) -> u32;
    fn CloseHandle(handle: Object) -> i32;
    fn GetCurrentThread() -> Object;
    fn SetThreadPriority(thread: Object, priority: i32) -> i32;
}

/// A function of a COM object by its place in the object's table.
unsafe fn method<F: Copy>(object: Object, place: usize) -> F {
    const { assert!(std::mem::size_of::<F>() == std::mem::size_of::<usize>()) };
    unsafe { std::mem::transmute_copy::<*const c_void, F>(&*(*(object as *const *const *const c_void)).add(place)) }
}

/// Gives the object back when it goes.
struct Com(Object);

impl Drop for Com {
    fn drop(&mut self) {
        unsafe { method::<unsafe extern "system" fn(Object) -> u32>(self.0, 2)(self.0) };
    }
}

/// Runs `make` with a place for an object, which is there only if that worked.
fn made(make: impl FnOnce(*mut Object) -> i32) -> Option<Com> {
    let mut out = null_mut();
    let failed = make(&mut out) < 0;
    // Made only if it is there: an empty `Com` would call nothing's `Release` as it goes.
    (!failed && !out.is_null()).then(|| Com(out))
}

/// This thread uses COM as long as it lives.
struct Apartment;

impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct Event(Object);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// The open device. Fields are dropped from the first to the last.
pub struct WasapiPcm {
    render: Com,
    client: Com,
    event: Event,
    _com: Apartment,
    /// Frames that fit into the device's buffer, and how many we keep in it.
    room: u32,
    level: u32,
    /// It ran out of sound, and that was already reported.
    is_dry: bool,
}

const GONE: isize = -1;
/// The same number as ALSA has for it.
const RAN_DRY: isize = -32;

impl WasapiPcm {
    /// Only the system's default device can be named: another one gives `None`.
    pub fn open(device: &str, rate: u32, latency_us: u32) -> Option<Self> {
        if device != "default" {
            return None;
        }
        const MULTITHREADED: u32 = 0;
        const ALL: u32 = 0x17;
        if unsafe { CoInitializeEx(null_mut(), MULTITHREADED) } < 0 {
            return None;
        }
        let com = Apartment;
        let all = made(|out| unsafe { CoCreateInstance(&ENUMERATOR, null_mut(), ALL, &I_ENUMERATOR, out) })?;
        type Default = unsafe extern "system" fn(Object, i32, i32, *mut Object) -> i32;
        // Output, for games and music.
        let device = made(|out| unsafe { method::<Default>(all.0, 4)(all.0, 0, 1, out) })?;
        type Activate = unsafe extern "system" fn(Object, *const Guid, u32, Object, *mut Object) -> i32;
        let client = made(|out| unsafe { method::<Activate>(device.0, 3)(device.0, &I_CLIENT, ALL, null_mut(), out) })?;

        let format = WaveFormat {
            tag: 3, // floats
            channels: 2,
            rate,
            bytes_per_second: rate * 8,
            bytes_per_frame: 8,
            bits: 32,
            more: 0,
        };
        // An event tells when there is room. The system converts our rate and channels to the device's.
        const FLAGS: u32 = 0x0004_0000 | 0x8000_0000 | 0x0800_0000;
        type Initialize = unsafe extern "system" fn(Object, i32, u32, i64, i64, *const WaveFormat, Object) -> i32;
        let hundred_ns = latency_us as i64 * 10;
        let event = Event(unsafe { CreateEventW(null_mut(), 0, 0, std::ptr::null()) });
        let mut room = 0u32;
        unsafe {
            if event.0.is_null()
                || method::<Initialize>(client.0, 3)(client.0, 0, FLAGS, hundred_ns, 0, &format, null_mut()) < 0
                || method::<unsafe extern "system" fn(Object, *mut u32) -> i32>(client.0, 4)(client.0, &mut room) < 0
                || method::<unsafe extern "system" fn(Object, Object) -> i32>(client.0, 13)(client.0, event.0) < 0
            {
                return None;
            }
        }
        type Service = unsafe extern "system" fn(Object, *const Guid, *mut Object) -> i32;
        let render = made(|out| unsafe { method::<Service>(client.0, 14)(client.0, &I_RENDER, out) })?;
        // The device's buffer can be much longer than asked for. We fill only what the latency allows, but at
        // least what the system takes at once, which is 10 ms on most machines.
        let mut period = 100_000i64;
        type Period = unsafe extern "system" fn(Object, *mut i64, *mut i64) -> i32;
        unsafe { method::<Period>(client.0, 9)(client.0, &mut period, null_mut()) };
        let frames = |hundred_ns: i64| (hundred_ns.max(0) as u64 * rate as u64 / 10_000_000) as u32;
        let level = (frames(period) * 3 / 2).max(frames(hundred_ns)).clamp(1, room.max(1));
        // Before `out`, which ends this thread's use of COM if one of the last steps fails. Given back after that, they would
        // call into a library that may be gone.
        drop((device, all));
        let mut out = Self { render, client, event, _com: com, room, level, is_dry: false };
        // The first moments are silent, so that the mixer has time for its first block.
        let quiet = vec![0.0f32; level as usize * 2];
        out.put(&quiet, level)?;
        out.simple(10)?;
        Some(out)
    }

    /// `Start` is 10, `Stop` is 11.
    fn simple(&self, place: usize) -> Option<()> {
        let done = unsafe { method::<unsafe extern "system" fn(Object) -> i32>(self.client.0, place)(self.client.0) };
        (done >= 0).then_some(())
    }

    /// Frames that still wait to be played.
    fn waiting(&self) -> Option<u32> {
        let mut frames = 0;
        type Padding = unsafe extern "system" fn(Object, *mut u32) -> i32;
        let done = unsafe { method::<Padding>(self.client.0, 6)(self.client.0, &mut frames) };
        (done >= 0).then_some(frames)
    }

    /// `frames` must fit both into `samples` and into the free part of the buffer.
    fn put(&mut self, samples: &[f32], frames: u32) -> Option<()> {
        type Get = unsafe extern "system" fn(Object, u32, *mut *mut f32) -> i32;
        type Release = unsafe extern "system" fn(Object, u32, u32) -> i32;
        let samples = samples.get(..frames as usize * 2)?;
        let mut to = null_mut();
        unsafe {
            if method::<Get>(self.render.0, 3)(self.render.0, frames, &mut to) < 0 || to.is_null() {
                return None;
            }
            std::ptr::copy_nonoverlapping(samples.as_ptr(), to, samples.len());
            (method::<Release>(self.render.0, 4)(self.render.0, frames, 0) >= 0).then_some(())
        }
    }

    /// Waits until there is room. Gives the frames written, 0 if there was none for a while, or a negative number
    /// for `recover`.
    pub fn write(&mut self, samples: &[f32], frames: usize) -> isize {
        const PATIENCE_MS: u32 = 100;
        let Some(waiting) = self.waiting() else { return GONE };
        if waiting == 0 && !self.is_dry {
            self.is_dry = true;
            return RAN_DRY;
        }
        let free = self.level.min(self.room).saturating_sub(waiting).min(frames as u32);
        if free == 0 {
            unsafe { WaitForSingleObject(self.event.0, PATIENCE_MS) };
            return 0;
        }
        self.is_dry = false;
        self.put(samples, free).map_or(GONE, |_| free as isize)
    }

    /// After a gap the sound just goes on. An unplugged device never comes back, and the speaker opens the new
    /// default one instead.
    pub fn recover(&mut self, error: isize) -> i32 {
        if error == GONE { -1 } else { 0 }
    }

    pub fn delay_frames(&mut self) -> Option<i64> {
        self.waiting().map(i64::from)
    }
}

impl Drop for WasapiPcm {
    fn drop(&mut self) {
        let _ = self.simple(11);
    }
}

/// The mixer has a few milliseconds for each block, so it goes before the threads that draw and simulate.
pub fn raise_thread_priority() {
    const TIME_CRITICAL: i32 = 15;
    unsafe { SetThreadPriority(GetCurrentThread(), TIME_CRITICAL) };
}

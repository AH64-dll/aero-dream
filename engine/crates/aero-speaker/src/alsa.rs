//! Runtime-loaded ALSA (`libasound.so.2`) dynamic bindings via `dlopen` (zero `#[link]`, zero crates).
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

pub const SND_PCM_STREAM_PLAYBACK: c_int = 0;
pub const SND_PCM_FORMAT_FLOAT_LE: c_int = 14;
pub const SND_PCM_ACCESS_RW_INTERLEAVED: c_int = 3;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

type FnOpen = unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int;
type FnClose = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnSetParams =
    unsafe extern "C" fn(*mut c_void, c_int, c_int, c_uint, c_uint, c_int, c_uint) -> c_int;
type FnWritei = unsafe extern "C" fn(*mut c_void, *const c_void, c_ulong) -> c_long;
type FnRecover = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> c_int;
type FnPrepare = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnDelay = unsafe extern "C" fn(*mut c_void, *mut c_long) -> c_int;
type FnDrop = unsafe extern "C" fn(*mut c_void) -> c_int;

/// Dynamically loaded ALSA PCM function table.
pub struct AlsaLib {
    handle: *mut c_void,
    open: FnOpen,
    close: FnClose,
    set_params: FnSetParams,
    writei: FnWritei,
    recover: FnRecover,
    prepare: FnPrepare,
    delay: FnDelay,
    drop_pcm: FnDrop,
}

// Safety: ALSA library function pointers are process-global immutable addresses once resolved.
unsafe impl Send for AlsaLib {}
unsafe impl Sync for AlsaLib {}

impl Drop for AlsaLib {
    fn drop(&mut self) {
        if !self.handle.is_null() {
            unsafe { dlclose(self.handle) };
        }
    }
}

unsafe fn sym<T: Copy>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let ptr = unsafe { dlsym(handle, name.as_ptr().cast()) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { std::mem::transmute_copy::<*mut c_void, T>(&ptr) })
    }
}

impl AlsaLib {
    /// Attempts to open `libasound.so.2` at run time without compile-time linking.
    pub fn load() -> Option<Self> {
        let handle = unsafe { dlopen(c"libasound.so.2".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if handle.is_null() {
            return None;
        }
        unsafe {
            let open = sym(handle, b"snd_pcm_open\0")?;
            let close = sym(handle, b"snd_pcm_close\0")?;
            let set_params = sym(handle, b"snd_pcm_set_params\0")?;
            let writei = sym(handle, b"snd_pcm_writei\0")?;
            let recover = sym(handle, b"snd_pcm_recover\0")?;
            let prepare = sym(handle, b"snd_pcm_prepare\0")?;
            let delay = sym(handle, b"snd_pcm_delay\0")?;
            let drop_pcm = sym(handle, b"snd_pcm_drop\0")?;
            Some(Self { handle, open, close, set_params, writei, recover, prepare, delay, drop_pcm })
        }
    }
}

/// Active ALSA playback handle writing interleaved stereo `f32`.
pub struct AlsaPcm {
    lib: AlsaLib,
    pcm: *mut c_void,
}

unsafe impl Send for AlsaPcm {}

impl AlsaPcm {
    /// Opens `device` (e.g. `"default"`, which routes to PipeWire on desktop Linux).
    pub fn open(device: &str, rate: u32, latency_us: u32) -> Option<Self> {
        let lib = AlsaLib::load()?;
        let mut dev_bytes = device.as_bytes().to_vec();
        dev_bytes.push(0);
        let mut pcm: *mut c_void = std::ptr::null_mut();
        let rc = unsafe { (lib.open)(&mut pcm, dev_bytes.as_ptr().cast(), SND_PCM_STREAM_PLAYBACK, 0) };
        if rc < 0 || pcm.is_null() {
            return None;
        }
        let cfg = unsafe {
            (lib.set_params)(
                pcm,
                SND_PCM_FORMAT_FLOAT_LE,
                SND_PCM_ACCESS_RW_INTERLEAVED,
                2,
                rate.clamp(8000, 192_000),
                1, // allow software resample if hardware prefers 48 kHz
                latency_us.clamp(4_000, 50_000),
            )
        };
        if cfg < 0 {
            unsafe { (lib.close)(pcm) };
            return None;
        }
        unsafe { (lib.prepare)(pcm) };
        Some(Self { lib, pcm })
    }

    /// Writes `frames` interleaved stereo floats. Returns frames written or negative errno.
    #[inline]
    pub fn write(&mut self, samples: &[f32], frames: usize) -> isize {
        unsafe { (self.lib.writei)(self.pcm, samples.as_ptr().cast(), frames as c_ulong) as isize }
    }

    /// Attempts silent ALSA recovery (`-EPIPE` underrun, `-ESTRPIPE` suspend).
    #[inline]
    pub fn recover(&mut self, err: isize) -> i32 {
        unsafe { (self.lib.recover)(self.pcm, err as c_int, 1) }
    }

    /// Current playback buffer delay in frames, if supported by the device.
    #[inline]
    pub fn delay_frames(&mut self) -> Option<i64> {
        let mut d: c_long = 0;
        let rc = unsafe { (self.lib.delay)(self.pcm, &mut d) };
        if rc == 0 && d >= 0 { Some(d as i64) } else { None }
    }
}

impl Drop for AlsaPcm {
    fn drop(&mut self) {
        if !self.pcm.is_null() {
            unsafe {
                (self.lib.drop_pcm)(self.pcm);
                (self.lib.close)(self.pcm);
            }
        }
    }
}

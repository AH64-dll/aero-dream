use crate::sdl::*;
use std::ffi::c_void;
use std::ptr::null;

/// Fills interleaved samples from -1 to 1.
type Fill = Box<dyn FnMut(&mut [f32]) + Send>;

/// The sound card. It calls `fill` on its own thread, which mustn't wait for anything.
pub struct AudioOut {
    device: u32,
    /// SDL has this address, so it stays in one place until the device is closed.
    fill: *mut Fill,
    pub rate: u32,
    pub channels: u32,
    /// Frames in each call.
    pub frames: u32,
}

extern "C" fn pull(user: *mut c_void, to: *mut u8, bytes: i32) {
    if user.is_null() || to.is_null() || bytes < 4 {
        return;
    }
    // Sound because `open` gave this pointer, SDL calls from one thread at a time, and the buffer holds floats.
    unsafe {
        let samples = std::slice::from_raw_parts_mut(to as *mut f32, bytes as usize / 4);
        for sample in samples.iter_mut() {
            *sample = 0.0;
        }
        (*(user as *mut Fill))(samples);
    }
}

impl AudioOut {
    /// Asks for 48 kHz stereo in blocks of 256 frames, and starts at once.
    pub fn open(fill: Fill) -> Result<Self, String> {
        unsafe {
            if SDL_InitSubSystem(INIT_AUDIO) != 0 {
                return Err(error("connecting to the sound server"));
            }
            let fill = Box::into_raw(Box::new(fill));
            let spec = |callback: AudioCallback| AudioSpec {
                rate: 48_000,
                format: AUDIO_F32,
                channels: 2,
                silence: 0,
                frames: 256,
                padding: 0,
                size: 0,
                callback,
                user: fill as *mut c_void,
            };
            let (want, mut got) = (spec(pull), spec(pull));
            let device = SDL_OpenAudioDevice(null(), 0, &want, &mut got, 0);
            if device == 0 {
                let why = error("opening the sound card");
                drop(Box::from_raw(fill));
                SDL_QuitSubSystem(INIT_AUDIO);
                return Err(why);
            }
            SDL_PauseAudioDevice(device, 0);
            let (rate, channels, frames) = (got.rate as u32, got.channels as u32, got.frames as u32);
            Ok(Self { device, fill, rate, channels, frames })
        }
    }

    pub fn pause(&mut self, on: bool) {
        unsafe { SDL_PauseAudioDevice(self.device, on as i32) };
    }
}

impl Drop for AudioOut {
    fn drop(&mut self) {
        unsafe {
            // Returns only after the last call has ended.
            SDL_CloseAudioDevice(self.device);
            drop(Box::from_raw(self.fill));
            SDL_QuitSubSystem(INIT_AUDIO);
        }
    }
}

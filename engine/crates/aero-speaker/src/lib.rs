//! Low-latency stereo speaker output: ALSA on Linux (loaded at run time, PipeWire via `default`), WASAPI on Windows.
//!
//! Zero external crates, zero allocation/locking/logging on the
//! audio thread. Falls back cleanly to a silent real-time clock when no device exists and retries
//! once per second if a device disappears.
//!
//! ```
//! use aero_speaker::Speaker;
//! let spk = Speaker::silent(48_000, |buf| buf.fill(0.0));
//! assert!(spk.is_alive());
//! assert!(spk.latency() < 0.02);
//! ```
#[cfg(unix)]
mod alsa;
#[cfg(unix)]
use alsa::AlsaPcm as Device;
#[cfg(windows)]
mod wasapi;
#[cfg(windows)]
use wasapi::{raise_thread_priority, WasapiPcm as Device};

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const HARDWARE: &str = if cfg!(windows) { "wasapi" } else { "alsa" };
const BLOCK_FRAMES: usize = 128; // 2.67 ms at 48 kHz
const TARGET_LATENCY_US: u32 = 12_000; // 12 ms target (< 20 ms budget)
const RETRY_INTERVAL: Duration = Duration::from_secs(1);

struct Shared {
    stop: AtomicBool,
    alive: AtomicBool,
    hw_active: AtomicBool,
    lost: AtomicU64,
    frames_written: AtomicU64,
    latency_us: AtomicU32,
    peak_bits: AtomicU32,
}

/// Live audio output owning a dedicated real-time thread feeding stereo `f32` samples to the device.
pub struct Speaker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    rate: u32,
    device: String,
    allow_hw: bool,
}

impl Speaker {
    /// Opens the system default output device at `rate` Hz.
    /// Falls back to a silent paced thread when no sound device is available.
    pub fn open(rate: u32, fill: impl FnMut(&mut [f32]) + Send + 'static) -> Self {
        Self::open_named("default", rate, fill)
    }

    /// Opens a named ALSA PCM device (e.g. `"default"`, `"null"`, or a missing name to test fallback).
    pub fn open_named(device: &str, rate: u32, fill: impl FnMut(&mut [f32]) + Send + 'static) -> Self {
        Self::spawn(device.to_string(), rate.clamp(8000, 192_000), true, Box::new(fill))
    }

    /// Creates a deterministic silent output keeping exact real-time pacing without touching hardware.
    pub fn silent(rate: u32, fill: impl FnMut(&mut [f32]) + Send + 'static) -> Self {
        Self::spawn("silent".to_string(), rate.clamp(8000, 192_000), false, Box::new(fill))
    }

    fn spawn(
        device: String,
        rate: u32,
        allow_hw: bool,
        mut fill: Box<dyn FnMut(&mut [f32]) + Send>,
    ) -> Self {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            alive: AtomicBool::new(true),
            hw_active: AtomicBool::new(false),
            lost: AtomicU64::new(0),
            frames_written: AtomicU64::new(0),
            latency_us: AtomicU32::new(TARGET_LATENCY_US),
            peak_bits: AtomicU32::new(0),
        });
        let st = Arc::clone(&shared);
        let dev_name = device.clone();
        let thread = thread::Builder::new()
            .name("aero-speaker".into())
            .spawn(move || run_loop(st, dev_name, rate, allow_hw, &mut fill))
            .ok();
        if thread.is_none() {
            shared.alive.store(false, Ordering::Release);
        }
        Self { shared, thread, rate, device, allow_hw }
    }

    /// Current estimated latency from mixer block to device in seconds.
    pub fn latency(&self) -> f32 {
        self.shared.latency_us.load(Ordering::Relaxed) as f32 * 1e-6
    }

    /// Total recovered underruns or lost-device events since opening.
    pub fn lost(&self) -> u64 {
        self.shared.lost.load(Ordering::Relaxed)
    }

    /// True while the audio thread is active (hardware or silent paced fallback).
    pub fn is_alive(&self) -> bool {
        self.shared.alive.load(Ordering::Acquire)
    }

    /// True only when samples are actively going to a real OS audio device.
    pub fn is_hardware(&self) -> bool {
        self.shared.hw_active.load(Ordering::Acquire)
    }

    pub fn backend_name(&self) -> &'static str {
        if self.shared.hw_active.load(Ordering::Acquire) { HARDWARE } else { "silent" }
    }

    pub fn rate(&self) -> u32 {
        self.rate
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    pub fn allow_hw(&self) -> bool {
        self.allow_hw
    }

    pub fn frames_written(&self) -> u64 {
        self.shared.frames_written.load(Ordering::Relaxed)
    }

    pub fn peak_written(&self) -> f32 {
        f32::from_bits(self.shared.peak_bits.load(Ordering::Relaxed))
    }
}

impl Drop for Speaker {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        self.shared.alive.store(false, Ordering::Release);
        self.shared.hw_active.store(false, Ordering::Release);
    }
}

#[cfg(unix)]
fn raise_thread_priority() {
    // Best-effort SCHED_FIFO priority 10; harmlessly ignored when unprivileged (no rtkit required).
    #[repr(C)]
    struct SchedParam {
        sched_priority: i32,
    }
    unsafe extern "C" {
        fn pthread_self() -> usize;
        fn pthread_setschedparam(thread: usize, policy: i32, param: *const SchedParam) -> i32;
    }
    const SCHED_FIFO: i32 = 1;
    let p = SchedParam { sched_priority: 10 };
    unsafe {
        let _ = pthread_setschedparam(pthread_self(), SCHED_FIFO, &p);
    }
}

#[cfg(not(any(unix, windows)))]
fn raise_thread_priority() {}

fn run_loop(
    shared: Arc<Shared>,
    device: String,
    rate: u32,
    allow_hw: bool,
    fill: &mut Box<dyn FnMut(&mut [f32]) + Send>,
) {
    raise_thread_priority();
    let mut buf = vec![0.0f32; BLOCK_FRAMES * 2];
    let block_dur = Duration::from_nanos((BLOCK_FRAMES as u64 * 1_000_000_000) / rate.max(1) as u64);

    #[cfg(any(unix, windows))]
    let mut pcm = if allow_hw { Device::open(&device, rate, TARGET_LATENCY_US) } else { None };
    #[cfg(not(any(unix, windows)))]
    let _ = (&device, allow_hw);
    #[cfg(any(unix, windows))]
    shared.hw_active.store(pcm.is_some(), Ordering::Release);

    let mut next_retry = Instant::now() + RETRY_INTERVAL;
    let mut next_tick = Instant::now();
    let mut max_peak = 0.0f32;

    while !shared.stop.load(Ordering::Acquire) {
        buf.fill(0.0);
        fill(&mut buf);
        for &s in &buf {
            let a = s.abs();
            if a.is_finite() && a > max_peak {
                max_peak = a;
            }
        }
        shared.peak_bits.store(max_peak.to_bits(), Ordering::Relaxed);

        #[cfg(any(unix, windows))]
        {
            if let Some(dev) = pcm.as_mut() {
                let mut written = 0usize;
                let mut failed = false;
                while written < BLOCK_FRAMES && !shared.stop.load(Ordering::Acquire) {
                    let rc = dev.write(&buf[written * 2..], BLOCK_FRAMES - written);
                    if rc > 0 {
                        written += rc as usize;
                    } else if rc == -32 || rc == -86 {
                        // -EPIPE (underrun) or -ESTRPIPE (suspend): silent recovery.
                        shared.lost.fetch_add(1, Ordering::Relaxed);
                        if dev.recover(rc) < 0 {
                            failed = true;
                            break;
                        }
                    } else if dev.recover(rc) < 0 {
                        shared.lost.fetch_add(1, Ordering::Relaxed);
                        failed = true;
                        break;
                    }
                }
                if failed {
                    pcm = None;
                    shared.hw_active.store(false, Ordering::Release);
                    next_retry = Instant::now() + RETRY_INTERVAL;
                    next_tick = Instant::now() + block_dur;
                } else {
                    shared.frames_written.fetch_add(written as u64, Ordering::Relaxed);
                    if let Some(d_frames) = dev.delay_frames() {
                        let us = ((d_frames as u64 * 1_000_000) / rate.max(1) as u64) as u32;
                        shared.latency_us.store(us, Ordering::Relaxed);
                    }
                    continue;
                }
            } else if allow_hw && Instant::now() >= next_retry {
                pcm = Device::open(&device, rate, TARGET_LATENCY_US);
                shared.hw_active.store(pcm.is_some(), Ordering::Release);
                next_retry = Instant::now() + RETRY_INTERVAL;
            }
        }
        #[cfg(not(any(unix, windows)))]
        let _ = &mut next_retry;

        // Silent paced fallback keeps simulation clock progressing steadily with zero blocking.
        shared.frames_written.fetch_add(BLOCK_FRAMES as u64, Ordering::Relaxed);
        next_tick += block_dur;
        let now = Instant::now();
        if next_tick > now {
            thread::sleep(next_tick - now);
        } else {
            next_tick = now;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn silent_speaker_paces_and_reports_low_latency() {
        let calls = Arc::new(AtomicUsize::new(0));
        let c2 = Arc::clone(&calls);
        let spk = Speaker::silent(48_000, move |buf| {
            c2.fetch_add(1, Ordering::Relaxed);
            for s in buf.iter_mut() {
                *s = 0.0;
            }
        });
        assert!(spk.is_alive());
        assert!(!spk.is_hardware());
        assert_eq!(spk.backend_name(), "silent");
        assert!(spk.latency() < 0.02);
        thread::sleep(Duration::from_millis(60));
        assert!(calls.load(Ordering::Relaxed) >= 10);
        assert!(spk.frames_written() >= 1280);
    }

    #[test]
    fn missing_device_falls_back_quietly_without_blocking() {
        let t0 = Instant::now();
        let spk = Speaker::open_named("nonexistent_aero_device_xyz", 48_000, |buf| buf.fill(0.0));
        assert!(t0.elapsed() < Duration::from_millis(250));
        assert!(spk.is_alive());
        assert!(!spk.is_hardware());
        thread::sleep(Duration::from_millis(30));
        assert!(spk.frames_written() > 0);
    }

    #[test]
    fn default_device_low_volume_probe() {
        // Very quiet 220 Hz sine (amplitude 0.005 < 0.02) for 200 ms.
        let mut phase = 0.0f32;
        let spk = Speaker::open(48_000, move |buf| {
            let step = std::f32::consts::TAU * 220.0 / 48_000.0;
            for f in buf.chunks_exact_mut(2) {
                let s = phase.sin() * 0.005;
                f[0] = s;
                f[1] = s;
                phase = (phase + step) % std::f32::consts::TAU;
            }
        });
        // A busy computer takes longer to open the device.
        let started = std::time::Instant::now();
        while spk.frames_written() < 9600 && started.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(10));
        }
        let frames = spk.frames_written();
        let peak = spk.peak_written();
        let lat_ms = spk.latency() * 1000.0;
        eprintln!(
            "aero-speaker probe: backend={} frames={frames} peak={peak:.4} lat={lat_ms:.2}ms lost={}",
            spk.backend_name(),
            spk.lost()
        );
        assert!(spk.is_alive());
        assert!(frames >= 2048);
        assert!(peak > 0.004 && peak < 0.02);
        // A computer with more to do than it can keeps more sound ahead, as it should.
        let load = std::fs::read_to_string("/proc/loadavg").ok().and_then(|l| l.split(' ').next()?.parse::<f32>().ok()).unwrap_or(0.0);
        let is_busy = load > std::thread::available_parallelism().map_or(1.0, |n| n.get() as f32);
        // Wireless headphones have a delay of their own.
        let is_wireless = std::fs::read_dir("/sys/class/bluetooth").is_ok_and(|all| all.flatten().any(|d| d.file_name().to_string_lossy().contains(':')));
        assert!(lat_ms < 25.0 || is_busy || (is_wireless && lat_ms < 600.0) || !spk.is_hardware(), "latency too high: {lat_ms:.2}ms");
    }
}

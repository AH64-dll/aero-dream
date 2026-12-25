//! Plays silence for three seconds and tells whether the device kept its pace.
use aero_speaker::Speaker;
use std::time::{Duration, Instant};

fn main() {
    let speaker = Speaker::open(48_000, |samples| samples.fill(0.0));
    let opened = Instant::now();
    while !speaker.is_hardware() && opened.elapsed() < Duration::from_secs(1) {
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("{} after {} ms", speaker.backend_name(), opened.elapsed().as_millis());
    std::thread::sleep(Duration::from_millis(200));
    let (started, before) = (Instant::now(), speaker.frames_written());
    let mut worst = 0.0f32;
    while started.elapsed() < Duration::from_secs(3) {
        worst = worst.max(speaker.latency());
        std::thread::sleep(Duration::from_millis(1));
    }
    let rate = (speaker.frames_written() - before) as f64 / started.elapsed().as_secs_f64();
    println!("{rate:.0} frames a second, latency at most {:.1} ms, {} gaps", worst * 1000.0, speaker.lost());
}

//! Measures the moving pictures of a running game: `watch GAME_FOLDER [WIDTH HEIGHT]`.
use aero_live::view::{Eyes, Frame, Viewer, Wish};
use std::time::{Duration, Instant};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |i: usize, or: u32| args.get(i).and_then(|a| a.parse().ok()).unwrap_or(or);
    let size = [number(1, 960), number(2, 540)];
    let ask = |what: &str| aero_live::ask(&format!("{}/.aero/live", args[0]), "watch", "builder", what);
    let path = ask("view").expect("no view");
    let mut viewer = Viewer::open(path.trim().as_ref()).unwrap();
    let mut frame = Frame { number: 0, tick: 0, size: [0; 2], eyes: Eyes::default(), pixels: Vec::new() };
    let mut wish = Wish { size, eyes: None };
    let (mut late, mut frames, mut copies) = (Vec::new(), 0, Duration::ZERO);
    let start = Instant::now();
    // The camera goes a little further each time that a picture shows where it was.
    let mut asked = Instant::now();
    viewer.wish(&wish).unwrap();
    while start.elapsed() < Duration::from_secs(4) {
        let before = Instant::now();
        if !viewer.latest(&mut frame) {
            std::thread::sleep(Duration::from_micros(300));
            continue;
        }
        copies += before.elapsed();
        frames += 1;
        if frame.size == size && wish.eyes.is_none_or(|e| e == frame.eyes) {
            late.push(asked.elapsed().as_secs_f32() * 1000.0);
            let mut eyes = frame.eyes;
            eyes.position[0] += 0.02;
            wish.eyes = Some(eyes);
            asked = Instant::now();
        }
        viewer.wish(&wish).unwrap();
    }
    late.sort_by(f32::total_cmp);
    println!("{frames} pictures in 4 s, {} bytes each, {:.2} ms to copy one", frame.pixels.len(), copies.as_secs_f32() * 1000.0 / frames as f32);
    println!("from a camera's move to its picture: {:.1} ms in the middle, {:.1} ms at most", late[late.len() / 2], late[late.len() - 1]);
    viewer.pick(0.5, 0.5).unwrap();
    let start = Instant::now();
    while viewer.picked().is_none() && start.elapsed() < Duration::from_secs(1) {
        viewer.wish(&wish).unwrap();
        std::thread::sleep(Duration::from_millis(1));
    }
    println!("in the middle: {:?}, after {:.1} ms", viewer.picked(), start.elapsed().as_secs_f32() * 1000.0);
    let sum: u64 = frame.pixels.iter().map(|b| *b as u64).sum();
    println!("mean brightness {}", sum / frame.pixels.len() as u64);
}

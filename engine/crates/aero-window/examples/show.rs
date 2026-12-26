//! Prints what the window hears. `show SECONDS`.
use aero_window::{Event, Key, Window};
fn main() {
    let mut window = Window::open("aero-window", 800, 500).unwrap();
    println!("points {:?} pixels {:?} {:?}", window.points(), window.pixels(), window.extensions());
    let (mut events, began) = (Vec::new(), std::time::Instant::now());
    window.set_typing(true);
    let seconds: f32 = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(2.0);
    let mut full = false;
    while !window.closed() && began.elapsed().as_secs_f32() < seconds {
        window.poll(&mut events);
        for e in &events {
            println!("{:.2} {e:?}", began.elapsed().as_secs_f32());
            match e {
                Event::Key { key: Key::F11, down: true, repeat: false } => {
                    full = !full;
                    window.set_fullscreen(full);
                }
                Event::Key { key: Key::M, down: true, repeat: false } => window.capture_mouse(true),
                Event::Resized => println!("points {:?} pixels {:?}", window.points(), window.pixels()),
                _ => {}
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

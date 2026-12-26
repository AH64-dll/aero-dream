//! Packs recordings into a file that the engine reads: `cook_motions [--look-up DEGREES] OUT.amov FILE.bvh[:FROM:TO]...`. The part of a
//! file's name before the last underscore is its style.
use aero_anim::{humanoid_skeleton, Bvh, Finder, Motions};
use std::time::Instant;

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let mut look_up = 0.0;
    if args.first().is_some_and(|a| a == "--look-up") && args.len() > 1 {
        look_up = args[1].parse::<f32>().expect("degrees").to_radians();
        args.drain(..2);
    }
    if args.len() < 2 {
        eprintln!("cook_motions [--look-up DEGREES] OUT.amov FILE.bvh[:FROM:TO]...");
        std::process::exit(2);
    }
    let (skeleton, _) = humanoid_skeleton();
    let mut motions = Motions::default();
    motions.look_up = look_up;
    for word in &args[1..] {
        let mut parts = word.split(':');
        let path = parts.next().unwrap_or("");
        let number = |p: Option<&str>| p.and_then(|v| v.parse::<usize>().ok());
        let (from, to) = (number(parts.next()).unwrap_or(0), number(parts.next()).unwrap_or(usize::MAX));
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
        let bvh = Bvh::parse(&text).unwrap_or_else(|e| panic!("{path}: {e}"));
        let stem = std::path::Path::new(path).file_stem().map_or(String::new(), |s| s.to_string_lossy().to_lowercase());
        motions.add(&stem, &bvh, from, to, &skeleton).unwrap_or_else(|e| panic!("{path}: {e}"));
    }
    let bytes = motions.to_bytes();
    std::fs::write(&args[0], &bytes).unwrap_or_else(|e| panic!("{}: {e}", args[0]));
    let start = Instant::now();
    let finder = Finder::new(Motions::from_bytes(&bytes).expect("what was just written"));
    println!("{} moments, {} KB, ready in {:.1} ms", finder.motions.len(), bytes.len() / 1024, start.elapsed().as_secs_f64() * 1e3);
}

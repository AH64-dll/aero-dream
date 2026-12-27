//! How long animals take to make, and how many triangles they have.
use aero_shape::people::{build_quadruped_body, parse_body_spec, BodySpec};
fn main() {
    for words in std::env::args().skip(1) {
        let Ok(BodySpec::Quad(spec)) = parse_body_spec(&words) else { continue };
        for lod in [0, 1, 2] {
            let start = std::time::Instant::now();
            let body = build_quadruped_body(&spec, lod);
            let mut parts = [0; 5];
            body.part_ids.iter().for_each(|p| parts[*p as usize] += 1);
            println!("{words} {lod}: {:.0} ms, {} triangles: coat hair horn nose eyes {parts:?}", start.elapsed().as_secs_f32() * 1e3, body.part_ids.len());
        }
    }
}

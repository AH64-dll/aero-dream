//! How long people and animals take to make, and how many triangles each material has.
use aero_shape::people::{build_humanoid_body, build_quadruped_body, parse_body_spec, BodySpec};
use std::collections::BTreeMap;

fn main() {
    for words in std::env::args().skip(1) {
        let Ok(spec) = parse_body_spec(&words) else { continue };
        for lod in [0, 1, 2] {
            let start = std::time::Instant::now();
            let body = match &spec {
                BodySpec::Quad(spec) => build_quadruped_body(spec, lod),
                BodySpec::Human(spec) => build_humanoid_body(spec, lod),
            };
            let mut parts = BTreeMap::new();
            body.part_ids.iter().for_each(|p| *parts.entry(*p).or_insert(0) += 1);
            println!("{words} {lod}: {:.0} ms, {} triangles: {parts:?}", start.elapsed().as_secs_f32() * 1e3, body.part_ids.len());
        }
    }
}

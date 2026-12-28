//! Compiles every shader in `shaders`, with and without rays, and names those that fail: `cargo run --example all`.
use aero_shader::Stage;
use std::path::Path;

fn main() {
    let include = |file: &str, _: &str, _: bool| std::fs::read_to_string(Path::new("shaders").join(file)).map_err(|e| e.to_string());
    let (mut count, mut failed) = (0, 0);
    let mut names: Vec<_> = ["shaders", "shaders/render"].iter().flat_map(|d| std::fs::read_dir(d).unwrap()).flatten().map(|e| e.path()).collect();
    names.sort();
    for path in names {
        let name = path.to_string_lossy().replace('\\', "/");
        let stage = match name.trim_end_matches(".glsl").rsplit('.').next() {
            Some("comp") => Stage::Compute,
            Some("frag") => Stage::Fragment,
            Some("vert") => Stage::Vertex,
            Some("mesh") => Stage::Mesh,
            _ => continue, // only included by others
        };
        let source = std::fs::read_to_string(&path).unwrap();
        for defines in [&[][..], &[("RAYS", "1")][..]] {
            count += 1;
            let options = aero_shader::Options { defines, ..Default::default() };
            if let Err(why) = aero_shader::compile(&source, &name, stage, &options, Some(&include)) {
                failed += 1;
                println!("{name}: {why:?}");
            }
        }
    }
    println!("{count} compiled, {failed} failed");
    std::process::exit((failed > 0) as i32);
}

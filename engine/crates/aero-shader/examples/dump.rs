//! Compiles one shader and writes its SPIR-V: `dump shaders/render/fog.comp.glsl out.spv`.
use std::path::Path;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let source = std::fs::read_to_string(&args[1]).unwrap();
    let include = |file: &str, _: &str, _: bool| std::fs::read_to_string(Path::new("shaders").join(file)).map_err(|e| e.to_string());
    use aero_shader::Stage;
    let stage = [(".frag", Stage::Fragment), (".vert", Stage::Vertex), (".mesh", Stage::Mesh)].iter().find(|s| args[1].contains(s.0)).map_or(Stage::Compute, |s| s.1);
    let made = aero_shader::compile(&source, &args[1], stage, &Default::default(), Some(&include)).unwrap();
    let bytes: Vec<u8> = made.spirv.iter().flat_map(|w| w.to_le_bytes()).collect();
    std::fs::write(&args[2], bytes).unwrap();
}

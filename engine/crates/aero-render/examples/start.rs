//! Where the time of a start goes.
use std::time::Instant;
fn main() {
    let folder = std::path::Path::new("shaders");
    let t = Instant::now();
    let mut gpu = aero_gpu::Gpu::new(&Default::default()).unwrap();
    println!("gpu {:?}", t.elapsed());
    let args: Vec<String> = std::env::args().collect();
    if let Some(Ok(bytes)) = args.get(1).map(std::fs::read) {
        gpu.load_cache(&bytes).unwrap();
    }
    let t = Instant::now();
    let r = aero_render::Renderer::new(&mut gpu, folder).unwrap();
    println!("renderer {:?}", t.elapsed());
    if let Some(p) = args.get(1) {
        std::fs::write(p, gpu.save_cache()).unwrap();
    }
    r.destroy(&mut gpu);
    let t = Instant::now();
    let mut n = 0;
    for f in ["", "render"].iter().flat_map(|d| std::fs::read_dir(folder.join(d)).unwrap()) {
        let p = f.unwrap().path();
        let name = p.file_name().unwrap().to_string_lossy().to_string();
        let parts: Vec<&str> = name.split('.').collect();
        let stage = match parts[..] { [_, "comp", _] => aero_shader::Stage::Compute, [_, "frag", _] => aero_shader::Stage::Fragment, [_, "vert", _] => aero_shader::Stage::Vertex, [_, "mesh", _] => aero_shader::Stage::Mesh, _ => continue };
        let src = std::fs::read_to_string(&p).unwrap();
        let t = Instant::now();
        aero_shader::compile(&src, &name, stage, &Default::default(), Some(&|f: &str, _: &str, _: bool| std::fs::read_to_string(folder.join(f)).map_err(|e| e.to_string()))).unwrap();
        n += 1;
        println!("  {name} {:?}", t.elapsed());
    }
    println!("{n} compiled {:?}", t.elapsed());
}

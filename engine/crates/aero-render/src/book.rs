//! All shaders by name, compiled from their files. A saved file takes effect while the game runs, and a broken one
//! keeps what was there.
use crate::Result;
use aero_gpu::{ComputeDesc, Cull, Format, Gpu, Pipeline, RasterDesc, Shader, Stage};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone)]
struct Drawing {
    shaders: Vec<&'static str>,
    colors: Vec<Format>,
    /// Mixed with what is there, and without depth.
    blend: bool,
}

pub struct Book {
    folder: PathBuf,
    pipelines: BTreeMap<&'static str, Pipeline>,
    drawings: BTreeMap<&'static str, Drawing>,
    looked: Instant,
    newest: Option<SystemTime>,
    /// What went wrong with the last change, for whoever made it.
    pub trouble: String,
}

/// Left out on GPUs that can't trace rays.
pub const NEEDS_RAYS: [&str; 4] = ["render/mirror.comp", "render/gather.comp", "render/lamps.comp", "render/probe_trace.comp"];

fn stage(name: &str) -> Result<(aero_shader::Stage, Stage)> {
    Ok(match name.rsplit('.').next() {
        Some("comp") => (aero_shader::Stage::Compute, Stage::Compute),
        Some("frag") => (aero_shader::Stage::Fragment, Stage::Fragment),
        Some("mesh") => (aero_shader::Stage::Mesh, Stage::Mesh),
        Some("task") => (aero_shader::Stage::Task, Stage::Task),
        Some("vert") => (aero_shader::Stage::Vertex, Stage::Vertex),
        _ => return Err(format!("{name} doesn't say which kind of shader it is")),
    })
}

/// The time of the last change to any shader.
fn newest(folder: &Path) -> Option<SystemTime> {
    let mut last = None;
    for entry in std::fs::read_dir(folder).ok()?.flatten() {
        let path = entry.path();
        let time = if path.is_dir() { newest(&path) } else { entry.metadata().and_then(|m| m.modified()).ok() };
        last = last.max(time);
    }
    last
}

impl Book {
    pub(crate) fn destroy(self, gpu: &mut Gpu) {
        for (_, pipeline) in self.pipelines {
            gpu.destroy_pipeline(pipeline);
        }
    }

    /// Compute shaders by their names, and drawings with a shader each for meshes and pixels.
    pub fn open(gpu: &Gpu, folder: &Path, compute: &[&'static str], drawings: &[(&'static str, &[&'static str], &[Format])]) -> Result<Book> {
        let mut book = Book {
            folder: folder.into(),
            pipelines: BTreeMap::new(),
            drawings: BTreeMap::new(),
            looked: Instant::now(),
            newest: newest(folder),
            trouble: String::new(),
        };
        for (name, shaders, colors) in drawings {
            book.drawings.insert(name, Drawing { shaders: shaders.to_vec(), colors: colors.to_vec(), blend: shaders[0].ends_with(".vert") });
        }
        let names: Vec<&'static str> = compute.iter().copied().chain(drawings.iter().map(|d| d.0)).collect();
        for name in names {
            if !gpu.has_ray_query && NEEDS_RAYS.contains(&name) {
                continue;
            }
            let made = book.make(gpu, name)?;
            book.pipelines.insert(name, made);
        }
        Ok(book)
    }

    fn compile(&self, name: &str, rays: bool) -> Result<Vec<u32>> {
        let path = self.folder.join(format!("{name}.glsl"));
        let source = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let include = |file: &str, _: &str, _: bool| {
            // Only files of this folder.
            if file.contains("..") || file.contains(['\\', ':']) || file.starts_with('/') {
                return Err(format!("{file} is outside of the shaders"));
            }
            std::fs::read_to_string(self.folder.join(file)).map_err(|e| format!("{file}: {e}"))
        };
        let defines: &[(&str, &str)] = if rays { &[("RAYS", "1")] } else { &[] };
        let options = aero_shader::Options { defines, ..Default::default() };
        let made = aero_shader::compile(&source, name, stage(name)?.0, &options, Some(&include));
        made.map(|out| out.spirv).map_err(|e| e.to_string())
    }

    fn make(&self, gpu: &Gpu, name: &str) -> Result<Pipeline> {
        let Some(drawing) = self.drawings.get(name) else {
            let code = self.compile(name, gpu.has_ray_query)?;
            return gpu.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &code }, constants: &[] });
        };
        let mut codes = Vec::new();
        for shader in &drawing.shaders {
            codes.push((stage(shader)?.1, self.compile(shader, gpu.has_ray_query)?));
        }
        let shaders: Vec<Shader> = codes.iter().map(|(stage, code)| Shader { stage: *stage, code }).collect();
        gpu.raster(&RasterDesc { shaders: &shaders, colors: &drawing.colors, depth: !drawing.blend, blend: drawing.blend, cull: Cull::None, ..Default::default() })
    }

    pub fn get(&self, name: &str) -> Result<Pipeline> {
        self.pipelines.get(name).copied().ok_or_else(|| format!("no shader called {name}"))
    }

    /// Now and then: compiles everything again if a file has changed. Gives a line to log if so.
    pub fn refresh(&mut self, gpu: &mut Gpu) -> Option<String> {
        if self.looked.elapsed() < Duration::from_millis(300) {
            return None;
        }
        self.looked = Instant::now();
        let time = newest(&self.folder);
        if time == self.newest {
            return None;
        }
        self.newest = time;
        let started = Instant::now();
        let names: Vec<&'static str> = self.pipelines.keys().copied().collect();
        let mut made = Vec::new();
        for name in names {
            match self.make(gpu, name) {
                Ok(pipeline) => made.push((name, pipeline)),
                Err(why) => {
                    made.into_iter().for_each(|(_, p)| gpu.destroy_pipeline(p));
                    self.trouble = why.clone();
                    return Some(format!("the old shaders stay: {why}"));
                }
            }
        }
        for (name, pipeline) in made {
            if let Some(old) = self.pipelines.insert(name, pipeline) {
                gpu.destroy_pipeline(old);
            }
        }
        self.trouble.clear();
        Some(format!("shaders swapped in {} ms", started.elapsed().as_millis()))
    }
}

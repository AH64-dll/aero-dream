//! All shaders by name, compiled from their files. A saved file takes effect while the game runs, and a broken one
//! keeps what was there.
use crate::Result;
use aero_gpu::{Compiler, ComputeDesc, Cull, Format, Gpu, Pipeline, RasterDesc, Shader, Stage};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone)]
struct Drawing {
    shaders: Vec<&'static str>,
    colors: Vec<Format>,
    how: How,
}

/// A drawing's name, its shaders, and the formats that it draws into.
pub type Named<'a> = (&'static str, &'a [&'static str], &'a [Format]);

/// What becomes of the pixels that were there.
#[derive(Clone, Copy, PartialEq)]
pub enum How {
    /// The nearest one stays.
    Solid,
    /// They shine through, and depth counts for nothing.
    Mixed,
    /// They shine through, unless something solid is in front.
    MixedInDepth,
    /// Light is added to them.
    Added,
    /// They are gone.
    Over,
}

/// A stage and its SPIR-V.
type Code = (Stage, Vec<u32>);

struct Made {
    pipeline: Pipeline,
    code: Vec<Code>,
}

pub struct Book {
    folder: PathBuf,
    pipelines: BTreeMap<&'static str, Made>,
    has_rays: bool,
    /// The cheap ways of the light level.
    is_simple: bool,
    /// A weak card, which leaves out light that few would miss.
    is_lean: bool,
    drawings: BTreeMap<&'static str, Drawing>,
    /// Those that nobody has needed yet.
    later: Vec<&'static str>,
    looked: Instant,
    newest: Option<SystemTime>,
    /// Another thread looks at the files, as that may take longer than some pictures. It says here what it found.
    looking: Option<Mutex<Receiver<Option<SystemTime>>>>,
    /// Nobody changes the shaders of a finished game.
    is_finished: bool,
    /// What went wrong with the last change, for whoever made it.
    pub trouble: String,
    pub(crate) ordered_probes: bool,
}

/// Has a cheap way, called SIMPLE.
const SIMPLE: [&str; 5] = ["render/light.comp", "render/dark.comp", "render/steady.comp", "render/finish.comp", "render/surface.comp"];

/// Left out on GPUs that can't trace rays.
pub const NEEDS_RAYS: [&str; 6] = ["render/asked.comp", "render/above.comp", "render/mirror.comp", "render/gather.comp", "render/lamps.comp", "render/probe_trace.comp"];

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

// Legacy projects can ship their own single-pass probe shader.
fn ordered_probes(folder: &Path) -> bool {
    std::fs::read_to_string(folder.join("render/probe_pick.comp.glsl"))
        .is_ok_and(|s| s.lines().any(|line| line.trim() == "#define AERO_ORDERED_PROBES 1"))
}

impl Book {
    pub(crate) fn destroy(self, gpu: &mut Gpu) {
        for (_, made) in self.pipelines {
            gpu.destroy_pipeline(made.pipeline);
        }
    }

    /// Compute shaders by their names, and drawings with a shader each for corners and pixels. `mixed` ones blend with
    /// what is there.
    /// `later` says which of them wait until `complete` is called, as they may never be needed.
    pub fn open(gpu: &Gpu, folder: &Path, compute: &[&'static str], drawings: &[(Named, How)], later: &dyn Fn(&str) -> bool) -> Result<Book> {
        let mut book = Book {
            folder: folder.into(),
            pipelines: BTreeMap::new(),
            drawings: BTreeMap::new(),
            later: Vec::new(),
            has_rays: gpu.traces,
            is_simple: false,
            is_lean: !gpu.is_fast,
            looked: Instant::now(),
            newest: newest(folder),
            looking: None,
            is_finished: folder.with_file_name("data").join(".aero/shipped").is_file(),
            trouble: String::new(),
            ordered_probes: ordered_probes(folder),
        };
        for ((name, shaders, colors), how) in drawings {
            book.drawings.insert(name, Drawing { shaders: shaders.to_vec(), colors: colors.to_vec(), how: *how });
        }
        let names = compute.iter().copied().chain(drawings.iter().map(|d| d.0 .0));
        let names: Vec<_> = names.filter(|n| gpu.has_ray_query || !NEEDS_RAYS.contains(n)).collect();
        let (later, now): (Vec<_>, Vec<_>) = names.into_iter().partition(|n| later(n));
        book.later = later;
        book.add(gpu, &now)?;
        Ok(book)
    }

    fn add(&mut self, gpu: &Gpu, names: &[&'static str]) -> Result<()> {
        for (name, made) in names.iter().zip(self.make(gpu, names)) {
            if let Some(made) = made? {
                self.pipelines.insert(name, made);
            }
        }
        Ok(())
    }

    /// Makes those that were put off.
    pub(crate) fn complete(&mut self, gpu: &Gpu) -> Result<()> {
        let names = std::mem::take(&mut self.later);
        self.add(gpu, &names)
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
        let mut defines = Vec::new();
        if rays || NEEDS_RAYS.contains(&name) {
            defines.push(("RAYS", "1"));
        }
        if self.is_simple && SIMPLE.contains(&name) {
            defines.push(("SIMPLE", "1"));
        }
        // Only where it matters, as all others came along compiled in finished games.
        if (self.is_lean || self.is_simple) && name == "render/light.comp" {
            defines.push(("LEAN", "1"));
        }
        let options = aero_shader::Options { defines: &defines, ..Default::default() };
        aero_shader::compile_kept(&source, name, stage(name)?.0, &options, &include)
    }

    /// On all cores, as a driver may need a second for a single large shader. `None` for what is the same as before.
    fn make(&self, gpu: &Gpu, names: &[&'static str]) -> Vec<Result<Option<Made>>> {
        let (compiler, next) = (gpu.compiler(), AtomicUsize::new(0));
        let work = || {
            let mut out = Vec::new();
            while let Some(name) = names.get(next.fetch_add(1, Ordering::Relaxed)) {
                out.push((*name, self.make_one(&compiler, name)));
            }
            out
        };
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(names.len().max(1));
        let mut all: BTreeMap<_, _> = std::thread::scope(|s| {
            let others: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            others.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
        });
        names.iter().map(|n| all.remove(n).unwrap_or_else(|| Err(format!("{n}: compiling it failed")))).collect()
    }

    fn make_one(&self, compiler: &Compiler, name: &str) -> Result<Option<Made>> {
        let drawing = self.drawings.get(name);
        let mut code = Vec::new();
        match drawing {
            None => code.push((Stage::Compute, self.compile(name, self.has_rays)?)),
            Some(drawing) => {
                for shader in &drawing.shaders {
                    code.push((stage(shader)?.1, self.compile(shader, self.has_rays)?));
                }
            }
        }
        if self.pipelines.get(name).is_some_and(|old| old.code == code) {
            return Ok(None);
        }
        let shaders: Vec<Shader> = code.iter().map(|(stage, code)| Shader { stage: *stage, code }).collect();
        let pipeline = match drawing {
            None => compiler.compute(&ComputeDesc { shader: Shader { stage: Stage::Compute, code: &code[0].1 }, constants: &[] })?,
            Some(d) => compiler.raster(&RasterDesc { shaders: &shaders, colors: &d.colors, depth: matches!(d.how, How::Solid | How::MixedInDepth), blend: matches!(d.how, How::Mixed | How::MixedInDepth), add: d.how == How::Added, cull: Cull::None, ..Default::default() })?,
        };
        Ok(Some(Made { pipeline, code }))
    }

    /// Follows the player's settings. What is the same either way stays.
    pub(crate) fn choose(&mut self, gpu: &mut Gpu, rays: bool, simple: bool) -> Result<()> {
        let old = (self.has_rays, self.is_simple);
        if old == (rays, simple) {
            return Ok(());
        }
        (self.has_rays, self.is_simple) = (rays, simple);
        self.recompile(gpu);
        if self.trouble.is_empty() {
            return Ok(());
        }
        (self.has_rays, self.is_simple) = old;
        Err(self.trouble.clone())
    }

    pub fn get(&self, name: &str) -> Result<Pipeline> {
        self.pipelines.get(name).map(|m| m.pipeline).ok_or_else(|| format!("no shader called {name}"))
    }

    /// Now and then: compiles everything again if a file has changed. Gives a line to log if so.
    pub fn refresh(&mut self, gpu: &mut Gpu) -> Option<String> {
        if self.is_finished {
            return None;
        }
        let Some(looking) = &mut self.looking else {
            if self.looked.elapsed() >= Duration::from_millis(300) {
                let (say, hear) = sync_channel(1);
                let folder = self.folder.clone();
                let started = std::thread::Builder::new().name("shader files".into()).spawn(move || {
                    // Nobody listens any more if other shaders were chosen meanwhile.
                    let _ = say.send(newest(&folder));
                });
                self.looked = Instant::now();
                self.looking = started.is_ok().then(|| Mutex::new(hear));
            }
            return None;
        };
        let time = match looking.get_mut().map_or(Err(TryRecvError::Disconnected), |l| l.try_recv()) {
            Ok(time) => time,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => self.newest,
        };
        self.looking = None;
        self.looked = Instant::now();
        if time == self.newest {
            return None;
        }
        self.newest = time;
        self.recompile(gpu)
    }

    /// Review may select a different, immutable override set between two shots.
    /// Compile before drawing even when the filesystem timestamps have not advanced.
    pub fn select(&mut self, gpu: &mut Gpu, root: &Path) -> Result<()> {
        let old = std::mem::replace(&mut self.folder, root.to_owned());
        // What it finds is about the old ones.
        self.looking = None;
        self.newest = newest(root);
        self.looked = Instant::now();
        self.recompile(gpu);
        if self.trouble.is_empty() {
            Ok(())
        } else {
            self.folder = old;
            self.newest = newest(&self.folder);
            Err(format!("kept the last good shaders: {}", self.trouble))
        }
    }

    fn recompile(&mut self, gpu: &mut Gpu) -> Option<String> {
        let started = Instant::now();
        let names: Vec<&'static str> = self.pipelines.keys().copied().collect();
        let mut made = Vec::new();
        let mut trouble = None;
        for (name, result) in names.iter().zip(self.make(gpu, &names)) {
            match result {
                Ok(Some(new)) => made.push((*name, new)),
                Ok(None) => {}
                Err(why) => trouble = trouble.or(Some(why)),
            }
        }
        if let Some(why) = trouble {
            made.into_iter().for_each(|(_, m)| gpu.destroy_pipeline(m.pipeline));
            self.trouble = why.clone();
            return Some(format!("the old shaders stay: {why}"));
        }
        let count = made.len();
        for (name, new) in made {
            if let Some(old) = self.pipelines.insert(name, new) {
                gpu.destroy_pipeline(old.pipeline);
            }
        }
        self.ordered_probes = ordered_probes(&self.folder);
        self.trouble.clear();
        Some(format!("{count} shaders swapped in {} ms", started.elapsed().as_millis()))
    }
}

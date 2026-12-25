use crate::Result;
use aero_gpu::Prefer;
use std::path::PathBuf;

/// How a program starts. `Setup::read` takes it from the command line.
#[derive(Clone)]
pub struct Setup {
    /// The game's folder. What belongs only to this machine goes into its `.aero`.
    pub folder: PathBuf,
    pub shaders: PathBuf,
    pub title: String,
    pub size: [u32; 2],
    /// Without a window agents can still play it and look at it.
    pub hidden: bool,
    /// No sound from the speakers.
    pub mute: bool,
    pub prefer: Prefer,
    pub validate: bool,
    pub vsync: bool,
    /// Compiled scripts, with their names.
    pub modules: Vec<(String, String)>,
    /// Starts a new process after a crash.
    pub guard: bool,
    /// Parts of the output's width that are really drawn.
    pub scale: f32,
}

pub const USAGE: &str = "aero-run FOLDER [--hidden] [--size 1280x720] [--gpu fast|integrated|software] \
[--module NAME=FILE.so] [--shaders FOLDER] [--scale 0.5] [--no-vsync] [--mute] [--no-guard] [--validate]
FOLDER/start.aero holds the commands that build the first world.";

impl Setup {
    pub fn read(args: &[String]) -> Result<Setup> {
        let mut out = Setup {
            folder: PathBuf::new(),
            shaders: shaders(),
            title: String::new(),
            size: [1280, 720],
            hidden: false,
            mute: false,
            prefer: Prefer::Fast,
            validate: false,
            vsync: true,
            modules: Vec::new(),
            guard: true,
            scale: 1.0,
        };
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
            match arg.as_str() {
                "--hidden" => out.hidden = true,
                "--mute" => out.mute = true,
                "--validate" => out.validate = true,
                "--no-vsync" => out.vsync = false,
                "--no-guard" => out.guard = false,
                "--shaders" => out.shaders = value()?.into(),
                "--size" => {
                    let size = value()?;
                    let read = size.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
                    out.size = read.filter(|s: &[u32; 2]| s.iter().all(|n| (64..=8192).contains(n)))
                        .ok_or_else(|| format!("'{size}' isn't a size like 1280x720"))?;
                }
                "--scale" => {
                    let scale = value()?;
                    out.scale = scale.parse().ok().filter(|s| (0.25..=1.0).contains(s))
                        .ok_or_else(|| format!("'{scale}' isn't between 0.25 and 1"))?;
                }
                "--gpu" => {
                    out.prefer = match value()?.as_str() {
                        "fast" => Prefer::Fast,
                        "integrated" => Prefer::Integrated,
                        "software" => Prefer::Software,
                        other => return Err(format!("'{other}' isn't fast, integrated or software")),
                    }
                }
                "--module" => {
                    let module = value()?;
                    let (name, path) = module.split_once('=').ok_or("write: --module NAME=FILE.so")?;
                    out.modules.push((name.into(), path.into()));
                }
                other if other.starts_with('-') || !out.folder.as_os_str().is_empty() => {
                    return Err(format!("'{other}'?\n{USAGE}"));
                }
                folder => out.folder = folder.into(),
            }
        }
        if out.folder.as_os_str().is_empty() {
            return Err(USAGE.into());
        }
        if !out.folder.is_dir() {
            return Err(format!("{} isn't a folder", out.folder.display()));
        }
        // Whatever the folder is called when written as `.`.
        let whole = std::fs::canonicalize(&out.folder).map_err(|e| e.to_string())?;
        out.title = whole.file_name().map_or("game".into(), |n| n.to_string_lossy().to_string());
        Ok(out)
    }
}

/// Next to the program in a finished game, else where the engine was built.
fn shaders() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join("shaders")));
    let built = option_env!("CARGO_MANIFEST_DIR").map(|d| PathBuf::from(d).join("../../shaders"));
    [beside, built].into_iter().flatten().find(|p| p.is_dir()).unwrap_or_else(|| "shaders".into())
}

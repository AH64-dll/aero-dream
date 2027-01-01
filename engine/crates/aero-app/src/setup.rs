use crate::Result;
use aero_gpu::Prefer;
use std::path::{Path, PathBuf};

/// How a program starts. `Setup::read` takes it from the command line.
#[derive(Clone)]
pub struct Setup {
    /// The game's folder. What belongs only to this machine goes into its `.aero`.
    pub folder: PathBuf,
    /// Where saves and pictures of this machine go: `.aero` in the folder, or the player's own place.
    pub state: PathBuf,
    /// One agent's own copy of the game, or one that only takes a picture. The game itself and the person's other programs
    /// come first.
    pub is_copy: bool,
    /// Agents can connect. Not to a finished game, unless it is started with `--live`.
    pub live: bool,
    pub shaders: PathBuf,
    pub motions: PathBuf,
    pub title: String,
    pub size: [u32; 2],
    /// Asked for in words, so that a hidden game draws that many pixels too, for measuring.
    pub is_sized: bool,
    /// Without a window agents can still play it and look at it.
    pub hidden: bool,
    pub benchmark: Option<u32>,
    /// This graphics.level, whatever the game and its player chose.
    pub level: Option<u32>,
    /// No sound from the speakers.
    pub mute: bool,
    pub prefer: Prefer,
    pub no_rays: bool,
    /// As on older graphics cards.
    pub no_mesh: bool,
    pub validate: bool,
    pub vsync: bool,
    /// Compiled scripts, with their names.
    pub modules: Vec<(String, String)>,
    /// Starts a new process after a crash.
    pub guard: bool,
    /// Parts of the output's width that are really drawn.
    pub scale: f32,
    /// Half of the rays from the start, as when the GPU can't keep up.
    pub spare: bool,
    /// Others can join at this port.
    pub host: Option<u16>,
    /// Whose game to join. Empty looks in the same network.
    pub join: Option<String>,
    /// Seconds that everything from other players is kept back, to try out how it is with somebody far away.
    pub lag: f32,
}

pub const USAGE: &str = "aero-run FOLDER [--hidden] [--size 1280x720] [--gpu fast|integrated|software] \
[--own NAME] [--module NAME=FILE] [--shaders FOLDER] [--level 0-5] [--scale 0.5] [--spare] [--no-vsync] [--no-rays] [--no-mesh] [--mute] [--no-guard] [--validate] [--live] \
[--benchmark SECONDS] [--host PORT] [--join ADDRESS|any] [--lag MILLISECONDS]
FOLDER/start.aero holds the commands that build the first world.";

impl Setup {
    pub fn read(args: &[String]) -> Result<Setup> {
        let mut out = Setup {
            folder: PathBuf::new(),
            state: PathBuf::new(),
            is_copy: false,
            live: false,
            shaders: shaders(),
            motions: shaders().with_file_name("motions"),
            title: String::new(),
            size: [1280, 720],
            is_sized: false,
            hidden: false,
            benchmark: None,
            level: None,
            mute: false,
            prefer: Prefer::Fast,
            no_rays: false,
            no_mesh: false,
            validate: false,
            vsync: true,
            modules: Vec::new(),
            guard: true,
            scale: 1.0,
            spare: false,
            host: None,
            join: None, lag: 0.0,
        };
        let (mut review, mut own) = (None, None);
        let mut explicit_shaders = false;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            let mut value = || args.next().ok_or_else(|| format!("{arg} needs a value\n{USAGE}"));
            match arg.as_str() {
                "--hidden" => out.hidden = true,
                "--benchmark" => {
                    out.benchmark=Some(value()?.parse::<u32>().ok().filter(|n| (1..=600).contains(n))
                        .ok_or("benchmark needs 1 to 600 seconds")?);
                    out.hidden=true;
                    out.mute=true;
                    out.guard=false;
                    out.is_sized=true;
                }
                "--level" => {
                    let level = value()?.parse::<u32>().ok().filter(|l| *l <= 5);
                    out.level = Some(level.ok_or("--level is 0 to 5, as graphics.level in COMPONENTS.md")?);
                }
                "--live" => out.live = true,
                "--mute" => out.mute = true,
                "--validate" => out.validate = true,
                "--no-rays" => out.no_rays = true,
                "--no-mesh" => out.no_mesh = true,
                "--no-vsync" => out.vsync = false,
                "--spare" => out.spare = true,
                "--host" => {
                    let port = value()?;
                    out.host = Some(port.parse().map_err(|_| format!("'{port}' isn't a port like 6464"))?);
                }
                "--join" => out.join = Some(value()?.clone()),
                "--lag" => {
                    let ms = value()?;
                    out.lag = ms.parse::<f32>().map_err(|_| format!("'{ms}' isn't a number of milliseconds"))? / 1000.0;
                }
                "--no-guard" => out.guard = false,
                "--review-session" => {
                    let id = value()?;
                    if id.is_empty() || id.len() > 64 || !id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-') {
                        return Err("invalid review session ID".into());
                    }
                    review = Some(id.clone());
                }
                "--own" => {
                    let who = value()?;
                    if who.is_empty() || who.len() > 32 || !who.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_')) {
                        return Err(format!("'{who}' isn't a name"));
                    }
                    own = Some(who.clone());
                }
                "--shaders" => {out.shaders = value()?.into(); explicit_shaders = true;}
                "--motions" => out.motions = value()?.into(),
                "--size" => {
                    let size = value()?;
                    out.is_sized = true;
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
                    let (name, path) = module.split_once('=').ok_or("write: --module NAME=FILE")?;
                    out.modules.push((name.into(), path.into()));
                }
                other if other.starts_with('-') || !out.folder.as_os_str().is_empty() => {
                    return Err(format!("'{other}'?\n{USAGE}"));
                }
                folder => out.folder = folder.into(),
            }
        }
        let finished = finished();
        if out.folder.as_os_str().is_empty() {
            let (folder, name) = finished.ok_or(USAGE)?;
            out.state = own_place(&name)?;
            out.modules.extend(newest_codes(&folder));
            (out.folder, out.title) = (folder, name);
        } else {
            out.state = out.folder.join(".aero");
            out.live = true;
            if !explicit_shaders {
                let set = aero_assets::shader_tree::resolve(&out.folder, &out.shaders)?;
                eprintln!("shaders {} {}",set.root.display(),set.digest);
                out.shaders=set.root;
            }
        }
        if out.benchmark.is_some() {
            if out.host.is_some() || out.join.is_some() { return Err("benchmarks run locally".into()); }
            out.live=false;
            if review.is_none() {
                let time=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
                out.state=out.state.join("benchmarks").join(format!("{time}-{}",std::process::id()));
            }
        }
        if let Some(id) = review {
            if !out.hidden || out.guard || out.state != out.folder.join(".aero") {
                return Err("review needs a hidden, supervised development game".into());
            }
            out.state = out.state.join("reviews").join(id);
            out.is_copy = true;
        }
        if let Some(who) = own {
            if out.is_copy || !out.live {
                return Err("--own is for a game that agents work on".into());
            }
            out.state = out.state.join("own").join(&who);
            out.is_copy = true;
            let name = std::fs::canonicalize(&out.folder).ok().and_then(|f| Some(f.file_name()?.to_string_lossy().to_string()));
            out.title = format!("{}: the copy of {who}", name.unwrap_or_else(|| "game".into()));
        }
        if !out.folder.is_dir() {
            return Err(format!("{} isn't a folder", out.folder.display()));
        }
        // Whatever the folder is called when written as `.`.
        let whole = std::fs::canonicalize(&out.folder).map_err(|e| e.to_string())?;
        if out.modules.is_empty() && has_code_sources(&out.folder) {
            let built = newest_codes(&out.folder);
            if built.is_empty() {
                let folder = out.folder.display();
                return Err(format!("{folder} has code that isn't built. `aero do {folder} -- code` builds it, `-- open` also starts it"));
            }
            out.modules.extend(built);
        }
        if out.validate {
            find_validation();
        }
        if out.title.is_empty() {
            out.title = whole.file_name().map_or("game".into(), |n| n.to_string_lossy().to_string());
        }
        Ok(out)
    }
}

/// The files beside the program, and the game's name, if this is a finished game.
fn finished() -> Option<(PathBuf, String)> {
    let exe = std::env::current_exe().ok()?;
    let folder = exe.parent()?.join("data");
    let name = exe.file_name().map_or("game".into(), |n| n.to_string_lossy().to_string());
    let name = name.strip_suffix(std::env::consts::EXE_SUFFIX).unwrap_or(&name).to_string();
    folder.join("start.aero").is_file().then_some((folder, name))
}

/// Where a finished game keeps what belongs to its player.
fn own_place(name: &str) -> Result<PathBuf> {
    let set = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(windows) {
        return Ok(set("LOCALAPPDATA").ok_or("LOCALAPPDATA doesn't say where to keep saved games")?.join(name));
    }
    let shared = set("XDG_DATA_HOME").or_else(|| Some(set("HOME")?.join(".local/share")));
    Ok(shared.ok_or("neither HOME nor XDG_DATA_HOME says where to keep saved games")?.join(name))
}

/// Whether a game folder has either `code/lib.rs` or any `code/<module>/lib.rs`.
fn has_code_sources(folder: &Path) -> bool {
    if folder.join("code/lib.rs").is_file() {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(folder.join("code")) else { return false };
    entries.flatten().any(|e| {
        let name = e.file_name();
        name != "shared" && e.path().join("lib.rs").is_file()
    })
}

/// What `aero` built last for each module, in deterministic order.
fn newest_codes(folder: &Path) -> Vec<(String, String)> {
    let dir = folder.join(".aero/code");
    let ext = std::env::consts::DLL_EXTENSION;
    let Ok(entries) = std::fs::read_dir(&dir) else { return Vec::new() };
    let mut by_name: std::collections::BTreeMap<String, PathBuf> = std::collections::BTreeMap::new();
    for path in entries.flatten().map(|e| e.path()) {
        if !path.extension().is_some_and(|e| e == ext) {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        // `<name>-<nanos>.<ext>` (dev builds) or `<name>.<ext>` (shipped builds).
        let name = match stem.rsplit_once('-') {
            Some((prefix, digits)) if !prefix.is_empty() && !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => prefix,
            _ => stem,
        };
        let replace = by_name.get(name).is_none_or(|prev| path > *prev);
        if replace {
            by_name.insert(name.to_string(), path);
        }
    }
    // Respect explicit order from shipped `order.txt` or dev `code/modules.txt` if present.
    let mut ordered = Vec::new();
    for order_file in [dir.join("order.txt"), folder.join("code/modules.txt")] {
        if let Ok(text) = std::fs::read_to_string(order_file) {
            for line in text.lines() {
                let name = line.split('#').next().unwrap_or("").trim();
                if !name.is_empty() {
                    if let Some(path) = by_name.remove(name) {
                        if let Ok(full) = std::fs::canonicalize(path) {
                            ordered.push((name.to_string(), full.to_string_lossy().to_string()));
                        }
                    }
                }
            }
            break;
        }
    }
    for (name, path) in by_name {
        if let Ok(full) = std::fs::canonicalize(path) {
            ordered.push((name, full.to_string_lossy().to_string()));
        }
    }
    ordered
}

/// The first folder with this in it, from where the program is upwards.
fn above_program(what: &str) -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let mut at = exe.parent();
    while let Some(folder) = at {
        let path = folder.join(what);
        if path.is_dir() {
            return Some(path);
        }
        at = folder.parent();
    }
    None
}

#[cfg(unix)]
unsafe extern "C" {
    /// Rattle's library has no `set_var`.
    fn setenv(name: *const u8, value: *const u8, replace: i32) -> i32;
}

/// The checking layer that lies in the engine's folder, unless somebody chose one.
fn find_validation() {
    if std::env::var_os("VK_ADD_LAYER_PATH").is_none() && std::env::var_os("VK_LAYER_PATH").is_none() {
        if let Some(path) = above_program(".aero/borrowed/usr/share/vulkan/explicit_layer.d") {
            #[cfg(windows)]
            std::env::set_var("VK_ADD_LAYER_PATH", path);
            #[cfg(unix)]
            let path = format!("{}\0", path.display());
            // SAFETY: both end in a zero and are copied. No other thread runs yet.
            #[cfg(unix)]
            unsafe { setenv(c"VK_ADD_LAYER_PATH".as_ptr().cast(), path.as_ptr().cast(), 1) };
        }
    }
}

/// Next to the program in a finished game, else in the engine's folder above it, else where it was built.
fn shaders() -> PathBuf {
    if let Some(p)=above_program("shaders").filter(|p|p.with_file_name("data/.aero/shipped").is_file()){return p}
    if let Some(set)=std::env::var_os("AERO_ENGINE"){return PathBuf::from(set).join("shaders")}
    // A program for others doesn't tell where it was built.
    let built = if option_env!("AERO_PACKAGED").is_some() { None } else { option_env!("CARGO_MANIFEST_DIR") }.map(|d| PathBuf::from(d).join("../../shaders"));
    above_program("shaders").into_iter().chain(built).find(|p| p.is_dir()).unwrap_or_else(|| "shaders".into())
}

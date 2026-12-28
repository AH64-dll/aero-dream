//! Makes a finished game out of a game's folder: a program to start, the shaders, and the files that the game
//! needs, already converted. Then it runs it once from there to see that nothing is missing.
use crate::code;
use std::env::consts::{DLL_EXTENSION, EXE_SUFFIX};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Says that a folder was made by this, so that it may be replaced.
const MARK: &str = "data/.aero/shipped";
const MODELS: [&str; 5] = ["glb", "gltf", "obj", "stl", "ply"];

pub fn ship(game: &Path, out: Option<&str>) -> Result<String, String> {
    let game = code::whole(game).map_err(|e| format!("{}: {e}", game.display()))?;
    let name = game.file_name().ok_or("the game needs a folder with a name")?.to_string_lossy().to_string();
    if !game.join("start.aero").is_file() {
        return Err(format!("{} has no start.aero", game.display()));
    }
    let out = out.map_or_else(|| game.with_file_name(format!("{name}-finished")), PathBuf::from);
    if out.exists() && !out.join(MARK).is_file() {
        return Err(format!("{} exists and isn't a finished game. Choose another folder", out.display()));
    }
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = own.with_file_name(format!("aero-run{EXE_SUFFIX}"));
    if !program.is_file() {
        return Err(format!("no {}. Build it: cargo build --release -p aero-run", program.display()));
    }
    let module = if code::exists(&game) { Some(code::build(&game)?) } else { None };

    // Beside it first: a failure leaves the finished game that was there.
    let new = out.with_file_name(format!("{}.part", out.file_name().map_or("game".into(), |n| n.to_string_lossy())));
    if new.exists() {
        std::fs::remove_dir_all(&new).map_err(|e| format!("{}: {e}", new.display()))?;
    }
    let made = (|| {
        let data = new.join("data");
        let mut models = Vec::new();
        copy(&game, &data, &mut |path, file| {
            let is_own = path.starts_with('.') || path.contains("/.") || path == "code" || file.is_some_and(|f| f.ends_with(".md") || f.ends_with(".part"));
            if file.and_then(|f| f.rsplit_once('.')).is_some_and(|f| MODELS.contains(&f.1.to_ascii_lowercase().as_str())) {
                models.push(path.to_string());
            }
            !is_own
        })?;
        // What is converted already needn't be converted again on the player's computer.
        let cache = game.join(".aero/cache");
        if cache.is_dir() {
            copy(&cache, &data.join(".aero/cache"), &mut |_, _| true)?;
        }
        write(&data.join(".aero/shipped"), b"")?;
        if let Some(module) = &module {
            put(module, &data.join(".aero/code/game").with_extension(DLL_EXTENSION))?;
        }
        copy(&code::engine().join("shaders"), &new.join("shaders"), &mut |path, _| !path.contains("check_"))?;
        copy(&code::engine().join("motions"), &new.join("motions"), &mut |_, _| true)?;
        let exe = new.join(format!("{name}{EXE_SUFFIX}"));
        put(&program, &exe)?;
        // Smaller, if the tool is there.
        let _ = Command::new("strip").arg(&exe).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if cfg!(windows) {
            hide_console(&exe)?;
            put(&window_library(&own)?, &new.join(WINDOWS_LIBRARY))?;
            if let Some(file) = panic_library(&own) {
                put(&file, &new.join(PANIC_LIBRARY))?;
            }
        }
        // The second time as on an older graphics card, which needs other shaders.
        prove(&new, &name, &exe, &models, &[])?;
        prove(&new, &name, &exe, &[], &["--no-mesh", "--no-rays"])?;
        prove(&new, &name, &exe, &[], &[])
    })();
    let said = match made {
        Ok(said) => said,
        Err(why) => return Err(format!("{why}\nWhat was made so far is in {}", new.display())),
    };
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::rename(&new, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(format!("{} is the game, {:.1} MB with everything. {said}", out.join(format!("{name}{EXE_SUFFIX}")).display(), size(&out) as f64 / 1e6))
}

/// What Windows games open their window with.
const WINDOWS_LIBRARY: &str = "SDL2.dll";

fn window_library(own: &Path) -> Result<PathBuf, String> {
    let near = own.ancestors().skip(1).map(|folder| folder.join(WINDOWS_LIBRARY));
    let found = near.chain([code::engine().join(WINDOWS_LIBRARY)]).find(|file| file.is_file());
    found.ok_or_else(|| format!("no {WINDOWS_LIBRARY} beside this program or in the engine's folder"))
}

/// What programs of the free compiler need for panics. Those of Visual Studio's don't, and then there is none.
const PANIC_LIBRARY: &str = "libunwind.dll";

fn panic_library(own: &Path) -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let near = own.parent().map(Path::to_path_buf).into_iter().chain(std::env::split_paths(&path));
    near.map(|folder| folder.join(PANIC_LIBRARY)).find(|file| file.is_file())
}

/// Windows opens a black window of text beside every program that doesn't say it needs none.
fn hide_console(exe: &Path) -> Result<(), String> {
    const TEXT: u16 = 3;
    const PICTURES: u16 = 2;
    let mut bytes = std::fs::read(exe).map_err(|e| format!("{}: {e}", exe.display()))?;
    let word = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize);
    // The first header says where the second is, and that has this number behind its first 24 + 68 bytes.
    let at = word(0x3c).filter(|at| word(*at) == Some(0x4550)).map(|at| at + 92);
    let place = at.and_then(|at| bytes.get_mut(at..at + 2)).filter(|b| [TEXT, PICTURES].contains(&u16::from_le_bytes([b[0], b[1]])));
    let place = place.ok_or_else(|| format!("{} isn't a Windows program", exe.display()))?;
    place.copy_from_slice(&PICTURES.to_le_bytes());
    std::fs::write(exe, bytes).map_err(|e| format!("{}: {e}", exe.display()))
}

/// Starts it as on a computer where it never ran, loads every model, takes a picture and reads what went wrong.
/// What it compiled on the way stays with it.
fn prove(new: &Path, name: &str, exe: &Path, models: &[String], how: &[&str]) -> Result<String, String> {
    let state = std::env::temp_dir().join(format!("aero-ship-{}", std::process::id()));
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let log = state.join("output");
    let output = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let errors = output.try_clone().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command.args(["--hidden", "--mute", "--live"]).args(how).current_dir("/");
    // Where the system keeps what belongs to a player.
    for place in if cfg!(windows) { &["LOCALAPPDATA"][..] } else { &["XDG_DATA_HOME", "XDG_CACHE_HOME"] } {
        command.env(place, &state);
    }
    if let Ok(gpu) = std::env::var("AERO_GPU") {
        command.args(["--gpu", &gpu]);
    }
    let mut child = command.stdin(Stdio::null()).stdout(output).stderr(errors).spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    let live = state.join(name).join("live").to_string_lossy().to_string();
    let words = || std::fs::read_to_string(&log).unwrap_or_default();
    let started = Instant::now();
    let done = (|| {
        while aero_live::ask(&live, "ship", "builder", "pace").is_err() {
            if child.try_wait().map_err(|e| e.to_string())?.is_some() || started.elapsed() > Duration::from_secs(60) {
                return Err(format!("the finished game didn't start: {}", words().trim()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let started = started.elapsed().as_millis();
        let mut bad = Vec::new();
        for model in models {
            if let Err(why) = aero_live::ask(&live, "ship", "builder", &format!("shape {model}")) {
                bad.push(why);
            }
        }
        let said = aero_live::ask(&live, "ship", "builder", "step 30t\nshot 320\nlog 200")?;
        bad.extend(said.lines().filter(|l| l.contains("ERROR") || l.starts_with("not shown")).map(str::to_string));
        if bad.is_empty() { Ok(format!("It starts in {started} ms")) } else { Err(format!("something is missing or broken:\n{}", bad.join("\n"))) }
    })();
    let _ = aero_live::ask(&live, "ship", "builder", "quit");
    let ending = Instant::now();
    while child.try_wait().is_ok_and(|c| c.is_none()) {
        if ending.elapsed() > Duration::from_secs(5) {
            let _ = child.kill();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let ready = new.join("shaders").join(aero_shader::READY);
    let made = state.join("aero");
    let kept = if made.is_dir() { keep_ready(&made, &ready) } else { Ok(()) };
    let _ = std::fs::remove_dir_all(&state);
    kept?;
    // A player's folder may be read-only, so whatever belongs to a run has to be elsewhere.
    let live = new.join("data/.aero/live");
    if live.exists() { Err("the finished game writes into its own folder".into()) } else { done }
}

/// Compiled shaders and made pictures. Not what belongs to this graphics card or to one land.
fn keep_ready(made: &Path, ready: &Path) -> Result<(), String> {
    copy(made, ready, &mut |path, file| file.is_some_and(|_| path.starts_with("fx_vol_")))?;
    let shaders = made.join("shaders");
    if !shaders.is_dir() { Ok(()) } else { copy(&shaders, ready, &mut |path, _| path.ends_with(".spirv")) }
}

/// `wants` gets each path from the folder on, and the file's name if it isn't a folder.
fn copy(from: &Path, to: &Path, wants: &mut dyn FnMut(&str, Option<&str>) -> bool) -> Result<(), String> {
    let mut left = vec![String::new()];
    while let Some(folder) = left.pop() {
        let all = std::fs::read_dir(from.join(&folder)).map_err(|e| format!("{}: {e}", from.join(&folder).display()))?;
        for one in all.flatten() {
            let file = one.file_name().to_string_lossy().to_string();
            let path = if folder.is_empty() { file.clone() } else { format!("{folder}/{file}") };
            // A link to a file is followed; one to a folder could lead round in a circle.
            let is_folder = one.file_type().is_ok_and(|t| t.is_dir());
            if one.path().is_dir() != is_folder || !wants(&path, (!is_folder).then_some(file.as_str())) {
                continue;
            }
            if is_folder {
                left.push(path);
            } else if one.path().is_file() {
                put(&one.path(), &to.join(&path))?;
            }
        }
    }
    Ok(())
}

fn put(from: &Path, to: &Path) -> Result<(), String> {
    above(to)?;
    std::fs::copy(from, to).map(|_| ()).map_err(|e| format!("{}: {e}", from.display()))
}

fn write(to: &Path, bytes: &[u8]) -> Result<(), String> {
    above(to)?;
    std::fs::File::create(to).and_then(|mut f| f.write_all(bytes)).map_err(|e| format!("{}: {e}", to.display()))
}

fn above(to: &Path) -> Result<(), String> {
    let folder = to.parent().ok_or("no folder")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("{}: {e}", folder.display()))
}

fn size(folder: &Path) -> u64 {
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    all.map(|e| if e.path().is_dir() { size(&e.path()) } else { e.metadata().map_or(0, |m| m.len()) }).sum()
}

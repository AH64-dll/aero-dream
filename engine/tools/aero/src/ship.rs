//! Makes a finished game out of a game's folder: a program to start, the shaders, and the files that the game
//! needs, already converted. Then it runs it once from there to see that nothing is missing.
use crate::code;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Says that a folder was made by this, so that it may be replaced.
const MARK: &str = "data/.aero/shipped";
const MODELS: [&str; 5] = ["glb", "gltf", "obj", "stl", "ply"];

pub fn ship(game: &Path, out: Option<&str>) -> Result<String, String> {
    let game = std::fs::canonicalize(game).map_err(|e| format!("{}: {e}", game.display()))?;
    let name = game.file_name().ok_or("the game needs a folder with a name")?.to_string_lossy().to_string();
    if !game.join("start.aero").is_file() {
        return Err(format!("{} has no start.aero", game.display()));
    }
    let out = out.map_or_else(|| game.with_file_name(format!("{name}-finished")), PathBuf::from);
    if out.exists() && !out.join(MARK).is_file() {
        return Err(format!("{} exists and isn't a finished game. Choose another folder", out.display()));
    }
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = own.with_file_name("aero-run");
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
            put(module, &data.join(".aero/code/game.so"))?;
        }
        copy(&code::engine().join("shaders"), &new.join("shaders"), &mut |path, _| !path.contains("check_"))?;
        copy(&code::engine().join("motions"), &new.join("motions"), &mut |_, _| true)?;
        let exe = new.join(&name);
        put(&program, &exe)?;
        // Smaller, if the tool is there.
        let _ = Command::new("strip").arg(&exe).stdout(Stdio::null()).stderr(Stdio::null()).status();
        prove(&new, &exe, &models)
    })();
    let said = match made {
        Ok(said) => said,
        Err(why) => return Err(format!("{why}\nWhat was made so far is in {}", new.display())),
    };
    if out.exists() {
        std::fs::remove_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    std::fs::rename(&new, &out).map_err(|e| format!("{}: {e}", out.display()))?;
    Ok(format!("{} is the game, {:.1} MB with everything. {said}", out.join(&name).display(), size(&out) as f64 / 1e6))
}

/// Starts it as on a computer where it never ran, loads every model, takes a picture and reads what went wrong.
fn prove(new: &Path, exe: &Path, models: &[String]) -> Result<String, String> {
    let state = std::env::temp_dir().join(format!("aero-ship-{}", std::process::id()));
    std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
    let log = state.join("output");
    let output = std::fs::File::create(&log).map_err(|e| e.to_string())?;
    let errors = output.try_clone().map_err(|e| e.to_string())?;
    let mut command = Command::new(exe);
    command.args(["--hidden", "--mute", "--live"]).env("XDG_DATA_HOME", &state).current_dir("/");
    if let Ok(gpu) = std::env::var("AERO_GPU") {
        command.args(["--gpu", &gpu]);
    }
    let mut child = command.stdin(Stdio::null()).stdout(output).stderr(errors).spawn().map_err(|e| format!("{}: {e}", exe.display()))?;
    let live = state.join(exe.file_name().unwrap_or_default()).join("live").to_string_lossy().to_string();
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
    let _ = std::fs::remove_dir_all(&state);
    // A player's folder may be read-only, so whatever belongs to a run has to be elsewhere.
    let live = new.join("data/.aero/live");
    if live.exists() { Err("the finished game writes into its own folder".into()) } else { done }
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

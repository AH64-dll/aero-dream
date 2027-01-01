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
    let shaders = code::shader_root(&game)?;
    let source_hash = code::shader_hash(&shaders)?;
    let wanted = model_list(&game)?;
    let without = left_out(&game)?;
    let out = std::path::absolute(out).map_err(|e|e.to_string())?;
    if out.starts_with(&game) || game.starts_with(&out) {
        return Err("choose a separate output folder outside the source game".into());
    }
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    let program = own.with_file_name(format!("aero-run{EXE_SUFFIX}"));
    if !program.is_file() {
        return Err(format!("no {}. Build it: cargo build --release -p aero-run", program.display()));
    }
    let modules = if code::exists(&game) { code::build_all_to_ship(&game, false)? } else { Vec::new() };

    // Beside it first: a failure leaves the finished game that was there.
    let token = format!("{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_micros());
    let new = out.with_file_name(format!("export-{token}.part"));
    above(&new)?;
    std::fs::create_dir(&new).map_err(|e|format!("{}: {e}",new.display()))?;
    let mut skipped = Vec::new();
    let mut oldest = (0, 0);
    let mut shipped_count = 0;
    let made = (|| {
        let data = new.join("data");
        let mut models = Vec::new();
        copy(&game, &data, &mut |path, file| {
            let is_own = path.starts_with('.') || path.contains("/.") || matches!(path,"code"|"shaders"|"shader-overrides"|"views.json"|"ship.json"|"environment.json") || file.is_some_and(|f| f.ends_with(".md") || f.ends_with(".part")) || without.iter().any(|w| w == path);
            if file.and_then(|f| f.rsplit_once('.')).is_some_and(|f| MODELS.contains(&f.1.to_ascii_lowercase().as_str())) {
                if wanted.as_ref().is_some_and(|list| !list.contains(path)) {
                    skipped.push(path.to_string());
                    return false;
                }
                models.push(path.to_string());
            }
            !is_own
        })?;
        // Proof runs cook this export's assets from scratch. Development caches
        // may include hundreds of superseded versions of a model.
        if let Some(list) = &wanted {
            for path in list {
                if !models.contains(path) {return Err(format!("ship.json lists missing or excluded model {path}"))}
            }
        }
        models.sort();
        skipped.sort();
        shipped_count = models.len();
        let licenses = code::engine().join("licenses");
        if licenses.is_dir() {copy(&licenses,&new.join("licenses"),&mut |_,_|true)?;}
        use aero_codec::{JsonValue as J,write_json};
        let entries = models.iter().map(|path|J::Object(vec![
            ("path".into(),J::String(path.clone())),
            ("bytes".into(),J::Number(data.join(path).metadata().map_or(0,|f|f.len()) as f64))
        ])).collect();
        let manifest = J::Object(vec![
            ("version".into(),J::Number(1.0)),
            ("shader_sha256".into(),J::String(source_hash.clone())),
            ("models".into(),J::Array(entries)),
            ("excluded_models".into(),J::Array(skipped.iter().cloned().map(J::String).collect()))
        ]);
        write(&new.join("build.json"),write_json(&manifest,true).as_bytes())?;
        write(&data.join(".aero/shipped"), b"")?;
        for (mod_name, module) in &modules {
            put(module, &data.join(".aero/code").join(mod_name).with_extension(DLL_EXTENSION))?;
        }
        if modules.len() > 1 {
            let order: String = modules.iter().map(|(n, _)| format!("{n}\n")).collect();
            write(&data.join(".aero/code/order.txt"), order.as_bytes())?;
        }
        copy(&shaders, &new.join("shaders"), &mut |path, _| !path.contains("check_"))?;
        if code::shader_hash(&new.join("shaders"))?!=source_hash { return Err("shader sources changed during export. Retry ship".into()); }
        copy(&code::engine().join("motions"), &new.join("motions"), &mut |_, _| true)?;
        let exe = new.join(format!("{name}{EXE_SUFFIX}"));
        put(&program, &exe)?;
        // Smaller, if the tool is there.
        let _ = Command::new("strip").arg(&exe).stdout(Stdio::null()).stderr(Stdio::null()).status();
        if cfg!(target_os = "linux") {
            oldest = crate::older::loosen(&exe)?;
            for (mod_name, _) in &modules {
                let code = data.join(".aero/code").join(mod_name).with_extension(DLL_EXTENSION);
                oldest = oldest.max(crate::older::loosen(&code)?);
            }
        }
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
    let old = out.with_file_name(format!("previous-{token}.part"));
    let replace = out.exists();
    if replace {
        if !out.join(MARK).is_file(){return Err(format!("{} changed while exporting",out.display()))}
        std::fs::rename(&out, &old).map_err(|e|format!("{}: {e}",out.display()))?;
    }
    if let Err(e) = std::fs::rename(&new, &out) {
        if replace {std::fs::rename(&old,&out).map_err(|why|format!("export failed ({e}), previous game in {}: {why}",old.display()))?;}
        return Err(format!("{}: {e}",out.display()));
    }
    if replace && old.join(MARK).is_file() {
        if let Err(e)=std::fs::remove_dir_all(&old){eprintln!("previous export remains in {}: {e}",old.display());}
    }
    let skipped = skipped.len();
    let needs = if oldest.0 > 0 { format!(" It needs a Linux with glibc {}.{} or newer and a driver for Vulkan 1.3.", oldest.0, oldest.1) } else { String::new() };
    Ok(format!("{} is the game, {:.1} MB with everything.{needs} {shipped_count} models, {skipped} excluded. Shaders {source_hash}. {said}", out.join(format!("{name}{EXE_SUFFIX}")).display(), size(&out) as f64 / 1e6))
}

/// The same game for Windows, made on Linux out of the finished one here. It can't be started here, so what it needs from
/// the system is all that is looked at.
pub fn ship_windows(game: &Path, made: Option<&str>) -> Result<String, String> {
    let game = code::whole(game).map_err(|e| format!("{}: {e}", game.display()))?;
    let name = game.file_name().ok_or("the game needs a folder with a name")?.to_string_lossy().to_string();
    let from = made.map_or_else(|| game.with_file_name(format!("{name}-finished")), PathBuf::from);
    if !from.join(MARK).is_file() {
        return Err(format!("{} isn't a finished game. First: aero ship", from.display()));
    }
    let program = code::engine().join("target").join(code::WINDOWS).join("release/aero-run.exe");
    if !program.is_file() {
        let linker = code::WINDOWS.to_uppercase().replace('-', "_");
        return Err(format!("no {}. In the engine's folder: CARGO_TARGET_{linker}_LINKER={} cargo build --release --target {} -p aero-run", program.display(), code::WINDOWS_LINKER, code::WINDOWS));
    }
    let to = PathBuf::from(format!("{}-windows", from.display()));
    if to.exists() {
        if !to.join(MARK).is_file() {
            return Err(format!("{} exists and isn't a finished game", to.display()));
        }
        std::fs::remove_dir_all(&to).map_err(|e| format!("{}: {e}", to.display()))?;
    }
    copy(&from, &to, &mut |path, _| path != name && !path.ends_with(".so"))?;
    let exe = to.join(format!("{name}.exe"));
    put(&program, &exe)?;
    let _ = Command::new("x86_64-w64-mingw32-strip").arg(&exe).stdout(Stdio::null()).stderr(Stdio::null()).status();
    hide_console(&exe)?;
    put(&window_library(&std::env::current_exe().map_err(|e| e.to_string())?)?, &to.join(WINDOWS_LIBRARY))?;
    if code::exists(&game) {
        let win_modules = code::build_all_to_ship(&game, true)?;
        for (mod_name, module) in &win_modules {
            put(module, &to.join("data/.aero/code").join(mod_name).with_extension("dll"))?;
        }
        if win_modules.len() > 1 {
            let order: String = win_modules.iter().map(|(n, _)| format!("{n}\n")).collect();
            write(&to.join("data/.aero/code/order.txt"), order.as_bytes())?;
        }
    }
    Ok(format!("{} is the game for Windows, {:.1} MB with everything. It was not started: that takes Windows", exe.display(), size(&to) as f64 / 1e6))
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
        for one in all {
            let one=one.map_err(|e|e.to_string())?;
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

/// Opt-in allowlist for projects with generated models. Unlisted models may be
/// needed by scripts in older projects, so no manifest keeps their existing behavior.
fn model_list(game:&Path)->Result<Option<std::collections::BTreeSet<String>>,String>{
    use aero_codec::{parse_json,JsonValue};
    let path=game.join("ship.json");
    if !path.exists(){return Ok(None)}
    let src=std::fs::read_to_string(&path).map_err(|e|e.to_string())?;
    let data=parse_json(src.trim_start_matches('\u{feff}'),16).map_err(|e|format!("ship.json: {e}"))?;
    if data.get("version").and_then(JsonValue::as_usize)!=Some(1){return Err("ship.json needs version 1".into())}
    if data.get("models").is_none() && data.get("without").is_some() {return Ok(None)}
    let mut models=std::collections::BTreeSet::new();
    for item in data.get("models").and_then(JsonValue::as_array).ok_or("ship.json needs a models array")?{
        let name=item.as_str().ok_or("models should be relative paths")?;
        if name.contains(['\\',':']) || name.split('/').any(|p|p.is_empty()||p.starts_with('.')) || !models.insert(name.to_owned()){
            return Err(format!("duplicate or invalid model path in ship.json: {name}"));
        }
    }
    // The active generated block is the dependency list for versioned recipe assets.
    let source=std::fs::read_to_string(game.join("start.aero")).map_err(|e|e.to_string())?;
    for line in aero_live::commands(&source) {
        for word in aero_live::words(&line) {
            if let Some(path)=word.strip_prefix("shape=").filter(|p|p.starts_with("generated/") && p.ends_with(".glb")) {
                models.insert(path.to_string());
            }
        }
    }
    Ok(Some(models))
}

/// Files and folders of the game's folder that players don't need: `{"version": 1, "without": ["docs", "tools"]}` in ship.json.
fn left_out(game: &Path) -> Result<Vec<String>, String> {
    let Ok(words) = std::fs::read_to_string(game.join("ship.json")) else { return Ok(Vec::new()) };
    let data = aero_codec::parse_json(words.trim_start_matches('\u{feff}'), 16).map_err(|e| format!("ship.json: {e}"))?;
    let Some(list) = data.get("without") else { return Ok(Vec::new()) };
    let list = list.as_array().ok_or("ship.json: write without as a list of paths")?;
    list.iter().map(|p| p.as_str().map(|p| p.trim_end_matches('/').to_string()).ok_or_else(|| "ship.json: paths in without are words".to_string())).collect()
}

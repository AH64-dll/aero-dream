//! Compiles a game's own Rust, `GAME/code/lib.rs`, into a shared object that the running game swaps in.
use aero_codec::{parse_json, JsonValue};
use std::env::consts::DLL_EXTENSION;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

/// The engine's folder: the one that this program lies in, else where it was built.
pub fn engine() -> PathBuf {
    if let Some(set) = std::env::var_os("AERO_ENGINE") {
        return set.into();
    }
    let is_engine = |folder: &&Path| folder.join("shaders").is_dir() && folder.join("crates/aero-script").is_dir();
    let own = std::env::current_exe().unwrap_or_default();
    let above = own.ancestors().find(is_engine).map(Path::to_path_buf);
    // A program for others doesn't tell where it was built.
    above.unwrap_or_else(|| if option_env!("AERO_PACKAGED").is_some() { PathBuf::from(".") } else { Path::new(env!("CARGO_MANIFEST_DIR")).join("../..") })
}

/// What the setup fetched into the engine's folder comes first for this program and all that it starts.
pub fn use_own_tools() {
    let deps = engine().join("deps");
    let has = |name: &str| deps.join(name).join("ready").is_file();
    let mut first = Vec::new();
    if has("rust") {
        first.push(deps.join("rust/toolchain/bin"));
        // Meant for the program that chooses compilers, which this one isn't.
        std::env::remove_var("RUSTUP_TOOLCHAIN");
    }
    if has("ffmpeg") {
        first.push(deps.join("ffmpeg/bin"));
    }
    if has("python") && std::env::var_os("AERO_PYTHON").is_none() {
        std::env::set_var("AERO_PYTHON", deps.join("python").join(if cfg!(windows) { "python.exe" } else { "bin/python3" }));
    }
    if first.is_empty() {
        return;
    }
    let old = std::env::var_os("PATH").unwrap_or_default();
    if let Ok(all) = std::env::join_paths(first.into_iter().chain(std::env::split_paths(&old))) {
        std::env::set_var("PATH", all);
    }
}

pub use aero_assets::shader_tree::hash as shader_hash;

pub fn shader_root(game: &Path) -> Result<PathBuf, String> {
    Ok(aero_assets::shader_tree::resolve(game,&engine().join("shaders"))?.root)
}

pub fn shader_info(game:&Path,init:bool)->Result<String,String>{
    use aero_codec::{write_json,JsonValue as J};
    let base=engine().join("shaders");
    if init {aero_assets::shader_tree::init(game,&base)?;}
    let set=aero_assets::shader_tree::resolve(game,&base)?;
    let list=|a:Vec<String>| J::Array(a.into_iter().map(J::String).collect());
    let includes=set.includes.into_iter().map(|(k,v)|(k,list(v))).collect();
    Ok(write_json(&J::Object(vec![
        ("mode".into(),J::String(set.mode.into())),
        ("root".into(),J::String(slashes(&set.root))),
        ("base_sha256".into(),J::String(set.base)),
        ("shader_sha256".into(),J::String(set.digest)),
        ("changed".into(),list(set.changed)),
        ("includes".into(),J::Object(includes)),
    ]),true))
}

#[cfg(test)]
#[test]
fn project_shaders_are_used_instead_of_defaults() {
    let temp = std::env::temp_dir().join(format!("aero-test-shaders-{}", std::process::id()));
    std::fs::create_dir(&temp).unwrap();
    assert_eq!(shader_root(&temp).unwrap(), engine().join("shaders"));
    let local = temp.join("shaders");
    std::fs::create_dir_all(local.join("render")).unwrap();
    assert!(shader_root(&temp).is_err());
    std::fs::write(local.join("render/frame.glsl"), b"// project").unwrap();
    assert!(shader_root(&temp).unwrap_err().contains("missing stage"));
    std::fs::remove_dir_all(temp).unwrap();
}

/// Without a compiler nothing of a game's code works, and most people don't know yet that they need one.
fn no_compiler(name: &str, why: std::io::Error) -> String {
    if why.kind() != std::io::ErrorKind::NotFound {
        return format!("{name}: {why}");
    }
    let which = if cfg!(windows) { " Or start the setup of Aero Engine again, which fetches it" } else { "" };
    format!("no {name}. A game's code is Rust, so get its free compiler from https://rustup.rs and open a new terminal.{which}")
}

/// The whole path. Windows gives it a prefix that rustc and people can't handle well.
pub fn whole(path: impl AsRef<Path>) -> std::io::Result<PathBuf> {
    let path = std::fs::canonicalize(path)?;
    if cfg!(windows) {
        let text = path.to_string_lossy();
        if let Some(plain) = text.strip_prefix(r"\\?\").filter(|p| p.as_bytes().get(1) == Some(&b':')) {
            return Ok(plain.into());
        }
    }
    Ok(path)
}

/// With slashes on every system, as agents write and read it.
pub fn slashes(path: &Path) -> String {
    let text = path.display().to_string();
    if cfg!(windows) { text.replace('\\', "/") } else { text }
}

pub fn exists(game: &Path) -> bool {
    modules(game).is_ok_and(|list| !list.is_empty())
}

/// Discovers all game code modules in deterministic order.
/// Supports either legacy single-module `code/lib.rs` (named `"game"`), or multi-module `code/<name>/lib.rs`
/// (with optional `code/shared/lib.rs` rlib and optional `code/modules.txt` ordering).
pub fn modules(game: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    let code_dir = game.join("code");
    let mut found: std::collections::BTreeMap<String, PathBuf> = std::collections::BTreeMap::new();
    let legacy = code_dir.join("lib.rs");
    if legacy.is_file() {
        found.insert("game".into(), legacy);
    }
    if let Ok(entries) = std::fs::read_dir(&code_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let entry_file = path.join("lib.rs");
            if !entry_file.is_file() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else { continue };
            if name == "shared" || name.starts_with('.') {
                continue;
            }
            if !is_valid_module_name(&name) {
                return Err(format!("code/{name}: module names may only use letters, digits, '_' and '-'"));
            }
            found.insert(name, entry_file);
        }
    }
    if found.is_empty() {
        return Ok(Vec::new());
    }
    let mut ordered = Vec::with_capacity(found.len());
    let order_file = code_dir.join("modules.txt");
    if let Ok(text) = std::fs::read_to_string(&order_file) {
        for line in text.lines() {
            let name = line.split('#').next().unwrap_or("").trim();
            if name.is_empty() {
                continue;
            }
            let Some(path) = found.remove(name) else {
                return Err(format!("code/modules.txt lists '{name}', but code/{name}/lib.rs doesn't exist"));
            };
            ordered.push((name.to_string(), path));
        }
    }
    if let Some(legacy_path) = found.remove("game") {
        ordered.push(("game".into(), legacy_path));
    }
    ordered.extend(found);
    Ok(ordered)
}

fn is_valid_module_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 48
        && name.bytes().next().is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Windows on this kind of processor, for programs made on Linux.
pub const WINDOWS: &str = "x86_64-pc-windows-gnu";
pub const WINDOWS_LINKER: &str = "x86_64-w64-mingw32-gcc";

/// What the code is built for. Each keeps its own half-done work, or they would throw away each other's.
#[derive(Clone, Copy, PartialEq)]
enum For {
    Play,
    Ship,
    Windows,
}

impl For {
    fn label(self) -> &'static str {
        match self {
            For::Play => "play",
            For::Ship => "ship",
            For::Windows => "windows",
        }
    }
}

/// Result of building one or more modules for live play.
pub struct Built {
    pub modules: Vec<(String, PathBuf)>,
    pub shared_changed: bool,
}

/// For the running game: quick to build again after an edit (legacy single-module helper).
pub fn build(game: &Path) -> Result<PathBuf, String> {
    let list = build_all(game)?;
    list.into_iter()
        .find(|(n, _)| n == "game")
        .map(|(_, p)| p)
        .ok_or_else(|| format!("no code yet: write {}", game.join("code/lib.rs").display()))
}

/// Builds all modules of a game in parallel for live play.
pub fn build_all(game: &Path) -> Result<Vec<(String, PathBuf)>, String> {
    build_many(game, &[], For::Play).map(|b| b.modules)
}

/// Builds selected modules (or all changed modules when `names` is empty) in parallel for live play.
/// If `code/shared/lib.rs` changed, automatically builds all modules so they can swap atomically.
pub fn build_selected(game: &Path, names: &[&str]) -> Result<Built, String> {
    build_many(game, names, For::Play)
}

/// Builds all modules of a game in parallel for shipping (Linux/native or Windows).
pub fn build_all_to_ship(game: &Path, is_windows: bool) -> Result<Vec<(String, PathBuf)>, String> {
    build_many(game, &[], if is_windows { For::Windows } else { For::Ship }).map(|b| b.modules)
}

fn build_many(game: &Path, names: &[&str], what: For) -> Result<Built, String> {
    let is_windows = what == For::Windows;
    let game = &whole(game).map_err(|e| format!("{}: {e}", game.display()))?;
    let all = modules(game)?;
    if all.is_empty() {
        return Err(format!("no code yet: write {}", game.join("code/lib.rs").display()));
    }
    if !names.is_empty() {
        for wanted in names {
            if !all.iter().any(|(n, _)| n == wanted) {
                let known: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
                return Err(format!("no module '{wanted}'. Available: {}", known.join(", ")));
            }
        }
    }
    let (script, below) = library(is_windows)?;
    let shared = build_shared(game, what, &script, &below)?;
    let shared_changed = shared.as_ref().is_some_and(|s| s.rebuilt);

    // If shared changed, rebuild every module so shared component layouts move atomically.
    let targets: Vec<(String, PathBuf)> = if names.is_empty() || shared_changed {
        all
    } else {
        all.into_iter().filter(|(n, _)| names.contains(&n.as_str())).collect()
    };

    let shared_ref = shared.as_ref();
    let results: Vec<Result<(String, PathBuf, bool), String>> = if targets.len() <= 1 {
        targets
            .iter()
            .map(|(name, source)| build_one(game, name, source, what, &script, &below, shared_ref))
            .collect()
    } else {
        std::thread::scope(|scope| {
            let handles: Vec<_> = targets
                .iter()
                .map(|(name, source)| {
                    let below = &below;
                    let script = &script;
                    scope.spawn(move || build_one(game, name, source, what, script, below, shared_ref))
                })
                .collect();
            handles
                .into_iter()
                .map(|h| h.join().unwrap_or_else(|_| Err("module build thread panicked".into())))
                .collect()
        })
    };

    let mut built = Vec::with_capacity(results.len());
    for res in results {
        let (name, path, changed) = res?;
        built.push((name, path, changed));
    }

    // When `aero code` is called with no names on a multi-module game and `shared` didn't change,
    // return only modules that actually rebuilt (unless none changed, in which case return all).
    let modules = if what == For::Play && names.is_empty() && !shared_changed && built.len() > 1 && built.iter().any(|b| b.2) {
        built.into_iter().filter(|b| b.2).map(|(n, p, _)| (n, p)).collect()
    } else {
        built.into_iter().map(|(n, p, _)| (n, p)).collect()
    };
    Ok(Built { modules, shared_changed })
}

struct SharedLib {
    rlib: PathBuf,
    dir: PathBuf,
    seal: String,
    rebuilt: bool,
}

/// Compiles optional `code/shared/lib.rs` into an rlib that all modules can `extern crate shared;` / `use shared::...;`.
fn build_shared(game: &Path, what: For, script: &Path, below: &[PathBuf]) -> Result<Option<SharedLib>, String> {
    let source = game.join("code/shared/lib.rs");
    if !source.is_file() {
        return Ok(None);
    }
    let is_windows = what == For::Windows;
    let out = game.join(".aero/code");
    let kept = out.join(format!("kept-{}", what.label())).join("shared");
    std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
    let lock = std::fs::File::create(kept.join("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;

    let mut command = Command::new("rustc");
    command.current_dir(engine());
    command.args(["--edition=2021", "--crate-type=rlib", "--crate-name=shared", "--error-format=json"]);
    command.args(["-Copt-level=2", "-Ctarget-cpu=x86-64-v3", "-Cpanic=abort", "-Cdebuginfo=0"]);
    command.arg(if what == For::Play { "-Ccodegen-units=64" } else { "-Ccodegen-units=16" });
    command.args(["--cfg", "feature=\"module\"", "--check-cfg", "cfg(feature, values(any()))"]);
    if is_windows {
        command.args(["--target", WINDOWS]).arg(format!("-Clinker={WINDOWS_LINKER}"));
    }
    command.arg(format!("-Cincremental={}", kept.join("rustc").display()));
    command.arg("--extern").arg(format!("aero_script={}", script.display()));
    command.args(below.iter().map(|b| format!("-Ldependency={}", b.display())));
    let (built, needs, seal_path) = (kept.join("libshared.rlib"), kept.join("needs.d"), kept.join("seal"));
    command.arg(format!("--emit=link={},dep-info={}", built.display(), needs.display())).arg(&source);

    let asked = format!("{command:?}\n{}", stamp(script));
    let sealed = |needs: &str| {
        let mut all = asked.clone().into_bytes();
        for file in read_files(needs) {
            all.extend_from_slice(file.as_bytes());
            all.extend_from_slice(&std::fs::read(&file).ok()?);
        }
        Some(aero_codec::sha256(&all).iter().map(|b| format!("{b:02x}")).collect::<String>())
    };
    let last = std::fs::read_to_string(&seal_path).ok().filter(|_| built.is_file());
    let current = last.as_ref().and_then(|_| std::fs::read_to_string(&needs).ok().and_then(|n| sealed(&n)));
    let is_same = last.is_some() && current == last;
    let mut rebuilt = false;
    let seal_value = if is_same {
        last.unwrap()
    } else {
        let _ = std::fs::remove_file(&seal_path);
        let started = SystemTime::now();
        let done = command.output().map_err(|e| no_compiler("rustc", e))?;
        let said = String::from_utf8_lossy(&done.stderr);
        if !done.status.success() {
            return Err(mistakes(&said, game));
        }
        rebuilt = true;
        let read = std::fs::read_to_string(&needs).unwrap_or_default();
        let is_newer = |f: &String| std::fs::metadata(f).and_then(|m| m.modified()).map_or(true, |at| at >= started);
        let new_seal = sealed(&read).unwrap_or_else(|| stamp(&built));
        if !read_files(&read).iter().any(is_newer) {
            let _ = std::fs::write(&seal_path, &new_seal);
        }
        new_seal
    };
    Ok(Some(SharedLib { rlib: built, dir: kept, seal: seal_value, rebuilt }))
}

/// Compiles a single module into its own cache directory with its own lock.
/// Returns `(module_name, output_dll_path, rebuilt)`.
fn build_one(
    game: &Path,
    module_name: &str,
    source: &Path,
    what: For,
    script: &Path,
    below: &[PathBuf],
    shared: Option<&SharedLib>,
) -> Result<(String, PathBuf, bool), String> {
    let is_windows = what == For::Windows;
    let extension = if is_windows { "dll" } else { DLL_EXTENSION };
    let out = game.join(".aero/code");
    let is_legacy = module_name == "game" && source == game.join("code/lib.rs");
    let kept = if is_legacy {
        out.join(format!("kept-{}", what.label()))
    } else {
        out.join(format!("kept-{}", what.label())).join(module_name)
    };
    std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
    // Per-module lock: two different modules compile in parallel without waiting on each other.
    let lock = std::fs::File::create(kept.join("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;

    let crate_name = module_name.replace('-', "_");
    let mut command = Command::new("rustc");
    command.current_dir(engine());
    command.args(["--edition=2021", "--crate-type=cdylib", "--error-format=json"]);
    command.arg(format!("--crate-name={crate_name}"));
    command.args(["-Copt-level=2", "-Ctarget-cpu=x86-64-v3", "-Cpanic=abort", "-Cdebuginfo=0", "-Cstrip=debuginfo"]);
    // Many small parts: an edit builds only its own. `-Clto=off` would save 0.2 s more, but cost a big game 2 ms a picture.
    command.arg(if what == For::Play { "-Ccodegen-units=256" } else { "-Ccodegen-units=16" });
    command.args(["--cfg", "feature=\"module\"", "--check-cfg", "cfg(feature, values(any()))"]);
    if is_windows {
        command.args(["--target", WINDOWS]).arg(format!("-Clinker={WINDOWS_LINKER}"));
    }
    command.arg(format!("-Cincremental={}", kept.join("rustc").display()));
    command.arg("--extern").arg(format!("aero_script={}", script.display()));
    if let Some(shared) = shared {
        command.arg("--extern").arg(format!("shared={}", shared.rlib.display()));
        command.arg(format!("-Ldependency={}", shared.dir.display()));
    }
    command.args(below.iter().map(|b| format!("-Ldependency={}", b.display())));
    let (built, needs, seal) = (kept.join(format!("{module_name}.{extension}")), kept.join("needs.d"), kept.join("seal"));
    command.arg(format!("--emit=link={},dep-info={}", built.display(), needs.display())).arg(source);
    // The seal says what the last build was made from: this command, `aero_script`, optional `shared`, and every file rustc read.
    let shared_stamp = shared.map_or("", |s| s.seal.as_str());
    let asked = format!("{command:?}\n{}\n{shared_stamp}", stamp(script));
    let sealed = |needs: &str| {
        let mut all = asked.clone().into_bytes();
        for file in read_files(needs) {
            all.extend_from_slice(file.as_bytes());
            all.extend_from_slice(&std::fs::read(&file).ok()?);
        }
        Some(aero_codec::sha256(&all).iter().map(|b| format!("{b:02x}")).collect::<String>())
    };
    let last = std::fs::read_to_string(&seal).ok().filter(|_| built.is_file());
    let is_same = last.is_some_and(|last| std::fs::read_to_string(&needs).ok().and_then(|n| sealed(&n)) == Some(last));
    let mut rebuilt = false;
    if !is_same {
        let _ = std::fs::remove_file(&seal);
        // Taken before, so that an edit while rustc works isn't missed.
        let started = SystemTime::now();
        let done = command.output().map_err(|e| no_compiler("rustc", e))?;
        let said = String::from_utf8_lossy(&done.stderr);
        if !done.status.success() {
            return Err(mistakes(&said, game));
        }
        rebuilt = true;
        let read = std::fs::read_to_string(&needs).unwrap_or_default();
        let is_newer = |f: &String| std::fs::metadata(f).and_then(|m| m.modified()).map_or(true, |at| at >= started);
        if !read_files(&read).iter().any(is_newer) {
            if let Some(new) = sealed(&read) {
                let _ = std::fs::write(&seal, new);
            }
        }
    }
    let number = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file = out.join(format!("{module_name}-{number}.{extension}"));
    // A copy, not a link: rustc writes into the old file, which a game may be running.
    std::fs::copy(&built, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    // Older builds may still be mapped, but their names aren't needed. Keep the last few per module for crashes.
    let prefix = format!("{module_name}-");
    let mut old: Vec<PathBuf> = std::fs::read_dir(&out).into_iter().flatten().flatten().map(|e| e.path()).collect();
    old.retain(|p| {
        p.extension().is_some_and(|e| e == extension)
            && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| {
                n.strip_prefix(&prefix)
                    .and_then(|rest| rest.strip_suffix(&format!(".{extension}")))
                    .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
            })
    });
    old.sort();
    for path in old.iter().rev().skip(4) {
        let _ = std::fs::remove_file(path);
    }
    Ok((module_name.to_string(), whole(&file).map_err(|e| e.to_string())?, rebuilt))
}

/// Size and time of a file, which change when cargo builds it again.
fn stamp(file: &Path) -> String {
    let about = std::fs::metadata(file).ok();
    format!("{:?} {:?}", about.as_ref().map(|m| m.len()), about.and_then(|m| m.modified().ok()))
}

/// The files that rustc's list of needs names. Each stands on its own line too, as `FILE:`, with `\ ` for a space.
fn read_files(needs: &str) -> Vec<String> {
    let alone = needs.lines().filter_map(|l| l.strip_suffix(':')).filter(|l| !l.starts_with('#'));
    alone.map(|l| l.replace("\\ ", " ")).collect()
}

#[cfg(test)]
#[test]
fn code_is_built_again_only_after_a_change() {
    let game = std::env::temp_dir().join(format!("aero test code {}", std::process::id()));
    std::fs::create_dir_all(game.join("code")).unwrap();
    let write = |name: &str, text: &str| std::fs::write(game.join("code").join(name), text).unwrap();
    write("lib.rs", "mod part; pub fn all() -> usize { part::ONE + include_str!(\"words.txt\").len() }");
    write("part.rs", "pub const ONE: usize = 1;");
    write("words.txt", "one");
    // A moment, so that the files are older than the build.
    let wait = || std::thread::sleep(std::time::Duration::from_millis(30));
    let built = || std::fs::metadata(game.join(".aero/code/kept-play").join(format!("game.{DLL_EXTENSION}"))).unwrap().modified().unwrap();
    wait();
    let first = build(&game).unwrap();
    let time = built();
    let second = build(&game).unwrap();
    assert_ne!(first, second, "the loader needs another name");
    assert_eq!(time, built(), "nothing changed");
    for (name, text) in [("part.rs", "pub const ONE: usize = 2;"), ("words.txt", "two!")] {
        let time = built();
        write(name, text);
        wait();
        build(&game).unwrap();
        assert_ne!(time, built(), "{name} changed");
    }
    write("part.rs", "pub const ONE: usize = ;");
    assert!(build(&game).unwrap_err().contains("part.rs:1:24"));
    assert!(build(&game).is_err(), "a mistake stays one");
    write("part.rs", "pub const ONE: usize = 2;");
    build(&game).unwrap();
    std::fs::remove_dir_all(game).unwrap();
}

#[cfg(test)]
#[test]
fn multi_module_parallel_isolation_and_shared_schema() {
    let game = std::env::temp_dir().join(format!("aero-test-multimod-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&game);
    std::fs::create_dir_all(game.join("code/shared")).unwrap();
    std::fs::create_dir_all(game.join("code/combat")).unwrap();
    std::fs::create_dir_all(game.join("code/stage")).unwrap();
    let write = |rel: &str, text: &str| std::fs::write(game.join("code").join(rel), text).unwrap();
    let wait = || std::thread::sleep(std::time::Duration::from_millis(30));

    write("modules.txt", "# explicit order\nstage\ncombat\n");
    write(
        "shared/lib.rs",
        r#"use aero_script::*;
component! { pub struct SharedHp("shared_hp") { hp: f32 = 100.0; } }
pub const BASE_DMG: f32 = 10.0;
"#,
    );
    write(
        "combat/lib.rs",
        r#"use aero_script::*;
use shared::{SharedHp, BASE_DMG};
fn hit(g: &Game) { for (_, mut h) in g.each1::<SharedHp>() { h.hp -= BASE_DMG * g.dt(); } }
script! { components: [SharedHp], systems: [hit] }
"#,
    );
    write(
        "stage/lib.rs",
        r#"use aero_script::*;
use shared::SharedHp;
fn heal(g: &Game) { for (_, mut h) in g.each1::<SharedHp>() { h.hp += 1.0 * g.dt(); } }
script! { components: [SharedHp], systems: [heal] }
"#,
    );

    // 1. Deterministic order from modules.txt and parallel build_all.
    wait();
    let all = build_all(&game).unwrap();
    let names: Vec<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, vec!["stage", "combat"]);

    // 2. Fault isolation: breaking `stage` must NOT block building `combat`.
    write("stage/lib.rs", "this is not valid rust {{{");
    write(
        "combat/lib.rs",
        r#"use aero_script::*;
use shared::{SharedHp, BASE_DMG};
fn hit(g: &Game) { for (_, mut h) in g.each1::<SharedHp>() { h.hp -= (BASE_DMG + 5.0) * g.dt(); } }
script! { components: [SharedHp], systems: [hit] }
"#,
    );
    wait();
    let only_combat = build_selected(&game, &["combat"]).unwrap();
    assert!(!only_combat.shared_changed);
    assert_eq!(only_combat.modules.len(), 1);
    assert_eq!(only_combat.modules[0].0, "combat");

    // 3. Parallel compiles of `combat` and `stage` from two threads simultaneously.
    write(
        "stage/lib.rs",
        r#"use aero_script::*;
use shared::SharedHp;
fn heal(g: &Game) { for (_, mut h) in g.each1::<SharedHp>() { h.hp += 2.0 * g.dt(); } }
script! { components: [SharedHp], systems: [heal] }
"#,
    );
    wait();
    let (res_a, res_b) = std::thread::scope(|s| {
        let a = s.spawn(|| build_selected(&game, &["combat"]));
        let b = s.spawn(|| build_selected(&game, &["stage"]));
        (a.join().unwrap(), b.join().unwrap())
    });
    let (res_a, res_b) = (res_a.unwrap(), res_b.unwrap());
    assert!(res_a.modules[0].1.is_file());
    assert!(res_b.modules[0].1.is_file());

    // 4. Shared schema edit: even when asking only for `combat`, both modules rebuild together for atomic swap.
    write(
        "shared/lib.rs",
        r#"use aero_script::*;
component! { pub struct SharedHp("shared_hp") { hp: f32 = 100.0; shield: f32 = 25.0; } }
pub const BASE_DMG: f32 = 15.0;
"#,
    );
    wait();
    let after_shared = build_selected(&game, &["combat"]).unwrap();
    assert!(after_shared.shared_changed);
    let rebuilt_names: Vec<&str> = after_shared.modules.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(rebuilt_names, vec!["stage", "combat"]);

    std::fs::remove_dir_all(&game).unwrap();
}

/// `aero_script` as a library for rustc, and the folders of what it needs itself. Cargo finds out within a moment that it is
/// up to date. Where it puts things changes with its version, so only what it says itself counts.
fn library(is_windows: bool) -> Result<(PathBuf, Vec<PathBuf>), String> {
    let mut command = Command::new("cargo");
    command.current_dir(engine()).args(["build", "--offline", "--release", "-p", "aero-script", "--message-format=json"]);
    if is_windows {
        command.args(["--target", WINDOWS]);
    }
    let done = command.output().map_err(|e| no_compiler("cargo", e))?;
    if !done.status.success() {
        return Err(format!("the engine's own script crate fails:\n{}", String::from_utf8_lossy(&done.stderr)));
    }
    let (mut script, mut below) = (None, Vec::new());
    for line in String::from_utf8_lossy(&done.stdout).lines() {
        let Ok(said) = parse_json(line, 64) else { continue };
        for file in said.get("filenames").and_then(JsonValue::as_array).unwrap_or(&[]).iter().filter_map(JsonValue::as_str) {
            let file = PathBuf::from(file);
            let name = file.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
            let Some(folder) = file.parent().filter(|_| name.ends_with(".rlib")) else { continue };
            for folder in [folder.to_path_buf(), folder.join("deps")] {
                if folder.is_dir() && !below.contains(&folder) {
                    below.push(folder);
                }
            }
            if name.starts_with("libaero_script") {
                script = Some(file);
            }
        }
    }
    Ok((script.ok_or("cargo built no aero-script")?, below))
}

/// `code/lib.rs:12:9 expected f32, found i32 (mismatched types)`: all that is needed to mend it.
fn mistakes(said: &str, game: &Path) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut known: Vec<(String, usize)> = Vec::new();
    let mut count = 0;
    for line in said.lines() {
        let Ok(m) = parse_json(line, 64) else { continue };
        let text = |v: &JsonValue, key: &str| v.get(key).and_then(JsonValue::as_str).unwrap_or("").to_string();
        if text(&m, "level") != "error" || text(&m, "message").starts_with("aborting due to") {
            continue;
        }
        count += 1;
        if out.len() >= 12 {
            continue;
        }
        let message = text(&m, "message");
        let mut one = message.clone();
        if message.starts_with("linking with") {
            // Why is only in the linker's own words, behind its very long command.
            let words = m.get("children").and_then(JsonValue::as_array).unwrap_or(&[]).iter().map(|c| text(c, "message"));
            let last: Vec<String> = words.filter(|w| !w.contains("\"-o\"") && !w.contains("-Wl,")).flat_map(|w| w.lines().map(String::from).collect::<Vec<_>>()).collect();
            one += &last.iter().rev().take(6).rev().map(|l| format!("\n  {}", l.chars().take(300).collect::<String>())).collect::<String>();
        }
        let spans = m.get("spans").and_then(JsonValue::as_array).unwrap_or(&[]);
        if let Some(s) = spans.iter().find(|s| s.get("is_primary").and_then(JsonValue::as_bool) == Some(true)) {
            let number = |key: &str| s.get(key).and_then(JsonValue::as_f64).unwrap_or(0.0) as u32;
            let file = text(s, "file_name");
            let file = Path::new(&file).strip_prefix(game).map_or(file.clone(), slashes);
            let label = text(s, "label");
            // The same mistake in another place needs only the place.
            if let Some((_, i)) = known.iter().find(|k| k.0 == message) {
                out[*i] += &format!("\n  also {}:{}", number("line_start"), number("column_start"));
                count -= 1;
                continue;
            }
            known.push((message.clone(), out.len()));
            one = format!("{file}:{}:{} {message}", number("line_start"), number("column_start"));
            if !label.is_empty() && !message.contains(&label) && !label.contains("not found in") {
                one += &format!(": {label}");
            }
        }
        for child in m.get("children").and_then(JsonValue::as_array).unwrap_or(&[]) {
            if text(child, "level") == "help" {
                let hint = text(child, "message");
                let spans = child.get("spans").and_then(JsonValue::as_array).unwrap_or(&[]);
                let new = spans.first().map(|s| text(s, "suggested_replacement")).unwrap_or_default();
                one += &format!("\n  help: {}{}", hint.lines().next().unwrap_or(""), if new.is_empty() || hint.contains(new.trim()) { String::new() } else { format!(": {}", new.trim()) });
                break;
            }
        }
        out.push(one);
    }
    if out.is_empty() {
        return said.chars().take(2000).collect();
    }
    if count > out.len() {
        out.push(format!("and {} more", count - out.len()));
    }
    format!("the old code stays\n{}", out.join("\n"))
}

/// Whoever writes a game's code believes every word of CODE.md.
#[cfg(test)]
#[test]
fn everything_in_the_notes_about_code_is_there() {
    let notes = include_str!("../../../crates/aero-script/CODE.md");
    let source = include_str!("../../../crates/aero-script/src/game.rs");
    let own = source.split("impl<'a> Game<'a>").skip(1).flat_map(|part| part.split("\n}\n").next()).flat_map(str::lines);
    let names = own.filter_map(|l| l.strip_prefix("    pub fn ")).map(|l| l.split(['(', '<']).next().unwrap_or(""));
    // Those that the engine itself calls.
    for name in names.filter(|n| !n.is_empty() && !["new", "finish"].contains(n)) {
        assert!(notes.contains(&format!("{name}(")) || notes.contains(&format!("{name}::<")), "CODE.md doesn't tell of Game::{name}");
    }
    let game = std::env::temp_dir().join(format!("aero-test-notes-{}", std::process::id()));
    std::fs::create_dir_all(game.join("code")).unwrap();
    // The notes' own example, and all that they list, once each.
    let example: String = notes.lines().skip_while(|l| !l.starts_with("use ")).take_while(|l| !l.is_empty()).filter(|l| !l.starts_with("script!")).map(|l| format!("{l}\n")).collect();
    let rest = r#"
component! { pub struct Purse("purse") { coins: u32 = 0; } }
fn all(g: &Game) {
    for (_, _) in g.each1::<Coin>() {}
    for (_, _, _) in g.each2::<Coin, Place>() {}
    for (_, _, _, _) in g.each3::<Coin, Place, Purse>() {}
    for (_, _, _, _, _) in g.each4::<Coin, Place, Purse, Body>() {}
    for (_, _, _, _, _, _) in g.each5::<Coin, Place, Purse, Body, Walker>() {}
    for (_, _, _, _, _, _, mut c) in g.each6::<Coin, Place, Purse, Body, Walker, Controls>() { c.walk = Vec2::ZERO; }
    for (_, _) in g.pairs::<Coin, Place>() {}
    let Some(e) = g.find("name") else { return };
    let (_, _, _) = (g.get::<Coin>(e), g.one::<Coin>(), g.holder::<Coin>());
    let (_, _, _) = (g.has::<Coin>(e), g.count::<Coin>(), g.is_alive(e));
    let made: Entity = g.spawn("name").with(Place { position: Vec3::ZERO, ..Default::default() }).with(Coin::default()).id();
    g.add(e, Purse { coins: 1 });
    g.remove::<Purse>(e);
    g.despawn(made);
    let _ = (g.dt() + g.time() + sin(1.0) + cos(1.0), g.tick(), g.every(0.5), g.random(0.0, 1.0), g.chance(0.1));
    let words: Text = g.text("words");
    let said: String = g.read(words);
    g.log(&said);
    let _: (Option<Place>, Option<Place>) = (g.placed(e), g.joint(e, "hand_r"));
    if let Some(RayHit { entity, point, normal, distance, .. }) = g.ray(Vec3::ZERO, Vec3::Y, 5.0, e) {
        g.send("kind", entity, e, distance, point + normal);
    }
    for one in g.heard("hit").iter().chain(&g.events()) {
        let _ = (one.kind, one.source, one.target, one.value, one.at);
    }
    if let Some(c) = g.one::<Controls>() {
        let _ = (c.walk, c.look, c.holds(Controls::SPRINT), c.presses(Controls::JUMP | Controls::ATTACK | Controls::USE));
    }
}
script! { components: [Coin, Purse], systems: [turn, all] }
"#;
    std::fs::write(game.join("code/lib.rs"), example + rest).unwrap();
    let built = build(&game);
    std::fs::remove_dir_all(&game).unwrap();
    built.unwrap();
}

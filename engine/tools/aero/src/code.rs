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
    game.join("code/lib.rs").is_file()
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

/// For the running game: quick to build again after an edit.
pub fn build(game: &Path) -> Result<PathBuf, String> {
    build_for(game, For::Play)
}

/// For a finished game: slower to build, a little faster to run. For Windows, or for the system that this runs on.
pub fn build_to_ship(game: &Path, is_windows: bool) -> Result<PathBuf, String> {
    build_for(game, if is_windows { For::Windows } else { For::Ship })
}

/// Gives the new file. The loader remembers paths, so each build has its own name. rustc gets the same name every time,
/// because with another one it begins from nothing, whatever `-Cincremental` kept.
fn build_for(game: &Path, what: For) -> Result<PathBuf, String> {
    let is_windows = what == For::Windows;
    let extension = if is_windows { "dll" } else { DLL_EXTENSION };
    // Some linkers can't write to a path with the prefix that Windows gives.
    let game = &whole(game).map_err(|e| format!("{}: {e}", game.display()))?;
    let source = game.join("code/lib.rs");
    if !source.is_file() {
        return Err(format!("no code yet: write {}", source.display()));
    }
    let out = game.join(".aero/code");
    let name = match what {
        For::Play => "play",
        For::Ship => "ship",
        For::Windows => "windows",
    };
    let kept = out.join(format!("kept-{name}"));
    std::fs::create_dir_all(&kept).map_err(|e| e.to_string())?;
    // Two at once would write to the same file. The lock ends with this function, or with the program.
    let lock = std::fs::File::create(kept.join("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let (script, below) = library(is_windows)?;
    // From the engine's folder, whose `rust-toolchain.toml` says which compiler made `aero_script`.
    let mut command = Command::new("rustc");
    command.current_dir(engine());
    command.args(["--edition=2021", "--crate-type=cdylib", "--crate-name=game", "--error-format=json"]);
    command.args(["-Copt-level=2", "-Ctarget-cpu=x86-64-v3", "-Cpanic=abort", "-Cdebuginfo=0", "-Cstrip=debuginfo"]);
    // Many small parts: an edit builds only its own. `-Clto=off` would save 0.2 s more, but cost a big game 2 ms a picture.
    command.arg(if what == For::Play { "-Ccodegen-units=256" } else { "-Ccodegen-units=16" });
    command.args(["--cfg", "feature=\"module\"", "--check-cfg", "cfg(feature, values(any()))"]);
    if is_windows {
        command.args(["--target", WINDOWS]).arg(format!("-Clinker={WINDOWS_LINKER}"));
    }
    command.arg(format!("-Cincremental={}", kept.join("rustc").display()));
    command.arg("--extern").arg(format!("aero_script={}", script.display()));
    command.args(below.iter().map(|b| format!("-Ldependency={}", b.display())));
    let (built, needs, seal) = (kept.join(format!("game.{extension}")), kept.join("needs.d"), kept.join("seal"));
    command.arg(format!("--emit=link={},dep-info={}", built.display(), needs.display())).arg(&source);
    // The seal says what the last build was made from: this command, `aero_script` and every file that rustc read.
    let asked = format!("{command:?}\n{}", stamp(&script));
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
    if !is_same {
        let _ = std::fs::remove_file(&seal);
        // Taken before, so that an edit while rustc works isn't missed.
        let started = SystemTime::now();
        let done = command.output().map_err(|e| no_compiler("rustc", e))?;
        let said = String::from_utf8_lossy(&done.stderr);
        if !done.status.success() {
            return Err(mistakes(&said, game));
        }
        let read = std::fs::read_to_string(&needs).unwrap_or_default();
        let is_newer = |f: &String| std::fs::metadata(f).and_then(|m| m.modified()).map_or(true, |at| at >= started);
        if !read_files(&read).iter().any(is_newer) {
            if let Some(new) = sealed(&read) {
                let _ = std::fs::write(&seal, new);
            }
        }
    }
    let number = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    let file = out.join(format!("game-{number}.{extension}"));
    // A copy, not a link: rustc writes into the old file, which a game may be running.
    std::fs::copy(&built, &file).map_err(|e| format!("{}: {e}", file.display()))?;
    // Older builds may still be mapped, but their names aren't needed. The last few stay for crashes.
    let mut old: Vec<PathBuf> = std::fs::read_dir(&out).into_iter().flatten().flatten().map(|e| e.path()).collect();
    old.retain(|p| p.extension().is_some_and(|e| e == extension));
    old.sort();
    for path in old.iter().rev().skip(4) {
        let _ = std::fs::remove_file(path);
    }
    whole(&file).map_err(|e| e.to_string())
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

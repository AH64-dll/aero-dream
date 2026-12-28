//! Opens a game in the editor. The editor has a workspace of its own, since nothing else needs a GUI toolkit.
use crate::code;
use std::env::consts::EXE_SUFFIX;
use std::path::Path;
use std::process::Command;

pub fn open(game: &Path, more: &[String]) -> Result<(), String> {
    let game = code::whole(game).map_err(|e| format!("{}: {e}", game.display()))?;
    if !game.join("start.aero").is_file() {
        return Err(format!("{} has no start.aero", game.display()));
    }
    let engine = code::whole(code::engine()).map_err(|e| e.to_string())?;
    let own = std::env::current_exe().map_err(|e| e.to_string())?;
    if !own.with_file_name(format!("aero-run{EXE_SUFFIX}")).is_file() {
        return Err("no aero-run beside this. Build it: cargo build --release -p aero-run".into());
    }
    // An installed engine has it ready.
    let near = own.with_file_name(format!("aero-editor{EXE_SUFFIX}"));
    if near.is_file() {
        return run(&near, &game, more, &engine);
    }
    let target = engine.join("target/editor");
    let editor = target.join(format!("release/aero-editor{EXE_SUFFIX}"));
    if !editor.is_file() {
        eprintln!("building the editor, once. That takes a few minutes and 1 GB");
    }
    // It costs a moment if nothing has changed.
    let is_built = Command::new("cargo")
        .args(["build", "--release", "--quiet"])
        .current_dir(engine.join("editor"))
        .envs([("CARGO_TARGET_DIR", target.as_os_str()), ("CARGO_INCREMENTAL", "0".as_ref()), ("CARGO_PROFILE_RELEASE_DEBUG", "0".as_ref())])
        .status()
        .is_ok_and(|s| s.success());
    if !is_built {
        if !editor.is_file() {
            return Err("the editor couldn't be built, see above".into());
        }
        eprintln!("the editor couldn't be built, so this is the one from before");
    }
    run(&editor, &game, more, &engine)
}

fn run(editor: &Path, game: &Path, more: &[String], engine: &Path) -> Result<(), String> {
    let done = Command::new(editor).arg(game).args(more).current_dir(engine).status().map_err(|e| format!("{}: {e}", editor.display()))?;
    if done.success() { Ok(()) } else { Err(format!("the editor ended with {done}")) }
}

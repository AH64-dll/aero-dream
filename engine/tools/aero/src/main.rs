//! `aero`: builds and tests engine crates with both compilers, Rust and Rattle.
mod agent;
mod session;
mod review;
mod survey;
mod difference;
mod preflight;
mod code;
mod make;
mod mcp;
mod pages;
mod costs;
mod edit;
mod pictures;
mod plan;
mod rattle;
mod sdk;
mod shaders;
mod older;
mod open_games;
mod ship;

use std::process::{Command, ExitCode};

const HELP: &str = "\
aero new GAME               a small game in a new folder
aero play GAME              builds its code and plays it in a window. If agents have it open already, the window opens there
aero preview GAME [TICK] [WIDTHxHEIGHT]   render one PNG with the same shaders as the finished game
aero storage GAME [--quarantine]    inspect disk use and unused versioned meshes
aero compare REFERENCE RENDER NEW_FOLDER [--cuts=4.5,9]   video and frame comparisons
aero environment GAME [--init] [--apply] [--live-checks]    plan or publish procedural architecture, props and planting
aero preflight GAME -- COMMANDS    validate edits and capture options in an isolated session
aero benchmark GAME [--seconds=60] [--size=840x840] [--level=0-5] [--fallback]   measure offscreen real-time frame costs
aero survey GAME [--tick=N] [--rays=TOP,BOTTOM] X,Z ...   sample terrain or collision support as JSON
aero studio GAME [--fallback]  warm, isolated JSON-lines previews on stdin and stdout
aero shader-info GAME [--init]   resolved shaders, includes and base version, optionally initialize overrides
aero review GAME [VIEW ...] [--list] [--size=WxH] [--repeat=N] [--max-mae=N] [--max-peak=N] [--json]    named shots in one isolated player
aero mcp [GAME]             the tool for agents, on stdin and stdout
aero do GAME [player] [--who=NAME] -- COMMANDS   the same from a shell: open, code, screen at=door, shot, play forward 2s ..
aero watch GAME [NAME]      shows you a game that agents work on, or the screen of one of them. In its window F8 goes through all
aero list                   the games that are open on this computer
aero close GAME|all         ends one of them, or all
aero edit GAME              the editor: see, build and play it with the mouse, while agents work on the same game
aero ship GAME [FOLDER]     a finished game that players can start, without the tools
aero ship GAME FOLDER windows   on Linux: another one for Windows as well, in FOLDER-windows
aero live FOLDER NAME builder|player -- COMMANDS
aero check [CRATE..]        cargo tests, then the same tests compiled by Rattle (default: all)
aero rattle [CRATE..]       only the Rattle half of check
aero build BIN [--release]  a native Rattle executable, in .aero/bin
aero run BIN [--release] -- ARGS..
aero module CRATE           a hot-swappable shared object, in .aero/bin
aero pages FOLDER           writes COMMANDS.md and COMPONENTS.md from the engine's own help
aero pictures FOLDER [--keep]   compare its pictures with fixtures/pictures, or keep them there
aero shaders [--validate]   compile all stages with aero-shader, optionally run spirv-val
aero sdk                    copy the Rattle compiler and its library into .aero/sdk";

fn main() -> ExitCode {
    code::use_own_tools();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (own, rest) = match args.iter().position(|a| a == "--") {
        Some(i) => (args[..i].to_vec(), args[i + 1..].to_vec()),
        None => (args, Vec::new()),
    };
    match run(&own, &rest) {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String], rest: &[String]) -> Result<(), String> {
    let release = args.iter().any(|a| a == "--release");
    let names: Vec<&str> = args.iter().skip(1).map(String::as_str).filter(|a| !a.starts_with("--")).collect();
    let one = || names.first().copied().ok_or_else(|| HELP.to_string());
    match args.first().map(String::as_str) {
        Some("mcp") => {
            let game = names.first().map(code::whole).transpose().map_err(|e| e.to_string())?;
            let mut agent = agent::Agent { game, who: Some(agent::name(args)).filter(|n| n != "shell").unwrap_or_else(|| format!("agent-{}", std::process::id())), opened: None };
            mcp::serve(&mut agent)
        }
        Some("do") => {
            if let Some(odd) = args.iter().find(|a| a.starts_with("--") && !a.starts_with("--who=")) {
                return Err(format!("do has no {odd}. The graphics chip: open gpu=fast"));
            }
            let role = if names.get(1) == Some(&"player") { "player" } else { "builder" };
            // The -- before the commands is easily forgotten.
            let loose = names.get(if role == "player" { 2 } else { 1 }..).unwrap_or_default().join(" ");
            let text = if rest.is_empty() { loose } else { rest.join(" ") };
            if text.trim().is_empty() {
                return Err("write what to do, such as: aero do GAME -- 'ls hero; shot'. All commands: aero do GAME -- help".into());
            }
            let mut agent = agent::Agent { game: code::whole(one()?).ok(), who: agent::name(args), opened: None };
            println!("{}", agent.run(role, &text)?.text);
            Ok(())
        }
        Some("list") => {
            println!("{}", open_games::list());
            Ok(())
        }
        Some("close") => {
            let game = one()?;
            let which = if game == "all" { None } else { Some(code::whole(game).map_err(|e| format!("{game}: {e}"))?) };
            println!("{}", open_games::close(which.as_deref())?);
            Ok(())
        }
        // For `make`: waits for one thing in the background.
        Some("making") => {
            let [game, name] = names.as_slice() else { return Err(HELP.into()) };
            make::wait(code::whole(game).map_err(|e| e.to_string())?, name)
        }
        Some("new") => {
            let mut agent = agent::Agent { game: None, who: "shell".into(), opened: None };
            agent.run("builder", &format!("new {}", one()?))?;
            println!("{0} is a game now. Play it: aero play {0}\nstart.aero is its world, code/lib.rs its rules", one()?);
            Ok(())
        }
        Some("storage") => {
            let game = code::whole(one()?).map_err(|e|e.to_string())?;
            let python=std::env::var_os("AERO_PYTHON").unwrap_or_else(||if cfg!(windows){"python".into()}else{"python3".into()});
            let done=Command::new(python).args(["-I","-B"]).arg(code::engine().join("tools/aero/environment/storage.py")).arg(game).args(&args[2..]).status().map_err(|e|format!("storage needs Python: {e}"))?;
            if done.success(){Ok(())}else{Err("could not inspect this project".into())}
        }
        Some("compare") => {
            if args.len()<4{return Err(HELP.into())}
            let python=std::env::var_os("AERO_PYTHON").unwrap_or_else(||if cfg!(windows){"python".into()}else{"python3".into()});
            let done=Command::new(python).arg("-B").arg(code::engine().join("tools/aero/environment/compare.py")).args(&args[1..]).status().map_err(|e|format!("comparison requires Python, NumPy, OpenCV, ffmpeg and ffprobe: {e}"))?;
            if done.success(){Ok(())}else{Err("comparison failed or a cut missed the requested time. Check the report".into())}
        }
        Some("environment") => {
            let game = code::whole(one()?).map_err(|e|e.to_string())?;
            let words: Vec<&str> = args[2..].iter().map(String::as_str).collect();
            println!("{}",agent::environment(&game,&words)?);
            Ok(())
        }
        Some("preflight") => {
            let game = code::whole(one()?).map_err(|e|e.to_string())?;
            println!("{}",preflight::run(&game,&rest.join(" "))?);
            Ok(())
        }
        Some("benchmark") => {
            let game = code::whole(one()?).map_err(|e|e.to_string())?;
            println!("{}",session::benchmark(&game,&args[2..])?);
            Ok(())
        }
        Some("studio") => {
            let game = code::whole(one()?).map_err(|e| e.to_string())?;
            let words: Vec<&str> = args[2..].iter().map(String::as_str).collect();
            review::studio(&game,&words)
        }
        Some("shader-info") => {
            let game = code::whole(one()?).map_err(|e| e.to_string())?;
            println!("{}", code::shader_info(&game, args.iter().any(|w|w=="--init"))?);
            Ok(())
        }
        Some("survey") => {
            let game = code::whole(one()?).map_err(|e| e.to_string())?;
            let words: Vec<&str> = args[2..].iter().map(String::as_str).collect();
            println!("{}", survey::run(&game, &words)?);
            Ok(())
        }
        Some("review") => {
            let folder = args.get(1).ok_or(HELP)?;
            let game = code::whole(folder).map_err(|e| format!("{folder}: {e}"))?;
            let words: Vec<&str> = args[2..].iter().map(String::as_str).collect();
            println!("{}", review::run(&game, &words)?);
            Ok(())
        }
        Some("preview") => {
            let folder = args.get(1).ok_or(HELP)?;
            let game = code::whole(folder).map_err(|e| format!("{folder}: {e}"))?;
            let agent = agent::Agent { game: Some(game), who: "preview".into(), opened: None };
            let words: Vec<&str> = args[2..].iter().map(String::as_str).collect();
            println!("{}", agent.preview(&words)?);
            Ok(())
        }
        Some("play") => {
            let game = code::whole(one()?).map_err(|e| format!("{}: {e}", names[0]))?;
            let mut agent = agent::Agent { game: Some(game), who: "shell".into(), opened: None };
            println!("{}", agent.run("builder", "open window")?.text);
            Ok(())
        }
        Some("watch") => {
            let game = code::whole(one()?).map_err(|e| format!("{}: {e}", names[0]))?;
            println!("{}", open_games::watch(&game, names.get(1).copied())?);
            Ok(())
        }
        Some("pages") => pages::write(std::path::Path::new(one()?)),
        Some("live") => {
            let [folder, who, role] = names.as_slice() else { return Err(HELP.into()) };
            let path = std::path::Path::new(folder).join(".aero/live");
            let answer = aero_live::ask(&path.to_string_lossy(), who, role, &rest.join(" "))?;
            if answer.lines().any(|line| line.starts_with("ERROR ")) {
                return Err(answer);
            }
            println!("{answer}");
            Ok(())
        }
        Some("pictures") => {
            let kept = code::engine().join("fixtures/pictures");
            println!("{}", pictures::compare(std::path::Path::new(one()?), &kept, args.iter().any(|a| a == "--keep"))?);
            Ok(())
        }
        Some("edit") => edit::open(std::path::Path::new(one()?), rest),
        Some("ship") => {
            let (game, to) = (std::path::Path::new(one()?), names.get(1).copied());
            println!("{}", ship::ship(game, to)?);
            if names.get(2).is_some_and(|n| *n == "windows") {
                println!("{}", ship::ship_windows(game, to)?);
            }
            Ok(())
        }
        Some("rattle" | "build" | "module" | "run" | "sdk") if cfg!(windows) => {
            Err("Rattle, the second compiler, works on Linux only. Here cargo builds everything".into())
        }
        Some("sdk") => sdk::copy(),
        Some("shaders") => shaders::build(args.iter().any(|a| a == "--validate")),
        // Rattle makes programs for Linux only.
        Some("check") if cfg!(windows) => tidy(|| cargo_tests(&names)),
        Some("check") => tidy(|| {
            cargo_tests(&names)?;
            rattle::test(&plan::Plan::read()?, &names)
        }),
        Some("rattle") => tidy(|| rattle::test(&plan::Plan::read()?, &names)),
        Some("build") => rattle::binary(&plan::Plan::read()?, one()?, release).map(|p| println!("{}", p.display())),
        Some("module") => rattle::module(&plan::Plan::read()?, one()?).map(|p| println!("{}", p.display())),
        Some("run") => {
            let exe = rattle::binary(&plan::Plan::read()?, one()?, release)?;
            let status = Command::new(&exe).args(rest).status().map_err(|e| e.to_string())?;
            if status.success() { Ok(()) } else { Err(format!("{} ended with {status}", exe.display())) }
        }
        _ => Err(HELP.to_string()),
    }
}

/// Tests put files into a folder that goes away afterwards.
fn tidy(work: impl FnOnce() -> Result<(), String>) -> Result<(), String> {
    let folder = std::env::temp_dir().join(format!("aero-tests-{}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
    // Nothing else runs in this program yet.
    for name in ["TMPDIR", "TEMP", "TMP"] {
        unsafe { std::env::set_var(name, &folder) };
    }
    let done = work();
    let _ = std::fs::remove_dir_all(&folder);
    done
}

fn cargo_tests(names: &[&str]) -> Result<(), String> {
    let mut command = Command::new("cargo");
    command.args(["test", "-q"]);
    if names.is_empty() {
        command.arg("--workspace");
    }
    for name in names {
        command.args(["-p", name]);
    }
    let out = command.output().map_err(|e| e.to_string())?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if !out.status.success() {
        return Err(format!("{text}\nFAILED with Rust"));
    }
    let passed: usize = text
        .lines()
        .filter_map(|l| l.strip_prefix("test result: ok. ")?.split(' ').next()?.parse::<usize>().ok())
        .sum();
    println!("rust    {passed} passed");
    Ok(())
}

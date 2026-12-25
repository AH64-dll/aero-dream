//! What agents can do with a game: everything that the running game understands, and a few things around it.
use crate::code;
use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Agent {
    /// The game that commands go to.
    pub game: Option<PathBuf>,
    pub who: String,
}

pub struct Answer {
    pub text: String,
    pub pictures: Vec<PathBuf>,
}

/// Verbs that need no running game, with their help.
const OWN: [(&str, &str); 5] = [
    ("open", "open [FOLDER] [window] - starts the game, builds its code first. Without window nobody sees it but you"),
    ("new", "new FOLDER - a small game to begin with"),
    ("code", "code - builds FOLDER/code/lib.rs and swaps it into the running game"),
    ("import", "import FILE [NAME] - copies a file into the game's folder. Files that change there are loaded again"),
    ("close", "close - ends the game"),
];

const FIRST_WORLD: &str = "\
add floor place scale=60,1,60 model shape=plane
add wall place position=0,1,-6 scale=8,2,0.4 model shape=box body kind=0
add crate place position=2,3,-3 model shape=box body
add player place position=0,1.7,4 camera controls
";

const FIRST_CODE: &str = "\
use aero_script::*;

component! {
    /// Walks and looks around with the player's controls.
    pub struct Visitor(\"visitor\") {
        /// Metres per second.
        speed: f32 = 4.0, 0.0..=50.0;
        turned: Vec2 = Vec2::ZERO;
    }
}

fn visit(g: &Game) {
    for (_, mut visitor, controls, mut place) in g.each3::<Visitor, Controls, Place>() {
        visitor.turned += controls.look;
        place.rotation = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x) * Quat::from_axis_angle(Vec3::X, visitor.turned.y);
        let way = Quat::from_axis_angle(Vec3::Y, -visitor.turned.x) * Vec3::new(controls.walk.x, 0.0, -controls.walk.y);
        place.position += way * visitor.speed * g.dt();
    }
}

script! { components: [Visitor], systems: [visit] }
";

impl Agent {
    pub fn run(&mut self, role: &str, commands: &str) -> Result<Answer, String> {
        let mut said: Vec<String> = Vec::new();
        let mut pictures = Vec::new();
        let mut left = commands.trim();
        while !left.is_empty() {
            let end = left.find([';', '\n']).unwrap_or(left.len());
            let (first, rest) = (left[..end].trim(), left[end..].trim_start_matches([';', '\n']).trim_start());
            let words: Vec<&str> = first.split_whitespace().collect();
            let own = words.first().filter(|w| OWN.iter().any(|o| o.0 == **w));
            let done = match own {
                Some(_) if role == "player" => Err("a player only plays".to_string()),
                Some(verb) => self.own(verb, &words[1..]).map(|text| (text, rest)),
                // The game reads everything up to the next of our own verbs.
                None => {
                    let here = left;
                    let (mine, later) = split_before_own(here);
                    self.send(role, mine).map(|text| (text, later))
                }
            };
            match done {
                Ok((text, rest)) => {
                    said.push(text);
                    left = rest;
                }
                Err(why) => {
                    said.push(if why.contains("ERROR ") { why } else { format!("ERROR {why}") });
                    if !matches!(rest, "") && own.is_some() {
                        said.push("the rest was not run".into());
                    }
                    return Err(said.join("\n"));
                }
            }
        }
        if commands.trim() == "help" && role != "player" {
            said.extend(OWN.iter().map(|o| o.1.to_string()));
        }
        let text = said.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
        for line in text.lines() {
            let path = line.split(".png").next().map(|p| format!("{p}.png")).filter(|p| line.contains(".png ") && p.contains("/.aero/shot-"));
            pictures.extend(path.map(PathBuf::from).filter(|p| p.is_file()));
        }
        Ok(Answer { text, pictures })
    }

    fn folder(&self) -> Result<&Path, String> {
        self.game.as_deref().ok_or("which game? open FOLDER".into())
    }

    fn send(&self, role: &str, commands: &str) -> Result<String, String> {
        let live = self.folder()?.join(".aero/live");
        let output = || std::fs::read_to_string(self.folder().unwrap_or(Path::new("")).join(".aero/output")).unwrap_or_default();
        let before = output().len();
        let said = match aero_live::ask(&live.to_string_lossy(), &self.who, role, commands) {
            Ok(said) => said,
            Err(why) if why.starts_with("no game is running") => return Err("the game isn't running. Use: open".into()),
            Err(why) if !why.contains("ended before") => return Err(why),
            // It crashed. Its last words say more than that it is gone.
            Err(_) => {
                let started = Instant::now();
                let ask = || aero_live::ask(&live.to_string_lossy(), &self.who, "builder", "pace");
                while ask().is_err() && started.elapsed() < Duration::from_secs(5) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Err(format!("the game crashed:\n{}", last_words(output().get(before..).unwrap_or(""))));
            }
        };
        const ELSEWHERE: &str = " The message is in the program's output.";
        if said.contains(ELSEWHERE) {
            return Err(format!("{}\n{}", said.replace(ELSEWHERE, ""), last_words(output().get(before..).unwrap_or(""))));
        }
        if said.lines().any(|line| line.starts_with("ERROR ")) { Err(said) } else { Ok(said) }
    }

    fn is_running(&self) -> bool {
        self.send("builder", "pace").is_ok()
    }

    fn own(&mut self, verb: &str, words: &[&str]) -> Result<String, String> {
        match verb {
            "open" => {
                let window = words.contains(&"window");
                let folder = words.iter().filter(|w| **w != "window").copied().collect::<Vec<_>>().join(" ");
                if !folder.is_empty() {
                    self.game = Some(code::whole(&folder).map_err(|e| format!("{folder}: {e}"))?);
                }
                self.open(window)
            }
            "new" => {
                let folder = words.join(" ");
                let path = Path::new(&folder);
                if folder.is_empty() || path.join("start.aero").exists() || path.join("code").exists() {
                    return Err("write: new FOLDER, where no game is yet".into());
                }
                let failed = |e: std::io::Error| format!("{folder}: {e}");
                std::fs::create_dir_all(path.join("code")).map_err(failed)?;
                std::fs::write(path.join("start.aero"), FIRST_WORLD.replace("camera controls", "camera controls visitor")).map_err(failed)?;
                std::fs::write(path.join("code/lib.rs"), FIRST_CODE).map_err(failed)?;
                self.game = Some(code::whole(path).map_err(failed)?);
                Ok(format!("{folder}: start.aero builds the first world, code/lib.rs is the game's Rust. Now: open"))
            }
            "code" => {
                let game = self.folder()?;
                let started = Instant::now();
                let file = code::build(game)?;
                let built = started.elapsed().as_millis();
                if !self.is_running() {
                    return Ok(format!("builds in {built} ms. The game isn't running"));
                }
                let said = self.send("builder", &format!("module game \"{}\"", code::slashes(&file)))?;
                Ok(format!("built in {built} ms. {said}"))
            }
            "import" => {
                let game = self.folder()?;
                let from = Path::new(words.first().ok_or("write: import FILE [NAME]")?);
                let name = match words.get(1) {
                    Some(name) => name.to_string(),
                    None => from.file_name().ok_or("that isn't a file")?.to_string_lossy().to_string(),
                };
                if !is_inside(&name) {
                    return Err(format!("'{name}' is outside of the game"));
                }
                let to = game.join(&name);
                if let Some(above) = to.parent() {
                    std::fs::create_dir_all(above).map_err(|e| e.to_string())?;
                }
                // Written beside it first, so that the game never reads half a file.
                let part = to.with_extension("part");
                let bytes = std::fs::copy(from, &part).map_err(|e| format!("{}: {e}", from.display()))?;
                std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
                Ok(format!("{name}, {} KB", bytes.div_ceil(1024)))
            }
            _ => self.send("builder", "quit"),
        }
    }

    fn open(&self, window: bool) -> Result<String, String> {
        let game = self.folder()?;
        if self.is_running() {
            return Ok("it runs already".into());
        }
        let mut notes = String::new();
        let own = std::env::current_exe().map_err(|e| e.to_string())?;
        let program = own.with_file_name(format!("aero-run{EXE_SUFFIX}"));
        if !program.is_file() {
            return Err(format!("no {}. Build it: cargo build --release -p aero-run", program.display()));
        }
        std::fs::create_dir_all(game.join(".aero")).map_err(|e| e.to_string())?;
        let mut command = Command::new(program);
        command.arg(game).arg("--shaders").arg(code::engine().join("shaders"));
        if !window {
            command.arg("--hidden");
        }
        if let Ok(gpu) = std::env::var("AERO_GPU") {
            command.args(["--gpu", &gpu]);
        }
        if code::exists(game) {
            let started = Instant::now();
            command.arg("--module").arg(format!("game={}", code::build(game)?.display()));
            notes = format!(", code built in {} ms", started.elapsed().as_millis());
        }
        let log = game.join(".aero/output");
        let output = std::fs::File::create(&log).map_err(|e| e.to_string())?;
        let errors = output.try_clone().map_err(|e| e.to_string())?;
        go_on_alone(&mut command);
        let mut child = command.stdin(Stdio::null()).stdout(output).stderr(errors).spawn().map_err(|e| e.to_string())?;
        let started = Instant::now();
        while !self.is_running() {
            let ended = child.try_wait().map_err(|e| e.to_string())?.is_some();
            if ended || started.elapsed() > Duration::from_secs(30) {
                let said = std::fs::read_to_string(&log).unwrap_or_default();
                return Err(format!("it didn't start: {}", said.trim().chars().take(1500).collect::<String>()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Ok(format!("running after {} ms{notes}", started.elapsed().as_millis()))
    }
}

/// A file name that stays in the game's folder, on every system.
fn is_inside(name: &str) -> bool {
    let is_whole = name.starts_with(['/', '\\']) || name.contains(':');
    !is_whole && !name.split(['/', '\\']).any(|p| p == ".." || p.eq_ignore_ascii_case(".aero"))
}

/// Its own group, so that the game goes on when the agent's program ends.
#[cfg(unix)]
fn go_on_alone(command: &mut Command) {
    std::os::unix::process::CommandExt::process_group(command, 0);
}

/// No console window, no Ctrl+C from ours. The game would also inherit our output, and whoever reads that would
/// wait for the game's end instead of ours.
#[cfg(windows)]
fn go_on_alone(command: &mut Command) {
    const NEW_GROUP: u32 = 0x200;
    const NO_WINDOW: u32 = 0x0800_0000;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(which: u32) -> *mut std::ffi::c_void;
        fn SetHandleInformation(handle: *mut std::ffi::c_void, mask: u32, flags: u32) -> i32;
    }
    const INHERIT: u32 = 1;
    // Input, output and errors.
    for which in [-10i32, -11, -12] {
        unsafe { SetHandleInformation(GetStdHandle(which as u32), INHERIT, 0) };
    }
    std::os::windows::process::CommandExt::creation_flags(command, NEW_GROUP | NO_WINDOW);
}

/// Where and why a program panicked, without what is the same each time.
fn last_words(output: &str) -> String {
    let mut out = Vec::new();
    for line in output.lines().filter(|l| !l.trim().is_empty() && !l.starts_with("note: run with")) {
        let place = line.split_once(" panicked at ").map(|(_, at)| at);
        out.push(match place {
            Some(at) => {
                let at = if cfg!(windows) || at.contains(":\\") { at.replace('\\', "/") } else { at.to_string() };
                at.rsplit_once("/code/").map_or(at.clone(), |(_, at)| format!("code/{at}"))
            }
            None => line.to_string(),
        });
    }
    out.truncate(8);
    out.join("\n")
}

/// The game's commands, and what follows them from the first own verb on. Braces and quotes stay whole.
fn split_before_own(text: &str) -> (&str, &str) {
    let (mut depth, mut quoted, mut start) = (0, false, true);
    for (i, c) in text.char_indices() {
        if start && !c.is_whitespace() {
            let word = text[i..].split(|c: char| c.is_whitespace() || c == ';').next().unwrap_or("");
            if depth == 0 && !quoted && i > 0 && OWN.iter().any(|o| o.0 == word) {
                return (&text[..i], &text[i..]);
            }
            start = false;
        }
        match c {
            '"' => quoted = !quoted,
            '{' if !quoted => depth += 1,
            '}' if !quoted => depth -= 1,
            ';' | '\n' if !quoted => start = true,
            _ => {}
        }
    }
    (text, "")
}

#[cfg(test)]
mod tests {
    use super::{is_inside, last_words, split_before_own};

    #[test]
    fn imports_stay_in_the_game() {
        for good in ["a.png", "art/a.png", "a..b.png", "art\\a.png"] {
            assert!(is_inside(good), "{good}");
        }
        for bad in ["/a", "\\a", "../a", "art/../../a", "art\\..\\a", "C:/a", "C:a", ".aero/live", "a.png:hidden", ".AERO/live"] {
            assert!(!is_inside(bad), "{bad}");
        }
    }

    #[test]
    fn last_words_name_the_place_on_every_system() {
        let said = |at: &str| last_words(&format!("\nthread 'main' panicked at {at}:3:5:\nno luck\nnote: run with x\n"));
        assert_eq!(said("/home/me/game/code/lib.rs"), "code/lib.rs:3:5:\nno luck");
        assert_eq!(said(r"C:\me\game\code\lib.rs"), "code/lib.rs:3:5:\nno luck");
    }

    #[test]
    fn own_verbs_are_cut_out() {
        assert_eq!(split_before_own("set a.b.c=1; code; ls"), ("set a.b.c=1; ", "code; ls"));
        assert_eq!(split_before_own("try 2s { set a.b=1; code }; ls").1, "");
        assert_eq!(split_before_own("set l.label.text=\"x; code\"").1, "");
        assert_eq!(split_before_own("ls code").1, "");
    }
}

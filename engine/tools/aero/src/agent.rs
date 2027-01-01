//! What agents can do with a game: everything that the running game understands, and a few things around it.
use crate::code;
use std::io::Write;
use std::env::consts::EXE_SUFFIX;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub struct Agent {
    /// The game that commands go to.
    pub game: Option<PathBuf>,
    pub who: String,
    /// How long opening the game took, in ms, if these commands did so.
    pub opened: Option<u128>,
}

pub struct Answer {
    pub text: String,
    pub pictures: Vec<PathBuf>,
}

/// Verbs that need no running game, with their help.
const OWN: [(&str, &str); 11] = [
    ("make", crate::make::HELP),
    ("environment", "environment [--init] [--apply] [--live-checks] - plan procedural models from environment.json. --init adds example recipes and --apply publishes them. Requires Python 3.9+"),
    ("survey", "survey [--tick=N] [--rays=TOP,BOTTOM] X,Z ... | --points=FILE | --sizes=FILE - JSON heights and slopes in an isolated player. Default terrain, rays for collision bodies"),
    ("review", "review [VIEW ...] [--list] [--size=WxH] [--repeat=N] [--max-mae=N] [--max-peak=N] [--set=entity.component.field=value] [--part=sun,lamps] [--explain=X,Y] [--json] [--fallback] - validates views.json and renders named shots in an isolated player. Edits are in memory"),
    ("preview", "preview [TICK] [WIDTHxHEIGHT] - builds the game, takes a picture using the shipped shader selection and exits. Defaults to tick 1, 720x720. For an open game use shot"),
    ("open", "open [FOLDER] [own] [window] [gpu=fast|integrated] - starts the game, builds its code first. Nobody sees it: each agent looks through a screen of its own, see help screen. own: a copy only for you, in which you may step, restart and break things; your commands go there until close. window: the person wants to see it, also if it runs already"),
    ("new", "new FOLDER - a small game to begin with"),
    ("code", "code [NAME ...] - builds FOLDER/code/lib.rs (or code/NAME/lib.rs modules) and swaps them into the running game. help code: how to write it"),
    ("import", "import FILE [NAME] [high=1.2 | long=4.8] [turn=180] [bones=bird|fish|sitter] - copies a file into the game's folder. high, long: a .glb gets that size in metres and stands on its place. turn: degrees, so that it looks along -z. bones: gives an animal without any a skeleton and animations; it has to look along -z (bird: flap, glide; fish: swim, dart; sitter: idle, look, eat). Tells its size and animations. Files that change there are loaded again"),
    ("ship", "ship [FOLDER] - makes the finished game: a program with everything it needs. Tries it, too"),
    ("close", "close - ends your own copy if you have one, and otherwise the game, unless others work in it. Nobody needs to: a game without a window rests by itself"),
];

/// What an agent may be called.
pub fn is_name(who: &str) -> bool {
    !who.is_empty() && who.len() <= 32 && who.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The name of whoever works from this shell: `--who=NAME`, or AERO_WHO for all that it starts.
pub fn name(args: &[String]) -> String {
    let said = args.iter().find_map(|a| a.strip_prefix("--who=").map(String::from)).or_else(|| std::env::var("AERO_WHO").ok());
    said.filter(|w| is_name(w)).unwrap_or_else(|| "shell".into())
}

/// What somebody has to know of a model they brought.
fn about(what: &aero_model::Inside, has_size: bool) -> String {
    let s = what.size;
    let mut said = format!(", {:.2} x {:.2} x {:.2} m, {} triangles", s.x, s.y, s.z, what.triangles);
    if what.joints > 0 {
        said += &format!(", {} bones", what.joints);
    }
    if !what.clips.is_empty() {
        said += &format!(", animator clip={}", what.clips.join("|"));
    }
    if !has_size && what.under.abs() > 0.05 * s.y {
        said += &format!(". Its lowest point is {:.2} m under its place: import it with high= or long= to give it a real size and put it on its feet", what.under);
    }
    said
}

/// A file that says that an agent works in a copy of its own.
const OWN_COPY: &str = "open";

/// A world that takes longer than this to build never will.
const LONGEST: Duration = Duration::from_secs(180);

/// For whoever opens a game, looks once and ends it, as most of the time then goes into opening.
fn left_open(ms: u128) -> String {
    format!("Opening took {:.1} s. Leave the game open: values, start.aero, models and code all change in it while it runs (skill aero-live)", ms as f32 / 1000.0)
}

/// Which start.aero a running game shows, so that one saved by a script or an editor doesn't go unseen.
struct Shown {
    note: PathBuf,
    now: String,
}

impl Shown {
    fn of(game: &Path, state: &Path) -> Option<Shown> {
        let saved = std::fs::metadata(game.join("start.aero")).and_then(|m| m.modified()).ok()?;
        let now = saved.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos().to_string();
        Some(Shown { note: state.join("shown"), now })
    }

    /// If this can't be written, only a hint is lost.
    fn is_shown(&self) {
        let _ = std::fs::write(&self.note, &self.now);
    }

    /// Whether it was saved since the game read it. Says so once for each time.
    fn is_news(&self) -> bool {
        let is_news = std::fs::read_to_string(&self.note).is_ok_and(|old| old != self.now);
        if is_news {
            self.is_shown();
        }
        is_news
    }
}

/// How to write a script. Asked for with `help code`.
const CODE: &str = include_str!("../../../crates/aero-script/CODE.md");

const FIRST_WORLD: &str = "\
add prefs graphics lasting
add floor place position=0,-0.5,0 scale=60,1,60 model shape=box material=concrete body kind=still
add wall place position=0,1,-6 scale=8,2,0.4 model shape=box material=brick body kind=still
add crate place position=2,3,-3 model shape=box material=wood body
add coin place position=-2,1,-3 scale=0.4 model shape=sphere tint=gold coin
add score place position=0.07,0.04,0 label text=\"0 coins\" screen=1
add player place position=0,1,4 walker controls mover purse
add eye place parent=player position=0,0.7,0 camera
";

/// What an agent finds that opens only the game's folder.
const FOR_AGENTS: &str = "\
# A game made with Aero

Open it once with `aero do . --who=NAME -- open` and leave it open. It has no window, and needs none: agents look with
`shot` and `look`. The window is for the person, who opens one with `aero play .` at any time. Everything changes while
it runs:

- A value: `aero do . -- \"set crate.place.position.y=2; shot 512\"`, then `keep` writes it into start.aero.
- start.aero saved by a script or by hand: `restart`
- code/lib.rs: `code`
- Models, pictures, game.ui, group files: saving them is enough.

`close` and `open` again only for a new version of the engine. `aero do . -- help` lists all commands.

Several agents work in this one game, which is much lighter than a game for each:

- Each says who it is: --who=NAME, or AERO_WHO. `claim THING` keeps the others off it.
- Each has a screen of its own: `screen at=crate`, `screen behind=player`, then `shot`. Nobody else sees or notices it.
- `step`, `restart` and `play` change time for everybody. Who needs that, or tests something: `open own` makes a copy
  only for you, `close` ends it.
- The person looks over your shoulder, if they like, with `aero watch . NAME`.

The engine's skills aero-game, aero-live, aero-likeness and aero-team say more.
";

const FIRST_CODE: &str = "\
use aero_script::*;

component! {
    /// Whoever plays takes it by going there.
    pub struct Coin(\"coin\") {
        worth: u32 = 1, 0.0..=1000.0;
        /// Metres.
        reach: f32 = 1.2, 0.1..=10.0;
    }
    /// How many coins somebody has.
    pub struct Purse(\"purse\") {
        coins: u32 = 0;
    }
}

fn take_coins(g: &Game) {
    let Some(player) = g.find(\"player\") else { return };
    let (Some(at), Some(mut purse)) = (g.get::<Place>(player), g.get::<Purse>(player)) else { return };
    for (e, coin, place) in g.each2::<Coin, Place>() {
        if (place.position - at.position).length() < coin.reach {
            purse.coins += coin.worth;
            g.send(\"coin\", e, player, coin.worth as f32, place.position);
            g.despawn(e);
        }
    }
    if let Some(mut label) = g.find(\"score\").and_then(|e| g.get::<Label>(e)) {
        label.text = g.text(&format!(\"{} coins\", purse.coins));
    }
}

script! { components: [Coin, Purse], systems: [take_coins] }
";

impl Agent {
    /// Runs commands, and counts what they cost if the game's folder has a file `.aero/tally`.
    pub fn run(&mut self, role: &str, commands: &str) -> Result<Answer, String> {
        let started = Instant::now();
        let batch = if role == "builder" { crate::session::scoped(commands) } else { None };
        let done = if let Some((gpu, body)) = batch {
            // Whoever has it open wants to keep it. Somebody may open it while this waits.
            let own = if self.is_running() { None } else {
                match crate::session::Session::start(self.folder()?, gpu.as_deref(), false, false) {
                    Err(why) if why.starts_with(crate::session::RUNS) => None,
                    other => Some(other?),
                }
            };
            match own {
                Some(s) => {
                    let answer = self.run_all(role, &body).map(|mut reply| {
                        reply.text = format!("running after {} ms\n{}\nbye. {}", s.start_ms, reply.text, left_open(s.start_ms));
                        reply
                    });
                    s.finish(answer)
                }
                None => self.run_all(role, &body).map(|mut reply| {
                    reply.text = format!("this used the game that is open already, as it stands now\n{}\nit stays open. To end it: close, in a call of its own", reply.text);
                    reply
                }),
            }
        } else {
            self.run_all(role, &aero_live::quotes(commands))
        };
        let file = self.game.as_ref().map(|g| g.join(".aero/tally")).filter(|f| f.is_file());
        if let Some(mut file) = file.and_then(|f| std::fs::OpenOptions::new().append(true).open(f).ok()) {
            let got = done.as_ref().map_or_else(|why| why.len(), |a| a.text.len());
            let (sent, bad, ms) = (commands.len(), done.is_err() as u32, started.elapsed().as_millis());
            let _ = writeln!(file, "{{\"sent\":{sent},\"got\":{got},\"bad\":{bad},\"ms\":{ms}}}");
        }
        done
    }

    fn run_all(&mut self, role: &str, commands: &str) -> Result<Answer, String> {
        let mut said: Vec<String> = Vec::new();
        let mut pictures = Vec::new();
        let mut left = commands.trim();
        // The game can't know what is done around it.
        let mut knows_all = role == "player";
        while !left.is_empty() {
            let end = left.find([';', '\n']).unwrap_or(left.len());
            let (first, rest) = (left[..end].trim(), left[end..].trim_start_matches([';', '\n']).trim_start());
            let words: Vec<&str> = first.split_whitespace().collect();
            let hidden = |o: &&(&str, &str)| !knows_all && (words == ["help"] || words.first() == Some(&"find") && words[1..].iter().any(|w| o.0 == *w));
            let more: Vec<String> = OWN.iter().filter(hidden).map(|o| o.1.to_string()).collect();
            let own = words.first().filter(|w| OWN.iter().any(|o| o.0 == **w));
            let asks = (words.first() == Some(&"help") && role != "player").then(|| words.get(1).and_then(|w| OWN.iter().find(|o| o.0 == *w))).flatten();
            let done = match own {
                _ if asks.is_some_and(|o| o.0 == "code") => Ok((CODE.trim_end().to_string(), rest)),
                _ if asks.is_some() => Ok((asks.map(|o| o.1.to_string()).unwrap_or_default(), rest)),
                Some(_) if role == "player" => Err("a player only plays".to_string()),
                Some(verb) => self.own(verb, &words[1..]).map(|text| (text, rest)),
                None if words.first() == Some(&"find") && !more.is_empty() => {
                    Ok((self.send(role, first).unwrap_or_default(), rest))
                }
                // The game reads everything up to the next of our own verbs.
                None => {
                    let here = left;
                    let (mine, later) = split_before_own(here);
                    self.send(role, mine).map(|text| (self.with_news(role, mine, text), later))
                }
            };
            match done {
                Ok((text, rest)) => {
                    said.push(text);
                    knows_all |= !more.is_empty();
                    said.extend(more);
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
        let text = said.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
        for line in text.lines() {
            let path = line.split(".png").next().map(|p| format!("{p}.png")).filter(|p| line.contains(".png ") && ["/.aero/shot-", "/.aero/reviews/", "/.aero/own/"].iter().any(|f| p.contains(f)));
            pictures.extend(path.map(PathBuf::from).filter(|p| p.is_file()));
        }
        Ok(Answer { text, pictures })
    }

    fn folder(&self) -> Result<&Path, String> {
        let game = self.game.as_deref().ok_or("which game? open FOLDER")?;
        match game.is_dir() {
            true => Ok(game),
            false => Err(format!("no game in {}. `new` makes one there", game.display())),
        }
    }

    /// Where a copy of the game would be that only this agent uses.
    fn own_state(&self) -> Result<PathBuf, String> {
        Ok(self.folder()?.join(".aero/own").join(&self.who))
    }

    /// Since `open own`, and until `close`.
    fn has_own(&self) -> bool {
        self.own_state().is_ok_and(|own| own.join(OWN_COPY).is_file())
    }

    /// Where the game keeps its socket and words that this agent's commands go to. Nobody lands in the game that all share
    /// only because their own copy has crashed.
    fn state(&self) -> Result<PathBuf, String> {
        if self.has_own() { self.own_state() } else { Ok(self.folder()?.join(".aero")) }
    }

    fn not_running(&self) -> String {
        if !self.has_own() {
            return "the game isn't running. Use: open".into();
        }
        let output = self.state().ok().and_then(|s| std::fs::read_to_string(s.join("output")).ok()).unwrap_or_default();
        format!("your own copy isn't running any more. Another one: open own. Back to the game that all share: close\n{}", last_words(&output)).trim_end().into()
    }

    fn send(&self, role: &str, commands: &str) -> Result<String, String> {
        let state = self.state()?;
        let live = state.join("live");
        let output = || std::fs::read_to_string(state.join("output")).unwrap_or_default();
        let before = output().len();
        let said = match aero_live::ask(&live.to_string_lossy(), &self.who, role, commands) {
            Ok(said) => said,
            Err(why) if why.starts_with("no game is running") => return Err(self.not_running()),
            Err(why) if !why.contains("ended before") => return Err(why),
            // It crashed. Its last words say more than that it is gone.
            Err(_) => {
                let started = Instant::now();
                let ask = || aero_live::ask(&live.to_string_lossy(), &self.who, "builder", "pace");
                let words = || last_words(output().get(before..).unwrap_or(""));
                // One that says nothing was more likely closed than broken.
                let patience = || Duration::from_millis(if words().is_empty() { 1500 } else { 5000 });
                while ask().is_err() && started.elapsed() < patience() {
                    std::thread::sleep(Duration::from_millis(20));
                }
                let words = words();
                // Asked while it was closing.
                if words.is_empty() && ask().is_err() {
                    return Err(self.not_running());
                }
                return Err(format!("the game crashed:\n{words}"));
            }
        };
        const ELSEWHERE: &str = " The message is in the program's output.";
        if said.contains(ELSEWHERE) {
            return Err(format!("{}\n{}", said.replace(ELSEWHERE, ""), last_words(output().get(before..).unwrap_or(""))));
        }
        if said.lines().any(|line| line.starts_with("ERROR ")) { Err(said) } else { Ok(said) }
    }

    /// Adds that start.aero was saved from outside, which a running game takes only with `restart`.
    fn with_news(&self, role: &str, commands: &str, text: String) -> String {
        let shown = self.game.as_deref().zip(self.state().ok()).and_then(|(game, state)| Shown::of(game, &state));
        let Some(shown) = shown.filter(|_| role == "builder") else { return text };
        if aero_live::commands(commands).iter().any(|c| matches!(c.split_whitespace().next(), Some("restart" | "keep"))) {
            shown.is_shown();
            return text;
        }
        // Programs read JSON, which nothing may follow.
        if text.trim_start().starts_with(['{', '[']) || !shown.is_news() {
            return text;
        }
        format!("{text}\nstart.aero was saved since, and the game still shows the old one. This brings it in at once: restart")
    }

    /// The engine was updated while the game was open.
    fn is_outdated(&self) -> bool {
        let when = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let engine = std::env::current_exe().ok().and_then(|own| when(own.with_file_name(format!("aero-run{EXE_SUFFIX}"))));
        let begun = self.state().ok().and_then(|state| when(state.join("live")));
        engine.zip(begun).is_some_and(|(engine, begun)| engine > begun)
    }

    fn is_running(&self) -> bool {
        self.send("builder", "pace").is_ok()
    }

    pub(crate) fn own(&mut self, verb: &str, words: &[&str]) -> Result<String, String> {
        match verb {
            "preview" => self.preview(words),
            "survey" => crate::survey::run(self.folder()?, words),
            "review" => crate::review::run(self.folder()?, words),
            "environment" => environment(self.folder()?,words),
            "open" => {
                let (window, own) = (words.contains(&"window"), words.contains(&"own"));
                let gpu = words.iter().find_map(|w| w.strip_prefix("gpu="));
                let folder = words.iter().filter(|w| !matches!(**w, "window" | "own") && !w.starts_with("gpu=")).copied().collect::<Vec<_>>().join(" ");
                if !folder.is_empty() {
                    self.game = Some(code::whole(&folder).map_err(|e| format!("{folder}: {e}"))?);
                }
                if own && aero_live::is_person(&self.who) {
                    return Err("say whose copy it is: --who=NAME, or who in MCP".into());
                }
                let started = Instant::now();
                let said = self.open(window, own, gpu)?;
                self.opened = said.as_ref().map(|_| started.elapsed().as_millis());
                let whose = if self.has_own() { "your own copy is " } else { "" };
                match said {
                    Some(said) => Ok(format!("{whose}{said}")),
                    None if window => self.send("builder", "pace real; window on").map(|said| said.lines().last().unwrap_or("").into()),
                    None if whose.is_empty() => Ok("it runs already".into()),
                    None => Ok("your own copy runs already".into()),
                }
            }
            // `new lamp light power=5` means a thing in the game, not a game.
            "new" if words.iter().any(|w| w.contains('=')) => self.send("builder", &format!("add {}", words.join(" "))),
            "new" => {
                // Without a name it is the one that `aero do` was told.
                let folder = match (words, &self.game) {
                    ([], Some(game)) => game.display().to_string(),
                    _ => words.join(" "),
                };
                let path = Path::new(&folder);
                if folder.is_empty() || path.join("start.aero").exists() || path.join("code").exists() {
                    return Err("write: new FOLDER, where no game is yet".into());
                }
                let failed = |e: std::io::Error| format!("{folder}: {e}");
                std::fs::create_dir_all(path.join("code")).map_err(failed)?;
                std::fs::write(path.join("start.aero"), FIRST_WORLD).map_err(failed)?;
                std::fs::write(path.join("code/lib.rs"), FIRST_CODE).map_err(failed)?;
                std::fs::write(path.join("AGENTS.md"), FOR_AGENTS).map_err(failed)?;
                self.game = Some(code::whole(path).map_err(failed)?);
                Ok(format!("{folder}: start.aero builds the first world, code/lib.rs is the game's Rust. Now: open"))
            }
            "code" => {
                let game = self.folder()?;
                let started = Instant::now();
                let res = code::build_selected(game, words)?;
                let built = started.elapsed().as_millis();
                let note = if res.shared_changed { " (shared changed, rebuilt all modules)" } else { "" };
                if !self.is_running() {
                    return Ok(format!("builds in {built} ms{note}. The game isn't running"));
                }
                let format_swap = |list: &[(String, PathBuf)]| {
                    let mut cmd = String::from("module");
                    for (name, file) in list {
                        cmd.push_str(&format!(" {name} \"{}\"", code::slashes(file)));
                    }
                    cmd
                };
                match self.send("builder", &format_swap(&res.modules)) {
                    // New code doesn't always fit into an old engine.
                    Err(_) if self.is_outdated() => {
                        let window = self.send("builder", "watch").is_ok_and(|said| said.starts_with("the window"));
                        self.send("builder", "quit")?;
                        let asked = Instant::now();
                        while self.is_running() && asked.elapsed() < Duration::from_secs(5) {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        let said = self.open(window, false, None)?.unwrap_or_default();
                        Ok(format!("the engine is newer than the open game, so that was started again: {said}"))
                    }
                    // A shared component layout changed in an earlier partial build: rebuild all modules and swap atomically.
                    Err(why) if !words.is_empty() && why.contains("Rebuild both") => {
                        let all = code::build_all(game)?;
                        let total = started.elapsed().as_millis();
                        let said = self.send("builder", &format_swap(&all))?;
                        Ok(format!("built all modules in {total} ms after shared schema change. {said}"))
                    }
                    said => Ok(format!("built in {built} ms. {}", said?)),
                }
            }
            "import" => {
                let game = self.folder()?;
                let mut fit = aero_model::Fit::default();
                let mut wants = false;
                let mut plain = Vec::new();
                let mut bones = None;
                for word in words.iter() {
                    if let Some(kind) = word.strip_prefix("bones=") {
                        bones = Some(kind);
                        continue;
                    }
                    let Some((key, value)) = word.split_once('=').filter(|w| ["high", "long", "turn"].contains(&w.0)) else {
                        plain.push(*word);
                        continue;
                    };
                    let value: f32 = value.parse().ok().filter(|v: &f32| v.is_finite()).ok_or(format!("'{word}': write a number"))?;
                    if key != "turn" && value <= 0.0 {
                        return Err(format!("'{word}': write metres above 0"));
                    }
                    wants = true;
                    match key {
                        "high" => fit.high = Some(value),
                        "long" => fit.long = Some(value),
                        _ => fit.turn = value,
                    }
                }
                let from = Path::new(plain.first().ok_or("write: import FILE [NAME] [high=1.2 | long=4.8] [turn=180]")?);
                let name = match plain.get(1) {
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
                let failed = |e: std::io::Error| format!("{}: {e}", from.display());
                let mut bytes = std::fs::read(from).map_err(failed)?;
                let is_glb = name.to_ascii_lowercase().ends_with(".glb");
                let mut said = String::new();
                if (wants || bones.is_some()) && !is_glb {
                    return Err("only a .glb can get a size or bones. For others: place scale=".into());
                }
                if is_glb {
                    let failed = |e| format!("{}: {e}", from.display());
                    let (fitted, mut what) = aero_model::fit_glb(&bytes, fit).map_err(failed)?;
                    if wants {
                        bytes = fitted;
                    }
                    if let Some(kind) = bones {
                        (bytes, what) = aero_model::give_bones(&bytes, kind).map_err(failed)?;
                    }
                    said = about(&what, wants);
                }
                std::fs::write(&part, &bytes).map_err(|e| e.to_string())?;
                std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
                Ok(format!("{name}, {} KB{said}", bytes.len().div_ceil(1024)))
            }
            "make" => {
                let game = self.folder()?.to_path_buf();
                crate::make::make(self, &game, words)
            }
            "ship" => crate::ship::ship(self.folder()?, words.first().copied()),
            _ => {
                if self.has_own() {
                    let done = self.send("builder", "quit");
                    std::fs::remove_file(self.own_state()?.join(OWN_COPY)).map_err(|e| e.to_string())?;
                    self.opened = None;
                    return Ok(if done.is_ok() { "your own copy is closed" } else { "your own copy had ended before" }.to_string() + ". Your commands go to the game that all share again");
                }
                let said = self.send("builder", if words.contains(&"anyway") { "quit anyway" } else { "quit" })?;
                Ok(self.opened.take().map_or(said.clone(), |ms| format!("{said}. {}", left_open(ms))))
            }
        }
    }

    pub fn preview(&self, words: &[&str]) -> Result<String, String> {
        let json = words.contains(&"--json");
        let args: Vec<_> = words.iter().copied().filter(|w| *w != "--json").collect();
        let request = preview_request(&args)?;
        let s = crate::session::Session::start(self.folder()?, None, false, false)?;
        let text = if json {
            (|| {
                let (before, shot) = request.rsplit_once("; ").ok_or("invalid preview")?;
                s.ask(before)?;
                let response = s.ask(&format!("{shot} json=true"))?;
                use aero_codec::{parse_json,write_json,JsonValue as J};
                let J::Object(mut fields) = parse_json(response.trim(),16).map_err(|e|e.to_string())? else {return Err(response)};
                fields.push(("session".into(),J::String(s.id.clone())));
                fields.push(("startup_ms".into(),J::Number(s.start_ms as f64)));
                fields.retain(|(k,_)|k!="shader_sha256");
                fields.push(("shader_sha256".into(),J::String(code::shader_hash(&s.shaders)?)));
                Ok(write_json(&J::Object(fields),false))
            })()
        } else {
            s.ask(&request).map(|picture| format!("running after {} ms\nshaders {}\n{picture}", s.start_ms, code::slashes(&s.shaders)))
        };
        s.finish(text)
    }

    fn open(&self, window: bool, own: bool, gpu: Option<&str>) -> Result<Option<String>, String> {
        let game = self.folder()?;
        let _lock = crate::session::launch_lock(game)?;
        if own {
            let state = self.own_state()?;
            std::fs::create_dir_all(&state).and_then(|_| std::fs::write(state.join(OWN_COPY), "")).map_err(|e| format!("{}: {e}", state.display()))?;
        }
        let state = self.state()?;
        if self.is_running() {
            return Ok(None);
        }
        let mut notes = String::new();
        let tool = std::env::current_exe().map_err(|e| e.to_string())?;
        let program = tool.with_file_name(format!("aero-run{EXE_SUFFIX}"));
        if !program.is_file() {
            return Err(format!("no {}. Build it: cargo build --release -p aero-run", program.display()));
        }
        std::fs::create_dir_all(&state).map_err(|e| e.to_string())?;
        let mut command = Command::new(program);
        command.arg(game).arg("--shaders").arg(code::shader_root(game)?);
        if !window {
            command.arg("--hidden");
        }
        if self.has_own() {
            command.args(["--own", &self.who]);
        }
        if let Some(gpu) = gpu.map(str::to_string).or_else(|| std::env::var("AERO_GPU").ok()) {
            command.args(["--gpu", &gpu]);
        }
        if code::exists(game) {
            let started = Instant::now();
            for (name, file) in code::build_all(game)? {
                command.arg("--module").arg(format!("{name}={}", file.display()));
            }
            notes = format!(", code built in {} ms", started.elapsed().as_millis());
        }
        let log = state.join("output");
        let output = std::fs::File::create(&log).map_err(|e| e.to_string())?;
        let errors = output.try_clone().map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(state.join("opened"));
        if let Some(shown) = Shown::of(game, &state) {
            shown.is_shown();
        }
        go_on_alone(&mut command);
        let mut child = command.stdin(Stdio::null()).stdout(output).stderr(errors).spawn().map_err(|e| e.to_string())?;
        let started = Instant::now();
        let mut is_told = false;
        while !self.is_running() {
            let ended = child.try_wait().map_err(|e| e.to_string())?.is_some();
            if !is_told && started.elapsed() > Duration::from_secs(30) {
                is_told = true;
                eprintln!("the game is still building its world, for example converting new models. Waiting for up to {} s", LONGEST.as_secs());
            }
            if ended || started.elapsed() > LONGEST {
                // Left alone it would open later, beside the next one.
                let _ = child.kill();
                let _ = child.wait();
                let said = std::fs::read_to_string(&log).unwrap_or_default();
                return Err(format!("it didn't start: {}", said.trim().chars().take(1500).collect::<String>()));
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        crate::open_games::remember(&state);
        let parts = std::fs::read_to_string(state.join("opened")).map(|p| format!(" ({})", p.trim())).unwrap_or_default();
        Ok(Some(format!("running after {} ms{parts}{notes}", started.elapsed().as_millis())))
    }
}

fn preview_request(words: &[&str]) -> Result<String, String> {
    let usage = "preview [TICK] [WIDTHxHEIGHT], for example preview 90 720x720";
    let tick = words.first().copied().unwrap_or("1").parse::<u32>().map_err(|_| usage)?;
    let size = words.get(1).copied().unwrap_or("720x720");
    let (w, h) = size.split_once('x').ok_or(usage)?;
    let valid = |s: &str| s.parse::<u32>().is_ok_and(|n| (64..=3840).contains(&n));
    if words.len() > 2 || !valid(w) || !valid(h) {
        return Err(usage.into());
    }
    let step = if tick == 0 { String::new() } else { format!("step {tick}t; ") };
    Ok(format!("pace step; restart; {step}shot {size}"))
}

/// A file name that stays in the game's folder, on every system.
pub(crate) fn is_inside(name: &str) -> bool {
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
    fn preview_steps_to_the_requested_frame() {
        use super::preview_request;
        assert_eq!(preview_request(&[]).unwrap(), "pace step; restart; step 1t; shot 720x720");
        assert_eq!(preview_request(&["0"]).unwrap(), "pace step; restart; shot 720x720");
        assert_eq!(preview_request(&["270", "1080x1080"]).unwrap(), "pace step; restart; step 270t; shot 1080x1080");
        assert!(preview_request(&["0", "800x600; quit"]).is_err());
        assert!(preview_request(&["-1"]).is_err());
        assert!(preview_request(&["1", "0x720"]).is_err());
        assert!(preview_request(&["1", "4000x4000"]).is_err());
        assert!(preview_request(&["1", "720x720", "extra"]).is_err());
    }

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

pub fn environment(game:&Path,args:&[&str])->Result<String,String>{
    if args.iter().any(|a|!matches!(*a,"--init"|"--apply"|"--live-checks")) {
        return Err("environment [--init] [--apply] [--live-checks]".into());
    }
    let python=std::env::var_os("AERO_PYTHON").unwrap_or_else(||if cfg!(windows){"python".into()}else{"python3".into()});
    let output=Command::new(python).args(["-B","-I"]).arg(code::engine().join("tools/aero/environment/scene.py"))
        .env("AERO_SURVEY_CLI",std::env::current_exe().map_err(|e|e.to_string())?)
        .arg(game).args(args).output().map_err(|e|format!("environment needs Python 3.9 or later. Set AERO_PYTHON to the executable: {e}"))?;
    let message=|data:&[u8]|String::from_utf8_lossy(data).trim().to_owned();
    if output.status.success(){Ok(message(&output.stdout))}else{Err(message(&output.stderr))}
}

//! A scoped hidden player. Never send cleanup to a game we did not start.
//! The launcher owns a pipe to this exact process, even if its socket disappears.
use crate::code;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Session {
    child: Child,
    pub state: PathBuf,
    pub start_ms: u128,
    pub id: String,
    pub shaders: PathBuf,
    _lock: File,
}

fn fail(e: std::io::Error) -> String {
    e.to_string()
}

/// Long enough for whoever builds a large game's code for the first time.
const PATIENCE: Duration = Duration::from_secs(90);
/// How `Session::start` says that it isn't alone.
pub const RUNS: &str = "the game is running";

/// One at a time opens a game or looks at a copy of it. Others wait.
pub fn launch_lock(game: &Path) -> Result<File, String> {
    let state = game.join(".aero");
    fs::create_dir_all(&state).map_err(fail)?;
    let f = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(state.join("launch.lock"))
        .map_err(fail)?;
    let started = Instant::now();
    let mut is_told = false;
    while f.try_lock().is_err() {
        if started.elapsed() > PATIENCE {
            return Err(format!("another open or preview of this game has been busy for {} s. If nobody works on it: aero close GAME", PATIENCE.as_secs()));
        }
        if !is_told && started.elapsed() > Duration::from_secs(1) {
            is_told = true;
            eprintln!("somebody else is opening this game or looking at it. Waiting for up to {} s", PATIENCE.as_secs());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    Ok(f)
}

impl Session {
    pub fn start(
        game: &Path,
        gpu: Option<&str>,
        isolated: bool,
        fallback: bool,
    ) -> Result<Self, String> {
        Self::launch(game, gpu, isolated, fallback, None)
    }
    fn launch(
        game: &Path,
        gpu: Option<&str>,
        isolated: bool,
        fallback: bool,
        bench: Option<(u32, &str, Option<&str>)>,
    ) -> Result<Self, String> {
        let started = Instant::now();
        let lock = launch_lock(game)?;
        let root = game.join(".aero");
        if !isolated && aero_live::connect(&root.join("live").to_string_lossy()).is_ok() {
            return Err(format!("{RUNS}. Use shot to keep its state, or review for an isolated view"));
        }
        let id = format!(
            "{}-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros(),
            std::process::id()
        );
        let state = if isolated {
            let base = root.join("reviews");
            fs::create_dir_all(&base).map_err(fail)?;
            let d = base.join(&id);
            fs::create_dir(&d).map_err(fail)?;
            d
        } else {
            root
        };
        let shaders = code::shader_root(game)?;
        let path = std::env::current_exe()
            .map_err(fail)?
            .with_file_name(format!("aero-run{}", std::env::consts::EXE_SUFFIX));
        let mut cmd = Command::new(&path);
        cmd.arg(game)
            .arg("--shaders")
            .arg(&shaders)
            .args(["--hidden", "--mute", "--no-guard"])
            .env("AERO_OWNER_PIPE", "1");
        if isolated {
            cmd.args(["--review-session", &id])
                .env("AERO_REVIEW_BASE", code::engine().join("shaders"));
        }
        if let Some((seconds, size, level)) = bench {
            cmd.args(["--benchmark", &seconds.to_string(), "--size", size]);
            cmd.args(level.iter().flat_map(|l| ["--level", *l]));
        }
        if fallback {
            cmd.args(["--no-rays", "--no-mesh"]);
        }
        if let Some(gpu) = gpu
            .map(str::to_owned)
            .or_else(|| std::env::var("AERO_GPU").ok())
        {
            cmd.args(["--gpu", &gpu]);
        }
        if code::exists(game) {
            // What a benchmark measures is what players get.
            let modules = if bench.is_some() { code::build_all_to_ship(game, false)? } else { code::build_all(game)? };
            for (name, file) in modules {
                cmd.arg("--module").arg(format!("{name}={}", file.display()));
            }
        }
        let log = state.join("output");
        let output = File::create(&log).map_err(fail)?;
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut cmd, 0x0800_0000);
        let child = cmd
            .stdin(Stdio::piped())
            .stderr(output.try_clone().map_err(fail)?)
            .stdout(output)
            .spawn()
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let mut s = Self {
            state,
            child,
            id,
            shaders,
            start_ms: 0,
            _lock: lock,
        };
        let wait = Instant::now();
        if let Some((seconds, ..)) = bench {
            loop {
                if let Some(status) = s.child.try_wait().map_err(fail)? {
                    if status.success() && s.state.join("benchmark.json").is_file() {
                        return Ok(s);
                    }
                    let info = fs::read_to_string(&log).unwrap_or_default();
                    return Err(format!(
                        "benchmark failed ({}): {}",
                        log.display(),
                        info.trim().chars().take(1500).collect::<String>()
                    ));
                }
                if wait.elapsed() > Duration::from_secs(u64::from(seconds) + 90) {
                    return Err(format!("benchmark timed out. See {}", log.display()));
                }
                std::thread::sleep(Duration::from_millis(60));
            }
        }
        loop {
            if s.child.try_wait().map_err(fail)?.is_some()
                || wait.elapsed() > Duration::from_secs(60)
            {
                let info = fs::read_to_string(&log).unwrap_or_default();
                return Err(format!(
                    "could not start preview ({}): {}",
                    log.display(),
                    info.trim().chars().take(1500).collect::<String>()
                ));
            }
            if aero_live::ask_within(
                &s.live(),
                "review",
                "builder",
                "pace step",
                Duration::from_secs(2),
            )
            .is_ok()
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        s.start_ms = started.elapsed().as_millis();
        Ok(s)
    }

    fn live(&self) -> String {
        self.state.join("live").to_string_lossy().into_owned()
    }

    pub fn ask(&self, cmd: &str) -> Result<String, String> {
        let said = aero_live::ask(&self.live(), "review", "builder", cmd)?;
        if said.lines().any(|s| s.starts_with("ERROR ")) {
            Err(said)
        } else {
            Ok(said)
        }
    }

    pub fn finish<T>(mut self, answer: Result<T, String>) -> Result<T, String> {
        let cleanup = self.close();
        match (answer, cleanup) {
            (Ok(v), Ok(())) => Ok(v),
            (Err(e), Err(c)) => Err(format!("{e}\nCleanup: {c}")),
            (Err(e), _) | (_, Err(e)) => Err(e),
        }
    }
    fn close(&mut self) -> Result<(), String> {
        // EOF is our shutdown signal. Never quit by a path that a different player
        // could now own, and do not depend on a command after the failing command.
        drop(self.child.stdin.take());
        let started = Instant::now();
        while self.child.try_wait().map_err(fail)?.is_none() {
            if started.elapsed() > Duration::from_secs(6) {
                self.child.kill().map_err(fail)?;
                self.child.wait().map_err(fail)?;
                return Err(format!(
                    "session {} failed to shut down cleanly. Stopped its owned process",
                    self.id
                ));
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        Ok(())
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        if self.child.stdin.is_some() {
            let _ = self.close();
        }
    }
}

pub fn benchmark(game: &Path, args: &[String]) -> Result<String, String> {
    let mut seconds = 60;
    let mut size = "840x840".to_string();
    let mut fallback = false;
    let mut level = None;
    for s in args {
        if s == "--fallback" {
            fallback = true;
        } else if let Some(n) = s.strip_prefix("--seconds=") {
            seconds = n
                .parse::<u32>()
                .ok()
                .filter(|v| (1..=600).contains(v))
                .ok_or("benchmark needs --seconds=1 to 600")?;
        } else if let Some(v) = s.strip_prefix("--size=") {
            size = crate::review::size(v)?;
        } else if let Some(v) = s.strip_prefix("--level=") {
            level = Some(v.to_owned());
        } else {
            return Err(format!(
                "unknown benchmark option {s}. Use --seconds=60 --size=840x840 --level=0 to 5 --fallback"
            ));
        }
    }
    let s = Session::launch(game, None, true, fallback, Some((seconds, &size, level.as_deref())))?;
    let result = fs::read_to_string(s.state.join("benchmark.json")).map_err(fail);
    s.finish(result)
}

/// Keep persistent 'open' interactive. Only claim a single bounded open/close batch.
pub fn scoped(text: &str) -> Option<(Option<String>, String)> {
    let v = aero_live::commands(text);
    let start = aero_live::words(v.first()?);
    if start.first()?.as_str() != "open" || v.last()? != "close" || v.len() < 2 {
        return None;
    }
    let gpu = match &start[1..] {
        [] => None,
        [gpu] => Some(gpu.strip_prefix("gpu=")?.to_owned()),
        _ => return None,
    };
    let body = &v[1..v.len() - 1];
    if body.iter().any(|s| {
        matches!(
            s.split_whitespace().next(),
            Some("open" | "close" | "new" | "ship" | "preview" | "review" | "quit")
        )
    }) {
        return None;
    }
    Some((gpu, body.join("; ")))
}

#[cfg(test)]
mod tests {
    #[test]
    fn scope_respects_existing_games_and_quoted_text() {
        assert_eq!(
            super::scoped("open gpu=fast; set a.label.text=\"thing; close\"; close")
                .unwrap()
                .0
                .as_deref(),
            Some("fast")
        );
        for s in [
            "open",
            "open window; step; close",
            "shot; close",
            "open; code; open; close",
            "open; new test; close",
        ] {
            assert!(super::scoped(s).is_none());
        }
    }
}
